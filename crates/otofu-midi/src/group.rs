//! Grouping a file's paired notes into the sources that become parts, and
//! splitting each into one or two staves by register — Finale's own rule for
//! opening a MIDI file: a source is one treble staff if every note is at or
//! above key 48, one bass staff if every note is at or below key 71, or a
//! grand staff split at F3 (key 53) otherwise.

use std::collections::HashMap;

use midly::Format;
use otofu_model::Clef;

use crate::parse::{NoteEvent, Parsed};
use crate::{MidiError, PercussionOptions, StaffLayout};

/// A source is a full staff on its own, or one half of a grand staff split
/// between two.
pub(crate) struct Source {
    pub name: Option<String>,
    /// One staff, or two — treble first — for a grand staff.
    pub staves: Vec<Vec<NoteEvent>>,
    pub clefs: Vec<Clef>,
    /// Every staff of this source is a percussion staff.
    pub percussion: bool,
    /// Written-to-sounding for this source's part; only a mapping row ever
    /// sets one, since Tracks/Channels Become Staves has no transposition
    /// control.
    pub transpose: Option<otofu_model::Transpose>,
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
/// Set Track-to-Staff List delegates to [`crate::mapping::resolve`], which
/// reads its own rows entirely; `percussion.create` plays no part there,
/// since each row's own `percussion` flag decides instead. Under the other
/// two layouts, when `percussion.create`, notes on `percussion.channels` are
/// pulled out before the pitched sources are built (so the pitched sources
/// keep their own order untouched) and grouped the same way — by track, or
/// by channel where the pitched grouping itself falls back to channels —
/// into percussion sources appended after every pitched one.
pub(crate) fn group(
    parsed: &Parsed,
    layout: &StaffLayout,
    percussion: &PercussionOptions,
    quantisation: &otofu_quantise::Settings,
) -> Result<Vec<Source>, MidiError> {
    if let StaffLayout::SetTrackToStaffList(rows) = layout {
        return crate::mapping::resolve(parsed, rows, quantisation);
    }

    let by_channel =
        matches!(layout, StaffLayout::ChannelsBecomeStaves) || parsed.format == Format::SingleTrack;

    let (pitched, drums): (Vec<&NoteEvent>, Vec<&NoteEvent>) = if percussion.create {
        parsed
            .notes
            .iter()
            .partition(|note| !percussion.channels.contains(&note.channel))
    } else {
        (parsed.notes.iter().collect(), Vec::new())
    };

    let mut sources = group_pitched(parsed, by_channel, &pitched);
    sources.extend(group_percussion(parsed, by_channel, &drums));
    Ok(sources)
}

/// Buckets notes by track or channel, in the order each key is first seen.
fn bucket<'a>(notes: &[&'a NoteEvent], by_channel: bool) -> Vec<(GroupKey, Vec<&'a NoteEvent>)> {
    let mut order: Vec<GroupKey> = Vec::new();
    let mut buckets: HashMap<GroupKey, Vec<&NoteEvent>> = HashMap::new();
    for &note in notes {
        let key = if by_channel {
            GroupKey::Channel(note.channel)
        } else {
            GroupKey::Track(note.track)
        };
        let bucket = buckets.entry(key).or_insert_with(|| {
            order.push(key);
            Vec::new()
        });
        bucket.push(note);
    }
    order
        .into_iter()
        .map(|key| {
            let notes = buckets
                .remove(&key)
                .expect("every order entry has a bucket");
            (key, notes)
        })
        .collect()
}

/// The pitched sources: one per track or channel, each split into one or two
/// staves by register.
fn group_pitched(parsed: &Parsed, by_channel: bool, notes: &[&NoteEvent]) -> Vec<Source> {
    bucket(notes, by_channel)
        .into_iter()
        .map(|(key, notes)| {
            let name = match key {
                GroupKey::Track(track) => parsed.track_names[track].clone().or_else(|| {
                    notes
                        .first()
                        .map(|note| format!("Channel {}", note.channel + 1))
                }),
                GroupKey::Channel(channel) => Some(format!("Channel {}", channel + 1)),
            };
            let notes: Vec<NoteEvent> = notes.into_iter().cloned().collect();
            split(name, notes)
        })
        .collect()
}

/// The percussion sources: one five-line staff per track or channel, named
/// after the track when it has a name, or "Percussion" otherwise.
fn group_percussion(parsed: &Parsed, by_channel: bool, notes: &[&NoteEvent]) -> Vec<Source> {
    bucket(notes, by_channel)
        .into_iter()
        .map(|(key, notes)| {
            let name = match key {
                GroupKey::Track(track) => Some(
                    parsed.track_names[track]
                        .clone()
                        .unwrap_or_else(|| "Percussion".to_string()),
                ),
                GroupKey::Channel(_) => Some("Percussion".to_string()),
            };
            let notes: Vec<NoteEvent> = notes.into_iter().cloned().collect();
            Source {
                name,
                staves: vec![notes],
                clefs: vec![Clef::PERCUSSION],
                percussion: true,
                transpose: None,
            }
        })
        .collect()
}

/// One source's notes as one staff, or as a grand staff split at F3. Also
/// [`crate::mapping::resolve`]'s rule for a `None` split under
/// `ClefChoice::ByRegister`.
pub(crate) fn split(name: Option<String>, notes: Vec<NoteEvent>) -> Source {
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
            percussion: false,
            transpose: None,
        }
    } else if max <= ALWAYS_BASS_CEILING {
        Source {
            name,
            staves: vec![notes],
            clefs: vec![Clef::BASS],
            percussion: false,
            transpose: None,
        }
    } else {
        let (treble, bass): (Vec<_>, Vec<_>) =
            notes.into_iter().partition(|note| note.key >= BASS_SPLIT);
        Source {
            name,
            staves: vec![treble, bass],
            clefs: vec![Clef::TREBLE, Clef::BASS],
            percussion: false,
            transpose: None,
        }
    }
}
