//! End-to-end checks against the real Bravura assets.
//!
//! The assets are downloaded by `scripts/fetch-assets.sh` rather than vendored,
//! so every test that needs them skips when they are absent instead of failing.

use otofu_drawlist::{
    DrawItem, DrawList, FontKind, FontSpec, Glyph, Ink, Line, LineCap, Page, PageSize, Paint, Path,
    Point, Text, TextAlign,
};
use otofu_font::{FontLibrary, SmuflFont};
use otofu_render_pdf::{Colours, PdfOptions};

const STAFF_SPACE_MM: f32 = 1.75;
/// The y coordinate of the top staff line, in staff spaces from the page top.
const STAFF_TOP: f32 = 20.0;
const STAFF_LEFT: f32 = 10.0;
const STAFF_RIGHT: f32 = 60.0;

/// Loads Bravura, or returns `None` after explaining why the test is skipped.
fn bravura() -> Option<SmuflFont> {
    let Some(dir) = otofu_font::assets_dir() else {
        eprintln!("skipping: no font assets found; run scripts/fetch-assets.sh");
        return None;
    };
    Some(SmuflFont::load_bravura(&dir).expect("Bravura should load from the asset directory"))
}

/// A single system: five staff lines, a G clef, four stemmed noteheads and one
/// filled and one stroked path, which between them exercise every primitive
/// this backend paints.
fn sample_list(font: &SmuflFont) -> DrawList {
    let mut list = DrawList::new();
    let smufl = list.font(FontSpec {
        kind: FontKind::Smufl,
        family: font.family().to_owned(),
        style: Default::default(),
    });
    let mut page = Page::new(PageSize::A4, STAFF_SPACE_MM);

    let thickness = font.engraving_defaults().staff_line();
    for line in 0..5 {
        page.push(DrawItem::Line(Line {
            ink: Ink::Black,
            from: Point::new(STAFF_LEFT, STAFF_TOP + line as f32),
            to: Point::new(STAFF_RIGHT, STAFF_TOP + line as f32),
            thickness,
            cap: LineCap::Butt,
        }));
    }

    // The G clef's origin sits on the line it names, the second from the
    // bottom of the staff.
    page.push(DrawItem::Glyph(Glyph {
        ink: Ink::Black,
        font: smufl,
        codepoint: font.codepoint("gClef").expect("gClef is a SMuFL glyph"),
        origin: Point::new(STAFF_LEFT + 1.0, STAFF_TOP + 3.0),
        scale: 1.0,
        rotation: 0,
    }));

    let notehead = font
        .codepoint("noteheadBlack")
        .expect("noteheadBlack is a SMuFL glyph");
    let stem_anchor = font
        .anchor("noteheadBlack", "stemUpSE")
        .unwrap_or([1.18, 0.168]);
    let stem_thickness = font.engraving_defaults().stem();
    for (index, y) in [23.5_f32, 23.0, 22.5, 22.0].into_iter().enumerate() {
        let x = STAFF_LEFT + 8.0 + index as f32 * 4.0;
        page.push(DrawItem::Glyph(Glyph {
            ink: Ink::Black,
            font: smufl,
            codepoint: notehead,
            origin: Point::new(x, y),
            scale: 1.0,
            rotation: 0,
        }));
        // Anchors keep SMuFL's `y` up convention, hence the sign flip.
        page.push(DrawItem::Line(Line {
            ink: Ink::Black,
            from: Point::new(x + stem_anchor[0], y - stem_anchor[1]),
            to: Point::new(x + stem_anchor[0], y - 3.5),
            thickness: stem_thickness,
            cap: LineCap::Butt,
        }));
    }

    let mut wedge = Path::new();
    wedge.move_to(STAFF_LEFT, STAFF_TOP + 7.0);
    wedge.line_to(STAFF_LEFT + 6.0, STAFF_TOP + 6.6);
    wedge.line_to(STAFF_LEFT + 6.0, STAFF_TOP + 7.4);
    wedge.close();
    page.push(DrawItem::Path {
        ink: Ink::Black,
        path: wedge,
        paint: Paint::Fill,
    });

    let mut slur = Path::new();
    slur.move_to(STAFF_LEFT + 8.0, STAFF_TOP + 7.0);
    slur.quad_to(
        STAFF_LEFT + 14.0,
        STAFF_TOP + 9.0,
        STAFF_LEFT + 20.0,
        STAFF_TOP + 7.0,
    );
    page.push(DrawItem::Path {
        ink: Ink::Black,
        path: slur,
        paint: Paint::Stroke {
            width: 0.16,
            cap: LineCap::Round,
        },
    });

    list.pages.push(page);
    list
}

#[test]
fn renders_a_system_to_a_structurally_valid_pdf() {
    let Some(font) = bravura() else { return };
    let mut fonts = FontLibrary::new();
    let family = font.family().to_owned();
    let list = sample_list(&font);
    fonts.insert(font);

    let pdf = otofu_render_pdf::render(&list, &fonts).expect("rendering should succeed");

    let path = std::env::temp_dir().join("otofu-render-pdf-sample.pdf");
    std::fs::write(&path, &pdf).expect("the sample PDF should be writable");
    eprintln!("wrote {}", path.display());

    let text = String::from_utf8_lossy(&pdf);
    assert!(
        pdf.starts_with(b"%PDF-1.7"),
        "the file should announce itself as a PDF"
    );
    assert!(text.contains("%%EOF"), "the file should be terminated");
    assert!(
        text.contains("/Subtype /Type0"),
        "the music font should be a composite font"
    );
    assert!(text.contains("/Encoding /Identity-H"));
    assert!(text.contains("/Subtype /CIDFontType0"));
    assert!(
        text.contains("/FontFile3"),
        "the font program should be embedded"
    );
    assert!(
        text.contains("/Subtype /CIDFontType0C"),
        "the program should be bare CFF"
    );
    assert!(
        !text.contains("/FontFile2"),
        "TrueType embedding does not apply to a CFF font"
    );
    assert!(
        !text.contains("/CIDToGIDMap"),
        "CIDFontType0 has no /CIDToGIDMap"
    );
    assert!(
        text.contains(&family),
        "the base font should name the family"
    );
}

#[test]
fn glyphs_are_shown_with_absolute_text_matrices() {
    let Some(font) = bravura() else { return };
    let mut list = DrawList::new();
    let smufl = list.font(FontSpec {
        kind: FontKind::Smufl,
        family: font.family().to_owned(),
        style: Default::default(),
    });
    let mut page = Page::new(PageSize::A4, STAFF_SPACE_MM);
    page.push(DrawItem::Glyph(Glyph {
        ink: Ink::Black,
        font: smufl,
        codepoint: font.codepoint("gClef").expect("gClef is a SMuFL glyph"),
        origin: Point::new(20.0, 30.0),
        scale: 1.0,
        rotation: 0,
    }));
    list.pages.push(page);

    let mut fonts = FontLibrary::new();
    fonts.insert(font);
    let pdf = otofu_render_pdf::render(&list, &fonts).expect("rendering should succeed");
    let content = content_stream(&pdf);

    // One em spans four staff spaces, so a glyph drawn at its design size gets
    // a text matrix of four logical units; the negative `d` cancels the page
    // transform's downward y axis.
    assert!(
        content.contains("4 0 0 -4 20 30 Tm"),
        "the glyph should be placed by its own text matrix, got: {content}"
    );
    // Two bytes big-endian — written as octal escapes — for the subset's only
    // glyph besides `.notdef`.
    assert!(
        content.contains(r"(\000\001) Tj"),
        "the glyph should be shown as a two-byte CID, got: {content}"
    );
    assert!(
        content.contains(" cm"),
        "the page transform should be emitted once"
    );
}

#[test]
fn a_turned_glyph_gets_a_rotated_text_matrix() {
    let Some(font) = bravura() else { return };
    let mut list = DrawList::new();
    let smufl = list.font(FontSpec {
        kind: FontKind::Smufl,
        family: font.family().to_owned(),
        style: Default::default(),
    });
    let mut page = Page::new(PageSize::A4, STAFF_SPACE_MM);
    page.push(DrawItem::Glyph(Glyph {
        ink: Ink::Black,
        font: smufl,
        codepoint: font
            .codepoint("wiggleArpeggiatoUp")
            .expect("wiggleArpeggiatoUp is a SMuFL glyph"),
        origin: Point::new(20.0, 30.0),
        scale: 1.0,
        rotation: 1,
    }));
    list.pages.push(page);

    let mut fonts = FontLibrary::new();
    fonts.insert(font);
    let pdf = otofu_render_pdf::render(&list, &fonts).expect("rendering should succeed");
    let content = content_stream(&pdf);

    // A quarter turn swaps the unrotated matrix's columns onto the other axis
    // and negates one of them, rather than the plain `4 0 0 -4` an unrotated
    // glyph of the same size gets.
    assert!(
        content.contains("0 -4 -4 0 20 30 Tm"),
        "a quarter-turned glyph should carry a rotated text matrix, got: {content}"
    );
}

/// Extracts the one uncompressed content stream of a single-page document.
fn content_stream(pdf: &[u8]) -> String {
    let text = String::from_utf8_lossy(pdf).into_owned();
    // The leading newline keeps the search from matching inside `endstream`.
    let start = text
        .rfind("\nstream\n")
        .expect("the page should have a content stream")
        + 8;
    let end = text[start..]
        .find("\nendstream")
        .expect("the stream should be terminated")
        + start;
    text[start..end].to_owned()
}

#[test]
fn the_music_font_is_cff_flavoured() {
    let Some(font) = bravura() else { return };
    assert_eq!(
        &font.data()[..4],
        b"OTTO",
        "Bravura should be a CFF-flavoured OpenType font"
    );
}

#[test]
fn a_missing_glyph_is_reported() {
    let Some(font) = bravura() else { return };
    let mut list = DrawList::new();
    let smufl = list.font(FontSpec {
        kind: FontKind::Smufl,
        family: font.family().to_owned(),
        style: Default::default(),
    });
    let mut page = Page::new(PageSize::A4, STAFF_SPACE_MM);
    page.push(DrawItem::Glyph(Glyph {
        ink: Ink::Black,
        font: smufl,
        // Deep in a private use area Bravura does not populate.
        codepoint: '\u{F8FF}',
        origin: Point::new(1.0, 1.0),
        scale: 1.0,
        rotation: 0,
    }));
    list.pages.push(page);

    let mut fonts = FontLibrary::new();
    fonts.insert(font);
    assert!(matches!(
        otofu_render_pdf::render(&list, &fonts),
        Err(otofu_render_pdf::PdfError::MissingGlyph { .. })
    ));
}

#[test]
fn an_unknown_family_is_reported() {
    let mut list = DrawList::new();
    let smufl = list.font(FontSpec {
        kind: FontKind::Smufl,
        family: "Nonexistent".into(),
        style: Default::default(),
    });
    let mut page = Page::new(PageSize::A4, STAFF_SPACE_MM);
    page.push(DrawItem::Glyph(Glyph {
        ink: Ink::Black,
        font: smufl,
        codepoint: '\u{E050}',
        origin: Point::new(1.0, 1.0),
        scale: 1.0,
        rotation: 0,
    }));
    list.pages.push(page);

    assert!(matches!(
        otofu_render_pdf::render(&list, &FontLibrary::new()),
        Err(otofu_render_pdf::PdfError::MissingFont(_))
    ));
}

#[test]
fn each_draw_list_page_becomes_a_pdf_page() {
    let Some(font) = bravura() else { return };
    let mut list = sample_list(&font);
    let second = list.pages[0].clone();
    list.pages.push(second);

    let mut fonts = FontLibrary::new();
    fonts.insert(font);
    let pdf = otofu_render_pdf::render(&list, &fonts).expect("rendering should succeed");

    let text = String::from_utf8_lossy(&pdf);
    assert!(
        text.contains("/Count 2"),
        "the page tree should hold both pages"
    );
    assert_eq!(
        text.matches(
            "/Type /Page
"
        )
        .count(),
        2,
        "each draw list page should become one PDF page"
    );
    // The font is embedded once for the whole document, not once per page.
    assert_eq!(text.matches("/FontFile3").count(), 1);
}

/// The staff-space size the text tests set their runs in.
const TEXT_SIZE: f32 = 4.0;
/// A run whose Helvetica advance is exactly 2.224 em, so that the alignment
/// shift can be checked against a number that is not itself measured.
const MEASURED_RUN: &str = "0000";
const MEASURED_RUN_EM: f32 = 2.224;

/// A one-page list holding a single text run at `(30, 20)`.
fn text_list(content: &str, align: TextAlign) -> DrawList {
    let mut list = DrawList::new();
    let font = list.font(FontSpec {
        kind: FontKind::Text,
        family: "serif".into(),
        style: Default::default(),
    });
    let mut page = Page::new(PageSize::A4, STAFF_SPACE_MM);
    page.push(DrawItem::Text(Text {
        ink: Ink::Black,
        font,
        content: content.to_owned(),
        origin: Point::new(30.0, 20.0),
        size: TEXT_SIZE,
        align,
    }));
    list.pages.push(page);
    list
}

/// The `e` operand of the one `Tm` in a content stream, i.e. where the run's
/// baseline starts once alignment has been applied.
fn text_matrix_x(content: &str) -> f32 {
    let end = content
        .find(" Tm")
        .expect("the run should set a text matrix");
    let operands: Vec<&str> = content[..end].split_whitespace().rev().take(6).collect();
    // Reversed, so `f` comes first and `e` second.
    operands[1].parse().expect("`e` should be a number")
}

#[test]
fn a_text_run_is_shown_in_the_standard_font() {
    let list = text_list("Andante", TextAlign::Start);
    let pdf = otofu_render_pdf::render(&list, &FontLibrary::new()).expect("rendering should work");
    let content = content_stream(&pdf);

    assert!(
        content.contains("/S0 1 Tf"),
        "the run should select the standard font, got: {content}"
    );
    // The size rides in the text matrix, whose negative `d` cancels the page
    // transform and keeps the run upright.
    assert!(
        content.contains("4 0 0 -4 30 20 Tm"),
        "the run should be placed by its own text matrix, got: {content}"
    );
    assert!(
        content.contains("(Andante) Tj"),
        "the run should be shown as a literal string, got: {content}"
    );
    assert!(
        content.contains("BT") && content.contains("ET"),
        "the run should sit in a text object, got: {content}"
    );
}

/// A library whose text font is Bravura.
///
/// Any real OpenType file exercises the embedding path; using the one asset
/// this repository can be sure of keeps the test from needing a second
/// download. Its "text" is therefore SMuFL characters, which is unusual but
/// changes nothing about how a run is set.
fn text_library(font: SmuflFont) -> Option<FontLibrary> {
    let dir = otofu_font::assets_dir()?;
    let text = otofu_font::TextFont::load(&dir.join("Bravura.otf")).ok()?;
    let mut fonts = FontLibrary::new();
    fonts.insert(font);
    fonts.insert_text(text);
    Some(fonts)
}

#[test]
fn a_supplied_text_font_is_embedded_and_shown() {
    let Some(font) = bravura() else { return };
    let Some(fonts) = text_library(font) else {
        return;
    };
    let list = text_list("\u{E050}\u{E0A4}", TextAlign::Start);
    let pdf = otofu_render_pdf::render(&list, &fonts).expect("rendering should work");
    let text = String::from_utf8_lossy(&pdf);

    assert!(
        !text.contains("/BaseFont /Helvetica"),
        "a supplied font should replace the standard one"
    );
    assert!(
        text.contains("/FontFile3"),
        "a CFF text font is embedded as its bare outline table"
    );
    assert!(
        text.contains("/ToUnicode"),
        "text has to stay searchable and copyable"
    );
    let resources = text
        .split_once("/Font <<")
        .map(|(_, rest)| rest.split_once(">>").map_or(rest, |(dict, _)| dict))
        .expect("the page should carry a font resource dictionary");
    assert!(
        resources.contains("/T0 "),
        "the page should name the embedded text font, got: {resources}"
    );

    let content = content_stream(&pdf);
    assert!(
        content.contains("/T0 1 Tf"),
        "the run should select the embedded font, got: {content}"
    );
}

/// A library whose text font is a real one with ligatures and kerning.
fn serif_library(font: SmuflFont) -> Option<FontLibrary> {
    let dir = otofu_font::assets_dir()?;
    let text = otofu_font::TextFont::load(&dir.join("SourceSerif4-Regular.otf")).ok()?;
    let mut fonts = FontLibrary::new();
    fonts.insert(font);
    fonts.insert_text(text);
    Some(fonts)
}

#[test]
fn a_kerned_pair_is_written_out_as_an_adjustment() {
    let Some(font) = bravura() else { return };
    let Some(fonts) = serif_library(font) else {
        eprintln!("skipping: no text font found; run scripts/fetch-assets.sh");
        return;
    };
    // A viewer moves the pen by the width the font records, so the only way a
    // kerned pair comes out kerned is if the difference is written down.
    let kerned = content_stream(
        &otofu_render_pdf::render(&text_list("AV", TextAlign::Start), &fonts)
            .expect("rendering should work"),
    );
    assert!(
        kerned.contains(" TJ"),
        "a kerned run should be shown with individual positioning, got: {kerned}"
    );
    let adjustments: Vec<&str> = kerned
        .split_once('[')
        .and_then(|(_, rest)| rest.split_once(']'))
        .map(|(items, _)| items.split_whitespace().collect())
        .expect("the run should carry a positioned items array");
    assert!(
        adjustments
            .iter()
            .any(|item| item.parse::<f32>().is_ok_and(|n| n > 0.0)),
        "the pair should be closed up, got: {adjustments:?}"
    );
}

#[test]
fn a_ligature_still_spells_the_letters_it_replaced() {
    let Some(font) = bravura() else { return };
    let Some(fonts) = serif_library(font) else {
        return;
    };
    let pdf = otofu_render_pdf::render(&text_list("fi", TextAlign::Start), &fonts)
        .expect("rendering should work");
    let text = String::from_utf8_lossy(&pdf);
    let map = text
        .split_once("beginbfchar")
        .and_then(|(_, rest)| rest.split_once("endbfchar"))
        .map(|(entries, _)| entries.to_owned())
        .expect("the font should carry a ToUnicode map");
    // One glyph, spelling both letters: f is U+0066 and i is U+0069.
    assert!(
        map.contains("<00660069>"),
        "the ligature should spell both letters, got: {map}"
    );
}

#[test]
fn an_aligned_run_is_measured_in_the_font_it_is_set_in() {
    let Some(font) = bravura() else { return };
    let Some(fonts) = text_library(font) else {
        return;
    };
    let start = text_matrix_x(&content_stream(
        &otofu_render_pdf::render(&text_list("\u{E050}", TextAlign::Start), &fonts)
            .expect("rendering should work"),
    ));
    let end = text_matrix_x(&content_stream(
        &otofu_render_pdf::render(&text_list("\u{E050}", TextAlign::End), &fonts)
            .expect("rendering should work"),
    ));
    assert!(
        end < start,
        "an end-aligned run should start further left, got {end} against {start}"
    );
}

#[test]
fn the_standard_font_is_a_page_resource() {
    let list = text_list("Andante", TextAlign::Start);
    let pdf = otofu_render_pdf::render(&list, &FontLibrary::new()).expect("rendering should work");
    let text = String::from_utf8_lossy(&pdf);

    assert!(text.contains("/Subtype /Type1"));
    assert!(text.contains("/BaseFont /Helvetica"));
    assert!(text.contains("/Encoding /WinAnsiEncoding"));
    let resources = text
        .split_once("/Font <<")
        .map(|(_, rest)| rest.split_once(">>").map_or(rest, |(dict, _)| dict))
        .expect("the page should carry a font resource dictionary");
    assert!(
        resources.contains("/S0 "),
        "the page should name the standard font, got: {resources}"
    );
    assert!(
        !text.contains("/FontFile"),
        "a standard font is never embedded"
    );
}

#[test]
fn a_document_without_text_carries_no_standard_font() {
    let Some(font) = bravura() else { return };
    let list = sample_list(&font);
    let mut fonts = FontLibrary::new();
    fonts.insert(font);

    let pdf = otofu_render_pdf::render(&list, &fonts).expect("rendering should work");
    let text = String::from_utf8_lossy(&pdf);
    assert!(
        !text.contains("/Helvetica"),
        "the standard font should only appear when something is set in it"
    );
}

#[test]
fn alignment_shifts_the_run_against_its_origin() {
    let render = |align| {
        let list = text_list(MEASURED_RUN, align);
        let pdf =
            otofu_render_pdf::render(&list, &FontLibrary::new()).expect("rendering should work");
        text_matrix_x(&content_stream(&pdf))
    };

    let advance = TEXT_SIZE * MEASURED_RUN_EM;
    assert!((render(TextAlign::Start) - 30.0).abs() < 1e-3);
    assert!((render(TextAlign::Center) - (30.0 - advance / 2.0)).abs() < 1e-3);
    assert!((render(TextAlign::End) - (30.0 - advance)).abs() < 1e-3);
}

#[test]
fn a_character_outside_winansi_is_substituted() {
    let list = text_list("Title \u{266A}", TextAlign::Start);
    let pdf = otofu_render_pdf::render(&list, &FontLibrary::new())
        .expect("an exotic character should not fail the render");
    let content = content_stream(&pdf);
    assert!(
        content.contains("(Title ?) Tj"),
        "the eighth note should have become a question mark, got: {content}"
    );
}

#[test]
fn a_backslash_is_escaped_in_the_shown_string() {
    let list = text_list(r"a\b", TextAlign::Start);
    let pdf = otofu_render_pdf::render(&list, &FontLibrary::new()).expect("rendering should work");
    let content = content_stream(&pdf);
    assert!(
        content.contains(r"(a\\b) Tj"),
        "the backslash should be escaped, got: {content}"
    );
}

#[test]
fn a_centred_title_over_a_staff_can_be_rasterised() {
    let mut list = DrawList::new();
    let font = list.font(FontSpec {
        kind: FontKind::Text,
        family: "serif".into(),
        style: Default::default(),
    });
    let mut page = Page::new(PageSize::A4, STAFF_SPACE_MM);
    for line in 0..5 {
        page.push(DrawItem::Line(Line {
            ink: Ink::Black,
            from: Point::new(STAFF_LEFT, STAFF_TOP + line as f32),
            to: Point::new(STAFF_RIGHT, STAFF_TOP + line as f32),
            thickness: 0.13,
            cap: LineCap::Butt,
        }));
    }
    page.push(DrawItem::Text(Text {
        ink: Ink::Black,
        font,
        content: "Otofu Sample Title".into(),
        origin: Point::new((STAFF_LEFT + STAFF_RIGHT) / 2.0, STAFF_TOP - 6.0),
        size: 5.0,
        align: TextAlign::Center,
    }));
    list.pages.push(page);

    let pdf = otofu_render_pdf::render(&list, &FontLibrary::new()).expect("rendering should work");
    let path = std::env::temp_dir().join("otofu-render-pdf-title.pdf");
    std::fs::write(&path, &pdf).expect("the sample PDF should be writable");
    eprintln!("wrote {}", path.display());
}

/// A page whose lines are drawn in three inks in a row, so the stream has to
/// say when each begins.
fn inked_list() -> DrawList {
    let mut list = DrawList::new();
    let mut page = Page::new(PageSize::A4, STAFF_SPACE_MM);
    for (index, ink) in [Ink::Black, Ink::Rgb { r: 255, g: 0, b: 0 }, Ink::Black]
        .into_iter()
        .enumerate()
    {
        page.push(DrawItem::Line(Line {
            ink,
            from: Point::new(STAFF_LEFT, STAFF_TOP + index as f32),
            to: Point::new(STAFF_RIGHT, STAFF_TOP + index as f32),
            thickness: 0.13,
            cap: LineCap::Butt,
        }));
    }
    list.pages.push(page);
    list
}

#[test]
fn ink_is_set_where_it_changes_and_nowhere_else() {
    let pdf = otofu_render_pdf::render_with(
        &inked_list(),
        &FontLibrary::new(),
        PdfOptions {
            colours: Colours::ForScreen,
            ..PdfOptions::default()
        },
    )
    .expect("rendering should work");
    let content = content_stream(&pdf);

    assert!(
        content.contains("1 0 0 rg") && content.contains("1 0 0 RG"),
        "the red line should set a fill and a stroke colour, got: {content}"
    );
    // Twice: once before the first line, once going back to black after the
    // red one. The third line is black already and asks for nothing.
    assert_eq!(
        content.matches("0 g").count(),
        2,
        "black should be set exactly where it changes, got: {content}"
    );
}

#[test]
fn a_page_drawn_all_in_black_says_so_once() {
    let Some(font) = bravura() else { return };
    let mut fonts = FontLibrary::new();
    let list = sample_list(&font);
    fonts.insert(font);
    let pdf = otofu_render_pdf::render(&list, &fonts).expect("rendering should succeed");
    let content = content_stream(&pdf);
    assert_eq!(
        content.matches("0 0 0 1 k").count(),
        1,
        "an ordinary page should set its ink once, got: {content}"
    );
}

#[test]
fn a_page_for_print_puts_black_on_the_black_plate_alone() {
    let pdf = otofu_render_pdf::render(&inked_list(), &FontLibrary::new())
        .expect("rendering should work");
    let content = content_stream(&pdf);

    // What the reference writes, and what stops a printer mixing black out of
    // all four plates.
    assert!(
        content.contains("0 0 0 1 k") && content.contains("0 0 0 1 K"),
        "black should be the black plate alone, got: {content}"
    );
    // Red has no cyan in it and takes the other two in full.
    assert!(
        content.contains("0 1 1 0 k"),
        "red should separate into magenta and yellow, got: {content}"
    );
    // The paper is white in the same colours as everything on it.
    assert!(
        content.contains("0 0 0 0 k"),
        "the page should be laid on white paper, got: {content}"
    );
    assert!(
        !content.contains(
            " g
"
        ) && !content.contains(
            " rg
"
        ),
        "nothing on a page for print should be grey or RGB, got: {content}"
    );
}

/// The four numbers of a named box, as the page dictionary records them.
fn box_of(pdf: &[u8], name: &str) -> Vec<f32> {
    let text = String::from_utf8_lossy(pdf);
    let at = text
        .find(&format!("/{name} ["))
        .unwrap_or_else(|| panic!("the page should declare a /{name}"));
    let open = text[at..].find('[').expect("an open bracket") + at + 1;
    let close = text[open..].find(']').expect("a close bracket") + open;
    text[open..close]
        .split_whitespace()
        .map(|value| value.parse().expect("a number"))
        .collect()
}

#[test]
fn a_page_with_no_bleed_is_the_size_of_its_paper() {
    let pdf = otofu_render_pdf::render(&inked_list(), &FontLibrary::new())
        .expect("rendering should work");
    let media = box_of(&pdf, "MediaBox");
    let a4 = [
        PageSize::A4.width_mm / 25.4 * 72.0,
        PageSize::A4.height_mm / 25.4 * 72.0,
    ];
    assert!(
        (media[2] - a4[0]).abs() < 0.01 && (media[3] - a4[1]).abs() < 0.01,
        "{media:?}"
    );
}

#[test]
fn a_bleed_grows_the_sheet_and_says_where_to_cut() {
    let bleed_mm = 3.0;
    let pdf = otofu_render_pdf::render_with(
        &inked_list(),
        &FontLibrary::new(),
        PdfOptions {
            bleed_mm,
            ..PdfOptions::default()
        },
    )
    .expect("rendering should work");

    let bleed_pt = bleed_mm / 25.4 * 72.0;
    let media = box_of(&pdf, "MediaBox");
    let trim = box_of(&pdf, "TrimBox");
    // The sheet grew by the bleed on each side, and the cut is the page that
    // was asked for, sitting in the middle of it.
    assert!((trim[0] - bleed_pt).abs() < 0.01, "{trim:?}");
    assert!(
        (media[2] - trim[2] - bleed_pt).abs() < 0.01,
        "{media:?} {trim:?}"
    );
    assert!(
        (trim[2] - trim[0] - PageSize::A4.width_mm / 25.4 * 72.0).abs() < 0.01,
        "the trimmed page should still be A4: {trim:?}"
    );

    // And the music moved with it: the page transform puts the top-left corner
    // of the engraved page on the corner of the cut, not on the corner of the
    // sheet, or every page would be printed a bleed's width off.
    let content = content_stream(&pdf);
    let at = content.find(" cm").expect("the page should be transformed");
    let operands: Vec<f32> = content[..at]
        .split_whitespace()
        .rev()
        .take(6)
        .map(|value| value.parse().expect("a number"))
        .collect();
    // Reversed, so `f` comes first and `e` second.
    assert!(
        (operands[1] - trim[0]).abs() < 0.01,
        "{operands:?} {trim:?}"
    );
    assert!(
        (operands[0] - trim[3]).abs() < 0.01,
        "{operands:?} {trim:?}"
    );
}

#[test]
fn crop_marks_are_drawn_in_registration_outside_the_bleed() {
    let pdf = otofu_render_pdf::render_with(
        &inked_list(),
        &FontLibrary::new(),
        PdfOptions {
            bleed_mm: 3.0,
            crop_marks: true,
            ..PdfOptions::default()
        },
    )
    .expect("rendering should work");
    let content = content_stream(&pdf);

    // Every plate at once, so the mark survives the separation.
    assert!(
        content.contains("1 1 1 1 K"),
        "crop marks should be in registration colour, got: {content}"
    );
    // Eight of them, two at each corner, drawn as one stroked figure before
    // anything on the page itself.
    let from = content
        .find("1 1 1 1 K")
        .expect("the marks should set their colour first");
    let to = from
        + content[from..]
            .find("\nS\n")
            .expect("the marks should be stroked");
    assert_eq!(
        content[from..to].matches(" m\n").count(),
        8,
        "got: {content}"
    );

    // And the sheet grew by the bleed plus the room the marks need.
    let media = box_of(&pdf, "MediaBox");
    let trim = box_of(&pdf, "TrimBox");
    assert!(
        trim[0] > 3.0 / 25.4 * 72.0,
        "the marks need room beyond the bleed: {trim:?} in {media:?}"
    );
}

/// The Source Serif 4 faces, with the Overused Grotesk ones behind them when
/// `with_grotesk` is set.
fn serif_then_grotesk(with_grotesk: bool) -> Option<FontLibrary> {
    let dir = otofu_font::assets_dir()?;
    let mut names = vec![
        "SourceSerif4-Regular.otf",
        "SourceSerif4-It.otf",
        "SourceSerif4-Bold.otf",
        "SourceSerif4-BoldIt.otf",
    ];
    if with_grotesk {
        names.extend(["OverusedGrotesk-Roman.otf", "OverusedGrotesk-Italic.otf"]);
    }
    let mut fonts = FontLibrary::new();
    for name in names {
        fonts.insert_text(otofu_font::TextFont::load(&dir.join(name)).ok()?);
    }
    Some(fonts)
}

fn grotesk_regular() -> Option<otofu_font::TextFont> {
    otofu_font::TextFont::load(&otofu_font::assets_dir()?.join("OverusedGrotesk-Roman.otf")).ok()
}

/// The form a family name takes in a `/BaseFont`.
fn base_font_name(family: &str) -> String {
    family
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// A one-page list whose text font names `family`.
fn text_list_in(family: &str, content: &str) -> DrawList {
    let mut list = DrawList::new();
    let font = list.font(FontSpec {
        kind: FontKind::Text,
        family: family.into(),
        style: Default::default(),
    });
    let mut page = Page::new(PageSize::A4, STAFF_SPACE_MM);
    page.push(DrawItem::Text(Text {
        ink: Ink::Black,
        font,
        content: content.to_owned(),
        origin: Point::new(30.0, 20.0),
        size: TEXT_SIZE,
        align: TextAlign::Start,
    }));
    list.pages.push(page);
    list
}

/// The `a` operand of the first `Tm`: the size a run is set at.
fn text_matrix_size(content: &str) -> f32 {
    let end = content
        .find(" Tm")
        .expect("the run should set a text matrix");
    let operands: Vec<&str> = content[..end].split_whitespace().rev().take(6).collect();
    // Reversed, so `a` comes last.
    operands[5].parse().expect("`a` should be a number")
}

#[test]
fn a_run_naming_a_held_family_is_set_in_it() {
    let (Some(fonts), Some(grotesk)) = (serif_then_grotesk(true), grotesk_regular()) else {
        eprintln!("skipping: no text fonts found; run scripts/fetch-assets.sh");
        return;
    };
    let pdf = otofu_render_pdf::render(&text_list_in(grotesk.family(), "Ave Maria"), &fonts)
        .expect("rendering should work");

    let name = base_font_name(grotesk.family());
    let text = String::from_utf8_lossy(&pdf);
    assert!(
        text.contains(&format!("+{name}")),
        "the run should embed the named family, wanted {name}"
    );
    let serif = base_font_name(fonts.text()[0].family());
    assert!(
        !text.contains(&format!("+{serif}")),
        "the stack's own face should not be needed for a run the named family covers"
    );

    let size = text_matrix_size(&content_stream(&pdf));
    let want = TEXT_SIZE / grotesk.cap_height();
    assert!(
        (size - want).abs() < 1e-3,
        "the size should follow the named family's capitals, got {size} for {want}"
    );
}

#[test]
fn a_run_naming_serif_is_set_in_the_stack() {
    let (Some(with), Some(without), Some(grotesk)) = (
        serif_then_grotesk(true),
        serif_then_grotesk(false),
        grotesk_regular(),
    ) else {
        eprintln!("skipping: no text fonts found; run scripts/fetch-assets.sh");
        return;
    };
    let list = text_list_in("serif", "Ave Maria");
    let pdf = otofu_render_pdf::render(&list, &with).expect("rendering should work");

    assert!(
        !String::from_utf8_lossy(&pdf).contains(&format!("+{}", base_font_name(grotesk.family()))),
        "a generic family should embed no face of the named one"
    );
    assert_eq!(
        pdf,
        otofu_render_pdf::render(&list, &without).expect("rendering should work"),
        "a family nothing answers to should set the run as the stack does"
    );
}

/// The text font lacks SMuFL's quarter note, which the music font sets beside
/// it as a second embedded face that still spells the character.
#[test]
fn a_music_character_in_text_is_embedded_from_the_music_font() {
    let Some(font) = bravura() else { return };
    let Some(fonts) = serif_library(font) else {
        return;
    };
    let pdf = otofu_render_pdf::render(&text_list("a\u{E1D5}", TextAlign::Start), &fonts)
        .expect("rendering should work");
    let content = content_stream(&pdf);
    assert!(
        content.contains("/T0 1 Tf") && content.contains("/T1 1 Tf"),
        "the run should change to the music font, got: {content}"
    );
    let text = String::from_utf8_lossy(&pdf);
    assert!(
        text.contains("<E1D5>"),
        "text has to stay searchable and copyable"
    );
}
