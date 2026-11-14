//! Written note values and the musical time they occupy.
//!
//! Time is kept as an exact rational number of whole notes rather than as a
//! tick count, so that tuplets nest without rounding error and the tick
//! resolution of an imported file never leaks into the model.

use serde::{Deserialize, Serialize};

use num_rational::Ratio;

use crate::score::TimeSignature;

/// Musical time measured in whole notes.
pub type Beats = Ratio<i64>;

/// The written shape of a note or rest, before dots and tuplets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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

    /// The next shorter value (a half for a whole), `None` for the shortest.
    ///
    /// A two-chord tremolo taken apart becomes notes of this value.
    pub const fn halved(self) -> Option<Self> {
        match self {
            Self::Maxima => Some(Self::Longa),
            Self::Longa => Some(Self::Breve),
            Self::Breve => Some(Self::Whole),
            Self::Whole => Some(Self::Half),
            Self::Half => Some(Self::Quarter),
            Self::Quarter => Some(Self::Eighth),
            Self::Eighth => Some(Self::Sixteenth),
            Self::Sixteenth => Some(Self::ThirtySecond),
            Self::ThirtySecond => Some(Self::SixtyFourth),
            Self::SixtyFourth => Some(Self::HundredTwentyEighth),
            Self::HundredTwentyEighth => Some(Self::TwoHundredFiftySixth),
            Self::TwoHundredFiftySixth => None,
        }
    }
}

/// The shape a notehead is drawn in.
///
/// A shape is a notational choice standing beside the note value, not a
/// consequence of it: an X head marks a cymbal or a ghost note, a diamond a
/// harmonic, a slash a bar of rhythm. The value still decides whether the head
/// is filled, open or a breve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum NoteheadShape {
    #[default]
    Normal,
    X,
    CircleX,
    Diamond,
    /// Pointing up, which is the one MusicXML means by `triangle`.
    Triangle,
    /// A plus sign, which MusicXML calls `cross`.
    Cross,
    Slash,
    Square,
}

impl NoteheadShape {
    /// The SMuFL notehead for this shape at this value.
    ///
    /// `filled` overrides what the value would choose: `Some(false)` draws the
    /// open head of a value shorter than a half note, `Some(true)` the black
    /// head of a half or whole. A breve or longer has no black head and is left
    /// alone.
    ///
    /// The families are not laid out alike — the black circled X drops the
    /// suffix, and slash and square do not cover every value — so this is a
    /// table rather than a rule, checked against the font's own glyph names.
    pub fn glyph(self, value: NoteValue, filled: Option<bool>) -> &'static str {
        use NoteValue::{Breve, Half, Longa, Maxima, Quarter, Whole};
        // Each family pairs its black and open heads by value, so asking for the
        // other fill is asking for the value that draws it.
        let value = match filled {
            Some(false) if value > Half => Half,
            Some(true) if value == Half || value == Whole => Quarter,
            _ => value,
        };
        match self {
            Self::Normal => value.notehead_glyph(),
            Self::X => match value {
                Maxima | Longa | Breve => "noteheadXDoubleWhole",
                Whole => "noteheadXWhole",
                Half => "noteheadXHalf",
                _ => "noteheadXBlack",
            },
            Self::CircleX => match value {
                Maxima | Longa | Breve => "noteheadCircleXDoubleWhole",
                Whole => "noteheadCircleXWhole",
                Half => "noteheadCircleXHalf",
                _ => "noteheadCircleX",
            },
            Self::Diamond => match value {
                Maxima | Longa | Breve => "noteheadDiamondDoubleWhole",
                Whole => "noteheadDiamondWhole",
                Half => "noteheadDiamondHalf",
                _ => "noteheadDiamondBlack",
            },
            Self::Triangle => match value {
                Maxima | Longa | Breve => "noteheadTriangleUpDoubleWhole",
                Whole => "noteheadTriangleUpWhole",
                Half => "noteheadTriangleUpHalf",
                _ => "noteheadTriangleUpBlack",
            },
            Self::Cross => match value {
                Maxima | Longa | Breve => "noteheadPlusDoubleWhole",
                Whole => "noteheadPlusWhole",
                Half => "noteheadPlusHalf",
                _ => "noteheadPlusBlack",
            },
            Self::Slash => match value {
                Maxima | Longa | Breve => "noteheadSlashWhiteDoubleWhole",
                Whole => "noteheadSlashWhiteWhole",
                Half => "noteheadSlashWhiteHalf",
                _ => "noteheadSlashHorizontalEnds",
            },
            // Bravura carries only the two; an open square stands for every
            // value a half note or longer.
            Self::Square => match value {
                Maxima | Longa | Breve | Whole | Half => "noteheadSquareWhite",
                _ => "noteheadSquareBlack",
            },
        }
    }

    /// The name MusicXML uses for this shape in a `<notehead>` element.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::X => "x",
            Self::CircleX => "circle-x",
            Self::Diamond => "diamond",
            Self::Triangle => "triangle",
            Self::Cross => "cross",
            Self::Slash => "slash",
            Self::Square => "square",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [
            Self::Normal,
            Self::X,
            Self::CircleX,
            Self::Diamond,
            Self::Triangle,
            Self::Cross,
            Self::Slash,
            Self::Square,
        ]
        .into_iter()
        .find(|shape| shape.as_str() == text)
    }
}

/// A ratio that shortens the notes inside a tuplet.
///
/// `actual` notes are played in the time of `normal` notes, so a triplet is
/// `actual = 3, normal = 2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

/// How long an event lasts.
///
/// Usually a value as an engraver writes it, but not always: two things in real
/// music have a length and no written value of their own, and a written value
/// standing in for either of them says something false. A whole-measure rest
/// lasts its measure whatever the metre is — writing it as a whole note claims
/// four beats in a bar of three — and a captured performance has lengths no run
/// of note values expresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Duration {
    /// A value as an engraver writes it.
    Written {
        value: NoteValue,
        #[serde(default)]
        dots: u8,
        #[serde(default)]
        tuplet: Option<TupletRatio>,
    },
    /// As long as the measure it stands in; the metre answers how long that is.
    Measure,
    /// An exact length with no written value: a captured performance, or a hole
    /// no run of values expresses. A quantiser's input, and its output is
    /// `Written`.
    Exact(Beats),
}

impl Duration {
    pub const fn new(value: NoteValue) -> Self {
        Self::Written {
            value,
            dots: 0,
            tuplet: None,
        }
    }

    pub const fn dotted(value: NoteValue, dots: u8) -> Self {
        Self::Written {
            value,
            dots,
            tuplet: None,
        }
    }

    /// Puts a written duration inside a tuplet; anything else is returned as it
    /// was, since a length that is not written cannot be a tuplet member.
    pub const fn with_tuplet(self, ratio: TupletRatio) -> Self {
        match self {
            Self::Written { value, dots, .. } => Self::Written {
                value,
                dots,
                tuplet: Some(ratio),
            },
            other => other,
        }
    }

    /// The note value this was written with, if it was written with one.
    pub const fn value(self) -> Option<NoteValue> {
        match self {
            Self::Written { value, .. } => Some(value),
            _ => None,
        }
    }

    /// How many augmentation dots follow the notehead; none where there is no
    /// written value to dot.
    pub const fn dots(self) -> u8 {
        match self {
            Self::Written { dots, .. } => dots,
            _ => 0,
        }
    }

    pub const fn tuplet(self) -> Option<TupletRatio> {
        match self {
            Self::Written { tuplet, .. } => tuplet,
            _ => None,
        }
    }

    /// The sounding length in whole notes.
    ///
    /// The metre is passed in rather than resolved once and cached, because a
    /// cached length is a second place the truth can live and only one kind of
    /// duration ever needs it.
    pub fn whole_notes(self, time: &TimeSignature) -> Beats {
        match self {
            Self::Written {
                value,
                dots,
                tuplet,
            } => {
                // Each dot adds half of what has accumulated so far, which is
                // the same as scaling by (2^(n+1) - 1) / 2^n for n dots.
                let dots = dots.min(8) as u32;
                let scale = Ratio::new((1i64 << (dots + 1)) - 1, 1i64 << dots);
                let base = value.whole_notes() * scale;
                match tuplet {
                    Some(tuplet) => base * tuplet.factor(),
                    None => base,
                }
            }
            Self::Measure => time.measure_length(),
            Self::Exact(beats) => beats,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn common() -> TimeSignature {
        TimeSignature::new(4, 4)
    }

    #[test]
    fn dots_add_halves() {
        assert_eq!(
            Duration::new(NoteValue::Half).whole_notes(&common()),
            Ratio::new(1, 2)
        );
        assert_eq!(
            Duration::dotted(NoteValue::Half, 1).whole_notes(&common()),
            Ratio::new(3, 4)
        );
        assert_eq!(
            Duration::dotted(NoteValue::Half, 2).whole_notes(&common()),
            Ratio::new(7, 8)
        );
    }

    #[test]
    fn a_triplet_eighth_is_a_third_of_a_quarter() {
        let triplet = Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2));
        assert_eq!(triplet.whole_notes(&common()) * 3, Ratio::new(1, 4));
    }

    #[test]
    fn a_measure_long_rest_answers_the_metre_it_stands_in() {
        assert_eq!(Duration::Measure.whole_notes(&common()), Ratio::new(1, 1));
        assert_eq!(
            Duration::Measure.whole_notes(&TimeSignature::new(3, 4)),
            Ratio::new(3, 4)
        );
    }

    #[test]
    fn halving_steps_down_one_value() {
        assert_eq!(NoteValue::Whole.halved(), Some(NoteValue::Half));
        assert_eq!(NoteValue::Half.halved(), Some(NoteValue::Quarter));
        assert_eq!(NoteValue::TwoHundredFiftySixth.halved(), None);
    }

    #[test]
    fn a_length_with_no_written_value_keeps_it_exactly() {
        let captured = Duration::Exact(Ratio::new(7, 30));
        assert_eq!(captured.whole_notes(&common()), Ratio::new(7, 30));
        assert_eq!(captured.value(), None);
        assert_eq!(captured.dots(), 0);
        // A tuplet needs a written value to shorten; there is none to shorten.
        assert_eq!(captured.with_tuplet(TupletRatio::new(3, 2)), captured);
    }
}
