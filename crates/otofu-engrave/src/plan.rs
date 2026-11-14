//! Turning a score into positioned page geometry.
//!
//! The engraver works in four steps. It first resolves the attributes in force
//! at every measure, then measures each measure's natural width from a shared
//! rhythmic grid, then breaks the measures into systems and systems into pages,
//! and finally emits the marks. Keeping measurement separate from emission is
//! what makes justification possible: the same measure is measured once and
//! drawn at whatever width the system ends up giving it.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use otofu_drawlist::{FontStyle, PageSize, Path, Point, Rect, TextAlign};
use otofu_model::{
    Accidental, Arpeggio, Barline, Beats, Chord, Clef, ClefShape, Direction, DirectionAlign,
    DirectionKind, Duration, EndingStop, Event, EventAt, Fermata, Grace, GroupSymbol, Hairpin, Id,
    Key, Located, LyricAlign, Measure, MeasureAttributes, Note, NoteValue, OrnamentKind, Part,
    PartGroup, Placement, Rest, RollDirection, Score, ScoreInfo, Spanner, SpannerKind,
    StemDirection, Syllabic, TimeSignature, TimeSymbol, TupletBracket, TupletNumber, Voice,
};

use crate::beam;
use crate::hit::{self, path_points};
use crate::key;
use otofu_font::TextMetrics;

use crate::layout;
use crate::layout::{
    GlyphMark, Layout, LineMark, Mark, MarkKind, MarkRole, Marks, MeasureLayout, PageLayout,
    PathMark, Source, StaffLayout, SystemLayout, TextMark,
};
use crate::metrics::{Metrics, flag_glyph, time_digit_glyph, tuplet_digit_glyph};
use crate::skyline::{
    SKYLINE_COLUMN, Skyline, TextDepth, columns_to, for_each_chord, marks_skyline,
    skyline_clearance, system_skyline,
};
use crate::spacing::{Clearance, Spacing, SpacingRule};
use crate::staffpos::{self, MIDDLE_POSITION, STAFF_LINES};
use crate::tuplet;

/// Page margins, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Margins {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Default for Margins {
    fn default() -> Self {
        Self {
            top: 20.0,
            right: 15.0,
            bottom: 20.0,
            left: 15.0,
        }
    }
}

/// What a page does when its music will not fit between its margins.
///
/// Music does not stop at the staff: a run of ledger lines, a beam over a high
/// chord or a dynamic under a low one reaches past it, and how far cannot be
/// known before the page is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Overflow {
    /// Let it run into the margin rather than change the size of the music.
    Allow,
    /// Close gaps first, then shrink every staff until the music fits, but
    /// never past this fraction of the nominal staff size. A page closes its
    /// gaps, down to the floors of [`SystemStyle::least_gaps`], where that
    /// saves the score a page. Where even that is not enough, a page takes one
    /// fewer system instead. The exception is a system taller than a whole
    /// page: a page cannot drop below one system, so it is fitted instead as
    /// described on [`SystemStyle::least_gaps`].
    Shrink { least_scale: f32 },
}

impl Default for Overflow {
    fn default() -> Self {
        // A fifth smaller is about as far as a staff can shrink before it stops
        // matching the rest of a set of parts.
        Self::Shrink { least_scale: 0.8 }
    }
}

/// The paper a score is printed on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageStyle {
    pub size: PageSize,
    pub margins: Margins,
    pub overflow: Overflow,
}

impl Default for PageStyle {
    fn default() -> Self {
        Self {
            size: PageSize::A4,
            margins: Margins::default(),
            overflow: Overflow::default(),
        }
    }
}

/// How large the music is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StaffStyle {
    /// The physical size of one staff space, which sets the size of everything
    /// else on the page.
    pub space_mm: f32,
}

impl Default for StaffStyle {
    fn default() -> Self {
        Self {
            // A common size for a single-instrument part or a piano score; a
            // full orchestral score uses a smaller value so that twenty staves
            // still fit on a page.
            space_mm: 1.75,
        }
    }
}

/// How many systems a page is allowed to hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SystemsPerPage {
    /// As many as fit.
    #[default]
    Fit,
    /// No more than this many, however much room is left over. Useful for a
    /// score whose pages should all look alike even where one page could have
    /// squeezed in another system.
    AtMost(usize),
}

/// Which of a system's staves a source's own "hide empty staves" mark, or
/// Otofu's own judgement, may leave out because they have nothing to play in
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HideEmptyStaves {
    /// Every system shows every staff.
    Never,
    /// A part is left out of a system where the source file hid its staves
    /// in every measure of that system and they are empty there.
    #[default]
    AsSource,
    /// As `AsSource`, and also every part whose staves are empty in a
    /// system, except in the first system.
    Always,
}

/// Where systems break.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SystemBreaks {
    /// Otofu fills each system with as many measures as fit.
    #[default]
    Own,
    /// A system starts wherever the source file started one. A source
    /// system too wide for the line is still split where it overflows.
    AsSource,
}

/// How the staves and systems of a page are stacked.
///
/// The gaps are measured staff line to staff line, and only read correctly as
/// a hierarchy: two staves of one instrument sit closer together than two
/// instruments of one family, which sit closer than two families, which sit
/// closer than two systems. A score that declares no families uses the one gap
/// between instruments throughout.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemStyle {
    /// Between two staves of one instrument, such as a piano's grand staff.
    pub staff_gap: f32,
    /// Between two instruments the score brackets together.
    pub part_gap: f32,
    /// Between two bracketed families, such as the woodwind and the brass.
    pub group_gap: f32,
    /// Smallest gap between two systems.
    pub gap: f32,
    /// How far that gap may open up when a page's systems are spread to fill
    /// it. Keeping a ceiling stops a page holding one or two systems from
    /// pulling them to opposite edges.
    pub max_gap: f32,
    pub per_page: SystemsPerPage,
    /// Whether the final system is always stretched to the full width like the
    /// others, however little of the line it holds.
    ///
    /// Even where this is off, a final system is still stretched where
    /// stretching it could not read as a mistake: where it is also the only
    /// system, or where it is already close to full — see
    /// [`justify_last_from`](Self::justify_last_from).
    pub justify_last: bool,
    /// How much of the line a natural-width final system must already fill,
    /// as a fraction, before it is stretched to the full width anyway.
    ///
    /// A final system one bar short of the margin reads as engraved once
    /// stretched to it; one holding a single short bar reads as a mistake
    /// stretched the same way. This is where that line is drawn.
    pub justify_last_from: f32,
    /// How a justified system's width is shared among its measures.
    pub measure_widths: MeasureWidthMode,
    /// How far each kind of gap may close up, in staff spaces. A page closes
    /// its staves and the systems between them down to these floors where that
    /// saves the score a page, and the pages that need not close stay as they
    /// are. A system too tall for the page closes up to them before the whole
    /// score is made smaller instead. A gap set below its floor is never
    /// closed or widened by it. Under `Overflow::Allow` nothing closes.
    pub least_gaps: GapFloors,
    /// Which staves a system may leave out.
    pub hide_empty: HideEmptyStaves,
    /// Where systems break.
    pub breaks: SystemBreaks,
    /// The smallest factor a system's spacing curve may be scaled by to fit
    /// more measures on a line, below its natural (factor 1) widths. Ink
    /// never moves closer than it would at factor 1 — only the curve
    /// compresses, never a floor. 1.0 never compresses.
    pub least_stretch: f32,
}

/// How a justified system's width is shared among its measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MeasureWidthMode {
    /// One stretch factor for the whole system, so a measure's share of the
    /// extra width grows with how much music it already holds.
    #[default]
    Proportional,
    /// Every measure targets an equal width, so a measure holding a whole
    /// note and one holding a run of thirty-seconds take the same space.
    Equal,
}

impl Default for SystemStyle {
    fn default() -> Self {
        Self {
            // Measured from engraved piano scores, where the two halves of a
            // grand staff sit a little over two staff heights apart and the
            // systems roughly twice that. Anything tighter and the two hands
            // read as one staff; anything looser and they stop reading as one
            // instrument.
            staff_gap: 9.5,
            part_gap: 12.0,
            group_gap: 15.0,
            gap: 13.0,
            max_gap: 22.0,
            per_page: SystemsPerPage::Fit,
            // A short final system stretched across the page reads as a
            // mistake, so it is left at its natural width unless it is the
            // only system or is already most of the way to full.
            justify_last: false,
            justify_last_from: 0.6,
            measure_widths: MeasureWidthMode::Proportional,
            least_gaps: GapFloors::default(),
            // Honours what an imported source already chose to hide; Otofu's
            // own line breaks never hide a staff by themselves unless asked.
            hide_empty: HideEmptyStaves::AsSource,
            breaks: SystemBreaks::Own,
            // Measured against imported scores that carry their own system
            // breaks: the share of source systems Otofu keeps whole plateaus
            // across a wide range of floors, including this one, so nothing
            // is gained by going lower; a higher floor in that plateau also
            // leaves a system Otofu breaks by itself (`SystemBreaks::Own`,
            // packed greedily to the floor) less cramped.
            least_stretch: 0.65,
        }
    }
}

/// The least each kind of gap may close to, in staff spaces, staff line to
/// staff line, when a system too tall for the page or a page taking another
/// system closes its gaps. A gap set smaller than its floor is never closed
/// and never widened by it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GapFloors {
    /// Between two staves of one instrument.
    pub staff: f32,
    /// Between two instruments of one family.
    pub part: f32,
    /// Between two families.
    pub group: f32,
    /// Between two systems; only a page closing up reads it.
    pub system: f32,
}

impl Default for GapFloors {
    fn default() -> Self {
        // The tightest distances measured in scores engraved by a major
        // notation program: 4.5 between a grand staff's halves, 6.5 between
        // instruments, 7.7 between systems. No measurement separates families
        // from instruments, so families take the system floor, which keeps
        // staff < part <= group <= system at the floors as well.
        Self {
            staff: 4.5,
            part: 6.5,
            group: 7.7,
            system: 7.7,
        }
    }
}

/// What a gap set to `nominal` may close to, given its saved floor: the floor,
/// read as 0 if negative and as `fallback` (the default floor of that kind) if
/// not finite, but never more than `nominal` itself.
fn least_gap(floor: f32, fallback: f32, nominal: f32) -> f32 {
    let floor = if floor.is_finite() {
        floor.max(0.0)
    } else {
        fallback
    };
    floor.min(nominal)
}

/// Which measures print their number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MeasureNumbers {
    None,
    /// The first measure of every system, which is what a printed score does:
    /// enough to find a bar from a rehearsal note, not enough to clutter.
    #[default]
    SystemStart,
    /// Every measure whose number divides by this, in addition to the first of
    /// each system.
    Every(u32),
}

/// How measure numbers are printed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MeasureNumberStyle {
    pub show: MeasureNumbers,
    /// Height of the digits, in staff spaces.
    pub size: f32,
    /// Space between the top staff line and the bottom of the digits.
    ///
    /// Enough to clear the clef a system reprints, which is what a number
    /// opening a system stands over.
    pub gap: f32,
    /// How far into a system the number opening it is set, in staff spaces.
    pub indent: f32,
}

impl Default for MeasureNumberStyle {
    fn default() -> Self {
        Self {
            show: MeasureNumbers::default(),
            // Measured off the reference, whose numbers stand about two staff
            // spaces into the system and about two above its top line.
            size: 1.7,
            gap: 1.9,
            indent: 2.1,
        }
    }
}

/// How an ending the source leaves open is finished.
///
/// A last-time bar is written open, because there is nothing after it to
/// separate it from. Whether that is drawn open is a habit rather than a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LeftOpenEnding {
    /// The bracket stops where the bar does, which is what the source said.
    #[default]
    NoHook,
    /// Turned down like a closed ending, so that every bracket ends alike.
    Hooked,
}

/// How the brackets over repeated endings are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EndingStyle {
    pub left_open: LeftOpenEnding,
}

/// Everything that controls how a score is laid out on paper.
///
/// Grouped the way a reader would change them: the paper, how large the music
/// is drawn on it, how the staves and systems stack, and how the notes inside a
/// measure are spread. The grouping is what a saved score setting would mirror,
/// so that a house style can be described once and applied to any score.
///
/// Every setting stands in for itself when a file does not carry it. A setting
/// left out is one the file has nothing to say about, and the answer to that is
/// the default rather than a refusal: these are how a score is drawn, not what
/// it says, and a file written before a setting existed is not a broken one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EngraveOptions {
    pub page: PageStyle,
    pub staff: StaffStyle,
    pub system: SystemStyle,
    /// Horizontal spacing of the notes inside a measure.
    pub spacing: Spacing,
    pub endings: EndingStyle,
    pub measure_numbers: MeasureNumberStyle,
    pub heading: HeadingStyle,
    pub part_names: PartNameStyle,
    pub lyrics: LyricStyle,
    pub rests: RestStyle,
    /// Which of the score's parts to engrave.
    pub parts: Parts,
}

/// Which parts an engraving covers.
///
/// Extracting a part is a view of the score rather than a copy of it: the same
/// measures, engraved with fewer of them shown. Nothing is duplicated, so
/// nothing can drift out of step with the score it came from.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum Parts {
    #[default]
    All,
    /// Just these, by index into the score, taken in the score's own order.
    Only(Vec<usize>),
}

impl Parts {
    fn covers(&self, part: usize) -> bool {
        match self {
            Self::All => true,
            Self::Only(parts) => parts.contains(&part),
        }
    }
}

/// How the rests of a silent stretch are written.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RestStyle {
    /// Whether consecutive measures silent on every staff are gathered into one
    /// multi-measure rest.
    ///
    /// Safe to leave on: nothing is gathered unless the whole score rests, so a
    /// full score is untouched and only an extracted part or a solo piece ever
    /// sees it. A house that never consolidates at all turns it off.
    pub consolidate: bool,
    /// Cap height of the count written over the bar, in staff spaces.
    pub count_size: f32,
    /// Width of the bar itself, in staff spaces, before the system stretches
    /// it. Fixed rather than grown with the count: a rest of thirty measures is
    /// not thirty times the width of one, and the number says how long it is.
    pub h_bar_width: f32,
}

impl Default for RestStyle {
    fn default() -> Self {
        Self {
            consolidate: true,
            count_size: 2.0,
            h_bar_width: 8.0,
        }
    }
}

/// Where a word broken by a system break is hyphenated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BrokenWordHyphen {
    /// At the end of the line holding the first half, and nowhere else. The
    /// next line opens with the rest of the word alone.
    #[default]
    LineEndOnly,
    /// At both ends, so the line carrying the rest opens with one as well.
    BothEnds,
}

/// The words sung under a staff.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricStyle {
    /// Cap height of the syllables, in staff spaces.
    pub size: f32,
    /// Space between the staff's lowest ink and the first verse's baseline.
    /// Where `first_baseline` fixes the verses, it is also the least distance
    /// from the sung staff's ink beneath a verse to that verse's baseline.
    pub gap: f32,
    /// Distance from one verse's baseline to the next.
    pub verse_gap: f32,
    /// Smallest gap between two syllables of different words.
    pub separation: f32,
    pub broken_word: BrokenWordHyphen,
    /// Where a house fixes the first verse: its baseline, in staff spaces
    /// below the staff's top line, with later verses `verse_gap` apart by verse
    /// number. `None` stacks the verses below the staff's lowest ink.
    #[serde(default)]
    pub first_baseline: Option<f32>,
    /// The family to set lyrics in ahead of the document's text fonts, where
    /// the fonts at hand include it; `None` sets them like any other text.
    #[serde(default)]
    pub family: Option<String>,
}

impl Default for LyricStyle {
    fn default() -> Self {
        Self {
            size: 1.7,
            gap: 2.4,
            verse_gap: 2.6,
            separation: 0.4,
            broken_word: BrokenWordHyphen::default(),
            first_baseline: None,
            family: None,
        }
    }
}

/// Whether the names of the parts are written beside the systems.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartNames {
    /// Where naming them tells the reader something: a score of several parts.
    /// A piano piece does not need the word Piano over it.
    #[default]
    WhenSeveral,
    Always,
    Never,
}

/// The names written beside the systems, and the room they take.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PartNameStyle {
    pub show: PartNames,
    /// Cap height of the names, in staff spaces.
    pub size: f32,
    /// Space between a name and whatever the system already reaches on its
    /// left.
    pub gap: f32,
    /// How far the first system is set in even where nothing is written beside
    /// it, in staff spaces.
    ///
    /// Otofu's default sets a first system in whether or not it is labelled;
    /// it is what tells a reader that the music begins here. An imported score
    /// takes its source's first-system margin instead, which may be 0. Names
    /// wider than this still push the first system in.
    pub first_indent: f32,
}

impl Default for PartNameStyle {
    fn default() -> Self {
        Self {
            show: PartNames::default(),
            size: 2.0,
            gap: 1.0,
            // Measured off the reference, which sets its first system in by
            // about 8.7 mm.
            first_indent: 5.7,
        }
    }
}

/// The block of text standing above the first system of the first page.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeadingStyle {
    /// How much room the block takes, in staff spaces, when what it holds fits.
    ///
    /// Reserved rather than measured: where the music starts is part of a
    /// page's design, and a score with a short title should not begin higher
    /// up the page than one with a longer title. A block holding more than
    /// fits grows by what `gap` and `clearance` ask for. A page whose block is
    /// empty keeps none of it.
    pub height: f32,
    /// Least distance from the block's last baseline down to the first staff
    /// line, so a block with a subtitle and credits does not sit on the staff.
    pub gap: f32,
    /// Least distance from the block's last baseline down to the first
    /// system's topmost ink, such as a tempo mark or a tuplet number.
    ///
    /// Measured from the baseline, so it includes the descenders of the last
    /// line.
    pub clearance: f32,
    /// Cap height of the title.
    pub title_size: f32,
    /// Cap height of the composer's name and whatever else is credited beside
    /// it.
    pub credit_size: f32,
    /// Cap height of the rights line, drawn in the bottom margin of the first
    /// page below the music.
    pub copyright_size: f32,
}

impl Default for HeadingStyle {
    fn default() -> Self {
        Self {
            // Measured off the reference, which keeps about 26 mm above the
            // first system of a first page and about half that on every page
            // after it.
            height: 15.0,
            // The reference leaves about three and a half spaces between the
            // composer's baseline and the first staff line.
            gap: 4.0,
            clearance: 1.5,
            title_size: 4.0,
            credit_size: 2.0,
            copyright_size: 1.4,
        }
    }
}

/// Space kept between a measure's left edge and its first symbol.
///
/// The reference engraver leaves about one space from a barline's ink to the
/// first music ink of the next measure, whatever the stretch and whether the
/// measure opens on a note, a rest, an accidental or a new time signature;
/// the same holds at a system's start, from the opening line to the clef.
const MEASURE_START_PADDING: f32 = 1.0;
/// The start padding a syllable-led first column was tuned against. The
/// column's lyric lead already includes the gap the reference keeps before a
/// syllable, so it is reduced by the padding gained since (see
/// [`Column::first_lead`]).
const LYRIC_START_PADDING: f32 = 0.6;
/// Space kept after the last symbol of a measure, before the barline.
///
/// Added on top of the room the last note's duration already takes: the
/// reference engraver puts the barline that duration's space plus about a
/// fifth of a space after the last note, so little more is needed here.
const MEASURE_END_PADDING: f32 = 0.3;
/// Space between a measure prefix's clef and the symbol after it.
const PREFIX_GAP: f32 = 1.0;
/// Space after a key signature that a time signature follows, and after the
/// last symbol of a prefix before the music.
///
/// The reference engraver leaves about 1.6 spaces of ink from the last prefix
/// glyph to the first note (1.5 to 1.9 after a time signature, 1.9 after a
/// key, medium confidence) and about 1.7 from a key to a time signature. The
/// glyphs' own side bearings and the first column's lead account for the
/// rest, so the gap itself is a little less. A clef followed by a key or time
/// signature stays at [`PREFIX_GAP`], which already matches.
const PREFIX_END_GAP: f32 = 1.5;

/// Space kept between an ending's bracket and whatever it clears.
const ENDING_GAP: f32 = 1.0;
/// How far an ending's bracket turns down at an end it closes.
const ENDING_HOOK: f32 = 1.5;
/// Height of the numbers written inside an ending's bracket.
const ENDING_SIZE: f32 = 1.6;
/// Space between the bracket and the numbers it holds.
const ENDING_TEXT_GAP: f32 = 0.4;

/// Cap height of the count over a repeat played more than twice.
const REPEAT_COUNT_SIZE: f32 = 1.6;

/// Gap between a repeat's count and whatever it stands clear of.
const REPEAT_COUNT_GAP: f32 = 0.6;

/// SMuFL's dots for a repeat barline, drawn as one glyph for a five-line staff.
const REPEAT_DOTS: &str = "repeatDots";

/// Space between a key change's cancelling naturals and its new signature.
const KEY_CANCEL_GAP: f32 = 0.4;
/// Smallest gap between the body of one column and the next column's symbols.
const COLUMN_GAP: f32 = 0.4;
/// Extra lead in front of a two-chord tremolo's second chord, fixed rather
/// than derived from a minimum so spacing never feeds back on itself.
const TREMOLO_PAIR_LEAD: f32 = 1.0;
/// Gap between a notehead and its first augmentation dot.
const DOT_GAP: f32 = 0.3;
/// Gap between an accidental and whatever stands to its right.
const ACCIDENTAL_GAP: f32 = 0.16;

/// How large a grace note is drawn beside a full-sized one.
///
/// The conventional reduction, and this project's own value: no reference to
/// hand carries a grace note to measure against.
const GRACE_SCALE: f32 = 0.6;

/// Gap between the right ink edge of one grace head and the left edge of the
/// next. Finale leaves 0.55 to 0.57 sp across its references (median 0.567).
const GRACE_STEP_GAP: f32 = 0.55;

/// Gap from the right ink edge of the last grace head to the leftmost ink of
/// the note it ornaments, which is its arpeggio, accidental or notehead.
/// Finale leaves about 0.90 sp across its references (median 0.904).
const GRACE_PRINCIPAL_GAP: f32 = 0.9;

/// How far the acciaccatura's stroke reaches either side of the stem it cuts.
const GRACE_SLASH_REACH: f32 = 0.55;
/// Stem length for a note near the staff, measured from the notehead anchor.
const STEM_LENGTH: f32 = 3.5;
/// Length of the beam stub a lone short note inside a group receives.
const HOOK_LENGTH: f32 = 1.0;
/// Space between a brace and the staves it encloses.
const BRACE_GAP: f32 = 0.4;

/// Space between one group symbol and the next one further out.
const GROUP_GAP: f32 = 0.4;
/// Horizontal clearance between a tie and the noteheads it joins.
const TIE_GAP: f32 = 0.2;
/// How far a tie stub reaches when its partner is on another system.
const TIE_STUB: f32 = 1.5;

/// Distance from a notehead to the end of a slur.
const SLUR_GAP: f32 = 0.5;
/// How far above a grace's stem tip the slur to a note on another staff starts,
/// as Finale sets it.
const GRACE_SLUR_LIFT: f32 = 1.0;
/// How far left of the notehead it leads into that slur ends.
const GRACE_SLUR_END_GAP: f32 = 0.4;

/// How far a slur reaches when its partner is on another system.
const SLUR_STUB: f32 = 2.5;

/// Space between the ink of a staff and a line of words or a chord name set on
/// its row.
///
/// Measured from the row's baseline, and text hangs entirely above it: the
/// descenders of a row below a staff are not counted, so the letters stand
/// about 0.6 off the ink beside them.
const DIRECTION_GAP: f32 = 1.2;

/// Space between the ink beside a row and a dynamic, a hairpin or a pedal mark
/// on it.
///
/// Finale's median for dynamics, measured on its own engravings; pedal lines
/// are held to the same clearance. A row of several kinds stands where each of
/// its items clears the ink by its own clearance (see [`direction_clearance`]).
const DYNAMIC_CLEARANCE: f32 = 0.9;

/// How far a hairpin's ink stands from the ink beside its row: Finale's median
/// for rows holding a hairpin, which it sets nearer the staff than a dynamic.
const HAIRPIN_CLEARANCE: f32 = 0.55;

/// Height of the letters a word of instruction is set in.
const WORDS_SIZE: f32 = 1.7;

/// The chord name's text size, a cap height in staff spaces like `WORDS_SIZE`.
const HARMONY_SIZE: f32 = WORDS_SIZE * 1.25;
/// Space between the chord-name row and the row of words above it.
const HARMONY_ROW_GAP: f32 = 0.5;

/// How far a hairpin opens at its wide end.
const HAIRPIN_SPREAD: f32 = 1.5;

/// How far a hairpin reaches when its partner is on another system.
const HAIRPIN_STUB: f32 = 4.0;

/// Space kept between a hairpin and a dynamic mark beside it, and between a
/// stub and the system's edges. Elsewhere a hairpin end stands at its moment,
/// as the source's engraving draws it.
const HAIRPIN_GAP: f32 = 0.6;

/// How far below the dynamics the pedal marks run.
///
/// A row of their own, because a pedal belongs to the hands rather than to the
/// phrase and a reader follows the two separately.
const PEDAL_ROW: f32 = 2.6;

/// Height of the hooks that turn a pedal line into a bracket.
const PEDAL_HOOK: f32 = 0.8;

/// Depth of the notch a bracket makes where the pedal is retaken.
const PEDAL_NOTCH: f32 = 0.7;

/// Half the width of that notch.
const PEDAL_NOTCH_HALF: f32 = 0.35;

/// Space kept between an octave line's sign and the staff ink it clears.
const OCTAVE_LINE_GAP: f32 = 1.0;

/// Length of one dash of an octave line.
const OCTAVE_DASH: f32 = 1.0;

/// Gap between two dashes of an octave line, and between the sign and the
/// first dash.
const OCTAVE_DASH_GAP: f32 = 0.5;

/// Height of the hook that turns an octave line's end towards the staff.
const OCTAVE_HOOK: f32 = 1.0;

/// How far a slur may arch to clear the notes underneath it.
///
/// Past this the curve stops being read as one gesture, and the answer a real
/// engraver reaches for is to break the phrase rather than to arch further.
const MAX_SLUR_HEIGHT: f32 = 4.0;
/// Clearance between a tuplet's bracket and the notes it covers.
const TUPLET_GAP: f32 = 1.0;
/// Length of the hook turned down at each end of a tuplet bracket.
const TUPLET_HOOK: f32 = 0.75;
/// Least space left between a staff's ink and the lines of the staff next to it,
/// and between the last ink on a page and its footer.
const INK_CLEARANCE: f32 = 1.0;

/// Least space left between the ink of two systems that would otherwise touch.
/// Finale places systems at fixed distances with no clearance rule; its least
/// gap between the ink of two systems is 0.31, so a smaller value never pushes
/// systems apart where it left them.
const SYSTEM_CLEARANCE: f32 = 0.3;

/// Least space left between the words sung under a staff and the ink of the
/// staff below. Finale's staff distances are fixed, so this is a tolerance: its
/// tight cases come to 0.42-0.44, and at this value 2 of its 31 staff pairs
/// would be widened.
const VERSE_CLEARANCE: f32 = 0.45;
/// Space left either side of a tuplet's number, where the bracket breaks.
const TUPLET_NUMBER_GAP: f32 = 0.4;

/// How far above and below the middle line a multi-measure rest's serifs reach.
const H_BAR_SERIF: f32 = 1.0;

/// Gap between the top staff line and the bottom of a rest's count.
const REST_COUNT_GAP: f32 = 1.0;

/// The sign between the groups of an additive metre.
const TIME_PLUS: &str = "timeSigPlus";

/// The attributes in force for one staff at one measure, and whether each of
/// them has to be printed there.
///
/// Not `Copy`, for the same reason [`MeasureAttributes`] is not.
#[derive(Debug, Clone)]
struct StaffAttributes {
    clef: Clef,
    key: Key,
    /// The key in force before this measure, which is what a key change has to
    /// cancel.
    previous_key: Key,
    time: TimeSignature,
    clef_changed: bool,
    key_changed: bool,
    time_changed: bool,
    /// Clef changes inside the measure, by onset, ascending; the measure's own
    /// `clef` is what stands before the first of them.
    changes: Vec<(Beats, Clef)>,
}

impl StaffAttributes {
    /// The clef a note starting at `onset` is read in.
    fn clef_at(&self, onset: Beats) -> Clef {
        self.changes
            .iter()
            .rev()
            .find(|(at, _)| *at <= onset)
            .map_or(self.clef, |(_, clef)| *clef)
    }
}

/// Identifies one staff of one part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StaffKey {
    part: usize,
    staff: usize,
}

/// How one event is read and where it is drawn: the clef in force at its
/// onset, the top of the staff it is drawn on, and how many octaves an
/// octave line displaces its notes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Reading {
    clef: Clef,
    staff_top: f32,
    /// Positive: drawn that many octaves lower than written (an 8va line).
    octaves: i8,
    /// The chord's `staff_shift` as it actually took effect: 0 for a rest, for
    /// an unshifted chord, and for a shift [`shift_target`] refused (it leaves
    /// the part). Every site that cares whether a chord is drawn on another
    /// staff reads this rather than `Chord::staff_shift` directly, so a
    /// refused shift is treated as no shift everywhere, not just in `staff_top`.
    shift: i8,
}

impl Reading {
    fn position(&self, note: &Note) -> i32 {
        staffpos::note_position(&self.clef, note) - 7 * i32::from(self.octaves)
    }
    fn y(&self, note: &Note) -> f32 {
        self.staff_top + staffpos::offset(self.position(note))
    }
}

/// What building the table needs from the system being laid out.
struct ReadingContext<'a> {
    staves: &'a [StaffKey],
    attributes: &'a [Vec<StaffAttributes>],
    /// Index of the staff whose measure is read, within `staves`.
    staff_index: usize,
    /// Index of the measure within the score.
    index: usize,
    /// Top of every staff of the system, by `staves` index; empty where the
    /// caller has no vertical layout yet (`plan_measure`), in which case
    /// `staff_top` is 0.0 and only positions may be read.
    staff_tops: &'a [f32],
    /// How many octaves an octave line displaces each chord it covers, keyed
    /// by chord id. Built once per score by [`octave_displacements`].
    octaves: &'a HashMap<Id, i8>,
}

/// The staff a chord shifted by `shift` away from `staff_index` is drawn on,
/// or `None` when the shift is zero or lands outside `staves` or outside the
/// part `staff_index` belongs to — a shift that leaves the part draws as if
/// it were zero, per [`Chord::staff_shift`].
fn shift_target(staves: &[StaffKey], staff_index: usize, shift: i8) -> Option<usize> {
    if shift == 0 {
        return None;
    }
    let target = staff_index as isize + isize::from(shift);
    let target = usize::try_from(target).ok()?;
    let home = staves.get(staff_index)?;
    let candidate = staves.get(target)?;
    (candidate.part == home.part).then_some(target)
}

/// The staff a grace is drawn on, when that is not the staff its chord is
/// drawn on: `grace_shift` staves below the chord's drawn staff (the home
/// staff `staff_index` moved by `chord_shift` where that shift takes effect), within
/// the part. `None` when `grace_shift` is 0 or the result leaves the part, and
/// the grace is then drawn with its chord. Unlike [`shift_target`], a result
/// equal to `staff_index` is `Some`: a grace can stay home while its chord is
/// drawn elsewhere.
fn grace_target(
    staves: &[StaffKey],
    staff_index: usize,
    chord_shift: i8,
    grace_shift: i8,
) -> Option<usize> {
    if grace_shift == 0 {
        return None;
    }
    let drawn = shift_target(staves, staff_index, chord_shift).unwrap_or(staff_index);
    let target = usize::try_from(drawn as isize + isize::from(grace_shift)).ok()?;
    let candidate = staves.get(target)?;
    (candidate.part == staves.get(staff_index)?.part).then_some(target)
}

/// One `Reading` per grace of `chord`, in order: `reading` itself for a grace
/// drawn with its chord; otherwise the clef in force at `onset` on the staff
/// the grace is drawn on, that staff's top (0.0 where `context.staff_tops` is
/// empty), the chord's `octaves`, and `shift` counted from the chord's own.
fn grace_readings(
    context: &ReadingContext,
    chord: &Chord,
    reading: Reading,
    onset: Beats,
) -> Vec<Reading> {
    chord
        .graces
        .iter()
        .map(|grace| {
            let Some(target) = grace_target(
                context.staves,
                context.staff_index,
                chord.staff_shift,
                grace.staff_shift,
            ) else {
                return reading;
            };
            let attributes = context
                .attributes
                .get(target)
                .and_then(|staff| staff.get(context.index))
                .unwrap_or(&context.attributes[context.staff_index][context.index]);
            Reading {
                clef: attributes.clef_at(onset),
                staff_top: context.staff_tops.get(target).copied().unwrap_or(0.0),
                octaves: reading.octaves,
                shift: reading.shift + grace.staff_shift,
            }
        })
        .collect()
}

/// One `Reading` per event, voice by voice, in `measure.voices` order.
///
/// Every clef-dependent site reads from this table instead of a measure's own
/// attributes, so a later change of clef or staff mid-measure only has to be
/// taught to the table once. A chord whose `staff_shift` lands on another
/// staff of the part reads the clef and top of that staff instead of its own,
/// so it is drawn there; its rhythm still comes from its own staff's time
/// signature, since the shift only ever moves where a chord is drawn.
fn event_readings(context: &ReadingContext, measure: &Measure) -> Vec<Vec<Reading>> {
    let home_attributes = &context.attributes[context.staff_index][context.index];
    let home_top = context
        .staff_tops
        .get(context.staff_index)
        .copied()
        .unwrap_or(0.0);
    measure
        .voices
        .iter()
        .map(|voice| {
            let mut onset = Beats::from_integer(0);
            voice
                .events
                .iter()
                .map(|event| {
                    let requested_shift = match event {
                        Event::Chord(chord) => chord.staff_shift,
                        Event::Rest(_) => 0,
                    };
                    let target = shift_target(context.staves, context.staff_index, requested_shift);
                    let (attributes, staff_top) = match target {
                        Some(target) => (
                            context
                                .attributes
                                .get(target)
                                .and_then(|staff| staff.get(context.index))
                                .unwrap_or(home_attributes),
                            context.staff_tops.get(target).copied().unwrap_or(0.0),
                        ),
                        None => (home_attributes, home_top),
                    };
                    let octaves = match event {
                        // An octave line is keyed by the chord's own staff
                        // regardless of `staff_shift`, so this reads the same
                        // map whether or not the chord is drawn on `target`.
                        Event::Chord(chord) => context.octaves.get(&chord.id).copied().unwrap_or(0),
                        Event::Rest(_) => 0,
                    };
                    let reading = Reading {
                        clef: attributes.clef_at(onset),
                        staff_top,
                        octaves,
                        // Zero unless the shift actually took effect, so a
                        // shift that left the part reads exactly as unshifted.
                        shift: if target.is_some() { requested_shift } else { 0 },
                    };
                    onset += event.whole_notes(&home_attributes.time);
                    reading
                })
                .collect()
        })
        .collect()
}

/// Which track an [`Extent`] belongs to.
///
/// Finer than a [`FloorSource`]: a lyric line is one verse of one staff, and
/// a verse has no `FloorSource` variant of its own (the report only ever
/// names the staff or lyric line, not which verse). `Clearance::AllStaves`
/// keys every extent `Pooled`, so `place_columns` finds one shared history
/// for the whole column; `Clearance::PerStaff` keys each by the staff or
/// verse it belongs to, so a later column can find where that one track last
/// had ink even where a nearer column carried no extent for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Track {
    /// Pooled clearance's one track, present on every column.
    Pooled,
    Staff {
        part: usize,
        staff: usize,
    },
    Lyric {
        part: usize,
        staff: usize,
        verse: u8,
    },
}

/// One track's ink at a column: room to clear before the next column's lead,
/// and the gap that must separate them.
///
/// Pooled clearance (`Clearance::AllStaves`) keeps exactly one per column,
/// present even where nothing sounds, merging every staff's and lyric
/// line's ink into it. `Clearance::PerStaff` keeps one per staff or lyric
/// line instead, and only where that track actually has ink.
#[derive(Debug, Clone, Copy)]
struct Extent {
    /// Which track this extent belongs to; see [`Track`].
    track: Track,
    /// Space needed to the left of the column position, for accidentals.
    lead: f32,
    /// The part of `lead` that is notation rather than a lyric syllable's
    /// overhang; see [`Column::first_lead`].
    ink_lead: f32,
    /// Space needed to the right of it, for noteheads and dots.
    body: f32,
    /// Gap kept between this track's ink and the next column's lead.
    gap: f32,
    /// What set `lead`, for [`spacing_report`]. Not read by layout itself.
    lead_source: Option<FloorSource>,
    /// What set `body`, for [`spacing_report`]. Not read by layout itself.
    body_source: Option<FloorSource>,
}

/// One rhythmic position within a measure, shared by every staff so that
/// simultaneous notes line up vertically.
#[derive(Debug, Clone)]
struct Column {
    onset: Beats,
    /// Ink to clear at this column, one entry per track; see [`Extent`].
    extents: Vec<Extent>,
    /// The shortest event sounding from this column's onset onwards: every
    /// chord or visible rest with `start <= onset < start + length`, across
    /// every staff and voice of the plan. `None` when nothing sounds there
    /// (the measure's end column, or a multi-rest span).
    sounding: Option<Beats>,
}

impl Column {
    /// Where the measure's first column stands from its content start: the
    /// widest ink lead, or a lyric's lead less the start padding that grew
    /// after syllable-led columns were tuned, so a column led by a syllable
    /// keeps its place while one led by ink gets the full padding.
    fn first_lead(&self) -> f32 {
        let slack = MEASURE_START_PADDING - LYRIC_START_PADDING;
        self.extents
            .iter()
            .map(|extent| extent.ink_lead.max(extent.lead - slack))
            .fold(0.0, f32::max)
    }

    /// Widest `body` any track needs at this column.
    fn body(&self) -> f32 {
        self.extents
            .iter()
            .map(|extent| extent.body)
            .fold(0.0, f32::max)
    }
}

/// What set an onset gap's ink floor above the spacing curve's ideal width.
///
/// Pooled clearance (today's only mode) merges every staff's and lyric
/// line's ink into one extent per column, so this names the larger of the
/// two contributing sides, not the only ink that pushed the gap open; a
/// per-track breakdown is `Clearance::PerStaff`'s job, not this one's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FloorSource {
    /// Noteheads, accidentals, dots, seconds, tremolos or a clef change on
    /// one staff.
    Staff { part: usize, staff: usize },
    /// A lyric syllable under one staff.
    Lyric { part: usize, staff: usize },
}

/// The measured shape of one measure across all staves.
struct MeasurePlan {
    /// The measure of the topmost staff this plan covers, which is what the
    /// number written over the system belongs to.
    id: Id,
    /// Index of the first measure within the score, which is not the same as
    /// the number printed above it.
    index: usize,
    /// How many measures the plan stands for. One, unless a run of measures
    /// silent on every staff was gathered into a single multi-measure rest.
    span: usize,
    number: u32,
    columns: Vec<Column>,
    /// Prefix width when the measure only prints attribute changes.
    prefix_inline: f32,
    /// Prefix width when the measure opens a system and reprints clef and key.
    prefix_at_system_start: f32,
    /// Room the right barline needs beyond the padding already kept for it,
    /// which only a repeat asks for.
    suffix: f32,
    /// Room in front of the right barline for the clef change that opens the
    /// next measure on whichever staff needs most (see
    /// [`end_clef_reserve`]), or zero. Not kept by a measure that ends its
    /// system: the next one reprints its clef full size at the line's start
    /// instead, so [`system_end_clef`] takes it back wherever widths are
    /// summed for a whole system.
    end_clef: f32,
}

/// Engraves `score` into page geometry.
/// How many times the engraver will re-draw a score to make it fit.
///
/// Each attempt re-breaks the lines, so the height a shrink buys is not exactly
/// the height it needs; a handful of passes settles it, and the last resort is
/// exact rather than approximate.
/// How much smaller each attempt at fitting a score makes it.
const SHRINK_STEP: f32 = 0.97;

/// Lays out a score, shrinking it where that is what keeps the music off the
/// margins.
///
/// Music does not stop at the staff, so a page whose foot is measured by its
/// ink rather than by its last staff line sometimes has room for one system
/// fewer. The answer is not to give up the system but to make the music a
/// little smaller — and smaller everywhere, because two pages of one score set
/// at two sizes read as two scores.
///
/// Under [`Overflow::Shrink`] a page also closes its staff, part, group and
/// system gaps, to the floors of [`SystemStyle::least_gaps`], where that saves
/// the score a page, before any staff is made smaller. A system taller than
/// the page's printable height is closed up the same way first, before this
/// shrinking runs at all: where no system is that tall and no page can be
/// saved, the options are the caller's own.
pub fn engrave(
    score: &Score,
    font: &otofu_font::SmuflFont,
    text: &dyn TextMetrics,
    options: &EngraveOptions,
) -> Layout {
    let Overflow::Shrink { least_scale } = options.page.overflow else {
        return engrave_at(
            score,
            font,
            text,
            options,
            options.staff.space_mm,
            f32::INFINITY,
        );
    };

    let nominal = options.staff.space_mm;
    let staves = staff_keys(score, &options.parts);
    let offsets = staff_offsets(score, &staves, options);
    let span = offsets.last().copied().unwrap_or(0.0) + STAFF_SPAN;
    let room = staff_room(score, options, text, nominal);
    let body_mm =
        options.page.size.height_mm - options.page.margins.top - options.page.margins.bottom;
    // A row of directions, a staff's own ink or its lyrics can widen a
    // boundary past what `staff_offsets` alone predicts (see
    // `boundary_ink_needs` and `lyric_needs`), which `fit` is blind to on its
    // own. Measuring that needs one throwaway pass at the score's own gaps: a
    // boundary's need depends on ink that is actually drawn, not on anything
    // known before that. The pass is not wasted on a score that fits: it is
    // reused below as `shrink_to_fit`'s page count.
    //
    // The probe's own systems are not reused past this pass: `break_systems`'
    // width budget depends on the staff space and, once a same-instrument
    // boundary widens (see `plan_indents`), on the indent too — both of which
    // the fit below is free to change — so the fit's own systems can merge
    // two of the probe's, or split one apart, and a floor kept per probe
    // system would not carry over to whichever system its boundary ends up
    // in. Reduced instead to one floor per boundary of the *whole* staff
    // list — the largest any probe system drew that adjacent pair to —
    // `fit_with_floors` is run once over that whole list, exactly as `fit`
    // already was before floors existed: a system is always a contiguous run
    // of the full list, so the floor it can ask for is never more than the
    // full list's own.
    let pass = engrave_pass(score, font, text, options, nominal, f32::INFINITY);
    let probe = &pass.layout;
    let mut floors = vec![0.0f32; staves.len()];
    for (k, system) in probe
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .enumerate()
    {
        for local in 1..system.staves.len() {
            let key = StaffKey {
                part: system.staves[local].part,
                staff: system.staves[local].staff,
            };
            let previous = StaffKey {
                part: system.staves[local - 1].part,
                staff: system.staves[local - 1].staff,
            };
            let Some(global) = staves.iter().position(|&candidate| candidate == key) else {
                continue;
            };
            // Only an adjacent pair in the full list: a staff hidden between
            // two shown ones on the probe's system would otherwise credit
            // their boundary with a floor that belongs to no single gap of
            // the full list.
            if global == 0 || staves[global - 1] != previous {
                continue;
            }
            // The floor the system settled against, not the gap it was drawn
            // with: at factor 1 a drawn gap is never below its nominal one,
            // so using it would pin every boundary as soon as the fit
            // closes any gap, however little that boundary needed. The
            // settled floor already keeps a boundary `settle_needs`
            // left wider than a fresh measurement says.
            let need = pass.floors[k].get(local).copied().unwrap_or(0.0);
            floors[global] = floors[global].max((need - STAFF_SPAN).max(0.0));
        }
    }
    // A boundary's floor is the larger of what its ink and lyrics need and
    // what its kind of gap may close to at all (`SystemStyle::least_gaps`), so
    // the fit below only has one number per boundary to honour.
    let boundaries: Vec<(f32, f32)> = offsets
        .windows(2)
        .enumerate()
        .map(|(index, pair)| {
            let gap = pair[1] - pair[0] - STAFF_SPAN;
            let kind = staff_boundary(&score.groups, staves[index], staves[index + 1]);
            (
                gap,
                floors[index + 1].max(least_boundary_gap(options, kind, gap)),
            )
        })
        .collect();

    let tightest = |room: f32, nominal: f32| -> Fit {
        fit_with_floors(staves.len(), &boundaries, room, nominal, body_mm)
    };
    // Whether the score's true span, its ink and lyric floors included, needs
    // closing up at all — not just what the raw offsets alone would show.
    let over = span > room
        || STAFF_SPAN * staves.len() as f32
            + boundaries.iter().map(|&(g, h)| g.max(h)).sum::<f32>()
            > room;

    if over {
        let f = tightest(room, nominal);
        let mut fitted = fitted_options(options, f.gap_factor, f.space_mm);
        let mut layout = shrink_to_fit(score, font, text, &fitted, least_scale, None);

        // As above: one refit against the shortfall a taller-than-guessed
        // title block leaves is enough, the ink and lyric floors above
        // included, since they do not move between passes either.
        if let Some(overrun) = tall_overrun(&fitted, &layout) {
            let room = staff_room(score, options, text, f.space_mm) - overrun;
            let f = tightest(room, f.space_mm);
            fitted = fitted_options(options, f.gap_factor, f.space_mm);
            layout = shrink_to_fit(score, font, text, &fitted, least_scale, None);
        }
        return layout;
    }

    // The probe above was already drawn at these exact options, at `nominal`,
    // with ink allowed into the margin and its pages packed like every other
    // pass under `Shrink` — precisely what `shrink_to_fit` would otherwise
    // draw again just to count its pages. Packing in the probe matters: a page
    // count taken without it would sit above what the packed passes reach, and
    // the shrink loop would stop on its first try.
    shrink_to_fit(
        score,
        font,
        text,
        options,
        least_scale,
        Some(probe.pages.len()),
    )
}

/// Shrinks the staff size in steps until the page count stops improving or
/// `least_scale`'s floor is reached.
///
/// Each attempt re-breaks the lines, so the height a shrink buys is not
/// exactly the height it needs; a handful of passes settles it, and the last
/// resort is exact rather than approximate.
///
/// `wanted`, where the caller already drew the score at `options`' own staff
/// space with ink allowed into the margin (the probe pass in [`engrave`],
/// say), is that same page count, so this does not draw it a
/// second time just to ask; `None` draws it here instead.
fn shrink_to_fit(
    score: &Score,
    font: &otofu_font::SmuflFont,
    text: &dyn TextMetrics,
    options: &EngraveOptions,
    least_scale: f32,
    wanted: Option<usize>,
) -> Layout {
    let nominal = options.staff.space_mm;
    let least = nominal * least_scale.clamp(0.05, 1.0);

    // What the score would run to with ink allowed into the margin. Holding to
    // that page count is what the shrinking is for.
    let wanted = wanted.unwrap_or_else(|| {
        engrave_at(score, font, text, options, nominal, f32::INFINITY)
            .pages
            .len()
    });

    let mut space = nominal;
    loop {
        let layout = engrave_at(score, font, text, options, space, 0.0);
        if layout.pages.len() <= wanted || space <= least {
            return layout;
        }
        space = (space * SHRINK_STEP).max(least);
    }
}

/// Lays out a score at one staff size. Under [`Overflow::Shrink`] a page
/// closes its gaps down to the floors of [`SystemStyle::least_gaps`] where that
/// saves the score a page; under [`Overflow::Allow`] `assign_pages` runs alone.
fn engrave_at(
    score: &Score,
    font: &otofu_font::SmuflFont,
    text: &dyn TextMetrics,
    options: &EngraveOptions,
    space_mm: f32,
    ink_budget: f32,
) -> Layout {
    engrave_pass(score, font, text, options, space_mm, ink_budget).layout
}

/// One engraving pass and, for each of its systems in page order (the order
/// `pages.iter().flat_map(|p| &p.systems)` visits them), the floor every
/// boundary of that system was settled against, after any packed re-emission,
/// indexed like that system's `staves`.
struct Pass {
    layout: Layout,
    floors: Vec<Vec<f32>>,
}

/// [`engrave_at`], keeping the per-boundary floors each system settled
/// against. They are independent of the gaps the system was drawn at, which
/// is what lets [`engrave`] hand them to the fit as the least a boundary may
/// close to.
fn engrave_pass(
    score: &Score,
    font: &otofu_font::SmuflFont,
    text: &dyn TextMetrics,
    options: &EngraveOptions,
    space_mm: f32,
    ink_budget: f32,
) -> Pass {
    let metrics = Metrics::new(font, text);
    let staves = staff_keys(score, &options.parts);
    if staves.is_empty() {
        return Pass {
            layout: Layout::default(),
            floors: Vec::new(),
        };
    }

    let attributes = resolve_attributes(score, &staves);
    let (octaves, octave_spans) = octave_displacements(score, &staves, &attributes);
    let trill_spans = trill_spans(score, &staves, &attributes);
    let plans = plan_measures(score, &staves, &attributes, &octaves, &metrics, options);

    let page_width = options.page.size.width_mm / space_mm;
    let page_height = options.page.size.height_mm / space_mm;
    let left = options.page.margins.left / space_mm;
    let right = page_width - options.page.margins.right / space_mm;
    let top = options.page.margins.top / space_mm;
    let bottom = page_height - options.page.margins.bottom / space_mm;
    let width = (right - left).max(1.0);

    // Asked of the whole score rather than of whatever a system leaves
    // visible: a system that hides every part but one still names it where
    // the score as a whole has more than one part (see `plan_labels`).
    let mut named_parts: Vec<usize> = staves.iter().map(|key| key.part).collect();
    named_parts.dedup();
    let several = named_parts.len() > 1;

    let offsets = staff_offsets(score, &staves, options);
    // Indents are computed at the score's own gaps (factor 1) and never
    // revisited for a packed page: a brace spans the staves it braces, so its
    // width depends on the gap between them, and a packed page's closed-up
    // gaps make it narrower than the indent reserved for it here. The indent
    // is therefore wider than it needs to be on a packed page, never
    // narrower, so nothing overlaps — except a same-instrument boundary that
    // a row of directions, a staff's own ink or its lyrics open past its
    // nominal gap (see `boundary_ink_needs` and `lyric_needs`), which
    // `offsets` alone cannot show; the pass below that measures it and
    // widens the indent to match restores that invariant.
    let mut indents = plan_indents(score, &staves, &offsets, &metrics, options, several);
    let forced = forced_breaks(score, options.system.breaks);
    let mut breaks = break_systems(&plans, options, width, &indents, &forced);

    let mut layout = Layout::default();
    let mut page = new_page(options, space_mm);
    let heading = emit_headings(score, &mut page, options, text, left, right, top);
    // The rights line is drawn once page 0's systems stand (see `footer_baseline`).
    let paper_height = page_height;

    // Resolving a spanner end to (staff, measure) is shared across every
    // system's `visible_staves` call, so it is built once here rather than
    // once per system.
    let places = EventPlaces::build(score, &staves);

    // Emits one system at the given options, at the origin: how much room it
    // needs depends on what it contains — a high ledger line, a tuplet
    // bracket — and not on the number of staves, so its height cannot be
    // known before it is drawn. Shared between the first pass below and a
    // packed page's re-emission at closed-up gaps, so both draw a system
    // from exactly one body. `indents` and `breaks` are taken as parameters,
    // not captured, since a system whose brace widens past what they reserve
    // (see above) needs them recomputed and this redrawn against the result.
    let emit = |index: usize,
                indents: &Indents,
                breaks: &[std::ops::Range<usize>],
                opts: &EngraveOptions,
                needs: &[f32]|
     -> Drawn {
        let range = &breaks[index];
        let indent = indents.of(index);
        let first = plans[range.start].index;
        let last_plan = &plans[range.end - 1];
        let last = last_plan.index + last_plan.span - 1;
        let visible = visible_staves(
            score,
            &staves,
            first..=last,
            opts.system.hide_empty,
            index == 0,
            &places,
        );
        let shown = Shown::build(&staves, &attributes, &octave_spans, &trill_spans, &visible);
        let (system, ink_needs, cross_staff) = emit_system(
            score,
            &shown.staves,
            &staves,
            &shown.attributes,
            &octaves,
            &shown.octave_spans,
            &shown.trill_spans,
            &plans[range.clone()],
            &metrics,
            opts,
            needs,
            left + indent,
            width - indent,
            0.0,
            index + 1 == breaks.len(),
            index == 0,
            several,
        );
        // A system's span is the distance from its first staff line to its
        // last; a system that leaves out an empty part's staves has a
        // shorter one than the score's full span.
        let span = apply_needs(staff_offsets(score, &shown.staves, opts), needs)
            .last()
            .copied()
            .unwrap_or(0.0)
            + STAFF_SPAN;
        Drawn {
            system,
            span,
            shown: shown.staves.into_owned(),
            ink_needs,
            cross_staff,
        }
    };

    // Every system drawn by one pass, alongside its span, its shown staves
    // and the floor `settle_needs` settled it against; see `settle_all`
    // below.
    type SettledSystems = (
        Vec<SystemLayout>,
        Vec<f32>,
        Vec<Vec<StaffKey>>,
        Vec<Vec<f32>>,
    );

    // Draws every system and settles its ink and lyric needs (see below),
    // against whatever `indents`/`breaks` the caller currently has.
    let settle_all = |indents: &Indents, breaks: &[std::ops::Range<usize>]| -> SettledSystems {
        // The shown staves of each system, kept alongside the first pass'
        // spans: `pack_pages`' `span_at` needs them to re-derive a system's
        // span at another gap factor without re-emitting it just to ask.
        let mut shown_staves: Vec<Vec<StaffKey>> = Vec::with_capacity(breaks.len());
        // A staff's lyrics are placed a fixed distance below its own ink, with
        // no knowledge of what the next staff draws above its top line — a
        // beam reaching up out of a busy accompaniment, say. Where that ink
        // meets the lyrics, `settle_needs` reopens the boundary just
        // enough to clear it, redrawing the system until nothing more is
        // needed; every other system is untouched. The needs found are kept
        // alongside the spans for `span_at` below, and reused as the starting
        // floor if a packed page closes this system's gaps back up.
        //
        // `settle_needs` only widens a boundary it measured as short against
        // whatever gap it was drawn with at factor 1; a boundary whose need is
        // less than its factor-1 gap but more than a *smaller* factor's never
        // shows up short there, and would be silently forgotten. So the floor
        // it returns also keeps the needs measured on the fully settled
        // system — they are gap-independent once the ink itself does not move
        // with the gap, which factor-1 settling already made true here — so
        // `span_at` and a packed re-emission always agree on the true floor,
        // not just the part of it factor 1 happened to need.
        let mut needs_by_system: Vec<Vec<f32>> = Vec::with_capacity(breaks.len());
        let (systems, spans): (Vec<SystemLayout>, Vec<f32>) = (0..breaks.len())
            .map(|index| {
                let settled = settle_needs(&metrics, Vec::new(), |needs| {
                    emit(index, indents, breaks, options, needs)
                });
                shown_staves.push(settled.shown);
                needs_by_system.push(settled.floor);
                (settled.system, settled.span)
            })
            .unzip();
        (systems, spans, shown_staves, needs_by_system)
    };

    let (mut systems, mut spans, mut shown_staves, mut needs_by_system) =
        settle_all(&indents, &breaks);

    // A same-instrument boundary — the span a brace over a part's own staves
    // covers (see `plan_furniture`) — can be drawn wider than `offsets` alone
    // shows once an ink or lyric need opens it, and so can a boundary inside
    // a drawn *group* brace (a choir of single-staff parts braced together,
    // say): both are spans `plan_furniture` draws a brace over, so both are
    // widths the indent has to grow to match. Measured from what the pass
    // above just drew, and only ever grows the indent (a boundary never
    // draws narrower than `offsets` says, only wider), so one more pass is
    // enough: a system that did not need widening the first time still does
    // not need it once the indent, alone, has grown.
    let brace_groups: Vec<(usize, usize)> = score
        .groups
        .iter()
        .filter(|group| group.symbol == GroupSymbol::Brace)
        .filter_map(|group| {
            let first = staves.iter().position(|key| group.contains(key.part))?;
            let last = staves.iter().rposition(|key| group.contains(key.part))?;
            Some((first, last))
        })
        .collect();
    let mut indent_needs = vec![0.0f32; staves.len()];
    let mut brace_widened = false;
    for (system, shown) in systems.iter().zip(&shown_staves) {
        for local in 1..shown.len() {
            let (previous, key) = (shown[local - 1], shown[local]);
            let Some(global) = staves.iter().position(|&candidate| candidate == key) else {
                continue;
            };
            if global == 0 || staves[global - 1] != previous {
                continue;
            }
            let same_instrument = staff_boundary(&score.groups, staves[global - 1], staves[global])
                == StaffBoundary::SameInstrument;
            let in_brace_group = brace_groups
                .iter()
                .any(|&(first, last)| first < global && global <= last);
            if !same_instrument && !in_brace_group {
                continue;
            }
            let drawn = system.staves[local].top - system.staves[local - 1].top;
            let nominal = offsets[global] - offsets[global - 1];
            if drawn > nominal + 1e-4 {
                indent_needs[global] = indent_needs[global].max(drawn);
                brace_widened = true;
            }
        }
    }
    if brace_widened {
        let widened_offsets = apply_needs(offsets.clone(), &indent_needs);
        indents = plan_indents(score, &staves, &widened_offsets, &metrics, options, several);
        breaks = break_systems(&plans, options, width, &indents, &forced);
        (systems, spans, shown_staves, needs_by_system) = settle_all(&indents, &breaks);
    }

    let mut extents: Vec<(f32, f32)> = systems
        .iter()
        .map(|system| system_extent(system, &metrics))
        .collect();
    // Two systems clear each other only by ink that stands over the same
    // part of the line, so the pair distances come from skylines; the extents
    // still bound the heading and the ink that may reach into the margin.
    let columns = (page_width / SKYLINE_COLUMN).ceil() as usize + 1;
    let mut skylines: Vec<Skyline> = systems
        .iter()
        .map(|system| system_skyline(system, &metrics, columns))
        .collect();
    let mut clear = skyline_clearances(&skylines);
    let heading_height = heading.height_above(extents.first().map_or(0.0, |e| e.0), options);
    let first_page_height = bottom - top - heading_height;
    let page_height = bottom - top;

    // `Allow` is the opt-out from every automatic fit, packing included.
    let pack = matches!(options.page.overflow, Overflow::Shrink { .. });
    let pages: Vec<(std::ops::Range<usize>, f32)> = if !pack {
        assign_pages(
            &extents,
            &spans,
            &clear,
            first_page_height,
            page_height,
            options,
            ink_budget,
        )
        .into_iter()
        .map(|range| (range, 1.0))
        .collect()
    } else {
        // `needs_by_system` already holds the true, gap-independent floor for
        // every boundary with an ink or lyric need (see the comment where it
        // is built above) — not just the ones factor 1 happened to draw short — so a
        // smaller factor's narrower nominal gap still cannot fall below it;
        // `apply_needs` takes the larger of the two, which is why `span_at`
        // agrees with what a packed re-emission actually draws.
        let span_at = |index: usize, factor: f32| -> f32 {
            apply_needs(
                staff_offsets(
                    score,
                    &shown_staves[index],
                    &with_gap_factor(options, factor),
                ),
                &needs_by_system[index],
            )
            .last()
            .copied()
            .unwrap_or(0.0)
                + STAFF_SPAN
        };
        let room = PageRoom {
            first_page_height,
            page_height,
            ink_budget,
        };
        let mut packed = pack_pages(&extents, &spans, &clear, &span_at, &room, options);
        for (range, factor) in &mut packed {
            if *factor >= 1.0 {
                continue;
            }
            let available = if range.start == 0 {
                first_page_height
            } else {
                page_height
            };
            let mut drawn_at = *factor;
            loop {
                let packed_options = with_gap_factor(options, drawn_at);
                for index in range.clone() {
                    // A boundary that cleared at factor 1 can collide again
                    // once the gap is closed up, so this is settled afresh
                    // rather than trusting the factor-1 needs alone; they are
                    // still the starting floor, so this pass never draws a
                    // narrower boundary than factor 1 already found necessary.
                    let settled = settle_needs(&metrics, needs_by_system[index].clone(), |needs| {
                        emit(index, &indents, &breaks, &packed_options, needs)
                    });
                    extents[index] = system_extent(&settled.system, &metrics);
                    skylines[index] = system_skyline(&settled.system, &metrics, columns);
                    spans[index] = settled.span;
                    systems[index] = settled.system;
                    needs_by_system[index] = settled.floor;
                }
                clear = skyline_clearances(&skylines);
                // `pack_pages` predicted this page from the factor-1 extents.
                // That misses ink that hangs from a staff other than the
                // last, so the page is measured as drawn; if it overflows, one
                // redraw at the floors (which the prediction cleared with room
                // to spare) is the whole fallback.
                if drawn_at == 0.0
                    || !stack_overflows(
                        range.clone(),
                        &extents,
                        &spans,
                        &clear,
                        available,
                        ink_budget,
                        packed_system_gap(options, drawn_at),
                    )
                {
                    break;
                }
                drawn_at = 0.0;
            }
            *factor = drawn_at;
        }
        packed
    };

    for (page_index, (page_systems, factor)) in pages.iter().enumerate() {
        if page_index > 0 {
            layout
                .pages
                .push(std::mem::replace(&mut page, new_page(options, space_mm)));
        }
        let (page_top, available) = if page_index == 0 {
            (top + heading_height, first_page_height)
        } else {
            (top, page_height)
        };
        // A closed page stacks its systems at its own, narrower system gap;
        // the spacing may spread from there but never below it, or the page
        // `pack_pages` approved would overflow.
        let gap = system_spacing(
            &extents[page_systems.clone()],
            &spans[page_systems.clone()],
            &clear[page_systems.clone()],
            available,
            options,
            page_index + 1 == pages.len(),
            packed_system_gap(options, *factor),
        );

        // The margin fixes where the first staff line goes, not where the
        // topmost ink lands: aligning ink to the margin would make the staff
        // shift from page to page depending on what happened to stick up.
        let mut previous: Option<(usize, f32, f32)> = None;
        let mut lowest_ink = f32::NEG_INFINITY;
        for index in page_systems.clone() {
            let cursor = if previous.is_none() {
                page_top
            } else {
                next_top(previous, index, &|pair| clear[pair], gap)
            };
            lowest_ink = lowest_ink.max(cursor + extents[index].1);
            systems[index].translate(cursor);
            page.systems.push(std::mem::take(&mut systems[index]));
            previous = Some((index, cursor, spans[index]));
        }
        if page_index == 0 {
            emit_copyright(
                score,
                &mut page,
                options,
                left,
                right,
                footer_baseline(
                    bottom,
                    lowest_ink,
                    options.heading.copyright_size,
                    paper_height,
                ),
            );
        }
    }
    if pages.is_empty() {
        emit_copyright(
            score,
            &mut page,
            options,
            left,
            right,
            footer_baseline(
                bottom,
                f32::NEG_INFINITY,
                options.heading.copyright_size,
                paper_height,
            ),
        );
    }

    layout.pages.push(page);
    Pass {
        layout,
        floors: needs_by_system,
    }
}

/// Divides the systems between pages.
///
/// The first page is shorter than the rest because the title block sits above
/// its first system.
/// `ink_budget` is how far a system's ink may reach past the bottom of the
/// text block. Infinite lets a stray high note or a tuplet bracket hang into
/// the margin rather than cost a whole system; zero refuses. `clear` is
/// [`skyline_clearances`] of the systems.
#[allow(clippy::too_many_arguments)]
fn assign_pages(
    extents: &[(f32, f32)],
    spans: &[f32],
    clear: &[f32],
    first_page_height: f32,
    page_height: f32,
    options: &EngraveOptions,
    ink_budget: f32,
) -> Vec<std::ops::Range<usize>> {
    let mut pages = Vec::new();
    let mut start = 0;
    while start < extents.len() {
        let available = if pages.is_empty() {
            first_page_height
        } else {
            page_height
        };
        let end = page_end(extents, spans, clear, start, available, ink_budget, options);
        pages.push(start..end);
        start = end;
    }
    if pages.is_empty() {
        pages.push(0..0);
    }
    pages
}

/// Where a page that starts at system `start` ends when no gap is closed: the
/// systems are stacked at the score's own gaps until the next one no longer
/// fits `available`. `start` must be a system; a page always takes at least
/// one, however tall it is.
fn page_end(
    extents: &[(f32, f32)],
    spans: &[f32],
    clear: &[f32],
    start: usize,
    available: f32,
    ink_budget: f32,
    options: &EngraveOptions,
) -> usize {
    // A page is filled by its staves, not by its ink: a stray high note or
    // a tuplet bracket may reach past the margin without costing a system.
    let mut previous: Option<(usize, f32, f32)> = None;
    let mut end = start;
    while end < extents.len() {
        let top = next_top(previous, end, &|pair| clear[pair], options.system.gap);
        if end > start
            && (top + spans[end] > available
                || top + extents[end].1 > available + ink_budget
                || at_system_limit(end - start, options))
        {
            break;
        }
        previous = Some((end, top, spans[end]));
        end += 1;
    }
    end
}

/// The page shape `pack_pages` lays systems out against.
struct PageRoom {
    /// Printable height below the title block, on the first page.
    first_page_height: f32,
    /// Printable height on every other page.
    page_height: f32,
    /// How far a system's ink may reach past `available`; see `assign_pages`.
    ink_budget: f32,
}

/// A packed page's last staff line is allowed to land this many staff spaces
/// above `available`, not merely at or below it: it keeps float noise between
/// the predicate and the placed page from tripping `tall_overrun`'s strict
/// `> 0.0` test, which would refit the whole score over a difference too
/// small to see.
const PACK_SLACK: f32 = 0.05;

/// What `page_fits` and `pack_pages` need to know about the score's systems:
/// their extents and spans at the score's own gaps (factor 1), and a
/// function giving any system's span at any gap factor.
struct SystemMetrics<'a> {
    /// Topmost and bottommost ink of each system, relative to its first
    /// staff's top line, at factor 1.
    extents: &'a [(f32, f32)],
    /// Each system's staff span (first staff line to last), at factor 1.
    spans: &'a [f32],
    /// [`skyline_clearances`] of the systems, at factor 1.
    clear: &'a [f32],
    /// `span_at(i, f)` is system `i`'s exact staff span with its gaps scaled
    /// by `f`.
    span_at: &'a dyn Fn(usize, f32) -> f32,
}

/// Whether `range`'s systems, stacked with their inter-staff gaps scaled by
/// `factor` and `packed_system_gap(options, factor)` between systems
/// (`next_top`, exactly as `assign_pages` stacks them), fit within
/// `available`: every staff bottom at or below `available - PACK_SLACK`,
/// every ink bottom at or below `available + ink_budget`. Monotone in
/// `factor` (a smaller factor only raises later systems), which is what makes
/// bisecting for the widest passing factor valid.
///
/// Separate from `pack_pages` so a test can probe it directly.
fn page_fits(
    range: std::ops::Range<usize>,
    factor: f32,
    systems: &SystemMetrics,
    available: f32,
    ink_budget: f32,
    options: &EngraveOptions,
) -> bool {
    let gap = packed_system_gap(options, factor);
    let mut previous: Option<(usize, f32, f32)> = None;
    // How far the system above has drawn up from its factor-1 span.
    let mut lost = 0.0;
    for index in range {
        let span_full = systems.spans[index];
        let span = (systems.span_at)(index, factor);
        // The lowest ink hangs from the last staff in the normal case, so it
        // moves up by exactly what the span lost, and so does its clearance
        // from the system below; see the comment on `pack_pages` for where
        // this is only an approximation.
        let top = next_top(previous, index, &|pair| systems.clear[pair] - lost, gap);
        lost = span_full - span;
        let max_y = systems.extents[index].1 - lost;
        if top + span > available - PACK_SLACK || top + max_y > available + ink_budget {
            return false;
        }
        previous = Some((index, top, span));
    }
    true
}

/// Whether `range`'s systems, as actually drawn (their `extents` and `spans`,
/// with no factor shift), stacked by `next_top` with `gap` between them, put
/// a staff line below `available` or ink below `available + ink_budget`:
/// `page_end`'s own two tests, without `PACK_SLACK`. The first system is never
/// refused, as in `page_end`, since a page always takes one.
fn stack_overflows(
    range: std::ops::Range<usize>,
    extents: &[(f32, f32)],
    spans: &[f32],
    clear: &[f32],
    available: f32,
    ink_budget: f32,
    gap: f32,
) -> bool {
    let first = range.start;
    let mut previous: Option<(usize, f32, f32)> = None;
    for index in range {
        let top = next_top(previous, index, &|pair| clear[pair], gap);
        if index > first
            && (top + spans[index] > available || top + extents[index].1 > available + ink_budget)
        {
            return true;
        }
        previous = Some((index, top, spans[index]));
    }
    false
}

/// Divides systems between pages like `assign_pages`, except that a page may
/// close up its systems' inter-staff gaps and the gap between systems, by one
/// factor in `[0, 1]`, to take more of them. Factor 0 is every gap at its
/// floor (`SystemStyle::least_gaps`, applied by `with_gap_factor` and
/// `packed_system_gap`; `span_at` is expected to go through the former), so no
/// gap closes past it.
///
/// A page closes up only where that saves the score a page. The fewest pages
/// the score can take is found by filling every page as far as the floors
/// allow (greedy filling is optimal for a suffix's page count); if that is no
/// fewer than `assign_pages` needs, the pages stand exactly as it lays them
/// out, so a score that fits keeps its comfortable gaps. Otherwise each page
/// stays open while the systems after it still fit in the pages that are
/// left, and takes only as many systems as it must (at the widest factor that
/// takes them) when they would not. Usually that is just the last pages,
/// which are not spread anyway.
///
/// The page this factor is later drawn at trusts `max_y`'s shift in
/// `page_fits` to be exact, which holds when the lowest ink hangs from the
/// last staff (the normal case: a low note, a slur, a dynamic under the
/// bottom staff). Where a middle staff's ink reaches lower than the last
/// staff's, the real ink sits lower than predicted here; `engrave_pass`
/// measures each redrawn page with [`stack_overflows`] and, if it overflows,
/// draws it once more at the floors.
fn pack_pages(
    extents: &[(f32, f32)],
    spans: &[f32],
    clear: &[f32],
    span_at: &dyn Fn(usize, f32) -> f32,
    room: &PageRoom,
    options: &EngraveOptions,
) -> Vec<(std::ops::Range<usize>, f32)> {
    let count = extents.len();
    let unpacked = assign_pages(
        extents,
        spans,
        clear,
        room.first_page_height,
        room.page_height,
        options,
        room.ink_budget,
    );
    let open = |ranges: Vec<std::ops::Range<usize>>| -> Vec<(std::ops::Range<usize>, f32)> {
        ranges.into_iter().map(|range| (range, 1.0)).collect()
    };
    // One page cannot be saved, and no systems is `assign_pages`' own answer.
    if unpacked.len() <= 1 {
        return open(unpacked);
    }

    let systems = SystemMetrics {
        extents,
        spans,
        clear,
        span_at,
    };
    // The furthest end a page starting at `start` reaches with every gap at
    // its floor: the factor-1 fill, extended while the next system still fits.
    let reach = |start: usize, available: f32| -> usize {
        let mut end = page_end(
            extents,
            spans,
            clear,
            start,
            available,
            room.ink_budget,
            options,
        );
        while end < count
            && !at_system_limit(end - start, options)
            && page_fits(
                start..end + 1,
                0.0,
                &systems,
                available,
                room.ink_budget,
                options,
            )
        {
            end += 1;
        }
        end
    };

    // `rest[i]`: the fewest pages systems `i..` need when they all start on a
    // page of `page_height`.
    let mut rest = vec![0usize; count + 1];
    for start in (0..count).rev() {
        rest[start] = 1 + rest[reach(start, room.page_height)];
    }
    let packed = 1 + rest[reach(0, room.first_page_height)];
    if packed >= unpacked.len() {
        return open(unpacked);
    }

    let mut pages = Vec::new();
    let mut budget = packed;
    let mut start = 0;
    while start < count {
        let available = if pages.is_empty() {
            room.first_page_height
        } else {
            room.page_height
        };
        let mut end = page_end(
            extents,
            spans,
            clear,
            start,
            available,
            room.ink_budget,
            options,
        );
        // The systems after this page still fit in the pages left: stay open.
        if rest[end] < budget {
            pages.push((start..end, 1.0));
        } else {
            // `rest[start] <= budget` holds at every page start, so the scan
            // stops at or before the floors' own reach, and the range fits at
            // factor 0.
            while rest[end] >= budget {
                end += 1;
            }
            // The widest factor in `[0, 1]` at which the chosen range still
            // fits: `0.0` passes (the range is within `reach`) and `1.0`
            // fails (the factor-1 fill stopped short of `end`), so 20
            // bisection steps, keeping the passing end, land on it without
            // ever returning an untested value.
            let mut lo = 0.0;
            let mut hi = 1.0;
            for _ in 0..20 {
                let mid = (lo + hi) * 0.5;
                if page_fits(
                    start..end,
                    mid,
                    &systems,
                    available,
                    room.ink_budget,
                    options,
                ) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            pages.push((start..end, lo));
        }
        budget -= 1;
        start = end;
    }
    pages
}

/// Whether a page already holds as many systems as the style allows.
fn at_system_limit(taken: usize, options: &EngraveOptions) -> bool {
    match options.system.per_page {
        SystemsPerPage::Fit => false,
        SystemsPerPage::AtMost(limit) => taken >= limit.max(1),
    }
}

/// The gap to leave between the systems of one page.
///
/// A page that is not the last one is filled: whatever height the systems do
/// not use is shared out between them, up to a limit, so the music reaches the
/// bottom margin instead of stopping short of it. `min_gap` is the least this
/// page may leave: `system.gap` on an open page, less on one closed up to take
/// more systems, which spreading must not undo.
fn system_spacing(
    extents: &[(f32, f32)],
    spans: &[f32],
    clear: &[f32],
    available: f32,
    options: &EngraveOptions,
    is_last_page: bool,
    min_gap: f32,
) -> f32 {
    if extents.len() < 2 || is_last_page {
        return min_gap;
    }
    // Spare height is what the page has left once the systems are packed at
    // the minimum gap. It is measured to the last system's ink, not to its last
    // staff line, so that spreading the systems cannot push a low note off the
    // page the packing had just made room for.
    let mut previous: Option<(usize, f32, f32)> = None;
    let mut last_bottom = spans[0];
    for (index, (_, max_y)) in extents.iter().enumerate() {
        let span = spans[index];
        let top = next_top(previous, index, &|pair| clear[pair], min_gap);
        previous = Some((index, top, span));
        last_bottom = top + span.max(*max_y);
    }
    let spare = available - last_bottom;
    let gap = min_gap + spare / (extents.len() - 1) as f32;
    // A `max_gap` below `min_gap` (a saved setting) must not empty the range.
    gap.clamp(min_gap, options.system.max_gap.max(min_gap))
}

/// The least top-to-top distance at which each system's ink keeps
/// [`SYSTEM_CLEARANCE`] from the next system's, ink in different columns of the
/// page not counting against each other: entry `i` is for the pair `i`,
/// `i + 1`. The last system has no partner, so its entry is never read.
///
/// Kept as one value per pair, apart from the extents, so that every page
/// caller stacks through [`next_top`] over the same input.
fn skyline_clearances(skylines: &[Skyline]) -> Vec<f32> {
    (0..skylines.len())
        .map(|index| {
            skylines.get(index + 1).map_or(f32::NEG_INFINITY, |next| {
                skyline_clearance(&skylines[index], next, SYSTEM_CLEARANCE)
            })
        })
        .collect()
}

/// The distances [`skyline_clearances`] would give if each system's ink were
/// one block as tall as its extent: the most any column can ask for.
#[cfg(test)]
fn ink_clearances(extents: &[(f32, f32)]) -> Vec<f32> {
    (0..extents.len())
        .map(|index| {
            extents.get(index + 1).map_or(f32::NEG_INFINITY, |next| {
                extents[index].1 + SYSTEM_CLEARANCE - next.0
            })
        })
        .collect()
}

/// Where the system after one at `previous_top`, with staff span
/// `previous_span`, goes: `gap` below its last staff line, or lower where
/// `clear` (their ink's least top-to-top distance) asks for more.
///
/// The nominal gap is measured staff line to staff line, which is what keeps
/// systems evenly spaced whatever they contain; ink only comes into it when
/// something would otherwise collide.
fn system_top(previous_top: f32, previous_span: f32, clear: f32, gap: f32) -> f32 {
    (previous_top + previous_span + gap).max(previous_top + clear)
}

/// The top of system `index` on a page that holds `previous` (the system
/// above it: its index, top and staff span) or nothing yet (`0.0`). The one
/// place a page stacks one system under another, so that the page fit, the
/// packing, the spreading and the placement cannot disagree.
fn next_top(
    previous: Option<(usize, f32, f32)>,
    index: usize,
    clear: &dyn Fn(usize) -> f32,
    gap: f32,
) -> f32 {
    match previous {
        None => 0.0,
        Some((above, top, span)) => {
            debug_assert_eq!(above + 1, index, "systems stack in order");
            system_top(top, span, clear(above), gap)
        }
    }
}

/// The topmost and bottommost ink a system puts on the page, relative to the
/// top line of its first staff.
fn system_extent(system: &SystemLayout, metrics: &Metrics) -> (f32, f32) {
    let mut min = 0.0f32;
    let mut max = 0.0f32;
    let mut cover = |low: f32, high: f32| {
        min = min.min(low);
        max = max.max(high);
    };
    for mark in system.marks() {
        match &mark.kind {
            MarkKind::Glyph(glyph) => {
                // Rotation applied, not just the font's own bbox: a wiggle
                // segment stood upright reaches further down than it does lying
                // flat.
                let box_ = crate::hit::glyph_bounds(glyph, metrics);
                cover(box_.top, box_.bottom);
            }
            MarkKind::Line(line) => {
                let half = line.thickness * 0.5;
                cover(
                    line.from.y.min(line.to.y) - half,
                    line.from.y.max(line.to.y) + half,
                );
            }
            MarkKind::Path(shape) => {
                for command in &shape.path.commands {
                    for point in path_points(command) {
                        cover(point.y, point.y);
                    }
                }
            }
            // Down to the ink its glyphs set, as `system_skyline` reads it: a
            // descender or a bracket under a line of words reaches the system
            // below.
            MarkKind::Text(text) => {
                let hang = metrics.text.ink_descent_in(
                    text.family.as_deref(),
                    &text.content,
                    text.style.italic,
                    text.style.bold,
                );
                cover(
                    text.position.y - text.size,
                    text.position.y + text.size * hang,
                )
            }
        }
    }
    (min, max)
}

fn new_page(options: &EngraveOptions, space_mm: f32) -> PageLayout {
    PageLayout {
        size: options.page.size,
        staff_space_mm: space_mm,
        marks: Vec::new(),
        systems: Vec::new(),
    }
}

fn staff_keys(score: &Score, parts: &Parts) -> Vec<StaffKey> {
    let mut keys = Vec::new();
    for (part_index, part) in score.parts.iter().enumerate() {
        if !parts.covers(part_index) {
            continue;
        }
        // A part with no staves still needs one, otherwise its measures would
        // have nowhere to go.
        let count = part.staves.len().max(1);
        for staff in 0..count {
            keys.push(StaffKey {
                part: part_index,
                staff,
            });
        }
    }
    keys
}

/// Height of one staff, from its top line to its bottom line.
const STAFF_SPAN: f32 = (STAFF_LINES - 1) as f32;

/// Where each staff's top line sits, measured from the top of the system.
///
/// Staves of one part sit closer together than staves of different parts, which
/// is what makes a piano's two halves read as one instrument.
/// What separates one staff of a system from the one above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StaffBoundary {
    /// Two staves of one instrument, such as a piano's grand staff.
    SameInstrument,
    /// Two instruments the score shows as one family.
    SameGroup,
    /// Two instruments no family holds together.
    DifferentGroup,
}

/// What separates two adjacent staves.
///
/// Two instruments are of one family when some group holds both of them, which
/// is the same question the barlines ask. Asking instead whether any group
/// divides them would part a section from its own sub-group — the cello from
/// the violins it is bracketed with, because a divisi line covers the violins
/// alone.
///
/// A score that declares no families is one family, not a page of strangers.
fn staff_boundary(groups: &[PartGroup], above: StaffKey, below: StaffKey) -> StaffBoundary {
    if above.part == below.part {
        return StaffBoundary::SameInstrument;
    }
    let together = groups.is_empty()
        || groups
            .iter()
            .any(|group| group.contains(above.part) && group.contains(below.part));
    if together {
        StaffBoundary::SameGroup
    } else {
        StaffBoundary::DifferentGroup
    }
}

fn staff_offsets(score: &Score, staves: &[StaffKey], options: &EngraveOptions) -> Vec<f32> {
    let mut offsets = Vec::with_capacity(staves.len());
    let mut y = 0.0;
    for (index, key) in staves.iter().enumerate() {
        if index > 0 {
            y += STAFF_SPAN
                + match staff_boundary(&score.groups, staves[index - 1], *key) {
                    StaffBoundary::SameInstrument => options.system.staff_gap,
                    StaffBoundary::SameGroup => options.system.part_gap,
                    StaffBoundary::DifferentGroup => options.system.group_gap,
                };
        }
        offsets.push(y);
    }
    offsets
}

/// `offsets`, with each boundary's gap widened to at least `needs[i]` (the
/// least top-to-top distance boundary `i` must have so the rows of directions,
/// ink and lyrics between two staves clear them; see [`boundary_ink_needs`]
/// and [`lyric_needs`]) and every following offset
/// carried down by the same amount — the same way one system's own gap grows
/// and pushes the rest of the page down with it.
///
/// A need is a floor, not an addition: closing up gaps at a packing factor
/// below 1.0 shrinks the nominal gap `needs` was measured against, and the
/// floor has to win there too, or closing the page back up recreates the
/// collision `needs` was found to fix.
///
/// `needs` may be shorter than `offsets` (the common case, where nothing
/// needs to move is a no-op) or empty. `needs[0]`, if present, is unused:
/// there is no staff above the first to widen a boundary against.
fn apply_needs(offsets: Vec<f32>, needs: &[f32]) -> Vec<f32> {
    let mut previous = 0.0;
    let mut top = 0.0;
    let mut widened = Vec::with_capacity(offsets.len());
    for (index, offset) in offsets.into_iter().enumerate() {
        let gap = offset - previous;
        previous = offset;
        let need = needs.get(index).copied().unwrap_or(0.0);
        top += gap.max(need);
        widened.push(top);
    }
    widened
}

/// The least top-to-top distance each boundary of an already-drawn `system`
/// must have, indexed like [`staff_offsets`]'s result, so that no sung
/// staff's lyrics — and the row of dynamics, hairpins and pedal marks placed
/// under them — meet the ink of the staff below it. `needs[0]`, if present,
/// is unused. See [`settle_needs`]'s doc comment for how a caller is
/// expected to use this, repeatedly, to reach a boundary that actually
/// clears rather than one that merely looked clear on the drawing this
/// measured.
///
/// The gap between two staves is otherwise a fixed distance, deaf to what
/// either staff draws into it: a busy accompaniment's beam can reach up out
/// of the lower staff as easily as a verse can reach down out of the upper
/// one. Only a staff that carries lyrics is checked, so a system with no sung
/// staff is untouched.
///
/// Both sides are read column by column ([`skyline_clearance`]): a verse has
/// to clear only the ink beneath it, not the highest note anywhere on the
/// staff below, and the staff's five lines run under every column, so a verse
/// still clears the top line wherever it hangs. The sung staff contributes
/// what hangs below everything else on it, its lyrics and whatever direction
/// row or octave line shares their clearance, down to the descenders: its
/// notes' own stems and beams were already fine before the staff had lyrics,
/// and a curve leaving it for the staff below is drawn on the staff it leaves
/// (see [`curve_marks`]), reaching towards the gap on purpose, not as a
/// collision.
///
/// The staff below counts every mark but a row of directions, hairpins, pedal
/// marks or chord names (its own above-placed row is centred by
/// [`row_above`]/[`row_below`] between whatever ink stands on each side of it,
/// so reading its current, possibly still-squeezed position would open the
/// boundary for a reason unrelated to lyrics) and the ink that spans the gap on
/// purpose (see [`spans_the_gap`], named by identity in `cross`). Everything
/// left in is assumed to be drawn relative to its own staff, so that its reach
/// does not depend on the gap the system was drawn at; a tie or slur between
/// two chords of one voice, one of them shifted to another staff, is not
/// named in `cross` and breaks that assumption. Nothing is left out for how
/// far it reaches: a last verse can hang past the staff below's top line while
/// the gap is still nominal, and dropping it there would make the need grow as
/// the gap opens, which [`settle_needs`]' halving guard reads as a row it
/// cannot settle and leaves short.
fn lyric_needs(system: &SystemLayout, metrics: &Metrics, cross: &CrossStaff) -> Vec<f32> {
    let mut needs = vec![0.0; system.staves.len()];
    let columns = columns_to(system.right);
    for index in 0..system.staves.len().saturating_sub(1) {
        let above = &system.staves[index];
        if !above
            .marks
            .iter()
            .any(|mark| mark.role() == MarkRole::Lyric)
        {
            continue;
        }
        let below = &system.staves[index + 1];
        let upper_marks = gap_marks_of(above);
        let lower_marks = gap_marks_of(below);
        let beam_group = cross_staff_beam_obstacles(metrics, &upper_marks, &lower_marks);
        let hanging = above
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(above.marks.iter())
            .filter(|mark| {
                matches!(
                    mark.role(),
                    MarkRole::Lyric
                        | MarkRole::Direction
                        | MarkRole::Hairpin
                        | MarkRole::Pedal
                        | MarkRole::OctaveLine
                )
            });
        // A syllable reaches only as low as its glyphs' ink, which is what
        // clears the staff below; direction text keeps the descent box that
        // its own row is placed by.
        let mut verses = Skyline::new(columns);
        for mark in hanging {
            let depth = if mark.role() == MarkRole::Lyric {
                TextDepth::Ink
            } else {
                TextDepth::Descent
            };
            verses.add_mark(mark, metrics, depth);
        }
        let beneath = staff_skyline(below, metrics, columns, system.left, system.right, |mark| {
            !matches!(
                mark.role(),
                MarkRole::Direction | MarkRole::Hairpin | MarkRole::Pedal | MarkRole::ChordSymbol
            ) && !spans_the_gap(mark, metrics, cross, &beam_group)
        });
        // Both skylines are in page coordinates as drawn, so the clearance is
        // how far the lower staff has to move down; add the gap it was drawn at.
        let clearance = skyline_clearance(&verses, &beneath, VERSE_CLEARANCE);
        if clearance.is_finite() {
            needs[index + 1] = clearance + (below.top - above.top);
        }
    }
    needs
}

/// `staff`'s ink as a skyline over `columns` columns: the marks `counts`
/// keeps, text down to its descenders, and the staff's own five lines over
/// `[left, right]`, so no column reads clearer than the lines.
fn staff_skyline(
    staff: &StaffLayout,
    metrics: &Metrics,
    columns: usize,
    left: f32,
    right: f32,
    counts: impl Fn(&Mark) -> bool,
) -> Skyline {
    let mut skyline = Skyline::new(columns);
    skyline.cover(left, right, staff.top, staff.top + STAFF_SPAN);
    let measures = staff.measures.iter().flat_map(|measure| &measure.marks);
    for mark in measures.chain(staff.marks.iter()) {
        if counts(mark) {
            skyline.add_mark(mark, metrics, TextDepth::Descent);
        }
    }
    skyline
}

/// One drawing of a system, as [`settle_needs`] asks for it.
struct Drawn {
    system: SystemLayout,
    /// First staff line to last, as drawn.
    span: f32,
    shown: Vec<StaffKey>,
    /// The ink needs of this drawing, per boundary; they do not depend on the
    /// gaps the system was drawn at.
    ink_needs: Vec<f32>,
    /// The ink of this drawing that spans a gap on purpose, which
    /// [`lyric_needs`] leaves out of the staff below a sung one.
    cross_staff: CrossStaff,
}

/// A system drawn with every boundary need settled.
struct Settled {
    system: SystemLayout,
    span: f32,
    shown: Vec<StaffKey>,
    /// What the returned system was drawn with; passing it back to the draw
    /// closure redraws exactly this system.
    // Callers settle from `floor` instead; only the tests read this one.
    #[cfg_attr(not(test), allow(dead_code))]
    drawn_with: Vec<f32>,
    /// Per boundary, the larger of `drawn_with`, the returned drawing's ink
    /// needs and its [`lyric_needs`], whether or not each was short at this
    /// drawing's gaps: the floor packing and the fit must honour at any gap
    /// factor.
    floor: Vec<f32>,
}

/// The element-wise larger of two per-boundary vectors; the shorter one counts
/// as zero past its end.
fn widest(a: &[f32], b: &[f32]) -> Vec<f32> {
    (0..a.len().max(b.len()))
        .map(|index| {
            let left = a.get(index).copied().unwrap_or(0.0);
            let right = b.get(index).copied().unwrap_or(0.0);
            left.max(right)
        })
        .collect()
}

/// Emits a system with its boundary needs settled: `draw` is called once at
/// `start` (the caller's own starting needs, `Vec::new()` where there are
/// none), then, as long as measuring the drawing it produced turns up a
/// boundary whose own gap, as actually drawn, still falls short of what was
/// just measured for it, again — drawn at most three times in total (the
/// first at `start`, then up to two corrections), since a need already found
/// is never allowed to shrink back down (see `correct` below) and every
/// boundary converges within a couple of passes once it does not. The last
/// drawing is not re-measured again afterwards: if the loop runs out of
/// passes while a boundary is still short, what is returned is whatever that
/// last drawing came out to, not a further-corrected estimate of it.
/// Comparing against the drawn gap itself, rather than the previous pass's
/// stored need, means a boundary whose need turns out to be less than its
/// own nominal gap — nothing to open up — never forces an unneeded extra
/// drawing, which matters on an edit-and-redraw path that otherwise pays for
/// this on every system, collision or not.
///
/// Two need states are kept apart. `lyric` is the correction state described
/// below, starting at `start`. `ink` follows the drawing's own `ink_needs`,
/// which do not move with the gap, so a boundary found short is raised to
/// exactly its need and never doubled. Each drawing uses the larger of the
/// two per boundary. The halving guard and the doubling read `lyric` only: if
/// an ink floor counted as an already opened boundary, a lyric shortfall there
/// would be doubled past what it needs.
///
/// Verses and octave lines are drawn against their own staff, and the staff
/// below is read without the ink that spans the gap on purpose, so what
/// [`lyric_needs`] measures for them is the same at every gap: the first
/// shortfall is found with nothing opened (`opened == 0.0`), `correct` returns
/// it unchanged, and the next drawing clears it; on a re-emission from
/// `start` the need is no larger than what `start` already opened, so there
/// is no shortfall at all. The correction below is for
/// what can still move with the gap: a row of directions placed under a sung
/// staff, which `row_below` centres when it does not fit between the lyrics
/// and the staff below. That happens where (i) the gap holds a cross-staff
/// beam, which `boundary_ink_needs` leaves without a row term while
/// `place_directions` places the row against it, or (ii) a cross-staff curve
/// or tuplet number lies in the row's columns, which placement counts and the
/// need does not: that includes a curve stored on another staff that arches
/// over the sung staff's bottom line (`reaching_ink`), which only placement
/// reads on the row's own side.
///
/// There a boundary whose gap was already opened by a previous pass (`floor`,
/// or this function's own previous iteration) and still comes up short is not
/// treated as still needing exactly its newly measured shortfall: the
/// centring splits whatever room was added evenly between the row and the
/// staff below, so widening the boundary by that shortfall only moves the row
/// half as far, leaving half of it as a new, smaller shortfall next time.
/// Correcting for that (asking for twice the new shortfall past the gap
/// already given) reaches the point where the row stops being centred and
/// holds still in one further pass instead of many ever-smaller ones. A
/// boundary opened for the first time, or one whose row was never centred to
/// begin with (no row, or one that already fit — both hold the row at a
/// fixed distance from the staff's own ink, unmoved by how far the boundary
/// opens), is not corrected this way: there, the newly measured shortfall
/// already is the answer, and doubling it would overshoot.
///
/// Nothing stops some other, unforeseen source of ink from moving with the
/// gap in a way that does not halve, though: this is checked for and guarded
/// against explicitly (a shortfall that has not at least halved since the
/// pass before reverts that boundary to what it already had, rather than
/// doubling into a second guess on top of a wrong first one), because unlike a
/// shortfall that merely takes a few extra passes to reach zero, one that does
/// not shrink at the rate doubling assumes would otherwise have this function
/// widen the boundary further each pass without ever converging to the least
/// gap that clears.
///
/// `start` lets a packed page's re-emission at closed-up gaps start from what
/// the same system already needed at its own, wider gaps, in case closing
/// them back up would otherwise recreate that collision before this pass
/// gets a chance to measure it.
fn settle_needs<F>(metrics: &Metrics, start: Vec<f32>, draw: F) -> Settled
where
    F: Fn(&[f32]) -> Drawn,
{
    // A boundary this pass measured a fresh shortfall for, corrected as the
    // doc comment above describes where the boundary was already open
    // (`opened`, the need it was drawn with this pass, `0.0` the first time)
    // beforehand.
    let correct = |opened: f32, found: f32| -> f32 {
        if opened > 0.0 && found > opened {
            found + (found - opened)
        } else {
            found
        }
    };
    let mut lyric = start;
    let mut drawn_with = lyric.clone();
    let mut drawn = draw(&drawn_with);
    lyric.resize(drawn.system.staves.len(), 0.0);
    drawn_with.resize(drawn.system.staves.len(), 0.0);
    let mut ink = vec![0.0; lyric.len()];
    // The shortfall each boundary measured last pass (`0.0` where there was
    // none, or none yet), so this pass can tell whether it halved the way
    // `row_below`'s centring guarantees, rather than trusting every pass's
    // correction equally regardless of what it is correcting for.
    let mut previous_shortfall = vec![0.0; lyric.len()];
    for _ in 0..2 {
        let found = lyric_needs(&drawn.system, metrics, &drawn.cross_staff);
        let mut corrected = lyric.clone();
        let mut short = false;
        for (index, staff) in drawn.system.staves.iter().enumerate() {
            let gap = if index == 0 {
                0.0
            } else {
                staff.top - drawn.system.staves[index - 1].top
            };
            if index > 0
                && let Some(&need) = drawn.ink_needs.get(index)
                && need - gap > 1e-4
            {
                ink[index] = need.max(ink[index]);
                short = true;
            }
            let shortfall = found[index] - gap;
            if shortfall <= 1e-4 {
                previous_shortfall[index] = 0.0;
                continue;
            }
            let opened = lyric[index];
            let before = previous_shortfall[index];
            if opened > 0.0 && before > 0.0 && shortfall > before * 0.5 + 1e-4 {
                // Did not halve: whatever is reaching into this boundary is
                // not settling the way a centred direction row does, so it is
                // left at what it already had rather than corrected further.
                // `previous_shortfall[index]` is left as it was, not reset,
                // so a boundary that is still not halving next pass reverts
                // again instead of getting one more, unguarded correction.
                continue;
            }
            corrected[index] = corrected[index].max(correct(opened, found[index]));
            previous_shortfall[index] = shortfall;
            short = true;
        }
        if !short {
            break;
        }
        lyric = corrected;
        drawn_with = widest(&lyric, &ink);
        drawn = draw(&drawn_with);
    }
    let floor = widest(
        &widest(&drawn_with, &drawn.ink_needs),
        &lyric_needs(&drawn.system, metrics, &drawn.cross_staff),
    );
    Settled {
        system: drawn.system,
        span: drawn.span,
        shown: drawn.shown,
        drawn_with,
        floor,
    }
}

/// Scale factor for the inter-staff gaps that makes a staff span of
/// `4 * staves + gaps` fit `room`, never below `least`; 1.0 when it
/// already fits or there are no gaps.
fn gap_factor(staves: usize, gaps: f32, room: f32, least: f32) -> f32 {
    if gaps <= 0.0 {
        return 1.0;
    }
    let fixed = STAFF_SPAN * staves as f32;
    // `f32::clamp` panics if its bounds are out of order; `least` is a saved
    // setting a user could set above 1.0, so combine them instead.
    ((room - fixed) / gaps).max(least).min(1.0)
}

/// What a gap of `kind` set to `nominal` may close to: its floor in
/// `SystemStyle::least_gaps`, but never more than `nominal` itself.
fn least_boundary_gap(options: &EngraveOptions, kind: StaffBoundary, nominal: f32) -> f32 {
    let floors = &options.system.least_gaps;
    let defaults = GapFloors::default();
    let (floor, fallback) = match kind {
        StaffBoundary::SameInstrument => (floors.staff, defaults.staff),
        StaffBoundary::SameGroup => (floors.part, defaults.part),
        StaffBoundary::DifferentGroup => (floors.group, defaults.group),
    };
    least_gap(floor, fallback, nominal)
}

/// The gap a page closed by `factor` leaves between its systems: `system.gap`
/// scaled by `factor`, but no tighter than the system floor in
/// `SystemStyle::least_gaps`. A gap already set below that floor stays as set,
/// so at factor 1 this is always `system.gap`.
fn packed_system_gap(options: &EngraveOptions, factor: f32) -> f32 {
    let gap = options.system.gap;
    let floor = least_gap(
        options.system.least_gaps.system,
        GapFloors::default().system,
        gap,
    );
    (gap * factor).max(floor)
}

/// `options` with the three inter-staff gaps multiplied by `factor`, each
/// closed no further than its floor in `SystemStyle::least_gaps`, and nothing
/// else changed. A gap already set below its floor stays as set, so factor 0
/// is every gap at its floor.
fn with_gap_factor(options: &EngraveOptions, factor: f32) -> EngraveOptions {
    let closed = |kind: StaffBoundary, nominal: f32| {
        (nominal * factor).max(least_boundary_gap(options, kind, nominal))
    };
    EngraveOptions {
        system: SystemStyle {
            staff_gap: closed(StaffBoundary::SameInstrument, options.system.staff_gap),
            part_gap: closed(StaffBoundary::SameGroup, options.system.part_gap),
            group_gap: closed(StaffBoundary::DifferentGroup, options.system.group_gap),
            ..options.system
        },
        ..options.clone()
    }
}

/// [`with_gap_factor`] and the staff size set to `space_mm`.
fn fitted_options(options: &EngraveOptions, factor: f32, space_mm: f32) -> EngraveOptions {
    EngraveOptions {
        staff: StaffStyle { space_mm },
        ..with_gap_factor(options, factor)
    }
}

/// Staff space, in mm, at which a staff span of `span` plus `fixed`
/// staff spaces of heading fills `body_mm` exactly.
fn fitting_space(body_mm: f32, span: f32, fixed: f32) -> f32 {
    body_mm / (span + fixed)
}

/// What it takes to make a system too tall for its page fit: the factor its
/// gaps close by, and the staff space to draw it at.
struct Fit {
    /// Factor applied to `staff_gap`, `part_gap` and `group_gap`.
    gap_factor: f32,
    /// Staff space the fitted system is drawn at.
    space_mm: f32,
}

/// Compresses a system's inter-staff gaps to make its span fit `room`,
/// closing them no further than `least`; if that still leaves the span over
/// `room`, scales the whole staff down instead so the floored span exactly
/// fills `body_mm` (the printable page height, in mm, with no staff size
/// divided out of it yet).
///
/// `room` and `nominal` must be the room and the staff space it was computed
/// at — the pair a caller re-fitting against a smaller room after measuring
/// real ink passes in place of the original nominal, since that room is only
/// meaningful in that space's staff spaces.
///
/// [`engrave`] fits through [`fit_with_floors`] only, which carries every
/// floor per boundary; this is the case of it with one scalar fraction of the
/// gaps as the only floor, kept to pin that reduction in tests.
#[cfg(test)]
fn fit(staves: usize, gaps: f32, least: f32, room: f32, nominal: f32, body_mm: f32) -> Fit {
    let factor = gap_factor(staves, gaps, room, least);
    let fixed_span = STAFF_SPAN * staves as f32;
    if fixed_span + gaps * factor <= room {
        return Fit {
            gap_factor: factor,
            space_mm: nominal,
        };
    }
    // `gap_factor` only clamps to `least` when compression alone cannot reach
    // `room`, which is exactly this branch's condition, so the floored span
    // is `fixed_span + gaps * least` regardless of `factor`'s exact value.
    let span_min = fixed_span + gaps * least;
    // `room = body_mm / nominal - fixed`, so this recovers `fixed` — the
    // heading, in staff spaces — without measuring it again.
    let fixed = body_mm / nominal - room;
    Fit {
        gap_factor: least,
        space_mm: fitting_space(body_mm, span_min, fixed),
    }
}

/// Like `fit`, except each boundary of the system carries its own least
/// top-to-top gap (`boundaries[i] == (g_i, h_i)`: `g_i` the boundary's own
/// share of `fit`'s `gaps`, `h_i` the least it may close to: the larger of the
/// floor its ink and lyric needs put under it — see [`boundary_ink_needs`] and
/// [`lyric_needs`] — and the floor of its kind in `SystemStyle::least_gaps`,
/// never above `g_i`), which a single scale-and-check cannot honour:
/// compressing every boundary by the same factor can close a floored one past
/// what it is allowed to give up.
///
/// Water-fills instead: boundaries whose floor the current factor would
/// violate are pinned at their floor and taken out of what the factor still
/// has to close, which can only lower the factor further and so can only pin
/// more boundaries, never fewer — so this converges in at most
/// `boundaries.len()` passes. Once every boundary is either compressed by the
/// one factor or pinned at its own floor, the span left over is scaled the
/// way `fit` scales its own floored span.
///
/// The factor itself has no floor: a boundary with any floor to keep is pinned
/// before it, so when even that is not enough every gap is at its floor (the
/// only ones left open have none) and the factor returned is 0.
fn fit_with_floors(
    staves: usize,
    boundaries: &[(f32, f32)],
    room: f32,
    nominal: f32,
    body_mm: f32,
) -> Fit {
    let fixed_span = STAFF_SPAN * staves as f32;
    let mut pinned = vec![false; boundaries.len()];
    let (factor, floored) = loop {
        let open: f32 = boundaries
            .iter()
            .zip(&pinned)
            .filter(|&(_, &p)| !p)
            .map(|(&(g, _), _)| g)
            .sum();
        let floored: f32 = boundaries
            .iter()
            .zip(&pinned)
            .filter(|&(_, &p)| p)
            .map(|(&(_, h), _)| h)
            .sum();
        let factor = gap_factor(staves, open, room - floored, 0.0);
        let mut pinned_more = false;
        for (index, &(g, h)) in boundaries.iter().enumerate() {
            if !pinned[index] && g * factor < h {
                pinned[index] = true;
                pinned_more = true;
            }
        }
        if !pinned_more {
            break (factor, floored);
        }
    };
    // Asked of the shortfall itself rather than of the closed span: with no
    // floor under the factor, rounding in the latter could send a span that
    // exactly fits down the scaling branch below, which would then draw the
    // score larger than `nominal`.
    if room - floored - fixed_span >= 0.0 {
        return Fit {
            gap_factor: factor,
            space_mm: nominal,
        };
    }
    let span_min = fixed_span + floored;
    let fixed = body_mm / nominal - room;
    Fit {
        gap_factor: 0.0,
        space_mm: fitting_space(body_mm, span_min, fixed),
    }
}

/// The room, in staff spaces, a system's staff span may take on the
/// tightest page at `space_mm`: the printable height less the title block,
/// measured on a scratch page that is thrown away. The rights line takes
/// nothing: it hangs in the bottom margin.
///
/// The title block is measured as if nothing stood above the first staff
/// line, which a tempo mark or a tuplet bracket can still make taller once
/// the system is actually drawn; `engrave`'s correction pass covers that.
/// The title block is non-negative, so the room this gives is always the
/// tightest page's — the first, under the heading — without comparing it
/// against a page with no heading at all.
fn staff_room(
    score: &Score,
    options: &EngraveOptions,
    text: &dyn TextMetrics,
    space_mm: f32,
) -> f32 {
    let body =
        (options.page.size.height_mm - options.page.margins.top - options.page.margins.bottom)
            / space_mm;
    // Only the width matters here, for a title too long to stand at full size.
    let width =
        (options.page.size.width_mm - options.page.margins.left - options.page.margins.right)
            / space_mm;

    let mut scratch = new_page(options, space_mm);
    let heading = emit_headings(score, &mut scratch, options, text, 0.0, width, 0.0);
    let heading_height = heading.height_above(0.0, options);

    body - heading_height
}

/// The largest amount, in staff spaces, that a page's last staff line falls
/// below the text block; `None` if every page's staff lines stay inside it.
///
/// Measured on the drawn layout rather than assumed, because `staff_room`'s
/// heading estimate can undershoot once ink above the first staff — a tempo
/// mark, a tuplet bracket — makes the real title block taller.
fn tall_overrun(options: &EngraveOptions, layout: &Layout) -> Option<f32> {
    let mut worst: f32 = 0.0;
    for page in &layout.pages {
        let bottom =
            (options.page.size.height_mm - options.page.margins.bottom) / page.staff_space_mm;
        if let Some(last) = page.systems.last().and_then(|system| system.staves.last()) {
            worst = worst.max(last.top + STAFF_SPAN - bottom);
        }
    }
    (worst > 0.0).then_some(worst)
}

fn measure_of(score: &Score, key: StaffKey, index: usize) -> Option<&Measure> {
    score
        .parts
        .get(key.part)?
        .staves
        .get(key.staff)?
        .measures
        .get(index)
}

/// Walks every staff once to work out which attributes apply where.
///
/// Attributes are inherited from the previous measure, so this cannot be done
/// while laying a measure out in isolation.
fn resolve_attributes(score: &Score, staves: &[StaffKey]) -> Vec<Vec<StaffAttributes>> {
    let measure_count = score.measure_count();
    staves
        .iter()
        .map(|key| {
            let mut current = StaffAttributes {
                clef: Clef::TREBLE,
                key: Key::C_MAJOR,
                previous_key: Key::C_MAJOR,
                time: TimeSignature::new(4, 4),
                clef_changed: true,
                key_changed: false,
                time_changed: true,
                changes: Vec::new(),
            };
            (0..measure_count)
                .map(|index| {
                    let measure = measure_of(score, *key, index);
                    let attributes = measure.map(|m| &m.attributes);
                    let mut next = current.clone();
                    next.clef_changed = false;
                    next.key_changed = false;
                    next.time_changed = false;
                    next.changes = Vec::new();
                    if index == 0 {
                        next.clef_changed = true;
                        next.time_changed = true;
                    }
                    if let Some(attributes) = attributes {
                        if let Some(clef) = attributes.clef
                            && clef != current.clef
                        {
                            next.clef = clef;
                            next.clef_changed = true;
                        }
                        if let Some(key) = &attributes.key
                            && *key != current.key
                        {
                            next.previous_key = current.key.clone();
                            next.key = key.clone();
                            next.key_changed = true;
                        }
                        if let Some(time) = &attributes.time
                            && *time != current.time
                        {
                            next.time = time.clone();
                            next.time_changed = true;
                        }
                    }
                    if let Some(measure) = measure {
                        next.changes = measure.clef_changes(&next.time);
                    }
                    current = next.clone();
                    // This measure's prefix still prints its opening clef;
                    // the next measure starts from the clef the last change
                    // left in force, so a stated clef equal to it is not
                    // reprinted.
                    if let Some((_, clef)) = next.changes.last() {
                        current.clef = *clef;
                    }
                    next
                })
                .collect()
        })
        .collect()
}

/// The `(measure, onset)` of an event `Score::locate` found, within its own
/// staff's measures.
///
/// `None` for anything `locate` cannot pin down against `attributes` — an
/// index a caller already validated but is re-checked here rather than
/// trusted, since a spanner end is user data and nothing upstream of this
/// guarantees it still points at something real.
fn event_position(
    score: &Score,
    key: StaffKey,
    attributes: &[StaffAttributes],
    at: EventAt,
) -> Option<(usize, Beats)> {
    let measure = measure_of(score, key, at.measure)?;
    let voice = measure.voices.get(at.voice)?;
    voice.events.get(at.event)?;
    let time = &attributes.get(at.measure)?.time;
    let onset = voice.events[..at.event]
        .iter()
        .fold(Beats::from_integer(0), |onset, event| {
            onset + event.whole_notes(time)
        });
    Some((at.measure, onset))
}

/// The measures one valid octave line spans on the staff it displaces.
///
/// Only a line [`octave_displacements`] accepted produces one of these, so the
/// list doubles as the set of valid lines: `emit_system` reads it for a
/// system that falls wholly inside a line's range and owes it a pass-through
/// segment, and [`Ends::of`] reads it to tell a valid line's ends from a
/// rejected one's.
///
/// `Copy`: cheap to filter into a per-system list when a staff hides (see
/// [`Shown`]) without borrowing back into the unfiltered one.
#[derive(Clone, Copy)]
struct OctaveSpan {
    staff_index: usize,
    spanner: Id,
    octaves: i8,
    /// Index, within the score, of the measure the line starts and ends in.
    /// Ordered so that `start <= end` regardless of which end the source
    /// named first.
    start: usize,
    end: usize,
    /// Whether the source named the later chord as `from`. A line drawn from
    /// that reversed pair still has to open its sign at the earlier chord.
    reversed: bool,
}

/// Every chord under an octave line, and by how much it is displaced.
///
/// An octave line's ends are chords, but what it displaces is every chord
/// between them, in every voice of their staff — a line drawn over a chord
/// says nothing about the other voice sounding under it, and a reader expects
/// both to move. A chord shifted onto another staff by [`Chord::staff_shift`]
/// is still keyed here by its own staff, the one its voice actually lives on:
/// that is the staff the line was drawn against, and it is the simplest rule
/// that stays consistent however the chord ends up drawn.
///
/// A line whose ends are not both chords of the same part and the same staff
/// is skipped rather than guessed at, since there is no single run of events
/// left to displace, and so is one with `octaves == 0`, which names no
/// direction to displace in. Alongside the map, every valid line's measure
/// range is collected too, for `emit_system` to spot a system that falls
/// wholly inside it and owes it a pass-through segment, and for [`Ends::of`]
/// to tell a valid line's ends from a rejected one's.
///
/// Two valid lines on the same staff may overlap or nest. This is a known
/// limitation: there is no attempt to stack them, and where they overlap
/// only the one with the larger `octaves` magnitude displaces, regardless of
/// which was named first in the score. A tie in magnitude keeps whichever was
/// seen first. Their signs are still drawn independently, at the same height,
/// so a reader sees two lines drawn over each other rather than a resolved
/// stack.
fn octave_displacements(
    score: &Score,
    staves: &[StaffKey],
    attributes: &[Vec<StaffAttributes>],
) -> (HashMap<Id, i8>, Vec<OctaveSpan>) {
    let mut displaced = HashMap::new();
    let mut spans = Vec::new();
    for part in &score.parts {
        for spanner in &part.spanners {
            let SpannerKind::OctaveLine { octaves } = spanner.kind else {
                continue;
            };
            if octaves == 0 {
                continue;
            }
            let (Some(Located::Chord(from)), Some(Located::Chord(to))) =
                (score.locate(spanner.from), score.locate(spanner.to))
            else {
                continue;
            };
            if from.part != to.part || from.staff != to.staff {
                continue;
            }
            let Some(staff_index) = staves
                .iter()
                .position(|key| key.part == from.part && key.staff == from.staff)
            else {
                continue;
            };
            let key = staves[staff_index];
            let staff_attributes = &attributes[staff_index];
            let (Some(start), Some(end)) = (
                event_position(score, key, staff_attributes, from),
                event_position(score, key, staff_attributes, to),
            ) else {
                continue;
            };
            let forward = start <= end;
            let (start, end) = if forward { (start, end) } else { (end, start) };
            spans.push(OctaveSpan {
                staff_index,
                spanner: spanner.id,
                octaves,
                start: start.0,
                end: end.0,
                reversed: !forward,
            });
            for (offset, measure_attributes) in staff_attributes[start.0..=end.0].iter().enumerate()
            {
                let index = start.0 + offset;
                let Some(measure) = measure_of(score, key, index) else {
                    continue;
                };
                let time = &measure_attributes.time;
                for voice in &measure.voices {
                    let mut onset = Beats::from_integer(0);
                    for event in &voice.events {
                        let position = (index, onset);
                        if let Event::Chord(chord) = event
                            && position >= start
                            && position <= end
                        {
                            let stronger = displaced.get(&chord.id).is_none_or(|current: &i8| {
                                octaves.unsigned_abs() > current.unsigned_abs()
                            });
                            if stronger {
                                displaced.insert(chord.id, octaves);
                            }
                        }
                        onset += event.whole_notes(time);
                    }
                }
            }
        }
    }
    (displaced, spans)
}

/// The measures one valid trill line spans, on the staff it is drawn
/// against, and which side of the staff it draws on.
///
/// Mirrors [`OctaveSpan`]: only a line [`trill_spans`] accepted produces one
/// of these, so the list doubles as the set of valid lines the same way
/// `octave_spans` does — `emit_system` reads it for a system that falls
/// wholly inside a line's range and owes it a pass-through segment, and
/// [`Ends::of`] builds `trill_above` from it rather than re-deriving each
/// line's validity and side on its own, so the two questions cannot drift
/// apart the way they would if computed twice.
///
/// `Copy`, for the same reason as [`OctaveSpan`].
#[derive(Clone, Copy)]
struct TrillSpan {
    staff_index: usize,
    spanner: Id,
    above: bool,
    /// See [`OctaveSpan::start`]/[`OctaveSpan::end`].
    start: usize,
    end: usize,
    /// See [`OctaveSpan::reversed`].
    reversed: bool,
}

/// Every valid trill line's measure range and drawn side.
///
/// The validity rule is [`octave_displacements`]'s: both ends chords of one
/// part and one staff, [`event_position`] resolving for each. A line that
/// fails it is skipped here, and so is filtered out wherever `Ends` is asked
/// which lines touch a chord, exactly as a rejected octave line is.
fn trill_spans(
    score: &Score,
    staves: &[StaffKey],
    attributes: &[Vec<StaffAttributes>],
) -> Vec<TrillSpan> {
    let mut spans = Vec::new();
    for part in &score.parts {
        for spanner in &part.spanners {
            if spanner.kind != SpannerKind::TrillLine {
                continue;
            }
            let (Some(Located::Chord(from)), Some(Located::Chord(to))) =
                (score.locate(spanner.from), score.locate(spanner.to))
            else {
                continue;
            };
            if from.part != to.part || from.staff != to.staff {
                continue;
            }
            let Some(staff_index) = staves
                .iter()
                .position(|key| key.part == from.part && key.staff == from.staff)
            else {
                continue;
            };
            let key = staves[staff_index];
            let staff_attributes = &attributes[staff_index];
            let (Some(start), Some(end)) = (
                event_position(score, key, staff_attributes, from),
                event_position(score, key, staff_attributes, to),
            ) else {
                continue;
            };
            let forward = start <= end;
            let (start, end) = if forward { (start, end) } else { (end, start) };
            // The side follows whichever chord sounds first, not
            // `spanner.from`: a reversed line's `tr` still sets the side from
            // the earlier chord, same as the anchor rule below treats it as
            // the line's start.
            let earlier = if forward { from } else { to };
            spans.push(TrillSpan {
                staff_index,
                spanner: spanner.id,
                above: trill_side(score, spanner, earlier),
                start: start.0,
                end: end.0,
                reversed: !forward,
            });
        }
    }
    spans
}

/// Which side a trill line draws on, once its ends are already known to be
/// chords of one part and one staff.
///
/// The spanner's own `placement` wins when the source set one. Otherwise the
/// line follows a `Trill` on the chord that sounds first — above unless that
/// ornament was placed below — and sits above when there is no `tr` at all.
/// `earlier` is that chord, not necessarily `spanner.from`: a reversed line
/// still takes its side from the chord it opens on.
fn trill_side(score: &Score, spanner: &Spanner, earlier: EventAt) -> bool {
    if let Some(placement) = spanner.placement {
        return placement != Placement::Below;
    }
    let below = matches!(
        score.event(earlier),
        Some(Event::Chord(chord))
            if chord.ornament.is_some_and(|ornament| {
                ornament.kind == OrnamentKind::Trill
                    && ornament.placement == Some(Placement::Below)
            })
    );
    !below
}

/// Gap between a mid-measure clef and whatever stands to its right.
const CLEF_CHANGE_GAP: f32 = 0.5;

/// How much smaller a percussion clef is drawn mid-measure, since Bravura has
/// no small form of its own for it and the full glyph would crowd the note.
const PERCUSSION_CLEF_CHANGE_SCALE: f32 = 0.8;

/// The scale a mid-measure clef of this shape is drawn at.
fn clef_change_scale(shape: ClefShape) -> f32 {
    if shape == ClefShape::Percussion {
        PERCUSSION_CLEF_CHANGE_SCALE
    } else {
        1.0
    }
}

/// Room a clef change needs to the left of the event carrying it.
fn clef_change_lead(metrics: &Metrics, clef: &Clef) -> f32 {
    metrics.width(clef.shape.change_glyph_name()) * clef_change_scale(clef.shape) + CLEF_CHANGE_GAP
}

/// Gap between the ink of a clef standing at a measure's end and the ink of
/// the barline after it. The reference engraver puts a clef change that opens
/// a measure there, before the barline, and measured over its output the clef's
/// right ink stands 0.33 to 0.39 spaces short of it.
const END_CLEF_GAP: f32 = 0.36;

/// Where a clef change's ink starts and stops, to the left and right of the
/// glyph's origin, at the size it is drawn.
fn clef_change_ink(metrics: &Metrics, clef: &Clef) -> (f32, f32) {
    let scale = clef_change_scale(clef.shape);
    let (left, right) = metrics.horizontal_extent(clef.shape.change_glyph_name());
    (left * scale, right * scale)
}

/// Room a measure keeps at its end, in front of the barline, for the clef
/// that opens the measure after it.
///
/// The clef belongs to the music that follows but is read before the barline:
/// the reference engraver draws a change at a measure's start, when it is not
/// also the start of a system, in the previous measure's last space at change
/// size. The room comes on top of what the last note keeps for itself, so the
/// barline moves right and the note stays where it was.
fn end_clef_reserve(metrics: &Metrics, clef: &Clef) -> f32 {
    let (left, right) = clef_change_ink(metrics, clef);
    END_CLEF_GAP + right - left
}

fn clef_width(metrics: &Metrics, clef: &Clef) -> f32 {
    metrics.width(clef.shape.glyph_name())
}

fn key_width(metrics: &Metrics, clef: &Clef, key: &Key) -> f32 {
    key::signature(clef, key)
        .into_iter()
        .map(|(_, accidental)| metrics.width(accidental.glyph_name()) + 0.1)
        .sum()
}

/// Room for the naturals a key change prints in front of its new signature.
/// Whether anything stands in the key signature's place: the new key's own
/// accidentals, or the naturals cancelling the old one when the new key is
/// open. Either needs the gap before the music; an open key with nothing to
/// cancel draws nothing and needs none.
fn key_block_drawn(metrics: &Metrics, attributes: &StaffAttributes) -> bool {
    !attributes.key.is_open()
        || (attributes.key_changed && cancellation_width(metrics, attributes) > 0.0)
}

/// The gap after a prefix's clef: [`PREFIX_GAP`] when a key or time signature
/// follows it, [`PREFIX_END_GAP`] when the music does.
fn clef_gap(metrics: &Metrics, attributes: &StaffAttributes, at_system_start: bool) -> f32 {
    let key_drawn = ((at_system_start && !attributes.key.is_open()) || attributes.key_changed)
        && key_block_drawn(metrics, attributes);
    let time_drawn = attributes.time_changed && attributes.time.is_printed();
    if key_drawn || time_drawn {
        PREFIX_GAP
    } else {
        PREFIX_END_GAP
    }
}

fn cancellation_width(metrics: &Metrics, attributes: &StaffAttributes) -> f32 {
    let count =
        key::cancellations(&attributes.clef, &attributes.previous_key, &attributes.key).len();
    if count == 0 {
        return 0.0;
    }
    count as f32 * (metrics.width(Accidental::Natural.glyph_name()) + 0.1) + KEY_CANCEL_GAP
}

fn time_width(metrics: &Metrics, time: &TimeSignature) -> f32 {
    match time.symbol() {
        TimeSymbol::Common => metrics.width("timeSigCommon"),
        TimeSymbol::Cut => metrics.width("timeSigCutCommon"),
        TimeSymbol::Numeric => {
            numerator_width(metrics, time).max(digits_width(metrics, time.beat_type()))
        }
    }
}

/// Room for the numerator, which is a row of groups with a plus between each.
fn numerator_width(metrics: &Metrics, time: &TimeSignature) -> f32 {
    let groups = time.groups();
    let digits: f32 = groups
        .iter()
        .map(|group| digits_width(metrics, *group))
        .sum();
    let pluses = groups.len().saturating_sub(1) as f32;
    digits + pluses * metrics.width(TIME_PLUS)
}

fn digits(value: u8) -> Vec<u8> {
    if value == 0 {
        return vec![0];
    }
    let mut digits = Vec::new();
    let mut rest = value;
    while rest > 0 {
        digits.push(rest % 10);
        rest /= 10;
    }
    digits.reverse();
    digits
}

fn digits_width(metrics: &Metrics, value: u8) -> f32 {
    digits(value)
        .iter()
        .map(|digit| metrics.width(time_digit_glyph(*digit)))
        .sum()
}

/// The room a staff's opening prefix takes in a measure, padding included.
/// Measured by the same increments the drawing applies, so the measure is
/// sized for exactly what is drawn in it.
fn prefix_width(metrics: &Metrics, attributes: &StaffAttributes, at_system_start: bool) -> f32 {
    MEASURE_START_PADDING + own_prefix_reach(metrics, attributes, at_system_start)
}

/// How far one staff's own clef, key and time signature push its music to the
/// right, measured from just past the opening barline.
///
/// Mirrors the increments `emit_measure` applies to its drawing cursor term
/// for term, so that, when this staff's own reach turns out to be the widest
/// of the system, the content start computed from it lands exactly where
/// this staff already draws its own music.
fn own_prefix_reach(metrics: &Metrics, attributes: &StaffAttributes, at_system_start: bool) -> f32 {
    let mut reach = 0.0;
    // A clef change inside a system is not here: it stands at the end of the
    // measure before (see `end_clef_reserve`).
    if at_system_start {
        reach +=
            clef_width(metrics, &attributes.clef) + clef_gap(metrics, attributes, at_system_start);
    }
    if attributes.key_changed {
        reach += cancellation_width(metrics, attributes);
    }
    if (at_system_start && !attributes.key.is_open()) || attributes.key_changed {
        reach += key_width(metrics, &attributes.clef, &attributes.key);
        if key_block_drawn(metrics, attributes) {
            reach += PREFIX_END_GAP;
        }
    }
    if attributes.time_changed && attributes.time.is_printed() {
        reach += time_width(metrics, &attributes.time) + PREFIX_END_GAP;
    }
    reach
}

/// The barline drawn at a measure's right edge.
///
/// A repeat closing where the next one opens is drawn once, but only while the
/// two stay on the same system: broken apart, each end keeps its own barline.
fn right_barline_form(
    score: &Score,
    key: StaffKey,
    index: usize,
    at_system_end: bool,
) -> BarlineForm {
    let barline = measure_of(score, key, index).map_or(Barline::Regular, |m| m.right_barline);
    if barline == Barline::RepeatEnd && !at_system_end && opens_repeat(score, key, index + 1) {
        return BarlineForm::BackToBack;
    }
    BarlineForm::Plain(barline)
}

/// The barline drawn at a measure's left edge, if it draws one at all.
///
/// A repeat opening is absorbed into the closing repeat before it, unless the
/// system break has already separated them.
fn left_barline_form(
    score: &Score,
    key: StaffKey,
    index: usize,
    at_system_start: bool,
) -> Option<BarlineForm> {
    if !opens_repeat(score, key, index) {
        return None;
    }
    let absorbed = !at_system_start && index > 0 && closes_repeat(score, key, index - 1);
    (!absorbed).then_some(BarlineForm::Plain(Barline::RepeatStart))
}

fn opens_repeat(score: &Score, key: StaffKey, index: usize) -> bool {
    measure_of(score, key, index)
        .is_some_and(|measure| measure.left_barline == Some(Barline::RepeatStart))
}

fn closes_repeat(score: &Score, key: StaffKey, index: usize) -> bool {
    measure_of(score, key, index).is_some_and(|measure| measure.right_barline == Barline::RepeatEnd)
}

/// Onsets and event extents of one measure, merged across every staff.
/// Plans every measure of a score, gathering the silent stretches.
///
/// A run of measures that rests on every staff is written as one multi-measure
/// rest, so the plans are not one to a measure. Nothing downstream needs to
/// know: a plan already stands for a column between two barlines, and `index`
/// is still a real measure index, which is what the attributes, the barlines
/// and the words carried over a break are all read by.
fn plan_measures(
    score: &Score,
    staves: &[StaffKey],
    attributes: &[Vec<StaffAttributes>],
    octaves: &HashMap<Id, i8>,
    metrics: &Metrics,
    options: &EngraveOptions,
) -> Vec<MeasurePlan> {
    let count = score.measure_count();
    let mut plans = Vec::with_capacity(count);
    let mut index = 0;
    while index < count {
        let span = if options.rests.consolidate {
            silent_run(score, staves, index)
        } else {
            1
        };
        plans.push(plan_measure(
            score, staves, attributes, octaves, index, span, metrics, options,
        ));
        index += span;
    }
    plans
}

/// How many measures from `index` rest on every staff and may be gathered.
///
/// One unless the run is worth gathering: a single silent measure is already
/// written as a whole rest, and drawing a bar over one measure says less than
/// the rest it would replace.
///
/// The run stops at anything a reader has to be shown — a change of clef, key
/// or metre, a barline that is not a plain one, an ending, a direction — since
/// a gathered rest has nowhere to put it. That holds even where the source
/// declared the length itself: a key change inside a declared run is a source
/// contradicting itself, and the change is the half a reader cannot do without.
///
/// Both `index` and `index + span - 1` are real measure indices, which is what
/// every barline lookup relies on: the run's opening is read from the first
/// measure and its close from the last, and the repeat that a neighbouring
/// measure absorbs is still found one measure to either side.
fn silent_run(score: &Score, staves: &[StaffKey], index: usize) -> usize {
    let count = score.measure_count();
    // A source that says how many measures its rest lasts is taken at its word
    // as far as it goes, which is the only way to gather measures an exporter
    // left empty rather than filling with rests.
    let declared = staves
        .iter()
        .filter_map(|key| measure_of(score, *key, index).and_then(|m| m.multiple_rest))
        .max()
        .map(|measures| (measures as usize).max(1));
    let limit = declared.map_or(count, |measures| (index + measures).min(count));

    let mut span = 0;
    while index + span < limit {
        let at = index + span;
        let joins = span == 0
            || staves.iter().all(|key| {
                measure_of(score, *key, at).is_some_and(|measure| {
                    measure.attributes == MeasureAttributes::default()
                        && measure.left_barline.is_none()
                })
            }) && staves.iter().all(|key| {
                measure_of(score, *key, at - 1)
                    .is_some_and(|measure| measure.right_barline == Barline::Regular)
            });
        if !joins || !measure_is_silent(score, staves, at, declared.is_some()) {
            break;
        }
        span += 1;
    }
    span.max(1)
}

/// Whether every staff of a measure rests through the whole of it.
///
/// A measure with nothing in it at all is silence only where the source
/// declared the rest that covers it; on its own it says nothing, and gathering
/// it would be reading meaning into an omission.
fn measure_is_silent(score: &Score, staves: &[StaffKey], index: usize, empty_counts: bool) -> bool {
    staves.iter().all(|key| {
        measure_of(score, *key, index).is_some_and(|measure| {
            if measure.ending_start.is_some() || measure.ending_stop.is_some() {
                return false;
            }
            if measure.voices.is_empty() {
                return empty_counts;
            }
            measure.voices.iter().all(|voice| {
                matches!(
                    voice.events.as_slice(),
                    [Event::Rest(rest)]
                        if rest.directions.is_empty()
                            && rest.clef_change.is_none()
                            && rest.fermata.is_none()
                            && rest_fills_measure(rest, voice, drawn_voices(measure))
                )
            })
        })
    })
}

/// `Id` of a chord or one of its notes to the staff and measure it sits in,
/// indexed by position in `staves`. Built once per `engrave_at` (not per
/// system) so that resolving a spanner end costs a lookup rather than a walk
/// of the whole score, and shared unchanged across every system's
/// [`visible_staves`] call.
struct EventPlaces {
    at: HashMap<Id, (usize, usize)>,
}

impl EventPlaces {
    fn build(score: &Score, staves: &[StaffKey]) -> Self {
        let mut at = HashMap::new();
        for (staff_index, key) in staves.iter().enumerate() {
            let Some(measures) = score
                .parts
                .get(key.part)
                .and_then(|part| part.staves.get(key.staff))
                .map(|staff| &staff.measures)
            else {
                continue;
            };
            for (measure_index, measure) in measures.iter().enumerate() {
                for voice in &measure.voices {
                    for event in &voice.events {
                        let Event::Chord(chord) = event else {
                            continue;
                        };
                        at.insert(chord.id, (staff_index, measure_index));
                        for note in &chord.notes {
                            at.insert(note.id, (staff_index, measure_index));
                        }
                        // A grace has no duration of its own, but a spanner can
                        // still end on one, and it belongs to the chord's staff
                        // and measure exactly as the chord's own notes do.
                        for grace in &chord.graces {
                            at.insert(grace.id, (staff_index, measure_index));
                            for note in &grace.notes {
                                at.insert(note.id, (staff_index, measure_index));
                            }
                        }
                    }
                }
            }
        }
        Self { at }
    }
}

/// Whether a spanner of the staff's own part reaches into `measures` from an
/// end on this staff — a slur, octave line or trill line passing through a
/// system with nothing else on this staff still keeps it from being counted
/// as empty.
fn spanner_keeps_staff(
    spanner: &Spanner,
    staff_index: usize,
    measures: &std::ops::RangeInclusive<usize>,
    places: &EventPlaces,
) -> bool {
    let ends = [spanner.from, spanner.to]
        .into_iter()
        .filter_map(|id| places.at.get(&id).copied());
    let mut touches = false;
    let mut span_start = None;
    let mut span_end = None;
    for (staff, measure) in ends {
        if staff == staff_index {
            touches = true;
        }
        span_start = Some(span_start.map_or(measure, |start: usize| start.min(measure)));
        span_end = Some(span_end.map_or(measure, |end: usize| end.max(measure)));
    }
    let (Some(start), Some(end)) = (span_start, span_end) else {
        return false;
    };
    touches && start <= *measures.end() && end >= *measures.start()
}

/// Whether every voice of `key`'s staff rests through every measure of
/// `measures`, and no spanner of its part keeps it. Directions, dynamics,
/// clef changes and fermatas on a rest do not keep the staff — only a chord
/// or a passing-through spanner does. A measure missing from this staff
/// counts as not empty, the same safe default a newly inserted measure gets.
fn staff_is_empty(
    score: &Score,
    staves: &[StaffKey],
    staff_index: usize,
    measures: std::ops::RangeInclusive<usize>,
    places: &EventPlaces,
) -> bool {
    let key = staves[staff_index];
    let rests_only = measures.clone().into_iter().all(|index| {
        measure_of(score, key, index).is_some_and(|measure| {
            measure.voices.iter().all(|voice| {
                voice
                    .events
                    .iter()
                    .all(|event| matches!(event, Event::Rest(_)))
            })
        })
    });
    if !rests_only {
        return false;
    }
    score.parts.get(key.part).is_none_or(|part| {
        !part
            .spanners
            .iter()
            .any(|spanner| spanner_keeps_staff(spanner, staff_index, &measures, places))
    })
}

/// Whether the source hid `key`'s staff in any measure of `measures`.
/// Otofu breaks its own lines, so a system rarely lines up with one the
/// source hid a staff in; the caller also requires the staff to be empty
/// here, so the mark only has to show the author wanted it out of the way.
/// A measure missing from this staff counts as not hidden.
fn staff_hidden_in_source(
    score: &Score,
    key: StaffKey,
    measures: std::ops::RangeInclusive<usize>,
) -> bool {
    measures
        .into_iter()
        .any(|index| measure_of(score, key, index).is_some_and(|measure| measure.hidden_in_source))
}

/// Which of `staves` a system holding score measures `measures` shows.
/// `true` = drawn. Never all false: a system with nothing to play anywhere
/// still shows its first part, so there is always something to break the
/// system on.
///
/// A part hides only when every staff of it hides: a grand staff whose
/// source flag marks one staff only therefore shows both, which also keeps a
/// cross-staff chord shift valid. Automatic hiding (`HideEmptyStaves::Always`'s
/// own condition, beyond what `AsSource` already covers) never touches the
/// first system, so every instrument is named there in full and the
/// tall-system fit's full-span measure stays exact; a source's own hidden
/// mark is honoured in the first system too, since that is the author's own
/// choice.
fn visible_staves(
    score: &Score,
    staves: &[StaffKey],
    measures: std::ops::RangeInclusive<usize>,
    mode: HideEmptyStaves,
    is_first_system: bool,
    places: &EventPlaces,
) -> Vec<bool> {
    let mut visible = vec![true; staves.len()];
    if mode == HideEmptyStaves::Never || staves.is_empty() {
        return visible;
    }

    let mut start = 0;
    while start < staves.len() {
        let part = staves[start].part;
        let end = staves[start..]
            .iter()
            .position(|key| key.part != part)
            .map_or(staves.len(), |offset| start + offset);
        let indices = start..end;

        let empty = |i: usize| staff_is_empty(score, staves, i, measures.clone(), places);
        let as_source = indices
            .clone()
            .all(|i| empty(i) && staff_hidden_in_source(score, staves[i], measures.clone()));
        let hide = match mode {
            HideEmptyStaves::Never => unreachable!("returned above"),
            HideEmptyStaves::AsSource => as_source,
            HideEmptyStaves::Always => {
                as_source || (!is_first_system && indices.clone().all(empty))
            }
        };
        if hide {
            for i in indices.clone() {
                visible[i] = false;
            }
        }
        start = end;
    }

    // A system never hides every staff, so a score with nothing to play
    // anywhere still shows something to break the system on.
    if visible.iter().all(|shown| !shown) {
        let first_part = staves[0].part;
        for (i, key) in staves.iter().enumerate() {
            if key.part == first_part {
                visible[i] = true;
            }
        }
    }

    visible
}

/// The staves, attribute rows, octave spans and trill spans of one system
/// after [`visible_staves`] has run, with octave and trill spans'
/// `staff_index` renumbered into the filtered list. Borrowed unchanged when
/// every staff shows, which is what keeps a score with no hidden staff
/// engraving exactly as it did before hiding existed.
struct Shown<'a> {
    staves: Cow<'a, [StaffKey]>,
    attributes: Cow<'a, [Vec<StaffAttributes>]>,
    octave_spans: Cow<'a, [OctaveSpan]>,
    trill_spans: Cow<'a, [TrillSpan]>,
}

impl<'a> Shown<'a> {
    fn build(
        staves: &'a [StaffKey],
        attributes: &'a [Vec<StaffAttributes>],
        octave_spans: &'a [OctaveSpan],
        trill_spans: &'a [TrillSpan],
        visible: &[bool],
    ) -> Self {
        if visible.iter().all(|shown| *shown) {
            return Self {
                staves: Cow::Borrowed(staves),
                attributes: Cow::Borrowed(attributes),
                octave_spans: Cow::Borrowed(octave_spans),
                trill_spans: Cow::Borrowed(trill_spans),
            };
        }

        // Old position in `staves` to its position in the filtered list, or
        // `None` where the staff hides; a span ending on a hidden staff is
        // dropped defensively (rule 1 keeps that from happening in practice).
        let mut remap = vec![None; staves.len()];
        let mut next = 0;
        for (old, shown) in visible.iter().enumerate() {
            if *shown {
                remap[old] = Some(next);
                next += 1;
            }
        }

        let filtered_staves = staves
            .iter()
            .zip(visible)
            .filter_map(|(key, shown)| shown.then_some(*key))
            .collect();
        let filtered_attributes = attributes
            .iter()
            .zip(visible)
            .filter_map(|(row, shown)| shown.then_some(row.clone()))
            .collect();
        let filtered_octaves = octave_spans
            .iter()
            .filter_map(|span| {
                remap[span.staff_index].map(|staff_index| OctaveSpan {
                    staff_index,
                    ..*span
                })
            })
            .collect();
        let filtered_trills = trill_spans
            .iter()
            .filter_map(|span| {
                remap[span.staff_index].map(|staff_index| TrillSpan {
                    staff_index,
                    ..*span
                })
            })
            .collect();

        Self {
            staves: Cow::Owned(filtered_staves),
            attributes: Cow::Owned(filtered_attributes),
            octave_spans: Cow::Owned(filtered_octaves),
            trill_spans: Cow::Owned(filtered_trills),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn plan_measure(
    score: &Score,
    staves: &[StaffKey],
    attributes: &[Vec<StaffAttributes>],
    octaves: &HashMap<Id, i8>,
    index: usize,
    span: usize,
    metrics: &Metrics,
    options: &EngraveOptions,
) -> MeasurePlan {
    let mut columns: Vec<Column> = Vec::new();
    // `(start, length)` of every visible chord and visible rest, across every
    // staff and voice, for `Column::sounding` (`SpacingRule::ShortestSounding`).
    // An invisible rest, or a hidden chord, is never drawn, so neither sets
    // what a reader sees as the shortest note sounding at a gap.
    let mut spans: Vec<(Beats, Beats)> = Vec::new();
    let mut number = index as u32 + 1;
    let mut id = Id::UNASSIGNED;
    let clearance = options.spacing.clearance;

    for (staff_index, key) in staves.iter().enumerate() {
        let Some(measure) = measure_of(score, *key, index) else {
            continue;
        };
        number = measure.number;
        if !id.is_assigned() {
            id = measure.id;
        }
        // A duration with no written value asks the metre how long it is, so
        // the metre travels with the measure everywhere a length is read.
        let time = &attributes[staff_index][index].time;
        let voice_count = drawn_voices(measure);
        let displaced = voice_displacements(measure, time);
        let readings = event_readings(
            &ReadingContext {
                staves,
                attributes,
                staff_index,
                index,
                staff_tops: &[],
                octaves,
            },
            measure,
        );
        let accidentals = accidental_stacks(measure, metrics, time, &readings);
        for (voice_index, voice) in measure.voices.iter().enumerate() {
            let mut onset = Beats::from_integer(0);
            for (event_index, event) in voice.events.iter().enumerate() {
                // A rest that is not printed needs no column: nothing is drawn
                // there, and giving it one would push the notes on either side
                // apart to make room for nothing. A hidden chord whose source
                // asked for no column (`!spaced_when_hidden`) follows the same
                // path. One that carries a clef change still needs a column
                // for the change itself, even though `event_extent` gives it
                // no ink of its own.
                let unseen = match event {
                    Event::Rest(rest) => !rest.visible,
                    Event::Chord(chord) => chord.is_hidden() && !chord.spaced_when_hidden,
                };
                if unseen && event.clef_change().is_none() {
                    onset += event.whole_notes(time);
                    continue;
                }
                // A hidden chord sounds (it keeps its time and, per
                // `spaced_when_hidden`, may keep a column) but is not drawn, so
                // it is not what a reader sees as the shortest note sounding at
                // a gap.
                let sounds = match event {
                    Event::Chord(chord) => !chord.is_hidden(),
                    Event::Rest(rest) => rest.visible,
                };
                if sounds {
                    spans.push((onset, event.whole_notes(time)));
                }
                let fills_measure = match event {
                    Event::Rest(rest) => rest_fills_measure(rest, voice, voice_count),
                    Event::Chord(_) => false,
                };
                let extent = event_extent(
                    metrics,
                    options,
                    event,
                    fills_measure,
                    accidentals.lead(voice_index, event_index),
                    clearance == Clearance::AllStaves,
                );
                let (mut lead, mut ink_lead, mut body) =
                    (extent.lead, extent.ink_lead, extent.body);
                if let Event::Chord(chord) = event
                    && displaced[voice_index][event_index]
                {
                    body += voice_displacement(metrics, chord);
                }
                lead += tremolo_pair_lead(voice, event_index);
                ink_lead += tremolo_pair_lead(voice, event_index);
                if let Some(clef) = event.clef_change() {
                    // Reserved against every voice sounding at this onset, not
                    // only this event's own ink (see `onset_ink_lead`); the
                    // measure's own lead may already ask for more, e.g. a wide
                    // lyric syllable, so the two are combined rather than one
                    // replacing the other.
                    let staff_ink = onset_ink_lead(metrics, measure, time, &accidentals, onset);
                    lead = lead.max(staff_ink) + clef_change_lead(metrics, &clef);
                    ink_lead = ink_lead.max(staff_ink) + clef_change_lead(metrics, &clef);
                }
                match clearance {
                    Clearance::AllStaves => {
                        let staff_source = |lyric: bool| {
                            Some(if lyric {
                                FloorSource::Lyric {
                                    part: key.part,
                                    staff: key.staff,
                                }
                            } else {
                                FloorSource::Staff {
                                    part: key.part,
                                    staff: key.staff,
                                }
                            })
                        };
                        merge_extent(
                            &mut columns,
                            onset,
                            Track::Pooled,
                            lead,
                            ink_lead,
                            body,
                            COLUMN_GAP,
                            staff_source(extent.lead_is_lyric),
                            staff_source(extent.body_is_lyric),
                        );
                    }
                    Clearance::PerStaff => {
                        // The staff a chord's own ink is drawn on: the one its
                        // voice belongs to, or the one `staff_shift` moved it
                        // to. Cleared against both when shifted, so a beam or
                        // stem still reaching back to the home staff cannot
                        // run into that staff's ink either — the escape this
                        // clearance takes where it cannot be sure how far a
                        // cross-staff chord's own ink reaches.
                        let drawn = match event {
                            Event::Chord(chord) => {
                                shift_target(staves, staff_index, chord.staff_shift)
                                    .map(|target| staves[target])
                            }
                            Event::Rest(_) => None,
                        };
                        let mut targets = vec![*key];
                        if let Some(drawn) = drawn
                            && drawn != *key
                        {
                            targets.push(drawn);
                        }
                        // A grace drawn on yet another staff of the part puts
                        // its ink there, ahead of the chord, so a note before
                        // it on that staff has to clear it too.
                        if let Event::Chord(chord) = event {
                            for grace in &chord.graces {
                                if let Some(target) = grace_target(
                                    staves,
                                    staff_index,
                                    chord.staff_shift,
                                    grace.staff_shift,
                                ) && !targets.contains(&staves[target])
                                {
                                    targets.push(staves[target]);
                                }
                            }
                        }
                        for target in targets {
                            merge_extent(
                                &mut columns,
                                onset,
                                Track::Staff {
                                    part: target.part,
                                    staff: target.staff,
                                },
                                lead,
                                ink_lead,
                                body,
                                COLUMN_GAP,
                                Some(FloorSource::Staff {
                                    part: target.part,
                                    staff: target.staff,
                                }),
                                Some(FloorSource::Staff {
                                    part: target.part,
                                    staff: target.staff,
                                }),
                            );
                        }
                        // Each syllable clears only its own verse's line: a
                        // wide word in one verse must not push a neighbouring
                        // verse's syllables apart.
                        if let Event::Chord(chord) = event
                            && !chord.lyrics.is_empty()
                        {
                            let head = metrics.width(chord_head(metrics, chord));
                            for lyric in &chord.lyrics {
                                let reach = lyric_reach(
                                    lyric_width(metrics, options, lyric),
                                    head,
                                    lyric.align,
                                );
                                let source = Some(FloorSource::Lyric {
                                    part: key.part,
                                    staff: key.staff,
                                });
                                // `separation` alone is the room kept between
                                // different words; a syllable that runs on
                                // into the next (a hyphen follows it) needs
                                // that plus the hyphen's own width, or the two
                                // syllables pack too tight for `emit_lyrics`
                                // to draw one.
                                let runs_on =
                                    matches!(lyric.syllabic, Syllabic::Begin | Syllabic::Middle);
                                let hyphen_room = if runs_on {
                                    hyphen_width(metrics, options)
                                } else {
                                    0.0
                                };
                                merge_extent(
                                    &mut columns,
                                    onset,
                                    Track::Lyric {
                                        part: key.part,
                                        staff: key.staff,
                                        verse: lyric.number,
                                    },
                                    reach.lead,
                                    0.0,
                                    reach.body + hyphen_room,
                                    options.lyrics.separation,
                                    source,
                                    source,
                                );
                            }
                        }
                    }
                }
                onset += event.whole_notes(time);
            }
            // The measure's own end is a column too, so that the last note gets
            // room before the barline — except where the voice is nothing but
            // a rest that lasts the measure. Such a voice has no end of its
            // own: it is as long as the bar turns out to be, and in a pickup
            // the bar is shorter than the metre. Asking the metre there would
            // set a column past every note in the measure and widen it to a
            // full bar.
            if !fills_whole_measure(voice) {
                match clearance {
                    Clearance::AllStaves => {
                        merge_extent(
                            &mut columns,
                            onset,
                            Track::Pooled,
                            0.0,
                            0.0,
                            0.0,
                            COLUMN_GAP,
                            None,
                            None,
                        );
                    }
                    // No track's ink actually reaches the measure's end here,
                    // so no extent is added for one; `place_columns` still
                    // spaces up to the column, it just asks nothing of it.
                    Clearance::PerStaff => ensure_column(&mut columns, onset),
                }
            }
        }
    }

    // Every voice deferred, so the measure is silent and its width is the one
    // thing nothing else will say. A measure with no voices at all takes this
    // path too, and the metre is as good an answer for an empty bar as for a
    // bar of rest. A whole-measure rest that carries a clef change still
    // lands here: it is the sole event of its voice, so its column sits at
    // onset zero like the rest of this path expects, and the change's lead
    // rides along on that column.
    if let Some(time) = columns
        .iter()
        .all(|column| column.onset == Beats::from_integer(0))
        .then(|| attributes.first().map(|staff| staff[index].time.clone()))
        .flatten()
    {
        // Both ends, because a measure's width is read from the spans between
        // its columns and a single column spans nothing. A bar of deferred
        // rests already has the opening one; a bar holding nothing at all has
        // neither, and would otherwise come out as two barlines side by side.
        match clearance {
            Clearance::AllStaves => {
                merge_extent(
                    &mut columns,
                    Beats::from_integer(0),
                    Track::Pooled,
                    0.0,
                    0.0,
                    0.0,
                    COLUMN_GAP,
                    None,
                    None,
                );
                merge_extent(
                    &mut columns,
                    time.measure_length(),
                    Track::Pooled,
                    0.0,
                    0.0,
                    0.0,
                    COLUMN_GAP,
                    None,
                    None,
                );
            }
            Clearance::PerStaff => {
                ensure_column(&mut columns, Beats::from_integer(0));
                ensure_column(&mut columns, time.measure_length());
            }
        }
    }

    columns.sort_by_key(|a| a.onset);
    // The shortest span covering each column's onset; `None` where nothing
    // sounds there, e.g. the measure's own end column.
    for column in &mut columns {
        column.sounding = spans
            .iter()
            .filter(|(start, length)| *start <= column.onset && column.onset < *start + *length)
            .map(|(_, length)| *length)
            .min();
    }
    if span > 1 {
        // The bar is one shape, not a row of events: a column for its own width
        // and one for the measure's end, so that the rest still stretches with
        // the system the way a measure of music does.
        let length = measure_of(score, staves[0], index).map_or(Beats::from_integer(1), |m| {
            let length = m.length(&attributes[0][index].time);
            if length > Beats::from_integer(0) {
                length
            } else {
                Beats::from_integer(1)
            }
        });
        columns = vec![
            Column {
                onset: Beats::from_integer(0),
                extents: vec![Extent {
                    track: Track::Pooled,
                    lead: 0.0,
                    ink_lead: 0.0,
                    body: options.rests.h_bar_width,
                    gap: COLUMN_GAP,
                    lead_source: None,
                    body_source: None,
                }],
                sounding: None,
            },
            Column {
                onset: length,
                extents: vec![Extent {
                    track: Track::Pooled,
                    lead: 0.0,
                    ink_lead: 0.0,
                    body: 0.0,
                    gap: COLUMN_GAP,
                    lead_source: None,
                    body_source: None,
                }],
                sounding: None,
            },
        ];
    }

    let (prefix_inline, prefix_at_system_start) = staves
        .iter()
        .enumerate()
        .map(|(staff_index, _)| {
            let attributes = &attributes[staff_index][index];
            (
                prefix_width(metrics, attributes, false),
                prefix_width(metrics, attributes, true),
            )
        })
        .fold((0.0f32, 0.0f32), |acc, item| {
            (acc.0.max(item.0), acc.1.max(item.1))
        });

    // A barline is measured as if the system did not break here, which is the
    // widest it can be: a break only ever splits one into two narrower ones,
    // and the slack that leaves is smaller than a measure's own rounding.
    let key = staves.first().copied();
    let left = key.and_then(|key| left_barline_form(score, key, index, true));
    let right = key.map_or(BarlineForm::Plain(Barline::Regular), |key| {
        right_barline_form(score, key, index + span - 1, false)
    });
    let opening = left.map_or(0.0, |form| barline_width(metrics, form));
    let absorbed = key.is_some_and(|key| index > 0 && closes_repeat(score, key, index - 1));

    MeasurePlan {
        id,
        index,
        span,
        number,
        columns,
        prefix_inline: prefix_inline + if absorbed { 0.0 } else { opening },
        // Standing after the clef and key rather than in front of them, the
        // sign needs the padding that separates it from the music as well.
        prefix_at_system_start: prefix_at_system_start
            + if opening > 0.0 {
                opening + MEASURE_START_PADDING
            } else {
                0.0
            },
        suffix: (barline_width(metrics, right) - MEASURE_END_PADDING).max(0.0),
        end_clef: staves
            .iter()
            .enumerate()
            .filter_map(|(staff_index, _)| {
                let next = attributes[staff_index].get(index + span)?;
                next.clef_changed
                    .then(|| end_clef_reserve(metrics, &next.clef))
            })
            .fold(0.0, f32::max),
    }
}

/// The column at `onset`, creating an empty one (no extents) if none exists
/// yet.
///
/// Used on its own for a column that carries no ink of its own — a voice's
/// end, or the measure's end under `Clearance::PerStaff` (see
/// [`plan_measure`]) — so the column still exists for `place_columns` to
/// space up to, without asking any track to clear past it.
fn ensure_column(columns: &mut Vec<Column>, onset: Beats) {
    if !columns.iter().any(|column| column.onset == onset) {
        columns.push(Column {
            onset,
            extents: Vec::new(),
            // Filled in once every event of the measure has been walked; see
            // `plan_measure`.
            sounding: None,
        });
    }
}

/// Merges one event's `(lead, body)` into `track`'s extent at the column at
/// `onset`, creating either as needed.
///
/// A source is kept alongside each of `lead` and `body` for
/// [`spacing_report`]; it is only ever replaced by a strictly greater value,
/// so a tie keeps whichever source got there first, the same as the f32
/// values themselves would under `.max()`. `Clearance::AllStaves` always
/// merges into `Track::Pooled`, so every column keeps exactly one extent,
/// present even where nothing sounds; `Clearance::PerStaff` gives each
/// track its own, added only where it has ink.
#[allow(clippy::too_many_arguments)]
fn merge_extent(
    columns: &mut Vec<Column>,
    onset: Beats,
    track: Track,
    lead: f32,
    ink_lead: f32,
    body: f32,
    gap: f32,
    lead_source: Option<FloorSource>,
    body_source: Option<FloorSource>,
) {
    ensure_column(columns, onset);
    let column = columns
        .iter_mut()
        .find(|column| column.onset == onset)
        .expect("just ensured");
    match column
        .extents
        .iter_mut()
        .find(|extent| extent.track == track)
    {
        Some(extent) => {
            if lead > extent.lead {
                extent.lead = lead;
                extent.lead_source = lead_source;
            }
            extent.ink_lead = extent.ink_lead.max(ink_lead);
            if body > extent.body {
                extent.body = body;
                extent.body_source = body_source;
            }
        }
        None => column.extents.push(Extent {
            track,
            lead,
            ink_lead,
            body,
            gap,
            lead_source,
            body_source,
        }),
    }
}

/// How far a syllable `width` wide reaches past each side of the notehead it
/// is sung on, `head` wide: `lead` to the left of the head's left edge and
/// `body` to the right of it. Either may be negative for a syllable narrower
/// than the head.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LyricReach {
    lead: f32,
    body: f32,
    head: f32,
}

impl LyricReach {
    /// How far the syllable's centre stands right of the notehead's centre.
    fn centre_offset(self) -> f32 {
        0.5 * (self.body - self.lead) - 0.5 * self.head
    }
}

fn lyric_reach(width: f32, head: f32, align: LyricAlign) -> LyricReach {
    let (lead, body) = match align {
        LyricAlign::Center => ((width - head) * 0.5, (width + head) * 0.5),
        LyricAlign::Left => (0.0, width),
        LyricAlign::Right => (width - head, head),
    };
    LyricReach { lead, body, head }
}

/// The family lyrics are measured and drawn in: the one the settings name,
/// where the text metrics hold it, else `None` (the document's own stack).
/// Checked here so a mark never names a family its width was not measured in.
fn lyric_family<'o>(metrics: &Metrics, options: &'o EngraveOptions) -> Option<&'o str> {
    options
        .lyrics
        .family
        .as_deref()
        .filter(|family| metrics.text.has_family(family))
}

/// How wide one syllable's own text sets. A syllable that runs on into the
/// next draws a hyphen beyond this ([`hyphen_width`]), not included here.
fn lyric_width(metrics: &Metrics, options: &EngraveOptions, lyric: &otofu_model::Lyric) -> f32 {
    metrics
        .text
        .width_in(lyric_family(metrics, options), &lyric.text, false, false)
        * options.lyrics.size
}

/// Width of the hyphen drawn between two syllables of the same word — the
/// same measure `emit_lyrics` checks before drawing one, so a track's floor
/// and the glyph it makes room for can never disagree.
fn hyphen_width(metrics: &Metrics, options: &EngraveOptions) -> f32 {
    metrics
        .text
        .width_in(lyric_family(metrics, options), "-", false, false)
        * options.lyrics.size
}

/// Gap kept between a rolled chord's line, or a `Together` bracket, and the
/// ink to its right (the chord's accidentals, or its notehead when it has
/// none).
const ARPEGGIO_GAP: f32 = 0.3;

/// Width of the square bracket an `Arpeggio::Together` chord is drawn with.
const ARPEGGIO_BRACKET_WIDTH: f32 = 0.5;

/// Bravura's fine arpeggio wiggle is a horizontal segment meant to be turned
/// upright and stacked; this is the glyph every rolled chord's body is built
/// from, whichever way it is directed.
const ARPEGGIO_WIGGLE_GLYPH: &str = "wiggleArpeggiatoUp";

/// The quarter turn that stands [`ARPEGGIO_WIGGLE_GLYPH`], and an up-directed
/// roll's arrowhead, upright: right becomes up (see
/// [`otofu_drawlist::rotate_quarter_turns`]).
const ARPEGGIO_WIGGLE_ROTATION: u8 = 1;

/// How far past the chord's own noteheads a rolled chord's wiggle, or a
/// `Together` chord's bracket, reaches at each end, so the line does not look
/// clipped flush against the outer heads.
const ARPEGGIO_OVERHANG: f32 = 0.5;

/// The glyph a directed roll ends in.
///
/// `wiggleArpeggiatoDownArrow` is the horizontal mirror of the up one —
/// arrowhead first, wave trailing — rather than a copy turned the other way,
/// so the same [`ARPEGGIO_WIGGLE_ROTATION`] turns its tip down while the up
/// arrow's tip turns up.
fn arpeggio_arrow_glyph(direction: RollDirection) -> &'static str {
    match direction {
        RollDirection::Up => "wiggleArpeggiatoUpArrow",
        RollDirection::Down => "wiggleArpeggiatoDownArrow",
    }
}

/// The box a glyph fills turned [`ARPEGGIO_WIGGLE_ROTATION`] about its own
/// origin — the same turn [`emit_arpeggio`] draws every arpeggio glyph
/// with — so the room reserved ahead of it agrees with what ends up on the
/// page.
fn arpeggio_glyph_extent(metrics: &Metrics, glyph: &'static str) -> otofu_drawlist::Rect {
    hit::glyph_bounds(
        &GlyphMark {
            role: MarkRole::Arpeggio,
            glyph,
            position: Point::new(0.0, 0.0),
            scale: 1.0,
            rotation: ARPEGGIO_WIGGLE_ROTATION,
        },
        metrics,
    )
}

/// Room a rolled chord needs left of its accidentals: the turned wiggle
/// segment's width, or a directed roll's turned arrowhead when that reaches
/// further, since it caps one end of the wiggle instead of a plain segment.
fn arpeggio_lead(metrics: &Metrics, arpeggio: Arpeggio) -> f32 {
    let width = match arpeggio {
        Arpeggio::Rolled { direction: None } => {
            arpeggio_glyph_extent(metrics, ARPEGGIO_WIGGLE_GLYPH).width()
        }
        Arpeggio::Rolled {
            direction: Some(direction),
        } => arpeggio_glyph_extent(metrics, arpeggio_arrow_glyph(direction)).width(),
        Arpeggio::Together => ARPEGGIO_BRACKET_WIDTH,
    };
    width + ARPEGGIO_GAP
}

/// How far a chord's own ink reaches left of its column: an arpeggio,
/// accidentals, grace notes and a displaced notehead. A clef change stands
/// left of all of it.
fn chord_ink_lead(metrics: &Metrics, chord: &Chord, accidental_lead: f32) -> f32 {
    // The graces are crushed in before the chord, so they take room on the
    // same side its accidentals do.
    let mut lead = accidental_lead + graces_width(metrics, chord);
    if has_seconds(chord) {
        // Which side a displaced notehead lands on depends on the stem, and
        // the stem is not known here because the column is shared by every
        // staff. Room is left on both sides rather than risking a collision
        // on the one that turns out to be used.
        lead += metrics.width(chord_head(metrics, chord)) - metrics.stem;
    }
    // A rolled chord's line, or a `Together` bracket, stands left of its
    // accidentals: reserved here so both `event_extent`'s own column and
    // `onset_ink_lead`'s max over every voice (which a clef change measures
    // itself against) already account for it.
    if let Some(arpeggio) = chord.arpeggio {
        lead += arpeggio_lead(metrics, arpeggio);
    }
    lead
}

/// Room a two-chord tremolo's second chord needs for the bars between the
/// chords: a fixed extra lead, not derived from a minimum, so spacing never
/// feeds back on itself. Zero unless `index` is such a chord.
///
/// Kept as one function so `event_extent`'s own column and `onset_ink_lead`'s
/// max over every voice at the onset (which a clef change measures itself
/// against) can't drift apart — the flag that opens the pair lives on the
/// chord before `index`, so this can't be folded into `chord_ink_lead`, which
/// only sees the chord at `index`.
fn tremolo_pair_lead(voice: &Voice, index: usize) -> f32 {
    if index > 0 && voice.tremolo_partner(index - 1) == Some(index) {
        TREMOLO_PAIR_LEAD
    } else {
        0.0
    }
}

/// How far any voice's ink reaches left of one onset: accidentals, graces and
/// a displaced notehead, whichever voice needs the most room.
///
/// A clef change at that onset stands left of every voice sounding there, not
/// only the one that carries it: another voice's accidental, or one pushed
/// further left by `AccidentalStacks::inset` to share a stack's origin, would
/// otherwise collide with the clef.
fn onset_ink_lead(
    metrics: &Metrics,
    measure: &Measure,
    time: &TimeSignature,
    accidentals: &AccidentalStacks,
    onset: Beats,
) -> f32 {
    measure
        .voices
        .iter()
        .enumerate()
        .map(|(voice_index, voice)| {
            let mut voice_onset = Beats::from_integer(0);
            for (event_index, event) in voice.events.iter().enumerate() {
                if voice_onset == onset {
                    return match event {
                        // A hidden chord draws no graces, arpeggio or
                        // accidental of its own, so it asks a clef change no
                        // room here either.
                        Event::Chord(chord) if chord.is_hidden() => 0.0,
                        Event::Chord(chord) => {
                            chord_ink_lead(
                                metrics,
                                chord,
                                accidentals.lead(voice_index, event_index),
                            ) + accidentals.inset(voice_index, event_index)
                                + tremolo_pair_lead(voice, event_index)
                        }
                        Event::Rest(_) => 0.0,
                    };
                }
                if voice_onset > onset {
                    break;
                }
                voice_onset += event.whole_notes(time);
            }
            0.0
        })
        .fold(0.0f32, f32::max)
}

/// How much room an event needs on each side of its column position.
struct EventExtent {
    lead: f32,
    /// `lead` without the lyric overhang; equal to it unless
    /// `lead_is_lyric`.
    ink_lead: f32,
    body: f32,
    /// Whether the lyric overhang, not the ink, was what set `lead`; see
    /// [`FloorSource`].
    lead_is_lyric: bool,
    /// Whether the lyric overhang, not the ink, was what set `body`.
    body_is_lyric: bool,
}

/// How much room an event needs on each side of its column position.
///
/// `fold_lyrics` pools a chord's widest syllable into the same `(lead,
/// body)` its ink asks for (`Clearance::AllStaves`); `Clearance::PerStaff`
/// asks for `false` and measures each verse's own box separately (see
/// `plan_measure`), since a syllable belongs on its lyric line's track, not
/// the staff's.
fn event_extent(
    metrics: &Metrics,
    options: &EngraveOptions,
    event: &Event,
    fills_measure: bool,
    accidental_lead: f32,
    fold_lyrics: bool,
) -> EventExtent {
    match event {
        Event::Chord(chord) => {
            let head = metrics.width(chord_head(metrics, chord));
            // A hidden chord draws no notehead, dots, accidentals, displaced
            // second or grace, so it asks for no ink room; it may still keep
            // a column (`spaced_when_hidden`), and a lyric under it still
            // folds in below, at the same head-centred box `emit_chord`
            // draws the syllable against whether or not the chord itself is.
            let (mut lead, mut body) = if chord.is_hidden() {
                (0.0, 0.0)
            } else {
                let mut body = head + dots_width(metrics, chord.duration.dots());
                if has_seconds(chord) {
                    // Mirrors `chord_ink_lead`'s allowance on the other side:
                    // room for a displaced notehead is kept on both sides,
                    // since the stem direction that decides which one is used
                    // is not known here.
                    body += head - metrics.stem;
                }
                (chord_ink_lead(metrics, chord, accidental_lead), body)
            };
            let ink_lead = lead;
            let (mut lead_is_lyric, mut body_is_lyric) = (false, false);
            if fold_lyrics {
                // A syllable is usually wider than its notehead, so the column
                // has to hold the words as well as the music or one syllable
                // is written over the next.
                let half_gap = options.lyrics.separation * 0.5;
                for lyric in &chord.lyrics {
                    let reach =
                        lyric_reach(lyric_width(metrics, options, lyric), head, lyric.align);
                    if reach.lead + half_gap > lead {
                        lead = reach.lead + half_gap;
                        lead_is_lyric = true;
                    }
                    if reach.body + half_gap > body {
                        body = reach.body + half_gap;
                        body_is_lyric = true;
                    }
                }
            }
            EventExtent {
                lead,
                ink_lead,
                body,
                lead_is_lyric,
                body_is_lyric,
            }
        }
        Event::Rest(rest) if rest.visible => {
            let glyph = rest_glyph(rest, fills_measure);
            EventExtent {
                lead: 0.0,
                ink_lead: 0.0,
                body: metrics.width(glyph) + dots_width(metrics, rest.duration.dots()),
                lead_is_lyric: false,
                body_is_lyric: false,
            }
        }
        // A rest that is not printed still holds its column open for the other
        // voices, but asks for no room of its own.
        Event::Rest(_) => EventExtent {
            lead: 0.0,
            ink_lead: 0.0,
            body: 0.0,
            lead_is_lyric: false,
            body_is_lyric: false,
        },
    }
}

/// How much room a chord's graces need to the left of its own leftmost ink,
/// counting the accidental the first of them carries left of its head.
fn graces_width(metrics: &Metrics, chord: &Chord) -> f32 {
    if chord.graces.is_empty() {
        return 0.0;
    }
    let count = chord.graces.len() as f32;
    let accidental = chord.graces[0]
        .notes
        .iter()
        .filter_map(|note| note.accidental)
        .map(|accidental| metrics.width(accidental.glyph_name()) * GRACE_SCALE + ACCIDENTAL_GAP)
        .fold(0.0f32, f32::max);
    count * widest_grace_head(metrics, chord)
        + (count - 1.0) * GRACE_STEP_GAP
        + GRACE_PRINCIPAL_GAP
        + accidental
}

/// The width of the widest grace head, which every grace is spaced by.
fn widest_grace_head(metrics: &Metrics, chord: &Chord) -> f32 {
    chord
        .graces
        .iter()
        .map(|grace| metrics.width(grace_head(grace)))
        .fold(0.0f32, f32::max)
        * GRACE_SCALE
}

/// From one grace note's head to the next.
fn grace_step(metrics: &Metrics, chord: &Chord) -> f32 {
    widest_grace_head(metrics, chord) + GRACE_STEP_GAP
}

/// The note value an event is drawn with.
///
/// Not every duration has a written value, and every glyph decision here needs
/// one anyway, so the two that do not are answered rather than refused: a
/// measure-long duration is written as a whole, and an exact length falls back
/// to the longest value that fits inside it. The second is a placeholder for a
/// quantiser — turning a captured length into notation is its work, not the
/// engraver's, and until it exists the engraver still has to draw something.
pub(crate) fn drawn_value(duration: &Duration) -> NoteValue {
    match duration {
        Duration::Written { value, .. } => *value,
        Duration::Measure => NoteValue::Whole,
        Duration::Exact(beats) => {
            NoteValue::closest_at_most(*beats).unwrap_or(NoteValue::TwoHundredFiftySixth)
        }
    }
}

/// The glyph one notehead is drawn with.
pub(crate) fn note_head(duration: &Duration, note: &Note) -> &'static str {
    note.head.glyph(drawn_value(duration))
}

/// The glyph a chord is measured and stemmed by.
///
/// The widest of its noteheads, so that a chord whose notes do not agree still
/// reserves room for all of them and its stem meets the head it is drawn
/// against rather than a narrower one.
pub(crate) fn chord_head(metrics: &Metrics, chord: &Chord) -> &'static str {
    chord
        .notes
        .iter()
        .map(|note| note_head(&chord.duration, note))
        .max_by(|a, b| {
            metrics
                .width(a)
                .partial_cmp(&metrics.width(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or_else(|| drawn_value(&chord.duration).notehead_glyph())
}

/// The glyph a grace note is drawn with.
///
/// A grace is one small chord and is drawn with a single head, so the first of
/// its notes speaks for the rest; a grace whose notes disagree about their
/// shape is not something a source writes.
pub(crate) fn grace_head(grace: &Grace) -> &'static str {
    match grace.notes.first() {
        Some(note) => note.head.glyph(grace.value),
        None => grace.value.notehead_glyph(),
    }
}

/// The glyph a rest is drawn with.
///
/// A rest covering its whole measure is written as a whole rest whatever its
/// nominal value, so measurement and emission both have to ask this.
fn rest_glyph(rest: &Rest, fills_measure: bool) -> &'static str {
    if fills_measure {
        NoteValue::Whole.rest_glyph()
    } else {
        drawn_value(&rest.duration).rest_glyph()
    }
}

/// Whether a voice is one rest and that rest lasts the measure.
///
/// Such a voice reaches the barline whatever the bar turns out to be, so it
/// cannot say where the bar ends; anything else in the measure can.
fn fills_whole_measure(voice: &Voice) -> bool {
    matches!(voice.events.as_slice(), [Event::Rest(rest)] if rest.duration == Duration::Measure)
}

/// Whether a rest stands for its entire measure.
/// How many voices of a measure draw anything; see [`voice_slot`]. A measure
/// none of whose voices draws anything counts every voice, as before.
fn drawn_voices(measure: &Measure) -> usize {
    match measure
        .voices
        .iter()
        .filter(|voice| voice_is_drawn(voice))
        .count()
    {
        0 => measure.voices.len(),
        drawn => drawn,
    }
}

fn voice_is_drawn(voice: &Voice) -> bool {
    voice.events.iter().any(|event| match event {
        Event::Chord(chord) => !chord.is_hidden(),
        Event::Rest(rest) => rest.visible,
    })
}

fn rest_fills_measure(rest: &Rest, voice: &Voice, voice_count: usize) -> bool {
    rest.visible
        && (rest.duration == Duration::Measure || (voice_count == 1 && voice.events.len() == 1))
}

fn dots_width(metrics: &Metrics, dots: u8) -> f32 {
    if dots == 0 {
        return 0.0;
    }
    let advance = metrics.width("augmentationDot") + DOT_GAP;
    DOT_GAP + f32::from(dots) * advance
}

/// One chord reduced to what deciding a collision between voices needs.
struct Sounding {
    /// Index of the event within its voice.
    event: usize,
    onset: Beats,
    stem_up: bool,
    /// Diatonic positions of the chord's notes. The clef is not applied: it
    /// shifts every note by the same amount, so the distance between two
    /// noteheads is the same with or without it.
    positions: Vec<i32>,
}

/// The chords of one voice, with their onsets.
fn sounding(
    voice: &Voice,
    voice_index: usize,
    voice_count: usize,
    time: &TimeSignature,
) -> Vec<Sounding> {
    let mut chords = Vec::new();
    let mut onset = Beats::from_integer(0);
    for (event, item) in voice.events.iter().enumerate() {
        // A hidden chord draws no notehead, so it cannot collide with one:
        // excluding it here keeps a visible note in another voice from being
        // displaced sideways for a collision nothing shows.
        if let Event::Chord(chord) = item
            && !chord.notes.is_empty()
            && !chord.is_hidden()
        {
            chords.push(Sounding {
                event,
                onset,
                stem_up: voice_stem_up(chord, voice_index, voice_count),
                positions: chord.notes.iter().map(staffpos::diatonic).collect(),
            });
        }
        onset += item.whole_notes(time);
    }
    chords
}

/// Which way a chord's stem points once its voice has had its say.
///
/// Only meaningful where several voices share a staff, which is the only place
/// it is asked: there the voice fixes the direction, and the notes never get a
/// vote.
fn voice_stem_up(chord: &Chord, voice_index: usize, voice_count: usize) -> bool {
    match voice_stem(chord.stem, voice_index, voice_count) {
        StemDirection::Up => true,
        StemDirection::Down => false,
        _ => voice_index.is_multiple_of(2),
    }
}

/// Which chords have to step aside so that two voices do not print one
/// notehead over another.
///
/// Voices sounding a unison or a second at the same moment collide. The
/// convention is that the upper — stem-up — voice moves to the right of the
/// stem, exactly as the two notes of a second inside one chord do, and the
/// whole chord moves with it, stem included.
///
/// Only a stem-up voice meeting a stem-down one is resolved. Two voices whose
/// stems agree are left alone: moving either of them would be a guess about
/// which is meant to be read as the upper part.
///
/// The result carries one flag per event of each voice, in the order the
/// measure lists them.
fn voice_displacements(measure: &Measure, time: &TimeSignature) -> Vec<Vec<bool>> {
    let mut flags: Vec<Vec<bool>> = measure
        .voices
        .iter()
        .map(|voice| vec![false; voice.events.len()])
        .collect();
    if drawn_voices(measure) < 2 {
        return flags;
    }

    let chords: Vec<Vec<Sounding>> = measure
        .voices
        .iter()
        .enumerate()
        .map(|(index, voice)| {
            let (slot, slots) = voice_slot(measure, index);
            sounding(voice, slot, slots, time)
        })
        .collect();

    for (upper, above) in chords.iter().enumerate() {
        for (lower, below) in chords.iter().enumerate() {
            if upper == lower {
                continue;
            }
            for one in above.iter().filter(|chord| chord.stem_up) {
                for other in below.iter().filter(|chord| !chord.stem_up) {
                    if one.onset == other.onset && collides(&one.positions, &other.positions) {
                        flags[upper][one.event] = true;
                    }
                }
            }
        }
    }
    flags
}

/// Whether any notehead of one chord would touch one of another.
fn collides(one: &[i32], other: &[i32]) -> bool {
    one.iter().any(|a| other.iter().any(|b| (a - b).abs() <= 1))
}

/// How far a chord steps aside to clear another voice.
///
/// One notehead less a stem, so the two heads share the stem's edge rather
/// than leaving a gap between them.
fn voice_displacement(metrics: &Metrics, chord: &Chord) -> f32 {
    metrics.width(chord_head(metrics, chord)) - metrics.stem
}

/// Decides which notes of a chord sit on the far side of the stem.
///
/// Two noteheads a second apart cannot share a side: they would overlap. The
/// engraving answer is to move one of them across the stem, and which one
/// depends on the stem — an up-stem displaces the upper note of the pair, a
/// down-stem the lower — so the chord is walked from the note the stem grows
/// from. A displaced note never displaces its own neighbour in turn, which is
/// what makes a cluster alternate from side to side.
///
/// `positions` must be in the order the chord lists its notes.
fn second_displacements(positions: &[i32], stem_up: bool) -> Vec<bool> {
    let mut order: Vec<usize> = (0..positions.len()).collect();
    order.sort_by_key(|index| {
        if stem_up {
            positions[*index]
        } else {
            -positions[*index]
        }
    });

    let mut displaced = vec![false; positions.len()];
    let mut previous: Option<usize> = None;
    for index in order {
        if let Some(before) = previous
            && !displaced[before]
            && (positions[index] - positions[before]).abs() == 1
        {
            displaced[index] = true;
        }
        previous = Some(index);
    }
    displaced
}

/// Whether any two notes of a chord stand a second apart.
fn has_seconds(chord: &Chord) -> bool {
    let mut positions: Vec<i32> = chord.notes.iter().map(staffpos::diatonic).collect();
    positions.sort_unstable();
    positions.windows(2).any(|pair| pair[1] - pair[0] == 1)
}

/// Where every accidental of a measure stands, worked out across the voices at
/// once.
///
/// Both halves are keyed by voice and then by event rather than by the moment
/// the chord sounds at, so that measurement and emission reach them the way
/// they reach everything else about a chord.
#[derive(Debug, Default, PartialEq)]
struct AccidentalStacks {
    /// Which column each accidental-bearing note of a chord takes, by note
    /// index.
    columns: Vec<Vec<Vec<(usize, usize)>>>,
    /// How many columns the moment a chord sounds at needs, and how far apart
    /// they stand — shared by every voice sounding then, so that two of them
    /// measure and draw against one grid instead of two.
    grid: Vec<Vec<(usize, f32)>>,
    /// How much further left a chord's accidentals start than its own
    /// noteheads ask for, so that every voice at one moment measures from the
    /// same origin. A grid of shared columns is no use over two origins: the
    /// second voice's columns would land between the first's.
    insets: Vec<Vec<f32>>,
}

impl AccidentalStacks {
    fn of(&self, voice: usize, event: usize) -> &[(usize, usize)] {
        self.columns
            .get(voice)
            .and_then(|voice| voice.get(event))
            .map_or(&[][..], Vec::as_slice)
    }

    /// Column count and spacing at the moment one event sounds.
    fn grid(&self, voice: usize, event: usize) -> (usize, f32) {
        self.grid
            .get(voice)
            .and_then(|voice| voice.get(event))
            .copied()
            .unwrap_or((0, 0.0))
    }

    /// Room the accidentals of one event need to the left of its column.
    fn lead(&self, voice: usize, event: usize) -> f32 {
        let (columns, step) = self.grid(voice, event);
        columns as f32 * step
    }

    fn inset(&self, voice: usize, event: usize) -> f32 {
        self.insets
            .get(voice)
            .and_then(|voice| voice.get(event))
            .copied()
            .unwrap_or(0.0)
    }
}

/// How far left of its column one chord's accidentals stand before the stack
/// is taken into account.
///
/// A chord holding a second puts one of its noteheads across the stem, and a
/// down stem puts it on the left, so the accidentals clear that head rather
/// than the column. Only where voices share the staff, which is the only place
/// two origins can disagree.
///
/// A chord beamed into a run takes the run's direction whatever it asked for,
/// so `beamed` is consulted before the chord's own field: reading the request
/// instead leaves the accidentals of an overruled chord a notehead further out
/// than they need to be.
fn accidental_extent(
    metrics: &Metrics,
    measure: &Measure,
    beamed: &[Vec<Option<bool>>],
    voice_index: usize,
    event_index: usize,
) -> f32 {
    let (slot, count) = voice_slot(measure, voice_index);
    if count < 2 {
        return 0.0;
    }
    let Some(Event::Chord(chord)) = measure
        .voices
        .get(voice_index)
        .and_then(|voice| voice.events.get(event_index))
    else {
        return 0.0;
    };
    let down = match beamed
        .get(voice_index)
        .and_then(|voice| voice.get(event_index).copied().flatten())
    {
        Some(up) => !up,
        None => matches!(
            voice_stem(chord.stem, slot, count),
            StemDirection::Down | StemDirection::None
        ),
    };
    if down && has_seconds(chord) {
        metrics.width(chord_head(metrics, chord)) - metrics.stem
    } else {
        0.0
    }
}

/// Assigns every accidental of a measure a stacking column, rightmost first.
///
/// Accidentals closer than a sixth apart would collide, so each one that
/// overlaps the previous is pushed one column further left. Two voices sounding
/// together share that stack rather than each starting again at the rightmost
/// column, which is what had them writing over each other. This is a
/// deliberately simple rule; refining it is part of the collision work still
/// to come.
fn accidental_stacks(
    measure: &Measure,
    metrics: &Metrics,
    time: &TimeSignature,
    readings: &[Vec<Reading>],
) -> AccidentalStacks {
    let beamed = beamed_stems(measure, time, readings);
    let mut stacks = AccidentalStacks {
        columns: measure
            .voices
            .iter()
            .map(|voice| vec![Vec::new(); voice.events.len()])
            .collect(),
        grid: measure
            .voices
            .iter()
            .map(|voice| vec![(0, 0.0); voice.events.len()])
            .collect(),
        insets: measure
            .voices
            .iter()
            .map(|voice| vec![0.0; voice.events.len()])
            .collect(),
    };

    // Every accidental of the measure, with the moment it sounds at and where
    // on the staff it stands.
    let mut sounding: Vec<(Beats, usize, usize, usize, i32)> = Vec::new();
    for (voice_index, voice) in measure.voices.iter().enumerate() {
        let mut onset = Beats::from_integer(0);
        for (event_index, event) in voice.events.iter().enumerate() {
            // A hidden chord's accidentals are left out of the stack: they
            // are never drawn, so they push no lead against the visible
            // chords sounding with them.
            if let Event::Chord(chord) = event
                && !chord.is_hidden()
            {
                for (note_index, note) in chord.notes.iter().enumerate() {
                    if note.accidental.is_some() {
                        sounding.push((
                            onset,
                            voice_index,
                            event_index,
                            note_index,
                            staffpos::diatonic(note),
                        ));
                    }
                }
            }
            onset += event.whole_notes(time);
        }
    }
    // Highest note first, which is the order engravers place accidentals in;
    // the rest of the key only keeps the outcome from depending on the order
    // the voices happen to be listed in.
    sounding.sort_by_key(|(onset, voice, event, note, position)| {
        (*onset, std::cmp::Reverse(*position), *voice, *event, *note)
    });

    let mut start = 0;
    while start < sounding.len() {
        let onset = sounding[start].0;
        let end = sounding[start..]
            .iter()
            .position(|item| item.0 != onset)
            .map_or(sounding.len(), |offset| start + offset);
        let group = &sounding[start..end];

        // How far left of its own column each chord's accidentals would
        // otherwise start, and the furthest any of them reaches: the whole
        // moment measures from there.
        let extent = |voice: &usize, event: &usize| {
            accidental_extent(metrics, measure, &beamed, *voice, *event)
        };
        let origin = group
            .iter()
            .map(|(_, voice, event, _, _)| extent(voice, event))
            .fold(0.0f32, f32::max);

        let mut occupied: Vec<i32> = Vec::new();
        let mut step = 0.0f32;
        for (_, voice, event, note, position) in group {
            let column = occupied
                .iter()
                .position(|last| (last - position).abs() >= 6)
                .unwrap_or(occupied.len());
            if column == occupied.len() {
                occupied.push(*position);
            } else {
                occupied[column] = *position;
            }
            stacks.columns[*voice][*event].push((*note, column));
            if let Event::Chord(chord) = &measure.voices[*voice].events[*event]
                && let Some(accidental) = chord.notes[*note].accidental
            {
                step = step.max(metrics.width(accidental.glyph_name()) + ACCIDENTAL_GAP);
            }
        }
        for (_, voice, event, _, _) in group {
            stacks.grid[*voice][*event] = (occupied.len(), step);
            stacks.insets[*voice][*event] = origin - extent(voice, event);
        }
        start = end;
    }
    stacks
}

/// Column positions within a measure, given a horizontal stretch factor.
///
/// Returns the offset of every column from the start of the measure's content
/// area, plus the total content width.
fn column_positions(plan: &MeasurePlan, spacing: &Spacing, stretch: f32) -> (Vec<f32>, f32) {
    let (positions, width, _) = place_columns(plan, spacing, stretch);
    (positions, width)
}

/// [`column_positions`], plus one [`StepReport`] per column after the first:
/// what the spacing curve asked for at that gap, and how far an ink floor
/// pushed past it. The sibling [`spacing_report`] is built from this so the
/// widths it reports are always the ones the layout itself used.
fn place_columns(
    plan: &MeasurePlan,
    spacing: &Spacing,
    stretch: f32,
) -> (Vec<f32>, f32, Vec<StepReport>) {
    let mut positions = Vec::with_capacity(plan.columns.len());
    let mut steps = Vec::with_capacity(plan.columns.len().saturating_sub(1));
    let mut x = 0.0f32;
    // Where each track last had ink: its column's x position and body, kept
    // so a later column can measure clear of it even where a nearer column
    // carried no extent for that track (a sparse `Clearance::PerStaff`
    // track). Pooled clearance's one track has an extent on every column,
    // so this is always the immediately preceding column.
    let mut last: HashMap<Track, (f32, f32, Option<FloorSource>)> = HashMap::new();
    for (index, column) in plan.columns.iter().enumerate() {
        if index == 0 {
            x = column.first_lead();
        } else {
            let previous = &plan.columns[index - 1];
            let duration = column.onset - previous.onset;
            // `ShortestSounding` prices a step by the note it is a piece of,
            // pro-rated by how much of that note the step covers, so a note
            // cut into pieces by another voice's onsets still costs, in
            // total, what it would cost whole. `unit > duration` only when
            // the shortest note ends mid-step (an invisible rest follows,
            // which gets no column of its own); falling back to the plain
            // curve there keeps that case unchanged.
            let (base, sounding) = match spacing.rule {
                SpacingRule::InterOnset => (spacing.ideal_width(duration), None),
                SpacingRule::ShortestSounding => match previous.sounding {
                    Some(unit) if duration < unit => (
                        spacing.ideal_width(unit) * (beats_to_f32(duration) / beats_to_f32(unit)),
                        Some(unit),
                    ),
                    _ => (spacing.ideal_width(duration), None),
                },
            };
            let ideal = base * stretch;
            // The widest floor any track asks for at this column: how far
            // past `x` its last ink plus this column's lead reaches, kept
            // relative to `x` (rather than as an absolute position) so a
            // track present on every column, like pooled clearance's, adds
            // no rounding beyond today's single `previous.body + gap +
            // lead` sum.
            let mut required = f32::NEG_INFINITY;
            let mut floor_source = None;
            for extent in &column.extents {
                let (candidate, source) = match last.get(&extent.track) {
                    Some(&(last_x, last_body, last_body_source)) => (
                        (last_x - x) + last_body + extent.gap + extent.lead,
                        // The two sides add rather than compete, so the
                        // larger is named, not the only cause; see
                        // `FloorSource`.
                        if last_body >= extent.lead {
                            last_body_source
                        } else {
                            extent.lead_source
                        },
                    ),
                    // No history for this track yet: its ink has no earlier
                    // column to clear, only the measure's own start, so the
                    // floor is `extent.lead` itself, kept relative to `x` like
                    // every other candidate here.
                    None => (extent.lead - x, extent.lead_source),
                };
                if candidate > required {
                    required = candidate;
                    floor_source = source;
                }
            }
            x += ideal.max(required);
            let floor_excess = (required - ideal).max(0.0);
            steps.push(StepReport {
                duration,
                ideal,
                floor_excess,
                sounding,
                floor_source: if floor_excess > 0.0 {
                    floor_source
                } else {
                    None
                },
            });
        }
        positions.push(x);
        for extent in &column.extents {
            last.insert(extent.track, (x, extent.body, extent.body_source));
        }
    }
    let width = positions
        .iter()
        .zip(&plan.columns)
        .map(|(x, column)| x + column.body())
        .fold(0.0f32, f32::max);
    (positions, width + MEASURE_END_PADDING, steps)
}

/// The width one measure takes at a given stretch, barlines included.
fn measure_width(
    plan: &MeasurePlan,
    spacing: &Spacing,
    stretch: f32,
    at_system_start: bool,
) -> f32 {
    let prefix = if at_system_start {
        plan.prefix_at_system_start
    } else {
        plan.prefix_inline
    };
    prefix + column_positions(plan, spacing, stretch).1 + plan.suffix + plan.end_clef
}

/// What a system's last measure does not keep of its [`MeasurePlan::end_clef`]:
/// [`measure_width`] counts it for every measure, which is what line breaking
/// has to assume while it does not know which measure ends the line.
///
/// Line breaking keeps that assumption except for a forced segment that fits
/// one line, so a line it chooses may come out a reserve shorter than it
/// could have been.
fn system_end_clef(plans: &[MeasurePlan]) -> f32 {
    plans.last().map_or(0.0, |plan| plan.end_clef)
}

fn natural_width(plan: &MeasurePlan, spacing: &Spacing, at_system_start: bool) -> f32 {
    measure_width(plan, spacing, 1.0, at_system_start)
}

/// The width a system's measures take with no stretch at all.
fn system_natural_width(plans: &[MeasurePlan], spacing: &Spacing) -> f32 {
    plans
        .iter()
        .enumerate()
        .map(|(index, plan)| natural_width(plan, spacing, index == 0))
        .sum::<f32>()
        - system_end_clef(plans)
}

/// One column-to-column gap of a measure: what the spacing curve asked for,
/// and how far an ink floor pushed past it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepReport {
    /// Onset distance this step covers, as a fraction of a whole note.
    pub duration: Beats,
    /// What [`Spacing::ideal_width`] asked for at this gap, at the system's
    /// actual stretch.
    pub ideal: f32,
    /// What the ink floor added beyond `ideal`; 0 when `ideal` won.
    pub floor_excess: f32,
    /// What set the floor: a staff, or a lyric line. `None` when
    /// `floor_excess` is 0.
    pub floor_source: Option<FloorSource>,
    /// The shortest sounding note or rest `ideal` was pro-rated against, under
    /// [`SpacingRule::ShortestSounding`]. `None` under
    /// [`SpacingRule::InterOnset`], or where the step's own duration was used
    /// because nothing shorter sounded across it.
    pub sounding: Option<Beats>,
}

/// How one measure's width was spent.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasureReport {
    /// Measure number as printed in the score.
    pub number: u32,
    /// Room held before the first column: a clef and key at a system start,
    /// or just the padding and any opening barline inline.
    pub prefix: f32,
    /// Room held after the last column: for a barline heavier than plain, and
    /// for a clef change that opens the next measure when this one does not
    /// end its system.
    pub suffix: f32,
    /// The measure's content width: the last column's position plus its
    /// body, padded — what `prefix` and `suffix` do not already cover.
    pub content: f32,
    /// One entry per column after the measure's first.
    pub steps: Vec<StepReport>,
}

/// How one system's line width was spent.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemReport {
    /// Measure indices (0-based, source order) this system covers.
    pub measures: std::ops::Range<usize>,
    /// Width available to the system, past its indent.
    pub available: f32,
    /// How far the system is set in from the left margin.
    pub indent: f32,
    /// The stretch factor the system's measures were drawn at: equal for
    /// every measure under `MeasureWidthMode::Proportional`, that of the
    /// first measure under `Equal`, where they can differ. Below 1.0 when
    /// [`SystemStyle::least_stretch`] let the system compress to fit its
    /// line rather than overflow into another.
    pub stretch: f32,
    pub measures_detail: Vec<MeasureReport>,
}

/// How the engraver spent each system's width, for comparing a layout
/// against another program's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpacingReport {
    pub systems: Vec<SystemReport>,
}

/// Reports the widths [`engrave`] laid `score` out at, measure by measure and
/// system by system, for comparison against another program's.
///
/// System ranges and stretch factors are read off the real [`Layout`]
/// `engrave` produces (so they can never disagree with what was actually
/// drawn); the per-measure detail is [`place_columns`] run again at that same
/// stretch, the identical function [`column_positions`] itself calls. Takes a
/// font and text metrics rather than `score` and `options` alone because
/// `engrave` needs them to lay a score out at all; a caller with no text
/// fonts to hand passes [`otofu_font::NominalText`].
///
/// Indents and stretch do not see the second pass a same-instrument boundary
/// widened by lyrics can trigger inside `engrave` (see its own doc comment);
/// a score where that happens reports the first pass' narrower indent.
pub fn spacing_report(
    score: &Score,
    font: &otofu_font::SmuflFont,
    text: &dyn TextMetrics,
    options: &EngraveOptions,
) -> SpacingReport {
    let layout = engrave(score, font, text, options);
    let Some(space_mm) = layout.pages.first().map(|page| page.staff_space_mm) else {
        return SpacingReport::default();
    };

    let metrics = Metrics::new(font, text);
    let staves = staff_keys(score, &options.parts);
    let attributes = resolve_attributes(score, &staves);
    let (octaves, _) = octave_displacements(score, &staves, &attributes);
    let plans = plan_measures(score, &staves, &attributes, &octaves, &metrics, options);

    let page_width = options.page.size.width_mm / space_mm;
    let left_margin = options.page.margins.left / space_mm;
    let right_margin = page_width - options.page.margins.right / space_mm;
    let width = (right_margin - left_margin).max(1.0);

    let total_systems: usize = layout.pages.iter().map(|page| page.systems.len()).sum();
    let mut systems = Vec::with_capacity(total_systems);
    let mut plan_index = 0;
    for page in &layout.pages {
        for system in &page.systems {
            let count = system
                .staves
                .first()
                .map_or(0, |staff| staff.measures.len());
            let range = plan_index..(plan_index + count);
            let plans_here = &plans[range.clone()];
            let indent = system.left - left_margin;
            let available = width - indent;
            let stretches = system_stretches(
                plans_here,
                options,
                available,
                systems.is_empty(),
                systems.len() + 1 == total_systems,
            );

            let mut measures_detail = Vec::with_capacity(plans_here.len());
            for (offset, plan) in plans_here.iter().enumerate() {
                let at_start = offset == 0;
                let prefix = if at_start {
                    plan.prefix_at_system_start
                } else {
                    plan.prefix_inline
                };
                let (_, content, steps) = place_columns(plan, &options.spacing, stretches[offset]);
                let ends_system = offset + 1 == plans_here.len();
                measures_detail.push(MeasureReport {
                    number: plan.number,
                    prefix,
                    suffix: plan.suffix + if ends_system { 0.0 } else { plan.end_clef },
                    content,
                    steps,
                });
            }

            let first_measure = plans_here.first().map_or(plan_index, |plan| plan.index);
            let last_measure = plans_here
                .last()
                .map_or(first_measure, |plan| plan.index + plan.span);
            systems.push(SystemReport {
                measures: first_measure..last_measure,
                available,
                indent,
                stretch: stretches.first().copied().unwrap_or(1.0),
                measures_detail,
            });
            plan_index = range.end;
        }
    }
    SpacingReport { systems }
}

/// How far each system is set in from the left margin.
///
/// The first is set in whether or not anything is written beside it; the rest
/// only far enough to hold the abbreviations, which is nothing at all when
/// there are none.
struct Indents {
    first: f32,
    rest: f32,
}

impl Indents {
    fn of(&self, system: usize) -> f32 {
        if system == 0 { self.first } else { self.rest }
    }
}

fn plan_indents(
    score: &Score,
    staves: &[StaffKey],
    offsets: &[f32],
    metrics: &Metrics,
    options: &EngraveOptions,
    several: bool,
) -> Indents {
    // Measured from the labels themselves rather than from the widest one, so
    // that a name beside a deeply nested staff is what widens the indent.
    // Furniture alone does not: a bracket stands left of the systemic barline
    // and into the margin, which is where a reader expects it.
    let room = |is_first: bool| {
        let (labels, reach) = plan_labels(
            score, staves, staves, offsets, metrics, options, is_first, several,
        );
        if labels.is_empty() {
            0.0
        } else {
            reach.into_iter().fold(0.0f32, f32::max) + options.part_names.gap
        }
    };
    Indents {
        first: room(true).max(options.part_names.first_indent),
        rest: room(false),
    }
}

/// Which measures of the score `SystemBreaks::AsSource` must start a system
/// on, indexed by measure index (`true` at every index a measure carries
/// `Measure::source_break`).
///
/// Read from every part and staff of the whole score, unfiltered by
/// `--parts`: a break the source marked on a part this render leaves out
/// still applies to the parts that are shown, matching "independent of the
/// staves being engraved" — the staves a system leaves out are decided later,
/// by `visible_staves`, after `break_systems` has already run once for the
/// whole score.
fn forced_breaks(score: &Score, mode: SystemBreaks) -> Vec<bool> {
    let count = score.measure_count();
    let mut forced = vec![false; count];
    if mode != SystemBreaks::AsSource {
        return forced;
    }
    for part in &score.parts {
        for staff in &part.staves {
            for (index, measure) in staff.measures.iter().enumerate() {
                if measure.source_break.is_some()
                    && let Some(forced_here) = forced.get_mut(index)
                {
                    *forced_here = true;
                }
            }
        }
    }
    forced
}

/// Fills systems with measures, breaking early wherever `forced` marks a
/// measure index: a multi-measure rest plan breaks before itself when its
/// first index (`MeasurePlan::index`) is forced, and a forced index inside
/// its span is ignored, since the rest already stands for it.
///
/// With no forced index at all — [`SystemBreaks::Own`], or a source that
/// never broke its own systems — this packs greedily, one system at a time,
/// same as before source breaks could be kept at all.
///
/// With at least one forced index — [`SystemBreaks::AsSource`] — a forced
/// index still always starts a system, but the measures between two such
/// indices (or one and an end) are no longer packed greedily within that
/// span: greedily filling every system but the last, as the single loop
/// above does, leaves the last one however wide is left over, so a source
/// span that overflows a line by one measure draws that measure alone,
/// stretched across the whole width. `balanced_segment` instead finds the
/// fewest lines the span fits across, then picks the split points that keep
/// those lines even, rather than the leftover.
///
/// The fit test measures at [`SystemStyle::least_stretch`] rather than at
/// natural width, so a system that only fits once compressed is still packed
/// that tightly; `system_stretches` then solves for the exact factor that
/// draws it. At a `least_stretch` of 1.0 this is `natural_width` again, so
/// packing is unchanged from before compression existed.
/// Clamped the way `shrink_to_fit` clamps its `least_scale`: a saved
/// `least_stretch` of 0 or below would let a system collapse
/// to nothing, and one above 1 would raise the floor past the natural width
/// it is meant to sit under, both of which a typo could still carry in from
/// a saved document.
fn least_stretch(options: &EngraveOptions) -> f32 {
    options.system.least_stretch.clamp(0.05, 1.0)
}

fn break_systems(
    plans: &[MeasurePlan],
    options: &EngraveOptions,
    width: f32,
    indents: &Indents,
    forced: &[bool],
) -> Vec<std::ops::Range<usize>> {
    let least = least_stretch(options);
    let spacing = &options.spacing;

    if !forced.iter().any(|&at| at) {
        return greedy_fill(plans, spacing, least, width, indents, 0, plans.len(), 0);
    }

    let mut systems = Vec::new();
    let mut segment_start = 0;
    for index in 1..=plans.len() {
        let starts_segment =
            index == plans.len() || forced.get(plans[index].index).copied().unwrap_or(false);
        if starts_segment {
            balanced_segment(
                plans,
                spacing,
                least,
                width,
                indents,
                segment_start,
                index,
                &mut systems,
            );
            segment_start = index;
        }
    }
    systems
}

/// Packs `plans[start..end]` into systems one at a time, breaking as soon as
/// the next measure would overflow the line — the body of the old
/// unconditional loop `break_systems` used before `SystemBreaks::AsSource`
/// needed anything else, kept verbatim (as a range within a larger `plans`)
/// so [`SystemBreaks::Own`] never changes.
#[allow(clippy::too_many_arguments)]
fn greedy_fill(
    plans: &[MeasurePlan],
    spacing: &Spacing,
    least: f32,
    width: f32,
    indents: &Indents,
    start: usize,
    end: usize,
    base_system: usize,
) -> Vec<std::ops::Range<usize>> {
    let mut systems = Vec::new();
    let mut line_start = start;
    let mut used = 0.0f32;

    for (index, plan) in plans.iter().enumerate().take(end).skip(start) {
        let at_system_start = index == line_start;
        let width_here = measure_width(plan, spacing, least, at_system_start);
        // A system always takes at least one measure, however wide it is.
        if !at_system_start && used + width_here > width - indents.of(base_system + systems.len()) {
            systems.push(line_start..index);
            line_start = index;
            used = measure_width(plan, spacing, least, true);
        } else {
            used += width_here;
        }
    }
    if line_start < end {
        systems.push(line_start..end);
    }
    systems
}

/// Fills one forced-break segment (`plans[start..end]`, a source span that
/// must start a system on `start` and never breaks inside it on its own).
///
/// A segment that already fits one line at [`SystemStyle::least_stretch`] is
/// pushed whole, as it always was. One that does not is split into the
/// fewest lines it can fit across — found the same way `greedy_fill` finds
/// any line's measures, by packing as many as fit — and then re-split at
/// whichever points among those keeping that same line count balance the
/// lines' natural widths, rather than the greedy default of leaving whatever
/// is left over to the last line.
#[allow(clippy::too_many_arguments)]
fn balanced_segment(
    plans: &[MeasurePlan],
    spacing: &Spacing,
    least: f32,
    width: f32,
    indents: &Indents,
    start: usize,
    end: usize,
    systems: &mut Vec<std::ops::Range<usize>>,
) {
    if start >= end {
        return;
    }
    let base_system = systems.len();
    // The segment is one source system, so its last measure ends it and
    // keeps no room for a clef after it.
    let least_whole: f32 = (start..end)
        .map(|index| measure_width(&plans[index], spacing, least, index == start))
        .sum::<f32>()
        - system_end_clef(&plans[start..end]);
    if least_whole <= width - indents.of(base_system) {
        systems.push(start..end);
        return;
    }

    let least_start: Vec<f32> = (start..end)
        .map(|index| measure_width(&plans[index], spacing, least, true))
        .collect();
    let least_inline: Vec<f32> = (start..end)
        .map(|index| measure_width(&plans[index], spacing, least, false))
        .collect();
    let natural_start: Vec<f32> = (start..end)
        .map(|index| measure_width(&plans[index], spacing, 1.0, true))
        .collect();
    let natural_inline: Vec<f32> = (start..end)
        .map(|index| measure_width(&plans[index], spacing, 1.0, false))
        .collect();

    // The fewest lines the segment fits across at all — the same count
    // `greedy_fill` would have used, found here by ignoring the natural-width
    // cap below (an infinite one never binds).
    let k_min = split_lines(
        &least_start,
        &least_inline,
        &natural_start,
        &natural_inline,
        width,
        indents,
        base_system,
        f32::INFINITY,
    )
    .len()
        - 1;

    // Bisects for the smallest natural-width cap a line can still hold to
    // and pack the segment into `k_min` lines — as `bisect_stretch` bisects
    // for a stretch factor, keeping in `high` the last value known to still
    // work. Below that cap some line always needs one more measure than the
    // cap allows, forcing an extra line; at or above it, `split_lines` packs
    // every line as full as the cap lets it, so the split settles at the
    // heavier-first-line side of any tie, e.g. 3+2 over 2+3 for five even
    // measures split in two.
    let total_natural: f32 = natural_start[0] + natural_inline[1..].iter().sum::<f32>();
    let mut low = 0.0f32;
    let mut high = total_natural.max(1.0);
    for _ in 0..40 {
        let middle = 0.5 * (low + high);
        let lines = split_lines(
            &least_start,
            &least_inline,
            &natural_start,
            &natural_inline,
            width,
            indents,
            base_system,
            middle,
        )
        .len()
            - 1;
        if lines <= k_min {
            high = middle;
        } else {
            low = middle;
        }
    }

    let bounds = split_lines(
        &least_start,
        &least_inline,
        &natural_start,
        &natural_inline,
        width,
        indents,
        base_system,
        high,
    );
    systems.extend(
        bounds
            .windows(2)
            .map(|pair| start + pair[0]..start + pair[1]),
    );
}

/// Walks `least_start`/`least_inline` (each measure's width at
/// [`SystemStyle::least_stretch`], as the first measure of a line or not)
/// and `natural_start`/`natural_inline` (the same at natural width) from the
/// first measure, breaking a line whenever the next measure would either
/// overflow `width` at `least_stretch` or push the line's natural width past
/// `natural_cap` — never breaking before a line's own first measure, so an
/// oversized lone measure still stands as its own line. Returns the
/// resulting line boundaries as indices into those slices, from 0 to their
/// length inclusive.
#[allow(clippy::too_many_arguments)]
fn split_lines(
    least_start: &[f32],
    least_inline: &[f32],
    natural_start: &[f32],
    natural_inline: &[f32],
    width: f32,
    indents: &Indents,
    base_system: usize,
    natural_cap: f32,
) -> Vec<usize> {
    let n = least_start.len();
    let mut bounds = vec![0usize];
    let mut line_start = 0usize;
    let mut least_used = 0.0f32;
    let mut natural_used = 0.0f32;
    for index in 0..n {
        let at_start = index == line_start;
        let least_here = if at_start {
            least_start[index]
        } else {
            least_inline[index]
        };
        let natural_here = if at_start {
            natural_start[index]
        } else {
            natural_inline[index]
        };
        let line_number = bounds.len() - 1;
        let available = width - indents.of(base_system + line_number);
        if !at_start
            && (least_used + least_here > available || natural_used + natural_here > natural_cap)
        {
            bounds.push(index);
            line_start = index;
            least_used = least_start[index];
            natural_used = natural_start[index];
        } else {
            least_used += least_here;
            natural_used += natural_here;
        }
    }
    bounds.push(n);
    bounds
}

/// Bisects `total`, a monotonic but not linear function of its argument —
/// columns stop stretching once their minimum is exceeded — for the stretch
/// in `[low, high]` at which it reaches `width`.
fn bisect_stretch(mut low: f32, mut high: f32, width: f32, total: impl Fn(f32) -> f32) -> f32 {
    for _ in 0..40 {
        let middle = 0.5 * (low + high);
        if total(middle) < width {
            low = middle
        } else {
            high = middle
        }
    }
    0.5 * (low + high)
}

/// Finds the stretch that makes `total` reach `width`, by search rather than
/// in closed form.
///
/// A system that already fits or needs stretching to fill the line is
/// unaffected by `least`: that case searches `[1, 64]`, short-circuited to
/// 1.0 where nothing more is needed. Only a system too wide even at factor 1
/// reaches for `least`: down to it if even that does not fit, otherwise the
/// exact factor in `[least, 1]` that does. A floor of 1.0 always answers 1.0
/// there too, whatever `total` and `width` are, so it never compresses.
fn solve_stretch_for(width: f32, least: f32, total: impl Fn(f32) -> f32) -> f32 {
    if total(1.0) <= width {
        return if total(1.0) >= width {
            1.0
        } else {
            bisect_stretch(1.0, 64.0, width, total)
        };
    }
    if total(least) >= width {
        return least;
    }
    bisect_stretch(least, 1.0, width, total)
}

/// Finds the stretch factor that makes a system fill `width`.
fn solve_stretch(plans: &[MeasurePlan], options: &EngraveOptions, width: f32) -> f32 {
    solve_stretch_for(width, least_stretch(options), |stretch| {
        plans
            .iter()
            .enumerate()
            .map(|(index, plan)| measure_width(plan, &options.spacing, stretch, index == 0))
            .sum::<f32>()
            - system_end_clef(plans)
    })
}

/// Finds the stretch factor that makes one measure fill `width`, the way
/// `solve_stretch` does for a whole system.
fn solve_stretch_one(
    plan: &MeasurePlan,
    spacing: &Spacing,
    least: f32,
    width: f32,
    at_system_start: bool,
    dropped: f32,
) -> f32 {
    solve_stretch_for(width, least, |stretch| {
        measure_width(plan, spacing, stretch, at_system_start) - dropped
    })
}

/// Splits a justified system's width equally among its measures.
///
/// A measure needing more than its equal share keeps its natural width, and
/// the width it does not use is shared equally among the rest; this repeats
/// — each round only pins measures that need more than the last round's
/// share, so the share left for the others can only shrink — until every
/// remaining measure fits inside its share.
fn equal_targets(naturals: &[f32], width: f32) -> Vec<f32> {
    let mut target = vec![None; naturals.len()];
    let mut remaining_width = width;
    let mut remaining_count = naturals.len();

    while remaining_count > 0 {
        let share = remaining_width / remaining_count as f32;
        let mut pinned_any = false;
        for (slot, &natural) in target.iter_mut().zip(naturals) {
            if slot.is_none() && natural > share {
                *slot = Some(natural);
                remaining_width -= natural;
                remaining_count -= 1;
                pinned_any = true;
            }
        }
        if !pinned_any {
            for slot in &mut target {
                if slot.is_none() {
                    *slot = Some(share);
                }
            }
            break;
        }
    }

    target.into_iter().map(|slot| slot.unwrap_or(0.0)).collect()
}

/// The per-measure stretches that share a justified system's width equally
/// among its measures.
///
/// `equal_targets` shares out a non-negative width; a system too wide for
/// `width` even at natural size has nothing to share (every measure would
/// keep its natural width, `equal_targets`' own answer for that case, which
/// compresses nothing). Such a system instead falls back to one proportional
/// factor for every measure, like `MeasureWidthMode::Proportional`, so
/// [`SystemStyle::least_stretch`] still has somewhere to compress it to.
fn equal_stretches(plans: &[MeasurePlan], options: &EngraveOptions, width: f32) -> Vec<f32> {
    let spacing = &options.spacing;
    if system_natural_width(plans, spacing) > width {
        return vec![solve_stretch(plans, options, width); plans.len()];
    }
    let dropped = |index: usize| {
        if index + 1 == plans.len() {
            system_end_clef(plans)
        } else {
            0.0
        }
    };
    let naturals: Vec<f32> = plans
        .iter()
        .enumerate()
        .map(|(index, plan)| natural_width(plan, spacing, index == 0) - dropped(index))
        .collect();
    let targets = equal_targets(&naturals, width);
    let least = least_stretch(options);
    plans
        .iter()
        .zip(&targets)
        .enumerate()
        .map(|(index, (plan, &target))| {
            solve_stretch_one(plan, spacing, least, target, index == 0, dropped(index))
        })
        .collect()
}

/// The stretch factor each measure of a system is drawn at.
///
/// Shared between `emit_system` and [`spacing_report`], so a report's
/// `content` is always the width the system was actually drawn with, not a
/// re-derivation of it that could drift apart.
fn system_stretches(
    plans: &[MeasurePlan],
    options: &EngraveOptions,
    width: f32,
    is_first: bool,
    is_last: bool,
) -> Vec<f32> {
    // Every system but the last always fills the line. The last does too,
    // unless it is short enough that stretching it would read as a mistake
    // rather than as engraving: see `SystemStyle::justify_last_from`.
    let justified = !is_last
        || options.system.justify_last
        || is_first
        || system_natural_width(plans, &options.spacing)
            >= options.system.justify_last_from * width;
    if !justified {
        vec![1.0; plans.len()]
    } else {
        match options.system.measure_widths {
            // One factor for the whole system: unstretched, this is the same
            // number for every measure that `solve_stretch` always returned.
            MeasureWidthMode::Proportional => {
                vec![solve_stretch(plans, options, width); plans.len()]
            }
            MeasureWidthMode::Equal => equal_stretches(plans, options, width),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_system(
    score: &Score,
    staves: &[StaffKey],
    unfiltered: &[StaffKey],
    attributes: &[Vec<StaffAttributes>],
    octaves: &HashMap<Id, i8>,
    octave_spans: &[OctaveSpan],
    trill_spans: &[TrillSpan],
    plans: &[MeasurePlan],
    metrics: &Metrics,
    options: &EngraveOptions,
    needs: &[f32],
    left: f32,
    width: f32,
    top: f32,
    is_last: bool,
    is_first: bool,
    several: bool,
) -> (SystemLayout, Vec<f32>, CrossStaff) {
    let stretches = system_stretches(plans, options, width, is_first, is_last);

    // Measure boundaries are shared by every staff, which is what keeps
    // barlines aligned down the system.
    let mut edges = Vec::with_capacity(plans.len() + 1);
    let mut x = left;
    edges.push(x);
    for (index, plan) in plans.iter().enumerate() {
        x += measure_width(plan, &options.spacing, stretches[index], index == 0);
        if index + 1 == plans.len() {
            x -= plan.end_clef;
        }
        edges.push(x);
    }
    let right = *edges.last().unwrap_or(&left);
    // Where the music itself starts, past the clef and key a system reprints.
    // A line carried over from the previous system opens there rather than at
    // the staff's own left edge, which would run it under the clef.
    let music_left = left
        + plans
            .first()
            .map_or(0.0, |plan| plan.prefix_at_system_start);

    // `needs` floors a boundary's gap where a previous pass over this same
    // system found a row of directions that would not fit it, or ink, or a
    // staff's lyrics, reaching into the staff below; see `boundary_ink_needs`
    // and `lyric_needs`.
    let offsets = apply_needs(staff_offsets(score, staves, options), needs);
    // A chord shifted onto another staff needs that staff's top before its own
    // measure is emitted, so this is worked out once for the whole system
    // rather than as each staff comes up in the loop below.
    let staff_tops: Vec<f32> = offsets.iter().map(|offset| top + offset).collect();
    // Directions wait until every staff is drawn: a dynamic under one staff of
    // a grand staff belongs in the gap above the next one, so where its row
    // goes depends on a staff that has not been engraved yet.
    let ends = Ends::of(score, octave_spans, trill_spans);
    let mut directions: Vec<Vec<DirectionAnchor>> = Vec::with_capacity(staves.len());
    let mut in_staff: Vec<Vec<(DirectionAnchor, f32)>> = Vec::with_capacity(staves.len());
    // Curves wait for the same reason and one of its own: a tie or a slur may
    // leave one staff of a part and land on another, so neither end can be
    // joined until both staves have been placed.
    let mut ties: Vec<Vec<TieAnchor>> = Vec::with_capacity(staves.len());
    let mut slurs: Vec<Vec<SlurAnchor>> = Vec::with_capacity(staves.len());
    // A shifted chord's marks are gathered here as each staff is emitted, and
    // moved to their target staff once every staff exists to move them into.
    let mut shifted: Vec<Vec<Shifted>> = Vec::with_capacity(staves.len());
    let mut cross_staff_tuplets: HashSet<Id> = HashSet::new();
    let mut grace_slurs: HashSet<Id> = HashSet::new();
    let mut tuplet_sides: Vec<Vec<(Id, bool)>> = Vec::new();
    // Held until every staff's shifted marks have moved, so the lyrics' own
    // measure of the staff's ink is taken after a shifted chord has left (or
    // arrived), not before.
    let mut lyrics_by_staff: Vec<PendingLyrics> = Vec::with_capacity(staves.len());
    // An octave line's ends, one list per staff: drawn once the lyrics have
    // set the ink it has to clear, and before the curves and the directions
    // that in turn have to clear it.
    let mut octaves_by_staff: Vec<Vec<OctaveAnchor>> = Vec::with_capacity(staves.len());
    // A trill line's ends, gathered the same way and drawn right after a
    // shifted chord's marks have moved: before the lyrics, so a below-side
    // line is cleared rather than passed under, and well before the octave
    // lines, so their `staff_ink` sees the wiggles too.
    let mut trills_by_staff: Vec<Vec<TrillAnchor>> = Vec::with_capacity(staves.len());
    let mut system = SystemLayout {
        left,
        right,
        staves: Vec::new(),
        marks: Vec::new(),
    };

    for (staff_index, key) in staves.iter().enumerate() {
        let staff_top = top + offsets[staff_index];
        // A part's staves are joined into one column of barlines, so a staff
        // that is not the last of its part carries its barlines down to the
        // next one rather than stopping at its own bottom line.
        let joins_next = staves.get(staff_index + 1).is_some_and(|next| {
            next.part == key.part
                || score.groups.iter().any(|group| {
                    group.barline && group.contains(key.part) && group.contains(next.part)
                })
        });
        let barline_bottom = if joins_next {
            top + offsets[staff_index + 1]
        } else {
            staff_top + STAFF_SPAN
        };

        let mut staff = StaffLayout {
            part: key.part,
            staff: key.staff,
            top: staff_top,
            marks: Vec::new(),
            measures: Vec::new(),
        };

        let mut lines = Marks::new(&mut staff.marks);
        let mut marks = lines.on(Source::new(staff_id(score, *key)));
        for line in 0..STAFF_LINES {
            let y = staff_top + line as f32;
            marks.push(LineMark {
                role: MarkRole::StaffLine,
                from: Point::new(left, y),
                to: Point::new(right, y),
                thickness: metrics.staff_line,
            });
        }

        let context = StaffContext {
            score,
            ends: &ends,
            key: *key,
            staves,
            attributes,
            octaves,
            staff_index,
            staff_top,
            staff_tops: &staff_tops,
            barline_bottom,
            options,
        };
        let mut spans = Spans {
            sung: staff_is_sung(score, *key),
            ..Spans::default()
        };
        for (index, plan) in plans.iter().enumerate() {
            staff.measures.push(emit_measure(
                &context,
                metrics,
                plan,
                index,
                edges[index],
                edges[index + 1],
                index == 0,
                index + 1 == plans.len(),
                stretches[index],
                &mut spans,
            ));
        }
        // The words are set before the directions are placed, so that a row
        // of dynamics measures against them rather than through them; the
        // emitting itself waits until every staff's shifted marks have moved
        // (see `lyrics_by_staff` below), since `staff_ink` has to measure the
        // staff as it will actually be drawn.
        let carried = carried_lyrics(score, *key, plans.first().map_or(0, |plan| plan.index));
        lyrics_by_staff.push(PendingLyrics {
            anchors: std::mem::take(&mut spans.lyrics),
            carried,
        });
        ties.push(std::mem::take(&mut spans.ties));
        slurs.push(std::mem::take(&mut spans.slurs));
        directions.push(std::mem::take(&mut spans.directions));
        in_staff.push(std::mem::take(&mut spans.in_staff));
        shifted.push(std::mem::take(&mut spans.shifted));
        cross_staff_tuplets.extend(std::mem::take(&mut spans.cross_staff_tuplets));
        grace_slurs.extend(std::mem::take(&mut spans.grace_slurs));
        tuplet_sides.push(std::mem::take(&mut spans.tuplet_sides));
        octaves_by_staff.push(std::mem::take(&mut spans.octaves));
        trills_by_staff.push(std::mem::take(&mut spans.trills));

        system.staves.push(staff);
    }

    // Every staff now exists to move a shifted chord's marks into, which
    // nothing before this point could say: the target staff of an early one
    // may not yet have been emitted while the loop above is still running.
    move_shifted_marks(&mut system, shifted);

    // The measures this system holds, so a line whose range strictly contains
    // them — no end of its own on this system, but drawn on it all the same —
    // can be told apart from one that starts or stops here. Worked out here,
    // ahead of the trill lines below, since a trill's own pass-through
    // segments need it as much as an octave line's do.
    let first_measure = plans.first().map_or(0, |plan| plan.index);
    let last_measure = plans
        .last()
        .map_or(first_measure, |plan| plan.index + plan.span - 1);

    // Drawn early, right after a shifted chord's marks have found their
    // target staff: before the lyrics, so a lyric row below the staff clears
    // a below-side line rather than passing under it, and well before the
    // octave lines, so their own `staff_ink` sees the wiggles too. A
    // pass-through segment clears the bare staff edge rather than whatever
    // ink the chords under it carry — the line's height is set at its own
    // ends, not raised over a higher chord in between, the same rule that
    // puts an anchored end without a `tr` at the bare edge too.
    for (staff_index, (staff, trills)) in system.staves.iter_mut().zip(trills_by_staff).enumerate()
    {
        let passing_through: Vec<&TrillSpan> = trill_spans
            .iter()
            .filter(|span| {
                span.staff_index == staff_index
                    && span.start < first_measure
                    && span.end > last_measure
            })
            .collect();
        if trills.is_empty() && passing_through.is_empty() {
            continue;
        }
        emit_trill_lines(
            &mut Marks::new(&mut staff.marks),
            metrics,
            &trills,
            &passing_through,
            staff_tops[staff_index],
            music_left,
            right,
        );
    }

    // Only now does a staff's ink include what a shift moved onto or off of
    // it, so the lyrics' baseline is measured after the move rather than
    // before, once for each staff.
    //
    // A fixed verse has to clear the curves under its syllables, which are
    // drawn after the lyrics: with the stacked rule the verses simply sit below
    // whatever is already there. So where verses are fixed the curves are drawn
    // here and measured, and attached where they always were.
    let early_curves = options
        .lyrics
        .first_baseline
        .map(|_| curve_marks(&system, metrics, staves, &ties, &slurs, left, right));
    for (index, (staff, pending)) in system.staves.iter_mut().zip(lyrics_by_staff).enumerate() {
        if pending.anchors.is_empty() && pending.carried.is_empty() {
            continue;
        }
        match options.lyrics.first_baseline {
            None => {
                let first = staff_ink(staff, metrics, staff.top).1 + options.lyrics.gap;
                emit_lyrics(
                    &mut Marks::new(&mut staff.marks),
                    metrics,
                    options,
                    &pending.anchors,
                    &pending.carried,
                    VerseRows::Stacked { first },
                    music_left,
                    right,
                );
            }
            Some(depth) => {
                // Measured on the staff as it will be drawn, like the stacked
                // case, so a shifted chord's ink counts where it landed.
                let curves = early_curves
                    .as_ref()
                    .map_or(&[][..], |curves| &curves[index]);
                emit_fixed_lyrics(
                    staff,
                    curves,
                    metrics,
                    options,
                    &pending.anchors,
                    &pending.carried,
                    depth,
                    left,
                    music_left,
                    right,
                );
            }
        }
    }

    // After the lyrics, since `staff_ink` picks up their marks by then and an
    // 8vb on a sung staff has to clear the syllables under it, not just the
    // notes; and before `place_directions`, which reads every staff's ink up
    // front and would not see a line drawn after it. The trill lines are
    // already drawn by here (see above), so this `staff_ink` sees their
    // wiggles too.
    for (staff_index, (staff, anchors)) in
        system.staves.iter_mut().zip(octaves_by_staff).enumerate()
    {
        let passing_through: Vec<&OctaveSpan> = octave_spans
            .iter()
            .filter(|span| {
                span.staff_index == staff_index
                    && span.start < first_measure
                    && span.end > last_measure
            })
            .collect();
        if anchors.is_empty() && passing_through.is_empty() {
            continue;
        }
        let ink = staff_ink(staff, metrics, staff.top);
        let mut marks = Marks::new(&mut staff.marks);
        if !anchors.is_empty() {
            emit_octave_lines(&mut marks, metrics, &anchors, ink, music_left, right);
        }
        // A system with neither end of the line still lies under it: drawn
        // as dashes the full width of the music, with no sign to open it and
        // no hook to close it, since both stand on systems elsewhere.
        for span in passing_through {
            push_octave_line(
                &mut marks,
                metrics,
                span.spanner,
                span.octaves,
                music_left,
                right,
                false,
                false,
                ink.0,
                ink.1,
            );
        }
    }

    // Before the directions, so that a row of dynamics measures against the
    // curves rather than through them: `place_directions` reads every staff's
    // ink once, up front. The boundary needs are taken just before it for the
    // same reason: the staves hold no rows yet, only what the rows must clear.
    let mut cross_curves = cross_staff_curve_ids(&ties, &slurs);
    cross_curves.extend(grace_slurs);
    let cross = CrossStaff {
        curves: cross_curves,
        tuplets: cross_staff_tuplets,
    };
    let curves = match early_curves {
        Some(curves) => curves,
        None => curve_marks(&system, metrics, staves, &ties, &slurs, left, right),
    };
    clear_tuplets_of_curves(&mut system, metrics, &curves, &tuplet_sides, &cross.tuplets);
    attach_curves(&mut system, curves);
    // Words set inside a staff are plain ink of that staff from here on, so the
    // rows, boundary needs and skylines below clear whatever of them rises
    // above the top line.
    for (staff, words) in system.staves.iter_mut().zip(&in_staff) {
        let top = staff.top;
        let mut marks = Marks::new(&mut staff.marks);
        for (anchor, depth) in words {
            let reference =
                direction_reference(anchor).expect("only a line of words is set inside a staff");
            for mark in direction_marks(metrics, anchor, reference, top + depth)
                .into_iter()
                .flatten()
            {
                marks.on(anchor.source).push(mark);
            }
        }
    }
    // Before the footprints, so that every reader below sees the same lifts.
    for anchors in &mut directions {
        assign_tiers(metrics, anchors);
    }
    // The needs and the fit tests of the rows read the same footprints, so
    // that a row opens its gap for the ink beneath it and no more, and still
    // fits when the gap is that wide.
    let columns = columns_to(system.right);
    let footprints: Vec<RowFootprints> = directions
        .iter()
        .enumerate()
        .map(|(index, anchors)| RowFootprints {
            below: row_footprint(
                metrics, &system, anchors, index, true, &offsets, top, columns,
            ),
            above: row_footprint(
                metrics, &system, anchors, index, false, &offsets, top, columns,
            ),
        })
        .collect();
    let gap_marks: Vec<GapMarks> = system.staves.iter().map(gap_marks_of).collect();
    let obstacle_free: Vec<bool> = gap_marks
        .windows(2)
        .map(|pair| cross_staff_beam_obstacles(metrics, &pair[0], &pair[1]).is_empty())
        .collect();
    let ink_needs = boundary_ink_needs(&system, metrics, &directions, &cross, &footprints);
    place_directions(
        &mut system,
        metrics,
        &directions,
        &offsets,
        top,
        &footprints,
        &obstacle_free,
        &cross,
    );
    emit_system_furniture(
        &mut system,
        metrics,
        score,
        staves,
        unfiltered,
        &offsets,
        top,
    );
    emit_labels(
        &mut system,
        metrics,
        score,
        staves,
        unfiltered,
        &offsets,
        options,
        top,
        is_first,
        several,
    );
    emit_measure_numbers(&mut system, score, staves, options, plans, &edges, top);
    emit_endings(
        &mut system,
        metrics,
        score,
        staves,
        options,
        plans,
        &edges,
        top,
    );
    // After the endings, since a count on a bar that also closes an ending has
    // to stand clear of the bracket that is already there.
    emit_repeat_counts(&mut system, metrics, score, staves, plans, &edges);
    (system, ink_needs, cross)
}

/// Writes how many times a section is played over the barline that closes it.
///
/// A repeat is played twice without being told to, so only a source asking for
/// more than that is worth printing. The count is right-aligned on the barline
/// and stands above everything else the system has already put over its top
/// staff — the measure numbers, and an ending's bracket.
fn emit_repeat_counts(
    system: &mut SystemLayout,
    metrics: &Metrics,
    score: &Score,
    staves: &[StaffKey],
    plans: &[MeasurePlan],
    edges: &[f32],
) {
    let Some(key) = staves.first().copied() else {
        return;
    };
    let counted: Vec<(usize, u8, Id)> = plans
        .iter()
        .enumerate()
        .filter_map(|(index, plan)| {
            let measure = measure_of(score, key, plan.index + plan.span - 1)?;
            measure
                .repeat_times
                .filter(|times| *times > 2)
                .map(|times| (index, times, measure.id))
        })
        .collect();
    if counted.is_empty() {
        return;
    }

    let Some(staff) = system.staves.first() else {
        return;
    };
    let ceiling = system
        .marks
        .iter()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Line(line) if line.role == MarkRole::Ending => {
                Some(line.from.y.min(line.to.y))
            }
            MarkKind::Text(text) if text.role == MarkRole::Ending => {
                Some(text.position.y - ENDING_SIZE)
            }
            MarkKind::Text(text) if text.role == MarkRole::MeasureNumber => {
                Some(text.position.y - text.size)
            }
            _ => None,
        })
        .fold(staff_ink(staff, metrics, staff.top).0, f32::min);

    let mut marks = Marks::new(&mut system.marks);
    for (index, times, measure) in counted {
        marks.on(Source::new(measure)).push(TextMark {
            role: MarkRole::Ending,
            content: format!("\u{00d7}{times}"),
            position: Point::new(edges[index + 1], ceiling - REPEAT_COUNT_GAP),
            size: REPEAT_COUNT_SIZE,
            align: TextAlign::End,
            style: FontStyle::REGULAR,
            family: None,
        });
    }
}

/// A name written beside a system: a part's, or a family's.
struct Label {
    /// The part or the group whose name this is, and which of its two names.
    source: Source,
    role: MarkRole,
    text: String,
    /// Middle of the staves it covers, measured from the system's own first
    /// staff line.
    middle: f32,
    /// How far its right edge stands out from the system's left edge.
    out: f32,
}

/// Where every name beside a system goes, and how far the ink reaches to the
/// left of each staff once they are written.
///
/// In full on the first system and abbreviated after it, which is what a reader
/// needs: the names are read once and then only recalled. A part's name stands
/// outside whatever the group symbols take and a group's name outside the part
/// names, so the two passes share one running reach, and the one returned is
/// what a system's indent is measured from.
///
/// `several` decides [`PartNames::WhenSeveral`] and is asked of the whole
/// score, not of `staves`: a system that leaves out every staff but one
/// still names it where the score as a whole has more than one part, the
/// same way a lone visible instrument in a full orchestra score keeps its
/// name.
#[allow(clippy::too_many_arguments)]
fn plan_labels(
    score: &Score,
    staves: &[StaffKey],
    unfiltered: &[StaffKey],
    offsets: &[f32],
    metrics: &Metrics,
    options: &EngraveOptions,
    is_first: bool,
    several: bool,
) -> (Vec<Label>, Vec<f32>) {
    let style = options.part_names;
    let mut reach = plan_furniture(score, staves, unfiltered, offsets, metrics).1;
    let shown = match style.show {
        PartNames::Always => true,
        PartNames::Never => false,
        PartNames::WhenSeveral => several,
    };
    if !shown {
        return (Vec::new(), reach);
    }
    let written = |name: &Option<String>, abbreviation: &Option<String>| {
        if is_first { name } else { abbreviation }.clone()
    };
    let mut labels = Vec::new();
    let which = if is_first {
        Part::NAME
    } else {
        Part::ABBREVIATION
    };
    let write = |labels: &mut Vec<Label>,
                 reach: &mut Vec<f32>,
                 owner: Id,
                 role: MarkRole,
                 text: String,
                 first: usize,
                 last: usize,
                 out: f32| {
        reach[first..=last].fill(out + metrics.text.width(&text, false, false) * style.size);
        labels.push(Label {
            source: Source::nth(owner, which),
            role,
            text,
            // Centred on the staves the name covers.
            middle: 0.5 * (offsets[first] + offsets[last] + STAFF_SPAN),
            out,
        });
    };

    let mut index = 0;
    while index < staves.len() {
        let part = staves[index].part;
        let mut last = index;
        while last + 1 < staves.len() && staves[last + 1].part == part {
            last += 1;
        }
        let named = score.parts.get(part);
        // A name the source does not print counts as absent; `written` never
        // falls back to the other name, so a hidden one cannot leak through.
        let text = named.and_then(|part| {
            written(
                &part.name.clone().filter(|_| part.print_name),
                &part
                    .abbreviation
                    .clone()
                    .filter(|_| part.print_abbreviation),
            )
        });
        if let (Some(text), Some(owner)) = (text, named.map(|part| part.id)) {
            let out = reach[index..=last].iter().copied().fold(0.0f32, f32::max) + style.gap;
            write(
                &mut labels,
                &mut reach,
                owner,
                MarkRole::PartName,
                text,
                index,
                last,
                out,
            );
        }
        index = last + 1;
    }

    // Named groups are placed a nesting level at a time for the same reason
    // their symbols are: the families of one level line up with each other
    // rather than each starting wherever the part names beside it happened to
    // end. A group that draws no symbol still carries a name — such a group
    // exists for the name and the barlines alone.
    let named: Vec<(&PartGroup, usize, usize)> = score
        .groups
        .iter()
        .filter(|group| written(&group.name, &group.abbreviation).is_some())
        .filter_map(|group| {
            let first = staves.iter().position(|key| group.contains(key.part))?;
            let last = staves.iter().rposition(|key| group.contains(key.part))?;
            Some((group, first, last))
        })
        .collect();

    let levels: Vec<usize> = (0..named.len()).map(|at| nesting(&named, at)).collect();
    for level in (0..=levels.iter().copied().max().unwrap_or(0)).rev() {
        let at_level: Vec<&(&PartGroup, usize, usize)> = named
            .iter()
            .zip(&levels)
            .filter(|(_, held)| **held == level)
            .map(|(item, _)| item)
            .collect();
        let out = at_level
            .iter()
            .flat_map(|(_, first, last)| reach[*first..=*last].iter().copied())
            .fold(0.0f32, f32::max)
            + style.gap;
        for (group, first, last) in at_level {
            let Some(text) = written(&group.name, &group.abbreviation) else {
                continue;
            };
            write(
                &mut labels,
                &mut reach,
                group.id,
                MarkRole::GroupName,
                text,
                *first,
                *last,
                out,
            );
        }
    }
    (labels, reach)
}

/// Writes the part and group names beside a system.
#[allow(clippy::too_many_arguments)]
fn emit_labels(
    system: &mut SystemLayout,
    metrics: &Metrics,
    score: &Score,
    staves: &[StaffKey],
    unfiltered: &[StaffKey],
    offsets: &[f32],
    options: &EngraveOptions,
    top: f32,
    is_first: bool,
    several: bool,
) {
    let size = options.part_names.size;
    let mut marks = Marks::new(&mut system.marks);
    for label in plan_labels(
        score, staves, unfiltered, offsets, metrics, options, is_first, several,
    )
    .0
    {
        marks.on(label.source).push(TextMark {
            role: label.role,
            content: label.text,
            // Set on the baseline that puts the middle of its capitals on the
            // middle of the staves it covers.
            position: Point::new(system.left - label.out, top + label.middle + size * 0.5),
            size,
            align: TextAlign::End,
            style: FontStyle::REGULAR,
            family: None,
        });
    }
}

/// Which verses of a staff are still under a held syllable when the measure at
/// `from` begins.
///
/// A syllable sung across the notes after it carries a line out from it, and
/// one still holding at a system break has to reopen that line on the next
/// system. Nothing is carried for a word broken at a break: its hyphen stays
/// with the syllable it belongs to.
///
/// Read from the score rather than handed on from the previous system, so that
/// engraving one system stays independent of the others. The scan runs measure
/// by measure and voice by voice within one, which is the order the anchors
/// themselves are collected in.
/// The id the score gives the staff a key names.
fn staff_id(score: &Score, key: StaffKey) -> Id {
    score.parts[key.part].staves[key.staff].id
}

/// One staff's lyrics, held between the staff loop and the post-pass that
/// moves a shifted chord's marks, since the baseline must be measured after
/// that move.
struct PendingLyrics {
    anchors: Vec<LyricAnchor>,
    carried: Vec<(u8, Carried, Source)>,
}

/// What a verse carries into a system from the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Carried {
    /// A syllable held over the notes that follow it, drawn as a line.
    Held,
    /// A word the system break fell inside, whose rest opens this system.
    Broken,
}

fn carried_lyrics(score: &Score, key: StaffKey, from: usize) -> Vec<(u8, Carried, Source)> {
    let Some(staff) = score
        .parts
        .get(key.part)
        .and_then(|part| part.staves.get(key.staff))
    else {
        return Vec::new();
    };
    let mut last: Vec<(u8, Option<Carried>, Source)> = Vec::new();
    let lyrics = staff
        .measures
        .iter()
        .take(from)
        .flat_map(|measure| measure.voices.iter())
        .flat_map(|voice| voice.events.iter())
        .filter_map(|event| match event {
            Event::Chord(chord) => Some((chord.id, chord.lyrics.iter().enumerate())),
            Event::Rest(_) => None,
        })
        .flat_map(|(chord, lyrics)| lyrics.map(move |(index, lyric)| (chord, index, lyric)));
    for (chord, index, lyric) in lyrics {
        // The line belongs to the syllable being held, which is what a click
        // on it should reach even though that syllable is on an earlier
        // system.
        let source = Source::nth(chord, index as u16);
        // A held syllable and a broken word are the two ways a verse reaches
        // past its own system, and a syllable is at most one of them.
        let carried = if lyric.extend {
            Some(Carried::Held)
        } else if matches!(lyric.syllabic, Syllabic::Begin | Syllabic::Middle) {
            Some(Carried::Broken)
        } else {
            None
        };
        match last.iter_mut().find(|(verse, _, _)| *verse == lyric.number) {
            Some(entry) => *entry = (lyric.number, carried, source),
            None => last.push((lyric.number, carried, source)),
        }
    }
    let mut held: Vec<(u8, Carried, Source)> = last
        .into_iter()
        .filter_map(|(verse, carried, source)| Some((verse, carried?, source)))
        .collect();
    held.sort_unstable_by_key(|(verse, _, _)| *verse);
    held
}

/// Whether anything is sung on a staff, which decides where its dynamics go.
fn staff_is_sung(score: &Score, key: StaffKey) -> bool {
    let Some(staff) = score
        .parts
        .get(key.part)
        .and_then(|part| part.staves.get(key.staff))
    else {
        return false;
    };
    staff.measures.iter().any(|measure| {
        measure.voices.iter().any(|voice| {
            voice.events.iter().any(|event| match event {
                Event::Chord(chord) => !chord.lyrics.is_empty(),
                Event::Rest(_) => false,
            })
        })
    })
}

/// Where the verses of one staff go on one system.
#[derive(Debug, Clone, Copy)]
enum VerseRows {
    /// From `first`, one `verse_gap` apart, in the order of the verses present.
    Stacked { first: f32 },
    /// Verse `n` at `first + (n - 1) * verse_gap`, whichever verses are present.
    Numbered { first: f32 },
}

impl VerseRows {
    /// The baseline of `verse`, the `row`th of the verses present.
    fn baseline(self, row: usize, verse: u8, verse_gap: f32) -> f32 {
        match self {
            Self::Stacked { first } => first + row as f32 * verse_gap,
            Self::Numbered { first } => first + f32::from(verse.saturating_sub(1)) * verse_gap,
        }
    }
}

/// The verse numbers a system draws on one staff, in order. A verse held over
/// from the previous system still takes its row here, even where nothing is
/// sung on this one.
fn verses_present(anchors: &[LyricAnchor], carried: &[(u8, Carried, Source)]) -> Vec<u8> {
    let mut seen: Vec<u8> = anchors
        .iter()
        .map(|anchor| anchor.verse)
        .chain(carried.iter().map(|(verse, _, _)| *verse))
        .collect();
    seen.sort_unstable();
    seen.dedup();
    seen
}

/// How much clear space a verse set at the source's place keeps between the
/// tops of its letters and the ink above before it is lowered. Finale keeps
/// such a verse where it was given whatever the ink above it, so this is a
/// tolerance rather than the `LyricStyle::gap` a stacked verse is placed by: a
/// verse is lowered by 6 of Finale's 38 lines at this value, against 11 at
/// that gap. It is kept above the letters rather than the baseline so that an
/// ascender, which rises past the cap height, still clears a note directly
/// over it.
const FIXED_VERSE_CLEARANCE: f32 = 0.3;

/// Writes the words sung under one staff with the verses fixed `depth` staff
/// spaces below the staff's top line (`LyricStyle::first_baseline`), lowered
/// together on this system by however far the staff's own ink under a verse
/// needs.
///
/// A verse is lowered only for the ink of its own staff inside that verse's
/// columns (syllables, hyphens and extenders), so it keeps a floor from it
/// (narrower than `LyricStyle::gap`, see below); ink elsewhere on the line does
/// not move it. All verses move
/// together, which keeps the spacing between them. `curves` are the staff's
/// ties and slurs, which are drawn after the lyrics but stand under the notes
/// all the same.
///
/// The verses are drawn once, at their fixed places, and moved down by the
/// shift afterwards: this runs for every drawing of every system, and drawing
/// them twice (once to measure) doubles the text measuring. For the same reason
/// only marks lying within that floor of the first verse's place go into the
/// skyline, and a staff with none draws its verses and is done.
#[allow(clippy::too_many_arguments)]
fn emit_fixed_lyrics(
    staff: &mut StaffLayout,
    curves: &[Mark],
    metrics: &Metrics,
    options: &EngraveOptions,
    anchors: &[LyricAnchor],
    carried: &[(u8, Carried, Source)],
    depth: f32,
    left: f32,
    music_left: f32,
    right: f32,
) {
    // Room for a mark whose skyline ink reaches a little past what
    // `mark_extent` measures (a line's end, a sloping curve's thickness).
    const REACH_MARGIN: f32 = 0.5;
    let style = &options.lyrics;
    let floor = style.size + FIXED_VERSE_CLEARANCE;
    let first = staff.top + depth;
    let bottom_line = staff.top + STAFF_SPAN;
    let columns = columns_to(right);

    let mut own = Skyline::new(columns);
    let mut reaching = bottom_line + floor + REACH_MARGIN > first;
    let ink = staff
        .measures
        .iter()
        .flat_map(|measure| &measure.marks)
        .chain(&staff.marks)
        .chain(curves);
    for mark in ink {
        if mark.role() != MarkRole::Barline
            && mark_extent(mark, metrics).1 + floor + REACH_MARGIN > first
        {
            own.add_mark(mark, metrics, TextDepth::Descent);
            reaching = true;
        }
    }
    own.cover(left, right, staff.top, bottom_line);

    let start = staff.marks.len();
    let mut drawn = Vec::new();
    for verse in verses_present(anchors, carried) {
        let baseline = VerseRows::Numbered { first }.baseline(0, verse, style.verse_gap);
        let mut footprint = Skyline::new(columns);
        emit_verse(
            &mut Marks::new(&mut staff.marks),
            metrics,
            options,
            anchors,
            carried,
            verse,
            baseline,
            music_left,
            right,
            reaching.then_some(&mut footprint),
        );
        drawn.push((baseline, footprint));
    }
    if !reaching {
        return;
    }

    let mut shift = 0.0f32;
    for (baseline, footprint) in &drawn {
        if let Some(low) = own.lowest_where(footprint) {
            shift = shift.max(low + floor - baseline);
        }
    }
    for mark in &mut staff.marks[start..] {
        match &mut mark.kind {
            MarkKind::Text(text) => text.position.y += shift,
            MarkKind::Line(line) => {
                line.from.y += shift;
                line.to.y += shift;
            }
            // `emit_verse` draws only syllables, hyphens and lines.
            MarkKind::Glyph(_) | MarkKind::Path(_) => {}
        }
    }
}

/// Writes the words sung under one staff.
///
/// Verses go where `rows` puts them, each syllable centred on the notehead it
/// is sung on unless the source justified it to one of the head's edges. A word broken across notes is joined by a hyphen between its
/// syllables, and a syllable held over the notes after it by a line running out
/// from it.
#[allow(clippy::too_many_arguments)]
fn emit_lyrics(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    options: &EngraveOptions,
    anchors: &[LyricAnchor],
    carried: &[(u8, Carried, Source)],
    rows: VerseRows,
    music_left: f32,
    right: f32,
) {
    for (row, verse) in verses_present(anchors, carried).into_iter().enumerate() {
        let baseline = rows.baseline(row, verse, options.lyrics.verse_gap);
        emit_verse(
            marks, metrics, options, anchors, carried, verse, baseline, music_left, right, None,
        );
    }
}

/// Writes one verse of a staff on `baseline`.
///
/// `footprint`, where given, gets the columns the verse's syllables, hyphens
/// and lines cover, from the widths already measured here: reading them back
/// off the marks would measure every syllable again.
#[allow(clippy::too_many_arguments)]
fn emit_verse(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    options: &EngraveOptions,
    anchors: &[LyricAnchor],
    carried: &[(u8, Carried, Source)],
    verse: u8,
    baseline: f32,
    music_left: f32,
    right: f32,
    mut footprint: Option<&mut Skyline>,
) {
    let style = &options.lyrics;
    let family = lyric_family(metrics, options);
    let hyphen = if footprint.is_some() {
        hyphen_width(metrics, options)
    } else {
        0.0
    };
    let mut covers = |from: f32, to: f32| {
        if let Some(skyline) = footprint.as_deref_mut() {
            skyline.cover(from, to, 0.0, 1.0);
        }
    };
    let width_of = |anchor: &LyricAnchor| {
        metrics.text.width_in(family, &anchor.text, false, false) * style.size
    };
    // Where a syllable's text starts, which a line or hyphen before it stops
    // short of.
    let start = |anchor: &LyricAnchor| {
        let width = width_of(anchor);
        anchor.centre(width) - width * 0.5
    };
    let sung: Vec<&LyricAnchor> = anchors
        .iter()
        .filter(|anchor| anchor.verse == verse)
        .collect();
    if let Some((_, carried, source)) = carried.iter().find(|(number, _, _)| *number == verse) {
        match carried {
            Carried::Held => {
                let to = match sung.first() {
                    Some(first) => start(first) - style.separation,
                    None => right,
                };
                if to > music_left {
                    marks.on(*source).push(LineMark {
                        role: MarkRole::Lyric,
                        from: Point::new(music_left, baseline),
                        to: Point::new(to, baseline),
                        thickness: metrics.repeat_ending_line,
                    });
                    covers(music_left, to);
                }
            }
            // The other half of the hyphen the previous system drew, for
            // the houses that write it at both ends of the break.
            Carried::Broken if style.broken_word == BrokenWordHyphen::BothEnds => {
                // Tight against the syllable rather than centred in what
                // room is left: the first syllable of a system stands over
                // the first notehead, and there is rarely any.
                if let Some(first) = sung.first() {
                    let at = start(first) - style.separation * 0.5;
                    marks.on(*source).push(TextMark {
                        role: MarkRole::Lyric,
                        content: "-".into(),
                        position: Point::new(at, baseline),
                        size: style.size,
                        align: TextAlign::End,
                        style: FontStyle::REGULAR,
                        family: family.map(str::to_owned),
                    });
                    covers(at - hyphen, at);
                }
            }
            Carried::Broken => {}
        }
    }
    for (index, anchor) in sung.iter().enumerate() {
        let width = width_of(anchor);
        let left = start(anchor);
        let end = left + width;
        let mut marks = marks.on(anchor.source);
        marks.push(TextMark {
            role: MarkRole::Lyric,
            content: anchor.text.clone(),
            position: Point::new(left, baseline),
            size: style.size,
            align: TextAlign::Start,
            style: FontStyle::REGULAR,
            family: family.map(str::to_owned),
        });
        covers(left, end);

        // A hyphen joins this syllable to the next of the same word; a
        // line runs from a held one to wherever the next word begins, or
        // to the edge of the system when there is no next word here.
        let next = sung.get(index + 1);
        let runs_on = matches!(anchor.syllabic, Syllabic::Begin | Syllabic::Middle);
        if runs_on {
            // A word split by a system break is hyphenated on the system
            // that holds its first half. Whether the next line opens with
            // one too is `LyricStyle::broken_word`, and it is drawn from
            // there rather than from here, since this system has already
            // ended by then.
            let (from, to) = match next {
                Some(next) => (end, start(next)),
                None => (end, right),
            };
            if to - from > hyphen_width(metrics, options) {
                marks.push(TextMark {
                    role: MarkRole::Lyric,
                    content: "-".into(),
                    position: Point::new(0.5 * (from + to), baseline),
                    size: style.size,
                    align: TextAlign::Center,
                    style: FontStyle::REGULAR,
                    family: family.map(str::to_owned),
                });
                covers(
                    0.5 * (from + to) - hyphen * 0.5,
                    0.5 * (from + to) + hyphen * 0.5,
                );
            }
        } else if anchor.extend {
            let from = end + style.separation;
            let to = match next {
                Some(next) => start(next) - style.separation,
                None => right,
            };
            if to > from {
                marks.push(LineMark {
                    role: MarkRole::Lyric,
                    from: Point::new(from, baseline),
                    to: Point::new(to, baseline),
                    thickness: metrics.repeat_ending_line,
                });
                covers(from, to);
            }
        }
    }
}

/// Draws the first- and second-time brackets over a system.
///
/// An ending belongs to the score rather than to any one staff, so it is
/// written over the topmost one and clear of everything already there — which
/// includes the measure numbers, since the two would otherwise be written at
/// the same place above the same barline.
#[allow(clippy::too_many_arguments)]
fn emit_endings(
    system: &mut SystemLayout,
    metrics: &Metrics,
    score: &Score,
    staves: &[StaffKey],
    options: &EngraveOptions,
    plans: &[MeasurePlan],
    edges: &[f32],
    top: f32,
) {
    let Some(key) = staves.first().copied() else {
        return;
    };
    let baseline = {
        let Some(staff) = system.staves.first() else {
            return;
        };
        let mut ceiling = staff_ink(staff, metrics, staff.top).0;
        if options.measure_numbers.show != MeasureNumbers::None {
            let style = options.measure_numbers;
            ceiling = ceiling.min(top - style.gap - style.size);
        }
        // The bracket hangs its numbers and its hooks below its own line, so
        // it is that depth, not the line, that has to clear what is under it.
        ceiling - ENDING_GAP - (ENDING_TEXT_GAP + ENDING_SIZE).max(ENDING_HOOK)
    };

    // An ending open where the system begins carries on from the one before,
    // so it is reopened without its numbers and without the hook that would
    // say it starts here.
    // Past the clef and key the system reprints, not at the staff's own left
    // edge, which would run the bracket over them.
    let mut open: Option<(f32, Option<Vec<u8>>, Id)> = plans.first().and_then(|plan| {
        let opened = reopens_ending(score, key, plan.index)?;
        Some((system.left + plan.prefix_at_system_start, None, opened))
    });

    for (index, plan) in plans.iter().enumerate() {
        let Some(measure) = measure_of(score, key, plan.index) else {
            continue;
        };
        if let Some(numbers) = &measure.ending_start {
            open = Some((edges[index], Some(numbers.clone()), measure.id));
        }
        if let Some(stop) = measure.ending_stop
            && let Some((from, numbers, opened)) = open.take()
        {
            push_ending(
                &mut Marks::of(&mut system.marks, Source::new(opened)),
                metrics,
                from,
                edges[index + 1],
                baseline,
                numbers,
                match stop {
                    EndingStop::Hooked => true,
                    EndingStop::Open => options.endings.left_open == LeftOpenEnding::Hooked,
                },
            );
        }
    }
    // Still open where the system ends: it carries on onto the next one.
    if let Some((from, numbers, opened)) = open {
        let right = system.right;
        push_ending(
            &mut Marks::of(&mut system.marks, Source::new(opened)),
            metrics,
            from,
            right,
            baseline,
            numbers,
            // Open because the system broke, not because the music ended, so
            // no habit puts a hook here.
            false,
        );
    }
}

/// The measure that opened an ending still running where `index` begins, if
/// one is.
///
/// The id is what the bracket drawn on this system is named by: an ending is
/// one mark over a run of measures, and the run's first measure is what a
/// click on any part of it should reach.
fn reopens_ending(score: &Score, key: StaffKey, index: usize) -> Option<Id> {
    (0..index).rev().find_map(|earlier| {
        let measure = measure_of(score, key, earlier)?;
        if measure.ending_stop.is_some() {
            return None;
        }
        measure.ending_start.is_some().then_some(measure.id)
    })
}

fn push_ending(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    from: f32,
    to: f32,
    baseline: f32,
    numbers: Option<Vec<u8>>,
    hooked: bool,
) {
    let push = |marks: &mut Marks<'_>, a: Point, b: Point| {
        marks.push(LineMark {
            role: MarkRole::Ending,
            from: a,
            to: b,
            thickness: metrics.repeat_ending_line,
        });
    };
    push(marks, Point::new(from, baseline), Point::new(to, baseline));
    // The bracket turns down where the ending begins, and where it closes only
    // if the source says the bar is closed off rather than simply left.
    if let Some(numbers) = &numbers {
        push(
            marks,
            Point::new(from, baseline),
            Point::new(from, baseline + ENDING_HOOK),
        );
        let content = numbers
            .iter()
            .map(u8::to_string)
            .collect::<Vec<String>>()
            .join(", ");
        marks.push(TextMark {
            role: MarkRole::Ending,
            content: format!("{content}."),
            position: Point::new(
                from + ENDING_TEXT_GAP,
                baseline + ENDING_TEXT_GAP + ENDING_SIZE,
            ),
            size: ENDING_SIZE,
            align: TextAlign::Start,
            style: FontStyle::REGULAR,
            family: None,
        });
    }
    if hooked {
        push(
            marks,
            Point::new(to, baseline),
            Point::new(to, baseline + ENDING_HOOK),
        );
    }
}

/// Draws what joins a system's staves together: the brace over each part's
/// staves and the barline down the system's left edge.
fn emit_system_furniture(
    system: &mut SystemLayout,
    metrics: &Metrics,
    score: &Score,
    staves: &[StaffKey],
    unfiltered: &[StaffKey],
    offsets: &[f32],
    top: f32,
) {
    if staves.len() < 2 {
        return;
    }
    let bottom = top + offsets.last().copied().unwrap_or(0.0) + STAFF_SPAN;
    let left = system.left;
    // The one mark with nothing in the score to name: it is drawn because a
    // system has more than one staff, and a system is a fact about the page.
    Marks::new(&mut system.marks).push(LineMark {
        role: MarkRole::Barline,
        from: Point::new(left + metrics.thin_barline * 0.5, top),
        to: Point::new(left + metrics.thin_barline * 0.5, bottom),
        thickness: metrics.thin_barline,
    });

    for piece in plan_furniture(score, staves, unfiltered, offsets, metrics).0 {
        let (piece_top, piece_bottom) = (top + piece.top, top + piece.bottom);
        let marks = &mut Marks::of(&mut system.marks, piece.source);
        match piece.symbol {
            GroupSymbol::Brace => {
                emit_brace(marks, metrics, left, piece.depth, piece_top, piece_bottom)
            }
            GroupSymbol::Bracket => {
                emit_bracket(marks, metrics, left, piece.depth, piece_top, piece_bottom)
            }
            // A thin line has no tips and stands on its own width alone.
            GroupSymbol::Line | GroupSymbol::None => {
                emit_group_line(marks, metrics, left, piece.depth, piece_top, piece_bottom)
            }
        }
    }
}

/// One group symbol standing beside a system.
struct FurniturePiece {
    /// The group the symbol stands for, or the part whose own staves a brace
    /// joins.
    source: Source,
    symbol: GroupSymbol,
    /// Top and bottom of the span it covers, measured from the system's own
    /// first staff line.
    top: f32,
    bottom: f32,
    /// How far out from the system's left edge it stands.
    depth: f32,
}

/// Where every group symbol beside a system goes, and how far the furniture
/// reaches to the left of each staff.
///
/// Worked out before anything is drawn, because the room a system needs on its
/// left depends on it: a part name is written outside whatever the groups take,
/// and the first system is indented to make room for both.
fn plan_furniture(
    score: &Score,
    staves: &[StaffKey],
    unfiltered: &[StaffKey],
    offsets: &[f32],
    metrics: &Metrics,
) -> (Vec<FurniturePiece>, Vec<f32>) {
    let mut pieces = Vec::new();
    if staves.len() < 2 {
        return (pieces, vec![0.0; staves.len()]);
    }

    // Group symbols stack leftwards from the staves: what a part carries sits
    // closest, and every family clears whatever it encloses. How far the ink
    // already reaches is tracked per staff, so two families side by side line
    // up with each other instead of stepping further out one after the next.
    let mut reach = vec![0.0f32; staves.len()];

    let mut index = 0;
    while index < staves.len() {
        let part = staves[index].part;
        let mut last = index;
        while last + 1 < staves.len() && staves[last + 1].part == part {
            last += 1;
        }
        if last > index {
            let (brace_top, brace_bottom) = (offsets[index], offsets[last] + STAFF_SPAN);
            pieces.push(FurniturePiece {
                source: Source::new(score.parts[part].id),
                symbol: GroupSymbol::Brace,
                top: brace_top,
                bottom: brace_bottom,
                depth: 0.0,
            });
            let width = BRACE_GAP + brace_width(metrics, brace_bottom - brace_top);
            reach[index..=last].fill(width);
        }
        index = last + 1;
    }

    // Groups are placed a nesting level at a time, innermost first, and every
    // group of one level shares a column: a score lines its family brackets up
    // with one another and puts the sub-groups inside them, rather than letting
    // each bracket sit wherever the one below it happened to end.
    let drawn: Vec<(&PartGroup, usize, usize)> = score
        .groups
        .iter()
        .filter(|group| group.symbol != GroupSymbol::None)
        .filter_map(|group| {
            let first = staves.iter().position(|key| group.contains(key.part))?;
            let last = staves.iter().rposition(|key| group.contains(key.part))?;
            Some((group, first, last))
        })
        .filter(|(group, first, last)| {
            // A bracket or line left with one visible staff says nothing a
            // barline alone does not, once it spanned more than one staff in
            // the whole score; a brace over one staff still says "these
            // belong together" (what Finale draws), so it stays.
            group.symbol == GroupSymbol::Brace
                || first != last
                || unfiltered
                    .iter()
                    .filter(|key| group.contains(key.part))
                    .count()
                    <= 1
        })
        .collect();

    let levels: Vec<usize> = (0..drawn.len()).map(|at| nesting(&drawn, at)).collect();
    for level in (0..=levels.iter().copied().max().unwrap_or(0)).rev() {
        let at_level: Vec<&(&PartGroup, usize, usize)> = drawn
            .iter()
            .zip(&levels)
            .filter(|(_, held)| **held == level)
            .map(|(item, _)| item)
            .collect();
        let depth = at_level
            .iter()
            .flat_map(|(_, first, last)| reach[*first..=*last].iter().copied())
            .fold(0.0f32, f32::max)
            + GROUP_GAP;
        for (group, first, last) in at_level {
            let group_top = offsets[*first];
            let group_bottom = offsets[*last] + STAFF_SPAN;
            let width = match group.symbol {
                GroupSymbol::Brace => BRACE_GAP + brace_width(metrics, group_bottom - group_top),
                GroupSymbol::Bracket => metrics.bracket,
                GroupSymbol::Line | GroupSymbol::None => metrics.sub_bracket,
            };
            pieces.push(FurniturePiece {
                source: Source::new(group.id),
                symbol: group.symbol,
                top: group_top,
                bottom: group_bottom,
                depth,
            });
            reach[*first..=*last].fill(depth + width);
        }
    }
    (pieces, reach)
}

/// How many drawn groups enclose the one at `at`.
///
/// Two groups over the identical run of parts — a bracket and a barline-only
/// group, which an exporter does write separately — enclose each other by
/// range alone, so the tie is broken by the order the score declares them in:
/// the one written first is the outer one, which is how a source that nests
/// them says so.
fn nesting(drawn: &[(&PartGroup, usize, usize)], at: usize) -> usize {
    let (group, _, _) = drawn[at];
    drawn
        .iter()
        .enumerate()
        .filter(|(index, (other, _, _))| {
            other.first <= group.first
                && group.end <= other.end
                && (other.len() > group.len() || (other.len() == group.len() && *index < at))
        })
        .count()
}

/// How wide a brace scaled to `height` comes out.
fn brace_width(metrics: &Metrics, height: f32) -> f32 {
    match metrics.font().bbox("brace") {
        Some(bbox) => bbox.ne[0] * height / BRACE_DESIGN_HEIGHT,
        None => 0.0,
    }
}

/// The square bracket a full score puts around a family of instruments.
///
/// The tips are glyphs and the span between them a thick line, because a
/// bracket has to reach any height without its tips growing with it — which is
/// exactly how it differs from a brace.
fn emit_bracket(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    left: f32,
    depth: f32,
    top: f32,
    bottom: f32,
) {
    let x = left - depth - metrics.bracket * 0.5;
    marks.push(LineMark {
        role: MarkRole::Bracket,
        from: Point::new(x, top),
        to: Point::new(x, bottom),
        thickness: metrics.bracket,
    });
    let tip = x - metrics.bracket * 0.5;
    for (glyph, y) in [("bracketTop", top), ("bracketBottom", bottom)] {
        marks.push(GlyphMark {
            role: MarkRole::Bracket,
            glyph,
            position: Point::new(tip, y),
            scale: 1.0,
            rotation: 0,
        });
    }
}

/// The plain line a score draws beside a group inside a bracket.
fn emit_group_line(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    left: f32,
    depth: f32,
    top: f32,
    bottom: f32,
) {
    let x = left - depth - metrics.sub_bracket * 0.5;
    marks.push(LineMark {
        role: MarkRole::Bracket,
        from: Point::new(x, top),
        to: Point::new(x, bottom),
        thickness: metrics.sub_bracket,
    });
}

/// One staff high, which is the height a brace is drawn at before scaling.
const BRACE_DESIGN_HEIGHT: f32 = 4.0;

/// Numbers the measures of a system.
///
/// The numbers sit above the topmost staff, on the system rather than on a
/// staff, because they belong to the score as a whole and not to any one part.
/// The very first measure of a score goes unnumbered: a reader knows where a
/// piece starts, and the number would only crowd the title.
fn emit_measure_numbers(
    system: &mut SystemLayout,
    score: &Score,
    staves: &[StaffKey],
    options: &EngraveOptions,
    plans: &[MeasurePlan],
    edges: &[f32],
    top: f32,
) {
    let style = options.measure_numbers;
    if style.show == MeasureNumbers::None {
        return;
    }
    let mut marks = Marks::new(&mut system.marks);
    for (index, plan) in plans.iter().enumerate() {
        let wanted = index == 0
            || match style.show {
                MeasureNumbers::Every(step) => step > 0 && plan.number.is_multiple_of(step),
                _ => false,
            };
        if !wanted || plan.index == 0 {
            continue;
        }
        // The number opening a system is set over the clef that system
        // reprints, and high enough to clear it — which is what keeps a number
        // of any width off the music, since it never grows downwards.
        let x = edges[index] + if index == 0 { style.indent } else { 0.0 };
        // `plan.id` is the topmost staff of the whole score, which a system
        // may have left out; the mark instead belongs to whatever measure is
        // actually drawn at this system's own first staff, so a click on the
        // number resolves to a measure this system shows.
        let owner = staves
            .first()
            .and_then(|key| measure_of(score, *key, plan.index))
            .map_or(plan.id, |measure| measure.id);
        marks.on(Source::new(owner)).push(TextMark {
            role: MarkRole::MeasureNumber,
            content: plan.number.to_string(),
            position: Point::new(x, top - style.gap),
            size: style.size,
            align: TextAlign::Start,
            style: FontStyle::REGULAR,
            family: None,
        });
    }
}

/// Places a brace spanning `top` to `bottom`, `depth` staff spaces further out
/// from the staves than the symbols it encloses.
///
/// The glyph is drawn one staff high and scaled to the span, which is how SMuFL
/// intends it to be used: a brace is a shape, not a fixed-size symbol.
fn emit_brace(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    left: f32,
    depth: f32,
    top: f32,
    bottom: f32,
) {
    let Some(bbox) = metrics.font().bbox("brace") else {
        return;
    };
    let scale = (bottom - top) / BRACE_DESIGN_HEIGHT;
    let width = bbox.ne[0] * scale;
    let x = left - depth - BRACE_GAP - width;
    marks.push(GlyphMark {
        role: MarkRole::Brace,
        glyph: "brace",
        // The glyph grows upwards from its origin, so it hangs from the bottom.
        position: Point::new(x, bottom),
        scale,
        rotation: 0,
    });
}

/// Which curves begin and end at each thing a score names.
///
/// A spanner names its two ends, but a chord being drawn has to ask the
/// opposite question: which curves touch me? Walking every spanner per note
/// would be quadratic, so the question is turned round once per system.
#[derive(Debug, Default)]
struct Ends {
    at: HashMap<Id, Vec<CurveEnd>>,
    /// Spanner id to whether it was named in reverse, for the octave lines
    /// [`octave_displacements`] accepted. An octave line's own entry in `at`
    /// carries a `starts` flag that only reflects which end the source named
    /// first, not which one sounds first, so [`Ends::touching_octave`] flips it
    /// for a reversed line; a line with no entry here is one
    /// `octave_displacements` rejected, and is not anchored at all.
    octave_reversed: HashMap<Id, bool>,
    /// Spanner id to whether a trill line is drawn above the staff, for
    /// every [`SpannerKind::TrillLine`] [`trill_spans`] accepted. A line
    /// with no entry here is one it rejected — crossing staves or parts, or
    /// naming an event [`event_position`] cannot place — and is not
    /// anchored: [`Ends::touching_trill`] filters on membership in this map,
    /// as `octave_reversed` filters `touching_octave`'s. Built from
    /// `trill_spans` rather than re-deriving each line's side here, so a
    /// line's validity (decided by `trill_spans`) and its side cannot
    /// disagree.
    trill_above: HashMap<Id, bool>,
    /// Spanner id to whether a trill line was named in reverse, for the
    /// same lines `trill_above` covers. See `octave_reversed`:
    /// [`Ends::touching_trill`] flips the raw `starts` flag for a reversed
    /// line so it still opens at the chord that sounds first, not the one
    /// the source named `from`.
    trill_reversed: HashMap<Id, bool>,
}

/// One curve touching one thing: which curve, what it draws, the side the
/// source asked for, and whether this is the end it starts at.
type CurveEnd = (Id, SpannerKind, Option<Placement>, bool);

impl Ends {
    fn of(score: &Score, octave_spans: &[OctaveSpan], trill_spans: &[TrillSpan]) -> Self {
        let mut at: HashMap<Id, Vec<_>> = HashMap::new();
        for part in &score.parts {
            for spanner in &part.spanners {
                let mark = |starts| (spanner.id, spanner.kind, spanner.placement, starts);
                at.entry(spanner.from).or_default().push(mark(true));
                at.entry(spanner.to).or_default().push(mark(false));
            }
        }
        let octave_reversed = octave_spans
            .iter()
            .map(|span| (span.spanner, span.reversed))
            .collect();
        let trill_above = trill_spans
            .iter()
            .map(|span| (span.spanner, span.above))
            .collect();
        let trill_reversed = trill_spans
            .iter()
            .map(|span| (span.spanner, span.reversed))
            .collect();
        Self {
            at,
            octave_reversed,
            trill_above,
            trill_reversed,
        }
    }

    fn touching(
        &self,
        id: Id,
        kind: SpannerKind,
    ) -> impl Iterator<Item = (Id, Option<Placement>, bool)> {
        self.at
            .get(&id)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter(move |(_, of, ..)| *of == kind)
            .map(|(spanner, _, placement, starts)| (*spanner, *placement, *starts))
    }

    /// Every valid octave line touching `id`: its spanner id, how many
    /// octaves it displaces, and whether `id` is its ordered start.
    ///
    /// Separate from [`Ends::touching`] because an octave line's `kind` carries
    /// its own `octaves`, so two lines that displace by different amounts
    /// would not compare equal and a caller cannot know the count to filter
    /// by in advance. A line `octave_displacements` rejected — crossing
    /// staves, ending on a rest, `octaves == 0` — has no entry in
    /// `octave_reversed` and is filtered out here rather than anchored. The
    /// raw `starts` flag is flipped for a line named in reverse, so it still
    /// opens its sign at the chord that sounds first; flipping rather than
    /// comparing chord ids keeps a line on a single chord, whose two ends are
    /// the same id, one start and one stop.
    fn touching_octave(&self, id: Id) -> impl Iterator<Item = (Id, i8, bool)> + '_ {
        self.at
            .get(&id)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(move |(spanner, of, _, starts)| {
                let SpannerKind::OctaveLine { octaves } = of else {
                    return None;
                };
                let reversed = *self.octave_reversed.get(spanner)?;
                Some((*spanner, *octaves, *starts != reversed))
            })
    }

    /// Every valid trill line touching `id`: its spanner id, which side it
    /// draws on, and whether `id` is its ordered start.
    ///
    /// Mirrors [`Ends::touching_octave`]: a line `trill_spans` rejected has
    /// no entry in `trill_above`/`trill_reversed` and is filtered out here
    /// rather than anchored, and the raw `starts` flag is flipped for a
    /// line named in reverse (`spanner.from` the later of the two chords),
    /// so it still opens at the chord that sounds first rather than the one
    /// the source named `from`.
    fn touching_trill(&self, id: Id) -> impl Iterator<Item = (Id, bool, bool)> + '_ {
        self.at
            .get(&id)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(move |(spanner, of, _, starts)| {
                if *of != SpannerKind::TrillLine {
                    return None;
                }
                let above = *self.trill_above.get(spanner)?;
                let reversed = *self.trill_reversed.get(spanner)?;
                Some((*spanner, above, *starts != reversed))
            })
    }
}

/// What every measure of one staff shares.
struct StaffContext<'a> {
    score: &'a Score,
    /// The curves touching this score's events, turned round once per system.
    ends: &'a Ends,
    key: StaffKey,
    /// Every staff of the system, so a chord shifted onto another one of the
    /// same part can be found.
    staves: &'a [StaffKey],
    attributes: &'a [Vec<StaffAttributes>],
    /// How many octaves an octave line displaces each chord it covers.
    octaves: &'a HashMap<Id, i8>,
    staff_index: usize,
    staff_top: f32,
    /// Top of every staff of the system, by `staves` index, so a shifted
    /// chord reads the top it is actually drawn against.
    staff_tops: &'a [f32],
    /// Where this staff's barlines stop, which reaches the next staff when the
    /// two belong to one part.
    barline_bottom: f32,
    options: &'a EngraveOptions,
}

#[allow(clippy::too_many_arguments)]
fn emit_measure(
    context: &StaffContext,
    metrics: &Metrics,
    plan: &MeasurePlan,
    slot: usize,
    left: f32,
    right: f32,
    at_system_start: bool,
    at_system_end: bool,
    stretch: f32,
    spans: &mut Spans,
) -> MeasureLayout {
    let StaffContext {
        score,
        key,
        staves,
        staff_index,
        staff_top,
        options,
        ..
    } = *context;

    let mut layout = MeasureLayout {
        number: plan.number,
        left,
        right,
        columns: Vec::new(),
        length: Beats::default(),
        marks: Vec::new(),
    };

    let score_index = plan.index;
    let Some(attributes) = context.attributes[staff_index].get(score_index) else {
        return layout;
    };
    // A part shorter than the score still gets a barline and a staff prefix
    // drawn against it, and there is no measure there to name them.
    let furniture = Source::new(
        measure_of(score, key, score_index)
            .map_or_else(|| staff_id(score, key), |measure| measure.id),
    );

    // A repeat that does not open a system stands at the measure's own edge.
    // One that does waits for the clef and key, since they say how the music is
    // read and the sign only says where reading it begins again.
    let opening = left_barline_form(score, key, score_index, at_system_start);
    let at_edge = !at_system_start;
    let mut x = left + MEASURE_START_PADDING;
    if let Some(form) = opening.filter(|_| at_edge) {
        emit_barline(
            &mut Marks::of(&mut layout.marks, furniture),
            metrics,
            form,
            left,
            TextAlign::Start,
            (staff_top, context.barline_bottom),
        );
        x += barline_width(metrics, form);
    }
    if at_system_start {
        let glyph = attributes.clef.shape.glyph_name();
        let line_position = (i32::from(attributes.clef.line) - 1) * 2;
        Marks::of(&mut layout.marks, furniture).push(GlyphMark {
            role: MarkRole::Clef,
            glyph,
            position: Point::new(x, staff_top + staffpos::offset(line_position)),
            scale: 1.0,
            rotation: 0,
        });
        x += metrics.width(glyph) + clef_gap(metrics, attributes, at_system_start);
    }
    if attributes.key_changed {
        // Naturals for whatever the old signature had and the new one does not,
        // written in front of it.
        let glyph = Accidental::Natural.glyph_name();
        let cancelled =
            key::cancellations(&attributes.clef, &attributes.previous_key, &attributes.key);
        for position in &cancelled {
            Marks::of(&mut layout.marks, furniture).push(GlyphMark {
                role: MarkRole::KeySignature,
                glyph,
                position: Point::new(x, staff_top + staffpos::offset(*position)),
                scale: 1.0,
                rotation: 0,
            });
            x += metrics.width(glyph) + 0.1;
        }
        if !cancelled.is_empty() {
            x += KEY_CANCEL_GAP;
        }
    }
    if (at_system_start && !attributes.key.is_open()) || attributes.key_changed {
        for (position, accidental) in key::signature(&attributes.clef, &attributes.key) {
            let glyph = accidental.glyph_name();
            Marks::of(&mut layout.marks, furniture).push(GlyphMark {
                role: MarkRole::KeySignature,
                glyph,
                position: Point::new(x, staff_top + staffpos::offset(position)),
                scale: 1.0,
                rotation: 0,
            });
            x += metrics.width(glyph) + 0.1;
        }
        if key_block_drawn(metrics, attributes) {
            x += PREFIX_END_GAP;
        }
    }
    // Nothing is drawn for *senza misura*: the absence of a signature is how
    // it is written.
    if attributes.time_changed && attributes.time.is_printed() {
        emit_time_signature(
            &mut Marks::of(&mut layout.marks, furniture),
            metrics,
            &attributes.time,
            x,
            staff_top,
        );
        x += time_width(metrics, &attributes.time) + PREFIX_END_GAP;
    }

    if let Some(form) = opening.filter(|_| !at_edge) {
        emit_barline(
            &mut Marks::of(&mut layout.marks, furniture),
            metrics,
            form,
            x,
            TextAlign::Start,
            (staff_top, context.barline_bottom),
        );
    }

    let (offsets, _) = column_positions(plan, &options.spacing, stretch);
    // The widest prefix among this system's staves, not this staff's own: two
    // staves whose clef, key or time glyphs differ in width (e.g. `gClef` vs.
    // `fClef`) otherwise start their music at different x, and notes that
    // sound together drift out of vertical alignment. The narrower staff's
    // own clef, key and time glyphs stay where `x` put them above; only the
    // gap before the music grows.
    let widest_reach = context
        .staves
        .iter()
        .enumerate()
        .map(|(index, _)| {
            context.attributes[index]
                .get(score_index)
                .map_or(0.0, |attributes| {
                    own_prefix_reach(metrics, attributes, at_system_start)
                })
        })
        .fold(0.0f32, f32::max);
    let barline_extra = opening.map_or(0.0, |form| barline_width(metrics, form));
    let content_start = left
        + MEASURE_START_PADDING
        + if at_edge { barline_extra } else { 0.0 }
        + widest_reach
        + if at_edge {
            0.0
        } else {
            barline_extra
                + if opening.is_some() {
                    MEASURE_START_PADDING
                } else {
                    0.0
                }
        };
    // Where every moment of the measure ended up, which nothing drawn on the
    // page records and which is the only way back from a point to a beat.
    layout.length = attributes.time.measure_length();
    layout.columns = plan
        .columns
        .iter()
        .zip(&offsets)
        .map(|(column, offset)| layout::Column {
            onset: column.onset,
            x: content_start + offset,
        })
        .collect();
    // Worked out once and shared with `columns_layout` below, rather than
    // read twice, since the barline drawn at the measure's own end is this
    // same form.
    let closing_barline =
        right_barline_form(score, key, score_index + plan.span - 1, at_system_end);
    // Where the music ends: the room kept for the next measure's clef (see
    // `end_clef_reserve`) is past it, so notes, rests and the marks anchored
    // to the barline behave as they would without the clef. A measure that
    // ends its system keeps none, since the next one opens with its own clef.
    let music_right = right - if at_system_end { 0.0 } else { plan.end_clef };
    let columns_layout = ColumnLayout {
        columns: &plan.columns,
        offsets: &offsets,
        content_start,
        right: music_right,
        // A measure written without a metre, or fuller than it, runs past the
        // metre's length: its closing column is where the music really ends.
        length: plan
            .columns
            .last()
            .map_or(layout.length, |column| column.onset.max(layout.length)),
        barline_left: music_right - barline_width(metrics, closing_barline),
    };

    if plan.span > 1 {
        emit_multi_measure_rest(
            &mut Marks::of(&mut layout.marks, furniture),
            metrics,
            &options.rests,
            plan.span,
            content_start,
            music_right - MEASURE_START_PADDING,
            staff_top,
        );
    } else if let Some(measure) = measure_of(score, key, score_index) {
        let displaced = voice_displacements(measure, &attributes.time);
        // Built over the whole system's staves, so a chord shifted onto
        // another one of the same part reads that staff's clef and top.
        let reading_context = ReadingContext {
            staves,
            attributes: context.attributes,
            staff_index,
            index: score_index,
            staff_tops: context.staff_tops,
            octaves: context.octaves,
        };
        let readings = event_readings(&reading_context, measure);
        let accidentals = accidental_stacks(measure, metrics, &attributes.time, &readings);

        // Every voice is placed before any is drawn: a chord that steps aside
        // for another voice has to do so before its beam is planned, or the
        // beam would be left behind by the stem it belongs to.
        // The clef of a mid-measure change is drawn against the column
        // position, before voice displacement is added to it, so that column
        // is kept alongside the position the note is actually drawn at.
        let (placements, column_positions): (Vec<Vec<f32>>, Vec<Vec<f32>>) = measure
            .voices
            .iter()
            .enumerate()
            .map(|(voice_index, voice)| {
                let mut positions = Vec::with_capacity(voice.events.len());
                let mut column_xs = Vec::with_capacity(voice.events.len());
                let mut onset = Beats::from_integer(0);
                for (event_index, event) in voice.events.iter().enumerate() {
                    let column = plan.columns.iter().position(|column| column.onset == onset);
                    let column_x = match column {
                        Some(index) => content_start + offsets[index],
                        None => content_start,
                    };
                    let mut x = column_x;
                    if let Event::Chord(chord) = event
                        && displaced[voice_index][event_index]
                    {
                        x += voice_displacement(metrics, chord);
                    }
                    positions.push(x);
                    column_xs.push(column_x);
                    onset += event.whole_notes(&attributes.time);
                }
                (positions, column_xs)
            })
            .unzip();

        for (voice_index, voice) in measure.voices.iter().enumerate() {
            let positions = &placements[voice_index];
            let (rank, voice_count) = voice_slot(measure, voice_index);

            // Beams have to be resolved before any stem is drawn, because a
            // beamed stem ends at the beam rather than at its own length.
            let groups = beam::groups(voice, &attributes.time);
            let beams = BeamContext {
                voice,
                positions,
                readings: &readings[voice_index],
                staff_top,
                voice_index: rank,
                voice_count,
            };
            let mut tips = plan_beams(metrics, &beams, &groups);
            // A tremolo pair is never beamed (see `drawn_tremolo_pair`), so
            // this can only add entries, not override a real beam's.
            for (index, tip) in tremolo_pair_tips(metrics, &beams) {
                tips.entry(index).or_insert(tip);
            }

            let mut onset = Beats::from_integer(0);
            for (index, event) in voice.events.iter().enumerate() {
                if let Some(clef) = event.clef_change() {
                    // Left of every voice's accidentals and graces at this
                    // onset, not only this event's own (see `onset_ink_lead`),
                    // since an accidental between the clef and its note would
                    // read as belonging to the old clef whichever voice it
                    // sounds in.
                    let staff_ink =
                        onset_ink_lead(metrics, measure, &attributes.time, &accidentals, onset);
                    let lead = staff_ink + clef_change_lead(metrics, &clef);
                    let line_position = (i32::from(clef.line) - 1) * 2;
                    Marks::of(&mut layout.marks, Source::new(event.id())).push(GlyphMark {
                        role: MarkRole::Clef,
                        glyph: clef.shape.change_glyph_name(),
                        position: Point::new(
                            column_positions[voice_index][index] - lead,
                            staff_top + staffpos::offset(line_position),
                        ),
                        scale: clef_change_scale(clef.shape),
                        rotation: 0,
                    });
                }
                match event {
                    Event::Chord(chord) => {
                        // A shifted chord's marks land here, on its own
                        // voice's staff, like any other chord's; `emit_system`
                        // moves them to the target staff once every staff of
                        // the system has been emitted.
                        //
                        // A grace written on another staff than its chord's
                        // drawn one moves on its own, so the chord's entry
                        // leaves its marks alone: moved twice, they would be
                        // carried off the home staff before the grace's entry
                        // looks for them there.
                        let mut chord_ids = event.ids();
                        for grace in &chord.graces {
                            let Some(target) = grace_target(
                                staves,
                                staff_index,
                                chord.staff_shift,
                                grace.staff_shift,
                            ) else {
                                continue;
                            };
                            let ids: Vec<Id> = std::iter::once(grace.id)
                                .chain(grace.notes.iter().map(|note| note.id))
                                .collect();
                            chord_ids.retain(|id| !ids.contains(id));
                            if target != staff_index {
                                spans.shifted.push(Shifted {
                                    chord: chord.id,
                                    ids,
                                    target,
                                    slot,
                                });
                            }
                        }
                        if let Some(target) = shift_target(staves, staff_index, chord.staff_shift) {
                            spans.shifted.push(Shifted {
                                chord: chord.id,
                                ids: chord_ids,
                                target,
                                slot,
                            });
                        }
                        let graces = grace_readings(
                            &reading_context,
                            chord,
                            readings[voice_index][index],
                            onset,
                        );
                        // A hidden chord draws nothing: its marks are built
                        // and thrown away rather than pushed into the layout,
                        // while `curves` stays the real collector, so ties,
                        // slurs and trill/octave lines anchored on it are
                        // still drawn to its position, as the source asked.
                        let mut scratch = Vec::new();
                        let mut marks = if chord.is_hidden() {
                            Marks::new(&mut scratch)
                        } else {
                            Marks::of(&mut layout.marks, Source::new(chord.id))
                        };
                        emit_chord(
                            &mut marks,
                            metrics,
                            chord,
                            readings[voice_index][index],
                            &ChordPlacement {
                                x: positions[index],
                                displacement: if displaced[voice_index][index] {
                                    voice_displacement(metrics, chord)
                                } else {
                                    0.0
                                },
                                stem: voice_stem(chord.stem, rank, voice_count),
                                voices: voice_count,
                                beam_tip: tips.get(&index).copied(),
                                tremolo_pair: drawn_tremolo_pair(voice, index).is_some(),
                                accidentals: accidentals.of(voice_index, index),
                                accidental_step: accidentals.grid(voice_index, index).1,
                                accidental_inset: accidentals.inset(voice_index, index),
                                onset,
                                next_onset: onset + event.whole_notes(&attributes.time),
                                last_in_measure: index + 1 == voice.events.len(),
                                graces: &graces,
                                columns: &columns_layout,
                            },
                            &mut SpanCollector {
                                staff: context.staff_index,
                                ends: context.ends,
                                spans,
                            },
                        );
                    }
                    Event::Rest(rest) => {
                        let fills = rest_fills_measure(rest, voice, voice_count);
                        collect_directions(
                            &mut SpanCollector {
                                staff: context.staff_index,
                                ends: context.ends,
                                spans,
                            },
                            rest.id,
                            &rest.directions,
                            positions[index],
                            positions[index] + metrics.width(rest_glyph(rest, fills)) * 0.5,
                            event_end_x(
                                &columns_layout,
                                onset + event.whole_notes(&attributes.time),
                                index + 1 == voice.events.len(),
                            ),
                            onset,
                            &columns_layout,
                        );
                        emit_rest(
                            &mut Marks::of(&mut layout.marks, Source::new(rest.id)),
                            metrics,
                            rest,
                            positions[index],
                            staff_top,
                            content_start,
                            music_right,
                            fills,
                            rest_shift(rank, voice_count),
                        );
                    }
                }
                onset += event.whole_notes(&attributes.time);
            }

            // A beam and a tuplet bracket are one mark over several events,
            // and the first of them is what a click on either should reach:
            // the group is reachable from any member, and the first is the one
            // that stays put while the rest are edited.
            for group in &groups {
                let first = voice.events[group.events[0]].id();
                emit_beams(
                    &mut Marks::of(&mut layout.marks, Source::new(first)),
                    metrics,
                    &beams,
                    group,
                );
            }

            for group in tuplet::groups(voice) {
                let first = voice.events[group.events[0]].id();
                // Only a shifted chord under a beam moves its tuplet: the
                // beam's tips follow the chord to the other staff, while an
                // unbeamed group's bracket is set against this staff.
                if group.events.iter().any(|&event| {
                    matches!(&voice.events[event], Event::Chord(chord)
                        if shift_target(staves, staff_index, chord.staff_shift).is_some())
                        && groups.iter().any(|beamed| beamed.events.contains(&event))
                }) {
                    spans.cross_staff_tuplets.push(first);
                }
                if let Some(above) = emit_tuplet(
                    &mut Marks::of(&mut layout.marks, Source::new(first)),
                    metrics,
                    &beams,
                    &group,
                    &tips,
                    &groups,
                ) {
                    spans.tuplet_sides.push((first, above));
                }
            }

            for index in 0..voice.events.len() {
                let Some(partner) = drawn_tremolo_pair(voice, index) else {
                    continue;
                };
                let Event::Chord(first) = &voice.events[index] else {
                    continue;
                };
                let Some(tremolo) = first.tremolo else {
                    continue;
                };
                let mut marks = Marks::of(&mut layout.marks, Source::new(first.id));
                if drawn_value(&first.duration).has_stem() {
                    emit_stemmed_tremolo_pair(
                        &mut marks,
                        metrics,
                        &beams,
                        &tips,
                        tremolo.strokes,
                        index,
                        partner,
                    );
                } else {
                    emit_stemless_tremolo_pair(
                        &mut marks,
                        metrics,
                        &beams,
                        tremolo.strokes,
                        index,
                        partner,
                    );
                }
            }
        }
    }

    // The next measure's clef, drawn at change size against this measure's
    // closing barline. Its source is the measure it opens, which is where the
    // clef is written.
    let next_index = score_index + plan.span;
    if !at_system_end
        && let Some(next) = context.attributes[staff_index]
            .get(next_index)
            .filter(|next| next.clef_changed)
    {
        let (_, ink_right) = clef_change_ink(metrics, &next.clef);
        let owner = measure_of(score, key, next_index).map_or(furniture, |m| Source::new(m.id));
        let line_position = (i32::from(next.clef.line) - 1) * 2;
        Marks::of(&mut layout.marks, owner).push(GlyphMark {
            role: MarkRole::Clef,
            glyph: next.clef.shape.change_glyph_name(),
            position: Point::new(
                right - barline_width(metrics, closing_barline) - END_CLEF_GAP - ink_right,
                staff_top + staffpos::offset(line_position),
            ),
            scale: clef_change_scale(next.clef.shape),
            rotation: 0,
        });
    }

    emit_barline(
        &mut Marks::of(&mut layout.marks, furniture),
        metrics,
        closing_barline,
        right,
        TextAlign::End,
        (staff_top, context.barline_bottom),
    );

    layout
}

/// Draws the bar standing for a run of silent measures, and its count.
///
/// The bar is centred on the middle line and a staff space thick, closed at
/// each end by a serif reaching a space above and below it, which is the shape
/// a reader knows; the count stands over the staff, set in the same digits a
/// time signature uses.
fn emit_multi_measure_rest(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    style: &RestStyle,
    span: usize,
    left: f32,
    right: f32,
    staff_top: f32,
) {
    let middle = staff_top + staffpos::offset(MIDDLE_POSITION);
    let (from, to) = (left, right.max(left + style.h_bar_width));
    marks.push(LineMark {
        role: MarkRole::Rest,
        from: Point::new(from, middle),
        to: Point::new(to, middle),
        thickness: metrics.h_bar,
    });
    for x in [from, to] {
        marks.push(LineMark {
            role: MarkRole::Rest,
            from: Point::new(x, middle - H_BAR_SERIF),
            to: Point::new(x, middle + H_BAR_SERIF),
            thickness: metrics.thick_barline,
        });
    }

    // Digits are drawn from their own centre, so the count is laid out from the
    // middle of the bar outwards rather than from a left edge.
    let digits: Vec<&'static str> = span
        .to_string()
        .bytes()
        .map(|digit| time_digit_glyph(digit - b'0'))
        .collect();
    let width: f32 = digits.iter().map(|glyph| metrics.width(glyph)).sum();
    let mut x = 0.5 * (from + to) - width * 0.5;
    for glyph in digits {
        marks.push(GlyphMark {
            role: MarkRole::Rest,
            glyph,
            position: Point::new(x, staff_top - style.count_size * 0.5 - REST_COUNT_GAP),
            scale: 1.0,
            rotation: 0,
        });
        x += metrics.width(glyph);
    }
}

fn emit_time_signature(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    time: &TimeSignature,
    x: f32,
    staff_top: f32,
) {
    let middle = staff_top + staffpos::offset(MIDDLE_POSITION);
    match time.symbol() {
        TimeSymbol::Common | TimeSymbol::Cut => {
            let glyph = if time.symbol() == TimeSymbol::Cut {
                "timeSigCutCommon"
            } else {
                "timeSigCommon"
            };
            marks.push(GlyphMark {
                role: MarkRole::TimeSignature,
                glyph,
                position: Point::new(x, middle),
                scale: 1.0,
                rotation: 0,
            });
        }
        TimeSymbol::Numeric => {
            let total = time_width(metrics, time);
            // Numerator and denominator each sit centred in one half of the
            // staff, which is where SMuFL's digit origins expect to be.
            let numerator = numerator_width(metrics, time);
            let mut digit_x = x + 0.5 * (total - numerator);
            for (index, group) in time.groups().iter().enumerate() {
                if index > 0 {
                    marks.push(GlyphMark {
                        role: MarkRole::TimeSignature,
                        glyph: TIME_PLUS,
                        position: Point::new(digit_x, staff_top + 1.0),
                        scale: 1.0,
                        rotation: 0,
                    });
                    digit_x += metrics.width(TIME_PLUS);
                }
                for digit in digits(*group) {
                    let glyph = time_digit_glyph(digit);
                    marks.push(GlyphMark {
                        role: MarkRole::TimeSignature,
                        glyph,
                        position: Point::new(digit_x, staff_top + 1.0),
                        scale: 1.0,
                        rotation: 0,
                    });
                    digit_x += metrics.width(glyph);
                }
            }

            let beat_type = time.beat_type();
            let width = digits_width(metrics, beat_type);
            let mut digit_x = x + 0.5 * (total - width);
            for digit in digits(beat_type) {
                let glyph = time_digit_glyph(digit);
                marks.push(GlyphMark {
                    role: MarkRole::TimeSignature,
                    glyph,
                    position: Point::new(digit_x, staff_top + 3.0),
                    scale: 1.0,
                    rotation: 0,
                });
                digit_x += metrics.width(glyph);
            }
        }
    }
}

/// Where a voice stands among the voices of its measure that draw anything,
/// as `(rank, count)`: what decides which way its stems point, which side its
/// rests move to and whether it shares the staff at all.
///
/// A voice made only of hidden chords and unprinted rests puts nothing on
/// the page, so a reader sees the voice beside it as the staff's only one,
/// and that is how it is engraved. The hidden voice itself keeps its place
/// among every voice of the measure, as before: nothing of it is drawn, and
/// a tie or slur anchored on one of its chords still curves as it did.
fn voice_slot(measure: &Measure, voice_index: usize) -> (usize, usize) {
    match measure.voices.get(voice_index) {
        Some(voice) if voice_is_drawn(voice) => (
            measure.voices[..voice_index]
                .iter()
                .filter(|voice| voice_is_drawn(voice))
                .count(),
            drawn_voices(measure),
        ),
        _ => (voice_index, measure.voices.len()),
    }
}

/// How far a voice's rests move off the middle line.
///
/// Two voices sharing a staff would otherwise put their rests in the same
/// place. Each moves towards its own stems, which is also where a reader
/// expects that voice to live.
fn rest_shift(voice_index: usize, voice_count: usize) -> f32 {
    if voice_count < 2 {
        return 0.0;
    }
    if voice_index.is_multiple_of(2) {
        -1.0
    } else {
        1.0
    }
}

/// Resolves an automatic stem direction.
///
/// With more than one voice on a staff the direction is decided by the voice,
/// not by the notes, so that the voices stay readable as separate lines.
fn voice_stem(stem: StemDirection, voice_index: usize, voice_count: usize) -> StemDirection {
    if stem != StemDirection::Automatic || voice_count < 2 {
        return stem;
    }
    if voice_index.is_multiple_of(2) {
        StemDirection::Up
    } else {
        StemDirection::Down
    }
}

/// Where one chord sits, once its voice and its beam have had their say.
#[derive(Debug, Clone, Copy)]
struct ChordPlacement<'a> {
    /// x of the chord's notehead column, after any step aside for another
    /// voice.
    x: f32,
    /// How far that step was. Anything that has to stay clear of the voice the
    /// chord stepped away from measures from the column it left, not from
    /// where it landed.
    displacement: f32,
    stem: StemDirection,
    /// How many voices share the staff, which decides which way a tie or a
    /// slur curves.
    voices: usize,
    /// Set when a beam has already fixed the far end of this chord's stem.
    beam_tip: Option<BeamTip>,
    /// Set when this chord opens a two-chord tremolo pair the engraver draws
    /// as bars between the stems (or heads): its own single-note tremolo
    /// glyph is skipped, since the bars stand for it instead.
    tremolo_pair: bool,
    /// Column of each accidental-bearing note, worked out across every voice
    /// sounding at this moment rather than within the chord alone.
    accidentals: &'a [(usize, usize)],
    /// How far apart those columns stand.
    accidental_step: f32,
    /// How far left of this chord's own noteheads its accidentals start, so
    /// that every voice sounding with it measures from one origin.
    accidental_inset: f32,
    /// This chord's onset within the measure, and the measure's columns —
    /// only read for a direction whose offset carries it off this onset.
    onset: Beats,
    /// Onset of the next event in this chord's voice: where a delayed
    /// ornament or a trill line's stop runs up to, when this chord is not
    /// its voice's last. `onset` plus this chord's own duration, which need
    /// not agree with the measure's written length — a pickup or an
    /// overfull voice does not — so `last_in_measure` below is read instead
    /// of comparing this to `columns.length`.
    next_onset: Beats,
    /// Whether this chord is the last event of its voice in the measure, so
    /// a trill line stopping here runs up to the barline's own ink rather
    /// than to `next_onset`, which names nothing past the voice's end.
    last_in_measure: bool,
    /// How each of the chord's graces is read: its own staff's clef and top
    /// where it is drawn on another staff than the chord, `reading` otherwise.
    graces: &'a [Reading],
    columns: &'a ColumnLayout<'a>,
}

fn emit_chord(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    chord: &Chord,
    reading: Reading,
    placement: &ChordPlacement,
    curves: &mut SpanCollector,
) {
    if chord.notes.is_empty() {
        return;
    }
    let ChordPlacement {
        x,
        displacement,
        stem,
        voices,
        beam_tip,
        tremolo_pair,
        onset,
        graces,
        columns,
        ..
    } = *placement;
    let staff_top = reading.staff_top;
    let glyph = chord_head(metrics, chord);
    let head_width = metrics.width(glyph);

    let positions: Vec<i32> = chord
        .notes
        .iter()
        .map(|note| reading.position(note))
        .collect();
    let highest = *positions.iter().max().unwrap_or(&0);
    let lowest = *positions.iter().min().unwrap_or(&0);

    let stem_up = match beam_tip {
        // A beam settles the direction for its whole group, so a chord inside
        // one cannot choose for itself.
        Some(tip) => tip.stem_up,
        None => chord_stem_up(stem, highest, lowest),
    };

    // With one voice a curve goes on the side away from the stem. With several
    // it goes on the outside of the staff instead, so the two voices' curves
    // do not meet in the middle: the upper voice's stems are forced up, and its
    // curves belong above them.
    let curve_below = if voices >= 2 { !stem_up } else { stem_up };

    // A displaced notehead crosses the stem, sharing its edge with it.
    let displaced = second_displacements(&positions, stem_up);
    let across = if stem_up {
        head_width - metrics.stem
    } else {
        metrics.stem - head_width
    };
    let note_x = |index: usize| if displaced[index] { x + across } else { x };
    let dot_column = positions
        .iter()
        .enumerate()
        .map(|(index, _)| note_x(index) + head_width)
        .fold(x + head_width, f32::max);

    // A delayed ornament sits between the chord and the next onset rather
    // than over it, so its centre is not the notehead's; computed once here
    // (dot_column just settled) for both the stemmed and stemless paths below.
    let delayed_ornament_centre = chord.ornament.and_then(|ornament| {
        ornament.kind.is_delayed().then(|| {
            // The last dot's own right edge, not `dots_width`'s spacing width
            // (which folds in the gap before the first dot).
            let right_edge = dot_column
                + f32::from(chord.duration.dots()) * (metrics.width("augmentationDot") + DOT_GAP);
            let next_x = event_end_x(
                placement.columns,
                placement.next_onset,
                placement.last_in_measure,
            );
            (right_edge + next_x) * 0.5
        })
    });

    let mut ledgers: Vec<i32> = Vec::new();
    for (index, position) in positions.iter().copied().enumerate() {
        let note = &chord.notes[index];
        let y = reading.y(note);
        let head_x = note_x(index);
        // A notehead, its accidental and its dots are the note; the stem, the
        // flag and the ledger lines are the chord's, because one of each is
        // drawn however many notes there are.
        let mut marks = marks.on(Source::new(note.id));
        marks.push(GlyphMark {
            role: MarkRole::Notehead,
            glyph,
            position: Point::new(head_x, y),
            scale: 1.0,
            rotation: 0,
        });
        for (spanner, _, starts) in curves.ends.touching(note.id, SpannerKind::Tie) {
            curves.spans.ties.push(TieAnchor {
                spanner,
                staff: curves.staff,
                left: head_x,
                right: head_x + head_width,
                y,
                below: curve_below,
                starts,
                stops: !starts,
            });
        }
        for ledger in staffpos::ledger_positions(position) {
            if !ledgers.contains(&ledger) {
                ledgers.push(ledger);
            }
        }
        for dot in 0..chord.duration.dots() {
            // A dot never sits on a staff line, so a note on a line pushes its
            // dots into the space above.
            let dot_position = if position % 2 == 0 {
                position + 1
            } else {
                position
            };
            let advance = metrics.width("augmentationDot") + DOT_GAP;
            marks.push(GlyphMark {
                role: MarkRole::AugmentationDot,
                glyph: "augmentationDot",
                position: Point::new(
                    // Every dot of a chord shares one column, clear of the
                    // widest notehead.
                    dot_column + DOT_GAP + f32::from(dot) * advance,
                    staff_top + staffpos::offset(dot_position),
                ),
                scale: 1.0,
                rotation: 0,
            });
        }
    }

    let head = metrics.width(glyph);
    collect_directions(
        curves,
        chord.id,
        &chord.directions,
        x,
        x + head * 0.5,
        event_end_x(columns, placement.next_onset, placement.last_in_measure),
        onset,
        columns,
    );
    for (index, lyric) in chord.lyrics.iter().enumerate() {
        curves.spans.lyrics.push(LyricAnchor {
            source: Source::nth(chord.id, index as u16),
            verse: lyric.number,
            x: x + head * 0.5,
            head,
            align: lyric.align,
            text: lyric.text.clone(),
            syllabic: lyric.syllabic,
            extend: lyric.extend,
        });
    }

    let stem_tip = if stem == StemDirection::None || !drawn_value(&chord.duration).has_stem() {
        None
    } else {
        stem_end(
            metrics, glyph, x, staff_top, highest, lowest, stem_up, beam_tip,
        )
    };
    let articulation_ink = emit_articulations(
        marks,
        metrics,
        chord,
        x + head_width * 0.5,
        staff_top,
        if curve_below { lowest } else { highest },
        !curve_below,
    );

    for (spanner, placement, starts) in curves.ends.touching(chord.id, SpannerKind::Slur) {
        curves.spans.slurs.push(SlurAnchor {
            spanner,
            staff: curves.staff,
            starts,
            placement,
            below: curve_below,
            x: x + head_width * 0.5,
            top: staff_top + staffpos::offset(highest) - 0.5,
            bottom: staff_top + staffpos::offset(lowest) + 0.5,
            stem_up,
            stem_tip,
        });
    }

    for (spanner, octaves, starts) in curves.ends.touching_octave(chord.id) {
        curves.spans.octaves.push(OctaveAnchor {
            spanner,
            starts,
            octaves,
            x: if starts { x } else { x + head_width },
        });
    }

    // A ledger line has to span every notehead sitting on it, including one
    // that crossed the stem.
    let ledger_left = positions
        .iter()
        .enumerate()
        .map(|(index, _)| note_x(index))
        .fold(x, f32::min);
    let ledger_right = dot_column;
    for &ledger in &ledgers {
        let y = staff_top + staffpos::offset(ledger);
        marks.push(LineMark {
            role: MarkRole::LedgerLine,
            from: Point::new(ledger_left - metrics.leger_extension, y),
            to: Point::new(ledger_right + metrics.leger_extension, y),
            thickness: metrics.leger_line,
        });
    }

    // Tracked alongside the accidentals themselves so a rolled chord's line
    // can stand against the same edge they were drawn at, rather than
    // recomputing it from the column/step arithmetic a second time.
    let mut accidental_left: Option<f32> = None;
    for &(index, column) in placement.accidentals {
        let Some(accidental) = chord.notes[index].accidental else {
            continue;
        };
        let glyph = accidental.glyph_name();
        let step = placement.accidental_step;
        let position = positions[index];
        // Accidentals stand clear of the whole chord, so they measure
        // from its leftmost notehead rather than from the stem — and
        // from where that notehead would have been had the chord not
        // stepped aside, which is the side the other voice is on.
        let accidental_x = ledger_left
            - displacement
            - placement.accidental_inset
            - ACCIDENTAL_GAP
            - metrics.width(glyph)
            - column as f32 * step;
        accidental_left =
            Some(accidental_left.map_or(accidental_x, |left: f32| left.min(accidental_x)));
        marks
            .on(Source::new(chord.notes[index].id))
            .push(GlyphMark {
                role: MarkRole::Accidental,
                glyph,
                position: Point::new(accidental_x, staff_top + staffpos::offset(position)),
                scale: 1.0,
                rotation: 0,
            });
    }

    emit_arpeggio(
        marks,
        metrics,
        chord,
        reading,
        accidental_left.unwrap_or(ledger_left) - ARPEGGIO_GAP,
    );

    // The leftmost ink in the order `chord_ink_lead` sums its lead, which is
    // what the graces' room was reserved against.
    let ink_left = match chord.arpeggio {
        Some(arpeggio) => accidental_left.unwrap_or(ledger_left) - arpeggio_lead(metrics, arpeggio),
        None => accidental_left.unwrap_or(ledger_left),
    };
    curves.spans.grace_slurs.extend(emit_graces(
        marks, metrics, chord, reading, graces, x, ink_left,
    ));

    if stem == StemDirection::None || !drawn_value(&chord.duration).has_stem() {
        let centre = x + head_width * 0.5;
        let ink = chord_ink(
            metrics,
            chord,
            glyph,
            &reading,
            &positions,
            &ledgers,
            staff_top,
            None,
            stem_up,
            None,
            articulation_ink,
        );
        let ornament_ink = emit_ornament(
            marks,
            metrics,
            chord,
            delayed_ornament_centre.unwrap_or(centre),
            staff_top,
            ink,
            stem_up,
            None,
        );
        collect_trill_anchors(
            curves,
            metrics,
            chord,
            x,
            staff_top,
            ink,
            stem_up,
            None,
            ornament_ink,
            placement,
        );
        emit_fermata(
            marks,
            metrics,
            chord.id,
            chord.fermata,
            centre,
            staff_top,
            (ink.0.min(ornament_ink.ink.0), ink.1.max(ornament_ink.ink.1)),
            stem_up,
            None,
        );
        if !tremolo_pair {
            emit_tremolo(
                marks,
                metrics,
                chord,
                x + head_width * 0.5,
                staff_top,
                highest,
                lowest,
                None,
                stem_up,
            );
        }
        return;
    }
    emit_stem(
        marks, metrics, chord, glyph, x, staff_top, highest, lowest, stem_up, beam_tip,
    );
    let centre = x + head_width * 0.5;
    let ink = chord_ink(
        metrics,
        chord,
        glyph,
        &reading,
        &positions,
        &ledgers,
        staff_top,
        stem_tip,
        stem_up,
        beam_tip,
        articulation_ink,
    );
    let ornament_ink = emit_ornament(
        marks,
        metrics,
        chord,
        delayed_ornament_centre.unwrap_or(centre),
        staff_top,
        ink,
        stem_up,
        beam_tip,
    );
    collect_trill_anchors(
        curves,
        metrics,
        chord,
        x,
        staff_top,
        ink,
        stem_up,
        beam_tip,
        ornament_ink,
        placement,
    );
    emit_fermata(
        marks,
        metrics,
        chord.id,
        chord.fermata,
        centre,
        staff_top,
        (ink.0.min(ornament_ink.ink.0), ink.1.max(ornament_ink.ink.1)),
        stem_up,
        beam_tip,
    );
    if !tremolo_pair {
        emit_tremolo(
            marks,
            metrics,
            chord,
            x + head_width * 0.5,
            staff_top,
            highest,
            lowest,
            stem_tip,
            stem_up,
        );
    }
}

/// Records this chord's end of every trill line touching it, for
/// [`emit_trill_lines`] to join once the whole staff has been laid out.
///
/// Called after [`emit_ornament`] so a start's `x` and `middle` can sit right
/// after its `tr`, when it has one on the line's own side.
#[allow(clippy::too_many_arguments)]
fn collect_trill_anchors(
    curves: &mut SpanCollector,
    metrics: &Metrics,
    chord: &Chord,
    chord_x: f32,
    staff_top: f32,
    ink: (f32, f32),
    stem_up: bool,
    beam_tip: Option<BeamTip>,
    ornament_ink: OrnamentInk,
    placement: &ChordPlacement,
) {
    for (spanner, above, starts) in curves.ends.touching_trill(chord.id) {
        // Where a line with no `tr` on this side of it — or either end of a
        // stop — sits: the wiggle's own row, exactly where a `tr` would have
        // gone had one been written.
        let bare_middle = || {
            let limit = outward_limit(metrics, above, staff_top, ink, stem_up, beam_tip);
            let (_, extent) =
                place_outside(metrics, "wiggleTrill", 1.0, above, limit, ORNAMENT_GAP);
            (extent.0 + extent.1) * 0.5
        };
        let (x, middle) = if starts {
            let has_tr = chord.ornament.is_some_and(|ornament| {
                ornament.kind == OrnamentKind::Trill
                    && (ornament.placement != Some(Placement::Below)) == above
            });
            match (has_tr, ornament_ink.glyph) {
                (true, Some((right, glyph_middle))) => (right + TRILL_LINE_GAP, glyph_middle),
                _ => (chord_x, bare_middle()),
            }
        } else {
            // The last event of its voice names no next onset within the
            // measure to stop short of, so the line runs up to the
            // barline's own ink instead; `column_x_at` would otherwise place
            // it at the measure's written length, which a pickup or an
            // overfull voice does not actually reach.
            let stop_x = event_end_x(
                placement.columns,
                placement.next_onset,
                placement.last_in_measure,
            ) - TRILL_LINE_END_GAP;
            (stop_x, bare_middle())
        };
        curves.spans.trills.push(TrillAnchor {
            spanner,
            starts,
            above,
            x,
            middle,
        });
    }
}

/// Draws the ornaments crushed in before a chord.
///
/// Small, stems up whatever the voice does — which is the convention, and which
/// also keeps a grace out of the argument the voices are having about stem
/// direction. The slur to the principal is drawn whether or not the source
/// wrote one, since it belongs to the notation rather than to the source.
///
/// `graces` reads each one: a grace written on another staff than its chord is
/// placed against that staff's clef and top.
///
/// `x` is the principal's notehead, where the slur lands; `ink_left` is its
/// leftmost ink, which the run keeps `GRACE_PRINCIPAL_GAP` clear of.
///
/// Returns the grace note the slur is sourced by when it crosses to a chord on
/// another staff.
fn emit_graces(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    chord: &Chord,
    reading: Reading,
    graces: &[Reading],
    x: f32,
    ink_left: f32,
) -> Option<Id> {
    if chord.graces.is_empty() {
        return None;
    }
    let step = grace_step(metrics, chord);
    // Laid out leftwards from the note they ornament, then drawn in playing
    // order, so the first grace stands furthest from it.
    let last_width = chord
        .graces
        .last()
        .map_or(0.0, |grace| metrics.width(grace_head(grace)) * GRACE_SCALE);
    let first =
        ink_left - GRACE_PRINCIPAL_GAP - last_width - (chord.graces.len() - 1) as f32 * step;
    let stem_length = STEM_LENGTH * GRACE_SCALE;
    // A run of graces is beamed, and a beam settles where every stem in the
    // group ends: the highest of them, so none is left poking through it.
    let beam_y = chord
        .graces
        .iter()
        .zip(graces)
        .map(|(grace, reading)| {
            let highest = grace
                .notes
                .iter()
                .map(|note| reading.position(note))
                .max()
                .unwrap_or(0);
            reading.staff_top + staffpos::offset(highest) - stem_length
        })
        .fold(f32::MAX, f32::min);
    let beamed = chord.graces.len() > 1;
    let mut tips: Vec<Point> = Vec::with_capacity(chord.graces.len());

    for (index, (grace, reading)) in chord.graces.iter().zip(graces).enumerate() {
        let staff_top = reading.staff_top;
        // The group's own id: one stem, one flag and one stroke belong to the
        // group and not to any note of it, which is also where the value a
        // click on one would set is kept.
        let leader = grace.id;
        let head = grace_head(grace);
        let width = metrics.width(head) * GRACE_SCALE;
        let head_x = first + index as f32 * step;
        let highest = grace
            .notes
            .iter()
            .map(|note| reading.position(note))
            .max()
            .unwrap_or(0);

        for note in &grace.notes {
            let position = reading.position(note);
            let y = staff_top + staffpos::offset(position);
            let mut marks = marks.on(Source::new(note.id));
            if let Some(accidental) = note.accidental {
                let accidental_glyph = accidental.glyph_name();
                marks.push(GlyphMark {
                    role: MarkRole::Accidental,
                    glyph: accidental_glyph,
                    position: Point::new(
                        head_x - ACCIDENTAL_GAP - metrics.width(accidental_glyph) * GRACE_SCALE,
                        y,
                    ),
                    scale: GRACE_SCALE,
                    rotation: 0,
                });
            }
            marks.push(GlyphMark {
                role: MarkRole::Notehead,
                glyph: head,
                position: Point::new(head_x, y),
                scale: GRACE_SCALE,
                rotation: 0,
            });
        }

        let top = if beamed {
            beam_y
        } else {
            staff_top + staffpos::offset(highest) - stem_length
        };
        let stem_x = head_x + width - metrics.stem * GRACE_SCALE * 0.5;
        let lowest = grace
            .notes
            .iter()
            .map(|note| reading.position(note))
            .min()
            .unwrap_or(0);
        let mut marks = marks.on(Source::new(leader));
        marks.push(LineMark {
            role: MarkRole::Stem,
            from: Point::new(stem_x, staff_top + staffpos::offset(lowest)),
            to: Point::new(stem_x, top),
            thickness: metrics.stem * GRACE_SCALE,
        });
        tips.push(Point::new(stem_x, top));

        // A single grace carries a flag; a run of them is beamed instead, so
        // the stroke of an acciaccatura is what tells the two kinds apart.
        if !beamed && let Some(flag) = flag_glyph(grace.value, true) {
            marks.push(GlyphMark {
                role: MarkRole::Flag,
                glyph: flag,
                position: Point::new(stem_x - metrics.stem * GRACE_SCALE * 0.5, top),
                scale: GRACE_SCALE,
                rotation: 0,
            });
        }
        if grace.slash {
            let middle = Point::new(stem_x, top + stem_length * 0.5);
            marks.push(LineMark {
                role: MarkRole::Flag,
                from: Point::new(middle.x - GRACE_SLASH_REACH, middle.y + GRACE_SLASH_REACH),
                to: Point::new(middle.x + GRACE_SLASH_REACH, middle.y - GRACE_SLASH_REACH),
                thickness: metrics.stem,
            });
        }
    }

    // One beam over the whole run, at every level the shortest of them asks
    // for: a group of graces is beamed as one gesture, not grouped further.
    if let (Some(start), Some(end)) = (tips.first(), tips.last())
        && beamed
    {
        // The run is one gesture and the first group in it is what names it,
        // as any other group of marks over several events is named.
        let leader = chord.graces.first().map_or(chord.id, |grace| grace.id);
        let mut marks = marks.on(Source::new(leader));
        let levels = chord
            .graces
            .iter()
            .map(|grace| grace.value.flag_count())
            .max()
            .unwrap_or(1)
            .max(1);
        let thickness = metrics.beam * GRACE_SCALE;
        let gap = metrics.beam_gap * GRACE_SCALE;
        for level in 0..levels {
            let y = start.y + f32::from(level) * (thickness + gap);
            marks.push(LineMark {
                role: MarkRole::Beam,
                from: Point::new(
                    start.x - metrics.stem * GRACE_SCALE * 0.5,
                    y + thickness * 0.5,
                ),
                to: Point::new(
                    end.x + metrics.stem * GRACE_SCALE * 0.5,
                    y + thickness * 0.5,
                ),
                thickness,
            });
        }
    }

    // The small slur, from the first grace to the note it leads into. It is
    // the ornament's own mark rather than the principal's, so the first grace
    // names it as the beam over the run does.
    let leader = chord
        .graces
        .first()
        .and_then(|grace| grace.notes.first())
        .map_or(chord.id, |note| note.id);

    // The first grace stands on another staff than the chord: the slur
    // crosses between them, leaning away from the note it leads into.
    if graces[0].shift != reading.shift {
        let note_y = |position: i32| reading.staff_top + staffpos::offset(position);
        let positions = chord.notes.iter().map(|note| reading.position(note));
        let head_x = first + metrics.width(grace_head(&chord.graces[0])) * GRACE_SCALE * 0.5;
        let (from_y, to_y) = if graces[0].staff_top > reading.staff_top {
            // The grace is below: the slur leaves above its stem tip and lands
            // on the chord's lowest note.
            (
                tips[0].y - GRACE_SLUR_LIFT,
                note_y(positions.min().unwrap_or(0)),
            )
        } else {
            // The grace is above, its stems up: the slur leaves under its
            // lowest head and lands on the chord's highest note.
            let lowest = chord.graces[0]
                .notes
                .iter()
                .map(|note| graces[0].position(note))
                .min()
                .unwrap_or(0);
            (
                graces[0].staff_top + staffpos::offset(lowest) + 0.5 * GRACE_SCALE + SLUR_GAP,
                note_y(positions.max().unwrap_or(0)),
            )
        };
        push_leaning_curve(
            &mut marks.on(Source::new(leader)),
            metrics,
            MarkRole::Slur,
            Point::new(head_x, from_y),
            Point::new(x - GRACE_SLUR_END_GAP, to_y),
            SLUR_SHAPE,
        );
        return Some(leader);
    }

    let from = Point::new(
        first,
        graces[0].staff_top + staffpos::offset(grace_top(chord, graces)) - SLUR_GAP,
    );
    let to = Point::new(x, from.y);
    push_curve(
        &mut marks.on(Source::new(leader)),
        metrics,
        MarkRole::Slur,
        from,
        to,
        false,
        SLUR_SHAPE,
    );
    None
}

/// The highest note any of a chord's graces reaches on the staff the first of
/// them is drawn on, which is what their slur has to clear.
fn grace_top(chord: &Chord, graces: &[Reading]) -> i32 {
    chord
        .graces
        .iter()
        .zip(graces)
        .filter(|(_, reading)| reading.shift == graces[0].shift)
        .flat_map(|(grace, reading)| grace.notes.iter().map(|note| reading.position(note)))
        .max()
        .unwrap_or(0)
}

/// One end of a tie, remembered while the measures are laid out.
///
/// A tie routinely crosses a barline, so it cannot be drawn while the measure
/// that starts it is being emitted; the endpoints are collected first and
/// joined once the whole staff of a system is placed.
///
/// A start is matched to the next stop of the same pitch in the same voice, in
/// the order the source lists them — which works because the voices of every
/// measure are always walked in that same order.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TieAnchor {
    /// The tie this is an end of. Both ends name it, so joining them is a
    /// lookup rather than a search for a note that looks like a partner.
    spanner: Id,
    /// Which staff of the system the end sits on. A tie may leave one staff of
    /// a part and land on another, so the two ends need not agree.
    staff: usize,
    /// Left and right edges of the notehead.
    left: f32,
    right: f32,
    y: f32,
    /// Which side of the notehead the curve arches towards.
    below: bool,
    starts: bool,
    stops: bool,
}

/// Gap between a notehead and the first articulation beyond it.
const ARTICULATION_GAP: f32 = 0.25;

/// Draws the marks written against a chord, returning the vertical reach of
/// what it drew (`(top, bottom)`, `y` down) so a fermata drawn afterwards can
/// clear them; `(f32::MAX, f32::MIN)` when there was nothing to draw, which
/// leaves a `min`/`max` combining it with other ink unaffected.
///
/// They sit beyond the outermost notehead on the side the stem is not, stacked
/// outwards in the order the source wrote them, and never on a staff line: a
/// staccato dot on a line cannot be read, and keeping the whole family in the
/// spaces is what makes a stack of them line up.
#[allow(clippy::too_many_arguments)]
fn emit_articulations(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    chord: &Chord,
    centre: f32,
    staff_top: f32,
    outer: i32,
    above: bool,
) -> (f32, f32) {
    if chord.articulations.is_empty() {
        return (f32::MAX, f32::MIN);
    }
    let step = if above { 1 } else { -1 };
    let mut position = outer + step;
    if position.rem_euclid(2) == 0 {
        position += step;
    }
    let mut top = f32::MAX;
    let mut bottom = f32::MIN;
    for (index, articulation) in chord.articulations.iter().enumerate() {
        let glyph = articulation.glyph_name(above);
        let y = staff_top + staffpos::offset(position) - step as f32 * ARTICULATION_GAP;
        let (glyph_above, glyph_below) = metrics.vertical_extent(glyph);
        top = top.min(y + glyph_above);
        bottom = bottom.max(y + glyph_below);
        marks
            .on(Source::nth(chord.id, index as u16))
            .push(GlyphMark {
                role: MarkRole::Articulation,
                glyph,
                position: Point::new(centre - metrics.width(glyph) * 0.5, y),
                scale: 1.0,
                rotation: 0,
            });
        position += 2 * step;
    }
    (top, bottom)
}

/// Clearance between a fermata's ink and whatever it sits over.
const FERMATA_GAP: f32 = 0.5;

/// The vertical reach of a chord's own drawing (its noteheads, ledger lines,
/// augmentation dots, stem tip, flag and articulations), which a fermata or
/// an ornament clears. Recomputed from the chord's geometry rather than read
/// back from `Marks`, which does not expose what has already been pushed for
/// it.
#[allow(clippy::too_many_arguments)]
fn chord_ink(
    metrics: &Metrics,
    chord: &Chord,
    glyph: &str,
    reading: &Reading,
    positions: &[i32],
    ledgers: &[i32],
    staff_top: f32,
    stem_tip: Option<Point>,
    stem_up: bool,
    beam_tip: Option<BeamTip>,
    articulation_ink: (f32, f32),
) -> (f32, f32) {
    let (head_above, head_below) = metrics.vertical_extent(glyph);
    let mut top = f32::MAX;
    let mut bottom = f32::MIN;
    for note in &chord.notes {
        let y = reading.y(note);
        top = top.min(y + head_above);
        bottom = bottom.max(y + head_below);
    }
    for &ledger in ledgers {
        let y = staff_top + staffpos::offset(ledger);
        top = top.min(y);
        bottom = bottom.max(y);
    }
    if chord.duration.dots() > 0 {
        let (dot_above, dot_below) = metrics.vertical_extent("augmentationDot");
        for &position in positions {
            // A dot never sits on a staff line; see the loop that draws them.
            let dot_position = if position % 2 == 0 {
                position + 1
            } else {
                position
            };
            let y = staff_top + staffpos::offset(dot_position);
            top = top.min(y + dot_above);
            bottom = bottom.max(y + dot_below);
        }
    }
    if let Some(tip) = stem_tip {
        // A beam is drawn after every chord, so only the stem's own tip is
        // known here; `outside_y` adds the beam's thickness back in.
        top = top.min(tip.y);
        bottom = bottom.max(tip.y);
        if beam_tip.is_none()
            && let Some(flag) = flag_glyph(drawn_value(&chord.duration), stem_up)
        {
            let flag_anchor = if stem_up { "stemUpNW" } else { "stemDownSW" };
            if let Some((_, ay)) = metrics.anchor(flag, flag_anchor) {
                let flag_y = tip.y - ay;
                let (flag_above, flag_below) = metrics.vertical_extent(flag);
                top = top.min(flag_y + flag_above);
                bottom = bottom.max(flag_y + flag_below);
            }
        }
    }
    let (article_top, article_bottom) = articulation_ink;
    (top.min(article_top), bottom.max(article_bottom))
}

/// The edge that a fermata or an ornament clears on the requested side: the
/// staff edge or the chord's own ink, whichever is further out, plus a beam's
/// thickness when the mark sits on the beamed side.
///
/// The beam itself is drawn only after every chord, so its thickness at this
/// stem is not yet reflected in `ink`.
fn outward_limit(
    metrics: &Metrics,
    above: bool,
    staff_top: f32,
    ink: (f32, f32),
    stem_up: bool,
    beam_tip: Option<BeamTip>,
) -> f32 {
    let (top, bottom) = ink;
    let beam_clearance = if beam_tip.is_some() && stem_up == above {
        metrics.beam
    } else {
        0.0
    };
    if above {
        staff_top.min(top - beam_clearance)
    } else {
        (staff_top + STAFF_SPAN).max(bottom + beam_clearance)
    }
}

/// The y-coordinate that clears `glyph` of `ink` and the staff edge on the
/// requested side, folding in a beam's thickness when the glyph sits on the
/// beamed side.
///
/// Used by `emit_fermata`; `emit_ornament` reads `outward_limit` directly so
/// it can stack its accidentals against the same edge.
#[allow(clippy::too_many_arguments)]
fn outside_y(
    metrics: &Metrics,
    glyph: &str,
    above: bool,
    staff_top: f32,
    ink: (f32, f32),
    stem_up: bool,
    beam_tip: Option<BeamTip>,
    gap: f32,
) -> f32 {
    let limit = outward_limit(metrics, above, staff_top, ink, stem_up, beam_tip);
    place_outside(metrics, glyph, 1.0, above, limit, gap).0
}

/// Places `glyph`, scaled by `scale`, outward from `limit` by `gap`,
/// returning its y position and the ink `(top, bottom)` it occupies there so
/// a further glyph stacked on it can clear it in turn.
fn place_outside(
    metrics: &Metrics,
    glyph: &str,
    scale: f32,
    above: bool,
    limit: f32,
    gap: f32,
) -> (f32, (f32, f32)) {
    let (glyph_above, glyph_below) = metrics.vertical_extent(glyph);
    let (glyph_above, glyph_below) = (glyph_above * scale, glyph_below * scale);
    let y = if above {
        limit - gap - glyph_below
    } else {
        limit + gap - glyph_above
    };
    (y, (y + glyph_above, y + glyph_below))
}

/// Draws a fermata over a chord or a rest, on the side its source asked for
/// (above, unless it named the other), clearing everything else drawn for it.
///
/// Takes the event's id and fermata separately from `ink`, which the caller
/// computes from the event's own geometry, so the same drawing rule serves a
/// chord (whose ink includes its stem, beam and articulations) and a rest
/// (whose ink is just its glyph): neither has anything the other needs.
#[allow(clippy::too_many_arguments)]
fn emit_fermata(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    id: Id,
    fermata: Option<Fermata>,
    centre: f32,
    staff_top: f32,
    ink: (f32, f32),
    stem_up: bool,
    beam_tip: Option<BeamTip>,
) {
    let Some(fermata) = fermata else {
        return;
    };
    let above = fermata.placement != Some(Placement::Below);
    let glyph = fermata.shape.glyph_name(above);
    let y = outside_y(
        metrics,
        glyph,
        above,
        staff_top,
        ink,
        stem_up,
        beam_tip,
        FERMATA_GAP,
    );
    marks.on(Source::new(id)).push(GlyphMark {
        role: MarkRole::Fermata,
        glyph,
        position: Point::new(centre - metrics.width(glyph) * 0.5, y),
        scale: 1.0,
        rotation: 0,
    });
}

/// Clearance between an ornament's ink and whatever it sits over.
const ORNAMENT_GAP: f32 = 0.5;

/// Size of an accidental written on an ornament, relative to a normal one.
const ORNAMENT_ACCIDENTAL_SCALE: f32 = GRACE_SCALE;
/// Gap between an ornament and an accidental stacked on it.
const ORNAMENT_ACCIDENTAL_GAP: f32 = 0.2;

/// Gap between a `tr` and the first wiggle of its line.
const TRILL_LINE_GAP: f32 = 0.2;
/// Gap left between the line's last wiggle and the note that follows it.
const TRILL_LINE_END_GAP: f32 = 0.5;
/// Horizontal advance of one `wiggleTrill`: its `repeatOffset` in the Bravura
/// metadata. `Metrics` exposes no repeat offsets, so this is the value read
/// from the font's own metadata directly.
const WIGGLE_ADVANCE: f32 = 0.948;

/// What [`emit_ornament`] drew, for whatever has to clear or continue it.
#[derive(Debug, Clone, Copy)]
struct OrnamentInk {
    /// Ink `(top, bottom)` of the whole stack; `(f32::MAX, f32::MIN)` when
    /// there is none (or it is delayed, see E), so a fermata need not clear
    /// it.
    ink: (f32, f32),
    /// Right edge and vertical middle of the ornament glyph itself, when one
    /// was drawn over the chord.
    glyph: Option<(f32, f32)>,
}

/// Pushes one glyph of the ornament's accidental/glyph stack, centred on
/// `centre` at `y`.
fn push_ornament_glyph(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    chord_id: Id,
    glyph: &'static str,
    scale: f32,
    centre: f32,
    y: f32,
) {
    marks.on(Source::new(chord_id)).push(GlyphMark {
        role: MarkRole::Ornament,
        glyph,
        position: Point::new(centre - metrics.width(glyph) * scale * 0.5, y),
        scale,
        rotation: 0,
    });
}

/// Draws a chord's ornament and its accidentals, returning where it landed
/// (see [`OrnamentInk`]).
///
/// Placement and the outward-clearing rule are exactly the fermata's: an
/// ornament sits above the staff and outside the stem, beam and
/// articulations unless the source placed it below. An accidental stacks
/// outward from the ornament: the near side (below for an ornament above,
/// above for one below, since that is the side towards the staff) takes the
/// ornament's place against the limit, and the ornament moves out to clear
/// it; the far side stacks outward from the ornament in turn.
#[allow(clippy::too_many_arguments)]
fn emit_ornament(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    chord: &Chord,
    centre: f32,
    staff_top: f32,
    ink: (f32, f32),
    stem_up: bool,
    beam_tip: Option<BeamTip>,
) -> OrnamentInk {
    let Some(ornament) = chord.ornament else {
        return OrnamentInk {
            ink: (f32::MAX, f32::MIN),
            glyph: None,
        };
    };
    let above = ornament.placement != Some(Placement::Below);
    let glyph = ornament.kind.glyph_name();
    let limit = outward_limit(metrics, above, staff_top, ink, stem_up, beam_tip);
    let (near, far) = if above {
        (ornament.accidental_below, ornament.accidental_above)
    } else {
        (ornament.accidental_above, ornament.accidental_below)
    };

    let mut top = f32::MAX;
    let mut bottom = f32::MIN;

    let (ornament_limit, ornament_gap) = match near {
        Some(accidental) => {
            let accidental_glyph = accidental.glyph_name();
            let (y, extent) = place_outside(
                metrics,
                accidental_glyph,
                ORNAMENT_ACCIDENTAL_SCALE,
                above,
                limit,
                ORNAMENT_GAP,
            );
            push_ornament_glyph(
                marks,
                metrics,
                chord.id,
                accidental_glyph,
                ORNAMENT_ACCIDENTAL_SCALE,
                centre,
                y,
            );
            top = top.min(extent.0);
            bottom = bottom.max(extent.1);
            (
                if above { extent.0 } else { extent.1 },
                ORNAMENT_ACCIDENTAL_GAP,
            )
        }
        None => (limit, ORNAMENT_GAP),
    };

    let (y, extent) = place_outside(metrics, glyph, 1.0, above, ornament_limit, ornament_gap);
    push_ornament_glyph(marks, metrics, chord.id, glyph, 1.0, centre, y);
    top = top.min(extent.0);
    bottom = bottom.max(extent.1);
    let glyph_right = centre + metrics.width(glyph) * 0.5;
    let glyph_middle = (extent.0 + extent.1) * 0.5;

    if let Some(accidental) = far {
        let accidental_glyph = accidental.glyph_name();
        let far_limit = if above { extent.0 } else { extent.1 };
        let (fy, fextent) = place_outside(
            metrics,
            accidental_glyph,
            ORNAMENT_ACCIDENTAL_SCALE,
            above,
            far_limit,
            ORNAMENT_ACCIDENTAL_GAP,
        );
        push_ornament_glyph(
            marks,
            metrics,
            chord.id,
            accidental_glyph,
            ORNAMENT_ACCIDENTAL_SCALE,
            centre,
            fy,
        );
        top = top.min(fextent.0);
        bottom = bottom.max(fextent.1);
    }

    if ornament.kind.is_delayed() {
        // Drawn beside the chord rather than over it, so it neither pushes a
        // fermata on the same chord outward nor starts a wavy line (only a
        // `tr` does that).
        OrnamentInk {
            ink: (f32::MAX, f32::MIN),
            glyph: None,
        }
    } else {
        OrnamentInk {
            ink: (top, bottom),
            glyph: Some((glyph_right, glyph_middle)),
        }
    }
}

/// Clearance between a stemless tremolo's ink and the head it marks.
const TREMOLO_GAP: f32 = 0.75;

/// Clearance between a two-chord tremolo's bars and the stem (or head) at
/// each end.
const TREMOLO_STEM_CLEARANCE: f32 = 0.5;

/// The most a two-chord tremolo's bars may rise or fall over their span,
/// keeping the centre line's midpoint fixed. Gould's bars float level as a
/// rule; this only keeps a pair whose stems land far apart from crossing at a
/// steep angle.
const TREMOLO_PAIR_MAX_RISE: f32 = 1.0;

/// The stroke-count glyph, clamped to what Bravura provides.
fn tremolo_glyph(strokes: u8) -> &'static str {
    match strokes.clamp(1, 5) {
        1 => "tremolo1",
        2 => "tremolo2",
        3 => "tremolo3",
        4 => "tremolo4",
        _ => "tremolo5",
    }
}

/// Draws a single-note tremolo through a chord's stem, or, for a stemless
/// chord, over or under it on the side a stem would have pointed.
///
/// Bravura's `tremolo1`-`tremolo5` glyphs are centred on their own origin
/// (their ink bounding box is symmetric both ways), so no extra centring
/// arithmetic is needed once the origin itself is placed correctly.
#[allow(clippy::too_many_arguments)]
fn emit_tremolo(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    chord: &Chord,
    centre: f32,
    staff_top: f32,
    highest: i32,
    lowest: i32,
    stem_tip: Option<Point>,
    stem_up: bool,
) {
    let Some(tremolo) = chord.tremolo else {
        return;
    };
    let glyph = tremolo_glyph(tremolo.strokes);
    let (x, y) = match stem_tip {
        // The strokes centre between the tip and the notehead nearest it (an
        // up-stem's tip reaches past the highest note, a down-stem's the
        // lowest).
        Some(tip) => {
            let head_position = if stem_up { highest } else { lowest };
            let head_y = staff_top + staffpos::offset(head_position);
            (tip.x, (head_y + tip.y) * 0.5)
        }
        None => {
            // `stem_up` reads `StemDirection::None` as down, but that field
            // means "draw no stem", not "point down": a stemless chord still
            // asks for the automatic side unless it named one explicitly.
            let side_up = match chord.stem {
                StemDirection::Up | StemDirection::Down => stem_up,
                StemDirection::Automatic | StemDirection::None => {
                    chord_stem_up(StemDirection::Automatic, highest, lowest)
                }
            };
            let (above, below) = metrics.vertical_extent(glyph);
            let y = if side_up {
                let limit = staff_top + staffpos::offset(highest);
                limit - TREMOLO_GAP - below
            } else {
                let limit = staff_top + staffpos::offset(lowest);
                limit + TREMOLO_GAP - above
            };
            (centre, y)
        }
    };
    marks.on(Source::new(chord.id)).push(GlyphMark {
        role: MarkRole::Tremolo,
        glyph,
        position: Point::new(x, y),
        scale: 1.0,
        rotation: 0,
    });
}

/// The partner a two-chord tremolo opens at `index`, when the engraver draws
/// it as bars rather than falling back to a single-note glyph.
///
/// `Voice::tremolo_partner` alone is not enough: eighths and shorter are a
/// well-formed pair by the model's rules too, but their own beams already
/// join the stems (see the two-chord tremolo's non-goals), so the engraver
/// treats them as broken.
fn drawn_tremolo_pair(voice: &Voice, index: usize) -> Option<usize> {
    let partner = voice.tremolo_partner(index)?;
    let Some(Event::Chord(chord)) = voice.events.get(index) else {
        return None;
    };
    (drawn_value(&chord.duration).flag_count() == 0).then_some(partner)
}

/// The stem direction a two-chord tremolo pair of `index` and `partner`
/// shares: the one a beam group of the two would take.
fn tremolo_pair_stem_up(context: &BeamContext, index: usize, partner: usize) -> Option<bool> {
    let group = beam::Group {
        events: vec![index, partner],
    };
    let stems_up = group_stems(
        context.voice,
        context.readings,
        &group,
        context.voice_index,
        context.voice_count,
    )?;
    stems_up.first().copied()
}

/// Stem tips for every stemmed two-chord tremolo pair in a voice: both stems
/// share the direction [`tremolo_pair_stem_up`] gives, but each keeps its own
/// natural length — the pair's bars join them, not a beam, so nothing forces
/// the stems to a common tip.
fn tremolo_pair_tips(metrics: &Metrics, context: &BeamContext) -> BTreeMap<usize, BeamTip> {
    let mut tips = BTreeMap::new();
    for index in 0..context.voice.events.len() {
        let Some(partner) = drawn_tremolo_pair(context.voice, index) else {
            continue;
        };
        let Some(Event::Chord(first)) = context.voice.events.get(index) else {
            continue;
        };
        if !drawn_value(&first.duration).has_stem() {
            continue; // Stemless pairs (whole, breve) draw no stem tip at all.
        }
        let Some(stem_up) = tremolo_pair_stem_up(context, index, partner) else {
            continue;
        };
        for chord_index in [index, partner] {
            let Some(Event::Chord(chord)) = context.voice.events.get(chord_index) else {
                continue;
            };
            let Some(&reading) = context.readings.get(chord_index) else {
                continue;
            };
            let glyph = chord_head(metrics, chord);
            let positions: Vec<i32> = chord
                .notes
                .iter()
                .map(|note| reading.position(note))
                .collect();
            let (Some(&highest), Some(&lowest)) = (positions.iter().max(), positions.iter().min())
            else {
                continue;
            };
            let Some(tip) = stem_end(
                metrics,
                glyph,
                context.positions[chord_index],
                reading.staff_top,
                highest,
                lowest,
                stem_up,
                None,
            ) else {
                continue;
            };
            tips.insert(chord_index, BeamTip { stem_up, y: tip.y });
        }
    }
    tips
}

/// Where a chord's stem centres, and the vertical midpoint a tremolo bar
/// touches it at: the same midpoint between the stem tip and the notehead
/// nearest it that a single-note tremolo centres its strokes on.
fn tremolo_stem_point(
    metrics: &Metrics,
    chord: &Chord,
    reading: Reading,
    x: f32,
    tip: BeamTip,
) -> Option<(f32, f32)> {
    let glyph = chord_head(metrics, chord);
    let anchor = if tip.stem_up {
        "stemUpSE"
    } else {
        "stemDownNW"
    };
    let (anchor_x, _) = metrics.anchor(glyph, anchor)?;
    let sx = stem_x(metrics, anchor_x, x, tip.stem_up);
    let positions: Vec<i32> = chord
        .notes
        .iter()
        .map(|note| reading.position(note))
        .collect();
    let head_position = if tip.stem_up {
        *positions.iter().max()?
    } else {
        *positions.iter().min()?
    };
    let head_y = reading.staff_top + staffpos::offset(head_position);
    Some((sx, (head_y + tip.y) * 0.5))
}

/// Draws a two-chord tremolo's bars as filled quadrilaterals, exactly as
/// [`emit_beams`] draws one: a stack centred on a straight line, its rise over
/// the bars' own span clamped to [`TREMOLO_PAIR_MAX_RISE`] about the line's
/// midpoint, unlike a beam, which is never centred on its stems this way.
fn emit_tremolo_bars(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    strokes: u8,
    bar_x_start: f32,
    bar_x_end: f32,
    (line_x1, line_y1): (f32, f32),
    (line_x2, line_y2): (f32, f32),
) {
    if bar_x_end <= bar_x_start {
        return;
    }
    let slope = if (line_x2 - line_x1).abs() > f32::EPSILON {
        (line_y2 - line_y1) / (line_x2 - line_x1)
    } else {
        0.0
    };
    let y_at = |x: f32| line_y1 + slope * (x - line_x1);
    let (start, end) = (y_at(bar_x_start), y_at(bar_x_end));
    let rise = (end - start).clamp(-TREMOLO_PAIR_MAX_RISE, TREMOLO_PAIR_MAX_RISE);
    let mid = (start + end) * 0.5;
    let (y_start, y_end) = (mid - rise * 0.5, mid + rise * 0.5);

    let count = strokes.clamp(1, 5);
    let thickness = metrics.beam;
    let step = thickness + metrics.beam_gap;
    for bar in 0..count {
        // Centred on the line rather than stacked to one side of it, unlike a
        // beam, which always stacks towards the notehead.
        let offset = (f32::from(bar) - (f32::from(count) - 1.0) * 0.5) * step - thickness * 0.5;
        let mut path = otofu_drawlist::Path::new();
        path.move_to(bar_x_start, y_start + offset);
        path.line_to(bar_x_end, y_end + offset);
        path.line_to(bar_x_end, y_end + offset + thickness);
        path.line_to(bar_x_start, y_start + offset + thickness);
        path.close();
        marks.push(PathMark {
            role: MarkRole::Tremolo,
            path,
            stroke: None,
        });
    }
}

/// Draws a stemmed two-chord tremolo pair's bars between the two stems.
fn emit_stemmed_tremolo_pair(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    context: &BeamContext,
    tips: &BTreeMap<usize, BeamTip>,
    strokes: u8,
    index: usize,
    partner: usize,
) {
    let Some(Event::Chord(first)) = context.voice.events.get(index) else {
        return;
    };
    let Some(Event::Chord(second)) = context.voice.events.get(partner) else {
        return;
    };
    let (Some(&reading1), Some(&reading2)) =
        (context.readings.get(index), context.readings.get(partner))
    else {
        return;
    };
    let (Some(&tip1), Some(&tip2)) = (tips.get(&index), tips.get(&partner)) else {
        return;
    };
    let Some(point1) = tremolo_stem_point(metrics, first, reading1, context.positions[index], tip1)
    else {
        return;
    };
    let Some(point2) =
        tremolo_stem_point(metrics, second, reading2, context.positions[partner], tip2)
    else {
        return;
    };
    emit_tremolo_bars(
        marks,
        metrics,
        strokes,
        point1.0 + TREMOLO_STEM_CLEARANCE,
        point2.0 - TREMOLO_STEM_CLEARANCE,
        point1,
        point2,
    );
}

/// The vertical centre of a chord's head column: midway between its highest
/// and lowest head, at their drawn positions (through `Reading`, so a
/// transposed or shifted staff is accounted for).
fn tremolo_pair_head_center(reading: Reading, chord: &Chord) -> Option<f32> {
    if chord.notes.is_empty() {
        return None;
    }
    let mut top = f32::MAX;
    let mut bottom = f32::MIN;
    for note in &chord.notes {
        let y = reading.y(note);
        top = top.min(y);
        bottom = bottom.max(y);
    }
    Some((top + bottom) * 0.5)
}

/// Draws a stemless two-chord tremolo pair's bars (whole notes, breves)
/// floating between the two head columns, since there is no stem to anchor
/// them to.
fn emit_stemless_tremolo_pair(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    context: &BeamContext,
    strokes: u8,
    index: usize,
    partner: usize,
) {
    let Some(Event::Chord(first)) = context.voice.events.get(index) else {
        return;
    };
    let Some(Event::Chord(second)) = context.voice.events.get(partner) else {
        return;
    };
    let (Some(&reading1), Some(&reading2)) =
        (context.readings.get(index), context.readings.get(partner))
    else {
        return;
    };
    let Some(center1) = tremolo_pair_head_center(reading1, first) else {
        return;
    };
    let Some(center2) = tremolo_pair_head_center(reading2, second) else {
        return;
    };
    let width1 = metrics.width(chord_head(metrics, first));
    let width2 = metrics.width(chord_head(metrics, second));
    let (x1, x2) = (context.positions[index], context.positions[partner]);
    // The centre line joins the columns' own centres; the bars themselves stop
    // short of that, clear of each column's near edge.
    emit_tremolo_bars(
        marks,
        metrics,
        strokes,
        x1 + width1 + TREMOLO_STEM_CLEARANCE,
        x2 - TREMOLO_STEM_CLEARANCE,
        (x1 + width1 * 0.5, center1),
        (x2 + width2 * 0.5, center2),
    );
}

/// Draws a rolled chord's wavy line, with an arrowhead when the source asked
/// for a direction, or a `Together` chord's square bracket.
///
/// `right_edge` is the x every glyph or line stands against: the chord's
/// leftmost accidental minus [`ARPEGGIO_GAP`], or its leftmost notehead minus
/// the same gap when it has none — the edge [`arpeggio_lead`] already
/// reserved room against, so nothing drawn here can spill into it.
fn emit_arpeggio(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    chord: &Chord,
    reading: Reading,
    right_edge: f32,
) {
    let Some(arpeggio) = chord.arpeggio else {
        return;
    };
    // Graces do not count: the roll only ever plays the chord's own notes.
    let bottom = chord
        .notes
        .iter()
        .map(|note| reading.y(note))
        .fold(f32::MIN, f32::max)
        + ARPEGGIO_OVERHANG;
    let top = chord
        .notes
        .iter()
        .map(|note| reading.y(note))
        .fold(f32::MAX, f32::min)
        - ARPEGGIO_OVERHANG;
    let mut marks = marks.on(Source::new(chord.id));
    match arpeggio {
        Arpeggio::Together => {
            let line_x = right_edge - ARPEGGIO_BRACKET_WIDTH;
            marks.push(LineMark {
                role: MarkRole::Arpeggio,
                from: Point::new(line_x, top),
                to: Point::new(line_x, bottom),
                thickness: metrics.stem,
            });
            for y in [top, bottom] {
                marks.push(LineMark {
                    role: MarkRole::Arpeggio,
                    from: Point::new(line_x, y),
                    to: Point::new(right_edge, y),
                    thickness: metrics.stem,
                });
            }
        }
        Arpeggio::Rolled { direction } => {
            // The plain segment tiles by its advance, not its ink: like any
            // font glyph, its ink overshoots the advance box on both sides so
            // that neighbouring copies connect with no visible seam.
            let period = metrics.width(ARPEGGIO_WIGGLE_GLYPH);
            let body = arpeggio_glyph_extent(metrics, ARPEGGIO_WIGGLE_GLYPH);
            let range = (bottom - top).max(0.0);
            let count = ((range / period).ceil() as usize).max(1);
            // Rounding the count up to a whole number of segments leaves the
            // stack a little taller than the range it covers; split that
            // slack between the two ends instead of hanging it off one.
            let slack = count as f32 * period - range;
            let stack_bottom = bottom + slack * 0.5;
            // Segment 0 sits at the bottom of the stack and each further one
            // a period above it, so the whole chain reads bottom to top —
            // matching how `direction` names the roll's low and high ends.
            let origin_y = |index: usize| stack_bottom - body.bottom - index as f32 * period;
            // Every glyph shares this one x — the widest one's own right
            // edge, so it alone touches `right_edge` — rather than each
            // standing flush on its own: the plain segments' wave and the
            // arrowhead's wave are one continuous line only when they share
            // an x, and a per-glyph edge would kink it where the wider
            // arrowhead glyph meets the plain ones.
            let terminal_extent = match direction {
                None => body,
                Some(direction) => arpeggio_glyph_extent(metrics, arpeggio_arrow_glyph(direction)),
            };
            let x = right_edge - terminal_extent.right;
            for index in 0..count {
                let is_down_cap = index == 0 && direction == Some(RollDirection::Down);
                let is_up_cap = index + 1 == count && direction == Some(RollDirection::Up);
                let glyph = if is_down_cap {
                    arpeggio_arrow_glyph(RollDirection::Down)
                } else if is_up_cap {
                    arpeggio_arrow_glyph(RollDirection::Up)
                } else {
                    ARPEGGIO_WIGGLE_GLYPH
                };
                // The down arrow is the up arrow's horizontal mirror: its
                // wave trails after the arrowhead rather than leading it, so
                // its origin sits one glyph's length past a plain segment's —
                // the arrowhead hangs below the stack and the wave lines up
                // with the slot a plain segment would have filled.
                let y = if is_down_cap {
                    origin_y(index) + metrics.width(glyph) - period
                } else {
                    origin_y(index)
                };
                marks.push(GlyphMark {
                    role: MarkRole::Arpeggio,
                    glyph,
                    position: Point::new(x, y),
                    scale: 1.0,
                    rotation: ARPEGGIO_WIGGLE_ROTATION,
                });
            }
        }
    }
}

/// One end of a slur, remembered while the measures are laid out.
///
/// A slur is matched to its partner by the number the source gave it, within
/// one voice, so overlapping slurs stay apart.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SlurAnchor {
    /// See [`TieAnchor::spanner`].
    spanner: Id,
    /// See [`TieAnchor::staff`].
    staff: usize,
    starts: bool,
    /// The side the source asked for, where it asked for one.
    placement: Option<Placement>,
    /// Centre of the chord's noteheads, which is where a slur attaches.
    x: f32,
    /// Outer edges of the chord's noteheads.
    top: f32,
    bottom: f32,
    /// Which side the chord's voice wants its curves on.
    below: bool,
    /// Which way the stem points, which is what says whether the slur's end
    /// falls on the stem side once the side is settled.
    stem_up: bool,
    /// The far end of the stem, when the chord has one. A slur that ends up on
    /// the stem side hangs from here instead of from the notehead, which is
    /// what keeps it from cutting across the stem.
    stem_tip: Option<Point>,
}

/// One end of an octave line, remembered while the measures are laid out.
///
/// Only the two chords a [`SpannerKind::OctaveLine`] actually names produce
/// one of these — every chord it displaces has already moved, through its
/// `Reading`, by the time a mark is drawn for it. What is left to place here
/// is just the sign, the dashes and the hook between these two points.
#[derive(Debug, Clone, Copy, PartialEq)]
struct OctaveAnchor {
    /// See [`TieAnchor::spanner`].
    spanner: Id,
    starts: bool,
    /// See [`SpannerKind::OctaveLine`].
    octaves: i8,
    /// The chord's left edge at a start, its right edge at a stop: the sign
    /// stands at a start's `x`, and the dashes reach a stop's.
    x: f32,
}

/// One end of a trill's wavy line, remembered while the measures are laid
/// out.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TrillAnchor {
    /// See [`TieAnchor::spanner`].
    spanner: Id,
    starts: bool,
    /// Above the staff, or below: fixed once for the whole line rather than
    /// read per end, so both ends draw on the same side.
    above: bool,
    /// Start: just after the `tr` (glyph right edge + [`TRILL_LINE_GAP`]), or
    /// the chord's left edge when it has no trill mark on that side. Stop:
    /// the x of the next onset in the chord's voice minus
    /// [`TRILL_LINE_END_GAP`]; the measure's right barline when the chord is
    /// the last of its measure.
    x: f32,
    /// Vertical middle the wiggles are centred on at this end.
    middle: f32,
}

/// One syllable, placed but not yet drawn.
///
/// Collected as the measures of a staff are engraved, and set afterwards,
/// because a hyphen or a held syllable's line runs to the next word — which
/// may be in the next measure, or on the next system.
#[derive(Debug, Clone, PartialEq)]
struct LyricAnchor {
    /// The chord this is sung on, and which of its lyrics.
    source: Source,
    verse: u8,
    /// Centre of the notehead the syllable is sung on.
    x: f32,
    /// Width of that notehead, which a syllable justified to one of its edges
    /// lines up with.
    head: f32,
    align: LyricAlign,
    text: String,
    syllabic: Syllabic,
    extend: bool,
}

impl LyricAnchor {
    /// Centre of the syllable as drawn, for a syllable `width` wide.
    fn centre(&self, width: f32) -> f32 {
        self.x + lyric_reach(width, self.head, self.align).centre_offset()
    }
}

/// The box a dynamic is drawn in, with the event and moment it was written
/// at, as `emit_hairpins` keeps the wedges off it.
struct DynamicBox {
    id: Id,
    below: bool,
    /// Left edge of the dynamic's event.
    x: f32,
    /// [`DirectionAnchor::moment`].
    moment: f32,
    drawn: Rect,
}

/// A direction waiting for the row its staff will put it on.
#[derive(Debug, Clone, PartialEq)]
struct DirectionAnchor {
    /// The event this direction was written on, and which of its directions.
    source: Source,
    kind: DirectionKind,
    /// Left edge of the event the direction hangs on.
    x: f32,
    /// Where the direction's own moment falls: `x` itself when it was written
    /// on the event's onset, else the system's columns interpolated at the
    /// written moment, with the event's displacement from its column kept. A
    /// hairpin end past the measure's last column follows
    /// [`hairpin_bar_end_x`] instead. Hairpins, pedals and chord names are
    /// drawn from here.
    moment: f32,
    /// The source's sideways shift from `moment`, in staff spaces.
    shift: f32,
    /// Which part of the direction stands at its position, copied from the
    /// model.
    align: Option<DirectionAlign>,
    /// Middle of that event's head, which is what a dynamic is centred on: a
    /// mark that reads as belonging to a note belongs over the note, not over
    /// the column the note happens to start at.
    middle: f32,
    /// Where the event stops sounding: the next event's column, or the
    /// barline's ink after the last event of its voice. A hairpin that opens
    /// and closes on one event runs this far.
    end: f32,
    below: bool,
    /// The direction's `source_height`, copied from the model.
    source_height: Option<i32>,
    /// How far further from the staff than its row's baseline this direction
    /// stands, in staff spaces: 0 on the row itself, more on a tier further
    /// out. Only dynamics and words are ever lifted.
    lift: f32,
    /// Where this direction's own measure's music starts: the barline plus
    /// [`MEASURE_START_PADDING`] (and any clef/key/time in force). A glyph or
    /// text direction dodging beam ink in the gap (see
    /// [`dodge_directions`]) may be pushed left, but never past this.
    floor: f32,
}

impl DirectionAnchor {
    /// Where the direction stands along the staff: its moment moved by the
    /// source's sideways shift.
    fn position(&self) -> f32 {
        self.moment + self.shift
    }
}

/// A shifted chord's marks, waiting to move from the home staff they were
/// emitted on to the staff they are actually drawn on.
///
/// A staff is emitted with no view of the staves around it, so a shifted
/// chord's marks are pushed into its own staff's measure like any other and
/// the move happens afterwards, once every staff of the system exists to
/// receive them; see [`move_shifted_marks`].
#[derive(Debug)]
struct Shifted {
    /// The chord's own id, which is what a group's own beam or tuplet bracket
    /// is sourced by when the group happens to start on this chord. That is
    /// the only case where a `Beam`/`Tuplet` mark in `ids` below must stay
    /// home rather than move: see [`move_shifted_marks`].
    chord: Id,
    /// Every id the chord's marks may be sourced by: its own, its notes' and
    /// its graces'. See [`Event::ids`].
    ids: Vec<Id>,
    /// Index, within the system's staves, the marks move to.
    target: usize,
    /// Index of the measure within the system, which is the same as its
    /// position in `StaffLayout.measures`.
    slot: usize,
}

/// The curves gathered while one staff of a system is laid out.
///
/// Ties and slurs both routinely cross a barline, so neither can be drawn while
/// the measure that starts it is being emitted; the ends are collected first
/// and joined once the whole staff is placed.
#[derive(Debug, Default)]
struct Spans {
    /// Whether this staff is sung on, which decides which side of it the
    /// dynamics take: the words have the space below.
    sung: bool,
    lyrics: Vec<LyricAnchor>,
    ties: Vec<TieAnchor>,
    slurs: Vec<SlurAnchor>,
    directions: Vec<DirectionAnchor>,
    /// Words the source set inside the staff, with how far below the top line
    /// their baseline lies, in staff spaces. They take no row (see
    /// [`in_staff_depth`]).
    in_staff: Vec<(DirectionAnchor, f32)>,
    shifted: Vec<Shifted>,
    /// The first event of every tuplet with a beamed chord drawn on another
    /// staff. Its number stays on this staff but is set against that beam, so
    /// where it lies relative to this staff depends on the gap between them.
    cross_staff_tuplets: Vec<Id>,
    /// The grace note every slur from a grace to a chord on another staff
    /// leaves from. Like a slur between staves it reaches across the gap on
    /// purpose, so where it lies depends on the gap between them.
    grace_slurs: Vec<Id>,
    /// The first event of every drawn tuplet, and whether it went above.
    tuplet_sides: Vec<(Id, bool)>,
    octaves: Vec<OctaveAnchor>,
    trills: Vec<TrillAnchor>,
}

/// Moves a shifted chord's marks from the home staff's measure they were
/// emitted into to the target staff's, so that `staff_ink` and everything
/// that reads a staff's marks sees what is actually drawn on it.
///
/// A group's own beam or tuplet bracket — sourced by the group's first
/// chord — stays on the home staff regardless: it is one mark standing for a
/// whole group, which may straddle both staves, so it has no single target
/// to move to and is left where the voice that owns the group put it. That
/// only applies when the mark is sourced by *this* chord's own id, though: a
/// run of graces has its own beam, sourced by a grace id, and that one is
/// drawn at the target staff's y alongside the graces it belongs to, so it
/// has to move with them rather than be caught by the same exclusion.
///
/// A clef change also stays home: it is printed in front of the note on the
/// staff the reader's clef changes for, which is the home staff regardless of
/// where the chord itself is drawn.
fn move_shifted_marks(system: &mut SystemLayout, shifted: Vec<Vec<Shifted>>) {
    for (home, moves) in shifted.into_iter().enumerate() {
        for shift in moves {
            let Some(measure) = system.staves[home].measures.get_mut(shift.slot) else {
                continue;
            };
            let mut kept = Vec::with_capacity(measure.marks.len());
            let mut moved = Vec::new();
            for mark in std::mem::take(&mut measure.marks) {
                let belongs = mark
                    .source
                    .is_some_and(|source| shift.ids.contains(&source.id));
                let stays_with_the_group = matches!(mark.role(), MarkRole::Beam | MarkRole::Tuplet)
                    && mark.source.is_some_and(|source| source.id == shift.chord);
                let stays_with_the_clef = mark.role() == MarkRole::Clef;
                if belongs && !stays_with_the_group && !stays_with_the_clef {
                    moved.push(mark);
                } else {
                    kept.push(mark);
                }
            }
            measure.marks = kept;
            let target = system
                .staves
                .get_mut(shift.target)
                .and_then(|staff| staff.measures.get_mut(shift.slot));
            match target {
                Some(target) => target.marks.extend(moved),
                // The target staff or slot does not exist (should not happen:
                // `shift_target` already checked the staff exists before this
                // `Shifted` was ever recorded) — put the marks back rather
                // than silently lose what was taken off the home staff.
                None => system.staves[home].measures[shift.slot].marks.extend(moved),
            }
        }
    }
}

/// Gathers curve ends from the chords of one voice.
struct SpanCollector<'a> {
    staff: usize,
    ends: &'a Ends,
    spans: &'a mut Spans,
}

/// Joins the collected endpoints into curves.
///
/// A tie whose partner sits on another system is drawn as a stub reaching
/// towards the system edge, which is what a reader needs to see the connection
/// continue.
fn emit_ties(
    curves: &mut [Vec<Mark>],
    metrics: &Metrics,
    anchors: &[TieAnchor],
    left: f32,
    right: f32,
) {
    let mut used = vec![false; anchors.len()];
    for (index, anchor) in anchors.iter().enumerate() {
        if !anchor.starts {
            continue;
        }
        // Both ends name the tie, so the partner is looked up rather than
        // guessed at from a note that resembles this one. Order does not come
        // into it: a curve running back up the page finds its end all the same.
        let partner = anchors.iter().enumerate().find(|(other, candidate)| {
            *other != index
                && !used[*other]
                && candidate.stops
                && candidate.spanner == anchor.spanner
        });
        let (from, to, below) = match partner {
            Some((other, candidate)) => {
                used[other] = true;
                (
                    Point::new(anchor.right + TIE_GAP, anchor.y),
                    Point::new(candidate.left - TIE_GAP, candidate.y),
                    curve_towards_gap(anchor.staff, candidate.staff).unwrap_or(anchor.below),
                )
            }
            None => (
                Point::new(anchor.right + TIE_GAP, anchor.y),
                Point::new((anchor.right + TIE_STUB).min(right), anchor.y),
                anchor.below,
            ),
        };
        push_tie(
            &mut Marks::of(&mut curves[anchor.staff], Source::new(anchor.spanner)),
            metrics,
            from,
            to,
            below,
        );
    }

    // Whatever stopped without a start began on the previous system.
    for (index, anchor) in anchors.iter().enumerate() {
        if !anchor.stops || used[index] {
            continue;
        }
        let from = Point::new((anchor.left - TIE_STUB).max(left), anchor.y);
        let to = Point::new(anchor.left - TIE_GAP, anchor.y);
        push_tie(
            &mut Marks::of(&mut curves[anchor.staff], Source::new(anchor.spanner)),
            metrics,
            from,
            to,
            anchor.below,
        );
    }
}

/// Which way a curve between two staves arches, or `None` within one staff.
///
/// Between two staves the convention is to arch towards the gap, so a curve
/// leaving an upper staff bulges downwards and one leaving a lower staff bulges
/// up. Within a staff the stems decide it and the anchor already knows.
fn curve_towards_gap(from: usize, to: usize) -> Option<bool> {
    (from != to).then_some(from < to)
}

/// Puts every staff of a system's directions on a row of their own.
///
/// Dynamics and instructions line up across a system rather than following the
/// notes they mark up and down: a row of them reads as one stream, and a ragged
/// one reads as several. A row therefore clears its whole staff, and the
/// neighbouring staff too, since the gap between the hands of a grand staff is
/// exactly where a dynamic belongs. A row is one baseline, but every item on it
/// keeps its own clearance from the ink beside it ([`direction_clearance`]).
///
/// On a gap with no cross-staff beam (`obstacle_free`), a row stands clear of
/// both neighbours' ink only within the columns the row occupies
/// (`footprints`): its own staff's extreme there sets where it starts (never
/// short of that staff's lines or any of its verses), the far staff's what
/// [`row_below`] and [`row_above`] test it against. A high or low note
/// elsewhere on the line does not push it. Both extremes are the very
/// quantities [`boundary_ink_needs`] sizes the gap by, so a gap opened exactly
/// that far leaves the row uncentred. A row above the first staff or below the
/// last stands clear of its staff's whole ink. On a gap holding a cross-staff
/// beam, a row clears its own staff's whole ink and the far staff's ink over
/// the columns of the row's items, both less what spans that gap on purpose
/// (cross-staff curves, beams and their stems, as [`need_ink`] drops them):
/// such ink stands on both sides of the gap at once, and counting it would
/// cross the two extremes and centre the row inside its own staff. The far
/// staff is not read whole because the beam's slant leaves the dodge no room
/// to move a row squeezed by ink in unrelated columns, such as a key signature.
///
/// Every row also clears ink stored on another staff that crosses its own
/// staff's line on the row's side (a cross-staff slur stored on the staff it
/// leaves, arching over this one): in its columns on an obstacle-free gap, as
/// a whole-staff extreme otherwise. Only placement reads it; the gap's needs
/// do not, since that ink moves with another boundary, so a row can centre
/// there where such a curve stands higher than the staff's own ink.
#[allow(clippy::too_many_arguments)]
fn place_directions(
    system: &mut SystemLayout,
    metrics: &Metrics,
    anchors: &[Vec<DirectionAnchor>],
    offsets: &[f32],
    top: f32,
    footprints: &[RowFootprints],
    obstacle_free: &[bool],
    cross: &CrossStaff,
) {
    let (left, right) = (system.left, system.right);
    let ink: Vec<(f32, f32)> = system
        .staves
        .iter()
        .enumerate()
        .map(|(index, staff)| staff_ink(staff, metrics, top + offsets[index]))
        .collect();
    // The footprint of the row on one side of a staff, where the gap on that
    // side is free of cross-staff beams.
    let footprint = |index: usize, below: bool, gap: usize| -> Option<&Skyline> {
        if !obstacle_free.get(gap).copied().unwrap_or(false) {
            return None;
        }
        let rows = footprints.get(index)?;
        if below { &rows.below } else { &rows.above }.as_ref()
    };
    // What the rows next to a staff are fitted against: its ink as a
    // skyline, read before any row is placed. A curve that reaches across the
    // gap on purpose is left out, as in the gap's needs: the row it crosses
    // would otherwise be squeezed against the end that lands on the other
    // staff.
    let columns = columns_to(system.right);
    let fit: Vec<Option<Skyline>> = (0..system.staves.len())
        .map(|staff| {
            let beside = (staff > 0 && footprint(staff - 1, true, staff - 1).is_some())
                || footprint(staff + 1, false, staff).is_some()
                || footprint(staff, true, staff).is_some()
                || (staff > 0 && footprint(staff, false, staff - 1).is_some());
            beside.then(|| {
                staff_skyline(
                    &system.staves[staff],
                    metrics,
                    columns,
                    left,
                    right,
                    |mark| {
                        mark.role() != MarkRole::Barline
                            && !(matches!(mark.role(), MarkRole::Tie | MarkRole::Slur)
                                && mark
                                    .source
                                    .is_some_and(|source| cross.curves.contains(&source.id)))
                    },
                )
            })
        })
        .collect();
    // The ink of other staves hanging over a staff's top or bottom line, per
    // staff, as a skyline for the row's columns and as a whole-staff extreme
    // for rows read whole-staff (outer rows and cross-staff-beam gaps).
    let reaching: Vec<(Skyline, Skyline, f32, f32)> = (0..system.staves.len())
        .map(|staff| {
            let top = system.staves[staff].top;
            let mut over = Skyline::new(columns);
            let mut under = Skyline::new(columns);
            let (mut highest, mut lowest) = (top, top + STAFF_SPAN);
            if anchors.get(staff).is_none_or(|own| own.is_empty()) {
                return (over, under, highest, lowest);
            }
            for mark in reaching_ink(&system.staves, metrics, staff, true) {
                over.add_mark(mark, metrics, TextDepth::Descent);
                highest = highest.min(mark_extent(mark, metrics).0);
            }
            for mark in reaching_ink(&system.staves, metrics, staff, false) {
                under.add_mark(mark, metrics, TextDepth::Descent);
                lowest = lowest.max(mark_extent(mark, metrics).1);
            }
            (over, under, highest, lowest)
        })
        .collect();
    // Each staff's own beam and stem marks, read once before any staff's
    // marks are mutably borrowed below, and the cross-staff beam obstacles of
    // each gap between two consecutive staves, computed once per gap rather
    // than once per side of it.
    let gap_marks: Vec<GapMarks> = system.staves.iter().map(gap_marks_of).collect();
    let gap_obstacles: Vec<Vec<&Mark>> = (1..gap_marks.len())
        .map(|below_staff| {
            cross_staff_beam_obstacles(
                metrics,
                &gap_marks[below_staff - 1],
                &gap_marks[below_staff],
            )
        })
        .collect();

    let gap_ink: Vec<(f32, f32)> = gap_obstacles
        .iter()
        .enumerate()
        .map(|(gap, obstacles)| {
            (
                need_ink(&system.staves[gap], metrics, cross, obstacles).1,
                need_ink(&system.staves[gap + 1], metrics, cross, obstacles).0,
            )
        })
        .collect();
    // What a row on a cross-staff-beam gap is tested against on the far staff:
    // its ink over the columns of the row's own items rather than the whole
    // staff, which would let ink far from the row (a key signature, a note
    // elsewhere on the line) squeeze a row that the beam's dodge cannot then
    // move. Read before any row is placed, as `gap_ink` is. The beam, its
    // stems and what else spans the gap are left out, as in `gap_ink`.
    let far_ink = |index: usize, below: bool| -> Option<f32> {
        let gap = if below { index } else { index.checked_sub(1)? };
        let far = if below { index + 1 } else { gap };
        let obstacles = gap_obstacles
            .get(gap)
            .filter(|obstacles| !obstacles.is_empty())?;
        let span = anchors[index]
            .iter()
            .filter(|anchor| anchor.below == below)
            .map(|anchor| match direction_reference(anchor) {
                Some(reference) => {
                    let bounds = direction_bounds(metrics, anchor, reference, 0.0);
                    (bounds.left, bounds.right)
                }
                // A hairpin or a pedal is taken at its anchors, as its start
                // and its stop are both anchors of the row.
                None => (anchor.position(), anchor.position()),
            })
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
        let (highest, lowest) = staff_ink_in_x_range(
            &system.staves[far],
            metrics,
            top + offsets[far],
            span,
            |mark| spans_the_gap(mark, metrics, cross, obstacles),
        );
        Some(if below { highest } else { lowest })
    };
    let beside_beams: Vec<(Option<f32>, Option<f32>)> = (0..anchors.len())
        .map(|index| (far_ink(index, true), far_ink(index, false)))
        .collect();
    for (index, staff_anchors) in anchors.iter().enumerate() {
        if staff_anchors.is_empty() {
            continue;
        }
        // Inside a gap a row stands clear of its own staff's ink in its own
        // columns, as it is checked against the far staff's; an outer row has
        // no gap to open and keeps the whole staff.
        let lowest = match (footprint(index, true, index), fit[index].as_ref()) {
            (Some(rows), Some(own)) => own_low_under(
                &system.staves[index],
                metrics,
                own,
                &reaching[index].1,
                rows,
            ),
            _ => gap_ink
                .get(index)
                .map_or(ink[index].1, |g| g.0)
                .max(reaching[index].3),
        };
        let highest = match (
            index
                .checked_sub(1)
                .and_then(|gap| footprint(index, false, gap)),
            fit[index].as_ref(),
        ) {
            (Some(rows), Some(own)) => {
                own_high_over(&system.staves[index], own, &reaching[index].0, rows)
            }
            _ => index
                .checked_sub(1)
                .and_then(|g| gap_ink.get(g))
                .map_or(ink[index].0, |g| g.1)
                .min(reaching[index].2),
        };
        // Over the row's columns only, but never short of the far staff's
        // lines, as the whole-staff `ink` is not. On a cross-staff-beam gap the
        // columns are the row's items' (`far_ink`), and the whole staff only
        // where the row has no items on that side.
        let next_highest = match (
            footprint(index, true, index),
            fit.get(index + 1).and_then(Option::as_ref),
        ) {
            (Some(rows), Some(next)) => {
                let next_top = top + offsets[index + 1];
                Some(
                    next.highest_where(rows)
                        .map_or(next_top, |y| y.min(next_top)),
                )
            }
            _ => beside_beams[index]
                .0
                .or_else(|| gap_ink.get(index).map(|g| g.1)),
        };
        let previous_lowest = index.checked_sub(1).map(|before| {
            match (footprint(index, false, before), fit[before].as_ref()) {
                (Some(rows), Some(previous)) => {
                    let previous_bottom = top + offsets[before] + STAFF_SPAN;
                    previous
                        .lowest_where(rows)
                        .map_or(previous_bottom, |y| y.max(previous_bottom))
                }
                _ => beside_beams[index].1.unwrap_or(gap_ink[before].0),
            }
        });
        let under = row_below(metrics, staff_anchors, lowest, next_highest);
        let over = row_above(metrics, staff_anchors, highest, previous_lowest);

        // `gap_obstacles[g]` is the gap below staff `g` (equally, above staff
        // `g + 1`), so the row below staff `index` reads its own entry and
        // the row above it reads the one before.
        let obstacles_below = gap_obstacles.get(index).map_or(&[][..], Vec::as_slice);
        let obstacles_above = index
            .checked_sub(1)
            .and_then(|gap| gap_obstacles.get(gap))
            .map_or(&[][..], Vec::as_slice);
        let mut placed = Vec::new();
        emit_rows(
            &mut placed,
            metrics,
            staff_anchors,
            under,
            over,
            obstacles_below,
            obstacles_above,
            &system.staves,
            offsets,
            top,
            index,
            left,
            right,
            cross,
        );
        // Appended before the next staff is placed, so the order of marks and
        // what a later staff's dodges read stay as if pushed one by one.
        system.staves[index].marks.extend(placed);
    }
}

/// Draws staff `index`'s rows at baselines `under` (below) and `over` (above,
/// before the chord-name lift) into `placed`, as [`place_directions`] does.
///
/// Placement and [`row_footprint`] both draw through this, so a footprint is
/// the very ink a row leaves.
#[allow(clippy::too_many_arguments)]
fn emit_rows(
    placed: &mut Vec<Mark>,
    metrics: &Metrics,
    staff_anchors: &[DirectionAnchor],
    under: f32,
    over: f32,
    obstacles_below: &[&Mark],
    obstacles_above: &[&Mark],
    staves: &[StaffLayout],
    offsets: &[f32],
    top: f32,
    index: usize,
    left: f32,
    right: f32,
    cross: &CrossStaff,
) {
    // Chord names sit on `over` itself, the row nearest the staff; every
    // other above-placed direction is pushed further out to clear them.
    let lift = harmony_lift(metrics, staff_anchors);
    let raised_over = over - lift;

    let dodged = dodge_directions(
        metrics,
        staff_anchors,
        under,
        raised_over,
        obstacles_below,
        obstacles_above,
        staves,
        offsets,
        top,
        index,
    );
    // What `emit_hairpins` reads to keep a hairpin off the boxes of the
    // dynamics beside its ends, wherever a dodge left them.
    let dynamic_boxes: Vec<DynamicBox> = staff_anchors
        .iter()
        .zip(&dodged)
        .filter(|(anchor, _)| matches!(anchor.kind, DirectionKind::Dynamic(_)))
        .map(|(anchor, moved)| {
            let drawn = moved.map_or_else(
                || {
                    let baseline = undodged_baseline(anchor, under, over, raised_over);
                    let reference =
                        direction_reference(anchor).expect("a dynamic answers a reference");
                    direction_bounds(metrics, anchor, reference, baseline)
                },
                |(_, _, dodged_box)| dodged_box,
            );
            DynamicBox {
                id: anchor.source.id,
                below: anchor.below,
                x: anchor.x,
                moment: anchor.moment,
                drawn,
            }
        })
        .collect();

    let mut marks = Marks::new(placed);
    for (anchor_index, anchor) in staff_anchors.iter().enumerate() {
        let baseline = dodged[anchor_index]
            .map(|(_, baseline, _)| baseline)
            .unwrap_or_else(|| undodged_baseline(anchor, under, over, raised_over));
        match &anchor.kind {
            DirectionKind::Dynamic(_) | DirectionKind::Words { .. } => {
                let reference = dodged[anchor_index]
                    .map(|(reference, _, _)| reference)
                    .unwrap_or_else(|| {
                        direction_reference(anchor)
                            .expect("Dynamic and Words both answer a reference")
                    });
                for mark in direction_marks(metrics, anchor, reference, baseline)
                    .into_iter()
                    .flatten()
                {
                    marks.on(anchor.source).push(mark);
                }
            }
            // Both are drawn once, from the pairings below.
            DirectionKind::HairpinStart { .. }
            | DirectionKind::HairpinStop { .. }
            | DirectionKind::PedalDown { .. }
            | DirectionKind::PedalUp
            | DirectionKind::PedalChange => {}
            DirectionKind::Harmony(harmony) => {
                let mut cursor = anchor.moment;
                for run in crate::harmony::spell(harmony) {
                    match run {
                        crate::harmony::SymbolRun::Text(content) => {
                            let advance = metrics.text.width(&content, false, false) * HARMONY_SIZE;
                            marks.on(anchor.source).push(TextMark {
                                role: MarkRole::ChordSymbol,
                                content,
                                position: Point::new(cursor, baseline),
                                size: HARMONY_SIZE,
                                align: TextAlign::Start,
                                style: FontStyle {
                                    italic: false,
                                    bold: false,
                                },
                                family: None,
                            });
                            cursor += advance;
                        }
                        crate::harmony::SymbolRun::Glyph(glyph) => {
                            marks.on(anchor.source).push(GlyphMark {
                                role: MarkRole::ChordSymbol,
                                glyph,
                                position: Point::new(cursor, baseline),
                                scale: 1.0,
                                rotation: 0,
                            });
                            cursor += metrics.width(glyph);
                        }
                    }
                }
            }
        }
    }
    emit_hairpins(
        &mut marks,
        metrics,
        staff_anchors,
        &dynamic_boxes,
        under,
        raised_over,
        obstacles_below,
        obstacles_above,
        staves,
        offsets,
        top,
        index,
        left,
        right,
        cross,
    );
    for below in [true, false] {
        let row = if below { under } else { raised_over };
        let offset = pedal_offset(metrics, staff_anchors, below);
        let baseline = if below { row + offset } else { row - offset };
        emit_pedals(&mut marks, metrics, staff_anchors, below, baseline, right);
    }
}

/// The footprints of the rows on either side of one staff.
#[derive(Debug, Clone, Default)]
struct RowFootprints {
    below: Option<Skyline>,
    above: Option<Skyline>,
}

/// The columns the row on one side of staff `index` covers once placed: a
/// skyline whose columns with ink are the footprint (its heights mean
/// nothing). `None` where the staff has nothing on that side.
///
/// `anchors` are the staff's own. They are drawn by [`emit_rows`] from that
/// side's anchors only, at baseline 0 and with no cross-staff beam to dodge,
/// so a footprint is read only where the gap on that side holds none. There
/// [`dodge_gap_ink`] has no obstacle to collide with and answers every
/// direction's own reference and box unmoved, whatever its floor, so x does
/// not depend on the baseline and the dry run lands on the columns the row
/// takes when placed.
#[allow(clippy::too_many_arguments)]
fn row_footprint(
    metrics: &Metrics,
    system: &SystemLayout,
    anchors: &[DirectionAnchor],
    index: usize,
    below: bool,
    offsets: &[f32],
    top: f32,
    columns: usize,
) -> Option<Skyline> {
    let side: Vec<DirectionAnchor> = anchors
        .iter()
        .filter(|anchor| anchor.below == below)
        .cloned()
        .collect();
    if side.is_empty() {
        return None;
    }
    let mut placed = Vec::new();
    emit_rows(
        &mut placed,
        metrics,
        &side,
        0.0,
        0.0,
        &[],
        &[],
        &system.staves,
        offsets,
        top,
        index,
        system.left,
        system.right,
        &CrossStaff::default(),
    );
    if placed.is_empty() {
        return None;
    }
    Some(marks_skyline(&placed, metrics, columns, TextDepth::Descent))
}

/// One staff's own beam and stem marks — what [`cross_staff_beam_obstacles`]
/// reads to tell a beam that runs between two staves from one that merely
/// reaches far within its own.
struct GapMarks {
    beams: Vec<Mark>,
    stems: Vec<Mark>,
}

fn gap_marks_of(staff: &StaffLayout) -> GapMarks {
    let mut marks = GapMarks {
        beams: Vec::new(),
        stems: Vec::new(),
    };
    for mark in staff.measures.iter().flat_map(|measure| &measure.marks) {
        match mark.role() {
            MarkRole::Beam => marks.beams.push(mark.clone()),
            MarkRole::Stem => marks.stems.push(mark.clone()),
            _ => {}
        }
    }
    marks
}

/// Whether some stem drawn on the *other* staff of a pair has its free end on
/// `beam`.
///
/// `move_shifted_marks` keeps a group's own beam on its home staff regardless
/// of where the group's chords end up, since it is one mark standing for a
/// gesture that may straddle both staves (see that function's own doc). What
/// it cannot hide is that one of the group's stems is drawn on the
/// neighbouring staff and still has to reach the beam's own line to join it
/// — true of a beam that runs between two staves and false of a beam that
/// merely sits far from its own staff, which `staff_ink` already counts when
/// it places that staff's own row.
fn is_cross_staff_beam(metrics: &Metrics, beam: &Mark, other_staff_stems: &[Mark]) -> bool {
    other_staff_stems
        .iter()
        .any(|stem| stem_ends_on(metrics, beam, stem))
}

/// Whether the free end of `stem` (its `to`; every stem is drawn from its
/// notehead root to its free end) lies on `beam`'s ink, to within a beam's
/// thickness: the stem is then drawn to reach that beam. The root is not
/// tested: where two staves sit close, a staff's own beam can pass the other
/// staff's noteheads without either stem reaching across.
fn stem_ends_on(metrics: &Metrics, beam: &Mark, stem: &Mark) -> bool {
    let MarkKind::Line(line) = &stem.kind else {
        return false;
    };
    let rect = hit::bounds(beam, metrics);
    let tolerance = metrics.beam;
    let tip = line.to;
    tip.x >= rect.left
        && tip.x <= rect.right
        && ink_in_x_range(beam, metrics, (tip.x - 0.01, tip.x + 0.01))
            .is_some_and(|(top, bottom)| tip.y >= top - tolerance && tip.y <= bottom + tolerance)
}

/// The beam marks of either staff of a pair that genuinely run between them
/// — the obstacles a direction row placed in their gap may be dodged clear
/// of. Every stem, notehead or beam that is not part of one is left alone: a
/// row touching it is the squeeze `row_above` and `row_below` already centre
/// it into when the two staves leave less room than the row needs.
///
/// A group broken into several beam segments (a run of sixteenths under one
/// primary beam and a shorter secondary one, say) is one gesture with one
/// `Source`: once any of its segments is found to cross, every segment
/// sharing that source counts as an obstacle, not only the one the stem-tip
/// test happened to match.
fn cross_staff_beam_obstacles<'a>(
    metrics: &Metrics,
    upper: &'a GapMarks,
    lower: &'a GapMarks,
) -> Vec<&'a Mark> {
    let crossing: HashSet<Source> = upper
        .beams
        .iter()
        .filter(|beam| is_cross_staff_beam(metrics, beam, &lower.stems))
        .chain(
            lower
                .beams
                .iter()
                .filter(|beam| is_cross_staff_beam(metrics, beam, &upper.stems)),
        )
        .filter_map(|beam| beam.source)
        .collect();
    upper
        .beams
        .iter()
        .chain(lower.beams.iter())
        .filter(|beam| beam.source.is_some_and(|source| crossing.contains(&source)))
        .collect()
}

/// The spanners of the ties and slurs whose two ends sit on different staves.
///
/// Such a curve is drawn on the staff it leaves and reaches across the gap to
/// the other on purpose, so it says nothing about how much room the gap needs.
/// A tie or slur with one end only (a stub into the next system) is not one.
fn cross_staff_curve_ids(ties: &[Vec<TieAnchor>], slurs: &[Vec<SlurAnchor>]) -> HashSet<Id> {
    let ends = ties
        .iter()
        .flatten()
        .map(|anchor| (anchor.spanner, anchor.staff))
        .chain(
            slurs
                .iter()
                .flatten()
                .map(|anchor| (anchor.spanner, anchor.staff)),
        );
    let mut first_staff: HashMap<Id, usize> = HashMap::new();
    let mut crossing = HashSet::new();
    for (spanner, staff) in ends {
        if *first_staff.entry(spanner).or_insert(staff) != staff {
            crossing.insert(spanner);
        }
    }
    crossing
}

/// Per boundary of `system`, indexed like `staff_offsets` (`[0]` unused), the
/// least top-to-top distance at which no row of directions in the gap has to
/// be centred and neither staff's own ink comes within `INK_CLEARANCE` of the
/// other staff's lines. Cross-staff curves are left out of both: a row beside
/// one is still placed against it by `place_directions`, so it can stay
/// centred. Called before `place_directions`, so the staves' marks hold no
/// rows yet.
///
/// What a staff draws is measured from its own top, and so is a row's height,
/// so the answer does not depend on the gap the system was drawn at: one
/// redraw at it settles the boundary. Both rows of a gap (the one below the
/// upper staff and the one above the lower) are counted in one sum. Each row's
/// own fit test is weaker than the stacked one, so once the stacked need is met
/// both are uncentred and one clearance apart, rather than overlapping.
///
/// A row in a gap reads both staves in the columns it occupies (`footprints`),
/// the very columns `place_directions` places and fits it by: the far staff is
/// what the row is fitted against, the own staff is where the row starts
/// (never short of that staff's lines, and for a row below, never above its
/// verses). Ink elsewhere on the line pushes neither the row nor the gap. Two
/// rows of a gap are stacked only if their footprints share a column, and then
/// the stacked term uses the same local own-side ink, since that is where each
/// row is placed. Reading either side more widely here than there would ask
/// for room the placement does not use, and reading it less widely would leave
/// the row centred into the staff's ink. A row without a footprint reads that
/// staff whole.
///
/// Rows above the first staff or below the last are not measured here: no
/// boundary term reads them.
///
/// A row is sized item by item, as [`row_below`] and [`row_above`] place it
/// (see [`Reach`]): it needs room for the furthest each of its items reaches
/// either way from the baseline, with that item's own clearance. Two stacked
/// rows stand one clearance apart, that of dynamics if both are, else the
/// larger of the two.
///
/// The skylines here leave out what [`spans_the_gap`] names, where placement
/// leaves out only barlines. That is the pairing the whole-staff terms always
/// had (`need_ink` against `staff_ink`): the two differ only by ink that spans
/// the gap on purpose.
///
/// One residue is left on purpose: the own side does not include the ink of
/// other staves that arches over it (`reaching_ink`), which placement also
/// clears. That ink moves with another boundary, so counting it would make this
/// need depend on the gaps it is sized at. Where such a curve reaches past the
/// staff's own ink in a row's columns, a lone row centres, touching once the
/// curve reaches twice the row's clearance past it; on a gap sized by the
/// stacked term the row is not centred but moves toward the other row,
/// overlapping it once the curve reaches past by one clearance (see
/// [`settle_needs`]). Only a system of three staves or more has such ink.
///
/// A gap holding a cross-staff beam has no row term: `place_directions` places
/// a row there against its own staff's whole ink and the far staff's ink over
/// the row's columns, and the beam itself, which moves with the gap, is left to
/// `dodge_directions`.
/// The intrusion term still applies there, with the beam and its stems left
/// out, so the notes and brackets around the beam keep clear of the other staff.
fn boundary_ink_needs(
    system: &SystemLayout,
    metrics: &Metrics,
    anchors: &[Vec<DirectionAnchor>],
    cross: &CrossStaff,
    footprints: &[RowFootprints],
) -> Vec<f32> {
    let mut needs = vec![0.0; system.staves.len()];
    let gap_marks: Vec<GapMarks> = system.staves.iter().map(gap_marks_of).collect();
    for boundary in 1..system.staves.len() {
        let upper_staff = &system.staves[boundary - 1];
        let lower_staff = &system.staves[boundary];
        let obstacles =
            cross_staff_beam_obstacles(metrics, &gap_marks[boundary - 1], &gap_marks[boundary]);
        let ink = |staff: &StaffLayout| need_ink(staff, metrics, cross, &obstacles);
        let low = ink(upper_staff).1 - upper_staff.top;
        let high = ink(lower_staff).0 - lower_staff.top;
        let intrusion = (low + INK_CLEARANCE).max(STAFF_SPAN + INK_CLEARANCE - high);

        let row_size = |staff: usize, below: bool| {
            let staff_anchors = anchors.get(staff)?;
            staff_anchors
                .iter()
                .any(|anchor| anchor.below == below)
                .then(|| RowSize {
                    rise: side_extent(metrics, staff_anchors, below, true, true),
                    drop: side_extent(metrics, staff_anchors, below, false, true),
                    rise_bare: side_extent(metrics, staff_anchors, below, true, false).extent,
                    drop_bare: side_extent(metrics, staff_anchors, below, false, false).extent,
                    clearance: row_clearance(staff_anchors, below),
                })
        };
        let size_below = row_size(boundary - 1, true);
        let size_above = row_size(boundary, false);
        let row = if obstacles.is_empty() && (size_below.is_some() || size_above.is_some()) {
            // Both staves are read in the row's own columns, the very ink
            // `place_directions` fits it against: the far staff by the fit
            // test, the own staff by where the row starts. A row with no
            // footprint reads that staff whole, as it does there. The own
            // side leaves out the ink of other staves that arches over it
            // (`reaching_ink`): that moves with another boundary, so a row
            // can centre where such a curve reaches past the staff's ink.
            let footprint_below = footprints
                .get(boundary - 1)
                .and_then(|rows| rows.below.as_ref());
            let footprint_above = footprints
                .get(boundary)
                .and_then(|rows| rows.above.as_ref());
            let skyline_of = |staff: &StaffLayout| {
                staff_skyline(
                    staff,
                    metrics,
                    columns_to(system.right),
                    system.left,
                    system.right,
                    |mark| !spans_the_gap(mark, metrics, cross, &obstacles),
                )
            };
            let none = Skyline::new(columns_to(system.right));
            let (upper_sky, lower_sky) = (skyline_of(upper_staff), skyline_of(lower_staff));
            let own_low = footprint_below.map_or(low, |rows| {
                own_low_under(upper_staff, metrics, &upper_sky, &none, rows) - upper_staff.top
            });
            let own_high = footprint_above.map_or(high, |rows| {
                own_high_over(lower_staff, &lower_sky, &none, rows) - lower_staff.top
            });
            // A row is as tall as its items reach with their clearances
            // (`RowSize::clearances` and `RowSize::heights`), the same
            // reaches `row_below` and `row_above` place it by.
            let below_term = size_below.map(|size| {
                let far_high = footprint_below.map_or(high, |rows| {
                    lower_sky
                        .highest_where(rows)
                        .map_or(0.0, |y| (y - lower_staff.top).min(0.0))
                });
                own_low - far_high + size.clearances() + size.heights()
            });
            let above_term = size_above.map(|size| {
                let far_low = footprint_above.map_or(low, |rows| {
                    upper_sky
                        .lowest_where(rows)
                        .map_or(STAFF_SPAN, |y| (y - upper_staff.top).max(STAFF_SPAN))
                });
                far_low - own_high + size.clearances() + size.heights()
            });
            // Each row's position is fixed by its own staff, so the two meet
            // only where they share a column. They stand where the placement
            // puts them, so the stacked term reads the same local ink. The
            // rows stand one clearance apart: that of dynamics and the like if
            // both are, else the larger of the two.
            let stacked = size_below.zip(size_above).filter(|_| {
                footprint_below
                    .zip(footprint_above)
                    .is_none_or(|(below, above)| below.shares_a_column(above))
            });
            let stacked_term = stacked.map(|(below, above)| {
                let between = below.clearance.max(above.clearance);
                // Each row starts its own clearance past its staff's ink and
                // ends its own before the next staff's; what lies between
                // them is the bare extent of the two sides facing each other.
                own_low - own_high
                    + (below.rise.clearance + between + above.drop.clearance)
                    + (below.rise.extent + below.drop_bare)
                    + (above.rise_bare + above.drop.extent)
            });
            [below_term, above_term, stacked_term]
                .into_iter()
                .flatten()
                .fold(0.0, f32::max)
        } else {
            0.0
        };
        needs[boundary] = intrusion.max(row);
    }
    needs
}

/// What one row of directions on one side of a staff asks of its gap.
#[derive(Clone, Copy)]
struct RowSize {
    /// How far the row reaches up and down from its baseline, with the
    /// clearance of the item that reaches furthest.
    rise: Reach,
    drop: Reach,
    /// The same without any clearance, for where two rows face each other.
    rise_bare: f32,
    drop_bare: f32,
    /// The clearance of the row as a whole: the largest of its items'.
    clearance: f32,
}

impl RowSize {
    fn clearances(self) -> f32 {
        self.rise.clearance + self.drop.clearance
    }

    fn heights(self) -> f32 {
        self.rise.extent + self.drop.extent
    }
}

/// The ink of one system that spans the gap between two staves on purpose,
/// named by identity, so that the needs measured with it do not depend on the
/// gap the system was drawn at.
#[derive(Debug, Clone, Default)]
struct CrossStaff {
    /// Spanners of ties and slurs whose two ends sit on different staves, and
    /// grace slurs reaching another staff, by the id of the grace note they
    /// leave.
    curves: HashSet<Id>,
    /// Tuplets whose number is set against a beam reaching another staff.
    tuplets: HashSet<Id>,
}

/// Whether `mark` is left out of a boundary's needs: a barline, a curve in
/// `cross.curves`, a tuplet number in `cross.tuplets`, a beam of `beam_group`,
/// or a stem ending on one (see [`stem_ends_on`]).
fn spans_the_gap(mark: &Mark, metrics: &Metrics, cross: &CrossStaff, beam_group: &[&Mark]) -> bool {
    match mark.role() {
        MarkRole::Barline => true,
        MarkRole::Tie | MarkRole::Slur => mark
            .source
            .is_some_and(|source| cross.curves.contains(&source.id)),
        MarkRole::Tuplet => mark
            .source
            .is_some_and(|source| cross.tuplets.contains(&source.id)),
        MarkRole::Beam => beam_group.iter().any(|beam| beam.source == mark.source),
        MarkRole::Stem => beam_group
            .iter()
            .any(|beam| stem_ends_on(metrics, beam, mark)),
        _ => false,
    }
}

/// [`staff_ink`] without the ink that spans a gap on purpose and moves with
/// it (see [`spans_the_gap`]): the cross-staff curves, the beams of
/// `beam_group` with the stems that end on them, and the numbers of
/// `cross.tuplets`. Barlines are left out as there.
///
/// A tuplet under a beam that reaches another staff keeps its number on this
/// one, set against the beam, so it moves with the gap; counting it would ask
/// for a gap that grows with every redraw. A bracket on a group with no such
/// beam is set against this staff alone and counts.
///
/// Everything else counts, tuplet brackets and ledgered notes included: they
/// are drawn relative to their own staff, so how far they reach does not
/// depend on the gap. A "mark reaching past the other staff's line" rule would
/// leave out a tuplet bracket that really does cross the staff below.
fn need_ink(
    staff: &StaffLayout,
    metrics: &Metrics,
    cross: &CrossStaff,
    beam_group: &[&Mark],
) -> (f32, f32) {
    let (mut highest, mut lowest) = (staff.top, staff.top + STAFF_SPAN);
    let measures = staff.measures.iter().flat_map(|measure| &measure.marks);
    for mark in measures.chain(staff.marks.iter()) {
        if spans_the_gap(mark, metrics, cross, beam_group) {
            continue;
        }
        let (above, below) = mark_extent(mark, metrics);
        highest = highest.min(above);
        lowest = lowest.max(below);
    }
    (highest, lowest)
}

/// The on-page position a direction's own box is measured from, for the kinds
/// [`dodge_directions`] may move: where the source put the direction, which
/// [`direction_marks`] then aligns the box to. Everything else — a hairpin
/// or a pedal line's position, a chord name's cursor — names a beat rather
/// than a box, and moving it would misname what it marks.
///
/// A dynamic the source gave no alignment stays centred on its note's head,
/// carried by its offset and shift; one with an alignment stands at its
/// position, as does every line of words.
fn direction_reference(anchor: &DirectionAnchor) -> Option<f32> {
    match &anchor.kind {
        DirectionKind::Dynamic(_) if anchor.align.is_none() => {
            Some(anchor.middle + (anchor.moment - anchor.x) + anchor.shift)
        }
        DirectionKind::Dynamic(_) | DirectionKind::Words { .. } => Some(anchor.position()),
        _ => None,
    }
}

/// The marks one direction would draw at `reference`, for the same kinds
/// [`direction_reference`] answers. [`place_directions`] draws every dynamic
/// and line of words through this one builder, so the box a dodge tests
/// against obstacle ink never disagrees with what ends up on the page.
///
/// A dynamic is set from the music font, one glyph per letter: the font has
/// ready-made glyphs for the common marks, but only for those, and spelling
/// every mark out of its letters is what lets an `sfffz` be set at all.
///
/// The box stands on `reference` by the anchor's alignment: starting there,
/// centred on it (the default for a dynamic) or ending there. A dynamic is
/// centred by the summed advance width of its glyphs, not by their ink: the
/// source sets the advance there, and centring the ink does not bring the
/// result closer, because the source's own font leaves the ink off its centre
/// by a different amount for each letter.
fn direction_marks(
    metrics: &Metrics,
    anchor: &DirectionAnchor,
    reference: f32,
    baseline: f32,
) -> Option<Vec<Mark>> {
    match &anchor.kind {
        DirectionKind::Dynamic(text) => {
            let mut marks = Vec::new();
            let share = match anchor.align {
                Some(DirectionAlign::Left) => 0.0,
                Some(DirectionAlign::Right) => 1.0,
                Some(DirectionAlign::Center) | None => 0.5,
            };
            let mut cursor = reference
                - text
                    .chars()
                    .filter_map(dynamic_glyph)
                    .map(|glyph| metrics.width(glyph))
                    .sum::<f32>()
                    * share;
            for glyph in text.chars().filter_map(dynamic_glyph) {
                marks.push(Mark::from(GlyphMark {
                    role: MarkRole::Direction,
                    glyph,
                    position: Point::new(cursor, baseline),
                    scale: 1.0,
                    rotation: 0,
                }));
                cursor += metrics.width(glyph);
            }
            Some(marks)
        }
        DirectionKind::Words { text, italic, bold } => Some(vec![Mark::from(TextMark {
            role: MarkRole::Direction,
            content: text.clone(),
            position: Point::new(reference, baseline),
            size: WORDS_SIZE,
            align: match anchor.align {
                Some(DirectionAlign::Center) => TextAlign::Center,
                Some(DirectionAlign::Right) => TextAlign::End,
                Some(DirectionAlign::Left) | None => TextAlign::Start,
            },
            style: FontStyle {
                italic: *italic,
                bold: *bold,
            },
            family: None,
        })]),
        _ => None,
    }
}

/// Clear space between the boxes of two tiers, in staff spaces: a chosen value,
/// close to the gap between a source's own tiers.
const TIER_GAP: f32 = 0.5;
/// Float noise allowed when comparing box edges for overlap and clearance.
const TIER_EPSILON: f32 = 1e-3;

/// Gives every dynamic and line of words on each side of one staff its `lift`
/// (see [`DirectionAnchor::lift`]).
///
/// Items written at one moment (the same [`DirectionAnchor::moment`]) whose
/// boxes overlap are put in an order, and each takes the nearest tier,
/// [`TIER_GAP`] clear of every item it overlaps that is already placed. Items
/// at different moments never tier, even where their boxes touch: that is a
/// matter of horizontal spacing, and stacking a run of dynamics on successive
/// notes would climb a staircase. Two moments of one long note are different
/// moments, as are two notes. Items written at one moment that the source
/// shifted apart tier only if their shifted boxes still overlap. Items
/// that overlap nothing keep the row's baseline. Of a chain of items each
/// overlapping only its neighbours, those two places apart share a tier.
///
/// Words are also kept off a hairpin: a line of words whose box falls over the
/// span of a hairpin on its side, whatever moment it was written at, stands
/// beyond the wedge as if the wedge were an item already placed on the row.
/// Dynamics do not: a hairpin trims itself around the dynamic on its own end,
/// and lifting that dynamic would break the one line of instruction they read
/// as. A hairpin whose partner is on another system runs to the system's edge
/// as a stub and is not an obstacle.
///
/// The order is the height the source drew each at (the nearer the staff
/// first), when every item of an overlap cluster has one. Heights from
/// different sources are not comparable, so a cluster missing one falls back
/// to the convention: dynamics nearest the staff, bold words (how a tempo mark
/// is usually set) furthest out, source order between equals. The order only
/// fixes the stacking of items that all overlap one another; in a chain a later
/// item may stand nearer the staff than an earlier one it overlaps.
fn assign_tiers(metrics: &Metrics, anchors: &mut [DirectionAnchor]) {
    let moments: Vec<f32> = anchors.iter().map(|anchor| anchor.moment).collect();
    let overlap = |a: &(usize, Rect), b: &(usize, Rect)| {
        (moments[a.0] - moments[b.0]).abs() < TIER_EPSILON
            && a.1.left < b.1.right - TIER_EPSILON
            && b.1.left < a.1.right - TIER_EPSILON
    };
    let pairs = pair_hairpins(anchors);
    // The wedge's lines stand about the centre `emit_hairpins` puts them on.
    let (above, beneath) = metrics.vertical_extent("dynamicPiano");
    let (wedge_centre, wedge_half) = (
        (above + beneath) * 0.5,
        HAIRPIN_SPREAD * 0.5 + metrics.hairpin * 0.5,
    );
    for below in [true, false] {
        // The horizontal span of each wedge on this side, as it is drawn
        // before a dynamic beside an end trims it.
        let wedges: Vec<(f32, f32)> = pairs
            .iter()
            .filter_map(|&(start, stop)| {
                let (start, stop) = (&anchors[start], &anchors[stop?]);
                let end = if stop.position() <= start.position() {
                    stop.end
                } else {
                    stop.position()
                };
                (start.below == below).then_some((start.position(), end))
            })
            .collect();
        let members: Vec<(usize, Rect)> = anchors
            .iter()
            .enumerate()
            .filter(|(_, anchor)| anchor.below == below)
            .filter_map(|(index, anchor)| {
                let reference = direction_reference(anchor)?;
                Some((index, direction_bounds(metrics, anchor, reference, 0.0)))
            })
            .collect();
        // The extent of each box toward and away from the staff, measured
        // from the row's baseline.
        let extent = |top: f32, bottom: f32| {
            if below {
                (-top, bottom)
            } else {
                (bottom, -top)
            }
        };
        let mut extents: Vec<(f32, f32)> = members
            .iter()
            .map(|(_, rect)| extent(rect.top, rect.bottom))
            .collect();
        // The wedges follow the members, so that a constraint can name either
        // by its index in `extents`. They stand on the row, at lift 0.
        let wedge_extent = extent(wedge_centre - wedge_half, wedge_centre + wedge_half);
        extents.extend(wedges.iter().map(|_| wedge_extent));
        // The wedges each member of words falls over, by index in `extents`.
        let wedges_under: Vec<Vec<usize>> = members
            .iter()
            .map(|(index, rect)| {
                if !matches!(anchors[*index].kind, DirectionKind::Words { .. }) {
                    return Vec::new();
                }
                wedges
                    .iter()
                    .enumerate()
                    .filter(|&(_, &(from, to))| {
                        rect.left < to - TIER_EPSILON && from < rect.right - TIER_EPSILON
                    })
                    .map(|(wedge, _)| members.len() + wedge)
                    .collect()
            })
            .collect();
        let mut seen = vec![false; members.len()];
        for start in 0..members.len() {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            let mut cluster = vec![start];
            let mut next = 0;
            while next < cluster.len() {
                let current = cluster[next];
                next += 1;
                for other in 0..members.len() {
                    if !seen[other] && overlap(&members[current], &members[other]) {
                        seen[other] = true;
                        cluster.push(other);
                    }
                }
            }
            if cluster.len() == 1 && wedges_under[cluster[0]].is_empty() {
                continue;
            }
            let by_height = cluster
                .iter()
                .all(|&member| anchors[members[member].0].source_height.is_some());
            // Nearest the staff first: lower above it, higher below it.
            let key = |member: usize| -> (i32, usize) {
                let index = members[member].0;
                let anchor = &anchors[index];
                let rank = match (by_height, anchor.source_height, &anchor.kind) {
                    (true, Some(height), _) => {
                        if below {
                            -height
                        } else {
                            height
                        }
                    }
                    (_, _, DirectionKind::Words { bold, .. }) => 1 + i32::from(*bold),
                    _ => 0,
                };
                (rank, index)
            };
            cluster.sort_by_key(|&member| key(member));
            let mut placed: Vec<(usize, f32)> = Vec::with_capacity(cluster.len());
            for &member in &cluster {
                let (near, far) = extents[member];
                let constraints: Vec<(usize, f32)> = placed
                    .iter()
                    .copied()
                    .filter(|&(other, _)| overlap(&members[member], &members[other]))
                    .chain(wedges_under[member].iter().map(|&wedge| (wedge, 0.0)))
                    .collect();
                // The lowest lift that clears is the row itself or just
                // beyond one of the items it overlaps.
                let mut candidates: Vec<f32> = std::iter::once(0.0)
                    .chain(
                        constraints
                            .iter()
                            .map(|&(other, lift)| lift + extents[other].1 + TIER_GAP + near),
                    )
                    .collect();
                candidates.sort_by(f32::total_cmp);
                let lift = candidates
                    .into_iter()
                    .find(|&lift| {
                        constraints.iter().all(|&(other, other_lift)| {
                            let (other_near, other_far) = extents[other];
                            lift - near >= other_lift + other_far + TIER_GAP - TIER_EPSILON
                                || other_lift - other_near >= lift + far + TIER_GAP - TIER_EPSILON
                        })
                    })
                    .expect("the farthest candidate clears every overlapped item");
                placed.push((member, lift));
            }
            for (member, lift) in placed {
                anchors[members[member].0].lift = lift;
            }
        }
    }
}

/// The box one direction's marks fill at `reference`.
fn direction_bounds(
    metrics: &Metrics,
    anchor: &DirectionAnchor,
    reference: f32,
    baseline: f32,
) -> Rect {
    direction_marks(metrics, anchor, reference, baseline)
        .into_iter()
        .flatten()
        .map(|mark| hit::bounds(&mark, metrics))
        .fold(
            Rect::new(f32::MAX, f32::MAX, f32::MIN, f32::MIN),
            |acc, r| {
                Rect::new(
                    acc.left.min(r.left),
                    acc.top.min(r.top),
                    acc.right.max(r.right),
                    acc.bottom.max(r.bottom),
                )
            },
        )
}

/// The y ink one mark occupies within `x_range`, or `None` where it has none
/// there.
///
/// A beam is a sloped quadrilateral (see `emit_beams`): the box `hit::bounds`
/// answers for it whole climbs or falls across the beam's full width, which
/// overstates what it covers at one direction's narrower x range and would
/// flag a dynamic that in fact sits clear of the beam at its own x. Reading
/// the beam's own two long edges at `x_range`'s bounds avoids that false
/// alarm; every other mark (a stem, a notehead) is thin or upright enough
/// that its plain box already answers this precisely.
fn ink_in_x_range(mark: &Mark, metrics: &Metrics, x_range: (f32, f32)) -> Option<(f32, f32)> {
    let (x0, x1) = x_range;
    if x1 <= x0 {
        return None;
    }
    if let MarkKind::Path(shape) = &mark.kind {
        let points: Vec<Point> = shape.path.commands.iter().flat_map(path_points).collect();
        if points.len() == 4 {
            let edge_y_at = |a: Point, b: Point, x: f32| -> Option<f32> {
                let (lo, hi) = (a.x.min(b.x), a.x.max(b.x));
                if x < lo || x > hi || (b.x - a.x).abs() < f32::EPSILON {
                    return None;
                }
                Some(a.y + (b.y - a.y) * ((x - a.x) / (b.x - a.x)))
            };
            let lo = points[0].x.min(points[1].x).max(x0);
            let hi = points[0].x.max(points[1].x).min(x1);
            if lo > hi {
                return None;
            }
            let mut min_y = f32::MAX;
            let mut max_y = f32::MIN;
            for x in [lo, hi] {
                for (a, b) in [(points[0], points[1]), (points[3], points[2])] {
                    if let Some(y) = edge_y_at(a, b, x) {
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                }
            }
            return (min_y <= max_y).then_some((min_y, max_y));
        }
    }
    let rect = hit::bounds(mark, metrics);
    (rect.right > x0 && rect.left < x1).then_some((rect.top, rect.bottom))
}

/// The leftmost edge, among `obstacles`, that actually overlaps `own` — both
/// in x and in y — or `None` where nothing does.
fn colliding_left_edge(metrics: &Metrics, own: &Rect, obstacles: &[&Mark]) -> Option<f32> {
    obstacles
        .iter()
        .filter_map(|mark| {
            let rect = hit::bounds(mark, metrics);
            if rect.right <= own.left || rect.left >= own.right {
                return None;
            }
            let (top, bottom) = ink_in_x_range(
                mark,
                metrics,
                (own.left.max(rect.left), own.right.min(rect.right)),
            )?;
            (bottom > own.top && top < own.bottom).then_some(rect.left)
        })
        .fold(None, |closest: Option<f32>, left| {
            Some(closest.map_or(left, |c| c.min(left)))
        })
}

/// How far clear a dodged direction's box must stand of the ink it moved for.
const DODGE_CLEARANCE: f32 = 0.3;

/// How many times [`dodge_gap_ink`] retries a shift before giving up on
/// clearing every obstacle: enough for the handful of beam/stem marks one
/// direction's box can plausibly meet.
const DODGE_ATTEMPTS: u8 = 8;

/// Shifts one direction's reference left until its box clears `obstacles`,
/// never letting the box's own left edge pass `floor`, and answers the
/// (possibly unchanged) reference and box it ends up with, and whether that
/// box is actually clear — the caller reads the box's right edge as the next
/// direction's own floor, and falls back to [`dodge_vertically`] where it is
/// not.
///
/// The floor bounds the *box*, not the reference: a dynamic's reference is
/// its middle, so clamping the reference alone would still let a wide mark's
/// left edge cross the floor by half its width. Left only, since that is
/// where the source itself puts a dynamic caught this way, back towards the
/// bar's own start rather than off its note. Where the box cannot clear
/// every obstacle without crossing the floor, the direction is left exactly
/// where it started, at its own unshifted reference and box, and `false` is
/// answered for it: the row's ordinary squeeze or centred placement is not
/// what is left to answer for it any more, now that the caller has a second
/// dodge to try first.
fn dodge_gap_ink(
    metrics: &Metrics,
    anchor: &DirectionAnchor,
    reference: f32,
    baseline: f32,
    obstacles: &[&Mark],
    floor: f32,
) -> (f32, Rect, bool) {
    let original = (
        reference,
        direction_bounds(metrics, anchor, reference, baseline),
    );
    let (mut reference, mut own) = original;
    for _ in 0..DODGE_ATTEMPTS {
        let Some(blocker) = colliding_left_edge(metrics, &own, obstacles) else {
            return (reference, own, true);
        };
        let needed = own.right - (blocker - DODGE_CLEARANCE);
        if needed <= 0.0 {
            return (reference, own, true);
        }
        let shift = needed.min(own.left - floor);
        if shift <= 0.0 {
            break;
        }
        reference -= shift;
        own = Rect::new(own.left - shift, own.top, own.right - shift, own.bottom);
    }
    // Ran out of attempts, or the floor was reached with the box still
    // colliding: undo the dodge rather than leave a partial, still-colliding
    // shift on the page.
    if colliding_left_edge(metrics, &own, obstacles).is_some() {
        return (original.0, original.1, false);
    }
    (reference, own, true)
}

/// Where sliding left cannot clear a direction's box of the beam blocking it
/// (see [`dodge_gap_ink`]), tries moving it vertically instead, at its own
/// original x, into whichever of the two bands the gap has either side of the
/// beam's own ink there has room for it — the one nearer the direction's own
/// staff first. Answers the baseline that clears it, or `None` where neither
/// band does, which leaves the direction exactly where [`dodge_gap_ink`] left
/// it: still on the beam.
///
/// A band's height is read the same x-aware way the beam's own ink is (see
/// `ink_in_x_range`): the *nearer* staff's own ink over the direction's x
/// range, not its whole extent, since only what actually stands in the
/// direction's own path there is in its way. The beam obstacle is one of that
/// staff's own marks in the case its home is on that side (see
/// `is_cross_staff_beam`), and is skipped so it is not counted twice, once as
/// itself and once as the ink shrinking the room either side of it.
///
/// Both edges of a band ask for [`DODGE_CLEARANCE`], not the wider
/// [`INK_CLEARANCE`] two full staves keep between each other: this fallback
/// only ever runs inside a gap that `row_above`/`row_below` already could not
/// give its ordinary clearance ([`direction_clearance`]), so asking a full
/// staff-to-staff clearance of both a beam and a staff squeezed into what is
/// left of it would fail almost everywhere the fallback is needed at all.
#[allow(clippy::too_many_arguments)]
fn dodge_vertically(
    metrics: &Metrics,
    anchor: &DirectionAnchor,
    reference: f32,
    baseline: f32,
    obstacles: &[&Mark],
    own_staff: &StaffLayout,
    own_top: f32,
    far_staff: &StaffLayout,
    far_top: f32,
) -> Option<f32> {
    let own = direction_bounds(metrics, anchor, reference, baseline);
    let x_range = (own.left, own.right);
    let (beam_top, beam_bottom) = obstacles
        .iter()
        .filter_map(|mark| ink_in_x_range(mark, metrics, x_range))
        .fold(None, |acc: Option<(f32, f32)>, (top, bottom)| {
            Some(acc.map_or((top, bottom), |(t, b)| (t.min(top), b.max(bottom))))
        })?;
    let skip_beams: HashSet<Source> = obstacles.iter().filter_map(|mark| mark.source).collect();
    let skip = |mark: &Mark| {
        mark.role() == MarkRole::Beam
            && mark
                .source
                .is_some_and(|source| skip_beams.contains(&source))
    };
    let own_ink = staff_ink_in_x_range(own_staff, metrics, own_top, x_range, skip);
    let far_ink = staff_ink_in_x_range(far_staff, metrics, far_top, x_range, skip);
    let height = own.bottom - own.top;
    let needed = height + 2.0 * DODGE_CLEARANCE;
    // The band nearer the direction's own staff, then the one nearer the
    // other: `anchor.below` says which staff of the pair is which.
    let bands = if anchor.below {
        [(own_ink.1, beam_top), (beam_bottom, far_ink.0)]
    } else {
        [(beam_bottom, own_ink.0), (far_ink.1, beam_top)]
    };
    for (zone_top, zone_bottom) in bands {
        if zone_bottom - zone_top >= needed {
            // Centred in the band, as `row_above`/`row_below` already centre
            // a squeezed row between two staves rather than hug either one.
            let box_top = zone_top + (zone_bottom - zone_top - height) * 0.5;
            return Some(baseline + (box_top - own.top));
        }
    }
    None
}

/// The same ink [`staff_ink`] reads, though with a curve bounded by its
/// control points rather than flattened, restricted to `x_range` the way
/// [`ink_in_x_range`] restricts one mark's own — what [`dodge_vertically`]
/// reads as the room a staff's own ink leaves it, rather than the whole
/// staff's extent, which would count ink far outside the direction's own x
/// as if it stood in its way. `skip` leaves out what the caller is dodging
/// around itself: the very beam [`dodge_vertically`] moves clear of, wherever
/// it happens to be drawn on this staff's own measures as its home (see
/// `is_cross_staff_beam`), since reading it here as well as in the beam's own
/// y-extent would count it twice and close a band that is in fact open; or
/// the ink that spans the gap on purpose (see [`spans_the_gap`]), for a
/// hairpin.
fn staff_ink_in_x_range(
    staff: &StaffLayout,
    metrics: &Metrics,
    staff_top: f32,
    x_range: (f32, f32),
    skip: impl Fn(&Mark) -> bool,
) -> (f32, f32) {
    let (mut highest, mut lowest) = (staff_top, staff_top + STAFF_SPAN);
    let measures = staff.measures.iter().flat_map(|measure| &measure.marks);
    for mark in measures.chain(staff.marks.iter()) {
        if mark.role() == MarkRole::Barline || skip(mark) {
            continue;
        }
        if let Some((above, below)) = ink_in_x_range(mark, metrics, x_range) {
            highest = highest.min(above);
            lowest = lowest.max(below);
        }
    }
    (highest, lowest)
}

/// Where a direction is drawn when nothing dodged it: on its row's baseline,
/// moved out by its lift. Chord names stand on `over`, the row nearest the
/// staff, and are never lifted.
fn undodged_baseline(anchor: &DirectionAnchor, under: f32, over: f32, raised_over: f32) -> f32 {
    match (anchor.below, &anchor.kind) {
        (true, _) => under + anchor.lift,
        (false, DirectionKind::Harmony(_)) => over,
        (false, _) => raised_over - anchor.lift,
    }
}

/// Dodges, for one staff's row, whichever directions' boxes land on a beam
/// that runs between two staves through the gap they were centred in —
/// sliding a box left first (see [`dodge_gap_ink`]), and where that cannot
/// clear it, trying to move it vertically instead (see [`dodge_vertically`]).
///
/// Processed left to right per side (below/above), so an already-dodged
/// direction is what the next one on the same side may not be pushed into.
/// Answers a shifted reference, baseline and box per anchor, `None` where
/// nothing moved — which is every anchor on a row with no such overlap,
/// keeping every existing render exactly as it was.
#[allow(clippy::too_many_arguments)]
fn dodge_directions(
    metrics: &Metrics,
    staff_anchors: &[DirectionAnchor],
    under: f32,
    over: f32,
    obstacles_below: &[&Mark],
    obstacles_above: &[&Mark],
    staves: &[StaffLayout],
    offsets: &[f32],
    top: f32,
    index: usize,
) -> Vec<Option<(f32, f32, Rect)>> {
    let mut shifted = vec![None; staff_anchors.len()];
    let mut order: Vec<usize> = (0..staff_anchors.len())
        .filter(|&i| direction_reference(&staff_anchors[i]).is_some())
        .collect();
    order.sort_by(|&a, &b| {
        direction_reference(&staff_anchors[a])
            .unwrap()
            .total_cmp(&direction_reference(&staff_anchors[b]).unwrap())
    });
    let own_staff = &staves[index];
    let own_top = top + offsets[index];
    // The neighbouring staff either side of `index`, and its own top: what a
    // vertical fallback reads as the far edge of whichever band it tries.
    // Absent at a system's own top or bottom edge, where there is no such
    // staff for a band to open towards.
    let far_below = staves
        .get(index + 1)
        .map(|staff| (staff, top + offsets[index + 1]));
    let far_above = index.checked_sub(1).and_then(|before| {
        staves
            .get(before)
            .map(|staff| (staff, top + offsets[before]))
    });
    let mut last_right = [f32::MIN, f32::MIN];
    for i in order {
        let anchor = &staff_anchors[i];
        let side = usize::from(anchor.below);
        let baseline = if anchor.below {
            under + anchor.lift
        } else {
            over - anchor.lift
        };
        let obstacles = if anchor.below {
            obstacles_below
        } else {
            obstacles_above
        };
        let reference = direction_reference(anchor).unwrap();
        // Only what shares the row's baseline can be pushed into; a lifted
        // item is already clear of it vertically.
        let floor = if anchor.lift == 0.0 {
            anchor.floor.max(last_right[side] + DODGE_CLEARANCE)
        } else {
            anchor.floor
        };
        let (moved, own, cleared) =
            dodge_gap_ink(metrics, anchor, reference, baseline, obstacles, floor);
        let (moved_baseline, own) = if cleared {
            (baseline, own)
        } else {
            let far = if anchor.below { far_below } else { far_above };
            far.and_then(|(far_staff, far_top)| {
                dodge_vertically(
                    metrics, anchor, reference, baseline, obstacles, own_staff, own_top, far_staff,
                    far_top,
                )
            })
            .map(|new_baseline| {
                (
                    new_baseline,
                    direction_bounds(metrics, anchor, reference, new_baseline),
                )
            })
            .unwrap_or((baseline, own))
        };
        if anchor.lift == 0.0 {
            last_right[side] = own.right;
        }
        if (moved - reference).abs() > f32::EPSILON
            || (moved_baseline - baseline).abs() > f32::EPSILON
        {
            shifted[i] = Some((moved, moved_baseline, own));
        }
    }
    shifted
}

/// How far clear of the row the pedal marks sit, away from the staff.
///
/// A row of their own once anything else is written on that row, and the row
/// itself when nothing is: a pedal line hanging two spaces under an empty row
/// reads as belonging to nothing.
fn pedal_offset(metrics: &Metrics, anchors: &[DirectionAnchor], below: bool) -> f32 {
    let occupied = anchors
        .iter()
        .any(|anchor| anchor.below == below && !is_pedal(&anchor.kind));
    if !occupied {
        return 0.0;
    }
    row_extent(metrics, anchors, below, !below, false).extent + PEDAL_ROW
}

fn is_pedal(kind: &DirectionKind) -> bool {
    matches!(
        kind,
        DirectionKind::PedalDown { .. } | DirectionKind::PedalUp | DirectionKind::PedalChange
    )
}

/// Draws the pedal marks of one staff along a row of their own.
///
/// A pedal asked for as a bracket runs from where it goes down to where it
/// comes up, hooked towards the staff at both ends and notched wherever it is
/// retaken; asked for as a sign, it is the word Ped. and the star that cancels
/// it. Which of the two is the source's choice, not the engraver's: they say
/// the same thing, but a reader follows them differently.
fn emit_pedals(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    anchors: &[DirectionAnchor],
    below: bool,
    baseline: f32,
    right: f32,
) {
    // A pedal line is named by where it goes down, which is the first thing in
    // its span, and keeps that name through every retake to where it comes up.
    let mut open: Option<(f32, bool, Source)> = None;
    let mut notches: Vec<f32> = Vec::new();
    let close = |marks: &mut Marks<'_>,
                 open: &mut Option<(f32, bool, Source)>,
                 to: f32,
                 notches: &mut Vec<f32>| {
        if let Some((from, line, source)) = open.take() {
            push_pedal(
                &mut marks.on(source),
                metrics,
                from,
                to,
                baseline,
                below,
                line,
                notches,
            );
            notches.clear();
        }
    };
    for anchor in anchors.iter().filter(|anchor| anchor.below == below) {
        match anchor.kind {
            DirectionKind::PedalDown { line } => {
                close(marks, &mut open, anchor.position(), &mut notches);
                open = Some((anchor.position(), line, anchor.source));
            }
            DirectionKind::PedalChange => notches.push(anchor.position()),
            DirectionKind::PedalUp => close(marks, &mut open, anchor.position(), &mut notches),
            _ => {}
        }
    }
    // Still down at the end of the system: it carries on onto the next one.
    close(marks, &mut open, right, &mut notches);
}

#[allow(clippy::too_many_arguments)]
fn push_pedal(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    from: f32,
    to: f32,
    baseline: f32,
    below: bool,
    line: bool,
    notches: &[f32],
) {
    if !line {
        // The word sits under where the pedal goes down and the star under
        // where it comes up; nothing joins them.
        for (glyph, x) in [("keyboardPedalPed", from), ("keyboardPedalUp", to)] {
            marks.push(GlyphMark {
                role: MarkRole::Pedal,
                glyph,
                position: Point::new(x, baseline),
                scale: 1.0,
                rotation: 0,
            });
        }
        return;
    }
    if to <= from {
        return;
    }

    let mut push = |a: Point, b: Point| {
        marks.push(LineMark {
            role: MarkRole::Pedal,
            from: a,
            to: b,
            thickness: metrics.hairpin,
        });
    };
    // Hooks turn towards the staff at both ends, which is what makes the line
    // read as a bracket holding the passage rather than as an underline. Which
    // way that is depends on the side the row sits on: a pedal above a staff
    // hooks downwards, or the bracket would point away from the music it holds.
    let hook = if below { -PEDAL_HOOK } else { PEDAL_HOOK };
    push(
        Point::new(from, baseline + hook),
        Point::new(from, baseline),
    );
    push(Point::new(to, baseline + hook), Point::new(to, baseline));

    // The line is broken by a notch wherever the pedal is retaken. A notch is
    // held inside the bracket rather than dropped when it lands on an end or
    // hard against the one before it: a retake the reader cannot see is worse
    // than one drawn a little out of place. A bracket with no room for even one
    // is drawn plain.
    let notches = if to - from < 2.0 * PEDAL_NOTCH_HALF {
        &[][..]
    } else {
        notches
    };
    let mut cursor = from;
    for notch in notches {
        let notch = notch.clamp(from + PEDAL_NOTCH_HALF, to - PEDAL_NOTCH_HALF);
        let (left, right) = (notch - PEDAL_NOTCH_HALF, notch + PEDAL_NOTCH_HALF);
        if left < cursor {
            continue;
        }
        // The notch turns the same way the hooks do, for the same reason.
        let peak = if below { -PEDAL_NOTCH } else { PEDAL_NOTCH };
        push(Point::new(cursor, baseline), Point::new(left, baseline));
        push(
            Point::new(left, baseline),
            Point::new(notch, baseline + peak),
        );
        push(
            Point::new(notch, baseline + peak),
            Point::new(right, baseline),
        );
        cursor = right;
    }
    if cursor < to {
        push(Point::new(cursor, baseline), Point::new(to, baseline));
    }
}

/// Joins the collected hairpin ends into wedges.
///
/// A hairpin shares the row its dynamics are on and is centred on their
/// letters, so that a `p` opening into an `f` reads as one line of instruction
/// rather than three. One whose partner is on another system runs to the edge,
/// as a tie does.
///
/// [`dodge_directions`] leaves a wedge alone: it names a span of beats, not a
/// box that may slide. In a gap that holds a cross-staff beam
/// (`obstacles_below` and `obstacles_above`, as for the dodge) it is instead
/// moved vertically, and only where its row puts it on that beam, on a stem
/// ending on it, or on ink of either staff. It spans more than a dynamic
/// does, so it meets more.
#[allow(clippy::too_many_arguments)]
fn emit_hairpins(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    anchors: &[DirectionAnchor],
    dynamic_boxes: &[DynamicBox],
    under: f32,
    over: f32,
    obstacles_below: &[&Mark],
    obstacles_above: &[&Mark],
    staves: &[StaffLayout],
    offsets: &[f32],
    top: f32,
    index: usize,
    left: f32,
    right: f32,
    cross: &CrossStaff,
) {
    let row_of = |below: bool| {
        let (above, beneath) = metrics.vertical_extent("dynamicPiano");
        (if below { under } else { over }) + (above + beneath) * 0.5
    };
    let half = HAIRPIN_SPREAD * 0.5 + metrics.hairpin * 0.5;
    let centre = |below: bool, from: f32, to: f32| {
        let row = row_of(below);
        let beams = if below {
            obstacles_below
        } else {
            obstacles_above
        };
        // The staff across the gap; a row outside the staves has none, and no
        // beam to meet.
        let far = if below {
            index + 1
        } else {
            index.wrapping_sub(1)
        };
        let Some(far_staff) = staves.get(far).filter(|_| !beams.is_empty()) else {
            return row;
        };
        // The span `push_hairpin` draws, and the box it fills.
        let x_range = (from, to);
        let (own_top, far_top) = (top + offsets[index], top + offsets[far]);
        let spans = |mark: &Mark| spans_the_gap(mark, metrics, cross, beams);
        let own_ink = staff_ink_in_x_range(&staves[index], metrics, own_top, x_range, spans);
        let far_ink = staff_ink_in_x_range(far_staff, metrics, far_top, x_range, spans);
        let beam_ink: Vec<(f32, f32)> = beams
            .iter()
            .filter_map(|beam| ink_in_x_range(beam, metrics, x_range))
            .collect();
        // The stems of either staff that end on the beams: with the beams,
        // what `spans_the_gap` leaves out of the two staves' ink above. The x
        // test comes first, as it is far cheaper than `stem_ends_on`.
        let stem_ink: Vec<(f32, f32)> = [&staves[index], far_staff]
            .into_iter()
            .flat_map(|staff| staff.measures.iter().flat_map(|measure| &measure.marks))
            .filter(|mark| mark.role() == MarkRole::Stem)
            .filter_map(|mark| {
                let ink = ink_in_x_range(mark, metrics, x_range)?;
                beams
                    .iter()
                    .any(|beam| stem_ends_on(metrics, beam, mark))
                    .then_some(ink)
            })
            .collect();
        let (box_top, box_bottom) = (row - half, row + half);
        let (own_edge, far_edge) = if below {
            (own_ink.1, far_ink.0)
        } else {
            (own_ink.0, far_ink.1)
        };
        let collides = beam_ink
            .iter()
            .chain(&stem_ink)
            .any(|&(ink_top, ink_bottom)| ink_bottom > box_top && ink_top < box_bottom)
            || if below {
                box_top < own_edge || box_bottom > far_edge
            } else {
                box_bottom > own_edge || box_top < far_edge
            };
        if !collides {
            return row;
        }
        // The band on its own staff's side of the beams: from that staff's ink
        // to the nearer of the first beam and the far staff's ink. Stems do
        // not bound it: a far-staff stem starts at its beam, and an own-staff
        // stem crosses the whole band, so no place avoids it.
        let (zone_top, zone_bottom) = if below {
            let edge = beam_ink
                .iter()
                .map(|&(ink_top, _)| ink_top)
                .fold(far_edge, f32::min);
            (own_edge, edge)
        } else {
            let edge = beam_ink
                .iter()
                .map(|&(_, ink_bottom)| ink_bottom)
                .fold(far_edge, f32::max);
            (edge, own_edge)
        };
        if zone_bottom - zone_top < 2.0 * (half + DODGE_CLEARANCE) {
            // Squeezed: centred, as `row_above` and `row_below` do.
            (zone_top + zone_bottom) * 0.5
        } else if below {
            zone_top + DODGE_CLEARANCE + half
        } else {
            zone_bottom - DODGE_CLEARANCE - half
        }
    };
    // A hairpin end that shares its event and side with a dynamic stays
    // clear of the dynamic's box wherever a dodge left it, `HAIRPIN_GAP` from
    // the letters, but only when the dynamic stands on the end's outer side:
    // a start written after the letters, or a stop written before them, is at
    // its own moment. Trimming the stop of a hairpin that opens and closes
    // inside one long note against a dynamic at the note's start would put it
    // left of its start. The event's id alone can be unassigned and shared,
    // so the event's x is compared too.
    let own_edge = |anchor: &DirectionAnchor, start: bool| {
        let position = anchor.position();
        dynamic_boxes
            .iter()
            .rev()
            .find(|dynamic| dynamic.id == anchor.source.id && dynamic.below == anchor.below)
            .filter(|dynamic| dynamic.x == anchor.x)
            .map_or(position, |dynamic| {
                if start && dynamic.moment <= anchor.moment {
                    position.max(dynamic.drawn.right + HAIRPIN_GAP)
                } else if !start && dynamic.moment >= anchor.moment {
                    position.min(dynamic.drawn.left - HAIRPIN_GAP)
                } else {
                    position
                }
            })
    };
    // The same clearance from the dynamics of other events, which a letter
    // that overhangs its event reaches: a stop at a barline, say, against
    // the next bar's `ff`. Only boxes on the wedge's row count; a dynamic
    // lifted to another tier is off its line.
    let clear_of_neighbours = |anchor: &DirectionAnchor, position: f32, start: bool| {
        let row = row_of(anchor.below);
        trim_to_dynamics(
            dynamic_boxes,
            anchor.below,
            (row - half, row + half),
            anchor.moment,
            position,
            start,
        )
    };
    let pairs = pair_hairpins(anchors);
    let mut used = vec![false; anchors.len()];
    for &(_, stop) in &pairs {
        if let Some(stop) = stop {
            used[stop] = true;
        }
    }

    for (index, stop) in pairs {
        let anchor = &anchors[index];
        let DirectionKind::HairpinStart { shape, .. } = anchor.kind else {
            unreachable!("a pair starts at a hairpin start");
        };
        let stop = stop.map(|other| &anchors[other]);
        let own_start = own_edge(anchor, true);
        let trimmed_start = clear_of_neighbours(anchor, own_start, true);
        // A neighbour's trim that would leave the stop at or before the start
        // turns the wedge round, so it is dropped: the stop's first, then the
        // start's.
        let (start, end) = match stop {
            // Closed where it opened, which an import does where the source
            // put both ends inside one long note: it spans that note rather
            // than nothing.
            Some(candidate) if candidate.position() <= anchor.position() => {
                (trimmed_start, candidate.end)
            }
            Some(candidate) => {
                let own_stop = own_edge(candidate, false);
                let trimmed_stop = clear_of_neighbours(candidate, own_stop, false);
                if trimmed_stop > trimmed_start {
                    (trimmed_start, trimmed_stop)
                } else if own_stop > trimmed_start {
                    (trimmed_start, own_stop)
                } else {
                    (own_start, own_stop)
                }
            }
            None => (
                trimmed_start,
                (trimmed_start + HAIRPIN_STUB).min(right - HAIRPIN_GAP),
            ),
        };
        push_hairpin(
            &mut marks.on(anchor.source),
            metrics,
            shape,
            start,
            end,
            centre(anchor.below, start, end),
        );
    }

    // Whatever closed without opening began on the previous system.
    for (index, anchor) in anchors.iter().enumerate() {
        if used[index] || !matches!(anchor.kind, DirectionKind::HairpinStop { .. }) {
            continue;
        }
        let start = (anchor.position() - HAIRPIN_STUB).max(left + HAIRPIN_GAP);
        let own_stop = own_edge(anchor, false);
        let trimmed_stop = clear_of_neighbours(anchor, own_stop, false);
        let stop = if trimmed_stop > start {
            trimmed_stop
        } else {
            own_stop
        };
        // Which way it opened is only known where it opened, and that is on
        // another system; a hairpin arriving from off the page is read as
        // still doing whatever it was doing, so it keeps widening.
        // Named by its closing mark, since the opening one that a span is
        // otherwise named by is on another system.
        push_hairpin(
            &mut marks.on(anchor.source),
            metrics,
            Hairpin::Crescendo,
            start,
            stop,
            centre(anchor.below, start, stop),
        );
    }
}

/// Moves a hairpin end at `position` clear of the boxes in `dynamics` on its
/// outer side: a start right of every dynamic at or before `moment`, a stop
/// left of every one at or after it, `HAIRPIN_GAP` from the letters. Only the
/// boxes that reach into `rows`, the wedge's vertical span, are met; one
/// lifted to another tier does not touch the wedge.
fn trim_to_dynamics(
    dynamics: &[DynamicBox],
    below: bool,
    rows: (f32, f32),
    moment: f32,
    position: f32,
    start: bool,
) -> f32 {
    dynamics
        .iter()
        .filter(|dynamic| {
            dynamic.below == below && dynamic.drawn.bottom > rows.0 && dynamic.drawn.top < rows.1
        })
        .fold(position, |position, dynamic| {
            if start && dynamic.moment <= moment {
                position.max(dynamic.drawn.right + HAIRPIN_GAP)
            } else if !start && dynamic.moment >= moment {
                position.min(dynamic.drawn.left - HAIRPIN_GAP)
            } else {
                position
            }
        })
}

/// Pairs each hairpin start of one staff with the stop that closes it: the
/// first unused stop of its number after it, or `None` where the partner is on
/// another system. Pairs come in the order of the starts.
///
/// Paired by number alone: a source may put a placement on the closing mark
/// that it did not put on the opening one, and which side the hairpin belongs
/// on is settled where it opens. [`emit_hairpins`] draws these pairs and
/// [`assign_tiers`] keeps words off them, so the two must read the same ones.
fn pair_hairpins(anchors: &[DirectionAnchor]) -> Vec<(usize, Option<usize>)> {
    let mut used = vec![false; anchors.len()];
    let mut pairs = Vec::new();
    for (index, anchor) in anchors.iter().enumerate() {
        let DirectionKind::HairpinStart { number, .. } = anchor.kind else {
            continue;
        };
        let stop = (index + 1..anchors.len()).find(|&other| {
            !used[other]
                && matches!(anchors[other].kind, DirectionKind::HairpinStop { number: n } if n == number)
        });
        if let Some(stop) = stop {
            used[stop] = true;
        }
        pairs.push((index, stop));
    }
    pairs
}

/// Draws one wedge as its two lines.
fn push_hairpin(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    shape: Hairpin,
    from: f32,
    to: f32,
    centre: f32,
) {
    if to <= from {
        return;
    }
    let half = HAIRPIN_SPREAD * 0.5;
    // The point is at the quiet end and the opening at the loud one.
    let (point, open) = match shape {
        Hairpin::Crescendo => (from, to),
        Hairpin::Diminuendo => (to, from),
    };
    for side in [-1.0, 1.0] {
        marks.push(LineMark {
            role: MarkRole::Hairpin,
            from: Point::new(point, centre),
            to: Point::new(open, centre + side * half),
            thickness: metrics.hairpin,
        });
    }
}

/// The sign an octave line opens with, clamped to what Bravura draws: past
/// two octaves there is no third glyph, so a deeper shift reads as the
/// deepest one there is rather than nothing at all.
fn octave_sign_glyph(octaves: i8) -> &'static str {
    let above = octaves >= 0;
    match (octaves.unsigned_abs().clamp(1, 3), above) {
        (1, true) => "ottavaAlta",
        (1, false) => "ottavaBassaVb",
        (2, true) => "quindicesimaAlta",
        (2, false) => "quindicesimaBassa",
        (3, true) => "ventiduesimaAlta",
        (3, false) => "ventiduesimaBassa",
        _ => unreachable!("magnitude was just clamped to 1..=3"),
    }
}

/// Joins the collected octave-line ends into signs, dashes and hooks.
///
/// A line whose partner is on another system is drawn as a stub, the same way
/// a tie or a hairpin is: a start with no stop runs to the system's edge with
/// no hook, since the line keeps going; a stop with no start opens at the
/// music's own left edge with no sign, since where it opened is off the page.
fn emit_octave_lines(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    anchors: &[OctaveAnchor],
    ink: (f32, f32),
    left: f32,
    right: f32,
) {
    let (highest, lowest) = ink;
    let mut used = vec![false; anchors.len()];

    for (index, anchor) in anchors.iter().enumerate() {
        if !anchor.starts {
            continue;
        }
        // Both ends name the line, so the partner is looked up rather than
        // guessed at from position alone.
        let partner = anchors.iter().enumerate().find(|(other, candidate)| {
            *other != index
                && !used[*other]
                && !candidate.starts
                && candidate.spanner == anchor.spanner
        });
        let (end, hook) = match partner {
            Some((other, candidate)) => {
                used[other] = true;
                (candidate.x, true)
            }
            None => (right, false),
        };
        push_octave_line(
            marks,
            metrics,
            anchor.spanner,
            anchor.octaves,
            anchor.x,
            end,
            true,
            hook,
            highest,
            lowest,
        );
    }

    // Whatever stopped without a start began on the previous system.
    for (index, anchor) in anchors.iter().enumerate() {
        if used[index] || anchor.starts {
            continue;
        }
        push_octave_line(
            marks,
            metrics,
            anchor.spanner,
            anchor.octaves,
            left,
            anchor.x,
            false,
            true,
            highest,
            lowest,
        );
    }
}

/// Draws one octave line's sign, dashes and hook.
///
/// `sign` and `hook` are asked for separately because either end may be the
/// one missing from this system: a line arriving from a previous one has a
/// hook but no sign, and one continuing onto the next has a sign but no hook.
#[allow(clippy::too_many_arguments)]
fn push_octave_line(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    spanner: Id,
    octaves: i8,
    from: f32,
    to: f32,
    sign: bool,
    hook: bool,
    highest: f32,
    lowest: f32,
) {
    let mut marks = marks.on(Source::new(spanner));
    let above = octaves > 0;
    let glyph = octave_sign_glyph(octaves);
    let (glyph_above, glyph_below) = metrics.vertical_extent(glyph);
    let y = if above {
        highest - OCTAVE_LINE_GAP - glyph_below
    } else {
        lowest + OCTAVE_LINE_GAP - glyph_above
    };
    let line_y = y + (glyph_above + glyph_below) * 0.5;

    let dashes_from = if sign {
        let (_, glyph_right) = metrics.horizontal_extent(glyph);
        marks.push(GlyphMark {
            role: MarkRole::OctaveLine,
            glyph,
            position: Point::new(from, y),
            scale: 1.0,
            rotation: 0,
        });
        from + glyph_right + OCTAVE_DASH_GAP
    } else {
        from
    };

    let mut cursor = dashes_from;
    while cursor < to {
        let end = (cursor + OCTAVE_DASH).min(to);
        marks.push(LineMark {
            role: MarkRole::OctaveLine,
            from: Point::new(cursor, line_y),
            to: Point::new(end, line_y),
            thickness: metrics.hairpin,
        });
        cursor += OCTAVE_DASH + OCTAVE_DASH_GAP;
    }

    if hook {
        // Turns towards the staff: downwards from a line sitting above it,
        // upwards from one sitting below.
        let turn = if above { OCTAVE_HOOK } else { -OCTAVE_HOOK };
        marks.push(LineMark {
            role: MarkRole::OctaveLine,
            from: Point::new(to, line_y),
            to: Point::new(to, line_y + turn),
            thickness: metrics.hairpin,
        });
    }
}

/// Joins the collected wavy-line ends into rows of wiggles; the pairing is
/// the octave line's: a start finds the unused stop of the same spanner, a
/// start with no stop runs to `right`, and a stop with no start begins at
/// `left` and uses the stop's own `middle` rather than a start's.
///
/// `passing_through` is drawn independently of the anchor pairing above: a
/// line whose range strictly contains this system has no end here to anchor
/// on, so it is drawn `left..right` at the bare staff edge — a line's height
/// is set by its ends, not raised over a chord in between, so a system with
/// no end of its own has nothing else to set it by, same as an anchored end
/// with no `tr`.
fn emit_trill_lines(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    anchors: &[TrillAnchor],
    passing_through: &[&TrillSpan],
    staff_top: f32,
    left: f32,
    right: f32,
) {
    let mut used = vec![false; anchors.len()];

    for (index, anchor) in anchors.iter().enumerate() {
        if !anchor.starts {
            continue;
        }
        let partner = anchors.iter().enumerate().find(|(other, candidate)| {
            *other != index
                && !used[*other]
                && !candidate.starts
                && candidate.spanner == anchor.spanner
        });
        let to = match partner {
            Some((other, candidate)) => {
                used[other] = true;
                candidate.x
            }
            None => right,
        };
        push_trill_line(marks, metrics, anchor.spanner, anchor.x, to, anchor.middle);
    }

    // Whatever stopped without a start began on the previous system.
    for (index, anchor) in anchors.iter().enumerate() {
        if used[index] || anchor.starts {
            continue;
        }
        push_trill_line(
            marks,
            metrics,
            anchor.spanner,
            left,
            anchor.x,
            anchor.middle,
        );
    }

    for span in passing_through {
        let limit = outward_limit(
            metrics,
            span.above,
            staff_top,
            (staff_top, staff_top + STAFF_SPAN),
            false,
            None,
        );
        let (_, extent) =
            place_outside(metrics, "wiggleTrill", 1.0, span.above, limit, ORNAMENT_GAP);
        let middle = (extent.0 + extent.1) * 0.5;
        push_trill_line(marks, metrics, span.spanner, left, right, middle);
    }
}

/// Draws one trill line's wiggles between `from` and `to`, as many whole
/// `wiggleTrill` glyphs as fit; none at all when there is no room for one.
fn push_trill_line(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    spanner: Id,
    from: f32,
    to: f32,
    middle: f32,
) {
    let (above, below) = metrics.vertical_extent("wiggleTrill");
    let y = middle - (above + below) * 0.5;
    // A wiggle's ink reaches beyond its own advance width on both sides
    // (Bravura's `wiggleTrill` is wider than it is stepped), so the first
    // glyph is placed to bring the ink itself to `from`, and the loop stops
    // once the next one's ink would pass `to`, rather than its origin.
    let (left, right) = metrics.horizontal_extent("wiggleTrill");
    let mut marks = marks.on(Source::new(spanner));
    let mut x = from - left;
    while x + right <= to {
        marks.push(GlyphMark {
            role: MarkRole::TrillLine,
            glyph: "wiggleTrill",
            position: Point::new(x, y),
            scale: 1.0,
            rotation: 0,
        });
        x += WIGGLE_ADVANCE;
    }
}

/// The baseline of the row under a staff.
///
/// It sits below that staff's ink and above the next staff's, every item of the
/// row keeping its own clearance from both (see [`Reach`]): the baseline is the
/// lowest the ink above allows (`lowest` plus the furthest any item reaches up
/// from it with its clearance) and no lower than the ink below allows (`limit`
/// less the furthest any reaches down, likewise). Where the two leave less room
/// than the row needs, the row is centred in what there is, so that whatever it
/// touches it touches equally.
///
/// `lowest` is the ink the row starts below: the staff's whole ink for a row
/// under the last staff, the same less the ink spanning the gap for a gap with
/// a cross-staff beam, else only what lies within the row's columns (see
/// [`own_low_under`]).
///
/// `next_highest` is the next staff's topmost ink, only within the columns the
/// row occupies, so a high note elsewhere on the line does not squeeze it. On a
/// gap with a cross-staff beam the ink spanning the gap is left out; a row
/// with no items on that side reads the whole staff.
fn row_below(
    metrics: &Metrics,
    anchors: &[DirectionAnchor],
    lowest: f32,
    next_highest: Option<f32>,
) -> f32 {
    let rises = side_extent(metrics, anchors, true, true, true);
    let drops = side_extent(metrics, anchors, true, false, true);
    let first_free = lowest + rises.clearance;
    let start = match next_highest {
        Some(limit) if limit - drops.clearance - first_free < rises.extent + drops.extent => {
            (first_free + limit - drops.clearance - rises.extent - drops.extent) * 0.5
        }
        _ => first_free,
    };
    start + rises.extent
}

/// The same above a staff, kept clear of the staff before it. `highest` is
/// read as `lowest` is for [`row_below`], see [`own_high_over`].
fn row_above(
    metrics: &Metrics,
    anchors: &[DirectionAnchor],
    highest: f32,
    previous_lowest: Option<f32>,
) -> f32 {
    let rises = side_extent(metrics, anchors, false, true, true);
    let drops = side_extent(metrics, anchors, false, false, true);
    let last_free = highest - drops.clearance;
    let end = match previous_lowest {
        Some(limit) if last_free - (limit + rises.clearance) < rises.extent + drops.extent => {
            (last_free + limit + rises.clearance + rises.extent + drops.extent) * 0.5
        }
        _ => last_free,
    };
    end - drops.extent
}

/// How far one staff's music reaches above and below, staff lines included.
///
/// Barlines are left out: a barline joining two staves of a part runs the whole
/// way down to the next one, and nothing written beside the notes has to clear
/// a line it merely crosses.
fn staff_ink(staff: &StaffLayout, metrics: &Metrics, staff_top: f32) -> (f32, f32) {
    let (mut highest, mut lowest) = (staff_top, staff_top + STAFF_SPAN);
    let measures = staff.measures.iter().flat_map(|measure| &measure.marks);
    for mark in measures.chain(staff.marks.iter()) {
        if mark.role() == MarkRole::Barline {
            continue;
        }
        let (above, below) = mark_extent(mark, metrics);
        highest = highest.min(above);
        lowest = lowest.max(below);
    }
    (highest, lowest)
}

/// The lowest ink of `staff` that a row below it, drawn over `footprint`'s
/// columns, stands clear of, in page y: `skyline`'s lowest ink in those columns,
/// never above the staff's bottom line, and never above any verse of the staff
/// anywhere on the line. A verse runs the width of the system, so a row set
/// between its syllables would read as part of it. `reaching` is the ink of
/// other staves that hangs over the staff's bottom line (see [`reaching_ink`]),
/// which the row has to clear in the same columns.
fn own_low_under(
    staff: &StaffLayout,
    metrics: &Metrics,
    skyline: &Skyline,
    reaching: &Skyline,
    footprint: &Skyline,
) -> f32 {
    let bottom_line = staff.top + STAFF_SPAN;
    let measures = staff.measures.iter().flat_map(|measure| &measure.marks);
    let verses = measures
        .chain(staff.marks.iter())
        .filter(|mark| mark.role() == MarkRole::Lyric)
        .map(|mark| mark_extent(mark, metrics).1)
        .fold(bottom_line, f32::max);
    let own = skyline
        .lowest_where(footprint)
        .map_or(bottom_line, |y| y.max(bottom_line));
    let others = reaching.lowest_where(footprint).unwrap_or(bottom_line);
    own.max(others).max(verses)
}

/// The topmost ink of `staff` that a row above it, drawn over `footprint`'s
/// columns, stands clear of, in page y: `skyline`'s highest ink in those
/// columns, never below the staff's top line. `reaching` is the ink of other
/// staves that hangs over the staff's top line.
fn own_high_over(
    staff: &StaffLayout,
    skyline: &Skyline,
    reaching: &Skyline,
    footprint: &Skyline,
) -> f32 {
    let own = skyline
        .highest_where(footprint)
        .map_or(staff.top, |y| y.min(staff.top));
    let others = reaching.highest_where(footprint).unwrap_or(staff.top);
    own.min(others)
}

/// The marks stored on other staves that lie across `staff`'s top line (`above`)
/// or bottom line, from the system's staves other than `staff` and the one
/// that borders the same side of it.
///
/// A curve leaving one staff for another is stored on the staff it leaves, but
/// may arch over the staff it arrives at. A row on that side of the arriving
/// staff reads that staff's own marks and, as its far side, the neighbour's,
/// so it would otherwise stand through the curve. The neighbour's own ink is
/// left out because the row is already fitted against it as the far side.
fn reaching_ink<'a>(
    staves: &'a [StaffLayout],
    metrics: &Metrics,
    staff: usize,
    above: bool,
) -> Vec<&'a Mark> {
    let line = if above {
        staves[staff].top
    } else {
        staves[staff].top + STAFF_SPAN
    };
    let neighbour = if above {
        staff.checked_sub(1)
    } else {
        Some(staff + 1)
    };
    staves
        .iter()
        .enumerate()
        .filter(|(other, _)| *other != staff && Some(*other) != neighbour)
        .flat_map(|(_, other)| {
            other
                .measures
                .iter()
                .flat_map(|measure| &measure.marks)
                .chain(other.marks.iter())
        })
        .filter(|mark| mark.role() != MarkRole::Barline)
        .filter(|mark| {
            let (high, low) = mark_extent(mark, metrics);
            high < line && low > line
        })
        .collect()
}

/// How far one side of a staff is written on, the pedal row included.
///
/// Measured from the baseline the dynamics share, either upwards or downwards.
/// With `cleared`, each item also keeps its own clearance from the ink beyond
/// (see [`Reach`]); without it the clearance is nothing and `extent` is how far
/// the side is written on.
fn side_extent(
    metrics: &Metrics,
    anchors: &[DirectionAnchor],
    below: bool,
    rising: bool,
    cleared: bool,
) -> Reach {
    let row = row_extent(metrics, anchors, below, rising, cleared);
    let pedals = anchors
        .iter()
        .any(|anchor| anchor.below == below && is_pedal(&anchor.kind));
    let reach = if !pedals {
        row
    } else {
        // The room a pedal row of its own takes has to be asked for here, or
        // the staff beyond would sit on top of it. Its hooks turn back
        // towards the staff, so the line itself is the furthest the row
        // reaches away from the music, whichever side it is on.
        let away = Reach {
            clearance: if cleared { DYNAMIC_CLEARANCE } else { 0.0 },
            extent: pedal_offset(metrics, anchors, below),
        };
        match (below, rising) {
            (true, false) | (false, true) => row.or_further(away),
            _ => row,
        }
    };
    // The chord names sit on the row nearest the staff, so everything else
    // above the staff reaches further out by the room they take; with
    // nothing else above, the chord names are the whole of it.
    let lift = harmony_lift(metrics, anchors);
    if below || !rising || lift == 0.0 {
        return reach;
    }
    let others: Vec<DirectionAnchor> = anchors
        .iter()
        .filter(|anchor| !matches!(anchor.kind, DirectionKind::Harmony(_)))
        .cloned()
        .collect();
    let rest = side_extent(metrics, &others, below, rising, cleared);
    let names = Reach {
        clearance: if cleared { DIRECTION_GAP } else { 0.0 },
        extent: harmony_rise(metrics, anchors),
    };
    if rest.extent > 0.0 {
        rest.pushed_out(lift).or_further(names)
    } else {
        names
    }
}

/// How far the other above-placed directions rise to clear the chord names:
/// nothing when the staff has none above it in this system.
fn harmony_lift(metrics: &Metrics, anchors: &[DirectionAnchor]) -> f32 {
    let rise = harmony_rise(metrics, anchors);
    if rise == 0.0 {
        return 0.0;
    }
    // The words' descenders hang towards the chord names, so the gap is
    // kept between the two inks, not between the baselines.
    let drop = anchors
        .iter()
        .filter(|anchor| !anchor.below && !matches!(anchor.kind, DirectionKind::Harmony(_)))
        .map(|anchor| {
            // Only the box's height matters here; hairpins and pedals have no
            // box and so no reference.
            let reference = direction_reference(anchor).unwrap_or(anchor.moment);
            direction_bounds(metrics, anchor, reference, 0.0).bottom - anchor.lift
        })
        .fold(0.0, f32::max);
    rise + HARMONY_ROW_GAP + drop
}

/// How far the above-placed chord names' ink rises over their baseline, an
/// accidental glyph standing over the letters included; nothing without any.
fn harmony_rise(metrics: &Metrics, anchors: &[DirectionAnchor]) -> f32 {
    anchors
        .iter()
        .filter(|anchor| !anchor.below)
        .map(|anchor| match &anchor.kind {
            DirectionKind::Harmony(harmony) => harmony_ink_rise(metrics, harmony),
            _ => 0.0,
        })
        .fold(0.0, f32::max)
}

/// How far one chord name's ink rises over its baseline: the letters' cap
/// height, or an accidental glyph where it stands taller.
fn harmony_ink_rise(metrics: &Metrics, harmony: &otofu_model::Harmony) -> f32 {
    crate::harmony::spell(harmony)
        .iter()
        .map(|run| match run {
            crate::harmony::SymbolRun::Text(_) => HARMONY_SIZE,
            crate::harmony::SymbolRun::Glyph(glyph) => -metrics.vertical_extent(glyph).0,
        })
        .fold(0.0, f32::max)
}

/// How far a row reaches from its baseline in one direction: the `extent` of
/// the item that reaches furthest, and the `clearance` that item keeps from
/// the ink beyond.
///
/// With no clearance counted this is the bare extent. With it, the item that
/// binds is the one whose extent and clearance together reach furthest, so a
/// row of several kinds stands where each of its items clears the ink by its
/// own clearance. The two parts are kept apart so that a row of one kind, whose
/// items all share one clearance, is placed by the very arithmetic it always
/// was.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Reach {
    clearance: f32,
    extent: f32,
}

impl Reach {
    fn total(self) -> f32 {
        self.clearance + self.extent
    }

    /// The one that reaches further; `self` on a tie.
    fn or_further(self, other: Reach) -> Reach {
        if other.total() > self.total() {
            other
        } else {
            self
        }
    }

    /// The same, reaching `by` further from the baseline.
    fn pushed_out(self, by: f32) -> Reach {
        Reach {
            extent: self.extent + by,
            ..self
        }
    }
}

/// How close one kind of direction stands to the ink beside its row.
fn direction_clearance(kind: &DirectionKind) -> f32 {
    match kind {
        DirectionKind::Words { .. } | DirectionKind::Harmony(_) => DIRECTION_GAP,
        DirectionKind::HairpinStart { .. } | DirectionKind::HairpinStop { .. } => HAIRPIN_CLEARANCE,
        DirectionKind::Dynamic(_)
        | DirectionKind::PedalDown { .. }
        | DirectionKind::PedalUp
        | DirectionKind::PedalChange => DYNAMIC_CLEARANCE,
    }
}

/// The clearance of the row on one side of a staff: the largest any of its
/// items keeps, or nothing for a side with no row.
fn row_clearance(anchors: &[DirectionAnchor], below: bool) -> f32 {
    anchors
        .iter()
        .filter(|anchor| anchor.below == below)
        .map(|anchor| direction_clearance(&anchor.kind))
        .fold(0.0, f32::max)
}

/// The same, counting only what is written on the row itself, and with each
/// item's clearance too when `cleared`.
fn row_extent(
    metrics: &Metrics,
    anchors: &[DirectionAnchor],
    below: bool,
    rising: bool,
    cleared: bool,
) -> Reach {
    anchors
        .iter()
        .filter(|anchor| anchor.below == below)
        .flat_map(|anchor| {
            let extents = match &anchor.kind {
                DirectionKind::Dynamic(text) => text
                    .chars()
                    .filter_map(dynamic_glyph)
                    .map(|glyph| {
                        let (above, under) = metrics.vertical_extent(glyph);
                        if rising { -above } else { under }
                    })
                    .collect::<Vec<f32>>(),
                // Text hangs entirely above its baseline.
                DirectionKind::Words { .. } => vec![if rising { WORDS_SIZE } else { 0.0 }],
                // A hairpin straddles the letters of the dynamics beside it, so
                // it asks for no more room than they do unless it opens further.
                DirectionKind::HairpinStart { .. } | DirectionKind::HairpinStop { .. } => {
                    let (above, beneath) = metrics.vertical_extent("dynamicPiano");
                    let centre = (above + beneath) * 0.5;
                    // The stroke's own half-width is ink too.
                    let half = HAIRPIN_SPREAD * 0.5 + metrics.hairpin * 0.5;
                    vec![if rising { half - centre } else { half + centre }]
                }
                // Where a pedal shares this row its line is the baseline
                // itself, with the hooks turning off it towards the staff —
                // upwards from a row below the staff and downwards from one
                // above. Where it has a row of its own, that room is counted by
                // the caller instead.
                DirectionKind::PedalDown { .. }
                | DirectionKind::PedalUp
                | DirectionKind::PedalChange => {
                    vec![if rising == below { PEDAL_HOOK } else { 0.0 }]
                }
                // Text hangs entirely above its baseline, like a words
                // direction.
                // Text hangs above its baseline; an accidental glyph may stand
                // over the letters, so the ink is measured.
                DirectionKind::Harmony(harmony) => vec![if rising {
                    harmony_ink_rise(metrics, harmony)
                } else {
                    0.0
                }],
            };
            let clearance = if cleared {
                direction_clearance(&anchor.kind)
            } else {
                0.0
            };
            // A lifted item stands further from the staff than its row's
            // baseline, so it reaches that much further away and that much
            // less towards the staff.
            let shift = if below != rising {
                anchor.lift
            } else {
                -anchor.lift
            };
            extents.into_iter().map(move |extent| Reach {
                clearance,
                extent: extent + shift,
            })
        })
        .fold(Reach::default(), Reach::or_further)
}

/// Every column any staff of the system created in this measure, and the
/// measure's own bounds — enough to place a direction that falls at an
/// onset no column starts at.
#[derive(Debug)]
struct ColumnLayout<'a> {
    columns: &'a [Column],
    offsets: &'a [f32],
    content_start: f32,
    right: f32,
    length: Beats,
    /// Where the measure's music ends: the left ink edge of the barline, or,
    /// where a clef change for the next measure stands before the barline, of
    /// that clef. A trill line's stop runs up to it when its chord is the last
    /// of its voice, and a hairpin end past the last column is measured to it,
    /// so neither runs through the barline or the clef.
    barline_left: f32,
}

/// `value` as a plain fraction, for interpolating between two onsets.
fn beats_to_f32(value: Beats) -> f32 {
    *value.numer() as f32 / *value.denom() as f32
}

/// The x a column-based mark would take at onset `t`: a real column's x when
/// one starts exactly there, otherwise linear interpolation between the
/// columns to either side, with the measure's own left edge and right
/// barline standing in where no column reaches that far.
///
/// The measure's end is the barline, not the column that closes the measure:
/// that column stands where the last note stops sounding, short of the
/// barline, so a mark written at the very end would otherwise sit left of
/// one written a hair earlier.
fn column_x_at(layout: &ColumnLayout, t: Beats) -> f32 {
    if t != layout.length
        && let Some(index) = layout.columns.iter().position(|column| column.onset == t)
    {
        return layout.content_start + layout.offsets[index];
    }
    let zero = Beats::from_integer(0);
    let mut before = (zero, layout.content_start);
    let mut after = (layout.length, layout.right);
    for (column, &offset) in layout.columns.iter().zip(layout.offsets) {
        let x = layout.content_start + offset;
        if column.onset < t && column.onset >= before.0 {
            before = (column.onset, x);
        }
        if column.onset > t && column.onset < after.0 {
            after = (column.onset, x);
        }
    }
    let (onset0, x0) = before;
    let (onset1, x1) = after;
    if onset1 <= onset0 {
        return x0;
    }
    x0 + (x1 - x0) * (beats_to_f32(t - onset0) / beats_to_f32(onset1 - onset0))
}

/// Where an event that starts at a column stops sounding: the next onset's
/// x, or, for the last event of its voice, the barline's own ink, since the
/// measure's written length is not where a pickup or an overfull voice ends.
fn event_end_x(layout: &ColumnLayout, next_onset: Beats, last_in_measure: bool) -> f32 {
    if last_in_measure {
        layout.barline_left
    } else {
        column_x_at(layout, next_onset)
    }
}

/// Where a direction lands when its offset carries it away from the onset of
/// the event it hangs on.
///
/// `own_x` is what the offset-zero anchor for this same event gets, which
/// may already differ from its column (a voice stepped aside for another
/// one): that same difference is kept at the target position, so a direction
/// sharing a displaced note's column shifts with it.
fn moment_x(layout: &ColumnLayout, onset: Beats, offset: Beats, own_x: f32) -> f32 {
    let t = clamped_moment(layout, onset + offset);
    let adjustment = own_x - placed_column_x(layout, onset);
    column_x_at(layout, t) + adjustment
}

/// The x an event starting at `onset` is placed from before any voice
/// displacement: its column, or `content_start` where it has none.
///
/// An event can start where no column does, such as a hidden untyped note
/// whose written length differs from its sounding one. Placement puts it at
/// `content_start`, so measuring its displacement from the interpolated
/// `column_x_at` would read the gap between the two as a displacement and
/// shift every direction hung on it.
fn placed_column_x(layout: &ColumnLayout, onset: Beats) -> f32 {
    layout
        .columns
        .iter()
        .position(|column| column.onset == onset)
        .map_or(layout.content_start, |index| {
            layout.content_start + layout.offsets[index]
        })
}

/// `target` held inside the measure.
fn clamped_moment(layout: &ColumnLayout, target: Beats) -> Beats {
    let zero = Beats::from_integer(0);
    if target < zero {
        zero
    } else if target > layout.length {
        layout.length
    } else {
        target
    }
}

/// Where a hairpin end at `t` stands when no column of the measure follows
/// `t`, or `None` when one does.
///
/// Such a moment is interpolated from the last column before it to where the
/// music ends (`barline_left`: the barline's ink, or a clef change standing
/// before it), not to the barline's position: the source's engraving gives
/// the last note the space of its own duration up to the barline it prints
/// and puts the end at the same fraction of that space, while here the
/// barline stands [`MEASURE_END_PADDING`] past that space. Reading the source's
/// own measure width instead would include a courtesy signature that is not
/// drawn here.
fn hairpin_bar_end_x(layout: &ColumnLayout, t: Beats) -> Option<f32> {
    if layout
        .columns
        .iter()
        .any(|column| column.onset >= t && column.onset < layout.length)
    {
        return None;
    }
    let (onset0, x0) = layout
        .columns
        .iter()
        .zip(layout.offsets)
        .filter(|(column, _)| column.onset < t)
        .max_by_key(|(column, _)| column.onset)
        .map_or(
            (Beats::from_integer(0), layout.content_start),
            |(column, &offset)| (column.onset, layout.content_start + offset),
        );
    if layout.length <= onset0 {
        return Some(x0);
    }
    let fraction = beats_to_f32(t - onset0) / beats_to_f32(layout.length - onset0);
    Some(x0 + (layout.barline_left - x0) * fraction)
}

/// Remembers where a direction goes until its staff settles the row.
///
/// Dynamics and the hairpins that belong with them hang below the staff, words
/// above it, unless the source says otherwise — which is where a reader looks
/// for each.
#[allow(clippy::too_many_arguments)]
fn collect_directions(
    curves: &mut SpanCollector,
    event: Id,
    directions: &[Direction],
    x: f32,
    middle: f32,
    end: f32,
    onset: Beats,
    columns: &ColumnLayout,
) {
    for (index, direction) in directions.iter().enumerate() {
        let moment = if direction.offset == Beats::from_integer(0) {
            x
        } else {
            let hairpin_end = matches!(
                direction.kind,
                DirectionKind::HairpinStart { .. } | DirectionKind::HairpinStop { .. }
            );
            let bar_end = hairpin_end
                .then(|| {
                    hairpin_bar_end_x(columns, clamped_moment(columns, onset + direction.offset))
                })
                .flatten();
            match bar_end {
                Some(bar_end) => bar_end + (x - placed_column_x(columns, onset)),
                None => moment_x(columns, onset, direction.offset, x),
            }
        };
        let asked = match direction.placement {
            Some(placement) => placement == Placement::Below,
            // Dynamics sit below a staff and words above it, unless the staff
            // is sung on: then the words underneath are the singer's and
            // everything else goes above them. A chord name follows words:
            // it is always read above the staff it names.
            None => {
                !curves.spans.sung
                    && !matches!(
                        direction.kind,
                        DirectionKind::Words { .. } | DirectionKind::Harmony(_)
                    )
            }
        };
        // A hairpin is drawn on the side it opened on, so its closing mark
        // belongs there too whatever the source says: taking that mark at its
        // word reserves room on a row nothing is ever drawn on. One closing
        // with nothing open began on an earlier system and keeps its own side,
        // which is the side the stub drawn for it takes.
        let below = match direction.kind {
            DirectionKind::HairpinStop { number } => {
                opening_side(&curves.spans.directions, number).unwrap_or(asked)
            }
            _ => asked,
        };
        let anchor = DirectionAnchor {
            source: Source::nth(event, index as u16),
            kind: direction.kind.clone(),
            x,
            moment,
            shift: direction.shift as f32 / 10.0,
            align: direction.align,
            middle,
            end,
            below,
            source_height: direction.source_height,
            lift: 0.0,
            floor: columns.content_start,
        };
        match in_staff_depth(&anchor) {
            Some(depth) => curves.spans.in_staff.push((anchor, depth)),
            None => curves.spans.directions.push(anchor),
        }
    }
}

/// How far below the top line, in staff spaces, a line of words is drawn when
/// its source put the baseline on or between the staff's outer lines.
///
/// Such text is not a row's business: a row always starts outside the staff's
/// ink, so it could never produce it, and what it stands for (a tick barline
/// written as text, a mark set across the lines) only reads at that height.
/// Text set above or below the staff keeps its row, because the heights there
/// come from the source's own spacing and note positions, which a row
/// replaces. Dynamics are never taken this way: set inside a staff they have
/// no reading.
fn in_staff_depth(anchor: &DirectionAnchor) -> Option<f32> {
    let height = anchor.source_height?;
    let inside = -(STAFF_SPAN as i32 * 10)..=0;
    (matches!(anchor.kind, DirectionKind::Words { .. }) && inside.contains(&height))
        .then(|| -height as f32 / 10.0)
}

/// Which side the hairpin of that number opened on, if one is still open.
///
/// The same pairing the wedges themselves are drawn by: by number alone, and
/// with the latest still-open start.
fn opening_side(anchors: &[DirectionAnchor], number: u8) -> Option<bool> {
    let mut opened = None;
    for anchor in anchors {
        match anchor.kind {
            DirectionKind::HairpinStart { number: n, .. } if n == number => {
                opened = Some(anchor.below)
            }
            DirectionKind::HairpinStop { number: n } if n == number => opened = None,
            _ => {}
        }
    }
    opened
}

fn dynamic_glyph(letter: char) -> Option<&'static str> {
    Some(match letter {
        'p' => "dynamicPiano",
        'm' => "dynamicMezzo",
        'f' => "dynamicForte",
        'r' => "dynamicRinforzando",
        's' => "dynamicSforzando",
        'z' => "dynamicZ",
        'n' => "dynamicNiente",
        _ => return None,
    })
}

/// How far above and below its own position one mark reaches.
///
/// A curve reaches as far as the curve it draws, not as far as the hull of its
/// control points, which for a tie or slur's symmetric arch stands a quarter
/// of the control height clear of it. Needs between staves and the clearance
/// of a row from the ink beside it both read this, and they must measure a
/// curve the same way: a need taken from the flattened curve against a row
/// placed from the hull would settle at a gap where the row no longer fits
/// and has to be centred. Lyrics, octave lines, endings and repeat counts,
/// placed through [`staff_ink`], stand against the curve too. `hit::bounds`
/// keeps the hull, which is what a click should hit and what the dodges
/// read.
fn mark_extent(mark: &Mark, metrics: &Metrics) -> (f32, f32) {
    if let MarkKind::Path(shape) = &mark.kind {
        let mut top = f32::MAX;
        let mut bottom = f32::MIN;
        for_each_chord(&shape.path.commands, |from, to| {
            top = top.min(from.y).min(to.y);
            bottom = bottom.max(from.y).max(to.y);
        });
        if top <= bottom {
            let half = shape.stroke.unwrap_or(0.0) * 0.5;
            return (top - half, bottom + half);
        }
    }
    let rect = hit::bounds(mark, metrics);
    (rect.top, rect.bottom)
}

/// Joins the collected slur ends into curves.
///
/// A slur whose partner sits on another system is drawn as a stub reaching
/// towards the system edge, exactly as a tie is. Under a `Spanner` both ends
/// are always known, so that is the only thing a stub can mean.
fn emit_slurs(
    curves: &mut [Vec<Mark>],
    metrics: &Metrics,
    anchors: &[SlurAnchor],
    staves: &[StaffLayout],
    left: f32,
    right: f32,
) {
    let mut used = vec![false; anchors.len()];
    for (index, anchor) in anchors.iter().enumerate() {
        if !anchor.starts {
            continue;
        }
        // See `emit_ties`: the partner is the other end of the same slur.
        let partner = anchors.iter().enumerate().find(|(other, candidate)| {
            *other != index
                && !used[*other]
                && !candidate.starts
                && candidate.spanner == anchor.spanner
        });
        let (below, from, to) = match partner {
            Some((other, candidate)) => {
                used[other] = true;
                let below = curve_towards_gap(anchor.staff, candidate.staff)
                    .unwrap_or_else(|| slur_below(anchor, Some(candidate)));
                (below, slur_end(anchor, below), slur_end(candidate, below))
            }
            None => {
                let below = slur_below(anchor, None);
                let from = slur_end(anchor, below);
                (
                    below,
                    from,
                    Point::new((from.x + SLUR_STUB).min(right), from.y),
                )
            }
        };
        // Clearance is measured against the staff the curve is drawn on, which
        // is the one it leaves; the staff a cross-staff slur lands on does not
        // know about it.
        let measures = &staves[anchor.staff].measures;
        push_slur(
            &mut Marks::of(&mut curves[anchor.staff], Source::new(anchor.spanner)),
            metrics,
            measures,
            from,
            to,
            below,
        );
    }

    // Whatever stopped without a start began on the previous system.
    for (index, anchor) in anchors.iter().enumerate() {
        if anchor.starts || used[index] {
            continue;
        }
        let below = slur_below(anchor, None);
        let to = slur_end(anchor, below);
        let from = Point::new((to.x - SLUR_STUB).max(left), to.y);
        let measures = &staves[anchor.staff].measures;
        push_slur(
            &mut Marks::of(&mut curves[anchor.staff], Source::new(anchor.spanner)),
            metrics,
            measures,
            from,
            to,
            below,
        );
    }
}

/// Joins every part's curve ends, once all of its staves are placed.
///
/// Ends are gathered per staff but paired per part, because a tie or a slur may
/// leave one staff of a part and land on another; pairing within a staff loses
/// both of its ends. The curve is drawn on the staff it leaves, which keeps it
/// inside that staff's ink so a direction row clears it — the staff it lands on
/// does not.
///
/// Each staff's curves come back drawn but not yet on the staves. They read
/// only the staves' measure marks and the collected ends, never a
/// staff's lyrics or its other marks, so they come out the same whenever they
/// are drawn once the shifted chords have moved. That is what lets a fixed verse
/// be measured against them before they are attached.
fn curve_marks(
    system: &SystemLayout,
    metrics: &Metrics,
    staves: &[StaffKey],
    ties: &[Vec<TieAnchor>],
    slurs: &[Vec<SlurAnchor>],
    left: f32,
    right: f32,
) -> Vec<Vec<Mark>> {
    let mut curves: Vec<Vec<Mark>> = vec![Vec::new(); system.staves.len()];
    let mut slot = 0;
    while slot < staves.len() {
        let part = staves[slot].part;
        let end = staves[slot..]
            .iter()
            .position(|key| key.part != part)
            .map_or(staves.len(), |offset| slot + offset);

        // Gathered in staff order, which is the order the curves are drawn in.
        // Pairing does not depend on it: both ends name their curve.
        let part_ties = ties[slot..end].concat();
        emit_ties(&mut curves, metrics, &part_ties, left, right);

        let part_slurs = slurs[slot..end].concat();
        emit_slurs(
            &mut curves,
            metrics,
            &part_slurs,
            &system.staves,
            left,
            right,
        );

        slot = end;
    }

    curves
}

/// Puts the curves drawn by [`curve_marks`] on their staves, after the marks
/// they were drawn clear of.
fn attach_curves(system: &mut SystemLayout, curves: Vec<Vec<Mark>>) {
    for (staff, drawn) in system.staves.iter_mut().zip(curves) {
        staff.marks.extend(drawn);
    }
}

/// Moves each tuplet that a slur or tie runs through out past the curve, on
/// the tuplet's own side, as Finale does. The curve keeps the shape it took
/// against the notes; a curve passing clear of a tuplet, over or under it,
/// leaves it where it is.
///
/// A tuplet set against a cross-staff beam is left alone: where it lies
/// depends on the gap, and the curves are drawn against this staff only.
fn clear_tuplets_of_curves(
    system: &mut SystemLayout,
    metrics: &Metrics,
    curves: &[Vec<Mark>],
    sides: &[Vec<(Id, bool)>],
    cross_staff: &HashSet<Id>,
) {
    for ((staff, curves), sides) in system.staves.iter_mut().zip(curves).zip(sides) {
        let paths: Vec<&Path> = curves
            .iter()
            .filter(|mark| matches!(mark.role(), MarkRole::Slur | MarkRole::Tie))
            .filter_map(|mark| match &mark.kind {
                MarkKind::Path(shape) => Some(&shape.path),
                _ => None,
            })
            .collect();
        if paths.is_empty() {
            continue;
        }
        for &(id, above) in sides {
            if cross_staff.contains(&id) {
                continue;
            }
            let source = Some(Source::new(id));
            let mut tuplet: Vec<&mut Mark> = staff
                .measures
                .iter_mut()
                .flat_map(|measure| measure.marks.iter_mut())
                .filter(|mark| mark.role() == MarkRole::Tuplet && mark.source == source)
                .collect();
            // Moving past one curve can land on another; each pass clears at
            // least one, so there are never more passes than curves.
            for _ in 0..=paths.len() {
                let Some(rect) = tuplet
                    .iter()
                    .map(|mark| hit::bounds(mark, metrics))
                    .reduce(rect_union)
                else {
                    break;
                };
                let mut shift = 0.0f32;
                for path in &paths {
                    let Some((top, bottom)) = path_extent_between(path, rect.left, rect.right)
                    else {
                        continue;
                    };
                    if top >= rect.bottom || bottom <= rect.top {
                        continue;
                    }
                    shift = if above {
                        shift.min(top - TUPLET_CURVE_GAP - rect.bottom)
                    } else {
                        shift.max(bottom + TUPLET_CURVE_GAP - rect.top)
                    };
                }
                if shift == 0.0 {
                    break;
                }
                for mark in tuplet.iter_mut() {
                    match &mut mark.kind {
                        MarkKind::Glyph(glyph) => glyph.position.y += shift,
                        MarkKind::Line(line) => {
                            line.from.y += shift;
                            line.to.y += shift;
                        }
                        // `emit_tuplet` draws only digits and lines.
                        MarkKind::Path(_) | MarkKind::Text(_) => {}
                    }
                }
            }
        }
    }
}

/// Clearance kept between a tuplet and a slur or tie it was moved past.
const TUPLET_CURVE_GAP: f32 = 0.3;

/// How high and low a flattened path reaches between `left` and `right`, or
/// `None` where it does not reach that far across.
fn path_extent_between(path: &Path, left: f32, right: f32) -> Option<(f32, f32)> {
    let mut top = f32::MAX;
    let mut bottom = f32::MIN;
    for_each_chord(&path.commands, |from, to| {
        let (a, b) = if from.x <= to.x {
            (from, to)
        } else {
            (to, from)
        };
        if b.x < left || a.x > right {
            return;
        }
        let y_at = |x: f32| {
            if b.x - a.x <= f32::EPSILON {
                a.y
            } else {
                a.y + (b.y - a.y) * ((x - a.x) / (b.x - a.x))
            }
        };
        for y in [y_at(a.x.max(left)), y_at(b.x.min(right))] {
            top = top.min(y);
            bottom = bottom.max(y);
        }
    });
    (top <= bottom).then_some((top, bottom))
}

/// Draws one slur, arched far enough to clear whatever it spans.
fn push_slur(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    measures: &[MeasureLayout],
    from: Point,
    to: Point,
    below: bool,
) {
    let clearance = slur_clearance(measures, metrics, from, to, below);
    let shape = CurveShape {
        least: SLUR_SHAPE.least.max(clearance),
        most: SLUR_SHAPE.most.max(clearance),
        ..SLUR_SHAPE
    };
    push_curve(marks, metrics, MarkRole::Slur, from, to, below, shape);
}

/// How deep a slur has to be to clear the notes between its ends.
///
/// The ends alone do not settle the shape: a note standing higher than both of
/// them would be cut straight through. The curve is measured here as a parabola
/// between its ends — close enough to the cubic it is drawn as — and deepened
/// until nothing on its side pokes through.
fn slur_clearance(
    measures: &[MeasureLayout],
    metrics: &Metrics,
    from: Point,
    to: Point,
    below: bool,
) -> f32 {
    let span = to.x - from.x;
    if span <= 0.0 {
        return 0.0;
    }
    let side = if below { 1.0 } else { -1.0 };
    let mut needed = 0.0f32;
    for measure in measures {
        for mark in &measure.marks {
            let Some(point) = obstacle(mark, metrics, below) else {
                continue;
            };
            let t = (point.x - from.x) / span;
            // The ends are already placed clear of their own chords, and a
            // curve has almost no depth beside them to spend anyway.
            if !(0.1..=0.9).contains(&t) {
                continue;
            }
            let straight = from.y + (to.y - from.y) * t;
            let reach = side * (point.y - straight) + SLUR_GAP;
            needed = needed.max(reach / (4.0 * t * (1.0 - t)));
        }
    }
    needed.clamp(0.0, MAX_SLUR_HEIGHT)
}

/// The point of one mark that reaches furthest towards a slur on `below`'s
/// side, or `None` for marks a slur is allowed to touch.
fn obstacle(mark: &Mark, metrics: &Metrics, below: bool) -> Option<Point> {
    match &mark.kind {
        MarkKind::Glyph(glyph) => {
            if !matches!(
                glyph.role,
                MarkRole::Notehead
                    | MarkRole::Accidental
                    | MarkRole::AugmentationDot
                    | MarkRole::Articulation
                    | MarkRole::Flag
                    // A tuplet number under a slur that spans its group stays
                    // under it, as Finale sets it; the slur arches over.
                    | MarkRole::Tuplet
            ) {
                return None;
            }
            // Unrotated, unlike `glyph_bounds`: none of the roles above are
            // ever turned, so the font's own bbox is exactly the mark's.
            let (above, beneath) = metrics.vertical_extent(glyph.glyph);
            let reach = if below { beneath } else { above };
            Some(Point::new(
                glyph.position.x + metrics.width(glyph.glyph) * 0.5,
                glyph.position.y + reach * glyph.scale,
            ))
        }
        // A beamed stem stops at the outer edge of its beams, so the stems
        // stand for the beams too.
        MarkKind::Line(line) if matches!(line.role, MarkRole::Stem | MarkRole::LedgerLine) => {
            let y = if below {
                line.from.y.max(line.to.y)
            } else {
                line.from.y.min(line.to.y)
            };
            Some(Point::new((line.from.x + line.to.x) * 0.5, y))
        }
        _ => None,
    }
}

/// Which side of the notes a slur curves towards.
///
/// Each end already knows which side its own voice wants. Ends that disagree
/// put the slur above, which is the side that clears a stem at whichever end
/// points down.
fn slur_below(from: &SlurAnchor, to: Option<&SlurAnchor>) -> bool {
    if let Some(placement) = from.placement.or_else(|| to.and_then(|end| end.placement)) {
        return placement == Placement::Below;
    }
    match to {
        Some(other) => from.below && other.below,
        None => from.below,
    }
}

fn slur_end(anchor: &SlurAnchor, below: bool) -> Point {
    // On the stem side the slur leaves from the end of the stem; on the
    // notehead side it leaves from the head.
    if let Some(tip) = anchor.stem_tip
        && anchor.stem_up != below
    {
        let gap = if below { SLUR_GAP } else { -SLUR_GAP };
        return Point::new(tip.x, tip.y + gap);
    }
    if below {
        Point::new(anchor.x, anchor.bottom + SLUR_GAP)
    } else {
        Point::new(anchor.x, anchor.top - SLUR_GAP)
    }
}

/// How deep a crescent gets for the distance it spans.
#[derive(Debug, Clone, Copy)]
struct CurveShape {
    /// Depth of the shallowest curve.
    least: f32,
    /// How much deeper one more staff space of span makes it.
    rate: f32,
    most: f32,
}

/// A tie stays shallow: it only has to say that two noteheads are one note.
const TIE_SHAPE: CurveShape = CurveShape {
    least: 0.35,
    rate: 0.06,
    most: 1.1,
};

/// A slur may span a whole phrase, so it is allowed to arch much further.
const SLUR_SHAPE: CurveShape = CurveShape {
    least: 0.5,
    rate: 0.08,
    most: 2.2,
};

fn push_tie(marks: &mut Marks<'_>, metrics: &Metrics, from: Point, to: Point, below: bool) {
    push_curve(marks, metrics, MarkRole::Tie, from, to, below, TIE_SHAPE);
}

/// Draws a slur between two points at any slope, bulging away from the note
/// it leads into: towards smaller x (upwards when the ends are level), by the
/// depth `shape` gives a curve of the ends' straight-line distance.
///
/// [`push_curve`] offsets its controls in y only, which a slur that rises
/// several staff spaces over one or two would turn into a hairline.
fn push_leaning_curve(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    role: MarkRole,
    from: Point,
    to: Point,
    shape: CurveShape,
) {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let len = dx.hypot(dy);
    if len == 0.0 {
        return;
    }
    let (mut nx, mut ny) = (dy / len, -dx / len);
    if nx > 0.0 || (nx == 0.0 && ny > 0.0) {
        (nx, ny) = (-nx, -ny);
    }
    let height = (shape.least + shape.rate * len).clamp(shape.least, shape.most);
    // A cubic reaches three quarters of its control offset at the midpoint.
    let outer = height / 0.75;
    let inner = (height - metrics.tie_thickness).max(0.0) / 0.75;
    let at = |t: f32, offset: f32| {
        Point::new(from.x + dx * t + nx * offset, from.y + dy * t + ny * offset)
    };

    let (c1, c2) = (at(1.0 / 3.0, outer), at(2.0 / 3.0, outer));
    let (d1, d2) = (at(1.0 / 3.0, inner), at(2.0 / 3.0, inner));
    let mut path = otofu_drawlist::Path::new();
    path.move_to(from.x, from.y);
    path.cubic_to(c1.x, c1.y, c2.x, c2.y, to.x, to.y);
    path.cubic_to(d2.x, d2.y, d1.x, d1.y, from.x, from.y);
    path.close();
    marks.push(PathMark {
        role,
        path,
        stroke: None,
    });
}

/// Builds one tie or slur as a filled crescent.
///
/// The curve is thickest in the middle and tapers to nothing at the ends, so it
/// is two curves enclosing an area rather than a stroked line of constant
/// width.
fn push_curve(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    role: MarkRole,
    from: Point,
    to: Point,
    below: bool,
    shape: CurveShape,
) {
    let span = to.x - from.x;
    if span <= 0.0 {
        return;
    }
    let side = if below { 1.0 } else { -1.0 };
    let height = (shape.least + shape.rate * span).clamp(shape.least, shape.most);
    // A cubic reaches three quarters of its control offset at the midpoint.
    let outer = side * height / 0.75;
    let inner = side * (height - metrics.tie_thickness).max(0.0) / 0.75;

    let c1 = from.x + span / 3.0;
    let c2 = from.x + span * 2.0 / 3.0;
    let mut path = otofu_drawlist::Path::new();
    path.move_to(from.x, from.y);
    path.cubic_to(c1, from.y + outer, c2, to.y + outer, to.x, to.y);
    path.cubic_to(c2, to.y + inner, c1, from.y + inner, from.x, from.y);
    path.close();
    marks.push(PathMark {
        role,
        path,
        stroke: None,
    });
}

/// Where a beam has fixed the far end of one chord's stem.
#[derive(Debug, Clone, Copy, PartialEq)]
struct BeamTip {
    stem_up: bool,
    y: f32,
}

/// The centre line of the stem attached at `anchor_x`.
///
/// The anchor marks the corner of the stem that touches the notehead, so the
/// centre sits half a stem thickness inside it.
fn stem_x(metrics: &Metrics, anchor_x: f32, x: f32, stem_up: bool) -> f32 {
    if stem_up {
        x + anchor_x - metrics.stem * 0.5
    } else {
        x + anchor_x + metrics.stem * 0.5
    }
}

/// The parts of a voice's beam geometry that do not change from group to
/// group.
#[derive(Clone, Copy)]
struct BeamContext<'a> {
    voice: &'a Voice,
    positions: &'a [f32],
    readings: &'a [Reading],
    staff_top: f32,
    voice_index: usize,
    voice_count: usize,
}

/// The geometry shared by everything a beam group draws.
struct BeamGeometry {
    /// One direction per stem, parallel to `stems`. A group with no shifted
    /// chord has every entry equal; a group crossing staves may not.
    stems_up: Vec<bool>,
    line: beam::BeamLine,
    stems: Vec<beam::Stem>,
}

/// Works out where a group's beams sit, and therefore where its stems end.
fn beam_geometry(
    metrics: &Metrics,
    context: &BeamContext,
    group: &beam::Group,
) -> Option<BeamGeometry> {
    let BeamContext {
        voice,
        positions,
        readings,
        voice_index,
        voice_count,
        ..
    } = *context;

    let stems_up = group_stems(voice, readings, group, voice_index, voice_count)?;

    let mut stems = Vec::with_capacity(group.events.len());
    for (slot, index) in group.events.iter().enumerate() {
        let Some(event @ Event::Chord(chord)) = voice.events.get(*index) else {
            return None;
        };
        let reading = readings.get(*index)?;
        let stem_up = stems_up[slot];
        let anchor = if stem_up { "stemUpSE" } else { "stemDownNW" };
        let glyph = chord_head(metrics, chord);
        let (anchor_x, _) = metrics.anchor(glyph, anchor)?;
        // The beam has to clear the note furthest along the stem, so that is
        // the one its distance is measured from.
        let outer = chord.notes.iter().map(|note| reading.position(note)).fold(
            if stem_up { i32::MIN } else { i32::MAX },
            |acc, position| {
                if stem_up {
                    acc.max(position)
                } else {
                    acc.min(position)
                }
            },
        );
        stems.push(beam::Stem {
            x: stem_x(metrics, anchor_x, positions[*index], stem_up),
            // From this stem's own reading rather than the context's shared
            // one: a chord drawn on the other staff needs its own top.
            reference_y: reading.staff_top + staffpos::offset(outer),
            levels: beam::levels(event).max(1),
        });
    }

    let beam_step = metrics.beam + metrics.beam_gap;
    let unanimous = stems_up.iter().all(|&up| up == stems_up[0]);
    let line = if unanimous {
        beam::place(&stems, stems_up[0], STEM_LENGTH, beam_step)
    } else {
        // The beam hangs from the up-stems, which stand on the lower staff.
        let lower_staff_top = group
            .events
            .iter()
            .zip(&stems_up)
            .filter(|(_, up)| **up)
            .filter_map(|(index, _)| readings.get(*index))
            .map(|reading| reading.staff_top)
            .fold(f32::MIN, f32::max);
        beam::place_between(
            &stems,
            &stems_up,
            STEM_LENGTH,
            beam_step,
            metrics.beam,
            lower_staff_top,
        )
    };
    Some(BeamGeometry {
        stems_up,
        line,
        stems,
    })
}

/// Collects the stem ends every beamed chord in a voice must use.
fn plan_beams(
    metrics: &Metrics,
    context: &BeamContext,
    groups: &[beam::Group],
) -> BTreeMap<usize, BeamTip> {
    let mut tips = BTreeMap::new();
    for group in groups {
        let Some(geometry) = beam_geometry(metrics, context, group) else {
            continue;
        };
        for (slot, index) in group.events.iter().enumerate() {
            tips.insert(
                *index,
                BeamTip {
                    stem_up: geometry.stems_up[slot],
                    y: geometry.line.y_at(geometry.stems[slot].x),
                },
            );
        }
    }
    tips
}

/// Draws a group's beams as filled quadrilaterals.
///
/// Sloped beams are shapes rather than thick lines: a stroked line would put
/// its ends perpendicular to the slope instead of vertical, and the joins with
/// the stems would open up.
fn emit_beams(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    context: &BeamContext,
    group: &beam::Group,
) {
    let Some(geometry) = beam_geometry(metrics, context, group) else {
        return;
    };

    let thickness = metrics.beam;
    let step = thickness + metrics.beam_gap;
    // Deeper beams stack towards the noteheads, so the outermost one always
    // stays flush with the stem ends. A cross-staff group stacks on the side
    // of its up-stems whichever way its first stem points, as the reference does.
    let inward = if geometry.stems_up.iter().any(|&up| up) {
        1.0
    } else {
        -1.0
    };
    let half_stem = metrics.stem * 0.5;

    for segment in beam::segments(&geometry.stems) {
        let offset = inward * f32::from(segment.level) * step;
        let (mut x_start, mut x_end) = (
            geometry.stems[segment.start].x - half_stem,
            geometry.stems[segment.end].x + half_stem,
        );
        if let Some(hook) = segment.hook {
            match hook {
                beam::Hook::Forward => x_end = x_start + HOOK_LENGTH,
                beam::Hook::Backward => x_start = x_end - HOOK_LENGTH,
            }
        }

        let near_start = geometry.line.y_at(x_start) + offset;
        let near_end = geometry.line.y_at(x_end) + offset;
        let far = inward * thickness;

        let mut path = otofu_drawlist::Path::new();
        path.move_to(x_start, near_start);
        path.line_to(x_end, near_end);
        path.line_to(x_end, near_end + far);
        path.line_to(x_start, near_start + far);
        path.close();
        marks.push(PathMark {
            role: MarkRole::Beam,
            path,
            stroke: None,
        });
    }
}

/// Draws a tuplet's number, and the bracket enclosing it when one is needed.
///
/// What is drawn follows the group's style. The number is the count of notes
/// unless hidden. The bracket is always drawn when forced, never when hidden,
/// and otherwise only where the notes are not all under one beam: the beam
/// already shows how far the group reaches, and a bracket over it is clutter.
/// A bracket without its number is one unbroken line between its two hooks.
///
/// Returns whether the tuplet went above its notes, or `None` if nothing was
/// drawn.
fn emit_tuplet(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    context: &BeamContext,
    group: &tuplet::Group,
    tips: &BTreeMap<usize, BeamTip>,
    beams: &[beam::Group],
) -> Option<bool> {
    if group.style.number == TupletNumber::Hidden && group.style.bracket == TupletBracket::Hidden {
        return None;
    }
    let (above, extreme) = tuplet_side(context, group, tips)?;
    let &first = group.events.first()?;
    let &last = group.events.last()?;

    let outward = if above { -1.0 } else { 1.0 };
    let y = extreme + outward * TUPLET_GAP;
    let left = context.positions[first];
    let right = context.positions[last] + metrics.width("noteheadBlack");

    let digits = match group.style.number {
        TupletNumber::Actual => digits(group.ratio.actual.min(99) as u8),
        TupletNumber::Hidden => Vec::new(),
    };
    let number_width: f32 = digits
        .iter()
        .map(|digit| metrics.width(tuplet_digit_glyph(*digit)))
        .sum();
    let centre = 0.5 * (left + right);
    let mut digit_x = centre - number_width * 0.5;
    for digit in &digits {
        let glyph = tuplet_digit_glyph(*digit);
        marks.push(GlyphMark {
            role: MarkRole::Tuplet,
            glyph,
            // The digits are drawn upwards from their origin, so centring them
            // on the bracket means dropping the origin by half their height.
            position: Point::new(digit_x, y + TUPLET_DIGIT_HEIGHT * 0.5),
            scale: 1.0,
            rotation: 0,
        });
        digit_x += metrics.width(glyph);
    }

    let fully_beamed = beams
        .iter()
        .any(|beam| group.events.iter().all(|event| beam.events.contains(event)));
    let bracketed = match group.style.bracket {
        TupletBracket::Shown => true,
        TupletBracket::Auto => !fully_beamed,
        TupletBracket::Hidden => false,
    };
    if !bracketed {
        return Some(above);
    }

    let hook = -outward * TUPLET_HOOK;
    let mut line = |from: Point, to: Point| {
        marks.push(LineMark {
            role: MarkRole::Tuplet,
            from,
            to,
            thickness: metrics.tuplet_bracket,
        });
    };
    line(Point::new(left, y + hook), Point::new(left, y));
    if digits.is_empty() {
        line(Point::new(left, y), Point::new(right, y));
    } else {
        line(
            Point::new(left, y),
            Point::new(centre - number_width * 0.5 - TUPLET_NUMBER_GAP, y),
        );
        line(
            Point::new(centre + number_width * 0.5 + TUPLET_NUMBER_GAP, y),
            Point::new(right, y),
        );
    }
    line(Point::new(right, y), Point::new(right, y + hook));
    Some(above)
}

/// Height of a SMuFL tuplet digit above its origin.
const TUPLET_DIGIT_HEIGHT: f32 = 1.5;

/// Which side of the notes a tuplet's bracket goes (`true` above), and how far
/// out the notes already reach on that side.
fn tuplet_side(
    context: &BeamContext,
    group: &tuplet::Group,
    tips: &BTreeMap<usize, BeamTip>,
) -> Option<(bool, f32)> {
    let mut stems = BTreeMap::new();
    let mut up_votes = 0i32;
    for index in &group.events {
        if let Some(Event::Chord(chord)) = context.voice.events.get(*index) {
            let up = match tips.get(index) {
                Some(tip) => tip.stem_up,
                None => {
                    let (highest, lowest) = chord_range(chord, context.readings.get(*index)?);
                    chord_stem_up(
                        voice_stem(chord.stem, context.voice_index, context.voice_count),
                        highest,
                        lowest,
                    )
                }
            };
            stems.insert(*index, up);
            up_votes += if up { 1 } else { -1 };
        }
    }
    // Without a placement from the source the bracket sits on the stem side,
    // and a group whose stems disagree follows the majority.
    let above = match group.style.placement {
        Some(placement) => placement == Placement::Above,
        None => up_votes >= 0,
    };

    let mut extreme: Option<f32> = None;
    for index in &group.events {
        let reach = match context.voice.events.get(*index)? {
            Event::Chord(chord) => {
                let (highest, lowest) = chord_range(chord, context.readings.get(*index)?);
                let head =
                    context.staff_top + staffpos::offset(if above { highest } else { lowest });
                // A stem pointing away from the bracket leaves only its head
                // on the bracket's side, reaching half a space past its centre.
                if stems.get(index) != Some(&above) {
                    head + if above { -0.5 } else { 0.5 }
                } else {
                    match tips.get(index) {
                        Some(tip) => tip.y,
                        None if drawn_value(&chord.duration).has_stem() => {
                            head + if above { -STEM_LENGTH } else { STEM_LENGTH }
                        }
                        None => head,
                    }
                }
            }
            Event::Rest(_) => context.staff_top + staffpos::offset(MIDDLE_POSITION),
        };
        extreme = Some(match extreme {
            None => reach,
            Some(current) if above => current.min(reach),
            Some(current) => current.max(reach),
        });
    }
    Some((above, extreme?))
}

/// The smallest rectangle holding both.
fn rect_union(a: Rect, b: Rect) -> Rect {
    Rect::new(
        a.left.min(b.left),
        a.top.min(b.top),
        a.right.max(b.right),
        a.bottom.max(b.bottom),
    )
}

/// The outer staff positions of a chord.
fn chord_range(chord: &Chord, reading: &Reading) -> (i32, i32) {
    let mut highest = i32::MIN;
    let mut lowest = i32::MAX;
    for note in &chord.notes {
        let position = reading.position(note);
        highest = highest.max(position);
        lowest = lowest.min(position);
    }
    (highest, lowest)
}

/// Which way a chord's stem points when nothing else has decided.
///
/// A chord follows whichever of its outer notes stands further from the middle
/// line, so the stem grows away from the crowded side.
fn chord_stem_up(stem: StemDirection, highest: i32, lowest: i32) -> bool {
    match stem {
        StemDirection::Up => true,
        StemDirection::Down | StemDirection::None => false,
        StemDirection::Automatic => (MIDDLE_POSITION - lowest) > (highest - MIDDLE_POSITION),
    }
}

/// Which way each stem of a beamed group points.
///
/// A group with no chord drawn on another staff commits to one direction for
/// all of it, exactly as it always has: mixing stems inside a beam that stays
/// on one staff is not something notation allows, so a chord's own request is
/// overruled by the run it is beamed into, and the direction is read off the
/// notes' staff positions and nothing else.
///
/// A group that crosses staves has no single staff to read positions from, so
/// each stem answers for its own chord instead: an explicit `Up`/`Down` is
/// kept, an `Automatic`/`None` chord shifted onto another staff points toward
/// the staff it came from (so its stem reaches back across the gap), and an
/// unshifted chord points toward whichever side the shifted chords sit on (so
/// its stem reaches out to meet them).
fn group_stems(
    voice: &Voice,
    readings: &[Reading],
    group: &beam::Group,
    voice_index: usize,
    voice_count: usize,
) -> Option<Vec<bool>> {
    let mut chords = Vec::with_capacity(group.events.len());
    let mut highest = i32::MIN;
    let mut lowest = i32::MAX;
    let mut shifted = false;
    for index in &group.events {
        let Some(Event::Chord(chord)) = voice.events.get(*index) else {
            return None;
        };
        let reading = readings.get(*index)?;
        for note in &chord.notes {
            let position = reading.position(note);
            highest = highest.max(position);
            lowest = lowest.min(position);
        }
        // `reading.shift` is what the chord's shift actually drew, unlike
        // `chord.staff_shift`, which still reads nonzero for a shift that
        // left the part and was drawn as if it were zero.
        shifted |= reading.shift != 0;
        chords.push((chord, reading.shift));
    }
    if highest == i32::MIN {
        return None;
    }

    if !shifted {
        let requested = voice_stem(StemDirection::Automatic, voice_index, voice_count);
        let up = chord_stem_up(requested, highest, lowest);
        return Some(vec![up; group.events.len()]);
    }

    // A shift is negative above the chord's own staff, so a group with any
    // negative shift has shifted notes above the rest of it.
    let shifted_above = chords.iter().any(|(_, shift)| *shift < 0);
    Some(
        chords
            .iter()
            .map(|(chord, shift)| match chord.stem {
                StemDirection::Up => true,
                StemDirection::Down => false,
                StemDirection::Automatic | StemDirection::None => match shift.cmp(&0) {
                    std::cmp::Ordering::Less => false,
                    std::cmp::Ordering::Greater => true,
                    std::cmp::Ordering::Equal => shifted_above,
                },
            })
            .collect(),
    )
}

/// The direction a beam settles on each event of a measure, and nothing where
/// an event is not beamed into a run.
///
/// Worked out once for the measure rather than per accidental: the grouping is
/// a walk of the whole voice, and a measure of chords would otherwise walk it
/// once for each of them.
fn beamed_stems(
    measure: &Measure,
    time: &TimeSignature,
    readings: &[Vec<Reading>],
) -> Vec<Vec<Option<bool>>> {
    measure
        .voices
        .iter()
        .enumerate()
        .map(|(voice_index, voice)| {
            let (slot, count) = voice_slot(measure, voice_index);
            let mut settled = vec![None; voice.events.len()];
            for group in beam::groups(voice, time) {
                let Some(up) = group_stems(voice, &readings[voice_index], &group, slot, count)
                else {
                    continue;
                };
                for (index, direction) in group.events.iter().zip(up) {
                    if let Some(slot) = settled.get_mut(*index) {
                        *slot = Some(direction);
                    }
                }
            }
            settled
        })
        .collect()
}

/// The far end of a chord's stem.
///
/// Both the stem itself and anything that has to reach past it — a slur on the
/// stem side, for one — measure from here.
#[allow(clippy::too_many_arguments)]
fn stem_end(
    metrics: &Metrics,
    notehead: &str,
    x: f32,
    staff_top: f32,
    highest: i32,
    lowest: i32,
    stem_up: bool,
    beam_tip: Option<BeamTip>,
) -> Option<Point> {
    let anchor = if stem_up { "stemUpSE" } else { "stemDownNW" };
    let (anchor_x, _) = metrics.anchor(notehead, anchor)?;
    let middle_y = staff_top + staffpos::offset(MIDDLE_POSITION);
    let tip_y = if stem_up {
        // A stem that stops short of the middle line looks clipped, so a note
        // below the staff keeps growing until it reaches it.
        (staff_top + staffpos::offset(highest) - STEM_LENGTH).min(middle_y)
    } else {
        (staff_top + staffpos::offset(lowest) + STEM_LENGTH).max(middle_y)
    };
    Some(Point::new(
        stem_x(metrics, anchor_x, x, stem_up),
        beam_tip.map_or(tip_y, |tip| tip.y),
    ))
}

#[allow(clippy::too_many_arguments)]
fn emit_stem(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    chord: &Chord,
    notehead: &str,
    x: f32,
    staff_top: f32,
    highest: i32,
    lowest: i32,
    stem_up: bool,
    beam_tip: Option<BeamTip>,
) {
    let anchor = if stem_up { "stemUpSE" } else { "stemDownNW" };
    let Some((_, anchor_y)) = metrics.anchor(notehead, anchor) else {
        return;
    };

    let root_y = if stem_up {
        staff_top + staffpos::offset(lowest) + anchor_y
    } else {
        staff_top + staffpos::offset(highest) + anchor_y
    };
    let Some(tip) = stem_end(
        metrics, notehead, x, staff_top, highest, lowest, stem_up, beam_tip,
    ) else {
        return;
    };
    let (stem_x, tip_y) = (tip.x, tip.y);

    marks.push(LineMark {
        role: MarkRole::Stem,
        from: Point::new(stem_x, root_y),
        to: Point::new(stem_x, tip_y),
        thickness: metrics.stem,
    });

    // A beam replaces the flag it would otherwise have carried.
    if beam_tip.is_some() {
        return;
    }
    let Some(flag) = flag_glyph(drawn_value(&chord.duration), stem_up) else {
        return;
    };
    let stem_left = stem_x - metrics.stem * 0.5;
    let flag_anchor = if stem_up { "stemUpNW" } else { "stemDownSW" };
    let (ax, ay) = metrics.anchor(flag, flag_anchor).unwrap_or((0.0, 0.0));
    marks.push(GlyphMark {
        role: MarkRole::Flag,
        glyph: flag,
        position: Point::new(stem_left - ax, tip_y - ay),
        scale: 1.0,
        rotation: 0,
    });
}

#[allow(clippy::too_many_arguments)]
fn emit_rest(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    rest: &Rest,
    x: f32,
    staff_top: f32,
    content_start: f32,
    right: f32,
    fills_measure: bool,
    shift: f32,
) {
    if !rest.visible {
        return;
    }
    let glyph = rest_glyph(rest, fills_measure);
    // A whole rest hangs below the second line from the top; every other rest
    // is centred on the middle line.
    let y = shift
        + if glyph == NoteValue::Whole.rest_glyph() {
            staff_top + 1.0
        } else {
            staff_top + staffpos::offset(MIDDLE_POSITION)
        };
    let position_x = if fills_measure {
        // A rest standing for the whole measure belongs in its centre, not at
        // the position its duration would give it.
        0.5 * (content_start + right - metrics.width(glyph))
    } else {
        x
    };
    marks.push(GlyphMark {
        role: MarkRole::Rest,
        glyph,
        position: Point::new(position_x, y),
        scale: 1.0,
        rotation: 0,
    });
    for dot in 0..rest.duration.dots() {
        let advance = metrics.width("augmentationDot") + DOT_GAP;
        marks.push(GlyphMark {
            role: MarkRole::AugmentationDot,
            glyph: "augmentationDot",
            position: Point::new(
                position_x + metrics.width(glyph) + DOT_GAP + f32::from(dot) * advance,
                staff_top + staffpos::offset(MIDDLE_POSITION + 1),
            ),
            scale: 1.0,
            rotation: 0,
        });
    }

    let (glyph_above, glyph_below) = metrics.vertical_extent(glyph);
    emit_fermata(
        marks,
        metrics,
        rest.id,
        rest.fermata,
        position_x + metrics.width(glyph) * 0.5,
        staff_top,
        (y + glyph_above, y + glyph_below),
        false,
        None,
    );
}

/// The barline actually drawn at one measure boundary.
///
/// Not quite what either measure asks for: where a repeated section ends and
/// the next one begins, the two repeats share a single thick line rather than
/// standing side by side.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BarlineForm {
    Plain(Barline),
    BackToBack,
}

/// One of the vertical parts a barline is built from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BarlinePiece {
    Thin,
    Thick,
    Dots,
}

/// A barline's parts, in the order they are drawn from left to right.
fn barline_pieces(form: BarlineForm) -> &'static [BarlinePiece] {
    use BarlinePiece::{Dots, Thick, Thin};
    match form {
        // The pair shares the thick line between them rather than standing one
        // full repeat after the other.
        BarlineForm::BackToBack => &[Dots, Thin, Thick, Thin, Dots],
        BarlineForm::Plain(barline) => match barline {
            Barline::None => &[],
            Barline::Regular => &[Thin],
            Barline::Double => &[Thin, Thin],
            Barline::Final => &[Thin, Thick],
            Barline::RepeatStart => &[Thick, Thin, Dots],
            Barline::RepeatEnd => &[Dots, Thin, Thick],
        },
    }
}

fn barline_piece_width(metrics: &Metrics, piece: BarlinePiece) -> f32 {
    match piece {
        BarlinePiece::Thin => metrics.thin_barline,
        BarlinePiece::Thick => metrics.thick_barline,
        BarlinePiece::Dots => metrics.width(REPEAT_DOTS),
    }
}

/// The gap between two neighbouring parts, which the font sets separately for
/// each pairing because the eye reads them at different weights.
fn barline_piece_gap(metrics: &Metrics, before: BarlinePiece, after: BarlinePiece) -> f32 {
    if before == BarlinePiece::Dots || after == BarlinePiece::Dots {
        metrics.repeat_dot_separation
    } else if before == BarlinePiece::Thick || after == BarlinePiece::Thick {
        metrics.thin_thick_barline_separation
    } else {
        metrics.barline_separation
    }
}

fn barline_width(metrics: &Metrics, form: BarlineForm) -> f32 {
    let pieces = barline_pieces(form);
    let mut width = 0.0;
    for (index, piece) in pieces.iter().enumerate() {
        if index > 0 {
            width += barline_piece_gap(metrics, pieces[index - 1], *piece);
        }
        width += barline_piece_width(metrics, *piece);
    }
    width
}

/// Draws a barline, which grows rightwards from `x` at a measure's left edge
/// and leftwards from it at the right edge.
fn emit_barline(
    marks: &mut Marks<'_>,
    metrics: &Metrics,
    form: BarlineForm,
    x: f32,
    align: TextAlign,
    vertical: (f32, f32),
) {
    let (staff_top, bottom) = vertical;
    let pieces = barline_pieces(form);
    let mut cursor = match align {
        TextAlign::End => x - barline_width(metrics, form),
        _ => x,
    };
    for (index, piece) in pieces.iter().enumerate() {
        if index > 0 {
            cursor += barline_piece_gap(metrics, pieces[index - 1], *piece);
        }
        let width = barline_piece_width(metrics, *piece);
        match piece {
            BarlinePiece::Dots => marks.push(GlyphMark {
                role: MarkRole::Barline,
                glyph: REPEAT_DOTS,
                // The glyph is drawn for a five-line staff from its bottom
                // line, which is where SMuFL puts a barline's origin.
                position: Point::new(cursor, staff_top + STAFF_SPAN),
                scale: 1.0,
                rotation: 0,
            }),
            _ => marks.push(LineMark {
                role: MarkRole::Barline,
                from: Point::new(cursor + width * 0.5, staff_top),
                to: Point::new(cursor + width * 0.5, bottom),
                thickness: width,
            }),
        }
        cursor += width;
    }
}

/// What the title block left for the music to work around.
struct HeadingBlock {
    /// Height of the lines set, below the top margin.
    used: f32,
    /// Baseline of the last line, below the top margin.
    last_baseline: f32,
}

impl HeadingBlock {
    /// Where the first staff line of the first page goes, below the top
    /// margin, given how far the first system's ink reaches above that line.
    ///
    /// The block's set height decides it unless the lines would come too close
    /// to the staff or to what stands above it, which pushes the music down
    /// rather than letting a tempo mark run into the composer's name.
    fn height_above(&self, ink_top: f32, options: &EngraveOptions) -> f32 {
        if self.used <= 0.0 {
            return 0.0;
        }
        let style = options.heading;
        style
            .height
            .max(self.used)
            .max(self.last_baseline + style.gap)
            .max(self.last_baseline + style.clearance - ink_top)
    }
}

fn emit_headings(
    score: &Score,
    page: &mut PageLayout,
    options: &EngraveOptions,
    text: &dyn TextMetrics,
    left: f32,
    right: f32,
    top: f32,
) -> HeadingBlock {
    let style = options.heading;
    let info = &score.info;
    // A centred line wider than the text block runs off both edges of the
    // page, so a long title is set smaller instead, just small enough to fit.
    let fitted = |content: &str, size: f32| {
        let wide = text.width(content, false, false) * size;
        if wide > right - left && wide > 0.0 {
            size * (right - left) / wide
        } else {
            size
        }
    };
    let block = info.id;
    let mut heading =
        |credit: u16, content: &String, x: f32, y: f32, size: f32, align: TextAlign| {
            Marks::new(&mut page.marks)
                .on(Source::nth(block, credit))
                .push(TextMark {
                    role: MarkRole::Heading,
                    content: content.clone(),
                    position: Point::new(x, y),
                    size,
                    align,
                    style: FontStyle::REGULAR,
                    family: None,
                });
        };

    let mut used = 0.0;
    let mut last_baseline = 0.0;
    if let Some(title) = &info.title {
        let size = fitted(title, style.title_size);
        heading(
            ScoreInfo::TITLE,
            title,
            0.5 * (left + right),
            top + size,
            size,
            TextAlign::Center,
        );
        last_baseline = size;
        used += size * 1.8;
    }
    if let Some(subtitle) = &info.subtitle {
        let size = fitted(subtitle, style.title_size * 0.5);
        heading(
            ScoreInfo::SUBTITLE,
            subtitle,
            0.5 * (left + right),
            top + used + size,
            size,
            TextAlign::Center,
        );
        last_baseline = used + size;
        used += size * 1.8;
    }
    // The lyricist is credited on the left and the composer on the right, both
    // on one line, with the arranger under the composer: that is where a reader
    // looks for each of them.
    let credits = info.lyricist.is_some() || info.composer.is_some();
    if credits {
        let baseline = top + used + style.credit_size;
        if let Some(lyricist) = &info.lyricist {
            heading(
                ScoreInfo::LYRICIST,
                lyricist,
                left,
                baseline,
                style.credit_size,
                TextAlign::Start,
            );
        }
        if let Some(composer) = &info.composer {
            heading(
                ScoreInfo::COMPOSER,
                composer,
                right,
                baseline,
                style.credit_size,
                TextAlign::End,
            );
        }
        last_baseline = used + style.credit_size;
        used += style.credit_size * 2.0;
    }
    if let Some(arranger) = &info.arranger {
        heading(
            ScoreInfo::ARRANGER,
            arranger,
            right,
            top + used + style.credit_size,
            style.credit_size,
            TextAlign::End,
        );
        last_baseline = used + style.credit_size;
        used += style.credit_size * 2.0;
    }
    HeadingBlock {
        used,
        last_baseline,
    }
}

/// Writes the rights line at the foot of the first page, centred on `baseline`.
///
/// Set below the music rather than with the other credits, which is where a
/// reader expects it and where it stays out of the way of the title. It takes
/// no room from the music: it hangs in the bottom margin (see
/// [`footer_baseline`]).
fn emit_copyright(
    score: &Score,
    page: &mut PageLayout,
    options: &EngraveOptions,
    left: f32,
    right: f32,
    baseline: f32,
) {
    let style = options.heading;
    let Some(copyright) = &score.info.copyright else {
        return;
    };
    Marks::new(&mut page.marks)
        .on(Source::nth(score.info.id, ScoreInfo::COPYRIGHT))
        .push(TextMark {
            role: MarkRole::Heading,
            content: copyright.clone(),
            position: Point::new(0.5 * (left + right), baseline),
            size: style.copyright_size,
            align: TextAlign::Center,
            style: FontStyle::REGULAR,
            family: None,
        });
}

/// Where the rights line's baseline goes: in the bottom margin, its capitals
/// [`INK_CLEARANCE`] below the text block's bottom or below the first page's
/// lowest ink, whichever is lower, and never so low that its descenders leave
/// the paper.
///
/// Nothing is reserved for it, so it cannot cost the music a system or a page;
/// following the ink rather than a fixed spot keeps it clear of a note that
/// hangs below the text block (see `ink_budget`). All in page staff spaces.
fn footer_baseline(bottom: f32, lowest_ink: f32, size: f32, page_height: f32) -> f32 {
    let top = bottom.max(lowest_ink) + INK_CLEARANCE;
    (top + size).min(page_height - 0.5 * size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use otofu_model::{
        BeamAction, ChordKind, Duration, Harmony, HarmonyNote, Lyric, LyricAlign, Pitch,
        SourceBreak, Staff, Step, TREMOLO_PAIR_RATIO, Tremolo, TupletRatio,
    };

    #[test]
    fn a_chord_without_seconds_keeps_every_note_on_one_side() {
        assert_eq!(second_displacements(&[0, 2, 4], true), vec![false; 3]);
    }

    #[test]
    fn an_up_stem_displaces_the_upper_note_of_a_second() {
        assert_eq!(second_displacements(&[0, 1], true), vec![false, true]);
    }

    #[test]
    fn a_down_stem_displaces_the_lower_note_of_a_second() {
        assert_eq!(second_displacements(&[0, 1], false), vec![true, false]);
    }

    #[test]
    fn a_cluster_alternates_from_side_to_side() {
        assert_eq!(
            second_displacements(&[0, 1, 2, 3], true),
            vec![false, true, false, true]
        );
    }

    #[test]
    fn the_order_of_the_notes_does_not_change_the_outcome() {
        assert_eq!(second_displacements(&[1, 0], true), vec![true, false]);
    }

    #[test]
    fn group_stems_repeats_one_direction_when_nothing_is_shifted() {
        let mut voice = Voice::new(1);
        for _ in 0..2 {
            voice.events.push(Event::Chord(Chord::single(
                Pitch::new(Step::C, 0, 5),
                Duration::new(NoteValue::Eighth),
            )));
        }
        let reading = Reading {
            clef: Clef::TREBLE,
            staff_top: 0.0,
            octaves: 0,
            shift: 0,
        };
        let readings = vec![reading; voice.events.len()];
        let group = beam::Group { events: vec![0, 1] };
        let up = group_stems(&voice, &readings, &group, 0, 1).unwrap();
        assert_eq!(up, vec![up[0]; 2], "one direction covers the whole group");
    }

    #[test]
    fn group_stems_gives_mixed_directions_for_a_chord_shifted_off_its_staff() {
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 5),
            Duration::new(NoteValue::Eighth),
        )));
        let mut shifted =
            Chord::single(Pitch::new(Step::C, 0, 3), Duration::new(NoteValue::Eighth));
        // Below its own staff, so its stem reaches up to meet the beam.
        shifted.staff_shift = 1;
        voice.events.push(Event::Chord(shifted));
        let unshifted_reading = Reading {
            clef: Clef::TREBLE,
            staff_top: 0.0,
            octaves: 0,
            shift: 0,
        };
        let readings = vec![
            unshifted_reading,
            Reading {
                shift: 1,
                ..unshifted_reading
            },
        ];
        let group = beam::Group { events: vec![0, 1] };
        let up = group_stems(&voice, &readings, &group, 0, 1).unwrap();
        // The shifted chord points up toward the beam; the unshifted chord,
        // with nothing shifted above it, points down to meet it.
        assert_eq!(up, vec![false, true]);
    }

    #[test]
    fn group_stems_treats_a_shift_leaving_the_part_as_no_shift() {
        // A shift is only ever effective within `Reading.shift`, which is what
        // `group_stems` must read: a chord's raw `staff_shift` still reads
        // nonzero even when `shift_target` refused it, and using that instead
        // would wrongly split the group's stems and flatten its beam.
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 5),
            Duration::new(NoteValue::Eighth),
        )));
        let mut off_part =
            Chord::single(Pitch::new(Step::C, 0, 3), Duration::new(NoteValue::Eighth));
        // A shift with nothing on the other side of it to land on: refused,
        // so it must be read exactly as if it were 0.
        off_part.staff_shift = 1;
        voice.events.push(Event::Chord(off_part));
        let reading = Reading {
            clef: Clef::TREBLE,
            staff_top: 0.0,
            octaves: 0,
            shift: 0,
        };
        let readings = vec![reading; voice.events.len()];
        let group = beam::Group { events: vec![0, 1] };
        let up = group_stems(&voice, &readings, &group, 0, 1).unwrap();
        assert_eq!(
            up,
            vec![up[0]; 2],
            "a refused shift must beam like an unshifted chord, one direction for the group"
        );
    }

    fn two_voice_measure(upper: &[(Step, i8)], lower: &[(Step, i8)]) -> Measure {
        let mut measure = Measure::new(1);
        for (number, notes) in [upper, lower].iter().enumerate() {
            let mut voice = Voice::new(number as u8 + 1);
            for (step, octave) in notes.iter() {
                voice.events.push(Event::Chord(Chord::single(
                    Pitch::new(*step, 0, *octave),
                    Duration::new(NoteValue::Quarter),
                )));
            }
            measure.voices.push(voice);
        }
        measure
    }

    #[test]
    fn a_single_voice_never_steps_aside() {
        let mut measure = Measure::new(1);
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::G, 0, 4),
            Duration::new(NoteValue::Quarter),
        )));
        measure.voices.push(voice);
        assert_eq!(
            voice_displacements(&measure, &TimeSignature::new(4, 4)),
            vec![vec![false]]
        );
    }

    #[test]
    fn the_upper_voice_steps_aside_for_a_second() {
        let measure = two_voice_measure(&[(Step::E, 5)], &[(Step::D, 5)]);
        assert_eq!(
            voice_displacements(&measure, &TimeSignature::new(4, 4)),
            vec![vec![true], vec![false]]
        );
    }

    #[test]
    fn a_unison_between_voices_also_parts() {
        let measure = two_voice_measure(&[(Step::C, 5)], &[(Step::C, 5)]);
        assert_eq!(
            voice_displacements(&measure, &TimeSignature::new(4, 4)),
            vec![vec![true], vec![false]]
        );
    }

    #[test]
    fn voices_a_third_apart_stay_where_they_are() {
        let measure = two_voice_measure(&[(Step::E, 5)], &[(Step::C, 5)]);
        assert_eq!(
            voice_displacements(&measure, &TimeSignature::new(4, 4)),
            vec![vec![false], vec![false]]
        );
    }

    #[test]
    fn only_the_colliding_moment_moves() {
        let measure =
            two_voice_measure(&[(Step::E, 5), (Step::G, 5)], &[(Step::D, 5), (Step::C, 5)]);
        assert_eq!(
            voice_displacements(&measure, &TimeSignature::new(4, 4)),
            vec![vec![true, false], vec![false, false]]
        );
    }

    #[test]
    fn voices_sounding_at_different_moments_do_not_collide() {
        let mut measure = two_voice_measure(&[(Step::E, 5)], &[(Step::D, 5)]);
        measure.voices[1]
            .events
            .insert(0, Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
        assert_eq!(
            voice_displacements(&measure, &TimeSignature::new(4, 4)),
            vec![vec![false], vec![false, false]]
        );
    }

    #[test]
    fn an_equal_share_with_nothing_crowded_splits_evenly() {
        assert_eq!(
            equal_targets(&[10.0, 10.0, 10.0, 10.0], 100.0),
            vec![25.0, 25.0, 25.0, 25.0]
        );
    }

    #[test]
    fn a_measure_too_crowded_for_its_share_keeps_its_natural_width() {
        // The second measure alone needs more than a quarter of the line; the
        // other three then split what it left behind.
        let targets = equal_targets(&[10.0, 50.0, 10.0, 10.0], 100.0);
        assert_eq!(targets[1], 50.0, "the crowded measure keeps its width");
        for &target in [targets[0], targets[2], targets[3]].iter() {
            assert!(
                (target - 50.0 / 3.0).abs() < 0.001,
                "the rest should share what is left equally, got {target}"
            );
        }
    }

    #[test]
    fn pinning_a_measure_can_crowd_another_in_turn() {
        // Once the 70-wide measure is pinned, the remaining three split 30
        // between them (10 each), which crowds the 20-wide measure in turn.
        let targets = equal_targets(&[5.0, 70.0, 20.0, 5.0], 100.0);
        assert_eq!(targets[1], 70.0);
        assert_eq!(targets[2], 20.0);
        assert!((targets[0] - 5.0).abs() < 0.001);
        assert!((targets[3] - 5.0).abs() < 0.001);
    }

    #[test]
    fn every_natural_width_over_the_line_leaves_each_at_its_own() {
        let targets = equal_targets(&[60.0, 60.0], 100.0);
        assert_eq!(targets, vec![60.0, 60.0]);
    }

    /// A single-track column with `columns` quarter notes, one measure past
    /// `index`. The extents are small next to the spacing curve's ideal
    /// widths, so the measure's natural width is set almost entirely by the
    /// curve — the case compression is meant to act on — with just enough
    /// ink to give `place_columns` a floor to compare against.
    fn quarter_notes_plan(index: usize, columns: usize) -> MeasurePlan {
        let extent = || Extent {
            track: Track::Pooled,
            lead: 0.2,
            ink_lead: 0.2,
            body: 0.2,
            gap: 0.3,
            lead_source: None,
            body_source: None,
        };
        MeasurePlan {
            id: Id::default(),
            index,
            span: 1,
            number: index as u32 + 1,
            columns: (0..columns)
                .map(|i| Column {
                    onset: Beats::new(i as i64, 4),
                    extents: vec![extent()],
                    sounding: None,
                })
                .collect(),
            prefix_inline: 0.0,
            prefix_at_system_start: 0.0,
            suffix: 0.0,
            end_clef: 0.0,
        }
    }

    /// A single-column measure with no ink of its own, so `column_positions`
    /// never touches the spacing curve and the width is exactly `width`,
    /// whatever stretch factor `measure_width` is asked for it at — the
    /// simplest way to give `balanced_segment` a bar that stays too wide for
    /// a line however far it compresses.
    fn fixed_width_plan(index: usize, width: f32) -> MeasurePlan {
        let prefix = width - MEASURE_END_PADDING;
        MeasurePlan {
            id: Id::default(),
            index,
            span: 1,
            number: index as u32 + 1,
            columns: vec![Column {
                onset: Beats::from_integer(0),
                extents: Vec::new(),
                sounding: None,
            }],
            prefix_inline: prefix,
            prefix_at_system_start: prefix,
            suffix: 0.0,
            end_clef: 0.0,
        }
    }

    #[test]
    fn balanced_segment_puts_a_lone_oversized_measure_on_its_own_line() {
        // The wide bar (126) does not fit the 112-wide line even compressed
        // to `least`, since a single-column plan has no ink to compress; the
        // segment should still split rather than loop or panic, leaving the
        // wide bar alone on the first line.
        let plans = vec![
            fixed_width_plan(0, 126.0),
            fixed_width_plan(1, 14.0),
            fixed_width_plan(2, 14.0),
        ];
        let spacing = Spacing::default();
        let indents = Indents {
            first: 0.0,
            rest: 0.0,
        };
        let mut systems = Vec::new();
        balanced_segment(&plans, &spacing, 0.65, 112.0, &indents, 0, 3, &mut systems);
        assert_eq!(systems, vec![0..1, 1..3]);
    }

    #[test]
    fn balanced_segment_puts_a_mid_segment_oversized_measure_on_its_own_line() {
        // Same shape, but the oversized bar sits in the middle of the forced
        // segment rather than opening it.
        let plans = vec![
            fixed_width_plan(0, 14.0),
            fixed_width_plan(1, 126.0),
            fixed_width_plan(2, 14.0),
        ];
        let spacing = Spacing::default();
        let indents = Indents {
            first: 0.0,
            rest: 0.0,
        };
        let mut systems = Vec::new();
        balanced_segment(&plans, &spacing, 0.65, 112.0, &indents, 0, 3, &mut systems);
        assert_eq!(systems, vec![0..1, 1..2, 2..3]);
    }

    #[test]
    fn solve_stretch_for_with_least_one_never_compresses() {
        // A system already too wide at factor 1, with no floor to reach for:
        // it clamps to 1 rather than overflow further.
        let total = |stretch: f32| 12.0 * stretch;
        assert_eq!(solve_stretch_for(10.0, 1.0, total), 1.0);
    }

    #[test]
    fn solve_stretch_for_still_stretches_up_when_short() {
        // Short of the line at factor 1: `least` plays no part in stretching
        // a system up to fill it.
        let total = |stretch: f32| 10.0 * stretch;
        let stretch = solve_stretch_for(15.0, 0.5, total);
        assert!((stretch - 1.5).abs() < 1e-3, "got {stretch}");
    }

    #[test]
    fn solve_stretch_for_compresses_to_the_factor_that_fits() {
        let total = |stretch: f32| 12.0 * stretch;
        let stretch = solve_stretch_for(10.0, 0.5, total);
        assert!((stretch - 10.0 / 12.0).abs() < 1e-3, "got {stretch}");
    }

    #[test]
    fn solve_stretch_for_settles_at_least_when_even_that_overflows() {
        let total = |stretch: f32| 12.0 * stretch;
        assert_eq!(solve_stretch_for(10.0, 0.9, total), 0.9);
    }

    #[test]
    fn a_system_that_only_fits_once_compressed_stays_whole() {
        let options = EngraveOptions {
            system: SystemStyle {
                least_stretch: 0.8,
                ..EngraveOptions::default().system
            },
            ..EngraveOptions::default()
        };
        let plans = vec![quarter_notes_plan(0, 4), quarter_notes_plan(1, 4)];
        let natural = system_natural_width(&plans, &options.spacing);
        // 10% over the line at natural width; compressible to fit within the
        // 0.8 floor.
        let width = natural / 1.1;
        let indents = Indents {
            first: 0.0,
            rest: 0.0,
        };
        let forced = vec![false; plans.len()];
        let systems = break_systems(&plans, &options, width, &indents, &forced);
        assert_eq!(
            systems.len(),
            1,
            "a system 10% over the line should still fit once compressed"
        );
        let stretch = solve_stretch(&plans, &options, width);
        assert!(
            stretch > 0.8 && stretch < 1.0,
            "expected a compressed factor between the floor and 1, got {stretch}"
        );
        let drawn: f32 = plans
            .iter()
            .enumerate()
            .map(|(index, plan)| measure_width(plan, &options.spacing, stretch, index == 0))
            .sum();
        assert!(
            (drawn - width).abs() < 1e-2,
            "the solved factor should fill the line exactly: drawn {drawn}, width {width}"
        );
    }

    #[test]
    fn a_system_needing_tighter_than_the_floor_still_breaks() {
        let options = EngraveOptions {
            system: SystemStyle {
                least_stretch: 0.8,
                ..EngraveOptions::default().system
            },
            ..EngraveOptions::default()
        };
        let plans = vec![quarter_notes_plan(0, 4), quarter_notes_plan(1, 4)];
        let natural = system_natural_width(&plans, &options.spacing);
        // Needs roughly a 0.77 factor to fit, tighter than the 0.8 floor.
        let width = natural / 1.3;
        let indents = Indents {
            first: 0.0,
            rest: 0.0,
        };
        let forced = vec![false; plans.len()];
        let systems = break_systems(&plans, &options, width, &indents, &forced);
        assert_eq!(
            systems.len(),
            2,
            "a system needing tighter than the floor should still break"
        );
    }

    #[test]
    fn compression_never_pulls_a_floor_bound_column_closer() {
        let spacing = Spacing::default();
        let plan = MeasurePlan {
            id: Id::default(),
            index: 0,
            span: 1,
            number: 1,
            columns: vec![
                Column {
                    onset: Beats::new(0, 1),
                    extents: vec![Extent {
                        track: Track::Pooled,
                        lead: 0.0,
                        ink_lead: 0.0,
                        body: 1.0,
                        gap: 1.0,
                        lead_source: None,
                        body_source: None,
                    }],
                    sounding: None,
                },
                Column {
                    // A wide lead (an accidental stack, say) that dwarfs the
                    // curve's ideal width for a quarter note, so the ink
                    // floor sets this column's position, not the curve.
                    onset: Beats::new(1, 4),
                    extents: vec![Extent {
                        track: Track::Pooled,
                        lead: 20.0,
                        ink_lead: 20.0,
                        body: 1.0,
                        gap: 1.0,
                        lead_source: None,
                        body_source: None,
                    }],
                    sounding: None,
                },
            ],
            prefix_inline: 0.0,
            prefix_at_system_start: 0.0,
            suffix: 0.0,
            end_clef: 0.0,
        };
        let (natural, _) = column_positions(&plan, &spacing, 1.0);
        let (compressed, _) = column_positions(&plan, &spacing, 0.5);
        assert_eq!(
            natural[1], compressed[1],
            "an ink floor should hold at any stretch, not just at 1"
        );
    }

    #[test]
    fn equal_mode_compresses_an_over_wide_system_without_panicking() {
        let options = EngraveOptions {
            system: SystemStyle {
                measure_widths: MeasureWidthMode::Equal,
                least_stretch: 0.5,
                ..EngraveOptions::default().system
            },
            ..EngraveOptions::default()
        };
        let plans = vec![quarter_notes_plan(0, 4), quarter_notes_plan(1, 4)];
        let natural = system_natural_width(&plans, &options.spacing);
        let width = natural / 1.2;
        // Not the first or last system, so it is always justified.
        let stretches = system_stretches(&plans, &options, width, false, false);
        assert_eq!(stretches.len(), plans.len());
        for &stretch in &stretches {
            assert!(stretch.is_finite() && stretch > 0.0, "got {stretch}");
        }
        let drawn: f32 = plans
            .iter()
            .zip(&stretches)
            .enumerate()
            .map(|(index, (plan, &stretch))| {
                measure_width(plan, &options.spacing, stretch, index == 0)
            })
            .sum();
        assert!(
            (drawn - width).abs() < 1e-2,
            "an over-wide Equal system should still fill the line: drawn {drawn}, width {width}"
        );
    }

    #[test]
    fn least_stretch_above_one_clamps_to_one() {
        // A saved document could carry a `least_stretch` above 1; that must
        // not raise the floor past the natural width it is meant to sit
        // under and stretch an over-wide system even further.
        let normal = EngraveOptions {
            system: SystemStyle {
                least_stretch: 1.0,
                ..EngraveOptions::default().system
            },
            ..EngraveOptions::default()
        };
        let over = EngraveOptions {
            system: SystemStyle {
                least_stretch: 2.0,
                ..EngraveOptions::default().system
            },
            ..EngraveOptions::default()
        };
        let plans = vec![quarter_notes_plan(0, 4), quarter_notes_plan(1, 4)];
        let natural = system_natural_width(&plans, &normal.spacing);
        let width = natural / 1.3;
        let indents = Indents {
            first: 0.0,
            rest: 0.0,
        };
        let forced = vec![false; plans.len()];
        assert_eq!(
            break_systems(&plans, &over, width, &indents, &forced),
            break_systems(&plans, &normal, width, &indents, &forced),
            "a least_stretch above 1 should break exactly as 1.0 does"
        );
        assert_eq!(
            solve_stretch(&plans, &over, width),
            solve_stretch(&plans, &normal, width),
        );
    }

    #[test]
    fn least_stretch_at_or_below_zero_clamps_to_the_floor() {
        // Clamped the same way `shrink_to_fit` clamps `least_scale`: 0 or below would let
        // `solve_stretch_for` settle at 0 rather than the 0.05 floor, once a
        // line is narrow enough that even the floor-only width overflows it.
        let zero = EngraveOptions {
            system: SystemStyle {
                least_stretch: 0.0,
                ..EngraveOptions::default().system
            },
            ..EngraveOptions::default()
        };
        let plans = vec![quarter_notes_plan(0, 4), quarter_notes_plan(1, 4)];
        let floor_only: f32 = plans
            .iter()
            .enumerate()
            .map(|(index, plan)| measure_width(plan, &zero.spacing, 0.0, index == 0))
            .sum();
        let width = floor_only * 0.5;
        let stretch = solve_stretch(&plans, &zero, width);
        assert_eq!(
            stretch, 0.05,
            "an unclamped 0.0 would settle at 0 instead of the 0.05 floor"
        );
    }

    /// `count` equal-width measures at `columns` each, one measure natural
    /// width apart from `index`, for `break_systems`/`balanced_segment` tests
    /// that reason about widths as whole multiples of one measure.
    fn equal_measures(count: usize, columns: usize) -> Vec<MeasurePlan> {
        (0..count)
            .map(|index| quarter_notes_plan(index, columns))
            .collect()
    }

    #[test]
    fn as_source_splits_a_four_bar_overflow_two_and_two_not_three_and_one() {
        // A forced segment of 4 bars that fits neither on one line nor,
        // packed greedily, on two even ones: greedy would leave bars 1-3
        // together and bar 4 alone, stretched across the whole next line.
        // A trailing bar the source marks a break before, closing the
        // 4-bar segment under test without a break inside it.
        let plans = equal_measures(5, 4);
        let options = EngraveOptions {
            system: SystemStyle {
                least_stretch: 1.0,
                ..EngraveOptions::default().system
            },
            ..EngraveOptions::default()
        };
        let bar = natural_width(&plans[0], &options.spacing, true);
        let width = bar * 3.5;
        let indents = Indents {
            first: 0.0,
            rest: 0.0,
        };
        let mut forced = vec![false; plans.len()];
        forced[4] = true;
        let systems = break_systems(&plans, &options, width, &indents, &forced);
        assert_eq!(
            systems,
            vec![0..2, 2..4, 4..5],
            "a 4-bar overflow should split evenly, not leave a lone last bar"
        );
    }

    #[test]
    fn own_mode_keeps_the_same_four_bar_overflow_greedy() {
        // The same 4-bar overflow as above, but with no source break at
        // all: `SystemBreaks::Own` (and a source with no breaks) must still
        // pack greedily, leaving bar 4 alone, exactly as before balancing
        // existed.
        let plans = equal_measures(4, 4);
        let options = EngraveOptions {
            system: SystemStyle {
                least_stretch: 1.0,
                ..EngraveOptions::default().system
            },
            ..EngraveOptions::default()
        };
        let bar = natural_width(&plans[0], &options.spacing, true);
        let width = bar * 3.5;
        let indents = Indents {
            first: 0.0,
            rest: 0.0,
        };
        let forced = vec![false; plans.len()];
        let systems = break_systems(&plans, &options, width, &indents, &forced);
        assert_eq!(
            systems,
            vec![0..3, 3..4],
            "own-mode breaking must stay greedy and unchanged"
        );
    }

    #[test]
    fn as_source_splits_a_five_bar_overflow_three_and_two_not_four_and_one() {
        // A forced segment of 5 bars fits two lines only as 2+3 or 3+2;
        // greedy fills the first line as full as it can (4+1), so the
        // balance must pick the split that keeps that same line count even,
        // and break ties toward the heavier first line (3+2, not 2+3).
        let plans = equal_measures(6, 4);
        let options = EngraveOptions {
            system: SystemStyle {
                least_stretch: 1.0,
                ..EngraveOptions::default().system
            },
            ..EngraveOptions::default()
        };
        let bar = natural_width(&plans[0], &options.spacing, true);
        let width = bar * 4.5;
        let indents = Indents {
            first: 0.0,
            rest: 0.0,
        };
        let mut forced = vec![false; plans.len()];
        forced[5] = true;
        let systems = break_systems(&plans, &options, width, &indents, &forced);
        assert_eq!(
            systems,
            vec![0..3, 3..5, 5..6],
            "a 5-bar overflow should split 3+2, not leave a lone last bar"
        );
    }

    #[test]
    fn a_forced_segment_past_the_first_system_balances_at_the_rest_indent() {
        // A trivial one-bar segment first (its own system, at the score's
        // first-system indent), then the same 4-bar overflow as above as the
        // *second* forced segment: its balance must read the width available
        // to a system that is not first, `indents.rest`, from how many
        // systems came before it — not fall back to `indents.first` as if it
        // were still system 0.
        let plans = equal_measures(6, 4);
        let options = EngraveOptions {
            system: SystemStyle {
                least_stretch: 1.0,
                ..EngraveOptions::default().system
            },
            ..EngraveOptions::default()
        };
        let bar = natural_width(&plans[0], &options.spacing, true);
        let width = bar * 3.5;
        let indents = Indents {
            first: bar * 2.0,
            rest: 0.0,
        };
        let mut forced = vec![false; plans.len()];
        forced[1] = true;
        forced[5] = true;
        let systems = break_systems(&plans, &options, width, &indents, &forced);
        assert_eq!(
            systems,
            vec![0..1, 1..3, 3..5, 5..6],
            "the second forced segment should balance as 2+2 at the rest indent, \
             not skew as if the first-system indent still applied"
        );
    }

    /// A measure with a rolled chord at onset 0 in voice 1 (with an
    /// accidental, so its own lead is never zero) and a plain chord in voice
    /// 2, optionally carrying a clef change. Isolated in its own function so
    /// the onset-0 column's lead can be compared across variants that differ
    /// only in the arpeggio and the clef change.
    fn arpeggio_lead_score(arpeggio: Option<Arpeggio>, clef_change: Option<Clef>) -> Score {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.key = Some(Key::C_MAJOR);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
        measure.right_barline = Barline::Final;

        let mut rolled =
            Chord::single(Pitch::new(Step::F, 1, 4), Duration::new(NoteValue::Quarter));
        rolled.notes[0].accidental = Some(Accidental::Sharp);
        rolled.arpeggio = arpeggio;
        let mut voice1 = Voice::new(1);
        voice1.events.push(Event::Chord(rolled));
        voice1
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
        voice1
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));

        let mut plain = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
        plain.clef_change = clef_change;
        let mut voice2 = Voice::new(2);
        voice2.events.push(Event::Chord(plain));
        voice2
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
        voice2
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));

        measure.voices.push(voice1);
        measure.voices.push(voice2);

        Score {
            info: ScoreInfo::default(),
            parts: vec![Part {
                source_id: "P1".into(),
                staves: vec![Staff::new(vec![measure])],
                ..Part::default()
            }],
            ..Score::default()
        }
    }

    /// The lead reserved at onset 0 of `arpeggio_lead_score`'s single measure.
    fn onset_zero_lead(
        metrics: &Metrics,
        arpeggio: Option<Arpeggio>,
        clef_change: Option<Clef>,
    ) -> f32 {
        let score = arpeggio_lead_score(arpeggio, clef_change);
        let options = EngraveOptions::default();
        let staves = staff_keys(&score, &options.parts);
        let attributes = resolve_attributes(&score, &staves);
        let (octaves, _) = octave_displacements(&score, &staves, &attributes);
        let plans = plan_measures(&score, &staves, &attributes, &octaves, metrics, &options);
        plans[0].columns[0].first_lead()
    }

    #[test]
    fn a_rolled_chord_gets_room_before_its_accidentals() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);

        let plain_lead = onset_zero_lead(&metrics, None, None);
        let rolled_lead =
            onset_zero_lead(&metrics, Some(Arpeggio::Rolled { direction: None }), None);
        let reserved = arpeggio_lead(&metrics, Arpeggio::Rolled { direction: None });
        assert!(
            (rolled_lead - plain_lead - reserved).abs() < 1e-4,
            "the rolled chord's lead should grow by exactly arpeggio_lead: \
             plain {plain_lead}, rolled {rolled_lead}, arpeggio_lead {reserved}"
        );

        // A clef change on the other voice, at the same onset, has to clear
        // the arpeggio too, not only the accidental it already cleared.
        let with_clef = onset_zero_lead(
            &metrics,
            Some(Arpeggio::Rolled { direction: None }),
            Some(Clef::BASS),
        );
        let clef_lead = clef_change_lead(&metrics, &Clef::BASS);
        assert!(
            (with_clef - rolled_lead - clef_lead).abs() < 1e-4,
            "the clef change's lead should stack on top of the arpeggio's: \
             rolled {rolled_lead}, with_clef {with_clef}, clef_lead {clef_lead}"
        );

        // The arithmetic above is only planning; check the emit path too, by
        // drawing the same score and asking whether the clef glyph actually
        // clears where the arpeggio's wiggle will start under T7's rule
        // (right edge at the accidental's x minus `ARPEGGIO_GAP`).
        let mut drawn =
            arpeggio_lead_score(Some(Arpeggio::Rolled { direction: None }), Some(Clef::BASS));
        drawn.assign_ids();
        let layout = engrave(
            &drawn,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let marks = &layout.pages[0].systems[0].staves[0].measures[0].marks;
        let clef = marks
            .iter()
            .find_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.glyph == Clef::BASS.shape.change_glyph_name() => {
                    Some(glyph)
                }
                _ => None,
            })
            .expect("the mid-measure clef change should be drawn");
        let accidental = marks
            .iter()
            .find_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Accidental => Some(glyph),
                _ => None,
            })
            .expect("the rolled chord's accidental should be drawn");
        let arpeggio_start = accidental.position.x - reserved;
        assert!(
            clef.position.x + metrics.width(clef.glyph) * clef.scale <= arpeggio_start + 1e-4,
            "the clef change should stand clear of the room reserved for the arpeggio's wiggle: \
             clef right edge {}, arpeggio start {arpeggio_start}",
            clef.position.x + metrics.width(clef.glyph) * clef.scale
        );
    }

    /// One staff, 4/4, a whole rest in each bar; `bars` gives each bar's clef
    /// and whether the source starts a new system there.
    fn clef_bars_score(bars: &[(Clef, bool)]) -> Score {
        let measures = bars
            .iter()
            .enumerate()
            .map(|(index, (clef, breaks))| {
                let mut measure = Measure::new(index as u32 + 1);
                measure.attributes.clef = Some(*clef);
                measure.attributes.key = Some(Key::C_MAJOR);
                measure.attributes.time = Some(TimeSignature::new(4, 4));
                measure.source_break = breaks.then_some(SourceBreak::System);
                let mut voice = Voice::new(1);
                voice
                    .events
                    .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
                measure.voices.push(voice);
                measure
            })
            .collect();
        let mut score = Score {
            info: ScoreInfo::default(),
            parts: vec![Part {
                source_id: "P1".into(),
                staves: vec![Staff::new(measures)],
                ..Part::default()
            }],
            ..Score::default()
        };
        score.assign_ids();
        score
    }

    fn clef_glyphs(measure: &layout::MeasureLayout) -> Vec<&GlyphMark> {
        measure
            .marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Clef => Some(glyph),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_clef_change_inside_a_system_stands_before_the_previous_barline() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).expect("the font should load");
        let metrics = Metrics::new(&font, &otofu_font::NominalText);

        let score = clef_bars_score(&[
            (Clef::TREBLE, false),
            (Clef::BASS, false),
            (Clef::BASS, false),
        ]);
        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let measures = &layout.pages[0].systems[0].staves[0].measures;
        assert_eq!(measures.len(), 3, "the three bars should share a system");

        let drawn = clef_glyphs(&measures[0]);
        assert_eq!(
            drawn.len(),
            2,
            "bar 1 holds its opening clef and the change"
        );
        let change = drawn
            .iter()
            .find(|glyph| glyph.glyph == Clef::BASS.shape.change_glyph_name())
            .expect("the bass clef should be drawn in bar 1, before its barline");
        assert_eq!(change.scale, clef_change_scale(Clef::BASS.shape));
        let (_, ink_right) = clef_change_ink(&metrics, &Clef::BASS);
        let barline_left = measures[0].right - metrics.thin_barline;
        assert!(
            (barline_left - (change.position.x + ink_right) - END_CLEF_GAP).abs() < 1e-3,
            "the clef's right ink should stand {END_CLEF_GAP} before the barline's ink: \
             clef right {}, barline left {barline_left}",
            change.position.x + ink_right
        );

        assert!(
            clef_glyphs(&measures[1]).is_empty(),
            "the bar the change opens prints no clef of its own"
        );
        assert!(clef_glyphs(&measures[2]).is_empty());
    }

    #[test]
    fn a_clef_change_opening_a_system_keeps_its_full_size_clef() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).expect("the font should load");

        let score = clef_bars_score(&[
            (Clef::TREBLE, false),
            (Clef::TREBLE, false),
            (Clef::BASS, true),
            (Clef::BASS, false),
        ]);
        let options = EngraveOptions {
            system: SystemStyle {
                breaks: SystemBreaks::AsSource,
                ..EngraveOptions::default().system
            },
            ..EngraveOptions::default()
        };
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let systems = &layout.pages[0].systems;
        assert_eq!(systems.len(), 2);

        let ends_first = &systems[0].staves[0].measures;
        let last = ends_first.last().expect("the first system has bars");
        assert!(
            clef_glyphs(last)
                .iter()
                .all(|glyph| glyph.glyph != Clef::BASS.shape.change_glyph_name()),
            "no courtesy clef is drawn at the end of a system"
        );

        let opens_second = &systems[1].staves[0].measures[0];
        let drawn = clef_glyphs(opens_second);
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].glyph, Clef::BASS.shape.glyph_name());
        assert_eq!(drawn[0].scale, 1.0);
    }

    #[test]
    fn a_measure_reserves_room_for_the_clef_change_after_it_unless_it_ends_the_system() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).expect("the font should load");
        let metrics = Metrics::new(&font, &otofu_font::NominalText);

        let score = clef_bars_score(&[
            (Clef::TREBLE, false),
            (Clef::BASS, false),
            (Clef::BASS, false),
        ]);
        let options = EngraveOptions::default();
        let staves = staff_keys(&score, &options.parts);
        let attributes = resolve_attributes(&score, &staves);
        let (octaves, _) = octave_displacements(&score, &staves, &attributes);
        let plans = plan_measures(&score, &staves, &attributes, &octaves, &metrics, &options);

        let reserve = end_clef_reserve(&metrics, &Clef::BASS);
        assert!((plans[0].end_clef - reserve).abs() < 1e-6);
        assert_eq!(plans[1].end_clef, 0.0);
        assert_eq!(plans[2].end_clef, 0.0);
        assert_eq!(system_end_clef(&plans[..1]), reserve);
        assert_eq!(
            measure_width(&plans[0], &options.spacing, 1.0, true),
            plans[0].prefix_at_system_start
                + column_positions(&plans[0], &options.spacing, 1.0).1
                + plans[0].suffix
                + reserve
        );
    }

    /// One staff, 4/4, one bar per entry of `alternating`, single voice: a
    /// half-note tremolo pair (C5/E5 under `TREMOLO_PAIR_RATIO`) followed by
    /// two plain quarters of the same pitches. An entry of `true` gives its
    /// bar's pair the flag that makes it valid; `false` leaves the two
    /// chords as just two written halves.
    fn tremolo_pair_spacing_score(alternating: [bool; 2]) -> Score {
        let paired = Duration::new(NoteValue::Half).with_tuplet(TREMOLO_PAIR_RATIO);
        let quarter = Duration::new(NoteValue::Quarter);

        let measures = alternating
            .into_iter()
            .enumerate()
            .map(|(index, alternating)| {
                let mut measure = Measure::new(index as u32 + 1);
                measure.attributes.clef = Some(Clef::TREBLE);
                measure.attributes.key = Some(Key::C_MAJOR);
                measure.attributes.time = Some(TimeSignature::new(4, 4));
                measure.right_barline = Barline::Final;

                let mut first = Chord::single(Pitch::new(Step::C, 0, 5), paired);
                if alternating {
                    first.tremolo = Some(Tremolo::alternating(3));
                }
                let second = Chord::single(Pitch::new(Step::E, 0, 5), paired);
                let third = Chord::single(Pitch::new(Step::C, 0, 5), quarter);
                let fourth = Chord::single(Pitch::new(Step::E, 0, 5), quarter);

                let mut voice = Voice::new(1);
                voice.events.push(Event::Chord(first));
                voice.events.push(Event::Chord(second));
                voice.events.push(Event::Chord(third));
                voice.events.push(Event::Chord(fourth));
                measure.voices.push(voice);
                measure
            })
            .collect();

        Score {
            info: ScoreInfo::default(),
            parts: vec![Part {
                source_id: "P1".into(),
                staves: vec![Staff::new(measures)],
                ..Part::default()
            }],
            ..Score::default()
        }
    }

    #[test]
    fn a_tremolo_pair_is_spaced_by_its_sounding_length() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let options = EngraveOptions::default();

        let score = tremolo_pair_spacing_score([true, false]);
        let staves = staff_keys(&score, &options.parts);
        let attributes = resolve_attributes(&score, &staves);
        let (octaves, _) = octave_displacements(&score, &staves, &attributes);
        let plans = plan_measures(&score, &staves, &attributes, &octaves, &metrics, &options);

        // A half and a quarter notehead can differ in width, which shows up
        // in every gap regardless of the tremolo flag; isolated here so it
        // does not get mistaken for the room `TREMOLO_PAIR_LEAD` reserves.
        let half_chord = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Half));
        let quarter_chord =
            Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
        let head_difference = metrics.width(chord_head(&metrics, &half_chord))
            - metrics.width(chord_head(&metrics, &quarter_chord));

        // Stretch 0 turns off the ideal-width curve entirely (`ideal.max(required)`
        // with `ideal == 0`), so every gap comes only from the body/gap/lead
        // arithmetic `TREMOLO_PAIR_LEAD` feeds into.
        let (paired_positions, _) = column_positions(&plans[0], &options.spacing, 0.0);
        let pair_gap = paired_positions[1] - paired_positions[0];
        let quarters_gap = paired_positions[3] - paired_positions[2];
        assert!(
            (pair_gap - quarters_gap - TREMOLO_PAIR_LEAD - head_difference).abs() < 0.01,
            "a valid pair's gap should exceed the plain quarters' by \
             TREMOLO_PAIR_LEAD plus the notehead width difference: pair {pair_gap}, \
             quarters {quarters_gap}, head difference {head_difference}"
        );

        let (unpaired_positions, _) = column_positions(&plans[1], &options.spacing, 0.0);
        let unpaired_pair_gap = unpaired_positions[1] - unpaired_positions[0];
        let unpaired_quarters_gap = unpaired_positions[3] - unpaired_positions[2];
        assert!(
            (unpaired_pair_gap - unpaired_quarters_gap - head_difference).abs() < 0.01,
            "with the tremolo flag cleared the two gaps should differ only by \
             notehead width, with no TREMOLO_PAIR_LEAD added: pair {unpaired_pair_gap}, \
             quarters {unpaired_quarters_gap}, head difference {head_difference}"
        );
    }

    fn plain_harmony_anchor(below: bool) -> DirectionAnchor {
        DirectionAnchor {
            source: Source::new(Id::UNASSIGNED),
            kind: DirectionKind::Harmony(Harmony {
                root: HarmonyNote {
                    step: Step::C,
                    alter: 0,
                },
                kind: ChordKind::Major,
                text: None,
                bass: None,
                degrees: Vec::new(),
            }),
            x: 0.0,
            moment: 0.0,
            shift: 0.0,
            align: None,
            middle: 0.0,
            end: 0.0,
            below,
            source_height: None,
            lift: 0.0,
            floor: f32::MIN,
        }
    }

    fn words_anchor(below: bool) -> DirectionAnchor {
        DirectionAnchor {
            source: Source::new(Id::UNASSIGNED),
            kind: DirectionKind::Words {
                text: "dolce".to_string(),
                italic: false,
                bold: false,
            },
            x: 0.0,
            moment: 0.0,
            shift: 0.0,
            align: None,
            middle: 0.0,
            end: 0.0,
            below,
            source_height: None,
            lift: 0.0,
            floor: f32::MIN,
        }
    }

    fn dynamic_anchor(below: bool) -> DirectionAnchor {
        DirectionAnchor {
            source: Source::new(Id::UNASSIGNED),
            kind: DirectionKind::Dynamic("mf".to_string()),
            x: 0.0,
            moment: 0.0,
            shift: 0.0,
            align: None,
            middle: 0.0,
            end: 0.0,
            below,
            source_height: None,
            lift: 0.0,
            floor: f32::MIN,
        }
    }

    /// A footprint is a dry run of the very drawing placement does, so the
    /// columns it names must be the columns the placed row has ink in.
    #[test]
    fn a_rows_footprint_covers_the_columns_it_is_drawn_in() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);

        let anchor = |kind: DirectionKind, x: f32, below: bool| DirectionAnchor {
            source: Source::new(Id::UNASSIGNED),
            kind,
            x,
            moment: x,
            shift: 0.0,
            align: None,
            middle: x,
            end: x,
            below,
            source_height: None,
            lift: 0.0,
            floor: f32::MIN,
        };
        let staff_anchors = vec![
            anchor(DirectionKind::Dynamic("p".to_string()), 10.0, true),
            anchor(
                DirectionKind::HairpinStart {
                    number: 1,
                    shape: Hairpin::Crescendo,
                },
                20.0,
                true,
            ),
            anchor(DirectionKind::HairpinStop { number: 1 }, 40.0, true),
            // No release, so the line runs to the right edge.
            anchor(DirectionKind::PedalDown { line: true }, 50.0, true),
            anchor(
                DirectionKind::Words {
                    text: "dolce".to_string(),
                    italic: false,
                    bold: false,
                },
                30.0,
                false,
            ),
        ];
        let anchors = vec![staff_anchors.clone(), Vec::new()];
        let (offsets, top) = ([0.0, 20.0], 0.0);
        let mut system = SystemLayout {
            left: 0.0,
            right: 100.0,
            staves: [0.0, 20.0]
                .map(|top| StaffLayout {
                    top,
                    ..StaffLayout::default()
                })
                .to_vec(),
            marks: Vec::new(),
        };
        let columns = columns_to(system.right);

        let footprint = |system: &SystemLayout, index: usize, below: bool| {
            row_footprint(
                &metrics,
                system,
                &anchors[index],
                index,
                below,
                &offsets,
                top,
                columns,
            )
        };
        let under = footprint(&system, 0, true).expect("the staff has directions below");
        let over = footprint(&system, 0, false).expect("the staff has directions above");
        assert!(
            footprint(&system, 1, true).is_none() && footprint(&system, 1, false).is_none(),
            "a staff with no directions has no footprint"
        );

        let footprints = vec![
            RowFootprints {
                below: Some(under.clone()),
                above: Some(over.clone()),
            },
            RowFootprints::default(),
        ];
        place_directions(
            &mut system,
            &metrics,
            &anchors,
            &offsets,
            top,
            &footprints,
            &[true],
            &CrossStaff::default(),
        );
        let staff = &system.staves[0];
        let (mut below, mut above) = (Vec::new(), Vec::new());
        for mark in &staff.marks {
            let rect = hit::bounds(mark, &metrics);
            if rect.top > staff.top + STAFF_SPAN {
                below.push(mark);
            } else if rect.bottom < staff.top {
                above.push(mark);
            } else {
                panic!("a row mark touches the staff it stands clear of: {rect:?}");
            }
        }

        for (name, footprint, placed) in [("below", &under, below), ("above", &over, above)] {
            assert!(!placed.is_empty(), "nothing was placed {name}");
            let drawn = marks_skyline(placed, &metrics, columns, TextDepth::Descent);
            let inked = |skyline: &Skyline| -> Vec<bool> {
                skyline.top.iter().map(|top| top.is_finite()).collect()
            };
            assert_eq!(
                inked(footprint),
                inked(&drawn),
                "the {name} footprint differs from the columns the row is drawn in"
            );
        }
        // The pedal line runs on to the right edge, so the footprint must too.
        let last = under.top.len() - 1 - 2;
        assert!(
            under.top[last].is_finite(),
            "the unreleased pedal line should reach the right edge"
        );
    }

    /// A beam-shaped obstacle spanning `[left, right]` at `baseline`, thick
    /// enough for `ink_in_x_range` to read as real ink.
    fn beam_obstacle(left: f32, right: f32, baseline: f32) -> Mark {
        let mut path = otofu_drawlist::Path::new();
        path.move_to(left, baseline);
        path.line_to(right, baseline);
        path.line_to(right, baseline + 0.3);
        path.line_to(left, baseline + 0.3);
        path.close();
        Mark::from(PathMark {
            role: MarkRole::Beam,
            path,
            stroke: None,
        })
    }

    /// The floor bounds a dodged direction's *box*, not its reference: a
    /// dynamic's reference is the middle of a box that extends half its
    /// width to either side, so clamping the reference alone would still let
    /// a wide mark's own left edge cross the floor. And where the box cannot
    /// clear an obstacle without doing that, the direction is left exactly
    /// where it started rather than at a partial, still-colliding shift.
    #[test]
    fn a_dodge_never_lets_its_box_cross_the_floor() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);

        let mut anchor = dynamic_anchor(true);
        anchor.kind = DirectionKind::Dynamic("ff".to_string());
        anchor.middle = 10.0;
        let baseline = 20.0;
        let beam = beam_obstacle(9.0, 20.0, baseline);
        let obstacles = [&beam];

        let (_, natural_box, _) =
            dodge_gap_ink(&metrics, &anchor, anchor.middle, baseline, &[], f32::MIN);
        assert!(
            natural_box.right > 9.0,
            "the fixture is only useful if the dynamic's natural box actually \
             reaches the beam: {natural_box:?}"
        );

        // Too little room left of the natural box to clear a beam that reaches
        // to x=20: the dodge must give up rather than leave the box's own
        // left edge past the floor.
        let tight_floor = natural_box.left - 0.05;
        let (reference, box_, cleared) = dodge_gap_ink(
            &metrics,
            &anchor,
            anchor.middle,
            baseline,
            &obstacles,
            tight_floor,
        );
        assert!(
            !cleared,
            "a dodge left on its floor is not clear of its obstacle"
        );
        assert_eq!(
            (reference, box_),
            (anchor.middle, natural_box),
            "a dodge that cannot clear its obstacle without crossing the floor \
             must leave the direction exactly where it started"
        );

        // Generous room clears the beam fully, and the box's own left edge
        // never passes the floor even though it is well short of the
        // reference that would cross it.
        let generous_floor = natural_box.left - 5.0;
        let (_, cleared_box, cleared) = dodge_gap_ink(
            &metrics,
            &anchor,
            anchor.middle,
            baseline,
            &obstacles,
            generous_floor,
        );
        assert!(
            cleared,
            "generous room should let the dodge clear its obstacle"
        );
        assert!(
            cleared_box.left >= generous_floor - 1e-4,
            "the box's own left edge must never cross the floor: {cleared_box:?} \
             vs floor {generous_floor}"
        );
        assert!(
            cleared_box.right <= 9.0 - DODGE_CLEARANCE + 1e-4,
            "the cleared box should sit clear of the beam: {cleared_box:?}"
        );
    }

    /// [`dodge_vertically`] tries the band nearer the direction's own staff
    /// first, falls back to the far one where the near band is too short, and
    /// gives up — answering `None` — where neither is.
    #[test]
    fn a_vertical_dodge_prefers_the_near_band_then_the_far_one_then_gives_up() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);

        // Placed above its own staff, so the own staff is the lower of the
        // pair the gap sits between: the near band is the one under the beam,
        // the far one the one above it.
        let anchor = dynamic_anchor(false);
        let (reference, baseline) = (0.0, 10.0);
        let natural = direction_bounds(&metrics, &anchor, reference, baseline);
        let beam = beam_obstacle(natural.left - 1.0, natural.right + 1.0, 5.0);
        let obstacles = [&beam];
        let empty_staff = |top: f32| StaffLayout {
            top,
            ..StaffLayout::default()
        };

        // The near band, between the beam (bottom at 5.3) and the own staff
        // (top at 20.0), is generous; the far one is not read at all.
        let own = empty_staff(20.0);
        let far = empty_staff(-30.0);
        let near_baseline = dodge_vertically(
            &metrics, &anchor, reference, baseline, &obstacles, &own, own.top, &far, far.top,
        )
        .expect("a generous near band should let the dodge clear the beam");
        let near_box = direction_bounds(&metrics, &anchor, reference, near_baseline);
        assert!(
            near_box.top >= 5.3 + DODGE_CLEARANCE - 1e-4
                && near_box.bottom <= 20.0 - DODGE_CLEARANCE + 1e-4,
            "the box should land clear of the beam, inside the near band: {near_box:?}"
        );

        // Shrink the near band under what the box needs; the far one, between
        // the far staff (bottom at -16.0) and the beam (top at 5.0), still
        // has room.
        let own = empty_staff(5.5);
        let far = empty_staff(-20.0);
        let far_baseline = dodge_vertically(
            &metrics, &anchor, reference, baseline, &obstacles, &own, own.top, &far, far.top,
        )
        .expect("a generous far band should let the dodge clear the beam even once the near one is too tight");
        let far_box = direction_bounds(&metrics, &anchor, reference, far_baseline);
        assert!(
            far_box.top >= -16.0 + DODGE_CLEARANCE - 1e-4
                && far_box.bottom <= 5.0 - DODGE_CLEARANCE + 1e-4,
            "the box should land clear of the beam, inside the far band: {far_box:?}"
        );

        // Shrink both bands under what the box needs: neither fits, so the
        // fallback gives up rather than leave the box somewhere still
        // colliding.
        let own = empty_staff(5.4);
        let far = empty_staff(4.5);
        assert_eq!(
            dodge_vertically(
                &metrics, &anchor, reference, baseline, &obstacles, &own, own.top, &far, far.top,
            ),
            None,
            "with neither band big enough, the vertical dodge should give up"
        );
    }

    #[test]
    fn a_lifted_word_reaches_further_from_its_row() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);

        let mut lifted = words_anchor(false);
        lifted.lift = 2.0;
        let anchors = [lifted];
        assert_eq!(
            side_extent(&metrics, &anchors, false, true, false).extent,
            WORDS_SIZE + 2.0
        );
        // The lift is taken off what hangs towards the staff, never below
        // nothing.
        assert_eq!(
            side_extent(&metrics, &anchors, false, false, false).extent,
            0.0
        );
    }

    #[test]
    fn a_lifted_dynamic_is_drawn_off_its_row() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);

        let mut lifted = dynamic_anchor(true);
        lifted.lift = 3.0;
        let mut placed = Vec::new();
        emit_rows(
            &mut placed,
            &metrics,
            &[lifted],
            10.0,
            0.0,
            &[],
            &[],
            &[StaffLayout::default()],
            &[0.0],
            0.0,
            0,
            0.0,
            100.0,
            &CrossStaff::default(),
        );
        let ys: Vec<f32> = placed
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) => Some(glyph.position.y),
                _ => None,
            })
            .collect();
        assert!(!ys.is_empty(), "the dynamic should be drawn as glyphs");
        assert!(
            ys.iter().all(|y| (y - 13.0).abs() < 1e-4),
            "a dynamic lifted by 3.0 off a row at 10.0 is drawn at 13.0: {ys:?}"
        );
    }

    #[test]
    fn the_pedal_row_clears_a_lifted_dynamic() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);

        let pedal = DirectionAnchor {
            kind: DirectionKind::PedalDown { line: true },
            ..dynamic_anchor(true)
        };
        let flat = [dynamic_anchor(true), pedal.clone()];
        let mut raised = dynamic_anchor(true);
        raised.lift = 3.0;
        let tiered = [raised, pedal];
        let difference =
            pedal_offset(&metrics, &tiered, true) - pedal_offset(&metrics, &flat, true);
        assert!(
            (difference - 3.0).abs() < 1e-4,
            "the pedal row should stand 3.0 further out: {difference}"
        );
    }

    #[test]
    fn a_chord_name_lifts_the_words_row() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);

        let no_names = vec![words_anchor(false), dynamic_anchor(true)];
        assert_eq!(harmony_lift(&metrics, &no_names), 0.0);
        let names_below = vec![plain_harmony_anchor(true)];
        assert_eq!(harmony_lift(&metrics, &names_below), 0.0);

        let with_harmony = vec![plain_harmony_anchor(false), words_anchor(false)];
        let lift = harmony_lift(&metrics, &with_harmony);
        let rise = harmony_rise(&metrics, &with_harmony);
        let drop = direction_bounds(&metrics, &with_harmony[1], 0.0, 0.0).bottom;
        assert!(
            (lift - (rise + HARMONY_ROW_GAP + drop.max(0.0))).abs() < 1e-4,
            "the words should clear the chord names' ink by the row gap: lift {lift}, rise {rise}, drop {drop}"
        );

        let without_harmony: Vec<DirectionAnchor> = with_harmony
            .iter()
            .filter(|anchor| !matches!(anchor.kind, DirectionKind::Harmony(_)))
            .cloned()
            .collect();
        let base = side_extent(&metrics, &without_harmony, false, true, false).extent;
        let lifted = side_extent(&metrics, &with_harmony, false, true, false).extent;
        // The words stand a chord-name row further out than they would alone.
        assert!(
            (lifted - base - lift).abs() < 1e-4,
            "lifted {lifted}, base {base}, lift {lift}"
        );
    }

    /// How far the glyphs of a dynamic rise above and drop below its baseline.
    fn dynamic_reach(metrics: &Metrics, letters: &str) -> (f32, f32) {
        letters
            .chars()
            .filter_map(dynamic_glyph)
            .map(|glyph| metrics.vertical_extent(glyph))
            .fold((0.0f32, 0.0f32), |(rise, drop), (above, under)| {
                (rise.max(-above), drop.max(under))
            })
    }

    #[test]
    fn a_rows_baseline_is_set_by_the_item_that_binds() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let (rise, drop) = dynamic_reach(&metrics, "mf");
        let lowest = 10.0;

        // Words alone: the gap from the baseline, and the letters hang
        // above it.
        let words = vec![words_anchor(true)];
        let on_words = row_below(&metrics, &words, lowest, None);
        assert!((on_words - (lowest + DIRECTION_GAP + WORDS_SIZE)).abs() < 1e-4);

        // A dynamic alone clears by its own, smaller clearance.
        let dynamic = vec![dynamic_anchor(true)];
        let on_dynamic = row_below(&metrics, &dynamic, lowest, None);
        assert!(
            (on_dynamic - (lowest + DYNAMIC_CLEARANCE + rise)).abs() < 1e-4,
            "a dynamic should start {DYNAMIC_CLEARANCE} from the ink, baseline \
             {on_dynamic}"
        );

        // Together, each item clears the ink above the row by its own gap.
        let mixed = vec![dynamic_anchor(true), words_anchor(true)];
        let from_above = (DYNAMIC_CLEARANCE + rise).max(DIRECTION_GAP + WORDS_SIZE);
        assert!((row_below(&metrics, &mixed, lowest, None) - (lowest + from_above)).abs() < 1e-4);

        // And the ink below the row by its own: the dynamic hangs below the
        // baseline, the words do not.
        let from_below = (DYNAMIC_CLEARANCE + drop).max(DIRECTION_GAP);
        let exact = lowest + from_above + from_below;
        let baseline = row_below(&metrics, &mixed, lowest, Some(exact));
        assert!(
            (baseline - (lowest + from_above)).abs() < 1e-4,
            "a row that just fits should not be centred, baseline {baseline}"
        );
        let short = row_below(&metrics, &mixed, lowest, Some(exact - 1.0));
        assert!(
            (short - (lowest + from_above - 0.5)).abs() < 1e-4,
            "a row 1 sp short should give up half of it each way, baseline {short}"
        );
    }

    #[test]
    fn gap_factor_is_one_when_the_natural_span_already_fits() {
        // 4 staves at STAFF_SPAN 4.0 plus 3 gaps of 10.0 is a span of 46; a
        // room of 46 or more needs no compression.
        assert_eq!(gap_factor(4, 30.0, 46.0, 0.6), 1.0);
        assert_eq!(gap_factor(4, 30.0, 100.0, 0.6), 1.0);
    }

    #[test]
    fn gap_factor_closes_the_gaps_by_exactly_the_amount_needed() {
        // Span 4*4 + 30 = 46; a room of 40 needs the gaps scaled to
        // (40 - 16) / 30.
        let f = gap_factor(4, 30.0, 40.0, 0.6);
        assert!((f - 0.8).abs() < 1e-5, "f = {f}");
    }

    #[test]
    fn gap_factor_never_closes_past_the_floor() {
        // A room far too small for any factor above the floor to reach.
        assert_eq!(gap_factor(4, 30.0, 1.0, 0.6), 0.6);
    }

    #[test]
    fn gap_factor_is_one_with_no_gaps_to_close() {
        // A single staff has no inter-staff gap to compress.
        assert_eq!(gap_factor(1, 0.0, 1.0, 0.6), 1.0);
    }

    #[test]
    fn gap_factor_does_not_panic_when_the_floor_is_above_one() {
        // A floor above 1.0 is nonsense a caller could still hand in; the
        // factor still comes out at the ceiling rather than panicking.
        assert_eq!(gap_factor(4, 30.0, 1.0, 1.5), 1.0);
    }

    #[test]
    fn fitted_options_scales_the_three_gaps_and_sets_the_staff_size() {
        let options = EngraveOptions::default();
        // Far enough above the floors that none of them binds.
        let fitted = fitted_options(&options, 0.8, 1.0);
        assert_eq!(fitted.staff.space_mm, 1.0);
        assert_eq!(fitted.system.staff_gap, options.system.staff_gap * 0.8);
        assert_eq!(fitted.system.part_gap, options.system.part_gap * 0.8);
        assert_eq!(fitted.system.group_gap, options.system.group_gap * 0.8);
        // The system gap between systems is untouched by the fit.
        assert_eq!(fitted.system.gap, options.system.gap);
    }

    #[test]
    fn a_gap_factor_never_closes_a_gap_below_its_floor() {
        let options = EngraveOptions::default();
        let closed = with_gap_factor(&options, 0.1);
        assert_eq!(closed.system.staff_gap, 4.5);
        assert_eq!(closed.system.part_gap, 6.5);
        assert_eq!(closed.system.group_gap, 7.7);

        let open = with_gap_factor(&options, 1.0);
        assert_eq!(open.system.staff_gap, options.system.staff_gap);
        assert_eq!(open.system.part_gap, options.system.part_gap);
        assert_eq!(open.system.group_gap, options.system.group_gap);

        // A floor only stops a gap from closing; it never widens one that was
        // set below it.
        let mut tight = options.clone();
        tight.system.staff_gap = 4.0;
        assert_eq!(with_gap_factor(&tight, 0.1).system.staff_gap, 4.0);
    }

    #[test]
    fn a_saved_floor_that_is_negative_or_not_a_number_still_reads_sensibly() {
        // Negative reads as 0, and anything not finite as the default floor of
        // its kind; neither may exceed the gap itself.
        assert_eq!(least_gap(-3.0, 4.5, 9.5), 0.0);
        assert_eq!(least_gap(f32::NAN, 4.5, 9.5), 4.5);
        assert_eq!(least_gap(f32::INFINITY, 4.5, 9.5), 4.5);
        assert_eq!(least_gap(20.0, 4.5, 9.5), 9.5);
        assert_eq!(least_gap(4.5, 4.5, 3.0), 3.0);
    }

    #[test]
    fn fit_with_floors_closes_every_gap_to_its_floor_before_scaling_the_staff() {
        // Three staves, two boundaries of 10 sp whose floors are 6 and 8. A
        // room that holds the floors exactly needs no staff scaling.
        let boundaries = [(10.0, 6.0), (10.0, 8.0)];
        let fixed = STAFF_SPAN * 3.0;
        let fits = fit_with_floors(3, &boundaries, fixed + 14.0, 1.75, 100.0);
        assert_eq!(fits.space_mm, 1.75);
        // One sp short of the floors: the staff scales and every gap sits at
        // its floor.
        let body_mm = 1.75 * (fixed + 14.0 - 1.0 + 20.0);
        let scales = fit_with_floors(3, &boundaries, fixed + 14.0 - 1.0, 1.75, body_mm);
        assert_eq!(scales.gap_factor, 0.0);
        let expected = fitting_space(body_mm, fixed + 14.0, 20.0);
        assert!(
            (scales.space_mm - expected).abs() < 1e-4,
            "space_mm = {}, expected {expected}",
            scales.space_mm
        );
    }

    #[test]
    fn fitting_space_fills_the_body_exactly() {
        // The space that exactly fills body_mm at a given span, and back.
        let body_mm = 257.0;
        let span = 200.0;
        let fixed = 20.0;
        let space = fitting_space(body_mm, span, fixed);
        assert!((space * (span + fixed) - body_mm).abs() < 1e-3, "{space}");
    }

    #[test]
    fn fit_returns_the_nominal_space_when_compression_is_enough() {
        // Span 4*4 + 30 = 46; a room of 40 needs a partial factor, same as
        // `gap_factor_closes_the_gaps_by_exactly_the_amount_needed`, and never
        // touches `body_mm` since it is not floored.
        let f = fit(4, 30.0, 0.6, 40.0, 2.0, 0.0);
        assert!((f.gap_factor - 0.8).abs() < 1e-5, "f = {}", f.gap_factor);
        assert_eq!(f.space_mm, 2.0);
    }

    #[test]
    fn footer_baseline_hangs_below_the_text_block() {
        let baseline = footer_baseline(100.0, 90.0, 1.4, 120.0);
        assert!((baseline - 102.4).abs() < 1e-4, "baseline = {baseline}");
    }

    #[test]
    fn footer_baseline_drops_below_ink_in_the_margin() {
        let baseline = footer_baseline(100.0, 103.0, 1.4, 120.0);
        assert!((baseline - 105.4).abs() < 1e-4, "baseline = {baseline}");
    }

    #[test]
    fn footer_baseline_keeps_its_descenders_on_the_paper() {
        let baseline = footer_baseline(100.0, 119.0, 1.4, 120.0);
        assert!((baseline - 119.3).abs() < 1e-4, "baseline = {baseline}");
    }

    #[test]
    fn fit_scales_the_whole_staff_when_the_floor_is_not_enough() {
        // A room of 1.0 sp at 1.75 mm leaves 20.0 sp of heading
        // (body_mm = 1.75 * (1.0 + 20.0)); even the floored span
        // 4*4 + 30*0.6 = 34 does not fit that room, so the staff itself
        // scales down to fill body_mm exactly at the floored span.
        let body_mm = 1.75 * 21.0;
        let f = fit(4, 30.0, 0.6, 1.0, 1.75, body_mm);
        assert_eq!(f.gap_factor, 0.6);
        let expected = fitting_space(body_mm, 34.0, 20.0);
        assert!(
            (f.space_mm - expected).abs() < 1e-4,
            "space_mm = {}, expected {expected}",
            f.space_mm
        );
    }

    /// Synthetic systems for `pack_pages` / `page_fits` tests: system `i`'s
    /// span at factor 1 is `fixed[i] + gaps[i]`, and its extent is 2 staff
    /// spaces of ink above and below that span.
    fn synthetic_spans(fixed: &[f32], gaps: &[f32]) -> (Vec<f32>, Vec<(f32, f32)>) {
        let spans: Vec<f32> = fixed.iter().zip(gaps).map(|(f, g)| f + g).collect();
        let extents = spans.iter().map(|span| (-2.0, span + 2.0)).collect();
        (spans, extents)
    }

    /// Options carrying only the two fields `pack_pages` reads besides the
    /// three gaps (which the synthetic `span_at` bypasses).
    fn pack_test_options(gap: f32, per_page: SystemsPerPage) -> EngraveOptions {
        EngraveOptions {
            system: SystemStyle {
                gap,
                per_page,
                ..SystemStyle::default()
            },
            ..EngraveOptions::default()
        }
    }

    #[test]
    fn pack_pages_matches_assign_pages_when_closing_up_gains_nothing() {
        // Every fixture here has gaps that close to nothing, or ink or a
        // system limit that stops the page whatever they do, so the floors
        // cannot take another system and the pages stand as `assign_pages`
        // lays them out.
        let assert_matches = |extents: &[(f32, f32)],
                              spans: &[f32],
                              span_at: &dyn Fn(usize, f32) -> f32,
                              options: &EngraveOptions,
                              room: &PageRoom| {
            let expected = assign_pages(
                extents,
                spans,
                &ink_clearances(extents),
                room.first_page_height,
                room.page_height,
                options,
                room.ink_budget,
            );
            let packed = pack_pages(
                extents,
                spans,
                &ink_clearances(extents),
                span_at,
                room,
                options,
            );
            let packed_ranges: Vec<_> = packed.iter().map(|(range, _)| range.clone()).collect();
            assert_eq!(
                packed_ranges, expected,
                "extents = {extents:?}, spans = {spans:?}"
            );
            assert!(packed.iter().all(|(_, factor)| *factor == 1.0));
        };

        // A first system taller than the page, then three short ones, under
        // `AtMost(2)`: exercises the multi-page, system-limited path
        // `assign_pages` itself takes.
        {
            let fixed = [150.0, 10.0, 10.0, 10.0];
            let gaps = [0.0, 0.0, 0.0, 0.0];
            let (spans, extents) = synthetic_spans(&fixed, &gaps);
            let span_at = |i: usize, f: f32| fixed[i] + gaps[i] * f;
            let options = pack_test_options(5.0, SystemsPerPage::AtMost(2));
            let room = PageRoom {
                first_page_height: 100.0,
                page_height: 100.0,
                ink_budget: 0.0,
            };
            assert_matches(&extents, &spans, &span_at, &options, &room);
        }

        // Four equal systems, no per-page limit: the staff-line test, not
        // the system count, is what caps each page.
        {
            let fixed = [30.0, 30.0, 30.0, 30.0];
            let gaps = [0.0, 0.0, 0.0, 0.0];
            let (spans, extents) = synthetic_spans(&fixed, &gaps);
            let span_at = |i: usize, f: f32| fixed[i] + gaps[i] * f;
            let options = pack_test_options(5.0, SystemsPerPage::Fit);
            let room = PageRoom {
                first_page_height: 70.0,
                page_height: 70.0,
                ink_budget: 0.0,
            };
            assert_matches(&extents, &spans, &span_at, &options, &room);
        }

        // A system whose ink reaches far below its own staff: the ink test,
        // not the staff-line test, is what stops the page, even though the
        // next system's staff lines alone would fit.
        {
            let spans = [10.0, 10.0, 10.0];
            let extents = [(-2.0, 12.0), (-2.0, 55.0), (-2.0, 12.0)];
            let span_at = |i: usize, _f: f32| spans[i];
            let options = pack_test_options(5.0, SystemsPerPage::Fit);
            let room = PageRoom {
                first_page_height: 30.0,
                page_height: 30.0,
                ink_budget: 0.0,
            };
            assert_matches(&extents, &spans, &span_at, &options, &room);
        }
    }

    #[test]
    fn pack_pages_closes_gaps_to_share_a_page_between_two_short_systems() {
        let fixed = [20.0, 20.0];
        let gaps = [40.0, 40.0];
        let (spans, extents) = synthetic_spans(&fixed, &gaps);
        // A gap closes no further than 0.6 of itself, as `with_gap_factor`
        // would clamp it to its floor.
        let floor = 0.6;
        let span_at = |i: usize, f: f32| fixed[i] + gaps[i] * f.max(floor);
        let options = pack_test_options(5.0, SystemsPerPage::Fit);
        let room = PageRoom {
            first_page_height: 100.0,
            page_height: 100.0,
            ink_budget: 0.0,
        };
        // At factor 1 the pair overruns a 100 sp page (span 60 + top 65 =
        // 125); at the floor it clears it, so packing closes the gap.
        let packed = pack_pages(
            &extents,
            &spans,
            &ink_clearances(&extents),
            &span_at,
            &room,
            &options,
        );
        assert_eq!(packed.len(), 1, "{packed:?}");
        let (range, factor) = &packed[0];
        assert_eq!(*range, 0..2);
        assert!(*factor > floor && *factor < 1.0, "factor = {factor}");
        let systems = SystemMetrics {
            extents: &extents,
            spans: &spans,
            clear: &ink_clearances(&extents),
            span_at: &span_at,
        };
        assert!(page_fits(
            range.clone(),
            *factor,
            &systems,
            room.page_height,
            room.ink_budget,
            &options
        ));
        assert!(!page_fits(
            range.clone(),
            *factor + 1e-3,
            &systems,
            room.page_height,
            room.ink_budget,
            &options
        ));
    }

    #[test]
    fn pack_pages_leaves_a_pair_one_per_page_when_even_the_floor_does_not_fit() {
        let fixed = [20.0, 20.0];
        let gaps = [40.0, 40.0];
        let (spans, extents) = synthetic_spans(&fixed, &gaps);
        let span_at = |i: usize, f: f32| fixed[i] + gaps[i] * f.max(0.6);
        let options = pack_test_options(5.0, SystemsPerPage::Fit);
        let room = PageRoom {
            first_page_height: 80.0,
            page_height: 80.0,
            ink_budget: 0.0,
        };
        // The same pair as above on a page too short for even the floored
        // pair (93 sp against 80): each system keeps its own page.
        let packed = pack_pages(
            &extents,
            &spans,
            &ink_clearances(&extents),
            &span_at,
            &room,
            &options,
        );
        assert_eq!(packed, vec![(0..1, 1.0), (1..2, 1.0)]);
    }

    #[test]
    fn pack_pages_extends_past_one_more_system_when_the_floor_allows_it() {
        let fixed = [10.0, 10.0, 10.0];
        let gaps = [20.0, 20.0, 20.0];
        let (spans, extents) = synthetic_spans(&fixed, &gaps);
        let floor = 0.4;
        let span_at = |i: usize, f: f32| fixed[i] + gaps[i] * f.max(floor);
        let options = pack_test_options(5.0, SystemsPerPage::Fit);
        let room = PageRoom {
            first_page_height: 64.5,
            page_height: 64.5,
            ink_budget: 10.0,
        };
        // Only the first system fits at factor 1 (top + span already 65 for
        // a second); at the floor all three fit (64 sp of staff, against a
        // 64.45 sp limit), so packing extends past taking just one more.
        let packed = pack_pages(
            &extents,
            &spans,
            &ink_clearances(&extents),
            &span_at,
            &room,
            &options,
        );
        assert_eq!(packed.len(), 1, "{packed:?}");
        let (range, factor) = &packed[0];
        assert_eq!(*range, 0..3);
        assert!(*factor >= floor && *factor < 1.0, "factor = {factor}");
    }

    #[test]
    fn pack_pages_does_not_pack_under_at_most_one_system_per_page() {
        let fixed = [10.0, 10.0, 10.0];
        let gaps = [5.0, 5.0, 5.0];
        let (spans, extents) = synthetic_spans(&fixed, &gaps);
        let span_at = |i: usize, f: f32| fixed[i] + gaps[i] * f;
        let options = pack_test_options(5.0, SystemsPerPage::AtMost(1));
        let room = PageRoom {
            first_page_height: 1000.0,
            page_height: 1000.0,
            ink_budget: 1000.0,
        };
        // Room enough to pack every system onto one page, but the per-page
        // system limit stops the greedy fill before packing ever gets to
        // try, exactly as it stops `assign_pages`.
        let packed = pack_pages(
            &extents,
            &spans,
            &ink_clearances(&extents),
            &span_at,
            &room,
            &options,
        );
        assert_eq!(packed, vec![(0..1, 1.0), (1..2, 1.0), (2..3, 1.0)]);
    }

    #[test]
    fn pack_pages_always_takes_the_first_system_of_a_page_however_tall() {
        let fixed = [200.0, 10.0];
        let gaps = [0.0, 0.0];
        let (spans, extents) = synthetic_spans(&fixed, &gaps);
        let span_at = |i: usize, f: f32| fixed[i] + gaps[i] * f;
        let options = pack_test_options(5.0, SystemsPerPage::Fit);
        let room = PageRoom {
            first_page_height: 50.0,
            page_height: 50.0,
            ink_budget: 0.0,
        };
        // The first system alone is four times the page height; it still
        // gets a page of its own rather than being refused.
        let packed = pack_pages(
            &extents,
            &spans,
            &ink_clearances(&extents),
            &span_at,
            &room,
            &options,
        );
        assert_eq!(packed[0], (0..1, 1.0));
    }

    /// Systems 20 sp tall at factor 1 and 15 sp at the floor (half their
    /// inner gaps), the shape the packing tests below stack on a page.
    fn closable_systems(count: usize) -> (Vec<f32>, Vec<(f32, f32)>) {
        synthetic_spans(&vec![10.0; count], &vec![10.0; count])
    }

    #[test]
    fn packing_that_saves_no_page_leaves_every_page_open() {
        let (spans, extents) = closable_systems(5);
        let span_at = |_: usize, f: f32| 10.0 + 10.0 * f.max(0.5);
        let options = pack_test_options(5.0, SystemsPerPage::Fit);
        // Three systems fill a page at factor 1 (70 sp) and four at the floor
        // (75 sp). Five systems take two pages either way, so closing page 1
        // to four would cramp it for nothing.
        let room = PageRoom {
            first_page_height: 80.0,
            page_height: 80.0,
            ink_budget: 0.0,
        };
        let expected = assign_pages(
            &extents,
            &spans,
            &ink_clearances(&extents),
            room.first_page_height,
            room.page_height,
            &options,
            room.ink_budget,
        );
        assert_eq!(expected, vec![0..3, 3..5]);
        let packed = pack_pages(
            &extents,
            &spans,
            &ink_clearances(&extents),
            &span_at,
            &room,
            &options,
        );
        let open: Vec<_> = expected.into_iter().map(|range| (range, 1.0)).collect();
        assert_eq!(packed, open);
    }

    #[test]
    fn only_the_pages_that_must_close_up_do() {
        let (spans, extents) = closable_systems(10);
        let span_at = |_: usize, f: f32| 10.0 + 10.0 * f.max(0.5);
        let options = pack_test_options(5.0, SystemsPerPage::Fit);
        // Three per page at factor 1 means four pages; four per page at the
        // floor means three. Only the last page has to take more than it
        // would open, so the first two stay as they were.
        let room = PageRoom {
            first_page_height: 80.0,
            page_height: 80.0,
            ink_budget: 0.0,
        };
        let packed = pack_pages(
            &extents,
            &spans,
            &ink_clearances(&extents),
            &span_at,
            &room,
            &options,
        );
        let ranges: Vec<_> = packed.iter().map(|(range, _)| range.clone()).collect();
        assert_eq!(ranges, vec![0..3, 3..6, 6..10], "{packed:?}");
        assert_eq!(packed[0].1, 1.0);
        assert_eq!(packed[1].1, 1.0);
        let factor = packed[2].1;
        assert!(factor > 0.0 && factor < 1.0, "factor = {factor}");
        let systems = SystemMetrics {
            extents: &extents,
            spans: &spans,
            clear: &ink_clearances(&extents),
            span_at: &span_at,
        };
        assert!(page_fits(
            6..10,
            factor,
            &systems,
            room.page_height,
            room.ink_budget,
            &options
        ));
        assert!(!page_fits(
            6..10,
            factor + 1e-3,
            &systems,
            room.page_height,
            room.ink_budget,
            &options
        ));
    }

    #[test]
    fn a_page_closes_its_system_gap_too() {
        let (spans, extents) = closable_systems(2);
        let span_at = |_: usize, f: f32| 10.0 + 10.0 * f.max(0.5);
        let options = pack_test_options(13.0, SystemsPerPage::Fit);
        let room = PageRoom {
            first_page_height: 41.0,
            page_height: 41.0,
            ink_budget: 0.0,
        };
        // The pair at the staff floors is 15 + 13 + 15 = 43 sp, 2 sp too
        // tall; it fits only once the 13 sp between the systems closes to the
        // system floor too (37.7 sp).
        let packed = pack_pages(
            &extents,
            &spans,
            &ink_clearances(&extents),
            &span_at,
            &room,
            &options,
        );
        assert_eq!(packed.len(), 1, "{packed:?}");
        let (range, factor) = &packed[0];
        assert_eq!(*range, 0..2);
        assert!(*factor < 1.0, "factor = {factor}");
        let page_gap = packed_system_gap(&options, *factor);
        assert!(
            page_gap >= options.system.least_gaps.system - 1e-4 && page_gap < 13.0,
            "page_gap = {page_gap}"
        );

        // Premise: with the system gap unable to close, two pages.
        let mut fixed_gap = options.clone();
        fixed_gap.system.least_gaps.system = 13.0;
        let apart = pack_pages(
            &extents,
            &spans,
            &ink_clearances(&extents),
            &span_at,
            &room,
            &fixed_gap,
        );
        assert_eq!(apart, vec![(0..1, 1.0), (1..2, 1.0)]);
    }

    #[test]
    fn system_spacing_spreads_from_the_pages_own_gap() {
        let (spans, extents) = closable_systems(2);
        let clear = ink_clearances(&extents);
        let options = pack_test_options(13.0, SystemsPerPage::Fit);
        // A page closed to a gap of 8 holds two systems of 20 sp whose ink
        // ends 2 sp below the last staff line: 20 + 8 + 20 + 2 = 50 sp.
        let tight = system_spacing(&extents, &spans, &clear, 50.0, &options, false, 8.0);
        assert!((tight - 8.0).abs() < 1e-4, "gap = {tight}");
        // Spare height is shared from that gap, not from `system.gap`.
        let spread = system_spacing(&extents, &spans, &clear, 53.0, &options, false, 8.0);
        assert!((spread - 11.0).abs() < 1e-4, "gap = {spread}");
        // The last page is never spread.
        let last = system_spacing(&extents, &spans, &clear, 90.0, &options, true, 8.0);
        assert_eq!(last, 8.0);
    }

    #[test]
    fn stack_overflows_reports_a_staff_line_past_the_page() {
        let (spans, extents) = closable_systems(2);
        let clear = ink_clearances(&extents);
        // Two systems of 20 sp stacked at a gap of 5 end at 20 + 5 + 20 = 45.
        let at = |available: f32, ink_budget: f32| {
            stack_overflows(0..2, &extents, &spans, &clear, available, ink_budget, 5.0)
        };
        assert!(at(44.9, f32::INFINITY), "a staff line is 0.1 sp too low");
        assert!(!at(45.0, f32::INFINITY), "a staff line at the edge fits");
        // Their ink hangs 2 sp below the last staff line.
        assert!(at(45.0, 1.9), "ink is 0.1 sp past the budget");
        assert!(!at(45.0, 2.0));
        // A page always takes its first system, however tall.
        assert!(!stack_overflows(
            0..1,
            &extents,
            &spans,
            &clear,
            5.0,
            0.0,
            5.0
        ));
    }

    #[test]
    fn next_top_puts_a_system_gap_or_its_ink_clearance_below_the_last() {
        let previous = Some((0, 10.0, 20.0));
        // The system gap binds: 10 + 20 + 5 = 35, against 10 + 12 = 22.
        assert_eq!(next_top(previous, 1, &|_| 12.0, 5.0), 35.0);
        // The ink binds: 10 + 40 = 50, against 35.
        assert_eq!(next_top(previous, 1, &|_| 40.0, 5.0), 50.0);
        // The clearance is read for the system above, not the one placed.
        let by_pair = |pair: usize| [40.0, 1.0][pair];
        assert_eq!(next_top(previous, 1, &by_pair, 5.0), 50.0);
        // Nothing above: the system starts the page.
        assert_eq!(next_top(None, 0, &|_| 40.0, 5.0), 0.0);
    }

    /// One treble staff of four whole-note bars, two to a system. Bar `low`
    /// holds E3, far below the staff, and bar `high` holds C6, far above it;
    /// the other bars hold B4, which stays inside the staff (a rest would let
    /// two bars merge into one multi-measure rest and swallow the break).
    fn skyline_pair_score(low: usize, high: usize) -> Score {
        let measures = (0..4)
            .map(|index| {
                let mut measure = Measure::new(index as u32 + 1);
                if index == 0 {
                    measure.attributes.clef = Some(Clef::TREBLE);
                }
                if index == 2 {
                    measure.source_break = Some(SourceBreak::System);
                }
                if index == 3 {
                    measure.right_barline = Barline::Final;
                }
                let pitch = match index {
                    i if i == low => Pitch::new(Step::E, 0, 3),
                    i if i == high => Pitch::new(Step::C, 0, 6),
                    _ => Pitch::new(Step::B, 0, 4),
                };
                let mut voice = Voice::new(1);
                voice.events.push(Event::Chord(Chord::single(
                    pitch,
                    Duration::new(NoteValue::Whole),
                )));
                measure.voices.push(voice);
                measure
            })
            .collect();
        score_of(vec![part_of("P1", vec![measures])])
    }

    /// Options that break systems where the source says to and stack them
    /// `gap` apart, so that the nominal gap is the smallest distance the pair
    /// can take and the ink decides whether it takes more.
    fn skyline_pair_options(gap: f32) -> EngraveOptions {
        let mut options = EngraveOptions::default();
        options.system.breaks = SystemBreaks::AsSource;
        options.system.gap = gap;
        options
    }

    /// `system` moved back so that its first staff's top line is at 0, which
    /// is where the extents and skylines are measured from.
    fn at_origin(system: &SystemLayout) -> SystemLayout {
        let mut moved = system.clone();
        moved.translate(-system.staves[0].top);
        moved
    }

    /// Runs `check` with the music font, or skips without one.
    fn with_test_font(check: impl FnOnce(&otofu_font::SmuflFont)) {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        check(&font);
    }

    /// The boxes of a system's noteheads and ledger lines that stand outside
    /// its staff: the ink the two notes of `skyline_pair_score` put there.
    fn outlying_note_ink(system: &SystemLayout, metrics: &Metrics) -> Vec<Rect> {
        system
            .marks()
            .filter(|mark| matches!(mark.role(), MarkRole::Notehead | MarkRole::LedgerLine))
            .map(|mark| hit::bounds(mark, metrics))
            .filter(|rect| {
                rect.bottom < system.staves[0].top || rect.top > system.staves[0].top + STAFF_SPAN
            })
            .collect()
    }

    #[test]
    fn systems_interleave_where_their_ink_shares_no_column() {
        with_test_font(|font| {
            let metrics = Metrics::new(font, &otofu_font::NominalText);
            let options = skyline_pair_options(6.0);
            let layout = engrave(
                &skyline_pair_score(0, 2),
                font,
                &otofu_font::NominalText,
                &options,
            );
            assert_eq!(layout.pages.len(), 1, "premise: both systems share a page");
            let systems = &layout.pages[0].systems;
            assert_eq!(systems.len(), 2, "premise: the source breaks after bar 2");

            // The low note of the first system and the high note of the
            // second stand in different columns, a clearance apart or more.
            let low = outlying_note_ink(&systems[0], &metrics);
            let high = outlying_note_ink(&systems[1], &metrics);
            assert!(!low.is_empty() && !high.is_empty());
            for (a, b) in low.iter().flat_map(|a| high.iter().map(move |b| (a, b))) {
                assert!(
                    a.left > b.right + INK_CLEARANCE || b.left > a.right + INK_CLEARANCE,
                    "premise: notes at x {}..{} and {}..{} share a column",
                    a.left,
                    a.right,
                    b.left,
                    b.right
                );
            }

            // Whole extents would keep the staves further apart than the
            // nominal gap; that is what the skylines no longer ask for.
            let upper = system_extent(&at_origin(&systems[0]), &metrics);
            let lower = system_extent(&at_origin(&systems[1]), &metrics);
            let by_extent = upper.1 + INK_CLEARANCE - lower.0;
            let by_gap = STAFF_SPAN + options.system.gap;
            assert!(
                by_extent > by_gap + 1.0,
                "premise: extents ask for {by_extent} sp, the gap for {by_gap} sp"
            );

            let gap = systems[1].staves[0].top - (systems[0].staves[0].top + STAFF_SPAN);
            assert!(
                (gap - options.system.gap).abs() < 1e-3,
                "the systems should sit a system gap apart, got {gap}"
            );
        });
    }

    #[test]
    fn ink_sharing_a_column_still_keeps_its_clearance() {
        with_test_font(|font| {
            let metrics = Metrics::new(font, &otofu_font::NominalText);
            let options = skyline_pair_options(6.0);
            let layout = engrave(
                &skyline_pair_score(0, 3),
                font,
                &otofu_font::NominalText,
                &options,
            );
            let systems = &layout.pages[0].systems;
            assert_eq!(systems.len(), 2, "premise: the source breaks after bar 2");

            let low = outlying_note_ink(&systems[0], &metrics);
            let high = outlying_note_ink(&systems[1], &metrics);
            let lowest = low.iter().map(|rect| rect.bottom).fold(f32::MIN, f32::max);
            let highest = high.iter().map(|rect| rect.top).fold(f32::MAX, f32::min);
            assert!(
                low.iter()
                    .any(|a| high.iter().any(|b| a.left < b.right && b.left < a.right)),
                "premise: the two notes stand over the same part of the line"
            );

            let gap = systems[1].staves[0].top - (systems[0].staves[0].top + STAFF_SPAN);
            assert!(
                gap > options.system.gap + 0.5,
                "ink in one column should push the systems apart, got {gap}"
            );
            assert!(
                lowest + SYSTEM_CLEARANCE <= highest + 1e-3,
                "ink above reaches {lowest}, ink below starts at {highest}"
            );
        });
    }

    #[test]
    fn a_skyline_never_asks_more_than_the_extents() {
        with_test_font(|font| {
            let metrics = Metrics::new(font, &otofu_font::NominalText);
            for (low, high) in [(0, 2), (0, 3), (1, 2), (3, 0)] {
                let options = skyline_pair_options(6.0);
                let layout = engrave(
                    &skyline_pair_score(low, high),
                    font,
                    &otofu_font::NominalText,
                    &options,
                );
                let page_width = options.page.size.width_mm / layout.pages[0].staff_space_mm;
                let columns = (page_width / SKYLINE_COLUMN).ceil() as usize + 1;
                for page in &layout.pages {
                    let drawn: Vec<SystemLayout> = page.systems.iter().map(at_origin).collect();
                    let extents: Vec<(f32, f32)> = drawn
                        .iter()
                        .map(|system| system_extent(system, &metrics))
                        .collect();
                    let skylines: Vec<Skyline> = drawn
                        .iter()
                        .map(|system| system_skyline(system, &metrics, columns))
                        .collect();
                    let by_extent = ink_clearances(&extents);
                    let by_skyline = skyline_clearances(&skylines);
                    for pair in 0..drawn.len().saturating_sub(1) {
                        assert!(
                            by_skyline[pair] <= by_extent[pair] + 1e-4,
                            "notes in bars ({low}, {high}), pair {pair}: skyline asks {}, \
                             extents {}",
                            by_skyline[pair],
                            by_extent[pair]
                        );
                    }
                }
            }
        });
    }

    /// A part of one staff per entry of `staff_measures`.
    fn part_of(source_id: &str, staff_measures: Vec<Vec<Measure>>) -> Part {
        Part {
            source_id: source_id.into(),
            staves: staff_measures.into_iter().map(Staff::new).collect(),
            ..Part::default()
        }
    }

    /// A score with ids assigned, ready for `visible_staves`.
    fn score_of(parts: Vec<Part>) -> Score {
        let mut score = Score {
            parts,
            ..Score::default()
        };
        score.assign_ids();
        score
    }

    fn rest_measure(number: u32) -> Measure {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
        measure.voices.push(voice);
        measure
    }

    /// A whole-measure rest carrying a dynamic, to check that a direction on a
    /// rest does not by itself keep a staff from counting as empty.
    fn rest_measure_with_dynamic(number: u32) -> Measure {
        let mut measure = rest_measure(number);
        if let Event::Rest(rest) = &mut measure.voices[0].events[0] {
            rest.directions.push(Direction {
                kind: DirectionKind::Dynamic("p".into()),
                placement: None,
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            });
        }
        measure
    }

    fn chord_measure(number: u32) -> Measure {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            Duration::new(NoteValue::Whole),
        )));
        measure.voices.push(voice);
        measure
    }

    fn hidden(mut measure: Measure) -> Measure {
        measure.hidden_in_source = true;
        measure
    }

    /// The id of the chord in a single-voice, single-event measure.
    fn chord_id(measure: &Measure) -> Id {
        match &measure.voices[0].events[0] {
            Event::Chord(chord) => chord.id,
            Event::Rest(_) => panic!("expected a chord"),
        }
    }

    #[test]
    fn a_rest_direction_does_not_keep_an_empty_staff_and_always_hides_it_past_the_first_system() {
        // A second, unrelated part with a note keeps the "never hide
        // everything" fallback from masking what is under test here.
        let score = score_of(vec![
            part_of("P1", vec![vec![rest_measure_with_dynamic(1)]]),
            part_of("P2", vec![vec![chord_measure(1)]]),
        ]);
        let staves = staff_keys(&score, &Parts::All);
        let places = EventPlaces::build(&score, &staves);
        let visible = visible_staves(
            &score,
            &staves,
            0..=0,
            HideEmptyStaves::Always,
            false,
            &places,
        );
        assert_eq!(visible, vec![false, true]);
    }

    #[test]
    fn always_still_shows_an_empty_staff_in_the_first_system() {
        // A second, reliably visible part means the assertion below can only
        // pass if the first-system exemption itself works, rather than by
        // accident of the "never hide everything" fallback rescuing a sole
        // part.
        let score = score_of(vec![
            part_of("P1", vec![vec![rest_measure_with_dynamic(1)]]),
            part_of("P2", vec![vec![chord_measure(1)]]),
        ]);
        let staves = staff_keys(&score, &Parts::All);
        let places = EventPlaces::build(&score, &staves);
        let visible = visible_staves(
            &score,
            &staves,
            0..=0,
            HideEmptyStaves::Always,
            true,
            &places,
        );
        assert_eq!(visible, vec![true, true]);
    }

    #[test]
    fn a_chord_keeps_a_staff_visible() {
        let score = score_of(vec![
            part_of("P1", vec![vec![chord_measure(1)]]),
            part_of("P2", vec![vec![chord_measure(1)]]),
        ]);
        let staves = staff_keys(&score, &Parts::All);
        let places = EventPlaces::build(&score, &staves);
        let visible = visible_staves(
            &score,
            &staves,
            0..=0,
            HideEmptyStaves::Always,
            false,
            &places,
        );
        assert_eq!(visible, vec![true, true]);
    }

    /// Builds the score `a_slur_passing_through_an_all_rest_system_keeps_its_staff`
    /// and its negative control share: a part rests through the middle of
    /// three measures, and a second, reliably visible part alongside it.
    /// `with_slur` decides whether the first part's outer chords are joined
    /// by a slur.
    fn slur_through_rest_score(with_slur: bool) -> Score {
        let mut score = score_of(vec![
            part_of(
                "P1",
                vec![vec![chord_measure(1), rest_measure(2), chord_measure(3)]],
            ),
            part_of(
                "P2",
                vec![vec![chord_measure(1), chord_measure(2), chord_measure(3)]],
            ),
        ]);
        if with_slur {
            let from = chord_id(&score.parts[0].staves[0].measures[0]);
            let to = chord_id(&score.parts[0].staves[0].measures[2]);
            score.parts[0]
                .spanners
                .push(Spanner::new(SpannerKind::Slur, from, to));
            score.assign_ids();
        }
        score
    }

    #[test]
    fn a_slur_passing_through_an_all_rest_system_keeps_its_staff() {
        let score = slur_through_rest_score(true);
        let staves = staff_keys(&score, &Parts::All);
        let places = EventPlaces::build(&score, &staves);
        // The middle system holds only the rest measure; the slur reaches
        // into it from both sides.
        let visible = visible_staves(
            &score,
            &staves,
            1..=1,
            HideEmptyStaves::Always,
            false,
            &places,
        );
        assert_eq!(visible, vec![true, true]);
    }

    #[test]
    fn a_staff_resting_through_a_system_hides_without_a_slur_reaching_in() {
        let score = slur_through_rest_score(false);
        let staves = staff_keys(&score, &Parts::All);
        let places = EventPlaces::build(&score, &staves);
        let visible = visible_staves(
            &score,
            &staves,
            1..=1,
            HideEmptyStaves::Always,
            false,
            &places,
        );
        assert_eq!(visible, vec![false, true]);
    }

    #[test]
    fn a_two_staff_part_shows_both_staves_when_only_one_is_empty() {
        // A separate, reliably visible part rules out the "never hide
        // everything" fallback from rescuing both of this part's own staves.
        let score = score_of(vec![
            part_of("P1", vec![vec![rest_measure(1)], vec![chord_measure(1)]]),
            part_of("P2", vec![vec![chord_measure(1)]]),
        ]);
        let staves = staff_keys(&score, &Parts::All);
        let places = EventPlaces::build(&score, &staves);
        let visible = visible_staves(
            &score,
            &staves,
            0..=0,
            HideEmptyStaves::Always,
            false,
            &places,
        );
        assert_eq!(visible, vec![true, true, true]);
    }

    #[test]
    fn as_source_hides_an_empty_staff_the_source_flagged_in_part_of_the_range() {
        let score = score_of(vec![
            part_of("P1", vec![vec![hidden(rest_measure(1)), rest_measure(2)]]),
            part_of("P2", vec![vec![chord_measure(1), chord_measure(2)]]),
            part_of("P3", vec![vec![rest_measure(1), rest_measure(2)]]),
        ]);
        let staves = staff_keys(&score, &Parts::All);
        let places = EventPlaces::build(&score, &staves);
        let visible = visible_staves(
            &score,
            &staves,
            0..=1,
            HideEmptyStaves::AsSource,
            false,
            &places,
        );
        assert_eq!(
            visible,
            vec![false, true, true],
            "a flag in one measure hides an empty staff; no flag keeps one"
        );
    }

    #[test]
    fn as_source_honours_a_fully_flagged_range_even_in_the_first_system() {
        // A second part keeps the "never hide everything" fallback from
        // masking the hide under test.
        let score = score_of(vec![
            part_of(
                "P1",
                vec![vec![hidden(rest_measure(1)), hidden(rest_measure(2))]],
            ),
            part_of("P2", vec![vec![chord_measure(1), chord_measure(2)]]),
        ]);
        let staves = staff_keys(&score, &Parts::All);
        let places = EventPlaces::build(&score, &staves);
        let visible = visible_staves(
            &score,
            &staves,
            0..=1,
            HideEmptyStaves::AsSource,
            true,
            &places,
        );
        assert_eq!(visible, vec![false, true]);
    }

    #[test]
    fn as_source_with_the_flag_on_a_staff_holding_a_note_shows_it() {
        let score = score_of(vec![
            part_of("P1", vec![vec![hidden(chord_measure(1))]]),
            part_of("P2", vec![vec![chord_measure(1)]]),
        ]);
        let staves = staff_keys(&score, &Parts::All);
        let places = EventPlaces::build(&score, &staves);
        let visible = visible_staves(
            &score,
            &staves,
            0..=0,
            HideEmptyStaves::AsSource,
            false,
            &places,
        );
        assert_eq!(visible, vec![true, true]);
    }

    #[test]
    fn never_shows_every_staff_however_empty_or_flagged() {
        // Both parts are empty and fully flagged, which `AsSource` and
        // `Always` would both hide; `Never` must show both regardless, so
        // this cannot pass merely because the "never hide everything"
        // fallback rescues a sole surviving part.
        let score = score_of(vec![
            part_of("P1", vec![vec![hidden(rest_measure(1))]]),
            part_of("P2", vec![vec![hidden(rest_measure(1))]]),
        ]);
        let staves = staff_keys(&score, &Parts::All);
        let places = EventPlaces::build(&score, &staves);
        let visible = visible_staves(
            &score,
            &staves,
            0..=0,
            HideEmptyStaves::Never,
            false,
            &places,
        );
        assert_eq!(visible, vec![true, true]);
    }

    #[test]
    fn hiding_every_part_keeps_the_first_one_shown() {
        let score = score_of(vec![
            part_of("P1", vec![vec![rest_measure(1)]]),
            part_of("P2", vec![vec![rest_measure(1)]]),
        ]);
        let staves = staff_keys(&score, &Parts::All);
        let places = EventPlaces::build(&score, &staves);
        let visible = visible_staves(
            &score,
            &staves,
            0..=0,
            HideEmptyStaves::Always,
            false,
            &places,
        );
        assert_eq!(visible, vec![true, false]);
    }

    /// Engraves three sixteenths at their tightest, the middle one sung to a
    /// long syllable set with `align`, under `clearance`. Returns the middle notehead's left edge, how much of the
    /// room between the outer noteheads lies before the middle one, and where
    /// the long syllable's text starts and ends.
    fn justified_syllable(align: LyricAlign, clearance: Clearance) -> Option<(f32, f32, f32, f32)> {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return None;
        };
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(TimeSignature::new(3, 16));
        measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        for (text, align) in [
            ("a", LyricAlign::Center),
            ("Schlaflosigkeit", align),
            ("a", LyricAlign::Center),
        ] {
            let mut chord = Chord::single(
                Pitch::new(Step::B, 0, 4),
                Duration::new(NoteValue::Sixteenth),
            );
            chord.lyrics.push(Lyric {
                number: 1,
                text: text.into(),
                syllabic: Syllabic::Single,
                extend: false,
                align,
            });
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        let mut score = score_of(vec![part_of("P1", vec![vec![measure]])]);
        score.assign_ids();
        let mut options = unstretched_options();
        options.spacing.clearance = clearance;
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let staff = &layout.pages[0].systems[0].staves[0];
        let heads: Vec<f32> = staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .filter_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Notehead => {
                    Some(glyph.position.x)
                }
                _ => None,
            })
            .collect();
        let syllable = staff
            .marks
            .iter()
            .find(|mark| {
                matches!(&mark.kind, MarkKind::Text(text) if text.content == "Schlaflosigkeit")
            })
            .map(|mark| hit::bounds(mark, &metrics))?;
        let before = (heads[1] - heads[0]) / (heads[2] - heads[0]);
        Some((heads[1], before, syllable.left, syllable.right))
    }

    #[test]
    fn a_left_justified_syllable_starts_at_its_notehead() {
        for clearance in [Clearance::PerStaff, Clearance::AllStaves] {
            let Some((head, before, left, _)) = justified_syllable(LyricAlign::Left, clearance)
            else {
                return;
            };
            assert!(
                (left - head).abs() < 0.01,
                "{clearance:?}: text starts at {left}, head at {head}"
            );
            let Some((_, centred, ..)) = justified_syllable(LyricAlign::Center, clearance) else {
                return;
            };
            // Nothing of the long word reaches back towards the first note, so
            // the middle note moves towards it.
            assert!(
                before < centred - 0.05,
                "{clearance:?}: left-justified share {before} is not below centred {centred}"
            );
        }
    }

    #[test]
    fn a_right_justified_syllable_ends_at_its_notehead() {
        let Some(font) = spacing_test_font() else {
            return;
        };
        let Some((head, _, _, right)) = justified_syllable(LyricAlign::Right, Clearance::PerStaff)
        else {
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let head_right = head + metrics.width("noteheadBlack");
        assert!(
            (right - head_right).abs() < 0.01,
            "text ends at {right}, head at {head_right}"
        );
    }

    /// `verses` verses under a treble staff, over a second part whose one
    /// note is `pitch` — high enough, and with enough verses below it, the
    /// last verse's ink lands on the second staff, since the gap between the
    /// two staves is otherwise a fixed distance, blind to either staff's ink.
    fn verse_over_note_score(verses: u8, pitch: Pitch) -> Score {
        let mut sung = Measure::new(1);
        sung.attributes.clef = Some(Clef::TREBLE);
        sung.attributes.time = Some(TimeSignature::new(4, 4));
        sung.right_barline = Barline::Final;
        let mut chord = Chord::single(Pitch::new(Step::B, 0, 4), Duration::new(NoteValue::Whole));
        for number in 1..=verses {
            chord.lyrics.push(Lyric {
                number,
                text: "La".into(),
                syllabic: Syllabic::Single,
                extend: false,
                align: LyricAlign::Center,
            });
        }
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(chord));
        sung.voices.push(voice);

        let mut played = Measure::new(1);
        played.attributes.clef = Some(Clef::TREBLE);
        played.attributes.time = Some(TimeSignature::new(4, 4));
        played.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(Chord::single(
            pitch,
            Duration::new(NoteValue::Whole),
        )));
        played.voices.push(voice);

        score_of(vec![
            part_of("P1", vec![vec![sung]]),
            part_of("P2", vec![vec![played]]),
        ])
    }

    /// A page just tall enough for the score's raw offsets — no fitting or
    /// shrinking should even engage on the old gate — but not for the drawn
    /// span once a sung staff's lyrics widen the boundary below it (see
    /// `lyric_needs`): the naive gate that only looks at `staff_offsets`
    /// cannot tell this case from one that genuinely fits, and a lone system
    /// always takes its page (`assign_pages`' "at least one system"
    /// rule) regardless of how far it overruns. `engrave` has to measure the
    /// lyric floor before deciding whether to fit at all.
    #[test]
    fn a_sung_staffs_lyric_need_can_overrun_a_page_the_raw_offsets_alone_would_fit() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let mut options = EngraveOptions::default();
        let high = Pitch::new(Step::C, 0, 7);
        let score = verse_over_note_score(2, high);

        // A page whose printable height leaves exactly 21 staff spaces of
        // room: over the raw two-staff span (20 sp) but under what the
        // lyrics actually need (about 22.1 sp) — found once, by probing
        // `staff_room` at a throwaway height and solving for the one that
        // gives this room exactly.
        let want_room = 21.0;
        let body_mm =
            options.page.size.height_mm - options.page.margins.top - options.page.margins.bottom;
        let fixed = body_mm / options.staff.space_mm
            - staff_room(
                &score,
                &options,
                &otofu_font::NominalText,
                options.staff.space_mm,
            );
        let height_mm = (want_room + fixed) * options.staff.space_mm
            + options.page.margins.top
            + options.page.margins.bottom;
        options.page.size = PageSize::new(120.0, height_mm);

        let staves = staff_keys(&score, &options.parts);
        let span = staff_offsets(&score, &staves, &options)
            .last()
            .copied()
            .unwrap_or(0.0)
            + STAFF_SPAN;
        let room = staff_room(
            &score,
            &options,
            &otofu_font::NominalText,
            options.staff.space_mm,
        );
        assert!(
            span <= room,
            "premise: the raw offsets alone should already fit, span={span} room={room}"
        );

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        assert!(
            tall_overrun(&options, &layout).is_none(),
            "the last staff should not fall past the bottom margin"
        );
    }

    /// A braced grand staff (two staves of one part) whose upper staff is
    /// sung, over a note ledgered high enough that the inner, same-instrument
    /// boundary opens past its nominal gap (see `lyric_needs`). The brace
    /// `plan_furniture` draws over that boundary grows with it — taller and,
    /// since `emit_brace` scales the glyph uniformly, wider too — so the
    /// indent reserved for it (`plan_indents`, at the score's own unwidened
    /// offsets) has to grow to match, or the brace and the part name beside
    /// it cross into the page's left margin.
    #[test]
    fn a_braced_grand_staffs_sung_boundary_widens_its_own_indent() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let options = EngraveOptions::default();

        let mut sung = Measure::new(1);
        sung.attributes.clef = Some(Clef::TREBLE);
        sung.attributes.time = Some(TimeSignature::new(4, 4));
        sung.right_barline = Barline::Final;
        let mut chord = Chord::single(Pitch::new(Step::B, 0, 4), Duration::new(NoteValue::Whole));
        for number in 1..=3 {
            chord.lyrics.push(Lyric {
                number,
                text: "La".into(),
                syllabic: Syllabic::Single,
                extend: false,
                align: LyricAlign::Center,
            });
        }
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(chord));
        sung.voices.push(voice);

        // Several ledger lines above the staff, well into where the fixed
        // nominal gap would otherwise leave the lyrics.
        let mut played = Measure::new(1);
        played.attributes.clef = Some(Clef::TREBLE);
        played.attributes.time = Some(TimeSignature::new(4, 4));
        played.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 7),
            Duration::new(NoteValue::Whole),
        )));
        played.voices.push(voice);

        let mut piano = part_of("P1", vec![vec![sung], vec![played]]);
        piano.name = Some("Piano".into());

        let mut other_measure = Measure::new(1);
        other_measure.attributes.clef = Some(Clef::TREBLE);
        other_measure.attributes.time = Some(TimeSignature::new(4, 4));
        other_measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            Duration::new(NoteValue::Whole),
        )));
        other_measure.voices.push(voice);
        let mut other = part_of("P2", vec![vec![other_measure]]);
        other.name = Some("Flute".into());

        let score = score_of(vec![piano, other]);
        let layout = engrave_at(
            &score,
            &font,
            &otofu_font::NominalText,
            &options,
            options.staff.space_mm,
            f32::INFINITY,
        );
        let system = &layout.pages[0].systems[0];
        assert_eq!(
            system.staves.len(),
            3,
            "premise: two staves and a third part"
        );

        let nominal_gap = STAFF_SPAN + options.system.staff_gap;
        let opened = system.staves[1].top - system.staves[0].top;
        assert!(
            opened > nominal_gap + 1e-3,
            "premise: the grand staff's own boundary should have opened up \
             beyond its nominal {nominal_gap}, got {opened}"
        );

        // What `plan_indents` alone would have reserved, blind to the
        // widened boundary above — the indent this system would have drawn
        // at before this fix, and the width the drawn brace and part name
        // must not fall inside of.
        let staves = staff_keys(&score, &options.parts);
        let offsets = staff_offsets(&score, &staves, &options);
        let naive_indents = plan_indents(&score, &staves, &offsets, &metrics, &options, true);
        let left = options.page.margins.left / options.staff.space_mm;
        let naive_content_left = left + naive_indents.first;
        assert!(
            system.left > naive_content_left + 1e-3,
            "the indent should have grown past what the unwidened offsets \
             alone reserve, system.left={} naive={naive_content_left}",
            system.left
        );

        // Nothing drawn beside the system — the brace or the part names —
        // should fall inside the page's left margin, whatever indent it took
        // to keep it out.
        for mark in &system.marks {
            match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Brace => {
                    assert!(
                        glyph.position.x >= left - 1e-3,
                        "the brace should not reach past the left margin, \
                         x={} left={left}",
                        glyph.position.x
                    );
                }
                MarkKind::Text(text) if text.role == MarkRole::PartName => {
                    let width = metrics.text.width(&text.content, false, false) * text.size;
                    let text_left = text.position.x - width;
                    assert!(
                        text_left >= left - 1e-3,
                        "the part name should not reach past the left margin, \
                         left_edge={text_left} left={left}"
                    );
                }
                _ => {}
            }
        }
    }

    /// Two single-staff parts under one *group* brace (a choir voice pair,
    /// say), rather than a part's own multi-staff grand staff: the boundary
    /// between them is `StaffBoundary::SameGroup`, not `SameInstrument`, so
    /// it is `plan_furniture`'s group-level brace (see the "Named groups"
    /// pass there) that grows once the upper voice's lyrics open the
    /// boundary, and it is that brace `plan_indents` has to leave room for.
    #[test]
    fn a_group_braced_boundary_also_widens_its_own_indent() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let options = EngraveOptions::default();

        let mut sung = Measure::new(1);
        sung.attributes.clef = Some(Clef::TREBLE);
        sung.attributes.time = Some(TimeSignature::new(4, 4));
        sung.right_barline = Barline::Final;
        let mut chord = Chord::single(Pitch::new(Step::B, 0, 4), Duration::new(NoteValue::Whole));
        for number in 1..=3 {
            chord.lyrics.push(Lyric {
                number,
                text: "La".into(),
                syllabic: Syllabic::Single,
                extend: false,
                align: LyricAlign::Center,
            });
        }
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(chord));
        sung.voices.push(voice);

        let mut played = Measure::new(1);
        played.attributes.clef = Some(Clef::TREBLE);
        played.attributes.time = Some(TimeSignature::new(4, 4));
        played.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 7),
            Duration::new(NoteValue::Whole),
        )));
        played.voices.push(voice);

        let mut soprano = part_of("P1", vec![vec![sung]]);
        soprano.name = Some("Soprano".into());
        let mut alto = part_of("P2", vec![vec![played]]);
        alto.name = Some("Alto".into());

        let mut score = Score {
            parts: vec![soprano, alto],
            groups: vec![PartGroup {
                first: 0,
                end: 2,
                symbol: GroupSymbol::Brace,
                ..PartGroup::default()
            }],
            ..Score::default()
        };
        score.assign_ids();

        let layout = engrave_at(
            &score,
            &font,
            &otofu_font::NominalText,
            &options,
            options.staff.space_mm,
            f32::INFINITY,
        );
        let system = &layout.pages[0].systems[0];
        assert_eq!(system.staves.len(), 2, "premise: two single-staff parts");

        let staves = staff_keys(&score, &options.parts);
        assert_eq!(
            staff_boundary(&score.groups, staves[0], staves[1]),
            StaffBoundary::SameGroup,
            "premise: the boundary is a group's, not a part's own"
        );

        let nominal_gap = STAFF_SPAN + options.system.part_gap;
        let opened = system.staves[1].top - system.staves[0].top;
        assert!(
            opened > nominal_gap + 1e-3,
            "premise: the group's boundary should have opened up beyond its \
             nominal {nominal_gap}, got {opened}"
        );

        // What `plan_indents` alone would have reserved, blind to the
        // widened boundary above.
        let offsets = staff_offsets(&score, &staves, &options);
        let naive_indents = plan_indents(&score, &staves, &offsets, &metrics, &options, true);
        let left = options.page.margins.left / options.staff.space_mm;
        let naive_content_left = left + naive_indents.first;
        assert!(
            system.left > naive_content_left + 1e-3,
            "the indent should have grown past what the unwidened offsets \
             alone reserve, system.left={} naive={naive_content_left}",
            system.left
        );

        for mark in &system.marks {
            match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Brace => {
                    assert!(
                        glyph.position.x >= left - 1e-3,
                        "the group brace should not reach past the left margin, \
                         x={} left={left}",
                        glyph.position.x
                    );
                }
                MarkKind::Text(text) if text.role == MarkRole::GroupName => {
                    let width = metrics.text.width(&text.content, false, false) * text.size;
                    let text_left = text.position.x - width;
                    assert!(
                        text_left >= left - 1e-3,
                        "the group name should not reach past the left margin, \
                         left_edge={text_left} left={left}"
                    );
                }
                _ => {}
            }
        }
    }

    #[test]
    fn lyrics_that_meet_the_staff_below_push_it_down_to_clear_them() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let options = EngraveOptions::default();

        // Several ledger lines above the staff, well into where the fixed
        // nominal gap would otherwise leave the third verse.
        let high = Pitch::new(Step::C, 0, 7);
        let score = verse_over_note_score(3, high);
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        assert_eq!(system.staves.len(), 2, "premise: two staves");
        let nominal = STAFF_SPAN + options.system.part_gap;
        let opened = system.staves[1].top - system.staves[0].top;
        assert!(
            opened > nominal + 1e-3,
            "the boundary should have opened up beyond its nominal {nominal}, got {opened}"
        );
        let lyric_bottom = staff_ink(&system.staves[0], &metrics, system.staves[0].top).1;
        let played_top = staff_ink(&system.staves[1], &metrics, system.staves[1].top).0;
        assert!(
            lyric_bottom + VERSE_CLEARANCE <= played_top + 1e-3,
            "the verses should clear the staff below by {VERSE_CLEARANCE}, \
             lyric_bottom={lyric_bottom}, played_top={played_top}"
        );
    }

    #[test]
    fn lyrics_that_clear_the_staff_below_leave_its_nominal_gap_alone() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let options = EngraveOptions::default();

        // A plain note within its own staff, nowhere near the verses above.
        let ordinary = Pitch::new(Step::G, 0, 4);
        let score = verse_over_note_score(1, ordinary);
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        let nominal = STAFF_SPAN + options.system.part_gap;
        let opened = system.staves[1].top - system.staves[0].top;
        assert_eq!(
            opened, nominal,
            "nothing collided, so the boundary should keep its nominal gap"
        );
    }

    /// After `engrave`, no boundary of any system should still need more
    /// room than the gap it was drawn with — the same check
    /// `settle_needs` iterates against, so this probes whether it
    /// actually converged rather than restating its own claim.
    fn assert_lyrics_settled(layout: &Layout, metrics: &Metrics, cross: &CrossStaff) {
        for (page_index, page) in layout.pages.iter().enumerate() {
            for (system_index, system) in page.systems.iter().enumerate() {
                let needs = lyric_needs(system, metrics, cross);
                for (index, need) in needs.iter().enumerate().skip(1) {
                    let gap = system.staves[index].top - system.staves[index - 1].top;
                    assert!(
                        *need <= gap + 1e-3,
                        "page {page_index} system {system_index} boundary {index} still \
                         needs {} sp more than its {gap} sp gap",
                        need - gap
                    );
                }
            }
        }
    }

    #[test]
    fn a_below_placed_dynamic_and_hairpin_on_a_sung_staff_clear_the_staff_below() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let options = EngraveOptions::default();

        let mut sung = Measure::new(1);
        sung.attributes.clef = Some(Clef::TREBLE);
        sung.attributes.time = Some(TimeSignature::new(4, 4));
        sung.right_barline = Barline::Final;
        let mut chord = Chord::single(Pitch::new(Step::B, 0, 4), Duration::new(NoteValue::Whole));
        chord.lyrics.push(Lyric {
            number: 1,
            text: "La".into(),
            syllabic: Syllabic::Single,
            extend: false,
            align: LyricAlign::Center,
        });
        // Asked below explicitly: a sung staff otherwise puts everything but
        // the lyrics above it, so this is what actually stacks a row under
        // the lyrics and gives `row_below`'s squeeze/settle something to do.
        chord.directions.push(Direction {
            kind: DirectionKind::Dynamic("p".into()),
            placement: Some(Placement::Below),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        });
        chord.directions.push(Direction {
            kind: DirectionKind::HairpinStart {
                number: 1,
                shape: Hairpin::Crescendo,
            },
            placement: Some(Placement::Below),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        });
        chord.directions.push(Direction {
            kind: DirectionKind::HairpinStop { number: 1 },
            placement: Some(Placement::Below),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        });
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(chord));
        sung.voices.push(voice);

        // Several ledger lines above the staff, so the lyrics and the
        // below-row together are busy enough to need the boundary widened.
        let mut played = Measure::new(1);
        played.attributes.clef = Some(Clef::TREBLE);
        played.attributes.time = Some(TimeSignature::new(4, 4));
        played.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 7),
            Duration::new(NoteValue::Whole),
        )));
        played.voices.push(voice);

        let score = score_of(vec![
            part_of("P1", vec![vec![sung]]),
            part_of("P2", vec![vec![played]]),
        ]);
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        let nominal = STAFF_SPAN + options.system.part_gap;
        let opened = system.staves[1].top - system.staves[0].top;
        assert!(
            opened > nominal + 1e-3,
            "premise: the boundary should have opened up beyond its nominal {nominal}, \
             got {opened}"
        );
        assert_lyrics_settled(&layout, &metrics, &CrossStaff::default());
    }

    #[test]
    fn a_tall_pages_sung_staff_still_clears_once_packing_closes_its_gaps() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        // Mirrors the tall-score golden fixture: ten single-staff parts push
        // the natural span well past the printable body, tripping the gap
        // packing this test means to exercise.
        options.staff.space_mm = 2.0;

        let mut parts = Vec::new();
        for index in 0..10 {
            let mut measure = Measure::new(1);
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
            measure.right_barline = Barline::Final;
            let pitch = if index == 1 {
                // Ledgered well above its staff, so the boundary below the
                // sung staff still needs widening once packing closes it up.
                Pitch::new(Step::C, 0, 7)
            } else {
                Pitch::new(Step::C, 0, 4)
            };
            let mut chord = Chord::single(pitch, Duration::new(NoteValue::Whole));
            if index == 0 {
                chord.lyrics.push(Lyric {
                    number: 1,
                    text: "La".into(),
                    syllabic: Syllabic::Single,
                    extend: false,
                    align: LyricAlign::Center,
                });
            }
            let mut voice = Voice::new(1);
            voice.events.push(Event::Chord(chord));
            measure.voices.push(voice);
            parts.push(part_of(&format!("P{index}"), vec![vec![measure]]));
        }
        let score = score_of(parts);
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);

        // Premise: fitting the page closed at least one gap below its
        // nominal value, i.e. packing actually engaged.
        let system = &layout.pages[0].systems[0];
        let nominal = STAFF_SPAN + options.system.part_gap;
        let closed = (1..system.staves.len())
            .any(|index| system.staves[index].top - system.staves[index - 1].top < nominal - 1e-3);
        assert!(
            closed,
            "premise: packing should have closed at least one gap"
        );
        // Premise: the sung boundary actually needed more than a packed
        // ordinary one, so `assert_lyrics_settled` below is exercising the
        // floor this test means to check rather than passing on an instance
        // that never collided in the first place.
        let sung_gap = system.staves[1].top - system.staves[0].top;
        let packed_gap = system.staves[2].top - system.staves[1].top;
        assert!(
            sung_gap > packed_gap + 1e-3,
            "premise: the sung boundary's need should have won over a packed \
             ordinary gap, sung={sung_gap} packed={packed_gap}"
        );

        assert_lyrics_settled(&layout, &metrics, &CrossStaff::default());
    }

    /// The same tall, packed fixture as
    /// `a_tall_pages_sung_staff_still_clears_once_packing_closes_its_gaps`,
    /// but checking the page margin rather than the boundary itself: the
    /// single `tall_overrun` refit `engrave`'s tall branch runs used to close
    /// every boundary by the same shortfall, including the sung one — which,
    /// pinned at its lyric floor, does not move, so the whole shortfall
    /// landed on the other eight boundaries instead of one ninth of it,
    /// leaving the last staff line short of the margin by whatever the floor
    /// kept the refit from closing.
    #[test]
    fn a_tall_pages_sung_staff_does_not_overrun_the_margin() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let mut options = EngraveOptions::default();
        options.staff.space_mm = 2.0;

        let mut parts = Vec::new();
        for index in 0..10 {
            let mut measure = Measure::new(1);
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
            measure.right_barline = Barline::Final;
            let pitch = if index == 1 {
                Pitch::new(Step::C, 0, 7)
            } else {
                Pitch::new(Step::C, 0, 4)
            };
            let mut chord = Chord::single(pitch, Duration::new(NoteValue::Whole));
            if index == 0 {
                chord.lyrics.push(Lyric {
                    number: 1,
                    text: "La".into(),
                    syllabic: Syllabic::Single,
                    extend: false,
                    align: LyricAlign::Center,
                });
            }
            let mut voice = Voice::new(1);
            voice.events.push(Event::Chord(chord));
            measure.voices.push(voice);
            parts.push(part_of(&format!("P{index}"), vec![vec![measure]]));
        }
        let score = score_of(parts);
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        assert!(
            tall_overrun(&options, &layout).is_none(),
            "the sung system's last staff should not fall past the bottom margin"
        );
    }

    /// The same tall fixture without any lyrics: what holds a boundary open is
    /// a row of directions under the first staff (a pedal line makes it
    /// taller than the nominal gap), and a score with nothing sung has to
    /// keep that need through the fit just as a sung one does. Fitting it as
    /// if every gap could close would put the row back against the next
    /// staff, or leave the last staff short of the margin once the refit
    /// spreads the shortfall over the boundaries that can still move.
    #[test]
    fn a_tall_unsung_scores_row_need_does_not_overrun_the_margin() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let mut options = EngraveOptions::default();
        options.staff.space_mm = 2.0;

        let mut parts = Vec::new();
        for index in 0..10 {
            let mut measure = Measure::new(1);
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
            measure.right_barline = Barline::Final;
            let pitch = if index == 1 {
                Pitch::new(Step::C, 0, 7)
            } else {
                Pitch::new(Step::C, 0, 4)
            };
            let mut chord = Chord::single(pitch, Duration::new(NoteValue::Whole));
            if index == 0 {
                chord.directions = vec![
                    direction(DirectionKind::Dynamic("p".into()), Placement::Below),
                    direction(
                        DirectionKind::HairpinStart {
                            number: 1,
                            shape: Hairpin::Crescendo,
                        },
                        Placement::Below,
                    ),
                    direction(DirectionKind::HairpinStop { number: 1 }, Placement::Below),
                    direction(DirectionKind::PedalDown { line: true }, Placement::Below),
                    direction(DirectionKind::PedalUp, Placement::Below),
                ];
            }
            let mut voice = Voice::new(1);
            voice.events.push(Event::Chord(chord));
            measure.voices.push(voice);
            parts.push(part_of(&format!("P{index}"), vec![vec![measure]]));
        }
        let score = score_of(parts);
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        assert!(
            tall_overrun(&options, &layout).is_none(),
            "the system's last staff should not fall past the bottom margin"
        );
        assert!(
            boundary_gap(&layout, 1) > boundary_gap(&layout, 2) + 1e-3,
            "the boundary under the row should stay wider than a plain one, \
             row={} plain={}",
            boundary_gap(&layout, 1),
            boundary_gap(&layout, 2)
        );
        assert_needs_settled(&score, &options);
    }

    /// Closing gaps is what the fit tries before it makes the staff smaller,
    /// so a boundary that needs nothing beyond its own nominal gap must not
    /// stop that: only the lyric boundary is held at its need. A floor read
    /// back from the gap the probe drew (never below nominal at factor 1)
    /// would pin every boundary and send the fit straight to a smaller staff.
    #[test]
    fn a_tall_sung_score_closes_its_gaps_before_shrinking_its_staff() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let mut options = EngraveOptions::default();
        options.staff.space_mm = 2.0;

        let mut parts = Vec::new();
        for index in 0..10 {
            let mut measure = Measure::new(1);
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
            measure.right_barline = Barline::Final;
            // A ledgered note under the sung staff, so its lyric has to
            // clear something.
            let pitch = if index == 1 {
                Pitch::new(Step::C, 0, 7)
            } else {
                Pitch::new(Step::C, 0, 4)
            };
            let mut chord = Chord::single(pitch, Duration::new(NoteValue::Whole));
            if index == 0 {
                chord.lyrics.push(Lyric {
                    number: 1,
                    text: "La".into(),
                    syllabic: Syllabic::Single,
                    extend: false,
                    align: LyricAlign::Center,
                });
            }
            let mut voice = Voice::new(1);
            voice.events.push(Event::Chord(chord));
            measure.voices.push(voice);
            parts.push(part_of(&format!("P{index}"), vec![vec![measure]]));
        }
        let score = score_of(parts);
        let text = otofu_font::NominalText;

        // Premises: the system is too tall as drawn, and fits once every gap
        // is closed to its floor with the lyric boundary held at its need.
        let staves = staff_keys(&score, &options.parts);
        let offsets = staff_offsets(&score, &staves, &options);
        let span = offsets.last().copied().unwrap_or(0.0) + STAFF_SPAN;
        let room = staff_room(&score, &options, &text, options.staff.space_mm);
        assert!(
            span > room,
            "premise: span {span} should exceed room {room}"
        );
        let pass = engrave_pass(
            &score,
            &font,
            &text,
            &options,
            options.staff.space_mm,
            f32::INFINITY,
        );
        let lyric_need = pass.floors[0][1];
        // Ten parts, no groups: every boundary is between two instruments of one
        // family.
        let least = options.system.least_gaps.part;
        let closed: f32 = STAFF_SPAN * staves.len() as f32
            + offsets
                .windows(2)
                .enumerate()
                .map(|(index, pair)| {
                    let closed_gap = least.min(pair[1] - pair[0] - STAFF_SPAN);
                    if index == 0 {
                        closed_gap.max(lyric_need - STAFF_SPAN)
                    } else {
                        closed_gap
                    }
                })
                .sum::<f32>();
        assert!(
            closed <= room,
            "premise: span {closed} with gaps closed should fit room {room}"
        );

        let layout = engrave(&score, &font, &text, &options);
        assert_eq!(
            layout.pages[0].staff_space_mm, 2.0,
            "the staff should keep its size when closing gaps is enough"
        );
        let system = &layout.pages[0].systems[0];
        let nominal = STAFF_SPAN + options.system.part_gap;
        assert!(
            (1..system.staves.len())
                .any(|i| system.staves[i].top - system.staves[i - 1].top < nominal - 1e-3),
            "some boundary should have closed below its nominal {nominal}"
        );
    }

    /// A floor is in staff spaces, not a fraction of whatever the gaps were set
    /// to: gaps set tighter than the default would otherwise be closed to a
    /// distance at which the staves stop reading as separate instruments.
    #[test]
    fn a_tall_score_with_tight_gaps_scales_its_staff_rather_than_close_past_the_floor() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let mut options = EngraveOptions::default();
        options.system.part_gap = 8.0;

        let parts: Vec<Part> = (0..10)
            .map(|index| {
                let mut measure = Measure::new(1);
                measure.attributes.clef = Some(Clef::TREBLE);
                measure.attributes.time = Some(TimeSignature::new(4, 4));
                measure.right_barline = Barline::Final;
                let mut voice = Voice::new(1);
                voice.events.push(Event::Chord(Chord::single(
                    Pitch::new(Step::C, 0, 5),
                    Duration::new(NoteValue::Whole),
                )));
                measure.voices.push(voice);
                part_of(&format!("P{index}"), vec![vec![measure]])
            })
            .collect();
        let score = score_of(parts);

        // A page leaving 90 staff spaces for the staves: under the 98.5 they
        // need at the 6.5 floor (ten staves of 4 and nine gaps of 6.5), over
        // the 83.2 that a fraction of 0.6 of the 8.0 gaps would have allowed.
        // The page is sized from `staff_room`, found by solving for the
        // height that leaves exactly this room.
        let want_room = 90.0;
        let body_mm =
            options.page.size.height_mm - options.page.margins.top - options.page.margins.bottom;
        let fixed = body_mm / options.staff.space_mm
            - staff_room(
                &score,
                &options,
                &otofu_font::NominalText,
                options.staff.space_mm,
            );
        let height_mm = (want_room + fixed) * options.staff.space_mm
            + options.page.margins.top
            + options.page.margins.bottom;
        options.page.size = PageSize::new(120.0, height_mm);

        let floor = options.system.least_gaps.part;
        let room = staff_room(
            &score,
            &options,
            &otofu_font::NominalText,
            options.staff.space_mm,
        );
        let at_floor = 10.0 * STAFF_SPAN + 9.0 * floor;
        let at_fraction = 10.0 * STAFF_SPAN + 9.0 * 8.0 * 0.6;
        assert!(
            at_fraction < room && room < at_floor,
            "premise: room {room} should lie between {at_fraction} and {at_floor}"
        );

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        assert_eq!(layout.pages.len(), 1, "premise: one page");
        assert!(
            layout.pages[0].staff_space_mm < options.staff.space_mm,
            "the staff should scale down, got {} mm",
            layout.pages[0].staff_space_mm
        );
        let staves = &layout.pages[0].systems[0].staves;
        assert_eq!(staves.len(), 10, "premise: ten staves in one system");
        for pair in staves.windows(2) {
            let distance = pair[1].top - pair[0].top;
            assert!(
                distance >= STAFF_SPAN + floor - 1e-3,
                "a boundary closed to {distance}, under the floor of {}",
                STAFF_SPAN + floor
            );
        }
    }

    /// A score whose probe pass (drawn one measure per system, at the score's
    /// own gaps) never sees two colliding boundaries in the same system, but
    /// whose fitted pass — once the fit's own smaller staff space widens the
    /// page enough, in staff spaces, for both measures to share a line —
    /// merges them into one: boundary (0, 1) collides only in the first
    /// measure, boundary (4, 5) only in the second, so a per-probe-system
    /// floor (what this fixture is built to rule out; see `engrave`'s doc
    /// comment on `floors`) would never have asked for both at once, even
    /// though the merged system draws both simultaneously.
    #[test]
    fn a_re_broken_systems_merged_lyric_floors_still_fit_the_page() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let mut options = EngraveOptions::default();
        options.staff.space_mm = 2.0;
        // Pinned to factor 1: the fixture needs the probe pass to keep its
        // two measures on separate systems, which is about the fit pass's
        // narrower staff space, not about horizontal compression.
        options.system.least_stretch = 1.0;

        let mut parts = Vec::new();
        for index in 0..6 {
            let mut measures = Vec::new();
            for measure_index in 0..2 {
                let mut measure = Measure::new(1);
                measure.attributes.clef = Some(Clef::TREBLE);
                measure.attributes.time = Some(TimeSignature::new(4, 4));
                measure.right_barline = Barline::Final;
                let pitch =
                    if (index == 1 && measure_index == 0) || (index == 5 && measure_index == 1) {
                        Pitch::new(Step::C, 0, 8)
                    } else {
                        Pitch::new(Step::C, 0, 4)
                    };
                let mut chord = Chord::single(pitch, Duration::new(NoteValue::Whole));
                if (index == 0 && measure_index == 0) || (index == 4 && measure_index == 1) {
                    for number in 1..=3 {
                        chord.lyrics.push(Lyric {
                            number,
                            text: "La".into(),
                            syllabic: Syllabic::Single,
                            extend: false,
                            align: LyricAlign::Center,
                        });
                    }
                }
                let mut voice = Voice::new(1);
                voice.events.push(Event::Chord(chord));
                measure.voices.push(voice);
                measures.push(measure);
            }
            parts.push(part_of(&format!("P{index}"), vec![measures]));
        }
        let score = score_of(parts);

        // A room of 70 sp sits between what one of the two collisions asks
        // for alone (about 73 sp, floored) and what both ask for together
        // (about 86 sp), found by hand against this fixture's own measured
        // needs; bisected here against `staff_room` directly, rather than
        // pinned to a page size that would silently stop meaning that once
        // the font or the style defaults change.
        let target_room = 70.0;
        let (mut low, mut high) = (60.0f32, 400.0);
        for _ in 0..40 {
            let mid = 0.5 * (low + high);
            let mut probe_options = options.clone();
            probe_options.page.size = PageSize::new(300.0, mid);
            if staff_room(
                &score,
                &probe_options,
                &otofu_font::NominalText,
                probe_options.staff.space_mm,
            ) < target_room
            {
                low = mid;
            } else {
                high = mid;
            }
        }
        let height = 0.5 * (low + high);
        // Wide enough that the probe, at the score's own staff space, keeps
        // the two measures on separate systems; narrow enough that the
        // fit's own smaller staff space (which grows every width in staff
        // spaces) lets them share one.
        options.page.size = PageSize::new(90.0, height);

        let probe = engrave_at(
            &score,
            &font,
            &otofu_font::NominalText,
            &options,
            options.staff.space_mm,
            f32::INFINITY,
        );
        let probe_systems: usize = probe.pages.iter().map(|page| page.systems.len()).sum();
        assert_eq!(probe_systems, 2, "premise: the probe keeps two systems");

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let final_systems: usize = layout.pages.iter().map(|page| page.systems.len()).sum();
        assert_eq!(
            final_systems, 1,
            "premise: the fit's own staff space should have merged the two \
             measures into one system"
        );

        assert!(
            tall_overrun(&options, &layout).is_none(),
            "the merged system's last staff should not fall past the bottom margin"
        );
    }

    /// One two-staff measure per system: the first sung, over a staff whose
    /// note is ledgered just enough that the boundary's true need (about
    /// 15.5 sp) sits under the nominal 16 sp gap — nothing for a factor-1
    /// settle to find short — but over what packing alone would close an
    /// ordinary boundary down to; the second is two plain notes, with
    /// nothing to widen at all. Narrow enough that only one measure fits a
    /// line, so two measures make two systems rather than one wide one.
    fn sung_and_plain_systems_score() -> Score {
        let sung_measure = |lyric: bool| {
            let mut measure = Measure::new(1);
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
            measure.right_barline = Barline::Final;
            let mut chord =
                Chord::single(Pitch::new(Step::B, 0, 4), Duration::new(NoteValue::Whole));
            if lyric {
                chord.lyrics.push(Lyric {
                    number: 1,
                    text: "La".into(),
                    syllabic: Syllabic::Single,
                    extend: false,
                    align: LyricAlign::Center,
                });
            }
            let mut voice = Voice::new(1);
            voice.events.push(Event::Chord(chord));
            measure.voices.push(voice);
            measure
        };
        let played_measure = |pitch: Pitch| {
            let mut measure = Measure::new(1);
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
            measure.right_barline = Barline::Final;
            let mut voice = Voice::new(1);
            voice.events.push(Event::Chord(Chord::single(
                pitch,
                Duration::new(NoteValue::Whole),
            )));
            measure.voices.push(voice);
            measure
        };
        score_of(vec![
            part_of("P1", vec![vec![sung_measure(true), sung_measure(false)]]),
            part_of(
                "P2",
                vec![vec![
                    played_measure(Pitch::new(Step::C, 0, 7)),
                    played_measure(Pitch::new(Step::C, 0, 4)),
                ]],
            ),
        ])
    }

    /// A sung boundary whose need is less than the factor-1 nominal gap, but
    /// more than an ordinary boundary's gap once packing has closed it up:
    /// the case `needs_by_system` has to carry forward even though
    /// `settle_needs` never found it short at factor 1. Calls
    /// `engrave_at` directly, at the score's own unscaled options, so that
    /// packing comes only from the page closing up — not entangled
    /// with `fit`'s separate, and separately imprecise, upfront guess at a
    /// page-filling gap factor.
    #[test]
    fn a_boundarys_lyric_need_that_only_bites_once_packed_still_fits_the_page() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        // Narrow enough that a single two-staff measure fills the line on
        // its own, so the score's two measures break into two systems.
        options.page.size = PageSize::new(60.0, 124.0);
        let score = sung_and_plain_systems_score();

        let layout = engrave_at(
            &score,
            &font,
            &otofu_font::NominalText,
            &options,
            options.staff.space_mm,
            f32::INFINITY,
        );
        assert_eq!(layout.pages.len(), 1, "premise: both systems share a page");
        let systems = &layout.pages[0].systems;
        assert_eq!(systems.len(), 2, "premise: two systems, one per measure");

        let nominal = STAFF_SPAN + options.system.part_gap;
        let sung_gap = systems[0].staves[1].top - systems[0].staves[0].top;
        let plain_gap = systems[1].staves[1].top - systems[1].staves[0].top;
        assert!(
            plain_gap < nominal - 1e-3,
            "premise: packing should have closed the plain system's ordinary \
             boundary below nominal {nominal}, got {plain_gap}"
        );
        assert!(
            sung_gap < nominal - 1e-3,
            "premise: the sung boundary's need should fit under the factor-1 \
             nominal {nominal} — this is what a factor-1-only settle would \
             have missed — got {sung_gap}"
        );
        assert!(
            sung_gap > plain_gap + 1e-3,
            "premise: the sung boundary's need should still exceed the \
             packed, plain boundary, sung={sung_gap} plain={plain_gap}"
        );

        // The bug this guards against: `span_at` under-predicting the sung
        // system's height (because its boundary was never short at factor 1)
        // lets `pack_pages` fit both systems at a factor too small for it,
        // and the packed drawing — which widens the boundary correctly
        // regardless, since `settle_needs` measures fresh every time —
        // then runs the page past its bottom margin.
        let low = systems
            .last()
            .and_then(|system| system.staves.last())
            .map(|staff| staff.top + STAFF_SPAN)
            .expect("at least one staff");
        let bottom =
            (options.page.size.height_mm - options.page.margins.bottom) / options.staff.space_mm;
        assert!(
            low <= bottom + 0.01,
            "the last staff line reaches {low}, past the text block's {bottom}"
        );

        assert_lyrics_settled(&layout, &metrics, &CrossStaff::default());
    }

    /// A two-staff part: the lower plays a chord that opens a slur, then
    /// rests; the upper rests, then sings the chord the slur closes on. The
    /// slur is drawn on the staff it leaves — the lower one (see
    /// `curve_marks`) — reaching up towards the upper staff on purpose, the
    /// same as a cross-staff beam would.
    fn sung_staff_with_a_cross_staff_slur_score() -> Score {
        let mut lower_sounds = Measure::new(1);
        lower_sounds.attributes.clef = Some(Clef::TREBLE);
        lower_sounds.attributes.time = Some(TimeSignature::new(4, 4));
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            Duration::new(NoteValue::Whole),
        )));
        lower_sounds.voices.push(voice);
        let mut lower_rests = Measure::new(2);
        lower_rests.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
        lower_rests.voices.push(voice);

        let mut upper_rests = Measure::new(1);
        upper_rests.attributes.clef = Some(Clef::TREBLE);
        upper_rests.attributes.time = Some(TimeSignature::new(4, 4));
        let mut voice = Voice::new(1);
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
        upper_rests.voices.push(voice);
        let mut upper_sings = Measure::new(2);
        upper_sings.right_barline = Barline::Final;
        let mut chord = Chord::single(Pitch::new(Step::B, 0, 4), Duration::new(NoteValue::Whole));
        chord.lyrics.push(Lyric {
            number: 1,
            text: "La".into(),
            syllabic: Syllabic::Single,
            extend: false,
            align: LyricAlign::Center,
        });
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(chord));
        upper_sings.voices.push(voice);

        let mut score = score_of(vec![part_of(
            "P1",
            vec![
                vec![upper_rests, upper_sings],
                vec![lower_sounds, lower_rests],
            ],
        )]);

        let from = match &score.parts[0].staves[1].measures[0].voices[0].events[0] {
            Event::Chord(chord) => chord.id,
            Event::Rest(_) => unreachable!(),
        };
        let to = match &score.parts[0].staves[0].measures[1].voices[0].events[0] {
            Event::Chord(chord) => chord.id,
            Event::Rest(_) => unreachable!(),
        };
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Slur, from, to));
        score.assign_ids();
        score
    }

    /// A cross-staff curve reaching from the staff below into a sung staff's
    /// own ink must not make [`settle_needs`] widen the boundary
    /// without bound: excluded from [`lyric_needs`]'s measurements by identity
    /// (see [`spans_the_gap`]), and, were that ever to miss a case like it,
    /// caught by the halving check in `settle_needs` instead of compounding a
    /// wrong correction pass after pass.
    #[test]
    fn a_cross_staff_slur_into_a_sung_staff_does_not_run_the_gap_away() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let font = otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
            panic!(
                "found assets at {} but could not load them: {error}",
                assets.display()
            )
        });
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let options = EngraveOptions::default();
        let score = sung_staff_with_a_cross_staff_slur_score();

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        assert_eq!(system.staves.len(), 2, "premise: two staves");
        let nominal = STAFF_SPAN + options.system.part_gap;
        let opened = system.staves[1].top - system.staves[0].top;
        assert!(
            opened <= nominal + 3.0 + 1e-3,
            "a cross-staff slur should not run the boundary away without \
             bound, nominal={nominal}, opened={opened}"
        );
        let slur = score.parts[0].spanners[0].id;
        let cross = CrossStaff {
            curves: HashSet::from([slur]),
            ..CrossStaff::default()
        };
        assert_lyrics_settled(&layout, &metrics, &cross);
    }

    /// One staff, 4/4, two bars of four quarters each.
    fn two_measure_score() -> Score {
        let quarter = Duration::new(NoteValue::Quarter);
        let measures = (0..2u32)
            .map(|index| {
                let mut measure = Measure::new(index + 1);
                measure.attributes.clef = Some(Clef::TREBLE);
                measure.attributes.key = Some(Key::C_MAJOR);
                measure.attributes.time = Some(TimeSignature::new(4, 4));
                measure.right_barline = Barline::Final;
                let mut voice = Voice::new(1);
                for step in [Step::C, Step::D, Step::E, Step::F] {
                    voice
                        .events
                        .push(Event::Chord(Chord::single(Pitch::new(step, 0, 4), quarter)));
                }
                measure.voices.push(voice);
                measure
            })
            .collect();
        Score {
            info: ScoreInfo::default(),
            parts: vec![Part {
                source_id: "P1".into(),
                staves: vec![Staff::new(measures)],
                ..Part::default()
            }],
            ..Score::default()
        }
    }

    #[test]
    fn spacing_report_matches_the_engraved_systems_and_widths() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let text = otofu_font::NominalText;
        let options = EngraveOptions::default();

        let mut score = two_measure_score();
        score.assign_ids();
        let report = spacing_report(&score, &font, &text, &options);
        let layout = engrave(&score, &font, &text, &options);

        let engraved_systems: usize = layout.pages.iter().map(|page| page.systems.len()).sum();
        assert_eq!(report.systems.len(), engraved_systems);

        let mut index = 0;
        for page in &layout.pages {
            for system in &page.systems {
                let system_report = &report.systems[index];
                let staff = system
                    .staves
                    .first()
                    .expect("a system always shows at least one staff");
                assert_eq!(system_report.measures.len(), staff.measures.len());
                for (measure_report, measure_layout) in
                    system_report.measures_detail.iter().zip(&staff.measures)
                {
                    let drawn = measure_layout.right - measure_layout.left;
                    let reported =
                        measure_report.prefix + measure_report.content + measure_report.suffix;
                    assert!(
                        (drawn - reported).abs() < 1e-3,
                        "measure {}: engraved width {drawn}, prefix+content+suffix {reported}",
                        measure_report.number
                    );
                }
                index += 1;
            }
        }
    }

    /// One staff, one measure at `time`, one voice per element of `voices`.
    fn one_measure_score(time: TimeSignature, voices: Vec<Vec<Event>>) -> Score {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.key = Some(Key::C_MAJOR);
        measure.attributes.time = Some(time);
        measure.right_barline = Barline::Final;
        for (index, events) in voices.into_iter().enumerate() {
            let mut voice = Voice::new(index as u8 + 1);
            voice.events = events;
            measure.voices.push(voice);
        }
        Score {
            info: ScoreInfo::default(),
            parts: vec![Part {
                source_id: "P1".into(),
                staves: vec![Staff::new(vec![measure])],
                ..Part::default()
            }],
            ..Score::default()
        }
    }

    /// Bravura, for a `spacing_report`-based test; `None` where the asset
    /// fetch script has not been run, which the caller turns into a skip.
    fn spacing_test_font() -> Option<otofu_font::SmuflFont> {
        let dir = otofu_font::assets_dir()?;
        Some(
            otofu_font::SmuflFont::load_bravura(&dir)
                .expect("Bravura should load from the found assets"),
        )
    }

    /// `EngraveOptions::default()` with a page too narrow for even one
    /// measure's natural width, so a lone-measure system's only system is
    /// never stretched to fill a line: `solve_stretch_for` leaves a system
    /// already wider than its target at stretch 1, and every system is the
    /// first and last one where there is only one measure, which stretches
    /// even a `justify_last: false` system otherwise.
    fn unstretched_options() -> EngraveOptions {
        let mut options = EngraveOptions::default();
        options.page.size = PageSize {
            width_mm: 5.0,
            height_mm: 297.0,
        };
        options.page.margins = Margins {
            top: 20.0,
            right: 0.0,
            bottom: 20.0,
            left: 0.0,
        };
        // A page this narrow no longer guarantees factor 1 on its own now
        // that a too-wide system may compress below its natural width; this
        // helper's name is its whole point, so pin the floor at 1.0.
        options.system.least_stretch = 1.0;
        options
    }

    /// Six sextuplet sixteenths against four plain sixteenths, one
    /// quarter-note bar. `InterOnset` charges
    /// every one of the 8 merged steps the curve's minimum; `ShortestSounding`
    /// prices every step by the sextuplet (the shortest note sounding), so
    /// the eight pieces add up to what the six sextuplet notes cost alone.
    #[test]
    fn shortest_sounding_prices_a_cut_note_by_its_whole_width() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let text = otofu_font::NominalText;

        let sextuplet_sixteenth =
            Duration::new(NoteValue::Sixteenth).with_tuplet(TupletRatio::new(6, 4));
        let plain_sixteenth = Duration::new(NoteValue::Sixteenth);
        let voice_a: Vec<Event> = (0..6)
            .map(|_| {
                Event::Chord(Chord::single(
                    Pitch::new(Step::C, 0, 4),
                    sextuplet_sixteenth,
                ))
            })
            .collect();
        let voice_b: Vec<Event> = (0..4)
            .map(|_| Event::Chord(Chord::single(Pitch::new(Step::C, 0, 5), plain_sixteenth)))
            .collect();
        let mut score = one_measure_score(TimeSignature::new(1, 4), vec![voice_a, voice_b]);
        score.assign_ids();

        let mut options = unstretched_options();
        assert_eq!(options.spacing.rule, SpacingRule::InterOnset);
        let inter_onset = spacing_report(&score, &font, &text, &options);
        let inter_onset_ideal: f32 = inter_onset.systems[0].measures_detail[0]
            .steps
            .iter()
            .map(|step| step.ideal)
            .sum();
        assert!(
            (inter_onset_ideal - 9.6).abs() < 1e-3,
            "InterOnset ideal sum: {inter_onset_ideal}"
        );

        options.spacing.rule = SpacingRule::ShortestSounding;
        let shortest_sounding = spacing_report(&score, &font, &text, &options);
        let shortest_sounding_ideal: f32 = shortest_sounding.systems[0].measures_detail[0]
            .steps
            .iter()
            .map(|step| step.ideal)
            .sum();
        assert!(
            (shortest_sounding_ideal - 7.2).abs() < 1e-3,
            "ShortestSounding ideal sum: {shortest_sounding_ideal}"
        );
    }

    /// Quarter against eighths: every onset any voice makes is one the other
    /// voice already lands on, so every step's duration already equals the
    /// shortest note sounding across it, and pro-rating changes nothing.
    #[test]
    fn nested_rhythms_give_the_same_ideal_under_both_rules() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let text = otofu_font::NominalText;

        let quarter = Duration::new(NoteValue::Quarter);
        let eighth = Duration::new(NoteValue::Eighth);
        let voice_a = vec![Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            quarter,
        ))];
        let voice_b = vec![
            Event::Chord(Chord::single(Pitch::new(Step::C, 0, 5), eighth)),
            Event::Chord(Chord::single(Pitch::new(Step::C, 0, 5), eighth)),
        ];
        let mut score = one_measure_score(TimeSignature::new(1, 4), vec![voice_a, voice_b]);
        score.assign_ids();

        let mut options = EngraveOptions::default();
        let inter_onset = spacing_report(&score, &font, &text, &options);
        options.spacing.rule = SpacingRule::ShortestSounding;
        let shortest_sounding = spacing_report(&score, &font, &text, &options);

        let inter_onset_steps = &inter_onset.systems[0].measures_detail[0].steps;
        let shortest_sounding_steps = &shortest_sounding.systems[0].measures_detail[0].steps;
        assert_eq!(inter_onset_steps.len(), shortest_sounding_steps.len());
        for (a, b) in inter_onset_steps.iter().zip(shortest_sounding_steps) {
            assert!(
                (a.ideal - b.ideal).abs() < 1e-4,
                "nested rhythms should cost the same under both rules: {} vs {}",
                a.ideal,
                b.ideal
            );
        }
    }

    /// A sixteenth followed by an unprinted sixteenth (no column of its own)
    /// then an eighth: the shortest note sounding at the first column ends
    /// mid-step, so the step past it falls back to the plain curve instead
    /// of pro-rating against a unit the step outgrows.
    #[test]
    fn a_note_followed_by_an_invisible_rest_does_not_prorate_the_step_after_it() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let text = otofu_font::NominalText;

        let sixteenth = Duration::new(NoteValue::Sixteenth);
        let eighth = Duration::new(NoteValue::Eighth);
        let voice = vec![
            Event::Chord(Chord::single(Pitch::new(Step::C, 0, 4), sixteenth)),
            Event::Rest(Rest::spacer(sixteenth)),
            Event::Chord(Chord::single(Pitch::new(Step::C, 0, 4), eighth)),
        ];
        let mut score = one_measure_score(TimeSignature::new(1, 4), vec![voice]);
        score.assign_ids();

        let mut options = unstretched_options();
        options.spacing.rule = SpacingRule::ShortestSounding;
        let report = spacing_report(&score, &font, &text, &options);
        let steps = &report.systems[0].measures_detail[0].steps;
        let step = steps.first().expect("the bar has at least one step");
        assert_eq!(
            step.sounding, None,
            "the step past the invisible rest should not be pro-rated"
        );
        let spacing = Spacing::default();
        assert!(
            (step.ideal - spacing.ideal_width(Beats::new(1, 8))).abs() < 1e-4,
            "ideal should equal the plain curve at the step's own duration: {}",
            step.ideal
        );
    }

    /// Every notehead's and accidental's box on one staff of one system,
    /// left to right.
    fn ink_boxes(layout: &Layout, metrics: &Metrics, part: usize, staff: usize) -> Vec<Rect> {
        let staff_layout = layout.pages[0].systems[0]
            .staves
            .iter()
            .find(|s| s.part == part && s.staff == staff)
            .expect("the staff should be in the first system");
        let mut boxes: Vec<Rect> = staff_layout
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .filter(|mark| matches!(mark.role(), MarkRole::Notehead | MarkRole::Accidental))
            .map(|mark| hit::bounds(mark, metrics))
            .collect();
        boxes.sort_by(|a, b| a.left.partial_cmp(&b.left).unwrap());
        boxes
    }

    fn assert_no_overlap(boxes: &[Rect], what: &str) {
        for pair in boxes.windows(2) {
            assert!(
                pair[1].left >= pair[0].right - 1e-4,
                "{what}: {:?} overlaps {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    /// Two single-staff parts whose eighth notes interleave a sixteenth
    /// apart: each staff's own notes are an eighth apart and need no floor
    /// beyond the curve, but pooled clearance still forces a column every
    /// sixteenth, and prices every one of them against the other staff's
    /// ink too.
    fn interleaved_staves_score() -> Score {
        let eighth = Duration::new(NoteValue::Eighth);
        let sixteenth = Duration::new(NoteValue::Sixteenth);

        let mut top = Measure::new(1);
        top.attributes.clef = Some(Clef::TREBLE);
        top.attributes.time = Some(TimeSignature::new(1, 4));
        top.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 5),
            eighth,
        )));
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 5),
            eighth,
        )));
        top.voices.push(voice);

        let mut bottom = Measure::new(1);
        bottom.attributes.clef = Some(Clef::TREBLE);
        bottom.attributes.time = Some(TimeSignature::new(1, 4));
        bottom.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Rest(Rest::spacer(sixteenth)));
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::G, 0, 4),
            eighth,
        )));
        voice.events.push(Event::Rest(Rest::spacer(sixteenth)));
        bottom.voices.push(voice);

        score_of(vec![
            part_of("P1", vec![vec![top]]),
            part_of("P2", vec![vec![bottom]]),
        ])
    }

    #[test]
    fn per_staff_clearance_narrows_interleaved_staves_without_colliding() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let text = otofu_font::NominalText;
        let metrics = Metrics::new(&font, &text);

        let mut score = interleaved_staves_score();
        score.assign_ids();

        let mut options = unstretched_options();
        options.spacing.clearance = Clearance::AllStaves;
        let all_staves =
            spacing_report(&score, &font, &text, &options).systems[0].measures_detail[0].content;

        options.spacing.clearance = Clearance::PerStaff;
        let per_staff =
            spacing_report(&score, &font, &text, &options).systems[0].measures_detail[0].content;
        assert!(
            per_staff < all_staves,
            "per-staff clearance should narrow interleaved onsets: {per_staff} vs {all_staves}"
        );

        let layout = engrave(&score, &font, &text, &options);
        assert_no_overlap(&ink_boxes(&layout, &metrics, 0, 0), "top staff");
        assert_no_overlap(&ink_boxes(&layout, &metrics, 1, 0), "bottom staff");
    }

    /// One staff of running sixteenths, each sung a wide syllable, over a
    /// second, unsung staff whose own notes are further apart. Pooled
    /// clearance prices every sixteenth against the widest syllable; per-staff
    /// clearance only asks the sung staff's own track for that room.
    fn wide_syllables_score(second_verse: Option<&'static str>) -> Score {
        let sixteenth = Duration::new(NoteValue::Sixteenth);
        let quarter = Duration::new(NoteValue::Quarter);

        let mut sung = Measure::new(1);
        sung.attributes.clef = Some(Clef::TREBLE);
        sung.attributes.time = Some(TimeSignature::new(1, 4));
        sung.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        for (index, syllable) in ["Won", "der", "ful", "ly"].iter().enumerate() {
            let mut chord = Chord::single(Pitch::new(Step::C, 0, 5), sixteenth);
            chord.lyrics.push(Lyric {
                number: 1,
                text: (*syllable).into(),
                syllabic: Syllabic::Single,
                extend: false,
                align: LyricAlign::Center,
            });
            if index == 2
                && let Some(text) = second_verse
            {
                chord.lyrics.push(Lyric {
                    number: 2,
                    text: text.into(),
                    syllabic: Syllabic::Single,
                    extend: false,
                    align: LyricAlign::Center,
                });
            }
            voice.events.push(Event::Chord(chord));
        }
        sung.voices.push(voice);

        let mut played = Measure::new(1);
        played.attributes.clef = Some(Clef::BASS);
        played.attributes.time = Some(TimeSignature::new(1, 4));
        played.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 3),
            quarter,
        )));
        played.voices.push(voice);

        score_of(vec![
            part_of("P1", vec![vec![sung]]),
            part_of("P2", vec![vec![played]]),
        ])
    }

    #[test]
    fn per_staff_clearance_narrows_wide_syllables_and_keeps_their_separation() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let text = otofu_font::NominalText;
        let metrics = Metrics::new(&font, &text);

        let mut score = wide_syllables_score(None);
        score.assign_ids();

        let mut options = unstretched_options();
        options.spacing.clearance = Clearance::AllStaves;
        let all_staves =
            spacing_report(&score, &font, &text, &options).systems[0].measures_detail[0].content;

        options.spacing.clearance = Clearance::PerStaff;
        let per_staff =
            spacing_report(&score, &font, &text, &options).systems[0].measures_detail[0].content;
        assert!(
            per_staff < all_staves,
            "per-staff clearance should narrow a staff of syllables: {per_staff} vs {all_staves}"
        );

        let layout = engrave(&score, &font, &text, &options);
        let staff = layout.pages[0].systems[0]
            .staves
            .iter()
            .find(|s| s.part == 0 && s.staff == 0)
            .expect("the sung staff should be in the first system");
        let mut lyrics: Vec<Rect> = staff
            .marks
            .iter()
            .filter(|mark| mark.role() == MarkRole::Lyric)
            .map(|mark| hit::bounds(mark, &metrics))
            .collect();
        lyrics.sort_by(|a, b| a.left.partial_cmp(&b.left).unwrap());
        for pair in lyrics.windows(2) {
            assert!(
                pair[1].left - pair[0].right >= options.lyrics.separation - 1e-3,
                "consecutive syllables should keep at least the verse's separation: \
                 {:?} vs {:?}",
                pair[0],
                pair[1]
            );
        }
    }

    /// Two syllables of the same word, one sixteenth apart: tight enough that
    /// the ordinary word-to-word `separation` alone would pack them flush,
    /// leaving `emit_lyrics` no room to draw the hyphen between them.
    #[test]
    fn a_hyphenated_syllable_keeps_room_for_its_hyphen() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let text = otofu_font::NominalText;
        let metrics = Metrics::new(&font, &text);

        let sixteenth = Duration::new(NoteValue::Sixteenth);
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(TimeSignature::new(1, 4));
        measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        let mut first = Chord::single(Pitch::new(Step::C, 0, 5), sixteenth);
        first.lyrics.push(Lyric {
            number: 1,
            text: "Wun".into(),
            syllabic: Syllabic::Begin,
            extend: false,
            align: LyricAlign::Center,
        });
        voice.events.push(Event::Chord(first));
        let mut second = Chord::single(Pitch::new(Step::D, 0, 5), sixteenth);
        second.lyrics.push(Lyric {
            number: 1,
            text: "der".into(),
            syllabic: Syllabic::End,
            extend: false,
            align: LyricAlign::Center,
        });
        voice.events.push(Event::Chord(second));
        voice.events.push(Event::Rest(Rest::spacer(sixteenth)));
        measure.voices.push(voice);

        let mut score = score_of(vec![part_of("P1", vec![vec![measure]])]);
        score.assign_ids();

        let mut options = unstretched_options();
        options.spacing.clearance = Clearance::PerStaff;

        let layout = engrave(&score, &font, &text, &options);
        let staff = layout.pages[0].systems[0]
            .staves
            .iter()
            .find(|s| s.part == 0 && s.staff == 0)
            .expect("the sung staff should be in the first system");

        let mut syllables: Vec<Rect> = staff
            .marks
            .iter()
            .filter(|mark| {
                mark.role() == MarkRole::Lyric
                    && matches!(&mark.kind, MarkKind::Text(t) if t.content != "-")
            })
            .map(|mark| hit::bounds(mark, &metrics))
            .collect();
        syllables.sort_by(|a, b| a.left.partial_cmp(&b.left).unwrap());
        assert_eq!(syllables.len(), 2, "both syllables should be drawn");
        let room = syllables[1].left - syllables[0].right;
        assert!(
            room >= hyphen_width(&metrics, &options) - 1e-3,
            "the two syllables should keep at least the hyphen's own width apart: \
             {:?} vs {:?} (room {room})",
            syllables[0],
            syllables[1]
        );

        let hyphens = staff
            .marks
            .iter()
            .filter(|mark| {
                mark.role() == MarkRole::Lyric
                    && matches!(&mark.kind, MarkKind::Text(t) if t.content == "-")
            })
            .count();
        assert_eq!(
            hyphens, 1,
            "a hyphen should be drawn between the two syllables"
        );
    }

    #[test]
    fn a_wide_syllable_in_one_verse_moves_only_that_verses_neighbours() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let text = otofu_font::NominalText;

        let mut options = unstretched_options();
        options.spacing.clearance = Clearance::PerStaff;

        let mut narrow = wide_syllables_score(Some("La"));
        narrow.assign_ids();
        let narrow_report = spacing_report(&narrow, &font, &text, &options);

        let mut wide = wide_syllables_score(Some("Won-der-ful-ly-extra-wide"));
        wide.assign_ids();
        let wide_report = spacing_report(&wide, &font, &text, &options);

        // Verse 1's own syllables are sung on chords 0..4 regardless of verse
        // 2's width, so its own track's floor never changes; only the step
        // touching verse 2's wide word should grow.
        let narrow_steps = &narrow_report.systems[0].measures_detail[0].steps;
        let wide_steps = &wide_report.systems[0].measures_detail[0].steps;
        assert_eq!(narrow_steps.len(), wide_steps.len());
        for (index, (a, b)) in narrow_steps.iter().zip(wide_steps).enumerate() {
            if index == 1 {
                // The step onto the third syllable, where verse 2's word sits.
                assert!(
                    b.ideal + b.floor_excess > a.ideal + a.floor_excess,
                    "the step next to the wide verse-2 word should grow"
                );
            } else {
                assert!(
                    (a.ideal + a.floor_excess - (b.ideal + b.floor_excess)).abs() < 1e-3,
                    "step {index} should be unaffected by verse 2's word: {a:?} vs {b:?}"
                );
            }
        }
    }

    /// A chord on the lower staff of a grand staff piano part, shifted onto
    /// the upper staff, immediately followed there by a note of the upper
    /// staff's own voice.
    fn cross_staff_chord_score() -> Score {
        let sixteenth = Duration::new(NoteValue::Sixteenth);

        let mut upper = Measure::new(1);
        upper.attributes.clef = Some(Clef::TREBLE);
        upper.attributes.time = Some(TimeSignature::new(1, 4));
        upper.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Rest(Rest::spacer(sixteenth)));
        let mut own = Chord::single(Pitch::new(Step::C, 1, 5), sixteenth);
        own.notes[0].accidental = Some(Accidental::Sharp);
        voice.events.push(Event::Chord(own));
        voice
            .events
            .push(Event::Rest(Rest::spacer(Duration::new(NoteValue::Eighth))));
        upper.voices.push(voice);

        let mut lower = Measure::new(1);
        lower.attributes.clef = Some(Clef::BASS);
        lower.attributes.time = Some(TimeSignature::new(1, 4));
        lower.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        let mut shifted = Chord::single(Pitch::new(Step::A, 1, 4), sixteenth);
        shifted.staff_shift = -1;
        shifted.notes[0].accidental = Some(Accidental::Sharp);
        voice.events.push(Event::Chord(shifted));
        voice
            .events
            .push(Event::Rest(Rest::spacer(Duration::new(NoteValue::Eighth))));
        voice.events.push(Event::Rest(Rest::spacer(sixteenth)));
        lower.voices.push(voice);

        score_of(vec![part_of("P1", vec![vec![upper], vec![lower]])])
    }

    #[test]
    fn a_cross_staff_chord_keeps_clear_of_the_staff_it_is_drawn_on() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let text = otofu_font::NominalText;
        let metrics = Metrics::new(&font, &text);

        let mut score = cross_staff_chord_score();
        score.assign_ids();

        let mut options = unstretched_options();
        options.spacing.clearance = Clearance::PerStaff;

        let report = spacing_report(&score, &font, &text, &options);
        let steps = &report.systems[0].measures_detail[0].steps;
        let step = steps
            .first()
            .expect("a step from the shifted chord to the upper staff's own note");
        assert!(
            step.floor_excess > 0.0,
            "the upper staff's own note should be held off the shifted chord's ink: {step:?}"
        );
        assert_eq!(
            step.floor_source,
            Some(FloorSource::Staff { part: 0, staff: 0 }),
            "the floor should be named against the staff the chord is drawn on"
        );

        let layout = engrave(&score, &font, &text, &options);
        assert_no_overlap(
            &ink_boxes(&layout, &metrics, 0, 0),
            "the staff the shifted chord is drawn on",
        );
    }

    /// A grand staff in 4/4: a G4 whole note on the upper staff with a slashed
    /// eighth grace G3 before it, written `grace_shift` staves below, and a
    /// whole-bar rest on the lower staff.
    fn grace_on_the_lower_staff_score(grace_shift: i8) -> Score {
        let mut upper = Measure::new(1);
        upper.attributes.clef = Some(Clef::TREBLE);
        upper.attributes.time = Some(TimeSignature::new(4, 4));
        upper.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        let mut chord = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Whole));
        let mut grace = Grace::single(Pitch::new(Step::G, 0, 3), NoteValue::Eighth);
        grace.slash = true;
        grace.staff_shift = grace_shift;
        chord.graces.push(grace);
        voice.events.push(Event::Chord(chord));
        upper.voices.push(voice);

        let mut lower = Measure::new(1);
        lower.attributes.clef = Some(Clef::BASS);
        lower.attributes.time = Some(TimeSignature::new(4, 4));
        lower.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
        lower.voices.push(voice);

        score_of(vec![part_of("P1", vec![vec![upper], vec![lower]])])
    }

    /// The marks of one staff's first measure that `ids` source.
    fn marks_sourced_by<'a>(staff: &'a StaffLayout, ids: &[Id]) -> Vec<&'a Mark> {
        staff.measures[0]
            .marks
            .iter()
            .filter(|mark| mark.source.is_some_and(|source| ids.contains(&source.id)))
            .collect()
    }

    fn notehead_at(staff: &StaffLayout, note: Id) -> Option<Point> {
        marks_sourced_by(staff, &[note])
            .into_iter()
            .find_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Notehead => Some(glyph.position),
                _ => None,
            })
    }

    #[test]
    fn a_grace_written_on_the_lower_staff_is_drawn_there() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let score = grace_on_the_lower_staff_score(1);
        let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[0] else {
            unreachable!("the upper staff holds a chord");
        };
        let grace = &chord.graces[0];
        let grace_ids: Vec<Id> = std::iter::once(grace.id)
            .chain(grace.notes.iter().map(|note| note.id))
            .collect();

        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let staves = &layout.pages[0].systems[0].staves;
        let head = notehead_at(&staves[1], grace.notes[0].id)
            .expect("the grace's notehead should be on the lower staff");
        // G3 is the top space of the bass staff.
        assert!(
            (head.y - (staves[1].top + 0.5)).abs() < 1e-4,
            "read in the bass clef: {head:?} against top {}",
            staves[1].top
        );
        let principal = notehead_at(&staves[0], chord.notes[0].id).expect("the chord's notehead");
        assert!(head.x < principal.x, "the grace stands left of its note");

        let on_lower = marks_sourced_by(&staves[1], &grace_ids);
        for role in [MarkRole::Stem, MarkRole::Flag] {
            assert!(
                on_lower.iter().any(|mark| mark.role() == role),
                "the grace's {role:?} should be on the lower staff"
            );
        }
        assert!(
            marks_sourced_by(&staves[0], &grace_ids).is_empty(),
            "nothing of the grace should stay on the upper staff"
        );
    }

    #[test]
    fn a_grace_can_stay_home_while_its_chord_is_shifted() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let mut upper = Measure::new(1);
        upper.attributes.clef = Some(Clef::TREBLE);
        upper.attributes.time = Some(TimeSignature::new(4, 4));
        upper.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
        upper.voices.push(voice);

        let mut lower = Measure::new(1);
        lower.attributes.clef = Some(Clef::BASS);
        lower.attributes.time = Some(TimeSignature::new(4, 4));
        lower.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        let mut chord = Chord::single(Pitch::new(Step::E, 0, 3), Duration::new(NoteValue::Whole));
        chord.staff_shift = -1;
        let mut grace = Grace::single(Pitch::new(Step::G, 0, 3), NoteValue::Eighth);
        grace.staff_shift = 1;
        chord.graces.push(grace);
        voice.events.push(Event::Chord(chord));
        lower.voices.push(voice);
        let score = score_of(vec![part_of("P1", vec![vec![upper], vec![lower]])]);

        let Event::Chord(chord) = &score.parts[0].staves[1].measures[0].voices[0].events[0] else {
            unreachable!("the lower staff holds a chord");
        };
        let grace = &chord.graces[0];
        let grace_ids: Vec<Id> = std::iter::once(grace.id)
            .chain(grace.notes.iter().map(|note| note.id))
            .collect();

        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let staves = &layout.pages[0].systems[0].staves;
        let head = notehead_at(&staves[1], grace.notes[0].id)
            .expect("the grace should stay on the staff its voice is written on");
        assert!(
            (head.y - (staves[1].top + 0.5)).abs() < 1e-4,
            "read in the bass clef: {head:?} against top {}",
            staves[1].top
        );
        assert!(
            notehead_at(&staves[0], chord.notes[0].id).is_some(),
            "the shifted chord is drawn on the upper staff"
        );
        assert!(
            marks_sourced_by(&staves[0], &grace_ids).is_empty(),
            "the grace should not follow its chord to the upper staff"
        );
    }

    #[test]
    fn a_grace_shifted_out_of_its_part_is_drawn_with_its_chord() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let head_of_grace = |shift: i8| {
            let mut measure = Measure::new(1);
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
            measure.right_barline = Barline::Final;
            let mut voice = Voice::new(1);
            let mut chord =
                Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Whole));
            let mut grace = Grace::single(Pitch::new(Step::E, 0, 5), NoteValue::Eighth);
            grace.staff_shift = shift;
            chord.graces.push(grace);
            voice.events.push(Event::Chord(chord));
            measure.voices.push(voice);
            let score = score_of(vec![part_of("P1", vec![vec![measure]])]);
            let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[0]
            else {
                unreachable!("the staff holds a chord");
            };
            let note = chord.graces[0].notes[0].id;
            let layout = engrave(
                &score,
                &font,
                &otofu_font::NominalText,
                &EngraveOptions::default(),
            );
            notehead_at(&layout.pages[0].systems[0].staves[0], note)
                .expect("the grace's notehead should be drawn")
        };
        assert_eq!(head_of_grace(1), head_of_grace(0));
    }

    #[test]
    fn a_grace_on_the_other_staff_takes_room_on_that_staff() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let score = grace_on_the_lower_staff_score(1);
        let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[0] else {
            unreachable!("the upper staff holds a chord");
        };
        let mut options = EngraveOptions::default();
        options.spacing.clearance = Clearance::PerStaff;
        let staves = staff_keys(&score, &options.parts);
        let attributes = resolve_attributes(&score, &staves);
        let (octaves, _) = octave_displacements(&score, &staves, &attributes);
        let plan = plan_measure(
            &score,
            &staves,
            &attributes,
            &octaves,
            0,
            1,
            &metrics,
            &options,
        );

        let lower = Track::Staff { part: 0, staff: 1 };
        let extent = plan
            .columns
            .iter()
            .find(|column| column.onset == Beats::from_integer(0))
            .and_then(|column| column.extents.iter().find(|extent| extent.track == lower))
            .expect("the lower staff's track should have an extent at the first column");
        assert!(
            extent.lead >= graces_width(&metrics, chord),
            "the grace's room is missing on the lower staff: {extent:?}"
        );
    }

    /// A 4/4 bar on one treble staff: a 32nd C5, then a quarter G4 led into
    /// by one eighth grace E4 and carrying a sharp when `chord_sharp`, the
    /// grace carrying one when `grace_sharp`.
    fn grace_before_a_chord_score(chord_sharp: bool, grace_sharp: bool) -> Score {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
        measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 5),
            Duration::new(NoteValue::ThirtySecond),
        )));
        let mut chord = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Quarter));
        if chord_sharp {
            chord.notes[0].accidental = Some(Accidental::Sharp);
        }
        let mut grace = Grace::single(Pitch::new(Step::E, 0, 4), NoteValue::Eighth);
        if grace_sharp {
            grace.notes[0].accidental = Some(Accidental::Sharp);
        }
        chord.graces.push(grace);
        voice.events.push(Event::Chord(chord));
        measure.voices.push(voice);
        score_of(vec![part_of("P1", vec![vec![measure]])])
    }

    #[test]
    fn a_grace_stands_clear_of_the_accidental_of_its_note() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let score = grace_before_a_chord_score(true, false);
        let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[1] else {
            unreachable!("the second event is the chord with the grace");
        };
        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let staff = &layout.pages[0].systems[0].staves[0];
        let box_of = |id: Id, role: MarkRole| {
            let mark = marks_sourced_by(staff, &[id])
                .into_iter()
                .find(|mark| mark.role() == role)
                .expect("the mark should be drawn");
            hit::bounds(mark, &metrics)
        };
        let grace_head = box_of(chord.graces[0].notes[0].id, MarkRole::Notehead);
        let accidental = box_of(chord.notes[0].id, MarkRole::Accidental);
        assert!(
            (accidental.left - grace_head.right - GRACE_PRINCIPAL_GAP).abs() < 1e-3,
            "the grace should stand {GRACE_PRINCIPAL_GAP} clear of the accidental: \
             {grace_head:?} against {accidental:?}"
        );
        assert_no_overlap(&ink_boxes(&layout, &metrics, 0, 0), "the bar's ink");
    }

    #[test]
    fn a_grace_accidental_clears_the_column_before_it() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let score = grace_before_a_chord_score(false, true);
        let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[1] else {
            unreachable!("the second event is the chord with the grace");
        };
        // Squeezed as tight as the spacing allows, so only the reserved lead
        // keeps the grace's accidental off the first chord.
        let mut options = unstretched_options();
        options.spacing.clearance = Clearance::PerStaff;
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let staff = &layout.pages[0].systems[0].staves[0];
        let sharp = marks_sourced_by(staff, &[chord.graces[0].notes[0].id])
            .into_iter()
            .find(|mark| mark.role() == MarkRole::Accidental)
            .map(|mark| hit::bounds(mark, &metrics))
            .expect("the grace's accidental should be drawn");
        let boxes = ink_boxes(&layout, &metrics, 0, 0);
        let first = boxes.first().expect("the first chord's notehead");
        assert!(
            sharp.left >= first.right - 1e-4,
            "the grace's accidental should clear the chord before it: {first:?} against {sharp:?}"
        );
        assert_no_overlap(&boxes, "the bar's ink");
    }

    /// The outline of the slur sourced by `note` on `staff`: where it starts,
    /// where it ends, and the control points of its outer curve.
    fn slur_of(staff: &StaffLayout, note: Id) -> (Point, Point, Vec<Point>) {
        let slurs: Vec<&Mark> = marks_sourced_by(staff, &[note])
            .into_iter()
            .filter(|mark| mark.role() == MarkRole::Slur)
            .collect();
        assert_eq!(slurs.len(), 1, "exactly one slur should leave the grace");
        let MarkKind::Path(shape) = &slurs[0].kind else {
            unreachable!("a slur is a path");
        };
        let (
            otofu_drawlist::PathCommand::MoveTo(from),
            otofu_drawlist::PathCommand::CubicTo {
                control1,
                control2,
                to,
            },
        ) = (shape.path.commands[0], shape.path.commands[1])
        else {
            unreachable!("a slur starts with its outer curve");
        };
        (from, to, vec![control1, control2])
    }

    #[test]
    fn a_grace_slur_rises_from_the_grace_to_the_left_of_its_note() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let score = grace_on_the_lower_staff_score(1);
        let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[0] else {
            unreachable!("the upper staff holds a chord");
        };
        let grace = &chord.graces[0];

        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let staves = &layout.pages[0].systems[0].staves;
        let (from, to, controls) = slur_of(&staves[1], grace.notes[0].id);

        let head = marks_sourced_by(&staves[1], &[grace.notes[0].id])
            .into_iter()
            .find_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Notehead => Some(glyph.clone()),
                _ => None,
            })
            .expect("the grace's notehead");
        let head_width = metrics.width(head.glyph) * GRACE_SCALE;
        assert!(
            (head.position.x..=head.position.x + head_width).contains(&from.x),
            "the slur should start over the grace head: {from:?} against {:?}",
            head.position
        );
        let tip = marks_sourced_by(&staves[1], &[grace.id])
            .into_iter()
            .find_map(|mark| match &mark.kind {
                MarkKind::Line(line) if line.role == MarkRole::Stem => Some(line.to.y),
                _ => None,
            })
            .expect("the grace's stem");
        assert!(
            (from.y - (tip - GRACE_SLUR_LIFT)).abs() < 1e-3,
            "the slur should start above the stem tip {tip}: {from:?}"
        );

        let principal = notehead_at(&staves[0], chord.notes[0].id).expect("the chord's notehead");
        assert!(
            (to.x - (principal.x - GRACE_SLUR_END_GAP)).abs() < 1e-3
                && (to.y - principal.y).abs() < 1e-3,
            "the slur should end left of the note at its height: {to:?} against {principal:?}"
        );
        assert!(
            controls.iter().any(|control| control.x < from.x.min(to.x)),
            "the slur should bulge away from its note: {controls:?}"
        );
    }

    #[test]
    fn a_grace_slur_falls_from_the_grace_to_the_top_of_its_note() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let mut upper = Measure::new(1);
        upper.attributes.clef = Some(Clef::TREBLE);
        upper.attributes.time = Some(TimeSignature::new(4, 4));
        upper.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
        upper.voices.push(voice);

        let mut lower = Measure::new(1);
        lower.attributes.clef = Some(Clef::BASS);
        lower.attributes.time = Some(TimeSignature::new(4, 4));
        lower.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 3), Duration::new(NoteValue::Whole));
        chord.notes.push(Note::new(Pitch::new(Step::E, 0, 3)));
        let mut grace = Grace::single(Pitch::new(Step::D, 0, 5), NoteValue::Eighth);
        grace.staff_shift = -1;
        chord.graces.push(grace);
        voice.events.push(Event::Chord(chord));
        lower.voices.push(voice);
        let score = score_of(vec![part_of("P1", vec![vec![upper], vec![lower]])]);

        let Event::Chord(chord) = &score.parts[0].staves[1].measures[0].voices[0].events[0] else {
            unreachable!("the lower staff holds a chord");
        };
        let grace_note = chord.graces[0].notes[0].id;

        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let staves = &layout.pages[0].systems[0].staves;
        let (from, to, _) = slur_of(&staves[0], grace_note);

        let grace_head = notehead_at(&staves[0], grace_note).expect("the grace's notehead");
        assert!(
            from.y > grace_head.y,
            "the slur should start below the grace head: {from:?} against {grace_head:?}"
        );
        let e3 = notehead_at(&staves[1], chord.notes[1].id).expect("E3's notehead");
        assert!(
            (to.x - (e3.x - GRACE_SLUR_END_GAP)).abs() < 1e-3 && (to.y - e3.y).abs() < 1e-3,
            "the slur should end left of the chord's top note: {to:?} against {e3:?}"
        );
    }

    #[test]
    fn a_grace_slur_to_the_other_staff_does_not_open_the_gap() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let mut options = EngraveOptions::default();
        // Short of what it would take to clear the slur, which rises almost
        // to the upper staff.
        options.system.staff_gap = 8.0;
        let score_with = |grace: bool| {
            let mut score = grace_on_the_lower_staff_score(1);
            let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0]
            else {
                unreachable!("the upper staff holds a chord");
            };
            chord.directions.push(direction(
                DirectionKind::Dynamic("p".into()),
                Placement::Below,
            ));
            if !grace {
                chord.graces.clear();
            }
            score
        };
        let baseline = |layout: &Layout| {
            let staff = &layout.pages[0].systems[0].staves[0];
            staff
                .measures
                .iter()
                .flat_map(|measure| &measure.marks)
                .chain(staff.marks.iter())
                .find_map(|mark| match &mark.kind {
                    MarkKind::Glyph(glyph) if mark.role() == MarkRole::Direction => {
                        Some(glyph.position.y)
                    }
                    MarkKind::Text(text) if mark.role() == MarkRole::Direction => {
                        Some(text.position.y)
                    }
                    _ => None,
                })
                .expect("the dynamic should be drawn")
        };

        let score = score_with(true);
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[0] else {
            unreachable!("the upper staff holds a chord");
        };
        let staves = &layout.pages[0].systems[0].staves;
        let _ = slur_of(&staves[1], chord.graces[0].notes[0].id);
        assert_eq!(
            boundary_gap(&layout, 1),
            STAFF_SPAN + 8.0,
            "a slur that crosses the gap on purpose should not widen it"
        );
        assert_needs_settled(&score, &options);

        let bare = engrave(
            &score_with(false),
            &font,
            &otofu_font::NominalText,
            &options,
        );
        assert!(
            (baseline(&layout) - baseline(&bare)).abs() < 1e-4,
            "the dynamic should stand where it does without the grace"
        );
    }

    /// A two-staff system whose second staff sits `max(8, needs[1])` below the
    /// first: a stand-in for a drawing that opens only as far as it is told.
    fn two_staff_drawing(needs: &[f32], ink_need: f32) -> Drawn {
        let gap = needs.get(1).copied().unwrap_or(0.0).max(8.0);
        let staff = |top: f32| StaffLayout {
            top,
            ..StaffLayout::default()
        };
        Drawn {
            system: SystemLayout {
                staves: vec![staff(0.0), staff(gap)],
                ..SystemLayout::default()
            },
            span: gap + STAFF_SPAN,
            shown: Vec::new(),
            ink_needs: vec![0.0, ink_need],
            cross_staff: CrossStaff::default(),
        }
    }

    #[test]
    fn settle_needs_widens_a_short_boundary_in_one_redraw() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let draws = std::cell::Cell::new(0);
        let settled = settle_needs(&metrics, Vec::new(), |needs| {
            draws.set(draws.get() + 1);
            two_staff_drawing(needs, 10.0)
        });
        assert_eq!(draws.get(), 2, "one drawing to find the need, one at it");
        let gap = settled.system.staves[1].top - settled.system.staves[0].top;
        assert_eq!(gap, 10.0);
        assert_eq!(settled.floor[1], 10.0);
    }

    #[test]
    fn settle_needs_records_a_need_that_already_clears() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let draws = std::cell::Cell::new(0);
        let settled = settle_needs(&metrics, Vec::new(), |needs| {
            draws.set(draws.get() + 1);
            two_staff_drawing(needs, 5.0)
        });
        assert_eq!(draws.get(), 1, "the gap already clears the need");
        let gap = settled.system.staves[1].top - settled.system.staves[0].top;
        assert_eq!(gap, 8.0);
        assert_eq!(settled.drawn_with[1], 0.0);
        // Kept although it was not short here, so packing can honour it at a
        // smaller gap.
        assert_eq!(settled.floor[1], 5.0);
    }

    /// A sung staff whose last verse hangs below the next staff's top line at
    /// the nominal gap of 16.6, over a staff with a tuplet bracket 5 sp above
    /// its own top line.
    fn verse_over_bracket_drawing(needs: &[f32]) -> Drawn {
        let gap = needs.get(1).copied().unwrap_or(0.0).max(16.6);
        let line = |role: MarkRole, y: f32| {
            Mark::from(LineMark {
                role,
                from: Point::new(0.0, y),
                to: Point::new(10.0, y),
                thickness: 0.2,
            })
        };
        let upper = StaffLayout {
            top: 0.0,
            marks: vec![line(MarkRole::Lyric, 13.0), line(MarkRole::Lyric, 17.0)],
            ..StaffLayout::default()
        };
        let lower = StaffLayout {
            top: gap,
            marks: vec![line(MarkRole::Tuplet, gap - 5.0)],
            ..StaffLayout::default()
        };
        Drawn {
            system: SystemLayout {
                staves: vec![upper, lower],
                ..SystemLayout::default()
            },
            span: gap + STAFF_SPAN,
            shown: Vec::new(),
            ink_needs: vec![0.0, 0.0],
            cross_staff: CrossStaff::default(),
        }
    }

    #[test]
    fn settle_needs_leaves_no_verse_short_of_a_bracket_below() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let narrow = lyric_needs(
            &verse_over_bracket_drawing(&[]).system,
            &metrics,
            &CrossStaff::default(),
        )[1];
        let wide = lyric_needs(
            &verse_over_bracket_drawing(&[0.0, 30.0]).system,
            &metrics,
            &CrossStaff::default(),
        )[1];
        assert_eq!(narrow, wide, "a verse's need must not depend on the gap");

        let settled = settle_needs(&metrics, Vec::new(), verse_over_bracket_drawing);
        let gap = settled.system.staves[1].top - settled.system.staves[0].top;
        let need = lyric_needs(&settled.system, &metrics, &CrossStaff::default())[1];
        assert!(
            gap >= need - 1e-4,
            "drawn {gap}, its own verses need {need}"
        );
    }

    /// [`verse_over_bracket_drawing`] with the bracket 13 sp above the lower
    /// staff's top line, so that at the nominal gap it stands above the sung
    /// staff's bottom line and at a wider one it does not.
    fn verse_over_high_bracket_drawing(needs: &[f32]) -> Drawn {
        let mut drawn = verse_over_bracket_drawing(needs);
        let gap = drawn.system.staves[1].top;
        let bracket = Mark::from(LineMark {
            role: MarkRole::Tuplet,
            from: Point::new(0.0, gap - 13.0),
            to: Point::new(10.0, gap - 13.0),
            thickness: 0.2,
        });
        drawn.system.staves[1].marks = vec![bracket];
        drawn
    }

    #[test]
    fn a_verses_need_does_not_depend_on_the_gap_over_a_bracket_reaching_past_its_line() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let narrow = lyric_needs(
            &verse_over_high_bracket_drawing(&[]).system,
            &metrics,
            &CrossStaff::default(),
        )[1];
        let wide = lyric_needs(
            &verse_over_high_bracket_drawing(&[0.0, 40.0]).system,
            &metrics,
            &CrossStaff::default(),
        )[1];
        assert!(
            (narrow - wide).abs() < 1e-4,
            "a verse's need must not depend on the gap: {narrow} at the nominal gap, {wide} at 40"
        );

        let settled = settle_needs(&metrics, Vec::new(), verse_over_high_bracket_drawing);
        let gap = settled.system.staves[1].top - settled.system.staves[0].top;
        let need = lyric_needs(&settled.system, &metrics, &CrossStaff::default())[1];
        assert!(
            gap >= need - 1e-4,
            "drawn {gap}, its own verses need {need}"
        );
    }

    /// A sung staff whose one syllable hangs into the staff below, which is
    /// drawn `gap` under it.
    fn syllable_over_staff(content: &str, baseline: f32, gap: f32) -> SystemLayout {
        let syllable = Mark::from(TextMark {
            role: MarkRole::Lyric,
            content: content.to_string(),
            position: Point::new(10.0, baseline),
            size: 1.6,
            align: TextAlign::Center,
            style: FontStyle::REGULAR,
            family: None,
        });
        SystemLayout {
            right: 40.0,
            staves: vec![
                StaffLayout {
                    top: 0.0,
                    marks: vec![syllable],
                    ..StaffLayout::default()
                },
                StaffLayout {
                    top: gap,
                    ..StaffLayout::default()
                },
            ],
            ..SystemLayout::default()
        }
    }

    #[test]
    fn a_syllable_is_cleared_by_the_ink_it_draws() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let Some(dir) = otofu_font::assets_dir() else {
            return;
        };
        let Ok(serif) = otofu_font::TextFont::load(&dir.join("SourceSerif4-Regular.otf")) else {
            eprintln!("skipping: no text font; run scripts/fetch-assets.sh");
            return;
        };
        let mut library = otofu_font::FontLibrary::new();
        library.insert_text(serif);
        let (baseline, gap) = (10.0, 8.0);
        let need = |text: &TextMetricsRef, content: &str| {
            let metrics = Metrics::new(&font, text.0);
            let system = syllable_over_staff(content, baseline, gap);
            lyric_needs(&system, &metrics, &CrossStaff::default())[1]
        };
        let real = TextMetricsRef(&library);
        let flat = need(&real, "we");
        let hanging = need(&real, "gp");
        // Rounded letters overshoot the baseline by a hair; nothing more.
        assert!(
            (flat - (baseline + VERSE_CLEARANCE)).abs() < 0.1,
            "no descenders: the staff below clears the baseline, got {flat}"
        );
        let ink = library.ink_descent_in(None, "gp", false, false);
        assert!(
            (hanging - (baseline + 1.6 * ink + VERSE_CLEARANCE)).abs() < 1e-3,
            "descenders: cleared by the ink's own depth, got {hanging}"
        );
        assert!(hanging - flat > 0.3);

        // Metrics that cannot see outlines keep the reserved descent.
        let nominal = TextMetricsRef(&otofu_font::NominalText);
        let boxed = need(&nominal, "we");
        let reserve = 1.6 * otofu_font::NominalText.descent();
        assert!((boxed - (baseline + reserve + VERSE_CLEARANCE)).abs() < 1e-3);
    }

    struct TextMetricsRef<'a>(&'a dyn TextMetrics);

    /// Two bars of 4/4 whole notes at `pitches`, each with as many verses of
    /// "la" under it as `verses` says.
    fn two_bars_of_whole_notes(pitches: [Pitch; 2], verses: [u8; 2]) -> Vec<Measure> {
        let mut measures = Vec::new();
        for (index, (pitch, verses)) in pitches.into_iter().zip(verses).enumerate() {
            let mut measure = Measure::new(index as u32 + 1);
            if index == 0 {
                measure.attributes.clef = Some(Clef::TREBLE);
                measure.attributes.time = Some(TimeSignature::new(4, 4));
            }
            if index == 1 {
                measure.right_barline = Barline::Final;
            }
            let mut chord = Chord::single(pitch, Duration::new(NoteValue::Whole));
            for number in 1..=verses {
                chord.lyrics.push(Lyric {
                    number,
                    text: "la".into(),
                    syllabic: Syllabic::Single,
                    extend: false,
                    align: LyricAlign::Center,
                });
            }
            let mut voice = Voice::new(1);
            voice.events.push(Event::Chord(chord));
            measure.voices.push(voice);
            measures.push(measure);
        }
        measures
    }

    /// An upper part singing two verses in bar 2 only over a lower part whose
    /// notes are `lower`.
    fn verse_in_bar_two_over(lower: [Pitch; 2]) -> Score {
        let g4 = Pitch::new(Step::G, 0, 4);
        score_of(vec![
            part_of("P1", vec![two_bars_of_whole_notes([g4, g4], [0, 2])]),
            part_of("P2", vec![two_bars_of_whole_notes(lower, [0, 0])]),
        ])
    }

    /// The marks of `staff` that a verse above has to clear: everything but
    /// rows and barlines.
    fn marks_beneath_a_verse(staff: &StaffLayout) -> impl Iterator<Item = &Mark> {
        staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(staff.marks.iter())
            .filter(|mark| {
                !matches!(
                    mark.role(),
                    MarkRole::Barline
                        | MarkRole::Direction
                        | MarkRole::Hairpin
                        | MarkRole::Pedal
                        | MarkRole::ChordSymbol
                )
            })
    }

    /// One treble staff of two whole-note bars at `pitches`, with `verses`
    /// verses of "la" under each, engraved with the verses fixed at `depth`
    /// below the staff's top line and `step` apart.
    fn fixed_verses_engraved(
        font: &otofu_font::SmuflFont,
        pitches: [Pitch; 2],
        verses: [u8; 2],
        depth: f32,
        step: f32,
        keep_verse: Option<u8>,
    ) -> Layout {
        let mut options = EngraveOptions::default();
        options.lyrics.first_baseline = Some(depth);
        options.lyrics.verse_gap = step;
        let mut score = score_of(vec![part_of(
            "P1",
            vec![two_bars_of_whole_notes(pitches, verses)],
        )]);
        if let Some(keep) = keep_verse {
            for measure in &mut score.parts[0].staves[0].measures {
                for event in &mut measure.voices[0].events {
                    if let Event::Chord(chord) = event {
                        chord.lyrics.retain(|lyric| lyric.number == keep);
                    }
                }
            }
        }
        engrave(&score, font, &otofu_font::NominalText, &options)
    }

    /// The distinct baselines of `staff`'s syllables, top to bottom, relative
    /// to the staff's top line.
    fn verse_depths(staff: &StaffLayout) -> Vec<f32> {
        let mut depths: Vec<f32> = staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(staff.marks.iter())
            .filter_map(|mark| match &mark.kind {
                MarkKind::Text(text) if text.role == MarkRole::Lyric => {
                    Some(text.position.y - staff.top)
                }
                _ => None,
            })
            .collect();
        depths.sort_by(f32::total_cmp);
        depths.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        depths
    }

    /// Bottom of `staff`'s ink under the notes: everything but rows, barlines,
    /// curves and verses.
    fn ink_above_the_verses(staff: &StaffLayout, metrics: &Metrics) -> f32 {
        staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(staff.marks.iter())
            .filter(|mark| {
                !matches!(
                    mark.role(),
                    MarkRole::Barline
                        | MarkRole::Lyric
                        | MarkRole::Direction
                        | MarkRole::Hairpin
                        | MarkRole::Pedal
                        | MarkRole::ChordSymbol
                        | MarkRole::Slur
                        | MarkRole::Tie
                )
            })
            .map(|mark| mark_extent(mark, metrics).1)
            .fold(staff.top + STAFF_SPAN, f32::max)
    }

    #[test]
    fn a_fixed_verse_stays_put_where_nothing_hangs_below_it() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let g4 = Pitch::new(Step::G, 0, 4);
        let layout = fixed_verses_engraved(&font, [g4, g4], [2, 2], 8.0, 2.25, None);
        let staff = &layout.pages[0].systems[0].staves[0];
        let depths = verse_depths(staff);
        assert_eq!(depths.len(), 2, "premise: two verses, got {depths:?}");
        assert!((depths[0] - 8.0).abs() < 1e-4, "verse 1 at {}", depths[0]);
        assert!((depths[1] - 10.25).abs() < 1e-4, "verse 2 at {}", depths[1]);
        assert_lyrics_settled(&layout, &metrics, &CrossStaff::default());
    }

    #[test]
    fn a_fixed_verse_drops_only_as_far_as_the_ink_in_its_columns_needs() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let e3 = Pitch::new(Step::E, 0, 3);
        let layout = fixed_verses_engraved(&font, [e3, e3], [2, 2], 8.0, 2.25, None);
        let staff = &layout.pages[0].systems[0].staves[0];
        let ink = ink_above_the_verses(staff, &metrics) - staff.top;
        let gap = EngraveOptions::default().lyrics.size + FIXED_VERSE_CLEARANCE;
        assert!(
            ink + gap > 8.0 + 0.5,
            "premise: the note's ink at {ink} must push the verse below 8.0"
        );
        let depths = verse_depths(staff);
        assert_eq!(depths.len(), 2, "premise: two verses, got {depths:?}");
        assert!(
            (depths[0] - (ink + gap)).abs() < 1e-3,
            "verse 1 at {}, ink {ink} + gap {gap}",
            depths[0]
        );
        assert!(
            (depths[1] - depths[0] - 2.25).abs() < 1e-3,
            "verse 2 at {}, verse 1 at {}",
            depths[1],
            depths[0]
        );
        assert_lyrics_settled(&layout, &metrics, &CrossStaff::default());
    }

    #[test]
    fn ink_outside_a_verses_columns_does_not_move_it() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let (a3, g4) = (Pitch::new(Step::A, 0, 3), Pitch::new(Step::G, 0, 4));
        let layout = fixed_verses_engraved(&font, [a3, g4], [0, 1], 8.0, 2.25, None);
        let staff = &layout.pages[0].systems[0].staves[0];
        let ink = ink_above_the_verses(staff, &metrics) - staff.top;
        assert!(
            ink + EngraveOptions::default().lyrics.gap > 8.0 + 0.5,
            "premise: the low note in bar 1 would push a verse under it below 8.0"
        );
        assert_eq!(verse_depths(staff).len(), 1, "premise: one verse");
        let depth = verse_depths(staff)[0];
        assert!((depth - 8.0).abs() < 1e-4, "verse 1 at {depth}");
        assert_lyrics_settled(&layout, &metrics, &CrossStaff::default());
    }

    #[test]
    fn a_fixed_verse_keeps_its_row_when_the_verses_before_it_are_absent() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let g4 = Pitch::new(Step::G, 0, 4);
        let layout = fixed_verses_engraved(&font, [g4, g4], [2, 2], 8.0, 2.25, Some(2));
        let staff = &layout.pages[0].systems[0].staves[0];
        let depths = verse_depths(staff);
        assert_eq!(depths.len(), 1, "premise: only verse 2 is sung");
        assert!(
            (depths[0] - 10.25).abs() < 1e-4,
            "verse 2 at {}, wanted 8.0 + 2.25",
            depths[0]
        );
    }

    /// One treble bar of four quarter-note E4s sung on the middle two, joined
    /// by a slur that arches below them, with the verses fixed at `depth`.
    fn slurred_sung_bar_engraved(font: &otofu_font::SmuflFont, depth: f32) -> Layout {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
        measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        for index in 0..4 {
            let mut chord =
                Chord::single(Pitch::new(Step::E, 0, 4), Duration::new(NoteValue::Quarter));
            if index == 1 || index == 2 {
                chord.lyrics.push(Lyric {
                    number: 1,
                    text: "la".into(),
                    syllabic: Syllabic::Single,
                    extend: false,
                    align: LyricAlign::Center,
                });
            }
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        let mut score = score_of(vec![part_of("P1", vec![vec![measure]])]);
        let ends = |part: &Part| {
            let chord_at = |index: usize| match &part.staves[0].measures[0].voices[0].events[index]
            {
                Event::Chord(chord) => chord.id,
                Event::Rest(_) => unreachable!("the bar holds only chords"),
            };
            (chord_at(0), chord_at(3))
        };
        let (from, to) = ends(&score.parts[0]);
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Slur, from, to).with_placement(Some(Placement::Below)));
        score.assign_ids();
        let mut options = EngraveOptions::default();
        options.lyrics.first_baseline = Some(depth);
        engrave(&score, font, &otofu_font::NominalText, &options)
    }

    #[test]
    fn a_fixed_verse_clears_a_slur_arching_under_its_syllables() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let gap = EngraveOptions::default().lyrics.size + FIXED_VERSE_CLEARANCE;
        // Deep enough for the notes alone, whose ink needs less than 8.2,
        // and too shallow for the slur arching under them.
        let depth = 8.2;
        let layout = slurred_sung_bar_engraved(&font, depth);
        let staff = &layout.pages[0].systems[0].staves[0];

        let notes = ink_above_the_verses(staff, &metrics) - staff.top;
        assert!(
            notes + gap <= depth,
            "premise: the notes alone ({notes} + {gap}) leave the verse at {depth}"
        );
        let of_role = |role: MarkRole| -> Vec<&Mark> {
            staff
                .measures
                .iter()
                .flat_map(|measure| &measure.marks)
                .chain(staff.marks.iter())
                .filter(|mark| mark.role() == role)
                .collect()
        };
        let columns = columns_to(layout.pages[0].systems[0].right);
        let slur = marks_skyline(
            of_role(MarkRole::Slur),
            &metrics,
            columns,
            TextDepth::Descent,
        );
        let syllables = marks_skyline(
            of_role(MarkRole::Lyric),
            &metrics,
            columns,
            TextDepth::Descent,
        );
        let under = slur
            .lowest_where(&syllables)
            .expect("the slur runs over the syllables")
            - staff.top;
        assert!(
            under + gap > depth + 0.3,
            "premise: the slur ({under} + {gap}) must push the verse below {depth}"
        );

        // The verse keeps the clearance it keeps from notes: `gap` from the
        // ink above it to its baseline, no more and no less.
        let baseline = verse_depths(staff)[0];
        assert!(
            (baseline - (under + gap)).abs() < 1e-3,
            "verse at {baseline}, slur ink {under} + gap {gap}"
        );
    }

    #[test]
    fn a_fixed_verse_still_opens_the_gap_for_the_staff_below() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.lyrics.first_baseline = Some(8.0);
        options.lyrics.verse_gap = 2.25;
        let score = verse_in_bar_two_over([Pitch::new(Step::G, 0, 4), Pitch::new(Step::C, 0, 7)]);
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        assert_eq!(system.staves.len(), 2, "premise: two staves");
        let upper = &system.staves[0];
        let depths = verse_depths(upper);
        assert!(
            depths.len() == 2 && (depths[0] - 8.0).abs() < 1e-4,
            "the verses keep their fixed rows whatever the gap, got {depths:?}"
        );
        let nominal = STAFF_SPAN + options.system.part_gap;
        assert!(
            system.staves[1].top - upper.top > nominal + 1e-3,
            "premise: the high note under the verse opens the boundary"
        );
        assert_lyrics_settled(&layout, &metrics, &CrossStaff::default());
    }

    #[test]
    fn a_verse_needs_room_only_over_the_ink_beneath_it() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let options = EngraveOptions::default();
        let score = verse_in_bar_two_over([Pitch::new(Step::C, 0, 7), Pitch::new(Step::G, 0, 4)]);
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        assert_eq!(system.staves.len(), 2, "premise: two staves");
        let (upper, lower) = (&system.staves[0], &system.staves[1]);

        let verse_bottom = upper
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(upper.marks.iter())
            .filter(|mark| mark.role() == MarkRole::Lyric)
            .map(|mark| mark_extent(mark, &metrics).1)
            .fold(f32::MIN, f32::max);
        let whole_staff_need =
            verse_bottom - upper.top + INK_CLEARANCE - (bare_ink(lower, &metrics).0 - lower.top);
        let nominal = STAFF_SPAN + options.system.part_gap;
        assert!(
            whole_staff_need > nominal + 1e-3,
            "premise: the high note alone would open the boundary, \
             whole-staff need {whole_staff_need}, nominal {nominal}"
        );

        let opened = lower.top - upper.top;
        assert!(
            (opened - nominal).abs() < 1e-3,
            "the verse sits over a quiet bar, so the boundary should stay at \
             {nominal}, got {opened}"
        );
        assert_lyrics_settled(&layout, &metrics, &CrossStaff::default());
    }

    #[test]
    fn a_verse_over_high_ink_beneath_it_still_opens_the_gap() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let options = EngraveOptions::default();
        let score = verse_in_bar_two_over([Pitch::new(Step::G, 0, 4), Pitch::new(Step::C, 0, 7)]);
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        assert_eq!(system.staves.len(), 2, "premise: two staves");
        let (upper, lower) = (&system.staves[0], &system.staves[1]);

        let nominal = STAFF_SPAN + options.system.part_gap;
        let opened = lower.top - upper.top;
        assert!(
            opened > nominal + 1e-3,
            "the boundary should open beyond its nominal {nominal}, got {opened}"
        );

        // Sideways, ink counts as far as twice the skyline's side padding away.
        let reach = 1.0;
        let lyric = upper
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(upper.marks.iter())
            .find(|mark| mark.role() == MarkRole::Lyric)
            .expect("the upper staff sings");
        let lyric_box = hit::bounds(lyric, &metrics);
        let ink_top = marks_beneath_a_verse(lower)
            .map(|mark| (hit::bounds(mark, &metrics), mark_extent(mark, &metrics).0))
            .filter(|(rect, _)| {
                rect.right >= lyric_box.left - reach && rect.left <= lyric_box.right + reach
            })
            .map(|(_, top)| top)
            .fold(f32::MAX, f32::min);
        assert!(
            lyric_box.bottom + INK_CLEARANCE <= ink_top + 1e-3,
            "the verse should clear the ink below it by {INK_CLEARANCE}, \
             lyric_bottom={}, ink_top={ink_top}",
            lyric_box.bottom
        );
        assert_lyrics_settled(&layout, &metrics, &CrossStaff::default());
    }

    /// One bar at `time` holding a single chord with `directions` on it.
    fn measure_with_chord(
        clef: Clef,
        time: TimeSignature,
        pitch: Pitch,
        value: NoteValue,
        directions: Vec<Direction>,
    ) -> Measure {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(clef);
        measure.attributes.time = Some(time);
        measure.right_barline = Barline::Final;
        let mut chord = Chord::single(pitch, Duration::new(value));
        chord.directions = directions;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(chord));
        measure.voices.push(voice);
        measure
    }

    fn direction(kind: DirectionKind, placement: Placement) -> Direction {
        Direction {
            kind,
            placement: Some(placement),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        }
    }

    fn words(text: &str) -> DirectionKind {
        DirectionKind::Words {
            text: text.into(),
            italic: false,
            bold: false,
        }
    }

    /// A grand staff part: `treble` over `bass`.
    fn grand_staff_score(treble: Measure, bass: Measure) -> Score {
        score_of(vec![part_of("P1", vec![vec![treble], vec![bass]])])
    }

    /// Top-to-top distance between staff `boundary - 1` and `boundary` of the
    /// first system.
    fn boundary_gap(layout: &Layout, boundary: usize) -> f32 {
        let staves = &layout.pages[0].systems[0].staves;
        staves[boundary].top - staves[boundary - 1].top
    }

    /// Top and bottom of the direction marks drawn on `staff`. A line of words
    /// ends at its baseline here: a row's height counts text above its
    /// baseline only, so that is the edge the gap around the row is set by.
    fn direction_ink(staff: &StaffLayout, metrics: &Metrics) -> (f32, f32) {
        staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(staff.marks.iter())
            .filter(|mark| mark.role() == MarkRole::Direction)
            .map(|mark| match &mark.kind {
                MarkKind::Text(text) => (text.position.y - text.size, text.position.y),
                _ => mark_extent(mark, metrics),
            })
            .fold((f32::MAX, f32::MIN), |(top, bottom), (above, below)| {
                (top.min(above), bottom.max(below))
            })
    }

    /// Top and bottom of `staff`'s ink once its rows are left out.
    fn bare_ink(staff: &StaffLayout, metrics: &Metrics) -> (f32, f32) {
        let (mut highest, mut lowest) = (staff.top, staff.top + STAFF_SPAN);
        let measures = staff.measures.iter().flat_map(|measure| &measure.marks);
        for mark in measures.chain(staff.marks.iter()) {
            if matches!(
                mark.role(),
                MarkRole::Barline
                    | MarkRole::Direction
                    | MarkRole::Hairpin
                    | MarkRole::Pedal
                    | MarkRole::ChordSymbol
            ) {
                continue;
            }
            let (above, below) = mark_extent(mark, metrics);
            highest = highest.min(above);
            lowest = lowest.max(below);
        }
        (highest, lowest)
    }

    /// Asserts that no boundary of a pass at the options' own staff size is
    /// drawn narrower than the floor it was settled against, which is the
    /// condition for every row in it to be uncentred.
    fn assert_needs_settled(score: &Score, options: &EngraveOptions) {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let pass = engrave_pass(
            score,
            &font,
            &otofu_font::NominalText,
            options,
            options.staff.space_mm,
            f32::INFINITY,
        );
        let systems = pass.layout.pages.iter().flat_map(|page| &page.systems);
        for (index, (system, floor)) in systems.zip(&pass.floors).enumerate() {
            for (boundary, (pair, settled)) in system.staves.windows(2).zip(&floor[1..]).enumerate()
            {
                let gap = pair[1].top - pair[0].top;
                assert!(
                    gap >= settled - 1e-3,
                    "system {index} boundary {} is drawn {gap} sp apart but \
                     settled against {settled}",
                    boundary + 1
                );
            }
        }
    }

    /// Treble whole C4 (a ledger line below the staff) with `upper`, over a
    /// bass whole `bass_pitch` with `lower`.
    fn grand_staff_with_rows(
        bass_pitch: Pitch,
        upper: Vec<Direction>,
        lower: Vec<Direction>,
    ) -> Score {
        let whole = TimeSignature::new(4, 4);
        grand_staff_score(
            measure_with_chord(
                Clef::TREBLE,
                whole.clone(),
                Pitch::new(Step::C, 0, 4),
                NoteValue::Whole,
                upper,
            ),
            measure_with_chord(Clef::BASS, whole, bass_pitch, NoteValue::Whole, lower),
        )
    }

    #[test]
    fn a_dynamic_too_tall_for_its_gap_widens_it_instead_of_centring() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 2.0;
        // Ledgered above its staff, so the row below the treble has no room.
        let score = grand_staff_with_rows(
            Pitch::new(Step::C, 0, 5),
            vec![direction(
                DirectionKind::Dynamic("pp".into()),
                Placement::Below,
            )],
            Vec::new(),
        );

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        assert_eq!(system.staves.len(), 2, "premise: two staves");
        assert!(
            boundary_gap(&layout, 1) > STAFF_SPAN + 2.0 + 1e-3,
            "the boundary should have opened past its nominal gap, got {}",
            boundary_gap(&layout, 1)
        );
        let (row_left, _, row_right, _) = direction_box(&system.staves[0], &metrics);
        let upper_bottom =
            bare_ink_bottom_within(&system.staves[0], &metrics, row_left, row_right, 1.0);
        let lower_top = bare_ink(&system.staves[1], &metrics).0;
        let (row_top, row_bottom) = direction_ink(&system.staves[0], &metrics);
        assert!(
            row_top >= upper_bottom + DYNAMIC_CLEARANCE - 1e-3,
            "the row should stand {DYNAMIC_CLEARANCE} clear of the staff above it, \
             row_top={row_top} upper_bottom={upper_bottom}"
        );
        assert!(
            row_bottom + DYNAMIC_CLEARANCE <= lower_top + 1e-3,
            "the row should stand {DYNAMIC_CLEARANCE} clear of the staff below it, \
             row_bottom={row_bottom} lower_top={lower_top}"
        );
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn a_line_of_words_too_tall_for_its_gap_widens_it() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.part_gap = 3.0;
        let quarter = TimeSignature::new(1, 4);
        // C5 is above the middle line, so its stem hangs into the gap.
        let upper = measure_with_chord(
            Clef::TREBLE,
            quarter.clone(),
            Pitch::new(Step::C, 0, 5),
            NoteValue::Quarter,
            vec![direction(words("Viola"), Placement::Below)],
        );
        let lower = measure_with_chord(
            Clef::TREBLE,
            quarter.clone(),
            Pitch::new(Step::G, 0, 4),
            NoteValue::Quarter,
            Vec::new(),
        );
        let score = score_of(vec![
            part_of("P1", vec![vec![upper]]),
            part_of("P2", vec![vec![lower]]),
        ]);

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        assert!(
            boundary_gap(&layout, 1) > STAFF_SPAN + 3.0 + 1e-3,
            "the boundary should have opened past its nominal gap, got {}",
            boundary_gap(&layout, 1)
        );
        let (row_left, _, row_right, _) = direction_box(&system.staves[0], &metrics);
        let upper_bottom =
            bare_ink_bottom_within(&system.staves[0], &metrics, row_left, row_right, 1.0);
        let lower_top = bare_ink_top_within(&system.staves[1], &metrics, row_left, row_right, 1.0);
        let (row_top, row_bottom) = direction_ink(&system.staves[0], &metrics);
        assert!(
            row_top >= upper_bottom + DIRECTION_GAP - 1e-3,
            "the words should stand {DIRECTION_GAP} clear of the stem above them, \
             row_top={row_top} upper_bottom={upper_bottom}"
        );
        assert!(
            row_bottom + DIRECTION_GAP <= lower_top + 1e-3,
            "the words should stand {DIRECTION_GAP} clear of the staff below, \
             row_bottom={row_bottom} lower_top={lower_top}"
        );
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn rows_on_both_sides_of_one_gap_stack_clear_of_each_other() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 2.0;
        let score = grand_staff_with_rows(
            Pitch::new(Step::D, 0, 3),
            vec![direction(words("dolce"), Placement::Below)],
            vec![direction(
                DirectionKind::Dynamic("p".into()),
                Placement::Above,
            )],
        );

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        let words_bottom = direction_ink(&system.staves[0], &metrics).1;
        let dynamic_top = direction_ink(&system.staves[1], &metrics).0;
        let between = dynamic_top - words_bottom;
        assert!(
            (DIRECTION_GAP - 1e-3..=DIRECTION_GAP + 0.05).contains(&between),
            "the two rows should stand {DIRECTION_GAP} apart, no closer and not \
             double-counted, got {between}"
        );
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn a_dynamic_that_fits_its_gap_leaves_it_alone() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let options = EngraveOptions::default();
        // Inside its staff, so the default gap holds the row with room to spare.
        let score = grand_staff_with_rows(
            Pitch::new(Step::D, 0, 3),
            vec![direction(
                DirectionKind::Dynamic("pp".into()),
                Placement::Below,
            )],
            Vec::new(),
        );

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        assert_eq!(
            boundary_gap(&layout, 1),
            STAFF_SPAN + options.system.staff_gap,
            "nothing needed more room, so the nominal gap should stand"
        );
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn a_cross_staff_slur_does_not_open_an_unsung_gap() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let mut options = EngraveOptions::default();
        // Wide enough for the row (a clef's ink reaches well past the staff
        // lines and counts, so the row needs about 11), but far short of what
        // it would take to clear the slur, which rises almost to the upper
        // staff.
        options.system.staff_gap = 8.0;
        let mut score = sung_staff_with_a_cross_staff_slur_score();
        // The slur leaves the lower staff and rises into the gap; the gap
        // would open if it counted.
        let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[1].voices[0].events[0]
        else {
            unreachable!("the upper staff ends on a chord");
        };
        chord.lyrics.clear();
        chord.directions.push(direction(
            DirectionKind::Dynamic("p".into()),
            Placement::Below,
        ));

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        assert_eq!(
            boundary_gap(&layout, 1),
            STAFF_SPAN + 8.0,
            "a curve that crosses the gap on purpose should not widen it"
        );
        assert_needs_settled(&score, &options);
    }

    /// Two bars of 4/4 whole notes on one staff, each with its directions.
    fn two_bars_with_rows(
        clef: Clef,
        pitches: [Pitch; 2],
        rows: [Vec<Direction>; 2],
    ) -> Vec<Measure> {
        let mut measures = Vec::new();
        for (index, (pitch, directions)) in pitches.into_iter().zip(rows).enumerate() {
            let mut measure = measure_with_chord(
                clef,
                TimeSignature::new(4, 4),
                pitch,
                NoteValue::Whole,
                directions,
            );
            measure.number = index as u32 + 1;
            if index == 0 {
                measure.right_barline = Barline::Regular;
            } else {
                measure.attributes = Default::default();
            }
            measures.push(measure);
        }
        measures
    }

    /// A grand staff of two bars: the treble holds C4 twice, the bass
    /// `bass`, and each staff its own `rows`.
    fn grand_staff_over_two_bars(
        bass: [Pitch; 2],
        treble_rows: [Vec<Direction>; 2],
        bass_rows: [Vec<Direction>; 2],
    ) -> Score {
        let c4 = Pitch::new(Step::C, 0, 4);
        score_of(vec![part_of(
            "P1",
            vec![
                two_bars_with_rows(Clef::TREBLE, [c4, c4], treble_rows),
                two_bars_with_rows(Clef::BASS, bass, bass_rows),
            ],
        )])
    }

    /// The bounds of the direction marks drawn on `staff`.
    fn direction_box(staff: &StaffLayout, metrics: &Metrics) -> (f32, f32, f32, f32) {
        staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(staff.marks.iter())
            .filter(|mark| mark.role() == MarkRole::Direction)
            .map(|mark| hit::bounds(mark, metrics))
            .fold(
                (f32::MAX, f32::MAX, f32::MIN, f32::MIN),
                |(left, top, right, bottom), rect| {
                    (
                        left.min(rect.left),
                        top.min(rect.top),
                        right.max(rect.right),
                        bottom.max(rect.bottom),
                    )
                },
            )
    }

    /// Top of `staff`'s ink (rows and barlines left out) within `reach` of
    /// page x `[left, right]`, its lines included.
    fn bare_ink_top_within(
        staff: &StaffLayout,
        metrics: &Metrics,
        left: f32,
        right: f32,
        reach: f32,
    ) -> f32 {
        staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(staff.marks.iter())
            .filter(|mark| {
                !matches!(
                    mark.role(),
                    MarkRole::Barline
                        | MarkRole::Direction
                        | MarkRole::Hairpin
                        | MarkRole::Pedal
                        | MarkRole::ChordSymbol
                )
            })
            .filter(|mark| {
                let rect = hit::bounds(mark, metrics);
                rect.right >= left - reach && rect.left <= right + reach
            })
            .map(|mark| mark_extent(mark, metrics).0)
            .fold(staff.top, f32::min)
    }

    #[test]
    fn a_row_needs_room_only_over_the_ink_beneath_it() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 2.0;
        // The third ledger line above the bass staff, far from the dynamic.
        let score = grand_staff_over_two_bars(
            [Pitch::new(Step::D, 0, 3), Pitch::new(Step::G, 0, 4)],
            [
                vec![direction(
                    DirectionKind::Dynamic("pp".into()),
                    Placement::Below,
                )],
                Vec::new(),
            ],
            [Vec::new(), Vec::new()],
        );

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        assert_eq!(system.staves.len(), 2, "premise: two staves");
        let (treble, bass) = (&system.staves[0], &system.staves[1]);
        let (pp_left, _, pp_right, pp_bottom) = direction_box(treble, &metrics);
        let whole_top = bare_ink(bass, &metrics).0;
        // Sideways, ink counts as far as twice the skyline's side padding away.
        let local_top = bare_ink_top_within(bass, &metrics, pp_left, pp_right, 1.0);
        assert!(
            local_top - whole_top > 1.0,
            "premise: the ink over the bass should be well above that under the \
             dynamic, whole-staff top {whole_top}, local top {local_top}"
        );
        let row_need = (pp_bottom - treble.top) + DYNAMIC_CLEARANCE;
        assert!(
            STAFF_SPAN + INK_CLEARANCE - (whole_top - bass.top) < row_need - 1e-3,
            "premise: the intrusion term should not bind"
        );

        let (row_top, _) = direction_ink(treble, &metrics);
        let treble_bottom = bare_ink_bottom_within(treble, &metrics, pp_left, pp_right, 1.0);
        assert!(
            row_top >= treble_bottom + DYNAMIC_CLEARANCE - 1e-3,
            "the dynamic should stand {DYNAMIC_CLEARANCE} clear of the staff above it, \
             row_top={row_top} treble_bottom={treble_bottom}"
        );
        let expected = row_need - (local_top - bass.top);
        assert!(
            (boundary_gap(&layout, 1) - expected).abs() < 1e-3,
            "the boundary should be set by the ink under the dynamic, expected \
             {expected}, got {}",
            boundary_gap(&layout, 1)
        );
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn a_row_over_high_ink_beneath_it_still_clears_it() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 2.0;
        let score = grand_staff_over_two_bars(
            [Pitch::new(Step::C, 0, 5), Pitch::new(Step::D, 0, 3)],
            [
                vec![direction(
                    DirectionKind::Dynamic("pp".into()),
                    Placement::Below,
                )],
                Vec::new(),
            ],
            [Vec::new(), Vec::new()],
        );

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        let (treble, bass) = (&system.staves[0], &system.staves[1]);
        let (pp_left, _, pp_right, pp_bottom) = direction_box(treble, &metrics);
        let local_top = bare_ink_top_within(bass, &metrics, pp_left, pp_right, 1.0);
        assert!(
            local_top < bass.top - 1.0,
            "premise: the note under the dynamic reaches above the bass staff"
        );
        assert!(
            pp_bottom + DYNAMIC_CLEARANCE <= local_top + 1e-3,
            "the dynamic should stand {DYNAMIC_CLEARANCE} clear of the ink below it, \
             pp_bottom={pp_bottom} local_top={local_top}"
        );
        assert!(
            boundary_gap(&layout, 1) > STAFF_SPAN + 2.0 + 1e-3,
            "the boundary should have opened past its nominal gap, got {}",
            boundary_gap(&layout, 1)
        );
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn rows_on_both_sides_that_share_no_column_do_not_stack() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 2.0;
        let d3 = Pitch::new(Step::D, 0, 3);
        let score = grand_staff_over_two_bars(
            [d3, d3],
            [
                vec![direction(words("dolce"), Placement::Below)],
                Vec::new(),
            ],
            [
                Vec::new(),
                vec![direction(
                    DirectionKind::Dynamic("p".into()),
                    Placement::Above,
                )],
            ],
        );

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        let (treble, bass) = (&system.staves[0], &system.staves[1]);
        let (words_top, words_bottom) = direction_ink(treble, &metrics);
        let (p_top, p_bottom) = direction_ink(bass, &metrics);
        let (words_left, _, words_right, _) = direction_box(treble, &metrics);
        let (p_left, _, p_right, _) = direction_box(bass, &metrics);
        let treble_bottom = bare_ink_bottom_within(treble, &metrics, words_left, words_right, 1.0);
        let bass_top = bare_ink_top_within(bass, &metrics, p_left, p_right, 1.0);
        assert!(
            words_top >= treble_bottom + DIRECTION_GAP - 1e-3,
            "the words should stand {DIRECTION_GAP} clear of their own staff, \
             words_top={words_top} treble_bottom={treble_bottom}"
        );
        assert!(
            p_bottom + DYNAMIC_CLEARANCE <= bass_top + 1e-3,
            "the dynamic should stand {DYNAMIC_CLEARANCE} clear of its own staff, \
             p_bottom={p_bottom} bass_top={bass_top}"
        );
        let between = p_top - words_bottom;
        assert!(
            between < DIRECTION_GAP - 0.5,
            "rows in different bars need not be {DIRECTION_GAP} apart, got {between}"
        );
        assert_needs_settled(&score, &options);
    }

    /// Bottom of `staff`'s ink (rows and barlines left out) within `reach` of
    /// page x `[left, right]`, its lines included.
    fn bare_ink_bottom_within(
        staff: &StaffLayout,
        metrics: &Metrics,
        left: f32,
        right: f32,
        reach: f32,
    ) -> f32 {
        staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(staff.marks.iter())
            .filter(|mark| {
                !matches!(
                    mark.role(),
                    MarkRole::Barline
                        | MarkRole::Direction
                        | MarkRole::Hairpin
                        | MarkRole::Pedal
                        | MarkRole::ChordSymbol
                )
            })
            .filter(|mark| {
                let rect = hit::bounds(mark, metrics);
                rect.right >= left - reach && rect.left <= right + reach
            })
            .map(|mark| mark_extent(mark, metrics).1)
            .fold(staff.top + STAFF_SPAN, f32::max)
    }

    /// A treble staff of two whole-note bars, A3 (two ledger lines below the
    /// staff) then C5 (inside it), with a quiet dynamic below the second.
    fn low_note_then_a_dynamic_below(bass: Option<[Pitch; 2]>) -> Score {
        let pitches = [Pitch::new(Step::A, 0, 3), Pitch::new(Step::C, 0, 5)];
        let rows = [
            Vec::new(),
            vec![direction(
                DirectionKind::Dynamic("p".into()),
                Placement::Below,
            )],
        ];
        let treble = two_bars_with_rows(Clef::TREBLE, pitches, rows);
        match bass {
            Some(bass) => grand_staff_score_of_bars(
                treble,
                two_bars_with_rows(Clef::BASS, bass, [Vec::new(), Vec::new()]),
            ),
            None => score_of(vec![part_of("P1", vec![treble])]),
        }
    }

    fn grand_staff_score_of_bars(treble: Vec<Measure>, bass: Vec<Measure>) -> Score {
        score_of(vec![part_of("P1", vec![treble, bass])])
    }

    #[test]
    fn a_row_in_a_gap_clears_its_own_staff_only_in_its_own_columns() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 2.0;
        let d3 = Pitch::new(Step::D, 0, 3);
        let score = low_note_then_a_dynamic_below(Some([d3, d3]));

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        assert_eq!(system.staves.len(), 2, "premise: two staves");
        let (treble, bass) = (&system.staves[0], &system.staves[1]);
        let (p_left, _, p_right, p_bottom) = direction_box(treble, &metrics);
        let whole_bottom = bare_ink(treble, &metrics).1;
        // Sideways, ink counts as far as twice the skyline's side padding away.
        let local_bottom = bare_ink_bottom_within(treble, &metrics, p_left, p_right, 1.0);
        assert!(
            whole_bottom - local_bottom > 1.0,
            "premise: the low note should reach well below the ink under the \
             dynamic, whole-staff bottom {whole_bottom}, local bottom {local_bottom}"
        );

        let (p_top, _) = direction_ink(treble, &metrics);
        assert!(
            (p_top - local_bottom - DYNAMIC_CLEARANCE).abs() < 1e-3,
            "the dynamic should stand {DYNAMIC_CLEARANCE} from the ink under it, not \
             from the low note elsewhere, p_top={p_top} local_bottom={local_bottom} \
             whole_bottom={whole_bottom}"
        );
        let bass_top = bare_ink_top_within(bass, &metrics, p_left, p_right, 1.0);
        assert!(
            p_bottom + DYNAMIC_CLEARANCE <= bass_top + 1e-3,
            "the dynamic should stand {DYNAMIC_CLEARANCE} clear of the staff below, \
             p_bottom={p_bottom} bass_top={bass_top}"
        );
    }

    #[test]
    fn a_row_needs_room_only_beside_its_own_columns() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 2.0;
        let d3 = Pitch::new(Step::D, 0, 3);
        let score = low_note_then_a_dynamic_below(Some([d3, d3]));

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        assert_eq!(system.staves.len(), 2, "premise: two staves");
        let (treble, bass) = (&system.staves[0], &system.staves[1]);
        let (p_left, _, p_right, p_bottom) = direction_box(treble, &metrics);
        let whole_bottom = bare_ink(treble, &metrics).1;
        let local_bottom = bare_ink_bottom_within(treble, &metrics, p_left, p_right, 1.0);
        assert!(
            whole_bottom - local_bottom > 1.0,
            "premise: the low note should reach well below the ink under the \
             dynamic, whole-staff bottom {whole_bottom}, local bottom {local_bottom}"
        );
        let local_top = bare_ink_top_within(bass, &metrics, p_left, p_right, 1.0);
        let expected = (p_bottom - treble.top) + DYNAMIC_CLEARANCE - (local_top - bass.top);
        let bass_high = bare_ink(bass, &metrics).0 - bass.top;
        assert!(
            (whole_bottom - treble.top) + INK_CLEARANCE < expected - 1e-3
                && STAFF_SPAN + INK_CLEARANCE - bass_high < expected - 1e-3,
            "premise: the intrusion term should not bind, expected {expected}"
        );

        let (p_top, _) = direction_ink(treble, &metrics);
        assert!(
            (p_top - local_bottom - DYNAMIC_CLEARANCE).abs() < 1e-3,
            "the dynamic should stand uncentred {DYNAMIC_CLEARANCE} from the ink under \
             it, p_top={p_top} local_bottom={local_bottom}"
        );
        assert!(
            (boundary_gap(&layout, 1) - expected).abs() < 1e-3,
            "the boundary should be set by the ink beside the dynamic only, \
             expected {expected}, got {}",
            boundary_gap(&layout, 1)
        );
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn stacked_rows_read_their_own_columns() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 2.0;
        let none = || Vec::new();
        // A low treble note and a bass note far above its staff, both in bar 1,
        // away from the two rows in bar 2.
        let treble = two_bars_with_rows(
            Clef::TREBLE,
            [Pitch::new(Step::A, 0, 3), Pitch::new(Step::C, 0, 5)],
            [
                none(),
                vec![direction(
                    DirectionKind::Dynamic("p".into()),
                    Placement::Below,
                )],
            ],
        );
        let bass = two_bars_with_rows(
            Clef::BASS,
            [Pitch::new(Step::G, 0, 4), Pitch::new(Step::D, 0, 3)],
            [
                none(),
                vec![direction(
                    DirectionKind::Dynamic("f".into()),
                    Placement::Above,
                )],
            ],
        );
        let score = grand_staff_score_of_bars(treble, bass);

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        assert_eq!(system.staves.len(), 2, "premise: two staves");
        let (treble, bass) = (&system.staves[0], &system.staves[1]);
        let (p_left, _, p_right, _) = direction_box(treble, &metrics);
        let (f_left, _, f_right, _) = direction_box(bass, &metrics);
        let treble_bottom = bare_ink_bottom_within(treble, &metrics, p_left, p_right, 1.0);
        let bass_top = bare_ink_top_within(bass, &metrics, f_left, f_right, 1.0);
        assert!(
            bare_ink(treble, &metrics).1 - treble_bottom > 1.0
                && bass_top - bare_ink(bass, &metrics).0 > 1.0,
            "premise: both staves have ink away from the rows that reaches further \
             than the ink beside them"
        );

        let (p_top, p_bottom) = direction_ink(treble, &metrics);
        let (f_top, f_bottom) = direction_ink(bass, &metrics);
        assert!(
            (p_top - treble_bottom - DYNAMIC_CLEARANCE).abs() < 1e-3,
            "the lower dynamic should be uncentred, p_top={p_top} \
             treble_bottom={treble_bottom}"
        );
        assert!(
            (bass_top - f_bottom - DYNAMIC_CLEARANCE).abs() < 1e-3,
            "the upper dynamic should be uncentred, f_bottom={f_bottom} bass_top={bass_top}"
        );
        // Both rows share a column, so the gap is the stacked term: the rows
        // stand exactly `DYNAMIC_CLEARANCE` apart, not further by the ink elsewhere.
        assert!(
            (f_top - p_bottom - DYNAMIC_CLEARANCE).abs() < 1e-3,
            "the rows should stand {DYNAMIC_CLEARANCE} apart, got {}",
            f_top - p_bottom
        );
        assert_needs_settled(&score, &options);
    }

    /// Top and bottom of the dynamics on `staff` (`dynamics`) or of its
    /// lines of words, which end at their baseline as in [`direction_ink`].
    fn kind_ink(staff: &StaffLayout, metrics: &Metrics, dynamics: bool) -> (f32, f32) {
        staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(staff.marks.iter())
            .filter(|mark| mark.role() == MarkRole::Direction)
            .filter_map(|mark| match &mark.kind {
                MarkKind::Text(text) if !dynamics => {
                    Some((text.position.y - text.size, text.position.y))
                }
                MarkKind::Glyph(_) if dynamics => Some(mark_extent(mark, metrics)),
                _ => None,
            })
            .fold((f32::MAX, f32::MIN), |(top, bottom), (above, below)| {
                (top.min(above), bottom.max(below))
            })
    }

    /// A treble C4 over a bass `bass_pitch`, with `rows` below the treble's
    /// note: the shape every test of a row in a gap below needs.
    fn rows_below_a_treble_over(bass_pitch: Pitch, rows: Vec<DirectionKind>) -> Score {
        grand_staff_with_rows(
            bass_pitch,
            rows.into_iter()
                .map(|kind| direction(kind, Placement::Below))
                .collect(),
            Vec::new(),
        )
    }

    #[test]
    fn a_dynamic_stands_its_clearance_from_the_ink_beside_it_on_both_sides() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 2.0;
        // A ledgered bass note, so the gap has to open for the row.
        let score = rows_below_a_treble_over(
            Pitch::new(Step::C, 0, 5),
            vec![DirectionKind::Dynamic("p".into())],
        );

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let (treble, bass) = {
            let staves = &layout.pages[0].systems[0].staves;
            (&staves[0], &staves[1])
        };
        let (left, _, right, _) = direction_box(treble, &metrics);
        let own_bottom = bare_ink_bottom_within(treble, &metrics, left, right, 1.0);
        let far_top = bare_ink_top_within(bass, &metrics, left, right, 1.0);
        let (top, bottom) = kind_ink(treble, &metrics, true);
        assert!(
            (top - own_bottom - DYNAMIC_CLEARANCE).abs() < 1e-3,
            "the dynamic should stand {DYNAMIC_CLEARANCE} from the ink above it, \
             got {}",
            top - own_bottom
        );
        assert!(
            (far_top - bottom - DYNAMIC_CLEARANCE).abs() < 1e-3,
            "the dynamic should stand {DYNAMIC_CLEARANCE} from the ink below it, \
             got {}",
            far_top - bottom
        );
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn a_hairpin_stands_its_clearance_from_the_ink_beside_it() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 2.0;
        let score = rows_below_a_treble_over(
            Pitch::new(Step::C, 0, 5),
            vec![
                DirectionKind::HairpinStart {
                    number: 1,
                    shape: Hairpin::Crescendo,
                },
                DirectionKind::HairpinStop { number: 1 },
            ],
        );

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let (treble, bass) = {
            let staves = &layout.pages[0].systems[0].staves;
            (&staves[0], &staves[1])
        };
        let hairpins: Vec<&Mark> = treble
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(treble.marks.iter())
            .filter(|mark| mark.role() == MarkRole::Hairpin)
            .collect();
        assert!(!hairpins.is_empty(), "premise: a hairpin is drawn");
        let (left, right) = hairpins.iter().fold((f32::MAX, f32::MIN), |(l, r), mark| {
            let rect = hit::bounds(mark, &metrics);
            (l.min(rect.left), r.max(rect.right))
        });
        let own_bottom = bare_ink_bottom_within(treble, &metrics, left, right, 1.0);
        let far_top = bare_ink_top_within(bass, &metrics, left, right, 1.0);
        let (top, bottom) = hairpins
            .iter()
            .map(|mark| mark_extent(mark, &metrics))
            .fold((f32::MAX, f32::MIN), |(t, b), (above, below)| {
                (t.min(above), b.max(below))
            });
        // The strokes' own half thickness counts as the wedge's ink.
        let expected = HAIRPIN_CLEARANCE;
        assert!(
            (top - own_bottom - expected).abs() < 1e-3,
            "the hairpin should stand {expected} from the ink above it, got {}",
            top - own_bottom
        );
        assert!(
            (far_top - bottom - expected).abs() < 1e-3,
            "the hairpin should stand {expected} from the ink below it, got {}",
            far_top - bottom
        );
        assert_needs_settled(&score, &options);
    }

    /// Two notes of `value` filling a measure of `time`, the first carrying
    /// `first` and the second `second`.
    fn two_notes_with(
        time: TimeSignature,
        value: NoteValue,
        first: Vec<Direction>,
        second: Vec<Direction>,
    ) -> Score {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(time);
        measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        for directions in [first, second] {
            let mut chord = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(value));
            chord.directions = directions;
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        score_of(vec![part_of("P1", vec![vec![measure]])])
    }

    /// Two quarters in 2/4, the first carrying `first` and the second `second`.
    fn two_quarters_with(first: Vec<Direction>, second: Vec<Direction>) -> Score {
        two_notes_with(TimeSignature::new(2, 4), NoteValue::Quarter, first, second)
    }

    /// The x of the heads of the first staff's notes, left to right.
    fn head_xs(layout: &Layout) -> Vec<f32> {
        let (_, marks) = first_staff_marks(layout);
        let mut xs: Vec<f32> = marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Notehead => {
                    Some(glyph.position.x)
                }
                _ => None,
            })
            .collect();
        xs.sort_by(f32::total_cmp);
        xs
    }

    /// The x of the point and of the open end of the first staff's wedge.
    fn wedge_ends(layout: &Layout) -> (f32, f32) {
        let (_, marks) = first_staff_marks(layout);
        let lines: Vec<&LineMark> = marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Line(line) if line.role == MarkRole::Hairpin => Some(line),
                _ => None,
            })
            .collect();
        assert_eq!(lines.len(), 2, "premise: one wedge is drawn");
        (lines[0].from.x, lines[0].to.x)
    }

    #[test]
    fn a_hairpin_between_notes_has_no_end_gap() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let score = two_quarters_with(
            vec![direction(
                DirectionKind::HairpinStart {
                    number: 1,
                    shape: Hairpin::Crescendo,
                },
                Placement::Below,
            )],
            vec![direction(
                DirectionKind::HairpinStop { number: 1 },
                Placement::Below,
            )],
        );
        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let heads = head_xs(&layout);
        let (point, open) = wedge_ends(&layout);
        assert!(
            (point - heads[0]).abs() < 1e-4,
            "the point should stand at the first note, point={point} note={}",
            heads[0]
        );
        assert!(
            (open - heads[1]).abs() < 1e-4,
            "the open end should stand at the second note, open={open} note={}",
            heads[1]
        );
    }

    #[test]
    fn a_hairpin_keeps_clear_of_its_dynamics() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let score = two_quarters_with(
            vec![
                direction(DirectionKind::Dynamic("p".into()), Placement::Below),
                direction(
                    DirectionKind::HairpinStart {
                        number: 1,
                        shape: Hairpin::Crescendo,
                    },
                    Placement::Below,
                ),
            ],
            vec![
                direction(DirectionKind::Dynamic("f".into()), Placement::Below),
                direction(DirectionKind::HairpinStop { number: 1 }, Placement::Below),
            ],
        );
        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let (_, marks) = first_staff_marks(&layout);
        let mut boxes: Vec<Rect> = marks
            .iter()
            .filter(|mark| mark.role() == MarkRole::Direction)
            .map(|mark| hit::bounds(mark, &metrics))
            .collect();
        boxes.sort_by(|a, b| a.left.total_cmp(&b.left));
        assert_eq!(boxes.len(), 2, "premise: the two dynamics are drawn");
        let (point, open) = wedge_ends(&layout);
        assert!(
            (point - (boxes[0].right + HAIRPIN_GAP)).abs() < 1e-4,
            "the wedge should start {HAIRPIN_GAP} after the p, point={point} p_right={}",
            boxes[0].right
        );
        assert!(
            (open - (boxes[1].left - HAIRPIN_GAP)).abs() < 1e-4,
            "the wedge should stop {HAIRPIN_GAP} before the f, open={open} f_left={}",
            boxes[1].left
        );
    }

    /// A dynamic of the first event at moment `moment`, drawn in `drawn`.
    fn dynamic_box(moment: f32, drawn: Rect) -> DynamicBox {
        DynamicBox {
            id: Id::UNASSIGNED,
            below: true,
            x: moment,
            moment,
            drawn,
        }
    }

    #[test]
    fn a_stop_keeps_clear_of_a_dynamic_that_overhangs_it() {
        // The next event's dynamic starts left of the barline the stop is
        // placed at.
        let next = dynamic_box(10.0, Rect::new(9.5, 1.0, 12.0, 3.0));
        let stop = trim_to_dynamics(&[next], true, (1.5, 2.5), 10.0, 10.0, false);
        assert!((stop - (9.5 - HAIRPIN_GAP)).abs() < 1e-4, "stop={stop}");
        // A dynamic clear of the stop leaves it alone.
        let far = dynamic_box(10.0, Rect::new(11.0, 1.0, 13.0, 3.0));
        assert_eq!(
            trim_to_dynamics(&[far], true, (1.5, 2.5), 10.0, 10.0, false),
            10.0
        );
        // One at an earlier moment is on the stop's inner side.
        let before = dynamic_box(5.0, Rect::new(9.5, 1.0, 12.0, 3.0));
        assert_eq!(
            trim_to_dynamics(&[before], true, (1.5, 2.5), 10.0, 10.0, false),
            10.0
        );
    }

    #[test]
    fn a_start_keeps_clear_of_a_dynamic_that_overhangs_it() {
        let previous = dynamic_box(2.0, Rect::new(1.0, 1.0, 5.5, 3.0));
        let start = trim_to_dynamics(&[previous], true, (1.5, 2.5), 5.0, 5.0, true);
        assert!((start - (5.5 + HAIRPIN_GAP)).abs() < 1e-4, "start={start}");
        // One at a later moment is on the start's inner side.
        let after = dynamic_box(8.0, Rect::new(4.0, 1.0, 9.0, 3.0));
        assert_eq!(
            trim_to_dynamics(&[after], true, (1.5, 2.5), 5.0, 5.0, true),
            5.0
        );
    }

    #[test]
    fn a_lifted_dynamic_does_not_trim_a_hairpin_end() {
        let lifted = dynamic_box(10.0, Rect::new(9.5, 4.0, 12.0, 6.0));
        assert_eq!(
            trim_to_dynamics(&[lifted], true, (1.5, 2.5), 10.0, 10.0, false),
            10.0
        );
        let other_side = DynamicBox {
            below: false,
            ..dynamic_box(10.0, Rect::new(9.5, 1.0, 12.0, 3.0))
        };
        assert_eq!(
            trim_to_dynamics(&[other_side], true, (1.5, 2.5), 10.0, 10.0, false),
            10.0
        );
    }

    /// `kind` written `offset` whole notes from its event, `shift` tenths of a
    /// staff space to the right of that moment.
    fn written_at(kind: DirectionKind, offset: Beats, shift: i32) -> Direction {
        Direction {
            offset,
            shift,
            ..direction(kind, Placement::Below)
        }
    }

    fn crescendo_start() -> DirectionKind {
        DirectionKind::HairpinStart {
            number: 1,
            shape: Hairpin::Crescendo,
        }
    }

    #[test]
    fn a_hairpin_starts_at_its_written_moment() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let score = two_notes_with(
            TimeSignature::new(4, 4),
            NoteValue::Half,
            vec![written_at(crescendo_start(), Beats::new(1, 8), 0)],
            vec![direction(
                DirectionKind::HairpinStop { number: 1 },
                Placement::Below,
            )],
        );
        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let heads = head_xs(&layout);
        // A quarter of the way from the first half note to the second.
        let expected = heads[0] + (heads[1] - heads[0]) * 0.25;
        let (point, open) = wedge_ends(&layout);
        assert!(
            (point - expected).abs() < 1e-3,
            "the point should stand at the written moment, point={point} expected={expected}"
        );
        assert!(
            (open - heads[1]).abs() < 1e-3,
            "the open end should stand at the second note, open={open} note={}",
            heads[1]
        );
    }

    #[test]
    fn a_direction_on_an_event_without_a_column_is_not_shifted_by_the_gap_to_content_start() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
        measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        for index in 0..4 {
            let mut chord =
                Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
            if index == 1 {
                // Hidden and asking for no column, so it starts where none
                // does and is placed from the content start.
                chord.notes[0].visible = false;
                chord.spaced_when_hidden = false;
                chord.directions = vec![written_at(crescendo_start(), Beats::new(1, 4), 0)];
            }
            if index == 3 {
                chord.directions = vec![direction(
                    DirectionKind::HairpinStop { number: 1 },
                    Placement::Below,
                )];
            }
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        let score = score_of(vec![part_of("P1", vec![vec![measure]])]);
        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let heads = head_xs(&layout);
        assert_eq!(heads.len(), 3, "premise: the hidden note draws no head");
        let (point, _) = wedge_ends(&layout);
        assert!(
            (point - heads[1]).abs() < 1e-3,
            "the point should stand at the third note it is written at, point={point} note={}",
            heads[1]
        );
    }

    #[test]
    fn words_under_a_hairpin_stand_beyond_it() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let score = two_notes_with(
            TimeSignature::new(4, 4),
            NoteValue::Half,
            vec![
                direction(
                    DirectionKind::HairpinStart {
                        number: 1,
                        shape: Hairpin::Diminuendo,
                    },
                    Placement::Below,
                ),
                written_at(
                    DirectionKind::Words {
                        text: "espressivo".into(),
                        italic: true,
                        bold: false,
                    },
                    Beats::new(1, 8),
                    0,
                ),
            ],
            vec![direction(
                DirectionKind::HairpinStop { number: 1 },
                Placement::Below,
            )],
        );
        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let (_, marks) = first_staff_marks(&layout);
        let words_top = marks
            .iter()
            .filter(|mark| mark.role() == MarkRole::Direction)
            .map(|mark| hit::bounds(mark, &metrics).top)
            .fold(f32::MAX, f32::min);
        let wedge_bottom = marks
            .iter()
            .filter(|mark| mark.role() == MarkRole::Hairpin)
            .map(|mark| mark_extent(mark, &metrics).1)
            .fold(f32::MIN, f32::max);
        assert!(
            words_top >= wedge_bottom + TIER_GAP - 1e-3,
            "the words stand beyond the wedge: top={words_top} wedge_bottom={wedge_bottom}"
        );
    }

    /// The left ink edge of the closing barline of the first staff's only
    /// measure.
    fn closing_barline_left(layout: &Layout, metrics: &Metrics) -> f32 {
        let (_, marks) = first_staff_marks(layout);
        let first_head = head_xs(layout)[0];
        marks
            .iter()
            .filter(|mark| mark.role() == MarkRole::Barline)
            .map(|mark| hit::bounds(mark, metrics).left)
            .filter(|&left| left > first_head)
            .fold(f32::MAX, f32::min)
    }

    #[test]
    fn a_hairpin_closing_before_the_barline_follows_the_bar_end_rule() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut measure = measure_with_chord(
            Clef::TREBLE,
            TimeSignature::new(4, 4),
            Pitch::new(Step::C, 0, 5),
            NoteValue::Whole,
            vec![
                direction(
                    DirectionKind::HairpinStart {
                        number: 1,
                        shape: Hairpin::Diminuendo,
                    },
                    Placement::Below,
                ),
                written_at(
                    DirectionKind::HairpinStop { number: 1 },
                    Beats::new(63, 64),
                    0,
                ),
            ],
        );
        measure.right_barline = Barline::Final;
        let score = score_of(vec![part_of("P1", vec![vec![measure]])]);
        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let note = head_xs(&layout)[0];
        let barline = closing_barline_left(&layout, &metrics);
        // From the note's column towards the barline's ink, 63/64 of the way.
        let expected = note + (barline - note) * (63.0 / 64.0);
        let (point, open) = wedge_ends(&layout);
        assert!(
            (point - expected).abs() < 1e-3,
            "the point should stand 63/64 of the way to the barline, point={point} \
             expected={expected}"
        );
        assert!(
            (barline - point).abs() > 1e-2,
            "the stop is before the note's end, point={point} barline={barline}"
        );
        assert!(
            (open - note).abs() < 1e-3,
            "the open end should stand at the note, open={open} note={note}"
        );
    }

    #[test]
    fn a_shifted_hairpin_moves_by_its_shift() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let engraved = |shift: i32| {
            let score = two_quarters_with(
                vec![written_at(crescendo_start(), Beats::from_integer(0), shift)],
                vec![direction(
                    DirectionKind::HairpinStop { number: 1 },
                    Placement::Below,
                )],
            );
            let layout = engrave(
                &score,
                &font,
                &otofu_font::NominalText,
                &EngraveOptions::default(),
            );
            let (_, marks) = first_staff_marks(&layout);
            marks
                .iter()
                .filter_map(|mark| match &mark.kind {
                    MarkKind::Line(line) if line.role == MarkRole::Hairpin => {
                        Some((line.from.x, line.to.x))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let (plain, shifted) = (engraved(0), engraved(10));
        assert_eq!(plain.len(), 2, "premise: one wedge is drawn");
        assert_eq!(shifted.len(), 2, "premise: one wedge is drawn");
        for (plain, shifted) in plain.iter().zip(&shifted) {
            assert!(
                (shifted.0 - plain.0 - 1.0).abs() < 1e-4,
                "the start should move right by one space: {plain:?} -> {shifted:?}"
            );
            assert!(
                (shifted.1 - plain.1).abs() < 1e-4,
                "the other end should stay: {plain:?} -> {shifted:?}"
            );
        }
    }

    #[test]
    fn a_hairpin_from_a_dynamic_starts_after_its_letters() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let engraved = |offset: Beats| {
            let score = two_quarters_with(
                vec![
                    direction(DirectionKind::Dynamic("p".into()), Placement::Below),
                    written_at(crescendo_start(), offset, 0),
                ],
                vec![direction(
                    DirectionKind::HairpinStop { number: 1 },
                    Placement::Below,
                )],
            );
            let layout = engrave(
                &score,
                &font,
                &otofu_font::NominalText,
                &EngraveOptions::default(),
            );
            let (_, marks) = first_staff_marks(&layout);
            let letters = marks
                .iter()
                .filter(|mark| mark.role() == MarkRole::Direction)
                .map(|mark| hit::bounds(mark, &metrics).right)
                .fold(f32::MIN, f32::max);
            let heads = head_xs(&layout);
            (wedge_ends(&layout).0, letters, heads)
        };

        let (point, letters, _) = engraved(Beats::from_integer(0));
        assert!(
            (point - (letters + HAIRPIN_GAP)).abs() < 1e-4,
            "at the note the wedge starts after the p, point={point} p_right={letters}"
        );

        let (point, letters, heads) = engraved(Beats::new(3, 16));
        let moment = heads[0] + (heads[1] - heads[0]) * 0.75;
        assert!(
            moment > letters + HAIRPIN_GAP,
            "premise: the moment is past the letters, moment={moment} p_right={letters}"
        );
        assert!(
            (point - moment).abs() < 1e-3,
            "past the letters the wedge starts at its own moment, point={point} \
             moment={moment}"
        );
    }

    #[test]
    fn a_hairpin_inside_one_note_after_its_dynamic_is_drawn() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let measure = measure_with_chord(
            Clef::TREBLE,
            TimeSignature::new(4, 4),
            Pitch::new(Step::C, 0, 5),
            NoteValue::Whole,
            vec![
                direction(DirectionKind::Dynamic("sfp".into()), Placement::Below),
                written_at(
                    DirectionKind::HairpinStart {
                        number: 1,
                        shape: Hairpin::Diminuendo,
                    },
                    Beats::new(1, 8),
                    0,
                ),
                written_at(
                    DirectionKind::HairpinStop { number: 1 },
                    Beats::new(7, 8),
                    0,
                ),
            ],
        );
        let score = score_of(vec![part_of("P1", vec![vec![measure]])]);
        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let note = head_xs(&layout)[0];
        let barline = closing_barline_left(&layout, &metrics);
        let (_, marks) = first_staff_marks(&layout);
        let letters = marks
            .iter()
            .filter(|mark| mark.role() == MarkRole::Direction)
            .map(|mark| hit::bounds(mark, &metrics).right)
            .fold(f32::MIN, f32::max);
        let at = |fraction: f32| note + (barline - note) * fraction;
        // Both moments are past the note's only column, so both follow the
        // bar-end rule.
        let (point, open) = wedge_ends(&layout);
        assert!(
            (point - at(7.0 / 8.0)).abs() < 1e-3,
            "the point should stand at its moment, point={point} expected={}",
            at(7.0 / 8.0)
        );
        let expected = at(1.0 / 8.0).max(letters + HAIRPIN_GAP);
        assert!(
            (open - expected).abs() < 1e-3,
            "the open end should start at its moment or after the letters, \
             open={open} expected={expected}"
        );
    }

    #[test]
    fn a_pedal_goes_down_at_its_written_moment() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let score = two_quarters_with(
            vec![written_at(
                DirectionKind::PedalDown { line: true },
                Beats::new(1, 8),
                0,
            )],
            vec![direction(DirectionKind::PedalUp, Placement::Below)],
        );
        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let heads = head_xs(&layout);
        let (_, marks) = first_staff_marks(&layout);
        let left = marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Line(line) if line.role == MarkRole::Pedal => Some(line.from.x),
                _ => None,
            })
            .fold(f32::MAX, f32::min);
        let expected = heads[0] + (heads[1] - heads[0]) * 0.5;
        assert!(
            (left - expected).abs() < 1e-3,
            "the pedal should go down half way between the notes, left={left} \
             expected={expected}"
        );
    }

    #[test]
    fn a_line_of_words_keeps_its_gap_from_the_ink_beside_it() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 2.0;
        let score = rows_below_a_treble_over(Pitch::new(Step::C, 0, 5), vec![words("dolce")]);

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let (treble, bass) = {
            let staves = &layout.pages[0].systems[0].staves;
            (&staves[0], &staves[1])
        };
        let (left, _, right, _) = direction_box(treble, &metrics);
        let own_bottom = bare_ink_bottom_within(treble, &metrics, left, right, 1.0);
        let far_top = bare_ink_top_within(bass, &metrics, left, right, 1.0);
        let (top, baseline) = kind_ink(treble, &metrics, false);
        assert!(
            (top - own_bottom - DIRECTION_GAP).abs() < 1e-3,
            "the words should stand {DIRECTION_GAP} from the ink above them, got {}",
            top - own_bottom
        );
        assert!(
            (far_top - baseline - DIRECTION_GAP).abs() < 1e-3,
            "the words' baseline should stand {DIRECTION_GAP} from the ink below, got {}",
            far_top - baseline
        );
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn a_row_of_a_dynamic_and_words_clears_each_item_by_its_own_gap() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 2.0;
        // On two notes, so that they share the row instead of standing on
        // tiers.
        let half = TimeSignature::new(2, 4);
        let mut treble = measure_with_chord(
            Clef::TREBLE,
            half.clone(),
            Pitch::new(Step::C, 0, 4),
            NoteValue::Quarter,
            vec![direction(
                DirectionKind::Dynamic("p".into()),
                Placement::Below,
            )],
        );
        let mut second =
            Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
        second.directions = vec![direction(words("dolce"), Placement::Below)];
        treble.voices[0].events.push(Event::Chord(second));
        let bass = measure_with_chord(
            Clef::BASS,
            half,
            Pitch::new(Step::C, 0, 5),
            NoteValue::Half,
            Vec::new(),
        );
        let score = grand_staff_score(treble, bass);

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let (treble, bass) = {
            let staves = &layout.pages[0].systems[0].staves;
            (&staves[0], &staves[1])
        };
        let (left, _, right, _) = direction_box(treble, &metrics);
        let own_bottom = bare_ink_bottom_within(treble, &metrics, left, right, 1.0);
        let far_top = bare_ink_top_within(bass, &metrics, left, right, 1.0);
        let (p_top, p_bottom) = kind_ink(treble, &metrics, true);
        let (words_top, baseline) = kind_ink(treble, &metrics, false);
        assert!(
            (p_top - baseline).abs() > 0.1 && p_bottom > baseline + 0.1,
            "premise: the dynamic hangs below the words' baseline"
        );

        // Toward the staff: nothing closer than its own clearance, and the
        // words, which reach further from the baseline, bind.
        let own_slack = [
            p_top - own_bottom - DYNAMIC_CLEARANCE,
            words_top - own_bottom - DIRECTION_GAP,
        ];
        assert!(
            own_slack.iter().all(|slack| *slack >= -1e-3),
            "an item stands too close to the staff above, slack {own_slack:?}"
        );
        assert!(
            own_slack.iter().copied().fold(f32::MAX, f32::min).abs() < 1e-3,
            "the row should start where its binding item just clears, slack {own_slack:?}"
        );
        // Away from it, the dynamic hangs lower than the baseline and binds
        // at its own, smaller clearance.
        let far_slack = [
            far_top - p_bottom - DYNAMIC_CLEARANCE,
            far_top - baseline - DIRECTION_GAP,
        ];
        assert!(
            far_slack.iter().all(|slack| *slack >= -1e-3),
            "an item stands too close to the staff below, slack {far_slack:?}"
        );
        assert!(
            far_slack.iter().copied().fold(f32::MAX, f32::min).abs() < 1e-3,
            "the gap should open only as far as the binding item needs, \
             slack {far_slack:?}"
        );
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn a_row_of_dynamics_and_a_row_of_words_stack_by_the_larger_clearance() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 2.0;
        let d3 = Pitch::new(Step::D, 0, 3);
        // Dynamics on both sides of the gap stand 0.9 apart; a dynamic below
        // the upper staff over words above the lower one stands 1.2 from them.
        let upper_dynamic_lower_words = grand_staff_with_rows(
            d3,
            vec![direction(
                DirectionKind::Dynamic("p".into()),
                Placement::Below,
            )],
            vec![direction(words("dolce"), Placement::Above)],
        );
        let both_dynamics = grand_staff_with_rows(
            d3,
            vec![direction(
                DirectionKind::Dynamic("p".into()),
                Placement::Below,
            )],
            vec![direction(
                DirectionKind::Dynamic("f".into()),
                Placement::Above,
            )],
        );
        for (score, upper_dynamics, lower_dynamics, expected) in [
            (&both_dynamics, true, true, DYNAMIC_CLEARANCE),
            (&upper_dynamic_lower_words, true, false, DIRECTION_GAP),
        ] {
            let layout = engrave(score, &font, &otofu_font::NominalText, &options);
            let staves = &layout.pages[0].systems[0].staves;
            let upper = kind_ink(&staves[0], &metrics, upper_dynamics);
            let lower = kind_ink(&staves[1], &metrics, lower_dynamics);
            let between = lower.0 - upper.1;
            assert!(
                (expected - 1e-3..=expected + 0.05).contains(&between),
                "the rows should stand {expected} apart, got {between}"
            );
            assert_needs_settled(score, &options);
        }
    }

    #[test]
    fn a_row_under_the_last_staff_keeps_its_whole_staff_place() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let options = EngraveOptions::default();
        let score = low_note_then_a_dynamic_below(None);

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let staff = &layout.pages[0].systems[0].staves[0];
        let (p_left, _, p_right, _) = direction_box(staff, &metrics);
        let whole_bottom = bare_ink(staff, &metrics).1;
        let local_bottom = bare_ink_bottom_within(staff, &metrics, p_left, p_right, 1.0);
        assert!(
            whole_bottom - local_bottom > 1.0,
            "premise: the low note should reach well below the ink under the \
             dynamic, whole-staff bottom {whole_bottom}, local bottom {local_bottom}"
        );
        let (p_top, _) = direction_ink(staff, &metrics);
        assert!(
            (p_top - whole_bottom - DYNAMIC_CLEARANCE).abs() < 1e-3,
            "a row below the last staff stands clear of the whole staff, \
             p_top={p_top} whole_bottom={whole_bottom}"
        );
    }

    #[test]
    fn a_row_under_a_sung_staff_stays_below_its_verses() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let options = EngraveOptions::default();
        let g4 = Pitch::new(Step::G, 0, 4);
        let mut score = score_of(vec![
            part_of("P1", vec![two_bars_of_whole_notes([g4, g4], [1, 0])]),
            part_of("P2", vec![two_bars_of_whole_notes([g4, g4], [0, 0])]),
        ]);
        // The verse is in bar 1; the words are set below the staff in bar 2.
        let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[1].voices[0].events[0]
        else {
            unreachable!("bar 2 holds a chord");
        };
        chord
            .directions
            .push(direction(words("dolce"), Placement::Below));

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let staff = &layout.pages[0].systems[0].staves[0];
        let verse_bottom = staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(staff.marks.iter())
            .filter(|mark| mark.role() == MarkRole::Lyric)
            .map(|mark| mark_extent(mark, &metrics).1)
            .fold(f32::MIN, f32::max);
        assert!(verse_bottom > f32::MIN, "premise: the staff sings");
        let (words_top, _) = direction_ink(staff, &metrics);
        assert!(
            words_top >= verse_bottom + DIRECTION_GAP - 1e-3,
            "the words should stand clear of the verse, words_top={words_top} \
             verse_bottom={verse_bottom}"
        );
    }

    /// Three bars of whole notes on one staff, each with its directions.
    fn three_bars_with_rows(
        clef: Clef,
        pitches: [Pitch; 3],
        rows: [Vec<Direction>; 3],
    ) -> Vec<Measure> {
        let mut measures = Vec::new();
        for (index, (pitch, directions)) in pitches.into_iter().zip(rows).enumerate() {
            let mut measure = measure_with_chord(
                clef,
                TimeSignature::new(4, 4),
                pitch,
                NoteValue::Whole,
                directions,
            );
            measure.number = index as u32 + 1;
            measure.right_barline = if index == 2 {
                Barline::Final
            } else {
                Barline::Regular
            };
            if index > 0 {
                measure.attributes = Default::default();
            }
            measures.push(measure);
        }
        measures
    }

    /// A grand staff, preceded by a staff of its own when `part_above`, whose
    /// bass C4 in bar 1 is slurred to the treble C7 in bar 3. The slur leaves
    /// the bass staff, where it is stored, and arches over the treble staff
    /// through bar 2, which holds `words` above the treble.
    fn bass_slurred_up_to_the_treble(part_above: bool) -> Score {
        let [g4, c5, c7, c4] = [
            Pitch::new(Step::G, 0, 4),
            Pitch::new(Step::C, 0, 5),
            Pitch::new(Step::C, 0, 7),
            Pitch::new(Step::C, 0, 4),
        ];
        let none = || Vec::new();
        let treble = three_bars_with_rows(
            Clef::TREBLE,
            [c5, g4, c7],
            [
                none(),
                vec![direction(words("ritard."), Placement::Above)],
                none(),
            ],
        );
        let bass = three_bars_with_rows(Clef::BASS, [c4, c4, c4], [none(), none(), none()]);
        let mut parts = Vec::new();
        if part_above {
            parts.push(part_of(
                "P0",
                vec![three_bars_with_rows(
                    Clef::TREBLE,
                    [c5, c5, c5],
                    [none(), none(), none()],
                )],
            ));
        }
        parts.push(part_of("P1", vec![treble, bass]));
        let mut score = score_of(parts);
        let piano = score.parts.len() - 1;
        let first_chord = |staff: usize, bar: usize| match &score.parts[piano].staves[staff]
            .measures[bar]
            .voices[0]
            .events[0]
        {
            Event::Chord(chord) => chord.id,
            Event::Rest(_) => unreachable!("the bar holds a chord"),
        };
        let (from, to) = (first_chord(1, 0), first_chord(0, 2));
        score.parts[piano]
            .spanners
            .push(Spanner::new(SpannerKind::Slur, from, to));
        score.assign_ids();
        score
    }

    #[test]
    fn a_row_clears_a_curve_stored_on_another_staff_that_arches_over_its_staff() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let options = EngraveOptions::default();
        // The row above the treble is an outer row without the first part and
        // sits in a gap with it.
        for part_above in [false, true] {
            let score = bass_slurred_up_to_the_treble(part_above);
            let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
            let system = &layout.pages[0].systems[0];
            let treble = part_above as usize;
            let bass = treble + 1;
            assert_eq!(system.staves.len(), bass + 1, "premise: the staves");
            let slur = system.staves[bass]
                .measures
                .iter()
                .flat_map(|measure| &measure.marks)
                .chain(system.staves[bass].marks.iter())
                .find(|mark| mark.role() == MarkRole::Slur)
                .expect("the slur is stored on the bass staff");
            let columns = columns_to(system.right);
            let curve = marks_skyline([slur], &metrics, columns, TextDepth::Descent);
            let (row_left, _, row_right, _) = direction_box(&system.staves[treble], &metrics);
            let mut row = Skyline::new(columns);
            row.cover(row_left, row_right, 0.0, 1.0);
            let curve_top = curve
                .highest_where(&row)
                .expect("the curve passes under the words");
            assert!(
                curve_top < system.staves[treble].top - 1.0,
                "premise: the curve arches over the treble staff within the words' \
                 columns, part_above={part_above}, curve_top={curve_top} treble_top={}",
                system.staves[treble].top
            );
            let (_, row_bottom) = direction_ink(&system.staves[treble], &metrics);
            assert!(
                row_bottom + DIRECTION_GAP <= curve_top + 1e-3,
                "the words should stand {DIRECTION_GAP} clear of the curve, \
                 part_above={part_above}, row_bottom={row_bottom} curve_top={curve_top}"
            );
        }
    }

    #[test]
    fn a_slurs_extent_is_its_curve_not_its_control_points() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut path = otofu_drawlist::Path::new();
        path.move_to(0.0, 0.0);
        path.cubic_to(5.0, 8.0, 15.0, 8.0, 20.0, 0.0);
        let slur = Mark::from(PathMark {
            role: MarkRole::Slur,
            path,
            stroke: None,
        });

        let (top, bottom) = mark_extent(&slur, &metrics);
        // The curve peaks at three quarters of its controls' height; the hull
        // that hit testing uses reaches 8.
        assert!((bottom - 6.0).abs() < 0.05, "the curve reaches {bottom}");
        assert!(top.abs() < 0.05, "the curve starts at {top}");
        assert_eq!(hit::bounds(&slur, &metrics).bottom, 8.0);
    }

    #[test]
    fn a_row_under_a_slur_stands_clear_of_the_curve_not_its_hull() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let options = EngraveOptions::default();
        // Both stems point up, so the slur joining the notes is drawn below
        // them, and the dynamic under the first has to clear it.
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
        measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        for (step, directions) in [
            (
                Step::C,
                vec![direction(
                    DirectionKind::Dynamic("p".into()),
                    Placement::Below,
                )],
            ),
            (Step::D, Vec::new()),
        ] {
            let mut chord =
                Chord::single(Pitch::new(step, 0, 4), Duration::new(NoteValue::Quarter));
            chord.directions = directions;
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        let mut score = score_of(vec![part_of("P1", vec![vec![measure]])]);
        let ids: Vec<Id> = score.parts[0].staves[0].measures[0].voices[0]
            .events
            .iter()
            .map(|event| match event {
                Event::Chord(chord) => chord.id,
                Event::Rest(_) => unreachable!("the measure holds two chords"),
            })
            .collect();
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Slur, ids[0], ids[1]));
        score.assign_ids();

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let staff = &layout.pages[0].systems[0].staves[0];
        let marks: Vec<&Mark> = staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(staff.marks.iter())
            .collect();
        let slur = marks
            .iter()
            .copied()
            .find(|mark| mark.role() == MarkRole::Slur)
            .expect("the slur is drawn");

        // The flattened bottom, read from the skyline that stacks systems,
        // which has always followed the curve.
        let alone = SystemLayout {
            left: 0.0,
            right: 400.0,
            staves: Vec::new(),
            marks: vec![slur.clone()],
        };
        let skyline = system_skyline(&alone, &metrics, 800);
        let curve_bottom = skyline
            .bottom
            .iter()
            .copied()
            .filter(|bottom| bottom.is_finite())
            .fold(f32::NEG_INFINITY, f32::max);

        let other_bottom = marks
            .iter()
            .filter(|mark| !matches!(mark.role(), MarkRole::Slur | MarkRole::Direction))
            .map(|mark| hit::bounds(mark, &metrics).bottom)
            .fold(f32::NEG_INFINITY, f32::max);
        let hull_bottom = hit::bounds(slur, &metrics).bottom;
        assert!(
            curve_bottom > other_bottom,
            "premise: the curve ({curve_bottom}) should be the lowest ink, not a note ({other_bottom})"
        );
        assert!(
            hull_bottom >= curve_bottom + 0.3,
            "premise: the hull ({hull_bottom}) should reach well below the curve ({curve_bottom})"
        );

        let row_top = direction_ink(staff, &metrics).0;
        let between = row_top - curve_bottom;
        assert!(
            (DYNAMIC_CLEARANCE - 1e-3..=DYNAMIC_CLEARANCE + 0.05).contains(&between),
            "the dynamic should stand {DYNAMIC_CLEARANCE} below the curve, not below its hull, got {between}"
        );
        assert_needs_settled(&score, &options);
    }

    /// Two single-staff parts, `upper` over a bass staff that holds a whole
    /// rest. A bass clef reaches hardly above its staff, so what lifts the
    /// boundary is the upper staff's own ink.
    fn two_parts_over_a_rest(upper: Measure) -> Score {
        let mut lower = Measure::new(1);
        lower.attributes.clef = Some(Clef::BASS);
        lower.attributes.time = upper.attributes.time.clone();
        lower.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
        lower.voices.push(voice);
        score_of(vec![
            part_of("P1", vec![vec![upper]]),
            part_of("P2", vec![vec![lower]]),
        ])
    }

    /// Asserts the first system's boundary keeps each staff's ink
    /// `INK_CLEARANCE` from the other staff's lines.
    fn assert_ink_stands_clear(layout: &Layout, metrics: &Metrics) {
        let staves = &layout.pages[0].systems[0].staves;
        assert_eq!(staves.len(), 2, "premise: two staves");
        let upper_bottom = bare_ink(&staves[0], metrics).1;
        let lower_top = bare_ink(&staves[1], metrics).0;
        assert!(
            upper_bottom + INK_CLEARANCE <= staves[1].top + 1e-3,
            "the upper staff's ink should stay {INK_CLEARANCE} above the lower \
             staff's top line, ink bottom {upper_bottom} lower top {}",
            staves[1].top
        );
        assert!(
            lower_top >= staves[0].top + STAFF_SPAN + INK_CLEARANCE - 1e-3,
            "the lower staff's ink should stay {INK_CLEARANCE} below the upper \
             staff's bottom line, ink top {lower_top} upper bottom line {}",
            staves[0].top + STAFF_SPAN
        );
    }

    /// How many glyphs and lines the tuplet of one engraved voice draws: three
    /// unbeamed quarters or three beamed eighths, opened with `style`. `None`
    /// when the font assets are missing.
    fn tuplet_glyphs_and_lines(
        style: otofu_model::TupletStyle,
        beamed: bool,
    ) -> Option<(usize, usize)> {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return None;
        };
        let ratio = TupletRatio::new(3, 2);
        let (value, time) = if beamed {
            (NoteValue::Eighth, TimeSignature::new(1, 4))
        } else {
            (NoteValue::Quarter, TimeSignature::new(2, 4))
        };
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(time);
        measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        for index in 0..3 {
            let mut chord = Chord::single(
                Pitch::new(Step::B, 0, 4),
                Duration::new(value).with_tuplet(ratio),
            );
            if beamed {
                chord.beams = vec![match index {
                    0 => BeamAction::Begin,
                    2 => BeamAction::End,
                    _ => BeamAction::Continue,
                }];
            }
            chord.tuplet_start = index == 0;
            chord.tuplet_stop = index == 2;
            if index == 0 {
                chord.tuplet_style = style;
            }
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        let score = score_of(vec![part_of("P1", vec![vec![measure]])]);

        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let staff = &layout.pages[0].systems[0].staves[0];
        let tuplet_marks = staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .filter(|mark| mark.role() == MarkRole::Tuplet);
        Some(
            tuplet_marks.fold((0, 0), |(glyphs, lines), mark| match &mark.kind {
                MarkKind::Glyph(_) => (glyphs + 1, lines),
                MarkKind::Line(_) => (glyphs, lines + 1),
                _ => (glyphs, lines),
            }),
        )
    }

    fn tuplet_style(
        number: otofu_model::TupletNumber,
        bracket: otofu_model::TupletBracket,
    ) -> otofu_model::TupletStyle {
        otofu_model::TupletStyle {
            number,
            bracket,
            placement: None,
        }
    }

    #[test]
    fn a_tuplet_with_its_number_hidden_draws_no_digits() {
        // Without the number there is no gap in the span: two hooks and one
        // unbroken line.
        let style = tuplet_style(TupletNumber::Hidden, TupletBracket::Auto);
        let Some(counts) = tuplet_glyphs_and_lines(style, false) else {
            return;
        };
        assert_eq!(counts, (0, 3));
    }

    #[test]
    fn a_tuplet_with_its_bracket_hidden_draws_only_its_number() {
        let style = tuplet_style(TupletNumber::Actual, TupletBracket::Hidden);
        let Some(counts) = tuplet_glyphs_and_lines(style, false) else {
            return;
        };
        assert_eq!(counts, (1, 0));
    }

    #[test]
    fn a_forced_bracket_is_drawn_over_a_beam() {
        let style = tuplet_style(TupletNumber::Actual, TupletBracket::Shown);
        let Some(counts) = tuplet_glyphs_and_lines(style, true) else {
            return;
        };
        assert_eq!(counts, (1, 4));
        // Left to the engraver, the beam stands in for the bracket.
        assert_eq!(
            tuplet_glyphs_and_lines(otofu_model::TupletStyle::default(), true),
            Some((1, 0))
        );
    }

    #[test]
    fn a_tuplet_hiding_both_draws_nothing() {
        let style = tuplet_style(TupletNumber::Hidden, TupletBracket::Hidden);
        let Some(counts) = tuplet_glyphs_and_lines(style, false) else {
            return;
        };
        assert_eq!(counts, (0, 0));
    }

    /// Engraves a beamed triplet of down-stemmed eighths (C5 D5 E5) whose
    /// tuplet the source puts on `placement`. Returns the tuplet's bounds and
    /// the top of the highest notehead.
    fn placed_tuplet(placement: Option<Placement>) -> Option<(Rect, f32)> {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return None;
        };
        let ratio = TupletRatio::new(3, 2);
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(TimeSignature::new(1, 4));
        measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        for (index, step) in [Step::C, Step::D, Step::E].into_iter().enumerate() {
            let mut chord = Chord::single(
                Pitch::new(step, 0, 5),
                Duration::new(NoteValue::Eighth).with_tuplet(ratio),
            );
            chord.beams = vec![match index {
                0 => BeamAction::Begin,
                2 => BeamAction::End,
                _ => BeamAction::Continue,
            }];
            chord.tuplet_start = index == 0;
            chord.tuplet_stop = index == 2;
            if index == 0 {
                chord.tuplet_style.placement = placement;
            }
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        let score = score_of(vec![part_of("P1", vec![vec![measure]])]);

        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let staff = &layout.pages[0].systems[0].staves[0];
        let measure_marks = || staff.measures.iter().flat_map(|measure| &measure.marks);
        let tuplet = measure_marks()
            .filter(|mark| mark.role() == MarkRole::Tuplet)
            .map(|mark| hit::bounds(mark, &metrics))
            .reduce(rect_union)?;
        let head_top = measure_marks()
            .filter(|mark| mark.role() == MarkRole::Notehead)
            .map(|mark| hit::bounds(mark, &metrics).top)
            .fold(f32::MAX, f32::min);
        Some((tuplet, head_top))
    }

    #[test]
    fn a_tuplet_placed_above_down_stems_sits_over_the_noteheads() {
        let Some((stem_side, head_top)) = placed_tuplet(None) else {
            return;
        };
        assert!(
            stem_side.top > head_top,
            "without a placement the tuplet follows the stems down: {stem_side:?}"
        );
        let Some((above, head_top)) = placed_tuplet(Some(Placement::Above)) else {
            return;
        };
        assert!(
            above.bottom <= head_top,
            "the tuplet reaches {}, below the highest head's top {head_top}",
            above.bottom
        );
        // Set against the heads, not against stems that point the other way.
        assert!(
            head_top - above.bottom < 1.0,
            "{above:?} floats far above {head_top}"
        );
    }

    /// Runs [`clear_tuplets_of_curves`] over one staff holding a tuplet "3"
    /// at (10, 5) and a flat slur at `slur_y` from x 5 to 15. Returns how far
    /// the digit moved, and its bounds before moving.
    fn tuplet_moved_by_slur(above: bool, slur_y: f32, cross_staff: bool) -> Option<(f32, Rect)> {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return None;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let id = Id::UNASSIGNED;
        let digit = Mark {
            source: Some(Source::new(id)),
            kind: MarkKind::Glyph(GlyphMark {
                role: MarkRole::Tuplet,
                glyph: tuplet_digit_glyph(3),
                position: Point::new(10.0, 5.0),
                scale: 1.0,
                rotation: 0,
            }),
        };
        let before = hit::bounds(&digit, &metrics);
        let mut system = SystemLayout {
            staves: vec![StaffLayout {
                measures: vec![MeasureLayout {
                    marks: vec![digit],
                    ..MeasureLayout::default()
                }],
                ..StaffLayout::default()
            }],
            ..SystemLayout::default()
        };
        let mut path = Path::new();
        path.move_to(5.0, slur_y);
        path.line_to(15.0, slur_y);
        path.line_to(15.0, slur_y + 0.1);
        path.line_to(5.0, slur_y + 0.1);
        path.close();
        let slur = Mark {
            source: None,
            kind: MarkKind::Path(PathMark {
                role: MarkRole::Slur,
                path,
                stroke: None,
            }),
        };
        let cross: HashSet<Id> = if cross_staff {
            HashSet::from([id])
        } else {
            HashSet::new()
        };
        clear_tuplets_of_curves(
            &mut system,
            &metrics,
            &[vec![slur]],
            &[vec![(id, above)]],
            &cross,
        );
        let MarkKind::Glyph(moved) = &system.staves[0].measures[0].marks[0].kind else {
            unreachable!("the digit stays a glyph");
        };
        Some((moved.position.y - 5.0, before))
    }

    #[test]
    fn a_tuplet_is_moved_out_past_a_slur_through_it() {
        let Some((_, digit)) = tuplet_moved_by_slur(true, 0.0, false) else {
            return;
        };
        let through = 0.5 * (digit.top + digit.bottom);
        let Some((up, _)) = tuplet_moved_by_slur(true, through, false) else {
            return;
        };
        assert!(
            digit.bottom + up <= through - TUPLET_CURVE_GAP + 0.001,
            "an above tuplet moved by {up} still reaches {} past the slur at {through}",
            digit.bottom + up
        );
        let Some((down, _)) = tuplet_moved_by_slur(false, through, false) else {
            return;
        };
        assert!(
            digit.top + down >= through + 0.1 + TUPLET_CURVE_GAP - 0.001,
            "a below tuplet moved by {down} still reaches {} into the slur",
            digit.top + down
        );
    }

    #[test]
    fn a_tuplet_clear_of_a_slur_or_set_against_another_staff_stays() {
        let Some((_, digit)) = tuplet_moved_by_slur(true, 0.0, false) else {
            return;
        };
        // A slur arching over the number, as a phrase over a tuplet does.
        assert_eq!(
            tuplet_moved_by_slur(true, digit.top - 1.0, false).map(|(dy, _)| dy),
            Some(0.0)
        );
        let through = 0.5 * (digit.top + digit.bottom);
        assert_eq!(
            tuplet_moved_by_slur(true, through, true).map(|(dy, _)| dy),
            Some(0.0)
        );
    }

    #[test]
    fn a_slur_spanning_a_tuplet_arches_over_its_number() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        // A "3" midway along a flat slur's chord and reaching above it.
        let measures = vec![MeasureLayout {
            marks: vec![Mark {
                source: None,
                kind: MarkKind::Glyph(GlyphMark {
                    role: MarkRole::Tuplet,
                    glyph: tuplet_digit_glyph(3),
                    position: Point::new(10.0, 0.0),
                    scale: 1.0,
                    rotation: 0,
                }),
            }],
            ..MeasureLayout::default()
        }];
        let (above, _) = metrics.vertical_extent(tuplet_digit_glyph(3));
        let clearance = slur_clearance(
            &measures,
            &metrics,
            Point::new(0.0, 0.0),
            Point::new(20.0, 0.0),
            false,
        );
        // Deep enough at the middle (where a parabola reaches its full depth)
        // to clear the digit's top.
        assert!(
            clearance >= -above,
            "the slur rises {clearance}, the digit reaches {}",
            -above
        );
    }

    #[test]
    fn a_tuplet_bracket_under_a_staff_keeps_clear_of_the_staff_below() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.part_gap = 1.0;
        let ratio = TupletRatio::new(3, 2);
        let mut upper = Measure::new(1);
        upper.attributes.clef = Some(Clef::TREBLE);
        upper.attributes.time = Some(TimeSignature::new(2, 4));
        upper.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        for index in 0..3 {
            let mut chord = Chord::single(
                Pitch::new(Step::B, 0, 4),
                Duration::new(NoteValue::Quarter).with_tuplet(ratio),
            );
            chord.stem = StemDirection::Down;
            chord.tuplet_start = index == 0;
            chord.tuplet_stop = index == 2;
            voice.events.push(Event::Chord(chord));
        }
        upper.voices.push(voice);
        let score = two_parts_over_a_rest(upper);

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let upper_staff = &layout.pages[0].systems[0].staves[0];
        // The clef reaches below the staff too, so the bracket has to be the
        // lowest ink for this to show anything about brackets.
        let lowest = upper_staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(upper_staff.marks.iter())
            .filter(|mark| mark.role() != MarkRole::Barline)
            .max_by(|a, b| {
                mark_extent(a, &metrics)
                    .1
                    .total_cmp(&mark_extent(b, &metrics).1)
            })
            .expect("the staff has marks");
        assert_eq!(
            lowest.role(),
            MarkRole::Tuplet,
            "premise: the bracket hangs lowest of the upper staff's ink"
        );
        assert_ink_stands_clear(&layout, &metrics);
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn a_low_ledgered_note_keeps_clear_of_the_staff_below() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.part_gap = 2.0;
        let upper = measure_with_chord(
            Clef::TREBLE,
            TimeSignature::new(4, 4),
            Pitch::new(Step::C, 0, 3),
            NoteValue::Whole,
            Vec::new(),
        );
        let score = two_parts_over_a_rest(upper);

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        assert!(
            boundary_gap(&layout, 1) > STAFF_SPAN + 2.0 + 1e-3,
            "premise: the ledger lines reach past the nominal gap"
        );
        assert_ink_stands_clear(&layout, &metrics);
        assert_needs_settled(&score, &options);
    }

    /// A grand staff whose bass beams its eighths stems up, high enough that
    /// its beam passes the roots of the treble's own stems at a tight staff
    /// gap. That beam is the bass staff's own, not one running between the
    /// staves, so the `pp` under the treble has to keep its row clear of the
    /// treble's notes rather than lose its boundary need to a false
    /// cross-staff match.
    #[test]
    fn a_beam_passing_the_other_staffs_stem_roots_is_not_cross_staff() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 4.8;

        let beamed = |clef: Clef, pitches: &[(Step, i8)], pp: bool| {
            let mut measure = Measure::new(1);
            measure.attributes.clef = Some(clef);
            measure.attributes.time = Some(TimeSignature::new(3, 4));
            measure.right_barline = Barline::Final;
            let mut voice = Voice::new(1);
            for index in 0..6 {
                let mut chord = Chord::single(
                    Pitch::new(pitches[0].0, 0, pitches[0].1),
                    Duration::new(NoteValue::Eighth),
                );
                for &(step, octave) in &pitches[1..] {
                    chord.notes.push(Note::new(Pitch::new(step, 0, octave)));
                }
                chord.beams = vec![match index {
                    0 => BeamAction::Begin,
                    5 => BeamAction::End,
                    _ => BeamAction::Continue,
                }];
                if pp && index == 0 {
                    chord.directions = vec![direction(
                        DirectionKind::Dynamic("pp".into()),
                        Placement::Below,
                    )];
                }
                voice.events.push(Event::Chord(chord));
            }
            measure.voices.push(voice);
            if !pp {
                // A second voice below, so the eighths keep their stems up as
                // the voice asks rather than as their own positions would.
                let mut low = Voice::new(2);
                for _ in 0..3 {
                    low.events.push(Event::Chord(Chord::single(
                        Pitch::new(Step::C, 0, 2),
                        Duration::new(NoteValue::Quarter),
                    )));
                }
                measure.voices.push(low);
            }
            measure
        };
        let score = grand_staff_score(
            beamed(
                Clef::TREBLE,
                &[(Step::C, 4), (Step::E, 4), (Step::G, 4)],
                true,
            ),
            beamed(Clef::BASS, &[(Step::A, 3), (Step::C, 4)], false),
        );

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let staves = &layout.pages[0].systems[0].staves;
        let treble = &staves[0];
        let measure_marks = |staff: &StaffLayout, role: MarkRole| -> Vec<Mark> {
            staff
                .measures
                .iter()
                .flat_map(|measure| &measure.marks)
                .filter(|mark| mark.role() == role)
                .cloned()
                .collect()
        };
        let bass_beams = measure_marks(&staves[1], MarkRole::Beam);
        let treble_stems = measure_marks(treble, MarkRole::Stem);
        // Read at the nominal gap, where the drawing before the fix left it:
        // each staff's marks are set from its own top, so this holds however
        // far the boundary was opened.
        let shift = staves[0].top + STAFF_SPAN + 4.8 - staves[1].top;
        assert!(
            bass_beams.iter().any(|beam| {
                let rect = hit::bounds(beam, &metrics);
                treble_stems.iter().any(|stem| {
                    let MarkKind::Line(line) = &stem.kind else {
                        return false;
                    };
                    line.from.x >= rect.left
                        && line.from.x <= rect.right
                        && line.from.y >= rect.top + shift - metrics.beam
                        && line.from.y <= rect.bottom + shift + metrics.beam
                })
            }),
            "premise: at the nominal gap the bass beam meets a treble stem's root"
        );
        let marks = || {
            treble
                .measures
                .iter()
                .flat_map(|measure| &measure.marks)
                .chain(treble.marks.iter())
        };
        // Only the ink in the pp's own columns, within the reach ink counts at
        // sideways: the clef hangs lower, but elsewhere.
        let (row_left, _, row_right, _) = direction_box(treble, &metrics);
        let notes_bottom = marks()
            .filter(|mark| !matches!(mark.role(), MarkRole::Direction | MarkRole::Barline))
            .filter(|mark| {
                let rect = hit::bounds(mark, &metrics);
                rect.right >= row_left - 1.0 && rect.left <= row_right + 1.0
            })
            .map(|mark| mark_extent(mark, &metrics).1)
            .fold(f32::MIN, f32::max);
        let row_top = marks()
            .filter(|mark| mark.role() == MarkRole::Direction)
            .map(|mark| mark_extent(mark, &metrics).0)
            .fold(f32::MAX, f32::min);
        assert!(
            row_top >= notes_bottom + DYNAMIC_CLEARANCE - 1e-3,
            "the pp should hang clear below the treble's notes: row top {row_top}, \
             notes bottom {notes_bottom}"
        );
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn a_cross_staff_beam_gap_is_not_opened_for_its_own_beam() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        // Roomy enough for the clefs, and tight enough that the stems of the
        // lower staff, which stand on the beam above it, would not fit were
        // they counted.
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 3.0;

        let mut upper = Measure::new(1);
        upper.attributes.clef = Some(Clef::TREBLE);
        upper.attributes.time = Some(TimeSignature::new(2, 4));
        upper.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        let pitches = [
            (Step::C, 5),
            (Step::D, 5),
            (Step::C, 3),
            (Step::D, 3),
            (Step::E, 3),
            (Step::F, 3),
            (Step::E, 5),
            (Step::F, 5),
        ];
        for (index, &(step, octave)) in pitches.iter().enumerate() {
            let mut chord = Chord::single(
                Pitch::new(step, 0, octave),
                Duration::new(NoteValue::Eighth),
            );
            chord.beams = vec![match index {
                0 => BeamAction::Begin,
                7 => BeamAction::End,
                _ => BeamAction::Continue,
            }];
            if (2..6).contains(&index) {
                chord.staff_shift = 1;
            }
            voice.events.push(Event::Chord(chord));
        }
        upper.voices.push(voice);
        let mut lower = Measure::new(1);
        lower.attributes.clef = Some(Clef::BASS);
        lower.attributes.time = Some(TimeSignature::new(2, 4));
        lower.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
        lower.voices.push(voice);
        let score = score_of(vec![part_of("P1", vec![vec![upper], vec![lower]])]);

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let staves = &layout.pages[0].systems[0].staves;
        let lower_ink = staff_ink(&staves[1], &metrics, staves[1].top).0 - staves[1].top;
        assert!(
            STAFF_SPAN + INK_CLEARANCE - lower_ink > STAFF_SPAN + 3.0 + 1e-3,
            "premise: counted, the stems that stand on the beam would need more \
             than the nominal gap"
        );
        assert_eq!(
            boundary_gap(&layout, 1),
            STAFF_SPAN + 3.0,
            "a beam that crosses the gap on purpose should not widen it"
        );
        assert_needs_settled(&score, &options);
    }

    /// A hairpin under the upper staff of a pair whose gap holds a beam that
    /// runs between them: a row at the gap's usual position puts the wedge on
    /// that beam and on the stems that end on it, so it must be set clear of
    /// both, on its own staff's side. With one of the group's notes left on
    /// the upper staff, its stem runs from that staff down to the beam: no
    /// place avoids it, and it must not shut the wedge into the staff.
    #[test]
    fn a_hairpin_clears_a_cross_staff_beam_and_the_stems_ending_on_it() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 6.0;
        for kept_up in [None, Some(2)] {
            let mut upper = Measure::new(1);
            upper.attributes.clef = Some(Clef::TREBLE);
            upper.attributes.time = Some(TimeSignature::new(2, 4));
            upper.right_barline = Barline::Final;
            let mut voice = Voice::new(1);
            // An eighth at each end, stems up so that none reaches the beam,
            // holding a hairpin over four sixteenths beamed from the lower staff.
            let pitches = [
                (Step::E, 4, NoteValue::Eighth),
                (Step::C, 3, NoteValue::Sixteenth),
                (
                    if kept_up.is_some() { Step::A } else { Step::D },
                    if kept_up.is_some() { 4 } else { 3 },
                    NoteValue::Sixteenth,
                ),
                (Step::E, 3, NoteValue::Sixteenth),
                (Step::F, 3, NoteValue::Sixteenth),
                (Step::E, 4, NoteValue::Eighth),
            ];
            for (index, &(step, octave, value)) in pitches.iter().enumerate() {
                let mut chord = Chord::single(Pitch::new(step, 0, octave), Duration::new(value));
                if (1..5).contains(&index) {
                    let action = match index {
                        1 => BeamAction::Begin,
                        4 => BeamAction::End,
                        _ => BeamAction::Continue,
                    };
                    // A primary and a secondary beam, as sixteenths take.
                    chord.beams = vec![action, action];
                    if kept_up != Some(index) {
                        chord.staff_shift = 1;
                    }
                }
                match index {
                    0 => {
                        chord.directions = vec![direction(
                            DirectionKind::HairpinStart {
                                number: 1,
                                shape: Hairpin::Crescendo,
                            },
                            Placement::Below,
                        )]
                    }
                    5 => {
                        chord.directions = vec![direction(
                            DirectionKind::HairpinStop { number: 1 },
                            Placement::Below,
                        )]
                    }
                    _ => {}
                }
                voice.events.push(Event::Chord(chord));
            }
            upper.voices.push(voice);
            let mut lower = Measure::new(1);
            lower.attributes.clef = Some(Clef::BASS);
            lower.attributes.time = Some(TimeSignature::new(2, 4));
            lower.right_barline = Barline::Final;
            let mut voice = Voice::new(1);
            voice
                .events
                .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
            lower.voices.push(voice);
            let score = score_of(vec![part_of("P1", vec![vec![upper], vec![lower]])]);

            let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
            let staves = &layout.pages[0].systems[0].staves;
            let gap_marks: Vec<GapMarks> = staves.iter().map(gap_marks_of).collect();
            let beams = cross_staff_beam_obstacles(&metrics, &gap_marks[0], &gap_marks[1]);
            assert!(
                !beams.is_empty(),
                "premise: the gap holds a cross-staff beam"
            );
            // The lower staff's stems only: an upper-staff stem down to the beam
            // crosses every place the wedge could take.
            let stems: Vec<&Mark> = gap_marks[1]
                .stems
                .iter()
                .filter(|stem| beams.iter().any(|beam| stem_ends_on(&metrics, beam, stem)))
                .collect();
            assert!(!stems.is_empty(), "premise: stems end on that beam");

            let wedge: Vec<&Mark> = staves[0]
                .marks
                .iter()
                .filter(|mark| mark.role() == MarkRole::Hairpin)
                .collect();
            assert!(!wedge.is_empty(), "premise: a hairpin is drawn");
            let (left, right, top, bottom) = wedge.iter().fold(
                (f32::MAX, f32::MIN, f32::MAX, f32::MIN),
                |(l, r, t, b), mark| {
                    let rect = hit::bounds(mark, &metrics);
                    (
                        l.min(rect.left),
                        r.max(rect.right),
                        t.min(rect.top),
                        b.max(rect.bottom),
                    )
                },
            );
            for obstacle in beams.iter().copied().chain(stems.iter().copied()) {
                if let Some((ink_top, ink_bottom)) =
                    ink_in_x_range(obstacle, &metrics, (left, right))
                {
                    assert!(
                        bottom <= ink_top || top >= ink_bottom,
                        "the hairpin ({top}..{bottom}) overlaps a {:?} ({ink_top}..{ink_bottom})",
                        obstacle.role()
                    );
                }
            }
            // On the upper staff's side of the beam, not past it.
            let beam_top = beams
                .iter()
                .filter_map(|beam| ink_in_x_range(beam, &metrics, (left, right)))
                .map(|(ink_top, _)| ink_top)
                .fold(f32::MAX, f32::min);
            assert!(
                top >= staves[0].top + STAFF_SPAN && bottom <= beam_top,
                "the hairpin ({top}..{bottom}) should stand between the upper staff \
             and the beam ({beam_top})"
            );
            assert_needs_settled(&score, &options);
        }
    }

    /// A row under the upper staff of a pair whose gap holds a cross-staff
    /// beam is read against the lower staff only in its own columns: a high
    /// note of the lower staff elsewhere on the line, which opens the gap and
    /// leaves the row no room to dodge the slanted beam, must not squeeze it.
    #[test]
    fn a_row_beside_a_cross_staff_beam_ignores_far_ink_outside_its_columns() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 6.0;
        // The row's top from its staff, and the lower staff's whole-staff top
        // from its own line.
        let measured = |high_note: bool| -> (f32, f32) {
            let mut upper = Measure::new(1);
            upper.attributes.clef = Some(Clef::TREBLE);
            upper.attributes.time = Some(TimeSignature::new(2, 4));
            upper.right_barline = Barline::Final;
            let mut voice = Voice::new(1);
            let pitches = [
                (Step::E, 4, NoteValue::Eighth),
                (Step::C, 3, NoteValue::Sixteenth),
                (Step::D, 3, NoteValue::Sixteenth),
                (Step::E, 3, NoteValue::Sixteenth),
                (Step::F, 3, NoteValue::Sixteenth),
                (Step::E, 4, NoteValue::Eighth),
            ];
            for (index, &(step, octave, value)) in pitches.iter().enumerate() {
                let mut chord = Chord::single(Pitch::new(step, 0, octave), Duration::new(value));
                if (1..5).contains(&index) {
                    let action = match index {
                        1 => BeamAction::Begin,
                        4 => BeamAction::End,
                        _ => BeamAction::Continue,
                    };
                    chord.beams = vec![action, action];
                    chord.staff_shift = 1;
                }
                // After the beam, so that the row is not dodged along it.
                if index == 5 {
                    chord.directions = vec![direction(words("dolce"), Placement::Below)];
                }
                voice.events.push(Event::Chord(chord));
            }
            upper.voices.push(voice);
            let mut lower = Measure::new(1);
            lower.attributes.clef = Some(Clef::BASS);
            lower.attributes.time = Some(TimeSignature::new(2, 4));
            lower.right_barline = Barline::Final;
            let mut voice = Voice::new(1);
            if high_note {
                // Ledger lines above the bass staff, in the first column.
                voice.events.push(Event::Chord(Chord::single(
                    Pitch::new(Step::C, 0, 5),
                    Duration::new(NoteValue::Eighth),
                )));
                voice
                    .events
                    .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
                voice
                    .events
                    .push(Event::Rest(Rest::new(Duration::new(NoteValue::Eighth))));
            } else {
                voice
                    .events
                    .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
            }
            lower.voices.push(voice);
            let score = score_of(vec![part_of("P1", vec![vec![upper], vec![lower]])]);

            let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
            let staves = &layout.pages[0].systems[0].staves;
            let gap_marks: Vec<GapMarks> = staves.iter().map(gap_marks_of).collect();
            assert!(
                !cross_staff_beam_obstacles(&metrics, &gap_marks[0], &gap_marks[1]).is_empty(),
                "premise: the gap holds a cross-staff beam"
            );
            let (_, row_top, _, _) = direction_box(&staves[0], &metrics);
            (
                row_top - staves[0].top,
                staff_ink(&staves[1], &metrics, staves[1].top).0 - staves[1].top,
            )
        };

        let (bare_row, bare_high) = measured(false);
        let (row, high) = measured(true);
        assert!(
            high < bare_high - 2.0,
            "premise: the high note reaches well above what the lower staff holds \
             without it ({high} against {bare_high})"
        );
        assert!(
            (row - bare_row).abs() < 1e-3,
            "far ink outside the row's columns moved the row: {row} against {bare_row} without it"
        );
    }

    #[test]
    fn a_tuplet_number_on_a_cross_staff_beam_does_not_widen_the_gap() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.staff_gap = 3.0;
        let ratio = TupletRatio::new(3, 2);
        let mut upper = Measure::new(1);
        upper.attributes.clef = Some(Clef::TREBLE);
        upper.attributes.time = Some(TimeSignature::new(1, 4));
        upper.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        for (index, (step, octave)) in [(Step::C, 5), (Step::C, 3), (Step::E, 5)]
            .into_iter()
            .enumerate()
        {
            let mut chord = Chord::single(
                Pitch::new(step, 0, octave),
                Duration::new(NoteValue::Eighth).with_tuplet(ratio),
            );
            chord.beams = vec![match index {
                0 => BeamAction::Begin,
                2 => BeamAction::End,
                _ => BeamAction::Continue,
            }];
            chord.staff_shift = i8::from(index == 1);
            chord.tuplet_start = index == 0;
            chord.tuplet_stop = index == 2;
            voice.events.push(Event::Chord(chord));
        }
        upper.voices.push(voice);
        let mut lower = Measure::new(1);
        lower.attributes.clef = Some(Clef::BASS);
        lower.attributes.time = Some(TimeSignature::new(1, 4));
        lower.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
        lower.voices.push(voice);
        let score = score_of(vec![part_of("P1", vec![vec![upper], vec![lower]])]);

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let upper_staff = &layout.pages[0].systems[0].staves[0];
        // The number stands beside a beam that reaches down to the lower
        // staff, so it follows the gap rather than the other way round.
        let number_bottom = upper_staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .filter(|mark| mark.role() == MarkRole::Tuplet)
            .map(|mark| mark_extent(mark, &metrics).1 - upper_staff.top)
            .fold(f32::MIN, f32::max);
        assert!(
            number_bottom + INK_CLEARANCE > STAFF_SPAN + 3.0,
            "premise: the number lies within clearance of the lower staff, \
             got {number_bottom}"
        );
        assert_eq!(
            boundary_gap(&layout, 1),
            STAFF_SPAN + 3.0,
            "a number that moves with the gap cannot ask for more of it"
        );
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn a_part_name_the_source_does_not_print_is_not_drawn() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let text = otofu_font::NominalText;
        let options = EngraveOptions::default();

        let mut first = two_measure_score().parts.remove(0);
        first.name = Some("Hidden".into());
        first.abbreviation = Some("Hid.".into());
        first.print_name = false;
        let mut second = two_measure_score().parts.remove(0);
        second.source_id = "P2".into();
        second.name = Some("Shown".into());
        second.abbreviation = Some("Shn.".into());
        let mut score = score_of(vec![first, second]);
        let shown = score.parts[1].id;

        let layout = engrave(&score, &font, &text, &options);
        let names = |system: &SystemLayout| -> Vec<(Source, String)> {
            system
                .marks()
                .filter_map(|mark| match (&mark.kind, mark.source) {
                    (MarkKind::Text(text), Some(source)) if text.role == MarkRole::PartName => {
                        Some((source, text.content.clone()))
                    }
                    _ => None,
                })
                .collect()
        };
        assert_eq!(
            names(&layout.pages[0].systems[0]),
            vec![(Source::nth(shown, Part::NAME), "Shown".to_owned())],
            "the first system draws only the part whose name is printed"
        );

        // The abbreviation is a separate flag: hiding it leaves the full name
        // drawn.
        score.parts[0].print_name = true;
        score.parts[0].print_abbreviation = false;
        let layout = engrave(&score, &font, &text, &options);
        assert_eq!(
            names(&layout.pages[0].systems[0]).len(),
            2,
            "a hidden abbreviation does not hide the full name"
        );
    }

    /// One staff of four sung quarter notes, with `directions` set on the
    /// note at each index.
    fn sung_quarters_with(directions: Vec<(usize, Direction)>) -> Score {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
        measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        for index in 0..4 {
            let mut chord =
                Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
            chord.lyrics.push(Lyric {
                number: 1,
                text: "la".into(),
                syllabic: Syllabic::Single,
                extend: false,
                align: LyricAlign::Center,
            });
            chord.directions = directions
                .iter()
                .filter(|(at, _)| *at == index)
                .map(|(_, direction)| direction.clone())
                .collect();
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        score_of(vec![part_of("P1", vec![vec![measure]])])
    }

    /// Every mark drawn on the first system's first staff, whether the staff
    /// or one of its measures holds it.
    fn first_staff_marks(layout: &Layout) -> (f32, Vec<&Mark>) {
        let staff = &layout.pages[0].systems[0].staves[0];
        let marks = staff
            .measures
            .iter()
            .flat_map(|measure| &measure.marks)
            .chain(staff.marks.iter())
            .collect();
        (staff.top, marks)
    }

    fn words_at(text: &str, placement: Placement, height: i32) -> Direction {
        Direction {
            source_height: Some(height),
            ..direction(words(text), placement)
        }
    }

    #[test]
    fn words_written_inside_the_staff_are_drawn_there() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let score = sung_quarters_with(vec![(1, words_at("|", Placement::Below, -6))]);
        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );

        let (top, marks) = first_staff_marks(&layout);
        let tick = marks
            .iter()
            .find_map(|mark| match &mark.kind {
                MarkKind::Text(text) if text.role == MarkRole::Direction => Some(text),
                _ => None,
            })
            .expect("the tick is drawn");
        assert!(
            (tick.position.y - (top + 0.6)).abs() < 1e-4,
            "the baseline stands 0.6 sp below the top line, top={top} y={}",
            tick.position.y
        );
        let lyrics_top = marks
            .iter()
            .filter(|mark| mark.role() == MarkRole::Lyric)
            .map(|mark| hit::bounds(mark, &metrics).top)
            .fold(f32::MAX, f32::min);
        assert!(
            tick.position.y < lyrics_top,
            "the tick is above the lyrics, baseline={} lyrics_top={lyrics_top}",
            tick.position.y
        );
    }

    #[test]
    fn words_inside_the_staff_take_no_row() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let soft = (
            3,
            direction(DirectionKind::Dynamic("p".into()), Placement::Below),
        );
        let glyph_ys = |directions: Vec<(usize, Direction)>| -> Vec<f32> {
            let score = sung_quarters_with(directions);
            let layout = engrave(
                &score,
                &font,
                &otofu_font::NominalText,
                &EngraveOptions::default(),
            );
            first_staff_marks(&layout)
                .1
                .iter()
                .filter_map(|mark| match &mark.kind {
                    MarkKind::Glyph(glyph) if glyph.role == MarkRole::Direction => {
                        Some(glyph.position.y)
                    }
                    _ => None,
                })
                .collect()
        };

        let alone = glyph_ys(vec![soft.clone()]);
        let with_tick = glyph_ys(vec![(1, words_at("|", Placement::Below, -6)), soft]);
        assert!(!alone.is_empty(), "the dynamic is drawn");
        assert_eq!(alone.len(), with_tick.len());
        for (alone, with_tick) in alone.iter().zip(&with_tick) {
            assert!(
                (alone - with_tick).abs() < 1e-4,
                "the dynamic stays on its row, alone={alone} with the tick={with_tick}"
            );
        }
    }

    #[test]
    fn words_below_the_staff_by_height_stay_on_the_row() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let score = sung_quarters_with(vec![(1, words_at("dim.", Placement::Below, -60))]);
        let layout = engrave(
            &score,
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );

        let (top, marks) = first_staff_marks(&layout);
        let baseline = marks
            .iter()
            .find_map(|mark| match &mark.kind {
                MarkKind::Text(text) if text.role == MarkRole::Direction => Some(text.position.y),
                _ => None,
            })
            .expect("the words are drawn");
        assert!(
            baseline > top + STAFF_SPAN,
            "the words hang below the bottom line, top={top} baseline={baseline}"
        );
    }

    fn styled_words_at(
        text: &str,
        bold: bool,
        height: Option<i32>,
        placement: Placement,
    ) -> Direction {
        Direction {
            source_height: height,
            ..direction(
                DirectionKind::Words {
                    text: text.into(),
                    italic: !bold,
                    bold,
                },
                placement,
            )
        }
    }

    fn dynamic_at(text: &str, height: Option<i32>, placement: Placement) -> Direction {
        Direction {
            source_height: height,
            ..direction(DirectionKind::Dynamic(text.into()), placement)
        }
    }

    /// One staff holding a single whole note with `directions` on it.
    fn one_event_with(directions: Vec<Direction>) -> Score {
        let measure = measure_with_chord(
            Clef::TREBLE,
            TimeSignature::new(4, 4),
            Pitch::new(Step::C, 0, 5),
            NoteValue::Whole,
            directions,
        );
        score_of(vec![part_of("P1", vec![vec![measure]])])
    }

    /// The box of the line of words reading `text`, or of the dynamic when
    /// `text` is empty, on the first staff.
    fn direction_box_of(layout: &Layout, metrics: &Metrics, text: &str) -> Rect {
        let (_, marks) = first_staff_marks(layout);
        marks
            .iter()
            .filter(|mark| match &mark.kind {
                MarkKind::Text(words) => words.role == MarkRole::Direction && words.content == text,
                MarkKind::Glyph(glyph) => glyph.role == MarkRole::Direction && text.is_empty(),
                _ => false,
            })
            .map(|mark| hit::bounds(mark, metrics))
            .reduce(|acc, r| {
                Rect::new(
                    acc.left.min(r.left),
                    acc.top.min(r.top),
                    acc.right.max(r.right),
                    acc.bottom.max(r.bottom),
                )
            })
            .unwrap_or_else(|| panic!("no direction drawn for {text:?}"))
    }

    fn tiered_boxes(directions: Vec<Direction>, texts: &[&str]) -> Vec<Rect> {
        let font = spacing_test_font().expect("music font assets");
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let layout = engrave(
            &one_event_with(directions),
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        texts
            .iter()
            .map(|text| direction_box_of(&layout, &metrics, text))
            .collect()
    }

    #[test]
    fn overlapping_directions_tier_by_source_height() {
        if spacing_test_font().is_none() {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        }
        // Written in an order that is neither the height's nor the
        // convention's.
        let boxes = tiered_boxes(
            vec![
                dynamic_at("pp", Some(10), Placement::Above),
                styled_words_at("Alla Marcia", true, Some(45), Placement::Above),
                styled_words_at("Durchaus", false, Some(25), Placement::Above),
            ],
            &["Alla Marcia", "Durchaus", ""],
        );
        let (alla, durchaus, soft) = (&boxes[0], &boxes[1], &boxes[2]);
        assert!(
            alla.bottom < durchaus.top + 1e-3 && durchaus.bottom < soft.top + 1e-3,
            "the highest-drawn is the furthest out: {alla:?} {durchaus:?} {soft:?}"
        );
        for (outer, inner) in [(alla, durchaus), (durchaus, soft)] {
            assert!(
                inner.top - outer.bottom >= TIER_GAP - 1e-3,
                "neighbouring tiers stand {TIER_GAP} apart: {outer:?} over {inner:?}"
            );
        }
    }

    #[test]
    fn overlapping_directions_without_heights_follow_the_convention() {
        if spacing_test_font().is_none() {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        }
        let boxes = tiered_boxes(
            vec![
                styled_words_at("Durchaus", false, None, Placement::Above),
                styled_words_at("Alla Marcia", true, None, Placement::Above),
                dynamic_at("pp", None, Placement::Above),
            ],
            &["Alla Marcia", "Durchaus", ""],
        );
        assert!(
            boxes[0].bottom < boxes[1].top + 1e-3 && boxes[1].bottom < boxes[2].top + 1e-3,
            "bold words outside italic words outside the dynamic: {boxes:?}"
        );

        // Between equals the later one stands further out.
        let boxes = tiered_boxes(
            vec![
                styled_words_at("No. 1", true, None, Placement::Above),
                styled_words_at("Ziemlich langsam", true, None, Placement::Above),
            ],
            &["No. 1", "Ziemlich langsam"],
        );
        assert!(
            boxes[1].bottom < boxes[0].top + 1e-3,
            "the later words stand further out: {boxes:?}"
        );
    }

    #[test]
    fn a_cluster_missing_a_height_uses_the_convention() {
        if spacing_test_font().is_none() {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        }
        // By height the words (no height) could not be compared; the dynamic
        // stays nearest even though its height is the larger.
        let boxes = tiered_boxes(
            vec![
                dynamic_at("pp", Some(50), Placement::Above),
                styled_words_at("dolce", false, None, Placement::Above),
            ],
            &["dolce", ""],
        );
        assert!(
            boxes[0].bottom < boxes[1].top + 1e-3,
            "the dynamic stands nearest the staff: {boxes:?}"
        );
    }

    #[test]
    fn below_directions_tier_downwards_by_source_height() {
        if spacing_test_font().is_none() {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        }
        let boxes = tiered_boxes(
            vec![
                styled_words_at("dim.", false, Some(-95), Placement::Below),
                dynamic_at("p", Some(-80), Placement::Below),
            ],
            &["dim.", ""],
        );
        assert!(
            boxes[1].bottom < boxes[0].top + 1e-3,
            "the words drawn lower stand lower: {boxes:?}"
        );
    }

    /// The box `anchor` fills with its reference at 0, so that its left edge
    /// can be set by moving the anchor.
    fn box_at_origin(metrics: &Metrics, anchor: &DirectionAnchor) -> Rect {
        direction_bounds(metrics, anchor, 0.0, 0.0)
    }

    #[test]
    fn directions_apart_share_their_row() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let words = words_anchor(false);
        let words_right = box_at_origin(&metrics, &words).right;
        let mut dynamic = dynamic_anchor(false);
        let dynamic_left = box_at_origin(&metrics, &dynamic).left;
        // A dynamic at the same onset, whose left edge stands `apart` after the
        // words' right edge; negative means they overlap by that much.
        let mut lifts_at = |apart: f32| -> Vec<f32> {
            dynamic.middle = words.x + words_right + apart - dynamic_left;
            let mut anchors = [words.clone(), dynamic.clone()];
            assign_tiers(&metrics, &mut anchors);
            anchors.iter().map(|anchor| anchor.lift).collect()
        };

        assert_eq!(lifts_at(0.2), [0.0, 0.0]);
        assert_eq!(lifts_at(-TIER_EPSILON / 2.0), [0.0, 0.0]);
        // The dynamic stands nearest the staff by convention.
        let overlapping = lifts_at(-0.2);
        assert_eq!(overlapping[1], 0.0);
        assert!(
            overlapping[0] > 0.0,
            "the words are lifted: {overlapping:?}"
        );
    }

    /// Dynamics and words as the source wrote them, on the first staff: the
    /// glyphs of the dynamics left to right, and the lines of words.
    fn drawn_directions(layout: &Layout) -> (Vec<&GlyphMark>, Vec<&TextMark>) {
        let (_, marks) = first_staff_marks(layout);
        let mut glyphs: Vec<&GlyphMark> = marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Direction => Some(glyph),
                _ => None,
            })
            .collect();
        glyphs.sort_by(|a, b| a.position.x.total_cmp(&b.position.x));
        let texts = marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Text(text) if text.role == MarkRole::Direction => Some(text),
                _ => None,
            })
            .collect();
        (glyphs, texts)
    }

    /// `kind` above the staff, written `offset` whole notes from its event
    /// and `shift` tenths of a staff space to the right of that moment.
    fn written_above(kind: DirectionKind, offset: Beats, shift: i32) -> Direction {
        Direction {
            placement: Some(Placement::Above),
            ..written_at(kind, offset, shift)
        }
    }

    #[test]
    fn words_shifted_apart_share_their_row() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let baselines_and_boxes = |shift: i32| {
            let layout = engrave(
                &one_event_with(vec![
                    written_above(words("Ob. Viol."), Beats::from_integer(0), shift),
                    written_above(words("Ob."), Beats::from_integer(0), 0),
                ]),
                &font,
                &otofu_font::NominalText,
                &EngraveOptions::default(),
            );
            let (_, texts) = drawn_directions(&layout);
            let find = |content: &str| {
                let text = texts
                    .iter()
                    .find(|text| text.content == content)
                    .expect("the words are drawn");
                (
                    text.position.y,
                    hit::bounds(&Mark::from((*text).clone()), &metrics),
                )
            };
            (find("Ob. Viol."), find("Ob."))
        };

        let (first, second) = baselines_and_boxes(-104);
        assert_eq!(first.0, second.0, "one baseline");
        assert!(
            first.1.right < second.1.left,
            "side by side: {:?} {:?}",
            first.1,
            second.1
        );

        let (first, second) = baselines_and_boxes(-20);
        assert_ne!(first.0, second.0, "still intersecting, so they tier");
    }

    /// The head of the first note, and the advance span of the dynamic drawn
    /// on it.
    fn dynamic_span(layout: &Layout, metrics: &Metrics) -> (f32, f32, f32) {
        let (glyphs, _) = drawn_directions(layout);
        let first = glyphs.first().expect("the dynamic is drawn");
        let last = glyphs.last().expect("the dynamic is drawn");
        (
            head_xs(layout)[0],
            first.position.x,
            last.position.x + metrics.width(last.glyph),
        )
    }

    fn one_dynamic_with(
        text: &str,
        align: Option<DirectionAlign>,
        shift: i32,
        font: &otofu_font::SmuflFont,
    ) -> Layout {
        engrave(
            &one_event_with(vec![Direction {
                align,
                ..written_at(
                    DirectionKind::Dynamic(text.into()),
                    Beats::from_integer(0),
                    shift,
                )
            }]),
            font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        )
    }

    #[test]
    fn a_left_aligned_dynamic_starts_at_its_position() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let layout = one_dynamic_with("pp", Some(DirectionAlign::Left), 0, &font);
        let (head, start, _) = dynamic_span(&layout, &metrics);
        assert!(
            (start - head).abs() < 1e-4,
            "the first glyph starts at the event, start={start} event={head}"
        );
        let layout = one_dynamic_with("pp", Some(DirectionAlign::Left), -5, &font);
        let (head, start, _) = dynamic_span(&layout, &metrics);
        assert!(
            (start - (head - 0.5)).abs() < 1e-4,
            "a shift of -5 tenths moves it half a space, start={start} event={head}"
        );
    }

    #[test]
    fn a_centred_dynamic_is_centred_on_its_position() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let layout = one_dynamic_with("mf", Some(DirectionAlign::Center), 7, &font);
        let (head, start, end) = dynamic_span(&layout, &metrics);
        let middle = (start + end) * 0.5;
        assert!(
            (middle - (head + 0.7)).abs() < 1e-3,
            "centred on the event moved by the shift, middle={middle} event={head}"
        );
    }

    #[test]
    fn a_dynamic_without_alignment_stays_centred_on_its_head() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let layout = one_dynamic_with("mf", None, 0, &font);
        let (head, start, end) = dynamic_span(&layout, &metrics);
        let middle = (start + end) * 0.5;
        let head_middle = head + metrics.width("noteheadWhole") * 0.5;
        assert!(
            (middle - head_middle).abs() < 1e-3,
            "centred on the head, middle={middle} head_middle={head_middle}"
        );
    }

    #[test]
    fn right_aligned_words_end_at_their_position() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let layout = engrave(
            &one_event_with(vec![Direction {
                align: Some(DirectionAlign::Right),
                ..written_above(words("tutti"), Beats::from_integer(0), 60)
            }]),
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let (_, texts) = drawn_directions(&layout);
        assert_eq!(texts.len(), 1, "premise: the words are drawn");
        assert_eq!(texts[0].align, TextAlign::End);
        let head = head_xs(&layout)[0];
        assert!(
            (texts[0].position.x - (head + 6.0)).abs() < 1e-4,
            "the words end 6 spaces right of the event, x={} event={head}",
            texts[0].position.x
        );
    }

    #[test]
    fn words_between_two_notes_stand_at_their_moment() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let layout = engrave(
            &two_quarters_with(
                vec![],
                vec![written_above(words("cresc."), Beats::new(-1, 32), 0)],
            ),
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let heads = head_xs(&layout);
        // Seven eighths of the way from the first quarter to the second.
        let expected = heads[0] + (heads[1] - heads[0]) * (7.0 / 8.0);
        let (_, texts) = drawn_directions(&layout);
        assert_eq!(texts.len(), 1, "premise: the words are drawn");
        assert!(
            (texts[0].position.x - expected).abs() < 1e-3,
            "x={} expected={expected}",
            texts[0].position.x
        );
    }

    #[test]
    fn a_moment_after_the_first_column_is_measured_from_that_column() {
        // The first column stands right of the measure's content start, as it
        // does when its note carries an accidental: a moment between it and
        // the next column lies between their two x's, not between the content
        // start and the next column.
        let columns: Vec<Column> = [0, 1]
            .into_iter()
            .map(|quarter| Column {
                onset: Beats::new(quarter, 4),
                extents: Vec::new(),
                sounding: None,
            })
            .collect();
        let offsets = [2.0, 6.0];
        let layout = ColumnLayout {
            columns: &columns,
            offsets: &offsets,
            content_start: 10.0,
            right: 30.0,
            length: Beats::new(1, 2),
            barline_left: 29.8,
        };
        assert!((column_x_at(&layout, Beats::new(1, 8)) - 14.0).abs() < 1e-4);
    }

    #[test]
    fn words_written_at_the_measure_end_stand_at_the_barline() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let x_at = |offset: Beats| {
            let layout = engrave(
                &two_quarters_with(vec![], vec![written_above(words("Ob."), offset, 0)]),
                &font,
                &otofu_font::NominalText,
                &EngraveOptions::default(),
            );
            let (_, texts) = drawn_directions(&layout);
            assert_eq!(texts.len(), 1, "premise: the words are drawn");
            texts[0].position.x
        };
        let at_the_end = x_at(Beats::new(1, 4));
        let just_before = x_at(Beats::new(1, 4) - Beats::new(1, 8192));
        assert!(
            (at_the_end - just_before).abs() < 0.05,
            "no jump at the end: end={at_the_end} before={just_before}"
        );
    }

    #[test]
    fn words_in_a_measure_without_a_metre_stand_at_their_moment() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        // Eight quarters, twice the one whole note a free measure answers.
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(TimeSignature::Free);
        measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        for index in 0..8 {
            let mut chord =
                Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
            if index == 6 {
                chord.directions = vec![written_above(words("o"), Beats::new(-1, 32), 0)];
            }
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        let layout = engrave(
            &score_of(vec![part_of("P1", vec![vec![measure]])]),
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let heads = head_xs(&layout);
        let expected = heads[5] + (heads[6] - heads[5]) * (7.0 / 8.0);
        let (_, texts) = drawn_directions(&layout);
        assert_eq!(texts.len(), 1, "premise: the words are drawn");
        assert!(
            (texts[0].position.x - expected).abs() < 1e-3,
            "x={} expected={expected}",
            texts[0].position.x
        );
    }

    #[test]
    fn in_staff_words_stand_at_their_moment() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let tick = Direction {
            offset: Beats::new(-1, 32),
            ..words_at("|", Placement::Below, -6)
        };
        let layout = engrave(
            &two_quarters_with(vec![], vec![tick]),
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let heads = head_xs(&layout);
        // Seven eighths of the way from the first quarter to the second.
        let expected = heads[0] + (heads[1] - heads[0]) * (7.0 / 8.0);
        let (_, texts) = drawn_directions(&layout);
        assert_eq!(texts.len(), 1, "premise: the tick is drawn");
        assert!(
            (texts[0].position.x - expected).abs() < 1e-3,
            "x={} expected={expected}",
            texts[0].position.x
        );
    }

    #[test]
    fn directions_at_two_moments_of_one_note_do_not_tier() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let layout = engrave(
            &one_event_with(vec![
                written_above(words("dolce"), Beats::from_integer(0), 0),
                written_above(words("dolce"), Beats::new(1, 32), 0),
            ]),
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let (_, texts) = drawn_directions(&layout);
        assert_eq!(texts.len(), 2, "premise: both are drawn");
        let boxes: Vec<Rect> = texts
            .iter()
            .map(|text| hit::bounds(&Mark::from((*text).clone()), &metrics))
            .collect();
        assert!(
            boxes[0].left < boxes[1].right && boxes[1].left < boxes[0].right,
            "premise: the boxes intersect: {boxes:?}"
        );
        assert_eq!(texts[0].position.y, texts[1].position.y, "one row");
    }

    fn hairpin_anchor(kind: DirectionKind, x: f32) -> DirectionAnchor {
        DirectionAnchor {
            kind,
            x,
            moment: x,
            end: x,
            ..words_anchor(false)
        }
    }

    /// A crescendo from `from` to `to` on the row above the staff.
    fn crescendo_between(from: f32, to: f32) -> [DirectionAnchor; 2] {
        [
            hairpin_anchor(crescendo_start(), from),
            hairpin_anchor(DirectionKind::HairpinStop { number: 1 }, to),
        ]
    }

    #[test]
    fn words_after_a_hairpin_keep_the_row() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let [start, stop] = crescendo_between(0.0, 12.0);
        let mut over = words_anchor(false);
        over.moment = 4.0;
        let mut after = words_anchor(false);
        after.moment = 12.0 + TIER_EPSILON * 2.0;
        let mut anchors = [start, stop, over, after];
        assign_tiers(&metrics, &mut anchors);
        assert!(
            anchors[2].lift > 0.0,
            "premise: words over the hairpin lift"
        );
        assert_eq!(anchors[3].lift, 0.0);
    }

    #[test]
    fn words_over_a_hairpin_stub_keep_the_row() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let [start, _] = crescendo_between(0.0, 12.0);
        let mut words = words_anchor(false);
        words.moment = 1.0;
        let mut anchors = [start, words];
        assign_tiers(&metrics, &mut anchors);
        assert_eq!(anchors[1].lift, 0.0, "the partner is on another system");
    }

    #[test]
    fn a_dynamic_at_a_hairpin_end_is_not_lifted() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let [start, stop] = crescendo_between(0.0, 12.0);
        let mut dynamic = dynamic_anchor(false);
        dynamic.kind = DirectionKind::Dynamic("p".into());
        dynamic.x = 0.0;
        dynamic.middle = 0.5;
        let mut anchors = [start, stop, dynamic];
        assign_tiers(&metrics, &mut anchors);
        assert_eq!(anchors[2].lift, 0.0);
    }

    #[test]
    fn intersecting_directions_at_different_onsets_do_not_tier() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let first = words_anchor(false);
        let width = box_at_origin(&metrics, &first).right;
        let mut second = words_anchor(false);
        second.moment = first.moment + width * 0.5;
        let mut anchors = [first, second];
        assign_tiers(&metrics, &mut anchors);
        assert_eq!(
            anchors.iter().map(|anchor| anchor.lift).collect::<Vec<_>>(),
            [0.0, 0.0],
            "the boxes intersect, but the onsets differ"
        );
        anchors[1].moment = anchors[0].moment;
        assign_tiers(&metrics, &mut anchors);
        assert!(anchors[1].lift > 0.0, "at one moment they tier");
    }

    #[test]
    fn a_chain_of_overlapping_directions_alternates_two_tiers() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        // At one onset words all start at the same x and dynamics are all
        // centred on the same note, so a chain needs a narrow dynamic inside a
        // wide one with words that reach the wide one only: words - wide -
        // narrow, drawn in that order (by height) with the words and the
        // narrow one two places apart.
        let height = |anchor: DirectionAnchor, height: i32| DirectionAnchor {
            source_height: Some(height),
            ..anchor
        };
        let words = height(words_anchor(false), 10);
        let mut wide = height(dynamic_anchor(false), 20);
        wide.kind = DirectionKind::Dynamic("pp".into());
        let mut narrow = height(dynamic_anchor(false), 30);
        narrow.kind = DirectionKind::Dynamic("p".into());
        let words_right = words.x + box_at_origin(&metrics, &words).right;
        let (wide_left, narrow_left) = (
            box_at_origin(&metrics, &wide).left,
            box_at_origin(&metrics, &narrow).left,
        );
        assert!(wide_left < narrow_left, "a wide and a narrow dynamic");
        // The words end half way between the two dynamics' left edges.
        let middle = words_right - (wide_left + narrow_left) * 0.5;
        wide.middle = middle;
        narrow.middle = middle;

        let mut chain = [narrow.clone(), wide.clone(), words.clone()];
        assign_tiers(&metrics, &mut chain);
        let [narrow_lift, wide_lift, words_lift] = chain.map(|anchor| anchor.lift);
        assert_eq!(words_lift, 0.0);
        assert!(wide_lift > 0.0, "the wide dynamic clears the words");
        assert_eq!(narrow_lift, 0.0, "the narrow one shares the words' tier");

        // Three that all overlap one another stack in three tiers.
        let mut stack = [
            height(words_anchor(false), 10),
            height(words_anchor(false), 20),
            height(words_anchor(false), 30),
        ];
        assign_tiers(&metrics, &mut stack);
        assert!(
            stack[0].lift < stack[1].lift && stack[1].lift < stack[2].lift,
            "three tiers: {:?}",
            stack.map(|anchor| anchor.lift)
        );
    }

    /// Five bars of eight eighth notes, each with `dynamics` written below its
    /// first notes, alternating between a two-letter and a one-letter mark.
    /// Five bars on a line put the notes close enough for neighbouring marks'
    /// boxes to touch.
    fn eighths_with_dynamics(dynamics: usize) -> Score {
        let measures = (1..=5)
            .map(|number| {
                let mut measure = Measure::new(number);
                if number == 1 {
                    measure.attributes.clef = Some(Clef::TREBLE);
                    measure.attributes.time = Some(TimeSignature::new(4, 4));
                }
                let mut voice = Voice::new(1);
                for index in 0..8 {
                    let mut chord =
                        Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Eighth));
                    if index < dynamics {
                        let text = if index % 2 == 0 { "sf" } else { "p" };
                        chord.directions = vec![direction(
                            DirectionKind::Dynamic(text.into()),
                            Placement::Below,
                        )];
                    }
                    voice.events.push(Event::Chord(chord));
                }
                measure.voices.push(voice);
                measure
            })
            .collect();
        score_of(vec![part_of("P1", vec![measures])])
    }

    #[test]
    fn dynamics_on_successive_notes_stay_on_one_row() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        for dynamics in [4, 8] {
            let layout = engrave(
                &eighths_with_dynamics(dynamics),
                &font,
                &otofu_font::NominalText,
                &EngraveOptions::default(),
            );
            let (_, marks) = first_staff_marks(&layout);
            let baselines: Vec<f32> = marks
                .into_iter()
                .filter_map(|mark| match &mark.kind {
                    MarkKind::Glyph(glyph) if glyph.role == MarkRole::Direction => {
                        Some(glyph.position.y)
                    }
                    _ => None,
                })
                .collect();
            // "sf" is two glyphs and "p" one.
            assert!(
                baselines.len() >= dynamics * 3 / 2,
                "the first bar is drawn"
            );
            assert!(
                baselines.windows(2).all(|pair| pair[0] == pair[1]),
                "{dynamics} dynamics per bar on successive notes stand on one row: {baselines:?}"
            );
        }
    }

    #[test]
    fn a_tiered_row_opens_its_gap() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.part_gap = 3.0;
        let quarter = TimeSignature::new(1, 4);
        let score_with = |words: Vec<Direction>| {
            let upper = measure_with_chord(
                Clef::TREBLE,
                quarter.clone(),
                Pitch::new(Step::C, 0, 5),
                NoteValue::Quarter,
                Vec::new(),
            );
            let lower = measure_with_chord(
                Clef::TREBLE,
                quarter.clone(),
                Pitch::new(Step::G, 0, 4),
                NoteValue::Quarter,
                words,
            );
            score_of(vec![
                part_of("P1", vec![vec![upper]]),
                part_of("P2", vec![vec![lower]]),
            ])
        };
        let tiers = vec![
            styled_words_at("Allegro", true, Some(50), Placement::Above),
            styled_words_at("dolce", false, Some(30), Placement::Above),
            styled_words_at("espressivo", false, Some(20), Placement::Above),
        ];
        let score = score_with(tiers.clone());
        let single = score_with(tiers[..1].to_vec());

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        let (row_left, _, row_right, _) = direction_box(&system.staves[1], &metrics);
        let upper_bottom =
            bare_ink_bottom_within(&system.staves[0], &metrics, row_left, row_right, 1.0);
        let (outer_top, _) = direction_ink(&system.staves[1], &metrics);
        assert!(
            outer_top >= upper_bottom + DIRECTION_GAP - 1e-3,
            "the outermost tier should stand {DIRECTION_GAP} clear of the staff above, \
             outer_top={outer_top} upper_bottom={upper_bottom}"
        );
        let one_row = engrave(&single, &font, &otofu_font::NominalText, &options);
        assert!(
            boundary_gap(&layout, 1) > boundary_gap(&one_row, 1) + 2.0 * WORDS_SIZE,
            "two more tiers should open the gap by their own height, got {} over {}",
            boundary_gap(&layout, 1),
            boundary_gap(&one_row, 1)
        );
        assert_needs_settled(&score, &options);
    }

    #[test]
    fn a_tiered_row_below_opens_its_gap() {
        let Some(font) = spacing_test_font() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mut options = EngraveOptions::default();
        options.system.part_gap = 3.0;
        let quarter = TimeSignature::new(1, 4);
        let score_with = |words: Vec<Direction>| {
            let upper = measure_with_chord(
                Clef::TREBLE,
                quarter.clone(),
                Pitch::new(Step::G, 0, 4),
                NoteValue::Quarter,
                words,
            );
            let lower = measure_with_chord(
                Clef::TREBLE,
                quarter.clone(),
                Pitch::new(Step::C, 0, 5),
                NoteValue::Quarter,
                Vec::new(),
            );
            score_of(vec![
                part_of("P1", vec![vec![upper]]),
                part_of("P2", vec![vec![lower]]),
            ])
        };
        let tiers = vec![
            styled_words_at("Allegro", true, Some(-80), Placement::Below),
            styled_words_at("dolce", false, Some(-60), Placement::Below),
            styled_words_at("espressivo", false, Some(-50), Placement::Below),
        ];
        let score = score_with(tiers.clone());
        let single = score_with(tiers[..1].to_vec());

        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system = &layout.pages[0].systems[0];
        let (row_left, _, row_right, _) = direction_box(&system.staves[0], &metrics);
        let lower_top = bare_ink_top_within(&system.staves[1], &metrics, row_left, row_right, 1.0);
        let (_, outer_bottom) = direction_ink(&system.staves[0], &metrics);
        assert!(
            outer_bottom + DIRECTION_GAP <= lower_top + 1e-3,
            "the outermost tier should stand {DIRECTION_GAP} clear of the staff below, \
             outer_bottom={outer_bottom} lower_top={lower_top}"
        );
        let one_row = engrave(&single, &font, &otofu_font::NominalText, &options);
        assert!(
            boundary_gap(&layout, 1) > boundary_gap(&one_row, 1) + 2.0 * WORDS_SIZE,
            "two more tiers should open the gap by their own height, got {} over {}",
            boundary_gap(&layout, 1),
            boundary_gap(&one_row, 1)
        );
        assert_needs_settled(&score, &options);
    }
}
