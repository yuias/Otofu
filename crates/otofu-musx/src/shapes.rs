//! Smart shapes: Finale keeps slurs, hairpins, lines and lyric extensions in
//! one kind of record. This module reads the ends of a shape and builds the
//! hairpins; slurs and lyric extensions are read where their notes are.

use std::collections::HashMap;

use otofu_model::{Beats, Direction, DirectionKind, Hairpin, Score};

use crate::enigma::{Element, Enigma};
use crate::marks::{EventAt, anchor};
use crate::score::StaffMap;

/// The entry a shape's start or end (`startTermSeg`, `endTermSeg`) is attached
/// to. Finale writes no entry, or 0, for an end that hangs on a measure.
pub(crate) fn end_entry(shape: &Element, end: &str) -> Option<i32> {
    let number = shape.child(end)?.child("endPt")?.int("entryNum")?;
    i32::try_from(number).ok().filter(|&number| number != 0)
}

/// A shape's end as (staff, measure, EDU into the measure), for a shape
/// attached to a position rather than to an entry.
fn end_position(shape: &Element, end: &str) -> Option<(i32, i32, i32)> {
    let point = shape.child(end)?.child("endPt")?;
    Some((
        point.small("inst")?,
        point.small("meas")?,
        point.small("edu").unwrap_or(0),
    ))
}

/// A position as stated: (measure, EDU into the measure).
type Position = (i32, i32);

/// One hairpin whose two ends both found an event.
struct Span {
    staff: i32,
    /// Each end as stated, which is what the numbers go by: two ends can land
    /// on the same event and still be a different distance apart.
    start: Position,
    end: Position,
    shape: Hairpin,
    from: (EventAt, Beats),
    to: (EventAt, Beats),
}

/// Puts each hairpin on the events at its two ends. A hairpin is dropped when
/// it is hidden, when its ends are on two staves, or when an end finds no
/// event. Every other shape type is left to the pass that reads it.
pub(crate) fn hairpins(enigma: &Enigma, staff_map: &StaffMap, score: &mut Score) {
    let mut spans = Vec::new();
    for (_, shape) in enigma.others_of("smartShape") {
        let kind = match shape.text_of("shapeType") {
            Some("cresc") => Hairpin::Crescendo,
            Some("decresc") => Hairpin::Diminuendo,
            _ => continue,
        };
        if shape.flag("hidden") {
            continue;
        }
        let (Some(start), Some(end)) = (
            end_position(shape, "startTermSeg"),
            end_position(shape, "endTermSeg"),
        ) else {
            continue;
        };
        if start.0 != end.0 {
            continue;
        }
        let land = |(staff, measure, edu): (i32, i32, i32)| {
            let measure = usize::try_from(measure - 1).ok()?;
            anchor(score, staff_map, staff, measure, None, i64::from(edu))
        };
        let (Some(from), Some(to)) = (land(start), land(end)) else {
            continue;
        };
        spans.push(Span {
            staff: start.0,
            start: (start.1, start.2),
            end: (end.1, end.2),
            shape: kind,
            from,
            to,
        });
    }
    // Stable, so hairpins that start together keep Finale's order.
    spans.sort_by_key(|span| span.start);

    // Per staff, the hairpins still open and the numbers they hold. Starts come
    // in order, so a number freed for one hairpin is free for every later one.
    let mut open: HashMap<i32, Vec<(Position, u8)>> = HashMap::new();
    for span in spans {
        let held = open.entry(span.staff).or_default();
        held.retain(|&(end, _)| end > span.start);
        let Some(number) =
            (1..=u8::MAX).find(|number| !held.iter().any(|&(_, taken)| taken == *number))
        else {
            continue;
        };
        held.push((span.end, number));

        // Hairpins go in by start, so on an event where one closes and the
        // next opens, the stop is already there when the start follows.
        for ((at, offset), kind) in [
            (
                span.from,
                DirectionKind::HairpinStart {
                    number,
                    shape: span.shape,
                },
            ),
            (span.to, DirectionKind::HairpinStop { number }),
        ] {
            score.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice].events
                [at.event]
                .directions_mut()
                .push(Direction {
                    kind,
                    placement: None,
                    source_height: None,
                    offset,
                    shift: 0,
                    align: None,
                });
        }
    }
}
