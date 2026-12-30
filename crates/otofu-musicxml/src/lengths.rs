//! Writing out the lengths that no single note value has.
//!
//! A note without `<type>` states its length alone, which the reader keeps as
//! [`Duration::Exact`] while it reads: everything placed by time, directions
//! and notes crossing staves among it, then sees the source's own moments.
//! Once curves are paired, each such event becomes the values it is written
//! with, tied where they are notes.

use otofu_model::{
    Beats, Duration, Event, Id, NoteValue, Score, Spanner, SpannerKind, TimeSignature, TupletRatio,
    Voice,
};

/// What an end that fell between values may be moved to, as parts of a whole
/// note, coarsest first. The sixteenth is the smallest value a MIDI import
/// writes unless told otherwise; only the ends of shorter notes take a finer
/// one.
const CAPTURE_GRIDS: [i64; 3] = [16, 32, 64];

/// The least a captured note is written as, and the finest binary position
/// taken as meant in a captured part.
const CAPTURE_LEAST: i64 = 64;

/// The shortest note whose length is left to this pass: half a 256th.
pub(crate) const LEAST_WRITTEN_OUT: Beats = Beats::new_raw(1, 512);

const TRIPLET: TupletRatio = TupletRatio {
    actual: 3,
    normal: 2,
};

/// Whether a moment or length is made of binary values alone.
fn is_binary(at: Beats) -> bool {
    at.denom().unsigned_abs().is_power_of_two() && *at.denom() <= 256
}

/// The value a length is a triplet member of, where it is one.
fn triplet_value(length: Beats) -> Option<NoteValue> {
    single_value(length * Beats::new(3, 2)).filter(|_| !is_binary(length))
}

/// One event written as several, by where the pieces ended up.
struct Split {
    voice: (usize, usize, usize),
    first: usize,
    count: usize,
}

/// Replaces every event of an exact length, which only a note or rest without
/// `<type>` has, save the unprinted spacers holding what no value can.
pub(crate) fn write_out(score: &mut Score) {
    for part_index in 0..score.parts.len() {
        let mut splits = Vec::new();
        let part = &mut score.parts[part_index];
        // A performance leaves lengths that are no sum of values; notation
        // does not.
        let captured = part
            .staves
            .iter()
            .flat_map(|staff| &staff.measures)
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .any(|event| is_to_write(event) && !is_on_grid(event.duration()));
        for (staff_index, staff) in part.staves.iter_mut().enumerate() {
            let mut time = TimeSignature::new(4, 4);
            for (measure_index, measure) in staff.measures.iter_mut().enumerate() {
                if let Some(stated) = &measure.attributes.time {
                    time = stated.clone();
                }
                for (voice_index, voice) in measure.voices.iter_mut().enumerate() {
                    if voice.events.iter().any(is_to_write) {
                        let at = (staff_index, measure_index, voice_index);
                        write_voice(voice, &time, captured, at, &mut splits);
                    }
                }
            }
        }
        if !splits.is_empty() {
            score.assign_ids();
            join(score, part_index, &splits);
        }
    }
    score.assign_ids();
}

/// Whether an event holds a length the reader left to this pass. An unprinted
/// rest shorter than a 256th is instead the rest of a gap no value can hold.
fn is_to_write(event: &Event) -> bool {
    let Duration::Exact(length) = event.duration() else {
        return false;
    };
    match event {
        Event::Chord(_) => true,
        Event::Rest(rest) => {
            rest.visible || length >= NoteValue::TwoHundredFiftySixth.whole_notes()
        }
    }
}

fn is_on_grid(duration: Duration) -> bool {
    matches!(duration, Duration::Exact(length)
        if is_binary(length) || is_binary(length * 3))
}

/// The grid for an end where `notes` meet: the coarsest that neither is much
/// shorter than, so that a short note does not vanish between its ends.
fn grid_for(notes: impl Iterator<Item = Beats>) -> Beats {
    let shortest = notes.min();
    CAPTURE_GRIDS
        .into_iter()
        .map(|parts| Beats::new(1, parts))
        .find(|&grid| shortest.is_none_or(|length| grid <= length * Beats::new(5, 4)))
        .unwrap_or(Beats::new(1, CAPTURE_LEAST))
}

/// Whether an event may be left out when nothing remains of its length.
fn is_bare_rest(event: &Event) -> bool {
    matches!(event, Event::Rest(rest) if rest.directions.is_empty()
        && rest.clef_change.is_none()
        && rest.fermata.is_none())
}

fn write_voice(
    voice: &mut Voice,
    time: &TimeSignature,
    captured: bool,
    at: (usize, usize, usize),
    splits: &mut Vec<Split>,
) {
    // Where the next event starts in the source and as written.
    let mut read = Beats::from_integer(0);
    let mut written = Beats::from_integer(0);
    // The first of a run of triplet members that has not yet filled a value,
    // and how long the run lasts.
    let mut triplet: Option<(usize, Beats)> = None;
    // What the events that keep their values need after the one at hand.
    let mut reserved: Beats = voice
        .events
        .iter()
        .filter(|event| !is_to_write(event))
        .map(|event| event.whole_notes(time))
        .sum();
    // The captured notes still to come, each of which needs some length.
    let mut later = voice
        .events
        .iter()
        .filter(|event| is_to_write(event) && matches!(event, Event::Chord(_)))
        .count() as i64;
    // A voice of rests alone keeps them, however short, or the bar would be
    // empty.
    let silent = voice
        .events
        .iter()
        .all(|event| matches!(event, Event::Rest(_)));
    // Free time has no beats for a rest to respect, and no length of bar to
    // limit a value to, so a wide one stands in for it.
    let beats = if time.is_printed() {
        time.clone()
    } else {
        TimeSignature::new(8, 1)
    };
    let mut events: Vec<Event> = Vec::with_capacity(voice.events.len());
    let mut source = std::mem::take(&mut voice.events).into_iter().peekable();
    while let Some(mut event) = source.next() {
        let length = event.whole_notes(time);
        // A direction that points back to a moment before its note must not
        // come to point before the barline where the note is moved earlier.
        for direction in event.directions_mut() {
            direction.offset = direction.offset.max(-written);
        }
        read += length;
        if !is_to_write(&event) {
            written += length;
            reserved -= length;
            events.push(event);
            continue;
        }
        if matches!(event, Event::Chord(_)) {
            later -= 1;
        }
        let grid = grid_for(
            [Some(&event), source.peek()]
                .into_iter()
                .flatten()
                .filter(|event| matches!(event, Event::Chord(_)))
                .map(|event| event.whole_notes(time)),
        );
        // Binary values and triplet members stand as they are. A performance
        // falls a third of a beat apart by chance, so there a member only
        // continues a triplet that values have started.
        let binary =
            is_binary(written) && is_binary(read) && (!captured || *read.denom() <= CAPTURE_LEAST);
        let exact =
            binary || triplet_value(read - written).is_some() && !(captured && is_binary(written));
        let mut end = if exact {
            read
        } else {
            (read / grid).round() * grid
        };
        if end <= written {
            if is_bare_rest(&event) && !silent {
                continue;
            }
            // Where an earlier end was moved up past this one.
            end = written + Beats::new(1, CAPTURE_LEAST);
        }
        // A value written beside a captured length may be longer than the
        // ticks it was given, so moving an end up can leave the events after it
        // too little of the bar.
        let limit = time.measure_length() - reserved - Beats::new(later, CAPTURE_LEAST);
        if time.is_printed() && end > limit && end - limit <= grid && limit > written {
            // Notes still to come take up what a coarser end leaves over.
            let coarse = CAPTURE_GRIDS
                .into_iter()
                .map(|parts| (limit * parts).floor() / parts)
                .find(|&coarse| coarse > written && limit - coarse <= Beats::new(1, CAPTURE_LEAST));
            end = coarse.filter(|_| later > 0).unwrap_or(limit);
        }
        let length = end - written;
        let member = triplet_value(length);
        let durations = match member {
            Some(value) => vec![Duration::new(value).with_tuplet(TRIPLET)],
            None => match &event {
                Event::Chord(_) => otofu_quantise::tied_values(time, written, end),
                Event::Rest(_) => Some(beats.rests(written, length))
                    .filter(|rests| !rests.iter().any(|rest| matches!(rest, Duration::Exact(_)))),
            }
            // Off the binary grid after a triplet the source left unfinished,
            // where there is no metre to split by.
            .unwrap_or_else(|| {
                vec![Duration::new(
                    NoteValue::closest_at_most(length).unwrap_or(NoteValue::TwoHundredFiftySixth),
                )]
            }),
        };
        written = end;

        let first = events.len();
        let count = durations.len();
        events.extend(pieces(event, durations));
        if count > 1 {
            splits.push(Split {
                voice: at,
                first,
                count,
            });
        }
        if member.is_some() {
            let (start, run) = triplet.unwrap_or((first, Beats::from_integer(0)));
            let run = run + length;
            if run.denom().unsigned_abs().is_power_of_two() {
                *tuplet_marks(&mut events[start]).0 = true;
                *tuplet_marks(&mut events[first]).1 = true;
                triplet = None;
            } else {
                triplet = Some((start, run));
            }
        } else {
            triplet = None;
        }
    }
    voice.events = events;
}

fn single_value(length: Beats) -> Option<NoteValue> {
    NoteValue::ALL
        .into_iter()
        .find(|value| value.whole_notes() == length)
}

/// An event's tuplet start and stop marks.
fn tuplet_marks(event: &mut Event) -> (&mut bool, &mut bool) {
    match event {
        Event::Chord(chord) => (&mut chord.tuplet_start, &mut chord.tuplet_stop),
        Event::Rest(rest) => (&mut rest.tuplet_start, &mut rest.tuplet_stop),
    }
}

/// `event` as one event for each of `durations`. The first keeps what it had,
/// ids included; what is read at a note's end goes to the last.
fn pieces(event: Event, durations: Vec<Duration>) -> impl Iterator<Item = Event> {
    let last = durations.len() - 1;
    let fermata = event.fermata();
    durations
        .into_iter()
        .enumerate()
        .map(move |(index, duration)| {
            let mut piece = event.clone();
            *piece.fermata_mut() = fermata.filter(|_| index == last);
            if index > 0 {
                piece.directions_mut().clear();
                *piece.clef_change_mut() = None;
            }
            match &mut piece {
                Event::Chord(chord) => {
                    chord.duration = duration;
                    chord
                        .articulations
                        .retain(|mark| index == if mark.ends_the_note() { last } else { 0 });
                    if index > 0 {
                        chord.id = Id::UNASSIGNED;
                        for note in &mut chord.notes {
                            note.id = Id::UNASSIGNED;
                            note.accidental = None;
                            note.accidental_parentheses = false;
                            note.fingering = None;
                        }
                        chord.beams.clear();
                        chord.lyrics.clear();
                        chord.graces.clear();
                        chord.arpeggio = None;
                        chord.ornament = None;
                    }
                }
                Event::Rest(rest) => {
                    rest.duration = duration;
                    if index > 0 {
                        rest.id = Id::UNASSIGNED;
                    }
                }
            }
            piece
        })
}

/// Ties each split note's pieces and moves the curve ends that belong at a
/// note's end to its last piece.
fn join(score: &mut Score, part_index: usize, splits: &[Split]) {
    let part = &mut score.parts[part_index];
    let mut ties = Vec::new();
    for split in splits {
        let (staff, measure, voice) = split.voice;
        let events = &part.staves[staff].measures[measure].voices[voice].events;
        let chords: Vec<_> = events[split.first..split.first + split.count]
            .iter()
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(chord),
                Event::Rest(_) => None,
            })
            .collect();
        let [first, .., last] = chords[..] else {
            continue;
        };
        let ids: Vec<(Id, Id)> = std::iter::once((first.id, last.id))
            .chain(
                first
                    .notes
                    .iter()
                    .zip(&last.notes)
                    .map(|(a, b)| (a.id, b.id)),
            )
            .collect();
        for spanner in &mut part.spanners {
            // A tie or glissando leaves a note from its end; every other curve
            // starts with the note and closes where it ends.
            let end = match spanner.kind {
                SpannerKind::Tie | SpannerKind::Glissando { .. } => &mut spanner.from,
                _ => &mut spanner.to,
            };
            if let Some(&(_, moved)) = ids.iter().find(|(old, _)| old == end) {
                *end = moved;
            }
        }
        for pair in chords.windows(2) {
            // Where a chord holds one pitch twice, the heads are joined as the
            // reader pairs them when an export is read back: last first.
            let mut open: Vec<_> = pair[0].notes.iter().collect();
            for to in &pair[1].notes {
                let Some(at) = open.iter().rposition(|from| from.placement == to.placement) else {
                    continue;
                };
                ties.push(Spanner {
                    id: Id::UNASSIGNED,
                    kind: SpannerKind::Tie,
                    from: open.remove(at).id,
                    to: to.id,
                    placement: None,
                    dashed: false,
                });
            }
        }
    }
    part.spanners.extend(ties);
}
