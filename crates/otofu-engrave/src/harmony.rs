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

/// Moves whatever text has accumulated in `buf` into `runs` as one run, so
/// that a following glyph does not get merged into it.
fn flush_text(runs: &mut Vec<SymbolRun>, buf: &mut String) {
    if !buf.is_empty() {
        runs.push(SymbolRun::Text(std::mem::take(buf)));
    }
}

/// Appends the accidental glyph for `alter`, if any, breaking the current
/// text run so the glyph stands on its own.
fn push_accidental(runs: &mut Vec<SymbolRun>, buf: &mut String, alter: i8) {
    if let Some(name) = accidental_glyph(alter) {
        flush_text(runs, buf);
        runs.push(SymbolRun::Glyph(name));
    }
}

/// The default (letters-only) spelling of a quality that has no source
/// `text`, per the table Otofu follows in place of Finale's `use-symbols`
/// glyphs.
fn push_default_quality(runs: &mut Vec<SymbolRun>, buf: &mut String, kind: ChordKind) {
    match kind {
        ChordKind::Major => {}
        ChordKind::Minor => buf.push('m'),
        ChordKind::Augmented => buf.push('+'),
        ChordKind::Diminished => buf.push_str("dim"),
        ChordKind::Dominant => buf.push('7'),
        ChordKind::MajorSeventh => buf.push_str("maj7"),
        ChordKind::MinorSeventh => buf.push_str("m7"),
        ChordKind::DiminishedSeventh => buf.push_str("dim7"),
        ChordKind::AugmentedSeventh => buf.push_str("+7"),
        ChordKind::HalfDiminished => {
            buf.push_str("m7(");
            push_accidental(runs, buf, -1);
            buf.push_str("5)");
        }
        ChordKind::MajorMinor => buf.push_str("m(maj7)"),
        ChordKind::MajorSixth => buf.push('6'),
        ChordKind::MinorSixth => buf.push_str("m6"),
        ChordKind::DominantNinth => buf.push('9'),
        ChordKind::MajorNinth => buf.push_str("maj9"),
        ChordKind::MinorNinth => buf.push_str("m9"),
        ChordKind::Dominant11th => buf.push_str("11"),
        ChordKind::Major11th => buf.push_str("maj11"),
        ChordKind::Minor11th => buf.push_str("m11"),
        ChordKind::Dominant13th => buf.push_str("13"),
        ChordKind::Major13th => buf.push_str("maj13"),
        ChordKind::Minor13th => buf.push_str("m13"),
        ChordKind::SuspendedSecond => buf.push_str("sus2"),
        ChordKind::SuspendedFourth => buf.push_str("sus4"),
        ChordKind::Neapolitan => buf.push_str("N6"),
        ChordKind::Italian => buf.push_str("It+6"),
        ChordKind::French => buf.push_str("Fr+6"),
        ChordKind::German => buf.push_str("Ger+6"),
        ChordKind::Pedal => buf.push_str("ped"),
        ChordKind::Power => buf.push('5'),
        ChordKind::Tristan => buf.push_str("Tristan"),
        // `Other`'s spelling lives only in `text`; with no `text` there is
        // nothing to add. `None` is handled before this is reached.
        ChordKind::Other | ChordKind::None => {}
    }
}

/// One printed degree, e.g. `♭9`, `add9` or `no3`.
fn push_degree(runs: &mut Vec<SymbolRun>, buf: &mut String, degree: &Degree) {
    match degree.kind {
        DegreeKind::Add if degree.alter == 0 => {
            buf.push_str("add");
            buf.push_str(&degree.value.to_string());
        }
        DegreeKind::Add | DegreeKind::Alter => {
            push_accidental(runs, buf, degree.alter);
            buf.push_str(&degree.value.to_string());
        }
        DegreeKind::Subtract => {
            buf.push_str("no");
            buf.push_str(&degree.value.to_string());
        }
    }
}

/// How `harmony` is printed, left to right: root letter, root accidental,
/// quality, printed degrees, `/`, bass letter, bass accidental.
pub(crate) fn spell(harmony: &Harmony) -> Vec<SymbolRun> {
    if harmony.kind == ChordKind::None {
        // "No chord" ignores the root, text, bass and degrees entirely.
        return vec![SymbolRun::Text("N.C.".to_string())];
    }

    let mut runs = Vec::new();
    let mut buf = String::new();

    buf.push_str(harmony.root.step.as_str());
    push_accidental(&mut runs, &mut buf, harmony.root.alter);

    match &harmony.text {
        Some(text) => buf.push_str(text),
        None => push_default_quality(&mut runs, &mut buf, harmony.kind),
    }

    // A source that spells the quality itself often writes its degrees into
    // that text as well ("add9" over an added ninth), so a degree whose number
    // the text already shows is not printed twice.
    let spelled: Vec<u8> = harmony
        .text
        .as_deref()
        .unwrap_or_default()
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|number| number.parse().ok())
        .collect();
    let printed: Vec<&Degree> = harmony
        .degrees
        .iter()
        .filter(|d| d.printed && !spelled.contains(&d.value))
        .collect();
    if !printed.is_empty() {
        buf.push('(');
        for (i, degree) in printed.into_iter().enumerate() {
            if i > 0 {
                buf.push(',');
            }
            push_degree(&mut runs, &mut buf, degree);
        }
        buf.push(')');
    }

    if let Some(bass) = &harmony.bass {
        buf.push('/');
        buf.push_str(bass.step.as_str());
        push_accidental(&mut runs, &mut buf, bass.alter);
    }

    flush_text(&mut runs, &mut buf);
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
}
