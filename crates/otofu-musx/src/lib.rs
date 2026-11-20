//! Finale `.musx` import for Otofu.
//!
//! A `.musx` file holds Finale's score as EnigmaXML. This crate indexes that
//! XML by the keys its records carry ([`enigma`]) and keeps only the score's
//! own data, never a linked part's, and builds the score from it.

// The passes land one at a time; removed once all of them are in.
#![allow(dead_code)]

mod enigma;
mod entries;
mod marks;
mod score;
mod shapes;
mod spanners;
mod text;

use otofu_format::{Imported, SourceLayout};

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
    marks::expressions(&enigma, &staff_map, &mut score);
    shapes::hairpins(&enigma, &staff_map, &mut score);
    text::lyrics(&enigma, &entry_map, &mut score);
    marks::harmonies(&enigma, &staff_map, &mut score);
    text::title_block(&enigma, &mut score);
    score.assign_ids();
    spanners::gather(&enigma, &entry_map, &mut score);
    Ok(Imported {
        score,
        layout: SourceLayout::default(),
    })
}
