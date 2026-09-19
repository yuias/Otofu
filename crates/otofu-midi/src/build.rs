//! Turning grouped, laid-out notes into a [`Score`], one staff at a time.

use std::collections::HashSet;

use otofu_model::{
    Chord, Clef, Event, Id, Key, Measure, MeasureAttributes, Note, Part, Pitch, Rest, Score,
    Spanner, SpannerKind, Staff, TimeSignature, Voice,
};
use otofu_quantise::{MetreMap, NoteAt, Performed, Quantised};

use crate::group::{self, Source};
use crate::parse::{NoteEvent, Parsed};
use crate::{ImportOptions, KeyChoice, MidiError, TimeChoice, metre};

/// A staff's ties still to be resolved into ids, addressed by where they sit:
/// (part index, staff index, ties within that staff).
type PendingTies = Vec<(usize, usize, Vec<(NoteAt, NoteAt)>)>;

pub(crate) fn build(parsed: Parsed, options: &ImportOptions) -> Result<Score, MidiError> {
    if parsed.notes.is_empty() {
        return Err(MidiError::NoNotes);
    }

    let base_metre = match &options.time {
        TimeChoice::Set(time) => MetreMap::constant(time.clone()),
        TimeChoice::UseTheFiles => metre::place_time_signatures(&parsed.time_signatures),
    };
    let key_changes = match &options.key {
        KeyChoice::Set(key) => vec![(0usize, key.clone())],
        KeyChoice::UseTheFiles => metre::place_key_signatures(&parsed.key_signatures, &base_metre),
    };

    let sources = group::group(&parsed, options.layout);

    // Every staff is quantised twice: once against the file's own metre to
    // learn how many measures it reaches, and again once every staff's
    // length is known, so the shortest staff still pads out to the longest
    // — otherwise two staves of one grand staff, or two parts, could end
    // with a different number of bars.
    let mut longest = 0usize;
    for source in &sources {
        for notes in &source.staves {
            let quantised =
                otofu_quantise::quantise(&base_metre, performed(notes), &options.quantisation)?;
            longest = longest.max(quantised.measures.len());
        }
    }
    let metre = base_metre.with_measures(longest);

    let mut score = Score::new();
    // (part index, staff index, ties) — resolved once every part has an id
    // to name its notes by.
    let mut pending_ties: PendingTies = Vec::new();

    for source in sources {
        let Source {
            name,
            staves,
            clefs,
        } = source;
        let part_index = score.parts.len();
        let mut part = Part {
            source_id: format!("P{}", part_index + 1),
            name,
            ..Part::default()
        };
        for (notes, clef) in staves.into_iter().zip(clefs) {
            let quantised =
                otofu_quantise::quantise(&metre, performed(&notes), &options.quantisation)?;
            let (staff, ties) = build_staff(quantised, clef, &key_changes);
            pending_ties.push((part_index, part.staves.len(), ties));
            part.staves.push(staff);
        }
        score.parts.push(part);
    }

    score.assign_ids();
    // A tied-to note names the note it continues from, so the accidental
    // pass below knows which notes inherit their pitch rather than restate
    // it.
    let mut tied_continuations: HashSet<Id> = HashSet::new();
    for (part_index, staff_index, ties) in pending_ties {
        for (from, to) in ties {
            let from = note_id(&score, part_index, staff_index, from);
            let to = note_id(&score, part_index, staff_index, to);
            tied_continuations.insert(to);
            score.parts[part_index]
                .spanners
                .push(Spanner::new(SpannerKind::Tie, from, to));
        }
    }
    for part in &mut score.parts {
        for staff in &mut part.staves {
            staff.write_accidentals(&tied_continuations);
        }
    }
    score.assign_ids();

    Ok(score)
}

fn performed(notes: &[NoteEvent]) -> Vec<Performed<u8>> {
    notes
        .iter()
        .map(|note| Performed {
            onset: note.onset,
            length: note.length,
            payload: note.key,
        })
        .collect()
}

/// Turns one staff's quantised output into a [`Staff`], spelling each note
/// under the key in force at its measure. Hands back the ties still to be
/// resolved into ids, addressed by [`NoteAt`] — the same indices this
/// staff's own measures were just built with, so they resolve against it
/// directly.
fn build_staff(
    quantised: Quantised<u8>,
    clef: Clef,
    key_changes: &[(usize, Key)],
) -> (Staff, Vec<(NoteAt, NoteAt)>) {
    let mut measures = Vec::with_capacity(quantised.measures.len());
    let mut previous_time: Option<TimeSignature> = None;
    let mut previous_key: Option<Key> = None;

    for (index, written) in quantised.measures.into_iter().enumerate() {
        let key = metre::key_at(key_changes, index);
        let time_changed = previous_time.as_ref() != Some(&written.time);
        let key_changed = previous_key.as_ref() != Some(&key);

        let mut measure = Measure::new((index + 1) as u32);
        measure.attributes = MeasureAttributes {
            clef: (index == 0).then_some(clef),
            time: time_changed.then(|| written.time.clone()),
            key: key_changed.then(|| key.clone()),
        };
        previous_time = Some(written.time.clone());
        previous_key = Some(key.clone());

        let mut voice = Voice::new(1);
        for event in written.events {
            voice.events.push(if event.notes.is_empty() {
                Event::Rest(Rest {
                    tuplet_start: event.tuplet_start,
                    tuplet_stop: event.tuplet_stop,
                    ..Rest::new(event.duration)
                })
            } else {
                let notes: Vec<Note> = event
                    .notes
                    .iter()
                    .map(|&midi| Note::new(Pitch::from_midi(midi, &key)))
                    .collect();
                Event::Chord(Chord {
                    notes,
                    tuplet_start: event.tuplet_start,
                    tuplet_stop: event.tuplet_stop,
                    ..Chord::single(Pitch::from_midi(event.notes[0], &key), event.duration)
                })
            });
        }
        measure.voices.push(voice);
        measures.push(measure);
    }

    (Staff::new(measures), quantised.ties)
}

/// The id of the note a [`NoteAt`] names, once the score it sits in has ids.
fn note_id(score: &Score, part: usize, staff: usize, at: NoteAt) -> Id {
    match &score.parts[part].staves[staff].measures[at.measure].voices[0].events[at.event] {
        Event::Chord(chord) => chord.notes[at.note].id,
        Event::Rest(_) => unreachable!("a tie names a note, and a rest holds none"),
    }
}
