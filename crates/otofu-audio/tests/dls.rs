//! The built-in instrument, rendered through the manual backend: nothing opens
//! a device or makes a sound.
#![cfg(target_os = "macos")]

use nod_engine::{Block, BlockMut, EngineConfig, Node, ProcessContext};
use otofu_audio::manual::Manual;
use otofu_audio::{Output, PARTS_PER_UNIT, Player, Start, system};
use otofu_model::Id;
use otofu_playback::{Key, PPQ, PartSound, Pedal, Performance, PlayedNote, Tempo};

const ALL: &dyn Fn(usize, usize) -> bool = &|_, _| true;
const BUFFER: usize = 256;
const BLOCKS: usize = 40;

fn note(part: usize, key: Key) -> PlayedNote {
    PlayedNote {
        id: Id::default(),
        part,
        staff: 0,
        key,
        velocity: 100,
        start: 0,
        length: PPQ,
    }
}

/// What the first `BLOCKS` callbacks give for `notes` played by `sounds`.
fn render(sounds: &[PartSound], notes: Vec<PlayedNote>) -> Vec<f32> {
    let performance = Performance {
        bars: Vec::new(),
        notes,
        pedals: Vec::new(),
        tempos: vec![Tempo {
            at: 0,
            quarters_per_minute: 120.0,
        }],
        length: PPQ,
    };
    let manual = Manual::new();
    let mut player = Player::new(Output {
        backend: Box::new(manual.clone()),
        instruments: system().instruments,
    });
    player
        .play(
            Start {
                performance: &performance,
                sounds,
                audible: ALL,
                from: 0,
                speed: 1.0,
            },
            0.0,
        )
        .unwrap();
    let mut heard = Vec::new();
    for _ in 0..BLOCKS {
        let mut block = vec![f32::NAN; BUFFER * 2];
        assert!(manual.run_into(&mut block, BUFFER, 2));
        heard.extend(block);
    }
    heard
}

fn peak(samples: &[f32]) -> f32 {
    samples
        .iter()
        .fold(0.0, |peak, sample| peak.max(sample.abs()))
}

/// The RMS of the difference over the louder RMS: 0 is the same sound.
fn difference(a: &[f32], b: &[f32]) -> f32 {
    let rms = |samples: &mut dyn Iterator<Item = f32>| {
        let (sum, count) = samples.fold((0.0, 0), |(sum, count), s| (sum + s * s, count + 1));
        (sum / count as f32).sqrt()
    };
    let delta = rms(&mut a.iter().zip(b).map(|(a, b)| a - b));
    delta
        / rms(&mut a.iter().copied())
            .max(rms(&mut b.iter().copied()))
            .max(1e-9)
}

fn programs(first: u8, count: usize) -> Vec<PartSound> {
    (0..count)
        .map(|index| PartSound {
            program: first + index as u8,
        })
        .collect()
}

#[test]
fn a_note_sounds() {
    let heard = render(&programs(0, 1), vec![note(0, Key::Pitch(60))]);
    assert!(peak(&heard) > 0.01, "{}", peak(&heard));
    assert!(heard.iter().all(|sample| sample.is_finite()));
}

#[test]
fn a_program_sounds_from_the_first_note_on() {
    let piano = render(&programs(0, 1), vec![note(0, Key::Pitch(60))]);
    let flute = render(&programs(73, 1), vec![note(0, Key::Pitch(60))]);
    assert!(difference(&piano, &flute) > 0.5);
    // It is the program of the first block, not one that arrives late.
    let first = BUFFER * 2;
    assert!(difference(&piano[..first], &flute[..first]) > 0.5);
    let again = render(&programs(73, 1), vec![note(0, Key::Pitch(60))]);
    assert!(difference(&flute, &again) < 0.01);
}

#[test]
fn a_drum_key_on_channel_10_differs_from_the_same_key_on_channel_1() {
    let drum = render(&programs(0, 1), vec![note(0, Key::Drum(38))]);
    let pitched = render(&programs(0, 1), vec![note(0, Key::Pitch(38))]);
    assert!(peak(&drum) > 0.01);
    assert!(difference(&drum, &pitched) > 0.5);
}

#[test]
fn every_part_has_its_own_program_whatever_its_channel() {
    let flute = render(&programs(73, 1), vec![note(0, Key::Pitch(60))]);
    let piano = render(&programs(0, 1), vec![note(0, Key::Pitch(60))]);
    // Part 1 takes channel 2, part 10 channel 11, which comes after drums'.
    for (count, part) in [(2, 1), (10, 9), (PARTS_PER_UNIT, PARTS_PER_UNIT - 1)] {
        let mut sounds = vec![PartSound { program: 0 }; count];
        sounds[part].program = 73;
        let heard = render(&sounds, vec![note(part, Key::Pitch(60))]);
        assert!(difference(&heard, &flute) < 0.01, "part {part} of {count}");
        assert!(difference(&heard, &piano) > 0.5, "part {part} of {count}");
        // The part before it keeps the program it has.
        let before = render(&sounds, vec![note(part - 1, Key::Pitch(60))]);
        assert!(difference(&before, &piano) < 0.01, "part {part} of {count}");
    }
}

#[test]
fn a_part_of_the_second_unit_plays_its_own_program() {
    let flute = render(&programs(73, 1), vec![note(0, Key::Pitch(60))]);
    let piano = render(&programs(0, 1), vec![note(0, Key::Pitch(60))]);
    // Part 16 is the first of the second unit; part 17 the second.
    for part in [PARTS_PER_UNIT, PARTS_PER_UNIT + 1] {
        let mut sounds = vec![PartSound { program: 0 }; PARTS_PER_UNIT + 2];
        sounds[part].program = 73;
        let heard = render(&sounds, vec![note(part, Key::Pitch(60))]);
        assert!(difference(&heard, &flute) < 0.01, "part {part}");
        assert!(difference(&heard, &piano) > 0.5, "part {part}");
    }
    // A drum part of the second unit sounds as it does in the first.
    let mut sounds = vec![PartSound { program: 0 }; PARTS_PER_UNIT + 1];
    sounds[PARTS_PER_UNIT].program = 73;
    let drum = render(&sounds, vec![note(PARTS_PER_UNIT, Key::Drum(38))]);
    let alone = render(&programs(0, 1), vec![note(0, Key::Drum(38))]);
    assert!(difference(&drum, &alone) < 0.01);
}

/// What a unit gives for `blocks` silent blocks after it was loaded.
fn after_loading(parts: &[PartSound], config: &EngineConfig, blocks: usize) -> Vec<f32> {
    let mut loaded = system().instruments.load(parts, config).unwrap();
    let silence = vec![0.0; config.max_frames * config.channels];
    let mut heard = Vec::new();
    for _ in 0..blocks {
        let mut out = vec![f32::NAN; config.max_frames * config.channels];
        loaded.node.process(
            &ProcessContext::new(config.sample_rate as f32, config.max_frames, &[]),
            &Block::new(&silence, config.channels, config.max_frames),
            &mut BlockMut::new(&mut out, config.channels, config.max_frames),
        );
        heard.extend(out);
    }
    // The node goes first, as in the player.
    drop(loaded.node);
    drop(loaded.instance);
    heard
}

#[test]
fn loading_leaves_no_sound_and_fits_a_small_buffer() {
    for max_frames in [64, 512] {
        let config = EngineConfig {
            sample_rate: 48_000,
            channels: 2,
            max_frames,
        };
        let heard = after_loading(&programs(0, 3), &config, 4);
        assert_eq!(peak(&heard), 0.0, "{max_frames} frames");
    }
}

/// One piano note of a quarter note, with the sustain pedal down for each of
/// `pedals` in a piece of five quarters, rendered for the whole piece. At 120 to
/// the minute a quarter is half a second.
fn under_the_pedal(pedals: &[(u64, u64)]) -> Vec<f32> {
    let performance = Performance {
        bars: Vec::new(),
        notes: vec![note(0, Key::Pitch(60))],
        pedals: pedals
            .iter()
            .map(|&(start, end)| Pedal {
                part: 0,
                start,
                end,
            })
            .collect(),
        tempos: vec![Tempo {
            at: 0,
            quarters_per_minute: 120.0,
        }],
        length: 5 * PPQ,
    };
    let manual = Manual::new();
    let mut player = Player::new(Output {
        backend: Box::new(manual.clone()),
        instruments: system().instruments,
    });
    player
        .play(
            Start {
                performance: &performance,
                sounds: &programs(0, 1),
                audible: ALL,
                from: 0,
                speed: 1.0,
            },
            0.0,
        )
        .unwrap();
    let mut heard = Vec::new();
    // Two and a half seconds of 48 kHz in buffers of 256 frames, and a few
    // more for the end.
    for _ in 0..480 {
        let mut block = vec![f32::NAN; BUFFER * 2];
        assert!(manual.run_into(&mut block, BUFFER, 2));
        heard.extend(block);
    }
    heard
}

/// The level of the samples between two moments, in seconds.
fn level(heard: &[f32], from: f32, to: f32) -> f32 {
    let at = |seconds: f32| (seconds * 48_000.0) as usize * 2;
    let window = &heard[at(from)..at(to)];
    (window.iter().map(|sample| sample * sample).sum::<f32>() / window.len() as f32).sqrt()
}

#[test]
fn a_released_key_goes_on_sounding_while_the_pedal_is_down_and_not_after_it_is_up() {
    let pedalled = under_the_pedal(&[(0, 3 * PPQ)]);
    let bare = under_the_pedal(&[]);
    // The key is let go at half a second, and the pedal comes up at one and a
    // half. Between them only the pedal keeps the note.
    let held = level(&pedalled, 1.0, 1.4);
    let released = level(&bare, 1.0, 1.4);
    assert!(held > 0.001, "{held}");
    assert!(held > 3.0 * released, "{held} against {released}");
    // A while after the pedal came up it is as quiet as the note without it.
    let after = level(&pedalled, 2.1, 2.4);
    assert!(after < held / 5.0, "{after} against {held}");
    assert!(after < 3.0 * level(&bare, 2.1, 2.4) + 0.0002, "{after}");
}

#[test]
fn a_pedal_that_comes_up_and_goes_down_at_one_moment_lets_the_held_note_go() {
    // One long pedal, and two that touch at one and a half seconds, where the
    // note let go of at half a second has been held until now.
    let long = under_the_pedal(&[(0, 4 * PPQ)]);
    let changed = under_the_pedal(&[(0, 3 * PPQ), (3 * PPQ, 4 * PPQ)]);
    let before = level(&changed, 1.0, 1.4);
    assert!(before > 0.001, "{before}");
    let kept = level(&long, 1.7, 2.0);
    let after = level(&changed, 1.7, 2.0);
    assert!(kept > 0.0008, "{kept}");
    assert!(after < kept / 3.0, "{after} against {kept}");
}
