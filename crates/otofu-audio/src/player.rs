use std::sync::mpsc::{Receiver, Sender, channel};

use nod_audio_io::{
    AudioBackend, AudioCallback, DeviceId, DeviceInfo, OutputStream, ProcessData, StreamInfo,
    StreamRequest,
};
use nod_engine::{
    Command, EngineConfig, EngineController, EngineProcessor, GAIN_RAMP_SECONDS, GraphBuilder, Mix,
    Node, NodeKey, TempoMap, engine,
};
use nod_plugin::PluginInstance;
use otofu_playback::{PartSound, Performance, Tick};

use crate::sequence::{PARTS_PER_UNIT, sequence, tempo_map};

/// Linear gain of the main output. Leaves room for a tutti at the written
/// dynamics.
const MAIN_GAIN: f32 = 0.5;
/// Seconds without playback after which the stream stops.
const IDLE_SECONDS: f64 = 10.0;
/// Seconds without a new callback after which playing counts as lost.
const LOST_SECONDS: f64 = 1.0;
/// How often `poll` wants a call while playing, to notice the end.
const PLAYING_POLL_SECONDS: f64 = 0.1;

/// Where sound goes and what makes it. `main` attaches the system's; tests
/// attach a stream they run by hand, with sine tones.
pub struct Output {
    pub backend: Box<dyn AudioBackend>,
    pub instruments: Box<dyn Instruments>,
}

pub trait Instruments {
    /// The instrument for one unit's parts, ready to play. A part takes the
    /// MIDI channel that `place` gives it, with the program of its sound.
    fn load(&mut self, parts: &[PartSound], config: &EngineConfig) -> Result<Loaded, PlayError>;
}

pub struct Loaded {
    pub node: Box<dyn Node>,
    /// The main-thread half, dropped after the engine.
    pub instance: Option<Box<dyn PluginInstance>>,
}

#[derive(Debug, thiserror::Error)]
pub enum PlayError {
    #[error("there is no audio output device")]
    NoDevice,
    #[error("audio device: {0}")]
    Device(#[from] nod_audio_io::Error),
    #[error("could not load the instrument: {0}")]
    Instrument(String),
    #[error("the audio device does not take commands")]
    Stalled,
}

pub struct Start<'a> {
    pub performance: &'a Performance,
    /// One per part of the score.
    pub sounds: &'a [PartSound],
    /// Whether the staff `(part, staff)` is heard.
    pub audible: &'a dyn Fn(usize, usize) -> bool,
    pub from: Tick,
    /// A finite number above 0; 1.0 is the written tempo.
    pub speed: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Stopped,
    /// `heard` is the tick at the listener's ear, which trails the engine by
    /// the device's latency.
    Playing {
        heard: Tick,
    },
    /// The performance reached its end, or there was nothing to play.
    Ended,
    /// The device stopped calling for sound.
    Lost,
}

/// Plays a performance through nod's engine.
///
/// `now` is the caller's clock in seconds, so that tests step it. The player
/// only reads it, and expects it not to run backwards.
pub struct Player {
    open: Option<Open>,
    mode: Mode,
    /// When the stream was first seen idle.
    idle_since: Option<f64>,
    output: Output,
}

enum Mode {
    Stopped,
    Playing(Run),
    Ended,
    Lost,
}

struct Run {
    from: Tick,
    length: Tick,
    /// The engine's own tempo map moves with the sequence; this one turns its
    /// position back into ticks.
    tempo: TempoMap,
    /// The number of the last command of Play. The snapshot is old until the
    /// engine has applied it.
    mark: u64,
    watch: Watch,
}

struct Watch {
    at: f64,
    callbacks: u64,
}

/// An open device with its engine. Fields drop in order: the stream first, so
/// that no callback runs; then the engine; then the instruments' main-thread
/// halves, which the engine's nodes depend on.
struct Open {
    stream: Box<dyn OutputStream>,
    /// Gives the engine back when the stream drops its callback.
    returned: Option<Receiver<EngineProcessor>>,
    /// The engine while no stream runs it.
    parked: Option<EngineProcessor>,
    controller: EngineController,
    /// Nodes loaded and not yet in the graph.
    units: Vec<Box<dyn Node>>,
    instances: Vec<Box<dyn PluginInstance>>,
    device: DeviceId,
    sounds: Vec<PartSound>,
    info: StreamInfo,
    running: bool,
}

/// Runs the engine and hands it back when the stream drops it. Dropping
/// happens on the thread that stops the stream, never on the audio thread.
struct Callback {
    processor: Option<EngineProcessor>,
    returned: Sender<EngineProcessor>,
    channels: usize,
}

impl AudioCallback for Callback {
    fn process(&mut self, data: ProcessData<'_>) {
        let Some(processor) = self.processor.as_mut() else {
            data.output.fill(0.0);
            return;
        };
        // The engine would panic on a buffer it was not made for, and a panic
        // on the audio thread aborts the program.
        if data.channels != self.channels || data.output.len() < data.frames * data.channels {
            data.output.fill(0.0);
            return;
        }
        processor.process(data);
    }
}

impl Drop for Callback {
    fn drop(&mut self) {
        if let Some(processor) = self.processor.take() {
            // The receiver is gone when the player closed meanwhile; the engine
            // then drops here, on the stopping thread.
            let _ = self.returned.send(processor);
        }
    }
}

impl Open {
    /// Opens the device with its current settings and loads the instruments.
    /// On failure whatever was made drops in the order of the fields.
    fn new(
        output: &mut Output,
        device: DeviceInfo,
        sounds: &[PartSound],
    ) -> Result<Self, PlayError> {
        let stream = output
            .backend
            .open_output(&device.id, &StreamRequest::default())?;
        let info = stream.info().clone();
        let config = EngineConfig::from(&info);
        let (controller, processor) = engine(config);
        let mut open = Self {
            stream,
            returned: None,
            parked: Some(processor),
            controller,
            units: Vec::new(),
            instances: Vec::new(),
            device: device.id,
            sounds: sounds.to_vec(),
            info,
            running: false,
        };

        for parts in sounds.chunks(PARTS_PER_UNIT) {
            let loaded = output.instruments.load(parts, &config)?;
            open.units.push(loaded.node);
            open.instances.extend(loaded.instance);
        }
        let mut graph = GraphBuilder::new();
        let ids: Vec<_> = open
            .units
            .drain(..)
            .enumerate()
            .map(|(unit, node)| graph.add_keyed(NodeKey(unit as u64), node, &[]))
            .collect();
        let mix = graph.add(Mix, &ids);
        open.controller
            .set_graph(graph.compile(mix, config.channels, config.max_frames))
            .map_err(|_| PlayError::Stalled)?;
        open.send(Command::SetMainGain(MAIN_GAIN))?;

        // The main gain ramps from 1.0, which would let the first notes
        // through too loud. Render the ramp before any sound is asked for.
        if let Some(mut processor) = open.parked.take() {
            let frames = config.max_frames.max(1);
            let ramp = (GAIN_RAMP_SECONDS * config.sample_rate as f32).ceil() as usize;
            let mut silence = vec![0.0; frames * config.channels];
            for _ in 0..ramp.div_ceil(frames) + 1 {
                processor.process(ProcessData::new(&mut silence, frames, config.channels));
            }
            open.parked = Some(processor);
        }
        Ok(open)
    }

    fn send(&mut self, command: Command) -> Result<(), PlayError> {
        self.controller
            .send(command)
            .map_err(|_| PlayError::Stalled)
    }

    fn start(&mut self) -> Result<(), PlayError> {
        if self.running {
            return Ok(());
        }
        let Some(processor) = self.parked.take() else {
            return Err(PlayError::Stalled);
        };
        let (returned, receiver) = channel();
        self.returned = Some(receiver);
        // A failed start drops the callback, which sends the engine back.
        self.stream.start(Box::new(Callback {
            processor: Some(processor),
            returned,
            channels: self.info.channels,
        }))?;
        self.running = true;
        Ok(())
    }

    /// Stops the stream and takes the engine back. False when the engine did
    /// not come back, so that it cannot run again.
    fn halt(&mut self) -> bool {
        self.running = false;
        let stopped = self.stream.stop().is_ok();
        self.parked = self
            .returned
            .take()
            .and_then(|receiver| receiver.try_recv().ok());
        self.controller.collect_garbage();
        stopped && self.parked.is_some()
    }

    /// Starts `sequence` at `from`. Returns the number of the last command.
    fn launch(
        &mut self,
        sequence: nod_engine::Sequence,
        from: Tick,
        length: Tick,
    ) -> Result<u64, PlayError> {
        // A callback can fall between two of these commands. Were it still
        // playing, it would play the new sequence at the old position.
        self.send(Command::SetPlaying(false))?;
        // The engine ignores `Locate` before its first sequence, and converts
        // `StopAt` under the tempo map it has by then.
        self.controller
            .set_sequence(sequence)
            .map_err(|_| PlayError::Stalled)?;
        self.send(Command::Locate(from))?;
        self.send(Command::StopAt(Some(length)))?;
        self.send(Command::SetPlaying(true))?;
        Ok(self.controller.commands_sent())
    }
}

impl Player {
    /// Opens nothing; the device opens at the first `play`.
    pub fn new(output: Output) -> Self {
        Self {
            open: None,
            mode: Mode::Stopped,
            idle_since: None,
            output,
        }
    }

    /// Plays from `start.from`, also while something plays. Opens the device
    /// if it is not open, or if the default device or the sounds changed.
    pub fn play(&mut self, start: Start, now: f64) -> Result<(), PlayError> {
        let result = self.begin(&start, now);
        if result.is_err() {
            self.mode = Mode::Stopped;
        }
        result
    }

    fn begin(&mut self, start: &Start, now: f64) -> Result<(), PlayError> {
        let performance = start.performance;
        // The engine stops only when it reaches the end, so a start at the end
        // would play on in silence.
        if start.from >= performance.length {
            self.finish();
            return Ok(());
        }
        if matches!(self.mode, Mode::Lost) {
            self.open = None;
        }

        let device = match self.output.backend.default_output_device() {
            Ok(Some(device)) => device,
            Ok(None) => {
                self.open = None;
                return Err(PlayError::NoDevice);
            }
            Err(error) => {
                self.open = None;
                return Err(error.into());
            }
        };
        self.open
            .take_if(|open| open.device != device.id || open.sounds != start.sounds);
        let open = match &mut self.open {
            Some(open) => open,
            None => self
                .open
                .insert(Open::new(&mut self.output, device, start.sounds)?),
        };

        let rate = open.info.sample_rate;
        let tempo = tempo_map(performance, start.speed, rate);
        // Two ticks can round to one sample at a fast tempo.
        if tempo.sample_at(start.from as f64) >= tempo.sample_at(performance.length as f64) {
            self.finish();
            return Ok(());
        }
        if let Err(error) = open.start() {
            self.open = None;
            return Err(error);
        }
        let sequence = sequence(performance, start.audible, start.speed, rate);
        let mark = match open.launch(sequence, start.from, performance.length) {
            Ok(mark) => mark,
            Err(error) => {
                self.open = None;
                return Err(error);
            }
        };
        let callbacks = open.controller.snapshot().callbacks;
        self.mode = Mode::Playing(Run {
            from: start.from,
            length: performance.length,
            tempo,
            mark,
            watch: Watch { at: now, callbacks },
        });
        self.idle_since = None;
        Ok(())
    }

    /// Stops what sounds and reports the end.
    fn finish(&mut self) {
        self.stop();
        self.mode = Mode::Ended;
    }

    /// Stops playing. The notes fade in the next callback, and the stream
    /// stays open for a while so that the next `play` starts at once.
    pub fn stop(&mut self) {
        match std::mem::replace(&mut self.mode, Mode::Stopped) {
            Mode::Playing(_) => {
                if let Some(open) = &mut self.open {
                    // A full queue means that the stream is stuck, which
                    // `state` reports as lost while playing and the next
                    // `play` reopens.
                    let _ = open.send(Command::SetPlaying(false));
                }
            }
            // The device is gone or silent; the next `play` opens the default.
            Mode::Lost => self.open = None,
            Mode::Stopped | Mode::Ended => {}
        }
    }

    pub fn state(&mut self, now: f64) -> State {
        let Mode::Playing(run) = &mut self.mode else {
            return match self.mode {
                Mode::Ended => State::Ended,
                Mode::Lost => State::Lost,
                _ => State::Stopped,
            };
        };
        let Some(open) = &mut self.open else {
            self.mode = Mode::Lost;
            return State::Lost;
        };
        let snapshot = open.controller.snapshot();
        // Until the engine has applied Play's commands, the snapshot is from
        // before them: neither its position nor its playing flag is ours.
        let applied = snapshot.commands_applied >= run.mark;
        if applied && !snapshot.playing {
            self.mode = Mode::Ended;
            return State::Ended;
        }
        if now - run.watch.at >= LOST_SECONDS {
            if snapshot.callbacks == run.watch.callbacks {
                self.mode = Mode::Lost;
                return State::Lost;
            }
            run.watch = Watch {
                at: now,
                callbacks: snapshot.callbacks,
            };
        }
        if !applied {
            return State::Playing { heard: run.from };
        }
        // The position is the end of the last buffer, which the listener hears
        // a buffer and the device's latency later.
        let latency =
            u64::from(open.info.buffer_frames) + u64::from(open.info.output_latency_frames);
        let heard = run
            .tempo
            .tick_at(snapshot.position_sample.saturating_sub(latency))
            .round() as Tick;
        State::Playing {
            heard: heard.clamp(run.from, run.length),
        }
    }

    /// Called every frame: frees replaced objects and stops an idle stream.
    /// Answers in how many seconds it next needs a call; `None` when it needs
    /// none, so that an idle app does not repaint.
    pub fn poll(&mut self, now: f64) -> Option<f64> {
        if matches!(self.mode, Mode::Playing(_)) {
            self.state(now);
        }
        let open = self.open.as_mut()?;
        open.controller.collect_garbage();
        if matches!(self.mode, Mode::Playing(_)) {
            self.idle_since = None;
            return Some(PLAYING_POLL_SECONDS);
        }
        if !open.running {
            return None;
        }
        let since = *self.idle_since.get_or_insert(now);
        let left = since + IDLE_SECONDS - now;
        if left > 0.0 {
            return Some(left);
        }
        self.idle_since = None;
        if !open.halt() {
            self.open = None;
        }
        None
    }

    /// Stops and closes the device.
    pub fn close(&mut self) {
        self.open = None;
        self.mode = Mode::Stopped;
        self.idle_since = None;
    }
}
