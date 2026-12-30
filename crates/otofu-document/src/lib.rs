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
//! let saved = document.to_file();
//! let read = Document::from_json(&Document::file_text(&saved)?)?;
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

use otofu_engrave::{EngraveOptions, Parts, source_pages};
use otofu_model::{Id, Score};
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
pub const VERSION: u32 = 27;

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
    unchanged,
    rehearsal_boxed_to_enclosure,
    name_parts_by_id,
    unchanged,
    unchanged,
    unchanged,
    list_verse_baselines,
    unchanged,
    unchanged,
    unchanged,
    make_breaks_the_scores_own,
    unchanged,
    unchanged,
    unchanged,
    unchanged,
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
    /// Settings for parts engraved on their own, where the user changed them
    /// from what `EngraveOptions::for_part` derives from `options`. Each entry
    /// names its one part in `parts`. A part with no entry follows the score's
    /// settings as they change. A document read from a file holds only entries
    /// of parts it has, as [`kept_layouts`] decides.
    #[serde(default)]
    pub part_layouts: Vec<EngraveOptions>,
    /// The instrument and volume the user chose for a part, where they differ
    /// from the default. Each part has at most one entry, and a document read
    /// from a file holds only entries of parts it has, as [`kept_sounds`] decides.
    /// A hand-built document is written as it is.
    #[serde(default, deserialize_with = "read_sounds")]
    pub sounds: Vec<Sound>,
}

/// What the user chose for a part's sound.
///
/// Only a choice is stored: a part without an entry sounds as its instrument
/// or else its name says (the General MIDI program the player picks from
/// them) at 0 dB. An entry follows the part by its id, so it survives the
/// parts being reordered.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Sound {
    pub part: Id,
    /// A General MIDI program, 0 to 127. `None` leaves it to the part's
    /// instrument or name, which is not the same as choosing the program they
    /// would give: that choice stays when the part is renamed.
    pub program: Option<u8>,
    /// The volume against the default, in decibels, from [`Sound::MIN_GAIN_DB`]
    /// to [`Sound::MAX_GAIN_DB`].
    pub gain_db: f32,
}

impl Sound {
    /// The last General MIDI program.
    pub const MAX_PROGRAM: u8 = 127;
    /// The volume is MIDI controller 7, which the default sets to 100 of at
    /// most 127, so a part can be raised by 4.1 dB at most.
    pub const MAX_GAIN_DB: f32 = 4.0;
    /// Three of 127 on that controller. Further down a part is inaudible next
    /// to the others, and silence is what mute is for.
    pub const MIN_GAIN_DB: f32 = -60.0;

    /// The default sound of `part`: what a part without an entry has.
    pub fn new(part: Id) -> Self {
        Self {
            part,
            program: None,
            gain_db: 0.0,
        }
    }

    pub fn is_default(&self) -> bool {
        self.program.is_none() && self.gain_db == 0.0
    }

    /// This sound with a program above 127 taken as not chosen, a gain that is
    /// not a number as 0 dB, and any other gain held to the range.
    pub fn checked(self) -> Self {
        Self {
            program: self.program.filter(|&program| program <= Self::MAX_PROGRAM),
            gain_db: if self.gain_db.is_nan() {
                0.0
            } else {
                self.gain_db.clamp(Self::MIN_GAIN_DB, Self::MAX_GAIN_DB)
            },
            ..self
        }
    }
}

/// The entries of `sounds` that are worth keeping in a document of `score`: the
/// first for each part, made to fit the range, and only for a part of the score
/// and where it differs from the default.
///
/// This is where the entries of a part that has gone are dropped, when a file
/// is read and when a document is written. An id is never handed out twice in
/// a session, but the counter is rebuilt from the file, so an entry left for a
/// part that is no longer there could be found by a new part after reopening.
pub fn kept_sounds(sounds: &[Sound], score: &Score) -> Vec<Sound> {
    let mut seen = Vec::new();
    sounds
        .iter()
        .map(|sound| sound.checked())
        .filter(|sound| {
            let first = !seen.contains(&sound.part);
            seen.push(sound.part);
            first
        })
        .filter(|sound| !sound.is_default() && score.parts.iter().any(|p| p.id == sound.part))
        .collect()
}

/// The layouts of `layouts` that are worth keeping in a document of `score`:
/// all but those of a part that has gone, for the reason [`kept_sounds`] gives.
pub fn kept_layouts(layouts: &[EngraveOptions], score: &Score) -> Vec<EngraveOptions> {
    let held = |id: &Id| score.parts.iter().any(|part| part.id == *id);
    layouts
        .iter()
        .filter(|layout| !matches!(&layout.parts, Parts::Only(ids) if !ids.iter().all(held)))
        .cloned()
        .collect()
}

/// Reads the list one entry at a time, so that a value from a file that does not
/// fit its type costs that value, not the score: an entry with no part is
/// dropped, and a program that is not a byte or a gain that is not a number
/// reads as not chosen. A list that is not a list is empty. Range and
/// duplicates are for [`kept_sounds`], which reading ends with.
fn read_sounds<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<Sound>, D::Error> {
    use serde_json::Value;

    let value = Value::deserialize(deserializer)?;
    Ok(value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some(Sound {
                part: Id::deserialize(entry.get("part")?).ok()?,
                program: entry
                    .get("program")
                    .and_then(Value::as_u64)
                    .and_then(|program| u8::try_from(program).ok()),
                // A gain that does not fit an `f32` reads as infinite, which
                // `checked` holds to the range.
                gain_db: entry
                    .get("gain_db")
                    .and_then(Value::as_f64)
                    .map_or(0.0, |gain| gain as f32),
            })
        })
        .collect())
}

/// The settings `part` is engraved with on its own: the first entry of
/// `layouts` whose `parts` is `Parts::Only(vec![part])`, else
/// `options.for_part(part)`.
pub fn part_options(
    options: &EngraveOptions,
    layouts: &[EngraveOptions],
    part: Id,
) -> EngraveOptions {
    layouts
        .iter()
        .find(|layout| matches!(&layout.parts, Parts::Only(ids) if ids.as_slice() == [part]))
        .cloned()
        .unwrap_or_else(|| options.for_part(part))
}

impl Document {
    /// A document of this build's version.
    pub fn new(score: Score, options: EngraveOptions) -> Self {
        Self {
            version: VERSION,
            score,
            options,
            part_layouts: Vec::new(),
            sounds: Vec::new(),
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
        if imported.layout.states_pages {
            options.page.source_pages = source_pages(&imported.score);
        }
        Self::new(imported.score, options)
    }

    /// Writes the document as indented JSON, the text the front ends pass to
    /// [`open`](Self::open). [`to_file`](Self::to_file) writes the same fields
    /// without the indentation, compressed.
    ///
    /// Serialising cannot fail: every type in the document is a plain tree of
    /// data with no map keyed by anything but a string.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a score is plain data")
    }

    /// Writes the document as a `.otofu` file: compact JSON in a zstd frame.
    ///
    /// Indented JSON runs to megabytes for a long piece, and indentation is
    /// most of that; `zstd -d` gives back JSON a person can read. The encoder
    /// is pure Rust so that every build, wasm included, writes the same bytes.
    pub fn to_file(&self) -> Vec<u8> {
        let json = serde_json::to_vec(self).expect("a score is plain data");
        ruzstd::encoding::compress_to_vec(
            json.as_slice(),
            ruzstd::encoding::CompressionLevel::Fastest,
        )
    }

    /// The JSON text of a `.otofu` file, decompressed if [`to_file`](Self::to_file)
    /// wrote it, as is if it is a plain JSON file from an older build.
    pub fn file_text(bytes: &[u8]) -> Result<String, DocumentError> {
        // zstd's frame magic, 0xFD2FB528 little-endian. JSON cannot start with
        // it, so a plain file is never mistaken for a compressed one.
        const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];
        // Far above any score (a 200-bar piano sonata is 3 MB), and low
        // enough that a hostile frame cannot exhaust a browser tab's memory.
        const MAX_TEXT: u64 = 256 << 20;
        let bytes = if bytes.starts_with(&ZSTD_MAGIC) {
            let undecodable =
                |error: &dyn std::fmt::Display| DocumentError::Undecodable(error.to_string());
            let decoder =
                ruzstd::decoding::StreamingDecoder::new(bytes).map_err(|e| undecodable(&e))?;
            let mut text = Vec::new();
            std::io::Read::read_to_end(&mut std::io::Read::take(decoder, MAX_TEXT + 1), &mut text)
                .map_err(|e| undecodable(&e))?;
            if text.len() as u64 > MAX_TEXT {
                return Err(undecodable(&"the document is larger than 256 MiB"));
            }
            text
        } else {
            bytes.to_vec()
        };
        String::from_utf8(bytes).map_err(|_| DocumentError::NotText)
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
        let mut document: Document = match origin {
            Origin::Newer { .. } => read_newer(value, found)?,
            _ => serde_json::from_value(value)?,
        };
        document.sounds = kept_sounds(&document.sounds, &document.score);
        document.part_layouts = kept_layouts(&document.part_layouts, &document.score);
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

/// Version 8 stored a rehearsal mark's `boxed` flag, where 9 stores the shape of
/// its enclosure. A box was the only shape drawn, so `true` becomes a rectangle.
fn rehearsal_boxed_to_enclosure(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(object) => {
            if let Some(mark) = object
                .get_mut("Rehearsal")
                .and_then(serde_json::Value::as_object_mut)
                && let Some(boxed) = mark.remove("boxed")
            {
                let shape = if boxed == serde_json::Value::Bool(false) {
                    "None"
                } else {
                    "Rectangle"
                };
                mark.insert("enclosure".to_owned(), shape.into());
            }
            object.values_mut().for_each(rehearsal_boxed_to_enclosure);
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(rehearsal_boxed_to_enclosure),
        _ => {}
    }
}

/// Version 9 named the parts an engraving covers by position, 10 by id. An
/// index past the last part is dropped.
fn name_parts_by_id(value: &mut serde_json::Value) {
    let ids: Vec<serde_json::Value> = value
        .pointer("/score/parts")
        .and_then(serde_json::Value::as_array)
        .map(|parts| parts.iter().map(|part| part["id"].clone()).collect())
        .unwrap_or_default();
    if let Some(only) = value
        .pointer_mut("/options/parts/Only")
        .and_then(serde_json::Value::as_array_mut)
    {
        *only = only
            .iter()
            .filter_map(|index| ids.get(usize::try_from(index.as_u64()?).ok()?).cloned())
            .collect();
    }
}

/// Version 13 fixed the first verse's baseline and stepped the later verses
/// from it by `verse_gap`; 14 lists a baseline per verse and steps only those
/// past the list. A one-entry list places every verse where 13 did.
fn list_verse_baselines(value: &mut serde_json::Value) {
    let lyrics = |options: &mut serde_json::Value| {
        let Some(lyrics) = options
            .get_mut("lyrics")
            .and_then(serde_json::Value::as_object_mut)
        else {
            return;
        };
        let list = match lyrics.remove("first_baseline") {
            Some(depth @ serde_json::Value::Number(_)) => vec![depth],
            _ => Vec::new(),
        };
        lyrics.insert("verse_baselines".to_owned(), list.into());
    };
    if let Some(options) = value.get_mut("options") {
        lyrics(options);
    }
    if let Some(layouts) = value
        .get_mut("part_layouts")
        .and_then(serde_json::Value::as_array_mut)
    {
        layouts.iter_mut().for_each(lyrics);
    }
}

/// Version 17 kept one break to a measure, the source's (`source_break`), which
/// options followed (`AsSource`) or ignored (`Own`, also what no setting meant).
/// 18 calls it `system_break` and follows it (`Written`), so where it was
/// ignored it is taken off, with the page staff sizes that went unread too. A
/// part's layout follows the part's own breaks (`Part`), of which there are
/// none yet.
fn make_breaks_the_scores_own(value: &mut serde_json::Value) {
    use serde_json::Value;

    if let Some(layouts) = value.get_mut("part_layouts").and_then(Value::as_array_mut) {
        for layout in layouts.iter_mut().filter_map(Value::as_object_mut) {
            let system = layout
                .entry("system")
                .or_insert_with(|| Value::Object(Default::default()));
            if let Some(system) = system.as_object_mut() {
                system.insert("breaks".to_owned(), "Part".into());
            }
        }
    }

    let followed = match value.pointer("/options/system/breaks") {
        Some(breaks) if breaks == "AsSource" => true,
        Some(breaks) if breaks == "Own" => false,
        None => false,
        // Not a version 17 value: left for reading to refuse.
        Some(_) => return,
    };
    if let Some(breaks) = value.pointer_mut("/options/system/breaks") {
        *breaks = "Written".into();
    }

    // The pages the source set the score on, counted as the engraver starts
    // them: at a page break or a usable staff size on any staff.
    let mut page_starts = std::collections::BTreeSet::new();
    let parts = value
        .pointer_mut("/score/parts")
        .and_then(Value::as_array_mut);
    for part in parts.into_iter().flatten() {
        let staves = part.get_mut("staves").and_then(Value::as_array_mut);
        for staff in staves.into_iter().flatten() {
            let measures = staff.get_mut("measures").and_then(Value::as_array_mut);
            for (index, measure) in measures.into_iter().flatten().enumerate() {
                let Some(measure) = measure.as_object_mut() else {
                    continue;
                };
                let mark = measure.remove("source_break");
                if !followed {
                    measure.remove("staff_size");
                    continue;
                }
                let sized = measure
                    .get("staff_size")
                    .and_then(Value::as_u64)
                    .is_some_and(|size| (1000..=40000).contains(&size));
                if index > 0 && (sized || mark.as_ref().is_some_and(|mark| mark == "Page")) {
                    page_starts.insert(index);
                }
                if let Some(mark) = mark {
                    measure.insert("system_break".to_owned(), mark);
                }
            }
        }
    }

    // A `page` object made here would lack fields the reader requires.
    if !page_starts.is_empty()
        && let Some(page) = value
            .pointer_mut("/options/page")
            .and_then(Value::as_object_mut)
    {
        page.insert("source_pages".to_owned(), (page_starts.len() + 1).into());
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
