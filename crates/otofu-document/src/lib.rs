//! Otofu's own save format.
//!
//! A document is a score and the settings it is engraved with, in one file.
//! They travel together because they belong together: two files that can be
//! separated are two files that will be, and a score whose page size lives
//! somewhere else opens looking wrong.
//!
//! ```
//! use otofu_document::Document;
//! # fn main() -> Result<(), otofu_document::DocumentError> {
//! // A score built by hand carries no ids until it is adopted, and a
//! // document without them is one this crate refuses to read back.
//! let mut score = otofu_model::Score::new();
//! score.assign_ids();
//! let document = Document::new(score, Default::default());
//! let saved = document.to_json();
//! let read = Document::from_json(&saved)?;
//! assert_eq!(read.score, document.score);
//! # Ok(())
//! # }
//! ```
//!
//! # What the file looks like
//!
//! `serde`'s defaults over the model and [`EngraveOptions`], so the file's
//! shape is the model's shape and a field added to one appears in the other.
//! That is deliberate rather than accidental: it keeps a second description of
//! the model from existing anywhere it could drift from the first. [`VERSION`]
//! is what makes it safe — this is the program's own save file, not a
//! published interchange format, and the version number is the licence to
//! change it.
//!
//! # What is not written
//!
//! Ids are, because a spanner names its ends by one and a file that dropped
//! them would lose every tie and slur in the score. The counter that hands them
//! out is not: it is one past the largest id in the file, so writing it down
//! would only let a file disagree with itself, and the way it would disagree is
//! by handing out an id twice.

use otofu_engrave::EngraveOptions;
use otofu_model::Score;
use serde::{Deserialize, Serialize};

mod check;
mod repair;
mod source;

pub use check::{DocumentError, Problem, Trouble, lint, pointer};
pub use repair::{Done, Repair, repair};
pub use source::apply_source_layout;

/// The format this build reads and writes.
///
/// Checked before anything else is read. A file from a version this build does
/// not know is refused rather than guessed at, and there is no migration
/// machinery until there is a version to migrate from.
pub const VERSION: u32 = 1;

/// A score and the settings it is engraved with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub version: u32,
    pub score: Score,
    pub options: EngraveOptions,
}

impl Document {
    /// A document of this build's version.
    pub fn new(score: Score, options: EngraveOptions) -> Self {
        Self {
            version: VERSION,
            score,
            options,
        }
    }

    /// Writes the document as indented JSON.
    ///
    /// Indented because a save file that a person can read is one they can
    /// diff, and while the model is still moving that is worth more than the
    /// bytes. Serialising cannot fail: every type in the document is a plain
    /// tree of data with no map keyed by anything but a string.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a score is plain data")
    }

    /// Reads a document, refusing one this build cannot trust.
    ///
    /// The version is checked before the rest is interpreted, and what comes
    /// back is checked before it is handed over: this is the boundary where a
    /// bad file should be caught, rather than the engraver.
    pub fn from_json(json: &str) -> Result<Self, DocumentError> {
        let version: Versioned = serde_json::from_str(json)?;
        if version.version != VERSION {
            return Err(DocumentError::Version {
                found: version.version,
                understood: VERSION,
            });
        }
        let mut value: serde_json::Value = serde_json::from_str(json)?;
        move_chord_name_offsets(&mut value);
        let mut document: Self = serde_json::from_value(value)?;
        let problems = check::lint(&document.score);
        if !problems.is_empty() {
            return Err(DocumentError::Invalid(problems));
        }
        // The counter is not in the file; `assign_ids` recovers it from the
        // ids that are, and mints nothing, since everything already has one.
        document.score.assign_ids();
        Ok(document)
    }
}

/// Moves a chord name's offset from inside the chord name to its direction.
///
/// Documents saved before the offset became a field of every direction kept it
/// in the chord name, and the current model would ignore it there, snapping
/// an off-beat chord name onto its event. A direction that already has an
/// offset of its own keeps it.
fn move_chord_name_offsets(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(direction) => {
            let old = direction
                .get_mut("kind")
                .and_then(|kind| kind.get_mut("Harmony"))
                .and_then(serde_json::Value::as_object_mut)
                .and_then(|harmony| harmony.remove("offset"));
            if let Some(old) = old {
                direction.entry("offset").or_insert(old);
            }
            direction.values_mut().for_each(move_chord_name_offsets);
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(move_chord_name_offsets),
        _ => {}
    }
}

/// Just enough of a document to read its version.
///
/// Read first and on its own, so that a file from a later version is refused
/// for being one rather than for whatever it holds that this build cannot
/// parse.
#[derive(Deserialize)]
struct Versioned {
    version: u32,
}
