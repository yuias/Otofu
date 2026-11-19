//! MIDI file import for Otofu, on top of [`otofu_quantise`].
//!
//! Reads a Standard MIDI File — format 0, 1, or 2 (treated as 1: several
//! tracks meant to be read one after another read the same as several tracks
//! meant to be played together, since nothing here plays the file back) —
//! into a written [`otofu_model::Score`], following Finale's own Import MIDI
//! File Options: a track or channel becomes a part, split into a grand staff
//! at F3 where its notes span both registers; the file's own tempo is
//! discarded, since only where notes fall relative to the beat matters once
//! they are quantised.
//!
//! No performance data survives the import — every note is quantised onto a
//! grid and only the result is kept, matching [`otofu_quantise`] itself.
//!
//! # What this does not do yet
//!
//! * Continuous data (pitch bend, controllers, aftertouch), markers and
//!   tempo changes are dropped; only note-on/off and the meta events named
//!   below are read.

mod build;
mod group;
mod infer;
mod mapping;
mod metre;
mod parse;
mod percussion;

use std::collections::{BTreeMap, BTreeSet};

use otofu_format::{Format, FormatError, Imported, SourceLayout};
use otofu_model::{Clef, Key, Score, TimeSignature, Transpose};
use serde::{Deserialize, Serialize};

/// How a file's tracks or channels become staves — Finale's Tracks Become
/// Staves / Channels Become Staves / Set Track-to-Staff List choice.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum StaffLayout {
    /// One source per track that has notes; a format-0 file has only one
    /// track, so this groups by channel instead, since the file has no other
    /// way to tell one instrument from another.
    #[default]
    TracksBecomeStaves,
    /// One source per channel, tracks merged.
    ChannelsBecomeStaves,
    /// One part per row, as the Track/Channel Mapping dialog set it up.
    SetTrackToStaffList(Vec<StaffMapping>),
}

/// Where a score's key signature comes from — Finale's Key Signature: Use the
/// File's / Infer from the File / Set choice.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum KeyChoice {
    /// Read the key signature (and its changes) from the file's own meta
    /// events, defaulting to C major where it states none.
    #[default]
    UseTheFiles,
    /// Worked out from the notes, with key changes where the music moves.
    /// The model holds no mode, so a minor key is written as its relative
    /// major's signature.
    InferFromTheFile,
    /// Use this key throughout, ignoring anything the file says.
    Set(Key),
}

/// An inclusive range of MIDI key numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyRange {
    pub low: u8,
    pub high: u8,
}

/// How one row's notes are spread over staves — the Track/Channel Mapping
/// dialog's Split column.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum Split {
    /// One staff (or two by register when the clef is `ByRegister`).
    #[default]
    None,
    /// One staff per range, one to four ranges, top staff = highest range.
    Fixed(Vec<KeyRange>),
    /// Notes at one onset go to staves in order from the top; 2..=8 staves.
    Multiple(u8),
    /// Two staves, right hand above left, by Otofu's hand-tracking rule.
    HandWidth { span: u8 },
}

/// Which clef a row's staves get.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum ClefChoice {
    /// Chosen from the notes' register (today's rule).
    #[default]
    ByRegister,
    Clef(Clef),
}

/// One row of the Track/Channel Mapping dialog: one part.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StaffMapping {
    /// 0-based track indices; empty means every track.
    pub tracks: Vec<usize>,
    /// 0-based channels; empty means every channel.
    pub channels: Vec<u8>,
    /// Only notes inside this range are taken.
    pub filter: Option<KeyRange>,
    pub split: Split,
    /// The part name; `None` takes the first listed track's name.
    pub name: Option<String>,
    /// Written-to-sounding, as the model's `Part::transpose` holds it.
    pub transpose: Option<Transpose>,
    pub clef: ClefChoice,
    /// Every staff of this row is a percussion staff.
    pub percussion: bool,
}

/// Create Percussion Staves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PercussionOptions {
    /// Off by default: importing with the default options must reproduce
    /// today's output, where every channel is read as pitched.
    pub create: bool,
    /// 0-based channels written as percussion; General MIDI's is channel 10.
    pub channels: Vec<u8>,
}

impl Default for PercussionOptions {
    fn default() -> Self {
        Self {
            create: false,
            channels: vec![9],
        }
    }
}

/// Where a score's time signature comes from — Finale's Time Signature: Use
/// the File's / Set choice.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum TimeChoice {
    /// Read the time signature (and its changes) from the file's own meta
    /// events, defaulting to 4/4 where it states none.
    #[default]
    UseTheFiles,
    /// Use this time signature throughout, ignoring anything the file says.
    Set(TimeSignature),
}

/// Everything a user can choose about importing a MIDI file, named after
/// Finale's own Import MIDI File Options dialog.
///
/// `#[serde(default)]`: an options file saved before a field existed should
/// still load, the missing field falling back to its default rather than
/// refusing the whole file — the same reasoning [`otofu_quantise::Settings`]
/// carries this attribute for.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportOptions {
    /// Tracks Become Staves / Channels Become Staves / Set Track-to-Staff
    /// List.
    pub layout: StaffLayout,
    /// Key Signature: Use the File's / Infer from the File / Set.
    pub key: KeyChoice,
    /// Time Signature: Use the File's / Set.
    pub time: TimeChoice,
    /// The Quant Settings button's own dialog.
    pub quantisation: otofu_quantise::Settings,
    /// Create Percussion Staves.
    pub percussion: PercussionOptions,
}

/// Why a MIDI file could not be imported.
#[derive(Debug, thiserror::Error)]
pub enum MidiError {
    /// The bytes are not a readable Standard MIDI File.
    #[error("could not parse the MIDI file: {0}")]
    Parse(#[from] midly::Error),
    /// The file times itself in SMPTE timecode rather than ticks per beat,
    /// which this crate does not read yet.
    #[error("SMPTE timecode division is not supported yet")]
    SmpteTiming,
    /// A metrical division of zero ticks per beat has no grid to place a note
    /// on.
    #[error("a division of zero ticks per beat has no grid to place a note on")]
    ZeroDivision,
    /// Quantising a staff's notes onto a written grid failed.
    #[error("could not lay the imported notes onto a written score: {0}")]
    Quantise(#[from] otofu_quantise::QuantiseError),
    /// The file has no notes at all, so there is nothing to write — unlike an
    /// empty score started by hand, a file with nothing in it is treated as a
    /// mistake rather than a blank piece to open.
    #[error("the MIDI file has no notes to import")]
    NoNotes,
    /// A mapping row asks for something no score can hold.
    #[error("the track mapping is not usable: {0}")]
    Mapping(String),
}

/// Reads a Standard MIDI File held in memory into a written score.
///
/// # Errors
///
/// Returns an error if the bytes cannot be parsed as a Standard MIDI File, if
/// the file uses SMPTE timecode division, if quantising a staff's notes onto
/// a written grid fails, or if the file has no notes at all.
pub fn import(bytes: &[u8], options: &ImportOptions) -> Result<Score, MidiError> {
    let parsed = parse::parse(bytes)?;
    build::build(parsed, options)
}

/// MIDI as a [`Format`] a front end can find through a registry. It reads with
/// [`ImportOptions::default`]; a front end that asks the user for options calls
/// [`import`] itself.
pub struct Midi;

/// The one [`Midi`] a registry holds.
pub static FORMAT: Midi = Midi;

impl Format for Midi {
    fn id(&self) -> &'static str {
        "midi"
    }

    fn name(&self) -> &'static str {
        "MIDI"
    }

    fn reads(&self) -> &'static [&'static str] {
        &["mid", "midi"]
    }

    fn read(&self, bytes: &[u8]) -> Result<Imported, FormatError> {
        Ok(Imported {
            score: import(bytes, &ImportOptions::default())?,
            layout: SourceLayout::default(),
        })
    }
}

/// The key changes Key Signature: Infer from the File would write for this
/// file, whatever `options.key` is actually set to — public so a later
/// "Infer, Ask me first" can show the changes before committing to them.
///
/// # Errors
///
/// Returns an error under the same conditions as [`import`], short of
/// quantisation and note count, which this does not perform.
pub fn inferred_keys(
    bytes: &[u8],
    options: &ImportOptions,
) -> Result<Vec<(usize, Key)>, MidiError> {
    let parsed = parse::parse(bytes)?;
    let base_metre = metre::base_metre(&options.time, &parsed);
    Ok(infer::infer(
        &parsed,
        &base_metre,
        &options.percussion.channels,
    ))
}

/// General MIDI's percussion channel (channel 10), 0-based.
const PERCUSSION_CHANNEL: u8 = 9;

/// What a file holds, for a mapping dialog to build its rows from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSummary {
    pub tracks: Vec<TrackSummary>,
}

/// One track that has notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackSummary {
    pub index: usize,
    pub name: Option<String>,
    /// 0-based, ascending, each once.
    pub channels: Vec<u8>,
    pub lowest: u8,
    pub highest: u8,
    pub notes: usize,
}

/// Running totals for one track, while [`summary`] walks the file's notes.
struct TrackTotals {
    channels: BTreeSet<u8>,
    lowest: u8,
    highest: u8,
    notes: usize,
}

/// Reads a file's tracks that have at least one note, for a Track/Channel
/// Mapping dialog to show and build default rows from.
///
/// # Errors
///
/// Returns an error under the same conditions as [`import`], short of
/// quantisation and note count, which this does not perform.
pub fn summary(bytes: &[u8]) -> Result<FileSummary, MidiError> {
    let parsed = parse::parse(bytes)?;

    // A `BTreeMap` keeps tracks in index order without a separate sort, and
    // lets each track's first note seed its totals.
    let mut totals: BTreeMap<usize, TrackTotals> = BTreeMap::new();
    for note in &parsed.notes {
        let track = totals.entry(note.track).or_insert_with(|| TrackTotals {
            channels: BTreeSet::new(),
            lowest: note.key,
            highest: note.key,
            notes: 0,
        });
        track.channels.insert(note.channel);
        track.lowest = track.lowest.min(note.key);
        track.highest = track.highest.max(note.key);
        track.notes += 1;
    }

    let tracks = totals
        .into_iter()
        .map(|(index, totals)| TrackSummary {
            index,
            name: parsed.track_names[index].clone(),
            channels: totals.channels.into_iter().collect(),
            lowest: totals.lowest,
            highest: totals.highest,
            notes: totals.notes,
        })
        .collect();
    Ok(FileSummary { tracks })
}

/// The rows the Track/Channel Mapping dialog opens with for a freshly
/// summarised file: one row per track, no filter, no split, clef by register,
/// percussion only when the track's notes are all on channel 10.
///
/// A format-0 file has one track carrying every channel, so a lone track that
/// uses several channels gets one row per channel instead, matching how such
/// files are grouped when no rows are given.
#[must_use]
pub fn default_mapping(summary: &FileSummary) -> Vec<StaffMapping> {
    if let [only] = summary.tracks.as_slice()
        && only.channels.len() > 1
    {
        return only
            .channels
            .iter()
            .map(|&channel| StaffMapping {
                tracks: vec![only.index],
                channels: vec![channel],
                name: only.name.clone(),
                percussion: channel == PERCUSSION_CHANNEL,
                ..StaffMapping::default()
            })
            .collect();
    }
    summary
        .tracks
        .iter()
        .map(|track| StaffMapping {
            tracks: vec![track.index],
            name: track.name.clone(),
            percussion: track.channels == [PERCUSSION_CHANNEL],
            ..StaffMapping::default()
        })
        .collect()
}
