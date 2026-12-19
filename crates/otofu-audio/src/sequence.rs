use std::collections::{HashMap, HashSet};

use nod_engine::{EventKind, Meter, NodeKey, Sequence, SequenceEvent, TempoMap, scale_up};
use otofu_playback::{Key, PPQ, Performance};

/// How many parts one instrument unit plays. A unit has 16 MIDI channels and
/// channel 10 is for drums, which leaves 15. Fewer parts per unit would render
/// about four times slower with thirty parts.
pub const PARTS_PER_UNIT: usize = 15;

/// The MIDI channel of drums, counted from 0.
const DRUM_CHANNEL: u8 = 9;

/// The unit that plays a note of a part, and the channel it plays on there.
///
/// A unit's parts take channels 0 to 8 and 10 to 15 in turn; drums of all of its
/// parts share channel 9, whichever part they are written in.
pub(crate) fn place(part: usize, key: Key) -> (usize, u8) {
    let unit = part / PARTS_PER_UNIT;
    let channel = match key {
        Key::Drum(_) => DRUM_CHANNEL,
        Key::Pitch(_) => {
            let slot = (part % PARTS_PER_UNIT) as u8;
            if slot >= DRUM_CHANNEL { slot + 1 } else { slot }
        }
    };
    (unit, channel)
}

/// The MIDI controller of the sustain pedal.
pub(crate) const SUSTAIN: u8 = 64;

/// The MIDI controller of a channel's volume.
pub(crate) const VOLUME: u8 = 7;

/// The pedal of one channel of one unit, down from the sample `from` to the
/// sample `to` of the sequence it was made with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Held {
    pub(crate) unit: usize,
    pub(crate) channel: u8,
    pub(crate) from: u64,
    pub(crate) to: u64,
}

/// The tempo map that `sequence` plays by. The player keeps a copy to turn the
/// engine's position back into ticks, because the sequence itself moves into
/// the engine.
pub(crate) fn tempo_map(performance: &Performance, speed: f64, sample_rate: u32) -> TempoMap {
    let tempos: Vec<(u64, f64)> = performance
        .tempos
        .iter()
        .map(|tempo| (tempo.at, tempo.quarters_per_minute * speed))
        .collect();
    TempoMap::new(&tempos, PPQ, sample_rate)
}

/// The engine's sequence for the notes and pedals of `performance` whose part
/// and staff `audible` accepts. Each event is addressed to `NodeKey(unit)` of
/// its part.
///
/// `speed` is a finite number above 0, with 1.0 the written tempo. The engine
/// ends each note at the sample given here, and it sends a note off before a
/// note on of the same sample.
pub fn sequence(
    performance: &Performance,
    audible: &dyn Fn(usize, usize) -> bool,
    speed: f64,
    sample_rate: u32,
) -> Sequence {
    compile(performance, audible, &|_| 1.0, speed, sample_rate).0
}

/// `sequence`, the pedals it puts down in the order of their start, and the
/// parts that have an audible drum note.
///
/// `drum_gain` is a factor on the velocity of the drum notes of a part. Drums
/// of all the parts of a unit share channel 10, so a controller cannot lower
/// one part's drums alone.
///
/// A part has a pedal when one of its pitched notes is audible, on the channel
/// its notes have; the staves it is written on do not matter. Drums share a
/// channel among parts and have none. The engine does not send an event that
/// stands at its stop, so the pedal that is down at the end of the music is
/// let up by the player.
pub(crate) fn compile(
    performance: &Performance,
    audible: &dyn Fn(usize, usize) -> bool,
    drum_gain: &dyn Fn(usize) -> f32,
    speed: f64,
    sample_rate: u32,
) -> (Sequence, Vec<Held>, HashSet<usize>) {
    let tempo = tempo_map(performance, speed, sample_rate);
    let mut voiced: HashSet<usize> = HashSet::new();
    let mut drummed: HashSet<usize> = HashSet::new();

    // Notes come sorted by start, and rounding keeps that order in samples.
    let mut events = Vec::with_capacity(performance.notes.len());
    for note in &performance.notes {
        if !audible(note.part, note.staff) {
            continue;
        }
        let mut velocity = note.velocity.clamp(1, 127);
        match note.key {
            Key::Pitch(_) => {
                voiced.insert(note.part);
            }
            Key::Drum(_) => {
                drummed.insert(note.part);
                let gain = drum_gain(note.part);
                if gain != 1.0 {
                    velocity = (f32::from(velocity) * gain).round().clamp(1.0, 127.0) as u8;
                }
            }
        }
        let sample = tempo.sample_at(note.start as f64);
        let end = tempo.sample_at(note.start.saturating_add(note.length) as f64);
        // It would start and stop in one go. Leaving it out also keeps it from
        // cutting a note of the same key that is still sounding.
        if end <= sample {
            continue;
        }
        let (unit, channel) = place(note.part, note.key);
        let (Key::Pitch(key) | Key::Drum(key)) = note.key;
        events.push(SequenceEvent {
            sample,
            end,
            kind: EventKind::NoteOn {
                channel,
                key,
                velocity: scale_up(u32::from(velocity), 7, 16) as u16,
            },
            target: NodeKey(unit as u64),
        });
    }

    // One key sounds once per unit and channel: the next note of it starts where
    // the one before is cut. Parts of one unit on different channels do not cut
    // each other, but drum parts on the shared channel do.
    let mut last: HashMap<(NodeKey, u8, u8), usize> = HashMap::new();
    for index in 0..events.len() {
        let SequenceEvent {
            sample,
            kind: EventKind::NoteOn { channel, key, .. },
            target,
            ..
        } = events[index]
        else {
            continue;
        };
        if let Some(previous) = last.insert((target, channel, key), index) {
            events[previous].end = events[previous].end.min(sample);
        }
    }
    // A note cut where it starts is replaced by the one that cut it.
    events.retain(|event| event.end > event.sample);

    // One that lasts no sample would go down and up in one go.
    let held: Vec<Held> = performance
        .pedals
        .iter()
        .filter(|pedal| voiced.contains(&pedal.part))
        .filter_map(|pedal| {
            let from = tempo.sample_at(pedal.start as f64);
            let to = tempo.sample_at(pedal.end as f64);
            let (unit, channel) = place(pedal.part, Key::Pitch(0));
            (to > from).then_some(Held {
                unit,
                channel,
                from,
                to,
            })
        })
        .collect();
    // Down, then up, for each pedal in turn. The sort keeps that order within a
    // sample, so a pedal that ends where the next goes down is let up first
    // (a change of pedal), whatever the pedals before it did.
    let mut controllers: Vec<SequenceEvent> = held
        .iter()
        .flat_map(|held| {
            let event = |sample, value| SequenceEvent {
                sample,
                end: sample,
                kind: EventKind::Controller {
                    channel: held.channel,
                    index: SUSTAIN,
                    value,
                },
                target: NodeKey(held.unit as u64),
            };
            [event(held.from, u32::MAX), event(held.to, 0)]
        })
        .collect();
    controllers.sort_by_key(|event| event.sample);

    // A controller goes before the notes of its sample: a note that starts
    // with the pedal is held by it.
    let mut notes = events.into_iter().peekable();
    let mut events = Vec::with_capacity(notes.len() + controllers.len());
    for controller in controllers {
        while let Some(note) = notes.next_if(|note| note.sample < controller.sample) {
            events.push(note);
        }
        events.push(controller);
    }
    events.extend(notes);

    (
        Sequence::new(tempo, Meter::new(&[(0, 4, 4)], PPQ), events),
        held,
        drummed,
    )
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use nod_audio_io::{AudioCallback, ProcessData};
    use nod_engine::{
        Block, BlockMut, Command, EngineConfig, GraphBuilder, Mix, Node, ProcessContext, engine,
    };
    use otofu_model::Id;
    use otofu_playback::{Pedal, PlayedNote, Tempo, Tick};

    use super::*;

    const RATE: u32 = 48_000;
    /// A quarter note at 120 to the minute.
    const QUARTER: u64 = 24_000;
    const ALL: &dyn Fn(usize, usize) -> bool = &|_, _| true;

    fn note(part: usize, key: Key, start: Tick, length: Tick) -> PlayedNote {
        PlayedNote {
            id: Id::default(),
            part,
            staff: 0,
            key,
            velocity: 80,
            start,
            length,
        }
    }

    fn performance(notes: Vec<PlayedNote>, tempos: &[(Tick, f64)]) -> Performance {
        Performance {
            bars: Vec::new(),
            pedals: Vec::new(),
            length: notes.iter().map(|n| n.start + n.length).max().unwrap_or(0),
            notes,
            tempos: tempos
                .iter()
                .map(|&(at, quarters_per_minute)| Tempo {
                    at,
                    quarters_per_minute,
                })
                .collect(),
        }
    }

    fn steady(notes: Vec<PlayedNote>) -> Performance {
        performance(notes, &[(0, 120.0)])
    }

    /// `performance` with pedals, each `(part, start, end)`.
    fn pedalled(mut performance: Performance, pedals: &[(usize, Tick, Tick)]) -> Performance {
        performance.pedals = pedals
            .iter()
            .map(|&(part, start, end)| Pedal { part, start, end })
            .collect();
        performance
    }

    /// (sample, end) of each event.
    fn spans(sequence: &Sequence) -> Vec<(u64, u64)> {
        sequence
            .events()
            .iter()
            .map(|event| (event.sample, event.end))
            .collect()
    }

    fn on(sequence: &Sequence) -> Vec<(u64, u8, u8)> {
        sequence
            .events()
            .iter()
            .map(|event| {
                let EventKind::NoteOn { channel, key, .. } = event.kind else {
                    panic!("not a note on");
                };
                (event.target.0, channel, key)
            })
            .collect()
    }

    #[test]
    fn sequence_places_notes_on_samples_at_120() {
        let performance = steady(vec![
            note(0, Key::Pitch(60), 0, PPQ),
            note(0, Key::Pitch(62), PPQ, PPQ / 2),
            note(0, Key::Pitch(64), 3 * PPQ, PPQ),
        ]);
        let sequence = sequence(&performance, ALL, 1.0, RATE);
        assert_eq!(
            spans(&sequence),
            [
                (0, QUARTER),
                (QUARTER, QUARTER * 3 / 2),
                (3 * QUARTER, 4 * QUARTER)
            ]
        );
        let EventKind::NoteOn { velocity, .. } = sequence.events()[0].kind else {
            panic!("not a note on");
        };
        assert_eq!(u32::from(velocity), scale_up(80, 7, 16));
    }

    #[test]
    fn sequence_follows_a_tempo_change() {
        // Two quarters at 120, then quarter = 60.
        let performance = performance(
            vec![
                note(0, Key::Pitch(60), 2 * PPQ, PPQ),
                note(0, Key::Pitch(62), 3 * PPQ, 2 * PPQ),
            ],
            &[(0, 120.0), (2 * PPQ, 60.0)],
        );
        let sequence = sequence(&performance, ALL, 1.0, RATE);
        assert_eq!(
            spans(&sequence),
            [(2 * QUARTER, 4 * QUARTER), (4 * QUARTER, 8 * QUARTER),]
        );
    }

    #[test]
    fn sequence_applies_speed_to_every_tempo() {
        let performance = performance(
            vec![
                note(0, Key::Pitch(60), PPQ, PPQ),
                note(0, Key::Pitch(62), 3 * PPQ, PPQ),
            ],
            &[(0, 120.0), (2 * PPQ, 60.0)],
        );
        // Half speed: quarter = 60, then 30.
        let slow = sequence(&performance, ALL, 0.5, RATE);
        assert_eq!(spans(&slow), [(48_000, 96_000), (192_000, 288_000)]);
        assert_eq!(slow.tempo().bpm_at(0.0), 60.0);
        assert_eq!(slow.tempo().bpm_at((2 * PPQ) as f64), 30.0);
        // Double speed: quarter = 240, then 120.
        let fast = sequence(&performance, ALL, 2.0, RATE);
        assert_eq!(spans(&fast), [(12_000, 24_000), (48_000, 72_000)]);
    }

    #[test]
    fn sequence_cuts_a_repeated_key_where_the_next_note_starts() {
        let performance = steady(vec![
            note(0, Key::Pitch(60), 0, 3 * PPQ),
            note(0, Key::Pitch(62), 0, 3 * PPQ),
            // Not cut: it ended before the next one of its key starts.
            note(0, Key::Pitch(64), 0, PPQ),
            note(0, Key::Pitch(60), PPQ, PPQ),
            note(0, Key::Pitch(64), 2 * PPQ, PPQ),
        ]);
        let sequence = sequence(&performance, ALL, 1.0, RATE);
        let cut: Vec<_> = sequence
            .events()
            .iter()
            .map(|event| {
                let EventKind::NoteOn { key, .. } = event.kind else {
                    panic!("not a note on");
                };
                (key, event.sample, event.end)
            })
            .collect();
        assert_eq!(
            cut,
            [
                (60, 0, QUARTER),
                (62, 0, 3 * QUARTER),
                (64, 0, QUARTER),
                (60, QUARTER, 2 * QUARTER),
                (64, 2 * QUARTER, 3 * QUARTER),
            ]
        );
    }

    #[test]
    fn sequence_keeps_the_later_of_two_notes_that_start_together() {
        let performance = steady(vec![
            note(0, Key::Pitch(60), 0, PPQ),
            note(0, Key::Pitch(60), 0, 2 * PPQ),
        ]);
        let sequence = sequence(&performance, ALL, 1.0, RATE);
        assert_eq!(spans(&sequence), [(0, 2 * QUARTER)]);
    }

    #[test]
    fn sequence_does_not_cut_a_key_between_parts_on_different_channels() {
        // Parts 0 and 1 share unit 0 and have channels 0 and 1; part 15 is in
        // unit 1.
        let performance = steady(vec![
            note(0, Key::Pitch(60), 0, 2 * PPQ),
            note(1, Key::Pitch(60), PPQ, PPQ),
            note(PARTS_PER_UNIT, Key::Pitch(60), PPQ, PPQ),
        ]);
        let sequence = sequence(&performance, ALL, 1.0, RATE);
        assert_eq!(
            spans(&sequence),
            [
                (0, 2 * QUARTER),
                (QUARTER, 2 * QUARTER),
                (QUARTER, 2 * QUARTER)
            ]
        );
        assert_eq!(on(&sequence), [(0, 0, 60), (0, 1, 60), (1, 0, 60)]);
    }

    #[test]
    fn sequence_cuts_a_drum_key_between_drum_parts_of_one_unit() {
        let performance = steady(vec![
            note(0, Key::Drum(38), 0, 2 * PPQ),
            // Another unit has a channel 10 of its own.
            note(PARTS_PER_UNIT, Key::Drum(38), 0, 2 * PPQ),
            note(1, Key::Drum(38), PPQ, PPQ),
        ]);
        let sequence = sequence(&performance, ALL, 1.0, RATE);
        assert_eq!(
            spans(&sequence),
            [(0, QUARTER), (0, 2 * QUARTER), (QUARTER, 2 * QUARTER)]
        );
        assert_eq!(on(&sequence), [(0, 9, 38), (1, 9, 38), (0, 9, 38)]);
    }

    #[test]
    fn sequence_lowers_only_the_drums_of_a_part_by_its_gain() {
        let performance = steady(vec![
            note(0, Key::Drum(38), 0, PPQ),
            note(0, Key::Pitch(60), 0, PPQ),
            note(1, Key::Drum(42), 0, PPQ),
        ]);
        let gain = |part: usize| if part == 0 { 0.5 } else { 1.0 };
        let (sequence, _, drums) = compile(&performance, ALL, &gain, 1.0, RATE);
        let velocities: Vec<u32> = sequence
            .events()
            .iter()
            .map(|event| {
                let EventKind::NoteOn { velocity, .. } = event.kind else {
                    panic!("not a note on");
                };
                u32::from(velocity)
            })
            .collect();
        // 80 halved is 40; the pitched note and the other part's drum keep 80.
        let wide = |velocity| scale_up(velocity, 7, 16);
        assert_eq!(velocities, [wide(40), wide(80), wide(80)]);
        assert_eq!(drums, HashSet::from([0, 1]));
    }

    #[test]
    fn sequence_filters_by_part_and_staff() {
        let mut second_staff = note(0, Key::Pitch(62), 0, PPQ);
        second_staff.staff = 1;
        let performance = steady(vec![
            note(0, Key::Pitch(60), 0, PPQ),
            second_staff,
            note(1, Key::Pitch(64), 0, PPQ),
        ]);
        let audible = |part: usize, staff: usize| (part, staff) != (0, 0);
        let sequence = sequence(&performance, &audible, 1.0, RATE);
        assert_eq!(on(&sequence), [(0, 0, 62), (0, 1, 64)]);

        let silent = |_: usize, _: usize| false;
        assert!(
            super::sequence(&performance, &silent, 1.0, RATE)
                .events()
                .is_empty()
        );
    }

    #[test]
    fn sequence_puts_drums_on_channel_10_of_the_parts_unit() {
        let performance = steady(vec![
            note(0, Key::Drum(36), 0, PPQ),
            // A pitched note of the same part keeps the part's own channel.
            note(0, Key::Pitch(60), 0, PPQ),
            note(2, Key::Drum(38), 0, PPQ),
        ]);
        let sequence = sequence(&performance, ALL, 1.0, RATE);
        assert_eq!(on(&sequence), [(0, 9, 36), (0, 0, 60), (0, 9, 38)]);
    }

    #[test]
    fn sequence_gives_each_part_its_unit_and_channel() {
        let pitched = |part| place(part, Key::Pitch(60));
        // Channels 0 to 8, then 10 to 15; channel 9 is left to drums.
        let unit_0: Vec<u8> = (0..PARTS_PER_UNIT).map(|part| pitched(part).1).collect();
        assert_eq!(unit_0, [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15]);
        assert!((0..PARTS_PER_UNIT).all(|part| pitched(part).0 == 0));
        // The 16th part opens the second unit, the 31st the third.
        assert_eq!(pitched(15), (1, 0));
        assert_eq!(pitched(16), (1, 1));
        assert_eq!(pitched(30), (2, 0));
        assert_eq!(pitched(31), (2, 1));
        // Many drum parts: all on channel 9 of their own unit.
        let drums: Vec<_> = [0, 1, 14, 15, 29, 30]
            .into_iter()
            .map(|part| place(part, Key::Drum(38)))
            .collect();
        assert_eq!(drums, [(0, 9), (0, 9), (0, 9), (1, 9), (1, 9), (2, 9)]);
    }

    #[test]
    fn sequence_leaves_out_a_note_that_rounds_to_no_length() {
        // At 8 kHz and quarter = 1000 a tick is 0.1 sample.
        let performance = performance(
            vec![
                note(0, Key::Pitch(60), 0, PPQ),
                note(0, Key::Pitch(60), 100, 0),
                note(0, Key::Pitch(62), 200, 1),
            ],
            &[(0, 1000.0)],
        );
        let sequence = sequence(&performance, ALL, 1.0, 8000);
        // The first note is not cut by the empty one at the same key.
        assert_eq!(spans(&sequence), [(0, 480)]);
    }

    /// What the engine hands to the node of each unit: (sample, unit, kind).
    fn heard(sequence: Sequence, units: u64, until: u64) -> Vec<(u64, u64, EventKind)> {
        struct Recorder {
            unit: u64,
            seen: Arc<Mutex<Vec<(u64, u64, EventKind)>>>,
        }
        impl Node for Recorder {
            fn process(
                &mut self,
                ctx: &ProcessContext,
                _input: &Block<'_>,
                output: &mut BlockMut<'_>,
            ) {
                let mut seen = self.seen.lock().unwrap();
                for event in ctx.events {
                    let sample = ctx.transport.sample + u64::from(event.offset);
                    seen.push((sample, self.unit, event.kind));
                }
                for channel in 0..output.channels() {
                    output.channel_mut(channel).fill(0.0);
                }
            }
        }

        let config = EngineConfig {
            sample_rate: RATE,
            channels: 2,
            max_frames: 256,
        };
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut graph = GraphBuilder::new();
        let ids: Vec<_> = (0..units)
            .map(|unit| {
                let recorder = Recorder {
                    unit,
                    seen: seen.clone(),
                };
                graph.add_keyed(NodeKey(unit), recorder, &[])
            })
            .collect();
        let mix = graph.add(Mix, &ids);
        let (mut controller, mut processor) = engine(config);
        assert!(
            controller
                .set_graph(graph.compile(mix, config.channels, config.max_frames))
                .is_ok()
        );
        assert!(controller.set_sequence(sequence).is_ok());
        assert!(controller.send(Command::SetPlaying(true)).is_ok());
        let mut output = vec![0.0; config.max_frames * config.channels];
        for _ in 0..until.div_ceil(config.max_frames as u64) {
            processor.process(ProcessData::new(
                &mut output,
                config.max_frames,
                config.channels,
            ));
        }
        let mut heard = seen.lock().unwrap().clone();
        // Stable, so the order of the engine's events within a sample is kept.
        heard.sort_by_key(|&(sample, unit, _)| (unit, sample));
        heard
    }

    #[test]
    fn sequence_ends_a_note_before_the_same_key_starts_on_the_same_sample() {
        let performance = steady(vec![
            note(0, Key::Pitch(60), 0, 3 * PPQ),
            note(0, Key::Pitch(60), PPQ, PPQ),
            note(0, Key::Pitch(62), 0, PPQ),
            note(0, Key::Pitch(62), PPQ, PPQ),
        ]);
        let heard = heard(sequence(&performance, ALL, 1.0, RATE), 1, 4 * QUARTER);
        let kinds = |at: u64| -> Vec<EventKind> {
            heard
                .iter()
                .filter(|&&(sample, ..)| sample == at)
                .map(|&(_, _, kind)| kind)
                .collect()
        };
        let off = |key| EventKind::NoteOff {
            channel: 0,
            key,
            velocity: 0x8000,
        };
        let is_on = |kind: &EventKind| matches!(kind, EventKind::NoteOn { .. });
        // Both keys end at the quarter note that restarts them, and each note
        // off comes before the note on of its key.
        let at_quarter = kinds(QUARTER);
        assert_eq!(at_quarter.len(), 4);
        for key in [60, 62] {
            let off_at = at_quarter.iter().position(|kind| *kind == off(key));
            let on_at = at_quarter
                .iter()
                .position(|kind| matches!(kind, EventKind::NoteOn { key: k, .. } if *k == key));
            assert!(off_at < on_at, "key {key}: {at_quarter:?}");
        }
        assert_eq!(at_quarter.iter().filter(|kind| is_on(kind)).count(), 2);
        // The cut note ended once, where the next began.
        assert_eq!(kinds(3 * QUARTER).len(), 0);
        assert_eq!(kinds(2 * QUARTER).iter().filter(|k| !is_on(k)).count(), 2);
    }

    /// (sample, unit, channel, down) of each pedal event, in sequence order.
    fn pedal_events(sequence: &Sequence) -> Vec<(u64, u64, u8, bool)> {
        sequence
            .events()
            .iter()
            .filter_map(|event| match event.kind {
                EventKind::Controller {
                    channel,
                    index: 64,
                    value,
                } => Some((event.sample, event.target.0, channel, value > 0)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn sequence_puts_a_pedal_before_the_notes_of_its_sample() {
        // The note that starts with the pedal is held by it, the one that
        // starts where it comes up is not, and the pedal's own sample is where
        // the note before it ends.
        let performance = pedalled(
            steady(vec![
                note(0, Key::Pitch(60), 0, PPQ),
                note(0, Key::Pitch(62), 2 * PPQ, PPQ),
            ]),
            &[(0, 0, 2 * PPQ)],
        );
        let sequence = sequence(&performance, ALL, 1.0, RATE);
        let kinds: Vec<(u64, bool)> = sequence
            .events()
            .iter()
            .map(|event| {
                (
                    event.sample,
                    matches!(event.kind, EventKind::Controller { .. }),
                )
            })
            .collect();
        assert_eq!(
            kinds,
            [
                (0, true),
                (0, false),
                (2 * QUARTER, true),
                (2 * QUARTER, false)
            ]
        );
        assert_eq!(
            pedal_events(&sequence),
            [(0, 0, 0, true), (2 * QUARTER, 0, 0, false)]
        );
        // What the instrument is sent, in the order of the engine.
        let heard = heard(sequence, 1, 3 * QUARTER);
        let kinds: Vec<(u64, &str)> = heard
            .iter()
            .map(|(sample, _, kind)| {
                let name = match kind {
                    EventKind::Controller { value: 0, .. } => "up",
                    EventKind::Controller { .. } => "down",
                    EventKind::NoteOn { .. } => "on",
                    EventKind::NoteOff { .. } => "off",
                    _ => "other",
                };
                (*sample, name)
            })
            .collect();
        assert_eq!(
            kinds,
            [
                (0, "down"),
                (0, "on"),
                (QUARTER, "off"),
                (2 * QUARTER, "up"),
                (2 * QUARTER, "on"),
                (3 * QUARTER, "off"),
            ]
        );
    }

    #[test]
    fn sequence_lets_a_pedal_up_before_it_goes_down_again() {
        // A change, and a pedal that goes down where the one before comes up.
        let performance = pedalled(
            steady(vec![note(0, Key::Pitch(60), 0, 4 * PPQ)]),
            &[(0, 0, PPQ), (0, PPQ + 30, 2 * PPQ), (0, 2 * PPQ, 3 * PPQ)],
        );
        let sequence = sequence(&performance, ALL, 1.0, RATE);
        // 30 ticks are 187.5 samples.
        assert_eq!(
            pedal_events(&sequence),
            [
                (0, 0, 0, true),
                (QUARTER, 0, 0, false),
                (QUARTER + 188, 0, 0, true),
                (2 * QUARTER, 0, 0, false),
                (2 * QUARTER, 0, 0, true),
                (3 * QUARTER, 0, 0, false),
            ]
        );
    }

    #[test]
    fn sequence_gives_a_pedal_the_channel_of_its_part() {
        let performance = pedalled(
            steady(vec![
                note(0, Key::Pitch(60), 0, PPQ),
                note(1, Key::Pitch(60), 0, PPQ),
                note(10, Key::Pitch(60), 0, PPQ),
                note(PARTS_PER_UNIT + 1, Key::Pitch(60), 0, PPQ),
            ]),
            &[
                (0, 0, PPQ),
                (1, 0, PPQ),
                (10, 0, PPQ),
                (PARTS_PER_UNIT + 1, 0, PPQ),
            ],
        );
        let sequence = sequence(&performance, ALL, 1.0, RATE);
        let downs: Vec<(u64, u8)> = pedal_events(&sequence)
            .into_iter()
            .filter(|event| event.3)
            .map(|event| (event.1, event.2))
            .collect();
        // Part 10 is the tenth of its unit, which takes channel 11.
        assert_eq!(downs, [(0, 0), (0, 1), (0, 11), (1, 1)]);
    }

    #[test]
    fn sequence_gives_a_pedal_to_a_part_with_an_audible_pitched_note_only() {
        let mut second_staff = note(0, Key::Pitch(62), 0, PPQ);
        second_staff.staff = 1;
        let performance = pedalled(
            steady(vec![
                note(0, Key::Pitch(60), 0, PPQ),
                second_staff,
                // Drums share their channel: no pedal.
                note(1, Key::Drum(38), 0, PPQ),
                // A part with a pedal and no note.
            ]),
            &[(0, 0, PPQ), (1, 0, PPQ), (2, 0, PPQ)],
        );
        let ever = |sequence: &Sequence| pedal_events(sequence).len();
        assert_eq!(ever(&sequence(&performance, ALL, 1.0, RATE)), 2);

        // The pedal is the part's, whichever of its staves is heard.
        let second_only = |part: usize, staff: usize| (part, staff) == (0, 1);
        assert_eq!(ever(&sequence(&performance, &second_only, 1.0, RATE)), 2);
        // Left out of what is heard, the part has no pedal.
        let silent = |_: usize, _: usize| false;
        assert_eq!(ever(&sequence(&performance, &silent, 1.0, RATE)), 0);
        let other = |part: usize, _: usize| part != 0;
        assert_eq!(ever(&sequence(&performance, &other, 1.0, RATE)), 0);
    }

    #[test]
    fn sequence_leaves_out_a_pedal_that_rounds_to_no_length() {
        // At 8 kHz and quarter = 1000 a tick is 0.125 sample.
        let performance = pedalled(
            performance(vec![note(0, Key::Pitch(60), 0, PPQ)], &[(0, 1000.0)]),
            &[(0, 100, 103), (0, 200, 2000)],
        );
        let sequence = sequence(&performance, ALL, 1.0, 8000);
        assert_eq!(
            pedal_events(&sequence),
            [(25, 0, 0, true), (250, 0, 0, false)]
        );
    }

    #[test]
    fn sequence_pedals_follow_the_tempo_and_the_speed() {
        let performance = pedalled(
            performance(
                vec![note(0, Key::Pitch(60), 0, 4 * PPQ)],
                &[(0, 120.0), (2 * PPQ, 60.0)],
            ),
            &[(0, PPQ, 3 * PPQ)],
        );
        // Quarter = 120 for one quarter, then 60 for one.
        let (_, held, _) = compile(&performance, ALL, &|_| 1.0, 1.0, RATE);
        assert_eq!(
            held,
            [Held {
                unit: 0,
                channel: 0,
                from: QUARTER,
                to: 4 * QUARTER
            }]
        );
        let (_, held, _) = compile(&performance, ALL, &|_| 1.0, 2.0, RATE);
        assert_eq!((held[0].from, held[0].to), (QUARTER / 2, 2 * QUARTER));
    }
}
