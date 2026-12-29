//! Pitch, spelled the way it is written rather than the way it sounds.

use serde::{Deserialize, Serialize};

use crate::score::{Key, Transpose};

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

    /// Quarter tones from MIDI key 0.
    pub fn quarters(self) -> i32 {
        const SEMITONES: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
        let natural =
            (self.octave as i32 + 1) * 12 + SEMITONES[self.step.diatonic_index() as usize];
        2 * natural + i32::from(self.alter_quarters)
    }

    /// MIDI note number of the semitone at or below the pitch: C a quarter
    /// flat answers B. Rounding one way, rather than towards the natural,
    /// leaves a quarter tone above that key wherever one is left over.
    pub fn midi_number(self) -> i32 {
        self.quarters().div_euclid(2)
    }

    /// Spells a count of quarter tones from MIDI key 0: as
    /// [`Pitch::from_midi`] spells the semitone at or below it, a quarter tone
    /// higher where the count is odd.
    pub fn from_quarters(quarters: i32, in_key: &Key) -> Self {
        let semitone = quarters.div_euclid(2).clamp(0, 127) as u8;
        let mut pitch = Self::from_midi(semitone, in_key);
        pitch.alter_quarters += quarters.rem_euclid(2) as i8;
        pitch
    }

    /// Spells a MIDI note number the way it would be written under a key
    /// signature, for an importer that has only a note number to work from.
    ///
    /// A white key is always spelled as its own natural step, so this never
    /// produces B♯, C♭, E♯ or F♭. A black key is spelled as a sharp of the
    /// step below when `in_key`'s fifths are zero or positive, or a flat of
    /// the step above when they are negative — the same direction a
    /// signature with that many sharps or flats already alters its own steps
    /// in, which is what keeps a black key's spelling agreeing with the key
    /// it is heard in: F♯ in G major (one sharp), B♭ in F major (one flat).
    /// [`Key::Custom`] names no fifths of its own and defaults to sharps.
    pub fn from_midi(midi: u8, in_key: &Key) -> Self {
        const SEMITONES: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
        let midi = midi as i32;
        let flats = in_key.fifths().unwrap_or(0) < 0;
        let (step, alter): (Step, i8) = match midi.rem_euclid(12) {
            0 => (Step::C, 0),
            1 if flats => (Step::D, -1),
            1 => (Step::C, 1),
            2 => (Step::D, 0),
            3 if flats => (Step::E, -1),
            3 => (Step::D, 1),
            4 => (Step::E, 0),
            5 => (Step::F, 0),
            6 if flats => (Step::G, -1),
            6 => (Step::F, 1),
            7 => (Step::G, 0),
            8 if flats => (Step::A, -1),
            8 => (Step::G, 1),
            9 => (Step::A, 0),
            10 if flats => (Step::B, -1),
            10 => (Step::A, 1),
            11 => (Step::B, 0),
            _ => unreachable!("a value taken modulo 12 stays within 0..12"),
        };
        let semitone = SEMITONES[step.diatonic_index() as usize] + alter as i32;
        let octave = (midi - semitone).div_euclid(12) - 1;
        Self::new(step, alter, octave as i8)
    }
}

impl Pitch {
    /// Moves this pitch the way a written note moves under `by`: the letter
    /// follows the diatonic distance and the alteration keeps the chromatic
    /// distance exact, quarter-tones included.
    ///
    /// Where that needs more than a double accidental, the note is spelled
    /// again by [`Pitch::from_quarters`] under `key`, as a pitch heard in that
    /// key would be written.
    pub fn transposed(self, by: Transpose, key: &Key) -> Self {
        let octaves = i32::from(by.octave_change);
        let position = self.diatonic_position() + i32::from(by.diatonic) + 7 * octaves;
        let step = Step::from_diatonic_index(position);
        let octave = position.div_euclid(7).clamp(i8::MIN.into(), i8::MAX.into()) as i8;

        let quarters = self.quarters() + 2 * (i32::from(by.chromatic) + 12 * octaves);
        let alter = quarters - Self::new(step, 0, octave).quarters();
        match i8::try_from(alter) {
            Ok(alter) if alter.abs() <= 4 => Self::altered(step, alter, octave),
            _ => Self::from_quarters(quarters, key),
        }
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
    // Quarter tones, in the Stein-Zimmermann forms and then with arrows.
    QuarterSharp,
    ThreeQuarterSharp,
    QuarterFlat,
    ThreeQuarterFlat,
    NaturalUp,
    NaturalDown,
    SharpUp,
    SharpDown,
    FlatUp,
    FlatDown,
}

/// Which signs quarter tones get where nothing says which.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QuarterForm {
    #[default]
    Stein,
    Arrows,
}

impl Accidental {
    /// The alteration this accidental spells, in quarter tones.
    pub const fn quarters(self) -> i8 {
        match self {
            Self::DoubleFlat => -4,
            Self::ThreeQuarterFlat | Self::FlatDown => -3,
            Self::Flat => -2,
            Self::QuarterFlat | Self::NaturalDown | Self::FlatUp => -1,
            Self::Natural => 0,
            Self::QuarterSharp | Self::NaturalUp | Self::SharpDown => 1,
            Self::Sharp => 2,
            Self::ThreeQuarterSharp | Self::SharpUp => 3,
            Self::DoubleSharp => 4,
        }
    }

    /// The sign for an alteration of `quarters`, with `form` choosing among
    /// those of a quarter tone. `None` past a double sharp or flat.
    pub const fn of_quarters(quarters: i8, form: QuarterForm) -> Option<Self> {
        Some(match (quarters, form) {
            (-4, _) => Self::DoubleFlat,
            (-3, QuarterForm::Stein) => Self::ThreeQuarterFlat,
            (-3, QuarterForm::Arrows) => Self::FlatDown,
            (-2, _) => Self::Flat,
            (-1, QuarterForm::Stein) => Self::QuarterFlat,
            (-1, QuarterForm::Arrows) => Self::NaturalDown,
            (0, _) => Self::Natural,
            (1, QuarterForm::Stein) => Self::QuarterSharp,
            (1, QuarterForm::Arrows) => Self::NaturalUp,
            (2, _) => Self::Sharp,
            (3, QuarterForm::Stein) => Self::ThreeQuarterSharp,
            (3, QuarterForm::Arrows) => Self::SharpUp,
            (4, _) => Self::DoubleSharp,
            _ => return None,
        })
    }

    /// Whether the sign is a natural, sharp or flat with an arrow.
    pub const fn is_arrowed(self) -> bool {
        match self {
            Self::NaturalUp
            | Self::NaturalDown
            | Self::SharpUp
            | Self::SharpDown
            | Self::FlatUp
            | Self::FlatDown => true,
            Self::DoubleFlat
            | Self::Flat
            | Self::Natural
            | Self::Sharp
            | Self::DoubleSharp
            | Self::QuarterSharp
            | Self::ThreeQuarterSharp
            | Self::QuarterFlat
            | Self::ThreeQuarterFlat => false,
        }
    }

    /// The canonical SMuFL glyph name for this accidental.
    pub const fn glyph_name(self) -> &'static str {
        match self {
            Self::DoubleFlat => "accidentalDoubleFlat",
            Self::Flat => "accidentalFlat",
            Self::Natural => "accidentalNatural",
            Self::Sharp => "accidentalSharp",
            Self::DoubleSharp => "accidentalDoubleSharp",
            Self::QuarterSharp => "accidentalQuarterToneSharpStein",
            Self::ThreeQuarterSharp => "accidentalThreeQuarterTonesSharpStein",
            Self::QuarterFlat => "accidentalQuarterToneFlatStein",
            Self::ThreeQuarterFlat => "accidentalThreeQuarterTonesFlatZimmermann",
            Self::NaturalUp => "accidentalQuarterToneSharpNaturalArrowUp",
            Self::NaturalDown => "accidentalQuarterToneFlatNaturalArrowDown",
            Self::SharpUp => "accidentalThreeQuarterTonesSharpArrowUp",
            Self::SharpDown => "accidentalQuarterToneSharpArrowDown",
            Self::FlatUp => "accidentalQuarterToneFlatArrowUp",
            Self::FlatDown => "accidentalThreeQuarterTonesFlatArrowDown",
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
    fn quarter_flat_is_above_the_semitone_below() {
        let half_sharp = Pitch::altered(Step::C, 1, 4);
        let half_flat = Pitch::altered(Step::C, -1, 4);
        assert_eq!(half_sharp.quarters(), 121);
        assert_eq!(half_sharp.midi_number(), 60);
        assert_eq!(half_flat.quarters(), 119);
        assert_eq!(half_flat.midi_number(), 59);
        assert_eq!(
            Pitch::from_quarters(119, &Key::C_MAJOR),
            Pitch::altered(Step::B, 1, 3)
        );
    }

    #[test]
    fn quarter_tone_past_a_double_sharp_is_respelled_in_tune() {
        let major_second_up = Transpose {
            chromatic: 2,
            diatonic: 1,
            octave_change: 0,
        };
        // F would need five quarters.
        assert_eq!(
            Pitch::altered(Step::E, 3, 4).transposed(major_second_up, &Key::C_MAJOR),
            Pitch::altered(Step::G, 1, 4)
        );
    }

    #[test]
    fn quarter_tone_keeps_its_sound_through_every_interval() {
        for key in [Key::C_MAJOR, Key::Fifths(-3)] {
            for step in (0..7).map(Step::from_diatonic_index) {
                for alter in -4..=4 {
                    let pitch = Pitch::altered(step, alter, 4);
                    for diatonic in -7..=7 {
                        for chromatic in -12..=12 {
                            let by = Transpose {
                                chromatic,
                                diatonic,
                                octave_change: 0,
                            };
                            let to = pitch.transposed(by, &key);
                            assert_eq!(
                                to.quarters(),
                                pitch.quarters() + 2 * i32::from(chromatic),
                                "{pitch:?} by {by:?}"
                            );
                            assert!(to.alter_quarters.abs() <= 4, "{pitch:?} by {by:?}");
                        }
                    }
                }
            }
        }
    }

    /// The oracle is the arithmetic in semitones: a sum that halves the
    /// alteration, and a respelling by key number.
    #[test]
    fn counting_quarters_leaves_whole_semitones_as_they_were() {
        fn semitones(pitch: Pitch) -> i32 {
            const SEMITONES: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
            (i32::from(pitch.octave) + 1) * 12
                + SEMITONES[pitch.step.diatonic_index() as usize]
                + i32::from(pitch.alter_quarters / 2)
        }
        fn transposed(pitch: Pitch, by: Transpose, key: &Key) -> Pitch {
            let octaves = i32::from(by.octave_change);
            let position = pitch.diatonic_position() + i32::from(by.diatonic) + 7 * octaves;
            let step = Step::from_diatonic_index(position);
            let octave = position.div_euclid(7) as i8;
            let sound = semitones(pitch) + i32::from(by.chromatic) + 12 * octaves;
            match sound - semitones(Pitch::new(step, 0, octave)) {
                alter @ -2..=2 => Pitch::new(step, alter as i8, octave),
                _ => Pitch::from_midi(sound.clamp(0, 127) as u8, key),
            }
        }
        let steps = || (0..7).map(Step::from_diatonic_index);

        for octave in i8::MIN..=i8::MAX {
            for step in steps() {
                for alter in -2..=2 {
                    let pitch = Pitch::new(step, alter, octave);
                    assert_eq!(pitch.midi_number(), semitones(pitch), "{pitch:?}");
                    assert_eq!(pitch.quarters(), 2 * semitones(pitch), "{pitch:?}");
                    let by = Transpose {
                        chromatic: -2,
                        diatonic: -1,
                        octave_change: 0,
                    };
                    for by in [None, Some(by)] {
                        let shift = by.map_or(0, |by| i32::from(by.chromatic));
                        assert_eq!(
                            Transpose::sounding_quarters(by, pitch),
                            2 * (semitones(pitch) + shift),
                            "{pitch:?}"
                        );
                    }
                }
            }
        }

        for fifths in -7..=7 {
            let key = Key::Fifths(fifths);
            for midi in 0..=127 {
                assert_eq!(
                    Pitch::from_quarters(2 * i32::from(midi), &key),
                    Pitch::from_midi(midi, &key)
                );
            }
            // A step's place on the line of fifths says when a key reaches it.
            for (step, place) in steps().zip([0, 2, 4, -1, 1, 3, 5]) {
                let semitones = (fifths - place + 5).div_euclid(7);
                assert_eq!(key.alteration_quarters(step), 2 * semitones, "{fifths}");
            }
        }
        for (sign, semitones) in [
            (Accidental::DoubleFlat, -2),
            (Accidental::Flat, -1),
            (Accidental::Natural, 0),
            (Accidental::Sharp, 1),
            (Accidental::DoubleSharp, 2),
        ] {
            let key = Key::Custom(vec![(Step::D, sign)]);
            assert_eq!(key.alteration_quarters(Step::D), 2 * semitones);
            assert_eq!(key.alteration_quarters(Step::E), 0);
        }

        // Past both ends of the key numbers too, where a respelling is clamped.
        for key in [Key::C_MAJOR, Key::Fifths(-3)] {
            for octave in -3..=11 {
                for step in steps() {
                    for alter in -2..=2 {
                        let pitch = Pitch::new(step, alter, octave);
                        for diatonic in -7..=7 {
                            for chromatic in -12..=12 {
                                for octave_change in -1..=1 {
                                    let by = Transpose {
                                        chromatic,
                                        diatonic,
                                        octave_change,
                                    };
                                    assert_eq!(
                                        pitch.transposed(by, &key),
                                        transposed(pitch, by, &key),
                                        "{pitch:?} by {by:?}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn enharmonics_occupy_different_staff_positions() {
        let b_sharp = Pitch::new(Step::B, 1, 3);
        let c = Pitch::new(Step::C, 0, 4);
        assert_eq!(b_sharp.midi_number(), c.midi_number());
        assert_ne!(b_sharp.diatonic_position(), c.diatonic_position());
    }

    #[test]
    fn key_60_is_middle_c() {
        assert_eq!(
            Pitch::from_midi(60, &Key::C_MAJOR),
            Pitch::new(Step::C, 0, 4)
        );
    }

    #[test]
    fn c_major_spells_black_keys_sharp() {
        let key = Key::C_MAJOR;
        assert_eq!(Pitch::from_midi(61, &key), Pitch::new(Step::C, 1, 4)); // C#4
        assert_eq!(Pitch::from_midi(63, &key), Pitch::new(Step::D, 1, 4)); // D#4
        assert_eq!(Pitch::from_midi(66, &key), Pitch::new(Step::F, 1, 4)); // F#4
        assert_eq!(Pitch::from_midi(68, &key), Pitch::new(Step::G, 1, 4)); // G#4
        assert_eq!(Pitch::from_midi(70, &key), Pitch::new(Step::A, 1, 4)); // A#4
    }

    #[test]
    fn f_major_spells_black_keys_flat() {
        let key = Key::Fifths(-1);
        assert_eq!(Pitch::from_midi(70, &key), Pitch::new(Step::B, -1, 4)); // Bb4
        assert_eq!(Pitch::from_midi(61, &key), Pitch::new(Step::D, -1, 4)); // Db4
    }

    #[test]
    fn octave_boundaries_never_produce_b_sharp_or_c_flat() {
        // B4 and C5 sit either side of an octave break; neither key ever
        // spells the black key next to them as the other's sharp or flat.
        assert_eq!(
            Pitch::from_midi(71, &Key::C_MAJOR),
            Pitch::new(Step::B, 0, 4)
        );
        assert_eq!(
            Pitch::from_midi(72, &Key::C_MAJOR),
            Pitch::new(Step::C, 0, 5)
        );
        assert_eq!(
            Pitch::from_midi(71, &Key::Fifths(-1)),
            Pitch::new(Step::B, 0, 4)
        );
        assert_eq!(
            Pitch::from_midi(72, &Key::Fifths(-1)),
            Pitch::new(Step::C, 0, 5)
        );
    }

    #[test]
    fn a_pitch_moves_with_its_spelling() {
        let major_second_up = Transpose {
            chromatic: 2,
            diatonic: 1,
            octave_change: 0,
        };
        let key = Key::C_MAJOR;
        // The letter follows the interval, across an octave boundary too.
        assert_eq!(
            Pitch::new(Step::B, -1, 3).transposed(major_second_up, &key),
            Pitch::new(Step::C, 0, 4)
        );
        assert_eq!(
            Pitch::new(Step::B, 0, 4).transposed(major_second_up, &key),
            Pitch::new(Step::C, 1, 5)
        );
        let octave_down = Transpose {
            octave_change: -1,
            ..Transpose::default()
        };
        assert_eq!(
            Pitch::new(Step::E, 1, 4).transposed(octave_down, &key),
            Pitch::new(Step::E, 1, 3)
        );
        // A quarter-tone stays one.
        assert_eq!(
            Pitch::altered(Step::F, 1, 4).transposed(major_second_up, &key),
            Pitch::altered(Step::G, 1, 4)
        );
    }

    #[test]
    fn a_pitch_past_a_double_accidental_is_respelled() {
        let augmented_unison = Transpose {
            chromatic: 1,
            diatonic: 0,
            octave_change: 0,
        };
        let f_double_sharp = Pitch::new(Step::F, 2, 4);
        // F triple sharp has no spelling here; the key picks the black key's.
        assert_eq!(
            f_double_sharp.transposed(augmented_unison, &Key::C_MAJOR),
            Pitch::new(Step::G, 1, 4)
        );
        assert_eq!(
            f_double_sharp.transposed(augmented_unison, &Key::Fifths(-1)),
            Pitch::new(Step::A, -1, 4)
        );
        // A double accidental is still kept as it is.
        assert_eq!(
            Pitch::new(Step::E, 1, 4).transposed(augmented_unison, &Key::C_MAJOR),
            Pitch::new(Step::E, 2, 4)
        );
    }
}
