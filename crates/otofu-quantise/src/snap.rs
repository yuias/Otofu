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
//! which reads `end_step` off the beat the *snapped* onset landed in rather
//! than the beat the raw onset fell in, since rounding can move an onset
//! into its neighbour, or placed directly by Space Notes Evenly's own
//! override at `start + i * step`, itself strictly inside the same beat) —
//! exactly the other shape `write` accepts. A note's end follows its own
//! grid, from [`Settings::sensitivity_level`] rather than
//! [`Settings::smallest_note_value`] ([`end_step`]), but is bound by the
//! same two shapes: a [`Grid::Triplet`] beat's end always keeps that beat's
//! own triplet step, whatever the setting says, since a plain dyadic end
//! fine enough to sit near the writable bound can otherwise double past it
//! once `write`'s own triplet check rescales it. No third shape is ever
//! built.

use std::collections::HashMap;

use otofu_model::{Beats, TimeSignature};

use crate::metre::is_simple_ungrouped;
use crate::write::{self, is_dyadic, is_triplet_dyadic, measure_at, measures_covering};
use crate::{GraceNotes, MetreMap, Performed, QuantiseError, Quantised, Rhythm, Settings, Span};

/// How much better a triplet reading must fit a beat's onsets than a dyadic
/// one before that beat is read as a triplet — a value to tune against real
/// performances, not yet checked against any.
const BETA: Beats = Beats::new_raw(3, 5);

/// Snaps a performance onto the grid [`write`](crate::write::write) accepts,
/// then writes it in one voice.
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
/// Never splits voices, even where [`Settings::include_voice_two`] asks for
/// it: doing that needs a pitch order to orient the two voices by, which this
/// signature has no way to take — see [`quantise_voiced`].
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
    run(metres, notes, settings, None::<&dyn Fn(&T) -> u8>).map(|mut voices| voices.remove(0))
}

/// Snaps and writes a performance in one or two voices.
///
/// Returns voice 1 first. Every voice has the same `measures.len()` and the
/// same `time` in each measure; a second voice is present only if at least
/// one note landed in it; a tie never crosses voices. `rank` orders notes by
/// height (greater = higher); it decides only which of two simultaneous
/// lines takes voice 1. With `settings.include_voice_two == false` the
/// result is exactly `vec![quantise(metres, notes, settings)?]`.
pub fn quantise_voiced<T: Clone, K: Ord>(
    metres: &MetreMap,
    notes: Vec<Performed<T>>,
    settings: &Settings,
    rank: impl Fn(&T) -> K,
) -> Result<Vec<Quantised<T>>, QuantiseError> {
    run(metres, notes, settings, Some(&rank))
}

/// One voice's spans alongside the graces to attach to them, keyed by a
/// span's own position in the `Vec<Span<T>>` — see [`build_spans`].
type VoiceSpans<T> = (Vec<Span<T>>, HashMap<usize, Vec<T>>);

/// A survivor's own graces, keyed by that survivor's position in
/// [`extract_graces`]'s output list, each still carrying the onset it was
/// performed at — see [`merge_graces_by_span`], the only place that onset is
/// used.
type GracesByIndex<T> = HashMap<usize, Vec<(Beats, T)>>;

/// The pipeline shared by [`quantise`] and [`quantise_voiced`]: everything
/// through snapping runs once regardless of voicing; `rank` is consulted only
/// when [`Settings::include_voice_two`] is set, since [`quantise`] has none to
/// give. Grace extraction ([`extract_graces`]) runs right after the
/// remove-threshold filter and before any grid is built, so a removed or
/// set-aside grace never supplies an onset [`build_beats`] weighs.
fn run<T: Clone, K: Ord>(
    metres: &MetreMap,
    notes: Vec<Performed<T>>,
    settings: &Settings,
    rank: Option<&dyn Fn(&T) -> K>,
) -> Result<Vec<Quantised<T>>, QuantiseError> {
    for note in &notes {
        if note.onset < Beats::from_integer(0) {
            return Err(QuantiseError::NegativeOnset);
        }
    }

    let notes: Vec<Performed<T>> = notes
        .into_iter()
        .filter(|note| note.length >= settings.remove_notes_smaller_than)
        .collect();
    let (notes, graces_by_index) = extract_graces(notes, settings);

    if notes.is_empty() {
        // `Span::notes` is never empty, so there is no span this step could
        // hand `write` to stand for a bar of silence: an empty performance
        // answers no measures at all, the same as `write` already answers
        // for an empty span list — unless `metres` was built with
        // `MetreMap::with_measures`, in which case `write` pads to that many
        // instead. Never splits: an empty performance has nothing to orient
        // a second voice by either.
        return Ok(vec![write::write(metres, Vec::new(), settings)?]);
    }

    let raw_max_end = notes
        .iter()
        .map(|note| note.onset + note.length)
        .fold(Beats::from_integer(0), |a, b| a.max(b));
    let (times, starts) = measures_with_headroom(metres, raw_max_end)?;

    let (beats, onset_overrides) = build_beats(&times, &starts, &notes, settings);

    let snapped: Vec<Snapped<T>> = notes
        .iter()
        .enumerate()
        .map(|(index, note)| snap_note(index, note, &beats, &onset_overrides))
        .collect();

    let voices: Vec<Vec<Snapped<T>>> = match rank {
        Some(rank) if settings.include_voice_two => assign_voices(snapped, rank),
        _ => vec![snapped],
    };

    // Each voice's spans, paired with that voice's own slice of
    // `graces_by_index`: `build_spans` reports where each note's own
    // `Snapped::index` landed, which is the only way left, once `Span` has
    // dropped it, to find the span a grace's principal ended up in.
    let spans_per_voice: Vec<VoiceSpans<T>> = voices
        .into_iter()
        .filter(|voice| !voice.is_empty())
        .map(|voice| {
            let (mut spans, index_to_span) = build_spans(voice);
            truncate_to_next_onset(&mut spans);
            if settings.minimize_number_of_rests {
                fill_short_gaps(&mut spans, &times, &starts);
            }
            let graces_by_span = merge_graces_by_span(index_to_span, &graces_by_index);
            (spans, graces_by_span)
        })
        .collect();

    // The overwhelmingly common case (voicing off, or on but nothing split)
    // has exactly one voice: move its spans into `write` rather than cloning
    // them only to immediately discard the clone's source — cloning is only
    // ever needed below, where a second voice's spans may have to be reused
    // for a measure-count rewrite.
    if spans_per_voice.len() == 1 {
        let (spans, graces_by_span) = spans_per_voice
            .into_iter()
            .next()
            .expect("checked exactly one voice above");
        return Ok(vec![write::write_with_graces(
            metres,
            spans,
            graces_by_span,
            settings,
        )?]);
    }

    let mut results: Vec<Quantised<T>> = spans_per_voice
        .iter()
        .map(|(spans, graces_by_span)| {
            write::write_with_graces(metres, spans.clone(), graces_by_span.clone(), settings)
        })
        .collect::<Result<_, _>>()?;

    // A voice with fewer, shorter notes can reach fewer measures than the
    // other; a caller laying both voices onto one staff needs equal counts,
    // so pad the shorter one's measure count to match by rewriting it
    // against a `metres` asking for at least as many.
    if results.len() == 2 {
        let len0 = results[0].measures.len();
        let len1 = results[1].measures.len();
        if len0 != len1 {
            let longer = len0.max(len1);
            let shorter = if len0 < len1 { 0 } else { 1 };
            let padded = metres.clone().with_measures(longer);
            let (spans, graces_by_span) = &spans_per_voice[shorter];
            results[shorter] =
                write::write_with_graces(&padded, spans.clone(), graces_by_span.clone(), settings)?;
        }
    }

    Ok(results)
}

/// Splits `notes` (already past the remove-threshold filter) into the notes
/// [`build_beats`] and [`snap_note`] should still see, and the graces pulled
/// out of them, keyed by their principal's position in that survivor list —
/// the same indexing [`Snapped::index`] carries forward, so a grace found
/// here can still be traced to a span once [`build_spans`] has grouped the
/// survivors and [`run`] has voiced them. Onset travels with each grace
/// payload rather than being sorted away here: two principals can still land
/// in the same chord after snapping, and only [`merge_graces_by_span`], once
/// it has combined their two lists, can put the result back into performed
/// order.
///
/// A note `g` is a grace candidate iff `g.length` is under
/// `settings.smallest_note_value` — length alone, no gap test. Its principal
/// is the surviving non-candidate note with the smallest onset strictly
/// after `g`'s; a candidate with no principal is not a grace at all and
/// passes through unchanged, whatever `settings.grace_notes` says. Where a
/// principal exists: `Allow` sets `g` aside for
/// [`write::write_with_graces`] to attach after voicing; `Remove` drops it;
/// `ConvertToRealNotes` lengthens it to `settings.smallest_note_value` and
/// keeps it in the survivor list to be snapped like any other note.
fn extract_graces<T: Clone>(
    notes: Vec<Performed<T>>,
    settings: &Settings,
) -> (Vec<Performed<T>>, GracesByIndex<T>) {
    let smallest = settings.smallest_note_value.whole_notes();
    let is_candidate: Vec<bool> = notes.iter().map(|note| note.length < smallest).collect();

    let principal_of = |onset: Beats| -> Option<usize> {
        notes
            .iter()
            .enumerate()
            .filter(|(index, note)| !is_candidate[*index] && note.onset > onset)
            .min_by_key(|(_, note)| note.onset)
            .map(|(index, _)| index)
    };

    let mut survivors = Vec::new();
    let mut new_index_of: Vec<Option<usize>> = vec![None; notes.len()];
    // Onset kept alongside each payload only to sort a principal's graces
    // into performed order once every candidate has been resolved.
    let mut graces_by_principal: HashMap<usize, Vec<(Beats, T)>> = HashMap::new();

    for (old_index, note) in notes.iter().enumerate() {
        if !is_candidate[old_index] {
            new_index_of[old_index] = Some(survivors.len());
            survivors.push(note.clone());
            continue;
        }
        match principal_of(note.onset) {
            // Nothing long follows it: not a grace, snapped like any note.
            None => {
                new_index_of[old_index] = Some(survivors.len());
                survivors.push(note.clone());
            }
            Some(principal) => match settings.grace_notes {
                GraceNotes::Allow => {
                    graces_by_principal
                        .entry(principal)
                        .or_default()
                        .push((note.onset, note.payload.clone()));
                }
                GraceNotes::Remove => {}
                GraceNotes::ConvertToRealNotes => {
                    new_index_of[old_index] = Some(survivors.len());
                    survivors.push(Performed {
                        onset: note.onset,
                        length: smallest,
                        payload: note.payload.clone(),
                    });
                }
            },
        }
    }

    let graces_by_index = graces_by_principal
        .into_iter()
        .map(|(principal, mut graces)| {
            graces.sort_by_key(|(onset, _)| *onset);
            let new_index = new_index_of[principal]
                .expect("a principal is always a non-candidate note, which always survives");
            (new_index, graces)
        })
        .collect();

    (survivors, graces_by_index)
}

/// Combines every survivor's graces onto the span it landed in.
///
/// More than one principal can share a chord (equal snapped onset), so this
/// cannot simply overwrite one principal's graces with another's the way a
/// plain `collect` into a `HashMap` would — nondeterministically, since
/// `index_to_span`'s own iteration order is randomized per `HashMap`
/// instance. Every principal landing in a span contributes its own graces,
/// and the merged list is sorted back into performed order by onset, since
/// two principals' own runs no longer arrive pre-interleaved.
fn merge_graces_by_span<T: Clone>(
    index_to_span: HashMap<usize, usize>,
    graces_by_index: &GracesByIndex<T>,
) -> HashMap<usize, Vec<T>> {
    let mut merged: HashMap<usize, Vec<(Beats, T)>> = HashMap::new();
    for (note_index, span_index) in index_to_span {
        if let Some(graces) = graces_by_index.get(&note_index) {
            merged
                .entry(span_index)
                .or_default()
                .extend(graces.iter().cloned());
        }
    }
    merged
        .into_iter()
        .map(|(span_index, mut graces)| {
            graces.sort_by_key(|(onset, _)| *onset);
            (
                span_index,
                graces.into_iter().map(|(_, payload)| payload).collect(),
            )
        })
        .collect()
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

/// One beat's absolute start, the grid chosen for its onsets, and the grid
/// [`end_step`] chose for its ends — the end is never needed again once
/// [`build_beats`] has used it to size both.
struct BeatInfo {
    start: Beats,
    grid: Grid,
    end_step: Beats,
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

/// The grid a note's *end* snaps to, from [`Settings::sensitivity_level`] —
/// Otofu's own reading of Finale's Sensitivity Level (onsets keep
/// [`Settings::smallest_note_value`] regardless); isolated here so a
/// different reading is a one-function change.
///
/// A [`Grid::Dyadic`] beat gets its own sensitivity-sized dyadic step, found
/// the same way [`dyadic_step`] already sizes the onset grid, independent of
/// whichever step the beat's own onset grid landed on. A [`Grid::Triplet`]
/// beat keeps that same triplet step for its ends too, whatever the setting
/// says: a plain dyadic end fine enough to sit near the writable bound
/// [`write`](crate::write::write) enforces can double past it once that step
/// rescales an endpoint inside a triplet beat, which an end already on the
/// triplet grid never risks.
fn end_step(beat_len: Beats, grid: Grid, sensitivity: Beats) -> Beats {
    match grid {
        Grid::Dyadic(_) => dyadic_step(beat_len, sensitivity),
        Grid::Triplet(step) => step,
    }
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
/// for its onsets — a dyadic step always, a triplet step where
/// [`Settings::rhythm`] and the metre allow one and it fits that beat's
/// onsets better than the dyadic reading, or, under
/// [`Rhythm::SpaceNotesEvenlyInBeat`], an even division of the beat by its
/// distinct onset count where that division is itself writable — and, from
/// [`end_step`], the grid chosen for its ends, alongside the raw-onset ->
/// placed-onset overrides Space Notes Evenly produces, for [`snap_note`] to
/// consult ahead of any rounding.
fn build_beats<T>(
    times: &[TimeSignature],
    starts: &[Beats],
    notes: &[Performed<T>],
    settings: &Settings,
) -> (Vec<BeatInfo>, HashMap<Beats, Beats>) {
    let smallest = settings.smallest_note_value.whole_notes();
    let sensitivity = settings.sensitivity_level.whole_notes();
    // Sorted once, up front: `onsets_in_beat_window` then finds each beat's
    // onsets by binary search instead of rescanning every note for every
    // beat.
    let mut onsets: Vec<Beats> = notes.iter().map(|note| note.onset).collect();
    onsets.sort();
    let mut overrides = HashMap::new();
    let beats = times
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
            let beat_len = end - start;
            let s = dyadic_step(beat_len, smallest);

            if settings.rhythm == Rhythm::SpaceNotesEvenlyInBeat {
                // A metre change can widen two neighbouring beats' windows
                // (`s` differs on each side) enough for them to overlap, so
                // a raw onset can fall in both. First claim wins: an onset
                // an earlier beat already placed is dropped from a later
                // beat's own count and placement, rather than overwritten —
                // otherwise the later beat could silently move that onset's
                // note into its own measure, away from where the earlier
                // beat already sounded it.
                //
                // The opposite case — an onset that lands in *neither*
                // beat's window, when `s` shrinks then grows back across the
                // change — is not fixed here: it is the same window geometry
                // `onsets_in_beat_window` already shares with `choose_grid`,
                // which has lived with it since before Space Notes Evenly.
                let window: Vec<Beats> = onsets_in_beat_window(&onsets, start, end, s)
                    .into_iter()
                    .filter(|onset| !overrides.contains_key(onset))
                    .collect();
                if let Some(grid) = writable_spacing(beat_len, window.len(), simple) {
                    let step = grid.step();
                    for (i, &onset) in window.iter().enumerate() {
                        overrides.insert(onset, start + step * Beats::from_integer(i as i64));
                    }
                    // A spaced beat's ends share its onset grid: `end_step`
                    // is never consulted, since Space Notes Evenly already
                    // fixes both to the same `beat/n`.
                    return BeatInfo {
                        start,
                        grid,
                        end_step: step,
                    };
                }
            }

            // Not writable (or not Space Notes Evenly at all): chosen the
            // same way Mix Rhythms chooses a beat's grid.
            let t = if simple
                && matches!(
                    settings.rhythm,
                    Rhythm::MixRhythms | Rhythm::SpaceNotesEvenlyInBeat
                ) {
                triplet_step(beat_len, s)
            } else {
                None
            };
            let grid = choose_grid(&onsets, start, end, s, t);
            BeatInfo {
                start,
                grid,
                end_step: end_step(beat_len, grid, sensitivity),
            }
        })
        .collect();
    (beats, overrides)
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
/// the timing information a grid choice is meant to read — see
/// [`onsets_in_beat_window`] for how the window and dedup are found.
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
    let onsets = onsets_in_beat_window(sorted_onsets, start, end, s);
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

/// Every distinct raw onset in a beat's own window, `[start - s/2, end -
/// s/2)` — half a dyadic onset step either side of the beat, so an onset
/// performed just ahead of the beat it belongs to is still counted in it.
/// Shared by [`choose_grid`] and Space Notes Evenly's own count
/// ([`writable_spacing`]'s caller in [`build_beats`]): both find a beat's
/// onsets this same way, though the spaced branch then drops any already
/// claimed by an earlier beat before it counts or places what is left.
///
/// `sorted_onsets` is every note's onset across the whole piece, sorted once
/// by the caller: binary-searching a beat's own window in it, rather than
/// filtering the full note list again for every beat, is what keeps this
/// proportional to the beats and notes actually given instead of their
/// product. A subrange of an already-sorted, already-deduped list is itself
/// sorted and free of adjacent duplicates, so `dedup` on it alone still
/// matches a full sort-then-dedup.
fn onsets_in_beat_window(
    sorted_onsets: &[Beats],
    start: Beats,
    end: Beats,
    s: Beats,
) -> Vec<Beats> {
    let half = s / Beats::from_integer(2);
    let lo = sorted_onsets.partition_point(|&onset| onset < start - half);
    let hi = sorted_onsets.partition_point(|&onset| onset < end - half);
    let mut onsets = sorted_onsets[lo..hi].to_vec();
    onsets.dedup();
    onsets
}

/// The grid Space Notes Evenly reads a beat as, if spreading its `n` distinct
/// onsets across it evenly lands on a shape [`write`](crate::write::write)
/// accepts: `beat_len / n` itself, dyadic ([`is_dyadic`]) or, in a simple
/// ungrouped metre, on the triplet half of the grid ([`is_triplet_dyadic`]).
/// `n == 0` — no onsets in the window, including a window left empty because
/// every onset in it was already claimed by an earlier beat — is never
/// writable, and neither is a count such as 5 or 7 that lands on neither
/// shape; the caller falls back to reading the beat as Mix Rhythms would.
///
/// Bounded only by what `write` itself accepts, never by
/// [`Settings::smallest_note_value`] — Space Notes Evenly is not capped by
/// it (unverified against Finale).
fn writable_spacing(beat_len: Beats, n: usize, simple: bool) -> Option<Grid> {
    if n == 0 {
        return None;
    }
    let spacing = beat_len / Beats::from_integer(n as i64);
    if is_dyadic(spacing) {
        Some(Grid::Dyadic(spacing))
    } else if simple && is_triplet_dyadic(spacing) {
        Some(Grid::Triplet(spacing))
    } else {
        None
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
#[derive(Clone)]
struct Snapped<T> {
    onset: Beats,
    end: Beats,
    payload: T,
    /// Position in the note list [`run`] snapped, before any voice split
    /// reorders it — [`assign_voices`] sorts by rank to decide voices, then
    /// restores this order within each voice so a chord's members stay in
    /// input order, matching [`build_spans`]' own assumption.
    index: usize,
}

/// Snaps one note's onset to the beat's onset grid, then its end to that
/// beat's [`BeatInfo::end_step`]; a length collapsed to nothing or less by
/// snapping is widened by one `end_step` of the beat the *snapped* onset
/// landed in.
///
/// Not the beat the raw onset fell in: rounding can move an onset past its
/// own beat's edge into the next one (or the next bar's first), and a step
/// borrowed from the beat left behind is not guaranteed to stay on that
/// beat's own grid — see [`QuantiseError::OffGrid`].
///
/// An onset found in `overrides` (Space Notes Evenly's own placement, by
/// sorted rank rather than nearest grid point) is placed exactly there
/// instead of rounded — the two agree only when a beat's onsets already sit
/// close to evenly spaced.
fn snap_note<T: Clone>(
    index: usize,
    note: &Performed<T>,
    beats: &[BeatInfo],
    overrides: &HashMap<Beats, Beats>,
) -> Snapped<T> {
    let onset = match overrides.get(&note.onset) {
        Some(&placed) => placed,
        None => {
            let onset_beat = &beats[beat_at(beats, note.onset)];
            round_to_grid(note.onset, onset_beat.start, onset_beat.grid.step())
        }
    };

    let raw_end = note.onset + note.length;
    let end_beat = &beats[beat_at(beats, raw_end)];
    let mut end = round_to_grid(raw_end, end_beat.start, end_beat.end_step);
    if end <= onset {
        let snapped_onset_beat = &beats[beat_at(beats, onset)];
        end = onset + snapped_onset_beat.end_step;
    }

    Snapped {
        onset,
        end,
        payload: note.payload.clone(),
        index,
    }
}

/// Splits snapped notes into voice 1 and voice 2, following the split rule:
/// stable-sort by (onset ascending, rank descending); walk the resulting
/// onset groups in order, deciding for each whether it is *held* against
/// `end > o'` (the next distinct onset) or *short*; a group with both yields
/// two chords, split by rank between the voices regardless of which is busy;
/// a group with only one yields a single chord, placed in whichever voice is
/// free (last placed end `<= o`), or voice 1 on a tie of freedom or busyness.
///
/// Returns exactly two voices — `run` drops an empty one afterwards.
fn assign_voices<T: Clone, K: Ord>(
    mut snapped: Vec<Snapped<T>>,
    rank: &dyn Fn(&T) -> K,
) -> Vec<Vec<Snapped<T>>> {
    // Cached rather than plain `sort_by`: a comparator calls `rank` up to
    // twice per comparison, `O(n log n)` times overall, where a cached key
    // calls it exactly once per note.
    snapped.sort_by_cached_key(|note| (note.onset, std::cmp::Reverse(rank(&note.payload))));

    let mut voice1: Vec<Snapped<T>> = Vec::new();
    let mut voice2: Vec<Snapped<T>> = Vec::new();
    // The last end placed in each voice so far; `None` reads as free against
    // any onset.
    let mut last_end: [Option<Beats>; 2] = [None, None];

    let mut start = 0;
    while start < snapped.len() {
        let onset = snapped[start].onset;
        let mut group_end = start + 1;
        while group_end < snapped.len() && snapped[group_end].onset == onset {
            group_end += 1;
        }
        let group = &snapped[start..group_end];
        let next_onset = snapped.get(group_end).map(|note| note.onset);

        let is_held = |note: &Snapped<T>| match next_onset {
            Some(next) => note.end > next,
            // The last group has no next onset to be held against, so every
            // member of it is short — matching the split rule's own
            // "all short when o' is None".
            None => false,
        };
        let held: Vec<&Snapped<T>> = group.iter().filter(|note| is_held(note)).collect();
        let short: Vec<&Snapped<T>> = group.iter().filter(|note| !is_held(note)).collect();

        if !held.is_empty() && !short.is_empty() {
            // Two chords: the one holding the top-ranked note (`group[0]`,
            // since `group` is already sorted by rank descending) takes
            // voice 1 regardless of which voice is otherwise busy — a
            // busy voice's earlier note left hanging over is trimmed
            // afterwards by `truncate_to_next_onset`, the
            // three-simultaneous-lines fallback nothing else handles.
            let (winner, loser) = if is_held(&group[0]) {
                (&held, &short)
            } else {
                (&short, &held)
            };
            last_end[0] = Some(append_in_order(&mut voice1, winner));
            last_end[1] = Some(append_in_order(&mut voice2, loser));
        } else {
            let chord = if held.is_empty() { &short } else { &held };
            let free = last_end.map(|end| end.is_none_or(|end| end <= onset));
            let voice = match free {
                [true, _] => 0,
                [false, true] => 1,
                [false, false] => {
                    if last_end[1] < last_end[0] {
                        1
                    } else {
                        0
                    }
                }
            };
            let target = if voice == 0 { &mut voice1 } else { &mut voice2 };
            last_end[voice] = Some(append_in_order(target, chord));
        }

        start = group_end;
    }

    vec![voice1, voice2]
}

/// Clones `notes` onto the end of `voice`, restored to the order they were
/// originally given in rather than the rank order [`assign_voices`] sorted by
/// — matching [`build_spans`]' assumption that a chord's members stay in
/// input order. Returns the chord's own end, the latest of its members'.
fn append_in_order<T: Clone>(voice: &mut Vec<Snapped<T>>, notes: &[&Snapped<T>]) -> Beats {
    let mut ordered: Vec<&Snapped<T>> = notes.to_vec();
    ordered.sort_unstable_by_key(|note| note.index);
    let end = ordered
        .iter()
        .map(|note| note.end)
        .fold(Beats::from_integer(0), |a, b| a.max(b));
    voice.extend(ordered.into_iter().cloned());
    end
}

/// Groups snapped notes into chords by equal onset — a stable sort keeps
/// each chord's members in the input order they were given in — with each
/// chord ending where its longest member does. Alongside the spans, maps
/// each note's own [`Snapped::index`] to the position of the span it landed
/// in, since [`Span`] itself carries nothing to find that by — [`run`] needs
/// it to attach a grace's payload to the right span.
fn build_spans<T: Clone>(mut snapped: Vec<Snapped<T>>) -> (Vec<Span<T>>, HashMap<usize, usize>) {
    snapped.sort_by_key(|note| note.onset);
    let mut spans = Vec::new();
    let mut index_to_span = HashMap::new();
    let mut index = 0;
    while index < snapped.len() {
        let onset = snapped[index].onset;
        let mut end = snapped[index].end;
        let mut notes = vec![snapped[index].payload.clone()];
        index_to_span.insert(snapped[index].index, spans.len());
        index += 1;
        while index < snapped.len() && snapped[index].onset == onset {
            end = end.max(snapped[index].end);
            notes.push(snapped[index].payload.clone());
            index_to_span.insert(snapped[index].index, spans.len());
            index += 1;
        }
        spans.push(Span { onset, end, notes });
    }
    (spans, index_to_span)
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
