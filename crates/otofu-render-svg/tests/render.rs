//! What the SVG backend puts on the page, for the parts a reader can check
//! without a font.

use otofu_drawlist::{
    DrawItem, DrawList, FontKind, FontSpec, Glyph, Ink, Line, LineCap, Page, PageSize, Paint, Path,
    PathCommand, Point, Text, TextAlign,
};
use otofu_font::FontLibrary;

const STAFF_SPACE_MM: f32 = 1.75;

fn one_page(items: Vec<DrawItem>) -> DrawList {
    let mut list = DrawList::new();
    let mut page = Page::new(PageSize::A4, STAFF_SPACE_MM);
    for item in items {
        page.push(item);
    }
    list.pages.push(page);
    list
}

fn line(ink: Ink) -> DrawItem {
    DrawItem::Line(Line {
        ink,
        from: Point::new(10.0, 20.0),
        to: Point::new(60.0, 20.0),
        thickness: 0.13,
        cap: LineCap::Butt,
    })
}

fn blob(ink: Ink) -> DrawItem {
    let mut path = Path::default();
    path.commands
        .push(PathCommand::MoveTo(Point::new(0.0, 0.0)));
    path.commands
        .push(PathCommand::LineTo(Point::new(1.0, 0.0)));
    path.commands
        .push(PathCommand::LineTo(Point::new(1.0, 1.0)));
    path.commands.push(PathCommand::Close);
    DrawItem::Path {
        ink,
        path,
        paint: Paint::Fill,
    }
}

fn rendered(items: Vec<DrawItem>) -> String {
    otofu_render_svg::render(&one_page(items), &FontLibrary::new())
        .expect("rendering should work")
        .remove(0)
}

#[test]
fn a_stroke_names_the_ink_it_is_drawn_in() {
    let svg = rendered(vec![line(Ink::Black)]);
    assert!(
        svg.contains("stroke=\"#000000\""),
        "a black line should still name its stroke: {svg}"
    );
    let svg = rendered(vec![line(Ink::Rgb { r: 255, g: 0, b: 0 })]);
    assert!(
        svg.contains("stroke=\"#ff0000\""),
        "a red line should be red: {svg}"
    );
}

#[test]
fn a_fill_names_its_ink_only_where_it_is_not_the_default() {
    // Black is what a viewer fills with when nothing says otherwise, so a page
    // of black music stays as plain in the file as it is on paper. The page's
    // own white ground names a colour, so only the path itself is read.
    let svg = rendered(vec![blob(Ink::Black)]);
    let path = svg
        .lines()
        .find(|line| line.starts_with("<path"))
        .unwrap_or_else(|| panic!("no path was drawn: {svg}"));
    assert!(
        !path.contains("fill="),
        "a black fill should name no colour: {path}"
    );
    let svg = rendered(vec![blob(Ink::Rgb { r: 0, g: 128, b: 0 })]);
    assert!(
        svg.contains("fill=\"#008000\""),
        "a green fill should be green: {svg}"
    );
}

/// A library whose text font is Bravura.
///
/// Any real OpenType file exercises the outlining path, and it is the one
/// asset this repository can be sure of. Its "text" is therefore SMuFL
/// characters, which is unusual and changes nothing about how a run is set.
fn text_library() -> Option<FontLibrary> {
    let dir = otofu_font::assets_dir()?;
    let text = otofu_font::TextFont::load(&dir.join("Bravura.otf")).ok()?;
    let mut fonts = FontLibrary::new();
    fonts.insert_text(text);
    Some(fonts)
}

/// A page holding one run of text.
fn page_of(content: &str, align: TextAlign) -> DrawList {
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
        content: content.into(),
        origin: Point::new(30.0, 20.0),
        size: 1.7,
        align,
    }));
    list.pages.push(page);
    list
}

/// Two of the same SMuFL character, which the one asset here can set.
const TWICE: &str = "\u{E050}\u{E050}";

#[test]
fn a_run_is_drawn_as_shapes_where_the_font_is_there_to_trace() {
    let Some(fonts) = text_library() else {
        eprintln!("skipping: no font assets; run scripts/fetch-assets.sh");
        return;
    };
    let svg = otofu_render_svg::render(&page_of(TWICE, TextAlign::Start), &fonts)
        .expect("rendering should work")
        .remove(0);

    assert!(
        !svg.contains("<text"),
        "a run with a font behind it should not be left to the viewer: {svg}"
    );
    // The same character twice: one outline in the defs, referred to twice,
    // and each reference spelled both ways.
    assert_eq!(svg.matches("<path id=\"t0-").count(), 1, "{svg}");
    assert_eq!(svg.matches("href=\"#t0-").count(), 4, "{svg}");
}

#[test]
fn a_run_with_no_font_behind_it_names_one_for_the_viewer() {
    let svg = otofu_render_svg::render(&page_of("Andante", TextAlign::Start), &FontLibrary::new())
        .expect("rendering should work")
        .remove(0);
    assert!(svg.contains("<text"), "{svg}");
    assert!(svg.contains("Andante"), "{svg}");
}

/// A quarter turn stands a glyph drawn to run horizontally, such as Bravura's
/// `wiggleArpeggiatoUp` wiggle segment, upright instead.
#[test]
fn a_turned_glyph_carries_a_rotate_transform() {
    let Some(dir) = otofu_font::assets_dir() else {
        eprintln!("skipping: no font assets found; run scripts/fetch-assets.sh");
        return;
    };
    let font =
        otofu_font::SmuflFont::load_bravura(&dir).expect("Bravura should load from the assets");

    let family = font.family().to_owned();
    let codepoint = font
        .codepoint("wiggleArpeggiatoUp")
        .expect("wiggleArpeggiatoUp is a SMuFL glyph");

    let mut list = DrawList::new();
    let smufl = list.font(FontSpec {
        kind: FontKind::Smufl,
        family,
        style: Default::default(),
    });
    let glyph_at = |rotation| {
        DrawItem::Glyph(Glyph {
            ink: Ink::Black,
            font: smufl,
            codepoint,
            origin: Point::new(10.0, 20.0),
            scale: 1.0,
            rotation,
        })
    };
    // Turned and plain in the same page, so both are checked against exactly
    // the same font and font id.
    let mut page = Page::new(PageSize::A4, STAFF_SPACE_MM);
    page.push(glyph_at(1));
    page.push(glyph_at(0));
    list.pages.push(page);

    let mut fonts = FontLibrary::new();
    fonts.insert(font);

    let svg = otofu_render_svg::render(&list, &fonts)
        .expect("rendering should work")
        .remove(0);
    assert!(
        svg.contains("rotate(-90.0000)"),
        "a counter-clockwise quarter turn should carry a -90 degree SVG rotate: {svg}"
    );
    // The unrotated glyph is left exactly as it was before rotation existed:
    // no bystanding `rotate(0...)` clutters its transform. Both glyphs share
    // one outline, so this only holds if no rotation ever names one.
    assert_eq!(svg.matches("rotate(").count(), 1, "{svg}");
}

#[test]
fn an_aligned_run_is_measured_in_the_font_it_is_set_in() {
    let Some(fonts) = text_library() else { return };
    let placed = |align: TextAlign| -> Vec<f32> {
        let svg = otofu_render_svg::render(&page_of(TWICE, align), &fonts)
            .expect("rendering should work")
            .remove(0);
        svg.match_indices("translate(")
            .map(|(at, marker)| {
                svg[at + marker.len()..]
                    .split(' ')
                    .next()
                    .expect("an x")
                    .parse()
                    .expect("a number")
            })
            .collect()
    };
    let first = |align: TextAlign| placed(align)[0];
    let start = first(TextAlign::Start);
    let centre = first(TextAlign::Center);
    let end = first(TextAlign::End);
    assert!(
        start > centre && centre > end,
        "aligning should move the run left: {start} {centre} {end}"
    );
    // Centred sits exactly half way between the two, whatever the run measures.
    assert!((start - centre - (centre - end)).abs() < 0.01);

    // And the pen moves by what the font says, not by some multiple of it: two
    // of the same character stand one advance apart, and aligning to the end
    // moves the run back by the two of them together.
    let glyphs = placed(TextAlign::Start);
    assert_eq!(glyphs.len(), 2, "both characters should be drawn");
    assert!(
        (glyphs[1] - glyphs[0] - (start - end) / 2.0).abs() < 0.01,
        "one advance apart: {glyphs:?} against a run of {}",
        start - end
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

/// A page holding one run of text whose font names `family`.
fn page_in(family: &str, content: &str) -> DrawList {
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
        content: content.into(),
        origin: Point::new(30.0, 20.0),
        size: 1.7,
        align: TextAlign::Start,
    }));
    list.pages.push(page);
    list
}

/// The index in `text()` of the font each `<use>` traces.
fn traced_fonts(svg: &str) -> Vec<usize> {
    svg.match_indices("<use xlink:href=\"#t")
        .map(|(at, marker)| {
            svg[at + marker.len()..]
                .split('-')
                .next()
                .expect("a font index")
                .parse()
                .expect("a number")
        })
        .collect()
}

/// The factor every `scale(..)` in `svg` carries, which must be one number.
fn scale_of(svg: &str) -> f32 {
    let scales: Vec<f32> = svg
        .match_indices("scale(")
        .map(|(at, marker)| {
            svg[at + marker.len()..]
                .split(')')
                .next()
                .expect("a factor")
                .parse()
                .expect("a number")
        })
        .collect();
    assert!(!scales.is_empty(), "the run should be traced: {svg}");
    assert!(
        scales.iter().all(|scale| (scale - scales[0]).abs() < 1e-3),
        "one run should be set at one size: {scales:?}"
    );
    scales[0]
}

#[test]
fn a_run_naming_a_held_family_is_traced_from_it() {
    let (Some(fonts), Some(dir)) = (serif_then_grotesk(true), otofu_font::assets_dir()) else {
        eprintln!("skipping: no font assets; run scripts/fetch-assets.sh");
        return;
    };
    let grotesk = otofu_font::TextFont::load(&dir.join("OverusedGrotesk-Roman.otf"))
        .expect("the Grotesk face should load");
    let svg = otofu_render_svg::render(&page_in(grotesk.family(), "Ave Maria"), &fonts)
        .expect("rendering should work")
        .remove(0);

    let held: Vec<usize> = fonts
        .text()
        .iter()
        .enumerate()
        .filter(|(_, font)| font.answers_to(grotesk.family()))
        .map(|(index, _)| index)
        .collect();
    let traced = traced_fonts(&svg);
    assert!(!traced.is_empty(), "the run should be traced: {svg}");
    assert!(
        traced.iter().all(|index| held.contains(index)),
        "every glyph should come from the named family, got {traced:?} against {held:?}"
    );
    assert!(
        (scale_of(&svg) - 1.7 / grotesk.cap_height()).abs() < 1e-3,
        "the size should follow the named family's capitals: {svg}"
    );
}

#[test]
fn a_run_naming_serif_is_traced_from_the_stack() {
    let (Some(with), Some(without)) = (serif_then_grotesk(true), serif_then_grotesk(false)) else {
        eprintln!("skipping: no font assets; run scripts/fetch-assets.sh");
        return;
    };
    let list = page_in("serif", "Ave Maria");
    let render = |fonts: &FontLibrary| {
        otofu_render_svg::render(&list, fonts)
            .expect("rendering should work")
            .remove(0)
    };
    assert_eq!(render(&with), render(&without));
}

#[test]
fn a_music_character_in_text_is_traced_from_the_music_font() {
    let Some(dir) = otofu_font::assets_dir() else {
        return;
    };
    let Ok(serif) = otofu_font::TextFont::load(&dir.join("SourceSerif4-Regular.otf")) else {
        eprintln!("skipping: no text font; run scripts/fetch-assets.sh");
        return;
    };
    let bravura = otofu_font::SmuflFont::load_bravura(&dir).expect("assets hold Bravura");
    let note = bravura
        .glyph_id_for_codepoint('\u{E1D5}')
        .expect("a quarter note");
    let mut fonts = FontLibrary::new();
    fonts.insert_text(serif);
    fonts.insert(bravura);

    let mut list = one_page(Vec::new());
    let font = list.font(FontSpec {
        kind: FontKind::Text,
        family: "serif".into(),
        style: Default::default(),
    });
    list.pages[0].push(DrawItem::Text(Text {
        ink: Ink::Black,
        font,
        content: "a\u{E1D5}".into(),
        origin: Point::new(30.0, 20.0),
        size: 2.0,
        align: TextAlign::Start,
    }));
    let svg = otofu_render_svg::render(&list, &fonts)
        .expect("rendering should work")
        .remove(0);
    // Faces are counted from the text fonts, with the music font after them.
    let key = format!("<use xlink:href=\"#t1-{:04X}\"", note.0);
    assert!(svg.contains(&key), "{svg}");
}
