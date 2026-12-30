//! Entering an event in insert mode: it goes in at the onset and the later
//! events of the voice move later by its length, while the rests after it
//! take up the push.
//!
//! The plan is one stretch of the voice, from where the rest holding the onset
//! starts to where the push has been absorbed, written again as the rests
//! before the onset, the entered event, whatever the push moved, and what is
//! left of the rest that absorbed the last of it. The stretch runs on into
//! the following bars of the staff when the rests of the first one are not
//! enough, the voice followed by its number and each bar read under its own
//! metre. Events are moved by being removed and inserted again with their
//! ids, which is what keeps their curves, and what lets an undo put back the
//! same things. Their chord names and marks for the whole score stay at their
//! place in the bar they stood in. What would cross a barline is written as one
//! piece in each bar, tied where it is a chord. Where the staff ends before the
//! push is absorbed, bars are appended to every staff of the score.
//!
//! A tuplet or a tremolo pair is moved whole and never cut, so an entry is
//! refused where it would cut one or leave one across a barline. One that
//! goes into a tuplet rather than between its events does not come here. A bar
//! in free time has no length to fill: the push stops at the start of one and
//! it takes in what reaches it, and an entry made in one just stands at its
//! onset, cutting the rest that holds it, and the bar grows by its length. A
//! whole-bar rest there that is joined by other events is written as the whole
//! rest it lasts.

use super::{
    Entry, Landing, Mint, Session, as_length, filled_value, is_plain_rest, is_spacer,
    is_tuplet_member, mended_beams, rehomed, rejoined_beams, silence_rest,
};
use otofu_engrave::place::Spot;
use otofu_model::score::is_for_the_score;
use otofu_model::{
    Barline, Beats, Command, Direction, DirectionKind, Duration, Event, Id, Measure, NoteValue,
    Rest, Spanner, SpannerKind, TimeSignature, Voice, VoiceRef,
};
use std::collections::{BTreeMap, BTreeSet};

/// Whether the push may use an event up: a rest that is only time. A rest
/// carrying a fermata or a clef change says something at that moment, so it is
/// moved rather than absorbed.
pub(super) fn is_absorbable(event: &Event) -> bool {
    is_plain_rest(event) && event.fermata().is_none() && event.clef_change().is_none()
}

/// Whether the members at `index - 1` and `index` of a voice belong to
/// different blocks, since a run of members is one block only until the source
/// says where one tuplet or pair ends and the next begins. The boundaries it
/// recorded are what tell them apart (a tuplet closing or opening, a different
/// ratio, a two-chord tremolo starting or ending). Two tuplets of one ratio
/// with no boundary recorded cannot be told apart and stay one block.
pub(super) fn parts_blocks(voice: &Voice, index: usize) -> bool {
    let closes = |event: &Event| match event {
        Event::Chord(chord) => chord.tuplet_stop,
        Event::Rest(rest) => rest.tuplet_stop,
    };
    let opens = |event: &Event| match event {
        Event::Chord(chord) => chord.tuplet_start,
        Event::Rest(rest) => rest.tuplet_start,
    };
    let (before, after) = (&voice.events[index - 1], &voice.events[index]);
    closes(before)
        || opens(after)
        || matches!(
            (before.duration().tuplet(), after.duration().tuplet()),
            (Some(a), Some(b)) if a != b
        )
        || voice
            .tremolo_pair_of(index - 1)
            .is_some_and(|(_, second)| second == index - 1)
        || voice
            .tremolo_pair_of(index)
            .is_some_and(|(first, _)| first == index)
}

/// The directions of an event that moves, as those that stay at their place in
/// the bar and those that go with it.
pub(super) fn parted(directions: &[Direction]) -> (Vec<Direction>, Vec<Direction>) {
    let (mut stays, mut travels) = (Vec::new(), Vec::new());
    for (index, direction) in directions.iter().enumerate() {
        // A chord name is the harmony from its beat on, whichever note comes
        // to sound there.
        if matches!(direction.kind, DirectionKind::Harmony(_))
            || is_for_the_score(directions, index)
        {
            stays.push(direction.clone());
        } else {
            travels.push(direction.clone());
        }
    }
    (stays, travels)
}

/// The whole-bar rest of a bar in free time, written as the whole rest it
/// lasts there. `Measure` reads as a bar with nothing else in it, so it stays
/// only while it is alone.
fn whole_rest_in_free_bar(event: &Event) -> Option<Duration> {
    matches!(event, Event::Rest(rest) if rest.duration == Duration::Measure)
        .then(|| Duration::new(NoteValue::Whole))
}

/// The commands that write each whole-bar rest of `events`, a free bar that
/// is joined by other events, as a whole rest, leaving out the `removed`.
fn respell_whole_bar_rests(events: &[Event], removed: &BTreeSet<Id>) -> Vec<Command> {
    events
        .iter()
        .filter(|held| !removed.contains(&held.id()))
        .filter_map(|held| {
            whole_rest_in_free_bar(held).map(|duration| Command::SetDuration {
                event: held.id(),
                duration,
            })
        })
        .collect()
}

/// Silence from `from` for `length` written as rests, where every one is a
/// written value. A rest of [`Duration::Exact`] is what is left beside an
/// incomplete tuplet, and an edit does not write one; `None` there.
pub(super) fn written_rests(
    time: &TimeSignature,
    from: Beats,
    length: Beats,
) -> Option<Vec<Duration>> {
    let spelled = time.rests(from, length);
    spelled
        .iter()
        .all(|duration| !matches!(duration, Duration::Exact(_)))
        .then_some(spelled)
}

/// The dotted beat of a compound metre, which is what one is read in. Six
/// quarters are two dotted halves here, though they beam by quarters.
pub(super) fn compound_beat(time: &TimeSignature) -> Option<Beats> {
    (time.groups().len() == 1
        && time.beats().is_multiple_of(3)
        && (time.beats() > 3 || time.beat_type() >= 8))
        .then(|| Beats::new(3, i64::from(time.beat_type().max(1))))
}

/// How a chord is written over `length` from `position` in a bar: one value
/// where it fills the bar and has one, and otherwise the longest values that
/// leave the beats in sight. Unlike rests they may be dotted: a compound metre
/// is read in dotted beats, and elsewhere a dotted value stands where the value
/// twice its undotted one could. In an additive metre what does not fill the
/// bar is cut at each group, and each piece is spelled as in a bar of that group
/// alone. `None` where that takes a length no written value expresses, since a
/// note cannot be written as one.
pub(super) fn chord_spelling(
    position: Beats,
    length: Beats,
    time: &TimeSignature,
) -> Option<Vec<Duration>> {
    if position == Beats::default()
        && length == time.measure_length()
        && let Some(value) = filled_value(length, time)
    {
        return Some(vec![value]);
    }
    let zero = Beats::default();
    if let [_, _, ..] = time.groups() {
        let (mut spelled, mut start) = (Vec::new(), zero);
        for (index, &beats) in time.groups().iter().enumerate() {
            let end = start + Beats::new(beats.into(), time.beat_type().max(1).into());
            let from = position.max(start);
            // The last group takes what an overfull bar holds past it.
            let to = if index + 1 < time.groups().len() {
                (position + length).min(end)
            } else {
                position + length
            };
            if from < to {
                let group = TimeSignature::new(beats, time.beat_type());
                spelled.extend(chord_spelling(from - start, to - from, &group)?);
            }
            start = end;
        }
        return Some(spelled);
    }
    let compound = compound_beat(time);
    let two = Beats::from_integer(2);
    // A bar of three beats has no middle to show, so two of them are one value
    // from the second beat too.
    let unit = Beats::new(1, i64::from(time.beat_type().max(1)));
    let three = time.groups() == [3];
    let plain = |value: NoteValue, at: Beats| (at / value.whole_notes()).is_integer();
    let dotted = |value: NoteValue, at: Beats| (at / (value.whole_notes() * two)).is_integer();

    let mut spelled = Vec::new();
    let (mut at, mut left) = (position, length);
    while left > zero {
        let fits = |value: NoteValue, dots: u8| {
            let span = Duration::dotted(value, dots).whole_notes(time);
            if span > left {
                return false;
            }
            let Some(beat) = compound else {
                return if dots == 0 {
                    plain(value, at) || three && span == unit * two && (at / unit).is_integer()
                } else {
                    dotted(value, at)
                };
            };
            // How far into its beat this starts.
            let into = at - beat * (at / beat).floor();
            if span >= beat {
                // One, two or four whole beats, and not two from the second.
                return dots == 1 && (at / span).is_integer();
            }
            if into + span > beat {
                return false;
            }
            // Two thirds of a beat are one value from either end of it.
            let most = span * Beats::from_integer(3) == beat * two;
            if dots == 0 {
                plain(value, into) || most && into + span == beat
            } else {
                dotted(value, into)
            }
        };
        let duration = NoteValue::ALL
            .into_iter()
            .flat_map(|value| [(value, 1), (value, 0)])
            .find(|&(value, dots)| fits(value, dots))
            .map(|(value, dots)| Duration::dotted(value, dots))?;
        let span = duration.whole_notes(time);
        spelled.push(duration);
        at += span;
        left -= span;
    }
    Some(spelled)
}

/// Writes `held` as one event for each of `spelled` (a bar, a position in it
/// and a duration), in order. The first keeps what it had, ids included, and
/// what is read at a note's end (a fermata, breath mark, caesura, doit or
/// falloff) goes to the last. The others are new events: a chord's notes
/// keep their placement and head but not the accidental, and nothing tied to
/// the attack is repeated.
pub(super) fn pieces(
    held: &Event,
    spelled: Vec<(usize, Beats, Duration)>,
    mint: &mut Mint<impl Iterator<Item = Id>>,
) -> Vec<(usize, Beats, Event)> {
    let last = spelled.len() - 1;
    let fermata = held.fermata();
    spelled
        .into_iter()
        .enumerate()
        .map(|(index, (bar, position, duration))| {
            let mut piece = held.clone();
            match &mut piece {
                Event::Chord(chord) => chord.duration = duration,
                Event::Rest(rest) => rest.duration = duration,
            }
            *piece.fermata_mut() = if index == last { fermata } else { None };
            if let Event::Chord(chord) = &mut piece {
                chord.articulations.retain(|mark| {
                    if mark.ends_the_note() {
                        index == last
                    } else {
                        index == 0
                    }
                });
            }
            if index > 0 {
                match &mut piece {
                    Event::Chord(chord) => {
                        chord.id = Id::UNASSIGNED;
                        for note in &mut chord.notes {
                            note.id = Id::UNASSIGNED;
                            note.accidental = None;
                            note.accidental_parentheses = false;
                            note.fingering = None;
                        }
                        chord.beams.clear();
                        chord.lyrics.clear();
                        chord.graces.clear();
                        chord.arpeggio = None;
                        chord.ornament = None;
                    }
                    Event::Rest(rest) => rest.id = Id::UNASSIGNED,
                }
                piece.directions_mut().clear();
                *piece.clef_change_mut() = None;
                mint.adopt(&mut piece);
            }
            (bar, position, piece)
        })
        .collect()
}

/// One bar of the voice that a push runs through.
struct Stretch<'a> {
    measure: Id,
    events: &'a [Event],
    /// The start of each event, from the start of the bar.
    onsets: Vec<Beats>,
    time: TimeSignature,
    /// How long the events run; the silence after it up to `capacity` is
    /// unwritten.
    filled: Beats,
    /// What the bar holds for this voice: its room, see [`Session::room_in`],
    /// or what the voice runs to where that is more.
    capacity: Beats,
    /// Whether the bar is in free time, which takes in whatever reaches it and
    /// gives nothing back. Nothing of it is taken out, and it is the last bar
    /// of a push.
    free: bool,
    /// The events from `first` up to `end` are the ones the push takes out.
    first: usize,
    end: usize,
    /// The directions that stay at their place in the bar, each with where
    /// their event stood: all of an absorbed rest's, and a pushed event's
    /// chord names and marks for the whole score.
    spent: Vec<(Beats, Vec<Direction>)>,
}

impl Stretch<'_> {
    /// Where the event `at` ends.
    fn end_of(&self, at: usize) -> Beats {
        self.onsets.get(at + 1).copied().unwrap_or(self.filled)
    }
}

impl Session {
    /// The existing bar `index` of a staff as the voice `number` has it, which
    /// is silence where the bar lacks the voice. `previous` is the metre of the
    /// bar before, which holds where this one states none. `None` where the
    /// bar does not exist.
    fn stretch(
        &self,
        part: usize,
        staff: usize,
        index: usize,
        number: u8,
        previous: &TimeSignature,
    ) -> Option<Stretch<'_>> {
        let measure = self
            .score
            .parts
            .get(part)?
            .staves
            .get(staff)?
            .measures
            .get(index)?;
        let time = measure
            .attributes
            .time
            .clone()
            .unwrap_or_else(|| previous.clone());
        let free = matches!(time, TimeSignature::Free);
        let events = measure
            .voices
            .iter()
            .find(|voice| voice.number == number)
            .map_or(&[][..], |voice| &voice.events);
        let mut onsets = Vec::with_capacity(events.len());
        let mut before = Beats::default();
        for event in events {
            onsets.push(before);
            before += event.whole_notes(&time);
        }
        let filled = self.voice_run(events, index, &time);
        Some(Stretch {
            measure: measure.id,
            events,
            onsets,
            capacity: self.room_in(index, &time).max(filled),
            time,
            filled,
            free,
            first: 0,
            end: if free { 0 } else { events.len() },
            spent: Vec::new(),
        })
    }

    /// What putting `event` in at the landing takes in insert mode, as one
    /// batch; see [`Session::entry`].
    ///
    /// `event` carries the ids its notes are entered under, and `mint` names
    /// the rest of what the batch inserts: once any id is named ahead of
    /// time, every new thing in the batch has to be, or the ones left for
    /// apply time are minted the same numbers.
    ///
    /// What crosses a barline is split into tied pieces, which is what
    /// `Entry::entered` names for the entered event, piece by piece. A push
    /// that outlasts the staff appends bars to every staff of the score, which
    /// needs the staves to be of one length and none to end on a closing clef.
    /// A tuplet or tremolo pair the push meets is moved whole, so an entry
    /// inside one, or one that would leave it across a barline, is refused;
    /// [`Session::entry`] fills a tuplet without coming here. A bar in free
    /// time ends the push, which it takes in as extra length. A chord that
    /// cannot be spelled in written values where it is cut is refused too, and
    /// so is a plan that would write a rest no written value
    /// expresses, which an incomplete tuplet moved off its place leaves.
    /// Anything else answers `None`.
    pub(super) fn insertion(
        &self,
        spot: Spot,
        landing: &Landing,
        event: Event,
        mint: &mut Mint<impl Iterator<Item = Id>>,
    ) -> Option<Entry> {
        let onset = landing.onset;
        let zero = Beats::from_integer(0);
        let number = landing.at.number;

        let length = event.whole_notes(&landing.time);
        // A chord put in right before the first chord of an octave line was
        // given its pitch under the line, so the line starts on it.
        let chord = matches!(event, Event::Chord(_)).then(|| event.id());
        let restarted = |spanner: &Spanner, at_onset: &BTreeSet<Id>| {
            let line = matches!(spanner.kind, SpannerKind::OctaveLine { .. });
            chord
                .filter(|_| line && at_onset.contains(&spanner.from))
                .map(|from| Spanner { from, ..*spanner })
        };

        // Where the rewritten stretch starts: at the rest the onset is in,
        // or at the onset itself on a note.
        let (first, from) = landing.rest.unwrap_or((landing.first, onset));

        // A tuplet is not cut, and the notes of a block belong together, so
        // the onset cannot be one of them but the first.
        let at_voice = Voice {
            number,
            events: landing.events.to_vec(),
        };
        let in_block = |index: usize| {
            index > 0
                && landing.events.get(index).is_some_and(is_tuplet_member)
                && is_tuplet_member(&landing.events[index - 1])
                && !parts_blocks(&at_voice, index)
        };

        // Where the entry goes past the last event of its bar, a tie from that
        // event into the first of the next bar would jump the entered event.
        let ending: BTreeSet<Id> = landing
            .events
            .last()
            .map(|held| held.ids().into_iter().collect())
            .unwrap_or_default();
        let following: BTreeSet<Id> = self.score.parts[spot.part].staves[spot.staff]
            .measures
            .get(spot.measure + 1)
            .and_then(|measure| measure.voices.iter().find(|voice| voice.number == number))
            .and_then(|voice| voice.events.first())
            .map(|held| held.ids().into_iter().collect())
            .unwrap_or_default();
        // An exact onset at the end of a full voice names no rest, only the
        // place past the last event.
        let past_end =
            landing.rest.map_or(landing.first, |(index, _)| index) == landing.events.len();
        // The ties the entered event would stand between: into the event at
        // the onset from elsewhere, and past the end of the voice, from its
        // last event into the next bar's first.
        let jumps = |spanner: &Spanner, at_onset: &BTreeSet<Id>, past_end: bool| {
            spanner.kind == SpannerKind::Tie
                && ((at_onset.contains(&spanner.to) && !at_onset.contains(&spanner.from))
                    || (past_end
                        && ending.contains(&spanner.from)
                        && following.contains(&spanner.to)))
        };

        // A free bar has no length to fill, so nothing is pushed: the event
        // stands at the onset and the bar is that much longer. Nothing beams
        // by the metre there, so explicit beams stay; a group the event falls
        // in is split at it. Its rests absorb nothing, so one holding the
        // onset is cut there and both halves stay. Silence cannot be written past the end of the voice to
        // hold a place, so the event goes where the voice ends when the onset
        // is past it.
        if matches!(landing.time, TimeSignature::Free) {
            // Landing rounds a point past a voice that is a whole note or more
            // back onto its last event, since it reads the bar as a whole note
            // long; here the end of the voice is a place too.
            let onset = if landing.rest.is_none() {
                let before = as_length(spot.before);
                let wanted =
                    (before + spot.across as f64 * (as_length(spot.after) - before)).max(0.0);
                let mut nearest = (f64::INFINITY, landing.filled);
                for start in landing.onsets.iter().copied().chain([landing.filled]) {
                    let gap = (as_length(start) - wanted).abs();
                    if gap < nearest.0 {
                        nearest = (gap, start);
                    }
                }
                nearest.1
            } else {
                onset.min(landing.filled)
            };
            let (index, cut) = if onset == landing.filled {
                (landing.events.len(), false)
            } else if let Some(index) = landing.onsets.iter().position(|start| *start == onset) {
                (index, false)
            } else {
                let index = landing.onsets.iter().rposition(|start| *start < onset)?;
                if !is_plain_rest(&landing.events[index]) {
                    return None;
                }
                (index, true)
            };
            if !cut && in_block(index) {
                return None;
            }
            let time = &landing.time;
            let entered = match &event {
                Event::Chord(chord) => chord.notes.iter().map(|note| note.id).collect(),
                Event::Rest(rest) => vec![rest.id],
            };
            let mut placed: Vec<Event> = Vec::new();
            let mut after: BTreeSet<Id> = BTreeSet::new();
            let mut commands: Vec<Command> = Vec::new();
            if cut {
                let held = &landing.events[index];
                let spacer = is_spacer(held);
                let start = landing.onsets[index];
                let end = start + held.whole_notes(time);
                let mut durations = written_rests(time, start, onset - start)?.into_iter();
                // The part before the onset keeps everything the rest carried.
                let mut kept = held.clone();
                if let (Event::Rest(rest), Some(duration)) = (&mut kept, durations.next()) {
                    rest.duration = duration;
                }
                placed.push(kept);
                placed
                    .extend(durations.map(|duration| Event::Rest(silence_rest(spacer, duration))));
                placed.push(event);
                placed.extend(
                    written_rests(time, onset, end - onset)?
                        .into_iter()
                        .map(|duration| Event::Rest(silence_rest(spacer, duration))),
                );
                commands.push(Command::RemoveEvent { id: held.id() });
            } else {
                if let Some(held) = landing.events.get(index) {
                    after.extend(held.ids());
                }
                placed.push(event);
            }
            for held in &mut placed {
                if let (Some(duration), Event::Rest(rest)) =
                    (whole_rest_in_free_bar(held), &mut *held)
                {
                    rest.duration = duration;
                }
                mint.adopt(held);
            }
            let cut_away: BTreeSet<Id> = if cut {
                BTreeSet::from([landing.events[index].id()])
            } else {
                BTreeSet::new()
            };
            commands.extend(respell_whole_bar_rests(landing.events, &cut_away));
            // The bar keeps its written beams, so a group the event stands in
            // is split by it: what follows is a group of its own, and a part
            // left alone is no group.
            let tail = index + usize::from(cut);
            let standing: Vec<&Event> = landing.events[..index]
                .iter()
                .chain(&placed)
                .chain(&landing.events[tail..])
                .collect();
            let mut mended = mended_beams(&standing).into_iter();
            for (held, beams) in landing.events[..index].iter().zip(mended.by_ref()) {
                if let Some(beams) = beams {
                    commands.push(Command::SetBeams {
                        chord: held.id(),
                        beams,
                    });
                }
            }
            for (held, beams) in placed.iter_mut().zip(mended.by_ref()) {
                if let (Some(beams), Event::Chord(chord)) = (beams, held) {
                    chord.beams = beams;
                }
            }
            for (held, beams) in landing.events[tail..].iter().zip(mended) {
                if let Some(beams) = beams {
                    commands.push(Command::SetBeams {
                        chord: held.id(),
                        beams,
                    });
                }
            }
            commands.extend(
                self.score
                    .parts
                    .iter()
                    .flat_map(|part| &part.spanners)
                    .filter(|spanner| jumps(spanner, &after, index == landing.events.len()))
                    .map(|spanner| Command::RemoveSpanner { id: spanner.id }),
            );
            let lines: Vec<Spanner> = self
                .score
                .parts
                .iter()
                .flat_map(|part| &part.spanners)
                .filter_map(|spanner| restarted(spanner, &after))
                .collect();
            commands.extend(
                lines
                    .iter()
                    .map(|line| Command::RemoveSpanner { id: line.id }),
            );
            commands.extend(placed.into_iter().rev().map(|held| {
                Command::InsertEvent {
                    voice: landing.at,
                    after: index
                        .checked_sub(1)
                        .map(|before| landing.events[before].id()),
                    event: held,
                }
            }));
            commands.extend(
                lines
                    .into_iter()
                    .map(|spanner| Command::AddSpanner { spanner }),
            );
            return Some(Entry {
                onset,
                commands,
                entered,
            });
        }
        if in_block(first) {
            return None;
        }

        // Walk forward from the onset, bar by bar. A rest absorbs what it
        // can, and so does the silence at the end of a short bar; anything
        // else is carried along behind the entered event.
        let mut absorbed = zero;
        // What is carried, with its length where it stood and the block it is
        // a member of, if it is.
        let mut moved: Vec<(Event, Beats, Option<usize>)> = Vec::new();
        let mut blocks = 0;
        let mut bars: Vec<Stretch> = Vec::new();
        let existing = self
            .score
            .parts
            .get(spot.part)?
            .staves
            .get(spot.staff)?
            .measures
            .len();
        // Where the last rest absorbing the push ends, in the last bar, and
        // whether that rest was a spacer.
        let (until, spacer_left) = 'walk: loop {
            let index = spot.measure + bars.len();
            let mut bar = if bars.is_empty() {
                Stretch {
                    measure: landing.at.measure,
                    events: landing.events,
                    onsets: landing.onsets.clone(),
                    time: landing.time.clone(),
                    filled: landing.filled,
                    capacity: landing.room.max(landing.filled),
                    free: false,
                    first,
                    end: landing.events.len(),
                    spent: Vec::new(),
                }
            } else if index >= existing {
                // Past the last bar: a new one, which is silence for the
                // whole of its metre. It is named here, since the commands
                // that fill it refer to it.
                let time = bars[bars.len() - 1].time.clone();
                Stretch {
                    measure: mint.id(),
                    events: &[],
                    onsets: Vec::new(),
                    capacity: time.measure_length(),
                    time,
                    filled: zero,
                    free: false,
                    first: 0,
                    end: 0,
                    spent: Vec::new(),
                }
            } else {
                self.stretch(
                    spot.part,
                    spot.staff,
                    index,
                    number,
                    &bars[bars.len() - 1].time,
                )?
            };
            // A free bar is where the push stops: what has not been absorbed
            // by now goes in at its start.
            if bar.free {
                bars.push(bar);
                break 'walk (zero, false);
            }
            let voice = Voice {
                number,
                events: bar.events.to_vec(),
            };
            for at in bar.first..bar.events.len() {
                let held = &bar.events[at];
                // A rest holding the onset is cut there: what follows the
                // onset is a bare rest, and what precedes it stays as it was.
                let cut = bars.is_empty()
                    && at == first
                    && landing.rest.is_some()
                    && onset > bar.onsets[at];
                if !cut && !is_absorbable(held) {
                    // A run of members is one block, however many tuplets it
                    // holds; it ends where the bar's next non-member does.
                    let block = is_tuplet_member(held).then(|| {
                        if at == bar.first
                            || !is_tuplet_member(&bar.events[at - 1])
                            || parts_blocks(&voice, at)
                        {
                            blocks += 1;
                        }
                        blocks
                    });
                    let (stays, travels) = parted(held.directions());
                    let mut pushed = held.clone();
                    *pushed.directions_mut() = travels;
                    bar.spent.push((bar.onsets[at], stays));
                    moved.push((pushed, bar.end_of(at) - bar.onsets[at], block));
                    continue;
                }
                let start = if cut { onset } else { bar.onsets[at] };
                let span = bar.end_of(at) - start;
                let directions = if cut {
                    Vec::new()
                } else {
                    held.directions().to_vec()
                };
                bar.spent.push((start, directions));
                if absorbed + span >= length {
                    bar.end = at + 1;
                    let left = (start + span, is_spacer(held));
                    bars.push(bar);
                    break 'walk left;
                }
                absorbed += span;
            }

            // The silence nobody wrote down, at the end of the bar.
            let start = if bars.is_empty() {
                bar.filled.max(onset)
            } else {
                bar.filled
            };
            if start < bar.capacity {
                let span = bar.capacity - start;
                if absorbed + span >= length {
                    let left = (bar.capacity, false);
                    bars.push(bar);
                    break 'walk left;
                }
                absorbed += span;
            }
            bars.push(bar);
        };

        // The bars the push ran past the end of the staff into. Every staff
        // gets them, so they have to line up, and a clef closing the last bar
        // has no command to move it into the new one.
        let appended = bars.len().saturating_sub(existing - spot.measure);
        if appended > 0
            && self
                .score
                .parts
                .iter()
                .flat_map(|part| &part.staves)
                .any(|staff| {
                    staff.measures.len() != existing
                        || staff
                            .measures
                            .last()
                            .is_some_and(|last| last.closing_clef.is_some())
                })
        {
            return None;
        }

        // The stretch, as it is written afterwards, each with how long it
        // runs.
        let time = &landing.time;
        let mut standing: Vec<(Event, Beats, Option<usize>)> = Vec::new();
        if onset > from {
            let mut durations = written_rests(time, from, onset - from)?.into_iter();
            let mut spacer = false;
            if let Some(cut) = landing.events.get(first) {
                // The rest that was cut keeps everything it carried.
                let mut kept = cut.clone();
                spacer = is_spacer(cut);
                if let (Event::Rest(rest), Some(duration)) = (&mut kept, durations.next()) {
                    rest.duration = duration;
                }
                standing.push((kept, zero, None));
            }
            standing.extend(
                durations.map(|duration| (Event::Rest(silence_rest(spacer, duration)), zero, None)),
            );
            for (held, span, _) in &mut standing {
                *span = held.whole_notes(time);
            }
        }
        let entered_at = standing.len();
        standing.push((event, length, None));
        standing.extend(moved);
        for (held, _, _) in &mut standing {
            mint.adopt(held);
        }

        // Lay the stretch out from where it starts, each bar filled to what
        // it holds. What does not end where its bar does is written as a
        // piece in each bar it runs through.
        let last = bars.len() - 1;
        let mut laid: Vec<Vec<(Beats, Event)>> = bars.iter().map(|_| Vec::new()).collect();
        // The bars that take in a chord from before the entry.
        let mut pushed: BTreeSet<usize> = BTreeSet::new();
        let mut entered: Vec<Id> = Vec::new();
        // Where each note and chord that was split ends up, for the curves
        // that have to leave from the last piece, and the notes that the
        // pieces of a chord are tied across.
        let mut last_piece: BTreeMap<Id, Id> = BTreeMap::new();
        let mut ties: Vec<(Id, Id)> = Vec::new();
        // The bar each block began in, since it cannot be cut by a barline
        // between its members any more than through one.
        let mut block_bars: BTreeMap<usize, usize> = BTreeMap::new();
        // An onset where the first bar ends is the start of the next one, and
        // leaves the first as it was.
        let skipped = usize::from(from == bars[0].capacity && last > 0);
        let (mut at, mut position) = if skipped > 0 {
            (skipped, zero)
        } else {
            (0, from)
        };
        // Where in its bar the entered event comes to stand.
        let mut stands = onset;
        for (index, (held, span, block)) in standing.into_iter().enumerate() {
            let mut shares: Vec<(usize, Beats, Beats)> = Vec::new();
            let mut left = span;
            loop {
                // A free bar has room for whatever is put in it.
                let room = if bars[at].free {
                    left
                } else {
                    bars[at].capacity - position
                };
                if room <= zero && left > zero {
                    return None;
                }
                let share = left.min(room);
                shares.push((at, position, share));
                left -= share;
                position += share;
                if position == bars[at].capacity && at < last && !bars[at].free {
                    at += 1;
                    position = zero;
                }
                if left <= zero {
                    break;
                }
            }

            if let Some(block) = block
                && *block_bars.entry(block).or_insert(shares[0].0) != shares[0].0
            {
                return None;
            }

            // `Measure` is the length of the bar that holds it, so a moved
            // one is spelled for where it lands. Anything else keeps its
            // duration unless it is cut at a barline.
            let measure_rest =
                matches!(&held, Event::Rest(rest) if rest.duration == Duration::Measure);
            let written = if shares.len() > 1 || measure_rest {
                // The ratio and the bracket cannot be cut across bars.
                if is_tuplet_member(&held) {
                    return None;
                }
                let mut spelled = Vec::new();
                for &(bar, start, share) in &shares {
                    let time = &bars[bar].time;
                    let durations = match &held {
                        Event::Rest(_) => written_rests(time, start, share)?,
                        Event::Chord(_) => chord_spelling(start, share, time)?,
                    };
                    let mut start = start;
                    for duration in durations {
                        spelled.push((bar, start, duration));
                        start += duration.whole_notes(time);
                    }
                }
                let written = pieces(&held, spelled, mint);
                if let (Event::Chord(first), Some((_, _, Event::Chord(final_piece)))) =
                    (&held, written.last())
                {
                    last_piece.insert(first.id, final_piece.id);
                    for (note, ending) in first.notes.iter().zip(&final_piece.notes) {
                        last_piece.insert(note.id, ending.id);
                    }
                    for pair in written.windows(2) {
                        if let [(_, _, Event::Chord(before)), (_, _, Event::Chord(after))] = pair {
                            ties.extend(
                                before
                                    .notes
                                    .iter()
                                    .zip(&after.notes)
                                    .map(|(source, target)| (source.id, target.id)),
                            );
                        }
                    }
                }
                written
            } else {
                vec![(shares[0].0, shares[0].1, held)]
            };
            for (bar, start, mut piece) in written {
                if index > entered_at && matches!(piece, Event::Chord(_)) {
                    pushed.insert(bar);
                }
                // Explicit beaming does not survive a rhythmic shift, except in
                // a free bar, where nothing would beam the chord again.
                if index > entered_at
                    && !bars[bar].free
                    && let Event::Chord(chord) = &mut piece
                {
                    chord.beams.clear();
                }
                if index == entered_at {
                    if entered.is_empty() {
                        stands = start;
                    }
                    entered.extend(match &piece {
                        Event::Chord(chord) => chord.notes.iter().map(|note| note.id).collect(),
                        Event::Rest(rest) => vec![rest.id],
                    });
                }
                laid[bar].push((start, piece));
            }
        }

        // What is left of the rest that absorbed the last of the push is
        // whatever the other content leaves of the last bar's stretch, so the
        // bars come out exactly as long as what they held. A free bar that
        // ends the push is as long as what it was given and has no rest left.
        if at != last || (!bars[last].free && position > until) {
            return None;
        }
        if !bars[last].free {
            let time_last = &bars[last].time;
            for duration in written_rests(time_last, position, until - position)? {
                let mut rest = Event::Rest(silence_rest(spacer_left, duration));
                mint.adopt(&mut rest);
                let span = rest.whole_notes(time_last);
                laid[last].push((position, rest));
                position += span;
            }
        }

        // A direction keeps the bar position it was written at, on whatever
        // now stands there. They go in back to front so that those of
        // earlier events end up first.
        for (bar, laid) in bars.iter().zip(&mut laid) {
            for (was, directions) in bar.spent.iter().rev() {
                if directions.is_empty() {
                    continue;
                }
                let target = laid.iter().rposition(|(start, _)| start <= was)?;
                let mut merged = rehomed(directions.clone(), *was, laid[target].0);
                merged.extend(laid[target].1.directions().to_vec());
                *laid[target].1.directions_mut() = merged;
            }
        }

        // What goes into the appended bars is inserted with them, in one piece
        // for each bar.
        let added = laid.split_off(bars.len() - appended);

        // A free bar that ends the push keeps its own events beside what it
        // takes in.
        let mut respelled: Vec<Command> = Vec::new();
        if bars[last].free && last < laid.len() && !laid[last].is_empty() {
            for (_, held) in &mut laid[last] {
                if let (Some(duration), Event::Rest(rest)) =
                    (whole_rest_in_free_bar(held), &mut *held)
                {
                    rest.duration = duration;
                }
            }
            respelled = respell_whole_bar_rests(bars[last].events, &BTreeSet::new());

            // The bar keeps its written beams, so a pushed chord arrives with
            // the marker of the group it left, and the bar's own first group
            // may now follow one that has no start.
            let standing: Vec<&Event> = laid[last]
                .iter()
                .map(|(_, held)| held)
                .chain(bars[last].events)
                .collect();
            let mut mended = mended_beams(&standing).into_iter();
            for ((_, held), beams) in laid[last].iter_mut().zip(mended.by_ref()) {
                if let (Some(beams), Event::Chord(chord)) = (beams, held) {
                    chord.beams = beams;
                }
            }
            for (held, beams) in bars[last].events.iter().zip(mended) {
                if let Some(beams) = beams {
                    respelled.push(Command::SetBeams {
                        chord: held.id(),
                        beams,
                    });
                }
            }
        }

        // A curve with an end on an event that is taken out has to go before
        // it, and comes back after the event is in again. A tie that would now
        // jump over the entered event does not come back; see `jumps`.
        let removed: BTreeSet<Id> = bars
            .iter()
            .flat_map(|bar| &bar.events[bar.first..bar.end])
            .flat_map(Event::ids)
            .collect();
        let at_onset: BTreeSet<Id> = match landing.rest {
            Some(_) => BTreeSet::new(),
            None => landing
                .events
                .get(first)
                .into_iter()
                .flat_map(Event::ids)
                .collect(),
        };
        let curves: Vec<Spanner> = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .filter(|spanner| {
                removed.contains(&spanner.from)
                    || removed.contains(&spanner.to)
                    || jumps(spanner, &at_onset, past_end)
            })
            .copied()
            .collect();

        // Where the entry only took the place of rests no chord has moved, so the
        // written beams still stand and the new chord goes in among them.
        let mut rebeamed = Vec::new();
        for (at, (bar, laid)) in bars.iter().zip(&mut laid).enumerate() {
            if bar.free || pushed.contains(&at) || at < skipped {
                continue;
            }
            let mut standing: Vec<Event> = bar.events[..bar.first].to_vec();
            standing.extend(laid.iter().map(|(_, held)| held.clone()));
            standing.extend_from_slice(&bar.events[bar.end..]);
            let fresh: Vec<usize> = (bar.first..bar.first + laid.len())
                .filter(|&index| matches!(standing[index], Event::Chord(_)))
                .collect();
            for (index, beams) in rejoined_beams(&bar.time, bar.events, &mut standing, &fresh) {
                rebeamed.push(Command::SetBeams {
                    chord: standing[index].id(),
                    beams,
                });
            }
            for ((_, held), rejoined) in laid.iter_mut().zip(&standing[bar.first..]) {
                if let (Event::Chord(held), Event::Chord(rejoined)) = (held, rejoined) {
                    held.beams.clone_from(&rejoined.beams);
                }
            }
        }

        let mut commands: Vec<Command> = curves
            .iter()
            .map(|spanner| Command::RemoveSpanner { id: spanner.id })
            .collect();
        commands.extend(rebeamed);
        // A free bar that ends the push keeps its beams: its own events do not
        // move relative to each other, and nothing beams by the metre there.
        // Only the markers the pushed chords break are mended, above.
        commands.extend(
            bars.iter()
                .enumerate()
                .skip(skipped)
                .filter(|(at, bar)| !bar.free && pushed.contains(at))
                .flat_map(|(_, bar)| {
                    bar.events[..bar.first]
                        .iter()
                        .chain(&bar.events[bar.end..])
                        .filter_map(|held| match held {
                            Event::Chord(chord) if !chord.beams.is_empty() => {
                                Some(Command::SetBeams {
                                    chord: chord.id,
                                    beams: Vec::new(),
                                })
                            }
                            _ => None,
                        })
                }),
        );
        commands.extend(
            bars.iter()
                .flat_map(|bar| &bar.events[bar.first..bar.end])
                .map(|held| Command::RemoveEvent { id: held.id() }),
        );
        // The model puts a bar at one index of every staff, so each appended
        // bar is a command of its own. Each is built in full, since it names
        // what it holds, and the new barline is one the old last bar gives up.
        let mut barlines: Vec<Command> = Vec::new();
        for (step, (bar, content)) in bars[bars.len() - appended..].iter().zip(added).enumerate() {
            let mut content: Vec<Event> = content.into_iter().map(|(_, held)| held).collect();
            let mut measures: Vec<Vec<Measure>> = Vec::new();
            for (part_index, part) in self.score.parts.iter().enumerate() {
                let mut staves = Vec::new();
                for (staff_index, staff) in part.staves.iter().enumerate() {
                    let last = &staff.measures[existing - 1];
                    let edited = (part_index, staff_index) == (spot.part, spot.staff);
                    let mut measure = Measure::new(last.number + step as u32 + 1);
                    measure.id = if edited { bar.measure } else { mint.id() };
                    if step + 1 == appended && last.right_barline == Barline::Final {
                        measure.right_barline = Barline::Final;
                        barlines.push(Command::SetRightBarline {
                            measure: last.id,
                            barline: Barline::Regular,
                        });
                    }
                    // The voice that was entered into holds what was laid out;
                    // voice 1 is otherwise the whole bar's rest.
                    if !edited || number != 1 {
                        let mut whole = Event::Rest(Rest::new(Duration::Measure));
                        mint.adopt(&mut whole);
                        measure.voices.push(Voice {
                            number: 1,
                            events: vec![whole],
                        });
                    }
                    if edited {
                        measure.voices.push(Voice {
                            number,
                            events: std::mem::take(&mut content),
                        });
                    }
                    staves.push(measure);
                }
                measures.push(staves);
            }
            commands.push(Command::InsertMeasure {
                at: existing + step,
                measures,
            });
        }
        // They share one `after` in a bar and so go in backwards, each
        // landing in front of the one before it. In the bars after the first
        // the stretch starts at the front.
        for (bar, laid) in bars.iter().zip(laid) {
            let anchor = bar.first.checked_sub(1).map(|index| bar.events[index].id());
            commands.extend(
                laid.into_iter()
                    .rev()
                    .map(|(_, held)| Command::InsertEvent {
                        voice: VoiceRef {
                            measure: bar.measure,
                            number,
                        },
                        after: anchor,
                        event: held,
                    }),
            );
        }
        commands.extend(barlines);
        commands.extend(respelled);
        // A curve leaving a chord that was split leaves from its last piece,
        // and a line over chords ends there too. One entering it, or a slur,
        // stays on the first.
        commands.extend(
            curves
                .into_iter()
                .filter(|spanner| !jumps(spanner, &at_onset, past_end))
                .map(|mut spanner| {
                    match spanner.kind {
                        SpannerKind::Tie | SpannerKind::Glissando { .. } => {
                            spanner.from = *last_piece.get(&spanner.from).unwrap_or(&spanner.from);
                        }
                        SpannerKind::OctaveLine { .. } | SpannerKind::TrillLine => {
                            spanner.to = *last_piece.get(&spanner.to).unwrap_or(&spanner.to);
                        }
                        SpannerKind::Slur => {}
                    }
                    let spanner = restarted(&spanner, &at_onset).unwrap_or(spanner);
                    Command::AddSpanner { spanner }
                }),
        );
        commands.extend(ties.into_iter().map(|(from, to)| Command::AddSpanner {
            spanner: Spanner {
                id: mint.id(),
                ..Spanner::new(SpannerKind::Tie, from, to)
            },
        }));
        Some(Entry {
            onset: stands,
            commands,
            entered,
        })
    }
}
