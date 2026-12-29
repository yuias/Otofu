//! `transpose`: the written notes and chord names of a passage moved by an
//! interval, and with `with-key` its key signatures with them.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use otofu_model::{
    Accidental, ClefShape, Command, DirectionKind, Event, HarmonyNote, Id, Key, Note,
    NotePlacement, Ornament, Part, Pitch, QuarterForm, Score, SpannerKind, StemDirection,
    Transpose,
};

use super::lost::{Lost, cut};
use super::session::{Work, rewritten};
use super::verbs::{bars, named, refusal};
use crate::build::transpose_of;
use crate::finding::Finding;
use crate::form::Transposition;
use crate::{place, show};

/// The octaves the text can write.
const OCTAVES: std::ops::RangeInclusive<i32> = 0..=9;

/// What one staff reads in one bar.
struct Read {
    /// As the staff writes it. A percussion staff, which takes none, has the
    /// concert key, by which its chord names are spelled.
    key: Key,
    drums: bool,
    /// How the staff transposes in this bar; a percussion staff does not.
    by: Transpose,
}

/// By part, staff and bar.
type Staves<T> = Vec<Vec<Vec<T>>>;

fn read(score: &Score) -> Staves<Read> {
    let mut staves: Staves<Read> = score
        .parts
        .iter()
        .map(|part| {
            let transposes = part.transposes();
            part.staves
                .iter()
                .map(|staff| {
                    let mut key = Key::default();
                    let mut drums = false;
                    staff
                        .measures
                        .iter()
                        .zip(&transposes)
                        .map(|(measure, by)| {
                            if let Some(stated) = &measure.attributes.key {
                                key = stated.clone();
                            }
                            if let Some(clef) = measure.attributes.clef {
                                drums = clef.shape == ClefShape::Percussion;
                            }
                            Read {
                                key: key.clone(),
                                drums,
                                by: match drums {
                                    true => Transpose::default(),
                                    false => by.unwrap_or_default(),
                                },
                            }
                        })
                        .collect()
                })
                .collect()
        })
        .collect();
    let concert = show::concert_keys(score);
    for staff in staves.iter_mut().flatten() {
        for (bar, key) in staff.iter_mut().zip(&concert) {
            if bar.drums {
                bar.key = key.clone();
            }
        }
    }
    staves
}

/// The signature `key` comes to `delta` steps round the circle of fifths on.
/// Seven sharps or flats are written signatures, so only what passes them is
/// taken as its enharmonic twin. `None` for a signature of its own.
fn moved_key(key: &Key, delta: i32) -> Option<Key> {
    let mut fifths = i32::from(key.fifths()?) + delta;
    while fifths > 7 {
        fifths -= 12;
    }
    while fifths < -7 {
        fifths += 12;
    }
    Some(Key::Fifths(fifths as i8))
}

/// The key a staff is to write in a bar, `concert` being the key there. One that
/// writes what its transposition makes of the concert key goes on doing so.
fn new_key(old: &Read, concert: &Key, delta: i32) -> Option<Key> {
    if old.key == old.by.written_key(concert) {
        Some(old.by.written_key(&moved_key(concert, delta)?))
    } else {
        moved_key(&old.key, delta)
    }
}

/// The commands that state the keys of `new` over the bars of `span` and put
/// back after them what was in force there.
fn key_commands(
    score: &Score,
    old: &Staves<Read>,
    new: &Staves<Key>,
    span: &Range<usize>,
) -> Vec<Command> {
    let mut commands = Vec::new();
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            let old = &old[part][staff];
            let want = |bar: usize| match span.contains(&bar) {
                true => &new[part][staff][bar],
                false => &old[bar].key,
            };
            for (bar, measure) in held
                .measures
                .iter()
                .enumerate()
                .take(span.end + 1)
                .skip(span.start)
            {
                if old[bar].drums {
                    continue;
                }
                let was = &measure.attributes.key;
                let stated = match bar.checked_sub(1) {
                    // The first bar of the score says its own.
                    None => was.is_some() || *want(bar) != Key::default(),
                    // A signature the source says again is said again.
                    Some(before) => {
                        // The first pitched bar after drums states its key.
                        old[before].drums
                            || want(bar) != want(before)
                            || was.is_some() && old[bar].key == old[before].key
                    }
                };
                let stated = stated.then(|| want(bar).clone());
                if stated != *was {
                    let mut attributes = measure.attributes.clone();
                    attributes.key = stated;
                    attributes.key_hidden = false;
                    commands.push(Command::SetAttributes {
                        measure: measure.id,
                        attributes,
                    });
                }
            }
        }
    }
    commands
}

/// `pitch` moved, or `None` where the text could not write it.
fn moved(pitch: Pitch, by: Transpose, key: &Key) -> Option<Pitch> {
    let position =
        pitch.diatonic_position() + i32::from(by.diatonic) + 7 * i32::from(by.octave_change);
    let to = pitch.transposed(by, key);
    (OCTAVES.contains(&position.div_euclid(7)) && OCTAVES.contains(&to.octave.into())).then_some(to)
}

/// A root or bass moved. Past a double sharp or flat it has no name, and takes
/// that of the key.
fn moved_name(note: HarmonyNote, by: Transpose, key: &Key) -> HarmonyNote {
    let to = note.transposed(by);
    if to.alter.abs() <= 2 {
        return to;
    }
    let class = Pitch::new(to.step, to.alter, 4)
        .midi_number()
        .rem_euclid(12);
    let spelled = Pitch::from_midi(60 + class as u8, key);
    HarmonyNote {
        step: spelled.step,
        alter: spelled.alter_quarters / 2,
    }
}

/// The signs over and under a trill or turn name the notes next to the one
/// written, which move with it.
fn move_ornament(ornament: &mut Ornament, notes: &[Note], by: Transpose, key: &Key) {
    let pitches = || notes.iter().filter_map(Note::pitch);
    let highest = pitches().max_by_key(|pitch| pitch.diatonic_position());
    let lowest = pitches().min_by_key(|pitch| pitch.diatonic_position());
    let sides = [
        (&mut ornament.accidental_above, highest, 1),
        (&mut ornament.accidental_below, lowest, -1),
    ];
    for (sign, main, side) in sides {
        let (Some(held), Some(main)) = (*sign, main) else {
            continue;
        };
        let position = main.diatonic_position() + side;
        let next = Pitch::altered(
            otofu_model::Step::from_diatonic_index(position),
            held.quarters(),
            position.div_euclid(7) as i8,
        );
        let alter = next.transposed(by, key).alter_quarters;
        // An arrow stays one; the sign stays where the amount does.
        if alter != held.quarters() {
            let form = if held.is_arrowed() {
                QuarterForm::Arrows
            } else {
                QuarterForm::Stein
            };
            *sign = Accidental::of_quarters(alter, form).or(*sign);
        }
    }
}

/// The signs printed though the page needs none, by note, with whether they
/// stand in brackets.
fn reminders(score: &Score) -> HashMap<Id, (Accidental, bool)> {
    let mut held = HashMap::new();
    score
        .clone()
        .read_signs(QuarterForm::default(), |note, needs| {
            if needs.is_none()
                && let Some(sign) = note.accidental
            {
                held.insert(note.id, (sign, note.accidental_parentheses));
            }
        });
    held
}

/// A reminder stays one, as the sign of the pitch its note has moved to.
/// `rewrite` keeps one only where the glyph still fits, and by what the note
/// needed under the new key, where it was never read.
fn remind(work: &mut Work, before: &Score) -> Result<(), Vec<Finding>> {
    let held = reminders(before);
    if held.is_empty() {
        return Ok(());
    }
    let was: HashMap<Id, Option<Pitch>> = before.parts.iter().flat_map(pitches).collect();
    let after = work.score().clone();
    let mut next = after.clone();
    let notes = next
        .parts
        .iter_mut()
        .flat_map(|part| &mut part.staves)
        .flat_map(|staff| &mut staff.measures)
        .flat_map(|measure| &mut measure.voices)
        .flat_map(|voice| &mut voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .flat_map(|chord| {
            let graces = chord.graces.iter_mut().flat_map(|grace| &mut grace.notes);
            graces.chain(&mut chord.notes)
        });
    for note in notes {
        if let (None, Some(&(sign, brackets)), Some(pitch)) =
            (note.accidental, held.get(&note.id), note.pitch())
            && was.get(&note.id) != Some(&Some(pitch))
        {
            let form = if sign.is_arrowed() {
                QuarterForm::Arrows
            } else {
                QuarterForm::Stein
            };
            note.accidental = Accidental::of_quarters(pitch.alter_quarters, form);
            note.accidental_parentheses = brackets;
        }
    }
    let voices = rewritten(&after, &next);
    let spanners = next
        .parts
        .iter()
        .map(|part| part.spanners.clone())
        .collect();
    let commands = work.session().rewrite(&voices, spanners);
    work.apply(commands)
}

/// Moves the notes, where `notes` says so, and the chord names of one bar of a
/// staff. `None` where a note would leave what can be written.
fn move_events(events: &mut [Event], by: Transpose, key: &Key, notes: bool) -> Option<bool> {
    let mut any = false;
    for event in events {
        for direction in event.directions_mut() {
            if let DirectionKind::Harmony(harmony) = &mut direction.kind {
                harmony.root = moved_name(harmony.root, by, key);
                harmony.bass = harmony.bass.map(|bass| moved_name(bass, by, key));
            }
        }
        let Event::Chord(chord) = event else {
            continue;
        };
        if !notes {
            continue;
        }
        if let Some(ornament) = &mut chord.ornament {
            move_ornament(ornament, &chord.notes, by, key);
        }
        let graces = chord.graces.iter_mut().flat_map(|grace| &mut grace.notes);
        for note in graces.chain(&mut chord.notes) {
            // An unpitched note has no pitch to move.
            if let NotePlacement::Pitched(pitch) = &mut note.placement {
                let to = moved(*pitch, by, key)?;
                any |= to != *pitch;
                *pitch = to;
            }
        }
    }
    Some(any)
}

/// The pitch of every note of a part, by its id.
fn pitches(part: &Part) -> HashMap<Id, Option<Pitch>> {
    part.staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .flat_map(|chord| {
            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
            graces.chain(&chord.notes)
        })
        .map(|note| (note.id, note.pitch()))
        .collect()
}

pub(super) fn carry(
    work: &mut Work,
    said: &Transposition,
    line: usize,
    lost: &mut Lost,
) -> Result<(), Finding> {
    let before = work.score().clone();
    let span = match &said.bars {
        Some(said) => bars(&before, said, line)?,
        None => 0..before.measure_count(),
    };
    if said.with_key && !said.staves.is_empty() {
        let why = "with-key moves the keys of every staff: name no staff, or leave with-key off";
        return Err(refusal(&before, line, span.start, why));
    }
    // A part without a staff, named alone, chooses nothing rather than all.
    let mut chosen = HashSet::new();
    for held in &said.staves {
        let part = named(place::part(&before, &held.part), line)?;
        match held.staff {
            // A part named alone is all its staves.
            None => chosen.extend((0..before.parts[part].staves.len()).map(|staff| (part, staff))),
            Some(_) => {
                chosen.insert(named(place::staff(&before, &held.to_string()), line)?);
            }
        }
    }
    let Some(by) = transpose_of(said.interval) else {
        return Ok(());
    };

    // A semitone is seven steps round the circle of fifths and a letter twelve
    // back, so that octaves cancel.
    let delta = 7 * i32::from(by.chromatic) - 12 * i32::from(by.diatonic);
    let old = read(&before);
    let concert = show::concert_keys(&before);
    let mut keys: Staves<Key> = old
        .iter()
        .map(|part| {
            part.iter()
                .map(|staff| staff.iter().map(|bar| bar.key.clone()).collect())
                .collect()
        })
        .collect();
    if said.with_key {
        for (part, held) in before.parts.iter().enumerate() {
            for staff in 0..held.staves.len() {
                for bar in span.clone() {
                    // A bar of drums stays in its open key.
                    if old[part][staff][bar].drums {
                        continue;
                    }
                    let concert = concert.get(bar).cloned().unwrap_or_default();
                    let Some(key) = new_key(&old[part][staff][bar], &concert, delta) else {
                        let why = "with-key cannot move a key signature of its own; leave \
                                   with-key off, or name other bars";
                        return Err(refusal(&before, line, bar, why));
                    };
                    keys[part][staff][bar] = key;
                }
            }
        }
    }

    let mut next = before.clone();
    for (part, held) in next.parts.iter_mut().enumerate() {
        for (staff, held) in held.staves.iter_mut().enumerate() {
            if !said.staves.is_empty() && !chosen.contains(&(part, staff)) {
                continue;
            }
            for bar in span.clone() {
                let (was, key) = (&old[part][staff][bar], &keys[part][staff][bar]);
                // Where a signature was taken as its enharmonic twin, the
                // letters go one over to agree with it.
                let twin = match (said.with_key, was.key.fifths(), key.fifths()) {
                    (true, Some(was), Some(is)) => (i32::from(is) - i32::from(was) - delta) / 12,
                    _ => 0,
                };
                let by = Transpose {
                    diatonic: by.diatonic - twin as i8,
                    ..by
                };
                for voice in &mut held.measures[bar].voices {
                    let Some(any) = move_events(&mut voice.events, by, key, !was.drums) else {
                        let why = "transpose would take a note out of octaves 0 to 9, which is \
                                   all the text can write";
                        return Err(refusal(&before, line, bar, why));
                    };
                    if !any {
                        continue;
                    }
                    // Stems follow the notes.
                    for event in &mut voice.events {
                        if let Event::Chord(chord) = event {
                            chord.stem = StemDirection::Automatic;
                        }
                    }
                }
            }
        }
    }

    // A tie holds one pitch, so one whose ends have parted goes.
    for (was, is) in before.parts.iter().zip(&mut next.parts) {
        let (old, new) = (pitches(was), pitches(is));
        is.spanners.retain(|spanner| {
            let ends = |pitches: &HashMap<Id, Option<Pitch>>| {
                pitches.get(&spanner.from) == pitches.get(&spanner.to)
            };
            spanner.kind != SpannerKind::Tie || ends(&new) || !ends(&old)
        });
    }

    // The keys go in by themselves first, since `rewrite` writes the signs
    // under those the score has.
    if said.with_key {
        let mut commands = key_commands(&before, &old, &keys, &span);
        if !commands.is_empty() {
            commands.extend(work.session().split_rests(&[span.start, span.end]));
            work.apply(commands)
                .map_err(|findings| refusal(&before, line, span.start, &*findings[0].message))?;
        }
    }
    let voices = rewritten(&before, &next);
    let spanners = next
        .parts
        .iter()
        .map(|part| part.spanners.clone())
        .collect();
    let commands = work.session().rewrite(&voices, spanners);
    work.apply(commands)
        .and_then(|()| remind(work, &before))
        .map_err(|findings| refusal(&before, line, span.start, &*findings[0].message))?;
    cut(&before, work.score(), lost);
    Ok(())
}
