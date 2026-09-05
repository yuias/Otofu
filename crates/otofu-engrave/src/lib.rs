//! Otofu's engraving engine.
//!
//! Engraving turns a score — which says only what the music *is* — into page
//! geometry that says where every mark goes. It is deliberately a pure
//! function of the score, the music font and a set of options: the same score
//! engraved twice at the same settings gives byte-identical output, which is
//! what makes visual regression testing possible.
//!
//! ```no_run
//! use otofu_engrave::{EngraveOptions, engrave, to_drawlist};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let assets = otofu_font::assets_dir().expect("music font assets");
//! let font = otofu_font::SmuflFont::load_bravura(&assets)?;
//! let score = otofu_model::Score::new();
//! let layout = engrave(&score, &font, &EngraveOptions::default());
//! let drawing = to_drawlist(&layout, &font);
//! # let _ = drawing;
//! # Ok(())
//! # }
//! ```
//!
//! # What is engraved so far
//!
//! Staves, clefs, key and time signatures, noteheads, accidentals,
//! augmentation dots, ledger lines, stems, flags, rests and barlines, laid out
//! with logarithmic horizontal spacing, justified systems and automatic line
//! and page breaks.
//!
//! Not yet: beams (so consecutive short notes each keep their own flag), ties
//! and slurs, tuplet brackets, chord seconds offset across the stem, key
//! signature cancellation, and lyrics.

pub mod key;
pub mod layout;
pub mod metrics;
pub mod paint;
pub mod plan;
pub mod spacing;
pub mod staffpos;

pub use layout::{Layout, Mark, MarkRole, MeasureLayout, PageLayout, StaffLayout, SystemLayout};
pub use paint::to_drawlist;
pub use plan::{EngraveOptions, Margins, engrave};
pub use spacing::Spacing;
