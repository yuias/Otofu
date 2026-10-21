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
/// nothing better. A mark that names a family of its own is registered under
/// that name instead.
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
    // A font id per family and cut asked for anywhere in the score, registered
    // up front so that a page never has to add one while it is being painted.
    let fonts: Vec<(TextKey, FontId)> = text_fonts(layout)
        .into_iter()
        .map(|(family, style)| {
            let id = list.font(FontSpec {
                kind: FontKind::Text,
                family: family
                    .clone()
                    .unwrap_or_else(|| TEXT_FONT_FAMILY.to_owned()),
                style,
            });
            ((family, style), id)
        })
        .collect();

    for page in &layout.pages {
        list.pages.push(paint_page(page, font, music, &fonts));
    }
    list
}

/// A text font as a mark asks for it: the family it names, if any, and the cut.
type TextKey = (Option<String>, FontStyle);

/// Every family and cut the layout asks for, in the order first seen. The
/// document's own regular always comes first, so that a document with no text
/// still resolves.
fn text_fonts(layout: &Layout) -> Vec<TextKey> {
    let mut fonts = vec![(None, FontStyle::REGULAR)];
    for page in &layout.pages {
        for mark in Layout::page_marks(page) {
            if let MarkKind::Text(run) = &mark.kind {
                let key = (run.family.clone(), run.style);
                if !fonts.contains(&key) {
                    fonts.push(key);
                }
            }
        }
    }
    fonts
}

fn paint_page(
    page: &PageLayout,
    font: &SmuflFont,
    music: FontId,
    fonts: &[(TextKey, FontId)],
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
                    font: fonts
                        .iter()
                        .find(|((family, style), _)| *family == run.family && *style == run.style)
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

#[cfg(test)]
mod tests {
    use otofu_drawlist::{PageSize, Point, TextAlign};

    use super::*;
    use crate::layout::{Mark, MarkRole, SystemLayout, TextMark};

    fn text(content: &str, style: FontStyle, family: Option<&str>) -> Mark {
        MarkKind::Text(TextMark {
            role: MarkRole::Lyric,
            content: content.to_owned(),
            position: Point { x: 0.0, y: 0.0 },
            size: 1.0,
            align: TextAlign::default(),
            style,
            family: family.map(str::to_owned),
        })
        .into()
    }

    fn layout_of(marks: Vec<Mark>) -> Layout {
        Layout {
            pages: vec![PageLayout {
                size: PageSize::A4,
                staff_space_mm: 1.75,
                marks: Vec::new(),
                systems: vec![SystemLayout {
                    marks,
                    ..SystemLayout::default()
                }],
            }],
        }
    }

    fn draw(layout: &Layout) -> Option<DrawList> {
        let assets = otofu_font::assets_dir()?;
        let font = SmuflFont::load_bravura(&assets).ok()?;
        Some(to_drawlist(layout, &font))
    }

    fn text_font_of(list: &DrawList, index: usize) -> &FontSpec {
        let DrawItem::Text(run) = &list.pages[0].items[index].draw else {
            panic!("item {index} is not text");
        };
        list.font_spec(run.font).expect("registered font")
    }

    fn spec(family: &str, style: FontStyle) -> FontSpec {
        FontSpec {
            kind: FontKind::Text,
            family: family.to_owned(),
            style,
        }
    }

    #[test]
    fn a_layout_without_families_registers_only_the_generic_family() {
        let layout = layout_of(vec![
            text("a", FontStyle::italic(), None),
            text("b", FontStyle::REGULAR, None),
            text("c", FontStyle::bold(), None),
            text("d", FontStyle::italic(), None),
        ]);
        let Some(list) = draw(&layout) else {
            return;
        };
        assert_eq!(list.fonts.len(), 4);
        assert_eq!(list.fonts[0].kind, FontKind::Smufl);
        assert_eq!(
            list.fonts[1..],
            [
                spec(TEXT_FONT_FAMILY, FontStyle::REGULAR),
                spec(TEXT_FONT_FAMILY, FontStyle::italic()),
                spec(TEXT_FONT_FAMILY, FontStyle::bold()),
            ]
        );
    }

    #[test]
    fn a_lyric_family_gets_a_font_of_its_own() {
        let layout = layout_of(vec![
            text("plain", FontStyle::REGULAR, None),
            text("sung", FontStyle::REGULAR, Some("Narrow")),
        ]);
        let Some(list) = draw(&layout) else {
            return;
        };
        assert_eq!(
            text_font_of(&list, 0),
            &spec(TEXT_FONT_FAMILY, FontStyle::REGULAR)
        );
        assert_eq!(text_font_of(&list, 1), &spec("Narrow", FontStyle::REGULAR));
    }
}
