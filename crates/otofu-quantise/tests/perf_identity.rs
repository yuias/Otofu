//! Guards the performance work in `write.rs` and `snap.rs` against changing
//! what gets written: a fixed seeded sweep across metres, metre changes and
//! settings is hashed, and the hash is pinned to a constant. The hash guards
//! behaviour across every later change to this crate, not only the
//! performance rewrite it was first pinned against; a change to it is a
//! regression to fix, not a number to update.

use otofu_model::{Beats, NoteValue, TimeSignature};
use otofu_quantise::{
    GraceNotes, MetreMap, Performed, QuantiseError, Quantised, Rhythm, Settings, quantise,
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

/// A small, hand-written linear congruential generator — the PCG multiplier
/// and increment, used only for their statistical properties, not for any
/// cryptographic one. Kept local to this file rather than shared with
/// `tests/quantise.rs`, since integration test binaries do not share code.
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

/// FNV-1a 64, chosen over `DefaultHasher` because that one's algorithm is not
/// guaranteed stable across toolchains — this hash must reproduce the same
/// value on any machine that runs this test.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in bytes {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn metres() -> Vec<TimeSignature> {
    vec![
        TimeSignature::new(4, 4),
        TimeSignature::new(3, 4),
        TimeSignature::new(2, 2),
        TimeSignature::new(5, 4),
        TimeSignature::new(6, 4),
        TimeSignature::new(6, 8),
        TimeSignature::new(9, 8),
        TimeSignature::new(12, 8),
        TimeSignature::new(3, 8),
        TimeSignature::grouped(vec![3, 2], 8),
        TimeSignature::grouped(vec![2, 2, 3], 8),
    ]
}

fn settings_for(rng: &mut Lcg) -> Settings {
    let note_values = [
        NoteValue::Eighth,
        NoteValue::Sixteenth,
        NoteValue::ThirtySecond,
    ];
    let smallest_options = [b(0, 1), b(1, 64), b(1, 32)];
    let smallest_note_value = note_values[rng.below(note_values.len() as u64) as usize];
    Settings {
        smallest_note_value,
        rhythm: if rng.below(2) == 0 {
            Rhythm::NoTuplets
        } else {
            Rhythm::MixRhythms
        },
        remove_notes_smaller_than: smallest_options
            [rng.below(smallest_options.len() as u64) as usize],
        minimize_number_of_rests: rng.below(2) == 0,
        soften_syncopations: rng.below(2) == 0,
        allow_dotted_rests_in_simple_meters: rng.below(2) == 0,
        allow_dotted_rests_in_compound_meters: rng.below(2) == 0,
        // Not swept here: `quantise` never splits voices, and this file's
        // lengths are clamped below so no grace candidate ever exists — the
        // grace-note pipeline is covered in `tests/quantise.rs` instead.
        include_voice_two: false,
        grace_notes: GraceNotes::default(),
        sensitivity_level: smallest_note_value,
    }
}

/// One random case: a metre map (possibly changing, possibly padded with
/// `with_measures`), a settings sweep, and a handful of performed notes —
/// mostly off-grid, sometimes chorded, sometimes negative-onset to exercise
/// the error path too.
fn build_case(rng: &mut Lcg) -> (MetreMap, Vec<Performed<u32>>, Settings) {
    let all_metres = metres();
    let change_count = 1 + rng.below(3) as usize;
    let mut changes = Vec::new();
    for k in 0..change_count {
        let index = k * (1 + rng.below(3) as usize);
        changes.push((
            index,
            all_metres[rng.below(all_metres.len() as u64) as usize].clone(),
        ));
    }
    let mut map = MetreMap::new(changes);
    if rng.below(4) == 0 {
        map = map.with_measures(1 + rng.below(12) as usize);
    }

    let settings = settings_for(rng);

    let denominators = [3, 5, 7, 12, 16, 24, 100, 1920];
    let note_count = 1 + rng.below(15);
    let mut notes = Vec::new();
    for id in 0..note_count {
        let onset_denom = denominators[rng.below(denominators.len() as u64) as usize];
        let mut onset = b(rng.below(50 * onset_denom as u64) as i64, onset_denom);
        if rng.below(50) == 0 {
            // Occasionally exercise `NegativeOnset`.
            onset = -onset - b(1, 1);
        }
        let length_denom = denominators[rng.below(denominators.len() as u64) as usize];
        // Clamped to at least the smallest note value so no generated note
        // can ever be a grace candidate; the remove-threshold path is
        // covered in `tests/quantise.rs` instead.
        let length = b(1 + rng.below(3 * length_denom as u64) as i64, length_denom)
            .max(settings.smallest_note_value.whole_notes());
        let onset = if rng.below(4) == 0 {
            // Sometimes stack a chord on the same onset as the previous note.
            notes.last().map_or(onset, |n: &Performed<u32>| n.onset)
        } else {
            onset
        };
        notes.push(p(onset, length, id as u32));
    }

    (map, notes, settings)
}

/// Renders a result the same way regardless of fields the hash does not
/// guard: `graces` is left out on purpose, so a later task that starts
/// filling it in does not spuriously change this pinned hash.
fn render(result: &Result<Quantised<u32>, QuantiseError>) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    match result {
        Ok(quantised) => {
            for measure in &quantised.measures {
                writeln!(out, "{:?}", measure.time).unwrap();
                for event in &measure.events {
                    writeln!(
                        out,
                        "{:?} {:?} {:?} {:?}",
                        event.duration, event.notes, event.tuplet_start, event.tuplet_stop
                    )
                    .unwrap();
                }
            }
            writeln!(out, "{:?}", quantised.ties).unwrap();
        }
        Err(error) => writeln!(out, "{error:?}").unwrap(),
    }
    out
}

#[test]
fn output_hash_is_pinned_across_the_performance_rewrite() {
    let mut rng = Lcg(0x1dea_1dea_1dea_1dea);
    let mut hash: u64 = 0x9e37_79b9_7f4a_7c15;

    for _ in 0..3000 {
        let (map, notes, settings) = build_case(&mut rng);
        let result: Result<Quantised<u32>, QuantiseError> = quantise(&map, notes, &settings);
        let text = render(&result);
        hash ^= fnv1a(text.as_bytes());
        hash = hash.wrapping_mul(0x100000001b3);
    }

    assert_eq!(hash, 15233240899404646591, "quantise's output changed");
}

/// A cubic-in-piece-length algorithm turns a piano-sized import into a
/// multi-minute stall even in an unoptimised debug build; this is here to
/// catch a regression back to one, not to assert a timing.
#[test]
fn twenty_thousand_notes_quantise_without_a_timing_assertion() {
    let metres = MetreMap::constant(TimeSignature::new(4, 4));
    let settings = Settings::default();
    // Eighth notes at 480 PPQ with small jitter, as a MIDI import might read.
    let notes: Vec<Performed<u32>> = (0..20_000i64)
        .map(|i| p(b(i * 240 + (i % 7), 1920), b(200, 1920), i as u32))
        .collect();

    let result = quantise(&metres, notes, &settings);
    assert!(result.is_ok(), "expected Ok, got {result:?}");
    assert!(!result.unwrap().measures.is_empty());
}
