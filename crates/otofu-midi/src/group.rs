//! Grouping a file's paired notes into the sources that become parts, and
//! splitting each into one or two staves by register — Finale's own rule for
//! opening a MIDI file: a source is one treble staff if every note is at or
//! above key 48, one bass staff if every note is at or below key 71, or a
//! grand staff split at F3 (key 53) otherwise.

use std::collections::HashMap;

use midly::Format;
use otofu_model::Clef;

use crate::StaffLayout;
use crate::parse::{NoteEvent, Parsed};

/// A source is a full staff on its own, or one half of a grand staff split
/// between two.
pub(crate) struct Source {
    pub name: Option<String>,
    /// One staff, or two — treble first — for a grand staff.
    pub staves: Vec<Vec<NoteEvent>>,
    pub clefs: Vec<Clef>,
}

/// A note at or above this key is never sent to the bass staff of a split.
const BASS_SPLIT: u8 = 53; // F3
/// Every note at or above this key keeps a source on the treble staff alone.
const ALWAYS_TREBLE_FLOOR: u8 = 48;
/// Every note at or below this key keeps a source on the bass staff alone.
const ALWAYS_BASS_CEILING: u8 = 71;

/// What a note is grouped by: distinguishes a track from a channel so both
/// can share one map without a channel and a track of the same number
/// colliding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum GroupKey {
    Track(usize),
    Channel(u8),
}

/// Groups a file's notes into sources under `layout`, and splits each into
/// one or two staves.
///
/// A format-0 file has only one track, which cannot itself become several
/// staves under Tracks Become Staves, so that layout groups by channel
/// instead — the file has no other way to tell one instrument from another.
///
/// Set Track-to-Staff List rows are not resolved yet, so a
/// `SetTrackToStaffList` lays out by track, exactly as Tracks Become Staves
/// does.
pub(crate) fn group(parsed: &Parsed, layout: &StaffLayout) -> Vec<Source> {
    let by_channel =
        matches!(layout, StaffLayout::ChannelsBecomeStaves) || parsed.format == Format::SingleTrack;

    let mut order: Vec<GroupKey> = Vec::new();
    let mut buckets: HashMap<GroupKey, Vec<NoteEvent>> = HashMap::new();
    for note in &parsed.notes {
        let key = if by_channel {
            GroupKey::Channel(note.channel)
        } else {
            GroupKey::Track(note.track)
        };
        let bucket = buckets.entry(key).or_insert_with(|| {
            order.push(key);
            Vec::new()
        });
        bucket.push(note.clone());
    }

    order
        .into_iter()
        .map(|key| {
            let notes = buckets
                .remove(&key)
                .expect("every order entry has a bucket");
            let name = match key {
                GroupKey::Track(track) => parsed.track_names[track].clone().or_else(|| {
                    notes
                        .first()
                        .map(|note| format!("Channel {}", note.channel + 1))
                }),
                GroupKey::Channel(channel) => Some(format!("Channel {}", channel + 1)),
            };
            split(name, notes)
        })
        .collect()
}

/// One source's notes as one staff, or as a grand staff split at F3.
fn split(name: Option<String>, notes: Vec<NoteEvent>) -> Source {
    let min = notes
        .iter()
        .map(|note| note.key)
        .min()
        .expect("a source has at least one note");
    let max = notes
        .iter()
        .map(|note| note.key)
        .max()
        .expect("a source has at least one note");
    if min >= ALWAYS_TREBLE_FLOOR {
        Source {
            name,
            staves: vec![notes],
            clefs: vec![Clef::TREBLE],
        }
    } else if max <= ALWAYS_BASS_CEILING {
        Source {
            name,
            staves: vec![notes],
            clefs: vec![Clef::BASS],
        }
    } else {
        let (treble, bass): (Vec<_>, Vec<_>) =
            notes.into_iter().partition(|note| note.key >= BASS_SPLIT);
        Source {
            name,
            staves: vec![treble, bass],
            clefs: vec![Clef::TREBLE, Clef::BASS],
        }
    }
}
