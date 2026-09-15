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
//! * Percussion (channel 10) is read as pitched, like any other channel.
//! * A key signature is only ever read from the file or set outright; there
//!   is no "infer from the notes" option, though Finale has one.
//! * The Track/Channel Mapping dialog's Fixed, Multiple and Hand Width splits
//!   are not offered; every source that spans both registers is always split
//!   at F3.
//! * Continuous data (pitch bend, controllers, aftertouch), markers and
//!   tempo changes are dropped; only note-on/off and the meta events named
//!   below are read.

mod build;
mod group;
mod metre;
mod parse;

use otofu_model::{Key, Score, TimeSignature};
use serde::{Deserialize, Serialize};

/// How a file's tracks or channels become staves — Finale's Tracks Become
/// Staves / Channels Become Staves choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StaffLayout {
    /// One source per track that has notes; a format-0 file has only one
    /// track, so this groups by channel instead, since the file has no other
    /// way to tell one instrument from another.
    #[default]
    TracksBecomeStaves,
    /// One source per channel, tracks merged.
    ChannelsBecomeStaves,
}

/// Where a score's key signature comes from — Finale's Key Signature: Use the
/// File's / Set choice. (Finale's third choice, Infer, is backlog.)
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum KeyChoice {
    /// Read the key signature (and its changes) from the file's own meta
    /// events, defaulting to C major where it states none.
    #[default]
    UseTheFiles,
    /// Use this key throughout, ignoring anything the file says.
    Set(Key),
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
    /// Tracks Become Staves / Channels Become Staves.
    pub layout: StaffLayout,
    /// Key Signature: Use the File's / Set.
    pub key: KeyChoice,
    /// Time Signature: Use the File's / Set.
    pub time: TimeChoice,
    /// The Quant Settings button's own dialog.
    pub quantisation: otofu_quantise::Settings,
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
