//! Stage 1 `write`: worked examples of the N1–N3 split rules, barline
//! crossing, chord ties, error cases, and a seeded property loop.
//!
//! Rest spellings are not part of what any note-split rule promises — only
//! `TimeSignature::rests` on each segment answers for those — so, except for
//! the handful of cases in this file that pin a rest spelling down on
//! purpose, only the note pieces and their tie points are asserted here.

use otofu_model::{Beats, Duration, NoteValue, TimeSignature, TupletRatio};
use otofu_quantise::{
    MetreMap, NoteAt, QuantiseError, Quantised, Settings, Span, WrittenMeasure, write,
};

fn b(n: i64, d: i64) -> Beats {
    Beats::new(n, d)
}

fn note(onset: Beats, end: Beats, id: u32) -> Span<u32> {
    Span {
        onset,
        end,
        notes: vec![id],
    }
}

fn chord(onset: Beats, end: Beats, ids: Vec<u32>) -> Span<u32> {
    Span {
        onset,
        end,
        notes: ids,
    }
}

fn write_one(time: TimeSignature, spans: Vec<Span<u32>>) -> Quantised<u32> {
    write_with(time, spans, &Settings::default())
}

fn write_with(time: TimeSignature, spans: Vec<Span<u32>>, settings: &Settings) -> Quantised<u32> {
    let metres = MetreMap::constant(time);
    write(&metres, spans, settings).expect("every case here is valid input")
}

/// Every written event of a measure, rests included — unlike [`note_events`],
/// for the handful of cases below that pin the rest spelling down too (a
/// dotted-rest merge, a wide-synthetic-metre segment).
fn all_events(measure: &WrittenMeasure<u32>) -> Vec<(Duration, Vec<u32>)> {
    measure
        .events
        .iter()
        .map(|event| (event.duration, event.notes.clone()))
        .collect()
}

/// The written note (or chord) events of a measure, in order, ignoring rests
/// — which is the binding half of a worked example.
fn note_events(measure: &WrittenMeasure<u32>) -> Vec<(Duration, Vec<u32>)> {
    measure
        .events
        .iter()
        .filter(|event| !event.notes.is_empty())
        .map(|event| (event.duration, event.notes.clone()))
        .collect()
}

/// Every note event's `(measure, event)` position, in performance order.
fn note_positions(result: &Quantised<u32>) -> Vec<(usize, usize)> {
    let mut positions = Vec::new();
    for (m, measure) in result.measures.iter().enumerate() {
        for (e, event) in measure.events.iter().enumerate() {
            if !event.notes.is_empty() {
                positions.push((m, e));
            }
        }
    }
    positions
}

fn at(position: (usize, usize), note: usize) -> NoteAt {
    NoteAt {
        measure: position.0,
        event: position.1,
        note,
    }
}

#[test]
fn a_dotted_half_needs_no_split() {
    let result = write_one(TimeSignature::new(4, 4), vec![note(b(0, 1), b(3, 4), 1)]);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::dotted(NoteValue::Half, 1), vec![1])]
    );
    assert!(result.ties.is_empty());
}

#[test]
fn a_half_crossing_the_middle_of_common_time_splits_and_ties() {
    let result = write_one(TimeSignature::new(4, 4), vec![note(b(1, 4), b(3, 4), 1)]);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Quarter), vec![1]),
            (Duration::new(NoteValue::Quarter), vec![1]),
        ]
    );
    let positions = note_positions(&result);
    assert_eq!(
        result.ties,
        vec![(at(positions[0], 0), at(positions[1], 0))]
    );
}

#[test]
fn a_note_landing_off_the_beat_ties_across_it_while_its_neighbours_stay_whole() {
    let result = write_one(
        TimeSignature::new(4, 4),
        vec![
            note(b(0, 1), b(1, 8), 1),
            note(b(1, 8), b(3, 8), 2),
            note(b(3, 8), b(1, 2), 3),
        ],
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Eighth), vec![1]),
            (Duration::new(NoteValue::Eighth), vec![2]),
            (Duration::new(NoteValue::Eighth), vec![2]),
            (Duration::new(NoteValue::Eighth), vec![3]),
        ]
    );
    let positions = note_positions(&result);
    assert_eq!(
        result.ties,
        vec![(at(positions[1], 0), at(positions[2], 0))]
    );
}

#[test]
fn a_note_spanning_the_odd_third_beat_ties_at_the_middle_of_the_bar() {
    let result = write_one(TimeSignature::new(4, 4), vec![note(b(3, 8), b(5, 8), 1)]);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Eighth), vec![1]),
            (Duration::new(NoteValue::Eighth), vec![1]),
        ]
    );
    let positions = note_positions(&result);
    assert_eq!(
        result.ties,
        vec![(at(positions[0], 0), at(positions[1], 0))]
    );
}

#[test]
fn a_note_almost_filling_common_time_splits_long_note_first() {
    let result = write_one(TimeSignature::new(4, 4), vec![note(b(0, 1), b(7, 8), 1)]);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Half), vec![1]),
            (Duration::dotted(NoteValue::Quarter, 1), vec![1]),
        ]
    );
    let positions = note_positions(&result);
    assert_eq!(
        result.ties,
        vec![(at(positions[0], 0), at(positions[1], 0))]
    );
}

#[test]
fn a_note_crossing_the_barline_ties_into_the_next_measure() {
    let result = write_one(TimeSignature::new(4, 4), vec![note(b(1, 2), b(5, 4), 1)]);
    assert_eq!(result.measures.len(), 2);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Half), vec![1])]
    );
    assert_eq!(
        note_events(&result.measures[1]),
        vec![(Duration::new(NoteValue::Quarter), vec![1])]
    );
    let positions = note_positions(&result);
    assert_eq!(positions[0].0, 0);
    assert_eq!(positions[1].0, 1);
    assert_eq!(
        result.ties,
        vec![(at(positions[0], 0), at(positions[1], 0))]
    );
}

#[test]
fn a_plain_half_inside_three_four_needs_no_split() {
    let result = write_one(TimeSignature::new(3, 4), vec![note(b(1, 4), b(3, 4), 1)]);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Half), vec![1])]
    );
    assert!(result.ties.is_empty());
}

#[test]
fn a_note_starting_off_the_beat_in_three_four_ties_at_the_first_beat() {
    let result = write_one(TimeSignature::new(3, 4), vec![note(b(1, 8), b(3, 4), 1)]);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Eighth), vec![1]),
            (Duration::new(NoteValue::Half), vec![1]),
        ]
    );
    let positions = note_positions(&result);
    assert_eq!(
        result.ties,
        vec![(at(positions[0], 0), at(positions[1], 0))]
    );
}

#[test]
fn cut_time_splits_a_half_across_its_only_beat_boundary() {
    let result = write_one(TimeSignature::new(2, 2), vec![note(b(1, 4), b(3, 4), 1)]);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Quarter), vec![1]),
            (Duration::new(NoteValue::Quarter), vec![1]),
        ]
    );
    let positions = note_positions(&result);
    assert_eq!(
        result.ties,
        vec![(at(positions[0], 0), at(positions[1], 0))]
    );
}

#[test]
fn six_eight_ties_a_dotted_quarter_to_an_eighth_across_its_beat() {
    let result = write_one(TimeSignature::new(6, 8), vec![note(b(0, 1), b(1, 2), 1)]);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::dotted(NoteValue::Quarter, 1), vec![1]),
            (Duration::new(NoteValue::Eighth), vec![1]),
        ]
    );
    let positions = note_positions(&result);
    assert_eq!(
        result.ties,
        vec![(at(positions[0], 0), at(positions[1], 0))]
    );
}

#[test]
fn six_eight_ties_two_eighths_across_its_beat() {
    let result = write_one(TimeSignature::new(6, 8), vec![note(b(1, 4), b(1, 2), 1)]);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Eighth), vec![1]),
            (Duration::new(NoteValue::Eighth), vec![1]),
        ]
    );
    let positions = note_positions(&result);
    assert_eq!(
        result.ties,
        vec![(at(positions[0], 0), at(positions[1], 0))]
    );
}

#[test]
fn nine_eight_writes_a_dotted_half_starting_on_its_second_beat_whole() {
    let result = write_one(TimeSignature::new(9, 8), vec![note(b(3, 8), b(9, 8), 1)]);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::dotted(NoteValue::Half, 1), vec![1])]
    );
    assert!(result.ties.is_empty());
}

#[test]
fn nine_eight_splits_a_whole_bar_note_long_note_first() {
    let result = write_one(TimeSignature::new(9, 8), vec![note(b(0, 1), b(9, 8), 1)]);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::dotted(NoteValue::Half, 1), vec![1]),
            (Duration::dotted(NoteValue::Quarter, 1), vec![1]),
        ]
    );
    let positions = note_positions(&result);
    assert_eq!(
        result.ties,
        vec![(at(positions[0], 0), at(positions[1], 0))]
    );
}

#[test]
fn six_eight_writes_a_dotted_quarter_from_the_start_whole() {
    // "6/8 | [0,3/8) | q. q.r" — the note piece is binding, the rest
    // spelling (and whether it is one dotted rest or two) is not.
    let result = write_one(TimeSignature::new(6, 8), vec![note(b(0, 1), b(3, 8), 1)]);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::dotted(NoteValue::Quarter, 1), vec![1])]
    );
    assert!(result.ties.is_empty());
}

#[test]
fn a_chord_split_across_a_beat_ties_every_slot() {
    let result = write_one(
        TimeSignature::new(4, 4),
        vec![chord(b(1, 4), b(3, 4), vec![10, 20])],
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Quarter), vec![10, 20]),
            (Duration::new(NoteValue::Quarter), vec![10, 20]),
        ]
    );
    let positions = note_positions(&result);
    let mut ties = result.ties.clone();
    ties.sort_by_key(|(from, _)| from.note);
    assert_eq!(
        ties,
        vec![
            (at(positions[0], 0), at(positions[1], 0)),
            (at(positions[0], 1), at(positions[1], 1)),
        ]
    );
}

#[test]
fn a_negative_onset_is_refused() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let error = write(
        &metres,
        vec![note(b(-1, 4), b(0, 1), 1)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::NegativeOnset);
}

#[test]
fn a_span_under_senza_misura_is_refused() {
    let metres = MetreMap::constant(TimeSignature::Free);
    let error = write(
        &metres,
        vec![note(b(0, 1), b(1, 4), 1)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::FreeMetre);
}

#[test]
fn an_endpoint_off_the_grid_this_step_accepts_is_refused() {
    // Denominator 5 is neither dyadic nor triplet-dyadic (3·2^k), so it is
    // refused everywhere, unlike a denominator-3 endpoint inside a beat.
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let error = write(
        &metres,
        vec![note(b(0, 1), b(1, 5), 1)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::OffGrid { at: b(1, 5) });
}

#[test]
fn a_triplet_dyadic_endpoint_in_a_compound_metre_stays_off_grid() {
    // 6/8 is compound: its beat already divides into three, so a further
    // triplet endpoint inside it is refused rather than written.
    let metres = MetreMap::constant(TimeSignature::new(6, 8));
    let error = write(
        &metres,
        vec![note(b(0, 1), b(1, 12), 1)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::OffGrid { at: b(1, 12) });
}

// N4 — Soften Syncopations.

#[test]
fn a_quarter_half_a_beat_early_ties_across_beat_two_when_softening_is_off() {
    let result = write_one(
        TimeSignature::new(4, 4),
        vec![
            note(b(0, 1), b(1, 8), 1),
            note(b(1, 8), b(3, 8), 2),
            note(b(3, 8), b(1, 2), 3),
        ],
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Eighth), vec![1]),
            (Duration::new(NoteValue::Eighth), vec![2]),
            (Duration::new(NoteValue::Eighth), vec![2]),
            (Duration::new(NoteValue::Eighth), vec![3]),
        ]
    );
    let positions = note_positions(&result);
    assert_eq!(
        result.ties,
        vec![(at(positions[1], 0), at(positions[2], 0))]
    );
}

#[test]
fn a_quarter_half_a_beat_early_crosses_beat_two_whole_when_softening_is_on() {
    let settings = Settings {
        soften_syncopations: true,
        ..Settings::default()
    };
    let result = write_with(
        TimeSignature::new(4, 4),
        vec![
            note(b(0, 1), b(1, 8), 1),
            note(b(1, 8), b(3, 8), 2),
            note(b(3, 8), b(1, 2), 3),
        ],
        &settings,
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Eighth), vec![1]),
            (Duration::new(NoteValue::Quarter), vec![2]),
            (Duration::new(NoteValue::Eighth), vec![3]),
        ]
    );
    assert!(result.ties.is_empty());
}

#[test]
fn softening_never_lets_a_note_cross_beat_three_because_it_is_odd_numbered() {
    let settings = Settings {
        soften_syncopations: true,
        ..Settings::default()
    };
    let result = write_with(
        TimeSignature::new(4, 4),
        vec![note(b(3, 8), b(5, 8), 1)],
        &settings,
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Eighth), vec![1]),
            (Duration::new(NoteValue::Eighth), vec![1]),
        ]
    );
    let positions = note_positions(&result);
    assert_eq!(
        result.ties,
        vec![(at(positions[0], 0), at(positions[1], 0))]
    );
}

#[test]
fn softening_turns_a_tied_half_in_cut_time_into_one_note() {
    let settings = Settings {
        soften_syncopations: true,
        ..Settings::default()
    };
    let result = write_with(
        TimeSignature::new(2, 2),
        vec![note(b(1, 4), b(3, 4), 1)],
        &settings,
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Half), vec![1])]
    );
    assert!(result.ties.is_empty());
}

#[test]
fn softening_never_applies_in_a_compound_metre() {
    // 6/8's only beat boundary sits at 3/8, an even multiple of the eighth
    // beat unit, not an odd one — N4 has nothing to grant here even before
    // the compound gate is checked, so this also stands as a sanity check
    // that turning softening on does not change a compound-metre split.
    let settings = Settings {
        soften_syncopations: true,
        ..Settings::default()
    };
    let result = write_with(
        TimeSignature::new(6, 8),
        vec![note(b(1, 4), b(1, 2), 1)],
        &settings,
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Eighth), vec![1]),
            (Duration::new(NoteValue::Eighth), vec![1]),
        ]
    );
}

// Dotted rests.

#[test]
fn four_four_merges_a_half_and_quarter_rest_from_beat_one_when_simple_dotted_rests_are_on() {
    let settings = Settings {
        allow_dotted_rests_in_simple_meters: true,
        ..Settings::default()
    };
    let result = write_with(
        TimeSignature::new(4, 4),
        vec![note(b(3, 4), b(1, 1), 1)],
        &settings,
    );
    assert_eq!(
        all_events(&result.measures[0]),
        vec![
            (Duration::dotted(NoteValue::Half, 1), vec![]),
            (Duration::new(NoteValue::Quarter), vec![1]),
        ]
    );
}

#[test]
fn four_four_keeps_a_half_and_quarter_rest_separate_when_simple_dotted_rests_are_off() {
    let result = write_one(TimeSignature::new(4, 4), vec![note(b(3, 4), b(1, 1), 1)]);
    assert_eq!(
        all_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Half), vec![]),
            (Duration::new(NoteValue::Quarter), vec![]),
            (Duration::new(NoteValue::Quarter), vec![1]),
        ]
    );
}

#[test]
fn four_four_never_merges_a_quarter_and_half_rest_from_beat_two() {
    // The pair only merges coarser-then-finer; a quarter followed by a half
    // is the reverse, so it never merges even with the setting on.
    let settings = Settings {
        allow_dotted_rests_in_simple_meters: true,
        ..Settings::default()
    };
    let result = write_with(
        TimeSignature::new(4, 4),
        vec![note(b(0, 1), b(1, 4), 1)],
        &settings,
    );
    assert_eq!(
        all_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Quarter), vec![1]),
            (Duration::new(NoteValue::Quarter), vec![]),
            (Duration::new(NoteValue::Half), vec![]),
        ]
    );
}

#[test]
fn six_eight_writes_the_trailing_rest_as_one_dotted_quarter_by_default() {
    // "6/8 | [0,3/8) | q. q.r" — compound dotted rests default on.
    let result = write_one(TimeSignature::new(6, 8), vec![note(b(0, 1), b(3, 8), 1)]);
    assert_eq!(
        all_events(&result.measures[0]),
        vec![
            (Duration::dotted(NoteValue::Quarter, 1), vec![1]),
            (Duration::dotted(NoteValue::Quarter, 1), vec![]),
        ]
    );
}

#[test]
fn six_eight_splits_the_trailing_rest_when_compound_dotted_rests_are_off() {
    // "off: q. qr er"
    let settings = Settings {
        allow_dotted_rests_in_compound_meters: false,
        ..Settings::default()
    };
    let result = write_with(
        TimeSignature::new(6, 8),
        vec![note(b(0, 1), b(3, 8), 1)],
        &settings,
    );
    assert_eq!(
        all_events(&result.measures[0]),
        vec![
            (Duration::dotted(NoteValue::Quarter, 1), vec![1]),
            (Duration::new(NoteValue::Quarter), vec![]),
            (Duration::new(NoteValue::Eighth), vec![]),
        ]
    );
}

#[test]
fn nine_eight_writes_the_leading_rest_as_one_dotted_quarter_by_default() {
    // "9/8 | [3/8,9/8) | q.r h." — compound dotted rests default on.
    let result = write_one(TimeSignature::new(9, 8), vec![note(b(3, 8), b(9, 8), 1)]);
    assert_eq!(
        all_events(&result.measures[0]),
        vec![
            (Duration::dotted(NoteValue::Quarter, 1), vec![]),
            (Duration::dotted(NoteValue::Half, 1), vec![1]),
        ]
    );
}

#[test]
fn nine_eight_splits_the_leading_rest_when_compound_dotted_rests_are_off() {
    let settings = Settings {
        allow_dotted_rests_in_compound_meters: false,
        ..Settings::default()
    };
    let result = write_with(
        TimeSignature::new(9, 8),
        vec![note(b(3, 8), b(9, 8), 1)],
        &settings,
    );
    assert_eq!(
        all_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Quarter), vec![]),
            (Duration::new(NoteValue::Eighth), vec![]),
            (Duration::dotted(NoteValue::Half, 1), vec![1]),
        ]
    );
}

// Triplet beats.

#[test]
fn beat_two_of_common_time_writes_three_triplet_eighths_with_tuplet_flags() {
    let result = write_one(
        TimeSignature::new(4, 4),
        vec![
            note(b(1, 4), b(1, 3), 1),
            note(b(1, 3), b(5, 12), 2),
            note(b(5, 12), b(1, 2), 3),
        ],
    );
    let triplet = Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2));
    assert_eq!(
        all_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Quarter), vec![]),
            (triplet, vec![1]),
            (triplet, vec![2]),
            (triplet, vec![3]),
            (Duration::new(NoteValue::Half), vec![]),
        ]
    );
    assert!(result.ties.is_empty());
    let events = &result.measures[0].events;
    assert!(events[1].tuplet_start && !events[1].tuplet_stop);
    assert!(!events[2].tuplet_start && !events[2].tuplet_stop);
    assert!(!events[3].tuplet_start && events[3].tuplet_stop);
    assert!(!events[0].tuplet_start && !events[4].tuplet_stop);
}

#[test]
fn a_note_filling_a_whole_beat_is_never_read_as_a_triplet_beat() {
    // Only a span endpoint strictly inside a beat can flag it as one; a note
    // that exactly fills the beat has no such endpoint.
    let result = write_one(TimeSignature::new(4, 4), vec![note(b(1, 4), b(1, 2), 1)]);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Quarter), vec![1])]
    );
    assert!(
        result.measures[0]
            .events
            .iter()
            .all(|event| !event.tuplet_start
                && !event.tuplet_stop
                && event.duration.tuplet().is_none())
    );
}

#[test]
fn a_triplet_endpoint_is_refused_outside_a_simple_ungrouped_metre() {
    let metres = MetreMap::constant(TimeSignature::grouped(vec![3, 2], 8));
    let error = write(
        &metres,
        vec![note(b(0, 1), b(1, 12), 1)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::OffGrid { at: b(1, 12) });
}

// Parity with `TimeSignature::rests` for a metre with no grouping to make a
// segment visible for its own sake.

#[test]
fn stage_one_rests_match_time_signature_rests_for_every_dyadic_gap_in_four_four_and_three_four() {
    let settings = Settings {
        allow_dotted_rests_in_simple_meters: false,
        ..Settings::default()
    };
    for time in [TimeSignature::new(4, 4), TimeSignature::new(3, 4)] {
        let measure_length = time.measure_length();
        let steps = (measure_length * Beats::new(16, 1)).to_integer();
        for from_sixteenths in 0..steps {
            let from = Beats::new(from_sixteenths, 16);
            for len_sixteenths in 1..=(steps - from_sixteenths) {
                let len = Beats::new(len_sixteenths, 16);
                let to = from + len;
                if from == Beats::from_integer(0) && to == measure_length {
                    // write() cannot be asked for one bar with no notes at
                    // all in it without producing no measures at all; the
                    // Duration::Measure case is covered directly elsewhere.
                    continue;
                }
                let mut spans = Vec::new();
                if from > Beats::from_integer(0) {
                    spans.push(note(Beats::from_integer(0), from, 100));
                }
                if to < measure_length {
                    spans.push(note(to, measure_length, 200));
                }
                let result = write_with(time.clone(), spans, &settings);
                let rests: Vec<Duration> = result.measures[0]
                    .events
                    .iter()
                    .filter(|event| event.notes.is_empty())
                    .map(|event| event.duration)
                    .collect();
                assert_eq!(
                    rests,
                    time.rests(from, len),
                    "{time:?} [{from},{to}) broke parity with TimeSignature::rests"
                );
            }
        }
    }
}

/// A small, hand-written linear congruential generator — the PCG multiplier
/// and increment, used only for their statistical properties, not for any
/// cryptographic one.
struct Lcg(u64);

impl Lcg {
    fn next_u64(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }
}

/// A chain of arbitrary dyadic spans on a 1/16 grid, as the original loop
/// (before triplet beats existed) always built.
fn dyadic_case(rng: &mut Lcg) -> Vec<Span<u32>> {
    let span_count = 1 + rng.below(3);
    let mut spans = Vec::new();
    let mut cursor = Beats::new(rng.below(16) as i64, 16);
    for id in 0..span_count {
        if rng.below(3) == 0 {
            cursor += Beats::new(rng.below(9) as i64, 16);
        }
        let length = Beats::new(1 + rng.below(32) as i64, 16);
        let end = cursor + length;
        spans.push(Span {
            onset: cursor,
            end,
            notes: vec![id as u32],
        });
        cursor = end;
    }
    spans
}

/// One measure of spans in a simple ungrouped metre with one randomly chosen
/// beat always divided into three equal triplet pieces, and every other beat
/// either one plain note or silence.
fn triplet_case(rng: &mut Lcg, time: &TimeSignature) -> Vec<Span<u32>> {
    let beat = time.beat_length();
    let beat_count = (time.measure_length() / beat).to_integer();
    let triplet_beat = rng.below(beat_count as u64);

    let mut spans = Vec::new();
    let mut id = 0u32;
    for beat_index in 0..beat_count {
        let start = beat * Beats::from_integer(beat_index);
        if beat_index as u64 == triplet_beat {
            let third = beat / Beats::from_integer(3);
            for k in 0..3 {
                let onset = start + third * Beats::from_integer(k);
                let end = onset + third;
                spans.push(Span {
                    onset,
                    end,
                    notes: vec![id],
                });
                id += 1;
            }
        } else if rng.below(2) == 0 {
            spans.push(Span {
                onset: start,
                end: start + beat,
                notes: vec![id],
            });
            id += 1;
        }
    }
    spans
}

/// No `Duration::Exact` escaped, no plain (non-tuplet) value is finer than
/// `settings.smallest_note_value`, and every measure sums to its own length.
fn check_measures_fill_and_stay_plain(case: u32, result: &Quantised<u32>, settings: &Settings) {
    let smallest = settings.smallest_note_value.whole_notes();
    for measure in &result.measures {
        let mut total = Beats::from_integer(0);
        for event in &measure.events {
            assert!(
                !matches!(event.duration, Duration::Exact(_)),
                "case {case}: an exact duration escaped stage 1"
            );
            if event.duration.tuplet().is_none()
                && let Some(value) = event.duration.value()
            {
                assert!(
                    value.whole_notes() >= smallest,
                    "case {case}: a plain value finer than smallest_note_value escaped stage 1"
                );
            }
            total += event.duration.whole_notes(&measure.time);
        }
        assert_eq!(
            total,
            measure.time.measure_length(),
            "case {case}: a measure did not fill its length"
        );
    }
}

/// Walking a measure's events, tuplet depth never exceeds one and always
/// returns to zero: every `tuplet_start` is matched by exactly one later
/// `tuplet_stop`.
fn check_tuplet_flags_balance(case: u32, result: &Quantised<u32>) {
    for (m, measure) in result.measures.iter().enumerate() {
        let mut depth = 0;
        for (e, event) in measure.events.iter().enumerate() {
            if event.tuplet_start {
                depth += 1;
                assert!(
                    depth <= 1,
                    "case {case}: measure {m} event {e} opened a nested tuplet"
                );
            }
            if event.tuplet_stop {
                assert!(
                    depth >= 1,
                    "case {case}: measure {m} event {e} closed a tuplet that was never opened"
                );
                depth -= 1;
            }
        }
        assert_eq!(
            depth, 0,
            "case {case}: measure {m} ended with an unbalanced tuplet"
        );
    }
}

/// Every span's own pieces can be found, in order, exactly spanning where it
/// was asked to sound, tied consecutively to each other.
fn check_every_span_rebuilt(case: u32, spans: &[Span<u32>], result: &Quantised<u32>) {
    // Flatten to absolute positions so each span's own pieces can be picked
    // out and checked against where it was asked to sound.
    let mut absolute: Vec<(usize, usize, Beats, Beats, Vec<u32>)> = Vec::new();
    let mut position = Beats::from_integer(0);
    for (m, measure) in result.measures.iter().enumerate() {
        for (e, event) in measure.events.iter().enumerate() {
            let length = event.duration.whole_notes(&measure.time);
            if !event.notes.is_empty() {
                absolute.push((m, e, position, position + length, event.notes.clone()));
            }
            position += length;
        }
    }

    for (id, span) in spans.iter().enumerate() {
        let mut pieces: Vec<_> = absolute
            .iter()
            .filter(|(_, _, _, _, notes)| notes == &vec![id as u32])
            .collect();
        pieces.sort_by_key(|(_, _, start, _, _)| *start);
        assert!(!pieces.is_empty(), "case {case}: a span vanished");
        assert_eq!(
            pieces.first().unwrap().2,
            span.onset,
            "case {case}: a span's start moved"
        );
        assert_eq!(
            pieces.last().unwrap().3,
            span.end,
            "case {case}: a span's end moved"
        );
        for pair in pieces.windows(2) {
            assert_eq!(
                pair[0].3, pair[1].2,
                "case {case}: a span's pieces left a gap between them"
            );
            let expected = (
                NoteAt {
                    measure: pair[0].0,
                    event: pair[0].1,
                    note: 0,
                },
                NoteAt {
                    measure: pair[1].0,
                    event: pair[1].1,
                    note: 0,
                },
            );
            assert!(
                result.ties.contains(&expected),
                "case {case}: consecutive pieces of a span were not tied"
            );
        }
    }
}

// H2 — no panic on an endpoint finer than the shortest written value.

#[test]
fn an_endpoint_finer_than_the_shortest_written_value_is_refused_not_panicked() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let error = write(
        &metres,
        vec![note(b(0, 1), b(1, 1024), 1)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::OffGrid { at: b(1, 1024) });
}

#[test]
fn a_rest_finer_than_the_shortest_written_value_is_refused_not_panicked() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let error = write(
        &metres,
        vec![note(b(1, 1024), b(1, 4), 1)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::OffGrid { at: b(1, 1024) });
}

#[test]
fn a_span_that_would_scale_finer_than_the_shortest_value_inside_a_triplet_beat_is_refused() {
    // 0 and 1/256 are each on the grid alone, and 1/12 flags beat one of 4/4
    // as a triplet beat; but (1/256 - 0) scaled 3/2 is finer than any value
    // this step ever writes.
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let error = write(
        &metres,
        vec![note(b(0, 1), b(1, 256), 1), note(b(1, 12), b(1, 4), 2)],
        &Settings::default(),
    )
    .unwrap_err();
    assert!(
        matches!(error, QuantiseError::OffGrid { .. }),
        "expected OffGrid, got {error:?}"
    );
}

#[test]
fn a_span_starting_finer_than_the_shortest_value_inside_a_triplet_beat_is_refused() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let error = write(
        &metres,
        vec![note(b(1, 256), b(1, 12), 1)],
        &Settings::default(),
    )
    .unwrap_err();
    assert!(
        matches!(error, QuantiseError::OffGrid { .. }),
        "expected OffGrid, got {error:?}"
    );
}

// H3 — preconditions on `spans`.

#[test]
fn spans_out_of_order_are_refused() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let error = write(
        &metres,
        vec![note(b(1, 4), b(1, 2), 1), note(b(0, 1), b(1, 4), 2)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::SpansNotSorted);
}

#[test]
fn overlapping_spans_are_refused() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let error = write(
        &metres,
        vec![note(b(0, 1), b(1, 2), 1), note(b(1, 4), b(3, 4), 2)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::OverlappingSpans);
}

#[test]
fn two_spans_sharing_an_onset_are_refused_as_overlapping() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let error = write(
        &metres,
        vec![note(b(0, 1), b(1, 4), 1), note(b(0, 1), b(1, 4), 2)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::OverlappingSpans);
}

#[test]
fn a_span_whose_end_is_not_after_its_onset_is_refused() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let error = write(
        &metres,
        vec![note(b(1, 4), b(1, 4), 1)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::EmptySpan);
}

#[test]
fn a_span_with_no_notes_is_refused() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let error = write(
        &metres,
        vec![chord(b(0, 1), b(1, 4), vec![])],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::EmptyNotes);
}

// M3 — inside a triplet beat, N1 alone governs; no alignment requirement.

#[test]
fn inside_a_triplet_beat_a_dyadic_end_needs_only_a_plain_value_not_alignment() {
    let result = write_one(
        TimeSignature::new(4, 4),
        vec![note(b(0, 1), b(1, 12), 1), note(b(1, 12), b(1, 4), 2)],
    );
    let triplet_eighth = Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2));
    let triplet_quarter = Duration::new(NoteValue::Quarter).with_tuplet(TupletRatio::new(3, 2));
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(triplet_eighth, vec![1]), (triplet_quarter, vec![2])]
    );
    assert!(result.ties.is_empty(), "no split piece should need a tie");
}

// M5 — a metre with no beats, or a zero beat type, is refused rather than
// hanging `measures_covering`.

#[test]
fn a_metre_with_no_beats_is_refused_not_hung() {
    let metres = MetreMap::constant(TimeSignature::new(0, 4));
    let error = write(
        &metres,
        vec![note(b(0, 1), b(1, 4), 1)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::ZeroLengthMetre);
}

#[test]
fn a_metre_with_a_zero_beat_type_is_refused() {
    let metres = MetreMap::constant(TimeSignature::new(4, 0));
    let error = write(
        &metres,
        vec![note(b(0, 1), b(1, 4), 1)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::ZeroLengthMetre);
}

// M6 — `MetreMap::with_measures` asks for a minimum measure count.

#[test]
fn without_with_measures_an_empty_span_list_still_answers_no_measures() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let result = write(&metres, Vec::<Span<u32>>::new(), &Settings::default()).unwrap();
    assert!(result.measures.is_empty());
}

#[test]
fn with_measures_pads_an_empty_span_list_with_whole_bar_rests() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4)).with_measures(3);
    let result = write(&metres, Vec::<Span<u32>>::new(), &Settings::default()).unwrap();
    assert_eq!(result.measures.len(), 3);
    for measure in &result.measures {
        assert_eq!(measure.events.len(), 1);
        assert_eq!(measure.events[0].duration, Duration::Measure);
        assert!(measure.events[0].notes.is_empty());
    }
}

#[test]
fn with_measures_pads_past_whatever_the_spans_alone_would_reach() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4)).with_measures(3);
    let result = write(
        &metres,
        vec![note(b(0, 1), b(1, 4), 1)],
        &Settings::default(),
    )
    .unwrap();
    assert_eq!(result.measures.len(), 3);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Quarter), vec![1])]
    );
}

// L1 — softening never crosses a boundary of level <= 1, such as the true
// middle of the bar in 6/4 or 10/4.

#[test]
fn softening_never_crosses_the_middle_of_the_bar_in_six_four() {
    let settings = Settings {
        soften_syncopations: true,
        ..Settings::default()
    };
    let result = write_with(
        TimeSignature::new(6, 4),
        vec![note(b(5, 8), b(7, 8), 1)],
        &settings,
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Eighth), vec![1]),
            (Duration::new(NoteValue::Eighth), vec![1]),
        ]
    );
    let positions = note_positions(&result);
    assert_eq!(
        result.ties,
        vec![(at(positions[0], 0), at(positions[1], 0))]
    );
}

// L2 — a compound or additive rest segment is phased from the start of its
// own beat or group, not from the bar start, so it never starts at a
// position finer than its own written value within that unit.

#[test]
fn compound_and_additive_rests_are_phased_from_their_own_beat_or_group() {
    for (time, unit_boundary) in [
        (TimeSignature::new(6, 8), b(3, 8)),
        (TimeSignature::grouped(vec![3, 2], 8), b(3, 8)),
    ] {
        let result = write_one(time.clone(), vec![note(b(0, 1), b(1, 16), 1)]);
        let measure = &result.measures[0];
        let mut position = Beats::from_integer(0);
        for event in &measure.events {
            let length = event.duration.whole_notes(&time);
            if event.notes.is_empty() {
                let unit_start = if position < unit_boundary {
                    Beats::from_integer(0)
                } else {
                    unit_boundary
                };
                let offset = position - unit_start;
                assert!(
                    (offset / length).is_integer(),
                    "{time:?}: rest at {position} (offset {offset} into its own beat or \
                     group) starts finer than its own value {length}"
                );
            }
            position += length;
        }
    }
}

#[test]
fn property_measures_fill_up_and_every_span_is_rebuilt_from_its_written_pieces() {
    let metres = [
        TimeSignature::new(4, 4),
        TimeSignature::new(3, 4),
        TimeSignature::new(2, 2),
        TimeSignature::new(6, 8),
        TimeSignature::new(9, 8),
        TimeSignature::new(12, 8),
        TimeSignature::grouped(vec![3, 2], 4),
        TimeSignature::grouped(vec![2, 2, 3], 8),
    ];
    let triplet_capable = [
        TimeSignature::new(4, 4),
        TimeSignature::new(3, 4),
        TimeSignature::new(2, 2),
    ];
    let mut rng = Lcg(0x5eed_5eed_5eed_5eed);

    for case in 0..1000 {
        let time = metres[rng.below(metres.len() as u64) as usize].clone();
        let settings = Settings {
            soften_syncopations: rng.below(2) == 0,
            ..Settings::default()
        };

        let spans = if triplet_capable.contains(&time) && rng.below(4) == 0 {
            triplet_case(&mut rng, &time)
        } else {
            dyadic_case(&mut rng)
        };

        let metre_map = MetreMap::constant(time);
        let result = write(&metre_map, spans.clone(), &settings)
            .unwrap_or_else(|error| panic!("case {case}: {error}"));

        check_measures_fill_and_stay_plain(case, &result, &settings);
        check_tuplet_flags_balance(case, &result);
        check_every_span_rebuilt(case, &spans, &result);
    }
}
