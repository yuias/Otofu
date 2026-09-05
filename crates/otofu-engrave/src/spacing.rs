//! Horizontal spacing of a rhythmic column.
//!
//! Notes are not spaced in proportion to their duration: a whole note four
//! times as wide as a quarter wastes paper and reads badly. The long-standing
//! solution, and the one used here, is to make the space grow with the
//! *logarithm* of the duration, so that each halving of the note value removes
//! a constant amount of space.

use otofu_model::Beats;

/// Parameters of the spacing function.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spacing {
    /// Space given to a note of exactly [`Spacing::reference`].
    pub base: f32,
    /// The duration that receives [`Spacing::base`] space.
    pub reference: Beats,
    /// Space never falls below this, however short the note.
    pub minimum: f32,
}

impl Default for Spacing {
    fn default() -> Self {
        Self {
            // Anchored on the sixteenth rather than the eighth, which is what
            // sets the whole curve: it gives a sixteenth 1.5 spaces, an eighth
            // 3, a quarter 4.5 and a half 6. Measured against engraved piano
            // scores, where a four-four measure of eighths runs about twenty
            // four spaces; anchoring on the eighth halved that and left the
            // short notes crushed together.
            base: 1.5,
            reference: Beats::new(1, 16),
            // A thirty-second and anything shorter share this, since past the
            // sixteenth the curve would give away the room a notehead needs.
            minimum: 1.2,
        }
    }
}

impl Spacing {
    /// The space a note of `duration` would like to occupy, in staff spaces.
    pub fn ideal_width(&self, duration: Beats) -> f32 {
        if *duration.numer() <= 0 {
            return self.minimum;
        }
        let ratio = ratio_to_f32(duration) / ratio_to_f32(self.reference);
        let width = self.base * (1.0 + ratio.log2());
        width.max(self.minimum)
    }
}

fn ratio_to_f32(value: Beats) -> f32 {
    *value.numer() as f32 / *value.denom() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halving_the_duration_removes_a_constant_amount() {
        let spacing = Spacing::default();
        let whole = spacing.ideal_width(Beats::new(1, 1));
        let half = spacing.ideal_width(Beats::new(1, 2));
        let quarter = spacing.ideal_width(Beats::new(1, 4));
        assert!((whole - half - (half - quarter)).abs() < 1e-4);
    }

    #[test]
    fn an_eighth_is_twice_the_reference_width() {
        let spacing = Spacing::default();
        assert!((spacing.ideal_width(Beats::new(1, 8)) - 2.0 * spacing.base).abs() < 1e-4);
    }

    #[test]
    fn the_curve_matches_the_engraved_table() {
        // The values printed scores use, to within a tenth of a space.
        let spacing = Spacing::default();
        for (duration, expected) in [
            (Beats::new(1, 16), 1.5),
            (Beats::new(1, 8), 3.0),
            (Beats::new(1, 4), 4.5),
            (Beats::new(1, 2), 6.0),
            (Beats::new(1, 1), 7.5),
        ] {
            assert!((spacing.ideal_width(duration) - expected).abs() < 0.1);
        }
    }

    #[test]
    fn very_short_notes_stop_at_the_minimum() {
        let spacing = Spacing::default();
        assert_eq!(spacing.ideal_width(Beats::new(1, 256)), spacing.minimum);
    }
}
