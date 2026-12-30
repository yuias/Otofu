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
use otofu_model::{Beats, Id};
use serde::{Deserialize, Serialize};

pub use otofu_drawlist::PathCommand;

/// What a mark represents, kept so that later passes can reason about the
/// page without re-deriving it: hit-testing in an editor, selective redraw,
/// and readable regression diffs all need it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
    Fermata,
    Ornament,
    Arpeggio,
    Tremolo,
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
    OctaveLine,
    ChordSymbol,
    TrillLine,
    Fingering,
    BreathMark,
    Glissando,
    /// A scoop, plop, doit or falloff. A role of its own, since slurs and ties
    /// pass it where they make way for an articulation.
    Slide,
}

/// A music glyph placed at its SMuFL origin.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphMark {
    pub role: MarkRole,
    /// Canonical SMuFL glyph name.
    pub glyph: &'static str,
    pub position: Point,
    pub scale: f32,
    /// Counter-clockwise quarter turns about `position`, `y` down, 0 to 3. See
    /// [`otofu_drawlist::Glyph::rotation`].
    pub rotation: u8,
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
    /// A family to set the run in ahead of the document's text fonts, or
    /// `None` for the document's own. Set only where the text metrics that
    /// measured the run hold that family.
    pub family: Option<String>,
}

/// A filled or stroked shape, used where a straight line will not do.
#[derive(Debug, Clone, PartialEq)]
pub struct PathMark {
    pub role: MarkRole,
    pub path: Path,
    /// Width to stroke the outline with; filled instead when absent.
    pub stroke: Option<f32>,
}

/// The shape a mark took on the page.
#[derive(Debug, Clone, PartialEq)]
pub enum MarkKind {
    Glyph(GlyphMark),
    Line(LineMark),
    Path(PathMark),
    Text(TextMark),
}

impl MarkKind {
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

/// What in the score a mark draws.
///
/// [`MarkRole`] says which aspect of that thing is on the page, so the two
/// together name an accidental or a stem without either needing an id of its
/// own: a mark whose role is `Accidental` and whose source is a note is the
/// accidental of that note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Source {
    /// What in the score this mark belongs to.
    pub id: Id,
    /// Which of several like things, where the id names a list rather than the
    /// thing itself: the third dynamic on a chord, the second verse of a
    /// lyric. Zero when the id already names what is drawn.
    pub nth: u16,
}

impl Source {
    /// The only one of its kind belonging to `id`.
    pub fn new(id: Id) -> Self {
        Self { id, nth: 0 }
    }

    /// The `nth` of several like things belonging to `id`, counted from zero.
    pub fn nth(id: Id, nth: u16) -> Self {
        Self { id, nth }
    }

    /// The `index`th mark of `kind` on `id`, 0 for a kind there is one of.
    /// The kind takes the top four bits and the index the rest, so indices of
    /// one kind stay consecutive.
    pub fn attached(id: Id, kind: Attached, index: usize) -> Self {
        Self {
            id,
            nth: (kind as u16) << 12 | index as u16,
        }
    }

    /// What [`Source::attached`] was given, or `None` for a source naming the
    /// thing itself, a credit, or a part or group name (top four bits zero).
    pub fn attachment(self) -> Option<(Attached, usize)> {
        let kind = match self.nth >> 12 {
            1 => Attached::Articulation,
            2 => Attached::Direction,
            3 => Attached::Lyric,
            4 => Attached::Fermata,
            5 => Attached::Ornament,
            6 => Attached::Arpeggio,
            7 => Attached::Tremolo,
            8 => Attached::Fingering,
            _ => return None,
        };
        Some((kind, usize::from(self.nth & 0x0fff)))
    }
}

/// Which of an event's or a note's own marks a [`Source`] names. Each kind
/// has its own range of `nth`, so that a front end lighting one mark does
/// not light the stem, the note or another mark under the same id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Attached {
    /// An index into `Chord::articulations`, bowings, breath marks, caesuras
    /// and the curves beside a note included.
    Articulation = 1,
    /// An index into the chord's or rest's directions.
    Direction = 2,
    /// An index into `Chord::lyrics`.
    Lyric = 3,
    Fermata = 4,
    Ornament = 5,
    Arpeggio = 6,
    Tremolo = 7,
    /// On a note's id.
    Fingering = 8,
}

/// One thing drawn on a page, and what in the score it draws.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    /// What in the score this draws, where the engraver knows. Absent where it
    /// does not yet say — the field is being filled in a mark at a time.
    pub source: Option<Source>,
    pub kind: MarkKind,
}

impl Mark {
    /// What the mark represents, whichever shape it took.
    pub fn role(&self) -> MarkRole {
        self.kind.role()
    }
}

impl From<MarkKind> for Mark {
    fn from(kind: MarkKind) -> Self {
        Self { source: None, kind }
    }
}

impl From<GlyphMark> for Mark {
    fn from(mark: GlyphMark) -> Self {
        MarkKind::Glyph(mark).into()
    }
}

impl From<LineMark> for Mark {
    fn from(mark: LineMark) -> Self {
        MarkKind::Line(mark).into()
    }
}

impl From<PathMark> for Mark {
    fn from(mark: PathMark) -> Self {
        MarkKind::Path(mark).into()
    }
}

impl From<TextMark> for Mark {
    fn from(mark: TextMark) -> Self {
        MarkKind::Text(mark).into()
    }
}

/// A list of marks being written on behalf of one thing in the score.
///
/// The alternative is for every push site to restate what it is drawing, which
/// is sixty-odd chances to say nothing and no way to see that it happened. A
/// caller names the source once and pushes a block; each mark is stamped on
/// the way in.
pub struct Marks<'a> {
    into: &'a mut Vec<Mark>,
    source: Option<Source>,
}

impl<'a> Marks<'a> {
    /// Marks written on behalf of nothing in particular.
    pub fn new(into: &'a mut Vec<Mark>) -> Self {
        Self { into, source: None }
    }

    /// A list whose marks all belong to `source`.
    pub fn of(into: &'a mut Vec<Mark>, source: Source) -> Self {
        Self {
            into,
            source: Some(source),
        }
    }

    /// The same list, with everything pushed through it belonging to `source`.
    pub fn on(&mut self, source: Source) -> Marks<'_> {
        Marks {
            into: self.into,
            source: Some(source),
        }
    }

    /// The same list and the same source, to hand to something that pushes.
    pub fn reborrow(&mut self) -> Marks<'_> {
        Marks {
            into: self.into,
            source: self.source,
        }
    }

    /// What the list holds, for a mark drawn clear of those before it.
    pub(crate) fn drawn(&self) -> &[Mark] {
        self.into
    }

    /// Adds one mark, giving it this list's source unless it names its own.
    pub fn push(&mut self, mark: impl Into<Mark>) {
        let mut mark = mark.into();
        if mark.source.is_none() {
            mark.source = self.source;
        }
        self.into.push(mark);
    }
}

/// One rhythmic moment of a measure, and where it was put.
///
/// The `x` is the page's, so a column can be read without knowing which
/// measure or system it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Column {
    /// How far into the measure the moment falls, in whole notes.
    pub onset: Beats,
    pub x: f32,
}

/// One measure of one staff.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeasureLayout {
    /// Measure number as printed in the score.
    pub number: u32,
    /// Index within the score of the first measure this layout stands for. It
    /// differs from the position among the staff's layouts once an earlier
    /// run of silent measures is gathered into one, or the staff continues on
    /// a later system, and it is what an edit has to address.
    pub index: usize,
    /// Left and right edges, the right edge being where the barline is drawn.
    pub left: f32,
    pub right: f32,
    /// Where each rhythmic moment of the measure was put, in order.
    ///
    /// Stored rather than computed, which is the opposite of what a mark's
    /// bounds are, and for the opposite reason: a box can be worked out again
    /// from the mark it holds, and a column cannot be worked out from anything
    /// on the page. A rest nobody prints has a column and no mark; two chords
    /// sounding together share one. There are a handful per measure rather
    /// than a thousand per page, so keeping them costs little and is the only
    /// way back from a point on the paper to a moment in the music.
    pub columns: Vec<Column>,
    /// How long the measure is under the metre in force, which is where the
    /// last column's moment ends.
    pub length: Beats,
    /// Where the music begins, past the clef and signatures the measure
    /// states, and where it ends, short of a clef for the next one. A rest
    /// standing for the whole measure is centred between them.
    pub content_start: f32,
    pub music_right: f32,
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
    /// Where the last barline stands, and with it everything belonging to the
    /// music ends. The staff lines run on past it where the system ends by
    /// announcing a key or metre.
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
        self.shift(0.0, dy);
    }

    /// Moves the whole system right by `dx`, its edges, measures and columns
    /// along with its marks: where a page stands is only known once its
    /// systems do, so a page that sits further across the paper is moved as a
    /// whole at the end.
    pub fn translate_x(&mut self, dx: f32) {
        self.shift(dx, 0.0);
    }

    fn shift(&mut self, dx: f32, dy: f32) {
        for mark in self.marks_mut() {
            shift_mark(mark, dx, dy);
        }
        self.left += dx;
        self.right += dx;
        for staff in &mut self.staves {
            staff.top += dy;
            for measure in &mut staff.measures {
                measure.left += dx;
                measure.right += dx;
                for column in &mut measure.columns {
                    column.x += dx;
                }
            }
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

fn shift_mark(mark: &mut Mark, dx: f32, dy: f32) {
    match &mut mark.kind {
        MarkKind::Glyph(glyph) => {
            glyph.position.x += dx;
            glyph.position.y += dy;
        }
        MarkKind::Line(line) => {
            line.from.x += dx;
            line.from.y += dy;
            line.to.x += dx;
            line.to.y += dy;
        }
        MarkKind::Path(shape) => {
            shape.path = shape.path.map_points(|point| point.translate(dx, dy));
        }
        MarkKind::Text(text) => {
            text.position.x += dx;
            text.position.y += dy;
        }
    }
}

impl PageLayout {
    /// Moves everything on the page right by `dx`.
    pub fn translate_x(&mut self, dx: f32) {
        for mark in &mut self.marks {
            shift_mark(mark, dx, 0.0);
        }
        for system in &mut self.systems {
            system.translate_x(dx);
        }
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
