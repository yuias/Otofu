//! Turning midly's raw event stream into paired notes and unplaced metre and
//! key changes — everything [`crate::group`] and [`crate::metre`] need,
//! without either of them having to know a byte of MIDI themselves.

use std::collections::{HashMap, VecDeque};

use midly::{Format, MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};
use otofu_model::{Beats, Key, TimeSignature};

use crate::MidiError;

/// One paired note: held on a track and channel for a known stretch of time,
/// in whole notes from the start of the piece.
#[derive(Debug, Clone)]
pub(crate) struct NoteEvent {
    pub track: usize,
    pub channel: u8,
    pub key: u8,
    pub onset: Beats,
    pub length: Beats,
}

/// Everything a raw MIDI file states, before it is grouped into staves or its
/// meta events are laid onto measures.
pub(crate) struct Parsed {
    pub format: Format,
    pub notes: Vec<NoteEvent>,
    /// Time signature meta events in tick order, not yet placed at a measure
    /// — [`crate::metre::place_time_signatures`] does that once every one of
    /// them is known.
    pub time_signatures: Vec<(Beats, TimeSignature)>,
    pub key_signatures: Vec<(Beats, Key)>,
    /// One name per track, `None` where the track carries no `TrackName` (or
    /// only an empty one).
    pub track_names: Vec<Option<String>>,
}

/// Reads every track once, pairing note-on/off events and collecting the meta
/// events a score needs.
///
/// Time and key signature meta events are only read from track 0 — the
/// conductor track a format-1 file keeps them on; a format-0 file's one track
/// is track 0 regardless, so this reads it too without a special case.
pub(crate) fn parse(bytes: &[u8]) -> Result<Parsed, MidiError> {
    let smf = Smf::parse(bytes)?;
    let ppq = match smf.header.timing {
        Timing::Metrical(ticks) => i64::from(ticks.as_int()),
        Timing::Timecode(..) => return Err(MidiError::SmpteTiming),
    };
    if ppq == 0 {
        return Err(MidiError::ZeroDivision);
    }
    let to_beats = |tick: i64| Beats::new(tick, 4 * ppq);

    let mut notes = Vec::new();
    let mut time_signatures = Vec::new();
    let mut key_signatures = Vec::new();
    let mut track_names = Vec::with_capacity(smf.tracks.len());

    for (track_index, track) in smf.tracks.iter().enumerate() {
        let mut tick: i64 = 0;
        let mut end_tick: i64 = 0;
        let mut name: Option<String> = None;
        // FIFO per key: a note-off closes the earliest still-open note-on of
        // that key on this track and channel, which is what a repeated,
        // overlapping key on one channel means without a voice id of its own.
        let mut open: HashMap<(u8, u8), VecDeque<i64>> = HashMap::new();

        for event in track {
            tick += i64::from(event.delta.as_int());
            end_tick = tick;
            match event.kind {
                TrackEventKind::Midi { channel, message } => {
                    let channel = channel.as_int();
                    match message {
                        MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                            open.entry((channel, key.as_int()))
                                .or_default()
                                .push_back(tick);
                        }
                        // A note-on with velocity 0 is a note-off by convention.
                        MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                            if let Some(onset) =
                                open.entry((channel, key.as_int())).or_default().pop_front()
                            {
                                notes.push(NoteEvent {
                                    track: track_index,
                                    channel,
                                    key: key.as_int(),
                                    onset: to_beats(onset),
                                    length: to_beats((tick - onset).max(1)),
                                });
                            }
                        }
                        _ => {}
                    }
                }
                TrackEventKind::Meta(MetaMessage::TrackName(bytes)) if name.is_none() => {
                    let text = String::from_utf8_lossy(bytes).trim().to_string();
                    if !text.is_empty() {
                        name = Some(text);
                    }
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(
                    numerator,
                    denominator_power,
                    ..,
                )) if track_index == 0 => {
                    // `denominator_power` beyond 7 asks for a beat unit past
                    // the 256th note this model can write at all; such a file
                    // is malformed enough that the event is dropped rather
                    // than guessed at.
                    if numerator > 0
                        && let Some(beat_type) = 1u32
                            .checked_shl(u32::from(denominator_power))
                            .filter(|&value| value <= u8::MAX as u32)
                    {
                        time_signatures.push((
                            to_beats(tick),
                            TimeSignature::new(numerator, beat_type as u8),
                        ));
                    }
                }
                TrackEventKind::Meta(MetaMessage::KeySignature(fifths, _minor))
                    if track_index == 0 =>
                {
                    key_signatures.push((to_beats(tick), Key::Fifths(fifths)));
                }
                _ => {}
            }
        }

        // A note-on with no matching note-off sounds until the track ends.
        for ((channel, key), onsets) in open {
            for onset in onsets {
                notes.push(NoteEvent {
                    track: track_index,
                    channel,
                    key,
                    onset: to_beats(onset),
                    length: to_beats((end_tick - onset).max(1)),
                });
            }
        }

        track_names.push(name);
    }

    time_signatures.sort_by_key(|(at, _)| *at);
    key_signatures.sort_by_key(|(at, _)| *at);

    Ok(Parsed {
        format: smf.header.format,
        notes,
        time_signatures,
        key_signatures,
        track_names,
    })
}
