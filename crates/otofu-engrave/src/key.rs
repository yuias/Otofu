//! Placement of key signature accidentals.
//!
//! The order of the accidentals is fixed, but their octaves are not derived
//! from any rule — they are a convention that keeps the signature compact and
//! inside the staff. The layout is therefore tabulated for the treble clef and
//! transposed for every other clef.

use otofu_model::Clef;

/// Staff positions of the seven sharps in a treble clef, in the order they are
/// written.
const SHARPS_IN_TREBLE: [i32; 7] = [8, 5, 9, 6, 3, 7, 4];

/// The same for flats.
const FLATS_IN_TREBLE: [i32; 7] = [4, 7, 3, 6, 2, 5, 1];

/// The staff positions a key signature of `fifths` occupies under `clef`.
///
/// The result is empty for an open key signature, and is capped at seven
/// accidentals in each direction.
pub fn positions(clef: &Clef, fifths: i8) -> Vec<i32> {
    let count = fifths.unsigned_abs().min(7) as usize;
    let table = if fifths < 0 {
        &FLATS_IN_TREBLE
    } else {
        &SHARPS_IN_TREBLE
    };
    let shift = clef_shift(clef);
    table[..count]
        .iter()
        .map(|position| position + shift)
        .collect()
}

/// The staff positions a change from `previous` to `next` has to cancel with
/// naturals.
///
/// An accidental of the old signature that the new one no longer has is
/// cancelled, in the order the old signature wrote it. Moving between sharps
/// and flats therefore cancels everything, and adding accidentals of the same
/// kind cancels nothing.
pub fn cancellations(clef: &Clef, previous: i8, next: i8) -> Vec<i32> {
    let old = positions(clef, previous);
    let kept = if previous.signum() == next.signum() {
        next.unsigned_abs().min(7) as usize
    } else {
        0
    };
    old.into_iter().skip(kept).collect()
}

/// How far the treble-clef layout moves for `clef`.
///
/// Transposing by whole octaves would put the accidentals off the staff, so
/// the difference between the two clefs is reduced to the nearest octave.
fn clef_shift(clef: &Clef) -> i32 {
    let difference = Clef::TREBLE.bottom_line_position() - clef.bottom_line_position();
    (difference + 3).rem_euclid(7) - 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn treble_uses_the_tabulated_layout() {
        assert_eq!(positions(&Clef::TREBLE, 3), vec![8, 5, 9]);
        assert_eq!(positions(&Clef::TREBLE, -2), vec![4, 7]);
    }

    #[test]
    fn bass_sits_two_steps_lower_than_treble() {
        assert_eq!(positions(&Clef::BASS, 3), vec![6, 3, 7]);
        assert_eq!(positions(&Clef::BASS, -2), vec![2, 5]);
    }

    #[test]
    fn alto_sits_one_step_lower_than_treble() {
        assert_eq!(positions(&Clef::ALTO, 4), vec![7, 4, 8, 5]);
    }

    #[test]
    fn no_accidental_strays_far_from_the_staff() {
        // The convention allows one step past either edge — the third sharp of
        // a treble signature sits above the top line — but never further, which
        // is exactly what keeps a signature from needing ledger lines.
        for clef in [Clef::TREBLE, Clef::BASS, Clef::ALTO] {
            for fifths in -7..=7 {
                for position in positions(&clef, fifths) {
                    assert!(
                        (-1..=9).contains(&position),
                        "{position} too far from the staff for {fifths}"
                    );
                }
            }
        }
    }

    #[test]
    fn dropping_sharps_cancels_only_the_ones_that_went() {
        assert_eq!(cancellations(&Clef::TREBLE, 4, 2), vec![9, 6]);
    }

    #[test]
    fn adding_sharps_cancels_nothing() {
        assert!(cancellations(&Clef::TREBLE, 2, 4).is_empty());
    }

    #[test]
    fn swapping_sharps_for_flats_cancels_every_one() {
        assert_eq!(cancellations(&Clef::TREBLE, 3, -2), vec![8, 5, 9]);
    }

    #[test]
    fn an_open_key_cancels_the_whole_signature() {
        assert_eq!(cancellations(&Clef::TREBLE, -2, 0), vec![4, 7]);
    }

    #[test]
    fn an_open_key_signature_draws_nothing() {
        assert!(positions(&Clef::TREBLE, 0).is_empty());
    }
}
