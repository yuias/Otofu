//! The engraved geometry of a score.
//!
//! A [`Layout`] is the result of engraving and the input to every render
//! backend. It keeps the structure of the score — pages, systems, staves,
//! measures — while carrying fully resolved positions, so that a backend never
//! has to know a rule of music notation and an editor can still ask what a mark
//! on the page belongs to.
//!
//! All coordinates are in staff spaces measured from the top-left of the page,
//! `y` growing downwards, matching the drawing layer.

use otofu_drawlist::{FontStyle, PageSize, Path, Point, TextAlign};

pub use otofu_drawlist::PathCommand;

/// What a mark represents, kept so that later passes can reason about the
/// page without re-deriving it: hit-testing in an editor, selective redraw,
/// and readable regression diffs all need it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkRole {
    StaffLine,
    Clef,
    KeySignature,
    TimeSignature,
    Notehead,
    Accidental,
    AugmentationDot,
    Stem,
    Flag,
    Beam,
    LedgerLine,
    Rest,
    Barline,
    Brace,
    Bracket,
    Articulation,
    Tie,
    Slur,
    Tuplet,
    Heading,
    MeasureNumber,
    PartName,
    GroupName,
    Lyric,
    Ending,
    Direction,
    Hairpin,
    Pedal,
}

/// A music glyph placed at its SMuFL origin.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphMark {
    pub role: MarkRole,
    /// Canonical SMuFL glyph name.
    pub glyph: &'static str,
    pub position: Point,
    pub scale: f32,
}

/// A straight stroked segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineMark {
    pub role: MarkRole,
    pub from: Point,
    pub to: Point,
    pub thickness: f32,
}

/// A run of text in a non-music font.
#[derive(Debug, Clone, PartialEq)]
pub struct TextMark {
    pub role: MarkRole,
    pub content: String,
    pub position: Point,
    pub size: f32,
    pub align: TextAlign,
    /// Which cut of the text family sets it.
    pub style: FontStyle,
}

/// A filled or stroked shape, used where a straight line will not do.
#[derive(Debug, Clone, PartialEq)]
pub struct PathMark {
    pub role: MarkRole,
    pub path: Path,
    /// Width to stroke the outline with; filled instead when absent.
    pub stroke: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    Glyph(GlyphMark),
    Line(LineMark),
    Path(PathMark),
    Text(TextMark),
}

impl Mark {
    /// What the mark represents, whichever shape it took.
    pub fn role(&self) -> MarkRole {
        match self {
            Self::Glyph(mark) => mark.role,
            Self::Line(mark) => mark.role,
            Self::Path(mark) => mark.role,
            Self::Text(mark) => mark.role,
        }
    }
}

/// One measure of one staff.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeasureLayout {
    /// Measure number as printed in the score.
    pub number: u32,
    /// Left and right edges, the right edge being where the barline is drawn.
    pub left: f32,
    pub right: f32,
    pub marks: Vec<Mark>,
}

/// One staff within a system, spanning the whole system width.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StaffLayout {
    /// Index of the part this staff belongs to.
    pub part: usize,
    /// Index of the staff within that part.
    pub staff: usize,
    /// Vertical position of the topmost staff line.
    pub top: f32,
    /// Everything drawn against this staff rather than within one of its
    /// measures: the five staff lines, and the marks that run across measure
    /// boundaries — ties, slurs, lyrics, dynamics, words, hairpins and pedals.
    ///
    /// Coordinates are the page's, not the staff's, so a mark here may reach
    /// anywhere; what it belongs to decides which list it goes in.
    pub marks: Vec<Mark>,
    pub measures: Vec<MeasureLayout>,
}

/// A horizontal band holding one measure range of every staff.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SystemLayout {
    pub left: f32,
    pub right: f32,
    pub staves: Vec<StaffLayout>,
    /// Marks spanning the system as a whole, such as the brace joining staves.
    pub marks: Vec<Mark>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageLayout {
    pub size: PageSize,
    pub staff_space_mm: f32,
    /// Page-level marks such as the title block.
    pub marks: Vec<Mark>,
    pub systems: Vec<SystemLayout>,
}

/// A fully engraved score.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layout {
    pub pages: Vec<PageLayout>,
}

impl SystemLayout {
    /// Every mark the system draws, its staves included.
    pub fn marks(&self) -> impl Iterator<Item = &Mark> {
        self.marks
            .iter()
            .chain(self.staves.iter().flat_map(|staff| {
                staff.marks.iter().chain(
                    staff
                        .measures
                        .iter()
                        .flat_map(|measure| measure.marks.iter()),
                )
            }))
    }

    /// Moves the whole system down the page by `dy`.
    ///
    /// Systems are laid out at the origin and moved into place once their real
    /// height is known, because how much room a system needs depends on what it
    /// happens to contain rather than on the number of staves alone.
    pub fn translate(&mut self, dy: f32) {
        for mark in self.marks_mut() {
            match mark {
                Mark::Glyph(glyph) => glyph.position.y += dy,
                Mark::Line(line) => {
                    line.from.y += dy;
                    line.to.y += dy;
                }
                Mark::Path(shape) => {
                    shape.path = shape.path.map_points(|point| point.translate(0.0, dy));
                }
                Mark::Text(text) => text.position.y += dy,
            }
        }
        for staff in &mut self.staves {
            staff.top += dy;
        }
    }

    fn marks_mut(&mut self) -> impl Iterator<Item = &mut Mark> {
        self.marks
            .iter_mut()
            .chain(self.staves.iter_mut().flat_map(|staff| {
                staff.marks.iter_mut().chain(
                    staff
                        .measures
                        .iter_mut()
                        .flat_map(|measure| measure.marks.iter_mut()),
                )
            }))
    }
}

impl Layout {
    /// Every mark on `page`, in drawing order.
    ///
    /// Marks are stored where they belong structurally rather than in one flat
    /// list, so backends use this to walk them.
    pub fn page_marks(page: &PageLayout) -> impl Iterator<Item = &Mark> {
        page.marks
            .iter()
            .chain(page.systems.iter().flat_map(|system| {
                system
                    .marks
                    .iter()
                    .chain(system.staves.iter().flat_map(|staff| {
                        staff.marks.iter().chain(
                            staff
                                .measures
                                .iter()
                                .flat_map(|measure| measure.marks.iter()),
                        )
                    }))
            }))
    }
}
