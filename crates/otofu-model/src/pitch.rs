//! Pitch, spelled the way it is written rather than the way it sounds.

/// A diatonic step name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
/// `alter` counts chromatic semitones away from the natural step, so 1 is a
/// sharp and -2 a double flat. Octave numbering is scientific: middle C is
/// `C4`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Pitch {
    pub step: Step,
    pub alter: i8,
    pub octave: i8,
}

impl Pitch {
    pub const fn new(step: Step, alter: i8, octave: i8) -> Self {
        Self {
            step,
            alter,
            octave,
        }
    }

    /// The pitch's position on an imaginary infinite diatonic ladder, counted
    /// from C0 upwards. Two pitches one staff position apart differ by one.
    pub fn diatonic_position(self) -> i32 {
        self.octave as i32 * 7 + self.step.diatonic_index()
    }

    /// MIDI note number, for playback and for interval arithmetic.
    pub fn midi_number(self) -> i32 {
        const SEMITONES: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
        (self.octave as i32 + 1) * 12
            + SEMITONES[self.step.diatonic_index() as usize]
            + self.alter as i32
    }
}

/// The accidental drawn in front of a notehead.
///
/// This is a notational choice, not a consequence of [`Pitch::alter`]: the same
/// altered pitch may need a courtesy accidental in one bar and none in the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    fn enharmonics_occupy_different_staff_positions() {
        let b_sharp = Pitch::new(Step::B, 1, 3);
        let c = Pitch::new(Step::C, 0, 4);
        assert_eq!(b_sharp.midi_number(), c.midi_number());
        assert_ne!(b_sharp.diatonic_position(), c.diatonic_position());
    }
}
