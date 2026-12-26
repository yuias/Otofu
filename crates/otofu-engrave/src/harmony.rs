//! Spelling a chord name into printable pieces.
//!
//! A chord symbol mixes plain text (letters, digits, parentheses) with music
//! font glyphs (the accidentals before a root, a bass note or a degree), so
//! the two kinds of content are kept apart here and left to the caller to
//! draw, each in its own font and size.

use otofu_model::{ChordKind, Degree, DegreeKind, Harmony};

/// One piece of a printed chord name.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SymbolRun {
    Text(String),
    /// A SMuFL glyph name, e.g. "csymAccidentalFlat".
    Glyph(&'static str),
}

/// The SMuFL name for an accidental of `alter` semitones, or `None` when
/// `alter` is not a plain single or double accidental.
fn accidental_glyph(alter: i8) -> Option<&'static str> {
    match alter {
        -2 => Some("csymAccidentalDoubleFlat"),
        -1 => Some("csymAccidentalFlat"),
        1 => Some("csymAccidentalSharp"),
        2 => Some("csymAccidentalDoubleSharp"),
        _ => None,
    }
}

/// The part of a chord name a run belongs to; each part is set at its own
/// size and height (see `plan.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tier {
    /// The root letter and its accidental, or the whole of "N.C.".
    Root,
    /// The quality's leading letters: "m", "maj", "sus", "dim".
    Quality,
    /// Everything else of the suffix: figures, signs, accidentals,
    /// parentheses, commas and degree words ("7", "+", "(♭9)", "add9").
    Extension,
    /// The slash and the bass letter with its accidental.
    Bass,
}

/// One run of a chord name with the tier it is set in.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Piece {
    pub(crate) tier: Tier,
    pub(crate) run: SymbolRun,
}

/// Collects pieces so that adjacent text of one tier is one run, while a glyph
/// or a change of tier starts a new run.
struct Spelling {
    pieces: Vec<Piece>,
    buf: String,
    tier: Tier,
}

impl Spelling {
    fn new() -> Self {
        Self {
            pieces: Vec::new(),
            buf: String::new(),
            tier: Tier::Root,
        }
    }

    /// Moves the accumulated text into `pieces` as one run.
    fn flush(&mut self) {
        if !self.buf.is_empty() {
            self.pieces.push(Piece {
                tier: self.tier,
                run: SymbolRun::Text(std::mem::take(&mut self.buf)),
            });
        }
    }

    fn text(&mut self, tier: Tier, text: &str) {
        if tier != self.tier {
            self.flush();
            self.tier = tier;
        }
        self.buf.push_str(text);
    }

    fn glyph(&mut self, tier: Tier, name: &'static str) {
        self.flush();
        self.pieces.push(Piece {
            tier,
            run: SymbolRun::Glyph(name),
        });
    }

    /// The accidental glyph for `alter`, if any.
    fn accidental(&mut self, tier: Tier, alter: i8) {
        if let Some(name) = accidental_glyph(alter) {
            self.glyph(tier, name);
        }
    }

    fn finish(mut self) -> Vec<Piece> {
        self.flush();
        self.pieces
    }
}

/// The default (letters-only) spelling of a quality that has no source
/// `text`, per the table Otofu follows in place of Finale's `use-symbols`
/// glyphs.
fn default_quality(kind: ChordKind) -> Vec<SymbolRun> {
    // The one default spelling with a flat, which is printed as a sign.
    if kind == ChordKind::HalfDiminished {
        return vec![
            SymbolRun::Text("m7(".to_string()),
            SymbolRun::Glyph("csymAccidentalFlat"),
            SymbolRun::Text("5)".to_string()),
        ];
    }
    let text = kind.default_suffix();
    if text.is_empty() {
        Vec::new()
    } else {
        vec![SymbolRun::Text(text.to_string())]
    }
}

/// Adds a quality: its leading ASCII letters are `Quality` and the rest
/// `Extension`, unless it opens with a degree word, which is all `Extension`.
fn push_quality(spelling: &mut Spelling, quality: &[SymbolRun]) {
    let mut tier = match quality.first() {
        Some(SymbolRun::Text(text))
            if ["add", "no", "omit"]
                .iter()
                .any(|word| text.starts_with(word)) =>
        {
            Tier::Extension
        }
        _ => Tier::Quality,
    };
    for run in quality {
        match run {
            SymbolRun::Text(text) => {
                let letters = if tier == Tier::Quality {
                    text.find(|c: char| !c.is_ascii_alphabetic())
                        .unwrap_or(text.len())
                } else {
                    0
                };
                if letters > 0 {
                    spelling.text(Tier::Quality, &text[..letters]);
                }
                if letters < text.len() {
                    tier = Tier::Extension;
                    spelling.text(Tier::Extension, &text[letters..]);
                }
            }
            SymbolRun::Glyph(name) => {
                tier = Tier::Extension;
                spelling.glyph(Tier::Extension, name);
            }
        }
    }
}

/// One printed degree, e.g. `♭9`, `add9` or `no3`.
fn push_degree(spelling: &mut Spelling, degree: &Degree) {
    match degree.kind {
        DegreeKind::Add if degree.alter == 0 => {
            spelling.text(Tier::Extension, "add");
            spelling.text(Tier::Extension, &degree.value.to_string());
        }
        DegreeKind::Add | DegreeKind::Alter => {
            spelling.accidental(Tier::Extension, degree.alter);
            spelling.text(Tier::Extension, &degree.value.to_string());
        }
        DegreeKind::Subtract => {
            spelling.text(Tier::Extension, "no");
            spelling.text(Tier::Extension, &degree.value.to_string());
        }
    }
}

/// How `harmony` is printed, left to right: root letter, root accidental,
/// quality, printed degrees, `/`, bass letter, bass accidental. Adjacent text
/// of one tier is one run; a glyph or a change of tier starts a new run.
pub(crate) fn spell_tiers(harmony: &Harmony) -> Vec<Piece> {
    let mut spelling = Spelling::new();

    if harmony.kind == ChordKind::None {
        // "No chord" ignores the root, text, bass and degrees entirely.
        spelling.text(Tier::Root, "N.C.");
        return spelling.finish();
    }

    spelling.text(Tier::Root, harmony.root.step.as_str());
    spelling.accidental(Tier::Root, harmony.root.alter);

    match &harmony.text {
        Some(text) => push_quality(&mut spelling, &[SymbolRun::Text(text.clone())]),
        None => push_quality(&mut spelling, &default_quality(harmony.kind)),
    }

    let printed: Vec<&Degree> = harmony.printed_degrees().collect();
    if !printed.is_empty() {
        spelling.text(Tier::Extension, "(");
        for (i, degree) in printed.into_iter().enumerate() {
            if i > 0 {
                spelling.text(Tier::Extension, ",");
            }
            push_degree(&mut spelling, degree);
        }
        spelling.text(Tier::Extension, ")");
    }

    if let Some(bass) = &harmony.bass {
        spelling.text(Tier::Bass, "/");
        spelling.text(Tier::Bass, bass.step.as_str());
        spelling.accidental(Tier::Bass, bass.alter);
    }

    spelling.finish()
}

/// `spell_tiers` without the tiers, adjacent text merged: the characters of a
/// name, which the tests check regardless of how it is styled.
#[cfg(test)]
pub(crate) fn spell(harmony: &Harmony) -> Vec<SymbolRun> {
    let mut runs: Vec<SymbolRun> = Vec::new();
    for Piece { run, .. } in spell_tiers(harmony) {
        match (runs.last_mut(), run) {
            (Some(SymbolRun::Text(last)), SymbolRun::Text(text)) => last.push_str(&text),
            (_, run) => runs.push(run),
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;
    use otofu_model::{HarmonyNote, Step};

    fn note(step: Step, alter: i8) -> HarmonyNote {
        HarmonyNote { step, alter }
    }

    fn harmony(root: HarmonyNote, kind: ChordKind) -> Harmony {
        Harmony {
            root,
            kind,
            text: None,
            bass: None,
            degrees: Vec::new(),
        }
    }

    #[test]
    fn a_degree_the_source_text_already_shows_is_not_repeated() {
        let mut h = harmony(note(Step::B, 0), ChordKind::SuspendedFourth);
        h.text = Some("7sus4".to_string());
        for (value, alter) in [(7, -1), (13, 0)] {
            h.degrees.push(Degree {
                value,
                alter,
                kind: DegreeKind::Add,
                printed: true,
            });
        }
        assert_eq!(
            spell(&h),
            vec![SymbolRun::Text("B7sus4(add13)".to_string())]
        );
    }

    #[test]
    fn plain_major_prints_the_root_alone() {
        let h = harmony(note(Step::C, 0), ChordKind::Major);
        assert_eq!(spell(&h), vec![SymbolRun::Text("C".to_string())]);
    }

    #[test]
    fn minor_seventh_prints_in_letters() {
        let h = harmony(note(Step::C, 0), ChordKind::MinorSeventh);
        assert_eq!(spell(&h), vec![SymbolRun::Text("Cm7".to_string())]);
    }

    #[test]
    fn dominant_with_a_flat_ninth_splits_around_the_glyph() {
        let mut h = harmony(note(Step::C, 0), ChordKind::Dominant);
        h.degrees.push(Degree {
            value: 9,
            alter: -1,
            kind: DegreeKind::Add,
            printed: true,
        });
        assert_eq!(
            spell(&h),
            vec![
                SymbolRun::Text("C7(".to_string()),
                SymbolRun::Glyph("csymAccidentalFlat"),
                SymbolRun::Text("9)".to_string()),
            ]
        );
    }

    #[test]
    fn a_bass_note_is_a_slash_and_a_letter() {
        let mut h = harmony(note(Step::C, 0), ChordKind::Major);
        h.bass = Some(note(Step::E, 0));
        assert_eq!(spell(&h), vec![SymbolRun::Text("C/E".to_string())]);
    }

    #[test]
    fn major_seventh_defaults_to_letters() {
        let h = harmony(note(Step::C, 0), ChordKind::MajorSeventh);
        assert_eq!(spell(&h), vec![SymbolRun::Text("Cmaj7".to_string())]);
    }

    #[test]
    fn a_flat_root_and_a_bass_letter_each_get_their_own_run() {
        let mut h = harmony(note(Step::B, -1), ChordKind::MajorSeventh);
        h.bass = Some(note(Step::D, 0));
        assert_eq!(
            spell(&h),
            vec![
                SymbolRun::Text("B".to_string()),
                SymbolRun::Glyph("csymAccidentalFlat"),
                SymbolRun::Text("maj7/D".to_string()),
            ]
        );
    }

    #[test]
    fn an_empty_source_text_prints_nothing_after_the_root() {
        let mut h = harmony(note(Step::F, 1), ChordKind::Major);
        h.text = Some(String::new());
        assert_eq!(
            spell(&h),
            vec![
                SymbolRun::Text("F".to_string()),
                SymbolRun::Glyph("csymAccidentalSharp"),
            ]
        );
    }

    #[test]
    fn source_text_replaces_only_the_quality_not_the_degrees() {
        let mut h = harmony(note(Step::C, 1), ChordKind::SuspendedFourth);
        h.text = Some("7sus4".to_string());
        // A degree present but not printed (the source text already spells
        // it) must not appear in the output.
        h.degrees.push(Degree {
            value: 7,
            alter: 0,
            kind: DegreeKind::Add,
            printed: false,
        });
        assert_eq!(
            spell(&h),
            vec![
                SymbolRun::Text("C".to_string()),
                SymbolRun::Glyph("csymAccidentalSharp"),
                SymbolRun::Text("7sus4".to_string()),
            ]
        );
    }

    #[test]
    fn source_text_and_a_sharp_bass_each_keep_their_own_run() {
        let mut h = harmony(note(Step::B, 0), ChordKind::MajorSeventh);
        h.text = Some("Maj7".to_string());
        h.bass = Some(note(Step::D, 1));
        assert_eq!(
            spell(&h),
            vec![
                SymbolRun::Text("BMaj7/D".to_string()),
                SymbolRun::Glyph("csymAccidentalSharp"),
            ]
        );
    }

    #[test]
    fn no_chord_ignores_the_bass_and_the_degrees() {
        let mut h = harmony(note(Step::C, 0), ChordKind::None);
        h.bass = Some(note(Step::E, 0));
        h.degrees.push(Degree {
            value: 9,
            alter: -1,
            kind: DegreeKind::Add,
            printed: true,
        });
        assert_eq!(spell(&h), vec![SymbolRun::Text("N.C.".to_string())]);
    }

    #[test]
    fn half_diminished_carries_a_flat_inside_its_own_letters() {
        let h = harmony(note(Step::C, 0), ChordKind::HalfDiminished);
        assert_eq!(
            spell(&h),
            vec![
                SymbolRun::Text("Cm7(".to_string()),
                SymbolRun::Glyph("csymAccidentalFlat"),
                SymbolRun::Text("5)".to_string()),
            ]
        );
    }

    #[test]
    fn an_added_ninth_with_no_alteration_is_spelled_add() {
        let mut h = harmony(note(Step::C, 0), ChordKind::Major);
        h.degrees.push(Degree {
            value: 9,
            alter: 0,
            kind: DegreeKind::Add,
            printed: true,
        });
        assert_eq!(spell(&h), vec![SymbolRun::Text("C(add9)".to_string())]);
    }

    #[test]
    fn two_altered_degrees_are_joined_by_a_comma() {
        let mut h = harmony(note(Step::C, 0), ChordKind::Dominant);
        h.degrees.push(Degree {
            value: 5,
            alter: -1,
            kind: DegreeKind::Alter,
            printed: true,
        });
        h.degrees.push(Degree {
            value: 9,
            alter: 1,
            kind: DegreeKind::Add,
            printed: true,
        });
        assert_eq!(
            spell(&h),
            vec![
                SymbolRun::Text("C7(".to_string()),
                SymbolRun::Glyph("csymAccidentalFlat"),
                SymbolRun::Text("5,".to_string()),
                SymbolRun::Glyph("csymAccidentalSharp"),
                SymbolRun::Text("9)".to_string()),
            ]
        );
    }

    #[test]
    fn a_subtracted_degree_is_spelled_no() {
        let mut h = harmony(note(Step::C, 0), ChordKind::Major);
        h.degrees.push(Degree {
            value: 3,
            alter: 0,
            kind: DegreeKind::Subtract,
            printed: true,
        });
        assert_eq!(spell(&h), vec![SymbolRun::Text("C(no3)".to_string())]);
    }

    #[test]
    fn an_unaltered_alter_degree_prints_only_the_number() {
        let mut h = harmony(note(Step::C, 0), ChordKind::Major);
        h.degrees.push(Degree {
            value: 5,
            alter: 0,
            kind: DegreeKind::Alter,
            printed: true,
        });
        assert_eq!(spell(&h), vec![SymbolRun::Text("C(5)".to_string())]);
    }

    #[test]
    fn every_kind_without_a_glyph_has_its_default_spelling() {
        // HalfDiminished (a glyph mid-quality) and None (its own N.C. short
        // circuit) are covered by their own tests above.
        let table: &[(ChordKind, &str)] = &[
            (ChordKind::Major, ""),
            (ChordKind::Minor, "m"),
            (ChordKind::Augmented, "+"),
            (ChordKind::Diminished, "dim"),
            (ChordKind::Dominant, "7"),
            (ChordKind::MajorSeventh, "maj7"),
            (ChordKind::MinorSeventh, "m7"),
            (ChordKind::DiminishedSeventh, "dim7"),
            (ChordKind::AugmentedSeventh, "+7"),
            (ChordKind::MajorMinor, "m(maj7)"),
            (ChordKind::MajorSixth, "6"),
            (ChordKind::MinorSixth, "m6"),
            (ChordKind::DominantNinth, "9"),
            (ChordKind::MajorNinth, "maj9"),
            (ChordKind::MinorNinth, "m9"),
            (ChordKind::Dominant11th, "11"),
            (ChordKind::Major11th, "maj11"),
            (ChordKind::Minor11th, "m11"),
            (ChordKind::Dominant13th, "13"),
            (ChordKind::Major13th, "maj13"),
            (ChordKind::Minor13th, "m13"),
            (ChordKind::SuspendedSecond, "sus2"),
            (ChordKind::SuspendedFourth, "sus4"),
            (ChordKind::Neapolitan, "N6"),
            (ChordKind::Italian, "It+6"),
            (ChordKind::French, "Fr+6"),
            (ChordKind::German, "Ger+6"),
            (ChordKind::Pedal, "ped"),
            (ChordKind::Power, "5"),
            (ChordKind::Tristan, "Tristan"),
            (ChordKind::Other, ""),
        ];
        for (kind, suffix) in table {
            let h = harmony(note(Step::C, 0), *kind);
            assert_eq!(
                spell(&h),
                vec![SymbolRun::Text(format!("C{suffix}"))],
                "unexpected spelling for {kind:?}"
            );
        }
    }

    #[test]
    fn typed_names_are_printed_as_read() {
        let printed = |typed: &str| -> String {
            spell(&Harmony::parse(typed).expect("a chord name"))
                .into_iter()
                .map(|run| match run {
                    SymbolRun::Text(text) => text,
                    SymbolRun::Glyph("csymAccidentalFlat") => "♭".to_string(),
                    SymbolRun::Glyph("csymAccidentalSharp") => "♯".to_string(),
                    SymbolRun::Glyph("csymAccidentalDoubleFlat") => "𝄫".to_string(),
                    SymbolRun::Glyph("csymAccidentalDoubleSharp") => "𝄪".to_string(),
                    SymbolRun::Glyph(name) => panic!("unexpected glyph {name}"),
                })
                .collect()
        };
        let table = [
            // Qualities only typing reads.
            ("CM", "CM"),
            ("Cmaj", "Cmaj"),
            ("C-", "C-"),
            ("Caug", "Caug"),
            ("Co", "C°"),
            ("C°", "C°"),
            ("CM7", "CM7"),
            ("CMaj7", "CMaj7"),
            ("C△7", "C△7"),
            ("C△", "C△"),
            ("CM9", "CM9"),
            ("Co7", "C°7"),
            ("C°7", "C°7"),
            ("Caug7", "Caug7"),
            ("Cm7b5", "Cm7(♭5)"),
            ("Cm7-5", "Cm7(♭5)"),
            ("Cmin7b5", "Cm7(♭5)"),
            ("C-7b5", "Cm7(♭5)"),
            ("C%", "Cø"),
            ("C%7", "Cø7"),
            ("Cø", "Cø"),
            ("Cø7", "Cø7"),
            ("CmM7", "CmM7"),
            ("Cmmaj7", "Cmmaj7"),
            ("Cm(M7)", "Cm(M7)"),
            ("C6/9", "C6/9"),
            ("C69", "C69"),
            ("C7sus4", "C7sus4"),
            ("C7sus", "C7sus"),
            ("C9sus4", "C9sus4"),
            ("C9sus", "C9sus"),
            ("C13sus4", "C13sus4"),
            ("C13sus", "C13sus"),
            ("Cadd9", "Cadd9"),
            ("Cadd2", "Cadd2"),
            ("Cadd11", "Cadd11"),
            // Roots, basses and alterations.
            ("C7b9", "C7(♭9)"),
            ("C7(b9,13)", "C7(♭9,13)"),
            ("C7(9)", "C7(9)"),
            ("C7#11", "C7(♯11)"),
            ("Csus2", "Csus2"),
            ("C6/9/E", "C6/9/E"),
            ("Bb", "B♭"),
            ("bb", "B♭"),
            ("B", "B"),
            ("Bbb7", "B𝄫7"),
            ("F#m7", "F♯m7"),
            ("Am/G#", "Am/G♯"),
            ("F#7(b9)/A#", "F♯7(♭9)/A♯"),
            ("G,b9", "G(♭9)"),
            ("C+", "C+"),
            ("C-7", "C-7"),
            ("Cdim7", "Cdim7"),
            ("CM7#5", "CM7(♯5)"),
            ("Cm7b5b9", "Cm7(♭5)(♭9)"),
            ("Cmadd9", "Cm(add9)"),
            ("Cadd13", "C(add13)"),
            ("Cno3", "C(no3)"),
            ("C7omit3", "C7(no3)"),
            ("Calt", "Calt"),
            ("N.C.", "N.C."),
            // What is not understood keeps its letters.
            ("C7alt", "C7alt"),
            ("C9sus4(b9)", "C9sus4(b9)"),
            ("C7(add#11)", "C7(add#11)"),
        ];
        for (typed, expected) in table {
            assert_eq!(printed(typed), expected, "from {typed:?}");
        }
    }

    fn piece(tier: Tier, run: SymbolRun) -> Piece {
        Piece { tier, run }
    }

    fn text(tier: Tier, text: &str) -> Piece {
        piece(tier, SymbolRun::Text(text.to_string()))
    }

    fn glyph(tier: Tier, name: &'static str) -> Piece {
        piece(tier, SymbolRun::Glyph(name))
    }

    #[test]
    fn a_quality_splits_into_letters_and_extension() {
        let h = harmony(note(Step::C, 0), ChordKind::MinorSeventh);
        assert_eq!(
            spell_tiers(&h),
            vec![
                text(Tier::Root, "C"),
                text(Tier::Quality, "m"),
                text(Tier::Extension, "7"),
            ]
        );
    }

    #[test]
    fn a_suffix_with_no_leading_letters_is_all_extension() {
        let mut h = harmony(note(Step::C, 0), ChordKind::Dominant);
        h.degrees.push(Degree {
            value: 9,
            alter: -1,
            kind: DegreeKind::Add,
            printed: true,
        });
        assert_eq!(
            spell_tiers(&h),
            vec![
                text(Tier::Root, "C"),
                text(Tier::Extension, "7("),
                glyph(Tier::Extension, "csymAccidentalFlat"),
                text(Tier::Extension, "9)"),
            ]
        );
    }

    #[test]
    fn source_text_is_split_like_the_default() {
        let mut h = harmony(note(Step::B, 0), ChordKind::MajorSeventh);
        h.text = Some("Maj7".to_string());
        h.bass = Some(note(Step::D, 1));
        assert_eq!(
            spell_tiers(&h),
            vec![
                text(Tier::Root, "B"),
                text(Tier::Quality, "Maj"),
                text(Tier::Extension, "7"),
                text(Tier::Bass, "/D"),
                glyph(Tier::Bass, "csymAccidentalSharp"),
            ]
        );
    }

    #[test]
    fn a_quality_starting_with_a_degree_word_is_all_extension() {
        let mut h = harmony(note(Step::C, 0), ChordKind::Other);
        h.text = Some("add9".to_string());
        assert_eq!(
            spell_tiers(&h),
            vec![text(Tier::Root, "C"), text(Tier::Extension, "add9")]
        );
    }

    #[test]
    fn half_diminished_keeps_its_m_as_quality() {
        let h = harmony(note(Step::C, 0), ChordKind::HalfDiminished);
        assert_eq!(
            spell_tiers(&h),
            vec![
                text(Tier::Root, "C"),
                text(Tier::Quality, "m"),
                text(Tier::Extension, "7("),
                glyph(Tier::Extension, "csymAccidentalFlat"),
                text(Tier::Extension, "5)"),
            ]
        );
    }

    #[test]
    fn a_root_accidental_is_part_of_the_root() {
        let h = harmony(note(Step::B, -1), ChordKind::MajorSeventh);
        assert_eq!(
            spell_tiers(&h),
            vec![
                text(Tier::Root, "B"),
                glyph(Tier::Root, "csymAccidentalFlat"),
                text(Tier::Quality, "maj"),
                text(Tier::Extension, "7"),
            ]
        );
    }

    #[test]
    fn no_chord_is_set_as_a_root() {
        let h = harmony(note(Step::C, 0), ChordKind::None);
        assert_eq!(spell_tiers(&h), vec![text(Tier::Root, "N.C.")]);
    }
}
