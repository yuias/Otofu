//! Stage 2 `quantise`: worked examples of snapping and chording, the Mix
//! Rhythms boundary, gap filling, and seeded property loops.
//!
//! As in `tests/write.rs`, rest spellings are never asserted literally —
//! only note events (via [`note_events`]) and, where a test cares about
//! exact placement, the flattened absolute position of every event.

use std::collections::HashMap;

use otofu_model::{Beats, Duration, NoteValue, TimeSignature, TupletRatio};
use otofu_quantise::{
    GraceNotes, MetreMap, NoteAt, Performed, Quantised, Rhythm, Settings, WrittenMeasure, quantise,
    quantise_voiced, write,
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
    assert!(
        matches.next().is_none(),
        "note {id} split into more than one piece"
    );
    (*start, *end)
}

/// Where a note actually sounds among [`flatten`]'s output, tolerant of it
/// having been split (and tied) into more than one written piece — unlike
/// [`only_span`], which insists on exactly one.
fn span_bounds(events: &[(usize, usize, Beats, Beats, Vec<u32>)], id: u32) -> (Beats, Beats) {
    let mut matches = events
        .iter()
        .filter(|(_, _, _, _, notes)| notes.contains(&id));
    let first = matches.next().expect("note vanished");
    let mut start = first.2;
    let mut end = first.3;
    for (_, _, piece_start, piece_end, _) in matches {
        start = start.min(*piece_start);
        end = end.max(*piece_end);
    }
    (start, end)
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
        vec![p(b(0, 1), b(1, 100), 1), p(b(0, 1), b(1, 4), 2)],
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
        vec![p(b(0, 1), b(1, 4), 10), p(b(1, 100), b(19, 100), 20)],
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
        vec![p(b(1, 3), b(1, 12), 1), p(b(5, 12), b(1, 12), 2)],
    );
    let triplets: Vec<_> = result.measures[0]
        .events
        .iter()
        .filter(|event| !event.notes.is_empty())
        .collect();
    assert_eq!(triplets.len(), 2);
    for event in triplets {
        assert!(
            event.duration.tuplet().is_some(),
            "expected a triplet reading"
        );
    }
}

#[test]
fn two_onsets_exactly_on_the_dyadic_grid_are_never_read_as_a_triplet() {
    // Same beat, but onsets at 1/4 + 1/16 and 1/4 + 2/16: err_d is 0, so no
    // triplet reading (whose err_t here is 1/16) can ever beat it.
    let result = quantise_one(
        TimeSignature::new(4, 4),
        vec![p(b(5, 16), b(1, 16), 1), p(b(3, 8), b(1, 16), 2)],
    );
    let events: Vec<_> = result.measures[0]
        .events
        .iter()
        .filter(|event| !event.notes.is_empty())
        .collect();
    assert_eq!(events.len(), 2);
    for event in events {
        assert!(
            event.duration.tuplet().is_none(),
            "expected no triplet reading"
        );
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
        vec![p(b(1, 3), b(1, 12), 1), p(b(5, 12), b(1, 12), 2)],
        &settings,
    );
    for measure in &result.measures {
        for event in &measure.events {
            assert!(
                event.duration.tuplet().is_none(),
                "No Tuplets wrote one anyway"
            );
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
        let onset = Beats::new(
            rng.below((measures * onset_denom) as u64) as i64,
            onset_denom,
        );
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

// Include Voice Two: `quantise_voiced` splits overlapping notes that share no
// onset into a second voice, ranking by the payload `u32` itself.

fn quantise_voiced_with(
    time: TimeSignature,
    notes: Vec<Performed<u32>>,
    settings: &Settings,
) -> Vec<Quantised<u32>> {
    let metres = MetreMap::constant(time);
    quantise_voiced(&metres, notes, settings, |&id| id).expect("every case here is valid input")
}

#[test]
fn include_voice_two_splits_a_held_bass_from_four_quarters_above_it() {
    let settings = Settings {
        include_voice_two: true,
        ..Settings::default()
    };
    let notes = vec![
        p(b(0, 1), b(1, 1), 1),
        p(b(0, 1), b(1, 4), 10),
        p(b(1, 4), b(1, 4), 11),
        p(b(1, 2), b(1, 4), 12),
        p(b(3, 4), b(1, 4), 13),
    ];
    let voices = quantise_voiced_with(TimeSignature::new(4, 4), notes, &settings);
    assert_eq!(voices.len(), 2);
    assert_eq!(
        note_events(&voices[0].measures[0]),
        vec![
            (Duration::new(NoteValue::Quarter), vec![10]),
            (Duration::new(NoteValue::Quarter), vec![11]),
            (Duration::new(NoteValue::Quarter), vec![12]),
            (Duration::new(NoteValue::Quarter), vec![13]),
        ]
    );
    assert_eq!(
        note_events(&voices[1].measures[0]),
        vec![(Duration::new(NoteValue::Whole), vec![1])]
    );
}

#[test]
fn include_voice_two_puts_the_higher_ranked_held_note_in_voice_one() {
    // Same shape as above, but the held note now outranks the moving ones —
    // it should switch places into voice 1.
    let settings = Settings {
        include_voice_two: true,
        ..Settings::default()
    };
    let notes = vec![
        p(b(0, 1), b(1, 1), 100),
        p(b(0, 1), b(1, 4), 1),
        p(b(1, 4), b(1, 4), 2),
        p(b(1, 2), b(1, 4), 3),
        p(b(3, 4), b(1, 4), 4),
    ];
    let voices = quantise_voiced_with(TimeSignature::new(4, 4), notes, &settings);
    assert_eq!(voices.len(), 2);
    assert_eq!(
        note_events(&voices[0].measures[0]),
        vec![(Duration::new(NoteValue::Whole), vec![100])]
    );
    assert_eq!(
        note_events(&voices[1].measures[0]),
        vec![
            (Duration::new(NoteValue::Quarter), vec![1]),
            (Duration::new(NoteValue::Quarter), vec![2]),
            (Duration::new(NoteValue::Quarter), vec![3]),
            (Duration::new(NoteValue::Quarter), vec![4]),
        ]
    );
}

#[test]
fn include_voice_two_places_three_staggered_lines_by_the_split_rule() {
    // Three overlapping lines with staggered onsets, only two voices to hold
    // them. Trace: group 0 (onset 0, only note 1) is a one-chord case, both
    // voices free, goes to voice 1 — free, both free -> voice 1. Group 1
    // (onset 1/8, only note 2) is a one-chord case with voice 1 busy (note
    // 1's end is 1 > 1/8) and voice 2 free -> voice 2. Group 2 (onset 1/4,
    // only note 3) is the last group, so it counts as short by the split
    // rule's own "all short when o' is None", still a one-chord case; both
    // voices are busy (note 1's end 1 > 1/4, note 2's end 1 > 1/4), and
    // voice 1's last end (1) is not earlier than voice 2's (1), so the tie
    // goes to voice 1. Note 1, now sharing voice 1 with note 3, is then cut
    // at note 3's onset by `truncate_to_next_onset`.
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let settings = Settings {
        include_voice_two: true,
        ..Settings::default()
    };
    let notes = vec![
        p(b(0, 1), b(1, 1), 1),
        p(b(1, 8), b(7, 8), 2),
        p(b(1, 4), b(3, 4), 3),
    ];
    let voices = quantise_voiced(&metres, notes, &settings, |&id| id)
        .expect("every case here is valid input");
    assert_eq!(voices.len(), 2);

    let voice1 = flatten(&voices[0]);
    assert_eq!(only_span(&voice1, 1), (b(0, 1), b(1, 4)));
    assert_eq!(span_bounds(&voice1, 3), (b(1, 4), b(1, 1)));

    let voice2 = flatten(&voices[1]);
    assert_eq!(span_bounds(&voice2, 2), (b(1, 8), b(1, 1)));
}

#[test]
fn include_voice_two_cuts_a_busy_voice_when_a_later_two_chord_group_outranks_it() {
    // Note 1 (bass, low rank) alone takes voice 1 at onset 0 and holds it to
    // the bar's end — a one-chord case, both voices free, voice 1. At onset
    // 1/4, note 2 (held to the bar's end, low rank) and note 3 (short, ends
    // at 1/2, high rank) split two ways: the group's top-ranked note is note
    // 3, so its chord (itself alone) takes voice 1 regardless of voice 1
    // already being busy with note 1 — the two-chord rule never consults
    // free/busy — and note 2's chord takes voice 2. Voice 1's note 1 is then
    // cut at 1/4 by `truncate_to_next_onset`, the fallback for exactly this
    // collision. Note 4 (onset 3/4, the piece's last onset, so short by
    // definition) finds voice 1 free again (its last end, 1/2, is at or
    // before 3/4) and lands there too.
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let settings = Settings {
        include_voice_two: true,
        ..Settings::default()
    };
    let notes = vec![
        p(b(0, 1), b(1, 1), 1),
        p(b(1, 4), b(3, 4), 2),
        p(b(1, 4), b(1, 4), 3),
        p(b(3, 4), b(1, 4), 4),
    ];
    let voices = quantise_voiced(&metres, notes, &settings, |&id| id)
        .expect("every case here is valid input");
    assert_eq!(voices.len(), 2);

    let voice1 = flatten(&voices[0]);
    assert_eq!(only_span(&voice1, 1), (b(0, 1), b(1, 4)));
    assert_eq!(only_span(&voice1, 3), (b(1, 4), b(1, 2)));
    assert_eq!(only_span(&voice1, 4), (b(3, 4), b(1, 1)));

    let voice2 = flatten(&voices[1]);
    assert_eq!(span_bounds(&voice2, 2), (b(1, 4), b(1, 1)));
}

#[test]
fn include_voice_two_ties_a_held_bass_note_that_crosses_a_barline_only_in_voice_two() {
    let settings = Settings {
        include_voice_two: true,
        ..Settings::default()
    };
    let notes = vec![
        p(b(0, 1), b(2, 1), 1),
        p(b(0, 1), b(1, 4), 10),
        p(b(1, 4), b(1, 4), 11),
        p(b(1, 2), b(1, 4), 12),
        p(b(3, 4), b(1, 4), 13),
    ];
    let voices = quantise_voiced_with(TimeSignature::new(4, 4), notes, &settings);
    assert_eq!(voices.len(), 2);
    assert!(voices[0].ties.is_empty());
    assert!(
        voices[1]
            .ties
            .iter()
            .any(|(from, to)| from.measure == 0 && to.measure == 1),
        "the held bass note should tie across the barline in voice 2"
    );
}

#[test]
fn include_voice_two_gives_both_voices_the_same_measure_count_and_time_signatures() {
    let settings = Settings {
        include_voice_two: true,
        ..Settings::default()
    };
    let notes = vec![
        p(b(0, 1), b(2, 1), 1),
        p(b(0, 1), b(1, 4), 10),
        p(b(1, 4), b(1, 4), 11),
        p(b(1, 2), b(1, 4), 12),
        p(b(3, 4), b(1, 4), 13),
    ];
    let voices = quantise_voiced_with(TimeSignature::new(4, 4), notes, &settings);
    assert_eq!(voices.len(), 2);
    assert_eq!(voices[0].measures.len(), voices[1].measures.len());
    for (one, two) in voices[0].measures.iter().zip(&voices[1].measures) {
        assert_eq!(one.time, two.time);
    }
}

#[test]
fn include_voice_two_returns_one_voice_when_nothing_lands_in_voice_two() {
    let settings = Settings {
        include_voice_two: true,
        ..Settings::default()
    };
    let notes = vec![
        p(b(0, 1), b(1, 4), 1),
        p(b(1, 4), b(1, 4), 2),
        p(b(1, 2), b(1, 4), 3),
        p(b(3, 4), b(1, 4), 4),
    ];
    let voices = quantise_voiced_with(TimeSignature::new(4, 4), notes, &settings);
    assert_eq!(voices.len(), 1);
}

#[test]
fn quantise_voiced_matches_quantise_when_include_voice_two_is_off() {
    let metres_list = [
        TimeSignature::new(4, 4),
        TimeSignature::new(3, 4),
        TimeSignature::new(6, 8),
    ];
    let mut rng = Lcg(0xf01c_e2a5_f01c_e2a5);

    for case in 0..200 {
        let time = metres_list[rng.below(metres_list.len() as u64) as usize].clone();
        let notes = jittered_case(&mut rng, 3);
        let settings = Settings {
            include_voice_two: false,
            ..Settings::default()
        };
        let metre_map = MetreMap::constant(time);

        let via_quantise = quantise(&metre_map, notes.clone(), &settings)
            .unwrap_or_else(|error| panic!("case {case}: quantise returned {error}"));
        let via_voiced = quantise_voiced(&metre_map, notes, &settings, |&id| id)
            .unwrap_or_else(|error| panic!("case {case}: quantise_voiced returned {error}"));

        assert_eq!(
            via_voiced,
            vec![via_quantise],
            "case {case}: quantise_voiced disagreed with quantise while off"
        );
    }
}

#[test]
fn property_include_voice_two_never_returns_off_grid_and_places_every_note_exactly_once() {
    let metres = [
        TimeSignature::new(4, 4),
        TimeSignature::new(3, 4),
        TimeSignature::new(2, 2),
        TimeSignature::new(6, 8),
        TimeSignature::new(9, 8),
        TimeSignature::grouped(vec![3, 2], 8),
    ];
    let rhythms = [Rhythm::NoTuplets, Rhythm::MixRhythms];
    let mut rng = Lcg(0xf1a7_c0de_f1a7_c0de);
    let mut two_voice_cases = 0;

    for case in 0..500 {
        let time = metres[rng.below(metres.len() as u64) as usize].clone();
        let rhythm = rhythms[rng.below(rhythms.len() as u64) as usize];
        let settings = Settings {
            rhythm,
            include_voice_two: true,
            ..Settings::default()
        };
        let notes = jittered_case(&mut rng, 3);
        let metre_map = MetreMap::constant(time);

        let voices = quantise_voiced(&metre_map, notes.clone(), &settings, |&id| id)
            .unwrap_or_else(|error| panic!("case {case}: quantise_voiced returned {error}"));
        assert!(
            voices.len() <= 2,
            "case {case}: more than two voices returned"
        );
        if voices.len() == 2 {
            two_voice_cases += 1;
        }

        for voice in &voices {
            for measure in &voice.measures {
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
        }

        if voices.len() == 2 {
            assert_eq!(
                voices[0].measures.len(),
                voices[1].measures.len(),
                "case {case}: voices disagree on measure count"
            );
            for (one, two) in voices[0].measures.iter().zip(&voices[1].measures) {
                assert_eq!(one.time, two.time, "case {case}: voices disagree on metre");
            }
        }

        // Every surviving note lands in exactly one voice, never lost, never
        // duplicated — the invariant a bug in `assign_voices` would break.
        let flats: Vec<_> = voices.iter().map(flatten).collect();
        for note in &notes {
            if note.length < settings.remove_notes_smaller_than {
                continue;
            }
            let owning_voices: Vec<usize> = flats
                .iter()
                .enumerate()
                .filter(|(_, flat)| {
                    flat.iter()
                        .any(|(_, _, _, _, notes)| notes.contains(&note.payload))
                })
                .map(|(voice_index, _)| voice_index)
                .collect();
            assert_eq!(
                owning_voices.len(),
                1,
                "case {case}: note {} landed in {} voices",
                note.payload,
                owning_voices.len()
            );

            let voice_index = owning_voices[0];
            let flat = &flats[voice_index];
            let mut pieces: Vec<_> = flat
                .iter()
                .filter(|(_, _, _, _, notes)| notes.contains(&note.payload))
                .collect();
            pieces.sort_by_key(|(_, _, start, _, _)| *start);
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
                    voices[voice_index].ties.contains(&(from, to)),
                    "case {case}: note {} was not tied across its own pieces",
                    note.payload
                );
            }
        }
    }

    // A floor rather than an exact count: guards against the generator
    // drifting (or a future change to it) leaving this loop exercising only
    // the single-voice path, where it would stop testing `assign_voices` at
    // all. 500 cases split into two voices 84 times as this was written.
    assert!(
        two_voice_cases >= 50,
        "only {two_voice_cases} of 500 cases split into two voices; \
         the invariants above are barely exercised on real splits"
    );
}

// Grace notes: a note performed shorter than `smallest_note_value` is a
// candidate; paired with the first non-candidate note after it, `grace_notes`
// decides whether it is kept as a grace, dropped, or lengthened into a real
// note. All four tests below turn `remove_notes_smaller_than` off so the
// crushed note under test is never dropped before candidate detection runs.

#[test]
fn grace_notes_allow_attaches_a_short_note_before_a_quarter_as_a_grace() {
    let settings = Settings {
        grace_notes: GraceNotes::Allow,
        remove_notes_smaller_than: Beats::from_integer(0),
        ..Settings::default()
    };
    // A 1/64 note at 15/64, just before a quarter at 1/4.
    let notes = vec![p(b(15, 64), b(1, 64), 1), p(b(1, 4), b(1, 4), 2)];
    let result = quantise_with(TimeSignature::new(4, 4), notes, &settings);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Quarter), vec![2])],
        "no extra note event should exist for the grace"
    );
    let quarter = result.measures[0]
        .events
        .iter()
        .find(|event| event.notes == vec![2])
        .expect("the quarter survives");
    assert_eq!(quarter.graces, vec![1]);
}

#[test]
fn grace_notes_remove_drops_a_short_note_before_its_principal() {
    let settings = Settings {
        grace_notes: GraceNotes::Remove,
        remove_notes_smaller_than: Beats::from_integer(0),
        ..Settings::default()
    };
    let notes = vec![p(b(15, 64), b(1, 64), 1), p(b(1, 4), b(1, 4), 2)];
    let result = quantise_with(TimeSignature::new(4, 4), notes, &settings);
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Quarter), vec![2])]
    );
}

#[test]
fn grace_notes_convert_to_real_notes_lengthens_then_snaps_like_any_note() {
    let settings = Settings {
        grace_notes: GraceNotes::ConvertToRealNotes,
        remove_notes_smaller_than: Beats::from_integer(0),
        ..Settings::default()
    };
    let notes = vec![p(b(15, 64), b(1, 64), 1), p(b(1, 4), b(1, 4), 2)];
    let result = quantise_with(TimeSignature::new(4, 4), notes, &settings);
    // Lengthened to a sixteenth (1/16), then snapped like any note: 15/64 is
    // nearer the sixteenth grid point at 1/4 than the one at 3/16, so it
    // lands on the same onset as the quarter and chords with it.
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Quarter), vec![1, 2])]
    );
    let chord = &result.measures[0].events[0];
    assert!(
        chord.graces.is_empty(),
        "Convert to Real Notes never produces a grace"
    );
}

#[test]
fn grace_notes_allow_keeps_several_graces_before_one_principal_in_performed_order() {
    let settings = Settings {
        grace_notes: GraceNotes::Allow,
        remove_notes_smaller_than: Beats::from_integer(0),
        ..Settings::default()
    };
    // Given out of onset order, to check the graces are sorted by when they
    // sound rather than by their position in the input.
    let notes = vec![
        p(b(3, 32), b(1, 128), 2),
        p(b(1, 32), b(1, 128), 1),
        p(b(1, 4), b(1, 4), 3),
    ];
    let result = quantise_with(TimeSignature::new(4, 4), notes, &settings);
    let principal = result.measures[0]
        .events
        .iter()
        .find(|event| event.notes == vec![3])
        .expect("the principal survives");
    assert_eq!(principal.graces, vec![1, 2]);
}

#[test]
fn a_short_isolated_note_with_no_principal_is_still_widened_to_one_step() {
    // Nothing follows it, so it is not a grace under any `grace_notes`
    // setting — today's default (Convert) widening behaviour must hold.
    let settings = Settings {
        remove_notes_smaller_than: Beats::from_integer(0),
        ..Settings::default()
    };
    let notes = vec![p(b(15, 16), b(1, 128), 1)];
    let result = quantise_with(TimeSignature::new(4, 4), notes, &settings);
    let events = flatten(&result);
    let (start, end) = only_span(&events, 1);
    assert_eq!(start, b(15, 16));
    assert_eq!(end - start, b(1, 16));
}

#[test]
fn a_grace_whose_principal_snaps_into_a_triplet_beat_is_still_ok() {
    let settings = Settings {
        grace_notes: GraceNotes::Allow,
        remove_notes_smaller_than: Beats::from_integer(0),
        ..Settings::default()
    };
    // Same triplet-reading beat as the dedicated grid test above, with a
    // grace crushed in just before the first triplet onset.
    let notes = vec![
        p(b(1, 3) - b(1, 128), b(1, 128), 1),
        p(b(1, 3), b(1, 12), 2),
        p(b(5, 12), b(1, 12), 3),
    ];
    let result = quantise_with(TimeSignature::new(4, 4), notes, &settings);
    assert!(
        result
            .measures
            .iter()
            .flat_map(|measure| &measure.events)
            .any(|event| event.duration.tuplet().is_some()),
        "expected a triplet reading"
    );
    let principal = result
        .measures
        .iter()
        .flat_map(|measure| &measure.events)
        .find(|event| event.notes == vec![2])
        .expect("the principal survives");
    assert_eq!(principal.graces, vec![1]);
}

#[test]
fn grace_notes_allow_merges_two_principals_sharing_one_chord_without_losing_either_list() {
    // Two candidates each pick a different principal, but both principals
    // snap onto the same onset and chord together: a plain `collect` into a
    // `HashMap` keyed by span would let one principal's graces silently
    // overwrite the other's, nondeterministically (`HashMap` iteration order
    // is randomized per instance, so re-running the pipeline can pick either
    // survivor). Run several times to catch that instead of getting lucky
    // once.
    let settings = Settings {
        grace_notes: GraceNotes::Allow,
        remove_notes_smaller_than: Beats::from_integer(0),
        ..Settings::default()
    };
    let notes = vec![
        p(b(1, 4) - b(1, 128), b(1, 128), 10), // grace, principal note 1
        p(b(1, 4), b(1, 8), 1),
        p(b(1, 4) + b(1, 256), b(1, 256), 20), // grace, principal note 2
        p(b(1, 4) + b(1, 128), b(1, 8), 2),
    ];
    for attempt in 0..20 {
        let result = quantise_with(TimeSignature::new(4, 4), notes.clone(), &settings);
        let chord = result.measures[0]
            .events
            .iter()
            .find(|event| event.notes == vec![1, 2])
            .expect("note 1 and note 2 chord together");
        assert_eq!(
            chord.graces,
            vec![10, 20],
            "attempt {attempt}: lost one principal's graces to the other's"
        );
    }
}

/// A handful of notes, some crushed as small as 1/1920 of a whole note, to
/// exercise every `extract_graces` path: an ordinary note, a candidate with
/// no principal, and a candidate with one.
fn tiny_note_case(rng: &mut Lcg) -> Vec<Performed<u32>> {
    let denominators = [16, 32, 64, 128, 384, 1920];
    let count = 1 + rng.below(6);
    let mut notes = Vec::new();
    let mut cursor = Beats::from_integer(0);
    for id in 0..count {
        let jitter_denom = denominators[rng.below(denominators.len() as u64) as usize];
        cursor += Beats::new(rng.below(4) as i64, jitter_denom);
        let length_denom = denominators[rng.below(denominators.len() as u64) as usize];
        let length = Beats::new(1 + rng.below(3) as i64, length_denom);
        notes.push(p(cursor, length, id as u32));
        cursor += length;
    }
    notes
}

#[test]
fn property_grace_notes_never_returns_err_and_never_puts_a_grace_on_a_rest() {
    let metres = [
        TimeSignature::new(4, 4),
        TimeSignature::new(3, 4),
        TimeSignature::new(6, 8),
    ];
    let grace_settings = [
        GraceNotes::Allow,
        GraceNotes::Remove,
        GraceNotes::ConvertToRealNotes,
    ];
    let mut rng = Lcg(0x9ace_c0de_9ace_c0de);

    for case in 0..300 {
        let time = metres[rng.below(metres.len() as u64) as usize].clone();
        let grace_notes = grace_settings[rng.below(grace_settings.len() as u64) as usize];
        let settings = Settings {
            grace_notes,
            remove_notes_smaller_than: Beats::from_integer(0),
            ..Settings::default()
        };
        let notes = tiny_note_case(&mut rng);
        let metre_map = MetreMap::constant(time);

        let result = quantise(&metre_map, notes, &settings);
        assert!(result.is_ok(), "case {case}: expected Ok, got {result:?}");
        let result = result.unwrap();
        for measure in &result.measures {
            for event in &measure.events {
                if event.notes.is_empty() {
                    assert!(
                        event.graces.is_empty(),
                        "case {case}: a rest carried a grace"
                    );
                }
            }
        }
    }
}

#[test]
fn property_grace_notes_allow_places_every_grace_exactly_once_and_never_on_a_tied_continuation() {
    let metres = [
        TimeSignature::new(4, 4),
        TimeSignature::new(3, 4),
        TimeSignature::new(6, 8),
    ];
    let settings = Settings {
        grace_notes: GraceNotes::Allow,
        remove_notes_smaller_than: Beats::from_integer(0),
        ..Settings::default()
    };
    let mut rng = Lcg(0xa11c_e5ee_da11_ce5e);

    for case in 0..300 {
        let time = metres[rng.below(metres.len() as u64) as usize].clone();
        let notes = tiny_note_case(&mut rng);
        let metre_map = MetreMap::constant(time);

        let result = quantise(&metre_map, notes.clone(), &settings)
            .unwrap_or_else(|error| panic!("case {case}: {error}"));

        // A grace only ever sits on an event that also carries a note.
        for measure in &result.measures {
            for event in &measure.events {
                if !event.graces.is_empty() {
                    assert!(
                        !event.notes.is_empty(),
                        "case {case}: a rest carried a grace"
                    );
                }
            }
        }

        // Graces are never tied: only a span's first piece ever carries
        // them, and a tie's `to` side is always a later piece.
        for (_, to) in &result.ties {
            assert!(
                result.measures[to.measure].events[to.event]
                    .graces
                    .is_empty(),
                "case {case}: a tied continuation piece carried a grace"
            );
        }

        // Every id from the input ends up either as a note (possibly more
        // than once, if its span was split and tied) or as a grace exactly
        // once — never both, never neither.
        let mut note_count: HashMap<u32, usize> = HashMap::new();
        let mut grace_count: HashMap<u32, usize> = HashMap::new();
        for measure in &result.measures {
            for event in &measure.events {
                for &id in &event.notes {
                    *note_count.entry(id).or_default() += 1;
                }
                for &id in &event.graces {
                    *grace_count.entry(id).or_default() += 1;
                }
            }
        }
        for note in &notes {
            let id = note.payload;
            let notes_seen = *note_count.get(&id).unwrap_or(&0);
            let graces_seen = *grace_count.get(&id).unwrap_or(&0);
            assert!(
                graces_seen <= 1,
                "case {case}: note {id} appears as a grace {graces_seen} times"
            );
            assert!(
                notes_seen == 0 || graces_seen == 0,
                "case {case}: note {id} is both a note and a grace"
            );
            assert!(
                notes_seen > 0 || graces_seen > 0,
                "case {case}: note {id} vanished entirely"
            );
        }
    }
}

#[test]
fn grace_notes_allow_attaches_to_a_principal_that_lands_in_voice_two() {
    // Same shape as
    // `include_voice_two_cuts_a_busy_voice_when_a_later_two_chord_group_outranks_it`,
    // with a grace crushed in just before note 2, whose chord lands in
    // voice 2 there (traced in that test's own doc comment).
    let settings = Settings {
        grace_notes: GraceNotes::Allow,
        include_voice_two: true,
        remove_notes_smaller_than: Beats::from_integer(0),
        ..Settings::default()
    };
    let notes = vec![
        p(b(0, 1), b(1, 1), 1),
        p(b(1, 4) - b(1, 128), b(1, 128), 99),
        p(b(1, 4), b(3, 4), 2),
        p(b(1, 4), b(1, 4), 3),
        p(b(3, 4), b(1, 4), 4),
    ];
    let voices = quantise_voiced_with(TimeSignature::new(4, 4), notes, &settings);
    assert_eq!(voices.len(), 2);

    let principal = voices[1]
        .measures
        .iter()
        .flat_map(|measure| &measure.events)
        .find(|event| event.notes == vec![2])
        .expect("note 2 lands in voice 2");
    assert_eq!(principal.graces, vec![99]);

    for measure in &voices[0].measures {
        for event in &measure.events {
            assert!(event.graces.is_empty(), "the grace leaked into voice 1");
        }
    }
}

// Space Notes Evenly in Beat: a beat's distinct onsets are spread evenly
// across it when that spacing lands on a grid `write` accepts; otherwise the
// beat is read exactly as Mix Rhythms would read it.

fn space_evenly_settings() -> Settings {
    Settings {
        rhythm: Rhythm::SpaceNotesEvenlyInBeat,
        ..Settings::default()
    }
}

#[test]
fn three_rushed_onsets_in_a_beat_are_spread_as_a_triplet() {
    // Three onsets bunched at the front of beat one, each 3/100 long: no
    // fourth note follows any of them, so none is a grace candidate with a
    // principal, and all three survive to be spread evenly.
    let result = quantise_with(
        TimeSignature::new(4, 4),
        vec![
            p(b(0, 1), b(3, 100), 1),
            p(b(3, 100), b(3, 100), 2),
            p(b(6, 100), b(3, 100), 3),
        ],
        &space_evenly_settings(),
    );
    let triplet = Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2));
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(triplet, vec![1]), (triplet, vec![2]), (triplet, vec![3]),]
    );
    let events = &result.measures[0].events;
    let triplet_events: Vec<_> = events.iter().filter(|e| !e.notes.is_empty()).collect();
    assert!(triplet_events[0].tuplet_start && !triplet_events[0].tuplet_stop);
    assert!(!triplet_events[1].tuplet_start && !triplet_events[1].tuplet_stop);
    assert!(!triplet_events[2].tuplet_start && triplet_events[2].tuplet_stop);
}

#[test]
fn five_onsets_in_a_beat_fall_back_to_mix_rhythms() {
    // 1/5 of a beat is writable neither as a dyadic nor as a triplet
    // spacing, so Space Notes Evenly must choose this beat's grid exactly as
    // Mix Rhythms would.
    let notes: Vec<Performed<u32>> = (0..5).map(|i| p(b(i, 20), b(1, 20), i as u32)).collect();
    let mix = Settings {
        rhythm: Rhythm::MixRhythms,
        ..Settings::default()
    };
    let via_space = quantise_with(
        TimeSignature::new(4, 4),
        notes.clone(),
        &space_evenly_settings(),
    );
    let via_mix = quantise_with(TimeSignature::new(4, 4), notes, &mix);
    assert_eq!(via_space, via_mix);
}

#[test]
fn two_onsets_in_a_beat_are_spread_as_two_eighths() {
    // Onsets 0 and 1/5: two distinct onsets in the beat's window, each note
    // too short to survive rounding, so both widen to exactly the spacing
    // Space Notes Evenly chose for the beat — an eighth each.
    let result = quantise_with(
        TimeSignature::new(4, 4),
        vec![p(b(0, 1), b(1, 32), 1), p(b(1, 5), b(1, 32), 2)],
        &space_evenly_settings(),
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Eighth), vec![1]),
            (Duration::new(NoteValue::Eighth), vec![2]),
        ]
    );
}

#[test]
fn a_beat_with_a_single_onset_is_filled_by_it() {
    let result = quantise_with(
        TimeSignature::new(4, 4),
        vec![p(b(0, 1), b(1, 32), 1)],
        &space_evenly_settings(),
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![(Duration::new(NoteValue::Quarter), vec![1])]
    );
}

#[test]
fn six_eight_spreads_three_onsets_dyadically_never_as_a_triplet() {
    // A dotted-quarter beat split three ways is an eighth each — already
    // dyadic — so no triplet is chosen, even though three would trigger one
    // in a simple ungrouped metre. Onsets 0, 1/32 and 1/4 still distinguish
    // Space Notes Evenly from Mix Rhythms on this same beat: Mix Rhythms
    // reads it on the beat's own (finer) sixteenth grid, where 1/32 sits
    // exactly halfway between 0 and 1/16 and `round_to_grid`'s ties round
    // away from the origin, giving 0, 1/16, 1/4 — not the even 0, 1/8, 1/4
    // Space Notes Evenly's override places them at.
    let result = quantise_with(
        TimeSignature::new(6, 8),
        vec![
            p(b(0, 1), b(1, 64), 1),
            p(b(1, 32), b(1, 64), 2),
            p(b(1, 4), b(1, 64), 3),
        ],
        &space_evenly_settings(),
    );
    assert_eq!(
        note_events(&result.measures[0]),
        vec![
            (Duration::new(NoteValue::Eighth), vec![1]),
            (Duration::new(NoteValue::Eighth), vec![2]),
            (Duration::new(NoteValue::Eighth), vec![3]),
        ]
    );
}

/// The length stage 2's own (private) beat-box builder would give the first
/// beat of `time` — reimplemented here rather than exposed, since it is only
/// ever used to size [`dense_beat_case`]'s onsets to roughly one beat wide,
/// not to reproduce stage 2's own grid choice.
fn approx_beat_length(time: &TimeSignature) -> Beats {
    if time.groups().len() > 1 {
        Beats::new(1, time.beat_type().max(1) as i64)
    } else {
        time.beat_length()
    }
}

/// Several distinct onsets crowded into roughly one beat's width, so Space
/// Notes Evenly's writable onset counts (3, 4, 6, ...) and the unwritable
/// ones (5, 7, ...) both actually get exercised — a broadly scattered case
/// like [`jittered_case`] rarely puts more than one or two onsets in the
/// same beat window at all.
fn dense_beat_case(rng: &mut Lcg, time: &TimeSignature) -> Vec<Performed<u32>> {
    let beat_len = approx_beat_length(time);
    let count = 2 + rng.below(6); // 2..=7 onsets
    let mut onsets: Vec<Beats> = (0..count)
        .map(|_| beat_len * Beats::new(rng.below(64) as i64, 64))
        .collect();
    onsets.sort();
    onsets.dedup();
    onsets
        .into_iter()
        .enumerate()
        .map(|(id, onset)| p(onset, Beats::new(1, 200), id as u32))
        .collect()
}

#[test]
fn a_metre_change_never_lets_a_later_beat_steal_an_earlier_beat_s_claimed_onset() {
    // 6/8 -> 4/4 at the barline, smallest Quarter: the second beat of bar 1
    // ([3/8, 3/4)) counts two onsets (3/8 and 21/32) and claims 21/32 first,
    // placing it at 9/16; the first beat of bar 2 ([3/4, 1)) also sees 21/32
    // in its own (wider) window, but only that one onset. Without
    // first-claim-wins the second beat would overwrite the placement,
    // pulling note 2 into bar 2 and leaving bar 1's own 9/16 slot silent.
    let metres = MetreMap::new(vec![
        (0, TimeSignature::new(6, 8)),
        (1, TimeSignature::new(4, 4)),
    ]);
    let settings = Settings {
        rhythm: Rhythm::SpaceNotesEvenlyInBeat,
        smallest_note_value: NoteValue::Quarter,
        ..Settings::default()
    };
    let notes = vec![p(b(3, 8), b(1, 4), 1), p(b(21, 32), b(1, 4), 2)];
    let result = quantise(&metres, notes, &settings).expect("valid input");

    let flat = flatten(&result);
    let (start, _) = span_bounds(&flat, 2);
    assert_eq!(
        start,
        b(9, 16),
        "note 2 should stay where the beat that first claimed it placed it"
    );
    assert!(
        start < b(3, 4),
        "note 2 should stay in bar 1, not move to bar 2"
    );
}

#[test]
fn property_space_notes_evenly_never_returns_err_with_voice_two_or_graces() {
    let metres = [
        TimeSignature::new(4, 4),
        TimeSignature::new(3, 4),
        TimeSignature::new(2, 2),
        TimeSignature::new(6, 8),
        TimeSignature::new(9, 8),
        TimeSignature::grouped(vec![3, 2], 8),
    ];
    let grace_settings = [
        GraceNotes::Allow,
        GraceNotes::Remove,
        GraceNotes::ConvertToRealNotes,
    ];
    let smallest_values = [NoteValue::Eighth, NoteValue::Quarter, NoteValue::Sixteenth];
    let mut rng = Lcg(0x5eed_5bac_ed17_c0de);

    for case in 0..500 {
        let time = metres[rng.below(metres.len() as u64) as usize].clone();
        let grace_notes = grace_settings[rng.below(grace_settings.len() as u64) as usize];
        let smallest_note_value = smallest_values[rng.below(smallest_values.len() as u64) as usize];
        let settings = Settings {
            rhythm: Rhythm::SpaceNotesEvenlyInBeat,
            grace_notes,
            smallest_note_value,
            // Off, so a case actually exercises grace extraction instead of
            // dropping every tiny onset before Space Notes Evenly ever sees it.
            remove_notes_smaller_than: Beats::from_integer(0),
            include_voice_two: rng.below(2) == 0,
            ..Settings::default()
        };
        let notes = if rng.below(2) == 0 {
            jittered_case(&mut rng, 3)
        } else {
            dense_beat_case(&mut rng, &time)
        };
        // A metre change partway through, on some cases, so an onset that
        // falls in two overlapping beat windows either side of the change
        // (differing dyadic steps widen the windows unevenly) is exercised
        // too, not just a metre held constant throughout.
        let metre_map = if rng.below(3) == 0 {
            let other = metres[rng.below(metres.len() as u64) as usize].clone();
            MetreMap::new(vec![(0, time), (1, other)])
        } else {
            MetreMap::constant(time)
        };
        let result = quantise_voiced(&metre_map, notes, &settings, |&id| id);
        assert!(result.is_ok(), "case {case}: expected Ok, got {result:?}");
    }
}

#[test]
fn a_sensitivity_level_finer_than_smallest_note_value_lets_an_end_land_finer_than_an_onset() {
    // Smallest Eighth caps onsets at 1/8; Sensitivity Sixteenth still lets
    // this note's end land on the finer 3/16 point instead of rounding to
    // the nearest eighth.
    let settings = Settings {
        smallest_note_value: NoteValue::Eighth,
        sensitivity_level: NoteValue::Sixteenth,
        ..Settings::default()
    };
    let result = quantise_with(
        TimeSignature::new(4, 4),
        vec![p(b(0, 1), b(3, 16), 1)],
        &settings,
    );
    let events = flatten(&result);
    assert_eq!(span_bounds(&events, 1), (b(0, 1), b(3, 16)));
}

#[test]
fn a_sensitivity_level_coarser_than_smallest_note_value_rounds_an_end_up_on_a_tie() {
    // Smallest Sixteenth keeps the onset at 0; Sensitivity Eighth rounds the
    // end up from 3/16, exactly halfway between 1/8 and 1/4, to 1/4 — ties
    // round away from the beat's own start, same as an onset would.
    let settings = Settings {
        smallest_note_value: NoteValue::Sixteenth,
        sensitivity_level: NoteValue::Eighth,
        ..Settings::default()
    };
    let result = quantise_with(
        TimeSignature::new(4, 4),
        vec![p(b(0, 1), b(3, 16), 1)],
        &settings,
    );
    let events = flatten(&result);
    assert_eq!(span_bounds(&events, 1), (b(0, 1), b(1, 4)));
}

#[test]
fn a_coarser_sensitivity_level_can_widen_an_end_past_its_own_onset() {
    // Onset 5/32 rounds, on the sixteenth onset grid, up to 3/16 (its own
    // tie). The same note's raw end, 11/64, rounds on the coarser eighth
    // sensitivity grid down to 1/8 — behind the snapped onset — so the
    // `end <= onset` fallback widens it by one more eighth (the onset
    // beat's own `end_step`) rather than leaving it collapsed.
    let settings = Settings {
        smallest_note_value: NoteValue::Sixteenth,
        sensitivity_level: NoteValue::Eighth,
        ..Settings::default()
    };
    let result = quantise_with(
        TimeSignature::new(4, 4),
        vec![p(b(5, 32), b(1, 64), 1)],
        &settings,
    );
    let events = flatten(&result);
    assert_eq!(span_bounds(&events, 1), (b(3, 16), b(5, 16)));
}

#[test]
fn a_triplet_beat_s_end_keeps_the_triplet_grid_whatever_sensitivity_level_says() {
    // Same onsets as the plain triplet-reading case, but with a sensitivity
    // coarser than the beat's own dyadic elementary unit: the triplet step
    // (1/12) governs the end regardless, so the reading is still a triplet.
    let settings = Settings {
        sensitivity_level: NoteValue::Quarter,
        ..Settings::default()
    };
    let result = quantise_with(
        TimeSignature::new(4, 4),
        vec![p(b(1, 3), b(1, 12), 1), p(b(5, 12), b(1, 12), 2)],
        &settings,
    );
    let events: Vec<_> = result.measures[0]
        .events
        .iter()
        .filter(|event| !event.notes.is_empty())
        .collect();
    assert_eq!(events.len(), 2);
    for event in events {
        assert!(
            event.duration.tuplet().is_some(),
            "expected a triplet reading"
        );
    }
}

#[test]
fn a_very_fine_sensitivity_level_never_makes_a_triplet_beat_s_end_go_off_grid() {
    // A dyadic end fine enough to sit near the writable bound would double
    // past it once a triplet beat rescales it (see `end_step`'s own doc);
    // reusing the beat's own triplet step for the end avoids that.
    let settings = Settings {
        sensitivity_level: NoteValue::TwoHundredFiftySixth,
        ..Settings::default()
    };
    let result = quantise_with(
        TimeSignature::new(4, 4),
        vec![p(b(1, 3), b(1, 12), 1), p(b(5, 12), b(1, 12), 2)],
        &settings,
    );
    let events: Vec<_> = result.measures[0]
        .events
        .iter()
        .filter(|event| !event.notes.is_empty())
        .collect();
    assert_eq!(events.len(), 2);
}

#[test]
fn property_sensitivity_level_independent_of_smallest_note_value_never_returns_err() {
    let smallest_values = [NoteValue::Eighth, NoteValue::Sixteenth, NoteValue::Quarter];
    let mut rng = Lcg(0xf00d_1eaf_ca75_add5);

    for case in 0..500 {
        let time = TimeSignature::new(4, 4);
        let smallest_note_value = smallest_values[rng.below(smallest_values.len() as u64) as usize];
        let sensitivity_level = NoteValue::ALL[rng.below(NoteValue::ALL.len() as u64) as usize];
        let settings = Settings {
            smallest_note_value,
            sensitivity_level,
            rhythm: if rng.below(2) == 0 {
                Rhythm::MixRhythms
            } else {
                Rhythm::SpaceNotesEvenlyInBeat
            },
            ..Settings::default()
        };
        let notes = if rng.below(2) == 0 {
            jittered_case(&mut rng, 2)
        } else {
            dense_beat_case(&mut rng, &time)
        };
        let result = quantise_one_with_settings(time.clone(), notes, &settings);
        assert!(result.is_ok(), "case {case}: expected Ok, got {result:?}");
    }
}

/// As [`quantise_with`], but answering the `Result` rather than unwrapping
/// it — this property loop is exactly the case that can still say `Err`.
fn quantise_one_with_settings(
    time: TimeSignature,
    notes: Vec<Performed<u32>>,
    settings: &Settings,
) -> Result<Quantised<u32>, otofu_quantise::QuantiseError> {
    let metres = MetreMap::constant(time);
    quantise(&metres, notes, settings)
}
