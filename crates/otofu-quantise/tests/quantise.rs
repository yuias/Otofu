//! Stage 2 `quantise`: worked examples of snapping and chording, the Mix
//! Rhythms boundary, gap filling, and seeded property loops.
//!
//! As in `tests/write.rs`, rest spellings are never asserted literally —
//! only note events (via [`note_events`]) and, where a test cares about
//! exact placement, the flattened absolute position of every event.

use otofu_model::{Beats, Duration, NoteValue, TimeSignature};
use otofu_quantise::{
    MetreMap, NoteAt, Performed, Quantised, Rhythm, Settings, WrittenMeasure, quantise, write,
};

fn b(n: i64, d: i64) -> Beats {
    Beats::new(n, d)
}

fn p(onset: Beats, length: Beats, id: u32) -> Performed<u32> {
    Performed {
        onset,
        length,
        payload: id,
    }
}

fn quantise_one(time: TimeSignature, notes: Vec<Performed<u32>>) -> Quantised<u32> {
    quantise_with(time, notes, &Settings::default())
}

fn quantise_with(
    time: TimeSignature,
    notes: Vec<Performed<u32>>,
    settings: &Settings,
) -> Quantised<u32> {
    let metres = MetreMap::constant(time);
    quantise(&metres, notes, settings).expect("every case here is valid input")
}

/// The written note (or chord) events of a measure, in order, ignoring rests.
fn note_events(measure: &WrittenMeasure<u32>) -> Vec<(Duration, Vec<u32>)> {
    measure
        .events
        .iter()
        .filter(|event| !event.notes.is_empty())
        .map(|event| (event.duration, event.notes.clone()))
        .collect()
}

/// Every written event, rests included, as `(measure, event, start, end,
/// notes)` in absolute whole notes from the start of the piece.
fn flatten(result: &Quantised<u32>) -> Vec<(usize, usize, Beats, Beats, Vec<u32>)> {
    let mut absolute = Vec::new();
    let mut position = Beats::from_integer(0);
    for (m, measure) in result.measures.iter().enumerate() {
        for (e, event) in measure.events.iter().enumerate() {
            let length = event.duration.whole_notes(&measure.time);
            absolute.push((m, e, position, position + length, event.notes.clone()));
            position += length;
        }
    }
    absolute
}

/// A note's own span among [`flatten`]'s output: the one non-rest event
/// whose `notes` contains `id`, panicking if it is not exactly one.
fn only_span(events: &[(usize, usize, Beats, Beats, Vec<u32>)], id: u32) -> (Beats, Beats) {
    let mut matches = events
        .iter()
        .filter(|(_, _, _, _, notes)| notes.contains(&id));
    let (_, _, start, end, _) = matches.next().expect("note vanished");
    assert!(matches.next().is_none(), "note {id} split into more than one piece");
    (*start, *end)
}

#[test]
fn a_note_snaps_its_onset_and_length_to_the_sixteenth_grid() {
    let result = quantise_one(TimeSignature::new(4, 4), vec![p(b(49, 100), b(13, 50), 1)]);
    let events = flatten(&result);
    let (start, end) = only_span(&events, 1);
    assert_eq!(start, b(1, 2));
    assert_eq!(end - start, b(1, 4));
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Quarter), vec![1])]
    );
}

#[test]
fn a_note_shorter_than_remove_notes_smaller_than_is_dropped_before_chording() {
    let result = quantise_one(
        TimeSignature::new(4, 4),
        vec![
            p(b(0, 1), b(1, 100), 1),
            p(b(0, 1), b(1, 4), 2),
        ],
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Quarter), vec![2])]
    );
}

#[test]
fn onsets_close_enough_to_snap_together_become_one_chord_in_input_order() {
    // C at [0, 1/4), E at [1/100, 1/5): both onsets round to 0, and the
    // chord's end is E's own snap (3/16) or C's (1/4), whichever is later.
    let result = quantise_one(
        TimeSignature::new(4, 4),
        vec![
            p(b(0, 1), b(1, 4), 10),
            p(b(1, 100), b(19, 100), 20),
        ],
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Quarter), vec![10, 20])]
    );
}

#[test]
fn a_single_voice_never_overlaps_itself() {
    // A would snap to a dotted quarter (3/8) reaching past B's own onset
    // (1/4); single-voice truncation stops it at B instead.
    let result = quantise_one(
        TimeSignature::new(4, 4),
        vec![p(b(0, 1), b(3, 8), 1), p(b(1, 4), b(1, 4), 2)],
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Quarter), vec![1]),
            (Duration::new(NoteValue::Quarter), vec![2]),
        ]
    );
}

#[test]
fn two_onsets_exactly_on_the_triplet_grid_are_read_as_a_triplet() {
    // Beat 2 of 4/4 (start 1/4): onsets at 1/4 + 1/12 and 1/4 + 2/12 sit
    // exactly on the triplet grid and only within a sixteenth of the dyadic
    // one, so err_t (0) is well under 0.6 * err_d.
    let result = quantise_one(
        TimeSignature::new(4, 4),
        vec![
            p(b(1, 3), b(1, 12), 1),
            p(b(5, 12), b(1, 12), 2),
        ],
    );
    let triplets: Vec<_> = result.measures[0]
        .events
        .iter()
        .filter(|event| !event.notes.is_empty())
        .collect();
    assert_eq!(triplets.len(), 2);
    for event in triplets {
        assert!(event.duration.tuplet().is_some(), "expected a triplet reading");
    }
}

#[test]
fn two_onsets_exactly_on_the_dyadic_grid_are_never_read_as_a_triplet() {
    // Same beat, but onsets at 1/4 + 1/16 and 1/4 + 2/16: err_d is 0, so no
    // triplet reading (whose err_t here is 1/16) can ever beat it.
    let result = quantise_one(
        TimeSignature::new(4, 4),
        vec![
            p(b(5, 16), b(1, 16), 1),
            p(b(3, 8), b(1, 16), 2),
        ],
    );
    let events: Vec<_> = result.measures[0]
        .events
        .iter()
        .filter(|event| !event.notes.is_empty())
        .collect();
    assert_eq!(events.len(), 2);
    for event in events {
        assert!(event.duration.tuplet().is_none(), "expected no triplet reading");
        assert_eq!(event.duration.value(), Some(NoteValue::Sixteenth));
    }
}

#[test]
fn no_tuplets_never_reads_a_beat_as_a_triplet() {
    let settings = Settings {
        rhythm: Rhythm::NoTuplets,
        ..Settings::default()
    };
    let result = quantise_with(
        TimeSignature::new(4, 4),
        vec![
            p(b(1, 3), b(1, 12), 1),
            p(b(5, 12), b(1, 12), 2),
        ],
        &settings,
    );
    for measure in &result.measures {
        for event in &measure.events {
            assert!(event.duration.tuplet().is_none(), "No Tuplets wrote one anyway");
        }
    }
}

#[test]
fn minimize_number_of_rests_fills_a_short_gap_inside_a_bar() {
    let result = quantise_one(
        TimeSignature::new(4, 4),
        vec![p(b(0, 1), b(3, 16), 1), p(b(1, 4), b(1, 8), 2)],
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Quarter), vec![1]),
            (Duration::new(NoteValue::Eighth), vec![2]),
        ]
    );
}

#[test]
fn minimize_number_of_rests_keeps_a_gap_that_crosses_a_barline() {
    let result = quantise_one(
        TimeSignature::new(4, 4),
        vec![p(b(7, 8), b(1, 16), 1), p(b(1, 1) + b(1, 16), b(1, 16), 2)],
    );
    let events = flatten(&result);
    assert_eq!(only_span(&events, 1), (b(7, 8), b(15, 16)));
    assert_eq!(
        only_span(&events, 2),
        (b(1, 1) + b(1, 16), b(1, 1) + b(1, 8))
    );
}

#[test]
fn minimize_number_of_rests_keeps_a_gap_that_starts_on_the_measure_s_first_beat() {
    let result = quantise_one(
        TimeSignature::new(4, 4),
        vec![p(b(0, 1), b(1, 1), 1), p(b(1, 1) + b(1, 16), b(1, 16), 2)],
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Whole), vec![1])]
    );
    let events = flatten(&result);
    assert_eq!(
        only_span(&events, 2),
        (b(1, 1) + b(1, 16), b(1, 1) + b(1, 8))
    );
}

#[test]
fn a_two_bar_note_ties_across_the_barline() {
    let result = quantise_one(TimeSignature::new(4, 4), vec![p(b(0, 1), b(2, 1), 1)]);
    assert_eq!(result.measures.len(), 2);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Whole), vec![1])]
    );
    assert_eq!(
        note_events(&result.measures[1]),
        vec![(Duration::new(NoteValue::Whole), vec![1])]
    );
    assert_eq!(
        result.ties,
        vec![(
            NoteAt {
                measure: 0,
                event: 0,
                note: 0
            },
            NoteAt {
                measure: 1,
                event: 0,
                note: 0
            }
        )]
    );
}

// M1 — a collapsed note end takes the step of the beat the *snapped* onset
// landed in, not the beat the raw onset fell in, so `quantise` never returns
// `OffGrid` on its own output.

#[test]
fn a_collapsed_note_whose_snapped_onset_moved_into_the_next_beat_never_goes_off_grid() {
    let metres = MetreMap::new(vec![
        (0, TimeSignature::new(4, 4)),
        (1, TimeSignature::new(6, 8)),
    ]);
    let notes = vec![
        p(b(3, 4) + b(1, 12), b(1, 24), 1),
        p(b(3, 4) + b(2, 12), b(1, 24), 2),
        p(b(99, 100), b(2, 100), 3),
    ];
    let result = quantise(&metres, notes, &Settings::default());
    assert!(result.is_ok(), "expected Ok, got {result:?}");
    let result = result.unwrap();
    for measure in &result.measures {
        let total: Beats = measure
            .events
            .iter()
            .map(|event| event.duration.whole_notes(&measure.time))
            .sum();
        assert_eq!(total, measure.time.measure_length());
    }
}

#[test]
fn the_same_notes_under_a_constant_four_four_also_never_go_off_grid() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let notes = vec![
        p(b(3, 4) + b(1, 12), b(1, 24), 1),
        p(b(3, 4) + b(2, 12), b(1, 24), 2),
        p(b(99, 100), b(2, 100), 3),
    ];
    let result = quantise(&metres, notes, &Settings::default());
    assert!(result.is_ok(), "expected Ok, got {result:?}");
}

// M2 — a chord counts as one onset, not as many onsets as it has notes, when
// a beat's grid is chosen.

#[test]
fn a_chord_never_supplies_the_second_onset_a_triplet_reading_needs() {
    let with_chord = quantise_one(
        TimeSignature::new(4, 4),
        vec![p(b(8, 100), b(1, 8), 1), p(b(8, 100), b(1, 8), 2)],
    );
    for measure in &with_chord.measures {
        for event in &measure.events {
            assert!(
                event.duration.tuplet().is_none(),
                "a two-note chord alone should never read its beat as a triplet"
            );
        }
    }
}

// M6 — `MetreMap::with_measures` also governs `quantise`'s empty-input path,
// since it routes through `write`.

#[test]
fn with_measures_gives_an_empty_performance_that_many_empty_bars() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4)).with_measures(4);
    let result = quantise(&metres, Vec::<Performed<u32>>::new(), &Settings::default()).unwrap();
    assert_eq!(result.measures.len(), 4);
    for measure in &result.measures {
        assert_eq!(measure.events.len(), 1);
        assert_eq!(measure.events[0].duration, Duration::Measure);
    }
}

/// A handful of performed notes on no particular grid, across metre changes
/// that may land on a compound or additive metre, with onsets jittered close
/// to a barline or beat edge — exactly where a snap can move an onset into
/// its neighbouring beat.
fn near_barline_case(rng: &mut Lcg, measures: i64) -> Vec<Performed<u32>> {
    let denominators = [3, 5, 7, 12, 24, 100];
    let count = 1 + rng.below(6);
    let mut notes = Vec::new();
    for id in 0..count {
        let near_edge = rng.below(2) == 0;
        let onset = if near_edge {
            let edge_num = 1 + rng.below(measures as u64 * 2);
            Beats::new(edge_num as i64, 2) + Beats::new(rng.below(20) as i64 - 10, 1000)
        } else {
            let onset_denom = denominators[rng.below(denominators.len() as u64) as usize];
            Beats::new(
                rng.below((measures * onset_denom) as u64) as i64,
                onset_denom,
            )
        };
        let onset = onset.max(Beats::from_integer(0));
        let length_denom = denominators[rng.below(denominators.len() as u64) as usize];
        let length = Beats::new(1 + rng.below(length_denom as u64) as i64, length_denom * 4);
        notes.push(p(onset, length, id as u32));
    }
    notes
}

#[test]
fn property_quantise_never_returns_off_grid_across_metre_changes_and_jitter_near_barlines() {
    let metre_sequences: [&[TimeSignature]; 4] = [
        &[TimeSignature::new(4, 4)],
        &[TimeSignature::new(4, 4), TimeSignature::new(6, 8)],
        &[TimeSignature::new(6, 8), TimeSignature::new(4, 4)],
        &[
            TimeSignature::new(3, 4),
            TimeSignature::grouped(vec![3, 2], 8),
            TimeSignature::new(9, 8),
        ],
    ];
    let mut rng = Lcg(0xba5e_1e17_ba5e_1e17);

    for case in 0..500 {
        let sequence = metre_sequences[rng.below(metre_sequences.len() as u64) as usize];
        let changes = sequence
            .iter()
            .enumerate()
            .map(|(index, time)| (index, time.clone()))
            .collect();
        let metres = MetreMap::new(changes);
        let notes = near_barline_case(&mut rng, sequence.len() as i64 + 1);
        if notes.is_empty() {
            continue;
        }

        let result = quantise(&metres, notes, &Settings::default());
        assert!(result.is_ok(), "case {case}: expected Ok, got {result:?}");
        let result = result.unwrap();
        for measure in &result.measures {
            let total: Beats = measure
                .events
                .iter()
                .map(|event| event.duration.whole_notes(&measure.time))
                .sum();
            assert_eq!(
                total,
                measure.time.measure_length(),
                "case {case}: a measure did not tile exactly"
            );
        }
    }
}

/// A small, hand-written linear congruential generator — the PCG multiplier
/// and increment, used only for their statistical properties, not for any
/// cryptographic one. Kept local to this file rather than shared with
/// `tests/write.rs`, since integration test binaries do not share code.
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

/// A chain of non-overlapping performed notes already sitting on the 1/16
/// grid, as `quantise`'s default `smallest_note_value` also uses.
fn grid_aligned_case(rng: &mut Lcg) -> Vec<Performed<u32>> {
    let count = 1 + rng.below(6);
    let mut notes = Vec::new();
    let mut cursor = Beats::new(rng.below(32) as i64, 16);
    for id in 0..count {
        let length = Beats::new(1 + rng.below(8) as i64, 16);
        let end = cursor + length;
        notes.push(p(cursor, length, id as u32));
        cursor = end;
    }
    notes
}

#[test]
fn property_grid_aligned_input_is_a_fixed_point_of_write() {
    let metres = [
        TimeSignature::new(4, 4),
        TimeSignature::new(3, 4),
        TimeSignature::new(2, 2),
        TimeSignature::new(6, 8),
        TimeSignature::new(9, 8),
        TimeSignature::grouped(vec![3, 2], 8),
    ];
    let mut rng = Lcg(0xf00d_f00d_f00d_f00d);

    for case in 0..500 {
        let time = metres[rng.below(metres.len() as u64) as usize].clone();
        let notes = grid_aligned_case(&mut rng);

        let spans = notes
            .iter()
            .map(|note| otofu_quantise::Span {
                onset: note.onset,
                end: note.onset + note.length,
                notes: vec![note.payload],
            })
            .collect();

        let metre_map = MetreMap::constant(time);
        let settings = Settings::default();
        let via_quantise = quantise(&metre_map, notes, &settings)
            .unwrap_or_else(|error| panic!("case {case}: {error}"));
        let via_write = write(&metre_map, spans, &settings)
            .unwrap_or_else(|error| panic!("case {case}: {error}"));

        assert_eq!(via_quantise, via_write, "case {case}: not a fixed point");
    }
}

/// A handful of performed notes on no particular grid — onsets and lengths
/// with small, mostly non-dyadic denominators — possibly overlapping, across
/// one to a few measures.
fn jittered_case(rng: &mut Lcg, measures: i64) -> Vec<Performed<u32>> {
    let denominators = [3, 5, 6, 7, 9, 10, 11, 13];
    let count = 1 + rng.below(6);
    let mut notes = Vec::new();
    for id in 0..count {
        let onset_denom = denominators[rng.below(denominators.len() as u64) as usize];
        let onset = Beats::new(rng.below((measures * onset_denom) as u64) as i64, onset_denom);
        let length_denom = denominators[rng.below(denominators.len() as u64) as usize];
        let length = Beats::new(1 + rng.below(length_denom as u64) as i64, length_denom * 4);
        notes.push(p(onset, length, id as u32));
    }
    notes
}

#[test]
fn property_quantise_never_overlaps_ties_every_surviving_note_and_stays_on_grid() {
    let metres = [
        TimeSignature::new(4, 4),
        TimeSignature::new(3, 4),
        TimeSignature::new(2, 2),
        TimeSignature::new(6, 8),
        TimeSignature::new(9, 8),
        TimeSignature::grouped(vec![3, 2], 8),
    ];
    let rhythms = [Rhythm::NoTuplets, Rhythm::MixRhythms];
    let mut rng = Lcg(0x5eed_c0de_5eed_c0de);

    for case in 0..500 {
        let time = metres[rng.below(metres.len() as u64) as usize].clone();
        let rhythm = rhythms[rng.below(rhythms.len() as u64) as usize];
        let settings = Settings {
            rhythm,
            ..Settings::default()
        };
        let notes = jittered_case(&mut rng, 3);

        let metre_map = MetreMap::constant(time);
        let result = quantise(&metre_map, notes.clone(), &settings)
            .unwrap_or_else(|error| panic!("case {case}: quantise returned {error}"));

        for measure in &result.measures {
            let mut total = Beats::from_integer(0);
            for event in &measure.events {
                total += event.duration.whole_notes(&measure.time);
            }
            assert_eq!(
                total,
                measure.time.measure_length(),
                "case {case}: a measure did not tile exactly"
            );
        }

        let flat = flatten(&result);
        for note in &notes {
            if note.length < settings.remove_notes_smaller_than {
                continue;
            }
            let mut pieces: Vec<_> = flat
                .iter()
                .filter(|(_, _, _, _, notes)| notes.contains(&note.payload))
                .collect();
            pieces.sort_by_key(|(_, _, start, _, _)| *start);
            assert!(
                !pieces.is_empty(),
                "case {case}: surviving note {} vanished",
                note.payload
            );
            for pair in pieces.windows(2) {
                let from = NoteAt {
                    measure: pair[0].0,
                    event: pair[0].1,
                    note: pair[0].4.iter().position(|id| *id == note.payload).unwrap(),
                };
                let to = NoteAt {
                    measure: pair[1].0,
                    event: pair[1].1,
                    note: pair[1].4.iter().position(|id| *id == note.payload).unwrap(),
                };
                assert!(
                    result.ties.contains(&(from, to)),
                    "case {case}: note {} was not tied across its own pieces",
                    note.payload
                );
            }
        }
    }
}
