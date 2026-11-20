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
//! # Versions
//!
//! The file carries the version of the format it was written in. An older file
//! is migrated to [`VERSION`] step by step as it is read, and [`Origin`] says
//! that it was. A newer file is not refused: it is read as far as this build
//! can, leaving out what it cannot read, and stops with
//! [`DocumentError::Unreadable`] only where leaving something out would lose
//! music.
//!
//! Saving always writes [`VERSION`]. What a developer does when changing the
//! model, and exactly what a newer file loses, is in
//! `docs/document-versions.md`.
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
pub use source::{apply_source_layout, source_layout_of};

/// The format this build writes.
///
/// A file of an older version is migrated step by step when it is read, and one
/// of a newer version is read as far as this build can.
pub const VERSION: u32 = 7;

/// `STEPS[n - 1]` rewrites a version-`n` document into version `n + 1`'s shape.
///
/// The length is tied to [`VERSION`], so a bump that forgets its step does not
/// compile. A step works on the JSON because the shape it reads is one the
/// current types no longer describe.
const STEPS: [fn(&mut serde_json::Value); (VERSION - 1) as usize] = [
    move_chord_name_offsets,
    unchanged,
    unchanged,
    unchanged,
    unchanged,
    unchanged,
];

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

    /// A document for an imported file: default settings folded with the page
    /// settings the file declared.
    ///
    /// The same folding `otofu save` does when nothing on its command line
    /// says otherwise.
    pub fn imported(imported: otofu_format::Imported) -> Self {
        let mut options = EngraveOptions::default();
        apply_source_layout(&mut options, &imported.layout);
        Self::new(imported.score, options)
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
    /// A document of a newer version is read as far as this build can; see
    /// [`DocumentError::Unreadable`] for where that stops.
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
        let document = match origin {
            Origin::Newer { .. } => read_newer(value, found)?,
            _ => serde_json::from_value(value)?,
        };
        Ok(Opened { document, origin })
    }

    /// [`read`](Self::read), then the checks an engraver needs.
    ///
    /// What comes back is checked before it is handed over: this is the
    /// boundary where a bad file should be caught, rather than the engraver.
    pub fn open(json: &str) -> Result<Opened, DocumentError> {
        let mut opened = Self::read(json)?;
        if let Origin::Newer { .. } = opened.origin {
            // Leaving out what could not be read can strand a tie on a note
            // that is gone, or empty a chord. Refusing that would contradict
            // reading it as far as possible, and `repair` leaves nothing for
            // `lint` to find.
            repair(&mut opened.document.score);
        } else {
            let problems = check::lint(&opened.document.score);
            if !problems.is_empty() {
                return Err(DocumentError::Invalid(problems));
            }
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

/// A step for a purely additive change: a field, variant or marking whose
/// absence in an older file means what it always meant. The bump still matters,
/// because it is what makes an older build read the newer file best-effort and
/// warn, instead of refusing it or dropping the new data on its next save.
fn unchanged(_: &mut serde_json::Value) {}

/// Deserialises a document of a newer version, leaving out what this build
/// cannot read.
///
/// Each failure names where it happened. Where that is a marking, an element of
/// a list of markings, it is removed; where it is a setting or a field with a
/// default, the field is removed and falls back to it. A field with no default
/// fails again one level up, so the removal moves outward until it reaches
/// something that may be left out. It stops, as [`DocumentError::Unreadable`],
/// at anything that would change what music there is or how long a bar is:
/// removing it would succeed, because those lists and the metre have defaults,
/// and would silently empty or rebar the score.
fn read_newer(mut value: serde_json::Value, found: u32) -> Result<Document, DocumentError> {
    use serde_path_to_error::Segment;

    let to_pointer = |tokens: &[String]| -> String {
        tokens
            .iter()
            .map(|token| format!("/{}", token.replace('~', "~0").replace('/', "~1")))
            .collect()
    };
    let unreadable = |tokens: &[String]| DocumentError::Unreadable {
        found,
        understood: VERSION,
        at: to_pointer(tokens),
    };

    loop {
        let error = match serde_path_to_error::deserialize::<_, Document>(&value) {
            Ok(document) => return Ok(document),
            Err(error) => error,
        };
        let mut at = Vec::new();
        for segment in error.path().iter() {
            match segment {
                Segment::Seq { index } => at.push(index.to_string()),
                Segment::Map { key } => at.push(key.clone()),
                Segment::Enum { variant } => at.push(variant.clone()),
                _ => return Err(unreadable(&at)),
            }
        }
        // Without this, a path that leads nowhere would remove nothing and
        // fail the same way for ever.
        if value.pointer(&to_pointer(&at)).is_none() {
            return Err(unreadable(&at));
        }

        // Settles on one spot to remove, moving to the list's own key where an
        // index is in a list that is not a list of markings.
        loop {
            let Some((last, parent)) = at.split_last() else {
                return Err(unreadable(&at));
            };
            let container = value
                .pointer_mut(&to_pointer(parent))
                .expect("the parent of a path that resolves resolves");
            let in_score = at[0] == "score";
            match container {
                serde_json::Value::Array(items) => match parent.last().map(String::as_str) {
                    Some("parts" | "staves" | "measures" | "voices" | "events") if in_score => {
                        return Err(unreadable(&at));
                    }
                    Some(
                        "notes" | "graces" | "directions" | "articulations" | "lyrics" | "degrees"
                        | "spanners",
                    ) if in_score => {
                        items.remove(last.parse().expect("an array is reached by an index"));
                        break;
                    }
                    // `groups` is also a list of numbers inside a metre, which
                    // must not lose any.
                    Some("groups") if parent == ["score", "groups"] => {
                        items.remove(last.parse().expect("an array is reached by an index"));
                        break;
                    }
                    _ => {
                        at.pop();
                    }
                },
                serde_json::Value::Object(fields) => {
                    let structural = in_score
                        && matches!(
                            last.as_str(),
                            "parts" | "staves" | "measures" | "voices" | "events"
                        );
                    // Removing a measure's metre would make it inherit the
                    // previous one's.
                    let metre =
                        last == "time" && parent.last().is_some_and(|key| key == "attributes");
                    if structural || metre {
                        return Err(unreadable(&at));
                    }
                    fields.remove(last);
                    break;
                }
                _ => return Err(unreadable(&at)),
            }
        }
    }
}
