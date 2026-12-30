//! Otofu's engraving engine.
//!
//! Engraving turns a score — which says only what the music *is* — into page
//! geometry that says where every mark goes. It is deliberately a pure
//! function of the score, the fonts it will be set in and a set of options:
//! the same score engraved twice at the same settings gives byte-identical
//! output, which is what makes visual regression testing possible.
//!
//! ```no_run
//! use otofu_engrave::{EngraveOptions, engrave, to_drawlist};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let assets = otofu_font::assets_dir().expect("music font assets");
//! let font = otofu_font::SmuflFont::load_bravura(&assets)?;
//! let score = otofu_model::Score::new();
//! // What the text will be set in, so that room can be left for it. A caller
//! // with no text fonts to hand passes `NominalText` and gets an estimate.
//! let text = otofu_font::NominalText;
//! let layout = engrave(&score, &font, &text, &EngraveOptions::default());
//! let drawing = to_drawlist(&layout, &font);
//! # let _ = drawing;
//! # Ok(())
//! # }
//! ```
//!
//! # What is engraved so far
//!
//! Staves, clefs, key and time signatures, noteheads, accidentals,
//! augmentation dots, ledger lines, stems, flags, beams, ties, rests and
//! barlines, laid out with logarithmic horizontal spacing, justified systems
//! and automatic line and page breaks that fill the page. A part spanning
//! several staves is braced, and its barlines run between them. Chords whose
//! notes stand a second apart straddle the stem, and tuplets carry a number
//! and, unless the beam already shows their extent, a bracket.
//!
//! Beaming follows the source when it states one and is reconstructed from the
//! metre otherwise, which is what most files need.
//!
//! Slurs, lyrics, dynamics, words, hairpins and pedal marks are drawn; a key
//! signature cancels what the one before it wrote; parts are named beside the
//! first system and abbreviated after it; and consecutive measures silent on
//! every staff are gathered into a multi-measure rest.
//!
//! Not yet: a tie, slur or hairpin whose two ends sit on different staves of
//! one part. Ends are paired within a staff, so such a curve is drawn as two
//! stubs pointing at nothing.

mod bar_style;
pub mod beam;
pub mod field;
mod harmony;
pub mod hit;
pub mod key;
pub mod layout;
pub mod metrics;
pub mod overlap;
pub mod paint;
pub mod place;
pub mod plan;
mod skyline;
pub mod spacing;
pub mod staffpos;
pub mod tuplet;

pub use field::{FieldLine, chord_name_line, verse_line};
pub use hit::{Target, at, bounds, targets};
pub use layout::{
    Attached, Layout, Mark, MarkKind, MarkRole, Marks, MeasureLayout, PageLayout, PathMark, Source,
    StaffLayout, SystemLayout,
};
pub use paint::{to_drawlist, to_items};
pub use place::{Spot, spot};
pub use plan::{
    BrokenWordHyphen, CueStyle, EndingStyle, EngraveOptions, FloorSource, GapFloors, GraceStyle,
    HeadingStyle, HideEmptyStaves, LeftOpenEnding, LineStyle, Lone, LyricStyle, Margins,
    MeasureNumberStyle, MeasureNumbers, MeasureReport, MeasureWidthMode, Overflow, PageStyle,
    PartNameStyle, PartNames, Parts, RestStyle, SpacingReport, StaffStyle, StepReport,
    SystemBreaks, SystemReport, SystemStyle, SystemsPerPage, cap_height_to_points, engrave,
    kept_systems, points_to_cap_height, source_pages, spacing_report,
};
pub use spacing::{Clearance, Spacing, SpacingRule};
