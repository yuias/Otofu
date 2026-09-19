//! Resolving the Track/Channel Mapping dialog's rows (`StaffLayout::SetTrackToStaffList`)
//! into the [`Source`]s [`crate::build::build`] turns into staves — one
//! `Source` per row, in row order, exactly as [`crate::group::group`] hands
//! back a Tracks/Channels source.

use otofu_model::{Beats, Clef, Transpose};

use crate::group::{self, Source};
use crate::parse::{NoteEvent, Parsed};
use crate::{ClefChoice, KeyRange, MidiError, Split, StaffMapping};

/// Resolves every row into a [`Source`]. Every row is validated first, so a
/// row anywhere in the list that asks for something no score can hold fails
/// the whole import before any note is matched. A row that matches no note
/// yields no part; if every row is empty, or the list itself is, the result
/// is [`MidiError::NoNotes`] — the same as a file with nothing in it.
///
/// `quantisation` is threaded through for `Multiple`'s and `HandWidth`'s
/// onset grouping.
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
/// `2..=8`, `HandWidth { span: 0 }`.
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
            Ok(())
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
        // A percussion row still applies its split, on the untransposed
        // notes (MIDI is drum keys rather than sounding pitches, so there is
        // nothing to shift); it ignores `clef` — every resulting staff is a
        // drum staff.
        let staves = split_staves(&notes, &row.split, quantisation);
        let clefs = vec![Clef::PERCUSSION; staves.len()];
        Source {
            name,
            staves,
            clefs,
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
            Split::HandWidth { span } => {
                let staves = hand_width_split(&notes, *span, quantisation);
                let clefs = hand_width_clefs(row.clef, &staves);
                Source {
                    name,
                    staves,
                    clefs,
                    percussion: false,
                    transpose: None,
                }
            }
        };
        source.transpose = row.transpose;
        source
    })
}

/// A percussion row's split into staves: `None` is one staff (a drum staff
/// has no register to split by, unlike a pitched row's `ByRegister` rule);
/// `Fixed`, `Multiple` and `HandWidth` reuse the same rules a pitched row
/// uses, since nothing about them assumes pitched notes.
fn split_staves(
    notes: &[NoteEvent],
    split: &Split,
    quantisation: &otofu_quantise::Settings,
) -> Vec<Vec<NoteEvent>> {
    match split {
        Split::None => vec![notes.to_vec()],
        Split::Fixed(ranges) => fixed_split(notes, ranges),
        Split::Multiple(count) => multiple_split(notes, *count, quantisation),
        Split::HandWidth { span } => hand_width_split(notes, *span, quantisation),
    }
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
/// MIDI onsets jitter, so this anchors each group at its first onset and
/// keeps adding notes while they start within half a step of that anchor
/// (`step` the smallest note value the quantisation settings hold), instead
/// of flooring `onset / step` to a fixed grid — a flooring rule can split two
/// onsets a few ticks apart that straddle a grid line into separate groups.
/// Groups come out in onset order; within a group, keys ascend.
fn onset_groups(
    notes: &[NoteEvent],
    quantisation: &otofu_quantise::Settings,
) -> Vec<Vec<NoteEvent>> {
    let step = quantisation.smallest_note_value.whole_notes();
    let half_step = step / Beats::from_integer(2);
    let mut sorted: Vec<NoteEvent> = notes.to_vec();
    sorted.sort_by(|a, b| a.onset.cmp(&b.onset).then(a.key.cmp(&b.key)));

    let mut groups: Vec<Vec<NoteEvent>> = Vec::new();
    let mut group_start: Option<Beats> = None;
    for note in sorted {
        let starts_new_group = match group_start {
            Some(start) => note.onset - start >= half_step,
            None => true,
        };
        if starts_new_group {
            groups.push(Vec::new());
            group_start = Some(note.onset);
        }
        groups.last_mut().expect("just pushed").push(note);
    }
    groups
}

/// A hand's position at rest, where its centre returns to once a group
/// leaves it untouched (Design: "Rest positions: right hand 72, left hand
/// 48").
const RIGHT_REST: f64 = 72.0;
const LEFT_REST: f64 = 48.0;

/// Otofu's Hand Width split — Finale names the split but describes no
/// algorithm. Each hand keeps a centre (its recent playing position) and,
/// group by group, is dealt the notes nearer that centre; the result is then
/// reconciled against how wide a hand can stretch, both within the group and
/// against notes the hand is already holding from earlier groups. Returns
/// two staves, right hand first (top), then left.
fn hand_width_split(
    notes: &[NoteEvent],
    span: u8,
    quantisation: &otofu_quantise::Settings,
) -> Vec<Vec<NoteEvent>> {
    let span = i32::from(span);
    let half = span / 2;
    let mut right_centre = RIGHT_REST;
    let mut left_centre = LEFT_REST;
    let mut right_notes: Vec<NoteEvent> = Vec::new();
    let mut left_notes: Vec<NoteEvent> = Vec::new();
    // What each hand is still sounding, for step 3's reach test — pruned to
    // notes not yet finished rather than rescanning every note the hand has
    // ever been dealt.
    let mut right_sounding: Vec<NoteEvent> = Vec::new();
    let mut left_sounding: Vec<NoteEvent> = Vec::new();

    for group in onset_groups(notes, quantisation) {
        let onset = group[0].onset;

        // Step 1: the nearer hand takes each note.
        let mut right: Vec<NoteEvent> = Vec::new();
        let mut left: Vec<NoteEvent> = Vec::new();
        for note in group {
            if nearer_right(note.key, right_centre, left_centre) {
                right.push(note);
            } else {
                left.push(note);
            }
        }

        // Step 2: a hand whose own group notes are too wide sheds its far
        // notes to the other hand; shedding one hand's overflow can put the
        // other over span again, so this repeats until a full round changes
        // neither hand. A chord with no two-hand partition inside span (say,
        // three notes each pair of which already spans more than it) can
        // bounce the same note back and forth forever, so a round that
        // exactly repeats the round before it stops the loop instead.
        let centre_mid = (right_centre + left_centre) / 2.0;
        let mut seen: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        loop {
            let snapshot = (sorted_keys(&right), sorted_keys(&left));
            if seen.contains(&snapshot) {
                break;
            }
            seen.push(snapshot);
            settle_overflow(&mut right, &mut left, span, true, centre_mid);
            settle_overflow(&mut left, &mut right, span, false, centre_mid);
        }

        // Step 3: reach against notes already sounding from earlier groups.
        // Groups come out in onset order, so a sounding note always started
        // before this group's onset; only whether it has finished needs
        // checking.
        right_sounding.retain(|note| note.onset + note.length > onset);
        left_sounding.retain(|note| note.onset + note.length > onset);
        let held_right = sorted_keys(&right_sounding);
        let held_left = sorted_keys(&left_sounding);
        settle_reach(&mut right, &mut left, &held_right, &held_left, span);
        settle_reach(&mut left, &mut right, &held_left, &held_right, span);

        // Step 4: a hand that played moves its centre; the other stays put.
        if !right.is_empty() {
            right_centre = clamp_centre(mean_key(&right), RIGHT_REST, half);
        }
        if !left.is_empty() {
            left_centre = clamp_centre(mean_key(&left), LEFT_REST, half);
        }

        right_sounding.extend(right.iter().cloned());
        left_sounding.extend(left.iter().cloned());
        right_notes.extend(right);
        left_notes.extend(left);
    }

    vec![right_notes, left_notes]
}

/// Step 1's hand for one key: the hand whose centre sits nearer wins; an
/// exact tie goes to the right hand for a key at or above middle C (60), the
/// left otherwise.
fn nearer_right(key: u8, right_centre: f64, left_centre: f64) -> bool {
    let to_right = (f64::from(key) - right_centre).abs();
    let to_left = (f64::from(key) - left_centre).abs();
    match to_right
        .partial_cmp(&to_left)
        .unwrap_or(std::cmp::Ordering::Equal)
    {
        std::cmp::Ordering::Less => true,
        std::cmp::Ordering::Greater => false,
        std::cmp::Ordering::Equal => key >= 60,
    }
}

/// Step 2: while `hand`'s own group notes span more than `span`, the widest
/// gap between them splits it; the far part moves to `other` — the lower
/// part for the right hand (which keeps the upper), the upper part for the
/// left (the mirror rule).
fn settle_overflow(
    hand: &mut Vec<NoteEvent>,
    other: &mut Vec<NoteEvent>,
    span: i32,
    keeps_upper: bool,
    centre_mid: f64,
) {
    loop {
        if hand.len() < 2 {
            return;
        }
        hand.sort_by_key(|note| note.key);
        let min = i32::from(hand[0].key);
        let max = i32::from(hand[hand.len() - 1].key);
        if max - min <= span {
            return;
        }
        let gap = widest_gap(hand, centre_mid);
        let moved: Vec<NoteEvent> = if keeps_upper {
            hand.drain(..=gap).collect()
        } else {
            hand.drain(gap + 1..).collect()
        };
        other.extend(moved);
    }
}

/// The index `i` such that the widest gap in a key-sorted `hand` sits
/// between `hand[i]` and `hand[i + 1]`: the widest gap wins; ties go to the
/// gap whose midpoint sits nearest `centre_mid`, then to the lower gap (kept
/// by scanning low to high and only replacing on a strict improvement).
fn widest_gap(hand: &[NoteEvent], centre_mid: f64) -> usize {
    let mut best = 0;
    let mut best_width = -1;
    let mut best_distance = f64::INFINITY;
    for i in 0..hand.len() - 1 {
        let width = i32::from(hand[i + 1].key) - i32::from(hand[i].key);
        let midpoint = (f64::from(hand[i].key) + f64::from(hand[i + 1].key)) / 2.0;
        let distance = (midpoint - centre_mid).abs();
        if width > best_width || (width == best_width && distance < best_distance) {
            best = i;
            best_width = width;
            best_distance = distance;
        }
    }
    best
}

/// Step 3: while `held` plus `hand`'s own group notes span more than `span`,
/// the group note farthest from any held key moves to `other` — but only
/// when `other`'s held-and-group still fits within `span` once it arrives;
/// otherwise the reach stands as it is.
fn settle_reach(
    hand: &mut Vec<NoteEvent>,
    other: &mut Vec<NoteEvent>,
    held: &[u8],
    held_other: &[u8],
    span: i32,
) {
    loop {
        let keys: Vec<i32> = held
            .iter()
            .map(|&key| i32::from(key))
            .chain(hand.iter().map(|note| i32::from(note.key)))
            .collect();
        let (Some(&min), Some(&max)) = (keys.iter().min(), keys.iter().max()) else {
            return;
        };
        if max - min <= span || hand.is_empty() {
            return;
        }

        let index = farthest_from_held(hand, held);
        let candidate = hand[index].key;
        let other_span_after = {
            let mut other_keys: Vec<i32> = held_other
                .iter()
                .map(|&key| i32::from(key))
                .chain(other.iter().map(|note| i32::from(note.key)))
                .collect();
            other_keys.push(i32::from(candidate));
            other_keys.iter().max().expect("just pushed one")
                - other_keys.iter().min().expect("just pushed one")
        };
        if other_span_after > span {
            return;
        }
        other.push(hand.remove(index));
    }
}

/// The `hand` note farthest from its nearest key in `held` — a note with no
/// held key at all counts as infinitely far, so it is picked before any
/// note that has one; ties go to the lower note.
fn farthest_from_held(hand: &[NoteEvent], held: &[u8]) -> usize {
    let mut best = 0;
    let mut best_distance = -1;
    for (index, note) in hand.iter().enumerate() {
        let distance = held
            .iter()
            .map(|&key| (i32::from(note.key) - i32::from(key)).abs())
            .min()
            .unwrap_or(i32::MAX);
        if distance > best_distance || (distance == best_distance && note.key < hand[best].key) {
            best = index;
            best_distance = distance;
        }
    }
    best
}

/// A hand's keys, sorted, so two hand states can be compared regardless of
/// the order notes happen to sit in the list.
fn sorted_keys(notes: &[NoteEvent]) -> Vec<u8> {
    let mut keys: Vec<u8> = notes.iter().map(|note| note.key).collect();
    keys.sort_unstable();
    keys
}

/// The mean of a non-empty group's keys.
fn mean_key(notes: &[NoteEvent]) -> f64 {
    let sum: i32 = notes.iter().map(|note| i32::from(note.key)).sum();
    f64::from(sum) / notes.len() as f64
}

/// Step 4's centre: the mean, clamped to `half` semitones either side of
/// `rest` (`half` is `span / 2` by integer division, per the Design).
fn clamp_centre(mean: f64, rest: f64, half: i32) -> f64 {
    mean.clamp(rest - f64::from(half), rest + f64::from(half))
}

/// A Hand Width row's clefs: `Clef(c)` on both staves; `ByRegister` reads
/// treble over bass whatever the notes are — the split already tracks which
/// hand plays where, so the per-staff register rule the other splits use
/// does not apply here.
fn hand_width_clefs(choice: ClefChoice, staves: &[Vec<NoteEvent>]) -> Vec<Clef> {
    match choice {
        ClefChoice::Clef(clef) => vec![clef; staves.len()],
        ClefChoice::ByRegister => vec![Clef::TREBLE, Clef::BASS],
    }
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
