//! PDF output for an Otofu [`DrawList`].
//!
//! Unlike the SVG backend, music glyphs are shown as real text runs against an
//! embedded, subsetted copy of the SMuFL font. Keeping them as glyphs instead
//! of outlines lets the PDF stay small and print at the rasteriser's full
//! resolution. Ordinary text runs — titles, composers, instructions — are set
//! in one of the PDF standard 14 fonts, which no viewer needs to be given.
//!
//! # Coordinate system
//!
//! A [`DrawList`] measures everything in staff spaces from the top-left corner
//! with `y` growing downwards, while PDF user space is in points from the
//! bottom-left with `y` growing upwards. Each page's content stream therefore
//! opens with a single `cm` transform that maps the logical space onto the
//! page, which lets every item be written with its coordinates unchanged.

mod font;
mod sfnt;
mod standard_font;

use std::collections::{BTreeMap, BTreeSet};

use otofu_drawlist::{
    DrawItem, DrawList, FontId, FontSpec, Glyph, Line, LineCap, MM_PER_POINT, Page, Paint, Path,
    PathCommand, Point, Text, TextAlign,
};
use otofu_font::{FontLibrary, STAFF_SPACES_PER_EM};
use pdf_writer::types::LineCapStyle;
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str};

use font::EmbeddedFont;

/// Everything that can go wrong while rendering a [`DrawList`] to PDF.
#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    /// An item names a font the draw list itself never registered.
    #[error("the draw list refers to font #{0}, which it does not define")]
    UnknownFontId(usize),
    /// The draw list names a family the caller's font library does not hold.
    #[error("no font named {0} was supplied to the renderer")]
    MissingFont(String),
    /// The font is present but does not cover the requested codepoint.
    #[error("{family} has no glyph for U+{codepoint:04X}", codepoint = *.codepoint as u32)]
    MissingGlyph { family: String, codepoint: char },
    /// The font has TrueType rather than CFF outlines, which this backend does
    /// not embed.
    #[error("{0} is not a CFF-flavoured OpenType font, which PDF embedding requires here")]
    NotCffFlavoured(String),
    /// The font could not be reduced to the glyphs the document uses.
    #[error("failed to subset {family}")]
    Subset {
        family: String,
        #[source]
        source: subsetter::Error,
    },
}

/// Renders every page of `list` into a single PDF document.
///
/// Fonts referenced by the list are looked up in `fonts` by family name and
/// embedded once for the whole document, subsetted to the glyphs actually used.
pub fn render(list: &DrawList, fonts: &FontLibrary) -> Result<Vec<u8>, PdfError> {
    let used = collect_used_glyphs(list, fonts)?;

    let mut embedded = Vec::new();
    for (family, glyphs) in used {
        let font = fonts
            .get(&family)
            .ok_or_else(|| PdfError::MissingFont(family.clone()))?;
        embedded.push(EmbeddedFont::build(font, &glyphs)?);
    }

    let mut alloc = RefAlloc::new();
    let catalog_id = alloc.next();
    let page_tree_id = alloc.next();

    let mut pdf = Pdf::new();
    pdf.catalog(catalog_id).pages(page_tree_id);

    let font_ids: Vec<FontRefs> = embedded
        .iter()
        .map(|_| FontRefs {
            type0: alloc.next(),
            cid: alloc.next(),
            descriptor: alloc.next(),
            file: alloc.next(),
        })
        .collect();
    for (embedded, ids) in embedded.iter().zip(&font_ids) {
        embedded.write(&mut pdf, ids);
    }

    // A document without text runs is left exactly as it was, rather than
    // carrying a font resource nothing shows.
    let text_font_id = has_text(list).then(|| {
        let id = alloc.next();
        standard_font::write(&mut pdf, id);
        id
    });

    let page_ids: Vec<(Ref, Ref)> = list
        .pages
        .iter()
        .map(|_| (alloc.next(), alloc.next()))
        .collect();

    pdf.pages(page_tree_id)
        .kids(page_ids.iter().map(|(page, _)| *page))
        .count(page_ids.len() as i32);

    for (page, (page_id, content_id)) in list.pages.iter().zip(&page_ids) {
        let content = render_page(list, page, fonts, &embedded)?;

        let width_pt = page.size.width_mm / MM_PER_POINT;
        let height_pt = page.size.height_mm / MM_PER_POINT;

        let mut writer = pdf.page(*page_id);
        writer
            .parent(page_tree_id)
            .media_box(Rect::new(0.0, 0.0, width_pt, height_pt))
            .contents(*content_id);
        let mut resources = writer.resources();
        let mut dict = resources.fonts();
        for (index, ids) in font_ids.iter().enumerate() {
            dict.pair(Name(resource_name(index).as_bytes()), ids.type0);
        }
        if let Some(id) = text_font_id {
            dict.pair(Name(TEXT_FONT_RESOURCE.as_bytes()), id);
        }
        dict.finish();
        resources.finish();
        writer.finish();

        pdf.stream(*content_id, &content);
    }

    Ok(pdf.finish().to_vec())
}

/// The indirect objects that make up one embedded font.
struct FontRefs {
    type0: Ref,
    cid: Ref,
    descriptor: Ref,
    file: Ref,
}

/// Hands out consecutive indirect reference ids; `pdf-writer` does not.
struct RefAlloc(i32);

impl RefAlloc {
    fn new() -> Self {
        Self(1)
    }

    fn next(&mut self) -> Ref {
        let id = Ref::new(self.0);
        self.0 += 1;
        id
    }
}

/// Walks the whole list once so that each font is embedded with the union of
/// the glyphs every page needs.
fn collect_used_glyphs(
    list: &DrawList,
    fonts: &FontLibrary,
) -> Result<BTreeMap<String, BTreeSet<u16>>, PdfError> {
    let mut used: BTreeMap<String, BTreeSet<u16>> = BTreeMap::new();
    for page in &list.pages {
        for item in &page.items {
            let DrawItem::Glyph(glyph) = item else {
                continue;
            };
            let family = &font_spec(list, glyph.font)?.family;
            let font = fonts
                .get(family)
                .ok_or_else(|| PdfError::MissingFont(family.clone()))?;
            let id = font
                .glyph_id_for_codepoint(glyph.codepoint)
                .ok_or_else(|| PdfError::MissingGlyph {
                    family: family.clone(),
                    codepoint: glyph.codepoint,
                })?;
            used.entry(family.clone()).or_default().insert(id.0);
        }
    }
    Ok(used)
}

/// Builds the content stream of a single page.
fn render_page(
    list: &DrawList,
    page: &Page,
    fonts: &FontLibrary,
    embedded: &[EmbeddedFont],
) -> Result<Vec<u8>, PdfError> {
    let width_pt = page.size.width_mm / MM_PER_POINT;
    let height_pt = page.size.height_mm / MM_PER_POINT;
    let scale = page.to_points(1.0);

    let mut content = Content::new();
    content.save_state();

    // Paper is white so that the page does not inherit whatever backdrop a
    // viewer happens to use, matching the SVG backend.
    content.set_fill_gray(1.0);
    content.rect(0.0, 0.0, width_pt, height_pt);
    content.fill_nonzero();

    // From here on the content stream speaks staff spaces with `y` down: the
    // origin moves to the top-left corner and the y axis is mirrored.
    content.transform([scale, 0.0, 0.0, -scale, 0.0, height_pt]);
    content.set_fill_gray(0.0);
    content.set_stroke_gray(0.0);

    // Glyph and text runs are batched into as few `BT`/`ET` blocks as the item
    // order allows, without reordering anything.
    let mut in_text = false;
    for item in &page.items {
        match item {
            DrawItem::Glyph(glyph) => {
                if !in_text {
                    content.begin_text();
                    in_text = true;
                }
                write_glyph(&mut content, list, glyph, fonts, embedded)?;
            }
            DrawItem::Text(text) => {
                if !in_text {
                    content.begin_text();
                    in_text = true;
                }
                write_text(&mut content, list, text)?;
            }
            other => {
                if in_text {
                    content.end_text();
                    in_text = false;
                }
                match other {
                    DrawItem::Line(line) => write_line(&mut content, line),
                    DrawItem::Path { path, paint } => write_path(&mut content, path, *paint),
                    DrawItem::Glyph(_) | DrawItem::Text(_) => unreachable!("handled above"),
                }
            }
        }
    }
    if in_text {
        content.end_text();
    }

    content.restore_state();
    Ok(content.finish().to_vec())
}

fn write_glyph(
    content: &mut Content,
    list: &DrawList,
    glyph: &Glyph,
    fonts: &FontLibrary,
    embedded: &[EmbeddedFont],
) -> Result<(), PdfError> {
    let family = &font_spec(list, glyph.font)?.family;
    let index = embedded
        .iter()
        .position(|font| font.family() == family)
        .ok_or_else(|| PdfError::MissingFont(family.clone()))?;
    let font = fonts
        .get(family)
        .ok_or_else(|| PdfError::MissingFont(family.clone()))?;
    let id = font
        .glyph_id_for_codepoint(glyph.codepoint)
        .ok_or_else(|| PdfError::MissingGlyph {
            family: family.clone(),
            codepoint: glyph.codepoint,
        })?;
    let cid = embedded[index].cid_for(id.0);

    // The size lives in the text matrix rather than in `Tf` so that a run of
    // differently scaled glyphs needs only one font selection. Its negative
    // `d` undoes the page transform's mirroring, which would otherwise flip
    // the glyphs upside down; the product of the two is upright and scaled to
    // `STAFF_SPACES_PER_EM * staff_space * glyph.scale` points.
    let size = STAFF_SPACES_PER_EM * glyph.scale;
    let Point { x, y } = glyph.origin;
    content.set_font(Name(resource_name(index).as_bytes()), 1.0);
    content.set_text_matrix([size, 0.0, 0.0, -size, x, y]);
    content.show(Str(&cid.to_be_bytes()));
    Ok(())
}

/// Shows one text run in the standard font.
fn write_text(content: &mut Content, list: &DrawList, text: &Text) -> Result<(), PdfError> {
    // The run's family is not honoured — the standard font is the only one
    // this backend can set text in — but the id is still resolved so that a
    // stale reference is reported the same way it is for a glyph.
    font_spec(list, text.font)?;

    let encoded = standard_font::encode(&text.content);
    let advance = text.size * standard_font::width(&encoded);
    let shift = match text.align {
        TextAlign::Start => 0.0,
        TextAlign::Center => advance / 2.0,
        TextAlign::End => advance,
    };

    // As for glyphs, the size rides in the text matrix, whose negative `d`
    // cancels the page transform's mirrored y axis; without it the run would
    // come out upside down. `Text::size` is a cap-to-baseline height in staff
    // spaces, which the SVG backend hands to `font-size` and this one to the
    // effective font size, so the two backends agree.
    let Point { x, y } = text.origin;
    content.set_font(Name(TEXT_FONT_RESOURCE.as_bytes()), 1.0);
    content.set_text_matrix([text.size, 0.0, 0.0, -text.size, x - shift, y]);
    content.show(Str(&encoded));
    Ok(())
}

fn write_line(content: &mut Content, line: &Line) {
    // Widths are in staff spaces because the page transform scales them; the
    // resulting stroke is `page.to_points(thickness)` wide.
    content.set_line_width(line.thickness);
    content.set_line_cap(cap_style(line.cap));
    content.move_to(line.from.x, line.from.y);
    content.line_to(line.to.x, line.to.y);
    content.stroke();
}

fn write_path(content: &mut Content, path: &Path, paint: Paint) {
    if path.is_empty() {
        return;
    }
    match paint {
        Paint::Fill => {
            write_path_commands(content, path);
            content.fill_nonzero();
        }
        Paint::Stroke { width, cap } => {
            content.set_line_width(width);
            content.set_line_cap(cap_style(cap));
            write_path_commands(content, path);
            content.stroke();
        }
    }
}

/// Emits the path, converting quadratic segments because PDF has no quadratic
/// curve operator.
fn write_path_commands(content: &mut Content, path: &Path) {
    let mut current = Point::default();
    let mut start = Point::default();
    for command in &path.commands {
        match *command {
            PathCommand::MoveTo(p) => {
                content.move_to(p.x, p.y);
                current = p;
                start = p;
            }
            PathCommand::LineTo(p) => {
                content.line_to(p.x, p.y);
                current = p;
            }
            PathCommand::QuadTo { control, to } => {
                let c1 = lerp(current, control, 2.0 / 3.0);
                let c2 = lerp(to, control, 2.0 / 3.0);
                content.cubic_to(c1.x, c1.y, c2.x, c2.y, to.x, to.y);
                current = to;
            }
            PathCommand::CubicTo {
                control1,
                control2,
                to,
            } => {
                content.cubic_to(control1.x, control1.y, control2.x, control2.y, to.x, to.y);
                current = to;
            }
            PathCommand::Close => {
                content.close_path();
                current = start;
            }
        }
    }
}

fn lerp(from: Point, to: Point, t: f32) -> Point {
    Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t)
}

fn cap_style(cap: LineCap) -> LineCapStyle {
    match cap {
        LineCap::Butt => LineCapStyle::ButtCap,
        LineCap::Round => LineCapStyle::RoundCap,
        LineCap::Square => LineCapStyle::ProjectingSquareCap,
    }
}

fn font_spec(list: &DrawList, id: FontId) -> Result<&FontSpec, PdfError> {
    list.font_spec(id).ok_or(PdfError::UnknownFontId(id.0))
}

/// The name an embedded font goes by in a page's resource dictionary.
fn resource_name(index: usize) -> String {
    format!("F{index}")
}

/// The name the standard text font goes by in a page's resource dictionary.
///
/// Embedded fonts take `F0`, `F1`, …, so a different prefix keeps the two
/// namings from ever colliding.
const TEXT_FONT_RESOURCE: &str = "T0";

/// Whether any page holds a text run, and therefore needs the standard font.
fn has_text(list: &DrawList) -> bool {
    list.pages
        .iter()
        .flat_map(|page| &page.items)
        .any(|item| matches!(item, DrawItem::Text(_)))
}
