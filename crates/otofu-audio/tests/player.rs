//! The player, driven by hand: the manual backend runs a callback when the test
//! says so, and the clock is a number the test passes in.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[cfg(debug_assertions)]
use assert_no_alloc::AllocDisabler;
use assert_no_alloc::assert_no_alloc;
use nod_audio_null::NullBackend;
use nod_engine::{Block, BlockMut, EngineConfig, Node, ProcessContext, scale_up};
use nod_plugin::{EditorFrame, PluginClass, PluginInstance, PluginState};
use otofu_audio::manual::{self, Manual, Notes, Sines};
use otofu_audio::{Instruments, Loaded, Output, PlayError, Player, Start, State};
use otofu_model::Id;
use otofu_playback::{Key, PPQ, PartSound, Pedal, Performance, PlayedNote, Tempo, Tick};

// Any allocation inside `assert_no_alloc` aborts the test run.
#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: AllocDisabler = AllocDisabler;

const ALL: &dyn Fn(usize, usize) -> bool = &|_, _| true;
const PIANO: [PartSound; 1] = [PartSound { program: 0 }];
/// A quarter note at 120 to the minute, in samples at 48 kHz.
const QUARTER: u64 = 24_000;
const BUFFER: usize = 256;

fn note(key: u8, velocity: u8, start: Tick, length: Tick) -> PlayedNote {
    PlayedNote {
        id: Id::default(),
        part: 0,
        staff: 0,
        key: Key::Pitch(key),
        velocity,
        start,
        length,
    }
}

fn performance_at(quarters_per_minute: f64, notes: Vec<PlayedNote>, length: Tick) -> Performance {
    Performance {
        bars: Vec::new(),
        notes,
        pedals: Vec::new(),
        tempos: vec![Tempo {
            at: 0,
            quarters_per_minute,
        }],
        length,
    }
}

fn performance(notes: Vec<PlayedNote>, length: Tick) -> Performance {
    performance_at(120.0, notes, length)
}

/// One quarter note.
fn quarter() -> Performance {
    performance(vec![note(69, 100, 0, PPQ)], PPQ)
}

fn start(performance: &Performance, from: Tick) -> Start<'_> {
    Start {
        performance,
        sounds: &PIANO,
        audible: ALL,
        from,
        speed: 1.0,
    }
}

fn rig() -> (Player, Manual, Sines) {
    let (output, manual, sines) = manual::output();
    (Player::new(output), manual, sines)
}

/// Runs one stereo callback, as the audio thread would: nothing may allocate.
fn run(manual: &Manual, frames: usize) -> Vec<f32> {
    let mut output = vec![f32::NAN; frames * 2];
    let ran = assert_no_alloc(|| manual.run_into(&mut output, frames, 2));
    assert!(ran, "no stream is running");
    output
}

fn run_many(manual: &Manual, callbacks: usize) {
    for _ in 0..callbacks {
        run(manual, BUFFER);
    }
}

fn peak(output: &[f32]) -> f32 {
    output
        .iter()
        .fold(0.0, |peak, sample| peak.max(sample.abs()))
}

/// The main gain the player sets, which `unity` leaves out.
const MAIN_GAIN: f32 = 0.4;

/// What one sine note of `velocity` peaks at with a main gain of 1. The synth
/// keeps 0.2 of headroom.
fn unity(velocity: u8) -> f32 {
    0.2 * scale_up(u32::from(velocity), 7, 16) as f32 / 65535.0
}

#[test]
fn nothing_opens_before_play() {
    let (mut player, manual, sines) = rig();
    assert_eq!(player.state(0.0), State::Stopped);
    assert_eq!(player.poll(0.0), None);
    player.stop();
    player.close();
    assert_eq!(
        (manual.opened(), manual.streams(), sines.loads()),
        (0, 0, 0)
    );

    let piece = quarter();
    player.play(start(&piece, 0), 0.0).unwrap();
    assert_eq!(
        (manual.opened(), manual.streams(), sines.loads()),
        (1, 1, 1)
    );
    assert!(manual.running());
}

#[test]
fn the_first_callback_holds_sound_at_the_settled_level() {
    let (mut player, manual, _) = rig();
    let piece = quarter();
    player.play(start(&piece, 0), 0.0).unwrap();
    let first = peak(&run(&manual, BUFFER));
    run_many(&manual, 8);
    let later = peak(&run(&manual, BUFFER));

    // The main gain would ramp down from 1.0 if it were sent with Play.
    let settled = unity(100) * MAIN_GAIN;
    assert!(
        (first - settled).abs() < settled * 0.02,
        "{first} {settled}"
    );
    assert!(
        (later - settled).abs() < settled * 0.02,
        "{later} {settled}"
    );
}

#[test]
fn a_callback_after_stop_fades_to_silence() {
    let (mut player, manual, _) = rig();
    let piece = quarter();
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 3);
    player.stop();
    assert_eq!(player.state(0.0), State::Stopped);

    let faded = run(&manual, BUFFER);
    assert!(peak(&faded) > 0.0);
    // The synth's release is 5 ms, which is 240 frames.
    assert_eq!(peak(&faded[2 * (BUFFER - 8)..]), 0.0);
    assert_eq!(peak(&run(&manual, BUFFER)), 0.0);
}

#[test]
fn heard_is_from_before_the_first_callback_and_trails_by_the_latency() {
    let (mut player, manual, _) = rig();
    manual.set_output_latency(1000);
    let piece = performance(vec![note(69, 100, 0, 2 * PPQ)], 2 * PPQ);
    player.play(start(&piece, PPQ), 0.0).unwrap();
    assert_eq!(player.state(0.0), State::Playing { heard: PPQ });

    // Still short of the latency of a buffer and 1000 frames.
    run_many(&manual, 1);
    assert_eq!(player.state(0.0), State::Playing { heard: PPQ });

    run_many(&manual, 9);
    let rendered = 10 * BUFFER as u64;
    let latency = BUFFER as u64 + 1000;
    // At 120 a tick is 6.25 samples.
    let heard = PPQ + ((rendered - latency) as f64 / 6.25).round() as u64;
    assert_eq!(player.state(0.0), State::Playing { heard });
    assert_eq!(QUARTER as f64 / PPQ as f64, 6.25);
}

#[test]
fn the_performance_ends_at_its_length() {
    let (mut player, manual, _) = rig();
    let piece = quarter();
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 93);
    assert!(matches!(player.state(0.0), State::Playing { heard } if heard < PPQ));

    run_many(&manual, 2);
    assert_eq!(player.state(0.0), State::Ended);
    assert_eq!(player.state(0.0), State::Ended);
    // The note ended with the song.
    assert_eq!(peak(&run(&manual, BUFFER)), 0.0);

    // Playing again after the end works.
    player.play(start(&piece, 0), 0.0).unwrap();
    assert_eq!(player.state(0.0), State::Playing { heard: 0 });
    assert!(peak(&run(&manual, BUFFER)) > 0.0);
    player.stop();
    assert_eq!(player.state(0.0), State::Stopped);
}

#[test]
fn speed_shortens_the_wait_for_the_end() {
    let (mut player, manual, _) = rig();
    let piece = quarter();
    player
        .play(
            Start {
                speed: 2.0,
                ..start(&piece, 0)
            },
            0.0,
        )
        .unwrap();
    run_many(&manual, 46);
    assert!(matches!(player.state(0.0), State::Playing { .. }));
    run_many(&manual, 2);
    assert_eq!(player.state(0.0), State::Ended);
}

#[test]
fn a_play_from_the_middle_starts_there() {
    let piece = performance(vec![note(60, 40, 0, PPQ), note(72, 120, PPQ, PPQ)], 2 * PPQ);
    let (mut from_start, manual_start, _) = rig();
    from_start.play(start(&piece, 0), 0.0).unwrap();
    let quiet = peak(&run(&manual_start, BUFFER));

    let (mut from_middle, manual_middle, _) = rig();
    from_middle.play(start(&piece, PPQ), 0.0).unwrap();
    assert_eq!(from_middle.state(0.0), State::Playing { heard: PPQ });
    let loud = peak(&run(&manual_middle, BUFFER));
    assert!((quiet - unity(40) * MAIN_GAIN).abs() < unity(40) * MAIN_GAIN * 0.02);
    assert!((loud - unity(120) * MAIN_GAIN).abs() < unity(120) * MAIN_GAIN * 0.02);

    run_many(&manual_middle, 92);
    assert!(matches!(from_middle.state(0.0), State::Playing { .. }));
    run_many(&manual_middle, 2);
    assert_eq!(from_middle.state(0.0), State::Ended);
}

#[test]
fn a_play_while_playing_restarts() {
    let (mut player, manual, sines) = rig();
    let piece = performance(vec![note(60, 40, 0, PPQ), note(72, 120, PPQ, PPQ)], 2 * PPQ);
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 10);
    player.play(start(&piece, PPQ), 0.1).unwrap();
    assert_eq!(player.state(0.1), State::Playing { heard: PPQ });
    // The first callback also holds the fade of the note that was sounding.
    assert!(peak(&run(&manual, BUFFER)) > 0.0);
    assert_eq!(player.state(0.1), State::Playing { heard: PPQ });
    let settled = peak(&run(&manual, BUFFER));
    assert!((settled - unity(120) * MAIN_GAIN).abs() < unity(120) * MAIN_GAIN * 0.02);

    // One stream, one load.
    assert_eq!(
        (manual.opened(), manual.streams(), sines.loads()),
        (1, 1, 1)
    );
}

#[test]
fn a_play_directly_after_stop_starts_over() {
    let (mut player, manual, _) = rig();
    let piece = quarter();
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 20);
    player.stop();
    player.play(start(&piece, 0), 0.1).unwrap();
    assert_eq!(player.state(0.1), State::Playing { heard: 0 });

    // Both commands land in one callback: the old note fades while the new
    // starts, so the level is that of the new note from the second callback.
    run_many(&manual, 1);
    let second = peak(&run(&manual, BUFFER));
    assert!((second - unity(100) * MAIN_GAIN).abs() < unity(100) * MAIN_GAIN * 0.02);
    run_many(&manual, 2);
    // 1024 frames rendered, a buffer of them not yet heard, at 6.25 samples a tick.
    assert_eq!(player.state(0.1), State::Playing { heard: 123 });
}

#[test]
fn a_stop_before_the_first_callback_stays_silent() {
    let (mut player, manual, _) = rig();
    let piece = quarter();
    player.play(start(&piece, 0), 0.0).unwrap();
    player.stop();
    assert_eq!(player.state(0.0), State::Stopped);
    for _ in 0..3 {
        assert_eq!(peak(&run(&manual, BUFFER)), 0.0);
    }
    assert_eq!(player.state(0.0), State::Stopped);

    player.play(start(&piece, 0), 0.0).unwrap();
    assert!(peak(&run(&manual, BUFFER)) > 0.0);
}

#[test]
fn a_play_from_the_end_or_of_nothing_has_ended() {
    let (mut player, manual, sines) = rig();
    let piece = quarter();
    let empty = performance(Vec::new(), 0);

    // Nothing is opened for it.
    player.play(start(&piece, PPQ), 0.0).unwrap();
    assert_eq!(player.state(0.0), State::Ended);
    player.play(start(&empty, 0), 0.0).unwrap();
    assert_eq!(player.state(0.0), State::Ended);
    assert_eq!((manual.opened(), sines.loads()), (0, 0));
    assert_eq!(player.poll(0.0), None);

    // A running piece stops.
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 3);
    player.play(start(&piece, PPQ + 1), 0.0).unwrap();
    assert_eq!(player.state(0.0), State::Ended);
    // The first callback holds the fade of the notes that were sounding.
    run_many(&manual, 1);
    assert_eq!(peak(&run(&manual, BUFFER)), 0.0);

    // And the next play is heard.
    player.play(start(&piece, 0), 0.0).unwrap();
    assert!(peak(&run(&manual, BUFFER)) > 0.0);
}

#[test]
fn a_start_one_tick_before_the_end_of_a_very_fast_play_has_ended() {
    let (mut player, manual, _) = rig();
    let piece = quarter();
    // At 100 times the speed a tick is a sixteenth of a sample, so the last tick
    // and the end are one sample, and the engine would never reach its stop.
    player
        .play(
            Start {
                speed: 100.0,
                ..start(&piece, PPQ - 1)
            },
            0.0,
        )
        .unwrap();
    assert_eq!(player.state(0.0), State::Ended);
    assert!(!manual.running());
}

#[test]
fn a_restart_after_the_idle_stop_loads_no_instrument_again() {
    let (mut player, manual, sines) = rig();
    let piece = quarter();
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 2);
    assert_eq!(player.poll(0.5), Some(0.1));

    player.stop();
    // The idle time starts at the first call that sees the stop.
    assert_eq!(player.poll(1.0), Some(10.0));
    assert_eq!(player.poll(5.0), Some(6.0));
    assert!(manual.running());
    assert_eq!(player.poll(11.0), None);
    assert!(!manual.running());
    assert_eq!(manual.streams(), 1);
    assert_eq!(player.poll(12.0), None);

    player.play(start(&piece, 0), 12.0).unwrap();
    assert!(manual.running());
    assert!(peak(&run(&manual, BUFFER)) > 0.0);
    assert_eq!((manual.opened(), sines.loads()), (1, 1));
    assert_eq!(player.poll(12.5), Some(0.1));
}

#[test]
fn an_ended_piece_also_idles_out() {
    let (mut player, manual, _) = rig();
    let piece = quarter();
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 95);
    // `poll` notices the end by itself.
    assert_eq!(player.poll(1.0), Some(10.0));
    assert_eq!(player.state(1.0), State::Ended);
    assert_eq!(player.poll(11.0), None);
    assert!(!manual.running());
}

#[test]
fn a_changed_default_device_reopens() {
    let (mut player, manual, sines) = rig();
    let piece = quarter();
    player.play(start(&piece, 0), 0.0).unwrap();
    player.stop();
    player.play(start(&piece, 0), 0.0).unwrap();
    assert_eq!((manual.opened(), sines.loads()), (1, 1));

    player.stop();
    manual.set_default_device(Some("headphones"));
    player.play(start(&piece, 0), 0.0).unwrap();
    assert_eq!(
        (manual.opened(), manual.streams(), sines.loads()),
        (2, 1, 2)
    );
    assert!(peak(&run(&manual, BUFFER)) > 0.0);
}

#[test]
fn another_list_of_sounds_reopens() {
    let (mut player, manual, sines) = rig();
    let piece = quarter();
    player.play(start(&piece, 0), 0.0).unwrap();

    let flute = [PartSound { program: 73 }];
    player
        .play(
            Start {
                sounds: &flute,
                ..start(&piece, 0)
            },
            0.0,
        )
        .unwrap();
    assert_eq!(
        (manual.opened(), manual.streams(), sines.loads()),
        (2, 1, 2)
    );

    // 16 parts take two units.
    let many = vec![PartSound { program: 0 }; 16];
    player
        .play(
            Start {
                sounds: &many,
                ..start(&piece, 0)
            },
            0.0,
        )
        .unwrap();
    assert_eq!(
        (manual.opened(), manual.streams(), sines.loads()),
        (3, 1, 4)
    );
}

#[test]
fn no_device_gives_an_error_and_a_later_play_works() {
    let (mut player, manual, sines) = rig();
    let piece = quarter();
    manual.set_default_device(None);
    assert!(matches!(
        player.play(start(&piece, 0), 0.0),
        Err(PlayError::NoDevice)
    ));
    assert_eq!(player.state(0.0), State::Stopped);
    assert_eq!(player.poll(0.0), None);
    assert_eq!((manual.opened(), sines.loads()), (0, 0));

    manual.set_default_device(Some("manual"));
    manual.fail_open(true);
    assert!(matches!(
        player.play(start(&piece, 0), 0.0),
        Err(PlayError::Device(_))
    ));
    assert_eq!(manual.streams(), 0);

    manual.fail_open(false);
    player.play(start(&piece, 0), 0.0).unwrap();
    assert!(peak(&run(&manual, BUFFER)) > 0.0);
}

#[test]
fn a_device_that_vanishes_while_playing_ends_the_play_with_an_error() {
    let (mut player, manual, _) = rig();
    let piece = quarter();
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 2);
    manual.set_default_device(None);
    assert!(matches!(
        player.play(start(&piece, 0), 0.0),
        Err(PlayError::NoDevice)
    ));
    assert_eq!(player.state(0.0), State::Stopped);
    assert_eq!(manual.streams(), 0);
}

#[test]
fn a_stream_that_will_not_start_leaves_the_player_able_to_play() {
    let (mut player, manual, _) = rig();
    let piece = quarter();
    manual.fail_start(true);
    assert!(matches!(
        player.play(start(&piece, 0), 0.0),
        Err(PlayError::Device(_))
    ));
    assert_eq!(manual.streams(), 0);
    assert_eq!(player.state(0.0), State::Stopped);

    manual.fail_start(false);
    player.play(start(&piece, 0), 0.0).unwrap();
    assert!(peak(&run(&manual, BUFFER)) > 0.0);
}

#[test]
fn playing_is_lost_when_callbacks_stop() {
    let (mut player, manual, _) = rig();
    let piece = quarter();
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 3);
    assert!(matches!(player.state(0.5), State::Playing { .. }));
    // One second after the first look, callbacks have come: look again.
    assert!(matches!(player.state(1.0), State::Playing { .. }));
    assert!(matches!(player.state(1.5), State::Playing { .. }));
    assert_eq!(player.state(2.0), State::Lost);
    assert_eq!(player.state(2.0), State::Lost);

    // A new play opens the device again.
    player.play(start(&piece, 0), 3.0).unwrap();
    assert_eq!((manual.opened(), manual.streams()), (2, 1));
    run_many(&manual, 2);
    assert!(matches!(player.state(3.5), State::Playing { .. }));
}

#[test]
fn a_device_that_never_called_is_lost_too() {
    let (mut player, manual, _) = rig();
    let piece = quarter();
    player.play(start(&piece, 0), 0.0).unwrap();
    assert!(matches!(player.state(0.9), State::Playing { .. }));
    assert_eq!(player.state(1.0), State::Lost);

    // Stop closes it, and a later play opens a new one.
    player.stop();
    assert_eq!((player.state(1.0), manual.streams()), (State::Stopped, 0));
    player.play(start(&piece, 0), 2.0).unwrap();
    assert!(peak(&run(&manual, BUFFER)) > 0.0);
}

#[test]
fn callbacks_of_other_sizes_are_handled() {
    let (mut player, manual, _) = rig();
    let piece = performance(vec![note(69, 100, 0, 4 * PPQ)], 4 * PPQ);
    player.play(start(&piece, 0), 0.0).unwrap();
    for frames in [BUFFER, 1, 64, 1000, 4096, 0, BUFFER] {
        let output = run(&manual, frames);
        assert!(output.iter().all(|sample| sample.is_finite()));
    }
    assert!(peak(&run(&manual, 1000)) > 0.0);

    // A buffer of another channel count is left silent, not handed to the engine.
    let mut output = vec![f32::NAN; 100 * 3];
    assert!(assert_no_alloc(|| manual.run_into(&mut output, 100, 3)));
    assert_eq!(peak(&output), 0.0);
    let mut short = vec![f32::NAN; 10];
    assert!(assert_no_alloc(|| manual.run_into(&mut short, 100, 2)));
    assert_eq!(peak(&short), 0.0);

    assert!(matches!(player.state(0.0), State::Playing { .. }));
    assert!(peak(&run(&manual, BUFFER)) > 0.0);
}

#[test]
fn poll_says_when_it_needs_a_call() {
    let (mut player, manual, _) = rig();
    let piece = quarter();
    assert_eq!(player.poll(0.0), None);
    player.play(start(&piece, 0), 0.0).unwrap();
    assert_eq!(player.poll(0.0), Some(0.1));
    run_many(&manual, 1);
    assert_eq!(player.poll(0.1), Some(0.1));

    player.stop();
    assert_eq!(player.poll(2.0), Some(10.0));
    assert_eq!(player.poll(3.0), Some(9.0));
    assert_eq!(player.poll(12.0), None);
    assert_eq!(player.poll(13.0), None);

    // Closed, there is nothing to wait for either.
    player.play(start(&piece, 0), 20.0).unwrap();
    player.close();
    assert_eq!(player.poll(20.0), None);
    assert_eq!(manual.streams(), 0);
    assert_eq!(player.state(20.0), State::Stopped);
}

#[test]
fn the_null_backend_restarts_after_the_idle_stop_without_loading_again() {
    let sines = Sines::default();
    let mut player = Player::new(Output {
        backend: Box::new(NullBackend::new()),
        instruments: Box::new(sines.clone()),
    });
    let piece = quarter();
    // The stream's thread runs at its own pace, so nothing here depends on how
    // many callbacks it has made.
    for _ in 0..2 {
        player.play(start(&piece, 0), 0.0).unwrap();
        player.stop();
        assert_eq!(player.poll(0.0), Some(10.0));
        assert_eq!(player.poll(10.0), None);
        assert_eq!(sines.loads(), 1);
    }
    player.close();
}

/// What the probes saw. A node or an instance dropped while something it
/// depends on is still alive sets `misordered`.
#[derive(Default)]
struct Probe {
    misordered: AtomicBool,
    nodes: AtomicUsize,
    instances: AtomicUsize,
    calls: AtomicUsize,
    /// The call of `load` that fails, counted from 0.
    fail_on: AtomicUsize,
}

struct ProbeNode {
    probe: Arc<Probe>,
    manual: Manual,
}

impl Node for ProbeNode {
    fn process(&mut self, _: &ProcessContext, _: &Block<'_>, output: &mut BlockMut<'_>) {
        for channel in 0..output.channels() {
            output.channel_mut(channel).fill(0.0);
        }
    }
}

impl Drop for ProbeNode {
    fn drop(&mut self) {
        if self.manual.streams() != 0 {
            self.probe.misordered.store(true, Ordering::Relaxed);
        }
        self.probe.nodes.fetch_sub(1, Ordering::Relaxed);
    }
}

struct ProbeInstance {
    probe: Arc<Probe>,
    manual: Manual,
    class: PluginClass,
}

impl Drop for ProbeInstance {
    fn drop(&mut self) {
        if self.manual.streams() != 0 || self.probe.nodes.load(Ordering::Relaxed) != 0 {
            self.probe.misordered.store(true, Ordering::Relaxed);
        }
        self.probe.instances.fetch_sub(1, Ordering::Relaxed);
    }
}

fn unsupported<T>() -> Result<T, nod_plugin::Error> {
    Err(nod_plugin::Error::Unsupported("probe".to_string()))
}

impl PluginInstance for ProbeInstance {
    fn class(&self) -> &PluginClass {
        &self.class
    }
    fn activate(&mut self, _: &EngineConfig) -> Result<Box<dyn Node>, nod_plugin::Error> {
        unsupported()
    }
    fn deactivate(&mut self) -> Result<(), nod_plugin::Error> {
        Ok(())
    }
    fn latency_frames(&self) -> u32 {
        0
    }
    fn has_editor(&self) -> bool {
        false
    }
    fn open_editor(&mut self, _: Box<dyn EditorFrame>) -> Result<(), nod_plugin::Error> {
        unsupported()
    }
    fn close_editor(&mut self) {}
    fn get_state(&self) -> Result<PluginState, nod_plugin::Error> {
        Ok(PluginState::default())
    }
    fn set_state(&mut self, _: &PluginState) -> Result<(), nod_plugin::Error> {
        Ok(())
    }
    fn take_edited(&mut self) -> bool {
        false
    }
    fn has_audio_input(&self) -> bool {
        false
    }
    fn take_restart(&mut self) -> bool {
        false
    }
    fn set_bypass(&mut self, _: bool) -> bool {
        false
    }
    fn take_bypass(&mut self) -> Option<bool> {
        None
    }
}

struct Probed {
    probe: Arc<Probe>,
    manual: Manual,
}

impl Instruments for Probed {
    fn load(&mut self, _: &[PartSound], _: &EngineConfig) -> Result<Loaded, PlayError> {
        let call = self.probe.calls.fetch_add(1, Ordering::Relaxed);
        if call == self.probe.fail_on.load(Ordering::Relaxed) {
            return Err(PlayError::Instrument("probe".to_string()));
        }
        self.probe.nodes.fetch_add(1, Ordering::Relaxed);
        self.probe.instances.fetch_add(1, Ordering::Relaxed);
        Ok(Loaded {
            node: Box::new(ProbeNode {
                probe: Arc::clone(&self.probe),
                manual: self.manual.clone(),
            }),
            instance: Some(Box::new(ProbeInstance {
                probe: Arc::clone(&self.probe),
                manual: self.manual.clone(),
                class: PluginClass {
                    id: "probe".to_string(),
                    name: "probe".to_string(),
                    vendor: String::new(),
                    categories: String::new(),
                    is_instrument: true,
                },
            })),
        })
    }
}

fn probed() -> (Player, Manual, Arc<Probe>) {
    let manual = Manual::new();
    let probe = Arc::new(Probe {
        fail_on: AtomicUsize::new(usize::MAX),
        ..Probe::default()
    });
    let player = Player::new(Output {
        backend: Box::new(manual.clone()),
        instruments: Box::new(Probed {
            probe: Arc::clone(&probe),
            manual: manual.clone(),
        }),
    });
    (player, manual, probe)
}

/// Nothing of the engine is left, and nothing was dropped out of order.
fn assert_released(probe: &Probe, manual: &Manual) {
    assert_eq!(manual.streams(), 0);
    assert_eq!(probe.nodes.load(Ordering::Relaxed), 0);
    assert_eq!(probe.instances.load(Ordering::Relaxed), 0);
    assert!(!probe.misordered.load(Ordering::Relaxed));
}

#[test]
fn the_stream_goes_before_the_engine_and_the_engine_before_the_instruments() {
    let (mut player, manual, probe) = probed();
    let piece = quarter();
    let many = vec![PartSound { program: 0 }; 16];

    player
        .play(
            Start {
                sounds: &many,
                ..start(&piece, 0)
            },
            0.0,
        )
        .unwrap();
    run_many(&manual, 2);
    assert_eq!(probe.nodes.load(Ordering::Relaxed), 2);
    player.close();
    assert_released(&probe, &manual);

    // Once more through an idle stop and a drop of the player itself.
    player
        .play(
            Start {
                sounds: &many,
                ..start(&piece, 0)
            },
            0.0,
        )
        .unwrap();
    player.stop();
    player.poll(0.0);
    player.poll(10.0);
    drop(player);
    assert_released(&probe, &manual);
}

#[test]
fn a_load_that_fails_half_way_releases_what_was_made() {
    let (mut player, manual, probe) = probed();
    let piece = quarter();
    let many = vec![PartSound { program: 0 }; 16];
    probe.fail_on.store(1, Ordering::Relaxed);
    let error = player
        .play(
            Start {
                sounds: &many,
                ..start(&piece, 0)
            },
            0.0,
        )
        .unwrap_err();
    assert!(matches!(error, PlayError::Instrument(_)));
    assert_released(&probe, &manual);
    assert_eq!(player.state(0.0), State::Stopped);
    assert_eq!(player.poll(0.0), None);

    probe.fail_on.store(usize::MAX, Ordering::Relaxed);
    player
        .play(
            Start {
                sounds: &many,
                ..start(&piece, 0)
            },
            0.0,
        )
        .unwrap();
    assert!(manual.running());
    assert_eq!(probe.nodes.load(Ordering::Relaxed), 2);
    drop(player);
    assert_released(&probe, &manual);
}

#[test]
fn a_stream_that_fails_to_start_releases_everything_in_order() {
    let (mut player, manual, probe) = probed();
    let piece = quarter();
    manual.fail_start(true);
    assert!(player.play(start(&piece, 0), 0.0).is_err());
    assert_released(&probe, &manual);

    manual.fail_start(false);
    manual.fail_open(true);
    assert!(player.play(start(&piece, 0), 0.0).is_err());
    assert_released(&probe, &manual);

    manual.fail_open(false);
    player.play(start(&piece, 0), 0.0).unwrap();
    assert!(manual.running());
}

/// The peak of each of the next `callbacks` buffers.
fn peaks(manual: &Manual, callbacks: usize) -> Vec<f32> {
    (0..callbacks).map(|_| peak(&run(manual, BUFFER))).collect()
}

fn near(peaks: &[f32], level: f32) -> bool {
    peaks.iter().all(|peak| (peak - level).abs() < level * 0.02)
}

fn silent(peaks: &[f32]) -> bool {
    peaks.iter().all(|peak| *peak == 0.0)
}

/// What the player reports after `rendered` frames of a start at tick 0 and no
/// latency but the buffer, at 6.25 samples a tick.
fn heard_after(rendered: usize) -> Tick {
    ((rendered - BUFFER) as f64 / 6.25).round() as Tick
}

fn heard(player: &mut Player) -> Tick {
    match player.state(0.0) {
        State::Playing { heard } => heard,
        other => panic!("not playing: {other:?}"),
    }
}

#[test]
fn replace_keeps_the_position() {
    let (mut player, manual, sines) = rig();
    // A held note that the edit takes away, and a later one it puts in.
    let old = performance(vec![note(69, 100, 0, 2 * PPQ)], 4 * PPQ);
    let new = performance(vec![note(72, 60, 3 * PPQ, PPQ)], 4 * PPQ);
    player.play(start(&old, 0), 0.0).unwrap();
    run_many(&manual, 100);
    let here = heard(&mut player);
    assert_eq!(here, heard_after(100 * BUFFER));

    assert!(player.replace(start(&new, here), here, 0.0).unwrap());
    // Until the engine has the commands, the answer is where it was.
    assert_eq!(player.state(0.0), State::Playing { heard: here });
    let held = peaks(&manual, 80);
    // The note that sounds is not cut or started again: it goes on to its old
    // end, although the new music has no note there.
    assert!(near(&held, unity(100) * MAIN_GAIN), "{held:?}");
    // The position went on, with no jump.
    assert_eq!(heard(&mut player), heard_after(180 * BUFFER));

    // The old end is at buffer 187.5, and the note leaves nothing behind.
    peaks(&manual, 10);
    let after = peaks(&manual, 88);
    assert!(silent(&after), "{after:?}");
    // The note that was put in sounds where the new music has it.
    let added = peaks(&manual, 5);
    assert!(near(&added[3..], unity(60) * MAIN_GAIN), "{added:?}");
    run_many(&manual, 85);
    assert!(matches!(player.state(0.0), State::Playing { .. }));
    run_many(&manual, 10);
    assert_eq!(player.state(0.0), State::Ended);
    // One stream, one load, however often it was replaced.
    assert_eq!(
        (manual.opened(), manual.streams(), sines.loads()),
        (1, 1, 1)
    );
}

#[test]
fn replace_at_another_speed_keeps_the_tick_and_the_notes() {
    let (mut player, manual, _) = rig();
    // The engine renders 5256 frames ahead of what is heard.
    manual.set_output_latency(5000);
    // A note of two quarters, which ends at frame 48000 at 120 and 24000 at 240.
    let piece = performance(vec![note(69, 100, 0, 2 * PPQ)], 4 * PPQ);
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 100);
    let was = heard(&mut player);

    // The same tick and the same notes at twice the speed.
    let faster = Start {
        speed: 2.0,
        ..start(&piece, was)
    };
    assert!(player.replace(faster, was, 0.0).unwrap());
    assert_eq!(player.state(0.0), State::Playing { heard: was });
    // The engine stood at tick 4096 and now at frame 12800, and what is heard
    // trails it by the latency in the new tempo, which is twice as many ticks.
    // The line does not go back.
    let mut last = was;
    let held = (0..50)
        .map(|_| {
            let peak = peak(&run(&manual, BUFFER));
            let here = heard(&mut player);
            assert!(here >= last, "{here} after {last}");
            last = here;
            peak
        })
        .collect::<Vec<_>>();
    // The note that sounds ends where its end falls at the new speed, frame
    // 24000, which is 11200 frames (43.75 buffers) after the swap.
    assert!(near(&held[..43], unity(100) * MAIN_GAIN), "{held:?}");
    assert!(silent(&held[46..]), "{held:?}");
    let more = {
        run_many(&manual, 1);
        heard(&mut player)
    };
    // 51 buffers after the swap: frame 12800 + 51 * 256, less the latency.
    assert_eq!(
        more,
        (((12800 + 51 * BUFFER - BUFFER - 5000) as f64) / 3.125).round() as Tick
    );
}

#[test]
fn replace_moves_with_a_longer_bar() {
    let (mut player, manual, _) = rig();
    let old = performance(
        vec![note(60, 100, 0, 2 * PPQ), note(72, 120, 2 * PPQ, 2 * PPQ)],
        4 * PPQ,
    );
    // A bar that is two quarters long is put in before the moment heard.
    let new = performance(
        vec![
            note(50, 30, 0, 2 * PPQ),
            note(60, 100, 2 * PPQ, 2 * PPQ),
            note(72, 120, 4 * PPQ, 2 * PPQ),
        ],
        6 * PPQ,
    );
    player.play(start(&old, 0), 0.0).unwrap();
    run_many(&manual, 60);
    let was = heard(&mut player);
    let from = was + 2 * PPQ;

    assert!(player.replace(start(&new, from), was, 0.0).unwrap());
    assert_eq!(player.state(0.0), State::Playing { heard: from });
    // The first buffer holds the end of the note that was cut.
    let cut = peaks(&manual, 2);
    assert!(cut[0] > 0.0, "{cut:?}");
    // The engine is a buffer ahead of what is heard.
    assert!((from..=from + 84).contains(&heard(&mut player)));

    // Nothing sounds until the next note: not the first bar's note, which is
    // where the old position would have put the new music, and not the second
    // bar's note, which began before the moment.
    let to_go = (4 * PPQ - from) as f64 * 6.25 / BUFFER as f64;
    let gap = peaks(&manual, to_go as usize - 6);
    assert!(silent(&gap), "{gap:?}");
    let next = peaks(&manual, 12);
    assert!(near(&next[8..], unity(120) * MAIN_GAIN), "{next:?}");
}

#[test]
fn replace_ends_at_the_new_length() {
    // A longer piece goes on past the old end, which it was about to reach.
    let (mut player, manual, _) = rig();
    let old = performance(vec![note(69, 100, 0, 2 * PPQ)], 2 * PPQ);
    let new = performance(
        vec![note(69, 100, 0, 2 * PPQ), note(72, 120, 2 * PPQ, PPQ)],
        3 * PPQ,
    );
    player.play(start(&old, 0), 0.0).unwrap();
    run_many(&manual, 180);
    let here = heard(&mut player);
    assert!(player.replace(start(&new, here), here, 0.0).unwrap());
    run_many(&manual, 8);
    assert!(matches!(player.state(0.0), State::Playing { .. }));
    let added = peaks(&manual, 91);
    assert!(near(&added[2..], unity(120) * MAIN_GAIN), "{added:?}");
    assert!(matches!(player.state(0.0), State::Playing { .. }));
    run_many(&manual, 4);
    assert_eq!(player.state(0.0), State::Ended);
    run_many(&manual, 2);
    assert!(silent(&peaks(&manual, 2)));

    // A shorter one ends where the new music does, and the note that was
    // sounding goes with it.
    let (mut player, manual, _) = rig();
    let old = performance(vec![note(69, 100, 0, 4 * PPQ)], 4 * PPQ);
    let new = performance(vec![note(69, 100, 0, 2 * PPQ)], 2 * PPQ);
    player.play(start(&old, 0), 0.0).unwrap();
    run_many(&manual, 100);
    let here = heard(&mut player);
    assert!(player.replace(start(&new, here), here, 0.0).unwrap());
    let held = peaks(&manual, 85);
    assert!(near(&held, unity(100) * MAIN_GAIN), "{held:?}");
    assert!(matches!(player.state(0.0), State::Playing { .. }));
    run_many(&manual, 5);
    assert_eq!(player.state(0.0), State::Ended);
    assert!(silent(&peaks(&manual, 3)));
    assert!(silent(&peaks(&manual, 3)));
}

#[test]
fn replace_ends_a_piece_that_is_already_behind_the_engine() {
    let (mut player, manual, _) = rig();
    // The engine renders 5256 frames ahead of what is heard.
    manual.set_output_latency(5000);
    let old = performance(vec![note(69, 100, 0, 4 * PPQ)], 4 * PPQ);
    player.play(start(&old, 0), 0.0).unwrap();
    run_many(&manual, 100);
    let here = heard(&mut player);
    assert_eq!(
        here,
        ((100 * BUFFER - BUFFER - 5000) as f64 / 6.25).round() as Tick
    );

    // The new end is 100 ticks (625 frames) after what is heard, which the
    // engine has passed. It does not stop at a stop that is behind it.
    let new = performance(vec![note(69, 100, 0, here + 100)], here + 100);
    assert!(player.replace(start(&new, here), here, 0.0).unwrap());
    run_many(&manual, 1);
    assert_eq!(player.state(0.0), State::Ended);
    run_many(&manual, 1);
    assert!(silent(&peaks(&manual, 3)));
    // It stays ended.
    assert_eq!(player.state(1.0), State::Ended);
}

#[test]
fn replace_at_or_after_the_new_end_has_ended() {
    let (mut player, manual, _) = rig();
    let old = performance(vec![note(69, 100, 0, 4 * PPQ)], 4 * PPQ);
    let new = performance(vec![note(69, 100, 0, PPQ)], PPQ);
    player.play(start(&old, 0), 0.0).unwrap();
    run_many(&manual, 120);
    let here = heard(&mut player);
    assert!(here > PPQ);
    assert!(!player.replace(start(&new, PPQ), here, 0.0).unwrap());
    assert_eq!(player.state(0.0), State::Ended);
    run_many(&manual, 1);
    assert!(silent(&peaks(&manual, 3)));
}

#[test]
fn replace_asks_nothing_of_a_player_that_does_not_play() {
    let (mut player, manual, sines) = rig();
    let piece = quarter();
    assert!(!player.replace(start(&piece, 0), 0, 0.0).unwrap());
    assert_eq!((manual.opened(), sines.loads()), (0, 0));

    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 10);
    player.stop();
    assert!(!player.replace(start(&piece, 0), 0, 0.0).unwrap());
    assert_eq!(player.state(0.0), State::Stopped);
    run_many(&manual, 1);
    assert!(silent(&peaks(&manual, 2)));

    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 100);
    assert_eq!(player.state(0.0), State::Ended);
    assert!(!player.replace(start(&piece, 0), 0, 0.0).unwrap());
    assert_eq!(player.state(0.0), State::Ended);
}

#[test]
fn replace_goes_on_with_the_instruments_it_has_unless_their_number_changed() {
    let (mut player, manual, sines) = rig();
    let piece = performance(vec![note(69, 100, 0, 4 * PPQ)], 4 * PPQ);
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 20);
    let here = heard(&mut player);

    // A renamed part: another program for the same parts.
    let flute = [PartSound { program: 73 }];
    let renamed = Start {
        sounds: &flute,
        ..start(&piece, here)
    };
    assert!(player.replace(renamed, here, 0.0).unwrap());
    assert!(near(&peaks(&manual, 5), unity(100) * MAIN_GAIN));
    assert_eq!((manual.opened(), sines.loads()), (1, 1));

    // Another number of parts would put them on other channels: it stops, as
    // it does for a stop, and nothing is loaded.
    let two = [PartSound { program: 0 }; 2];
    let more = Start {
        sounds: &two,
        ..start(&piece, here)
    };
    assert!(!player.replace(more, here, 0.0).unwrap());
    assert_eq!(player.state(0.0), State::Stopped);
    peaks(&manual, 1);
    assert!(silent(&peaks(&manual, 3)));
    assert_eq!(
        (manual.opened(), manual.streams(), sines.loads()),
        (1, 1, 1)
    );

    // The next Play loads them.
    player.play(more_start(&piece, &two), 0.0).unwrap();
    assert_eq!((manual.opened(), sines.loads()), (2, 2));
}

fn more_start<'a>(piece: &'a Performance, sounds: &'a [PartSound]) -> Start<'a> {
    Start {
        sounds,
        ..start(piece, 0)
    }
}

#[test]
fn replace_twice_before_a_callback_lands_where_the_last_one_says() {
    let (mut player, manual, _) = rig();
    let old = performance(vec![note(69, 100, 0, 4 * PPQ)], 4 * PPQ);
    let moved = performance(vec![note(69, 100, 0, 8 * PPQ)], 8 * PPQ);
    let longer = performance(vec![note(69, 100, 0, 9 * PPQ)], 9 * PPQ);
    player.play(start(&old, 0), 0.0).unwrap();
    run_many(&manual, 20);
    let was = heard(&mut player);
    let from = was + 2 * PPQ;

    assert!(player.replace(start(&moved, from), was, 0.0).unwrap());
    assert!(player.replace(start(&longer, from), from, 0.0).unwrap());
    assert_eq!(player.state(0.0), State::Playing { heard: from });
    run_many(&manual, 2);
    let after = heard(&mut player);
    assert!((from..=from + 84).contains(&after), "{after} from {from}");
    // It ends at the last length.
    run_many(&manual, 600);
    assert!(matches!(player.state(0.0), State::Playing { .. }));
    run_many(&manual, 40);
    assert_eq!(player.state(0.0), State::Ended);
}

fn tapped() -> (Player, Manual, Notes) {
    let (output, manual, notes) = manual::noting_output();
    (Player::new(output), manual, notes)
}

/// What reached the instruments since the last call, after `callbacks`
/// buffers.
fn tap(manual: &Manual, heard: &Notes, callbacks: usize) -> Vec<(usize, bool, u8, u8)> {
    run_many(manual, callbacks);
    heard.take()
}

const NOTE_ON: bool = true;
const NOTE_OFF: bool = false;

#[test]
fn audition_sounds_and_ends() {
    let (mut player, manual, sines) = rig();
    assert_eq!((manual.opened(), sines.loads()), (0, 0));

    player
        .audition(&PIANO, &[(0, Key::Pitch(69))], 0.0)
        .unwrap();
    assert_eq!(
        (manual.opened(), manual.streams(), sines.loads()),
        (1, 1, 1)
    );
    assert!(manual.running());
    let settled = unity(80) * MAIN_GAIN;
    assert!(near(&peaks(&manual, 1), settled));
    // It does not stop by itself, and it is no play.
    assert!(near(&peaks(&manual, 8), settled));
    assert_eq!(player.state(0.3), State::Stopped);
    assert_eq!(player.poll(0.0), Some(0.5));
    assert_eq!(player.poll(0.3), Some(0.2));
    assert!(near(&peaks(&manual, 1), settled));

    // The note ends, and the idle time of the stream starts there.
    assert_eq!(player.poll(0.5), Some(10.0));
    let faded = run(&manual, BUFFER);
    assert!(peak(&faded) > 0.0);
    assert_eq!(peak(&faded[2 * (BUFFER - 8)..]), 0.0);
    assert!(silent(&peaks(&manual, 3)));
    assert_eq!(player.state(0.5), State::Stopped);
    assert_eq!(player.poll(10.25), Some(0.25));
    assert!(manual.running());
    assert_eq!(player.poll(10.5), None);
    assert!(!manual.running());

    // The stream that stopped starts again with the instruments it has.
    player
        .audition(&PIANO, &[(0, Key::Pitch(69))], 20.0)
        .unwrap();
    assert!(near(&peaks(&manual, 1), settled));
    assert_eq!((manual.opened(), sines.loads()), (1, 1));
}

#[test]
fn a_second_audition_ends_the_first() {
    let (mut player, manual, heard) = tapped();
    // 16 parts take two units; part 15 is the first of the second.
    let many = vec![PartSound { program: 0 }; 16];
    let chord = [
        (0, Key::Pitch(60)),
        (15, Key::Pitch(62)),
        (0, Key::Drum(38)),
        // Another voice on the same pitch sounds once.
        (0, Key::Pitch(60)),
        // A part the score does not have is left out.
        (16, Key::Pitch(70)),
    ];
    player.audition(&many, &chord, 0.0).unwrap();
    assert_eq!(
        tap(&manual, &heard, 1),
        [
            (0, NOTE_ON, 0, 60),
            (0, NOTE_ON, 9, 38),
            (1, NOTE_ON, 0, 62)
        ]
    );

    player
        .audition(&many, &[(0, Key::Pitch(64))], 0.25)
        .unwrap();
    assert_eq!(
        tap(&manual, &heard, 1),
        [
            (0, NOTE_OFF, 0, 60),
            (0, NOTE_OFF, 9, 38),
            (0, NOTE_ON, 0, 64),
            (1, NOTE_OFF, 0, 62),
        ]
    );
    // The new notes end half a second after they began, not the old ones'.
    assert_eq!(player.poll(0.25), Some(0.5));
    assert_eq!(player.poll(0.5), Some(0.25));
    assert!(tap(&manual, &heard, 1).is_empty());
    assert_eq!(player.poll(0.75), Some(10.0));
    assert_eq!(tap(&manual, &heard, 1), [(0, NOTE_OFF, 0, 64)]);
    assert_eq!(player.poll(1.0), Some(9.75));
    assert!(tap(&manual, &heard, 3).is_empty());

    // The same key again ends before it begins.
    player.audition(&many, &[(0, Key::Pitch(60))], 2.0).unwrap();
    player
        .audition(&many, &[(0, Key::Pitch(60))], 2.25)
        .unwrap();
    assert_eq!(
        tap(&manual, &heard, 1),
        [
            (0, NOTE_ON, 0, 60),
            (0, NOTE_OFF, 0, 60),
            (0, NOTE_ON, 0, 60)
        ]
    );
}

#[test]
fn no_audition_while_playing() {
    let (mut player, manual, heard) = tapped();
    let piece = performance(vec![note(69, 100, 0, 2 * PPQ)], 2 * PPQ);
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 2);
    heard.take();

    // Nothing is sent, and the play goes on.
    player
        .audition(&PIANO, &[(0, Key::Pitch(40))], 0.1)
        .unwrap();
    assert!(tap(&manual, &heard, 2).is_empty());
    assert!(matches!(player.state(0.1), State::Playing { .. }));
    assert_eq!(player.poll(0.7), Some(0.1));

    // After the music has ended, or stopped, the notes sound again.
    run_many(&manual, 190);
    assert_eq!(player.state(1.0), State::Ended);
    heard.take();
    player
        .audition(&PIANO, &[(0, Key::Pitch(40))], 1.0)
        .unwrap();
    assert_eq!(tap(&manual, &heard, 1), [(0, NOTE_ON, 0, 40)]);
    assert_eq!(player.state(1.0), State::Ended);

    player.play(start(&piece, 0), 2.0).unwrap();
    player.stop();
    player
        .audition(&PIANO, &[(0, Key::Pitch(41))], 2.0)
        .unwrap();
    assert!(tap(&manual, &heard, 1).contains(&(0, NOTE_ON, 0, 41)));
}

#[test]
fn a_play_after_an_audition_ends_its_notes_and_keeps_its_own() {
    let (mut player, manual, heard) = tapped();
    let piece = performance(vec![note(69, 100, 0, 2 * PPQ)], 2 * PPQ);
    player
        .audition(&PIANO, &[(0, Key::Pitch(69))], 0.0)
        .unwrap();
    assert_eq!(tap(&manual, &heard, 1), [(0, NOTE_ON, 0, 69)]);

    // The first note of the music has the key of the audition, and is not cut
    // by the end of it.
    player.play(start(&piece, 0), 0.1).unwrap();
    assert_eq!(player.state(0.1), State::Playing { heard: 0 });
    assert_eq!(tap(&manual, &heard, 1), [(0, NOTE_OFF, 0, 69)]);
    assert_eq!(player.poll(0.1), Some(0.1));
    assert_eq!(tap(&manual, &heard, 1), [(0, NOTE_ON, 0, 69)]);
    assert!(matches!(player.state(0.1), State::Playing { .. }));
    // The note is not cut by anything until the music ends.
    assert!(tap(&manual, &heard, 90).is_empty());
    assert!(matches!(player.state(0.1), State::Playing { .. }));
    run_many(&manual, 100);
    assert_eq!(player.state(0.1), State::Ended);
    assert_eq!(tap(&manual, &heard, 3), [(0, NOTE_OFF, 0, 69)]);

    // Another play, with no audition before it, starts at once.
    player.play(start(&piece, 0), 3.0).unwrap();
    assert_eq!(tap(&manual, &heard, 1), [(0, NOTE_ON, 0, 69)]);
}

#[test]
fn an_audition_is_over_before_the_idle_stop() {
    let (mut player, manual, heard) = tapped();
    player
        .audition(&PIANO, &[(0, Key::Pitch(60))], 0.0)
        .unwrap();
    // A frame that comes late, after the idle time would have run out, ends
    // the notes first and keeps the stream until the callback that delivers
    // them.
    assert_eq!(player.poll(10.5), Some(10.0));
    assert!(manual.running());
    assert_eq!(
        tap(&manual, &heard, 1),
        [(0, NOTE_ON, 0, 60), (0, NOTE_OFF, 0, 60)]
    );
    assert_eq!(player.poll(20.25), Some(0.25));
    assert_eq!(player.poll(20.5), None);
    assert!(!manual.running());

    // A close takes the notes with the device.
    player
        .audition(&PIANO, &[(0, Key::Pitch(60))], 30.0)
        .unwrap();
    player.close();
    assert_eq!(manual.streams(), 0);
    assert_eq!(player.poll(30.1), None);
}

#[test]
fn audition_opens_again_for_other_sounds_or_another_device() {
    let (mut player, manual, sines) = rig();
    player
        .audition(&PIANO, &[(0, Key::Pitch(60))], 0.0)
        .unwrap();
    player
        .audition(&PIANO, &[(0, Key::Pitch(62))], 1.0)
        .unwrap();
    assert_eq!((manual.opened(), sines.loads()), (1, 1));

    let flute = [PartSound { program: 73 }];
    player
        .audition(&flute, &[(0, Key::Pitch(62))], 2.0)
        .unwrap();
    assert_eq!(
        (manual.opened(), manual.streams(), sines.loads()),
        (2, 1, 2)
    );

    manual.set_default_device(Some("headphones"));
    player
        .audition(&flute, &[(0, Key::Pitch(62))], 3.0)
        .unwrap();
    assert_eq!(
        (manual.opened(), manual.streams(), sines.loads()),
        (3, 1, 3)
    );
    assert!(peak(&run(&manual, BUFFER)) > 0.0);
}

#[test]
fn audition_failures_are_reported_once_and_not_retried_at_every_click() {
    let (mut player, manual, sines) = rig();
    let note = [(0, Key::Pitch(60))];
    manual.set_default_device(None);
    assert!(matches!(
        player.audition(&PIANO, &note, 0.0),
        Err(PlayError::NoDevice)
    ));

    // The device is back, but a click so soon does not look for it.
    manual.set_default_device(Some("manual"));
    player.audition(&PIANO, &note, 1.0).unwrap();
    player.audition(&PIANO, &note, 4.9).unwrap();
    assert_eq!((manual.opened(), sines.loads()), (0, 0));
    assert_eq!(player.poll(4.9), None);

    // A play does not wait for it, and works, and then so does a note.
    let piece = quarter();
    player.play(start(&piece, 0), 4.9).unwrap();
    assert!(peak(&run(&manual, BUFFER)) > 0.0);
    player.stop();
    run_many(&manual, 2);
    player.audition(&PIANO, &note, 4.95).unwrap();
    assert!(peak(&run(&manual, BUFFER)) > 0.0);

    // Later it tries again, and a stream that will not open fails again.
    player.close();
    manual.fail_open(true);
    assert!(matches!(
        player.audition(&PIANO, &note, 5.0),
        Err(PlayError::Device(_))
    ));
    manual.fail_open(false);
    player.audition(&PIANO, &note, 9.9).unwrap();
    assert_eq!(manual.streams(), 0);
    player.audition(&PIANO, &note, 10.0).unwrap();
    assert_eq!(manual.streams(), 1);
    assert!(peak(&run(&manual, BUFFER)) > 0.0);

    // A stream that will not start leaves nothing open.
    player.close();
    manual.fail_start(true);
    assert!(player.audition(&PIANO, &note, 20.0).is_err());
    assert_eq!(manual.streams(), 0);
}

/// `piece` of one note as long as it, with a sustain pedal down for each
/// `(start, end)` of part 0.
fn pedalled(length: Tick, pedals: &[(Tick, Tick)]) -> Performance {
    let mut piece = performance(vec![note(69, 100, 0, length)], length);
    piece.pedals = pedals
        .iter()
        .map(|&(start, end)| Pedal {
            part: 0,
            start,
            end,
        })
        .collect();
    piece
}

/// What the instruments were last told about each pedal: `true` for down.
fn last_pedals(log: &[(usize, u8, bool)]) -> Vec<((usize, u8), bool)> {
    let mut last: Vec<((usize, u8), bool)> = Vec::new();
    for &(unit, channel, down) in log {
        match last.iter_mut().find(|(key, _)| *key == (unit, channel)) {
            Some(found) => found.1 = down,
            None => last.push(((unit, channel), down)),
        }
    }
    last
}

const DOWN: bool = true;
const UP: bool = false;

#[test]
fn pedal_goes_down_and_up_with_the_music() {
    let (mut player, manual, ears) = tapped();
    let piece = pedalled(4 * PPQ, &[(PPQ, 2 * PPQ)]);
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 90);
    assert!(ears.take_pedals().is_empty());
    // The pedal goes down at the first quarter, which is 93.75 buffers in.
    run_many(&manual, 5);
    assert_eq!(ears.take_pedals(), [(0, 0, DOWN)]);
    run_many(&manual, 94);
    assert_eq!(ears.take_pedals(), [(0, 0, UP)]);
    run_many(&manual, 200);
    assert!(ears.take_pedals().is_empty());
}

#[test]
fn pedal_is_released_by_stop() {
    let (mut player, manual, ears) = tapped();
    let piece = pedalled(4 * PPQ, &[(0, 4 * PPQ)]);
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 3);
    assert_eq!(ears.take_pedals(), [(0, 0, DOWN)]);

    player.stop();
    run_many(&manual, 1);
    assert_eq!(ears.take_pedals(), [(0, 0, UP)]);
    // Nothing puts it down again, whether the music is played or a note is
    // sounded after it.
    run_many(&manual, 3);
    assert!(ears.take_pedals().is_empty());
    player
        .audition(&PIANO, &[(0, Key::Pitch(60))], 1.0)
        .unwrap();
    run_many(&manual, 2);
    assert!(ears.take_pedals().is_empty());
}

#[test]
fn pedal_is_released_at_the_end() {
    let (mut player, manual, ears) = tapped();
    // Down to the last sample of the music, where the engine stops and sends
    // nothing more.
    let piece = pedalled(PPQ, &[(0, PPQ)]);
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 94);
    assert_eq!(ears.take_pedals(), [(0, 0, DOWN)]);

    // The player lets it up when it sees that the music has ended.
    assert_eq!(player.state(0.0), State::Ended);
    run_many(&manual, 1);
    assert_eq!(ears.take_pedals(), [(0, 0, UP)]);
    // Seeing the end again does it no more.
    assert_eq!(player.state(0.0), State::Ended);
    run_many(&manual, 1);
    assert!(ears.take_pedals().is_empty());
}

#[test]
fn pedal_is_down_when_starting_inside_it() {
    let (mut player, manual, ears) = tapped();
    let piece = pedalled(4 * PPQ, &[(PPQ, 3 * PPQ)]);
    player.play(start(&piece, 2 * PPQ), 0.0).unwrap();
    run_many(&manual, 1);
    assert_eq!(ears.take_pedals(), [(0, 0, DOWN)]);
    // It comes up where the score says, a quarter later.
    run_many(&manual, 94);
    assert_eq!(ears.take_pedals(), [(0, 0, UP)]);
}

#[test]
fn pedal_is_not_down_when_starting_outside_it() {
    let (mut player, manual, ears) = tapped();
    let piece = pedalled(4 * PPQ, &[(PPQ, 2 * PPQ)]);
    // At its end the pedal is up, whether or not the event at that moment is
    // sent again; and a start at its beginning has it down.
    player.play(start(&piece, 2 * PPQ), 0.0).unwrap();
    run_many(&manual, 2);
    assert_eq!(last_pedals(&ears.take_pedals()), [((0, 0), UP)]);
    player.play(start(&piece, PPQ), 0.0).unwrap();
    run_many(&manual, 2);
    assert_eq!(last_pedals(&ears.take_pedals()), [((0, 0), DOWN)]);
    player.play(start(&piece, 3 * PPQ), 0.0).unwrap();
    run_many(&manual, 2);
    assert_eq!(last_pedals(&ears.take_pedals()), [((0, 0), UP)]);
}

#[test]
fn pedal_play_from_elsewhere_lets_the_old_pedal_up() {
    let (mut player, manual, ears) = tapped();
    let piece = pedalled(4 * PPQ, &[(0, PPQ)]);
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 3);
    assert_eq!(ears.take_pedals(), [(0, 0, DOWN)]);

    // While it plays, and to a place with no pedal.
    player.play(start(&piece, 2 * PPQ), 0.1).unwrap();
    run_many(&manual, 3);
    assert_eq!(ears.take_pedals(), [(0, 0, UP)]);

    // A piece without a pedal, started over the one that has it.
    player.play(start(&piece, 0), 0.2).unwrap();
    run_many(&manual, 3);
    assert_eq!(last_pedals(&ears.take_pedals()), [((0, 0), DOWN)]);
    let plain = pedalled(4 * PPQ, &[]);
    player.play(start(&plain, 0), 0.3).unwrap();
    run_many(&manual, 3);
    assert_eq!(ears.take_pedals(), [(0, 0, UP)]);
}

#[test]
fn pedal_is_up_after_a_play_that_is_over_at_once() {
    let (mut player, manual, ears) = tapped();
    let piece = pedalled(4 * PPQ, &[(0, 4 * PPQ)]);
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 3);
    ears.take_pedals();
    // From the end there is nothing to play, and what plays stops.
    player.play(start(&piece, 4 * PPQ), 0.1).unwrap();
    assert_eq!(player.state(0.1), State::Ended);
    run_many(&manual, 2);
    assert_eq!(last_pedals(&ears.take_pedals()), [((0, 0), UP)]);
}

#[test]
fn pedal_replace_keeps_a_pedal_the_music_still_has_and_lets_a_lost_one_up() {
    let (mut player, manual, ears) = tapped();
    let old = pedalled(8 * PPQ, &[(PPQ, 6 * PPQ)]);
    player.play(start(&old, 0), 0.0).unwrap();
    run_many(&manual, 200);
    let was = heard(&mut player);
    assert!(was > PPQ && was < 6 * PPQ, "{was}");
    heard_pedals(&ears, DOWN);

    // Another speed, and an edit elsewhere: the pedal stays down, and is not
    // let up on the way.
    let faster = Start {
        speed: 2.0,
        ..start(&old, was)
    };
    assert!(player.replace(faster, was, 0.0).unwrap());
    run_many(&manual, 2);
    assert_eq!(heard_pedals(&ears, DOWN), None);
    let longer = pedalled(9 * PPQ, &[(PPQ, 6 * PPQ)]);
    assert!(player.replace(start(&longer, was), was, 0.0).unwrap());
    run_many(&manual, 2);
    assert_eq!(heard_pedals(&ears, DOWN), None);

    // The edit took the pedal away: the music has none where it is.
    let none = pedalled(9 * PPQ, &[]);
    assert!(player.replace(start(&none, was), was, 0.0).unwrap());
    run_many(&manual, 2);
    assert_eq!(heard_pedals(&ears, UP), None);
    // It stays up through where the pedal had been put down.
    run_many(&manual, 300);
    assert!(ears.take_pedals().is_empty());
}

/// The state of the pedal of unit 0 channel 0 since the last call, and `None`
/// if it was never anything else than `expected` (so it did not flutter).
fn heard_pedals(ears: &Notes, expected: bool) -> Option<Vec<(usize, u8, bool)>> {
    let log = ears.take_pedals();
    let last = last_pedals(&log);
    assert!(
        last.iter().all(|&(_, down)| down == expected),
        "{log:?} is not all {expected}"
    );
    log.iter()
        .any(|&(_, _, down)| down != expected)
        .then_some(log)
}

#[test]
fn pedal_replace_with_the_part_left_out_lets_it_up() {
    let (mut player, manual, ears) = tapped();
    let piece = pedalled(8 * PPQ, &[(0, 8 * PPQ)]);
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 200);
    let was = heard(&mut player);
    assert_eq!(heard_pedals(&ears, DOWN), None);

    let silent = |_: usize, _: usize| false;
    let filtered = Start {
        audible: &silent,
        ..start(&piece, was)
    };
    assert!(player.replace(filtered, was, 0.0).unwrap());
    run_many(&manual, 2);
    assert_eq!(heard_pedals(&ears, UP), None);
}

#[test]
fn pedal_replace_that_moves_is_down_where_it_lands() {
    let (mut player, manual, ears) = tapped();
    let piece = pedalled(8 * PPQ, &[(PPQ, 3 * PPQ), (5 * PPQ, 7 * PPQ)]);
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 200);
    let was = heard(&mut player);
    assert_eq!(last_pedals(&ears.take_pedals()), [((0, 0), DOWN)]);

    // Into the gap between the two, and into the second.
    assert!(player.replace(start(&piece, 4 * PPQ), was, 0.0).unwrap());
    run_many(&manual, 2);
    assert_eq!(last_pedals(&ears.take_pedals()), [((0, 0), UP)]);
    let at = heard(&mut player);
    assert!(player.replace(start(&piece, 6 * PPQ), at, 0.0).unwrap());
    run_many(&manual, 2);
    assert_eq!(last_pedals(&ears.take_pedals()), [((0, 0), DOWN)]);
    // Out of the pedal altogether, to the end.
    let at = heard(&mut player);
    assert!(
        player
            .replace(start(&piece, 7 * PPQ + PPQ / 2), at, 0.0)
            .unwrap()
    );
    run_many(&manual, 2);
    assert_eq!(last_pedals(&ears.take_pedals()), [((0, 0), UP)]);
}

#[test]
fn pedal_does_not_outlast_an_idle_stop_or_a_close() {
    let (mut player, manual, ears) = tapped();
    let piece = pedalled(2 * PPQ, &[(0, 2 * PPQ)]);
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 3);
    player.stop();
    run_many(&manual, 2);
    assert_eq!(last_pedals(&ears.take_pedals()), [((0, 0), UP)]);
    // The stream idles out, and plays again with the same instrument: no
    // pedal is down, and a note is not held.
    assert_eq!(player.poll(0.0), Some(10.0));
    assert_eq!(player.poll(10.5), None);
    assert!(!manual.running());
    let plain = pedalled(2 * PPQ, &[]);
    player.play(start(&plain, 0), 11.0).unwrap();
    run_many(&manual, 3);
    assert!(ears.take_pedals().is_empty());

    // Closed while the pedal is down: the instrument goes with it, and the
    // next one has none down.
    player.play(start(&piece, 0), 12.0).unwrap();
    run_many(&manual, 3);
    assert_eq!(ears.take_pedals(), [(0, 0, DOWN)]);
    player.close();
    assert_eq!(manual.streams(), 0);
    player.play(start(&plain, 0), 13.0).unwrap();
    run_many(&manual, 3);
    assert!(ears.take_pedals().is_empty());
}

#[test]
fn pedal_of_each_part_goes_to_its_unit_and_channel() {
    let (mut player, manual, ears) = tapped();
    // Sixteen parts take two units. Part 2 plays drums only, which have no
    // pedal of their own; part 15 is the first of the second unit.
    let sounds = vec![PartSound { program: 0 }; 16];
    let mut piece = performance(
        vec![
            note(60, 80, 0, 2 * PPQ),
            PlayedNote {
                part: 1,
                ..note(60, 80, 0, 2 * PPQ)
            },
            PlayedNote {
                part: 2,
                key: Key::Drum(38),
                ..note(60, 80, 0, 2 * PPQ)
            },
            PlayedNote {
                part: 15,
                ..note(60, 80, 0, 2 * PPQ)
            },
        ],
        2 * PPQ,
    );
    piece.pedals = [0, 1, 2, 15]
        .into_iter()
        .map(|part| Pedal {
            part,
            start: 0,
            end: PPQ,
        })
        .collect();
    player.play(more_start(&piece, &sounds), 0.0).unwrap();
    run_many(&manual, 3);
    let mut log = ears.take_pedals();
    log.sort_unstable();
    assert_eq!(log, [(0, 0, DOWN), (0, 1, DOWN), (1, 0, DOWN)]);
    player.stop();
    run_many(&manual, 2);
    let mut log = ears.take_pedals();
    log.sort_unstable();
    assert_eq!(log, [(0, 0, UP), (0, 1, UP), (1, 0, UP)]);
}

#[test]
fn pedal_is_let_up_before_it_goes_down_where_the_music_moves_inside_it() {
    let (mut player, manual, ears) = tapped();
    let piece = pedalled(8 * PPQ, &[(0, 8 * PPQ)]);
    player.play(start(&piece, 0), 0.0).unwrap();
    run_many(&manual, 3);
    assert_eq!(ears.take_pedals(), [(0, 0, DOWN)]);

    // Played again from inside it, while it plays: the notes that were held by
    // the pedal are not carried to the new place.
    player.play(start(&piece, 2 * PPQ), 0.1).unwrap();
    run_many(&manual, 3);
    assert_eq!(ears.take_pedals(), [(0, 0, UP), (0, 0, DOWN)]);

    // Played again from the very place the pedal goes down at: the engine sends
    // that, and the pedal still ends down.
    player.play(start(&piece, 0), 0.2).unwrap();
    run_many(&manual, 3);
    let log = ears.take_pedals();
    assert!(log.contains(&(0, 0, UP)), "{log:?}");
    assert_eq!(log.last(), Some(&(0, 0, DOWN)));

    // The same when an edit moves the music.
    run_many(&manual, 100);
    let was = heard(&mut player);
    ears.take_pedals();
    assert!(player.replace(start(&piece, was + PPQ), was, 0.3).unwrap());
    run_many(&manual, 3);
    assert_eq!(ears.take_pedals(), [(0, 0, UP), (0, 0, DOWN)]);
}
