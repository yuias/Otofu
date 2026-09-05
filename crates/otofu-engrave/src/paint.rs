//! Flattening engraved geometry into a [`DrawList`].
//!
//! This step carries no notation knowledge: positions are already resolved, so
//! it only translates glyph names into codepoints and structure into a flat
//! list of drawing operations.

use otofu_drawlist::{
    DrawItem, DrawList, FontId, FontKind, FontSpec, Glyph, Line, LineCap, Page, Paint, Text,
};
use otofu_font::SmuflFont;

use crate::layout::{Layout, Mark, PageLayout};

/// The family a backend should use for lyrics, titles and instructions.
///
/// Which face actually sets the text is the backend's business — it is the one
/// holding the fonts — so this only says what kind to reach for when it has
/// nothing better.
pub const TEXT_FONT_FAMILY: &str = "sans-serif";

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
    });
    let text = list.font(FontSpec {
        kind: FontKind::Text,
        family: TEXT_FONT_FAMILY.to_owned(),
    });

    for page in &layout.pages {
        list.pages.push(paint_page(page, font, music, text));
    }
    list
}

fn paint_page(page: &PageLayout, font: &SmuflFont, music: FontId, text: FontId) -> Page {
    let mut output = Page::new(page.size, page.staff_space_mm);
    for mark in Layout::page_marks(page) {
        match mark {
            Mark::Glyph(glyph) => {
                let Some(codepoint) = font.codepoint(glyph.glyph) else {
                    continue;
                };
                output.push(DrawItem::Glyph(Glyph {
                    font: music,
                    codepoint,
                    origin: glyph.position,
                    scale: glyph.scale,
                }));
            }
            Mark::Line(line) => output.push(DrawItem::Line(Line {
                from: line.from,
                to: line.to,
                thickness: line.thickness,
                cap: LineCap::Butt,
            })),
            Mark::Path(shape) => output.push(DrawItem::Path {
                path: shape.path.clone(),
                paint: match shape.stroke {
                    Some(width) => Paint::Stroke {
                        width,
                        cap: LineCap::Butt,
                    },
                    None => Paint::Fill,
                },
            }),
            Mark::Text(run) => output.push(DrawItem::Text(Text {
                font: text,
                content: run.content.clone(),
                origin: run.position,
                size: run.size,
                align: run.align,
            })),
        }
    }
    output
}
