//! Flattening engraved geometry into a [`DrawList`].
//!
//! This step carries no notation knowledge: positions are already resolved, so
//! it only translates glyph names into codepoints and structure into a flat
//! list of drawing operations.

use otofu_drawlist::{
    DrawItem, DrawList, FontId, FontKind, FontSpec, FontStyle, Glyph, Ink, Line, LineCap, Page,
    Paint, Text,
};
use otofu_font::SmuflFont;

use crate::layout::{Layout, MarkKind, PageLayout, Source};

/// The family a backend should use for lyrics, titles and instructions.
///
/// Which face actually sets the text is the backend's business — it is the one
/// holding the fonts — so this only says what kind to reach for when it has
/// nothing better.
pub const TEXT_FONT_FAMILY: &str = "serif";

/// Converts engraved geometry into drawing operations.
///
/// Glyph names that the font does not know are dropped rather than drawn as a
/// missing-glyph box, since an empty space is easier to spot in a proof than a
/// plausible-looking wrong symbol.
pub fn to_drawlist(layout: &Layout, font: &SmuflFont) -> DrawList {
    let mut list = DrawList::new();
    let music = list.font(FontSpec {
        kind: FontKind::Smufl,
        family: font.family().to_owned(),
        style: FontStyle::REGULAR,
    });
    // A font id per cut asked for anywhere in the score, registered up front so
    // that a page never has to add one while it is being painted.
    let styles: Vec<(FontStyle, FontId)> = text_styles(layout)
        .into_iter()
        .map(|style| {
            let id = list.font(FontSpec {
                kind: FontKind::Text,
                family: TEXT_FONT_FAMILY.to_owned(),
                style,
            });
            (style, id)
        })
        .collect();

    for page in &layout.pages {
        list.pages.push(paint_page(page, font, music, &styles));
    }
    list
}

/// Every cut of the text family the layout asks for, regular always included so
/// that a document with no text still resolves.
fn text_styles(layout: &Layout) -> Vec<FontStyle> {
    let mut styles = vec![FontStyle::REGULAR];
    for page in &layout.pages {
        for mark in Layout::page_marks(page) {
            if let MarkKind::Text(run) = &mark.kind
                && !styles.contains(&run.style)
            {
                styles.push(run.style);
            }
        }
    }
    styles
}

fn paint_page(
    page: &PageLayout,
    font: &SmuflFont,
    music: FontId,
    styles: &[(FontStyle, FontId)],
) -> Page {
    let mut output = Page::new(page.size, page.staff_space_mm);
    for mark in Layout::page_marks(page) {
        let source = mark.source.map(named);
        match &mark.kind {
            MarkKind::Glyph(glyph) => {
                let Some(codepoint) = font.codepoint(glyph.glyph) else {
                    continue;
                };
                output.push_from(
                    source,
                    DrawItem::Glyph(Glyph {
                        ink: Ink::Black,
                        font: music,
                        codepoint,
                        origin: glyph.position,
                        scale: glyph.scale,
                        rotation: glyph.rotation,
                    }),
                );
            }
            MarkKind::Line(line) => output.push_from(
                source,
                DrawItem::Line(Line {
                    ink: Ink::Black,
                    from: line.from,
                    to: line.to,
                    thickness: line.thickness,
                    cap: LineCap::Butt,
                }),
            ),
            MarkKind::Path(shape) => output.push_from(
                source,
                DrawItem::Path {
                    ink: Ink::Black,
                    path: shape.path.clone(),
                    paint: match shape.stroke {
                        Some(width) => Paint::Stroke {
                            width,
                            cap: LineCap::Butt,
                        },
                        None => Paint::Fill,
                    },
                },
            ),
            MarkKind::Text(run) => output.push_from(
                source,
                DrawItem::Text(Text {
                    ink: Ink::Black,
                    font: styles
                        .iter()
                        .find(|(style, _)| *style == run.style)
                        .map_or(FontId(0), |(_, id)| *id),
                    content: run.content.clone(),
                    origin: run.position,
                    size: run.size,
                    align: run.align,
                }),
            ),
        }
    }
    output
}

/// The drawing list holds a number, and only the engraver knows it is the
/// score's own identity.
fn named(source: Source) -> otofu_drawlist::Source {
    otofu_drawlist::Source {
        id: source.id.number(),
        nth: source.nth,
    }
}
