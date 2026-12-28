use otofu_model::{Beats, DirectionKind, Event, Placement, Score, Staff, TimeSignature};

use crate::order::ticks;
use crate::sounds::seat_parts;
use crate::{Pedal, PlayedBar, Tick};

/// A change lets the pedal up and takes it again this long after, so that the
/// instrument hears the release.
const RETAKE: Tick = 30;

/// What a pedal mark asks.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Down,
    Change,
    Up,
}

/// A pedal that is down: where, and the changes made while it lasts.
struct Open {
    at: Tick,
    changes: Vec<Tick>,
}

/// Where the pedal of each seat is down in the bars as they are played: that of
/// its part, so that nothing hangs where the part changes its sound.
///
/// The marks are read in written order, whether or not their bars are played,
/// and each played bar takes the stretches of pedal that lie in its measure. A
/// repeat thus goes back to what the score says at its start, and starting
/// anywhere sounds as if the bars before had been played in written order. A
/// pedal that goes on from one played bar into the next, as written, is one
/// pedal; any other bar that starts down is a pedal written to go down there.
pub(crate) fn pedals(score: &Score, lengths: &[Tick], bars: &[PlayedBar]) -> Vec<Pedal> {
    let starts: Vec<Tick> = std::iter::once(0)
        .chain(lengths.iter().scan(0, |at: &mut Tick, length| {
            *at = at.saturating_add(*length);
            Some(*at)
        }))
        .collect();
    let end = starts[starts.len() - 1];

    let seats = seat_parts(score);
    let mut pedals: Vec<Pedal> = Vec::new();
    for (part_index, part) in score.parts.iter().enumerate() {
        let mut written: Vec<(Tick, Tick)> = Vec::new();
        for staff in &part.staves {
            staff_spans(staff, &starts, end, &mut written);
        }
        if written.is_empty() {
            continue;
        }
        // One pedal works for the whole part, so the staves' pedals add up. Two
        // that only touch stay two: the pedal comes up and down again there.
        written.sort_unstable();
        let mut spans: Vec<(Tick, Tick)> = Vec::with_capacity(written.len());
        for (from, to) in written {
            match spans.last_mut() {
                Some(last) if from < last.1 => last.1 = last.1.max(to),
                _ => spans.push((from, to)),
            }
        }

        // The pedals of the part as played.
        let mut played: Vec<(Tick, Tick)> = Vec::new();
        // Whether the last piece reaches the end of its bar still down.
        let mut carries = false;
        for bar in bars {
            let (from, to) = (starts[bar.measure], starts[bar.measure + 1]);
            let found = spans.partition_point(|span| span.1 <= from);
            for &(start, stop) in spans[found..].iter().take_while(|span| span.0 < to) {
                let piece = (start.max(from), stop.min(to));
                if piece.0 >= piece.1 {
                    continue;
                }
                let at = bar.start + (piece.0 - from);
                let until = bar.start + (piece.1 - from);
                match played.last_mut() {
                    Some(last) if carries && start < from && last.1 == at => last.1 = until,
                    _ => played.push((at, until)),
                }
                // An up written at the barline is the next measure's, and
                // only comes when that measure is the one played next.
                carries = stop >= to;
            }
        }

        for (seat, _) in seats
            .iter()
            .enumerate()
            .filter(|&(_, &part)| part == part_index)
        {
            pedals.extend(
                played
                    .iter()
                    .map(|&(start, end)| Pedal { seat, start, end }),
            );
        }
    }
    // Stable, so pedals that start together keep the order of the parts.
    pedals.sort_by_key(|pedal| pedal.start);
    pedals
}

/// The stretches of pedal one staff writes, as ticks counted from the start of
/// the score, appended to `spans`.
///
/// Each side of the staff is a pedal of its own, as the engraver draws it, and
/// the marks pair in the order they are collected, which is also how it pairs
/// them: a down comes up at the next up or the next down, unless that down is
/// written at the same moment, which is one pedal written twice (a sign and a
/// line together). A change lets the pedal up and takes it again. An up or a
/// change with nothing down says nothing. A pedal that is never released lasts
/// to the end of the score, as it is drawn.
fn staff_spans(staff: &Staff, starts: &[Tick], end: Tick, spans: &mut Vec<(Tick, Tick)>) {
    let mut marks: Vec<(Tick, Option<Placement>, Mark)> = Vec::new();
    let mut sung = false;
    let mut time = TimeSignature::new(4, 4);
    for (index, measure) in staff.measures.iter().enumerate() {
        if let Some(stated) = &measure.attributes.time {
            time = stated.clone();
        }
        let Some(&start) = starts.get(index) else {
            continue;
        };
        for voice in &measure.voices {
            let mut onset = Beats::default();
            for event in &voice.events {
                sung |= matches!(event, Event::Chord(chord) if !chord.lyrics.is_empty());
                for direction in event.directions() {
                    let mark = match direction.kind {
                        DirectionKind::PedalDown { .. } => Mark::Down,
                        DirectionKind::PedalChange => Mark::Change,
                        DirectionKind::PedalUp => Mark::Up,
                        _ => continue,
                    };
                    // A mark may lie before or past its bar, and then it
                    // belongs there; one past the score is at its end.
                    let at = start
                        .saturating_add(ticks(onset + direction.offset))
                        .min(end);
                    marks.push((at, direction.placement, mark));
                }
                onset += event.whole_notes(&time);
            }
        }
    }

    // A pedal asked for no side goes below the staff, above a sung one.
    let mut open: [Option<Open>; 2] = [None, None];
    for (at, placement, mark) in marks {
        let below = placement.map_or(!sung, |placement| placement == Placement::Below);
        let side = &mut open[usize::from(below)];
        match mark {
            Mark::Down => {
                if side.as_ref().is_some_and(|open| open.at == at) {
                    continue;
                }
                if let Some(open) = side.take() {
                    release(open, at, spans);
                }
                *side = Some(Open {
                    at,
                    changes: Vec::new(),
                });
            }
            Mark::Change => {
                if let Some(open) = side {
                    open.changes.push(at);
                }
            }
            Mark::Up => {
                if let Some(open) = side.take() {
                    release(open, at, spans);
                }
            }
        }
    }
    for open in open.into_iter().flatten() {
        release(open, end, spans);
    }
}

/// Puts the stretches of a pedal that comes up at `to`: one for each change.
/// Staves collect their voices one after the other, so `to` can lie before a
/// change or before the down itself; what lies there is left out.
fn release(open: Open, to: Tick, spans: &mut Vec<(Tick, Tick)>) {
    let mut from = open.at;
    let mut changes = open.changes;
    changes.sort_unstable();
    for change in changes {
        if change > from && change < to {
            spans.push((from, change));
            from = change + RETAKE;
        }
    }
    if from < to {
        spans.push((from, to));
    }
}
