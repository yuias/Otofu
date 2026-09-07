//! MusicXML import for Otofu.
//!
//! Reads MusicXML 4.x `score-partwise` documents into [`otofu_model::Score`].
//! The reader keeps what a user could edit — pitches, written durations,
//! voices, clefs, keys, metres, barlines and the beaming as written — and drops
//! the layout a MusicXML file carries, such as positions, stem lengths and
//! spacing, because the engraver recomputes all of those.
//!
//! ```
//! # fn main() -> Result<(), otofu_musicxml::MusicXmlError> {
//! let xml = r#"<score-partwise version="4.0">
//!   <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
//!   <part id="P1"><measure number="1">
//!     <attributes><divisions>1</divisions></attributes>
//!     <note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration></note>
//!   </measure></part>
//! </score-partwise>"#;
//! let score = otofu_musicxml::parse_score(xml)?;
//! assert_eq!(score.parts[0].name.as_deref(), Some("Piano"));
//! # Ok(())
//! # }
//! ```
//!
//! # What the reader does not do yet
//!
//! * `score-timewise` documents are rejected with
//!   [`MusicXmlError::TimewiseNotSupported`]; converting between the two
//!   layouts is planned separately.
//! * Onsets are not reconstructed. `<backup>` and `<forward>` are read for
//!   validation only, and events are appended to their voice in source order.
//!   That is right for the usual shape, where `<backup>` returns to the start
//!   of the measure before the next voice begins, but a voice that starts in
//!   the middle of a measure loses its offset because the model has no way to
//!   express a gap.
//! * Grace notes are ignored: they have no written length, and every event in
//!   the model occupies musical time.
//! * Unpitched percussion notes are ignored, since the model spells pitch only.
//! * `<divisions>` must be a whole number, although MusicXML permits a decimal.
//! * A full-measure rest without a `<type>` takes the longest note value that
//!   fits its tick count, so a bar of 3/4 yields a half rest carrying
//!   `full_measure`; the flag, not the value, is what the engraver draws.
//! * A file whose durations were captured from a performance, not notated,
//!   imports with visibly wrong note values: a value recovered from an
//!   unquantised tick count is only as good as that tick count, and
//!   quantisation does not exist yet.
//!
//! Anything else the reader does not understand is skipped rather than
//! rejected, so unknown or future elements do not fail an import. Malformed XML
//! and documents that cannot be interpreted at all are errors.

mod convert;
mod error;
mod spanner;
mod tree;

use std::path::Path;

use otofu_model::Score;

pub use error::MusicXmlError;

/// Reads a MusicXML document held in memory.
///
/// # Errors
///
/// Returns an error if the XML is malformed, if the document is not a
/// `score-partwise` score, if it contains a duration that cannot be
/// interpreted, or if a note gives no length at all.
pub fn parse_score(xml: &str) -> Result<Score, MusicXmlError> {
    // A byte order mark survives a UTF-8 decode and would otherwise be read as
    // character data in front of the root element.
    let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let root = tree::parse_document(xml)?;
    let mut score = convert::score_from_root(&root)?;
    spanner::prune_unmatched(&mut score);
    // Nothing outside the model should ever see an unassigned id, and this is
    // the last thing to touch the score before it leaves.
    score.assign_ids();
    Ok(score)
}

/// Reads a MusicXML document from an uncompressed `.musicxml` or `.xml` file.
///
/// Compressed `.mxl` containers are not unpacked; extract the contained score
/// first.
///
/// # Errors
///
/// Returns an error if the file cannot be read, or for any reason
/// [`parse_score`] does.
pub fn read_file(path: &Path) -> Result<Score, MusicXmlError> {
    let xml = std::fs::read_to_string(path)?;
    parse_score(&xml)
}
