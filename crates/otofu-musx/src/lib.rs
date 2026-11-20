//! Finale `.musx` import for Otofu.
//!
//! A `.musx` file holds Finale's score as EnigmaXML. This crate indexes that
//! XML by the keys its records carry ([`enigma`]) and keeps only the score's
//! own data, never a linked part's.

// The passes land one at a time; removed once all of them are in.
#![allow(dead_code)]

mod enigma;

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
