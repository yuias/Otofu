//! SVG output for an Otofu [`DrawList`].
//!
//! Music glyphs are emitted as filled outlines rather than `<text>` runs, so a
//! rendered page looks identical on machines that do not have the music font
//! installed. That also makes the output stable enough to use as golden images
//! in regression tests.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use otofu_drawlist::{
    DrawItem, DrawList, Glyph, Ink, Line, LineCap, Page, Paint, Path, PathCommand, Point, Text,
    TextAlign,
};
use otofu_font::{FontLibrary, TextRun};

#[derive(Debug, thiserror::Error)]
pub enum SvgError {
    #[error("the draw list refers to font #{0}, which it does not define")]
    UnknownFontId(usize),
    #[error("no font named {0} was supplied to the renderer")]
    MissingFont(String),
    #[error("{family} has no glyph for U+{codepoint:04X}", codepoint = *.codepoint as u32)]
    MissingGlyph { family: String, codepoint: char },
}

/// Renders every page, returning one standalone SVG document per page.
pub fn render(list: &DrawList, fonts: &FontLibrary) -> Result<Vec<String>, SvgError> {
    list.pages
        .iter()
        .map(|page| render_page(list, page, fonts))
        .collect()
}

/// Renders a single page to a standalone SVG document.
pub fn render_page(list: &DrawList, page: &Page, fonts: &FontLibrary) -> Result<String, SvgError> {
    let mut body = String::new();
    // Glyph outlines are shared through <defs>; the same notehead usually
    // appears many times on a page.
    let mut defs: BTreeMap<String, Path> = BTreeMap::new();

    for item in &page.items {
        match &item.draw {
            DrawItem::Glyph(glyph) => write_glyph(&mut body, &mut defs, list, glyph, fonts)?,
            DrawItem::Line(line) => write_line(&mut body, line),
            DrawItem::Path { ink, path, paint } => write_path(&mut body, *ink, path, *paint),
            DrawItem::Text(text) => write_text(&mut body, &mut defs, list, text, fonts)?,
        }
    }

    // The viewBox is in staff spaces while width/height are physical, so the
    // document carries the logical coordinate system without any pixel unit.
    let width_sp = page.size.width_mm / page.staff_space_mm;
    let height_sp = page.size.height_mm / page.staff_space_mm;

    let mut svg = String::new();
    svg.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" \
         xmlns:xlink=\"http://www.w3.org/1999/xlink\" version=\"1.1\" \
         width=\"{:.4}mm\" height=\"{:.4}mm\" viewBox=\"0 0 {:.4} {:.4}\">",
        page.size.width_mm, page.size.height_mm, width_sp, height_sp
    );
    let _ = writeln!(
        svg,
        "<rect width=\"{:.4}\" height=\"{:.4}\" fill=\"#ffffff\"/>",
        width_sp, height_sp
    );

    if !defs.is_empty() {
        svg.push_str("<defs>\n");
        for (id, path) in &defs {
            let _ = writeln!(svg, "<path id=\"{id}\" d=\"{}\"/>", path_data(path));
        }
        svg.push_str("</defs>\n");
    }

    svg.push_str(&body);
    svg.push_str("</svg>\n");
    Ok(svg)
}

fn write_glyph(
    body: &mut String,
    defs: &mut BTreeMap<String, Path>,
    list: &DrawList,
    glyph: &Glyph,
    fonts: &FontLibrary,
) -> Result<(), SvgError> {
    let family = &font_spec(list, glyph.font)?.family;
    let font = fonts
        .get(family)
        .ok_or_else(|| SvgError::MissingFont(family.clone()))?;
    let id = font
        .glyph_id_for_codepoint(glyph.codepoint)
        .ok_or_else(|| SvgError::MissingGlyph {
            family: family.clone(),
            codepoint: glyph.codepoint,
        })?;

    let key = format!("g{}-{:04X}", sanitize(family), glyph.codepoint as u32);
    defs.entry(key.clone())
        .or_insert_with(|| font.outline_of(id));

    let Point { x, y } = glyph.origin;
    let turns = glyph.rotation % 4;
    // Both spellings of the reference are written: `xlink:href` for SVG 1.1
    // consumers, plain `href` for SVG 2 ones.
    if turns == 0 && (glyph.scale - 1.0).abs() < f32::EPSILON {
        let _ = writeln!(
            body,
            "<use xlink:href=\"#{key}\" href=\"#{key}\" x=\"{x:.4}\" y=\"{y:.4}\"{}/>",
            paint_attr(glyph.ink)
        );
    } else if turns == 0 {
        let _ = writeln!(
            body,
            "<use xlink:href=\"#{key}\" href=\"#{key}\" \
             transform=\"translate({x:.4} {y:.4}) scale({:.4})\"{}/>",
            glyph.scale,
            paint_attr(glyph.ink)
        );
    } else {
        // SVG's `rotate` turns a positive angle clockwise in a `y`-down
        // system, the opposite of the drawlist's counter-clockwise
        // convention, hence the negation.
        let degrees = -90.0 * turns as f32;
        let _ = writeln!(
            body,
            "<use xlink:href=\"#{key}\" href=\"#{key}\" \
             transform=\"translate({x:.4} {y:.4}) rotate({degrees:.4}) scale({:.4})\"{}/>",
            glyph.scale,
            paint_attr(glyph.ink)
        );
    }
    Ok(())
}

/// A `fill` for something that would otherwise take the viewer's default,
/// which is the black most of a page is drawn in.
fn paint_attr(ink: Ink) -> String {
    if ink.is_black() {
        String::new()
    } else {
        format!(" fill=\"{}\"", hex(ink))
    }
}

/// A colour as SVG spells it.
fn hex(ink: Ink) -> String {
    let (r, g, b) = ink.channels();
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn write_line(body: &mut String, line: &Line) {
    let _ = writeln!(
        body,
        "<line x1=\"{:.4}\" y1=\"{:.4}\" x2=\"{:.4}\" y2=\"{:.4}\" \
         stroke=\"{}\" stroke-width=\"{:.4}\" stroke-linecap=\"{}\"/>",
        line.from.x,
        line.from.y,
        line.to.x,
        line.to.y,
        hex(line.ink),
        line.thickness,
        cap_name(line.cap)
    );
}

fn write_path(body: &mut String, ink: Ink, path: &Path, paint: Paint) {
    let data = path_data(path);
    match paint {
        // A filled path takes the viewer's default fill, which is black, so it
        // names one only where it is drawn in something else.
        Paint::Fill => {
            let _ = writeln!(body, "<path d=\"{data}\"{}/>", paint_attr(ink));
        }
        Paint::Stroke { width, cap } => {
            let _ = writeln!(
                body,
                "<path d=\"{data}\" fill=\"none\" stroke=\"{}\" \
                 stroke-width=\"{width:.4}\" stroke-linecap=\"{}\"/>",
                hex(ink),
                cap_name(cap)
            );
        }
    }
}

fn write_text(
    body: &mut String,
    defs: &mut BTreeMap<String, Path>,
    list: &DrawList,
    text: &Text,
    fonts: &FontLibrary,
) -> Result<(), SvgError> {
    let spec = font_spec(list, text.font)?;
    // `Text::size` is a cap-to-baseline height, and an em is what a font's
    // outlines and its `font-size` are both measured in, so the two differ by
    // however tall the font draws a capital. The whole run takes the first
    // font's of its order, or a line mixing scripts would step up and down
    // mid-word. A family the library holds goes first in that order; any other
    // name (the generic `serif`) leaves it as it is.
    let family = Some(spec.family.as_str());
    let size = match fonts.cap_height_in(family) {
        Some(cap_height) if cap_height > 0.0 => text.size / cap_height,
        _ => text.size,
    };
    if !fonts.text().is_empty() {
        return write_outlined_text(body, defs, text, fonts, family, spec.style, size);
    }
    write_named_text(body, text, fonts, spec, size)
}

/// Draws a run as shapes, which is how the music glyphs are already drawn.
///
/// The two backends then agree about text as well as about everything else: it
/// is laid out by the same shaping, in the same font, and a viewer without the
/// font still gets the page it was set in. What is given up is text a reader
/// can select or search, which a page of engraving is not read for.
fn write_outlined_text(
    body: &mut String,
    defs: &mut BTreeMap<String, Path>,
    text: &Text,
    fonts: &FontLibrary,
    family: Option<&str>,
    style: otofu_drawlist::FontStyle,
    size: f32,
) -> Result<(), SvgError> {
    let runs = fonts.plan_in(family, &text.content, style.italic, style.bold);
    let advance: f32 = runs.iter().map(TextRun::advance).sum::<f32>() * size;
    let shift = match text.align {
        TextAlign::Start => 0.0,
        TextAlign::Center => advance / 2.0,
        TextAlign::End => advance,
    };

    let Point { x, y } = text.origin;
    let mut cursor = x - shift;
    for run in &runs {
        let font = &fonts.text()[run.font];
        for glyph in &run.glyphs {
            let key = format!("t{}-{:04X}", run.font, glyph.id.0);
            let outline = defs
                .entry(key.clone())
                .or_insert_with(|| font.outline_of(glyph.id));
            // A space has no contours, and a `<use>` of an empty path is one
            // element saying nothing.
            if !outline.is_empty() {
                let at_x = cursor + glyph.offset.0 * size;
                let at_y = y - glyph.offset.1 * size;
                let _ = writeln!(
                    body,
                    "<use xlink:href=\"#{key}\" href=\"#{key}\" \
                     transform=\"translate({at_x:.4} {at_y:.4}) scale({size:.4})\"{}/>",
                    paint_attr(text.ink)
                );
            }
            cursor += glyph.advance * size;
        }
    }
    Ok(())
}

/// Draws a run as text in whatever the viewer has, for a caller that supplied
/// no font to trace.
fn write_named_text(
    body: &mut String,
    text: &Text,
    fonts: &FontLibrary,
    spec: &otofu_drawlist::FontSpec,
    size: f32,
) -> Result<(), SvgError> {
    // The run names a generic family; the fonts the caller actually supplied
    // go in front of it, so a viewer that has them uses them and one that does
    // not still sets the text.
    let generic = &spec.family;
    let mut family = String::new();
    for font in fonts.text() {
        let _ = write!(family, "'{}', ", font.family().replace("'", ""));
    }
    family.push_str(generic);

    let anchor = match text.align {
        TextAlign::Start => "start",
        TextAlign::Center => "middle",
        TextAlign::End => "end",
    };
    // Written out only where they differ from the default, so that a plain run
    // stays as plain in the file as it is on the page.
    let mut cut = String::new();
    if spec.style.italic {
        cut.push_str(" font-style=\"italic\"");
    }
    if spec.style.bold {
        cut.push_str(" font-weight=\"bold\"");
    }
    let _ = writeln!(
        body,
        "<text x=\"{:.4}\" y=\"{:.4}\" font-family=\"{}\" font-size=\"{:.4}\"{cut} \
         text-anchor=\"{anchor}\"{}>{}</text>",
        text.origin.x,
        text.origin.y,
        escape(&family),
        size,
        paint_attr(text.ink),
        escape(&text.content)
    );
    Ok(())
}

fn font_spec(
    list: &DrawList,
    id: otofu_drawlist::FontId,
) -> Result<&otofu_drawlist::FontSpec, SvgError> {
    list.font_spec(id).ok_or(SvgError::UnknownFontId(id.0))
}

fn path_data(path: &Path) -> String {
    let mut data = String::new();
    for command in &path.commands {
        match *command {
            PathCommand::MoveTo(p) => {
                let _ = writeln!(data, "M{:.4} {:.4}", p.x, p.y);
            }
            PathCommand::LineTo(p) => {
                let _ = writeln!(data, "L{:.4} {:.4}", p.x, p.y);
            }
            PathCommand::QuadTo { control, to } => {
                let _ = writeln!(
                    data,
                    "Q{:.4} {:.4} {:.4} {:.4}",
                    control.x, control.y, to.x, to.y
                );
            }
            PathCommand::CubicTo {
                control1,
                control2,
                to,
            } => {
                let _ = writeln!(
                    data,
                    "C{:.4} {:.4} {:.4} {:.4} {:.4} {:.4}",
                    control1.x, control1.y, control2.x, control2.y, to.x, to.y
                );
            }
            PathCommand::Close => data.push('Z'),
        }
    }
    data
}

fn cap_name(cap: LineCap) -> &'static str {
    match cap {
        LineCap::Butt => "butt",
        LineCap::Round => "round",
        LineCap::Square => "square",
    }
}

/// Reduces a family name to characters that are safe in an XML id.
fn sanitize(family: &str) -> String {
    family
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}
