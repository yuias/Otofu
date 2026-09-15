//! Stage 1 `write`: the plan's worked examples, barline crossing, chord ties,
//! error cases, and a seeded property loop.
//!
//! Only rows with no triplet and no `Soften Syncopations` are asserted, per
//! `.claude/quantise-plan.md`: "Not binding: rest spellings, which must come
//! from `rests` on each segment." Rests are therefore never asserted
//! literally here — only the note pieces and their tie points are.

use otofu_model::{Beats, Duration, NoteValue, TimeSignature};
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
    let metres = MetreMap::constant(time);
    write(&metres, spans, &Settings::default()).expect("every case here is valid input")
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
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let error = write(
        &metres,
        vec![note(b(0, 1), b(1, 3), 1)],
        &Settings::default(),
    )
    .unwrap_err();
    assert_eq!(error, QuantiseError::OffGrid { onset: b(1, 3) });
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

#[test]
fn property_measures_fill_up_and_every_span_is_rebuilt_from_its_written_pieces() {
    let metres = [
        TimeSignature::new(4, 4),
        TimeSignature::new(3, 4),
        TimeSignature::new(2, 2),
        TimeSignature::new(6, 8),
        TimeSignature::new(9, 8),
        TimeSignature::new(12, 8),
        TimeSignature::grouped(vec![3, 2], 8),
    ];
    let mut rng = Lcg(0x5eed_5eed_5eed_5eed);

    for case in 0..500 {
        let time = metres[rng.below(metres.len() as u64) as usize].clone();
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

        let metre_map = MetreMap::constant(time);
        let result = write(&metre_map, spans.clone(), &Settings::default())
            .unwrap_or_else(|error| panic!("case {case}: {error}"));

        for measure in &result.measures {
            let mut total = Beats::from_integer(0);
            for event in &measure.events {
                assert!(
                    !matches!(event.duration, Duration::Exact(_)),
                    "case {case}: an exact duration escaped stage 1"
                );
                total += event.duration.whole_notes(&measure.time);
            }
            assert_eq!(
                total,
                measure.time.measure_length(),
                "case {case}: a measure did not fill its length"
            );
        }

        // Flatten to absolute positions so each span's own pieces can be
        // picked out and checked against where it was asked to sound.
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
}
