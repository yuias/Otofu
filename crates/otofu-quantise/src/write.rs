//! Stage 1: laying already-timed spans onto measures.

use std::collections::HashMap;

use otofu_model::{Beats, Duration, NoteValue, TimeSignature, TupletRatio};

use crate::metre::{beat_edges, interior_boundaries, is_compound, is_simple_ungrouped};
use crate::{
    MetreMap, NoteAt, QuantiseError, Quantised, Settings, Span, WrittenEvent, WrittenMeasure,
};

/// Three notes in the time of two — the only ratio this step writes.
const TRIPLET: TupletRatio = TupletRatio::new(3, 2);

/// Writes already-timed spans as a score.
///
/// `spans` must already be sorted by `onset`, each with a non-empty `notes`
/// and an `end` strictly after its own `onset` and no later than the next
/// span's `onset` — see [`Span`]'s own preconditions. Violating any of these
/// is refused with the matching [`QuantiseError`] rather than silently
/// producing an overlong or malformed measure.
///
/// A span that crosses a barline is split there and tied into the next
/// measure; within a measure, a span too long or too oddly placed to write
/// as one note is split at the strongest boundary it crosses and the pieces
/// are tied (the N1–N3 and split rules below), unless
/// `settings.soften_syncopations` lets it cross an even-numbered beat
/// instead (N4). Every note slot of a split chord is tied to the same slot
/// of the next piece.
///
/// A beat with a span endpoint on a triplet grid strictly inside it — only
/// possible in a metre plain enough to have one (see
/// [`QuantiseError::OffGrid`]) — is a closed box: it is split off from its
/// neighbours, its own content is scaled 3/2 into a dyadic frame and written
/// with N1 only (no dotted tuplets), and its first and last event carry
/// `tuplet_start`/`tuplet_stop`.
///
/// Silence is filled with rests split at the levels that must stay visible —
/// compound beats, additive group starts, triplet-beat edges, and, in a
/// simple ungrouped metre, the middle of the bar — each segment spelled with
/// the real [`TimeSignature::rests`] where that reproduces it exactly, a
/// wide synthetic metre otherwise (avoiding a false [`Duration::Measure`]
/// and a bar-length cap that does not apply to a partial segment), and a
/// triplet segment scaled 3/2 like a triplet note. An adjacent (v, v/2) pair
/// — coarser first — is merged back into one dotted rest where the metre's
/// dotted-rest setting allows it and the merged range still passes N1–N3.
///
/// An empty `spans` answers no measures at all, unless `metres` was built
/// with [`MetreMap::with_measures`], in which case it answers that many
/// empty (whole-bar rest) measures instead.
pub fn write<T: Clone>(
    metres: &MetreMap,
    spans: Vec<Span<T>>,
    settings: &Settings,
) -> Result<Quantised<T>, QuantiseError> {
    write_with_graces(metres, spans, HashMap::new(), settings)
}

/// As [`write`], but attaches each span's graces — keyed by the span's own
/// position in `spans` — to the first piece that span was split into, the
/// same piece a grace visually sits before. Crate-private: only stage 2's
/// grace handling in `snap.rs` ever has a non-empty `graces_by_span` to
/// give; [`write`] itself always passes an empty one.
pub(crate) fn write_with_graces<T: Clone>(
    metres: &MetreMap,
    spans: Vec<Span<T>>,
    graces_by_span: HashMap<usize, Vec<T>>,
    settings: &Settings,
) -> Result<Quantised<T>, QuantiseError> {
    for span in &spans {
        if span.onset < Beats::from_integer(0) {
            return Err(QuantiseError::NegativeOnset);
        }
        if span.notes.is_empty() {
            return Err(QuantiseError::EmptyNotes);
        }
        if span.end <= span.onset {
            return Err(QuantiseError::EmptySpan);
        }
    }
    for pair in spans.windows(2) {
        if pair[0].onset > pair[1].onset {
            return Err(QuantiseError::SpansNotSorted);
        }
        if pair[0].end > pair[1].onset {
            return Err(QuantiseError::OverlappingSpans);
        }
    }
    if spans.is_empty() && metres.min_measures() == 0 {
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
    let edges: Vec<Vec<Beats>> = times.iter().map(beat_edges).collect();

    for span in &spans {
        check_on_grid(span.onset, &times, &starts, &edges)?;
        check_on_grid(span.end, &times, &starts, &edges)?;
    }

    let triplet_beats = detect_triplet_beats(&spans, &times, &starts, &edges);
    check_triplet_scaling(&spans, &starts, &triplet_beats)?;

    let pieces = split_spans(
        &spans,
        &times,
        &starts,
        &boundaries,
        &triplet_beats,
        settings,
    );
    let (measures, positions) = assemble(
        &times,
        &pieces,
        &boundaries,
        &triplet_beats,
        settings,
        &graces_by_span,
    );
    let ties = tie_pieces(&spans, &pieces, &positions);

    Ok(Quantised { measures, ties })
}

/// The values, to be tied in this order, that a note sounding from `from` to
/// `to` of one measure under `time` is written with, split where the metre
/// asks. `None` where either end is not a multiple of a 256th, or the note has
/// no length.
pub fn tied_values(time: &TimeSignature, from: Beats, to: Beats) -> Option<Vec<Duration>> {
    if !is_dyadic(from) || !is_dyadic(to) || from >= to {
        return None;
    }
    let settings = Settings::default();
    Some(
        split_piece(from, to, time, &interior_boundaries(time), &settings)
            .into_iter()
            .map(|(start, end)| duration_for(end - start))
            .collect(),
    )
}

/// The shortest value this step ever writes as a plain note or rest
/// ([`NoteValue::TwoHundredFiftySixth`]), as its own denominator: the bound
/// [`is_dyadic`] and [`is_triplet_dyadic`] enforce so that nothing finer ever
/// reaches [`duration_for`] or [`split_triplet_piece`]'s `expect`.
const SHORTEST_DYADIC_DENOM: i64 = 256;

/// A whole-note length landing on the plain half of the grid this step
/// accepts: a power-of-two denominator no finer than the shortest value this
/// step ever writes.
///
/// `pub(crate)`: stage 2's Space Notes Evenly reuses this bound to check a
/// beat's own spacing is writable before ever handing `write` a span built
/// from it.
pub(crate) fn is_dyadic(value: Beats) -> bool {
    let denom = *value.denom();
    (denom as u64).is_power_of_two() && denom <= SHORTEST_DYADIC_DENOM
}

/// A whole-note length landing on the triplet half of the grid: a
/// denominator of 3·2^k, the only other shape [`QuantiseError::OffGrid`]
/// allows, and only inside a triplet beat — bounded the same way
/// [`is_dyadic`] is, since a triplet piece is scaled 3/2 into that same
/// dyadic frame before it is written, and 3/2 of anything finer than this
/// bound would itself be unwritable.
///
/// `pub(crate)`: see [`is_dyadic`].
pub(crate) fn is_triplet_dyadic(value: Beats) -> bool {
    let denom = *value.denom() as u64;
    denom.is_multiple_of(3)
        && (denom / 3).is_power_of_two()
        && denom <= 3 * SHORTEST_DYADIC_DENOM as u64 / 2
}

/// Refuses a span endpoint that lies inside a triplet beat but would scale,
/// relative to that beat's own start, to a piece finer than this step ever
/// writes.
///
/// Bounding each endpoint on its own ([`is_dyadic`], [`is_triplet_dyadic`],
/// used by [`check_on_grid`]) is not enough: a beat mixing a dyadic endpoint
/// from one span with a triplet-dyadic endpoint from another can still scale
/// to a fragment neither bound alone rules out, which is exactly what would
/// otherwise reach [`split_triplet_piece`]'s `expect`.
fn check_triplet_scaling<T>(
    spans: &[Span<T>],
    starts: &[Beats],
    triplet_beats: &[Vec<(Beats, Beats)>],
) -> Result<(), QuantiseError> {
    let scale = Beats::new(3, 2);
    for span in spans {
        for &point in &[span.onset, span.end] {
            let measure = measure_at(starts, point);
            let local = point - starts[measure];
            let box_start = triplet_beats[measure]
                .iter()
                .find(|&&(start, end)| start <= local && local <= end)
                .map(|&(start, _)| start);
            if let Some(box_start) = box_start
                && !is_dyadic((local - box_start) * scale)
            {
                return Err(QuantiseError::OffGrid { at: point });
            }
        }
    }
    Ok(())
}

/// The metre and start of every measure needed to reach `max_end` (or,
/// where [`MetreMap::with_measures`] asked for more, at least that many
/// measures), repeating the map's last metre past its final entry.
///
/// `pub(crate)` rather than private: stage 2 needs the same measure layout to
/// size its per-beat grids before any span exists for `write` itself to size
/// them from.
pub(crate) fn measures_covering(
    metres: &MetreMap,
    max_end: Beats,
) -> Result<(Vec<TimeSignature>, Vec<Beats>), QuantiseError> {
    let mut times = Vec::new();
    let mut starts = vec![Beats::from_integer(0)];
    let mut at = Beats::from_integer(0);
    while at < max_end || times.len() < metres.min_measures() {
        let time = metres.at(times.len());
        if !time.is_printed() {
            return Err(QuantiseError::FreeMetre);
        }
        if time.beats() == 0 || time.beat_type() == 0 {
            return Err(QuantiseError::ZeroLengthMetre);
        }
        at += time.measure_length();
        times.push(time);
        starts.push(at);
    }
    Ok((times, starts))
}

/// Refuses an endpoint off the grid stage 1 accepts: dyadic anywhere, or on
/// the triplet grid strictly inside a beat of a metre plain enough to have
/// one — see [`QuantiseError::OffGrid`].
fn check_on_grid(
    position: Beats,
    times: &[TimeSignature],
    starts: &[Beats],
    edges: &[Vec<Beats>],
) -> Result<(), QuantiseError> {
    let measure = measure_at(starts, position);
    let local = position - starts[measure];
    if is_dyadic(local) {
        return Ok(());
    }
    let strictly_inside_a_beat = edges[measure]
        .windows(2)
        .any(|w| w[0] < local && local < w[1]);
    if is_triplet_dyadic(local) && is_simple_ungrouped(&times[measure]) && strictly_inside_a_beat {
        return Ok(());
    }
    Err(QuantiseError::OffGrid { at: position })
}

/// Every triplet beat in every measure: a beat box, in a metre plain enough
/// to have one, that some span endpoint lands strictly inside on the triplet
/// grid — the closed box a piece is split at before N1–N3 ever run.
fn detect_triplet_beats<T>(
    spans: &[Span<T>],
    times: &[TimeSignature],
    starts: &[Beats],
    edges: &[Vec<Beats>],
) -> Vec<Vec<(Beats, Beats)>> {
    // Bucketing each span endpoint by the one window it can trigger, rather
    // than rescanning every span for every window of every measure, is what
    // keeps this proportional to the spans and measures actually given
    // instead of their product.
    let mut hits: Vec<Vec<usize>> = vec![Vec::new(); times.len()];
    for span in spans {
        for &point in &[span.onset, span.end] {
            let measure = measure_at(starts, point);
            if !is_simple_ungrouped(&times[measure]) {
                continue;
            }
            let local = point - starts[measure];
            if !is_triplet_dyadic(local) {
                continue;
            }
            // No triplet-dyadic local ever lands exactly on an edge (edges
            // are all dyadic), so the edge just past `local` always brackets
            // the window it sits strictly inside.
            let window = edges[measure].partition_point(|edge| *edge <= local);
            if window > 0 && window < edges[measure].len() {
                hits[measure].push(window - 1);
            }
        }
    }

    hits.into_iter()
        .enumerate()
        .map(|(measure, mut windows)| {
            windows.sort_unstable();
            windows.dedup();
            windows
                .into_iter()
                .map(|w| (edges[measure][w], edges[measure][w + 1]))
                .collect()
        })
        .collect()
}

/// The measure whose span (as given by `starts`) contains `at`.
///
/// `starts` is strictly increasing (a zero-length metre is refused before
/// this is ever built), so the last index with `starts[i] <= at` — what a
/// linear `rposition` scan used to find one measure at a time — is a binary
/// search: `partition_point` finds the first index past that run.
///
/// `pub(crate)`: stage 2 places a snapped onset or end by the same rule.
pub(crate) fn measure_at(starts: &[Beats], at: Beats) -> usize {
    starts
        .partition_point(|start| *start <= at)
        .saturating_sub(1)
        .min(starts.len() - 2)
}

/// One piece a span was split into: where it sits, and which span and slot
/// in that span it continues — see [`tie_pieces`].
struct Piece<T> {
    span: usize,
    order: usize,
    measure: usize,
    /// Onset and end, both relative to the start of `measure`.
    start: Beats,
    end: Beats,
    duration: Duration,
    notes: Vec<T>,
}

/// Splits every span at its barlines, then at the triplet-beat edges it
/// crosses, then by the ordinary rules or the triplet routine as each
/// resulting range calls for, in that order.
fn split_spans<T: Clone>(
    spans: &[Span<T>],
    times: &[TimeSignature],
    starts: &[Beats],
    boundaries: &[Vec<(Beats, u8)>],
    triplet_beats: &[Vec<(Beats, Beats)>],
    settings: &Settings,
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

            for (start, end, in_triplet) in
                split_at_triplet_edges(local_start, local_end, &triplet_beats[measure])
            {
                let split: Vec<(Beats, Beats, Duration)> = match in_triplet {
                    Some(beat_start) => split_triplet_piece(start, end, beat_start),
                    None => {
                        split_piece(start, end, &times[measure], &boundaries[measure], settings)
                            .into_iter()
                            .map(|(s, e)| (s, e, duration_for(e - s)))
                            .collect()
                    }
                };
                for (start, end, duration) in split {
                    pieces.push(Piece {
                        span: span_index,
                        order,
                        measure,
                        start,
                        end,
                        duration,
                        notes: span.notes.clone(),
                    });
                    order += 1;
                }
            }
            cursor = starts[measure] + local_end;
        }
    }
    pieces
}

/// Splits `[p, e)` at the edges of every triplet beat it crosses — a forced
/// split ranking above N1–N3, like a barline — and names, for each resulting
/// range, the start of the triplet beat it lies inside, if any.
fn split_at_triplet_edges(
    p: Beats,
    e: Beats,
    triplet_beats: &[(Beats, Beats)],
) -> Vec<(Beats, Beats, Option<Beats>)> {
    let mut points = vec![p, e];
    for &(start, end) in triplet_beats {
        if start > p && start < e {
            points.push(start);
        }
        if end > p && end < e {
            points.push(end);
        }
    }
    points.sort();
    points.dedup();
    points
        .windows(2)
        .map(|w| {
            let in_triplet = triplet_beats
                .iter()
                .find(|&&(start, end)| start <= w[0] && w[1] <= end)
                .map(|&(start, _)| start);
            (w[0], w[1], in_triplet)
        })
        .collect()
}

/// Splits one piece known to lie inside one triplet beat: scales it 3/2 into
/// the beat's dyadic writing frame and splits it greedily into the largest
/// plain value that fits at each step — N1 alone, never a dotted value — and
/// attaches the ratio.
///
/// Uses [`triplet_greedy_split`] rather than [`greedy_split`]: a triplet box
/// is tied on its own terms once split off from the metre, so a piece that
/// N1 alone would allow whole must not be broken up further just because it
/// does not start on that value's own grid the way a note reached by the
/// ordinary beat-boundary rules must.
fn split_triplet_piece(p: Beats, e: Beats, beat_start: Beats) -> Vec<(Beats, Beats, Duration)> {
    let scale = Beats::new(3, 2);
    let scaled = triplet_greedy_split((p - beat_start) * scale, (e - beat_start) * scale);
    let mut cursor = p;
    scaled
        .into_iter()
        .map(|(scaled_start, scaled_end)| {
            let value = single_value(scaled_end - scaled_start)
                .expect("triplet_greedy_split only ever emits a plain value");
            let start = cursor;
            let end = start + (scaled_end - scaled_start) / scale;
            cursor = end;
            (start, end, Duration::new(value).with_tuplet(TRIPLET))
        })
        .collect()
}

/// Splits one piece, local to its measure, into what the N1–N3 and split
/// rules below (and N4, where `settings` allows it) allow.
fn split_piece(
    p: Beats,
    e: Beats,
    time: &TimeSignature,
    boundaries: &[(Beats, u8)],
    settings: &Settings,
) -> Vec<(Beats, Beats)> {
    let measure_length = time.measure_length();
    let interior: Vec<(Beats, u8)> = boundaries
        .iter()
        .filter(|(pos, _)| *pos > p && *pos < e)
        .copied()
        .collect();

    if fits_as_one(p, e, time, boundaries, &interior, settings) {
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

    let mut result = split_piece(p, split_at, time, boundaries, settings);
    result.extend(split_piece(split_at, e, time, boundaries, settings));
    result
}

/// N1–N3, plus N4 (Soften Syncopations) where `settings` allows it: whether
/// `[p, e)` may be written as one piece rather than split — also the test a
/// dotted-rest merge runs on its candidate merged range, minus N4, which
/// only ever softens a *note* crossing a beat.
fn fits_as_one(
    p: Beats,
    e: Beats,
    time: &TimeSignature,
    boundaries: &[(Beats, u8)],
    interior: &[(Beats, u8)],
    settings: &Settings,
) -> bool {
    note_fits(p, e, time, boundaries, interior) || softens(p, e, time, interior, settings)
}

/// N1–N3 alone.
fn note_fits(
    p: Beats,
    e: Beats,
    time: &TimeSignature,
    boundaries: &[(Beats, u8)],
    interior: &[(Beats, u8)],
) -> bool {
    if !is_single_note(e - p) {
        return false;
    }
    let level_p = level_of(p, time.measure_length(), boundaries);
    n2_holds(level_p, interior) && n3_holds(p, e, time, boundaries, !interior.is_empty())
}

/// N4: a piece exactly one beat long, starting half a beat before an
/// even-numbered beat — an odd multiple of the beat from the bar start, since
/// beat 1 sits at 0 — may cross that beat rather than being split and tied
/// there. Never in a compound or additive metre, where "beat" does not name
/// one uniform unit for "even-numbered" to count against, and never across a
/// boundary stronger than an ordinary beat (level 2) — the middle of the
/// bar, promoted to level 1 in a metre such as 6/4 or 10/4, must still split
/// and tie even where it happens to fall on an odd-numbered beat.
fn softens(
    p: Beats,
    e: Beats,
    time: &TimeSignature,
    interior: &[(Beats, u8)],
    settings: &Settings,
) -> bool {
    if !settings.soften_syncopations || !is_simple_ungrouped(time) {
        return false;
    }
    let [(b, level)] = interior[..] else {
        return false;
    };
    if level != 2 {
        return false;
    }
    let beat = time.beat_length();
    e - p == beat && p == b - beat / Beats::from_integer(2) && (b / beat).to_integer() % 2 == 1
}

/// N1, minus the triplet-beat exception: the length is a plain or
/// single-dotted value.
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
            // from the grid this step accepts, kept only so this cannot loop
            // forever.
            pieces.push((p, e));
            break;
        };
        let end = p + value.whole_notes();
        pieces.push((p, end));
        p = end;
    }
    pieces
}

/// Splits `[p, e)` into the largest plain value that fits the remainder at
/// each step, with no alignment requirement: the run [`split_triplet_piece`]
/// uses inside a triplet beat, where N1 alone governs and a piece does not
/// answer to the metre's own beat grid the way [`greedy_split`]'s output
/// must.
fn triplet_greedy_split(mut p: Beats, e: Beats) -> Vec<(Beats, Beats)> {
    let mut pieces = Vec::new();
    while p < e {
        let left = e - p;
        let value = NoteValue::ALL
            .into_iter()
            .find(|value| value.whole_notes() <= left);
        let Some(value) = value else {
            // Finer than the shortest written value exists; not reachable
            // from the grid this step accepts (`check_triplet_scaling`
            // refuses it), kept only so this cannot loop forever.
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

/// What one measure's rest-filling needs besides the gap itself — bundled so
/// [`push_rest_segments`] takes one reference instead of four.
struct MeasureContext<'a> {
    time: &'a TimeSignature,
    boundaries: &'a [(Beats, u8)],
    triplet_beats: &'a [(Beats, Beats)],
    settings: &'a Settings,
}

/// Lays every piece into its measure alongside rests for the silence around
/// it, and records where each piece landed for [`tie_pieces`]. A span's
/// graces (`graces_by_span`, keyed by its own index into the spans `write`
/// was given) land only on the first piece it was split into.
fn assemble<T: Clone>(
    times: &[TimeSignature],
    pieces: &[Piece<T>],
    boundaries: &[Vec<(Beats, u8)>],
    triplet_beats: &[Vec<(Beats, Beats)>],
    settings: &Settings,
    graces_by_span: &HashMap<usize, Vec<T>>,
) -> (Vec<WrittenMeasure<T>>, PiecePositions) {
    // Bucketing every piece by its measure once, rather than filtering the
    // whole list again for each measure, keeps this proportional to the
    // measures and pieces actually given instead of their product.
    let mut pieces_by_measure: Vec<Vec<&Piece<T>>> = vec![Vec::new(); times.len()];
    for piece in pieces {
        pieces_by_measure[piece.measure].push(piece);
    }

    let mut positions = HashMap::new();
    let measures = times
        .iter()
        .zip(pieces_by_measure)
        .enumerate()
        .map(|(measure_index, (time, mut local))| {
            local.sort_by_key(|piece| piece.start);

            if local.is_empty() {
                return WrittenMeasure {
                    time: time.clone(),
                    events: vec![WrittenEvent {
                        duration: Duration::Measure,
                        notes: Vec::new(),
                        graces: Vec::new(),
                        tuplet_start: false,
                        tuplet_stop: false,
                    }],
                };
            }

            let context = MeasureContext {
                time,
                boundaries: &boundaries[measure_index],
                triplet_beats: &triplet_beats[measure_index],
                settings,
            };

            let mut events: Vec<WrittenEvent<T>> = Vec::new();
            let mut spans: Vec<(Beats, Beats)> = Vec::new();
            let mut cursor = Beats::from_integer(0);
            for piece in local {
                if piece.start > cursor {
                    push_rest_segments(&mut events, &mut spans, &context, cursor, piece.start);
                }
                spans.push((piece.start, piece.end));
                // Graces sit before a span's own first piece only — a piece
                // split off later by a barline or an interior boundary is a
                // continuation, not where the grace was performed.
                let graces = if piece.order == 0 {
                    graces_by_span.get(&piece.span).cloned().unwrap_or_default()
                } else {
                    Vec::new()
                };
                events.push(WrittenEvent {
                    duration: piece.duration,
                    notes: piece.notes.clone(),
                    graces,
                    tuplet_start: false,
                    tuplet_stop: false,
                });
                positions.insert((piece.span, piece.order), (measure_index, events.len() - 1));
                cursor = piece.end;
            }
            let measure_length = time.measure_length();
            if cursor < measure_length {
                push_rest_segments(&mut events, &mut spans, &context, cursor, measure_length);
            }

            flag_triplet_edges(&mut events, &spans, &triplet_beats[measure_index]);

            WrittenMeasure {
                time: time.clone(),
                events,
            }
        })
        .collect();
    (measures, positions)
}

/// Splits one silent gap at the levels that must stay visible — compound
/// beats, additive group starts, triplet-beat edges, and, in a simple
/// ungrouped metre, the middle of the bar — spells each segment, and merges
/// an adjacent (v, v/2) pair back into a dotted rest where the metre's
/// setting and N1–N3 allow.
fn push_rest_segments<T>(
    events: &mut Vec<WrittenEvent<T>>,
    spans: &mut Vec<(Beats, Beats)>,
    context: &MeasureContext<'_>,
    from: Beats,
    to: Beats,
) {
    let time = context.time;
    let boundaries = context.boundaries;
    let triplet_beats = context.triplet_beats;

    let mut points: Vec<Beats> = if is_simple_ungrouped(time) {
        boundaries
            .iter()
            .filter(|(_, level)| *level == 1)
            .map(|(pos, _)| *pos)
            .collect()
    } else {
        boundaries.iter().map(|(pos, _)| *pos).collect()
    };
    for &(start, end) in triplet_beats {
        points.push(start);
        points.push(end);
    }
    points.retain(|point| *point > from && *point < to);
    points.sort();
    points.dedup();

    let mut durations: Vec<Duration> = Vec::new();
    let mut cursor = from;
    for point in points.into_iter().chain(std::iter::once(to)) {
        let segment_from = cursor;
        let segment_len = point - cursor;
        cursor = point;
        if segment_len <= Beats::from_integer(0) {
            continue;
        }
        let in_triplet = triplet_beats
            .iter()
            .any(|&(start, end)| start <= segment_from && point <= end);
        if in_triplet {
            durations.extend(triplet_rests(segment_len));
        } else if is_simple_ungrouped(time) {
            durations.extend(time.rests(segment_from, segment_len));
        } else {
            // A synthetic, far wider metre: the real one's own measure length
            // would either wrongly trigger `Duration::Measure` for a segment
            // that only looks like a whole bar, or cap a value that only the
            // bar, not this segment, is too short for. Phased from the start
            // of the beat (compound) or group (additive) the segment begins
            // in, not from 0, so a rest is never asked to start at a position
            // finer than its own value would allow within that unit.
            let unit_start = boundaries
                .iter()
                .map(|(pos, _)| *pos)
                .filter(|pos| *pos <= segment_from)
                .fold(Beats::from_integer(0), |acc, pos| acc.max(pos));
            durations
                .extend(TimeSignature::new(8, 1).rests(segment_from - unit_start, segment_len));
        }
    }

    let merged = merge_dotted_rests(durations, from, context);

    let mut position = from;
    for duration in merged {
        let length = duration.whole_notes(time);
        spans.push((position, position + length));
        events.push(WrittenEvent {
            duration,
            notes: Vec::new(),
            graces: Vec::new(),
            tuplet_start: false,
            tuplet_stop: false,
        });
        position += length;
    }
}

/// Rests for a segment of silence known to lie inside one triplet beat:
/// scaled 3/2 into the beat's dyadic writing frame and spelled with the same
/// wide synthetic metre a compound or additive segment uses, then carrying
/// the triplet ratio a note in the same beat does.
fn triplet_rests(length: Beats) -> Vec<Duration> {
    let scaled = length * Beats::new(3, 2);
    TimeSignature::new(8, 1)
        .rests(Beats::from_integer(0), scaled)
        .into_iter()
        .map(|duration| duration.with_tuplet(TRIPLET))
        .collect()
}

/// A left-to-right pass merging each adjacent (v, v/2) pair — coarser before
/// finer, never the reverse — into one dotted rest, where the metre's
/// dotted-rest setting allows a dotted rest at all and the merged range still
/// passes N1–N3.
fn merge_dotted_rests(
    durations: Vec<Duration>,
    from: Beats,
    context: &MeasureContext<'_>,
) -> Vec<Duration> {
    let time = context.time;
    let boundaries = context.boundaries;
    let allowed = if is_compound(time) {
        context.settings.allow_dotted_rests_in_compound_meters
    } else {
        context.settings.allow_dotted_rests_in_simple_meters
    };
    if !allowed {
        return durations;
    }

    let mut positions = Vec::with_capacity(durations.len() + 1);
    let mut at = from;
    positions.push(at);
    for duration in &durations {
        at += duration.whole_notes(time);
        positions.push(at);
    }

    let mut merged = Vec::new();
    let mut i = 0;
    while i < durations.len() {
        let coarser_then_finer = i + 1 < durations.len()
            && matches!(
                (durations[i].value(), durations[i + 1].value()),
                (Some(coarser), Some(finer))
                    if durations[i].dots() == 0
                        && durations[i].tuplet().is_none()
                        && durations[i + 1].dots() == 0
                        && durations[i + 1].tuplet().is_none()
                        && finer.whole_notes() * Beats::from_integer(2) == coarser.whole_notes()
            );
        if coarser_then_finer {
            let p = positions[i];
            let e = positions[i + 2];
            let interior: Vec<(Beats, u8)> = boundaries
                .iter()
                .filter(|(pos, _)| *pos > p && *pos < e)
                .copied()
                .collect();
            if note_fits(p, e, time, boundaries, &interior) {
                merged.push(Duration::dotted(durations[i].value().unwrap(), 1));
                i += 2;
                continue;
            }
        }
        merged.push(durations[i]);
        i += 1;
    }
    merged
}

/// Marks the first and last event inside each triplet beat box — the ones a
/// tuplet bracket starts and stops on — using the absolute span each event
/// landed at.
fn flag_triplet_edges<T>(
    events: &mut [WrittenEvent<T>],
    spans: &[(Beats, Beats)],
    triplet_beats: &[(Beats, Beats)],
) {
    for &(box_start, box_end) in triplet_beats {
        let inside: Vec<usize> = spans
            .iter()
            .enumerate()
            .filter(|(_, span)| box_start <= span.0 && span.1 <= box_end)
            .map(|(index, _)| index)
            .collect();
        if let (Some(&first), Some(&last)) = (inside.first(), inside.last()) {
            events[first].tuplet_start = true;
            events[last].tuplet_stop = true;
        }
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
