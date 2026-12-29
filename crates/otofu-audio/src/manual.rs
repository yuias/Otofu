//! A backend whose callback the test runs itself, and a sine instrument, so
//! that a player can be driven without a device or a clock.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use nod_audio_io::{
    AudioBackend, AudioCallback, DeviceId, DeviceInfo, Error, OutputStream, ProcessData,
    StreamInfo, StreamRequest,
};
use nod_engine::{Block, BlockMut, EngineConfig, EventKind, Node, ProcessContext, SineSynth};
use otofu_playback::PartSound;

use crate::{Instruments, Loaded, Output, PlayError};

const CHANNELS: usize = 2;
const RATE: u32 = 48_000;
const BUFFER_FRAMES: u32 = 256;

struct Shared {
    /// The default device; none when `None`.
    device: Option<DeviceInfo>,
    output_latency_frames: u32,
    fail_open: bool,
    fail_start: bool,
    callback: Option<Box<dyn AudioCallback>>,
    /// Streams that exist, started or not.
    streams: usize,
    opened: usize,
}

/// The backend. Clones share one state, so a test keeps a handle after it gave
/// the backend to the player.
#[derive(Clone)]
pub struct Manual {
    shared: Arc<Mutex<Shared>>,
}

impl Default for Manual {
    fn default() -> Self {
        Self::new()
    }
}

fn device(id: &str) -> DeviceInfo {
    DeviceInfo {
        id: DeviceId(id.to_string()),
        name: id.to_string(),
        output_channels: CHANNELS,
        input_channels: 0,
        sample_rates: vec![RATE],
        current_sample_rate: RATE,
        buffer_frame_range: (BUFFER_FRAMES, BUFFER_FRAMES),
        current_buffer_frames: BUFFER_FRAMES,
    }
}

impl Manual {
    /// One default device, "manual", at 48 kHz with buffers of 256 frames and
    /// no latency.
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Mutex::new(Shared {
                device: Some(device("manual")),
                output_latency_frames: 0,
                fail_open: false,
                fail_start: false,
                callback: None,
                streams: 0,
                opened: 0,
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The default device from now on: one with this id, or none.
    pub fn set_default_device(&self, id: Option<&str>) {
        self.lock().device = id.map(device);
    }

    /// The latency that streams opened from now on report.
    pub fn set_output_latency(&self, frames: u32) {
        self.lock().output_latency_frames = frames;
    }

    pub fn fail_open(&self, fail: bool) {
        self.lock().fail_open = fail;
    }

    pub fn fail_start(&self, fail: bool) {
        self.lock().fail_start = fail;
    }

    /// Streams opened so far.
    pub fn opened(&self) -> usize {
        self.lock().opened
    }

    /// Streams that exist now.
    pub fn streams(&self) -> usize {
        self.lock().streams
    }

    /// A stream is started: callbacks can be run.
    pub fn running(&self) -> bool {
        self.lock().callback.is_some()
    }

    /// Runs one callback of `frames` frames in `output`, which holds
    /// `frames * channels` samples. Allocates nothing. False without a started
    /// stream.
    pub fn run_into(&self, output: &mut [f32], frames: usize, channels: usize) -> bool {
        let mut shared = self.lock();
        let Some(callback) = shared.callback.as_mut() else {
            return false;
        };
        callback.process(ProcessData::new(output, frames, channels));
        true
    }
}

impl AudioBackend for Manual {
    fn name(&self) -> &'static str {
        "manual"
    }

    fn output_devices(&self) -> Result<Vec<DeviceInfo>, Error> {
        Ok(self.lock().device.iter().cloned().collect())
    }

    fn default_output_device(&self) -> Result<Option<DeviceInfo>, Error> {
        Ok(self.lock().device.clone())
    }

    fn open_output(
        &self,
        id: &DeviceId,
        _request: &StreamRequest,
    ) -> Result<Box<dyn OutputStream>, Error> {
        let mut shared = self.lock();
        if shared.fail_open || shared.device.as_ref().is_none_or(|device| device.id != *id) {
            return Err(Error::DeviceNotFound(id.clone()));
        }
        shared.streams += 1;
        shared.opened += 1;
        Ok(Box::new(Stream {
            shared: Arc::clone(&self.shared),
            info: StreamInfo {
                sample_rate: RATE,
                buffer_frames: BUFFER_FRAMES,
                max_frames: BUFFER_FRAMES as usize,
                channels: CHANNELS,
                output_latency_frames: shared.output_latency_frames,
                input_channels: 0,
                input_latency_frames: 0,
            },
        }))
    }
}

struct Stream {
    shared: Arc<Mutex<Shared>>,
    info: StreamInfo,
}

impl Stream {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl OutputStream for Stream {
    fn info(&self) -> &StreamInfo {
        &self.info
    }

    fn start(&mut self, callback: Box<dyn AudioCallback>) -> Result<(), Error> {
        let mut shared = self.lock();
        if shared.fail_start {
            return Err(Error::Backend {
                op: "start",
                code: -1,
            });
        }
        if shared.callback.is_some() {
            return Err(Error::InvalidState("a stream is already started"));
        }
        shared.callback = Some(callback);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), Error> {
        // Dropped here, on the caller's thread and without the lock, as the
        // trait promises.
        let callback = self.lock().callback.take();
        drop(callback);
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.stop();
        self.lock().streams -= 1;
    }
}

/// A sine synth for every unit; counts how often it was asked to load.
#[derive(Clone, Default)]
pub struct Sines {
    loads: Arc<AtomicUsize>,
}

impl Sines {
    pub fn loads(&self) -> usize {
        self.loads.load(Ordering::Relaxed)
    }
}

impl Instruments for Sines {
    fn load(&mut self, _seats: &[PartSound], _config: &EngineConfig) -> Result<Loaded, PlayError> {
        self.loads.fetch_add(1, Ordering::Relaxed);
        Ok(Loaded {
            node: Box::new(SineSynth::new()),
            instance: None,
        })
    }
}

type Seen = Arc<Mutex<Vec<(usize, bool, u8, u8)>>>;
type Pedals = Arc<Mutex<Vec<(usize, u8, bool)>>>;
type Levels = Arc<Mutex<Vec<(usize, u8, u8)>>>;
type Starts = Arc<Mutex<Vec<(usize, u8, u8, u8)>>>;

/// The controller of the sustain pedal.
const SUSTAIN: u8 = 64;
/// The controller of a channel's volume.
const VOLUME: u8 = 7;

/// A sine synth for every unit that also notes the note events it is given, as
/// (unit, on, channel, key) in the order they came, so that a test can tell
/// what was played and when it was ended. The sustain pedal, the volumes and
/// the velocities of the notes are noted apart.
#[derive(Clone)]
pub struct Notes {
    seen: Seen,
    pedals: Pedals,
    volumes: Levels,
    starts: Starts,
    loads: Arc<AtomicUsize>,
    /// The sounds each load was asked for, in order.
    sounds: Arc<Mutex<Vec<Vec<PartSound>>>>,
}

/// A list with room for what a test gives it, locked once: the audio thread
/// may not allocate, and a mutex does so on some systems when first locked.
fn warmed<T>() -> Arc<Mutex<Vec<T>>> {
    let list = Arc::new(Mutex::new(Vec::with_capacity(4096)));
    drop(
        list.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    list
}

impl Default for Notes {
    fn default() -> Self {
        Self::new()
    }
}

impl Notes {
    pub fn new() -> Self {
        // Room is made now: the audio thread may not allocate. For the same
        // reason the mutex is locked once, which makes it on some systems.
        let seen = Arc::new(Mutex::new(Vec::with_capacity(4096)));
        drop(
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let pedals = Arc::new(Mutex::new(Vec::with_capacity(4096)));
        drop(
            pedals
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        Self {
            seen,
            pedals,
            volumes: warmed(),
            starts: warmed(),
            loads: Arc::default(),
            sounds: Arc::default(),
        }
    }

    /// The programs of the seats of each instrument loaded so far, in the
    /// order they were loaded.
    pub fn programs(&self) -> Vec<Vec<u8>> {
        self.loaded(|sound| sound.program)
    }

    /// Which seats of each instrument loaded so far are tuned a quarter tone
    /// up.
    pub fn raised(&self) -> Vec<Vec<bool>> {
        self.loaded(|sound| sound.raised)
    }

    fn loaded<T>(&self, of: impl Fn(&PartSound) -> T) -> Vec<Vec<T>> {
        self.sounds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .map(|seats| seats.iter().map(&of).collect())
            .collect()
    }

    /// The volume events since the last call, as (unit, channel, controller
    /// 7 of 127) in the order they came.
    pub fn take_volumes(&self) -> Vec<(usize, u8, u8)> {
        let mut volumes = self
            .volumes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        volumes.drain(..).collect()
    }

    /// The notes that began since the last call, as (unit, channel, key,
    /// velocity of 127) in the order they came.
    pub fn take_starts(&self) -> Vec<(usize, u8, u8, u8)> {
        let mut starts = self
            .starts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        starts.drain(..).collect()
    }

    /// The pedal events since the last call, as (unit, channel, down) in the
    /// order they came.
    pub fn take_pedals(&self) -> Vec<(usize, u8, bool)> {
        let mut pedals = self
            .pedals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pedals.drain(..).collect()
    }

    /// The note events since the last call.
    pub fn take(&self) -> Vec<(usize, bool, u8, u8)> {
        let mut seen = self
            .seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Drained in place, which keeps the room.
        seen.drain(..).collect()
    }
}

struct Noting {
    unit: usize,
    seen: Seen,
    pedals: Pedals,
    volumes: Levels,
    starts: Starts,
    sine: SineSynth,
}

impl Node for Noting {
    fn process(&mut self, ctx: &ProcessContext, input: &Block<'_>, output: &mut BlockMut<'_>) {
        {
            let mut seen = self
                .seen
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut pedals = self
                .pedals
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut volumes = self
                .volumes
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut starts = self
                .starts
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for event in ctx.events {
                match event.kind {
                    EventKind::NoteOn {
                        channel,
                        key,
                        velocity,
                    } => {
                        seen.push((self.unit, true, channel, key));
                        starts.push((self.unit, channel, key, (velocity >> 9) as u8));
                    }
                    EventKind::Controller {
                        channel,
                        index: VOLUME,
                        value,
                    } => volumes.push((self.unit, channel, (value >> 25) as u8)),
                    EventKind::NoteOff { channel, key, .. } => {
                        seen.push((self.unit, false, channel, key));
                    }
                    EventKind::Controller {
                        channel,
                        index: SUSTAIN,
                        value,
                    } => pedals.push((self.unit, channel, value >= 1 << 31)),
                    _ => {}
                }
            }
        }
        self.sine.process(ctx, input, output);
    }
}

impl Instruments for Notes {
    fn load(&mut self, seats: &[PartSound], _config: &EngineConfig) -> Result<Loaded, PlayError> {
        self.sounds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(seats.to_vec());
        let unit = self.loads.fetch_add(1, Ordering::Relaxed);
        Ok(Loaded {
            node: Box::new(Noting {
                unit,
                seen: Arc::clone(&self.seen),
                pedals: Arc::clone(&self.pedals),
                volumes: Arc::clone(&self.volumes),
                starts: Arc::clone(&self.starts),
                sine: SineSynth::new(),
            }),
            instance: None,
        })
    }
}

/// Like [`output`], with sine tones that note what they are asked to play.
pub fn noting_output() -> (Output, Manual, Notes) {
    let manual = Manual::new();
    let notes = Notes::new();
    let output = Output {
        backend: Box::new(manual.clone()),
        instruments: Box::new(notes.clone()),
    };
    (output, manual, notes)
}

/// An output of the manual backend and sine tones, with the handles to drive
/// and watch them.
pub fn output() -> (Output, Manual, Sines) {
    let manual = Manual::new();
    let sines = Sines::default();
    let output = Output {
        backend: Box::new(manual.clone()),
        instruments: Box::new(sines.clone()),
    };
    (output, manual, sines)
}
