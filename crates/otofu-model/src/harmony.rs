//! Chord names as text: the spellings a quality has, reading a typed name, and
//! writing one back to be typed again.

use crate::pitch::Step;
use crate::score::{ChordKind, Degree, DegreeKind, Harmony, HarmonyNote};

/// Spellings `parse` reads beyond Finale's suffixes and the default ones, each
/// with the degrees it implies without printing them.
const TYPED: &[(&[&str], ChordKind, &[u8])] = &[
    (&["M", "maj"], ChordKind::Major, &[]),
    (&["-"], ChordKind::Minor, &[]),
    (&["aug"], ChordKind::Augmented, &[]),
    (&["o", "°"], ChordKind::Diminished, &[]),
    (&["M7", "Maj7", "△7", "△"], ChordKind::MajorSeventh, &[]),
    (&["M9"], ChordKind::MajorNinth, &[]),
    (&["o7", "°7"], ChordKind::DiminishedSeventh, &[]),
    (&["aug7"], ChordKind::AugmentedSeventh, &[]),
    (
        &["m7b5", "m7-5", "%", "%7", "ø", "ø7"],
        ChordKind::HalfDiminished,
        &[],
    ),
    (&["mM7", "mmaj7", "m(M7)"], ChordKind::MajorMinor, &[]),
    (&["6/9", "69"], ChordKind::MajorSixth, &[9]),
    (&["7sus4", "7sus"], ChordKind::SuspendedFourth, &[7]),
    (&["9sus4", "9sus"], ChordKind::SuspendedFourth, &[7, 9]),
    (
        &["13sus4", "13sus"],
        ChordKind::SuspendedFourth,
        &[7, 9, 13],
    ),
    (&["add9"], ChordKind::Major, &[9]),
    (&["add2"], ChordKind::Major, &[2]),
    (&["add11"], ChordKind::Major, &[11]),
];

/// Every kind with a default spelling of its own; `Major`'s is the empty one.
const DEFAULT_SPELLED: [ChordKind; 31] = [
    ChordKind::Major,
    ChordKind::Minor,
    ChordKind::Augmented,
    ChordKind::Diminished,
    ChordKind::Dominant,
    ChordKind::MajorSeventh,
    ChordKind::MinorSeventh,
    ChordKind::DiminishedSeventh,
    ChordKind::AugmentedSeventh,
    ChordKind::HalfDiminished,
    ChordKind::MajorMinor,
    ChordKind::MajorSixth,
    ChordKind::MinorSixth,
    ChordKind::DominantNinth,
    ChordKind::MajorNinth,
    ChordKind::MinorNinth,
    ChordKind::Dominant11th,
    ChordKind::Major11th,
    ChordKind::Minor11th,
    ChordKind::Dominant13th,
    ChordKind::Major13th,
    ChordKind::Minor13th,
    ChordKind::SuspendedSecond,
    ChordKind::SuspendedFourth,
    ChordKind::Neapolitan,
    ChordKind::Italian,
    ChordKind::French,
    ChordKind::German,
    ChordKind::Pedal,
    ChordKind::Power,
    ChordKind::Tristan,
];

impl ChordKind {
    /// The quality in letters where a source gives no text: "m7", "m7(b5)".
    pub fn default_suffix(self) -> &'static str {
        match self {
            Self::Major => "",
            Self::Minor => "m",
            Self::Augmented => "+",
            Self::Diminished => "dim",
            Self::Dominant => "7",
            Self::MajorSeventh => "maj7",
            Self::MinorSeventh => "m7",
            Self::DiminishedSeventh => "dim7",
            Self::AugmentedSeventh => "+7",
            Self::HalfDiminished => "m7(b5)",
            Self::MajorMinor => "m(maj7)",
            Self::MajorSixth => "6",
            Self::MinorSixth => "m6",
            Self::DominantNinth => "9",
            Self::MajorNinth => "maj9",
            Self::MinorNinth => "m9",
            Self::Dominant11th => "11",
            Self::Major11th => "maj11",
            Self::Minor11th => "m11",
            Self::Dominant13th => "13",
            Self::Major13th => "maj13",
            Self::Minor13th => "m13",
            Self::SuspendedSecond => "sus2",
            Self::SuspendedFourth => "sus4",
            Self::Neapolitan => "N6",
            Self::Italian => "It+6",
            Self::French => "Fr+6",
            Self::German => "Ger+6",
            Self::Pedal => "ped",
            Self::Power => "5",
            Self::Tristan => "Tristan",
            // Spelled only by `Harmony::text`, or not after a root at all.
            Self::Other | Self::None => "",
        }
    }

    /// The kind Finale's own suffixes spell. Imports depend on this table, so
    /// a spelling that only typing should read does not belong in it.
    pub fn from_suffix(suffix: &str) -> Option<ChordKind> {
        Some(match suffix {
            "7" => Self::Dominant,
            "6" => Self::MajorSixth,
            "9" => Self::DominantNinth,
            "13" => Self::Dominant13th,
            "m" | "min" | "mi" => Self::Minor,
            "min7" | "mi7" | "m7" | "-7" | "\u{2013}7" => Self::MinorSeventh,
            "maj7" | "ma7" => Self::MajorSeventh,
            "dim" => Self::Diminished,
            "dim7" => Self::DiminishedSeventh,
            "min7(b5)" | "mi7(b5)" | "m7(b5)" => Self::HalfDiminished,
            "+7" => Self::AugmentedSeventh,
            "min6" => Self::MinorSixth,
            "min9" | "m9" => Self::MinorNinth,
            "min11" => Self::Minor11th,
            "maj9" => Self::MajorNinth,
            "sus4" | "sus" => Self::SuspendedFourth,
            "5" => Self::Power,
            _ => return None,
        })
    }
}

impl Harmony {
    /// The degrees printed after the quality. A source that spells the quality
    /// itself often writes its degrees into that text as well ("add9" over an
    /// added ninth), so a degree whose number the text already shows is not
    /// printed twice.
    pub fn printed_degrees(&self) -> impl Iterator<Item = &Degree> {
        let spelled: Vec<u8> = self
            .text
            .as_deref()
            .unwrap_or_default()
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|number| number.parse().ok())
            .collect();
        self.degrees
            .iter()
            .filter(move |degree| degree.printed && !spelled.contains(&degree.value))
    }

    /// `None` where `typed` is no chord name.
    pub fn parse(typed: &str) -> Option<Harmony> {
        let typed = plain(typed);
        let typed = typed.trim();
        if ["N.C.", "NC", "N.C"]
            .iter()
            .any(|none| typed.eq_ignore_ascii_case(none))
        {
            return Some(Harmony {
                root: HarmonyNote {
                    step: Step::C,
                    alter: 0,
                },
                kind: ChordKind::None,
                text: None,
                bass: None,
                degrees: Vec::new(),
            });
        }

        let (root, rest) = note(typed)?;
        let rest = rest.strip_prefix(',').unwrap_or(rest);
        // Only a note name makes a bass of what follows a slash: "6/9" has none.
        let (suffix, bass) = rest
            .rsplit_once('/')
            .and_then(|(suffix, after)| {
                let (bass, left) = note(after)?;
                left.is_empty().then_some((suffix, Some(bass)))
            })
            .unwrap_or((rest, None));

        // The longest quality after which only alterations are left.
        let ends = suffix
            .char_indices()
            .map(|(at, _)| at)
            .chain([suffix.len()]);
        for end in ends.rev() {
            let (quality, rest) = suffix.split_at(end);
            let Some((kind, implied)) = TYPED
                .iter()
                .find(|(spellings, _, _)| spellings.contains(&quality))
                .map(|&(_, kind, implied)| (kind, implied))
                .or_else(|| {
                    ChordKind::from_suffix(quality)
                        .or_else(|| {
                            DEFAULT_SPELLED
                                .into_iter()
                                .find(|kind| kind.default_suffix() == quality)
                        })
                        .map(|kind| (kind, &[][..]))
                })
            else {
                continue;
            };
            let Some(alterations) = alterations(rest) else {
                continue;
            };
            // A minor seventh with a flat five is half-diminished however it is
            // typed. Kept apart, `typed` would write it as "m7(b5)", which is
            // read as half-diminished.
            if kind == ChordKind::MinorSeventh
                && matches!(
                    alterations[..],
                    [Degree {
                        value: 5,
                        alter: -1,
                        ..
                    }]
                )
            {
                return Some(Harmony {
                    root,
                    kind: ChordKind::HalfDiminished,
                    text: None,
                    bass,
                    degrees: Vec::new(),
                });
            }

            let text = quality.replace('o', "°").replace('%', "ø");
            // A half-diminished chord typed with a 5 is printed one way, with a
            // flat sign.
            let default = text == kind.default_suffix()
                || (kind == ChordKind::HalfDiminished && quality.contains('5'));
            let shown = alterations.len();
            let degrees = implied
                .iter()
                .map(|&value| Degree {
                    value,
                    alter: 0,
                    kind: DegreeKind::Add,
                    printed: false,
                })
                .chain(alterations)
                .collect();
            let harmony = Harmony {
                root,
                kind,
                text: (!default).then_some(text),
                bass,
                degrees,
            };
            // A typed alteration must not vanish because the quality already
            // shows its number, as in "9sus4(b9)".
            if harmony.printed_degrees().count() == shown {
                return Some(harmony);
            }
        }

        Some(Harmony {
            root,
            kind: ChordKind::Other,
            text: Some(suffix.to_owned()),
            bass,
            degrees: Vec::new(),
        })
    }

    /// What to type for this name. For a name that `parse` made, `parse` gives
    /// it back.
    pub fn typed(&self) -> String {
        if self.kind == ChordKind::None {
            return "N.C.".to_owned();
        }

        let mut suffix = self
            .text
            .clone()
            .unwrap_or_else(|| self.kind.default_suffix().to_owned());
        let degrees: Vec<String> = self
            .printed_degrees()
            .map(|degree| {
                let sign = match (degree.kind, degree.alter) {
                    (DegreeKind::Subtract, _) => "no",
                    (DegreeKind::Add, 0) => "add",
                    (_, alter) if alter < 0 => "b",
                    (_, 0) => "",
                    _ => "#",
                };
                // A double sharp or flat, which only a source can have.
                let count = match degree.kind {
                    DegreeKind::Subtract => 1,
                    _ => usize::from(degree.alter.unsigned_abs().max(1)),
                };
                format!("{}{}", sign.repeat(count), degree.value)
            })
            .collect();
        if !degrees.is_empty() {
            suffix = format!("{suffix}({})", degrees.join(","));
        }

        let mut typed = written(self.root);
        // Without the comma, a flat or sharp that opens the suffix would be
        // read as the root's.
        if plain(&suffix).starts_with(['b', '#', ',']) {
            typed.push(',');
        }
        typed.push_str(&suffix);
        if let Some(bass) = self.bass {
            typed.push('/');
            typed.push_str(&written(bass));
        }
        typed
    }
}

/// `typed` with full-width forms, which an input method gives, made ordinary,
/// and the accidental signs as the letters they are typed with.
fn plain(typed: &str) -> String {
    typed
        .chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(u32::from(c) - 0xFEE0).unwrap_or(c),
            '\u{3000}' => ' ',
            '♭' => 'b',
            '♯' => '#',
            c => c,
        })
        .collect()
}

/// The note name `typed` starts with, and what follows it.
fn note(typed: &str) -> Option<(HarmonyNote, &str)> {
    let mut chars = typed.chars();
    let step = Step::parse(chars.next()?.encode_utf8(&mut [0; 4]))?;
    let rest = chars.as_str();
    let (alter, rest) = [("bb", -2), ("b", -1), ("##", 2), ("#", 1)]
        .into_iter()
        .find_map(|(sign, alter)| Some((alter, rest.strip_prefix(sign)?)))
        .unwrap_or((0, rest));
    Some((HarmonyNote { step, alter }, rest))
}

fn written(note: HarmonyNote) -> String {
    let sign = if note.alter < 0 { "b" } else { "#" };
    format!(
        "{}{}",
        note.step.as_str(),
        sign.repeat(usize::from(note.alter.unsigned_abs()))
    )
}

/// The degrees `rest` spells, all printed, or `None` where it holds anything
/// else. Commas and one level of parentheses may stand between them.
fn alterations(mut rest: &str) -> Option<Vec<Degree>> {
    let mut degrees = Vec::new();
    let mut open = false;
    // Whether a comma or a closing parenthesis may come next.
    let mut after_item = true;
    while let Some(next) = rest.chars().next() {
        match next {
            '(' if !open => (open, after_item) = (true, false),
            ')' if open && after_item => open = false,
            ',' if after_item => after_item = false,
            _ => {
                let (sign, tail) = [
                    ("b", Some((DegreeKind::Add, -1))),
                    ("#", Some((DegreeKind::Add, 1))),
                    ("add", Some((DegreeKind::Add, 0))),
                    ("no", Some((DegreeKind::Subtract, 0))),
                    ("omit", Some((DegreeKind::Subtract, 0))),
                ]
                .into_iter()
                .find_map(|(word, sign)| Some((sign, rest.strip_prefix(word)?)))
                .unwrap_or((None, rest));
                let digits = tail
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(tail.len());
                let (number, tail) = tail.split_at(digits);
                // No chord has a degree above the thirteenth.
                let value: u8 = number.parse().ok().filter(|n| (1..=13).contains(n))?;
                let (kind, alter) = match sign {
                    // The fifth is in the chord already; other numbers add to it.
                    Some((DegreeKind::Add, alter)) if alter != 0 && value == 5 => {
                        (DegreeKind::Alter, alter)
                    }
                    Some(sign) => sign,
                    // A number alone, printed as it is.
                    None if open => (DegreeKind::Alter, 0),
                    None => return None,
                };
                degrees.push(Degree {
                    value,
                    alter,
                    kind,
                    printed: true,
                });
                (rest, after_item) = (tail, true);
                continue;
            }
        }
        rest = &rest[next.len_utf8()..];
    }
    (!open && after_item).then_some(degrees)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(typed: &str) -> Harmony {
        Harmony::parse(typed).unwrap_or_else(|| panic!("{typed:?} is a chord name"))
    }

    fn root(step: Step, alter: i8) -> HarmonyNote {
        HarmonyNote { step, alter }
    }

    fn degree(value: u8, alter: i8, kind: DegreeKind, printed: bool) -> Degree {
        Degree {
            value,
            alter,
            kind,
            printed,
        }
    }

    #[track_caller]
    fn reads_back(harmony: &Harmony) {
        let typed = harmony.typed();
        assert_eq!(
            Harmony::parse(&typed).as_ref(),
            Some(harmony),
            "from {typed:?}"
        );
    }

    #[test]
    fn harmony_every_default_suffix_is_read_back() {
        for kind in DEFAULT_SPELLED {
            let harmony = read(&format!("C{}", kind.default_suffix()));
            assert_eq!(
                (harmony.kind, &harmony.text, harmony.degrees.len()),
                (kind, &None, 0),
                "{kind:?}"
            );
            reads_back(&harmony);
        }
    }

    #[test]
    fn harmony_typed_reads_back() {
        for (spellings, kind, implied) in TYPED {
            for spelling in *spellings {
                let harmony = read(&format!("C{spelling}"));
                assert_eq!(harmony.kind, *kind, "{spelling}");
                let hidden: Vec<Degree> = implied
                    .iter()
                    .map(|&value| degree(value, 0, DegreeKind::Add, false))
                    .collect();
                assert_eq!(harmony.degrees, hidden, "{spelling}");
                let text = match *spelling {
                    "o" => Some("°"),
                    "o7" => Some("°7"),
                    "%" => Some("ø"),
                    "%7" => Some("ø7"),
                    five if five.contains("7b5") || five.contains("7-5") => None,
                    other => Some(other),
                };
                assert_eq!(harmony.text.as_deref(), text, "{spelling}");
                reads_back(&harmony);
            }
        }

        // Whatever is put together, including what is no sensible chord.
        let roots = ["C", "bb", "F#", "Bbb", "E##"];
        let qualities = TYPED
            .iter()
            .flat_map(|(spellings, _, _)| spellings.iter().copied())
            .chain(DEFAULT_SPELLED.map(ChordKind::default_suffix))
            // Those only Finale's table has.
            .chain([
                "min",
                "mi",
                "min7",
                "mi7",
                "-7",
                "\u{2013}7",
                "ma7",
                "min6",
                "min9",
                "min11",
                "sus",
            ])
            .chain(["alt", "olce", "b9x", ",x", "#x", "/E/x", "7,", "()"]);
        let alterations = [
            "",
            "b5",
            ",b5",
            "(b5)",
            ",(b5)",
            ",b9",
            "(9)",
            "(b9,13)",
            "(b9)(#11)",
            "#9",
            "(#9)",
            "add13",
            "(add9)",
            "no3",
            "omit5",
            "b5b9",
            "(maj7)",
        ];
        for quality in qualities {
            for alteration in alterations {
                for root in roots {
                    reads_back(&read(&format!("{root}{quality}{alteration}")));
                    reads_back(&read(&format!("{root},{quality}{alteration}/Bb")));
                }
            }
        }
    }

    #[test]
    fn harmony_typed_shows_what_is_printed() {
        let imported = |kind, text: Option<&str>, degrees| Harmony {
            root: root(Step::C, 0),
            kind,
            text: text.map(str::to_owned),
            bass: None,
            degrees,
        };
        let typed = [
            (imported(ChordKind::Major, Some(""), Vec::new()), "C"),
            (imported(ChordKind::Dominant, Some(""), Vec::new()), "C"),
            (imported(ChordKind::Dominant, Some("7"), Vec::new()), "C7"),
            (
                imported(
                    ChordKind::SuspendedFourth,
                    None,
                    vec![degree(7, 0, DegreeKind::Add, false)],
                ),
                "Csus4",
            ),
            (
                imported(
                    ChordKind::Major,
                    Some("add9"),
                    vec![degree(9, 0, DegreeKind::Add, true)],
                ),
                "Cadd9",
            ),
            (
                imported(
                    ChordKind::Dominant,
                    None,
                    vec![
                        degree(9, -1, DegreeKind::Alter, true),
                        degree(5, 1, DegreeKind::Add, true),
                        degree(3, 0, DegreeKind::Subtract, true),
                    ],
                ),
                "C7(b9,#5,no3)",
            ),
            (
                imported(ChordKind::Other, Some("♭9sus"), Vec::new()),
                "C,♭9sus",
            ),
        ];
        for (harmony, expected) in typed {
            assert_eq!(harmony.typed(), expected);
        }
    }

    #[test]
    fn harmony_flat_root_and_comma() {
        assert_eq!(read("Bb").root, root(Step::B, -1));
        assert_eq!(read("bb").root, root(Step::B, -1));
        assert_eq!(read("B").root, root(Step::B, 0));
        assert_eq!(read("Bbb7").root, root(Step::B, -2));
        assert_eq!(read("F##").root, root(Step::F, 2));

        let flat_ninth = read("G,b9");
        assert_eq!(flat_ninth.root, root(Step::G, 0));
        assert_eq!(
            flat_ninth.degrees,
            [degree(9, -1, DegreeKind::Add, true)],
            "the comma keeps the flat from the root"
        );
        assert_eq!(read("Gb9").root, root(Step::G, -1));
        assert_eq!(read("Gb9").kind, ChordKind::DominantNinth);
    }

    #[test]
    fn harmony_bass_is_not_six_nine() {
        assert_eq!(read("C6/9").bass, None);
        assert_eq!(read("C6/9").kind, ChordKind::MajorSixth);
        assert_eq!(read("C6/9/E").bass, Some(root(Step::E, 0)));
        assert_eq!(read("C6/9/E").text.as_deref(), Some("6/9"));
        assert_eq!(read("Am/G#").bass, Some(root(Step::G, 1)));
        assert_eq!(read("C/bb").bass, Some(root(Step::B, -1)));
    }

    #[test]
    fn harmony_alterations_become_degrees() {
        let harmony = read("F#7(b9)/A#");
        assert_eq!(
            harmony,
            Harmony {
                root: root(Step::F, 1),
                kind: ChordKind::Dominant,
                text: None,
                bass: Some(root(Step::A, 1)),
                degrees: vec![degree(9, -1, DegreeKind::Add, true)],
            }
        );
        assert_eq!(harmony.typed(), "F#7(b9)/A#");
        assert_eq!(read("F#7b9/A#"), harmony);

        assert_eq!(
            read("C7(b5,#9,13)").degrees,
            [
                degree(5, -1, DegreeKind::Alter, true),
                degree(9, 1, DegreeKind::Add, true),
                degree(13, 0, DegreeKind::Alter, true),
            ]
        );
        assert_eq!(
            read("Cadd13no3omit5").degrees,
            [
                degree(13, 0, DegreeKind::Add, true),
                degree(3, 0, DegreeKind::Subtract, true),
                degree(5, 0, DegreeKind::Subtract, true),
            ]
        );
    }

    #[test]
    fn harmony_symbols_for_diminished() {
        for (typed, kind, text) in [
            ("Co", ChordKind::Diminished, "°"),
            ("Co7", ChordKind::DiminishedSeventh, "°7"),
            ("C%", ChordKind::HalfDiminished, "ø"),
            ("Cø7", ChordKind::HalfDiminished, "ø7"),
        ] {
            let harmony = read(typed);
            assert_eq!(
                (harmony.kind, harmony.text.as_deref()),
                (kind, Some(text)),
                "{typed}"
            );
        }
        for typed in [
            "Cm7b5",
            "Cm7-5",
            "Cmin7(b5)",
            "Cm7,b5",
            "Cm7,(b5)",
            "Cmin7b5",
            "Cmi7b5",
            "C-7b5",
        ] {
            let harmony = read(typed);
            assert_eq!(
                (harmony.kind, harmony.text),
                (ChordKind::HalfDiminished, None),
                "{typed}"
            );
        }
    }

    #[test]
    fn harmony_unknown_suffix_is_kept() {
        for (typed, suffix) in [
            ("Calt", "alt"),
            ("C7alt", "7alt"),
            ("C7(b9", "7(b9"),
            ("C7b9)", "7b9)"),
            ("C7()", "7()"),
            ("C7(b9,)", "7(b9,)"),
            ("C7b0", "7b0"),
            ("C7b999", "7b999"),
            ("Cé", "é"),
            // The quality would hide the ninth typed after it.
            ("C9sus4(b9)", "9sus4(b9)"),
        ] {
            let harmony = read(typed);
            assert_eq!(
                (harmony.kind, harmony.text.as_deref(), harmony.degrees.len()),
                (ChordKind::Other, Some(suffix), 0),
                "{typed}"
            );
            reads_back(&harmony);
        }
    }

    #[test]
    fn harmony_full_width_is_read() {
        assert_eq!(read("　Ｆ＃ｍ７／Ｂｂ　"), read("F#m7/Bb"));
        assert_eq!(read("B♭7（♯11）"), read("Bb7(#11)"));
    }

    #[test]
    fn harmony_no_chord() {
        for typed in ["N.C.", "NC", "n.c", "Ｎ．Ｃ．"] {
            let harmony = read(typed);
            assert_eq!(harmony.kind, ChordKind::None, "{typed}");
            assert_eq!(harmony.typed(), "N.C.");
            reads_back(&harmony);
        }
    }

    #[test]
    fn harmony_other_words_are_refused() {
        for typed in ["", "  ", "H7", "/E", "tacet", "さくら", "(C)", "N.C.7"] {
            assert_eq!(Harmony::parse(typed), None, "{typed:?}");
        }
    }
}
