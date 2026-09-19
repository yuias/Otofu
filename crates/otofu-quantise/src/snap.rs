//! Stage 2: snapping a performance onto the grid stage 1 writes.
//!
//! [`quantise`] never hands [`write`](crate::write::write) an onset or end
//! `write` would refuse with [`QuantiseError::OffGrid`]. Every dyadic step
//! this module chooses divides a beat's own length, and a beat's own start
//! (relative to its measure) is itself always dyadic — the sum of any number
//! of beat lengths from the bar start — so a dyadic snap is dyadic relative
//! to the bar too, exactly what `write` checks for. A triplet step is only
//! ever chosen for a beat [`is_simple_ungrouped`] already allows one on, and
//! a triplet-grid point is only ever produced strictly inside that same beat
//! (see [`round_to_grid`] and the `end <= onset` fallback in [`snap_note`],
//! which reads the step off the beat the *snapped* onset landed in rather
//! than the beat the raw onset fell in, since rounding can move an onset
//! into its neighbour) — exactly the other shape `write` accepts. No third
//! shape is ever built.

use otofu_model::{Beats, TimeSignature};

use crate::metre::is_simple_ungrouped;
use crate::write::{self, measure_at, measures_covering};
use crate::{MetreMap, Performed, QuantiseError, Quantised, Rhythm, Settings, Span};

/// How much better a triplet reading must fit a beat's onsets than a dyadic
/// one before that beat is read as a triplet — a value to tune against real
/// performances, not yet checked against any.
const BETA: Beats = Beats::new_raw(3, 5);

/// Snaps a performance onto the grid [`write`](crate::write::write) accepts,
/// then writes it.
///
/// In order: notes performed shorter than
/// [`Settings::remove_notes_smaller_than`] are dropped; the metre map is
/// walked out to the last surviving note's end; each beat gets a dyadic grid
/// and, where [`Settings::rhythm`] and the metre allow one, a triplet grid,
/// chosen by which fits that beat's onsets better; every onset and end snaps
/// to the grid of whichever beat it falls in; notes landing on the same
/// onset become a chord, its end the longest member's; one voice never
/// overlaps itself; and, where [`Settings::minimize_number_of_rests`] asks
/// for it, a gap shorter than a beat (though it may itself cross one),
/// inside one measure, not starting on the measure's first beat, is closed
/// by extending the note before it rather than written as a rest of its own.
///
/// An empty `notes` (or one where every note is dropped as too short)
/// answers no measures at all, unless `metres` was built with
/// [`MetreMap::with_measures`], in which case it answers that many empty
/// (whole-bar rest) measures instead — the same rule [`write`] follows for
/// an empty `spans`, since this falls through to it.
pub fn quantise<T: Clone>(
    metres: &MetreMap,
    notes: Vec<Performed<T>>,
    settings: &Settings,
) -> Result<Quantised<T>, QuantiseError> {
    for note in &notes {
        if note.onset < Beats::from_integer(0) {
            return Err(QuantiseError::NegativeOnset);
        }
    }

    let notes: Vec<Performed<T>> = notes
        .into_iter()
        .filter(|note| note.length >= settings.remove_notes_smaller_than)
        .collect();

    if notes.is_empty() {
        // `Span::notes` is never empty, so there is no span this step could
        // hand `write` to stand for a bar of silence: an empty performance
        // answers no measures at all, the same as `write` already answers
        // for an empty span list — unless `metres` was built with
        // `MetreMap::with_measures`, in which case `write` pads to that many
        // instead.
        return write::write(metres, Vec::new(), settings);
    }

    let raw_max_end = notes
        .iter()
        .map(|note| note.onset + note.length)
        .fold(Beats::from_integer(0), |a, b| a.max(b));
    let (times, starts) = measures_with_headroom(metres, raw_max_end)?;

    let beats = build_beats(&times, &starts, &notes, settings);

    let snapped: Vec<Snapped<T>> = notes.iter().map(|note| snap_note(note, &beats)).collect();

    let mut spans = build_spans(snapped);
    truncate_to_next_onset(&mut spans);
    if settings.minimize_number_of_rests {
        fill_short_gaps(&mut spans, &times, &starts);
    }

    write::write(metres, spans, settings)
}

/// The measure layout out to `raw_max_end`, padded by one more measure of
/// whatever metre is in force there.
///
/// A snapped onset or end can land up to half a grid step past its raw
/// position — always far less than one measure — so the padding guarantees
/// every snap in this step lands inside a measure [`build_beats`] already
/// knows about, never past the edge [`measure_at`] and [`beat_at`] clamp to.
fn measures_with_headroom(
    metres: &MetreMap,
    raw_max_end: Beats,
) -> Result<(Vec<TimeSignature>, Vec<Beats>), QuantiseError> {
    let (probe, _) = measures_covering(metres, raw_max_end)?;
    let last_metre = probe.last().cloned().unwrap_or_else(|| metres.at(0));
    if !last_metre.is_printed() {
        return Err(QuantiseError::FreeMetre);
    }
    measures_covering(metres, raw_max_end + last_metre.measure_length())
}

/// The grid one beat was chosen to snap onto.
#[derive(Debug, Clone, Copy)]
enum Grid {
    Dyadic(Beats),
    Triplet(Beats),
}

impl Grid {
    fn step(self) -> Beats {
        match self {
            Self::Dyadic(step) | Self::Triplet(step) => step,
        }
    }
}

/// One beat's absolute start and the grid chosen for it — the end is never
/// needed again once [`build_beats`] has used it to size that grid.
struct BeatInfo {
    start: Beats,
    grid: Grid,
}

/// Every beat box of a measure, for grid purposes.
///
/// The metre's own beat, dotted where the metre is compound — except in an
/// additive metre, where this uses the beat_type unit rather than an uneven
/// group, so a grid never has to change shape mid-group.
fn beat_boxes(time: &TimeSignature) -> Vec<(Beats, Beats)> {
    let step = if time.groups().len() > 1 {
        Beats::new(1, time.beat_type().max(1) as i64)
    } else {
        time.beat_length()
    };
    let measure_length = time.measure_length();
    let mut boxes = Vec::new();
    let mut at = Beats::from_integer(0);
    while at < measure_length {
        boxes.push((at, at + step));
        at += step;
    }
    boxes
}

/// The dyadic step for a beat of this length: `smallest`, or, where that
/// does not divide the beat evenly, the largest dyadic value that does.
///
/// A dyadic value divides another exactly when its own denominator (already
/// a power of two) is at least the beat's — so the finer of the two beat
/// lengths, compared directly, is already the answer.
fn dyadic_step(beat_len: Beats, smallest: Beats) -> Beats {
    let elementary = Beats::new(1, *beat_len.denom());
    smallest.min(elementary)
}

/// The triplet step for a beat of this length, if one exists: `beat /
/// (3*2^j)` for the largest `j` that keeps the step at least `s` — the
/// finest triplet reading still coarse enough to write.
fn triplet_step(beat_len: Beats, s: Beats) -> Option<Beats> {
    let mut t = beat_len / Beats::from_integer(3);
    if t < s {
        return None;
    }
    loop {
        let finer = t / Beats::from_integer(2);
        if finer < s {
            break;
        }
        t = finer;
    }
    Some(t)
}

/// How far apart two positions are — `Beats` (`Ratio<i64>`) carries no `abs`
/// of its own in scope here, and the gap is never needed signed.
fn distance(a: Beats, b: Beats) -> Beats {
    if a < b { b - a } else { a - b }
}

/// The nearest point of the grid `origin, origin + step, origin + 2*step,
/// …` to `x`, ties rounding away from `origin`.
fn round_to_grid(x: Beats, origin: Beats, step: Beats) -> Beats {
    let offset = x - origin;
    let numerator = offset.numer() * step.denom();
    let denominator = offset.denom() * step.numer();
    let n = numerator.div_euclid(denominator);
    let r = numerator.rem_euclid(denominator);
    let k = if 2 * r >= denominator { n + 1 } else { n };
    origin + step * Beats::from_integer(k)
}

/// Every beat across every measure `times` names, each with the grid chosen
/// for it: a dyadic step always, and a triplet step where
/// [`Settings::rhythm`] and the metre allow one and it fits that beat's
/// onsets better than the dyadic reading.
fn build_beats<T>(
    times: &[TimeSignature],
    starts: &[Beats],
    notes: &[Performed<T>],
    settings: &Settings,
) -> Vec<BeatInfo> {
    let smallest = settings.smallest_note_value.whole_notes();
    // Sorted once, up front: `choose_grid` then finds each beat's onsets by
    // binary search instead of rescanning every note for every beat.
    let mut onsets: Vec<Beats> = notes.iter().map(|note| note.onset).collect();
    onsets.sort();
    times
        .iter()
        .enumerate()
        .flat_map(|(measure, time)| {
            let measure_start = starts[measure];
            let simple = is_simple_ungrouped(time);
            beat_boxes(time)
                .into_iter()
                .map(move |(local_start, local_end)| {
                    (
                        measure_start + local_start,
                        measure_start + local_end,
                        simple,
                    )
                })
                .collect::<Vec<_>>()
        })
        .map(|(start, end, simple)| {
            let s = dyadic_step(end - start, smallest);
            // Spaced beats are not placed yet, so a triplet reading is chosen
            // the same way Mix Rhythms chooses one.
            let t = if simple
                && matches!(
                    settings.rhythm,
                    Rhythm::MixRhythms | Rhythm::SpaceNotesEvenlyInBeat
                ) {
                triplet_step(end - start, s)
            } else {
                None
            };
            let grid = choose_grid(&onsets, start, end, s, t);
            BeatInfo { start, grid }
        })
        .collect()
}

/// The dyadic or triplet grid a beat fits better: only a beat with at least
/// two *distinct* onsets in its window and a triplet error under `BETA`
/// times its dyadic error is read as a triplet.
///
/// A chord's notes share one onset and must count as one, not as many as it
/// has notes — otherwise a two-note chord alone could satisfy "at least two
/// onsets" and a triplet error of zero would always win. Deduped by exact
/// equality rather than by grouping onsets that merely land close together:
/// two performed onsets close enough to differ but not equal already carry
/// the timing information a grid choice is meant to read.
///
/// `sorted_onsets` is every note's onset across the whole piece, sorted once
/// by the caller: binary-searching a beat's own window in it, rather than
/// filtering the full note list again for every beat, is what keeps grid
/// choice proportional to the beats and notes actually given instead of
/// their product. A subrange of an already-sorted, already-deduped list is
/// itself sorted and free of adjacent duplicates, so `dedup` on it alone
/// still matches the full sort-then-dedup this replaces.
fn choose_grid(
    sorted_onsets: &[Beats],
    start: Beats,
    end: Beats,
    s: Beats,
    t: Option<Beats>,
) -> Grid {
    let Some(t) = t else {
        return Grid::Dyadic(s);
    };
    let half = s / Beats::from_integer(2);
    let lo = sorted_onsets.partition_point(|&onset| onset < start - half);
    let hi = sorted_onsets.partition_point(|&onset| onset < end - half);
    let mut onsets = sorted_onsets[lo..hi].to_vec();
    onsets.dedup();
    if onsets.len() < 2 {
        return Grid::Dyadic(s);
    }
    let error = |step: Beats| {
        onsets.iter().fold(Beats::from_integer(0), |sum, &onset| {
            sum + distance(onset, round_to_grid(onset, start, step))
        })
    };
    let err_d = error(s);
    let err_t = error(t);
    if err_t < BETA * err_d {
        Grid::Triplet(t)
    } else {
        Grid::Dyadic(s)
    }
}

/// The beat (by ordinary containment: `start <= p < end`) that `p` falls in.
///
/// `beats` is sorted by `start`, so the last index with `beat.start <= p` —
/// what a linear `rposition` scan used to find one beat at a time — is a
/// binary search: `partition_point` finds the first index past that run.
fn beat_at(beats: &[BeatInfo], p: Beats) -> usize {
    beats
        .partition_point(|beat| beat.start <= p)
        .saturating_sub(1)
        .min(beats.len() - 1)
}

/// One note snapped onto its beats' grids, still carrying its payload for
/// [`build_spans`] to chord by onset.
struct Snapped<T> {
    onset: Beats,
    end: Beats,
    payload: T,
}

/// Snaps one note's onset, then its end, each to the grid of the beat it
/// falls in; a length collapsed to nothing or less by snapping is widened to
/// one step of the beat the *snapped* onset landed in.
///
/// Not the beat the raw onset fell in: rounding can move an onset past its
/// own beat's edge into the next one (or the next bar's first), and a step
/// borrowed from the beat left behind is not guaranteed to stay on that
/// beat's own grid — see [`QuantiseError::OffGrid`].
fn snap_note<T: Clone>(note: &Performed<T>, beats: &[BeatInfo]) -> Snapped<T> {
    let onset_beat = &beats[beat_at(beats, note.onset)];
    let onset = round_to_grid(note.onset, onset_beat.start, onset_beat.grid.step());

    let raw_end = note.onset + note.length;
    let end_beat = &beats[beat_at(beats, raw_end)];
    let mut end = round_to_grid(raw_end, end_beat.start, end_beat.grid.step());
    if end <= onset {
        let snapped_onset_beat = &beats[beat_at(beats, onset)];
        end = onset + snapped_onset_beat.grid.step();
    }

    Snapped {
        onset,
        end,
        payload: note.payload.clone(),
    }
}

/// Groups snapped notes into chords by equal onset — a stable sort keeps
/// each chord's members in the input order they were given in — with each
/// chord ending where its longest member does.
fn build_spans<T: Clone>(mut snapped: Vec<Snapped<T>>) -> Vec<Span<T>> {
    snapped.sort_by_key(|note| note.onset);
    let mut spans = Vec::new();
    let mut index = 0;
    while index < snapped.len() {
        let onset = snapped[index].onset;
        let mut end = snapped[index].end;
        let mut notes = vec![snapped[index].payload.clone()];
        index += 1;
        while index < snapped.len() && snapped[index].onset == onset {
            end = end.max(snapped[index].end);
            notes.push(snapped[index].payload.clone());
            index += 1;
        }
        spans.push(Span { onset, end, notes });
    }
    spans
}

/// One voice never overlaps itself: a chord's end never reaches past the
/// next chord's onset.
fn truncate_to_next_onset<T>(spans: &mut [Span<T>]) {
    for index in 0..spans.len().saturating_sub(1) {
        let next_onset = spans[index + 1].onset;
        if spans[index].end > next_onset {
            spans[index].end = next_onset;
        }
    }
}

/// Minimize Number of Rests: closes a gap between two chords by extending
/// the earlier one's end to the later one's onset, where the gap is shorter
/// than a beat, does not cross a barline, and does not start on the
/// measure's first beat.
fn fill_short_gaps<T>(spans: &mut [Span<T>], times: &[TimeSignature], starts: &[Beats]) {
    for index in 0..spans.len().saturating_sub(1) {
        let end = spans[index].end;
        let onset = spans[index + 1].onset;
        if end >= onset {
            continue;
        }

        let measure = measure_at(starts, end);
        if measure != measure_at(starts, onset) {
            continue;
        }
        if end - starts[measure] == Beats::from_integer(0) {
            continue;
        }
        if onset - end >= times[measure].beat_length() {
            continue;
        }

        spans[index].end = onset;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dyadic_step_falls_back_to_the_beat_s_own_elementary_unit() {
        assert_eq!(
            dyadic_step(Beats::new(1, 4), Beats::new(1, 16)),
            Beats::new(1, 16)
        );
        assert_eq!(
            dyadic_step(Beats::new(1, 8), Beats::new(1, 4)),
            Beats::new(1, 8)
        );
    }

    #[test]
    fn a_triplet_step_divides_a_quarter_beat_into_twelfths() {
        assert_eq!(
            triplet_step(Beats::new(1, 4), Beats::new(1, 16)),
            Some(Beats::new(1, 12))
        );
        assert_eq!(triplet_step(Beats::new(1, 4), Beats::new(1, 8)), None);
    }

    #[test]
    fn rounding_ties_go_up() {
        assert_eq!(
            round_to_grid(Beats::new(3, 32), Beats::from_integer(0), Beats::new(1, 16)),
            Beats::new(1, 8)
        );
    }
}
