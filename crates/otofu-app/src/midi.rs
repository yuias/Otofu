//! Turns what the Import MIDI File Options dialog stores into the importer's
//! options.

use otofu_midi::{
    ImportOptions, KeyChoice, PercussionOptions, StaffLayout, StaffMapping, TimeChoice,
};
use otofu_model::{Key, TimeSignature};
use otofu_quantise::Settings;

use crate::prefs::{KeyFrom, Layout, MidiImport, TimeFrom};

/// 0-based channels from a 1-based, comma-separated list as typed. A MIDI file
/// has sixteen channels, so anything else in the list is dropped, not refused.
fn channels(typed: &str) -> Vec<u8> {
    typed
        .split(',')
        .filter_map(|part| part.trim().parse::<u8>().ok())
        .filter(|channel| (1..=16).contains(channel))
        .map(|channel| channel - 1)
        .collect()
}

/// The options for `stored`. `mapping` is the rows the Track/Channel Mapping
/// dialog holds for the pending file, and the list layout without any falls
/// back to one staff per track. `quantisation` is what Quantization Settings
/// kept, if anything.
pub fn to_options(
    stored: &MidiImport,
    mapping: &[StaffMapping],
    quantisation: Option<&Settings>,
) -> ImportOptions {
    ImportOptions {
        layout: match stored.layout {
            Layout::List if !mapping.is_empty() => {
                StaffLayout::SetTrackToStaffList(mapping.to_vec())
            }
            Layout::Channels => StaffLayout::ChannelsBecomeStaves,
            Layout::Tracks | Layout::List => StaffLayout::TracksBecomeStaves,
        },
        key: match stored.key {
            KeyFrom::File => KeyChoice::UseTheFiles,
            KeyFrom::Infer => KeyChoice::InferFromTheFile,
            KeyFrom::Set => KeyChoice::Set(Key::Fifths(stored.fifths)),
        },
        time: match stored.time {
            TimeFrom::File => TimeChoice::UseTheFiles,
            TimeFrom::Set => TimeChoice::Set(TimeSignature::new(stored.beats, stored.unit)),
        },
        quantisation: quantisation.cloned().unwrap_or_default(),
        percussion: PercussionOptions {
            create: stored.percussion,
            channels: channels(&stored.percussion_channels),
        },
    }
}
