//! Enigma text: plain characters with `^command(args)` tags in between that
//! switch the font and style or insert a value. Where a character comes from a
//! music font, its code point stands for a glyph rather than a letter, so the
//! text is read as runs that each keep their font.

use std::collections::{HashMap, HashSet};

use otofu_model::{DirectionKind, Event, Lyric, LyricAlign, Score, Syllabic};

use crate::enigma::Enigma;
use crate::entries::EntryMap;
use crate::layout::{NFX_FIXED_SIZE, printed_points};
use crate::marks::SMUFL_FONTS;
use crate::shapes::end_entry;

/// Fonts whose characters are music symbols. This is its own list: a font can
/// hold glyphs Otofu knows (Arial's digits are fingerings) and still be a text
/// font.
const MUSIC_FONTS: &[&str] = &[
    "Maestro",
    "EngraverFontSet",
    "BroadwayCopyist",
    "Jazz",
    "MaestroTimes",
    "EngraverTextT",
    "FinalePercussion",
];

/// A run of text in one font and style.
#[derive(Debug, PartialEq)]
pub(crate) struct Chunk {
    /// The font's name with spaces removed; empty for a font the file does not
    /// name, and for text that Finale inserts.
    pub(crate) font: String,
    /// The `^nfx` bit mask in force: 0x01 bold, 0x02 italic.
    pub(crate) nfx: u32,
    /// The `^size` in force, in points as the text states it, before the
    /// staff's scale applies.
    pub(crate) size: Option<f64>,
    pub(crate) text: String,
}

impl Chunk {
    pub(crate) fn is_music(&self) -> bool {
        is_music_font(&self.font)
    }
}

/// Whether a font, named with its spaces removed, holds music symbols.
pub(crate) fn is_music_font(font: &str) -> bool {
    MUSIC_FONTS.contains(&font) || SMUFL_FONTS.contains(&font)
}

/// Splits Enigma text into runs. Style commands only move the run boundary;
/// accidental and copyright inserts become runs of their own in no font, since
/// they are characters of text even inside a music-font passage; every other
/// insert is left out, as there is no value for it to show.
pub(crate) fn chunks(raw: &str, enigma: &Enigma) -> Vec<Chunk> {
    fn flush(chunks: &mut Vec<Chunk>, text: &mut String, font: &str, nfx: u32, size: Option<f64>) {
        if !text.is_empty() {
            chunks.push(Chunk {
                font: font.to_owned(),
                nfx,
                size,
                text: std::mem::take(text),
            });
        }
    }

    let mut chunks = Vec::new();
    let mut font = String::new();
    let mut nfx = 0;
    let mut size = None;
    let mut text = String::new();
    let mut rest = raw;
    while let Some(caret) = rest.find('^') {
        text.push_str(&rest[..caret]);
        rest = &rest[caret + 1..];
        if let Some(after) = rest.strip_prefix('^') {
            text.push('^');
            rest = after;
            continue;
        }
        let name_end = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        let (name, after_name) = rest.split_at(name_end);
        // A caret that opens no command is a caret.
        let Some((args, after_args)) = after_name
            .strip_prefix('(')
            .and_then(|args| args.split_once(')'))
        else {
            text.push('^');
            continue;
        };
        rest = after_args;
        match name {
            "font" | "Font" | "fontid" | "fontMus" | "fontTxt" | "fontNum" => {
                flush(&mut chunks, &mut text, &font, nfx, size);
                // The second argument is a character-set code.
                let first = args
                    .rsplit_once(',')
                    .filter(|(_, code)| code.trim().bytes().all(|b| b.is_ascii_digit()))
                    .map_or(args, |(first, _)| first)
                    .trim();
                let id = if name == "fontid" {
                    first.parse::<i32>().ok()
                } else {
                    first.strip_prefix("Font").and_then(|id| id.parse().ok())
                };
                font = match id {
                    // The document's default music font is Maestro in every
                    // file seen.
                    Some(0) => "Maestro".to_owned(),
                    Some(id) => enigma
                        .other("fontName", id, 0)
                        .and_then(|record| record.text_of("name"))
                        .map(|name| name.split_whitespace().collect::<String>())
                        .unwrap_or_default(),
                    None if name == "fontid" => String::new(),
                    None => first.split_whitespace().collect(),
                };
            }
            "nfx" => {
                flush(&mut chunks, &mut text, &font, nfx, size);
                nfx = args.trim().parse().unwrap_or(0);
            }
            "size" => {
                flush(&mut chunks, &mut text, &font, nfx, size);
                size = args.trim().parse().ok().filter(|size: &f64| *size > 0.0);
            }
            "flat" | "natural" | "sharp" | "dbflat" | "dbsharp" | "cprsym" => {
                flush(&mut chunks, &mut text, &font, nfx, size);
                let symbol = match name {
                    "flat" => "\u{266D}",
                    "natural" => "\u{266E}",
                    "sharp" => "\u{266F}",
                    "dbflat" => "\u{1D12B}",
                    "dbsharp" => "\u{1D12A}",
                    _ => "\u{A9}",
                };
                chunks.push(Chunk {
                    font: String::new(),
                    nfx,
                    size,
                    text: symbol.to_owned(),
                });
            }
            _ => {}
        }
    }
    text.push_str(rest);
    flush(&mut chunks, &mut text, &font, nfx, size);
    chunks
}

/// The text-font part of the runs as `Words`, in the style and size of its
/// first visible character, or `None` when no visible text is left. In a tempo
/// mark, the note glyphs of a metronome go with the `= 96` that follows them,
/// and so does the pair of parentheses left empty. `scale` is the one that
/// sets the staff space, for [`printed_points`].
pub(crate) fn words(chunks: &[Chunk], tempo: bool, scale: Option<f64>) -> Option<DirectionKind> {
    let mut text = String::new();
    let mut style = None;
    let mut after_music = false;
    // Whether the music run just before ends in the metronome's `=`, which
    // some files set in the music font.
    let mut equals_in_music = false;
    for chunk in chunks {
        if chunk.is_music() {
            after_music = true;
            equals_in_music = chunk.text.trim_end().ends_with('=');
            continue;
        }
        let mut piece = chunk.text.as_str();
        if tempo && after_music {
            let number = if equals_in_music {
                Some(piece)
            } else {
                piece.trim_start().strip_prefix('=')
            };
            if let Some(number) = number {
                piece = number.trim_start().trim_start_matches(|c: char| {
                    c.is_ascii_digit() || matches!(c, '.' | '-' | '\u{2013}')
                });
            }
        }
        after_music = false;
        if style.is_none() && !piece.trim().is_empty() {
            style = Some((chunk.nfx, chunk.size));
        }
        text.push_str(piece);
    }
    if tempo {
        text = text.replace("()", "");
    }
    let text = line_breaks_as_spaces(&text);
    let text = text.trim();
    let (nfx, stated) = style?;
    // Outside 1 to 100 pt a size is more likely a unit mistake than one to
    // reproduce; this is the MusicXML reader's rule too.
    let size = stated
        .and_then(|stated| printed_points(stated, nfx & NFX_FIXED_SIZE != 0, scale))
        .filter(|points| points.is_finite() && (1.0..=100.0).contains(points))
        .map(|points| (points * 100.0).round() as u16);
    (!text.is_empty()).then(|| DirectionKind::Words {
        text: text.to_owned(),
        italic: nfx & 0x02 != 0,
        bold: nfx & 0x01 != 0,
        size,
    })
}

/// Finale stores a line break inside a text as LF, which the engraver cannot
/// draw in one line of text; each run of CR and LF becomes one space.
pub(crate) fn line_breaks_as_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_break = false;
    for ch in text.chars() {
        match (matches!(ch, '\r' | '\n'), in_break) {
            (true, true) => {}
            (true, false) => {
                out.push(' ');
                in_break = true;
            }
            (false, _) => {
                out.push(ch);
                in_break = false;
            }
        }
    }
    out
}

/// The raw Enigma text of the text block `cmper` names.
fn block_raw(enigma: &Enigma, cmper: i32) -> Option<&str> {
    let id = enigma.other("textBlock", cmper, 0)?.small("textID")?;
    enigma.text("blockText", id)
}

/// A text with its tags removed and its ends trimmed, or `None` when nothing
/// is left.
fn plain(raw: &str, enigma: &Enigma) -> Option<String> {
    let text: String = chunks(raw, enigma)
        .iter()
        .map(|chunk| chunk.text.as_str())
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The plain text of the text block `cmper` names.
pub(crate) fn block_text(enigma: &Enigma, cmper: i32) -> Option<String> {
    plain(block_raw(enigma, cmper)?, enigma)
}

/// Fills the title block from the file's own information. A field is read
/// only when some page text inserts it: the information alone lacks the title
/// of many files and holds template leftovers that Finale never prints.
pub(crate) fn title_block(enigma: &Enigma, score: &mut Score) {
    let mut inserted: HashSet<&str> = HashSet::new();
    for (_, assign) in enigma.others_of("pageTextAssign") {
        let Some(mut rest) = assign
            .small("block")
            .and_then(|block| block_raw(enigma, block))
        else {
            continue;
        };
        while let Some(caret) = rest.find('^') {
            rest = &rest[caret + 1..];
            if let Some(after) = rest.strip_prefix('^') {
                rest = after;
                continue;
            }
            let name_end = rest
                .find(|c: char| !c.is_ascii_alphanumeric())
                .unwrap_or(rest.len());
            if rest[name_end..].starts_with('(') {
                inserted.insert(&rest[..name_end]);
            }
            rest = &rest[name_end..];
        }
    }
    let field = |name: &str| {
        inserted
            .contains(name)
            .then(|| plain(enigma.file_info.get(name)?, enigma))
            .flatten()
            .map(|text| line_breaks_as_spaces(&text))
    };
    score.info.title = field("title");
    score.info.subtitle = field("subtitle");
    score.info.composer = field("composer");
    score.info.arranger = field("arranger");
    score.info.lyricist = field("lyricist");
    score.info.copyright = field("copyright");
}

/// A lyric text split into syllables, each with whether a hyphen follows it.
///
/// A syllable ends at a hyphen, a space, a tab or a line break, and at an
/// underscore when smart word extensions are on. A run of these ends only one
/// syllable. A hyphen counts only when it comes straight after the syllable.
/// A no-break space is no separator: it joins two words under one note.
fn syllables(raw: &str, enigma: &Enigma, smart_extensions: bool) -> Vec<(String, bool)> {
    let mut syllables = Vec::new();
    let mut current = String::new();
    for ch in chunks(raw, enigma)
        .iter()
        .flat_map(|chunk| chunk.text.chars())
    {
        if matches!(ch, '-' | ' ' | '\t' | '\r' | '\n') || (smart_extensions && ch == '_') {
            if !current.is_empty() {
                syllables.push((std::mem::take(&mut current), ch == '-'));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        syllables.push((current, false));
    }
    syllables
}

/// Puts each sung syllable on the chord its assignment names. A lyric is
/// dropped when its text or syllable is missing, or when its entry is a rest
/// or a grace, which cannot carry one.
pub(crate) fn lyrics(enigma: &Enigma, entry_map: &EntryMap, score: &mut Score) {
    let smart = enigma
        .options
        .child("lyricOptions")
        .is_some_and(|options| options.flag("useSmartWordExtensions"));
    let highest = |tag: &str| {
        enigma
            .texts
            .get(tag)
            .and_then(|texts| texts.keys().next_back().copied())
            .unwrap_or(0)
    };
    let (verses, sections) = (highest("verse"), highest("section"));

    // A syllable is held on when a word-extension shape for its text starts on
    // its entry and ends on another; most end where they start.
    let mut extended = HashSet::new();
    for (_, shape) in enigma.others_of("smartShape") {
        if shape.text_of("shapeType") != Some("wordExt") || shape.flag("hidden") {
            continue;
        }
        let Some(start) = end_entry(shape, "startTermSeg") else {
            continue;
        };
        let (Some(tag), Some(number)) =
            (shape.text_of("startLyricTag"), shape.small("startLyricNum"))
        else {
            continue;
        };
        if end_entry(shape, "endTermSeg").is_some_and(|end| end != start) {
            extended.insert((start, tag, number));
        }
    }

    // Verses, sections and choruses share one numbering, in that order.
    let kinds = [
        ("lyrDataVerse", "verse", 0),
        ("lyrDataSection", "section", verses),
        ("lyrDataChorus", "chorus", verses + sections),
    ];
    let mut split: HashMap<(&str, i32), Vec<(String, bool)>> = HashMap::new();
    for (assignments, tag, first) in kinds {
        // Key order is the order the lyrics stack on an entry.
        for (&(entry, _, _), assign) in enigma.details_of(assignments) {
            let Some(addr) = entry_map.entries.get(&entry) else {
                continue;
            };
            let (Some(number), Some(syll)) = (assign.small("lyricNumber"), assign.small("syll"))
            else {
                continue;
            };
            let Some(raw) = enigma.text(tag, number) else {
                continue;
            };
            let syllables = split
                .entry((tag, number))
                .or_insert_with(|| syllables(raw, enigma, smart));
            // `syll` counts from 1.
            let Some(index) = usize::try_from(syll - 1)
                .ok()
                .filter(|&index| index < syllables.len())
            else {
                continue;
            };
            let (text, hyphen_after) = &syllables[index];
            let hyphen_before = index > 0 && syllables[index - 1].1;
            let Ok(number_out) = u8::try_from(first + number) else {
                continue;
            };
            let events = &mut score.parts[addr.part].staves[addr.staff].measures[addr.measure]
                .voices[addr.voice]
                .events;
            if let Event::Chord(chord) = &mut events[addr.event] {
                chord.lyrics.push(Lyric {
                    number: number_out,
                    text: text.clone(),
                    syllabic: match (hyphen_before, *hyphen_after) {
                        (false, false) => Syllabic::Single,
                        (false, true) => Syllabic::Begin,
                        (true, true) => Syllabic::Middle,
                        (true, false) => Syllabic::End,
                    },
                    extend: extended.contains(&(entry, tag, number)),
                    align: LyricAlign::Center,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(chunks: &[Chunk]) -> String {
        chunks.iter().map(|chunk| chunk.text.as_str()).collect()
    }

    #[test]
    fn text_style_tags_are_stripped() {
        let enigma = Enigma::default();
        let runs = chunks(
            "^font(Times New Roman,4096)^size(12)^nfx(2)dolce ^^ ^baseline(4)a^flat()",
            &enigma,
        );
        assert_eq!(plain(&runs), "dolce ^ a\u{266D}");
        assert_eq!(runs[0].font, "TimesNewRoman");
        assert_eq!(runs[0].nfx, 2);
        // The accidental is text even where the font is not.
        assert_eq!(runs.last().unwrap().font, "");
    }

    #[test]
    fn text_size_stays_in_force_until_the_next_size() {
        let enigma = Enigma::default();
        let runs = chunks("^size(12)^nfx(2)do^nfx(0)lce ^size(9)a ^flat()", &enigma);
        let sizes: Vec<_> = runs.iter().map(|run| run.size).collect();
        assert_eq!(
            sizes,
            [Some(12.0), Some(12.0), Some(9.0), Some(9.0)],
            "{runs:?}"
        );
        // A text that states no size, or a size that is not a number, has none.
        assert_eq!(chunks("a", &enigma)[0].size, None);
        assert_eq!(chunks("^size(12)a^size(x)b", &enigma)[1].size, None);
    }

    #[test]
    fn text_words_take_the_size_of_the_first_visible_run() {
        let enigma = Enigma::default();
        // The leading space is not visible, so its size is not the words'.
        let runs = chunks("^size(20) ^size(12)^nfx(2)dolce ^size(30)molto", &enigma);
        let size = |kind: Option<DirectionKind>| match kind {
            Some(DirectionKind::Words { size, .. }) => size,
            other => panic!("not words: {other:?}"),
        };
        // 12 pt at a scale of 0.75 prints at 9 pt; a fixed size is as stated.
        assert_eq!(size(words(&runs, false, Some(0.75))), Some(900));
        let fixed = chunks("^size(12)^nfx(66)dolce", &enigma);
        assert_eq!(size(words(&fixed, false, Some(0.75))), Some(1200));
        // A scaled size with no scale, and a size outside 1 to 100 pt, are
        // unknown.
        assert_eq!(size(words(&runs, false, None)), None);
        let large = chunks("^size(150)^nfx(66)dolce", &enigma);
        assert_eq!(size(words(&large, false, Some(1.0))), None);
        let small = chunks("^size(0.5)^nfx(66)dolce", &enigma);
        assert_eq!(size(words(&small, false, Some(1.0))), None);
    }

    #[test]
    fn text_fonts_are_found_by_name_or_number() {
        let enigma = Enigma::parse(
            r#"<finale xmlns="http://www.makemusic.com/2012/finale"><others>
  <fontName cmper="4"><name>Engraver Font Set</name></fontName>
</others></finale>"#,
        )
        .unwrap();
        let runs = chunks(
            "^fontid(4)a^fontMus(Font0,0)b^fontTxt(Engraver Text T,8191)c^fontid(9)d^Font(Font4)e",
            &enigma,
        );
        let fonts: Vec<_> = runs.iter().map(|run| run.font.as_str()).collect();
        assert_eq!(
            fonts,
            [
                "EngraverFontSet",
                "Maestro",
                "EngraverTextT",
                "",
                "EngraverFontSet"
            ]
        );
        assert!(runs[0].is_music() && runs[1].is_music() && runs[2].is_music());
        assert!(!runs[3].is_music());
    }

    #[test]
    fn text_other_inserts_are_removed_and_a_lone_caret_stays() {
        let enigma = Enigma::default();
        let runs = chunks("^title()by ^composer() 5^ x ^cprsym()", &enigma);
        assert_eq!(plain(&runs), "by  5^ x \u{A9}");
    }

    #[test]
    fn text_words_take_the_style_of_the_first_visible_character() {
        let enigma = Enigma::default();
        let runs = chunks("^nfx(1) ^nfx(2)^fontTxt(Arial)rit.^nfx(1) a tempo", &enigma);
        assert_eq!(
            words(&runs, false, None),
            Some(DirectionKind::Words {
                text: "rit. a tempo".to_owned(),
                italic: true,
                bold: false,
                size: None,
            })
        );
    }

    #[test]
    fn text_a_tempo_metronome_goes_with_its_number() {
        let enigma = Enigma::default();
        let runs = chunks(
            "^fontTxt(Arial)Commodo (^fontMus(Engraver Text T,8191)q^fontTxt(Arial) = 96)",
            &enigma,
        );
        assert_eq!(
            words(&runs, true, None),
            Some(DirectionKind::Words {
                text: "Commodo".to_owned(),
                italic: false,
                bold: false,
                size: None,
            })
        );
        // Outside a tempo mark the number is only text.
        assert!(matches!(
            words(&runs, false, None),
            Some(DirectionKind::Words { text, .. }) if text == "Commodo ( = 96)"
        ));
    }

    #[test]
    fn text_tempo_metronome_with_its_equals_in_the_music_font() {
        let enigma = Enigma::default();
        let runs = chunks(
            "^fontTxt(Arial)Commodo (^fontMus(Engraver Text T,8191)q ^fontNum(Engraver Text T)= ^fontTxt(Arial)96)",
            &enigma,
        );
        assert_eq!(
            words(&runs, true, None),
            Some(DirectionKind::Words {
                text: "Commodo".to_owned(),
                italic: false,
                bold: false,
                size: None,
            })
        );
    }

    #[test]
    fn text_line_break_in_words_reads_as_a_space() {
        let enigma = Enigma::default();
        let runs = chunks("^fontTxt(Arial)poco\r\n\nrit.\n", &enigma);
        assert!(matches!(
            words(&runs, false, None),
            Some(DirectionKind::Words { text, .. }) if text == "poco rit."
        ));
    }

    #[test]
    fn text_line_break_in_file_info_reads_as_a_space() {
        let enigma = Enigma::parse(
            r#"<finale xmlns="http://www.makemusic.com/2012/finale"><others>
  <textBlock cmper="1"><textID>1</textID></textBlock>
  <pageTextAssign cmper="0" inci="0"><block>1</block></pageTextAssign>
</others><texts>
  <fileInfo type="copyright">Copyright 2000&#13;&#10;&#10;Somebody</fileInfo>
  <blockText number="1">^copyright()</blockText>
</texts></finale>"#,
        )
        .unwrap();
        let mut score = Score::new();
        title_block(&enigma, &mut score);
        assert_eq!(
            score.info.copyright.as_deref(),
            Some("Copyright 2000 Somebody")
        );
    }

    #[test]
    fn text_syllables_split_on_hyphens_and_space_and_on_underscores_only_when_smart() {
        let enigma = Enigma::default();
        let plain = |smart| syllables("a-b  c_d -e", &enigma, smart);
        assert_eq!(
            plain(false),
            [
                ("a".to_owned(), true),
                ("b".to_owned(), false),
                ("c_d".to_owned(), false),
                ("e".to_owned(), false),
            ]
        );
        assert_eq!(plain(true).len(), 5);
    }
}
