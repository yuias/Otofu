//! Guards the performance work in `write.rs` and `snap.rs` against changing
//! what gets written: a fixed seeded sweep across metres, metre changes and
//! settings is hashed, and the hash is pinned to a constant. The hash guards
//! behaviour across every later change to this crate, not only the
//! performance rewrite it was first pinned against; a change to it is a
//! regression to fix, not a number to update.
//!
//! A second sweep, `output_hash_is_pinned_across_the_new_settings`, pins a
//! separate hash over Include Voice Two, Grace Notes, Space Notes Evenly and
//! Sensitivity Level, guarding their behaviour the same way from here on.

use otofu_model::{Beats, NoteValue, TimeSignature};
use otofu_quantise::{
    GraceNotes, MetreMap, Performed, QuantiseError, Quantised, Rhythm, Settings, quantise,
    quantise_voiced,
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

    /// Like [`Self::below`], but drawn from the high bits of the same call
    /// instead of the low ones. An LCG mod 2^64 reduces to an LCG mod 2^k on
    /// its low k bits, so those bits of one draw are a function of the low k
    /// bits of the previous draw alone — two `below` calls back to back, as
    /// the new-settings sweep makes constantly (it always draws the same
    /// fixed sequence of small-bound choices per case), land in a fixed
    /// relationship to each other rather than varying independently. Kept
    /// apart from `below` rather than changing it, since the first sweep's
    /// pinned hash depends on `below`'s exact bit choice.
    fn pick(&mut self, bound: u64) -> u64 {
        (self.next_u64() >> 32) % bound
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

// Second pinned sweep: Include Voice Two, Grace Notes, Space Notes Evenly and
// Sensitivity Level. Kept apart from `settings_for`/`build_case` above, since
// those deliberately avoid grace candidates and voice splits to isolate the
// first hash from every setting this one exists to cover.

/// Sweeps the four new settings independently of each other and of
/// `smallest_note_value`, so a case can land on any combination. Uses
/// [`Lcg::pick`] throughout, not [`Lcg::below`] — see `pick`'s doc for why
/// this function's own fixed, unbranching sequence of draws needs it.
fn settings_for_new_settings(rng: &mut Lcg) -> Settings {
    let note_values = [
        NoteValue::Quarter,
        NoteValue::Eighth,
        NoteValue::Sixteenth,
        NoteValue::ThirtySecond,
    ];
    let smallest_note_value = note_values[rng.pick(note_values.len() as u64) as usize];
    let sensitivity_level = note_values[rng.pick(note_values.len() as u64) as usize];
    let rhythm = match rng.pick(3) {
        0 => Rhythm::NoTuplets,
        1 => Rhythm::MixRhythms,
        _ => Rhythm::SpaceNotesEvenlyInBeat,
    };
    let grace_notes = match rng.pick(3) {
        0 => GraceNotes::Allow,
        1 => GraceNotes::Remove,
        _ => GraceNotes::ConvertToRealNotes,
    };
    Settings {
        smallest_note_value,
        rhythm,
        remove_notes_smaller_than: if rng.pick(3) == 0 { b(0, 1) } else { b(1, 64) },
        minimize_number_of_rests: rng.pick(2) == 0,
        soften_syncopations: rng.pick(2) == 0,
        allow_dotted_rests_in_simple_meters: rng.pick(2) == 0,
        allow_dotted_rests_in_compound_meters: rng.pick(2) == 0,
        include_voice_two: rng.pick(2) == 0,
        grace_notes,
        sensitivity_level,
    }
}

/// Several distinct onsets crowded into one beat, short enough that a
/// writable division (2, 3, 4, ...) is likely — the shape that lets Space
/// Notes Evenly actually place a beat rather than fall back to Mix Rhythms.
fn dense_beat_case(rng: &mut Lcg) -> (MetreMap, Vec<Performed<u32>>) {
    let all = metres();
    let time = all[rng.pick(all.len() as u64) as usize].clone();
    let beat_len = if time.groups().len() > 1 {
        b(1, time.beat_type().max(1) as i64)
    } else {
        time.beat_length()
    };
    let map = MetreMap::constant(time);
    let counts = [2u64, 3, 4, 5];
    let count = counts[rng.pick(counts.len() as u64) as usize];
    let mut onsets: Vec<Beats> = (0..count)
        .map(|_| beat_len * b(rng.pick(64) as i64, 64))
        .collect();
    onsets.sort();
    onsets.dedup();
    let length = b(1, 200);
    let notes = onsets
        .into_iter()
        .enumerate()
        .map(|(id, onset)| p(onset, length, id as u32))
        .collect();
    (map, notes)
}

/// A held note alongside several shorter ones overlapping it, ranked either
/// above or below by payload — the shape Include Voice Two splits.
fn voice_split_case(rng: &mut Lcg) -> (MetreMap, Vec<Performed<u32>>) {
    let map = MetreMap::constant(TimeSignature::new(4, 4));
    let held_len = b(1 + rng.pick(3) as i64, 1);
    let move_count = 2 + rng.pick(4);
    let held_on_top = rng.pick(2) == 0;
    let held_id: u32 = if held_on_top { 900 } else { 10 };
    let mut notes = vec![p(b(0, 1), held_len, held_id)];
    for i in 0..move_count {
        let onset = held_len * b(i as i64, move_count as i64);
        let length = (held_len / Beats::from_integer(move_count as i64 + 1)).max(b(1, 64));
        let id: u32 = if held_on_top {
            100 + i as u32
        } else {
            800 + i as u32
        };
        notes.push(p(onset, length, id));
    }
    (map, notes)
}

/// One or several notes shorter than `smallest`, immediately before a
/// principal comfortably longer than it — a grace candidate with something to
/// attach to. `remove_notes_smaller_than` is the caller's job to keep low
/// enough that these survive to grace extraction.
fn grace_cluster_case(rng: &mut Lcg, smallest: Beats) -> (MetreMap, Vec<Performed<u32>>) {
    let map = MetreMap::constant(TimeSignature::new(4, 4));
    let grace_count = 1 + rng.pick(3);
    let short_len = (smallest / Beats::from_integer(4)).max(b(1, 1920));
    let mut onset = b(1, 16);
    let mut notes = Vec::new();
    for id in 0..grace_count {
        notes.push(p(onset, short_len, id as u32));
        onset += short_len;
    }
    let principal_onset = onset + b(1, 32);
    let principal_len = smallest.max(b(1, 16)) * Beats::from_integer(4);
    notes.push(p(principal_onset, principal_len, grace_count as u32));
    (map, notes)
}

/// Broad, mostly off-grid background coverage, close to `build_case` above
/// but with lengths left unclamped so a grace candidate can occur on its own
/// too, not only through [`grace_cluster_case`].
fn general_case(rng: &mut Lcg) -> (MetreMap, Vec<Performed<u32>>) {
    let all_metres = metres();
    let change_count = 1 + rng.pick(3) as usize;
    let mut changes = Vec::new();
    for k in 0..change_count {
        let index = k * (1 + rng.pick(3) as usize);
        changes.push((
            index,
            all_metres[rng.pick(all_metres.len() as u64) as usize].clone(),
        ));
    }
    let mut map = MetreMap::new(changes);
    if rng.pick(4) == 0 {
        map = map.with_measures(1 + rng.pick(12) as usize);
    }

    let denominators = [3, 5, 7, 12, 16, 24, 100, 1920];
    let note_count = 1 + rng.pick(15);
    let mut notes = Vec::new();
    for id in 0..note_count {
        let onset_denom = denominators[rng.pick(denominators.len() as u64) as usize];
        let mut onset = b(rng.pick(50 * onset_denom as u64) as i64, onset_denom);
        if rng.pick(50) == 0 {
            onset = -onset - b(1, 1);
        }
        let length_denom = denominators[rng.pick(denominators.len() as u64) as usize];
        let length = b(1 + rng.pick(3 * length_denom as u64) as i64, length_denom);
        let onset = if rng.pick(4) == 0 {
            notes.last().map_or(onset, |n: &Performed<u32>| n.onset)
        } else {
            onset
        };
        notes.push(p(onset, length, id as u32));
    }
    (map, notes)
}

/// One random case, its notes shaped by one of four styles chosen at random
/// so the sweep actually reaches two voices, a carried grace and a spaced
/// beat, not just settings that would allow one.
fn build_case_for_new_settings(rng: &mut Lcg) -> (MetreMap, Vec<Performed<u32>>, Settings) {
    let mut settings = settings_for_new_settings(rng);
    let style = rng.pick(4);
    if style == 2 {
        // A grace candidate must first survive the remove-threshold filter;
        // keep it low so this style reliably produces one regardless of what
        // the sweep drew for it.
        settings.remove_notes_smaller_than = b(0, 1);
    }
    let (map, notes) = match style {
        0 => dense_beat_case(rng),
        1 => voice_split_case(rng),
        2 => grace_cluster_case(rng, settings.smallest_note_value.whole_notes()),
        _ => general_case(rng),
    };
    (map, notes, settings)
}

/// [`render`] renders one voice's `Result`; this renders every voice
/// `quantise_voiced` returned, and — only here, per this test's own sweep —
/// includes `graces`, which `render` leaves out on purpose.
fn render_voices(
    result: &Result<Vec<Quantised<u32>>, QuantiseError>,
    include_graces: bool,
) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    match result {
        Ok(voices) => {
            for (voice_index, quantised) in voices.iter().enumerate() {
                writeln!(out, "voice {voice_index}").unwrap();
                for measure in &quantised.measures {
                    writeln!(out, "{:?}", measure.time).unwrap();
                    for event in &measure.events {
                        writeln!(
                            out,
                            "{:?} {:?} {:?} {:?}",
                            event.duration, event.notes, event.tuplet_start, event.tuplet_stop
                        )
                        .unwrap();
                        if include_graces {
                            writeln!(out, "{:?}", event.graces).unwrap();
                        }
                    }
                }
                writeln!(out, "{:?}", quantised.ties).unwrap();
            }
        }
        Err(error) => writeln!(out, "{error:?}").unwrap(),
    }
    out
}

/// Guards Include Voice Two, Grace Notes, Space Notes Evenly and Sensitivity
/// Level the same way `output_hash_is_pinned_across_the_performance_rewrite`
/// guards everything that predates them: a change to this hash is a
/// regression in one of those four settings to fix, not a number to update.
///
/// Three counters make sure the sweep actually reaches what it is meant to
/// guard, rather than merely being allowed to: cases that split into two
/// voices, cases that carry a grace into `WrittenEvent::graces`, and cases
/// where reading a beat under Space Notes Evenly produced a different result
/// than Mix Rhythms would have for the same notes (the only way to observe
/// that placement from outside the crate).
#[test]
fn output_hash_is_pinned_across_the_new_settings() {
    let mut rng = Lcg(0x00d5_bead_00d5_bead);
    let mut hash: u64 = 0x243f_6a88_85a3_08d3;
    let mut two_voice_cases = 0u32;
    let mut grace_carrying_cases = 0u32;
    let mut spaced_beat_cases = 0u32;

    for _ in 0..2000 {
        let (map, notes, settings) = build_case_for_new_settings(&mut rng);
        let control_notes =
            (settings.rhythm == Rhythm::SpaceNotesEvenlyInBeat).then(|| notes.clone());

        let voices = quantise_voiced(&map, notes, &settings, |&id| id);
        if let Ok(v) = &voices {
            if v.len() == 2 {
                two_voice_cases += 1;
            }
            if v.iter().any(|q| {
                q.measures
                    .iter()
                    .any(|m| m.events.iter().any(|e| !e.graces.is_empty()))
            }) {
                grace_carrying_cases += 1;
            }
        }
        if let Some(control_notes) = control_notes {
            let control_settings = Settings {
                rhythm: Rhythm::MixRhythms,
                ..settings.clone()
            };
            let control_voices = quantise_voiced(&map, control_notes, &control_settings, |&id| id);
            if voices != control_voices {
                spaced_beat_cases += 1;
            }
        }

        let text = render_voices(&voices, true);
        hash ^= fnv1a(text.as_bytes());
        hash = hash.wrapping_mul(0x100000001b3);
    }

    println!(
        "new-settings sweep: {two_voice_cases} two-voice cases, {grace_carrying_cases} carried a grace, {spaced_beat_cases} used a spaced beat"
    );
    assert!(two_voice_cases > 0, "sweep never split into two voices");
    assert!(grace_carrying_cases > 0, "sweep never carried a grace");
    assert!(spaced_beat_cases > 0, "sweep never used a spaced beat");

    assert_eq!(
        hash, 8263341943795749993,
        "quantise's output for the new settings changed"
    );
}
