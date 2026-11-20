//! Spanners built after the model has ids: they name notes and chords by id,
//! and ids exist only once the score has been walked.

use std::collections::HashMap;

use otofu_model::{Event, GlissandoLine, Id, Placement, Score, Spanner, SpannerKind};

use crate::enigma::{Element, Enigma};
use crate::entries::{EntryAddr, EntryMap};
use crate::shapes::end_entry;

/// Adds the score's spanners to its parts. Expects ids to be assigned, and
/// assigns again for the spanners it builds.
pub(crate) fn gather(enigma: &Enigma, entry_map: &EntryMap, score: &mut Score) {
    // `entries` is a hash map; the order here only has to be the same on every run.
    let mut placed: Vec<_> = entry_map
        .entries
        .iter()
        .map(|(&number, addr)| (number, addr))
        .collect();
    placed.sort_by_key(|&(_, addr)| (addr.part, addr.staff, addr.measure, addr.voice, addr.event));
    let by_place: HashMap<_, _> = placed
        .iter()
        .map(|&(number, addr)| {
            (
                (addr.part, addr.staff, addr.measure, addr.voice, addr.event),
                number,
            )
        })
        .collect();

    let note_id =
        |part: usize, staff: usize, (measure, voice, event): (usize, usize, usize), note: usize| {
            let events = &score.parts[part].staves[staff].measures[measure].voices[voice].events;
            match &events[event] {
                Event::Chord(chord) => chord.notes.get(note).map(|note| note.id),
                Event::Rest(_) => None,
            }
        };

    // A tie starts on a note flagged `tieStart` and ends on the note with the
    // same degree and alteration in the next entry of its layer, which may be
    // in the next measure. A start with no such note is dropped.
    let mut ties: Vec<(usize, Id, Id)> = Vec::new();
    for &(number, addr) in &placed {
        let Some(entry) = enigma.entry(number) else {
            continue;
        };
        let measures = &score.parts[addr.part].staves[addr.staff].measures;
        let voice = &measures[addr.measure].voices[addr.voice];
        let next = if addr.event + 1 < voice.events.len() {
            Some((addr.measure, addr.voice, addr.event + 1))
        } else {
            // The layer is the voice's number, which is stable across measures.
            measures.get(addr.measure + 1).and_then(|measure| {
                let index = measure
                    .voices
                    .iter()
                    .position(|next| next.number == voice.number)?;
                Some((addr.measure + 1, index, 0))
            })
        };
        let Some((next, next_number)) = next.and_then(|place| {
            let number = by_place.get(&(addr.part, addr.staff, place.0, place.1, place.2))?;
            Some((place, *number))
        }) else {
            continue;
        };
        let Some(next_entry) = enigma.entry(next_number) else {
            continue;
        };
        let degree = |note: &Element| {
            (
                note.small("harmLev").unwrap_or(0),
                note.small("harmAlt").unwrap_or(0),
            )
        };
        for (index, note) in entry.children_named("note").enumerate() {
            if !note.flag("tieStart") {
                continue;
            }
            let Some(end) = next_entry
                .children_named("note")
                .position(|candidate| degree(candidate) == degree(note))
            else {
                continue;
            };
            if let (Some(from), Some(to)) = (
                note_id(
                    addr.part,
                    addr.staff,
                    (addr.measure, addr.voice, addr.event),
                    index,
                ),
                note_id(addr.part, addr.staff, next, end),
            ) {
                ties.push((addr.part, from, to));
            }
        }
    }

    // A slur runs from the chord of its start entry to the chord of its end
    // entry. Both ends must be chords of one staff; a grace has no address and
    // a slur across staves is not read.
    let mut slurs: Vec<(usize, Spanner)> = Vec::new();
    for (_, shape) in enigma.others_of("smartShape") {
        let placement = match shape.text_of("shapeType") {
            // An absent type is Finale's default, a slur curving down.
            None | Some("slurDown" | "dashSlurDown") => Some(Placement::Below),
            Some("slurUp" | "dashSlurUp") => Some(Placement::Above),
            Some("slurAuto" | "dashSlurAuto") => None,
            Some(_) => continue,
        };
        if shape.flag("hidden") {
            continue;
        }
        let (Some(from), Some(to)) = (
            end_entry(shape, "startTermSeg").and_then(|number| entry_map.entries.get(&number)),
            end_entry(shape, "endTermSeg").and_then(|number| entry_map.entries.get(&number)),
        ) else {
            continue;
        };
        if (from.part, from.staff) != (to.part, to.staff) {
            continue;
        }
        let chord_id = |addr: &EntryAddr| {
            let voice = &score.parts[addr.part].staves[addr.staff].measures[addr.measure].voices
                [addr.voice];
            match &voice.events[addr.event] {
                Event::Chord(chord) => Some(chord.id),
                Event::Rest(_) => None,
            }
        };
        if let (Some(start), Some(end)) = (chord_id(from), chord_id(to)) {
            slurs.push((
                from.part,
                Spanner::new(SpannerKind::Slur, start, end).with_placement(placement),
            ));
        }
    }

    // A glissando joins one note of its start entry to one note of its end
    // entry, which the shape names by Finale's note id. Both ends must be
    // notes of one part; a grace has no address.
    let mut glissandi: Vec<(usize, Spanner)> = Vec::new();
    for (_, shape) in enigma.others_of("smartShape") {
        if shape.text_of("shapeType") != Some("glissando") || shape.flag("hidden") {
            continue;
        }
        let (Some(from), Some(to)) = (
            end_entry(shape, "startTermSeg").and_then(|number| entry_map.entries.get(&number)),
            end_entry(shape, "endTermSeg").and_then(|number| entry_map.entries.get(&number)),
        ) else {
            continue;
        };
        if from.part != to.part {
            continue;
        }
        let note = |addr: &EntryAddr, field: &str| {
            let id = shape.small(field)?;
            let index = addr.note_ids.iter().position(|&note| note == id)?;
            note_id(
                addr.part,
                addr.staff,
                (addr.measure, addr.voice, addr.event),
                index,
            )
        };
        let (Some(start), Some(end)) = (note(from, "startNoteID"), note(to, "endNoteID")) else {
            continue;
        };
        // A line drawn from repeated characters is the wavy one.
        let line = match shape
            .small("lineStyleID")
            .and_then(|id| enigma.other("ssLineStyle", id, 0))
        {
            Some(style) if style.flag("charParams") => GlissandoLine::Wavy,
            _ => GlissandoLine::Straight,
        };
        glissandi.push((
            from.part,
            Spanner::new(SpannerKind::Glissando { line }, start, end),
        ));
    }

    for (part, from, to) in ties {
        score.parts[part]
            .spanners
            .push(Spanner::new(SpannerKind::Tie, from, to));
    }
    for (part, spanner) in slurs.into_iter().chain(glissandi) {
        score.parts[part].spanners.push(spanner);
    }
    score.assign_ids();
}
