//! SMuFL's characters inside written text are set from the music font.

use otofu_drawlist::{FontId, FontKind, FontSpec, FontStyle, Ink, Point, Text, TextAlign};
use otofu_font::{FontLibrary, PlacedGlyph, SmuflFont, TextFont, TextMetrics};

const SERIF: [&str; 2] = ["SourceSerif4-Regular.otf", "SourceSerif4-BoldIt.otf"];

/// The serif, with Bravura beside it when `music` is set.
fn library(music: bool) -> Option<FontLibrary> {
    let dir = otofu_font::assets_dir()?;
    let mut library = FontLibrary::new();
    for name in SERIF {
        let Ok(font) = TextFont::load(&dir.join(name)) else {
            eprintln!("skipping: {name} not found; run scripts/fetch-assets.sh");
            return None;
        };
        library.insert_text(font);
    }
    if music {
        library.insert(SmuflFont::load_bravura(&dir).expect("assets hold Bravura"));
    }
    Some(library)
}

fn placed(library: &FontLibrary, content: &str) -> Vec<PlacedGlyph> {
    let spec = FontSpec {
        kind: FontKind::Text,
        family: "serif".to_owned(),
        style: FontStyle {
            italic: true,
            bold: true,
        },
    };
    let text = Text {
        ink: Ink::Black,
        font: FontId(0),
        content: content.to_owned(),
        origin: Point::new(0.0, 0.0),
        size: 1.0,
        align: TextAlign::Start,
    };
    library.place_text(&text, &spec)
}

#[test]
fn a_music_character_is_set_upright_from_the_music_font() {
    let Some(library) = library(true) else {
        return;
    };
    let music = library.get("Bravura").expect("inserted");
    // A quarter note.
    let face = library
        .text_for_style('\u{E1D5}', true, true)
        .expect("a face");
    assert_eq!(face.family(), "Bravura");
    assert!(!face.is_italic() && !face.is_bold());

    let glyphs = placed(&library, "a\u{E1D5}b");
    assert_eq!(Some(glyphs[1].id), music.glyph_id_for_codepoint('\u{E1D5}'));
    assert_ne!(glyphs[1].font, glyphs[0].font);
    assert_eq!(glyphs[0].font, glyphs[2].font);

    let cap = library.text()[0].cap_height();
    let advance = face.advance('\u{E1D5}').expect("Bravura has it");
    let width = library.width("\u{E1D5}", false, false);
    assert!((width - advance / cap).abs() < 1e-4, "{width}");
}

/// Text without SMuFL's characters is set and measured as it was.
#[test]
fn other_characters_stay_with_the_text_fonts() {
    let (Some(with), Some(without)) = (library(true), library(false)) else {
        return;
    };
    // A sharp of Unicode, a code of the range fonts fill as they like, which
    // Bravura does, and a private code Bravura lacks.
    for codepoint in ['a', '\u{266F}', '\u{F400}', '\u{F3FF}'] {
        let face = with.text_for(codepoint).expect("a face");
        assert_ne!(face.family(), "Bravura", "U+{:04X}", u32::from(codepoint));
    }
    let content = "A\u{266F} \u{F400}\u{F3FF}";
    assert_eq!(
        with.width(content, false, false),
        without.width(content, false, false)
    );
    assert_eq!(placed(&with, content), placed(&without, content));
    assert_eq!(with.text().len(), SERIF.len());
}

#[test]
fn a_music_font_alone_sets_no_text() {
    let Some(dir) = otofu_font::assets_dir() else {
        return;
    };
    let mut library = FontLibrary::new();
    library.insert(SmuflFont::load_bravura(&dir).expect("assets hold Bravura"));
    assert!(library.text_for('\u{E1D5}').is_none());
    assert!(placed(&library, "\u{E1D5}").is_empty());
}

/// SMuFL centres an accidental on its note's line, which in a line of text
/// would sink half of it.
#[test]
fn an_accidental_stands_on_the_baseline() {
    let Some(library) = library(true) else {
        return;
    };
    let music = library.get("Bravura").expect("inserted");
    // Bravura's box is in staff spaces, four to the em.
    let depth = -music.bbox("accidentalSharp").expect("a sharp").sw[1] / 4.0;
    let sharp = placed(&library, "\u{E262}")[0];
    assert!((sharp.offset.1 - depth).abs() < 0.01, "{:?}", sharp.offset);
    assert!(sharp.origin.y < 0.0);
    assert_eq!(placed(&library, "\u{E1D5}")[0].offset, (0.0, 0.0));
}
