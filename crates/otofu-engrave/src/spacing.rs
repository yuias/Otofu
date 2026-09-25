//! Horizontal spacing of a rhythmic column.
//!
//! Notes are not spaced in proportion to their duration: a whole note four
//! times as wide as a quarter wastes paper and reads badly. The long-standing
//! solution, and the one used here, is to make the space grow with the
//! *logarithm* of the duration, so that each halving of the note value removes
//! a constant amount of space.

use serde::{Deserialize, Serialize};

use otofu_model::Beats;

/// How the space between two neighbouring onsets is decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SpacingRule {
    /// By the distance between the two onsets alone.
    #[default]
    InterOnset,
    /// By the shortest note or rest sounding across the gap, in proportion
    /// to how much of it the gap covers, so a note cut into pieces by
    /// another voice's onsets still takes the space it would take alone,
    /// instead of the concave curve charging each piece close to what it
    /// would charge the whole note.
    ShortestSounding,
}

/// Which ink one column has to clear before the next column's lead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Clearance {
    /// Every staff's and lyric line's ink is pooled into one floor per
    /// column, so a wide chord or syllable on one staff pushes every other
    /// staff's columns apart too, whether or not they share any ink there.
    #[default]
    AllStaves,
    /// Each staff, and each lyric line, is cleared against only its own
    /// earlier ink, so interleaved onsets on different staves no longer
    /// compete for room neither of them actually needs.
    PerStaff,
}

/// Parameters of the spacing function.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Spacing {
    /// Space given to a note of exactly [`Spacing::reference`].
    pub base: f32,
    /// The duration that receives [`Spacing::base`] space.
    pub reference: Beats,
    /// Space never falls below this, however short the note.
    pub minimum: f32,
    /// How a step's ideal width is decided; see [`SpacingRule`].
    #[serde(default)]
    pub rule: SpacingRule,
    /// What ink an onset's floor is measured against; see [`Clearance`].
    #[serde(default)]
    pub clearance: Clearance,
}

impl Default for Spacing {
    fn default() -> Self {
        Self {
            // Anchored on the sixteenth rather than the eighth, which is what
            // sets the whole curve: a sixteenth gets 1.5 spaces, an eighth 3,
            // a quarter 4.5 and a half 6. That puts a four-four measure of
            // eighths at about twenty-four spaces before justification, which
            // is what engraved piano scores use; anchoring on the eighth
            // halved it and left the short notes crushed together.
            base: 1.5,
            reference: Beats::new(1, 16),
            // Where the curve runs out. With the values above it does so just
            // past the sixteenth, so a thirty-second and anything shorter
            // share this width. Move `base` or `reference` and that boundary
            // moves with them.
            minimum: 1.2,
            rule: SpacingRule::InterOnset,
            clearance: Clearance::AllStaves,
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

    #[test]
    fn the_shortest_notes_the_curve_still_separates_are_kept_apart() {
        // The floor must not swallow a value the curve still distinguishes, or
        // two different note values would be spaced identically.
        let spacing = Spacing::default();
        assert!(spacing.ideal_width(Beats::new(1, 16)) > spacing.minimum);
    }
}
