//! Errors reported while reading a MusicXML document.

/// Everything that can go wrong while reading MusicXML.
#[derive(Debug, thiserror::Error)]
pub enum MusicXmlError {
    /// The document is not well-formed XML.
    #[error("malformed XML: {0}")]
    Xml(#[from] quick_xml::Error),

    /// The file could not be read from disk.
    #[error("could not read the MusicXML file: {0}")]
    Io(#[from] std::io::Error),

    /// The document contains no element at all.
    #[error("the document has no root element")]
    EmptyDocument,

    /// The document ends while an element is still open.
    #[error("the document ends inside <{element}>")]
    UnexpectedEof {
        /// Name of the innermost element left open.
        element: String,
    },

    /// The root element is neither `score-partwise` nor `score-timewise`.
    #[error("unexpected root element <{0}>, expected <score-partwise>")]
    UnexpectedRoot(String),

    /// The document is a `score-timewise` score, which this crate cannot read.
    ///
    /// The two layouts hold the same music in a different nesting order, so a
    /// converter is planned; until then such documents must be converted with
    /// an external tool.
    #[error(
        "score-timewise documents are not supported yet; convert the document to score-partwise first"
    )]
    TimewiseNotSupported,

    /// An element that must hold a number holds something else.
    #[error("<{element}> has an invalid value {value:?}")]
    InvalidValue {
        /// Name of the offending element.
        element: String,
        /// The text that could not be interpreted.
        value: String,
    },

    /// A `<duration>` was found before the part declared its `<divisions>`,
    /// which leaves the tick count meaningless.
    #[error("part {part:?} uses <duration> before declaring <divisions>")]
    MissingDivisions {
        /// Identifier of the part being read.
        part: String,
    },

    /// A note carries no `<duration>` and no `<type>` this crate recognises,
    /// so nothing is left to recover a written length from.
    #[error("part {part:?} contains a <note> with no <duration> and no recognised <type>")]
    NoteWithoutLength {
        /// Identifier of the part being read.
        part: String,
    },
}
