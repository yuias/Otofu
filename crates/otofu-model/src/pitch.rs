//! Pitch, spelled the way it is written rather than the way it sounds.

use serde::{Deserialize, Serialize};

/// A diatonic step name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Step {
    C,
    D,
    E,
    F,
    G,
    A,
    B,
}

impl Step {
    /// Position within the octave counted in diatonic steps from C.
    ///
    /// This is what fixes a note's vertical position on a staff; the
    /// chromatic alteration does not move the notehead.
    pub const fn diatonic_index(self) -> i32 {
        match self {
            Self::C => 0,
            Self::D => 1,
            Self::E => 2,
            Self::F => 3,
            Self::G => 4,
            Self::A => 5,
            Self::B => 6,
        }
    }

    pub const fn from_diatonic_index(index: i32) -> Self {
        match index.rem_euclid(7) {
            0 => Self::C,
            1 => Self::D,
            2 => Self::E,
            3 => Self::F,
            4 => Self::G,
            5 => Self::A,
            _ => Self::B,
        }
    }

    /// The step's name as MusicXML and most user interfaces spell it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::C => "C",
            Self::D => "D",
            Self::E => "E",
            Self::F => "F",
            Self::G => "G",
            Self::A => "A",
            Self::B => "B",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "C" | "c" => Self::C,
            "D" | "d" => Self::D,
            "E" | "e" => Self::E,
            "F" | "f" => Self::F,
            "G" | "g" => Self::G,
            "A" | "a" => Self::A,
            "B" | "b" => Self::B,
            _ => return None,
        })
    }
}

/// A written pitch.
///
/// The alteration is counted in quarter-tones rather than semitones, so that a
/// source spelling a half-sharp is kept as written rather than rounded to the
/// nearest semitone. A sharp is 2, a double flat -4, a half-sharp 1. The field
/// is named for its unit because the meaning changed while the type did not,
/// and a silent reinterpretation of every existing `1` would have compiled.
///
/// Octave numbering is scientific: middle C is `C4`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Pitch {
    pub step: Step,
    #[serde(default)]
    pub alter_quarters: i8,
    pub octave: i8,
}

impl Pitch {
    /// A pitch altered by whole semitones, which is how nearly every source and
    /// every caller spells one: 1 is a sharp, -2 a double flat.
    pub const fn new(step: Step, semitones: i8, octave: i8) -> Self {
        Self::altered(step, semitones * 2, octave)
    }

    /// A pitch altered by quarter-tones, for the microtones `new` cannot spell.
    pub const fn altered(step: Step, alter_quarters: i8, octave: i8) -> Self {
        Self {
            step,
            alter_quarters,
            octave,
        }
    }

    /// The pitch's position on an imaginary infinite diatonic ladder, counted
    /// from C0 upwards. Two pitches one staff position apart differ by one.
    pub fn diatonic_position(self) -> i32 {
        self.octave as i32 * 7 + self.step.diatonic_index()
    }

    /// MIDI note number, for playback and for interval arithmetic.
    ///
    /// A microtonal alteration has no MIDI number, so it rounds towards the
    /// natural: a half-sharp C and a half-flat C both answer plain C.
    pub fn midi_number(self) -> i32 {
        const SEMITONES: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
        (self.octave as i32 + 1) * 12
            + SEMITONES[self.step.diatonic_index() as usize]
            + (self.alter_quarters / 2) as i32
    }
}

/// The accidental drawn in front of a notehead.
///
/// This is a notational choice, not a consequence of the pitch's alteration:
/// the same altered pitch may need a courtesy accidental in one bar and none in
/// the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Accidental {
    DoubleFlat,
    Flat,
    Natural,
    Sharp,
    DoubleSharp,
}

impl Accidental {
    /// The semitone alteration this accidental spells.
    pub const fn alter(self) -> i8 {
        match self {
            Self::DoubleFlat => -2,
            Self::Flat => -1,
            Self::Natural => 0,
            Self::Sharp => 1,
            Self::DoubleSharp => 2,
        }
    }

    pub const fn from_alter(alter: i8) -> Option<Self> {
        Some(match alter {
            -2 => Self::DoubleFlat,
            -1 => Self::Flat,
            0 => Self::Natural,
            1 => Self::Sharp,
            2 => Self::DoubleSharp,
            _ => return None,
        })
    }

    /// The canonical SMuFL glyph name for this accidental.
    pub const fn glyph_name(self) -> &'static str {
        match self {
            Self::DoubleFlat => "accidentalDoubleFlat",
            Self::Flat => "accidentalFlat",
            Self::Natural => "accidentalNatural",
            Self::Sharp => "accidentalSharp",
            Self::DoubleSharp => "accidentalDoubleSharp",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn middle_c_is_midi_60() {
        assert_eq!(Pitch::new(Step::C, 0, 4).midi_number(), 60);
        assert_eq!(Pitch::new(Step::B, 1, 3).midi_number(), 60);
    }

    #[test]
    fn a_semitone_is_two_quarter_tones() {
        assert_eq!(Pitch::new(Step::C, 1, 4).alter_quarters, 2);
        assert_eq!(Pitch::new(Step::B, -2, 3).alter_quarters, -4);
    }

    #[test]
    fn a_microtone_survives_and_sounds_as_its_natural() {
        let half_sharp = Pitch::altered(Step::C, 1, 4);
        let half_flat = Pitch::altered(Step::C, -1, 4);
        assert_ne!(half_sharp, half_flat);
        assert_eq!(half_sharp.midi_number(), 60);
        assert_eq!(half_flat.midi_number(), 60);
    }

    #[test]
    fn enharmonics_occupy_different_staff_positions() {
        let b_sharp = Pitch::new(Step::B, 1, 3);
        let c = Pitch::new(Step::C, 0, 4);
        assert_eq!(b_sharp.midi_number(), c.midi_number());
        assert_ne!(b_sharp.diatonic_position(), c.diatonic_position());
    }
}
