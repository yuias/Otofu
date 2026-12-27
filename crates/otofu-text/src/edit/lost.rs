use super::joins::{holders, kind_name};
use crate::finding::Finding;
use crate::form;
use crate::place;
use std::collections::HashMap;

use otofu_model::{DirectionKind, Event, Id, Score, SpannerKind};

/// What `show` names that goes with the note or bar that has it.
pub(super) const OF_EVENTS: [&str; 14] = [
    "a two-note tremolo",
    "a mid-bar clef",
    "a clef of another kind",
    "a tuplet without number or bracket",
    "a fingering of other text",
    "cue notes",
    "hidden notes",
    "noteheads of another shape",
    "an arpeggio with an arrow or bracket",
    "an ornament with a sign",
    "a delayed or slashed turn",
    "a fermata of another shape",
    "a breath mark of another shape",
    "two syllables of one verse",
];

/// What the form cannot write of an event, which goes with it.
pub(super) fn unwritten(event: &Event) -> Vec<&'static str> {
    use otofu_model::{Arpeggio, FermataShape, NoteheadShape};
    let mut held = Vec::new();
    if event
        .fermata()
        .is_some_and(|fermata| fermata.shape != FermataShape::Normal)
    {
        held.push("a fermata of another shape");
    }
    match event {
        Event::Rest(rest) => {
            if rest.cue {
                held.push("cue notes");
            }
        }
        Event::Chord(chord) => {
            if chord.cue {
                held.push("cue notes");
            }
            if chord.notes.iter().any(|note| !note.visible) {
                held.push("hidden notes");
            }
            if chord
                .notes
                .iter()
                .any(|note| note.head != NoteheadShape::Normal || note.filled.is_some())
            {
                held.push("noteheads of another shape");
            }
            if chord
                .arpeggio
                .is_some_and(|held| held != Arpeggio::Rolled { direction: None })
            {
                held.push("an arpeggio with an arrow or bracket");
            }
            if let Some(ornament) = chord.ornament {
                if ornament.accidental_above.is_some() || ornament.accidental_below.is_some() {
                    held.push("an ornament with a sign");
                } else if !form::ORNAMENTS
                    .iter()
                    .any(|(_, named)| *named == ornament.kind)
                {
                    held.push("a delayed or slashed turn");
                }
            }
            if chord.articulations.iter().any(|articulation| {
                !form::ARTICULATIONS
                    .iter()
                    .any(|(_, named)| named == articulation)
            }) {
                held.push("a breath mark of another shape");
            }
        }
    }
    held
}

/// What was lost, each with the measure it was lost in, so that it can be
/// placed anew once bars have come and gone.
pub(super) type Lost = Vec<(Finding, Option<Id>)>;

/// The measure of the first staff that has the bar at `index`.
pub(super) fn measure_at(score: &Score, index: usize) -> Option<Id> {
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .find_map(|staff| staff.measures.get(index))
        .map(|measure| measure.id)
}

/// The bar that now holds the measure `id`.
pub(super) fn bar_of(score: &Score, id: Id) -> Option<usize> {
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .find_map(|staff| staff.measures.iter().position(|measure| measure.id == id))
}

/// The kind of line a direction is an end of.
fn line_of(kind: &DirectionKind) -> Option<&'static str> {
    match kind {
        DirectionKind::HairpinStart { .. } | DirectionKind::HairpinStop { .. } => Some("a hairpin"),
        DirectionKind::PedalDown { .. } | DirectionKind::PedalChange | DirectionKind::PedalUp => {
            Some("a pedal mark")
        }
        DirectionKind::DashesStart { .. } | DirectionKind::DashesStop { .. } => {
            Some("a dashed line")
        }
        DirectionKind::BracketStart { .. } | DirectionKind::BracketStop { .. } => Some("a bracket"),
        _ => None,
    }
}

/// Adds what a verb cut in two: curves with an end gone or parted, and the ends
/// left of lines.
pub(super) fn cut(before: &Score, after: &Score, lost: &mut Lost) {
    for (part, (was, is)) in before.parts.iter().zip(&after.parts).enumerate() {
        let (held, holds) = (holders(was), holders(is));
        let same_kind = |a: SpannerKind, b: SpannerKind| {
            std::mem::discriminant(&a) == std::mem::discriminant(&b)
        };
        for spanner in &was.spanners {
            let stays = is.spanners.iter().any(|now| {
                now.id == spanner.id
                    || same_kind(now.kind, spanner.kind)
                        && (now.from == spanner.from || now.to == spanner.to)
            });
            let (Some(&from), Some(&to)) = (held.get(&spanner.from), held.get(&spanner.to)) else {
                continue;
            };
            // A curve that goes with both its notes is not cut.
            let left = match (
                holds.contains_key(&spanner.from),
                holds.contains_key(&spanner.to),
            ) {
                (_, true) => to,
                (true, false) => from,
                (false, false) => continue,
            };
            if stays {
                continue;
            }
            let number = place::number(before, from.2).unwrap_or_default();
            let what = format!("the {} from bar {number}", kind_name(spanner.kind));
            let finding = Finding::hint("lost", what)
                .at_bar(before, left.2)
                .on_staff(before, part, left.1);
            lost.push((finding, measure_at(before, left.2)));
        }

        for (staff, (was, is)) in was.staves.iter().zip(&is.staves).enumerate() {
            let now: HashMap<Id, &Event> = is
                .measures
                .iter()
                .flat_map(|measure| &measure.voices)
                .flat_map(|voice| &voice.events)
                .map(|event| (event.id(), event))
                .collect();
            for (bar, measure) in was.measures.iter().enumerate() {
                for event in measure.voices.iter().flat_map(|voice| &voice.events) {
                    let Some(left) = now.get(&event.id()) else {
                        continue;
                    };
                    let count = |event: &Event, line: &str| {
                        event
                            .directions()
                            .iter()
                            .filter(|held| line_of(&held.kind) == Some(line))
                            .count()
                    };
                    for line in event
                        .directions()
                        .iter()
                        .filter_map(|held| line_of(&held.kind))
                    {
                        if count(left, line) >= count(event, line) {
                            continue;
                        }
                        let finding = Finding::hint("lost", line)
                            .at_bar(before, bar)
                            .on_staff(before, part, staff);
                        lost.push((finding, measure_at(before, bar)));
                    }
                }
            }
        }
    }
}

pub(super) fn add_lost(lost: &mut Vec<Finding>, finding: Finding) {
    let said = |held: &Finding| {
        (
            held.position,
            held.part.clone(),
            held.staff,
            held.message.clone(),
        )
    };
    if !lost.iter().any(|held| said(held) == said(&finding)) {
        lost.push(finding);
    }
}

/// Puts on `finding` the staff and voice a comment of `show` names.
pub(super) fn place_named(finding: &mut Finding, score: &Score, ids: &[String], named: &str) {
    for (part, id) in ids.iter().enumerate() {
        let staves = score.parts[part].staves.len();
        for staff in 0..staves {
            let name = match staves {
                1 => id.clone(),
                _ => format!("{id}.{}", staff + 1),
            };
            let voice = match named.strip_prefix(&name) {
                Some("") => Some(1),
                Some(rest) => rest.strip_prefix('v').and_then(|voice| voice.parse().ok()),
                None => None,
            };
            if let Some(voice) = voice {
                finding.part = Some(id.clone());
                finding.staff = Some(staff + 1);
                finding.voice = Some(voice);
                return;
            }
        }
    }
}
