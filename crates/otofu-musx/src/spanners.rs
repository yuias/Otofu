//! Spanners built after the model has ids: they name notes and chords by id,
//! and ids exist only once the score has been walked.

use std::collections::HashMap;

use otofu_model::{
    Beats, Event, GlissandoLine, Id, NotePlacement, Placement, Score, Spanner, SpannerKind,
};

use crate::enigma::{Element, Enigma};
use crate::entries::{EntryAddr, EntryMap};
use crate::score::StaffMap;
use crate::shapes::{end_entry, end_position};

/// Adds the score's spanners to its parts. Expects ids to be assigned, and
/// assigns again for the spanners it builds.
pub(crate) fn gather(
    enigma: &Enigma,
    staff_map: &StaffMap,
    entry_map: &EntryMap,
    score: &mut Score,
) {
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
        let dashed = shape
            .text_of("shapeType")
            .is_some_and(|kind| kind.starts_with("dashSlur"));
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
            let slur = Spanner::new(SpannerKind::Slur, start, end).with_placement(placement);
            slurs.push((from.part, Spanner { dashed, ..slur }));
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

    // Finale stores the pitch an octave line displays; the model holds the
    // sounding one, and the engraver draws it back nearer the staff. So the
    // line is read as the spanner and every note it covers moves by its
    // octaves. A line is dropped when it is hidden, when its ends are on two
    // staves, or when no chord lies between them.
    let mut octave_lines: Vec<(usize, Spanner)> = Vec::new();
    let mut moved: Vec<(usize, usize, Vec<ChordAt>, i8)> = Vec::new();
    for (_, shape) in enigma.others_of("smartShape") {
        let octaves: i8 = match shape.text_of("shapeType") {
            Some("octaveUp") => 1,
            Some("octaveDown") => -1,
            Some("twoOctaveUp") => 2,
            Some("twoOctaveDown") => -2,
            _ => continue,
        };
        if shape.flag("hidden") {
            continue;
        }
        let (Some((staff, start_measure, start_edu)), Some((end_staff, end_measure, end_edu))) = (
            end_position(shape, "startTermSeg"),
            end_position(shape, "endTermSeg"),
        ) else {
            continue;
        };
        let (Some(addr), true) = (staff_map.staves.get(&staff), staff == end_staff) else {
            continue;
        };
        let place = |measure: i32, edu: i32| {
            Some((
                usize::try_from(measure - 1).ok()?,
                Beats::new(i64::from(edu), 4096),
            ))
        };
        let (Some(start), Some(end)) =
            (place(start_measure, start_edu), place(end_measure, end_edu))
        else {
            continue;
        };
        let Some((from, to, covered)) = chords_between(score, addr.part, addr.staff, start, end)
        else {
            continue;
        };
        octave_lines.push((
            addr.part,
            Spanner::new(SpannerKind::OctaveLine { octaves }, from, to),
        ));
        moved.push((addr.part, addr.staff, covered, octaves));
    }

    for (part, staff, covered, octaves) in moved {
        for at in covered {
            let Event::Chord(chord) =
                &mut score.parts[part].staves[staff].measures[at.0].voices[at.1].events[at.2]
            else {
                continue;
            };
            // The engraver displaces a chord's graces with it.
            let graces = chord.graces.iter_mut().flat_map(|grace| &mut grace.notes);
            for note in chord.notes.iter_mut().chain(graces) {
                if let NotePlacement::Pitched(pitch) = &mut note.placement {
                    pitch.octave = pitch.octave.saturating_add(octaves);
                }
            }
        }
    }

    for (part, from, to) in ties {
        score.parts[part]
            .spanners
            .push(Spanner::new(SpannerKind::Tie, from, to));
    }
    for (part, spanner) in slurs.into_iter().chain(glissandi).chain(octave_lines) {
        score.parts[part].spanners.push(spanner);
    }
    score.assign_ids();
}

/// Where something sits along a staff: its measure's index and the distance
/// from the measure's start in whole notes.
type Position = (usize, Beats);

/// A chord's place in a staff: measure, voice and event indices.
type ChordAt = (usize, usize, usize);

/// The chords of one staff, in every voice, from `start` through `end`
/// inclusive, each as a position (measure index, onset in whole notes). Returns
/// the first chord of the run, the last one, and where all of them are; ties at
/// one position take the lowest voice. `None` when no chord lies between the
/// two or when a measure there has no metre in force.
fn chords_between(
    score: &Score,
    part: usize,
    staff: usize,
    start: Position,
    end: Position,
) -> Option<(Id, Id, Vec<ChordAt>)> {
    let measures = &score.parts[part].staves[staff].measures;
    let mut covered = Vec::new();
    let mut first: Option<(Position, Id)> = None;
    let mut last: Option<(Position, Id)> = None;
    for index in start.0..=end.0.min(measures.len().checked_sub(1)?) {
        let time = measures[..=index]
            .iter()
            .rev()
            .find_map(|measure| measure.attributes.time.as_ref())?;
        for (voice_index, voice) in measures[index].voices.iter().enumerate() {
            let mut onset = Beats::from_integer(0);
            for (event_index, event) in voice.events.iter().enumerate() {
                let position = (index, onset);
                if let Event::Chord(chord) = event
                    && position >= start
                    && position <= end
                {
                    covered.push((index, voice_index, event_index));
                    // Voices run in ascending number, so a strict comparison
                    // keeps the lowest voice at a tie.
                    if first.as_ref().is_none_or(|first| position < first.0) {
                        first = Some((position, chord.id));
                    }
                    if last.as_ref().is_none_or(|last| position > last.0) {
                        last = Some((position, chord.id));
                    }
                }
                onset += event.whole_notes(time);
            }
        }
    }
    Some((first?.1, last?.1, covered))
}
