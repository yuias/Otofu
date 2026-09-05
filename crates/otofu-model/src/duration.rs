//! Written note values and the musical time they occupy.
//!
//! Time is kept as an exact rational number of whole notes rather than as a
//! tick count, so that tuplets nest without rounding error and the tick
//! resolution of an imported file never leaks into the model.

use num_rational::Ratio;

/// Musical time measured in whole notes.
pub type Beats = Ratio<i64>;

/// The written shape of a note or rest, before dots and tuplets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NoteValue {
    Maxima,
    Longa,
    Breve,
    Whole,
    Half,
    Quarter,
    Eighth,
    Sixteenth,
    ThirtySecond,
    SixtyFourth,
    HundredTwentyEighth,
    TwoHundredFiftySixth,
}

impl NoteValue {
    /// Every value from longest to shortest.
    pub const ALL: [Self; 12] = [
        Self::Maxima,
        Self::Longa,
        Self::Breve,
        Self::Whole,
        Self::Half,
        Self::Quarter,
        Self::Eighth,
        Self::Sixteenth,
        Self::ThirtySecond,
        Self::SixtyFourth,
        Self::HundredTwentyEighth,
        Self::TwoHundredFiftySixth,
    ];

    /// The undotted length in whole notes.
    pub fn whole_notes(self) -> Beats {
        match self {
            Self::Maxima => Ratio::from_integer(8),
            Self::Longa => Ratio::from_integer(4),
            Self::Breve => Ratio::from_integer(2),
            Self::Whole => Ratio::from_integer(1),
            Self::Half => Ratio::new(1, 2),
            Self::Quarter => Ratio::new(1, 4),
            Self::Eighth => Ratio::new(1, 8),
            Self::Sixteenth => Ratio::new(1, 16),
            Self::ThirtySecond => Ratio::new(1, 32),
            Self::SixtyFourth => Ratio::new(1, 64),
            Self::HundredTwentyEighth => Ratio::new(1, 128),
            Self::TwoHundredFiftySixth => Ratio::new(1, 256),
        }
    }

    /// How many flags or beams the value carries; zero for a quarter or longer.
    pub const fn flag_count(self) -> u8 {
        match self {
            Self::Maxima | Self::Longa | Self::Breve | Self::Whole | Self::Half | Self::Quarter => {
                0
            }
            Self::Eighth => 1,
            Self::Sixteenth => 2,
            Self::ThirtySecond => 3,
            Self::SixtyFourth => 4,
            Self::HundredTwentyEighth => 5,
            Self::TwoHundredFiftySixth => 6,
        }
    }

    /// Whether a note of this value is drawn with a stem.
    pub const fn has_stem(self) -> bool {
        !matches!(self, Self::Maxima | Self::Longa | Self::Breve | Self::Whole)
    }

    /// The SMuFL notehead for this value.
    pub const fn notehead_glyph(self) -> &'static str {
        match self {
            Self::Maxima | Self::Longa | Self::Breve => "noteheadDoubleWhole",
            Self::Whole => "noteheadWhole",
            Self::Half => "noteheadHalf",
            _ => "noteheadBlack",
        }
    }

    /// The SMuFL rest glyph for this value.
    pub const fn rest_glyph(self) -> &'static str {
        match self {
            Self::Maxima => "restMaxima",
            Self::Longa => "restLonga",
            Self::Breve => "restDoubleWhole",
            Self::Whole => "restWhole",
            Self::Half => "restHalf",
            Self::Quarter => "restQuarter",
            Self::Eighth => "rest8th",
            Self::Sixteenth => "rest16th",
            Self::ThirtySecond => "rest32nd",
            Self::SixtyFourth => "rest64th",
            Self::HundredTwentyEighth => "rest128th",
            Self::TwoHundredFiftySixth => "rest256th",
        }
    }

    /// The name MusicXML uses for this value in a `<type>` element.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Maxima => "maxima",
            Self::Longa => "long",
            Self::Breve => "breve",
            Self::Whole => "whole",
            Self::Half => "half",
            Self::Quarter => "quarter",
            Self::Eighth => "eighth",
            Self::Sixteenth => "16th",
            Self::ThirtySecond => "32nd",
            Self::SixtyFourth => "64th",
            Self::HundredTwentyEighth => "128th",
            Self::TwoHundredFiftySixth => "256th",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|value| value.as_str() == text)
    }

    /// The longest value that is not longer than `whole_notes`.
    ///
    /// Used to recover a written value when a source gives only a length.
    pub fn closest_at_most(whole_notes: Beats) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|value| value.whole_notes() <= whole_notes)
    }
}

/// A ratio that shortens the notes inside a tuplet.
///
/// `actual` notes are played in the time of `normal` notes, so a triplet is
/// `actual = 3, normal = 2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TupletRatio {
    pub actual: u16,
    pub normal: u16,
}

impl TupletRatio {
    pub const fn new(actual: u16, normal: u16) -> Self {
        Self { actual, normal }
    }

    fn factor(self) -> Beats {
        Ratio::new(self.normal as i64, self.actual.max(1) as i64)
    }
}

/// A complete written duration: a note value, its augmentation dots and any
/// enclosing tuplet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Duration {
    pub value: NoteValue,
    pub dots: u8,
    pub tuplet: Option<TupletRatio>,
}

impl Duration {
    pub const fn new(value: NoteValue) -> Self {
        Self {
            value,
            dots: 0,
            tuplet: None,
        }
    }

    pub const fn dotted(value: NoteValue, dots: u8) -> Self {
        Self {
            value,
            dots,
            tuplet: None,
        }
    }

    pub const fn with_tuplet(mut self, tuplet: TupletRatio) -> Self {
        self.tuplet = Some(tuplet);
        self
    }

    /// The sounding length in whole notes, dots and tuplet included.
    pub fn whole_notes(self) -> Beats {
        // Each dot adds half of what has accumulated so far, which is the same
        // as scaling by (2^(n+1) - 1) / 2^n for n dots.
        let dots = self.dots.min(8) as u32;
        let scale = Ratio::new((1i64 << (dots + 1)) - 1, 1i64 << dots);
        let base = self.value.whole_notes() * scale;
        match self.tuplet {
            Some(tuplet) => base * tuplet.factor(),
            None => base,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_add_halves() {
        assert_eq!(
            Duration::new(NoteValue::Half).whole_notes(),
            Ratio::new(1, 2)
        );
        assert_eq!(
            Duration::dotted(NoteValue::Half, 1).whole_notes(),
            Ratio::new(3, 4)
        );
        assert_eq!(
            Duration::dotted(NoteValue::Half, 2).whole_notes(),
            Ratio::new(7, 8)
        );
    }

    #[test]
    fn a_triplet_eighth_is_a_third_of_a_quarter() {
        let triplet = Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2));
        assert_eq!(triplet.whole_notes() * 3, Ratio::new(1, 4));
    }
}
