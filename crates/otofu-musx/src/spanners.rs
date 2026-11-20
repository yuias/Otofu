//! Spanners built after the model has ids: they name notes by id, and ids
//! exist only once the score has been walked.

use std::collections::HashMap;

use otofu_model::{Event, Id, Score, Spanner, SpannerKind};

use crate::enigma::{Element, Enigma};
use crate::entries::EntryMap;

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

    for (part, from, to) in ties {
        score.parts[part]
            .spanners
            .push(Spanner::new(SpannerKind::Tie, from, to));
    }
    score.assign_ids();
}
