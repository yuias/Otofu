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
/// `quantisation` is threaded through for `Multiple`'s onset grouping (and,
/// once it is resolved, `HandWidth`'s).
pub(crate) fn resolve(
    parsed: &Parsed,
    rows: &[StaffMapping],
    quantisation: &otofu_quantise::Settings,
) -> Result<Vec<Source>, MidiError> {
    for row in rows {
        validate(row)?;
    }

    let sources: Vec<Source> = rows
        .iter()
        .filter_map(|row| resolve_row(parsed, row, quantisation))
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
/// `2..=8`, `HandWidth { span: 0 }`. `HandWidth` is otherwise rejected even
/// once it is itself well-formed; a later change replaces this rejection
/// with the split itself.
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
            Ok(())
        }
        Split::Multiple(staves) => {
            if !(2..=8).contains(staves) {
                return Err(MidiError::Mapping(format!(
                    "a multiple split needs 2 to 8 staves, not {staves}"
                )));
            }
            Ok(())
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
fn resolve_row(
    parsed: &Parsed,
    row: &StaffMapping,
    quantisation: &otofu_quantise::Settings,
) -> Option<Source> {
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
        let mut source = match &row.split {
            Split::None => match row.clef {
                ClefChoice::ByRegister => group::split(name, notes),
                ClefChoice::Clef(clef) => Source {
                    name,
                    staves: vec![notes],
                    clefs: vec![clef],
                    percussion: false,
                    transpose: None,
                },
            },
            Split::Fixed(ranges) => {
                let staves = fixed_split(&notes, ranges);
                let clefs = split_clefs(row.clef, &staves);
                Source {
                    name,
                    staves,
                    clefs,
                    percussion: false,
                    transpose: None,
                }
            }
            Split::Multiple(count) => {
                let staves = multiple_split(&notes, *count, quantisation);
                let clefs = split_clefs(row.clef, &staves);
                Source {
                    name,
                    staves,
                    clefs,
                    percussion: false,
                    transpose: None,
                }
            }
            Split::HandWidth { .. } => {
                unreachable!("validate rejects HandWidth before resolve_row runs")
            }
        };
        source.transpose = row.transpose;
        source
    })
}

/// Ranges sorted by `high` descending, top staff first, so a note in the
/// widest low-lying range still lands under a staff above a narrower one
/// that happens to sit lower.
fn sorted_by_high_descending(ranges: &[KeyRange]) -> Vec<KeyRange> {
    let mut sorted = ranges.to_vec();
    sorted.sort_by_key(|range| std::cmp::Reverse(range.high));
    sorted
}

/// Finale's Fixed Split: one staff per range, ordered top to bottom by
/// `high` descending. A note goes to the first range that contains it; a
/// note in no range goes to the range whose nearer bound sits closest (a
/// tie goes to the higher range, since [`Iterator::min_by_key`] keeps the
/// first of equal minima and the ranges are sorted high to low).
fn fixed_split(notes: &[NoteEvent], ranges: &[KeyRange]) -> Vec<Vec<NoteEvent>> {
    let ranges = sorted_by_high_descending(ranges);
    let mut staves: Vec<Vec<NoteEvent>> = vec![Vec::new(); ranges.len()];
    for note in notes {
        let index = fixed_range_index(&ranges, note.key);
        staves[index].push(note.clone());
    }
    staves
}

/// The range a key belongs to under [`fixed_split`]'s rule.
fn fixed_range_index(ranges: &[KeyRange], key: u8) -> usize {
    ranges
        .iter()
        .position(|range| range.low <= key && key <= range.high)
        .unwrap_or_else(|| {
            ranges
                .iter()
                .enumerate()
                .min_by_key(|(_, range)| {
                    if key < range.low {
                        range.low - key
                    } else {
                        key - range.high
                    }
                })
                .map(|(index, _)| index)
                .expect("a fixed split always has at least one range")
        })
}

/// Finale's Multiple Split: within each onset group the highest note goes to
/// the top staff, the next to the one below, and so on; notes past the last
/// staff stay on it ("separated out in order from top to bottom").
fn multiple_split(
    notes: &[NoteEvent],
    count: u8,
    quantisation: &otofu_quantise::Settings,
) -> Vec<Vec<NoteEvent>> {
    let count = usize::from(count);
    let mut staves: Vec<Vec<NoteEvent>> = vec![Vec::new(); count];
    for group in onset_groups(notes, quantisation) {
        for (rank, note) in group.into_iter().rev().enumerate() {
            staves[rank.min(count - 1)].push(note);
        }
    }
    staves
}

/// Groups notes by onset for the splits that deal a chord across staves:
/// MIDI onsets jitter, so onsets whose `onset / step` floors to the same
/// integer are treated as one instant, `step` being the smallest note value
/// the quantisation settings hold. Groups come out in onset order; within a
/// group, keys ascend.
fn onset_groups(
    notes: &[NoteEvent],
    quantisation: &otofu_quantise::Settings,
) -> Vec<Vec<NoteEvent>> {
    let step = quantisation.smallest_note_value.whole_notes();
    let mut sorted: Vec<NoteEvent> = notes.to_vec();
    sorted.sort_by(|a, b| a.onset.cmp(&b.onset).then(a.key.cmp(&b.key)));

    let mut groups: Vec<Vec<NoteEvent>> = Vec::new();
    let mut floor_in_force: Option<i64> = None;
    for note in sorted {
        let floor = (note.onset / step).floor().to_integer();
        if floor_in_force != Some(floor) {
            groups.push(Vec::new());
            floor_in_force = Some(floor);
        }
        groups.last_mut().expect("just pushed").push(note);
    }
    groups
}

/// A split's clefs, one per staff: `Clef(c)` on every staff; `ByRegister`
/// judged per staff rather than across the whole row, since a split has
/// already put the row's high and low notes on different staves.
fn split_clefs(choice: ClefChoice, staves: &[Vec<NoteEvent>]) -> Vec<Clef> {
    match choice {
        ClefChoice::Clef(clef) => vec![clef; staves.len()],
        ClefChoice::ByRegister => staves.iter().map(|notes| register_clef(notes)).collect(),
    }
}

/// One split staff's `ByRegister` clef: treble if every note sits at or
/// above 48, bass if every note sits at or below 71, otherwise treble when
/// at least half the notes sit at or above 60 and bass otherwise; an empty
/// staff (a whole-bar rest) reads treble.
fn register_clef(notes: &[NoteEvent]) -> Clef {
    if notes.is_empty() {
        return Clef::TREBLE;
    }
    if notes.iter().all(|note| note.key >= 48) {
        Clef::TREBLE
    } else if notes.iter().all(|note| note.key <= 71) {
        Clef::BASS
    } else {
        let treble_leaning = notes.iter().filter(|note| note.key >= 60).count() * 2 >= notes.len();
        if treble_leaning {
            Clef::TREBLE
        } else {
            Clef::BASS
        }
    }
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
