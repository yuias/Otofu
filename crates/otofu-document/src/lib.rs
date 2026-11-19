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

use std::cmp::Ordering;

use otofu_engrave::EngraveOptions;
use otofu_model::Score;
use serde::{Deserialize, Serialize};

mod check;
mod repair;
mod source;

pub use check::{DocumentError, Problem, Trouble, lint, pointer};
pub use repair::{Done, Repair, repair};
pub use source::apply_source_layout;

/// The format this build writes.
///
/// A file of an older version is migrated step by step when it is read, and one
/// of a newer version is read as far as this build can.
pub const VERSION: u32 = 2;

/// `STEPS[n - 1]` rewrites a version-`n` document into version `n + 1`'s shape.
///
/// The length is tied to [`VERSION`], so a bump that forgets its step does not
/// compile. A step works on the JSON because the shape it reads is one the
/// current types no longer describe.
const STEPS: [fn(&mut serde_json::Value); (VERSION - 1) as usize] = [move_chord_name_offsets];

/// Which version of the format a document was read from, against this build's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Origin {
    Current,
    /// Migrated on reading. Saving it writes [`VERSION`].
    Older {
        version: u32,
    },
    /// Read as far as this build could. Saving it writes [`VERSION`].
    Newer {
        version: u32,
    },
}

/// A document as read from a file, and which version that file was.
///
/// `document.version` is always [`VERSION`]; the file's own number is in
/// `origin`.
#[derive(Debug, Clone)]
pub struct Opened {
    pub document: Document,
    pub origin: Origin,
}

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

    /// Parses a document, migrates it to this build's version and
    /// deserialises it. Does not check the score.
    ///
    /// For `otofu lint` and `otofu fix`, which exist to look at a broken score.
    pub fn read(json: &str) -> Result<Opened, DocumentError> {
        let mut value: serde_json::Value = serde_json::from_str(json)?;
        let found = value
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .and_then(|version| u32::try_from(version).ok())
            .filter(|&version| version >= 1)
            .ok_or(DocumentError::NotADocument)?;
        let origin = match found.cmp(&VERSION) {
            Ordering::Equal => Origin::Current,
            Ordering::Less => Origin::Older { version: found },
            Ordering::Greater => Origin::Newer { version: found },
        };
        for step in &STEPS[found.min(VERSION) as usize - 1..] {
            step(&mut value);
        }
        // What makes a re-saved older or newer file carry this build's number.
        // Indexing is safe: only an object has a `version` to have found.
        value["version"] = VERSION.into();
        let document = serde_json::from_value(value)?;
        Ok(Opened { document, origin })
    }

    /// [`read`](Self::read), then the checks an engraver needs.
    ///
    /// What comes back is checked before it is handed over: this is the
    /// boundary where a bad file should be caught, rather than the engraver.
    pub fn open(json: &str) -> Result<Opened, DocumentError> {
        let mut opened = Self::read(json)?;
        let problems = check::lint(&opened.document.score);
        if !problems.is_empty() {
            return Err(DocumentError::Invalid(problems));
        }
        // The counter is not in the file; `assign_ids` recovers it from the
        // ids that are, and mints nothing, since everything already has one.
        opened.document.score.assign_ids();
        Ok(opened)
    }

    /// [`open`](Self::open), without the origin.
    pub fn from_json(json: &str) -> Result<Self, DocumentError> {
        Self::open(json).map(|opened| opened.document)
    }
}

/// The step from version 1 to 2: moves a chord name's offset from inside the
/// chord name to its direction.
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
