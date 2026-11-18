//! Horizontal spacing of a rhythmic column.
//!
//! Notes are not spaced in proportion to their duration: a whole note four
//! times as wide as a quarter wastes paper and reads badly. Space instead
//! grows by a constant factor per doubling of the note value, which makes it
//! logarithmic in the duration. The factor is the golden ratio and a quarter
//! gets 3.5 staff spaces: those are Finale's default engraving spacing, and
//! layouts exported from Finale follow that ratio from the sixteenth to the
//! dotted quarter (a quarter is about 1.61 times an eighth).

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
    AllStaves,
    /// Each staff, and each lyric line, is cleared against only its own
    /// earlier ink, so interleaved onsets on different staves no longer
    /// compete for room neither of them actually needs.
    #[default]
    PerStaff,
}

/// Parameters of the spacing function.
///
/// A setting missing from a saved document, or one this version no longer has,
/// does not refuse the file: the missing ones take their defaults and the
/// retired ones are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spacing {
    /// Space given to a quarter note, in staff spaces.
    pub quarter: f32,
    /// The factor by which the space grows with each doubling of the note
    /// value.
    pub growth: f32,
    /// Space never falls below this, however short the note.
    pub minimum: f32,
    /// How a step's ideal width is decided; see [`SpacingRule`].
    pub rule: SpacingRule,
    /// What ink an onset's floor is measured against; see [`Clearance`].
    pub clearance: Clearance,
}

impl Default for Spacing {
    fn default() -> Self {
        Self {
            // Finale's engraving spacing: the golden ratio per doubling with a
            // quarter at 3.5 spaces, which gives a sixteenth 1.34, an eighth
            // 2.16, a half 5.66 and a whole 9.16.
            quarter: 3.5,
            growth: 1.6179,
            // Just under the thirty-second (0.826), so a thirty-second and a
            // sixteenth still differ and only shorter notes share this width.
            // Notes on one staff are held apart by the ink floor regardless.
            minimum: 0.8,
            rule: SpacingRule::InterOnset,
            clearance: Clearance::PerStaff,
        }
    }
}

impl Spacing {
    /// The space a note of `duration` would like to occupy, in staff spaces.
    pub fn ideal_width(&self, duration: Beats) -> f32 {
        if *duration.numer() <= 0 {
            return self.minimum;
        }
        let doublings = (ratio_to_f32(duration) / ratio_to_f32(Beats::new(1, 4))).log2();
        (self.quarter * self.growth.powf(doublings)).max(self.minimum)
    }
}

fn ratio_to_f32(value: Beats) -> f32 {
    *value.numer() as f32 / *value.denom() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halving_the_duration_divides_the_width_by_a_constant() {
        let spacing = Spacing::default();
        let widths = [1, 2, 4, 8, 16].map(|denom| spacing.ideal_width(Beats::new(1, denom)));
        for pair in widths.windows(2) {
            assert!((pair[0] / pair[1] - spacing.growth).abs() < 1e-3);
        }
    }

    #[test]
    fn the_curve_matches_the_table() {
        let spacing = Spacing::default();
        for (duration, expected) in [
            (Beats::new(1, 16), 1.34),
            (Beats::new(1, 8), 2.16),
            (Beats::new(1, 4), 3.5),
            (Beats::new(1, 2), 5.66),
            (Beats::new(1, 1), 9.16),
        ] {
            let width = spacing.ideal_width(duration);
            assert!((width - expected).abs() < 0.01, "{duration}: {width}");
        }
    }

    #[test]
    fn very_short_notes_stop_at_the_minimum() {
        let spacing = Spacing::default();
        assert_eq!(spacing.ideal_width(Beats::new(1, 256)), spacing.minimum);
        assert_eq!(spacing.ideal_width(Beats::new(0, 1)), spacing.minimum);
    }

    #[test]
    fn the_shortest_notes_the_curve_still_separates_are_kept_apart() {
        // The floor must not swallow a value the curve still distinguishes, or
        // two different note values would be spaced identically.
        let spacing = Spacing::default();
        assert!(spacing.ideal_width(Beats::new(1, 16)) > spacing.minimum);
        assert!(spacing.ideal_width(Beats::new(1, 32)) > spacing.minimum);
    }
}
