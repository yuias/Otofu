//! The built-in instrument, rendered through the manual backend: nothing opens
//! a device or makes a sound.
#![cfg(target_os = "macos")]

use nod_engine::{Block, BlockMut, EngineConfig, Event, EventKind, Node, ProcessContext, scale_up};
use otofu_audio::manual::Manual;
use otofu_audio::{Level, Output, Player, SEATS_PER_UNIT, Start, system};
use otofu_model::Id;
use otofu_playback::{Key, PPQ, PartSound, Pedal, Performance, PlayedNote, Tempo};

const ALL: &dyn Fn(usize, usize) -> bool = &|_, _| true;
const BUFFER: usize = 256;
const BLOCKS: usize = 40;

fn note(part: usize, key: Key) -> PlayedNote {
    PlayedNote {
        id: Id::default(),
        seat: part,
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
            raised: false,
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
    for (count, part) in [(2, 1), (10, 9), (SEATS_PER_UNIT, SEATS_PER_UNIT - 1)] {
        let mut sounds = vec![
            PartSound {
                program: 0,
                raised: false
            };
            count
        ];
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
    for part in [SEATS_PER_UNIT, SEATS_PER_UNIT + 1] {
        let mut sounds = vec![
            PartSound {
                program: 0,
                raised: false
            };
            SEATS_PER_UNIT + 2
        ];
        sounds[part].program = 73;
        let heard = render(&sounds, vec![note(part, Key::Pitch(60))]);
        assert!(difference(&heard, &flute) < 0.01, "part {part}");
        assert!(difference(&heard, &piano) > 0.5, "part {part}");
    }
    // A drum part of the second unit sounds as it does in the first.
    let mut sounds = vec![
        PartSound {
            program: 0,
            raised: false
        };
        SEATS_PER_UNIT + 1
    ];
    sounds[SEATS_PER_UNIT].program = 73;
    let drum = render(&sounds, vec![note(SEATS_PER_UNIT, Key::Drum(38))]);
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
                seat: 0,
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

/// What one unit with `parts` gives for `blocks` blocks. Each of `events` goes
/// in the block it is given with, at its start. The programs are those of
/// `load`.
fn node_render(parts: &[PartSound], events: &[(usize, EventKind)], blocks: usize) -> Vec<f32> {
    let config = EngineConfig {
        sample_rate: 48_000,
        channels: 2,
        max_frames: BUFFER,
    };
    let mut loaded = system().instruments.load(parts, &config).unwrap();
    let silence = vec![0.0; BUFFER * 2];
    let mut heard = Vec::new();
    for block in 0..blocks {
        let now: Vec<Event> = events
            .iter()
            .filter(|(at, _)| *at == block)
            .map(|&(_, kind)| Event { offset: 0, kind })
            .collect();
        let mut out = vec![f32::NAN; BUFFER * 2];
        loaded.node.process(
            &ProcessContext::new(48_000.0, BUFFER, &now),
            &Block::new(&silence, 2, BUFFER),
            &mut BlockMut::new(&mut out, 2, BUFFER),
        );
        heard.extend(out);
    }
    drop(loaded.node);
    drop(loaded.instance);
    heard
}

fn volume(channel: u8, value: u8) -> EventKind {
    EventKind::Controller {
        channel,
        index: 7,
        value: scale_up(u32::from(value), 7, 32),
    }
}

fn on(channel: u8, key: u8, velocity: u8) -> EventKind {
    EventKind::NoteOn {
        channel,
        key,
        velocity: scale_up(u32::from(velocity), 7, 16) as u16,
    }
}

fn off(channel: u8, key: u8) -> EventKind {
    EventKind::NoteOff {
        channel,
        key,
        velocity: 0x8000,
    }
}

/// The peak of one note after `before` was sent, in the same block.
fn note_peak(before: &[EventKind], channel: u8, key: u8, velocity: u8) -> f32 {
    let mut events: Vec<(usize, EventKind)> = before.iter().map(|&kind| (0, kind)).collect();
    events.push((0, on(channel, key, velocity)));
    peak(&node_render(&programs(0, 1), &events, BLOCKS))
}

/// Peaks stand for the loudness of a note that the measures compare; a
/// difference of more than this fraction is a different level.
const TOLERANCE: f32 = 0.02;

#[test]
fn levels_controller_7_follows_the_general_midi_law_and_100_is_the_default() {
    // The unit gives what it gives without a controller when told 100.
    let none = note_peak(&[], 0, 60, 100);
    assert!(none > 0.01, "{none}");
    assert_eq!(note_peak(&[volume(0, 100)], 0, 60, 100), none);

    // Amplitude goes with the square of the value, so -6 dB is 71 and +4 dB 126.
    for (value, ratio) in [(71u8, 0.5), (126, 1.585), (50, 0.25), (3, 0.0009)] {
        let heard = note_peak(&[volume(0, value)], 0, 60, 100) / none;
        assert!(
            (heard - ratio).abs() <= ratio * TOLERANCE + 0.0002,
            "{value}: {heard} against {ratio}"
        );
    }
    // The most the unit goes to is 127: +4.15 dB.
    let top = note_peak(&[volume(0, 127)], 0, 60, 100) / none;
    assert!((top - 1.613).abs() < 1.613 * TOLERANCE, "{top}");
    assert_eq!(note_peak(&[volume(0, 0)], 0, 60, 100), 0.0);

    // The value that nod hands the unit has 7 bits of its 32: 0 to 127 all come
    // out as they went in, which the steps above show for six of them.
    for value in 0..=127u8 {
        assert_eq!(scale_up(u32::from(value), 7, 32) >> 25, u32::from(value));
    }
}

#[test]
fn levels_survive_a_program_change_and_belong_to_their_channel() {
    // A program change after the volume leaves it as it is.
    let flute = |volume_events: &[EventKind]| {
        let mut events: Vec<(usize, EventKind)> =
            volume_events.iter().map(|&kind| (0, kind)).collect();
        events.push((
            0,
            EventKind::ProgramChange {
                channel: 0,
                program: 73,
            },
        ));
        events.push((0, on(0, 60, 100)));
        peak(&node_render(&programs(0, 1), &events, BLOCKS))
    };
    let ratio = flute(&[volume(0, 71)]) / flute(&[]);
    assert!((ratio - 0.5).abs() < 0.5 * TOLERANCE + 0.002, "{ratio}");

    // Another channel's volume does not reach it, and channel 10, which the
    // drums of every part share, does not take a part's.
    let none = note_peak(&[], 0, 60, 100);
    assert_eq!(note_peak(&[volume(1, 20), volume(9, 20)], 0, 60, 100), none);
    let drum = note_peak(&[], 9, 38, 100);
    assert_eq!(note_peak(&[volume(0, 20)], 9, 38, 100), drum);
    // A drum goes with its velocity in the same law.
    let lowered = note_peak(&[], 9, 38, 71) / drum;
    assert!((lowered - 0.5).abs() < 0.5 * TOLERANCE + 0.002, "{lowered}");
}

#[test]
fn levels_a_held_drum_key_does_not_sustain() {
    // A note off ends nothing of a drum, so a muted drum part has nothing to
    // end: its last hit dies away by itself.
    for key in [38u8, 46, 49, 51] {
        let sounds = programs(0, 1);
        let at = |heard: &[f32], block: usize| {
            peak(&heard[block * BUFFER * 2..(block + 1) * BUFFER * 2])
        };
        let short = node_render(&sounds, &[(0, on(9, key, 100)), (2, off(9, key))], 200);
        let held = node_render(&sounds, &[(0, on(9, key, 100)), (190, off(9, key))], 200);
        for block in [60, 120, 180] {
            let (short, held) = (at(&short, block), at(&held, block));
            assert!(
                (short - held).abs() <= 0.1 * held.max(short) + 0.0002,
                "key {key}, block {block}: {short} against {held}"
            );
        }
    }
}

/// A player of the unit of the system and its manual backend.
fn player() -> (Player, Manual) {
    let manual = Manual::new();
    let player = Player::new(Output {
        backend: Box::new(manual.clone()),
        instruments: system().instruments,
    });
    (player, manual)
}

/// The peak of each of the next `blocks` blocks.
fn peaks(manual: &Manual, blocks: usize) -> Vec<f32> {
    (0..blocks)
        .map(|_| {
            let mut block = vec![f32::NAN; BUFFER * 2];
            assert!(manual.run_into(&mut block, BUFFER, 2));
            peak(&block)
        })
        .collect()
}

fn performance(notes: Vec<PlayedNote>, pedals: Vec<Pedal>, length: u64) -> Performance {
    Performance {
        bars: Vec::new(),
        notes,
        pedals,
        tempos: vec![Tempo {
            at: 0,
            quarters_per_minute: 120.0,
        }],
        length,
    }
}

fn start<'a>(performance: &'a Performance, sounds: &'a [PartSound], from: u64) -> Start<'a> {
    Start {
        performance,
        sounds,
        audible: ALL,
        from,
        speed: 1.0,
    }
}

fn lowered(db: f32) -> Level {
    Level {
        gain_db: db,
        ..Level::default()
    }
}

#[test]
fn levels_hold_through_play_locate_replace_and_stop() {
    // A quarter note on each of the four quarters, one second of music in all.
    let notes: Vec<PlayedNote> = (0..4)
        .map(|beat| PlayedNote {
            start: beat * PPQ,
            ..note(0, Key::Pitch(60))
        })
        .collect();
    let piece = performance(notes, Vec::new(), 4 * PPQ);
    let sounds = programs(0, 1);

    // Everything a play, a stop, a play from elsewhere and a replace do, and
    // the peaks of the blocks that follow each.
    let run = |level: Option<Level>| -> Vec<Vec<f32>> {
        let (mut player, manual) = player();
        if let Some(level) = level {
            // No device is open yet.
            assert!(!player.set_levels(&[level]));
            assert_eq!(manual.opened(), 0);
        }
        let mut all = Vec::new();
        player.play(start(&piece, &sounds, 0), 0.0).unwrap();
        all.push(peaks(&manual, 60));
        // Locate: the third quarter.
        player.play(start(&piece, &sounds, 2 * PPQ), 0.0).unwrap();
        all.push(peaks(&manual, 60));
        // Stop, and play again from the second quarter.
        player.stop();
        all.push(peaks(&manual, 4));
        player.play(start(&piece, &sounds, PPQ), 0.0).unwrap();
        all.push(peaks(&manual, 30));
        // A replace at the moment that is heard.
        let here = match player.state(0.0) {
            otofu_audio::State::Playing { heard } => heard,
            other => panic!("{other:?}"),
        };
        assert!(
            player
                .replace(start(&piece, &sounds, here), here, 0.0)
                .unwrap()
        );
        all.push(peaks(&manual, 60));
        // Another device has units of its own, which are told too.
        manual.set_default_device(Some("other"));
        player.play(start(&piece, &sounds, 0), 0.0).unwrap();
        assert_eq!(manual.opened(), 2);
        all.push(peaks(&manual, 60));
        all
    };
    // The first DLSMusicDevice a process loads renders a little differently
    // from every later one (3 % in the loudest block after the replace), so it
    // is loaded and dropped before the two runs are compared.
    let config = EngineConfig {
        sample_rate: 48_000,
        channels: 2,
        max_frames: BUFFER,
    };
    drop(system().instruments.load(&sounds, &config).unwrap());
    let plain = run(None);
    let quieter = run(Some(lowered(-6.0)));
    // The loudest block of each step: where a note starts over the end of the
    // one before, single blocks differ a little more than the level does.
    for (step, (plain, quieter)) in plain.iter().zip(&quieter).enumerate() {
        let most = |peaks: &[f32]| peaks.iter().fold(0.0, |most: f32, peak| most.max(*peak));
        if step == 2 {
            // Stopped, and silent but for the end of the sound.
            continue;
        }
        assert!(most(plain) > 0.02, "step {step}: {}", most(plain));
        let ratio = most(quieter) / most(plain);
        assert!(
            (ratio - 0.5).abs() < 0.5 * TOLERANCE + 0.002,
            "step {step}: {ratio}"
        );
    }
}

/// The heard moment of a player that plays.
fn heard(player: &mut Player) -> u64 {
    match player.state(0.0) {
        otofu_audio::State::Playing { heard } => heard,
        other => panic!("not playing: {other:?}"),
    }
}

/// The greatest of `peaks` from `from` to `to` seconds after the first of them.
fn loudest(peaks: &[f32], from: f32, to: f32) -> f32 {
    let block = |seconds: f32| (seconds * 48_000.0) as usize / BUFFER;
    peaks[block(from)..block(to)]
        .iter()
        .fold(0.0, |most: f32, peak| most.max(*peak))
}

#[test]
fn levels_a_muted_part_falls_silent_though_its_note_and_pedal_are_held() {
    // A string note of eight quarters under the pedal, which is four seconds
    // at 120 to the minute, and a second note of the part for after the mute.
    let first = PlayedNote {
        length: 4 * PPQ,
        ..note(0, Key::Pitch(60))
    };
    let second = PlayedNote {
        start: 8 * PPQ,
        length: 4 * PPQ,
        ..note(0, Key::Pitch(64))
    };
    let pedal = vec![Pedal {
        seat: 0,
        start: 0,
        end: 12 * PPQ,
    }];
    let piece = performance(vec![first, second], pedal.clone(), 12 * PPQ);
    let only_second = performance(vec![second], pedal, 12 * PPQ);
    let sounds = programs(48, 1);
    let run = |piece: &Performance, mute: bool| {
        let (mut player, manual) = player();
        player.play(start(piece, &sounds, 0), 0.0).unwrap();
        let before = peaks(&manual, 100);
        let here = heard(&mut player);
        let muted = Level {
            mute,
            ..Level::default()
        };
        assert_eq!(player.set_levels(&[muted]), mute);
        if mute {
            assert!(
                player
                    .replace(start(piece, &sounds, here), here, 0.0)
                    .unwrap()
            );
        }
        // 1.6 seconds, with the note held until two seconds.
        let during = peaks(&manual, 300);
        let unmuted = Level::default();
        assert_eq!(player.set_levels(&[unmuted]), mute);
        let here = heard(&mut player);
        if mute {
            assert!(
                player
                    .replace(start(piece, &sounds, here), here, 0.0)
                    .unwrap()
            );
        }
        let after = peaks(&manual, 500);
        (before, during, after)
    };
    let (before, ringing, _) = run(&piece, false);
    let (_, silenced, back) = run(&piece, true);
    let (_, _, alone) = run(&only_second, false);
    let level = loudest(&before, 0.3, 0.5);
    assert!(level > 0.03, "{level}");
    // Its note goes on to the end without the mute.
    assert!(loudest(&ringing, 1.0, 1.4) > 0.4 * level);

    // The sound of the part stops within a few blocks. What is left is the
    // unit's own reverb, which dies away as after any note that ends.
    assert!(loudest(&silenced, 0.03, 0.06) < 0.6 * level, "{silenced:?}");
    assert!(loudest(&silenced, 0.25, 0.4) < 0.4 * level);
    assert!(loudest(&silenced, 1.0, 1.4) < 0.1 * level);

    // The second note, after the part is heard again, is as loud as it is
    // without the first note and any mute.
    let (second, control) = (loudest(&back, 1.9, 2.3), loudest(&alone, 1.9, 2.3));
    assert!(control > 0.03, "{control}");
    assert!(
        (second - control).abs() < control * 0.1,
        "{second} against {control}"
    );
}

#[test]
fn levels_a_drum_part_is_lowered_by_its_velocity_and_leaves_the_others_on_its_channel() {
    // Two drum parts of one unit, which share channel 10: a snare hit from
    // each on every half second, the first before the change and the second after.
    let hits = |part: usize, start: u64| PlayedNote {
        start,
        length: PPQ / 4,
        ..note(part, Key::Drum(38))
    };
    let piece = performance(
        vec![hits(0, 0), hits(1, PPQ), hits(0, 4 * PPQ), hits(1, 6 * PPQ)],
        Vec::new(),
        8 * PPQ,
    );
    let sounds = programs(0, 2);
    let run = |level: Option<Level>| {
        let (mut player, manual) = player();
        player.play(start(&piece, &sounds, 0), 0.0).unwrap();
        let before = peaks(&manual, 200);
        let here = heard(&mut player);
        if let Some(level) = level {
            // The velocity of its notes carries the volume of a drum part.
            assert!(player.set_levels(&[Level::default(), level]));
            assert!(
                player
                    .replace(start(&piece, &sounds, here), here, 0.0)
                    .unwrap()
            );
        }
        let after = peaks(&manual, 600);
        (before, after)
    };
    let (_, plain) = run(None);
    let (before, lower) = run(Some(lowered(-6.0)));
    // Hits are at 0.0, 0.5, 2.0 and 3.0 seconds; the change is at about 1.1.
    let hit = |peaks: &[f32], from: f32| loudest(peaks, from, from + 0.2);
    assert!(hit(&before, 0.0) > 0.05 && hit(&before, 0.5) > 0.05);
    // 200 blocks are 1.07 seconds, so `after` starts there.
    let (at_2, at_3) = (0.93, 1.93);
    assert!((hit(&lower, at_2) - hit(&plain, at_2)).abs() < 0.02 * hit(&plain, at_2));
    let ratio = hit(&lower, at_3) / hit(&plain, at_3);
    assert!((ratio - 0.5).abs() < 0.5 * TOLERANCE + 0.002, "{ratio}");

    // Muted, it leaves the music.
    let (mut player, manual) = player();
    player.play(start(&piece, &sounds, 0), 0.0).unwrap();
    peaks(&manual, 200);
    let here = heard(&mut player);
    let muted = Level {
        mute: true,
        ..Level::default()
    };
    assert!(player.set_levels(&[Level::default(), muted]));
    assert!(
        player
            .replace(start(&piece, &sounds, here), here, 0.0)
            .unwrap()
    );
    let after = peaks(&manual, 600);
    assert!(hit(&after, at_2) > 0.05);
    assert!(hit(&after, at_3) < 0.1 * hit(&plain, at_3));
}

/// Flute, and a second seat of it that is raised or not.
fn flutes(raised: bool) -> Vec<PartSound> {
    let flute = PartSound {
        program: 73,
        raised: false,
    };
    vec![flute, PartSound { raised, ..flute }]
}

/// The left channel of the next `seconds`.
fn left(manual: &Manual, seconds: f64) -> Vec<f32> {
    let mut heard = Vec::new();
    for _ in 0..(seconds * 48_000.0 / BUFFER as f64).ceil() as usize {
        let mut block = vec![f32::NAN; BUFFER * 2];
        assert!(manual.run_into(&mut block, BUFFER, 2));
        heard.extend(block.iter().step_by(2));
    }
    heard
}

/// The amplitude of `x` at `hz`.
fn magnitude(x: &[f64], hz: f64) -> f64 {
    let (turn_sin, turn_cos) = (std::f64::consts::TAU * hz / 48_000.0).sin_cos();
    let (mut sin, mut cos) = (0.0, 1.0);
    let (mut re, mut im) = (0.0, 0.0);
    for &value in x {
        re += value * cos;
        im += value * sin;
        (sin, cos) = (
            sin * turn_cos + cos * turn_sin,
            cos * turn_cos - sin * turn_sin,
        );
    }
    re.hypot(im)
}

fn raise(hz: f64, cents: f64) -> f64 {
    hz * (cents / 1200.0).exp2()
}

/// The strongest frequency from `from` to `to` cents off `hz`, and its
/// amplitude.
fn peak_near(x: &[f64], hz: f64, from: f64, to: f64) -> (f64, f64) {
    const STEP: f64 = 2.0;
    let best = (0..=((to - from) / STEP) as usize)
        .map(|step| from + step as f64 * STEP)
        .map(|cents| (cents, magnitude(x, raise(hz, cents))))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
        .0;
    let (mut low, mut high) = (best - STEP, best + STEP);
    while high - low > 0.01 {
        let third = (high - low) / 3.0;
        if magnitude(x, raise(hz, low + third)) < magnitude(x, raise(hz, high - third)) {
            low += third;
        } else {
            high -= third;
        }
    }
    let found = raise(hz, (low + high) / 2.0);
    (found, magnitude(x, found))
}

/// How many cents `tuned` lies above `plain`, two renders of `key`, in the
/// harmonic that is strongest in `plain`.
fn cents_above(plain: &[f32], tuned: &[f32], key: u8) -> f64 {
    let windowed = |x: &[f32]| -> Vec<f64> {
        let n = x.len() as f64;
        x.iter()
            .enumerate()
            .map(|(i, &value)| {
                let window = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos();
                f64::from(value) * window * 4.0 / n
            })
            .collect()
    };
    let (plain, tuned) = (windowed(plain), windowed(tuned));
    let nominal = 440.0 * ((f64::from(key) - 69.0) / 12.0).exp2();
    let (hz, amplitude) = (1..=5)
        .map(|harmonic| peak_near(&plain, nominal * f64::from(harmonic), -60.0, 60.0))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap();
    assert!(amplitude > 1e-4, "no tone: {amplitude}");
    let (found, there) = peak_near(&tuned, hz, -120.0, 160.0);
    assert!(there > amplitude * 0.02, "no tone near {hz}: {there}");
    1200.0 * (found / hz).log2()
}

/// A note of key 60 on `seat`, from the quarter `start` for four quarters,
/// which is two seconds.
fn held(seat: usize, start: u64) -> PlayedNote {
    PlayedNote {
        start: start * PPQ,
        length: 4 * PPQ,
        ..note(seat, Key::Pitch(60))
    }
}

/// A second of a note that began at the start of `heard`, from a tenth of a
/// second in.
fn body(heard: &[f32]) -> &[f32] {
    &heard[4_800..52_800]
}

/// What `seat` of `sounds` gives for key 60.
fn tone(sounds: &[PartSound], seat: usize) -> Vec<f32> {
    let piece = performance(vec![held(seat, 0)], Vec::new(), 4 * PPQ);
    let (mut player, manual) = player();
    player.play(start(&piece, sounds, 0), 0.0).unwrap();
    body(&left(&manual, 1.2)).to_vec()
}

fn assert_cents(found: f64, wanted: f64) {
    assert!(
        (found - wanted).abs() < 5.0,
        "{found:.2} cents, not {wanted}"
    );
}

#[test]
fn quarter_seat_sounds_fifty_cents_up() {
    let cents = cents_above(&tone(&flutes(false), 1), &tone(&flutes(true), 1), 60);
    println!("raised seat: {cents:.2} cents");
    assert_cents(cents, 50.0);
    // The other seat of the unit is in tune.
    let other = cents_above(&tone(&flutes(false), 0), &tone(&flutes(true), 0), 60);
    println!("the seat beside it: {other:.2} cents");
    assert_cents(other, 0.0);

    // A replace that moves the music: the note that starts a quarter after
    // the place moved to, half a second later.
    let piece = performance(vec![held(1, 0), held(1, 8)], Vec::new(), 12 * PPQ);
    let after_replace = |raised: bool| {
        let sounds = flutes(raised);
        let (mut player, manual) = player();
        player.play(start(&piece, &sounds, 0), 0.0).unwrap();
        left(&manual, 0.3);
        let was = heard(&mut player);
        assert!(
            player
                .replace(start(&piece, &sounds, 7 * PPQ), was, 0.0)
                .unwrap()
        );
        left(&manual, 1.7)[28_800..76_800].to_vec()
    };
    let moved = cents_above(&after_replace(false), &after_replace(true), 60);
    println!("after a replace: {moved:.2} cents");
    assert_cents(moved, 50.0);
}

#[test]
fn quarter_seat_stays_in_tune_after_stop_and_play() {
    let piece = performance(vec![held(1, 0), held(1, 4)], Vec::new(), 8 * PPQ);
    let again = |raised: bool| {
        let sounds = flutes(raised);
        let (mut player, manual) = player();
        player.play(start(&piece, &sounds, 0), 0.0).unwrap();
        left(&manual, 0.5);
        player.stop();
        left(&manual, 1.0);
        player.play(start(&piece, &sounds, 4 * PPQ), 0.0).unwrap();
        // The same instrument: nothing was loaded again.
        assert_eq!(manual.opened(), 1);
        body(&left(&manual, 1.2)).to_vec()
    };
    let cents = cents_above(&again(false), &again(true), 60);
    println!("after stop and play: {cents:.2} cents");
    assert_cents(cents, 50.0);
}

#[test]
fn quarter_seat_past_fifteen_opens_another_unit() {
    let sounds = |raised: bool| {
        let mut sounds = vec![flutes(false)[0]; SEATS_PER_UNIT + 1];
        sounds[SEATS_PER_UNIT].raised = raised;
        sounds
    };
    let cents = cents_above(
        &tone(&sounds(false), SEATS_PER_UNIT),
        &tone(&sounds(true), SEATS_PER_UNIT),
        60,
    );
    println!("in the second unit: {cents:.2} cents");
    assert_cents(cents, 50.0);
    // The first seat of the first unit takes the same channel there.
    let first = cents_above(&tone(&sounds(false), 0), &tone(&sounds(true), 0), 60);
    println!("the same channel of the first unit: {first:.2} cents");
    assert_cents(first, 0.0);
}
