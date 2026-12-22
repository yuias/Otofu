//! Turning grouped, laid-out notes into a [`Score`], one staff at a time.

use std::collections::HashSet;

use otofu_model::{
    Chord, Clef, Event, Grace, Id, Key, Measure, MeasureAttributes, Note, NotePlacement, NoteValue,
    Part, Pitch, Rest, Score, Spanner, SpannerKind, Staff, StemDirection, Step, TimeSignature,
    Transpose, Voice,
};
use otofu_quantise::{MetreMap, NoteAt, Performed, Quantised};

use crate::group::{self, Source};
use crate::parse::{NoteEvent, Parsed};
use crate::{ImportOptions, KeyChoice, MidiError, infer, metre, percussion};

/// A staff's ties still to be resolved into ids, addressed by where they sit:
/// (part index, staff index, ties within that staff, each tagged with the
/// voice it lies in — a tie never crosses voices).
type PendingTies = Vec<(usize, usize, Vec<(u8, NoteAt, NoteAt)>)>;

pub(crate) fn build(parsed: Parsed, options: &ImportOptions) -> Result<Score, MidiError> {
    if parsed.notes.is_empty() {
        return Err(MidiError::NoNotes);
    }

    let base_metre = metre::base_metre(&options.time, &parsed);
    let key_changes = match &options.key {
        KeyChoice::Set(key) => vec![(0usize, key.clone())],
        KeyChoice::UseTheFiles => metre::place_key_signatures(&parsed.key_signatures, &base_metre),
        KeyChoice::InferFromTheFile => {
            infer::infer(&parsed, &base_metre, &options.percussion.channels)
        }
    };

    let sources = group::group(
        &parsed,
        &options.layout,
        &options.percussion,
        &options.quantisation,
    )?;

    // Every staff is quantised twice: once against the file's own metre to
    // learn how many measures it reaches, and again once every staff's
    // length is known, so the shortest staff still pads out to the longest
    // — otherwise two staves of one grand staff, or two parts, could end
    // with a different number of bars.
    let mut longest = 0usize;
    for source in &sources {
        for notes in &source.staves {
            let quantised =
                quantise_staff(&base_metre, notes, &options.quantisation, source.percussion)?;
            let measures = quantised.iter().map(|voice| voice.measures.len()).max();
            longest = longest.max(measures.unwrap_or(0));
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
            percussion: is_percussion,
            transpose,
        } = source;
        let part_index = score.parts.len();
        let mut part = Part {
            source_id: format!("P{}", part_index + 1),
            name,
            transpose,
            ..Part::default()
        };
        // The part's own written key follows its transposition; a
        // percussion staff carries no key at all regardless.
        let part_key_changes = match transpose {
            Some(transpose) => written_key_changes(&key_changes, transpose),
            None => key_changes.clone(),
        };
        for (notes, clef) in staves.into_iter().zip(clefs) {
            let quantised = quantise_staff(&metre, &notes, &options.quantisation, is_percussion)?;
            let (staff, ties) = build_staff(quantised, clef, &part_key_changes, is_percussion);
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
        for (voice_number, from, to) in ties {
            let from = note_id(&score, part_index, staff_index, voice_number, from);
            let to = note_id(&score, part_index, staff_index, voice_number, to);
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

/// Quantises one staff's notes, ranking simultaneous notes by pitch height —
/// or, on a percussion staff, by the height its drum table displays them at,
/// so a cymbal outranks a bass drum the way a higher pitch would elsewhere.
fn quantise_staff(
    metre: &MetreMap,
    notes: &[NoteEvent],
    settings: &otofu_quantise::Settings,
    percussion: bool,
) -> Result<Vec<Quantised<u8>>, otofu_quantise::QuantiseError> {
    if percussion {
        otofu_quantise::quantise_voiced(metre, performed(notes), settings, |&key| {
            percussion::rank(key)
        })
    } else {
        otofu_quantise::quantise_voiced(metre, performed(notes), settings, |&key| i32::from(key))
    }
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

/// Shifts a concert-pitch key list to what a transposed part writes:
/// `Key::Fifths(f)` becomes `Fifths(wrap(f - fold(chromatic * 7)))`, the
/// circle-of-fifths distance a chromatic shift moves the signature by,
/// wrapped back into `-7..=7` (8 becomes -4, A-flat major) rather than
/// clamped, since a clamp would misspell every key past the wrap point as a
/// signature with a wrong number of accidentals instead of its true
/// enharmonic twin. `Key::Custom` names no fifths of its own, so it is left
/// as the concert pitch wrote it.
fn written_key_changes(key_changes: &[(usize, Key)], transpose: Transpose) -> Vec<(usize, Key)> {
    let shift = infer::fold(i32::from(transpose.chromatic) * 7);
    key_changes
        .iter()
        .map(|(measure, key)| {
            let written = match key {
                Key::Fifths(fifths) => {
                    let shifted = i32::from(*fifths) - i32::from(shift);
                    Key::Fifths(wrap_fifths(shifted))
                }
                Key::Custom(_) => key.clone(),
            };
            (*measure, written)
        })
        .collect()
}

/// Wraps a circle-of-fifths distance into `-7..=7`: `s > 7 -> s - 12`,
/// `s < -7 -> s + 12`. Unlike [`infer::fold`] (which folds into `-5..=6` to
/// pick a sharp spelling over its flat mirror), a written key signature may
/// legitimately reach 7 sharps or 7 flats, so only the overflow past that
/// range wraps.
fn wrap_fifths(s: i32) -> i8 {
    let wrapped = if s > 7 {
        s - 12
    } else if s < -7 {
        s + 12
    } else {
        s
    };
    wrapped as i8
}

/// Turns one staff's quantised output — one voice, or two when Include Voice
/// Two split the performance — into a [`Staff`], spelling each note under the
/// key in force at its measure. Hands back the ties still to be resolved into
/// ids, each tagged with its voice and addressed by [`NoteAt`] — the same
/// indices this staff's own measures were just built with, so they resolve
/// against it directly.
fn build_staff(
    quantised: Vec<Quantised<u8>>,
    clef: Clef,
    key_changes: &[(usize, Key)],
    percussion: bool,
) -> (Staff, Vec<(u8, NoteAt, NoteAt)>) {
    let ties = quantised
        .iter()
        .enumerate()
        .flat_map(|(voice_index, voiced)| {
            voiced
                .ties
                .iter()
                .map(move |&(from, to)| ((voice_index + 1) as u8, from, to))
        })
        .collect();

    let measure_count = quantised[0].measures.len();
    let mut voice_measures: Vec<_> = quantised
        .into_iter()
        .map(|voiced| voiced.measures.into_iter())
        .collect();

    let mut measures = Vec::with_capacity(measure_count);
    let mut previous_time: Option<TimeSignature> = None;
    let mut previous_key: Option<Key> = None;

    for index in 0..measure_count {
        let key = metre::key_at(key_changes, index);
        let written_per_voice: Vec<_> = voice_measures
            .iter_mut()
            .map(|measures| {
                measures
                    .next()
                    .expect("quantise_voiced equalises measure counts across voices")
            })
            .collect();

        let time = written_per_voice[0].time.clone();
        let time_changed = previous_time.as_ref() != Some(&time);
        // A percussion staff carries no key signature at all, whatever the
        // Key Signature choice says — the engraver draws one on any staff
        // whose attributes carry a key, so this staff's just never does.
        let key_changed = !percussion && previous_key.as_ref() != Some(&key);

        let mut measure = Measure::new((index + 1) as u32);
        measure.attributes = MeasureAttributes {
            clef: (index == 0).then_some(clef),
            time: time_changed.then(|| time.clone()),
            key: key_changed.then(|| key.clone()),
            ..MeasureAttributes::default()
        };
        previous_time = Some(time);
        previous_key = Some(key.clone());

        // Finale's manual: two independent voices per staff, one stems-up
        // and one stems-down. Force stems apart only where both actually
        // sound here, so a lone voice 1 keeps the engraver's usual choice.
        let sounds = |written: &otofu_quantise::WrittenMeasure<u8>| {
            written.events.iter().any(|event| !event.notes.is_empty())
        };
        let both_voices_sound =
            sounds(&written_per_voice[0]) && written_per_voice.get(1).is_some_and(sounds);

        for (voice_index, written) in written_per_voice.into_iter().enumerate() {
            // Voice 2 is omitted from any measure where it holds no note.
            if voice_index == 1 && !sounds(&written) {
                continue;
            }
            let stem = if !both_voices_sound {
                StemDirection::Automatic
            } else if voice_index == 0 {
                StemDirection::Up
            } else {
                StemDirection::Down
            };

            let mut voice = Voice::new((voice_index + 1) as u8);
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
                        .map(|&midi| written_note(midi, percussion, &key))
                        .collect();
                    let graces: Vec<Grace> = event
                        .graces
                        .iter()
                        .map(|&midi| written_grace(midi, percussion, &key))
                        .collect();
                    Event::Chord(Chord {
                        notes,
                        stem,
                        tuplet_start: event.tuplet_start,
                        tuplet_stop: event.tuplet_stop,
                        graces,
                        ..Chord::single(
                            chord_base_pitch(event.notes[0], percussion, &key),
                            event.duration,
                        )
                    })
                });
            }
            measure.voices.push(voice);
        }
        measures.push(measure);
    }

    (Staff::new(measures), ties)
}

/// A dummy pitch [`Chord::single`] and [`Grace::single`] need to construct
/// from — overwritten right away by an explicit `notes` field on both a
/// pitched staff (the same pitch, spelled again) and a percussion one (an
/// unpitched note), so its only real job is to give either constructor
/// something to build around.
fn chord_base_pitch(midi: u8, percussion: bool, key: &Key) -> Pitch {
    if percussion {
        Pitch::new(Step::B, 0, 4)
    } else {
        Pitch::from_midi(midi, key)
    }
}

/// One written note, pitched under `key` or, on a percussion staff, drawn
/// from the drum table instead.
fn written_note(midi: u8, percussion: bool, key: &Key) -> Note {
    if percussion {
        let (display, head) = otofu_model::percussion::drum(midi);
        Note {
            head,
            ..Note::placed(NotePlacement::Unpitched {
                display,
                sound: Some(midi),
            })
        }
    } else {
        Note::new(Pitch::from_midi(midi, key))
    }
}

/// One grace note, built the same way as [`written_note`] but inside a
/// [`Grace`].
fn written_grace(midi: u8, percussion: bool, key: &Key) -> Grace {
    let pitch = chord_base_pitch(midi, percussion, key);
    Grace {
        notes: vec![written_note(midi, percussion, key)],
        slash: true,
        ..Grace::single(pitch, NoteValue::Eighth)
    }
}

/// The id of the note a [`NoteAt`] names, once the score it sits in has ids.
/// `voice_number` picks the right voice, since voice 2 is absent from
/// measures where it holds no note.
fn note_id(score: &Score, part: usize, staff: usize, voice_number: u8, at: NoteAt) -> Id {
    let measure = &score.parts[part].staves[staff].measures[at.measure];
    let voice = measure
        .voices
        .iter()
        .find(|voice| voice.number == voice_number)
        .expect("a tie names a voice its own measure holds");
    match &voice.events[at.event] {
        Event::Chord(chord) => chord.notes[at.note].id,
        Event::Rest(_) => unreachable!("a tie names a note, and a rest holds none"),
    }
}
