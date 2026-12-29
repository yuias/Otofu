use std::collections::{HashMap, HashSet};

use otofu_model::{
    Articulation, Beats, Chord, Clef, ClefShape, Event, Id, Located, Measure, Note, NotePlacement,
    NoteheadShape, Part, Score, SpannerKind, Step, TimeSignature, Transpose, percussion::DRUM_KEYS,
};

use crate::dynamics::Dynamics;
use crate::order::ticks;
use crate::sounds::{drum_key, seat_at, seats};
use crate::{Key, PPQ, PlayedBar, PlayedNote, Tick};

/// What one grace chord lasts, at most: a 32nd note.
const GRACE: Tick = PPQ / 8;

/// The General MIDI drum keys of the hi-hat struck with sticks.
const CLOSED_HI_HAT: u8 = 42;
const OPEN_HI_HAT: u8 = 46;

/// What a chord's marks do to its notes.
#[derive(Clone, Copy)]
struct Marks {
    /// Percent of its written length that the main note sounds.
    length: u64,
    /// Added to the velocity.
    accent: u8,
    /// Sounds a closed hi-hat as the open one.
    opens: bool,
    /// Sounds an open hi-hat as the closed one.
    closes: bool,
}

impl Marks {
    /// Staccato, spiccato and staccatissimo shorten; tenuto or a slur holds a
    /// note to its written end; both together are in between, as a staccato
    /// under a slur is. A breath mark ends the note early, whatever else it has.
    fn of(chord: &Chord, slurred: bool) -> Self {
        let has = |wanted: fn(&Articulation) -> bool| chord.articulations.iter().any(wanted);
        let held = slurred || has(|mark| *mark == Articulation::Tenuto);
        let mut length = if has(|mark| *mark == Articulation::Staccatissimo) {
            25
        } else if has(|mark| matches!(mark, Articulation::Staccato | Articulation::Spiccato)) {
            if held { 75 } else { 50 }
        } else if held {
            100
        } else {
            95
        };
        if has(|mark| matches!(mark, Articulation::BreathMark(_))) {
            length = length.min(75);
        }
        let accent = if has(|mark| *mark == Articulation::Marcato) {
            25
        } else if has(|mark| *mark == Articulation::Accent) {
            15
        } else if has(|mark| matches!(mark, Articulation::SoftAccent | Articulation::Stress)) {
            8
        } else {
            0
        };
        let opens = has(|mark| matches!(mark, Articulation::Open | Articulation::HalfStopped));
        let closes = has(|mark| *mark == Articulation::Stopped);
        Self {
            length,
            accent,
            opens,
            closes,
        }
    }

    /// What a note of `key` is struck as. The open and closed hi-hat are two
    /// General MIDI drums, so the player's signs for them change the key; no
    /// other sound has a key of its own to change to.
    fn strikes(&self, key: Key) -> Key {
        match key {
            Key::Drum(CLOSED_HI_HAT) if self.opens => Key::Drum(OPEN_HI_HAT),
            Key::Drum(OPEN_HI_HAT) if self.closes => Key::Drum(CLOSED_HI_HAT),
            key => key,
        }
    }

    /// Where a note from `from` to `to` ends. At least one tick sounds, and
    /// the default 95 % ends a note before the barline and before the same key
    /// starts again.
    fn end(&self, from: Tick, to: Tick) -> Tick {
        let sounds = u64::try_from(u128::from(to - from) * u128::from(self.length) / 100)
            .unwrap_or(to - from);
        from + sounds.max(1)
    }
}

/// Where each voice is under a slur, as half-open spans of written ticks
/// counted from the start of the score, sorted and apart.
///
/// A slur covers the chords of its first chord's voice from there up to, not
/// including, its last chord, which ends early as a note ending a phrase does. Its
/// last chord may be in another voice or staff: only the moment counts. A slur
/// whose end is not a chord of the part, or lies before its start, is ignored.
type Slurs = HashMap<(usize, u8), Vec<(Tick, Tick)>>;

fn slurs_of(part: &Part, starts: &[Tick]) -> Slurs {
    let mut slurs = Slurs::new();
    let ends: HashSet<Id> = part
        .spanners
        .iter()
        .filter(|spanner| spanner.kind == SpannerKind::Slur)
        .flat_map(|spanner| [spanner.from, spanner.to])
        .filter(|id| id.is_assigned())
        .collect();
    if ends.is_empty() {
        return slurs;
    }

    let mut at: HashMap<Id, (usize, u8, Tick)> = HashMap::new();
    let fallback = TimeSignature::new(4, 4);
    for (staff_index, staff) in part.staves.iter().enumerate() {
        let mut time = &fallback;
        for (measure_index, measure) in staff.measures.iter().enumerate() {
            if let Some(stated) = &measure.attributes.time {
                time = stated;
            }
            let Some(&start) = starts.get(measure_index) else {
                continue;
            };
            for voice in &measure.voices {
                let mut onset = Beats::default();
                for event in &voice.events {
                    if let Event::Chord(chord) = event
                        && ends.contains(&chord.id)
                    {
                        let tick = start.saturating_add(ticks(onset));
                        at.insert(chord.id, (staff_index, voice.number, tick));
                    }
                    onset += event.whole_notes(time);
                }
            }
        }
    }

    for spanner in part
        .spanners
        .iter()
        .filter(|spanner| spanner.kind == SpannerKind::Slur)
    {
        let (Some(&(staff, voice, from)), Some(&(_, _, to))) =
            (at.get(&spanner.from), at.get(&spanner.to))
        else {
            continue;
        };
        if from < to {
            slurs.entry((staff, voice)).or_default().push((from, to));
        }
    }
    for spans in slurs.values_mut() {
        spans.sort_unstable();
        // Nested and overlapping slurs are one span.
        let mut merged: Vec<(Tick, Tick)> = Vec::with_capacity(spans.len());
        for &(from, to) in spans.iter() {
            match merged.last_mut() {
                Some(last) if from <= last.1 => last.1 = last.1.max(to),
                _ => merged.push((from, to)),
            }
        }
        *spans = merged;
    }
    slurs
}

/// A sounding note of one played bar, as it is before ties join notes.
struct Sounding {
    note: PlayedNote,
    /// The key it is played on. `note` has the key as written until ties are
    /// joined: a note cut at a barline keeps its marks on the first piece, and
    /// must still be joined to the rest.
    struck: Key,
    bar: usize,
    /// Joined to the note that a tie leads from.
    joined: bool,
}

/// A note or rest of one measure, counted from the measure's start; the same
/// for every time the measure is played.
struct WrittenEvent {
    voice: u8,
    from: Tick,
    to: Tick,
    /// The grace chords that sound ahead of it.
    graces: Tick,
}

/// A note of one measure; its time is its event's.
struct Written {
    id: Id,
    key: Key,
    /// A quarter tone above its key.
    raised: bool,
    velocity: u8,
    /// The index of its event in the measure.
    event: usize,
    /// Which grace chord of the event holds it.
    grace: Option<Tick>,
    marks: Marks,
}

/// How one event of one played bar shares time with graces.
#[derive(Default, Clone, Copy)]
struct Timing {
    /// What each of its grace chords lasts.
    each: Tick,
    /// Whether they sound before its beat. Where nothing stands before it to
    /// take the time from, they take the start of the note instead.
    ahead: bool,
    /// Taken off its end by the graces of the event after it.
    cut: Tick,
}

/// Gives the graces of one staff their time, bar by bar as played, since what
/// stands before a beat is what was played before it. Answers by played bar and
/// event, and notes in `bars` where graces sound ahead of a beat.
///
/// `measures` holds the events of each measure, voice by voice in time order.
fn grace_times(
    measures: &[Vec<WrittenEvent>],
    bars: &mut [PlayedBar],
) -> HashMap<(usize, usize), Timing> {
    let mut times: HashMap<(usize, usize), Timing> = HashMap::new();
    if measures.iter().flatten().all(|event| event.graces == 0) {
        return times;
    }
    for bar in 0..bars.len() {
        let events = &measures[bars[bar].measure];
        for (index, event) in events.iter().enumerate() {
            if event.graces == 0 {
                continue;
            }
            // How long the voice has had what stands before the beat, and the
            // event to shorten if that is one and not silence.
            let before = if event.from > 0 {
                events[..index]
                    .iter()
                    .rposition(|last| last.voice == event.voice && last.to == event.from)
                    .map(|last| (event.from - events[last].from, Some((bar, last))))
            } else {
                bar.checked_sub(1).map(|previous| {
                    let length = bars[previous].length;
                    let events = &measures[bars[previous].measure];
                    match events.iter().rposition(|last| last.voice == event.voice) {
                        Some(last) if events[last].to >= length => (
                            length.saturating_sub(events[last].from),
                            Some((previous, last)),
                        ),
                        Some(last) => (length - events[last].to, None),
                        None => (length, None),
                    }
                })
            };
            let (room, shortened) = before.unwrap_or((0, None));
            // Graces that had no time before that event took its start.
            let room = shortened.map_or(room, |(bar, last)| {
                let taken = times
                    .get(&(bar, last))
                    .filter(|timing| !timing.ahead)
                    .map_or(0, |timing| {
                        timing.each * measures[bars[bar].measure][last].graces
                    });
                room.saturating_sub(taken)
            });

            let each = (room / 2 / event.graces).min(GRACE);
            let timing = times.entry((bar, index)).or_default();
            if each > 0 {
                timing.each = each;
                timing.ahead = true;
                if let Some(shortened) = shortened {
                    times.entry(shortened).or_default().cut = each * event.graces;
                }
                bars[bar].lead_in(event.from, each * event.graces);
            } else {
                // At most the first half of the note; one too short to give
                // each a tick has no graces.
                timing.each = ((event.to - event.from) / 2 / event.graces).min(GRACE);
            }
        }
    }
    times
}

/// The notes of the bars, sorted by start.
pub(crate) fn played_notes(
    score: &Score,
    bars: &mut [PlayedBar],
    dynamics: &Dynamics,
) -> Vec<PlayedNote> {
    let mut passes: Vec<Vec<usize>> = vec![Vec::new(); score.measure_count()];
    for (index, bar) in bars.iter().enumerate() {
        passes[bar.measure].push(index);
    }

    let seats = seats(score);
    let mut sounding = Vec::new();
    for (part_index, part) in score.parts.iter().enumerate() {
        let slurs = slurs_of(part, &dynamics.starts);
        let transposes = part.transposes();
        // The plain and the raised seat of each measure.
        let seated: Vec<[usize; 2]> = part
            .stretches()
            .into_iter()
            .flat_map(|(measures, _)| {
                let pair = [false, true]
                    .map(|raised| seat_at(score, &seats, part_index, measures.start, raised));
                std::iter::repeat_n(pair, measures.len())
            })
            .collect();
        // A drum key off the table is looked up by the part's name, which is
        // too slow to repeat for every note of a drum part.
        let mut drums = Drums::new();
        let mut key_of = |note: &Note, clef: Clef, transpose: Option<Transpose>| {
            note_key(score, part_index, note, clef, transpose, &mut drums)
        };

        for (staff_index, staff) in part.staves.iter().enumerate() {
            let fallback = TimeSignature::new(4, 4);
            let mut carry = Carry::new(&fallback);
            let mut events: Vec<Vec<WrittenEvent>> = Vec::new();
            events.resize_with(passes.len(), Vec::new);
            let mut notes: Vec<Vec<Written>> = Vec::new();
            notes.resize_with(passes.len(), Vec::new);
            for (measure_index, measure) in staff.measures.iter().enumerate() {
                let (entering, changes) = carry.enter(measure);
                let time = carry.time;
                // Measures nobody plays still carry the clef and metre on.
                if passes[measure_index].is_empty() {
                    continue;
                }

                for voice in &measure.voices {
                    let mut onset = Beats::default();
                    for event in &voice.events {
                        let end = onset + event.whole_notes(time);
                        let from = ticks(onset);
                        let to = ticks(end);
                        if from >= to {
                            onset = end;
                            continue;
                        }
                        let index = events[measure_index].len();
                        let mut graces = 0;
                        if let Event::Chord(chord) = event
                            && (!chord.cue || chord.cue_sounds)
                        {
                            graces = chord.graces.len() as Tick;
                            let clef = clef_at(entering, &changes, onset);
                            let at = dynamics.starts[measure_index].saturating_add(from);
                            let spans = slurs
                                .get(&(staff_index, voice.number))
                                .map_or(&[][..], Vec::as_slice);
                            let before = spans.partition_point(|&(start, _)| start <= at);
                            let slurred = before > 0 && at < spans[before - 1].1;
                            let marks = Marks::of(chord, slurred);
                            // Looked up at the chord, wherever its graces
                            // sound.
                            let velocity = |grace| {
                                dynamics.velocity(
                                    part_index,
                                    staff_index,
                                    measure_index,
                                    from,
                                    grace,
                                )
                            };
                            let transpose = transposes[measure_index];
                            for (nth, grace) in chord.graces.iter().enumerate() {
                                for note in &grace.notes {
                                    if let Some((key, raised)) = key_of(note, clef, transpose) {
                                        notes[measure_index].push(Written {
                                            id: note.id,
                                            key,
                                            raised,
                                            velocity: velocity(true),
                                            event: index,
                                            grace: Some(nth as Tick),
                                            marks,
                                        });
                                    }
                                }
                            }
                            let accented = velocity(false).saturating_add(marks.accent).min(127);
                            for note in &chord.notes {
                                if let Some((key, raised)) = key_of(note, clef, transpose) {
                                    notes[measure_index].push(Written {
                                        id: note.id,
                                        key,
                                        raised,
                                        velocity: accented,
                                        event: index,
                                        grace: None,
                                        marks,
                                    });
                                }
                            }
                        }
                        events[measure_index].push(WrittenEvent {
                            voice: voice.number,
                            from,
                            to,
                            graces,
                        });
                        onset = end;
                    }
                }
            }

            let times = grace_times(&events, bars);
            for (measure_index, written) in notes.iter().enumerate() {
                for &bar in &passes[measure_index] {
                    let start = bars[bar].start;
                    for note in written {
                        let event = &events[measure_index][note.event];
                        let timing = times.get(&(bar, note.event)).copied().unwrap_or_default();
                        let run = timing.each * event.graces;
                        let main = if timing.ahead {
                            event.from
                        } else {
                            event.from + run
                        };
                        let (from, length) = match note.grace {
                            Some(_) if timing.each == 0 => continue,
                            // The run ends where the note starts, and may
                            // begin in the bar before.
                            Some(nth) => (
                                start.saturating_add(main) - run + nth * timing.each,
                                timing.each,
                            ),
                            // Cut before ties join, so a chain ends as its
                            // last note does.
                            None => (
                                start.saturating_add(main),
                                note.marks.end(main, event.to - timing.cut) - main,
                            ),
                        };
                        sounding.push(Sounding {
                            note: PlayedNote {
                                id: note.id,
                                seat: seated[measure_index][usize::from(note.raised)],
                                staff: staff_index,
                                key: note.key,
                                velocity: note.velocity,
                                start: from,
                                length,
                            },
                            // Marks are the main chord's, not its graces'.
                            struck: match note.grace {
                                Some(_) => note.key,
                                None => note.marks.strikes(note.key),
                            },
                            bar,
                            joined: false,
                        });
                    }
                }
            }
        }
    }

    // Stable, so notes starting together keep the order of the parts.
    sounding.sort_by_key(|sounding| sounding.note.start);
    join_ties(score, &mut sounding);
    sounding
        .into_iter()
        .filter(|sounding| !sounding.joined)
        .map(|sounding| PlayedNote {
            key: sounding.struck,
            ..sounding.note
        })
        .collect()
}

/// Drum keys already looked up in one part, by the place a note is drawn at
/// and its head.
type Drums = HashMap<(Option<(Step, i8)>, NoteheadShape), u8>;

/// What a note of `part` sounds as, with `clef` in force at it and `transpose`
/// in its bar: the key, and whether it lies a quarter tone above that. A note
/// that sounds outside the MIDI range has none.
fn note_key(
    score: &Score,
    part_index: usize,
    note: &Note,
    clef: Clef,
    transpose: Option<Transpose>,
    drums: &mut Drums,
) -> Option<(Key, bool)> {
    let mut drum = |position: Option<(Step, i8)>| {
        let key = *drums
            .entry((position, note.head))
            .or_insert_with(|| drum_key(score, part_index, position, note.head));
        Some((Key::Drum(key), false))
    };
    match note.placement {
        NotePlacement::Unpitched {
            sound: Some(key), ..
        } if DRUM_KEYS.contains(&key) => Some((Key::Drum(key), false)),
        NotePlacement::Unpitched { display, .. } => drum(display),
        // The staff position of a pitched note, which is what the drum is on,
        // read as in a treble clef like an unpitched one.
        NotePlacement::Pitched(pitch) if clef.shape == ClefShape::Percussion => {
            let diatonic = pitch.diatonic_position() - clef.bottom_line_position()
                + Clef::TREBLE.bottom_line_position();
            drum(
                i8::try_from(diatonic.div_euclid(7))
                    .ok()
                    .map(|octave| (Step::from_diatonic_index(diatonic), octave)),
            )
        }
        // There is no key for a quarter tone: it is the key below, on a seat
        // that is tuned up.
        NotePlacement::Pitched(pitch) => {
            let quarters = Transpose::sounding_quarters(transpose, pitch);
            let key = u8::try_from(quarters.div_euclid(2))
                .ok()
                .filter(|key| *key <= 127)?;
            Some((Key::Pitch(key), quarters.rem_euclid(2) == 1))
        }
    }
}

/// Which measures of the part at `part` have a note that is played on a raised
/// seat. Empty for a part without an altered pitch of an odd count, which is
/// told without following its clefs.
pub(crate) fn raised_measures(score: &Score, part_index: usize) -> Vec<bool> {
    let part = &score.parts[part_index];
    // A transposition is whole semitones, so the written pitch tells.
    let odd = |note: &Note| matches!(note.placement, NotePlacement::Pitched(pitch) if pitch.quarters().rem_euclid(2) == 1);
    let notes = |chord: &Chord| {
        let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
        chord.notes.iter().chain(graces).any(odd)
    };
    let written = part
        .staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .any(|event| matches!(event, Event::Chord(chord) if notes(chord)));
    if !written {
        return Vec::new();
    }

    let transposes = part.transposes();
    let mut found = vec![false; part.measure_count()];
    let mut drums = Drums::new();
    for staff in &part.staves {
        let fallback = TimeSignature::new(4, 4);
        let mut carry = Carry::new(&fallback);
        for (index, measure) in staff.measures.iter().enumerate() {
            let (entering, changes) = carry.enter(measure);
            for voice in &measure.voices {
                let mut onset = Beats::default();
                for event in &voice.events {
                    if let Event::Chord(chord) = event
                        && (!chord.cue || chord.cue_sounds)
                    {
                        let clef = clef_at(entering, &changes, onset);
                        let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
                        found[index] |= chord.notes.iter().chain(graces).any(|note| {
                            odd(note)
                                && note_key(
                                    score,
                                    part_index,
                                    note,
                                    clef,
                                    transposes[index],
                                    &mut drums,
                                )
                                .is_some_and(|(_, raised)| raised)
                        });
                    }
                    onset += event.whole_notes(carry.time);
                }
            }
        }
    }
    found
}

/// The metre and the clef a staff carries from one measure to the next.
struct Carry<'a> {
    time: &'a TimeSignature,
    clef: Clef,
}

impl<'a> Carry<'a> {
    fn new(fallback: &'a TimeSignature) -> Self {
        Self {
            time: fallback,
            clef: Clef::TREBLE,
        }
    }

    /// Takes in what `measure` states. Returns the clef it starts with and its
    /// clef changes; the clef after them starts the next measure.
    fn enter(&mut self, measure: &'a Measure) -> (Clef, Vec<(Beats, Clef)>) {
        if let Some(stated) = &measure.attributes.time {
            self.time = stated;
        }
        if let Some(stated) = measure.attributes.clef {
            self.clef = stated;
        }
        let entering = self.clef;
        let changes = measure.clef_changes(self.time);
        // A change in the bar is still in force in the next one.
        if let Some((_, last)) = changes.last() {
            self.clef = *last;
        }
        (entering, changes)
    }
}

/// The clef in force at `onset` of a measure that starts with `entering`.
fn clef_at(entering: Clef, changes: &[(Beats, Clef)], onset: Beats) -> Clef {
    changes
        .iter()
        .rev()
        .find(|(at, _)| *at <= onset)
        .map_or(entering, |(_, clef)| *clef)
}

/// The seat and key that the note `id` sounds as, the same as in `perform`: a
/// transposed, grace, tied or hidden note has the key it has there. `None` for
/// anything that is not a note, a note outside the MIDI range, and a cue note
/// that is silent.
pub fn sound_of(score: &Score, id: Id) -> Option<(usize, Key)> {
    let (at, grace, nth) = match score.locate(id)? {
        Located::Note { event, note } => (event, None, note),
        Located::GraceNote { event, grace, note } => (event, Some(grace), note),
        _ => return None,
    };
    let staff = &score.parts[at.part].staves[at.staff];
    let fallback = TimeSignature::new(4, 4);
    let mut carry = Carry::new(&fallback);
    let mut start = None;
    for measure in &staff.measures[..=at.measure] {
        start = Some(carry.enter(measure));
    }
    let (entering, changes) = start?;

    let voice = &staff.measures[at.measure].voices[at.voice];
    let onset = voice.events[..at.event]
        .iter()
        .fold(Beats::default(), |onset, event| {
            onset + event.whole_notes(carry.time)
        });
    let Event::Chord(chord) = &voice.events[at.event] else {
        return None;
    };
    if chord.cue && !chord.cue_sounds {
        return None;
    }
    let is_grace = grace.is_some();
    let note = match grace {
        Some(grace) => chord.graces[grace].notes.get(nth)?,
        None => chord.notes.get(nth)?,
    };
    let clef = clef_at(entering, &changes, onset);
    let part = &score.parts[at.part];
    let transpose = part.transpose_at(at.measure);
    let (mut key, raised) = note_key(score, at.part, note, clef, transpose, &mut Drums::new())?;
    if !is_grace {
        key = Marks::of(chord, false).strikes(key);
    }
    // The seats are worked out only where the part's first may not do, since
    // that reads every note.
    let seat = if raised || part.switch_at(at.measure).is_some() {
        seat_at(score, &seats(score), at.part, at.measure, raised)
    } else {
        at.part
    };
    Some((seat, key))
}

/// A note that a tie leads to adds its length to the note it comes from, when
/// that one sounds in the same or the previous played bar; otherwise it sounds
/// on its own, as one does that another seat plays: one note is not played on
/// two sounds. A chain is joined into its first note.
///
/// Notes are taken by start, and a tie only joins a note to an earlier one, so
/// the result does not depend on which voice or part comes first.
fn join_ties(score: &Score, sounding: &mut [Sounding]) {
    // The first tie written to a note counts, whatever the notes' order.
    let mut from_of: HashMap<Id, Id> = HashMap::new();
    for spanner in score
        .parts
        .iter()
        .flat_map(|part| &part.spanners)
        .filter(|spanner| spanner.kind == SpannerKind::Tie && spanner.from.is_assigned())
    {
        from_of.entry(spanner.to).or_insert(spanner.from);
    }
    if from_of.is_empty() {
        return;
    }

    let mut at: HashMap<(Id, usize), usize> = HashMap::new();
    for (index, found) in sounding.iter().enumerate() {
        if found.note.id.is_assigned() {
            at.insert((found.note.id, found.bar), index);
        }
    }
    // Where each note's chain begins; the chain's end is kept there.
    let mut head_of: Vec<usize> = (0..sounding.len()).collect();
    for index in 0..sounding.len() {
        let note = sounding[index].note;
        let (id, bar, start) = (note.id, sounding[index].bar, note.start);
        let Some(&from) = from_of.get(&id) else {
            continue;
        };
        let source = [Some(bar), bar.checked_sub(1)]
            .into_iter()
            .flatten()
            .filter_map(|bar| at.get(&(from, bar)).copied())
            .find(|&source| {
                let source = &sounding[source].note;
                source.start < start && source.key == note.key && source.seat == note.seat
            });
        let Some(source) = source else {
            continue;
        };
        let head = head_of[source];
        head_of[index] = head;
        sounding[index].joined = true;
        let end = |found: &Sounding| found.note.start.saturating_add(found.note.length);
        let joined_end = end(&sounding[index]).max(end(&sounding[head]));
        sounding[head].note.length = joined_end - sounding[head].note.start;
    }
}
