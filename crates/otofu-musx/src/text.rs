//! Enigma text: plain characters with `^command(args)` tags in between that
//! switch the font and style or insert a value. Where a character comes from a
//! music font, its code point stands for a glyph rather than a letter, so the
//! text is read as runs that each keep their font.

use std::collections::{HashMap, HashSet};

use otofu_model::{DirectionKind, Event, Lyric, LyricAlign, NoteValue, Score, Syllabic};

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

/// What a glyph of a tempo mark's metronome stands for.
#[derive(Clone, Copy)]
enum MetronomeGlyph {
    Note(NoteValue),
    Dot,
}

/// Metronome glyphs of the legacy fonts, by (font with spaces removed, char).
/// Each row is a (font, character) pair seen in the corpus's tempo marks.
const METRONOME_GLYPHS: &[(&str, char, MetronomeGlyph)] = &[
    // 40 uses; smufl-mapping `metNoteQuarterUp`.
    (
        "EngraverTextT",
        'q',
        MetronomeGlyph::Note(NoteValue::Quarter),
    ),
    // 4 uses; smufl-mapping `metNote8thUp`.
    (
        "EngraverTextT",
        'e',
        MetronomeGlyph::Note(NoteValue::Eighth),
    ),
    // 3 uses; smufl-mapping `metNoteHalfUp`.
    ("EngraverTextT", 'h', MetronomeGlyph::Note(NoteValue::Half)),
    // 5 uses, always right after a note: the augmentation dot, though
    // smufl-mapping lists the character as a staccato.
    ("EngraverTextT", '.', MetronomeGlyph::Dot),
    // 1 use; smufl-mapping `noteQuarterUp`.
    ("Maestro", 'q', MetronomeGlyph::Note(NoteValue::Quarter)),
    // `augmentationDot` is among the names smufl-mapping gives this character.
    ("Maestro", '.', MetronomeGlyph::Dot),
];

/// Metronome glyphs of the SMuFL fonts, by SMuFL glyph name. Unverified, like
/// the other SMuFL rows: no local file uses these fonts.
const SMUFL_METRONOME_GLYPHS: &[(char, MetronomeGlyph)] = &[
    ('\u{ECA2}', MetronomeGlyph::Note(NoteValue::Whole)), // metNoteWhole
    ('\u{ECA3}', MetronomeGlyph::Note(NoteValue::Half)),  // metNoteHalfUp
    ('\u{ECA5}', MetronomeGlyph::Note(NoteValue::Quarter)), // metNoteQuarterUp
    ('\u{ECA7}', MetronomeGlyph::Note(NoteValue::Eighth)), // metNote8thUp
    ('\u{ECA9}', MetronomeGlyph::Note(NoteValue::Sixteenth)), // metNote16thUp
    ('\u{ECB7}', MetronomeGlyph::Dot),                    // metAugmentationDot
];

fn metronome_glyph(font: &str, ch: char) -> Option<MetronomeGlyph> {
    if SMUFL_FONTS.contains(&font) {
        return SMUFL_METRONOME_GLYPHS
            .iter()
            .find(|(glyph, _)| *glyph == ch)
            .map(|(_, glyph)| *glyph);
    }
    METRONOME_GLYPHS
        .iter()
        .find(|(name, glyph, _)| *name == font && *glyph == ch)
        .map(|(_, _, glyph)| *glyph)
}

/// `Words` from the text and the style of its first visible character, or
/// `None` when no visible text is left. `scale` is the one that sets the staff
/// space, for [`printed_points`].
fn words_of(
    text: &str,
    style: Option<(u32, Option<f64>)>,
    scale: Option<f64>,
) -> Option<DirectionKind> {
    let text = line_breaks_as_spaces(text);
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

/// The text-font part of the runs as `Words`, in the style and size of its
/// first visible character, or `None` when no visible text is left. `scale` is
/// the one that sets the staff space, for [`printed_points`].
pub(crate) fn words(chunks: &[Chunk], scale: Option<f64>) -> Option<DirectionKind> {
    let (text, style) = text_font_part(chunks, false);
    words_of(&text, style, scale)
}

/// The text of the text-font runs and the style of its first visible
/// character. With `tempo`, the note glyphs of a metronome go with the `= 96`
/// that follows them, and so does the pair of parentheses left empty. This is
/// the reading of a tempo text that holds no metronome of the form [`tempo`]
/// knows.
fn text_font_part(chunks: &[Chunk], tempo: bool) -> (String, Option<(u32, Option<f64>)>) {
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
    (text, style)
}

/// A tempo mark's words and its metronome mark, each `None` when the text has
/// none. The runs are read as one stream of characters: a note glyph of a music
/// font, its dots, `=` and a rate (digits, optionally after `c.`) make the
/// metronome, wherever the runs break between them, and a pair of parentheses
/// round all of it goes with it. The rate must end the text, a line or the
/// parentheses; any other form (a modulation such as "q = q", a range) has no
/// metronome and reads as words with the metronome's parts left out.
pub(crate) fn tempo(
    chunks: &[Chunk],
    scale: Option<f64>,
) -> (Option<DirectionKind>, Option<DirectionKind>) {
    let stream: Vec<(char, &Chunk)> = chunks
        .iter()
        .flat_map(|chunk| chunk.text.chars().map(move |ch| (ch, chunk)))
        .collect();
    let is_space = |ch: char| ch == ' ' || ch == '\u{a0}';
    let char_at = |at: usize| stream.get(at).map(|(ch, _)| *ch);
    let skip_spaces = |mut at: usize| {
        while char_at(at).is_some_and(is_space) {
            at += 1;
        }
        at
    };
    let glyph_at = |at: usize| {
        let (ch, chunk) = stream.get(at)?;
        if chunk.is_music() {
            metronome_glyph(&chunk.font, *ch)
        } else {
            None
        }
    };

    for first in 0..stream.len() {
        let Some(MetronomeGlyph::Note(beat)) = glyph_at(first) else {
            continue;
        };
        let mut at = first + 1;
        let mut dots = 0;
        while matches!(glyph_at(at), Some(MetronomeGlyph::Dot)) {
            dots += 1;
            at += 1;
        }
        at = skip_spaces(at);
        if char_at(at) != Some('=') {
            continue;
        }
        at = skip_spaces(at + 1);
        let circa = char_at(at) == Some('c') && char_at(at + 1) == Some('.');
        if circa {
            at = skip_spaces(at + 2);
        }
        let digits_start = at;
        while char_at(at).is_some_and(|ch| ch.is_ascii_digit()) {
            at += 1;
        }
        if at == digits_start {
            continue;
        }
        let digits: String = stream[digits_start..at].iter().map(|(ch, _)| *ch).collect();
        let per_minute = if circa {
            format!("c. {digits}")
        } else {
            digits
        };
        let rate_end = at;
        at = skip_spaces(at);
        let closes = char_at(at) == Some(')');
        if !closes && !matches!(char_at(at), None | Some('\r' | '\n')) {
            continue;
        }
        // The `(` before the glyph, past any spaces.
        let opens = (0..first)
            .rev()
            .find(|&before| !char_at(before).is_some_and(is_space))
            .filter(|&before| char_at(before) == Some('('));
        let (from, to, parentheses) = match opens {
            Some(open) if closes => (open, at + 1, true),
            _ => (first, rate_end, false),
        };

        let mut text = String::new();
        let mut style = None;
        for (index, (ch, chunk)) in stream.iter().enumerate() {
            if chunk.is_music() || (from..to).contains(&index) {
                continue;
            }
            if style.is_none() && !ch.is_whitespace() {
                style = Some((chunk.nfx, chunk.size));
            }
            text.push(*ch);
        }
        let metronome = DirectionKind::Metronome {
            beat,
            dots,
            per_minute,
            parentheses,
        };
        return (words_of(&text, style, scale), Some(metronome));
    }

    let (text, style) = text_font_part(chunks, true);
    (words_of(&text, style, scale), None)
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
        assert_eq!(size(words(&runs, Some(0.75))), Some(900));
        let fixed = chunks("^size(12)^nfx(66)dolce", &enigma);
        assert_eq!(size(words(&fixed, Some(0.75))), Some(1200));
        // A scaled size with no scale, and a size outside 1 to 100 pt, are
        // unknown.
        assert_eq!(size(words(&runs, None)), None);
        let large = chunks("^size(150)^nfx(66)dolce", &enigma);
        assert_eq!(size(words(&large, Some(1.0))), None);
        let small = chunks("^size(0.5)^nfx(66)dolce", &enigma);
        assert_eq!(size(words(&small, Some(1.0))), None);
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
            words(&runs, None),
            Some(DirectionKind::Words {
                text: "rit. a tempo".to_owned(),
                italic: true,
                bold: false,
                size: None,
            })
        );
    }

    const GLYPH: &str = "^fontMus(Engraver Text T,8191)";
    const TEXT: &str = "^fontTxt(Arial)";

    fn plain_words(text: &str) -> DirectionKind {
        DirectionKind::Words {
            text: text.to_owned(),
            italic: false,
            bold: false,
            size: None,
        }
    }

    fn metronome(beat: NoteValue, dots: u8, per_minute: &str, parentheses: bool) -> DirectionKind {
        DirectionKind::Metronome {
            beat,
            dots,
            per_minute: per_minute.to_owned(),
            parentheses,
        }
    }

    /// The tempo of the Enigma text, each part `None` when it has none.
    fn tempo_of(raw: &str) -> (Option<DirectionKind>, Option<DirectionKind>) {
        tempo(&chunks(raw, &Enigma::default()), None)
    }

    #[test]
    fn text_tempo_reads_words_and_metronome() {
        let runs = chunks(
            &format!("{TEXT}Commodo ({GLYPH}q{TEXT} = 96)"),
            &Enigma::default(),
        );
        assert_eq!(
            tempo(&runs, None),
            (
                Some(plain_words("Commodo")),
                Some(metronome(NoteValue::Quarter, 0, "96", true))
            )
        );
        // Outside a tempo mark the number is only text.
        assert!(matches!(
            words(&runs, None),
            Some(DirectionKind::Words { text, .. }) if text == "Commodo ( = 96)"
        ));
    }

    #[test]
    fn text_tempo_metronome_with_its_equals_in_the_music_font() {
        let expected = (
            Some(plain_words("Commodo")),
            Some(metronome(NoteValue::Quarter, 0, "96", true)),
        );
        // `=` in a run of its own, with the rate in the next text run.
        assert_eq!(
            tempo_of(&format!("{TEXT}Commodo ({GLYPH}q {GLYPH}= {TEXT}96)")),
            expected
        );
        // `=` ends the glyph run.
        assert_eq!(
            tempo_of(&format!("{TEXT}Commodo ({GLYPH}q = {TEXT}96)")),
            expected
        );
    }

    #[test]
    fn text_tempo_space_run_between_glyph_and_equals() {
        assert_eq!(
            tempo_of(&format!("{TEXT}Adagio ({GLYPH}q{GLYPH} {TEXT}= 72)")),
            (
                Some(plain_words("Adagio")),
                Some(metronome(NoteValue::Quarter, 0, "72", true))
            )
        );
    }

    #[test]
    fn text_tempo_rate_in_the_music_font() {
        assert_eq!(
            tempo_of(&format!("{TEXT}Andante ({GLYPH}e{GLYPH} = 96{TEXT})")),
            (
                Some(plain_words("Andante")),
                Some(metronome(NoteValue::Eighth, 0, "96", true))
            )
        );
        // The rate and the parenthesis around it need no spaces at all.
        assert_eq!(
            tempo_of(&format!(
                "{TEXT}Allegretto {TEXT}({GLYPH}q {GLYPH}= 116{TEXT})"
            )),
            (
                Some(plain_words("Allegretto")),
                Some(metronome(NoteValue::Quarter, 0, "116", true))
            )
        );
    }

    #[test]
    fn text_tempo_dotted_beat() {
        assert_eq!(
            tempo_of(&format!("{TEXT}Gently ({GLYPH}q.{TEXT}= 56)")),
            (
                Some(plain_words("Gently")),
                Some(metronome(NoteValue::Quarter, 1, "56", true))
            )
        );
        assert_eq!(
            tempo_of(&format!("{TEXT}Bell Like ({GLYPH}h.{TEXT} = 60)\n")),
            (
                Some(plain_words("Bell Like")),
                Some(metronome(NoteValue::Half, 1, "60", true))
            )
        );
    }

    #[test]
    fn text_tempo_circa_rate() {
        assert_eq!(
            tempo_of(&format!("{TEXT}Slow March  ({GLYPH}q {TEXT}= c. 90)")),
            (
                Some(plain_words("Slow March")),
                Some(metronome(NoteValue::Quarter, 0, "c. 90", true))
            )
        );
    }

    #[test]
    fn text_tempo_without_parentheses() {
        assert_eq!(
            tempo_of(
                "^fontTxt(Finale Copyist Text)Swing ^fontMus(Maestro)q^fontTxt(Finale Copyist Text) = 120"
            ),
            (
                Some(plain_words("Swing")),
                Some(metronome(NoteValue::Quarter, 0, "120", false))
            )
        );
    }

    #[test]
    fn text_tempo_metronome_alone() {
        assert_eq!(
            tempo_of(&format!("{GLYPH}q{TEXT} = 132")),
            (None, Some(metronome(NoteValue::Quarter, 0, "132", false)))
        );
    }

    #[test]
    fn text_tempo_words_take_the_style_of_the_text_left_of_the_metronome() {
        let runs = chunks(
            &format!("{TEXT}^nfx(2)Poco ^nfx(1)({GLYPH}q{TEXT} = 96)"),
            &Enigma::default(),
        );
        assert_eq!(
            tempo(&runs, None),
            (
                Some(DirectionKind::Words {
                    text: "Poco".to_owned(),
                    italic: true,
                    bold: false,
                    size: None,
                }),
                Some(metronome(NoteValue::Quarter, 0, "96", true))
            )
        );
    }

    #[test]
    fn text_tempo_forms_without_a_rate_read_as_today() {
        let enigma = Enigma::default();
        let maestro_times = "^fontTxt(Maestro Times)";
        for raw in [
            // 018's metric modulation.
            format!("{maestro_times}({GLYPH}e{maestro_times}={GLYPH}e{maestro_times})"),
            format!("{TEXT}Double Time Feel {GLYPH}q = q{TEXT},"),
            format!("{TEXT}UP! =150"),
            format!("{TEXT}Bossa 110"),
            format!("{TEXT}Moderato"),
            // A range and a decimal are not a rate.
            format!("{TEXT}Allegro ({GLYPH}q{TEXT} = 96-104)"),
            format!("{TEXT}Allegro ({GLYPH}q{TEXT} = 96.5)"),
        ] {
            let runs = chunks(&raw, &enigma);
            let (text, style) = text_font_part(&runs, true);
            assert_eq!(
                tempo(&runs, None),
                (words_of(&text, style, None), None),
                "{raw}"
            );
        }
        assert_eq!(
            tempo_of(&format!("{TEXT}Double Time Feel {GLYPH}q = q{TEXT},")),
            (Some(plain_words("Double Time Feel ,")), None)
        );
        assert_eq!(
            tempo_of(&format!(
                "^fontTxt(Maestro Times)({GLYPH}e^fontTxt(Maestro Times)={GLYPH}e^fontTxt(Maestro Times))"
            )),
            (None, None)
        );
        assert_eq!(
            tempo_of(&format!("{TEXT}UP! =150")),
            (Some(plain_words("UP! =150")), None)
        );
    }

    #[test]
    fn text_line_break_in_words_reads_as_a_space() {
        let enigma = Enigma::default();
        let runs = chunks("^fontTxt(Arial)poco\r\n\nrit.\n", &enigma);
        assert!(matches!(
            words(&runs, None),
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
