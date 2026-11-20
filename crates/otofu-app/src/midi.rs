//! Turns what the Import MIDI File Options dialog stores into the importer's
//! options.

use otofu_midi::{
    ClefChoice, ImportOptions, KeyChoice, KeyRange, PercussionOptions, Split, StaffLayout,
    StaffMapping, TimeChoice,
};
use otofu_model::{Clef, Key, TimeSignature, Transpose};
use otofu_quantise::Settings;

use crate::{
    dialogs::new_score::clamp,
    i18n::Msg,
    prefs::{KeyFrom, Layout, MidiImport, TimeFrom},
};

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

/// The transpositions the Track/Channel Mapping dialog offers, None first.
pub const TRANSPOSITIONS: [(Msg, Option<Transpose>); 7] = [
    (Msg::MapTransNone, None),
    (Msg::MapTransBflat, Some(transpose(-2, -1, 0))),
    (Msg::MapTransA, Some(transpose(-3, -2, 0))),
    (Msg::MapTransEflat, Some(transpose(-9, -5, 0))),
    (Msg::MapTransF, Some(transpose(-7, -4, 0))),
    (Msg::MapTransOctaveUp, Some(transpose(0, 0, 1))),
    (Msg::MapTransOctaveDown, Some(transpose(0, 0, -1))),
];

const fn transpose(chromatic: i8, diatonic: i8, octave_change: i8) -> Transpose {
    Transpose {
        chromatic,
        diatonic,
        octave_change,
    }
}

/// The clefs the Track/Channel Mapping dialog offers, By register first.
pub const CLEFS: [(Msg, ClefChoice); 8] = [
    (Msg::MapClefAuto, ClefChoice::ByRegister),
    (Msg::MapClefTreble, ClefChoice::Clef(Clef::TREBLE)),
    (Msg::MapClefBass, ClefChoice::Clef(Clef::BASS)),
    (Msg::MapClefAlto, ClefChoice::Clef(Clef::ALTO)),
    (
        Msg::MapClefTenor,
        ClefChoice::Clef(Clef {
            line: 4,
            ..Clef::ALTO
        }),
    ),
    (
        Msg::MapClefTreble8vb,
        ClefChoice::Clef(Clef {
            octave_change: -1,
            ..Clef::TREBLE
        }),
    ),
    (
        Msg::MapClefBass8vb,
        ClefChoice::Clef(Clef {
            octave_change: -1,
            ..Clef::BASS
        }),
    ),
    (Msg::MapClefPercussion, ClefChoice::Clef(Clef::PERCUSSION)),
];

/// How a row's notes are spread over staves, as the Split select names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitKind {
    None,
    Fixed,
    Multiple,
    Hand,
}

/// One row of the Track/Channel Mapping dialog as its fields hold it. The
/// lists and numbers stay as typed, and only [`Row::mapping`] reads them, so
/// that a filter's two bounds can be edited one at a time and either can be
/// left empty.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// 1-based and comma-separated.
    pub tracks: String,
    pub channels: String,
    pub name: String,
    pub low: String,
    pub high: String,
    pub split: SplitKind,
    /// Read for [`SplitKind::Fixed`] only. It always holds at least one
    /// range, so that an empty bound means the whole keyboard and does not
    /// drop the row's split.
    pub fixed: Vec<(String, String)>,
    /// Read for [`SplitKind::Multiple`] only.
    pub staves: String,
    /// Read for [`SplitKind::Hand`] only.
    pub span: String,
    /// An index into [`TRANSPOSITIONS`].
    pub transpose: usize,
    /// An index into [`CLEFS`].
    pub clef: usize,
    pub percussion: bool,
}

/// The number typed in `text`, if it is one.
fn number(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

/// A range the engine can hold: both bounds inside `0..=127`, an empty one
/// taking the end of the keyboard, and the two swapped where typed the other
/// way round.
fn range(low: &str, high: &str) -> KeyRange {
    let bound =
        |text: &str, default: f64| number(text).map_or(default, |n| n.round().clamp(0.0, 127.0));
    let (a, b) = (bound(low, 0.0), bound(high, 127.0));
    KeyRange {
        low: a.min(b) as u8,
        high: a.max(b) as u8,
    }
}

fn typed(range: &KeyRange) -> (String, String) {
    (range.low.to_string(), range.high.to_string())
}

impl Row {
    pub fn new(mapping: &StaffMapping) -> Self {
        let (low, high) = mapping.filter.as_ref().map(typed).unwrap_or_default();
        let list = |numbers: Vec<usize>| {
            numbers
                .iter()
                .map(|n| (n + 1).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        Self {
            tracks: list(mapping.tracks.clone()),
            channels: list(mapping.channels.iter().map(|&c| usize::from(c)).collect()),
            name: mapping.name.clone().unwrap_or_default(),
            low,
            high,
            split: match mapping.split {
                Split::None => SplitKind::None,
                Split::Fixed(_) => SplitKind::Fixed,
                Split::Multiple(_) => SplitKind::Multiple,
                Split::HandWidth { .. } => SplitKind::Hand,
            },
            fixed: match &mapping.split {
                Split::Fixed(ranges) if !ranges.is_empty() => ranges.iter().map(typed).collect(),
                _ => vec![Default::default()],
            },
            staves: match mapping.split {
                Split::Multiple(staves) => staves.to_string(),
                _ => "2".to_owned(),
            },
            span: match mapping.split {
                Split::HandWidth { span } => span.to_string(),
                _ => "14".to_owned(),
            },
            // A value no preset offers, as a hand-edited file could hold,
            // shows as the first.
            transpose: TRANSPOSITIONS
                .iter()
                .position(|(_, preset)| *preset == mapping.transpose)
                .unwrap_or(0),
            clef: CLEFS
                .iter()
                .position(|(_, preset)| *preset == mapping.clef)
                .unwrap_or(0),
            percussion: mapping.percussion,
        }
    }

    /// The row the fields make. A track or channel that is not a positive
    /// number is dropped, not refused, and a channel above sixteen too.
    pub fn mapping(&self) -> StaffMapping {
        let tracks = self
            .tracks
            .split(',')
            .filter_map(|part| part.trim().parse::<usize>().ok())
            .filter(|&track| track >= 1)
            .map(|track| track - 1)
            .collect();
        StaffMapping {
            tracks,
            channels: channels(&self.channels),
            filter: number(&self.low)
                .zip(number(&self.high))
                .map(|_| range(&self.low, &self.high)),
            split: match self.split {
                SplitKind::None => Split::None,
                SplitKind::Fixed => Split::Fixed(
                    self.fixed
                        .iter()
                        .take(4)
                        .map(|(low, high)| range(low, high))
                        .collect(),
                ),
                SplitKind::Multiple => Split::Multiple(clamp(&self.staves, 2.0, 8.0) as u8),
                SplitKind::Hand => Split::HandWidth {
                    span: clamp(&self.span, 1.0, 127.0) as u8,
                },
            },
            name: Some(self.name.clone()).filter(|name| !name.trim().is_empty()),
            transpose: TRANSPOSITIONS[self.transpose].1,
            clef: CLEFS[self.clef].1,
            percussion: self.percussion,
        }
    }
}
