use std::collections::{BTreeSet, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};

use nod_audio_io::{
    AudioBackend, AudioCallback, DeviceId, DeviceInfo, OutputStream, ProcessData, StreamInfo,
    StreamRequest,
};
use nod_engine::{
    Command, EngineConfig, EngineController, EngineProcessor, EventKind, GAIN_RAMP_SECONDS,
    GraphBuilder, Mix, Node, NodeKey, Sequence, TempoMap, engine, scale_up,
};
use nod_plugin::PluginInstance;
use otofu_playback::{Key, PartSound, Performance, Tick};

use crate::sequence::{Held, SEATS_PER_UNIT, SUSTAIN, VOLUME, compile, place, tempo_map};

/// Linear gain of the main output. Leaves room for a tutti at the written
/// dynamics: thirty parts in a fortissimo chord clip at 0.5.
const MAIN_GAIN: f32 = 0.4;
/// Seconds without playback after which the stream stops.
const IDLE_SECONDS: f64 = 10.0;
/// Seconds without a new callback after which playing counts as lost.
const LOST_SECONDS: f64 = 1.0;
/// How often `poll` wants a call while playing, to notice the end.
const PLAYING_POLL_SECONDS: f64 = 0.1;
/// How long a note of `audition` sounds.
const AUDITION_SECONDS: f64 = 0.5;
/// Seconds after a failed `audition` before the next one tries the device
/// again, so that a click on a note does not wait for a device that is not
/// there each time.
const AUDITION_RETRY_SECONDS: f64 = 5.0;
/// How far ahead of where a replaced performance finds the engine its pedals
/// are set. The engine moves on while the commands are on their way and does
/// not send an event it has passed again, so a pedal that comes up just after
/// the position that was read would be left down; a little early is better.
const PEDAL_LOOKAHEAD_SECONDS: f64 = 0.1;
/// The loudness of an audition, as the written default of a note in `perform`.
const AUDITION_VELOCITY: u8 = 80;
/// Controller 7 of an instrument that was not told: the level of 0 dB.
const DEFAULT_VOLUME: u8 = 100;
/// Slots of the engine's command queue that volume changes leave free, for the
/// commands of `play` and `replace`: six, and two for each pedal channel.
const COMMAND_RESERVE: usize = 128;
/// Seconds after which `poll` wants to send the volumes that did not fit.
const VOLUME_RETRY_SECONDS: f64 = 0.05;

/// Where sound goes and what makes it. `main` attaches the system's; tests
/// attach a stream they run by hand, with sine tones.
pub struct Output {
    pub backend: Box<dyn AudioBackend>,
    pub instruments: Box<dyn Instruments>,
}

pub trait Instruments {
    /// The instrument for one unit's seats, ready to play. A seat takes the
    /// MIDI channel that `place` gives it, with the program and tuning of its
    /// sound.
    fn load(&mut self, seats: &[PartSound], config: &EngineConfig) -> Result<Loaded, PlayError>;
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
    /// One per seat of the score.
    pub sounds: &'a [PartSound],
    /// Whether the staff `(seat, staff)` is heard: the staff of the seat's
    /// part.
    pub audible: &'a dyn Fn(usize, usize) -> bool,
    pub from: Tick,
    /// A finite number above 0; 1.0 is the written tempo.
    pub speed: f64,
}

/// The level of one seat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    /// Against the instrument's own level. Controller 7 follows `40 log10`, as
    /// General MIDI has it, so a seat cannot go above +4.1 dB.
    pub gain_db: f32,
    /// A muted seat is silent, also while it is soloed.
    pub mute: bool,
    /// While any seat is soloed, the seats that are not are silent.
    pub solo: bool,
}

impl Default for Level {
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            mute: false,
            solo: false,
        }
    }
}

fn level(levels: &[Level], seat: usize) -> Level {
    levels.get(seat).copied().unwrap_or_default()
}

/// Whether one of the first `seats` seats is soloed. A level beyond them is of
/// a seat that is gone.
fn soloing(levels: &[Level], seats: usize) -> bool {
    levels.iter().take(seats).any(|level| level.solo)
}

/// Whether `seat` is left out of the music: muted, or not soloed while another
/// is. Mute wins over solo, as it does for a strip of the engine.
fn silent(levels: &[Level], seat: usize, soloing: bool) -> bool {
    let this = level(levels, seat);
    this.mute || (soloing && !this.solo)
}

/// Controller 7 for `gain_db`. Amplitude goes with the square of both this and
/// a velocity, so a velocity is lowered by the same ratio. Gains that give one
/// value are one level for everything that follows from it.
fn step(gain_db: f32) -> u8 {
    (f32::from(DEFAULT_VOLUME) * 10f32.powf(gain_db / 40.0))
        .round()
        .clamp(0.0, 127.0) as u8
}

/// The factor on the velocity of the drum notes of `seat`.
fn drum_gain(levels: &[Level], seat: usize) -> f32 {
    f32::from(step(level(levels, seat).gain_db)) / f32::from(DEFAULT_VOLUME)
}

/// Controller 7 of each of `seats` seats: 0 for a seat that is left out, so that
/// its sounding notes fall silent at once, whatever holds them.
fn volumes(levels: &[Level], seats: usize) -> Vec<u8> {
    let soloing = soloing(levels, seats);
    (0..seats)
        .map(|seat| {
            if silent(levels, seat, soloing) {
                0
            } else {
                step(level(levels, seat).gain_db)
            }
        })
        .collect()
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
    /// The levels of the seats, for every device and every play.
    levels: Vec<Level>,
    /// When the stream was first seen idle.
    idle_since: Option<f64>,
    /// No `audition` tries the device before this time, after one failed.
    audition_retry: Option<f64>,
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
    /// The levels the sequence was made with, and the seats that have a drum
    /// note in it.
    levels: Vec<Level>,
    drums: HashSet<usize>,
    /// The number of the last command of Play. The snapshot is old until the
    /// engine has applied it.
    mark: u64,
    /// `SetPlaying(true)`, kept back until the commands before it have been
    /// applied; see `begin`.
    go: Option<Command>,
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
    /// Controller 7 of each seat as the instrument will have it once the
    /// commands sent are applied, and as the levels want it.
    volumes: Vec<u8>,
    wanted: Vec<u8>,
    /// The number of the last command that changed a volume.
    volumes_mark: u64,
    /// Nodes loaded and not yet in the graph.
    units: Vec<Box<dyn Node>>,
    instances: Vec<Box<dyn PluginInstance>>,
    device: DeviceId,
    sounds: Vec<PartSound>,
    info: StreamInfo,
    running: bool,
    /// The notes of the last `audition` that have not been ended.
    auditioned: Option<Auditioned>,
    /// Unit and channel of every pedal the engine's sequence puts down, which
    /// may be down now. The engine ends notes by itself and pedals not at all,
    /// so these are let up whenever the sequence stops or is replaced.
    pedalled: BTreeSet<(usize, u8)>,
}

/// Notes that were started by hand and end by themselves: the engine ends only
/// the notes of its own sequence.
struct Auditioned {
    /// Unit, channel and key.
    notes: Vec<(NodeKey, u8, u8)>,
    until: f64,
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
        levels: &[Level],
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
            volumes: vec![DEFAULT_VOLUME; sounds.len()],
            wanted: volumes(levels, sounds.len()),
            volumes_mark: 0,
            units: Vec::new(),
            instances: Vec::new(),
            device: device.id,
            sounds: sounds.to_vec(),
            info,
            running: false,
            auditioned: None,
            pedalled: BTreeSet::new(),
        };

        for seats in sounds.chunks(SEATS_PER_UNIT) {
            let loaded = output.instruments.load(seats, &config)?;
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
        // through too loud. Render the ramp before any sound is asked for. The
        // volumes go in the same blocks, so that no note is played before
        // them: at one sample the engine plays a song event before a command's.
        if let Some(mut processor) = open.parked.take() {
            let frames = config.max_frames.max(1);
            let ramp = (GAIN_RAMP_SECONDS * config.sample_rate as f32).ceil() as usize;
            let mut silence = vec![0.0; frames * config.channels];
            let mut blocks = ramp.div_ceil(frames) + 1;
            loop {
                let pending = open.send_volumes();
                processor.process(ProcessData::new(&mut silence, frames, config.channels));
                blocks = blocks.saturating_sub(1);
                if blocks == 0 && !pending {
                    break;
                }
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

    /// Sends the controller 7 of each seat that is not what the levels want,
    /// while the queue has room for what `play` needs. True when some are left.
    /// A volume is only sent where it differs from the one before, so that a
    /// drag of a slider sends a command for each value it passes and no more.
    fn send_volumes(&mut self) -> bool {
        for seat in 0..self.wanted.len() {
            let volume = self.wanted[seat];
            if self.volumes[seat] == volume {
                continue;
            }
            let (unit, channel) = place(seat, Key::Pitch(0));
            let command = Command::Audition {
                target: NodeKey(unit as u64),
                kind: EventKind::Controller {
                    channel,
                    index: VOLUME,
                    value: scale_up(u32::from(volume), 7, 32),
                },
            };
            if self.controller.free_commands() <= COMMAND_RESERVE || self.send(command).is_err() {
                return true;
            }
            self.volumes[seat] = volume;
            self.volumes_mark = self.controller.commands_sent();
        }
        false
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

    /// Ends the notes of the last `audition`, if they still sound.
    fn end_audition(&mut self) -> Result<(), PlayError> {
        let Some(auditioned) = self.auditioned.take() else {
            return Ok(());
        };
        for (target, channel, key) in auditioned.notes {
            self.send(Command::Audition {
                target,
                kind: EventKind::NoteOff {
                    channel,
                    key,
                    velocity: 0x8000,
                },
            })?;
        }
        Ok(())
    }

    /// The commands that leave each pedal as `held` says it is at the sample
    /// `at` of its sequence: down, or up. A pedal of the sequence before that
    /// `held` does not have is let up.
    ///
    /// With `exact` the engine starts at `at` with the notes ended, so a pedal
    /// that was down is let up first, or the old notes would ring on from
    /// under it, and goes down again where the music has it down. The events
    /// at `at` come from the engine itself, so a pedal that goes down there
    /// and was up is not asked for. Without it the engine goes on from about
    /// `at`, and a pedal that stays where it is is not touched, or an edit
    /// would make it flutter: one that stays down is told so again, which the
    /// instrument takes for nothing.
    fn pedal_commands(&mut self, held: &[Held], at: u64, exact: bool) -> Vec<Command> {
        let key = |held: &Held| (held.unit, held.channel);
        let down: BTreeSet<(usize, u8)> = held
            .iter()
            .filter(|held| held.from <= at && at < held.to)
            .map(key)
            .collect();
        let starting: BTreeSet<(usize, u8)> = held
            .iter()
            .filter(|held| held.from == at && at < held.to)
            .map(key)
            .collect();
        let command = |&(unit, channel): &(usize, u8), down: bool| Command::Audition {
            target: NodeKey(unit as u64),
            kind: EventKind::Controller {
                channel,
                index: SUSTAIN,
                value: if down { u32::MAX } else { 0 },
            },
        };
        let lifted = self
            .pedalled
            .iter()
            .filter(|channel| exact || !down.contains(channel));
        let put = down.iter().filter(|channel| {
            !(exact && starting.contains(channel) && !self.pedalled.contains(channel))
        });
        let commands = lifted
            .map(|channel| command(channel, false))
            .chain(put.map(|channel| command(channel, true)))
            .collect();
        self.pedalled = held.iter().map(key).collect();
        commands
    }

    /// Lets every pedal up. A full queue means that the stream is stuck, which
    /// `Player::state` reports as lost while playing.
    fn release_pedals(&mut self) {
        for command in self.pedal_commands(&[], 0, false) {
            let _ = self.send(command);
        }
    }

    /// Sends `commands` in order. Returns the number of the last one.
    fn send_all(&mut self, commands: Vec<Command>) -> Result<u64, PlayError> {
        for command in commands {
            self.send(command)?;
        }
        Ok(self.controller.commands_sent())
    }
}

/// The commands that put `sequence` under the engine, in an order that leaves
/// no wrong moment for a callback that falls between any two of them. With
/// `relocate` the song also moves to that tick; without it the song goes on
/// from the tick it is at, and the notes that sound end where they were due.
///
/// `pedals` come after the swap, and before the song starts when it moves: a
/// pedal is only let up or down in a callback where the song can no longer
/// play the old sequence's events.
fn exchange(
    sequence: Sequence,
    length: Tick,
    relocate: Option<Tick>,
    pedals: Vec<Command>,
) -> Vec<Command> {
    let swap = Command::SwapSequence(Box::new(sequence));
    match relocate {
        // Paused, so that a callback in between cannot play the new music at
        // the old place or the old at the new. The engine ignores `Locate`
        // before its first sequence, and converts `StopAt` under the tempo map
        // it has by then.
        Some(tick) => [Command::SetPlaying(false), swap, Command::Locate(tick)]
            .into_iter()
            .chain([Command::StopAt(Some(length))])
            .chain(pedals)
            .chain([Command::SetPlaying(true)])
            .collect(),
        // The old stop under the new tempo map would end a piece that has
        // just become longer, were a callback to reach it in between, so the
        // stop is lifted around the swap.
        None => [Command::StopAt(None), swap, Command::StopAt(Some(length))]
            .into_iter()
            .chain(pedals)
            .collect(),
    }
}

impl Player {
    /// Opens nothing; the device opens at the first `play`.
    pub fn new(output: Output) -> Self {
        Self {
            open: None,
            mode: Mode::Stopped,
            levels: Vec::new(),
            idle_since: None,
            audition_retry: None,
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
        let levels = self.levels.clone();
        let open = self.open_for(start.sounds)?;

        let rate = open.info.sample_rate;
        let tempo = tempo_map(performance, start.speed, rate);
        // Two ticks can round to one sample at a fast tempo.
        if tempo.sample_at(start.from as f64) >= tempo.sample_at(performance.length as f64) {
            self.finish();
            return Ok(());
        }
        let held = open.auditioned.is_some();
        if let Err(error) = open.start().and_then(|()| open.end_audition()) {
            self.open = None;
            return Err(error);
        }
        open.send_volumes();
        let soloing = soloing(&levels, start.sounds.len());
        let heard = |seat, staff| (start.audible)(seat, staff) && !silent(&levels, seat, soloing);
        let (sequence, spans, drums) = compile(
            performance,
            &heard,
            &|seat| drum_gain(&levels, seat),
            start.speed,
            rate,
        );
        let pedals = open.pedal_commands(&spans, tempo.sample_at(start.from as f64), true);
        let mut commands = exchange(sequence, performance.length, Some(start.from), pedals);
        // The engine puts the events that end an audition after those of the
        // song at one sample, so a note of the same key at the start would be
        // cut at once. The same goes for a volume: the first note would sound
        // at the old one. The song starts in the callback after they are
        // applied.
        let unapplied = open.controller.snapshot().commands_applied < open.volumes_mark;
        let go = if held || unapplied {
            commands.pop()
        } else {
            None
        };
        let mark = match open.send_all(commands) {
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
            levels,
            drums,
            mark,
            go,
            watch: Watch { at: now, callbacks },
        });
        self.idle_since = None;
        // The device works, whatever an audition found before.
        self.audition_retry = None;
        Ok(())
    }

    /// The open device with instruments for `sounds`: the one that is open, or
    /// a new one where the default device or the sounds are not what it was
    /// opened with.
    fn open_for(&mut self, sounds: &[PartSound]) -> Result<&mut Open, PlayError> {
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
            .take_if(|open| open.device != device.id || open.sounds != sounds);
        if self.open.is_none() {
            self.open = Some(Open::new(&mut self.output, device, sounds, &self.levels)?);
        }
        Ok(self.open.as_mut().expect("opened above"))
    }

    /// Sounds `notes`, each a seat and a key, for half a second, and ends the
    /// notes of the audition before. Opens the device like `play`, and uses the
    /// instruments that are loaded. Does nothing while something plays, and
    /// for a while after a failure, which is also returned the first time.
    /// `poll` ends the notes; a `play`, a `close` and another `audition` end
    /// them too.
    pub fn audition(
        &mut self,
        sounds: &[PartSound],
        notes: &[(usize, Key)],
        now: f64,
    ) -> Result<(), PlayError> {
        // A run that ended meanwhile counts as over.
        if matches!(self.mode, Mode::Playing(_)) {
            self.state(now);
        }
        // A seat the sounds do not have cannot be played, and two voices on
        // one pitch end together anyway.
        let mut started: Vec<(NodeKey, u8, u8)> = Vec::new();
        let mut velocities: Vec<u8> = Vec::new();
        // A seat that is left out of the music is left out of an audition too,
        // as what is heard is what plays.
        let soloing = soloing(&self.levels, sounds.len());
        for &(seat, key) in notes
            .iter()
            .filter(|(seat, _)| *seat < sounds.len() && !silent(&self.levels, *seat, soloing))
        {
            let (unit, channel) = place(seat, key);
            let (Key::Pitch(number) | Key::Drum(number)) = key;
            let note = (NodeKey(unit as u64), channel, number);
            if !started.contains(&note) {
                started.push(note);
                // Drums share a channel, so they are lowered by their velocity.
                velocities.push(match key {
                    Key::Pitch(_) => AUDITION_VELOCITY,
                    Key::Drum(_) => (f32::from(AUDITION_VELOCITY) * drum_gain(&self.levels, seat))
                        .round()
                        .clamp(1.0, 127.0) as u8,
                });
            }
        }
        if !matches!(self.mode, Mode::Stopped | Mode::Ended)
            || started.is_empty()
            || self.audition_retry.is_some_and(|until| now < until)
        {
            return Ok(());
        }
        let result = self.sound(sounds, started, &velocities, now);
        self.audition_retry = result.is_err().then_some(now + AUDITION_RETRY_SECONDS);
        if result.is_err() {
            self.open = None;
        }
        result
    }

    fn sound(
        &mut self,
        sounds: &[PartSound],
        notes: Vec<(NodeKey, u8, u8)>,
        velocities: &[u8],
        now: f64,
    ) -> Result<(), PlayError> {
        let open = self.open_for(sounds)?;
        open.start()?;
        open.end_audition()?;
        open.send_volumes();
        for (&(target, channel, key), &velocity) in notes.iter().zip(velocities) {
            open.send(Command::Audition {
                target,
                kind: EventKind::NoteOn {
                    channel,
                    key,
                    velocity: scale_up(u32::from(velocity), 7, 16) as u16,
                },
            })?;
        }
        open.auditioned = Some(Auditioned {
            notes,
            until: now + AUDITION_SECONDS,
        });
        self.idle_since = None;
        Ok(())
    }

    /// Puts `start.performance` under what plays, without stopping it, and
    /// returns whether the music goes on. `start.from` is where the moment
    /// that is heard now stands in the new performance, and `was` where it
    /// stood in the one that plays. The song keeps its tick when the two are
    /// equal, so that the notes that sound go on to their ends; otherwise it
    /// moves, and the notes that sound end at once.
    ///
    /// False, with the player stopped or ended, when the moment is at the end
    /// of the new performance, when nothing plays, or when the number of
    /// sounds differs, since the instruments cannot be set up again without
    /// loading them. The same number with other programs or tunings keeps the
    /// instruments it has until the next `play`.
    pub fn replace(&mut self, start: Start, was: Tick, now: f64) -> Result<bool, PlayError> {
        let result = self.swap(&start, was, now);
        if result.is_err() {
            self.mode = Mode::Stopped;
        }
        result
    }

    fn swap(&mut self, start: &Start, was: Tick, now: f64) -> Result<bool, PlayError> {
        if !matches!(self.state(now), State::Playing { .. }) {
            return Ok(false);
        }
        if self
            .open
            .as_ref()
            .is_none_or(|open| open.sounds.len() != start.sounds.len())
        {
            self.stop();
            return Ok(false);
        }
        let performance = start.performance;
        let (Some(open), Mode::Playing(run)) = (&mut self.open, &mut self.mode) else {
            return Ok(false);
        };
        let levels = &self.levels;

        let rate = open.info.sample_rate;
        let tempo = tempo_map(performance, start.speed, rate);
        let end = tempo.sample_at(performance.length as f64);
        // The engine is ahead of what is heard by the latency, and it is where
        // the engine stands that moves.
        let latency =
            u64::from(open.info.buffer_frames) + u64::from(open.info.output_latency_frames);
        let ahead = tempo
            .tick_at(tempo.sample_at(start.from as f64) + latency)
            .round() as Tick;
        let relocate = (start.from != was).then_some(ahead);
        // Past the end the engine would play on in silence.
        let at = relocate.unwrap_or(start.from);
        if tempo.sample_at(at as f64) >= end {
            self.finish();
            return Ok(false);
        }

        let soloing = soloing(levels, start.sounds.len());
        let heard = |seat, staff| (start.audible)(seat, staff) && !silent(levels, seat, soloing);
        let (sequence, spans, drums) = compile(
            performance,
            &heard,
            &|seat| drum_gain(levels, seat),
            start.speed,
            rate,
        );
        // Where the song is put is known; where it goes on from is not.
        let at = tempo.sample_at(ahead as f64);
        let pedals = if relocate.is_some() {
            open.pedal_commands(&spans, at, true)
        } else {
            let lookahead = (PEDAL_LOOKAHEAD_SECONDS * f64::from(rate)) as u64;
            open.pedal_commands(&spans, at + lookahead, false)
        };
        let commands = exchange(sequence, performance.length, relocate, pedals);
        let mark = match open.send_all(commands) {
            Ok(mark) => mark,
            Err(error) => {
                self.open = None;
                return Err(error);
            }
        };
        run.from = start.from;
        run.length = performance.length;
        run.tempo = tempo;
        run.levels = levels.clone();
        run.drums = drums;
        run.mark = mark;
        Ok(true)
    }

    /// Sets the level of each seat of the score, in its order: a seat beyond
    /// `levels` has the default. They hold for every later `play`, `audition` and
    /// device, and need no device now. The caller gives them again when the
    /// seats change.
    ///
    /// The volume of a pitched seat is set at once, also while it plays. A seat
    /// that is left out (muted, or not soloed while another is) goes silent at
    /// once, with the notes that sound.
    ///
    /// True when the music that plays no longer fits them, and `replace` with
    /// the moment that is heard now (`start.from == was`) puts it right: the
    /// notes of a seat that is left out are not in the sequence, and a drum seat
    /// has its volume in the velocities of its notes. Call this before that
    /// `replace`, so that a volume that comes back is there before its notes.
    /// False when there is nothing to do: for a volume of a seat without drums,
    /// for a gain that is the same controller value as before, and for a player
    /// that does not play.
    ///
    /// A `replace` takes commands that a drag of a slider could fill the queue
    /// with, so while there is little room this holds the true back. The next
    /// call, with the same levels or not, gives it. The app can therefore call
    /// this on every frame, which sends nothing when nothing changed.
    pub fn set_levels(&mut self, levels: &[Level]) -> bool {
        self.levels = levels.to_vec();
        let Some(open) = &mut self.open else {
            return false;
        };
        open.wanted = volumes(levels, open.sounds.len());
        // A stream that does not run takes no commands; they go at the next
        // start, which must not find a full queue.
        if open.running {
            open.send_volumes();
        }
        let Mode::Playing(run) = &self.mode else {
            return false;
        };
        let seats = open.sounds.len();
        let (was_soloing, now_soloing) = (soloing(&run.levels, seats), soloing(levels, seats));
        let stale = (0..seats).any(|seat| {
            let (was, now) = (
                silent(&run.levels, seat, was_soloing),
                silent(levels, seat, now_soloing),
            );
            was != now
                || (!now
                    && run.drums.contains(&seat)
                    && step(level(&run.levels, seat).gain_db) != step(level(levels, seat).gain_db))
        });
        stale && open.controller.free_commands() > COMMAND_RESERVE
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
                    open.release_pedals();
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
        if snapshot.commands_applied >= run.mark
            && let Some(go) = run.go.take()
        {
            if open.send(go).is_err() {
                self.mode = Mode::Lost;
                return State::Lost;
            }
            run.mark = open.controller.commands_sent();
        }
        // Until the engine has applied Play's commands, the snapshot is from
        // before them: neither its position nor its playing flag is ours.
        let applied = snapshot.commands_applied >= run.mark;
        if applied && !snapshot.playing {
            open.release_pedals();
            self.mode = Mode::Ended;
            return State::Ended;
        }
        // The engine does not stop at a stop that lies behind it, which is
        // where a replaced performance can leave it.
        if applied && snapshot.position_sample >= run.tempo.sample_at(run.length as f64) {
            let _ = open.send(Command::SetPlaying(false));
            open.release_pedals();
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
        // A drag that outran the stream leaves volumes behind.
        let behind = self
            .open
            .as_mut()
            .is_some_and(|open| open.running && open.send_volumes());
        let wait = self.wait(now);
        match (wait, behind) {
            (Some(wait), true) => Some(wait.min(VOLUME_RETRY_SECONDS)),
            (None, true) => Some(VOLUME_RETRY_SECONDS),
            (wait, false) => wait,
        }
    }

    fn wait(&mut self, now: f64) -> Option<f64> {
        if matches!(self.mode, Mode::Playing(_)) {
            self.state(now);
        }
        let open = self.open.as_mut()?;
        open.controller.collect_garbage();
        if matches!(self.mode, Mode::Playing(_)) {
            self.idle_since = None;
            return Some(PLAYING_POLL_SECONDS);
        }
        if let Some(auditioned) = &open.auditioned {
            let left = auditioned.until - now;
            if left > 0.0 {
                return Some(left);
            }
            // The idle time counts from the end of the sound, and the stream
            // must run on until the callback that takes the note offs.
            if open.end_audition().is_err() {
                self.open = None;
                return None;
            }
            self.idle_since = Some(now);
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

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use nod_engine::{Block, BlockMut, EventKind, ProcessContext};
    use otofu_model::Id;
    use otofu_playback::{Key, PPQ, PlayedNote, Tempo};

    use super::*;

    const CONFIG: EngineConfig = EngineConfig {
        sample_rate: 48_000,
        channels: 2,
        max_frames: 256,
    };
    const FRAMES: usize = 256;

    /// What a pedal that goes down or up is noted as: not a key.
    const PEDAL_DOWN: u8 = 200;
    const PEDAL_UP: u8 = 201;

    /// The note-ons that reach the instrument, by key, and the pedal.
    struct Recorder(Arc<Mutex<Vec<u8>>>);

    impl Node for Recorder {
        fn process(&mut self, ctx: &ProcessContext, _: &Block<'_>, output: &mut BlockMut<'_>) {
            let mut seen = self.0.lock().unwrap();
            for event in ctx.events {
                match event.kind {
                    EventKind::NoteOn { key, .. } => seen.push(key),
                    EventKind::Controller {
                        index: SUSTAIN,
                        value,
                        ..
                    } => seen.push(if value == 0 { PEDAL_UP } else { PEDAL_DOWN }),
                    _ => {}
                }
            }
            for channel in 0..output.channels() {
                output.channel_mut(channel).fill(0.0);
            }
        }
    }

    fn piece(notes: &[(u8, u64, u64)]) -> (Sequence, Tick) {
        let notes: Vec<PlayedNote> = notes
            .iter()
            .map(|&(key, start, length)| PlayedNote {
                id: Id::default(),
                seat: 0,
                staff: 0,
                key: Key::Pitch(key),
                velocity: 80,
                start,
                length,
            })
            .collect();
        let length = notes.iter().map(|note| note.start + note.length).max();
        let performance = Performance {
            bars: Vec::new(),
            length: length.unwrap_or(0),
            notes,
            pedals: Vec::new(),
            tempos: vec![Tempo {
                at: 0,
                quarters_per_minute: 120.0,
            }],
        };
        (
            crate::sequence(&performance, &|_, _| true, 1.0, CONFIG.sample_rate),
            performance.length,
        )
    }

    struct Rig {
        controller: EngineController,
        processor: EngineProcessor,
        seen: Arc<Mutex<Vec<u8>>>,
    }

    impl Rig {
        fn new() -> Self {
            let seen = Arc::default();
            Self::with(Recorder(Arc::clone(&seen)), seen)
        }

        fn with(unit: impl Node + 'static, seen: Arc<Mutex<Vec<u8>>>) -> Self {
            let mut graph = GraphBuilder::new();
            let node = graph.add_keyed(NodeKey(0), unit, &[]);
            let mix = graph.add(Mix, &[node]);
            let (mut controller, processor) = engine(CONFIG);
            let compiled = graph.compile(mix, CONFIG.channels, CONFIG.max_frames);
            assert!(controller.set_graph(compiled).is_ok());
            Self {
                controller,
                processor,
                seen,
            }
        }

        fn send(&mut self, commands: impl IntoIterator<Item = Command>) {
            for command in commands {
                assert!(self.controller.send(command).is_ok());
            }
        }

        /// Runs `callbacks` buffers and returns the keys that started in them.
        fn run(&mut self, callbacks: usize) -> Vec<u8> {
            let mut output = vec![0.0; FRAMES * CONFIG.channels];
            for _ in 0..callbacks {
                self.processor
                    .process(ProcessData::new(&mut output, FRAMES, CONFIG.channels));
            }
            std::mem::take(&mut *self.seen.lock().unwrap())
        }

        fn playing(&mut self) -> bool {
            self.controller.snapshot().playing
        }
    }

    /// A quarter note at 120 to the minute is 24 000 samples: 93.75 buffers.
    const SHORT: u64 = 2 * PPQ;

    #[test]
    fn a_swap_never_stops_a_piece_that_became_longer() {
        let (old, old_length) = piece(&[(60, 0, SHORT)]);
        let (new, new_length) = piece(&[(60, 0, SHORT), (62, SHORT, PPQ)]);
        assert_eq!((old_length, new_length), (SHORT, SHORT + PPQ));

        // The old piece ends 128 samples into the 188th buffer. A callback
        // there falls after the first, the second or the third command.
        let commands = |sequence| exchange(sequence, new_length, None, Vec::new());
        for applied in 1..=3 {
            let (old, _) = piece(&[(60, 0, SHORT)]);
            let mut rig = Rig::new();
            rig.send(exchange(old, old_length, Some(0), Vec::new()));
            rig.run(187);
            assert!(rig.playing());

            let (new, _) = piece(&[(60, 0, SHORT), (62, SHORT, PPQ)]);
            let mut rest = commands(new);
            let later = rest.split_off(applied);
            rig.send(rest);
            rig.run(1);
            assert!(rig.playing(), "after {applied} of 3 commands");
            rig.send(later);
            rig.run(1);
            assert!(rig.playing(), "after all of them");
            // It ends at the new length, nowhere else.
            rig.run(90);
            assert!(rig.playing());
            rig.run(4);
            assert!(!rig.playing());
        }

        // The swap alone, with the old stop under the new tempo map, would
        // have ended it, which is why the stop is lifted around the swap.
        let mut rig = Rig::new();
        rig.send(exchange(old, old_length, Some(0), Vec::new()));
        rig.run(187);
        rig.send([Command::SwapSequence(Box::new(new))]);
        rig.run(1);
        assert!(!rig.playing());
    }

    #[test]
    fn a_callback_between_the_commands_of_a_move_hears_no_music() {
        // A note on every quarter, in the old music with other keys than in
        // the new, which has a quarter more before them.
        let quarters = |first: u8, before: u64| -> Vec<(u8, u64, u64)> {
            (0..8)
                .map(|n| (first + n as u8, (before + n) * PPQ, PPQ))
                .collect()
        };
        let moved = |applied: usize| {
            let (old, old_length) = piece(&quarters(40, 0));
            let (new, new_length) = piece(&quarters(80, 1));
            let mut rig = Rig::new();
            rig.send(exchange(old, old_length, Some(0), Vec::new()));
            // Three quarters in, and then the edit puts a quarter before them.
            rig.run(282);
            let mut commands = exchange(new, new_length, Some(4 * PPQ), Vec::new());
            let later = commands.split_off(applied);
            rig.send(commands);
            let gap = rig.run(1);
            rig.send(later);
            let after = rig.run(1);
            (gap, after)
        };
        for applied in 1..=4 {
            let (gap, _) = moved(applied);
            assert!(gap.is_empty(), "after {applied} of 5 commands: {gap:?}");
        }
        let (gap, after) = moved(5);
        assert!(
            gap.is_empty() || gap.iter().all(|key| *key >= 80),
            "{gap:?}"
        );
        assert!(after.iter().all(|key| *key >= 80), "{after:?}");
    }

    #[test]
    fn a_callback_between_the_commands_of_a_move_hears_no_pedal_of_either_music() {
        // The old music has its pedal down for good; the new one, which the
        // edit moves to, has none there.
        let piece = |pedal: bool| {
            let mut performance = Performance {
                bars: Vec::new(),
                length: 8 * PPQ,
                notes: vec![PlayedNote {
                    id: Id::default(),
                    seat: 0,
                    staff: 0,
                    key: Key::Pitch(60),
                    velocity: 80,
                    start: 0,
                    length: 8 * PPQ,
                }],
                pedals: Vec::new(),
                tempos: vec![Tempo {
                    at: 0,
                    quarters_per_minute: 120.0,
                }],
            };
            if pedal {
                performance.pedals = vec![otofu_playback::Pedal {
                    seat: 0,
                    start: 0,
                    end: 8 * PPQ,
                }];
            }
            compile(
                &performance,
                &|_, _| true,
                &|_| 1.0,
                1.0,
                CONFIG.sample_rate,
            )
        };
        let moved = |applied: usize| {
            let (old, _, _) = piece(true);
            let (new, _, _) = piece(false);
            let mut rig = Rig::new();
            rig.send(exchange(old, 8 * PPQ, Some(0), Vec::new()));
            rig.run(100);
            let up = Command::Audition {
                target: NodeKey(0),
                kind: EventKind::Controller {
                    channel: 0,
                    index: SUSTAIN,
                    value: 0,
                },
            };
            let mut commands = exchange(new, 8 * PPQ, Some(4 * PPQ), vec![up]);
            let later = commands.split_off(applied);
            rig.send(commands);
            let gap = rig.run(1);
            rig.send(later);
            (gap, rig.run(1))
        };
        // The pedal of the old music is let up in the first callback that has
        // the command, and the song is not playing then.
        for applied in 1..=6 {
            let (gap, after) = moved(applied);
            assert!(!gap.contains(&PEDAL_DOWN), "after {applied}: {gap:?}");
            assert!(!after.contains(&PEDAL_DOWN), "after {applied}: {after:?}");
            assert!(
                gap.iter()
                    .chain(&after)
                    .filter(|key| **key == PEDAL_UP)
                    .count()
                    <= 1,
                "after {applied}: {gap:?} {after:?}"
            );
        }
        let (gap, after) = moved(6);
        assert!(gap.contains(&PEDAL_UP) || after.contains(&PEDAL_UP));
    }

    /// What a unit is told: a note on, or the volume of a channel.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Told {
        On(u8),
        Volume(u8, u32),
    }

    struct Watcher(Arc<Mutex<Vec<(u8, Told)>>>);

    impl Node for Watcher {
        fn process(&mut self, ctx: &ProcessContext, _: &Block<'_>, output: &mut BlockMut<'_>) {
            let mut seen = self.0.lock().unwrap();
            for event in ctx.events {
                match event.kind {
                    EventKind::NoteOn { channel, key, .. } => seen.push((channel, Told::On(key))),
                    EventKind::Controller {
                        channel,
                        index: VOLUME,
                        value,
                    } => seen.push((channel, Told::Volume(channel, value >> 25))),
                    _ => {}
                }
            }
            for channel in 0..output.channels() {
                output.channel_mut(channel).fill(0.0);
            }
        }
    }

    /// The volume command of part 1, as the player sends it.
    fn volume_of_part_1(value: u32) -> Command {
        Command::Audition {
            target: NodeKey(0),
            kind: EventKind::Controller {
                channel: 1,
                index: VOLUME,
                value: scale_up(value, 7, 32),
            },
        }
    }

    /// Two parts that sound on every quarter, part 1 only when `second`.
    fn two_parts(second: bool) -> (Sequence, Tick) {
        let notes: Vec<PlayedNote> = (0..8u64)
            .flat_map(|quarter| {
                [0, 1].map(|part| PlayedNote {
                    id: Id::default(),
                    seat: part,
                    staff: 0,
                    key: Key::Pitch(40 + 40 * part as u8),
                    velocity: 80,
                    start: quarter * PPQ,
                    length: PPQ,
                })
            })
            .collect();
        let performance = Performance {
            bars: Vec::new(),
            length: 8 * PPQ,
            notes,
            pedals: Vec::new(),
            tempos: vec![Tempo {
                at: 0,
                quarters_per_minute: 120.0,
            }],
        };
        let (sequence, _, _) = compile(
            &performance,
            &|part, _| second || part == 0,
            &|_| 1.0,
            1.0,
            CONFIG.sample_rate,
        );
        (sequence, performance.length)
    }

    /// Runs the music to just before the quarter at callback 187.5, sends the
    /// commands of a level change split after `applied` of them with a callback
    /// on either side of the split, and returns what the unit was told in those
    /// two callbacks and the one before the split.
    fn level_change(was_second: bool, volume: u32, applied: usize) -> (usize, Vec<(u8, Told)>) {
        let seen = Arc::default();
        let mut rig = Rig::with(Watcher(Arc::clone(&seen)), Arc::default());
        let (old, length) = two_parts(was_second);
        rig.send(exchange(old, length, Some(0), Vec::new()));
        // The old music has the volume the part was left at.
        rig.send([volume_of_part_1(if was_second { 100 } else { 0 })]);
        rig.run(187);
        seen.lock().unwrap().clear();

        let (new, length) = two_parts(!was_second);
        let mut commands = vec![volume_of_part_1(volume)];
        commands.extend(exchange(new, length, None, Vec::new()));
        let total = commands.len();
        let later = commands.split_off(applied.min(total));
        rig.send(commands);
        rig.run(1);
        rig.send(later);
        rig.run(1);
        let told = std::mem::take(&mut *seen.lock().unwrap());
        (total, told)
    }

    #[test]
    fn a_callback_between_a_mute_and_the_replace_plays_no_wrong_music() {
        // The note of the quarter at callback 187.5 is in the first of the two
        // callbacks, whichever command it falls after.
        let (total, whole) = level_change(true, 0, usize::MAX);
        let part_0 = |told: &[(u8, Told)]| {
            told.iter()
                .filter(|(channel, _)| *channel == 0)
                .copied()
                .collect::<Vec<_>>()
        };
        assert_eq!(part_0(&whole), [(0, Told::On(40))]);
        for applied in 0..=total {
            let (_, told) = level_change(true, 0, applied);
            // Part 0 sounds once, whatever falls between the commands.
            assert_eq!(part_0(&told), part_0(&whole), "after {applied}");
            let volume = told
                .iter()
                .position(|(_, told)| *told == Told::Volume(1, 0));
            assert!(volume.is_some(), "after {applied}: {told:?}");
            // Part 1 is heard, at the volume it had, until it goes to 0 or the
            // swap takes its notes: its note is never after both.
            let swapped = applied >= 3;
            for (index, (channel, _)) in told.iter().enumerate() {
                if *channel == 1 && !matches!(told[index].1, Told::Volume(..)) {
                    assert!(
                        !swapped,
                        "a note of the muted part after the swap: {told:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_callback_between_an_unmute_and_the_replace_plays_no_note_before_its_volume() {
        for applied in 0..=4 {
            let (_, told) = level_change(false, 100, applied);
            let volume = told
                .iter()
                .position(|(_, told)| *told == Told::Volume(1, 100));
            let first = told
                .iter()
                .position(|(channel, told)| *channel == 1 && matches!(told, Told::On(_)));
            assert!(volume.is_some(), "after {applied}: {told:?}");
            assert!(
                first.is_none() || volume < first,
                "after {applied}: {told:?}"
            );
            // Part 0 sounds once.
            let part_0 = told.iter().filter(|(channel, _)| *channel == 0).count();
            assert_eq!(part_0, 1, "after {applied}: {told:?}");
        }
    }
}
