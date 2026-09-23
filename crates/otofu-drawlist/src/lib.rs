//! The interface between Otofu's engraving engine and its render backends.
//!
//! A [`DrawList`] is a flat, resolution-independent description of one or more
//! pages. It deliberately carries only a handful of primitives — glyphs, lines,
//! paths and text — so that every backend (SVG, PDF, screen, platform print)
//! can implement all of them faithfully.
//!
//! # Units
//!
//! All coordinates and lengths are in **staff spaces**: the distance between
//! two adjacent staff lines. The page origin is its top-left corner and `y`
//! grows downwards. Physical units appear only on [`Page`], which states how
//! large the page is and how many millimetres one staff space measures; the
//! backend performs that conversion. No pixel value ever enters a `DrawList`.

pub mod geom;

pub use geom::{Path, PathCommand, Point, Rect, rotate_quarter_turns};

/// Millimetres per PostScript point, the unit PDF and most print pipelines use.
pub const MM_PER_POINT: f32 = 25.4 / 72.0;

/// Which kind of font a [`FontSpec`] names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum FontKind {
    /// A SMuFL music font addressed by glyph codepoint.
    Smufl,
    /// A text font used for lyrics, titles and instructions.
    Text,
}

/// How a face is cut, which is what picks one member of a family.
///
/// Only the two axes a score asks for: a marking is italic, a heading may be
/// bold, and a title is sometimes both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FontStyle {
    pub italic: bool,
    pub bold: bool,
}

impl FontStyle {
    pub const REGULAR: Self = Self {
        italic: false,
        bold: false,
    };

    pub const fn italic() -> Self {
        Self {
            italic: true,
            bold: false,
        }
    }

    pub const fn bold() -> Self {
        Self {
            italic: false,
            bold: true,
        }
    }
}

/// A font a [`DrawList`] refers to, resolved by the backend.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FontSpec {
    pub kind: FontKind,
    /// The font's family name, e.g. `Bravura`.
    pub family: String,
    /// Which cut of that family. Always regular for a music font.
    pub style: FontStyle,
}

/// Index into [`DrawList::fonts`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FontId(pub usize);

/// The ink something is drawn in.
///
/// Black is a variant of its own rather than a colour that happens to be
/// black. A printer sets black music with the black plate alone; a black
/// mixed from the other three has to register perfectly or the staff lines go
/// soft, and it is not what any engraver asks for. A backend that can say so
/// should, and one that cannot draws the same black either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Ink {
    #[default]
    Black,
    /// A colour something else named: a source that gives a note one, or an
    /// editor drawing what the reader has selected.
    Rgb { r: u8, g: u8, b: u8 },
}

impl Ink {
    /// The three channels a screen wants, black included.
    pub const fn channels(self) -> (u8, u8, u8) {
        match self {
            Self::Black => (0, 0, 0),
            Self::Rgb { r, g, b } => (r, g, b),
        }
    }

    pub const fn is_black(self) -> bool {
        matches!(self, Self::Black)
    }
}

/// How the ends of a stroked line are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LineCap {
    #[default]
    Butt,
    Round,
    Square,
}

/// How a [`Path`] is painted.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Paint {
    Fill,
    Stroke { width: f32, cap: LineCap },
}

/// Horizontal alignment of a [`DrawItem::Text`] run against its origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TextAlign {
    #[default]
    Start,
    Center,
    End,
}

/// A music glyph placed at its SMuFL origin.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Glyph {
    pub ink: Ink,
    pub font: FontId,
    pub codepoint: char,
    /// The glyph origin, which for SMuFL sits on the baseline reference the
    /// specification defines for that glyph (for a clef, the line it names).
    pub origin: Point,
    /// Scale relative to normal size; cue and grace notes use less than `1.0`.
    pub scale: f32,
    /// Counter-clockwise quarter turns about `origin`, `y` down, 0 to 3.
    ///
    /// Lets a glyph drawn to run horizontally stand upright instead, such as
    /// Bravura's `wiggleArpeggiatoUp` segments turned into a short arpeggio
    /// too narrow for the tall vertical `arpeggiato` glyph to fit.
    #[cfg_attr(feature = "serde", serde(default))]
    pub rotation: u8,
}

/// A straight stroked segment, used for staff lines, stems and barlines.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Line {
    pub ink: Ink,
    pub from: Point,
    pub to: Point,
    pub thickness: f32,
    pub cap: LineCap,
}

/// A run of text in a non-music font.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Text {
    pub ink: Ink,
    pub font: FontId,
    pub content: String,
    pub origin: Point,
    /// Cap-to-baseline size in staff spaces.
    pub size: f32,
    pub align: TextAlign,
}

/// One drawing operation.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DrawItem {
    Glyph(Glyph),
    Line(Line),
    Path { ink: Ink, path: Path, paint: Paint },
    Text(Text),
}

/// What a drawn item stands for, as whatever produced the list names it.
///
/// A number and nothing else. These are drawing primitives, and what the
/// number means is the producer's business: the engraver fills it with the
/// score's own identity, so that a front end can find every piece of ink that
/// belongs to one piece of music, and a backend writing a file passes it by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Source {
    pub id: u64,
    /// Which of several like things, where the id names a list rather than the
    /// thing itself. Zero where the id already names what is drawn.
    pub nth: u16,
}

/// A drawing operation and what it draws.
///
/// Separate from [`DrawItem`] rather than a field on each of its variants, for
/// the reason the engraver's own marks are built the same way: a field per
/// variant has to be named wherever one is made, and there is nothing about a
/// straight line that makes its identity different from a glyph's.
///
/// The source is missing where nothing in the score answers for the item. A
/// barline drawn because a system has more than one staff is the case: the
/// system is not in the score, so there is nothing for it to name.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Item {
    pub source: Option<Source>,
    pub draw: DrawItem,
}

/// The physical size of a page, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PageSize {
    pub width_mm: f32,
    pub height_mm: f32,
}

impl PageSize {
    pub const fn new(width_mm: f32, height_mm: f32) -> Self {
        Self {
            width_mm,
            height_mm,
        }
    }

    /// The same paper turned on its side, which is what a wide score is set on.
    pub const fn landscape(self) -> Self {
        Self::new(self.height_mm, self.width_mm)
    }

    pub const A3: Self = Self::new(297.0, 420.0);
    pub const A4: Self = Self::new(210.0, 297.0);
    pub const A5: Self = Self::new(148.0, 210.0);
    /// The Japanese B series, which is what sheet music is printed on there and
    /// is a different size from the ISO one of the same name.
    pub const JIS_B4: Self = Self::new(257.0, 364.0);
    pub const JIS_B5: Self = Self::new(182.0, 257.0);
    pub const LETTER: Self = Self::new(215.9, 279.4);
    pub const LEGAL: Self = Self::new(215.9, 355.6);
    pub const TABLOID: Self = Self::new(279.4, 431.8);
}

/// A single page of drawing operations.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Page {
    pub size: PageSize,
    /// How large one staff space is on paper. Together with the item
    /// coordinates this fixes the physical size of everything on the page.
    pub staff_space_mm: f32,
    pub items: Vec<Item>,
}

impl Page {
    pub fn new(size: PageSize, staff_space_mm: f32) -> Self {
        Self {
            size,
            staff_space_mm,
            items: Vec::new(),
        }
    }

    /// Adds an item that nothing in the score answers for.
    pub fn push(&mut self, draw: DrawItem) {
        self.items.push(Item { source: None, draw });
    }

    /// Adds an item, naming what it draws.
    pub fn push_from(&mut self, source: Option<Source>, draw: DrawItem) {
        self.items.push(Item { source, draw });
    }

    /// Converts a length in staff spaces to millimetres.
    pub fn to_mm(&self, staff_spaces: f32) -> f32 {
        staff_spaces * self.staff_space_mm
    }

    /// Converts a length in staff spaces to PostScript points.
    pub fn to_points(&self, staff_spaces: f32) -> f32 {
        self.to_mm(staff_spaces) / MM_PER_POINT
    }
}

/// A complete, backend-agnostic description of an engraved score.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DrawList {
    /// Fonts referenced by [`FontId`] from the pages' items.
    pub fonts: Vec<FontSpec>,
    pub pages: Vec<Page>,
}

impl DrawList {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `spec`, reusing an existing entry when the same font is
    /// already present.
    pub fn font(&mut self, spec: FontSpec) -> FontId {
        if let Some(index) = self.fonts.iter().position(|existing| *existing == spec) {
            return FontId(index);
        }
        self.fonts.push(spec);
        FontId(self.fonts.len() - 1)
    }

    pub fn font_spec(&self, id: FontId) -> Option<&FontSpec> {
        self.fonts.get(id.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_registration_is_deduplicated() {
        let mut list = DrawList::new();
        let spec = FontSpec {
            kind: FontKind::Smufl,
            family: "Bravura".into(),
            style: Default::default(),
        };
        assert_eq!(list.font(spec.clone()), FontId(0));
        assert_eq!(list.font(spec), FontId(0));
        assert_eq!(list.fonts.len(), 1);
    }

    #[test]
    fn staff_spaces_convert_to_physical_units() {
        let page = Page::new(PageSize::A4, 1.75);
        assert!((page.to_mm(4.0) - 7.0).abs() < 1e-6);
        assert!((page.to_points(4.0) - 7.0 / MM_PER_POINT).abs() < 1e-4);
    }
}
