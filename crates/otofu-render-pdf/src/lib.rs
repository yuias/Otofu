//! PDF output for an Otofu [`DrawList`].
//!
//! Unlike the SVG backend, music glyphs are shown as real text runs against an
//! embedded, subsetted copy of the SMuFL font. Keeping them as glyphs instead
//! of outlines lets the PDF stay small and print at the rasteriser's full
//! resolution. Ordinary text runs — titles, composers, instructions — are set
//! the same way in whichever text fonts the caller supplies, falling back to
//! one of the PDF standard 14 fonts, which no viewer needs to be given, when
//! it supplies none.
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
    DrawItem, DrawList, FontId, FontSpec, Glyph, Ink, Line, LineCap, MM_PER_POINT, Page, Paint,
    Path, PathCommand, Point, Text, TextAlign, rotate_quarter_turns,
};
use otofu_font::{FontLibrary, STAFF_SPACES_PER_EM, TextRun};
use pdf_writer::types::LineCapStyle;
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str};

use font::{EmbeddedFont, Purpose};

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
    /// The font file could not be read back after subsetting.
    #[error("failed to parse {family}")]
    Face {
        family: String,
        #[source]
        source: ttf_parser::FaceParsingError,
    },
    /// The font could not be reduced to the glyphs the document uses.
    #[error("failed to subset {family}")]
    Subset {
        family: String,
        #[source]
        source: subsetter::Error,
    },
}

/// Which colours a PDF is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Colours {
    /// DeviceCMYK, with black on the black plate alone: `0 0 0 1 k`. What the
    /// reference writes, and what a printer wants of black music. A black
    /// mixed from all four plates has to register perfectly or the staff lines
    /// go soft.
    #[default]
    ForPrint,
    /// DeviceGray for black and DeviceRGB for anything else, which is what a
    /// screen works in and what every other PDF a reader opens is written in.
    ForScreen,
}

/// What a PDF is written for.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PdfOptions {
    pub colours: Colours,
    /// How far past the trimmed edge the sheet runs, in millimetres.
    ///
    /// A page of music has nothing to bleed off the edge, so this is not about
    /// the ink: it is the paper a printer needs to hold while cutting, and the
    /// boxes the file has to declare for the cut to land where it should.
    pub bleed_mm: f32,
    /// Whether the lines a printer cuts along are drawn outside the bleed.
    pub crop_marks: bool,
}

/// How far a crop mark reaches, and the gap between the trim edge and where it
/// starts. The gap is the bleed, so the marks never cross what is printed.
const CROP_MARK_MM: f32 = 5.0;
/// How thick a crop mark is drawn: hairline, since it is a guide and not ink.
const CROP_MARK_WIDTH_MM: f32 = 0.1;

/// The paper a page is printed on, which is the trimmed page plus whatever a
/// bleed and its marks need around it.
fn sheet(page: &Page, options: PdfOptions) -> (f32, f32, f32) {
    let bleed = options.bleed_mm.max(0.0) / MM_PER_POINT;
    let margin = bleed
        + if options.crop_marks {
            CROP_MARK_MM / MM_PER_POINT
        } else {
            0.0
        };
    (
        margin,
        page.size.width_mm / MM_PER_POINT + margin * 2.0,
        page.size.height_mm / MM_PER_POINT + margin * 2.0,
    )
}

/// Renders every page of `list` into a single PDF document, for print.
///
/// Fonts referenced by the list are looked up in `fonts` by family name and
/// embedded once for the whole document, subsetted to the glyphs actually used.
pub fn render(list: &DrawList, fonts: &FontLibrary) -> Result<Vec<u8>, PdfError> {
    render_with(list, fonts, PdfOptions::default())
}

/// Renders every page of `list`, saying what the document is for.
pub fn render_with(
    list: &DrawList,
    fonts: &FontLibrary,
    options: PdfOptions,
) -> Result<Vec<u8>, PdfError> {
    let used = collect_used_glyphs(list, fonts)?;

    let mut embedded = Vec::new();
    for (family, glyphs) in used {
        let font = fonts
            .get(&family)
            .ok_or_else(|| PdfError::MissingFont(family.clone()))?;
        embedded.push(EmbeddedFont::build(
            font.data(),
            font.family(),
            Purpose::Music,
            &glyphs,
            &BTreeMap::new(),
        )?);
    }

    // One entry per supplied text font, empty where the document never reaches
    // that far down the fallback order.
    let mut text_embedded: Vec<Option<EmbeddedFont>> = Vec::new();
    for (index, used) in collect_used_text(list, fonts)?.into_iter().enumerate() {
        let font = &fonts.text()[index];
        text_embedded.push(match used.is_empty() {
            true => None,
            false => Some(EmbeddedFont::build(
                font.data(),
                font.family(),
                Purpose::Text,
                &used.keys().copied().collect(),
                &used,
            )?),
        });
    }

    let mut alloc = RefAlloc::new();
    let catalog_id = alloc.next();
    let page_tree_id = alloc.next();

    let mut pdf = Pdf::new();
    pdf.catalog(catalog_id).pages(page_tree_id);

    let font_ids: Vec<FontRefs> = embedded
        .iter()
        .map(|_| FontRefs::alloc(&mut alloc, false))
        .collect();
    for (embedded, ids) in embedded.iter().zip(&font_ids) {
        embedded.write(&mut pdf, ids);
    }

    let text_ids: Vec<Option<FontRefs>> = text_embedded
        .iter()
        .map(|font| font.as_ref().map(|_| FontRefs::alloc(&mut alloc, true)))
        .collect();
    for (font, ids) in text_embedded.iter().zip(&text_ids) {
        if let (Some(font), Some(ids)) = (font, ids) {
            font.write(&mut pdf, ids);
        }
    }

    // A document without text runs is left exactly as it was, rather than
    // carrying a font resource nothing shows; so is one whose text is set in
    // fonts of its own.
    let standard_id = (fonts.text().is_empty() && has_text(list)).then(|| {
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
        let content = render_page(list, page, fonts, &embedded, &text_embedded, options)?;

        let (margin, sheet_width, sheet_height) = sheet(page, options);
        let trim = Rect::new(margin, margin, sheet_width - margin, sheet_height - margin);
        let bleed = options.bleed_mm.max(0.0) / MM_PER_POINT;

        let mut writer = pdf.page(*page_id);
        writer
            .parent(page_tree_id)
            .media_box(Rect::new(0.0, 0.0, sheet_width, sheet_height))
            // Where the paper is cut, and how far the sheet may be held past
            // it. A reader sees the trimmed page; a printer sees the sheet.
            .trim_box(trim)
            .bleed_box(Rect::new(
                trim.x1 - bleed,
                trim.y1 - bleed,
                trim.x2 + bleed,
                trim.y2 + bleed,
            ))
            .contents(*content_id);
        let mut resources = writer.resources();
        let mut dict = resources.fonts();
        for (index, ids) in font_ids.iter().enumerate() {
            dict.pair(Name(resource_name(index).as_bytes()), ids.type0);
        }
        for (index, ids) in text_ids.iter().enumerate() {
            if let Some(ids) = ids {
                dict.pair(Name(text_resource_name(index).as_bytes()), ids.type0);
            }
        }
        if let Some(id) = standard_id {
            dict.pair(Name(STANDARD_FONT_RESOURCE.as_bytes()), id);
        }
        dict.finish();
        resources.finish();
        writer.finish();

        pdf.stream(*content_id, &content);
    }

    Ok(pdf.finish().to_vec())
}

/// The indirect objects that make up one embedded font.
pub(crate) struct FontRefs {
    type0: Ref,
    cid: Ref,
    descriptor: Ref,
    file: Ref,
    /// Present only where the font spells something, which a music font does
    /// not.
    to_unicode: Option<Ref>,
}

impl FontRefs {
    fn alloc(alloc: &mut RefAlloc, to_unicode: bool) -> Self {
        Self {
            type0: alloc.next(),
            cid: alloc.next(),
            descriptor: alloc.next(),
            file: alloc.next(),
            to_unicode: to_unicode.then(|| alloc.next()),
        }
    }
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
            let DrawItem::Glyph(glyph) = &item.draw else {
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

/// Every glyph each supplied text font is asked for, with what it spells.
///
/// One entry per font in the fallback order, so that the result indexes the
/// same way [`FontLibrary::text`] does even where a font goes unused.
fn collect_used_text(
    list: &DrawList,
    fonts: &FontLibrary,
) -> Result<Vec<BTreeMap<u16, String>>, PdfError> {
    let mut used = vec![BTreeMap::new(); fonts.text().len()];
    for page in &list.pages {
        for item in &page.items {
            let DrawItem::Text(text) = &item.draw else {
                continue;
            };
            // A family the library holds goes first in the fallback order; any
            // other name (the generic `serif`) leaves the order as it is.
            let spec = font_spec(list, text.font)?;
            let style = spec.style;
            let family = Some(spec.family.as_str());
            for run in fonts.plan_in(family, &text.content, style.italic, style.bold) {
                for (index, glyph) in run.glyphs.iter().enumerate() {
                    used[run.font]
                        .entry(glyph.id.0)
                        .or_insert_with(|| run.spelling(index));
                }
            }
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
    text_embedded: &[Option<EmbeddedFont>],
    options: PdfOptions,
) -> Result<Vec<u8>, PdfError> {
    let height_pt = page.size.height_mm / MM_PER_POINT;
    let (margin, sheet_width, sheet_height) = sheet(page, options);
    let scale = page.to_points(1.0);

    let mut content = Content::new();
    content.save_state();

    // Paper is white so that the page does not inherit whatever backdrop a
    // viewer happens to use, matching the SVG backend.
    set_paper(&mut content, options.colours);
    content.rect(0.0, 0.0, sheet_width, sheet_height);
    content.fill_nonzero();

    if options.crop_marks {
        write_crop_marks(&mut content, page, options);
    }

    // From here on the content stream speaks staff spaces with `y` down: the
    // origin moves to the trimmed page's top-left corner and the y axis is
    // mirrored. Where there is no bleed the margin is zero and this is the
    // corner of the sheet.
    content.transform([scale, 0.0, 0.0, -scale, margin, margin + height_pt]);
    // The ink the stream is currently set to. Written once and then only where
    // it changes, which on almost every page is never.
    let mut ink = Ink::Black;
    set_ink(&mut content, ink, options.colours);

    // Glyph and text runs are batched into as few `BT`/`ET` blocks as the item
    // order allows, without reordering anything.
    let mut in_text = false;
    for item in &page.items {
        let draw = &item.draw;
        let wanted = item_ink(draw);
        if wanted != ink {
            ink = wanted;
            set_ink(&mut content, ink, options.colours);
        }
        match draw {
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
                write_text(&mut content, list, text, fonts, text_embedded)?;
            }
            other => {
                if in_text {
                    content.end_text();
                    in_text = false;
                }
                match other {
                    DrawItem::Line(line) => write_line(&mut content, line),
                    DrawItem::Path { path, paint, .. } => write_path(&mut content, path, *paint),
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
    // The unrotated matrix's two columns are what a unit step along each text
    // space axis moves by in page space; turning the glyph turns both the
    // same way the engraver's bounds and the SVG backend do.
    let (a, b) = rotate_quarter_turns(size, 0.0, glyph.rotation);
    let (c, d) = rotate_quarter_turns(0.0, -size, glyph.rotation);
    content.set_font(Name(resource_name(index).as_bytes()), 1.0);
    content.set_text_matrix([a, b, c, d, x, y]);
    content.show(Str(&cid.to_be_bytes()));
    Ok(())
}

/// Shows one text run, in the supplied fonts or in the standard one.
fn write_text(
    content: &mut Content,
    list: &DrawList,
    text: &Text,
    fonts: &FontLibrary,
    text_embedded: &[Option<EmbeddedFont>],
) -> Result<(), PdfError> {
    // A family the library holds goes first in the fallback order; any other
    // name (the generic `serif`) leaves the order as it is. The id is resolved
    // either way so that a stale reference is reported the same way it is for
    // a glyph.
    let spec = font_spec(list, text.font)?;
    let style = spec.style;
    let family = Some(spec.family.as_str());
    if fonts.text().is_empty() {
        return write_standard_text(content, text);
    }

    // `Text::size` is a cap-to-baseline height, so the size a font must be set
    // at to honour it depends on how tall that font draws a capital. The whole
    // run takes the first font's of its order, or a line mixing scripts would
    // step up and down mid-word.
    let size = match fonts.cap_height_in(family) {
        Some(cap_height) if cap_height > 0.0 => text.size / cap_height,
        _ => text.size,
    };

    let runs = fonts.plan_in(family, &text.content, style.italic, style.bold);
    let advance: f32 = runs.iter().map(TextRun::advance).sum::<f32>() * size;
    let shift = match text.align {
        TextAlign::Start => 0.0,
        TextAlign::Center => advance / 2.0,
        TextAlign::End => advance,
    };

    let Point { x, y } = text.origin;
    let mut cursor = x - shift;
    for run in runs {
        let Some(font) = text_embedded.get(run.font).and_then(Option::as_ref) else {
            continue;
        };
        content.set_font(Name(text_resource_name(run.font).as_bytes()), 1.0);
        cursor += write_shaped(content, font, &run, cursor, y, size);
    }
    Ok(())
}

/// Shows one shaped run, returning how far it moved the pen.
///
/// A viewer advances the pen by the width the font records, so wherever
/// shaping moved a glyph somewhere else — a kerned pair, a mark placed against
/// its letter — the difference has to be written out. Kerning is an adjustment
/// inside a single show operation, which is what `TJ` is for; a glyph shifted
/// off the baseline needs a text matrix of its own.
fn write_shaped(
    content: &mut Content,
    font: &EmbeddedFont,
    run: &TextRun,
    left: f32,
    baseline: f32,
    size: f32,
) -> f32 {
    // As for glyphs, the size rides in the text matrix, whose negative `d`
    // cancels the page transform's mirroring, which would otherwise flip the
    // glyphs upside down.
    let matrix = |x: f32, y: f32| [size, 0.0, 0.0, -size, x, y];
    let mut pen = 0.0f32;
    let mut pending: Vec<(Vec<u8>, f32)> = Vec::new();
    let mut start = 0.0f32;

    let flush = |content: &mut Content, pending: &mut Vec<(Vec<u8>, f32)>, start: f32| {
        if pending.is_empty() {
            return;
        }
        content.set_text_matrix(matrix(left + start * size, baseline));
        let mut show = content.show_positioned();
        let mut items = show.items();
        for (bytes, adjust) in pending.iter() {
            items.show(Str(bytes));
            if *adjust != 0.0 {
                items.adjust(*adjust);
            }
        }
        items.finish();
        show.finish();
        pending.clear();
    };

    for glyph in &run.glyphs {
        let cid = font.cid_for(glyph.id.0);
        let natural = font.natural_advance(glyph.id.0);
        // A glyph the font moved off the pen cannot be shown alongside its
        // neighbours, so it is placed on its own and the run resumes after it.
        if glyph.offset != (0.0, 0.0) {
            flush(content, &mut pending, start);
            content.set_text_matrix(matrix(
                left + (pen + glyph.offset.0) * size,
                baseline - glyph.offset.1 * size,
            ));
            content.show(Str(&cid.to_be_bytes()));
            pen += glyph.advance;
            start = pen;
            continue;
        }
        if pending.is_empty() {
            start = pen;
        }
        // Positive moves the pen back, so the difference is taken this way
        // round; it is in thousandths of the text space unit, which the font
        // size makes one em.
        pending.push((
            cid.to_be_bytes().to_vec(),
            (natural - glyph.advance) * PDF_TEXT_UNITS_PER_EM,
        ));
        pen += glyph.advance;
    }
    flush(content, &mut pending, start);
    pen * size
}

/// The same in one of the standard 14 fonts, for a caller that supplied none
/// of its own. Anything outside WinAnsi comes out as a question mark.
fn write_standard_text(content: &mut Content, text: &Text) -> Result<(), PdfError> {
    let encoded = standard_font::encode(&text.content);
    let advance = text.size * standard_font::width(&encoded);
    let shift = match text.align {
        TextAlign::Start => 0.0,
        TextAlign::Center => advance / 2.0,
        TextAlign::End => advance,
    };
    let Point { x, y } = text.origin;
    content.set_font(Name(STANDARD_FONT_RESOURCE.as_bytes()), 1.0);
    content.set_text_matrix([text.size, 0.0, 0.0, -text.size, x - shift, y]);
    content.show(Str(&encoded));
    Ok(())
}

/// What an item is drawn in.
fn item_ink(item: &DrawItem) -> Ink {
    match item {
        DrawItem::Glyph(glyph) => glyph.ink,
        DrawItem::Line(line) => line.ink,
        DrawItem::Text(text) => text.ink,
        DrawItem::Path { ink, .. } => *ink,
    }
}

/// Draws the lines a printer cuts along, outside the bleed at each corner.
///
/// In registration colour, which is every plate at once: a mark on one plate
/// only would say where to cut that colour. Nothing else on a page of music is
/// printed this way, which is why the marks are drawn here rather than reaching
/// the drawing list, where black is the only ink a page ever asks for.
fn write_crop_marks(content: &mut Content, page: &Page, options: PdfOptions) {
    let (margin, sheet_width, sheet_height) = sheet(page, options);
    let (left, bottom) = (margin, margin);
    let (right, top) = (sheet_width - margin, sheet_height - margin);
    let gap = options.bleed_mm.max(0.0) / MM_PER_POINT;
    let reach = CROP_MARK_MM / MM_PER_POINT;

    match options.colours {
        Colours::ForPrint => content.set_stroke_cmyk(1.0, 1.0, 1.0, 1.0),
        Colours::ForScreen => content.set_stroke_gray(0.0),
    };
    content.set_line_width(CROP_MARK_WIDTH_MM / MM_PER_POINT);
    let mut mark = |x1: f32, y1: f32, x2: f32, y2: f32| {
        content.move_to(x1, y1);
        content.line_to(x2, y2);
    };
    for x in [left, right] {
        mark(x, top + gap, x, top + gap + reach);
        mark(x, bottom - gap, x, bottom - gap - reach);
    }
    for y in [bottom, top] {
        mark(left - gap, y, left - gap - reach, y);
        mark(right + gap, y, right + gap + reach, y);
    }
    content.stroke();
}

/// The paper the page is laid on, which is white in whatever the document is
/// written in.
fn set_paper(content: &mut Content, colours: Colours) {
    match colours {
        Colours::ForPrint => content.set_fill_cmyk(0.0, 0.0, 0.0, 0.0),
        Colours::ForScreen => content.set_fill_gray(1.0),
    };
}

/// Sets both the fill and the stroke, since an item uses one or the other and
/// the next one may use either.
///
/// A colour other than black is converted the plain way, without a profile:
/// there is none to apply and inventing one would be worse than the arithmetic.
fn set_ink(content: &mut Content, ink: Ink, colours: Colours) {
    let channel = |value: u8| f32::from(value) / 255.0;
    match (colours, ink) {
        (Colours::ForPrint, Ink::Black) => {
            content.set_fill_cmyk(0.0, 0.0, 0.0, 1.0);
            content.set_stroke_cmyk(0.0, 0.0, 0.0, 1.0);
        }
        (Colours::ForPrint, Ink::Rgb { r, g, b }) => {
            let (c, m, y, k) = to_cmyk(channel(r), channel(g), channel(b));
            content.set_fill_cmyk(c, m, y, k);
            content.set_stroke_cmyk(c, m, y, k);
        }
        (Colours::ForScreen, Ink::Black) => {
            content.set_fill_gray(0.0);
            content.set_stroke_gray(0.0);
        }
        (Colours::ForScreen, Ink::Rgb { r, g, b }) => {
            let (r, g, b) = (channel(r), channel(g), channel(b));
            content.set_fill_rgb(r, g, b);
            content.set_stroke_rgb(r, g, b);
        }
    }
}

/// The plain conversion: as much of each colour as the channel is missing,
/// with whatever all three share taken out on to the black plate.
fn to_cmyk(r: f32, g: f32, b: f32) -> (f32, f32, f32, f32) {
    let k = 1.0 - r.max(g).max(b);
    if k >= 1.0 {
        return (0.0, 0.0, 0.0, 1.0);
    }
    let channel = |value: f32| (1.0 - value - k) / (1.0 - k);
    (channel(r), channel(g), channel(b), k)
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

/// What a `TJ` adjustment of one em comes to, since the array is written in
/// thousandths of the text space unit.
const PDF_TEXT_UNITS_PER_EM: f32 = 1000.0;

/// The name an embedded text font goes by there.
fn text_resource_name(index: usize) -> String {
    format!("T{index}")
}

/// The name the standard text font goes by in a page's resource dictionary.
///
/// Embedded fonts take `F0`, `F1`, … and `T0`, `T1`, …, so a third prefix
/// keeps the three namings from ever colliding.
const STANDARD_FONT_RESOURCE: &str = "S0";

/// Whether any page holds a text run, and therefore needs the standard font.
fn has_text(list: &DrawList) -> bool {
    list.pages
        .iter()
        .flat_map(|page| &page.items)
        .any(|item| matches!(item.draw, DrawItem::Text(_)))
}
