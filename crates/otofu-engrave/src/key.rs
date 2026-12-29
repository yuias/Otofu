//! Placement of key signature accidentals.
//!
//! The order of the accidentals is fixed, but their octaves are not derived
//! from any rule — they are a convention that keeps the signature compact and
//! inside the staff. The layout is therefore tabulated for the treble clef and
//! transposed for every other clef.

use otofu_model::{Accidental, Clef, Key, Step};

/// Staff positions of the seven sharps in a treble clef, in the order they are
/// written.
const SHARPS_IN_TREBLE: [i32; 7] = [8, 5, 9, 6, 3, 7, 4];

/// The steps those positions belong to, in the same order.
const SHARP_ORDER: [Step; 7] = [
    Step::F,
    Step::C,
    Step::G,
    Step::D,
    Step::A,
    Step::E,
    Step::B,
];

/// The same for flats.
const FLATS_IN_TREBLE: [i32; 7] = [4, 7, 3, 6, 2, 5, 1];

const FLAT_ORDER: [Step; 7] = [
    Step::B,
    Step::E,
    Step::A,
    Step::D,
    Step::G,
    Step::C,
    Step::F,
];

/// The accidentals a key signature draws under `clef`, each with the staff
/// position it stands at, in writing order.
pub fn signature(clef: &Clef, key: &Key) -> Vec<(i32, Accidental)> {
    match key {
        Key::Fifths(fifths) => {
            let accidental = if *fifths < 0 {
                Accidental::Flat
            } else {
                Accidental::Sharp
            };
            positions(clef, *fifths)
                .into_iter()
                .map(|position| (position, accidental))
                .collect()
        }
        Key::Custom(accidentals) => accidentals
            .iter()
            .map(|(step, accidental)| (step_position(clef, *step, *accidental), *accidental))
            .collect(),
    }
}

/// Where an accidental for `step` goes when the signature does not say.
///
/// A signature that names its own steps carries no layout, and MusicXML's
/// `<key-octave>` — the source's own way to choose — is not read yet. The
/// traditional tables already answer the question for every step, so a named
/// signature borrows the position the same accidental would have had in a
/// traditional one; a subset of an ordinary key then draws exactly where an
/// ordinary key would. A natural belongs to neither table and takes the sharp
/// layout, which is arbitrary but keeps it on the staff.
fn step_position(clef: &Clef, step: Step, accidental: Accidental) -> i32 {
    let (order, table) = if accidental.quarters() < 0 {
        (&FLAT_ORDER, &FLATS_IN_TREBLE)
    } else {
        (&SHARP_ORDER, &SHARPS_IN_TREBLE)
    };
    let index = order
        .iter()
        .position(|candidate| *candidate == step)
        .expect("every step appears in both orders");
    table[index] + clef_shift(clef)
}

/// The staff positions a key signature of `fifths` occupies under `clef`.
///
/// The result is empty for an open key signature, and is capped at seven
/// accidentals in each direction.
fn positions(clef: &Clef, fifths: i8) -> Vec<i32> {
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
/// An accidental of the old signature that the new one leaves alone is
/// cancelled, in the order the old signature wrote it. Nothing is cancelled
/// where the new signature marks the same place, because the accidental it
/// writes there says everything a natural in front of it would have said.
///
/// Read from the positions rather than from the circle of fifths, which cannot
/// answer for a signature that names its own accidentals and gets one case
/// wrong even for those that can: four sharps to four flats share a staff
/// position, and the circle would print a natural under the flat that replaces
/// it.
pub fn cancellations(clef: &Clef, previous: &Key, next: &Key) -> Vec<i32> {
    let kept: Vec<i32> = signature(clef, next)
        .into_iter()
        .map(|(position, _)| position)
        .collect();
    signature(clef, previous)
        .into_iter()
        .map(|(position, _)| position)
        .filter(|position| !kept.contains(position))
        .collect()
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

    /// The positions of a traditional signature, which is what most of these
    /// tests are about; the accidental is the same at every one of them.
    fn traditional(clef: &Clef, fifths: i8) -> Vec<i32> {
        signature(clef, &Key::Fifths(fifths))
            .into_iter()
            .map(|(position, _)| position)
            .collect()
    }

    #[test]
    fn a_signature_that_names_its_steps_draws_what_it_names() {
        let key = Key::Custom(vec![
            (Step::F, Accidental::Sharp),
            (Step::B, Accidental::Flat),
        ]);
        let drawn = signature(&Clef::TREBLE, &key);
        let accidentals: Vec<Accidental> = drawn.iter().map(|(_, a)| *a).collect();
        assert_eq!(accidentals, vec![Accidental::Sharp, Accidental::Flat]);
        for (position, _) in drawn {
            assert!(
                (-1..=9).contains(&position),
                "{position} too far from the staff"
            );
        }
    }

    #[test]
    fn a_named_signature_draws_where_a_traditional_one_would() {
        // The first two flats of E flat major, named rather than counted.
        let named = Key::Custom(vec![
            (Step::B, Accidental::Flat),
            (Step::E, Accidental::Flat),
        ]);
        for clef in [Clef::TREBLE, Clef::BASS, Clef::ALTO] {
            let drawn: Vec<i32> = signature(&clef, &named)
                .into_iter()
                .map(|(position, _)| position)
                .collect();
            assert_eq!(drawn, traditional(&clef, -2), "{clef:?} disagrees");
        }
    }

    #[test]
    fn a_quarter_tone_key_stands_where_its_flats_and_sharps_do() {
        let flats = [
            Accidental::QuarterFlat,
            Accidental::ThreeQuarterFlat,
            Accidental::NaturalDown,
            Accidental::FlatUp,
            Accidental::FlatDown,
        ];
        let sharps = [
            Accidental::QuarterSharp,
            Accidental::ThreeQuarterSharp,
            Accidental::NaturalUp,
            Accidental::SharpUp,
            Accidental::SharpDown,
        ];
        let signs = flats
            .map(|sign| (sign, Accidental::Flat))
            .into_iter()
            .chain(sharps.map(|sign| (sign, Accidental::Sharp)));
        for (sign, plain) in signs {
            for step in (0..7).map(Step::from_diatonic_index) {
                let drawn = |sign| signature(&Clef::BASS, &Key::Custom(vec![(step, sign)]));
                assert_eq!(
                    drawn(sign),
                    [(drawn(plain)[0].0, sign)],
                    "{sign:?} {step:?}"
                );
            }
        }
    }

    #[test]
    fn a_named_signature_is_cancelled_where_the_next_one_leaves_it_alone() {
        let key = Key::Custom(vec![
            (Step::F, Accidental::Sharp),
            (Step::B, Accidental::Flat),
        ]);
        let kept = Key::Custom(vec![(Step::F, Accidental::Sharp)]);
        let cancelled = cancellations(&Clef::TREBLE, &key, &kept);
        assert_eq!(cancelled.len(), 1, "only the flat went");
        assert!(cancellations(&Clef::TREBLE, &key, &key).is_empty());
    }

    #[test]
    fn treble_uses_the_tabulated_layout() {
        assert_eq!(traditional(&Clef::TREBLE, 3), vec![8, 5, 9]);
        assert_eq!(traditional(&Clef::TREBLE, -2), vec![4, 7]);
    }

    #[test]
    fn bass_sits_two_steps_lower_than_treble() {
        assert_eq!(traditional(&Clef::BASS, 3), vec![6, 3, 7]);
        assert_eq!(traditional(&Clef::BASS, -2), vec![2, 5]);
    }

    #[test]
    fn alto_sits_one_step_lower_than_treble() {
        assert_eq!(traditional(&Clef::ALTO, 4), vec![7, 4, 8, 5]);
    }

    #[test]
    fn no_accidental_strays_far_from_the_staff() {
        // The convention allows one step past either edge — the third sharp of
        // a treble signature sits above the top line — but never further, which
        // is exactly what keeps a signature from needing ledger lines.
        for clef in [Clef::TREBLE, Clef::BASS, Clef::ALTO] {
            for fifths in -7..=7 {
                for position in traditional(&clef, fifths) {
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
        assert_eq!(
            cancellations(&Clef::TREBLE, &Key::Fifths(4), &Key::Fifths(2)),
            vec![9, 6]
        );
    }

    #[test]
    fn adding_sharps_cancels_nothing() {
        assert!(cancellations(&Clef::TREBLE, &Key::Fifths(2), &Key::Fifths(4)).is_empty());
    }

    #[test]
    fn swapping_sharps_for_flats_cancels_every_one() {
        assert_eq!(
            cancellations(&Clef::TREBLE, &Key::Fifths(3), &Key::Fifths(-2)),
            vec![8, 5, 9]
        );
    }

    #[test]
    fn a_place_the_new_signature_marks_is_not_cancelled_first() {
        // Four sharps to four flats: both signatures write something at
        // position 6, so a natural there would only be crossed out by the flat
        // that follows it.
        let sharps = Key::Fifths(4);
        let flats = Key::Fifths(-4);
        assert!(traditional(&Clef::TREBLE, 4).contains(&6));
        assert!(traditional(&Clef::TREBLE, -4).contains(&6));
        assert_eq!(cancellations(&Clef::TREBLE, &sharps, &flats), vec![8, 5, 9]);
    }

    #[test]
    fn an_open_key_cancels_the_whole_signature() {
        assert_eq!(
            cancellations(&Clef::TREBLE, &Key::Fifths(-2), &Key::Fifths(0)),
            vec![4, 7]
        );
    }

    #[test]
    fn an_open_key_signature_draws_nothing() {
        assert!(traditional(&Clef::TREBLE, 0).is_empty());
    }
}
