//! Key Signature: Infer from the File. Otofu's own algorithm — Finale states
//! only that it "analyses the notes to deduce the key, with automatic
//! measure-by-measure key changes" (verified quote), not how.
//!
//! A key change is a strong notational claim, so this stays conservative by
//! design: a candidate has to beat the key already in force by a margin (not
//! just win a tie), and hold that lead for several measures running, before
//! it is actually written. Real songs carry secondary dominants and
//! chromatic passing tones that correlate almost as well as a genuine
//! modulation with a nearby key on the circle of fifths; without the margin
//! and the hold, those alone flicker the signature every few bars.

use otofu_model::{Beats, Key};
use otofu_quantise::MetreMap;

use crate::parse::{NoteEvent, Parsed};

/// Krumhansl-Kessler major key profile, index = pitch class minus the tonic
/// (0 = tonic).
const MAJOR_PROFILE: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
/// Krumhansl-Kessler minor key profile, same indexing.
const MINOR_PROFILE: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// The window a measure's key is scored from: itself and up to four measures
/// either side, nearer measures weighted more. Otofu's; wide enough that a
/// change has to be supported by more than the bars right at the seam, since
/// [`CHANGE_HOLD`] alone would still let a narrow, sharply-peaked window
/// flicker on a single busy bar.
const WINDOW: [(i32, f64); 9] = [
    (-4, 1.0),
    (-3, 2.0),
    (-2, 3.0),
    (-1, 4.0),
    (0, 5.0),
    (1, 4.0),
    (2, 3.0),
    (3, 2.0),
    (4, 1.0),
];

/// A candidate key must beat the key already in force by at least this much
/// correlation before it is even considered. Otofu's own tuning, not a
/// verified Finale behaviour: without a margin, a secondary dominant or a run
/// of chromatic passing tones — which correlates with a nearby key on the
/// circle of fifths almost as well as the real key — would win a bare
/// majority and start a hold it usually goes on to lose anyway.
const CHANGE_MARGIN: f64 = 0.2;

/// A candidate that clears [`CHANGE_MARGIN`] must still be the best-scoring
/// key for this many measures running before it is actually written; falling
/// back to the key in force, or a different candidate taking over, restarts
/// the count. Otofu's own tuning.
const CHANGE_HOLD: usize = 16;

/// A run still in progress when the piece ends never reaches [`CHANGE_HOLD`],
/// so it is written anyway once it has lasted this many measures and holds to
/// the last one — otherwise a real modulation into the closing bars could
/// never be written at all. Shorter than [`CHANGE_HOLD`] on purpose: there is
/// no following material left to flicker back from, so the risk the hold
/// otherwise guards against does not apply at the very end.
const END_OF_PIECE_HOLD: usize = 8;

/// A position on the circle of fifths, folded to the range where a sharp
/// spelling always wins over its flat mirror (F-sharp major, never G-flat).
/// [`crate::build`] reuses this to shift a transposed part's written key.
pub(crate) fn fold(x: i32) -> i8 {
    let wrapped = x.rem_euclid(12);
    (if wrapped > 6 { wrapped - 12 } else { wrapped }) as i8
}

/// One candidate key for a measure's window: a tonic pitch class under major
/// or minor, scored by how well the window's pitch-class weights correlate
/// with that key's profile.
#[derive(Clone, Copy)]
struct Candidate {
    correlation: f64,
    fifths: i8,
    is_minor: bool,
    tonic: u8,
}

/// Orders candidates so the best sorts greatest: higher correlation first,
/// then the tie-breaks the spec fixes so the result is reproducible — smaller
/// `|fifths|`, then major before minor, then the lower tonic.
fn cmp_candidate(a: &Candidate, b: &Candidate) -> std::cmp::Ordering {
    a.correlation
        .total_cmp(&b.correlation)
        .then_with(|| b.fifths.abs().cmp(&a.fifths.abs()))
        .then_with(|| u8::from(b.is_minor).cmp(&u8::from(a.is_minor)))
        .then_with(|| b.tonic.cmp(&a.tonic))
}

/// The profile rotated so index `pc` holds the weight the profile gives to
/// pitch class `pc` under a key whose tonic is `tonic`.
fn rotated_profile(profile: &[f64; 12], tonic: u8) -> [f64; 12] {
    let mut rotated = [0.0; 12];
    for (pc, slot) in rotated.iter_mut().enumerate() {
        let offset = (pc + 12 - tonic as usize) % 12;
        *slot = profile[offset];
    }
    rotated
}

/// Pearson correlation of two 12-bin distributions.
fn correlation(window: &[f64; 12], profile: &[f64; 12]) -> f64 {
    let mean = |values: &[f64; 12]| values.iter().sum::<f64>() / 12.0;
    let (mean_window, mean_profile) = (mean(window), mean(profile));
    let mut covariance = 0.0;
    let mut window_variance = 0.0;
    let mut profile_variance = 0.0;
    for i in 0..12 {
        let dw = window[i] - mean_window;
        let dp = profile[i] - mean_profile;
        covariance += dw * dp;
        window_variance += dw * dw;
        profile_variance += dp * dp;
    }
    covariance / (window_variance.sqrt() * profile_variance.sqrt())
}

/// A window's correlation against one specific tonic and mode.
fn correlation_of(window: &[f64; 12], tonic: u8, is_minor: bool) -> f64 {
    let profile = if is_minor {
        &MINOR_PROFILE
    } else {
        &MAJOR_PROFILE
    };
    correlation(window, &rotated_profile(profile, tonic))
}

/// The correlation of the key already in force, read the way that gives it
/// the benefit of the doubt: the model writes no mode, so a written
/// `Fifths(f)` could be either the major key on the circle at `f` or its
/// relative minor, and this takes whichever of the two the window supports
/// better — a real change has to beat the strongest reading, not just one of
/// them.
fn current_key_correlation(window: &[f64; 12], fifths_in_force: i8) -> f64 {
    let f = i32::from(fifths_in_force);
    let major_tonic = (7 * f).rem_euclid(12) as u8;
    let minor_tonic = (7 * f - 3).rem_euclid(12) as u8;
    correlation_of(window, major_tonic, false).max(correlation_of(window, minor_tonic, true))
}

/// The best-scoring key for one measure's window, or `None` when the window
/// holds no notes at all (zero variance, so every key correlates equally
/// badly and there is nothing to prefer).
fn best_candidate(window: &[f64; 12]) -> Option<Candidate> {
    let mean = window.iter().sum::<f64>() / 12.0;
    let variance: f64 = window.iter().map(|v| (v - mean).powi(2)).sum();
    if variance == 0.0 {
        return None;
    }

    let mut candidates = Vec::with_capacity(24);
    for tonic in 0u8..12 {
        for (profile, is_minor) in [(&MAJOR_PROFILE, false), (&MINOR_PROFILE, true)] {
            // The model holds no mode, so a minor key is written as its
            // relative major's signature.
            let signature_tonic = if is_minor { (tonic + 3) % 12 } else { tonic };
            candidates.push(Candidate {
                correlation: correlation(window, &rotated_profile(profile, tonic)),
                fifths: fold(i32::from(signature_tonic) * 7),
                is_minor,
                tonic,
            });
        }
    }
    candidates.into_iter().max_by(cmp_candidate)
}

/// Every measure boundary from the start of the piece up to and past
/// `max_end`, walked the way [`crate::metre::place_key_signatures`] walks a
/// file's own key changes onto measures.
fn measure_starts(metre: &MetreMap, max_end: Beats) -> Vec<Beats> {
    let mut starts = vec![Beats::from_integer(0)];
    let mut index = 0usize;
    // Strictly less than: when the last note ends exactly on a barline, that
    // barline is already the end of the last measure holding it, so one more
    // (always-silent) measure past it would only pad the piece with a
    // measure no note reaches.
    while *starts.last().expect("starts is never empty") < max_end {
        let next =
            *starts.last().expect("starts is never empty") + metre.at(index).measure_length();
        starts.push(next);
        index += 1;
    }
    starts
}

fn beats_to_f64(beats: Beats) -> f64 {
    *beats.numer() as f64 / *beats.denom() as f64
}

/// A 12-bin pitch-class histogram per measure, weighted by how much of each
/// note's length (before quantisation) falls inside that measure.
fn histograms(notes: &[&NoteEvent], starts: &[Beats]) -> Vec<[f64; 12]> {
    let measure_count = starts.len() - 1;
    let mut histograms = vec![[0.0; 12]; measure_count];
    for note in notes {
        let note_start = note.onset;
        let note_end = note.onset + note.length;
        for measure in 0..measure_count {
            let measure_start = starts[measure];
            if measure_start >= note_end {
                break;
            }
            let measure_end = starts[measure + 1];
            if measure_end <= note_start {
                continue;
            }
            let overlap_start = note_start.max(measure_start);
            let overlap_end = note_end.min(measure_end);
            histograms[measure][(note.key % 12) as usize] +=
                beats_to_f64(overlap_end - overlap_start);
        }
    }
    histograms
}

/// One measure's scored window: the window itself (kept so a later measure
/// can re-score it against whatever key is in force by then) and the
/// best-correlating candidate within it.
struct MeasureScore {
    window: [f64; 12],
    top: Candidate,
}

/// The [`WINDOW`]-weighted histogram and best candidate at every measure,
/// `None` where the window holds no notes at all.
fn measure_scores(histograms: &[[f64; 12]]) -> Vec<Option<MeasureScore>> {
    let measure_count = histograms.len();
    (0..measure_count)
        .map(|measure| {
            let mut window = [0.0; 12];
            for &(offset, weight) in &WINDOW {
                let index = measure as i32 + offset;
                if index >= 0 && (index as usize) < measure_count {
                    for pc in 0..12 {
                        window[pc] += histograms[index as usize][pc] * weight;
                    }
                }
            }
            best_candidate(&window).map(|top| MeasureScore { window, top })
        })
        .collect()
}

/// The key changes Key Signature: Infer from the File writes: a per-measure
/// pitch-class histogram, a windowed correlation against the
/// Krumhansl-Kessler profiles, and a margin-and-hold state machine against
/// flicker before a change is actually written.
pub(crate) fn infer(
    parsed: &Parsed,
    metre: &MetreMap,
    percussion_channels: &[u8],
) -> Vec<(usize, Key)> {
    // Drums are not tonal whether or not they become percussion staves.
    let notes: Vec<&NoteEvent> = parsed
        .notes
        .iter()
        .filter(|note| !percussion_channels.contains(&note.channel))
        .collect();

    let max_end = notes
        .iter()
        .map(|note| note.onset + note.length)
        .max()
        .unwrap_or(Beats::from_integer(0));
    let starts = measure_starts(metre, max_end);
    let histograms = histograms(&notes, &starts);
    let scores = measure_scores(&histograms);

    let Some(first_index) = scores.iter().position(Option::is_some) else {
        // No measure's window ever holds a note at all.
        return vec![(0, Key::C_MAJOR)];
    };
    let first = scores[first_index]
        .as_ref()
        .expect("first_index names a Some entry");
    let mut fifths_in_force = first.top.fifths;
    let mut changes = vec![(0usize, Key::Fifths(fifths_in_force))];

    // (fifths, the measure the run started at, how many measures running).
    let mut streak: Option<(i8, usize, usize)> = None;
    for (measure, score) in scores.iter().enumerate().skip(first_index) {
        let Some(score) = score else {
            // `score` is `None` only when the whole window around this
            // measure holds no notes at all, not merely this one measure's
            // own histogram — a lone silent bar inside an otherwise busy
            // window still scores from its neighbours below. A silent
            // window keeps the key in force and neither confirms nor breaks
            // a run in progress.
            continue;
        };
        if score.top.fifths == fifths_in_force {
            streak = None;
            continue;
        }
        let current = current_key_correlation(&score.window, fifths_in_force);
        if score.top.correlation - current < CHANGE_MARGIN {
            streak = None;
            continue;
        }
        streak = Some(match streak {
            Some((fifths, start, count)) if fifths == score.top.fifths => {
                (fifths, start, count + 1)
            }
            _ => (score.top.fifths, measure, 1),
        });
        if let Some((fifths, start, count)) = streak
            && count >= CHANGE_HOLD
        {
            changes.push((start, Key::Fifths(fifths)));
            fifths_in_force = fifths;
            streak = None;
        }
    }
    // A run that reached the last measure without ever hitting CHANGE_HOLD
    // is still a real modulation into the close of the piece, not flicker —
    // there is nothing after it left to flicker back from.
    if let Some((fifths, start, count)) = streak
        && count >= END_OF_PIECE_HOLD
    {
        changes.push((start, Key::Fifths(fifths)));
    }
    changes
}
