//! Stage 1: laying already-timed spans onto measures.

use std::collections::HashMap;

use otofu_model::{Beats, Duration, NoteValue, TimeSignature};

use crate::metre::{interior_boundaries, is_compound};
use crate::{
    MetreMap, NoteAt, QuantiseError, Quantised, Settings, Span, WrittenEvent, WrittenMeasure,
};

/// Writes already-timed spans as a score.
///
/// A span that crosses a barline is split there and tied into the next
/// measure; within a measure, a span too long or too oddly placed to write as
/// one note is split at the strongest boundary it crosses and the pieces are
/// tied (rules N1–N3 and the split rule in `.claude/quantise-plan.md`). Every
/// note slot of a split chord is tied to the same slot of the next piece.
/// Silence is filled with rests from [`TimeSignature::rests`] over each
/// maximal silent gap; a later step replaces this with rests split at the
/// levels that must stay visible (dotted rests, compound beats shown whole).
///
/// Two rules are not yet implemented and are silently not applied: triplet
/// beats — an endpoint only a triplet grid could name is rejected as
/// [`QuantiseError::OffGrid`] rather than written — and `settings.soften_syncopations`
/// (N4), which would let a piece starting half a beat early cross an even beat
/// without splitting.
pub fn write<T: Clone>(
    metres: &MetreMap,
    spans: Vec<Span<T>>,
    _settings: &Settings,
) -> Result<Quantised<T>, QuantiseError> {
    for span in &spans {
        if span.onset < Beats::from_integer(0) {
            return Err(QuantiseError::NegativeOnset);
        }
        if !is_dyadic(span.onset) {
            return Err(QuantiseError::OffGrid { onset: span.onset });
        }
        if !is_dyadic(span.end) {
            return Err(QuantiseError::OffGrid { onset: span.end });
        }
    }
    if spans.is_empty() {
        return Ok(Quantised {
            measures: Vec::new(),
            ties: Vec::new(),
        });
    }

    let max_end = spans
        .iter()
        .map(|span| span.end)
        .fold(Beats::from_integer(0), |a, b| a.max(b));
    let (times, starts) = measures_covering(metres, max_end)?;
    let boundaries: Vec<Vec<(Beats, u8)>> = times.iter().map(interior_boundaries).collect();

    let pieces = split_spans(&spans, &times, &starts, &boundaries);
    let (measures, positions) = assemble(&times, &pieces);
    let ties = tie_pieces(&spans, &pieces, &positions);

    Ok(Quantised { measures, ties })
}

/// A whole-note length landing on the dyadic grid this step accepts — see
/// [`QuantiseError::OffGrid`].
fn is_dyadic(value: Beats) -> bool {
    (*value.denom() as u64).is_power_of_two()
}

/// The metre and start of every measure needed to reach `max_end`, repeating
/// the map's last metre past its final entry.
fn measures_covering(
    metres: &MetreMap,
    max_end: Beats,
) -> Result<(Vec<TimeSignature>, Vec<Beats>), QuantiseError> {
    let mut times = Vec::new();
    let mut starts = vec![Beats::from_integer(0)];
    let mut at = Beats::from_integer(0);
    while at < max_end {
        let time = metres.at(times.len());
        if !time.is_printed() {
            return Err(QuantiseError::FreeMetre);
        }
        at += time.measure_length();
        times.push(time);
        starts.push(at);
    }
    Ok((times, starts))
}

/// One piece a span was split into: where it sits, and which span and slot in
/// that span it continues — see [`tie_pieces`].
struct Piece<T> {
    span: usize,
    order: usize,
    measure: usize,
    /// Onset and end, both relative to the start of `measure`.
    start: Beats,
    end: Beats,
    notes: Vec<T>,
}

/// Splits every span at its barlines and then at the boundaries inside each
/// measure it lands in, in performance order.
fn split_spans<T: Clone>(
    spans: &[Span<T>],
    times: &[TimeSignature],
    starts: &[Beats],
    boundaries: &[Vec<(Beats, u8)>],
) -> Vec<Piece<T>> {
    let mut pieces = Vec::new();
    for (span_index, span) in spans.iter().enumerate() {
        let mut order = 0;
        let mut cursor = span.onset;
        while cursor < span.end {
            let measure = measure_at(starts, cursor);
            let measure_end = starts[measure + 1];
            let local_start = cursor - starts[measure];
            let local_end = span.end.min(measure_end) - starts[measure];
            for (start, end) in split_piece(
                local_start,
                local_end,
                &times[measure],
                &boundaries[measure],
            ) {
                pieces.push(Piece {
                    span: span_index,
                    order,
                    measure,
                    start,
                    end,
                    notes: span.notes.clone(),
                });
                order += 1;
            }
            cursor = starts[measure] + local_end;
        }
    }
    pieces
}

/// The measure whose span (as given by `starts`) contains `at`.
fn measure_at(starts: &[Beats], at: Beats) -> usize {
    starts
        .iter()
        .rposition(|start| *start <= at)
        .unwrap_or(0)
        .min(starts.len() - 2)
}

/// Splits one piece, local to its measure, into the pieces N1–N3 and the
/// split rule allow — see `.claude/quantise-plan.md`.
fn split_piece(
    p: Beats,
    e: Beats,
    time: &TimeSignature,
    boundaries: &[(Beats, u8)],
) -> Vec<(Beats, Beats)> {
    let measure_length = time.measure_length();
    let interior: Vec<(Beats, u8)> = boundaries
        .iter()
        .filter(|(pos, _)| *pos > p && *pos < e)
        .copied()
        .collect();

    if is_single_note(e - p)
        && n2_holds(level_of(p, measure_length, boundaries), &interior)
        && n3_holds(p, e, time, boundaries, !interior.is_empty())
    {
        return vec![(p, e)];
    }

    if interior.is_empty() {
        // N1 alone must have failed: nothing beat-or-stronger stands between
        // p and e to guide a split, so fall back to the greedy run `rests`
        // uses for silence, tied instead of separated.
        return greedy_split(p, e);
    }

    let min_level = interior.iter().map(|(_, level)| *level).min().unwrap();
    let candidates: Vec<Beats> = interior
        .iter()
        .filter(|(_, level)| *level == min_level)
        .map(|(pos, _)| *pos)
        .collect();
    let level_p = level_of(p, measure_length, boundaries);
    // On equal strength, splitting off the longer note first only makes sense
    // when p is already at least as strong as the boundary; otherwise the
    // earliest boundary is the only one p is allowed to reach at all.
    let split_at = if level_p <= min_level {
        *candidates.last().unwrap()
    } else {
        *candidates.first().unwrap()
    };

    let mut result = split_piece(p, split_at, time, boundaries);
    result.extend(split_piece(split_at, e, time, boundaries));
    result
}

/// N1, minus the triplet-beat exception this step does not implement: the
/// length is a plain or single-dotted value.
fn is_single_note(length: Beats) -> bool {
    single_value(length).is_some() || single_dotted_value(length).is_some()
}

fn single_value(length: Beats) -> Option<NoteValue> {
    NoteValue::ALL
        .into_iter()
        .find(|value| value.whole_notes() == length)
}

fn single_dotted_value(length: Beats) -> Option<NoteValue> {
    NoteValue::ALL
        .into_iter()
        .find(|value| value.whole_notes() * Beats::new(3, 2) == length)
}

/// A position's level: 0 at either edge of the measure, the level of the
/// boundary it coincides with, or "not a beat-or-stronger boundary at all" —
/// represented as worse than any real level, so N2 fails against it as it
/// should for an arbitrary, off-beat position.
fn level_of(x: Beats, measure_length: Beats, boundaries: &[(Beats, u8)]) -> u8 {
    if x == Beats::from_integer(0) || x == measure_length {
        return 0;
    }
    boundaries
        .iter()
        .find(|(pos, _)| *pos == x)
        .map_or(u8::MAX, |(_, level)| *level)
}

/// N2: every beat-or-stronger boundary strictly inside is no stronger than
/// where the piece starts.
fn n2_holds(level_p: u8, interior: &[(Beats, u8)]) -> bool {
    interior.iter().all(|(_, level)| level_p <= *level)
}

/// N3: a piece crossing a beat in a compound or additive metre must start and
/// end on a beat, a group, or a barline.
fn n3_holds(
    p: Beats,
    e: Beats,
    time: &TimeSignature,
    boundaries: &[(Beats, u8)],
    crosses_a_boundary: bool,
) -> bool {
    if !crosses_a_boundary || !(time.groups().len() > 1 || is_compound(time)) {
        return true;
    }
    let measure_length = time.measure_length();
    let aligned = |x: Beats| level_of(x, measure_length, boundaries) != u8::MAX;
    aligned(p) && aligned(e)
}

/// The run `rests` would write for this length, but as tied note pieces
/// rather than separate rests: the largest value that fits and whose start
/// aligns to it, repeated until the piece is consumed.
fn greedy_split(mut p: Beats, e: Beats) -> Vec<(Beats, Beats)> {
    let mut pieces = Vec::new();
    while p < e {
        let left = e - p;
        let value = NoteValue::ALL
            .into_iter()
            .find(|value| value.whole_notes() <= left && (p / value.whole_notes()).is_integer());
        let Some(value) = value else {
            // Finer than the shortest written value exists; not reachable
            // from the dyadic grid this step accepts, kept only so this
            // cannot loop forever.
            pieces.push((p, e));
            break;
        };
        let end = p + value.whole_notes();
        pieces.push((p, end));
        p = end;
    }
    pieces
}

/// The written duration for a piece that satisfied N1 — a plain or
/// single-dotted value, which is all [`split_piece`] ever produces.
fn duration_for(length: Beats) -> Duration {
    if let Some(value) = single_value(length) {
        Duration::new(value)
    } else if let Some(value) = single_dotted_value(length) {
        Duration::dotted(value, 1)
    } else {
        unreachable!("split_piece only ever emits a plain or single-dotted length")
    }
}

/// Where a piece — named by its span index and its order within that span —
/// ended up: the measure and event index [`tie_pieces`] ties to.
type PiecePositions = HashMap<(usize, usize), (usize, usize)>;

/// Lays every piece into its measure alongside rests for the silence around
/// it, and records where each piece landed for [`tie_pieces`].
fn assemble<T: Clone>(
    times: &[TimeSignature],
    pieces: &[Piece<T>],
) -> (Vec<WrittenMeasure<T>>, PiecePositions) {
    let mut positions = HashMap::new();
    let measures = times
        .iter()
        .enumerate()
        .map(|(measure_index, time)| {
            let mut local: Vec<&Piece<T>> = pieces
                .iter()
                .filter(|piece| piece.measure == measure_index)
                .collect();
            local.sort_by_key(|piece| piece.start);

            let mut events = Vec::new();
            let mut cursor = Beats::from_integer(0);
            for piece in local {
                if piece.start > cursor {
                    // Later step: split this gap at the levels that must stay
                    // visible before spelling each part, instead of spelling
                    // the whole gap at once.
                    push_rests(&mut events, time, cursor, piece.start - cursor);
                }
                events.push(WrittenEvent {
                    duration: duration_for(piece.end - piece.start),
                    notes: piece.notes.clone(),
                    tuplet_start: false,
                    tuplet_stop: false,
                });
                positions.insert((piece.span, piece.order), (measure_index, events.len() - 1));
                cursor = piece.end;
            }
            let measure_length = time.measure_length();
            if cursor < measure_length {
                push_rests(&mut events, time, cursor, measure_length - cursor);
            }

            WrittenMeasure {
                time: time.clone(),
                events,
            }
        })
        .collect();
    (measures, positions)
}

fn push_rests<T>(
    events: &mut Vec<WrittenEvent<T>>,
    time: &TimeSignature,
    from: Beats,
    length: Beats,
) {
    for duration in time.rests(from, length) {
        events.push(WrittenEvent {
            duration,
            notes: Vec::new(),
            tuplet_start: false,
            tuplet_stop: false,
        });
    }
}

/// Ties every consecutive pair of pieces the same span was split into, one
/// tie per note slot.
fn tie_pieces<T>(
    spans: &[Span<T>],
    pieces: &[Piece<T>],
    positions: &PiecePositions,
) -> Vec<(NoteAt, NoteAt)> {
    let mut by_span: Vec<Vec<&Piece<T>>> = vec![Vec::new(); spans.len()];
    for piece in pieces {
        by_span[piece.span].push(piece);
    }

    let mut ties = Vec::new();
    for (span_index, span) in spans.iter().enumerate() {
        let mut group = std::mem::take(&mut by_span[span_index]);
        group.sort_by_key(|piece| piece.order);
        for pair in group.windows(2) {
            let (previous, next) = (pair[0], pair[1]);
            let (previous_measure, previous_event) = positions[&(previous.span, previous.order)];
            let (next_measure, next_event) = positions[&(next.span, next.order)];
            for note in 0..span.notes.len() {
                ties.push((
                    NoteAt {
                        measure: previous_measure,
                        event: previous_event,
                        note,
                    },
                    NoteAt {
                        measure: next_measure,
                        event: next_event,
                        note,
                    },
                ));
            }
        }
    }
    ties
}
