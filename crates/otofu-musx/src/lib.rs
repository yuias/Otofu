//! Finale `.musx` import for Otofu.
//!
//! A `.musx` file holds Finale's score as EnigmaXML. This crate indexes that
//! XML by the keys its records carry ([`enigma`]) and keeps only the score's
//! own data, never a linked part's, and builds the score from it.
//!
//! Reading only: [`Musx`] writes nothing, and `.mus` (Finale before `.musx`) is
//! not read. The registry offers this crate only when its `musx` feature is on,
//! which no default build has. What is read, what is skipped and where the
//! format's facts came from is in `docs/musx-import.md`.
//!
//! ```
//! use otofu_format::Format;
//!
//! assert_eq!(otofu_musx::FORMAT.reads(), ["musx"]);
//! assert!(otofu_musx::FORMAT.writes().is_empty());
//! // Bytes that are not a zip archive are refused, not guessed at.
//! assert!(otofu_musx::read_musx(b"not a score").is_err());
//! ```

mod container;
mod drums;
mod enigma;
mod entries;
mod instruments;
mod layout;
mod marks;
mod score;
mod shapes;
mod spanners;
mod text;

use otofu_format::{Format, FormatError, Imported};

use crate::enigma::Enigma;

/// Why a file could not be read as Finale notation.
#[derive(Debug, thiserror::Error)]
pub enum MusxError {
    /// The bytes are not a `.musx` container.
    #[error("not a Finale .musx file: {0}")]
    NotMusx(String),
    /// The score data is not well-formed XML.
    #[error("the score data is not valid XML: {0}")]
    Xml(#[from] quick_xml::Error),
    /// The score data is not text.
    #[error("the score data is not UTF-8 text")]
    Encoding,
    /// The XML is not EnigmaXML.
    #[error("the score data is not EnigmaXML: its root is <{0}>, not <finale>")]
    NotEnigma(String),
    /// The score has nothing to read.
    #[error("the file holds no staff or no measure")]
    Empty,
}

/// Reads decoded EnigmaXML: the text inside a `.musx`'s `score.dat`.
///
/// # Errors
///
/// [`MusxError::Xml`] for malformed XML, [`MusxError::NotEnigma`] when the root
/// is not `<finale>`, and [`MusxError::Empty`] when the score lists no staff or
/// holds no measure.
pub fn read_enigma(xml: &str) -> Result<Imported, MusxError> {
    let enigma = Enigma::parse(xml)?;
    let (mut score, staff_map) = score::skeleton(&enigma)?;
    let entry_map = entries::fill(&enigma, &staff_map, &mut score);
    marks::articulations(&enigma, &entry_map, &mut score);
    // The expressions are read before the layout, and their sizes need its
    // scale.
    let scale = layout::staff_space(&enigma).map(|space| space / layout::EVPU_PER_SPACE);
    marks::expressions(&enigma, &staff_map, &entry_map, scale, &mut score);
    shapes::hairpins(&enigma, &staff_map, &mut score);
    shapes::lines(&enigma, &staff_map, &entry_map, scale, &mut score);
    text::lyrics(&enigma, &entry_map, &mut score);
    marks::harmonies(&enigma, &staff_map, &mut score);
    text::title_block(&enigma, &mut score);
    score.assign_ids();
    spanners::gather(&enigma, &staff_map, &entry_map, &mut score);
    let layout = layout::read(&enigma, &staff_map, &mut score);
    Ok(Imported { score, layout })
}

/// Reads the bytes of a `.musx` file.
///
/// # Errors
///
/// [`MusxError::NotMusx`] when the bytes are not a zip archive with a
/// `score.dat` that gunzips, [`MusxError::Encoding`] when the score data is not
/// UTF-8, and the errors of [`read_enigma`] for the text inside.
pub fn read_musx(bytes: &[u8]) -> Result<Imported, MusxError> {
    read_enigma(&container::score_text(bytes)?)
}

/// Finale `.musx` files: read-only.
pub struct Musx;

/// The one [`Musx`] a registry holds.
pub static FORMAT: Musx = Musx;

impl Format for Musx {
    fn id(&self) -> &'static str {
        "musx"
    }

    fn name(&self) -> &'static str {
        "Finale"
    }

    fn reads(&self) -> &'static [&'static str] {
        &["musx"]
    }

    fn read(&self, bytes: &[u8]) -> Result<Imported, FormatError> {
        Ok(read_musx(bytes)?)
    }
}
