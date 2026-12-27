//! Giving one note or rest a length and moving what follows it in its voice.
//!
//! What moves is a run: the voice from the changed unit to the last event
//! before an empty bar, or to an event the caller names. It is read as one
//! timeline in whole notes and cut again at the barlines there are. The
//! changed unit takes its new length, everything after it in the run keeps its
//! own and moves by the difference, and the silence after the run is used up
//! or filled.
//!
//! A unit is what was written as one thing: a note with the tied pieces a
//! barline cut it into, a run of rests that say nothing, a tuplet or a
//! two-note tremolo.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use otofu_model::{
    Beats, ClefShape, Command, Direction, Duration, Event, EventAt, Id, Located, Spanner,
    SpannerKind, TimeSignature, Voice,
};
use serde::Serialize;

use crate::change::needed;
use crate::insert::{chord_spelling, is_absorbable, parted, parts_blocks, pieces, written_rests};
use crate::keys::sign_context;
use crate::rebar::{Ends, Item, Source, continues, named};
use crate::{
    Mint, Rewritten, RhythmRefusal, Session, filled_value, is_tuplet_member, rehomed, silence_rest,
};

/// Why a key of the lengths mode did nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LengthRefusal {
    /// The silence before the music that stays is used up.
    NoRoom,
    NoRoomInTuplet,
    NotATuplet,
    /// A tuplet or a two-note tremolo would stand across a barline of the bar
    /// with this number. So would a rest that says something, which is never
    /// cut either.
    Crosses {
        number: u32,
    },
    /// The next note is not the same, so no tie.
    NoTie,
    /// A key was played with no note left to go on to.
    LastNote,
    NoPlace,
}

/// A change of one unit, not yet applied.
#[derive(Debug)]
pub struct Moved {
    /// Empty where the unit has the length already.
    pub commands: Vec<Command>,
    /// Every note of every piece of the unit as it will stand, or its rests.
    pub unit: Vec<Id>,
    /// The event that ends the run afterwards, to be named to the next call so
    /// that what moves stays the same while the ids of pieces change.
    pub last: Option<Id>,
}

/// One bar of the staff on the run's timeline.
struct Bar {
    start: Beats,
    length: Beats,
    time: TimeSignature,
}

impl Bar {
    fn end(&self) -> Beats {
        self.start + self.length
    }
}

/// The voice from the unit on, over the bars it may move in.
struct Run {
    part: usize,
    staff: usize,
    /// The measure of the first bar.
    first: usize,
    number: u8,
    bars: Vec<Bar>,
    /// Their events carry only the directions that go with them.
    items: Vec<Item>,
    /// The directions of each item that stay at its place. Held apart so that
    /// a chord name over the second piece of a note does not keep the two from
    /// being read as one.
    stays: Vec<Vec<Direction>>,
    /// Where each item stands among the events of its voice in its bar.
    places: Vec<usize>,
    /// The rests a line ends on, which stay as they are.
    spanned: HashSet<Id>,
}

impl Run {
    /// Whether an event is silence alone, which may be used up or spelled
    /// again.
    fn quiet(&self, event: &Event) -> bool {
        is_absorbable(event) && !self.spanned.contains(&event.id())
    }

    /// The bar a moment falls in.
    fn bar_of(&self, at: Beats) -> usize {
        self.bars
            .partition_point(|bar| bar.start <= at)
            .saturating_sub(1)
    }

    /// The bar something ending at `end` ends in.
    fn bar_ending(&self, end: Beats) -> usize {
        self.bars
            .partition_point(|bar| bar.start < end)
            .saturating_sub(1)
    }

    fn end_of(&self, item: usize) -> Beats {
        self.items[item].at + self.items[item].length
    }

    /// Where the item starts in its bar.
    fn position(&self, item: usize) -> Beats {
        self.items[item].at - self.bars[self.items[item].bar].start
    }
}

/// What one unit is written as where it comes to stand.
enum Segment {
    /// A chord, or a rest that says something, at the length of one value where
    /// it stays in one bar.
    Sound(Box<Event>, Option<Duration>),
    Quiet {
        spacer: bool,
        directions: Vec<Direction>,
        value: Option<Duration>,
    },
    /// A tuplet or a two-note tremolo, which is never cut.
    Block(Vec<Event>),
}

/// The voices as the movement leaves them, not yet written; none where the unit
/// has the length already.
struct Plan {
    /// The bars it needs past the end of the score.
    blank: Vec<Command>,
    voices: Vec<Rewritten>,
    spanners: Vec<Vec<Spanner>>,
    unit: Vec<Id>,
    last: Option<Id>,
}

impl Session {
    /// Gives the unit `ids` are in a length and moves what follows it, up to
    /// and with the event `last`, or up to the next bar empty in its voice. The
    /// unit is read from the first event `ids` name on, never back from it.
    ///
    /// Inside a tuplet and in free time nothing outside the bar moves. A `last`
    /// that is not at or after the unit in its voice is not followed. `&mut`
    /// only to plan on a score with more bars.
    pub fn relength(
        &mut self,
        ids: &[Id],
        duration: Duration,
        last: Option<Id>,
    ) -> Result<Moved, LengthRefusal> {
        let (at, number) = self.unit_start(ids).ok_or(LengthRefusal::NoPlace)?;
        let staff = &self.score.parts[at.part].staves[at.staff];
        let voice = &staff.measures[at.measure].voices[at.voice];
        let time = self
            .in_force(at.part, at.staff, at.measure)
            .ok_or(LengthRefusal::NoPlace)?
            .time;
        let free = matches!(time, TimeSignature::Free);
        if free
            || is_tuplet_member(&voice.events[at.event])
            || voice.tremolo_pair_of(at.event).is_some()
        {
            return self.relength_within(voice, at.event, free, duration, last);
        }

        let mut mint = Mint(self.score.unminted());
        let plan = self.movement(at, number, duration, last, &mut mint)?;
        if plan.voices.is_empty() {
            return Ok(Moved {
                commands: Vec::new(),
                unit: plan.unit,
                last: plan.last,
            });
        }
        let mut commands = if plan.blank.is_empty() {
            self.rewrite(&plan.voices, plan.spanners)
        } else {
            let rewritten = self
                .planned(&plan.blank, |session| {
                    session.rewrite(&plan.voices, plan.spanners)
                })
                .map_err(|_| LengthRefusal::NoPlace)?;
            let mut commands = plan.blank;
            commands.extend(rewritten);
            commands
        };
        commands = self.bars_with_lines(commands, &HashMap::new());
        Ok(Moved {
            commands,
            unit: plan.unit,
            last: plan.last,
        })
    }

    /// The earliest event `ids` name in the voice of the first of them, with
    /// the number of that voice.
    fn unit_start(&self, ids: &[Id]) -> Option<(EventAt, u8)> {
        let mut held = ids.iter().filter_map(|&id| self.event_place(id));
        let first = held.next()?;
        let number = |at: EventAt| {
            self.score.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice].number
        };
        let wanted = (first.part, first.staff, number(first));
        let at = held
            .filter(|&at| (at.part, at.staff, number(at)) == wanted)
            .chain([first])
            .min_by_key(|at| (at.measure, at.event))?;
        Some((at, wanted.2))
    }

    /// Where the chord or rest an id names, or whose note it names, stands.
    fn event_place(&self, id: Id) -> Option<EventAt> {
        match self.score.locate(id)? {
            Located::Chord(at) | Located::Rest(at) | Located::Note { event: at, .. } => Some(at),
            _ => None,
        }
    }

    /// A unit inside a tuplet or in free time: the change stays in its bar.
    fn relength_within(
        &self,
        voice: &Voice,
        index: usize,
        free: bool,
        duration: Duration,
        last: Option<Id>,
    ) -> Result<Moved, LengthRefusal> {
        let event = &voice.events[index];
        let id = event.id();
        let time = TimeSignature::Free;
        let duration = event
            .duration()
            .tuplet()
            .map_or(duration, |ratio| duration.with_tuplet(ratio));
        // In free time a run of rests is one silence, as anywhere.
        let none = HashSet::new();
        let silent = self.silence(&none);
        let run = if free && silent(event) && !is_tuplet_member(event) {
            voice.events[index..]
                .iter()
                .take_while(|held| silent(held) && !is_tuplet_member(held))
                .count()
        } else {
            1
        };
        let had: Beats = voice.events[index..index + run]
            .iter()
            .map(|held| held.whole_notes(&time))
            .sum();
        let same = had == duration.whole_notes(&time) && (run > 1 || event.duration() == duration);
        let commands = if same {
            Vec::new()
        } else {
            let held = match event {
                Event::Rest(rest) => HashSet::from([rest.id]),
                Event::Chord(_) => HashSet::new(),
            };
            let mut commands =
                self.resized(&[(id, duration)], &held)
                    .map_err(|refusal| match refusal {
                        RhythmRefusal::NoRoom => LengthRefusal::NoRoom,
                        RhythmRefusal::NoRoomInTuplet => LengthRefusal::NoRoomInTuplet,
                        RhythmRefusal::NotATuplet => LengthRefusal::NoPlace,
                    })?;
            commands.extend(
                voice.events[index + 1..index + run]
                    .iter()
                    .map(|held| Command::RemoveEvent { id: held.id() }),
            );
            commands
        };
        let kept = if commands.is_empty() { run } else { 1 };
        let unit = voice.events[index..index + kept]
            .iter()
            .flat_map(named_by)
            .collect();
        let gone = |last: Id| {
            commands
                .iter()
                .any(|command| matches!(command, Command::RemoveEvent { id } if *id == last))
        };
        let last = last.map(|last| if gone(last) { id } else { last });
        Ok(Moved {
            commands,
            unit,
            last,
        })
    }

    /// The run from the unit at `at` on. `last` is taken where it stands at or
    /// after the unit, with no bar in free time between; the answer says where.
    fn run(&self, at: EventAt, number: u8, last: Option<Id>) -> Option<(Run, Option<usize>)> {
        let measures = &self.score.parts[at.part].staves[at.staff].measures;
        let spanned = self.score.parts[at.part]
            .spanners
            .iter()
            .flat_map(|spanner| [spanner.from, spanner.to])
            .collect();
        let mut run = Run {
            part: at.part,
            staff: at.staff,
            first: at.measure,
            number,
            bars: Vec::new(),
            items: Vec::new(),
            stays: Vec::new(),
            places: Vec::new(),
            spanned,
        };
        let until = last.and_then(|id| self.event_place(id)).filter(|there| {
            (there.part, there.staff) == (at.part, at.staff)
                && (there.measure, there.event) >= (at.measure, at.event)
                && measures[there.measure].voices[there.voice].number == number
        });
        let mut time = self.in_force(at.part, at.staff, at.measure)?.time;
        let until = until.filter(|there| {
            !measures[at.measure + 1..=there.measure]
                .iter()
                .any(|bar| bar.attributes.time == Some(TimeSignature::Free))
        });

        for (measure, bar) in measures.iter().enumerate().skip(at.measure) {
            let events = voice_events(&bar.voices, number);
            if measure > at.measure {
                if let Some(stated) = &bar.attributes.time {
                    time = stated.clone();
                }
                let stop = match until {
                    Some(there) => measure > there.measure,
                    // A unit in an empty bar is all that moves.
                    None => {
                        matches!(time, TimeSignature::Free)
                            || events.iter().all(|event| run.quiet(event))
                            || voice_events(&measures[at.measure].voices, number)
                                .iter()
                                .all(|event| run.quiet(event))
                    }
                };
                if stop {
                    break;
                }
            }
            let rel = run.bars.len();
            let start = run.bars.last().map_or_else(Beats::default, Bar::end);
            let length = self.bar_end(measure);
            run.bars.push(Bar {
                start,
                length,
                time: time.clone(),
            });
            let whole = matches!(
                events,
                [Event::Rest(rest)] if rest.duration == Duration::Measure
            );
            let mut moment = start;
            for (index, event) in events.iter().enumerate() {
                let length = if whole {
                    length
                } else {
                    event.whole_notes(&time)
                };
                if rel > 0 || index >= at.event {
                    let (stays, travels) = parted(event.directions());
                    let mut event = event.clone();
                    *event.directions_mut() = travels;
                    run.items.push(Item {
                        bar: rel,
                        at: moment,
                        length,
                        event,
                    });
                    run.stays.push(stays);
                    run.places.push(index);
                }
                moment += length;
            }
        }
        let until = until.and_then(|there| {
            run.items
                .iter()
                .zip(&run.places)
                .position(|(item, &place)| {
                    (run.first + item.bar, place) == (there.measure, there.event)
                })
        });
        Some((run, until))
    }

    /// How many items from `from` on make one unit. Silence does not run on to
    /// the item `quiet_to`.
    fn unit_length(
        &self,
        run: &Run,
        source: &Source,
        ends: &Ends,
        from: usize,
        quiet_to: usize,
    ) -> usize {
        let head = &run.items[from];
        let measure = &source.old[head.bar];
        let voice = measure
            .voices
            .iter()
            .find(|voice| voice.number == run.number)
            .expect("an item is in its voice");
        let place = run.places[from];
        if is_tuplet_member(&head.event) {
            return 1 + voice.events[place + 1..]
                .iter()
                .enumerate()
                .take_while(|&(after, event)| {
                    is_tuplet_member(event) && !parts_blocks(voice, place + 1 + after)
                })
                .count();
        }
        if voice.tremolo_pair_of(place).is_some() {
            return 2;
        }
        if run.quiet(&head.event) {
            return 1 + run.items[from + 1..quiet_to]
                .iter()
                .take_while(|item| run.quiet(&item.event))
                .count();
        }

        // Tied notes are one where a barline parts them and one value writes
        // them all, each bar's share being one note or what a cut there writes.
        let written = |share: &[Item]| {
            let bar = &run.bars[share[0].bar];
            let length = share.iter().map(|item| item.length).sum();
            chord_spelling(share[0].at - bar.start, length, &bar.time).is_some_and(|spelled| {
                spelled
                    .into_iter()
                    .eq(share.iter().map(|item| item.event.duration()))
            })
        };
        let mut found = 1;
        let mut to = from;
        while let Some(next) = run.items.get(to + 1)
            && continues(&run.items[to], next, source, ends)
            && !named(ends, next.event.id())
                .iter()
                .any(|&(kind, _, other)| {
                    kind == SpannerKind::Slur
                        && run.items[from..=to]
                            .iter()
                            .any(|item| item.event.id() == other)
                })
        {
            to += 1;
            let held = &run.items[from..=to];
            let length = held.iter().map(|item| item.length).sum();
            if next.bar != head.bar
                && filled_value(length, &run.bars[head.bar].time).is_some()
                && held
                    .chunk_by(|a, b| a.bar == b.bar)
                    .all(|share| share.len() == 1 || written(share))
            {
                found = held.len();
            }
        }
        found
    }

    /// What the movement writes.
    fn movement(
        &self,
        at: EventAt,
        number: u8,
        duration: Duration,
        last: Option<Id>,
        mint: &mut Mint<impl Iterator<Item = Id>>,
    ) -> Result<Plan, LengthRefusal> {
        const NOWHERE: LengthRefusal = LengthRefusal::NoPlace;
        let (mut run, until) = self.run(at, number, last).ok_or(NOWHERE)?;
        let measures = &self.score.parts[run.part].staves[run.staff].measures;
        let zero = Beats::default();

        let mut ends = Ends::new();
        for curve in &self.score.parts[run.part].spanners {
            let (kind, from, to) = (curve.kind, curve.from, curve.to);
            ends.entry(from).or_default().push((kind, true, to));
            ends.entry(to).or_default().push((kind, false, from));
        }
        let source = Source {
            part: run.part,
            old: &measures[run.first..run.first + run.bars.len()],
            times: run.bars.iter().map(|bar| bar.time.clone()).collect(),
            entering: self
                .in_force(run.part, run.staff, run.first)
                .ok_or(NOWHERE)?,
        };

        let changed = self.unit_length(&run, &source, &ends, 0, run.items.len());
        // The last item of the run: the one named, or the last that is not
        // silence.
        let end = until
            .or_else(|| run.items.iter().rposition(|item| !run.quiet(&item.event)))
            .unwrap_or(0)
            .max(changed - 1);
        let mut units: Vec<Range<usize>> = std::iter::once(0..changed).collect();
        let mut next = changed;
        while next <= end {
            let length = self.unit_length(&run, &source, &ends, next, end + 1);
            units.push(next..next + length);
            next += length;
        }
        let end = next - 1;

        let new_length = duration.whole_notes(&run.bars[0].time);
        let delta = new_length - (run.end_of(changed - 1) - run.items[0].at);
        if delta == zero {
            let unit: Vec<Id> = run.items[..changed]
                .iter()
                .flat_map(|item| named_by(&item.event))
                .collect();
            let last = run.items[..=end]
                .iter()
                .rfind(|item| !run.quiet(&item.event))
                .map(|item| item.event.id());
            return Ok(Plan {
                blank: Vec::new(),
                voices: Vec::new(),
                spanners: Vec::new(),
                last: last.or_else(|| unit.last().copied()),
                unit,
            });
        }
        let old_end = run.end_of(end);
        let new_end = old_end + delta;
        // Music after the run in its last bar, which stays where it is.
        let tail = (end + 1..run.items.len()).find(|&item| !run.quiet(&run.items[item].event));
        let scanned = run.bars.len();
        let len = measures.len();
        let mut appended = 0;
        if delta > zero {
            if let Some(tail) = tail {
                if new_end > run.items[tail].at {
                    return Err(LengthRefusal::NoRoom);
                }
            } else {
                // The empty bars after the run, then bars added at the end of
                // the score.
                while run.bars.last().map_or(zero, Bar::end) < new_end {
                    let measure = run.first + run.bars.len();
                    let previous = run.bars.last().ok_or(NOWHERE)?;
                    let (start, mut time) = (previous.end(), previous.time.clone());
                    let length = if measure < len {
                        let bar = &measures[measure];
                        if let Some(stated) = &bar.attributes.time {
                            time = stated.clone();
                        }
                        if matches!(time, TimeSignature::Free)
                            || !voice_events(&bar.voices, number)
                                .iter()
                                .all(|event| run.quiet(event))
                        {
                            return Err(LengthRefusal::NoRoom);
                        }
                        self.bar_end(measure)
                    } else {
                        appended += 1;
                        time.measure_length()
                    };
                    if length <= zero {
                        return Err(NOWHERE);
                    }
                    run.bars.push(Bar {
                        start,
                        length,
                        time,
                    });
                }
            }
        }
        let blank = if appended == 0 {
            Vec::new()
        } else if self.even_len() == Some(len) {
            self.blank_bars(len, appended, mint)
        } else {
            return Err(NOWHERE);
        };

        let ran_to = run.bar_ending(new_end);
        let rewritten = ran_to.max(run.bar_ending(old_end)) + 1;
        // `rewrite` replaces whole bars across the score, which a staff that
        // stops short of them does not have.
        let shortest = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .map(|staff| staff.measures.len())
            .min()
            .unwrap_or(0);
        if appended == 0 && run.first + rewritten > shortest {
            return Err(NOWHERE);
        }
        let mut laid: Vec<Vec<(Beats, Event)>> = (0..rewritten).map(|_| Vec::new()).collect();
        let held = voice_events(&measures[run.first].voices, number);
        let mut moment = zero;
        for event in &held[..at.event] {
            laid[0].push((moment, event.clone()));
            moment += event.whole_notes(&run.bars[0].time);
        }
        // The directions that stay at their place, with the bar and the
        // position of the event each hung on.
        let mut stays: Vec<(usize, Beats, Vec<Direction>)> = Vec::new();

        // The notes of the run, those whose start moves and those whose end
        // does, and what cutting and joining does to the curves.
        let mut run_notes: HashSet<Id> = HashSet::new();
        let mut started: HashSet<Id> = HashSet::new();
        let mut ended: HashSet<Id> = HashSet::new();
        let mut joined: HashMap<Id, Id> = HashMap::new();
        let mut last_piece: HashMap<Id, Id> = HashMap::new();
        let mut ties: Vec<(Id, Id)> = Vec::new();
        let mut unit = Vec::new();
        let mut stands = None;
        // What each note needed printed where it was.
        let before = self.signs_needed(&run, rewritten.min(scanned));

        let mut reached = run.items[0].at;
        for (order, span) in units.iter().enumerate() {
            let head = &run.items[span.start];
            let length = run.end_of(span.end - 1) - head.at;
            let shift = if order == 0 { zero } else { delta };
            if order > 0 && head.at > reached {
                self.lay(
                    &run,
                    Segment::Quiet {
                        spacer: true,
                        directions: Vec::new(),
                        value: None,
                    },
                    reached + delta,
                    head.at - reached,
                    &mut laid,
                    mint,
                )?;
            }
            reached = head.at + length;

            let mut travels = Vec::new();
            let mut events = Vec::with_capacity(span.len());
            for item in span.clone() {
                let held = &run.items[item];
                stays.push((held.bar, run.position(item), run.stays[item].clone()));
                let event = held.event.clone();
                travels.extend(rehomed(event.directions().to_vec(), held.at, head.at));
                run_notes.extend(event.ids());
                events.push(event);
            }

            let segment = if run.quiet(&head.event) {
                Segment::Quiet {
                    spacer: events
                        .iter()
                        .all(|event| matches!(event, Event::Rest(rest) if !rest.visible)),
                    directions: travels,
                    value: (order == 0).then_some(duration),
                }
            } else if is_tuplet_member(&head.event) || self.paired(&source, &run, span.start) {
                Segment::Block(events)
            } else {
                let value = if order == 0 {
                    Some(duration)
                } else if span.len() == 1 {
                    Some(head.event.duration())
                } else {
                    filled_value(length, &run.bars[head.bar].time)
                };
                let mut whole = events.remove(0);
                *whole.directions_mut() = travels;
                if let Event::Chord(first) = &mut whole {
                    // The later pieces stand for notes of the first, matched by
                    // the ties between them.
                    let mut tied: Vec<Id> = first.notes.iter().map(|note| note.id).collect();
                    for piece in &events {
                        let Event::Chord(piece) = piece else {
                            continue;
                        };
                        joined.insert(piece.id, first.id);
                        for (note, reached) in first.notes.iter().zip(&mut tied) {
                            if let Some(&(.., to)) = named(&ends, *reached)
                                .iter()
                                .find(|&&(kind, starts, _)| kind == SpannerKind::Tie && starts)
                            {
                                joined.insert(to, note.id);
                                *reached = to;
                            }
                        }
                    }
                    if let Some(Event::Chord(tail)) = events.pop() {
                        first.fermata = tail.fermata;
                        first.articulations.extend(
                            tail.articulations
                                .into_iter()
                                .filter(|mark| mark.follows_the_note()),
                        );
                    }
                }
                Segment::Sound(Box::new(whole), value)
            };

            let lasts = if order == 0 { new_length } else { length };
            let written = self.lay(&run, segment, head.at + shift, lasts, &mut laid, mint)?;
            if written.cut.len() > 1
                && let (Some(Event::Chord(first)), Some(Event::Chord(final_piece))) =
                    (written.cut.first(), written.cut.last())
            {
                last_piece.insert(first.id, final_piece.id);
                for (note, ending) in first.notes.iter().zip(&final_piece.notes) {
                    last_piece.insert(note.id, ending.id);
                }
                for pair in written.cut.windows(2) {
                    if let [Event::Chord(from), Event::Chord(to)] = pair {
                        ties.extend(
                            from.notes
                                .iter()
                                .zip(&to.notes)
                                .map(|(from, to)| (from.id, to.id)),
                        );
                    }
                }
            }
            for (bar, place) in &written.places {
                let event = &mut laid[*bar][*place].1;
                if order > 0 {
                    unsign(event, &before);
                    started.extend(event.ids());
                }
                ended.extend(event.ids());
                if order == 0 {
                    unit.extend(named_by(event));
                }
                if !run.quiet(event) {
                    stands = Some(event.id());
                }
            }
        }

        // The rests after the run give way, and what hung on them stays put.
        let absorbed = end + 1..tail.unwrap_or(run.items.len());
        let spacer = !absorbed.is_empty()
            && absorbed
                .clone()
                .all(|item| matches!(&run.items[item].event, Event::Rest(rest) if !rest.visible));
        for item in absorbed {
            let held = &run.items[item];
            let mut directions = run.stays[item].clone();
            directions.extend(held.event.directions().to_vec());
            stays.push((held.bar, run.position(item), directions));
        }
        for rel in scanned..rewritten {
            let Some(bar) = measures.get(run.first + rel) else {
                continue;
            };
            let mut moment = zero;
            for event in voice_events(&bar.voices, number) {
                stays.push((rel, moment, event.directions().to_vec()));
                moment += event.whole_notes(&run.bars[rel].time);
            }
        }

        let tail_at = tail.map(|item| (run.items[item].bar, run.position(item)));
        for (rel, held) in laid.iter_mut().enumerate().skip(ran_to) {
            let bar = &run.bars[rel];
            let stop = match tail_at {
                Some((at, position)) if at == rel => position,
                _ => bar.length,
            };
            let from = if rel == ran_to {
                new_end - bar.start
            } else {
                zero
            };
            // An emptied voice beside another goes, as deleting takes it out.
            let beside = from == zero
                && stop == bar.length
                && stays
                    .iter()
                    .all(|(at, _, directions)| *at != rel || directions.is_empty())
                && measures.get(run.first + rel).is_some_and(|measure| {
                    let others = || {
                        measure
                            .voices
                            .iter()
                            .filter(|voice| voice.number < number && !voice.events.is_empty())
                    };
                    others().next().is_some()
                        && (bar.length == bar.time.measure_length()
                            || others().any(|voice| voice.length(&bar.time) == bar.length))
                });
            if !beside && stop > from {
                let mut at = from;
                for value in silent(bar, from, stop - from).ok_or(NOWHERE)? {
                    let mut rest = Event::Rest(silence_rest(spacer, value));
                    mint.adopt(&mut rest);
                    held.push((at, rest));
                    at += value.whole_notes(&bar.time);
                }
            }
        }
        // Those still in place come after the fill, and only in a bar written.
        if let Some(tail) = tail {
            for item in tail..run.items.len() {
                let bar = run.items[item].bar;
                if let Some(held) = laid.get_mut(bar) {
                    // As written, with all it carries.
                    let events = voice_events(&measures[run.first + bar].voices, number);
                    held.push((run.position(item), events[run.places[item]].clone()));
                }
            }
        }

        // Back to front, so that those of earlier events end up first.
        for (rel, was, directions) in stays.into_iter().rev() {
            if directions.is_empty() {
                continue;
            }
            let Some(held) = laid.get_mut(rel) else {
                continue;
            };
            let target = held
                .iter()
                .rposition(|(start, _)| *start <= was)
                .unwrap_or(0);
            let (start, event) = held.get_mut(target).ok_or(NOWHERE)?;
            let mut merged = rehomed(directions, was, *start);
            merged.extend(event.directions().to_vec());
            *event.directions_mut() = merged;
        }

        let voices = laid
            .into_iter()
            .enumerate()
            .map(|(rel, held)| Rewritten {
                part: run.part,
                staff: run.staff,
                measure: run.first + rel,
                number,
                events: held
                    .into_iter()
                    .map(|(_, mut event)| {
                        // Beams written for where notes stood would now join
                        // the wrong ones.
                        if let Event::Chord(chord) = &mut event {
                            chord.beams.clear();
                        }
                        event
                    })
                    .collect(),
            })
            .collect();

        let mut spanners: Vec<Vec<Spanner>> = self
            .score
            .parts
            .iter()
            .map(|part| part.spanners.clone())
            .collect();
        let curves = &mut spanners[run.part];
        curves.retain_mut(|curve| {
            let now = |id: Id| *joined.get(&id).unwrap_or(&id);
            let (from, to) = (now(curve.from), now(curve.to));
            let held = curve.kind == SpannerKind::Tie && from == to && curve.from != curve.to;
            (curve.from, curve.to) = (from, to);
            !held
        });
        // A tie out of the run no longer meets the note it was tied to.
        curves.retain(|curve| {
            curve.kind != SpannerKind::Tie
                || !(ended.contains(&curve.from) && !run_notes.contains(&curve.to)
                    || started.contains(&curve.to) && !run_notes.contains(&curve.from))
        });
        for curve in curves.iter_mut() {
            let last = |id: Id| *last_piece.get(&id).unwrap_or(&id);
            match curve.kind {
                SpannerKind::Tie | SpannerKind::Glissando { .. } => curve.from = last(curve.from),
                SpannerKind::OctaveLine { .. } | SpannerKind::TrillLine => {
                    curve.to = last(curve.to);
                }
                SpannerKind::Slur => {}
            }
        }
        curves.extend(ties.into_iter().map(|(from, to)| Spanner {
            id: mint.id(),
            ..Spanner::new(SpannerKind::Tie, from, to)
        }));

        Ok(Plan {
            blank,
            voices,
            spanners,
            last: stands.or_else(|| unit.last().copied()),
            unit,
        })
    }

    /// Whether the item starts a two-note tremolo.
    fn paired(&self, source: &Source, run: &Run, item: usize) -> bool {
        source.old[run.items[item].bar]
            .voices
            .iter()
            .find(|voice| voice.number == run.number)
            .is_some_and(|voice| voice.tremolo_pair_of(run.places[item]).is_some())
    }

    /// The sign each note of the part needs in the first `count` bars of the
    /// run, where the staff reads pitches.
    fn signs_needed(&self, run: &Run, count: usize) -> HashMap<Id, bool> {
        if self
            .in_force(run.part, run.staff, run.first)
            .is_some_and(|force| force.clef.shape == ClefShape::Percussion)
        {
            return HashMap::new();
        }
        let tied = self.score.parts[run.part].tied_to();
        let staves: Vec<Vec<_>> = (0..self.score.parts[run.part].staves.len())
            .map(|staff| {
                sign_context(&self.score, run.part, staff)
                    .1
                    .skip(run.first)
                    .take(count)
                    .collect()
            })
            .collect();
        (0..count)
            .flat_map(|bar| {
                needed(
                    staves
                        .iter()
                        .filter_map(|held| held.get(bar))
                        .map(|(measure, key, time)| (*measure, key, time)),
                    &tied,
                )
            })
            .map(|(note, sign)| (note, sign.is_some()))
            .collect()
    }

    /// Writes `segment`, which starts at `at` on the run's timeline and lasts
    /// `length`, into the bars it falls in.
    fn lay(
        &self,
        run: &Run,
        segment: Segment,
        at: Beats,
        length: Beats,
        laid: &mut [Vec<(Beats, Event)>],
        mint: &mut Mint<impl Iterator<Item = Id>>,
    ) -> Result<Written, LengthRefusal> {
        let zero = Beats::default();
        let mut shares = Vec::new();
        let mut from = at;
        while from < at + length {
            let rel = run.bar_of(from);
            let to = (at + length).min(run.bars[rel].end());
            if to <= from {
                return Err(LengthRefusal::NoPlace);
            }
            shares.push((rel, from - run.bars[rel].start, to - from));
            from = to;
        }
        let Some(&(first, position, share)) = shares.first() else {
            return Err(LengthRefusal::NoPlace);
        };
        let crosses = || {
            let number = self.score.parts[run.part].staves[run.staff]
                .measures
                .get(run.first + first)
                .map_or(0, |measure| measure.number);
            LengthRefusal::Crosses { number }
        };
        let mut written = Written::default();
        let mut push = |rel: usize, position: Beats, event: Event, written: &mut Written| {
            let held: &mut Vec<(Beats, Event)> = &mut laid[rel];
            written.places.push((rel, held.len()));
            held.push((position, event));
        };
        // A value that fills its bar from the start is a whole-bar rest where
        // the bar is as long as its metre.
        let fills = |value: Duration| {
            let bar = &run.bars[first];
            position == zero && share == bar.length && value.whole_notes(&bar.time) == share
        };
        match segment {
            Segment::Block(members) => {
                if shares.len() > 1 {
                    return Err(crosses());
                }
                let mut position = position;
                for member in members {
                    let length = member.whole_notes(&run.bars[first].time);
                    push(first, position, member, &mut written);
                    position += length;
                }
            }
            Segment::Sound(mut event, value) => {
                // A whole-bar rest keeps its name only where it still fills one.
                let value = value.and_then(|value| {
                    if value == Duration::Measure
                        && !(position == zero && length == run.bars[first].length)
                    {
                        filled_value(length, &run.bars[first].time)
                    } else {
                        Some(value)
                    }
                });
                if let (1, Some(value)) = (shares.len(), value) {
                    match event.as_mut() {
                        Event::Chord(chord) => chord.duration = value,
                        Event::Rest(rest) => rest.duration = value,
                    }
                    written.cut.push((*event).clone());
                    push(first, position, *event, &mut written);
                } else {
                    if matches!(*event, Event::Rest(_)) {
                        return Err(if shares.len() > 1 {
                            crosses()
                        } else {
                            LengthRefusal::NoPlace
                        });
                    }
                    let mut spelled = Vec::new();
                    for &(rel, mut position, share) in &shares {
                        let time = &run.bars[rel].time;
                        for value in
                            chord_spelling(position, share, time).ok_or(LengthRefusal::NoPlace)?
                        {
                            spelled.push((rel, position, value));
                            position += value.whole_notes(time);
                        }
                    }
                    if spelled.is_empty() {
                        return Err(LengthRefusal::NoPlace);
                    }
                    for (rel, position, piece) in pieces(&event, spelled, mint) {
                        written.cut.push(piece.clone());
                        push(rel, position, piece, &mut written);
                    }
                }
            }
            Segment::Quiet {
                spacer,
                mut directions,
                value,
            } => {
                for &(rel, mut position, share) in &shares {
                    let bar = &run.bars[rel];
                    let values = match value {
                        Some(value) if shares.len() == 1 && !fills(value) => vec![value],
                        _ => silent(bar, position, share).ok_or(LengthRefusal::NoPlace)?,
                    };
                    for value in values {
                        let mut rest = Event::Rest(silence_rest(spacer, value));
                        *rest.directions_mut() = std::mem::take(&mut directions);
                        mint.adopt(&mut rest);
                        push(rel, position, rest, &mut written);
                        position += value.whole_notes(&bar.time);
                    }
                }
            }
        }
        Ok(written)
    }
}

/// Where the events of a segment went.
#[derive(Default)]
struct Written {
    /// Each as the bar and the place in it.
    places: Vec<(usize, usize)>,
    /// The pieces of a chord or a saying rest, in order.
    cut: Vec<Event>,
}

/// The rests that spell silence in a bar, a whole-bar rest where they would be
/// all of a bar as long as its metre.
fn silent(bar: &Bar, from: Beats, length: Beats) -> Option<Vec<Duration>> {
    // In a longer bar the metre's length from the start is not the whole bar.
    if from == Beats::default() && length == bar.time.measure_length() && length != bar.length {
        return filled_value(length, &bar.time).map(|value| vec![value]);
    }
    written_rests(&bar.time, from, length)
}

/// What a unit names an event by: its notes, or the rest.
fn named_by(event: &Event) -> Vec<Id> {
    match event {
        Event::Chord(chord) => chord.notes.iter().map(|note| note.id).collect(),
        Event::Rest(rest) => vec![rest.id],
    }
}

fn voice_events(voices: &[Voice], number: u8) -> &[Event] {
    voices
        .iter()
        .find(|voice| voice.number == number)
        .map_or(&[], |voice| &voice.events)
}

/// Takes off the signs a moved chord only printed because it needed them where
/// it stood, so that they are settled anew where it stands.
fn unsign(event: &mut Event, needed: &HashMap<Id, bool>) {
    let Event::Chord(chord) = event else {
        return;
    };
    let graces = chord.graces.iter_mut().flat_map(|grace| &mut grace.notes);
    for note in graces.chain(&mut chord.notes) {
        if needed.get(&note.id) == Some(&true) {
            note.accidental = None;
            note.accidental_parentheses = false;
        }
    }
}
