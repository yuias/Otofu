//! Resolving the Track/Channel Mapping dialog's rows (`StaffLayout::SetTrackToStaffList`)
//! into the [`Source`]s [`crate::build::build`] turns into staves — one
//! `Source` per row, in row order, exactly as [`crate::group::group`] hands
//! back a Tracks/Channels source.

use otofu_model::{Clef, Transpose};

use crate::group::{self, Source};
use crate::parse::{NoteEvent, Parsed};
use crate::{ClefChoice, KeyRange, MidiError, Split, StaffMapping};

/// Resolves every row into a [`Source`]. Every row is validated first, so a
/// row anywhere in the list that asks for something no score can hold fails
/// the whole import before any note is matched. A row that matches no note
/// yields no part; if every row is empty, or the list itself is, the result
/// is [`MidiError::NoNotes`] — the same as a file with nothing in it.
///
/// `quantisation` is threaded through for `Multiple` and `HandWidth`'s onset
/// grouping, not used by any split this resolves yet.
pub(crate) fn resolve(
    parsed: &Parsed,
    rows: &[StaffMapping],
    _quantisation: &otofu_quantise::Settings,
) -> Result<Vec<Source>, MidiError> {
    for row in rows {
        validate(row)?;
    }

    let sources: Vec<Source> = rows
        .iter()
        .filter_map(|row| resolve_row(parsed, row))
        .collect();

    if sources.is_empty() {
        Err(MidiError::NoNotes)
    } else {
        Ok(sources)
    }
}

/// A `KeyRange` with its low key above its high key describes an empty range
/// no note can ever fall in.
fn validate_range(range: KeyRange) -> Result<(), MidiError> {
    if range.low > range.high {
        Err(MidiError::Mapping(format!(
            "a key range needs its low key at or below its high key, not {}..={}",
            range.low, range.high
        )))
    } else {
        Ok(())
    }
}

/// Checks the constraints every split type carries: a `KeyRange` with
/// `low > high`, `Fixed` with 0 or more than 4 ranges, `Multiple(n)` outside
/// `2..=8`, `HandWidth { span: 0 }`. Only `None` is resolved so far, so the
/// other three splits are rejected even once they are themselves
/// well-formed; a later change replaces this rejection with the splits
/// themselves.
fn validate(row: &StaffMapping) -> Result<(), MidiError> {
    if let Some(filter) = row.filter {
        validate_range(filter)?;
    }
    match &row.split {
        Split::None => Ok(()),
        Split::Fixed(ranges) => {
            if ranges.is_empty() || ranges.len() > 4 {
                return Err(MidiError::Mapping(format!(
                    "a fixed split needs one to four ranges, not {}",
                    ranges.len()
                )));
            }
            for &range in ranges {
                validate_range(range)?;
            }
            Err(MidiError::Mapping(
                "a fixed split is not supported yet".to_string(),
            ))
        }
        Split::Multiple(staves) => {
            if !(2..=8).contains(staves) {
                return Err(MidiError::Mapping(format!(
                    "a multiple split needs 2 to 8 staves, not {staves}"
                )));
            }
            Err(MidiError::Mapping(
                "a multiple split is not supported yet".to_string(),
            ))
        }
        Split::HandWidth { span } => {
            if *span == 0 {
                return Err(MidiError::Mapping(
                    "a hand-width split needs a span above zero".to_string(),
                ));
            }
            Err(MidiError::Mapping(
                "a hand-width split is not supported yet".to_string(),
            ))
        }
    }
}

/// One row's matched notes, turned into a [`Source`] — `None` if the row
/// matched nothing at all, or if every matched note falls outside `0..=127`
/// once transposed, so it contributes no part.
fn resolve_row(parsed: &Parsed, row: &StaffMapping) -> Option<Source> {
    let notes: Vec<NoteEvent> = parsed
        .notes
        .iter()
        .filter(|note| matches_row(row, note))
        .cloned()
        .collect();
    if notes.is_empty() {
        return None;
    }

    let name = row_name(parsed, row, &notes);

    Some(if row.percussion {
        // A percussion row ignores both transpose and clef: every staff is a
        // drum staff, never split by register, and MIDI is drum keys rather
        // than sounding pitches so there is nothing to shift.
        Source {
            name,
            staves: vec![notes],
            clefs: vec![Clef::PERCUSSION],
            percussion: true,
            transpose: None,
        }
    } else {
        let notes = match row.transpose {
            Some(transpose) => written_notes(notes, transpose),
            None => notes,
        };
        if notes.is_empty() {
            return None;
        }
        let mut source = match row.clef {
            ClefChoice::ByRegister => group::split(name, notes),
            ClefChoice::Clef(clef) => Source {
                name,
                staves: vec![notes],
                clefs: vec![clef],
                percussion: false,
                transpose: None,
            },
        };
        source.transpose = row.transpose;
        source
    })
}

/// MIDI is sounding; this row's notes are shifted to what they are written
/// as, dropping any that would fall outside `0..=127`.
fn written_notes(notes: Vec<NoteEvent>, transpose: Transpose) -> Vec<NoteEvent> {
    let shift = i32::from(transpose.chromatic) + 12 * i32::from(transpose.octave_change);
    notes
        .into_iter()
        .filter_map(|mut note| {
            let written = i32::from(note.key) - shift;
            (0..=127).contains(&written).then(|| {
                note.key = written as u8;
                note
            })
        })
        .collect()
}

/// A note is the row's when it lies on a listed track (or every track, when
/// none is listed), a listed channel the same way, and inside the filter
/// range when the row has one. A note may match several rows and is then
/// written on each — Finale merges by listing tracks and channels onto a
/// staff, and the manual does not say a note can only be claimed once.
fn matches_row(row: &StaffMapping, note: &NoteEvent) -> bool {
    (row.tracks.is_empty() || row.tracks.contains(&note.track))
        && (row.channels.is_empty() || row.channels.contains(&note.channel))
        && row
            .filter
            .is_none_or(|range| range.low <= note.key && note.key <= range.high)
}

/// `row.name`, else the name of the first listed track (if it has one and
/// the track index is one the file actually has), else `"Channel n"`
/// (1-based) of the first matched note — [`group`]'s own fallback for an
/// unnamed track.
fn row_name(parsed: &Parsed, row: &StaffMapping, notes: &[NoteEvent]) -> Option<String> {
    row.name
        .clone()
        .or_else(|| {
            row.tracks
                .first()
                .and_then(|&track| parsed.track_names.get(track).cloned().flatten())
        })
        .or_else(|| {
            notes
                .first()
                .map(|note| format!("Channel {}", note.channel + 1))
        })
}
