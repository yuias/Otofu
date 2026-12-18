use std::collections::HashMap;

use otofu_model::{
    Beats, Clef, ClefShape, Event, Id, Note, NotePlacement, NoteheadShape, Score, SpannerKind,
    Step, TimeSignature,
};

use crate::order::ticks;
use crate::sounds::drum_key;
use crate::{Key, PPQ, PlayedBar, PlayedNote, Tick};

const VELOCITY: u8 = 80;

/// What one grace chord lasts, at most: a 32nd note.
const GRACE: Tick = PPQ / 8;

/// A sounding note of one played bar, as it is before ties join notes.
struct Sounding {
    note: PlayedNote,
    bar: usize,
    /// Joined to the note that a tie leads from.
    joined: bool,
}

/// A note of one measure, counted from the measure's start; the same for every
/// time the measure is played.
struct Written {
    id: Id,
    part: usize,
    staff: usize,
    key: Key,
    from: Tick,
    to: Tick,
}

/// The notes of the bars, sorted by start.
pub(crate) fn played_notes(score: &Score, bars: &[PlayedBar]) -> Vec<PlayedNote> {
    let mut passes: Vec<Vec<usize>> = vec![Vec::new(); score.measure_count()];
    for (index, bar) in bars.iter().enumerate() {
        passes[bar.measure].push(index);
    }

    let mut sounding = Vec::new();
    for (part_index, part) in score.parts.iter().enumerate() {
        // A drum key off the table is looked up by the part's name, which is
        // too slow to repeat for every note of a drum part.
        let mut drums: HashMap<(Option<(Step, i8)>, NoteheadShape), u8> = HashMap::new();
        let mut key_of = |note: &Note, clef: Clef| {
            let mut drum = |position: Option<(Step, i8)>| {
                let key = *drums
                    .entry((position, note.head))
                    .or_insert_with(|| drum_key(score, part_index, position, note.head));
                Some(Key::Drum(key))
            };
            match note.placement {
                NotePlacement::Unpitched { display } => drum(display),
                // The staff position of a pitched note, which is what the
                // drum is on, read as in a treble clef like an unpitched one.
                NotePlacement::Pitched(pitch) if clef.shape == ClefShape::Percussion => {
                    let diatonic = pitch.diatonic_position() - clef.bottom_line_position()
                        + Clef::TREBLE.bottom_line_position();
                    drum(
                        i8::try_from(diatonic.div_euclid(7))
                            .ok()
                            .map(|octave| (Step::from_diatonic_index(diatonic), octave)),
                    )
                }
                NotePlacement::Pitched(pitch) => u8::try_from(part.sounding(pitch))
                    .ok()
                    .filter(|key| *key <= 127)
                    .map(Key::Pitch),
            }
        };

        for (staff_index, staff) in part.staves.iter().enumerate() {
            let fallback = TimeSignature::new(4, 4);
            let mut time = &fallback;
            let mut clef = Clef::TREBLE;
            for (measure_index, measure) in staff.measures.iter().enumerate() {
                if let Some(stated) = &measure.attributes.time {
                    time = stated;
                }
                if let Some(stated) = measure.attributes.clef {
                    clef = stated;
                }
                // A change in the bar is still in force in the next one.
                let entering = clef;
                let changes = measure.clef_changes(time);
                if let Some((_, last)) = changes.last() {
                    clef = *last;
                }
                // Measures nobody plays still carry the clef and metre on.
                if passes[measure_index].is_empty() {
                    continue;
                }

                let mut written = Vec::new();
                for voice in &measure.voices {
                    let mut onset = Beats::default();
                    for event in &voice.events {
                        let end = onset + event.whole_notes(time);
                        let from = ticks(onset);
                        let to = ticks(end);
                        if let Event::Chord(chord) = event
                            && (!chord.cue || chord.cue_sounds)
                            && from < to
                        {
                            let clef = changes
                                .iter()
                                .rev()
                                .find(|(at, _)| *at <= onset)
                                .map_or(entering, |(_, clef)| *clef);
                            // Graces take at most the first half of the note, on
                            // the beat; one too short to give each a tick has none.
                            let count = chord.graces.len() as Tick;
                            let each = ((to - from) / 2)
                                .checked_div(count)
                                .map_or(0, |each| each.min(GRACE));
                            let mut main = from;
                            for (nth, grace) in chord.graces.iter().enumerate() {
                                if each == 0 {
                                    break;
                                }
                                let start = from + nth as Tick * each;
                                main = start + each;
                                for note in &grace.notes {
                                    if let Some(key) = key_of(note, clef) {
                                        written.push(Written {
                                            id: note.id,
                                            part: part_index,
                                            staff: staff_index,
                                            key,
                                            from: start,
                                            to: main,
                                        });
                                    }
                                }
                            }
                            for note in &chord.notes {
                                if let Some(key) = key_of(note, clef) {
                                    written.push(Written {
                                        id: note.id,
                                        part: part_index,
                                        staff: staff_index,
                                        key,
                                        from: main,
                                        to,
                                    });
                                }
                            }
                        }
                        onset = end;
                    }
                }

                for &bar in &passes[measure_index] {
                    let start = bars[bar].start;
                    sounding.extend(written.iter().map(|note| Sounding {
                        note: PlayedNote {
                            id: note.id,
                            part: note.part,
                            staff: note.staff,
                            key: note.key,
                            velocity: VELOCITY,
                            start: start.saturating_add(note.from),
                            length: note.to - note.from,
                        },
                        bar,
                        joined: false,
                    }));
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
        .map(|sounding| sounding.note)
        .collect()
}

/// A note that a tie leads to adds its length to the note it comes from, when
/// that one sounds in the same or the previous played bar; otherwise it sounds
/// on its own. A chain is joined into its first note.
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
        let (id, bar, start, key) = {
            let found = &sounding[index];
            (found.note.id, found.bar, found.note.start, found.note.key)
        };
        let Some(&from) = from_of.get(&id) else {
            continue;
        };
        let source = [Some(bar), bar.checked_sub(1)]
            .into_iter()
            .flatten()
            .filter_map(|bar| at.get(&(from, bar)).copied())
            .find(|&source| {
                sounding[source].note.start < start && sounding[source].note.key == key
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
