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
//!
//! [`Lengths`] is the mode in which keys give one unit after another its
//! length, and a keyboard its pitch. Its current unit is what is selected.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::slice;

use otofu_engrave::staffpos;
use otofu_model::{
    Beats, Chord, Command, Direction, Duration, EditError, Event, EventAt, Id, Located, Note,
    NotePlacement, NoteValue, Pitch, QuarterForm, Rest, Spanner, SpannerKind, Step, TimeSignature,
    TupletRatio, TupletStyle, Voice, VoiceRef,
};
use serde::{Deserialize, Serialize};

use crate::change::needed;
use crate::insert::{chord_spelling, is_absorbable, parted, parts_blocks, pieces, written_rests};
use crate::keys::{Caret, ChordAddition, History, KeyEntry, KeyEvent, sign_context};
use crate::rebar::{Ends, Item, Source, continues, named};
use crate::switches::crosses;
use crate::tuplet;
use crate::{
    BarRange, Changed, Mint, Rewritten, RhythmRefusal, Session, filled_value, is_spacer,
    is_tuplet_member, mended_beams, rehomed, silence_rest,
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

/// The chords the mode's `t` tied on to, each a note of its own however one
/// value might write it with the note before.
type Apart = BTreeSet<Id>;

/// One bar of the staff on the run's timeline.
struct Bar {
    start: Beats,
    length: Beats,
    time: TimeSignature,
    /// Another voice or staff stops short of the metre, so that a whole-bar
    /// rest here would leave the bar as short as that.
    short: bool,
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

/// What happens to the first unit of a run.
#[derive(Debug, Clone, Copy)]
enum Change {
    Length(Duration),
    /// A rest of this length goes in front of it.
    RestBefore(Duration),
    /// It is taken out. It is to be silence already.
    Remove,
    /// It and the two units after it become a triplet of this value.
    Triplet(NoteValue),
    /// It is a tuplet, which is taken off, every written value kept.
    Untuplet,
}

/// One segment to write: where it starts on the run's timeline, how long it
/// lasts, and whether that is not where it stood.
struct Laying {
    segment: Segment,
    at: Beats,
    length: Beats,
    moved: bool,
}

/// A triplet made or a tuplet taken off, not yet applied.
struct Tupled {
    commands: Vec<Command>,
    /// What each member is written as: its notes, or the rest.
    members: Vec<Vec<Id>>,
    last: Option<Id>,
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
    /// The members of a tuplet made or taken off, which `unit` lists as one.
    members: Vec<Vec<Id>>,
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
        self.changing(ids, None, duration, last, &Apart::new())
    }

    /// [`Session::relength`] of just the events `unit` names. Reading forward
    /// could take in a tied note that was given its length by itself.
    fn relength_unit(
        &mut self,
        unit: &[Id],
        duration: Duration,
        last: Option<Id>,
        apart: &Apart,
    ) -> Result<Moved, LengthRefusal> {
        self.changing(unit, Some(unit), duration, last, apart)
    }

    fn changing(
        &mut self,
        ids: &[Id],
        extent: Option<&[Id]>,
        duration: Duration,
        last: Option<Id>,
        apart: &Apart,
    ) -> Result<Moved, LengthRefusal> {
        let (at, _) = self.unit_start(ids).ok_or(LengthRefusal::NoPlace)?;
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
            return self.relength_within(voice, at.event, free, extent, duration, last);
        }

        let mut mint = Mint(self.score.unminted());
        let change = Change::Length(duration);
        let plan = self.movement(at, extent, change, last, apart, &mut mint)?;
        self.moved(plan)
    }

    /// The commands that write a plan.
    fn moved(&mut self, plan: Plan) -> Result<Moved, LengthRefusal> {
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

    /// A rest of `duration` in front of the event at `at`, the rest of the run
    /// moving on by as much.
    fn rest_before(
        &mut self,
        at: EventAt,
        duration: Duration,
        last: Option<Id>,
        apart: &Apart,
    ) -> Result<Moved, LengthRefusal> {
        let voice = self.voice_at(at);
        let number = voice.number;
        if self.free_at(at.part, at.staff, at.measure) {
            // The bar just grows.
            let mut rest = Event::Rest(Rest::new(duration));
            Mint(self.score.unminted()).adopt(&mut rest);
            let unit = vec![rest.id()];
            let insert = Command::InsertEvent {
                voice: VoiceRef {
                    measure: self.score.parts[at.part].staves[at.staff].measures[at.measure].id,
                    number,
                },
                after: at
                    .event
                    .checked_sub(1)
                    .map(|before| voice.events[before].id()),
                event: rest,
            };
            return Ok(Moved {
                commands: self.mended(vec![insert]),
                unit,
                last,
            });
        }
        let extent = self.names(&self.unit_from(at, apart));
        let mut mint = Mint(self.score.unminted());
        let change = Change::RestBefore(duration);
        let plan = self.movement(at, Some(&extent), change, last, apart, &mut mint)?;
        self.moved(plan)
    }

    /// What takes the unit out: its notes made rests, as anywhere, and then
    /// that much silence removed, leaving no unit. `None` where nothing would
    /// move.
    fn removal_of(
        &mut self,
        unit: &[EventAt],
        chords: &[Id],
        last: Option<Id>,
        apart: &Apart,
    ) -> Result<Option<Moved>, LengthRefusal> {
        let Some(&at) = unit.first() else {
            return Ok(None);
        };
        let number = self.voice_at(at).number;
        // Silence with no note after it in its run.
        if chords.is_empty()
            && unit.iter().all(|&at| self.quiet_at(at))
            && let Some((run, _)) = self.run(at, number, last)
            && run.items[unit.len().min(run.items.len())..]
                .iter()
                .all(|item| run.quiet(&item.event))
        {
            return Ok(None);
        }
        let mut commands = if chords.is_empty() {
            Vec::new()
        } else {
            self.rest_toggle(chords).ok_or(LengthRefusal::NoPlace)?
        };
        let mut mint = Mint(self.score.unminted());
        let mut rests = Vec::new();
        for command in &mut commands {
            if let Command::InsertEvent { event, .. } = command {
                mint.adopt(event);
                rests.push(event.id());
            }
        }
        if chords.is_empty() {
            rests = self.names(unit);
        }

        if self.free_at(at.part, at.staff, at.measure) {
            // The bar just shrinks, but a voice is not left with nothing.
            if self.voice_at(at).events.len() > unit.len() {
                commands.extend(rests.iter().map(|&id| Command::RemoveEvent { id }));
            }
            return Ok(Some(Moved {
                commands: self.bars_with_lines(commands, &HashMap::new()),
                unit: Vec::new(),
                last,
            }));
        }
        // An end named by what is now a rest ends the run at that rest.
        let gone = last.is_none_or(|id| {
            self.event_place(id)
                .is_some_and(|there| unit.contains(&there))
        });
        let last = if gone { rests.last().copied() } else { last };
        let (moved, last) = self
            .planned(&commands, |silent| {
                let mut mint = Mint(silent.score.unminted());
                let plan =
                    silent.movement(at, Some(&rests), Change::Remove, last, apart, &mut mint)?;
                Ok((silent.rewrite(&plan.voices, plan.spanners), plan.last))
            })
            .map_err(|_| LengthRefusal::NoPlace)??;
        commands.extend(moved);
        Ok(Some(Moved {
            commands: self.bars_with_lines(commands, &HashMap::new()),
            unit: Vec::new(),
            last,
        }))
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
        extent: Option<&[Id]>,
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
        let run = if let Some(extent) = extent {
            voice.events[index..]
                .iter()
                .rposition(|held| held.ids().iter().any(|id| extent.contains(id)))
                .map_or(1, |found| found + 1)
        } else if free && silent(event) && !is_tuplet_member(event) {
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
                short: self.short_beside(at.part, at.staff, measure, number),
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

    fn curve_ends(&self, part: usize) -> Ends {
        let mut ends = Ends::new();
        for curve in &self.score.parts[part].spanners {
            let (kind, from, to) = (curve.kind, curve.from, curve.to);
            ends.entry(from).or_default().push((kind, true, to));
            ends.entry(to).or_default().push((kind, false, from));
        }
        ends
    }

    /// The bars of the run as `rebar` reads them.
    fn run_source(&self, run: &Run) -> Option<Source<'_>> {
        let measures = &self.score.parts[run.part].staves[run.staff].measures;
        Some(Source {
            part: run.part,
            old: &measures[run.first..run.first + run.bars.len()],
            times: run.bars.iter().map(|bar| bar.time.clone()).collect(),
            entering: self.in_force(run.part, run.staff, run.first)?,
        })
    }

    /// Whether the voices of a bar other than the named one say it is shorter
    /// than its metre.
    fn short_beside(&self, part: usize, staff: usize, measure: usize, number: u8) -> bool {
        let mut longest = Beats::default();
        let mut metre = Beats::default();
        for (at_part, held) in self.score.parts.iter().enumerate() {
            for (at_staff, held) in held.staves.iter().enumerate() {
                let (Some(written), Some(force)) = (
                    held.measures.get(measure),
                    self.in_force(at_part, at_staff, measure),
                ) else {
                    continue;
                };
                metre = metre.max(force.time.measure_length());
                let own = (at_part, at_staff) == (part, staff);
                for voice in written.voices.iter().filter(|voice| {
                    !(own && voice.number == number)
                        && !matches!(voice.events.as_slice(), [Event::Rest(rest)] if rest.duration == Duration::Measure)
                }) {
                    longest = longest.max(voice.length(&force.time));
                }
            }
        }
        longest > Beats::default() && longest < metre
    }

    /// How many items from `from` on make one unit. Silence does not run on to
    /// the item `quiet_to`, nor a note on to one of `apart`.
    fn unit_length(
        &self,
        run: &Run,
        source: &Source,
        ends: &Ends,
        from: usize,
        quiet_to: usize,
        apart: &Apart,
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
            && !apart.contains(&next.event.id())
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
        extent: Option<&[Id]>,
        change: Change,
        last: Option<Id>,
        apart: &Apart,
        mint: &mut Mint<impl Iterator<Item = Id>>,
    ) -> Result<Plan, LengthRefusal> {
        const NOWHERE: LengthRefusal = LengthRefusal::NoPlace;
        let number = self.voice_at(at).number;
        let (mut run, until) = self.run(at, number, last).ok_or(NOWHERE)?;
        let measures = &self.score.parts[run.part].staves[run.staff].measures;
        let zero = Beats::default();

        let ends = self.curve_ends(run.part);
        let source = self.run_source(&run).ok_or(NOWHERE)?;

        let mut changed = match extent {
            Some(extent) => {
                1 + run
                    .items
                    .iter()
                    .rposition(|item| item.event.ids().iter().any(|id| extent.contains(id)))
                    .ok_or(NOWHERE)?
            }
            None => self.unit_length(&run, &source, &ends, 0, run.items.len(), apart),
        };
        // A triplet takes in the two units after the first.
        let triplet = match change {
            Change::Triplet(_) => {
                let spans = self.triplet_spans(&run, &source, &ends, changed, apart)?;
                changed = spans[2].end;
                Some(spans)
            }
            _ => None,
        };
        // The last item of the run: the one named, or the last that is not
        // silence.
        let end = until
            .or_else(|| run.items.iter().rposition(|item| !run.quiet(&item.event)))
            .unwrap_or(0)
            .max(changed - 1);
        let mut units: Vec<Range<usize>> = std::iter::once(0..changed).collect();
        let mut next = changed;
        while next <= end {
            let length = self.unit_length(&run, &source, &ends, next, end + 1, apart);
            units.push(next..next + length);
            next += length;
        }
        let end = next - 1;

        let had = run.end_of(changed - 1) - run.items[0].at;
        // How long the unit, or the rest before it, comes to be, and by how
        // much that moves what follows.
        let (new_length, delta) = match change {
            Change::Length(duration) => {
                let length = duration.whole_notes(&run.bars[0].time);
                (length, length - had)
            }
            Change::RestBefore(duration) => {
                let length = duration.whole_notes(&run.bars[0].time);
                (length, length)
            }
            Change::Remove => (zero, -had),
            Change::Triplet(value) => {
                let one = Duration::new(value).whole_notes(&run.bars[0].time);
                // What a silence has beyond one member stays behind the
                // triplet, where there is music to keep it from.
                let follows = run.items[changed..]
                    .iter()
                    .any(|item| !run.quiet(&item.event));
                let spare: Beats = triplet
                    .iter()
                    .flatten()
                    .filter(|span| follows && run.quiet(&run.items[span.start].event))
                    .map(|span| run.end_of(span.end - 1) - run.items[span.start].at - one)
                    .filter(|&over| over > zero)
                    .sum();
                let length = one * Beats::from_integer(2) + spare;
                (length, length - had)
            }
            Change::Untuplet => {
                let time = &run.bars[0].time;
                let length = run.items[..changed]
                    .iter()
                    .map(|item| plain(item.event.duration()).whole_notes(time))
                    .sum();
                (length, length - had)
            }
        };
        let reshaped = matches!(change, Change::Triplet(_) | Change::Untuplet);
        if delta == zero && !reshaped {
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
                members: Vec::new(),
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
                    let short =
                        measure < len && self.short_beside(run.part, run.staff, measure, number);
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
                        short,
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
        let mut members = Vec::new();
        let mut stands = None;
        // What each note needed printed where it was.
        let before = self.signs_needed(&run, rewritten.min(scanned));

        let mut reached = run.items[0].at;
        // A clef change of what is taken out, and where it stood.
        let mut clef = None;
        if let Change::RestBefore(duration) = change {
            let rest = Segment::Quiet {
                spacer: false,
                directions: Vec::new(),
                value: Some(duration),
            };
            let written = self.lay(&run, rest, reached, new_length, &mut laid, mint)?;
            for (bar, place) in written.places {
                unit.extend(named_by(&laid[bar][place].1));
            }
        }
        for (order, span) in units.iter().enumerate() {
            let head = &run.items[span.start];
            let length = run.end_of(span.end - 1) - head.at;
            // The unit that takes the new length, and those that keep theirs
            // and move.
            let resized = order == 0 && matches!(change, Change::Length(_));
            let taken = order == 0 && matches!(change, Change::Remove);
            let moved = !resized && !taken;
            let shift = if resized { zero } else { delta };
            let remade = order == 0 && reshaped;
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
            if taken {
                // What hung on it comes to hang on what moves into its place.
                let was = run.position(span.start);
                for event in &events {
                    stays.push((head.bar, was, event.directions().to_vec()));
                    if let Some(change) = event.clef_change() {
                        clef = Some((head.bar, was, change));
                    }
                }
                continue;
            }

            let layings = match change {
                Change::Triplet(value) if remade => {
                    let spans = triplet.as_ref().ok_or(NOWHERE)?;
                    let one = Duration::new(value).whole_notes(&run.bars[0].time);
                    let block = triplet_of(&run, spans, value, &ends, &mut joined);
                    let span = one * Beats::from_integer(2);
                    let mut layings = vec![Laying {
                        segment: Segment::Block(block),
                        at: head.at,
                        length: span,
                        moved: false,
                    }];
                    if new_length > span {
                        layings.push(Laying {
                            segment: Segment::Quiet {
                                spacer: false,
                                directions: Vec::new(),
                                value: None,
                            },
                            at: head.at + span,
                            length: new_length - span,
                            moved: false,
                        });
                    }
                    layings
                }
                Change::Untuplet if remade => untupled(&run, events),
                _ => {
                    let segment = if run.quiet(&head.event) {
                        Segment::Quiet {
                            spacer: events
                                .iter()
                                .all(|event| matches!(event, Event::Rest(rest) if !rest.visible)),
                            directions: travels,
                            value: match change {
                                Change::Length(duration) if resized => Some(duration),
                                _ => None,
                            },
                        }
                    } else if is_tuplet_member(&head.event)
                        || self.paired(&source, &run, span.start)
                    {
                        Segment::Block(events)
                    } else {
                        let value = if let (true, Change::Length(duration)) = (resized, change) {
                            Some(duration)
                        } else if span.len() == 1 {
                            Some(head.event.duration())
                        } else {
                            filled_value(length, &run.bars[head.bar].time)
                        };
                        let whole = one_event(events, travels, &ends, &mut joined);
                        Segment::Sound(Box::new(whole), value)
                    };
                    vec![Laying {
                        segment,
                        at: head.at + shift,
                        length: if resized { new_length } else { length },
                        moved,
                    }]
                }
            };

            for (laying, one) in layings.into_iter().enumerate() {
                let written = self.lay(&run, one.segment, one.at, one.length, &mut laid, mint)?;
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
                let mut names = Vec::new();
                for (bar, place) in &written.places {
                    let event = &mut laid[*bar][*place].1;
                    if one.moved {
                        unsign(event, &before);
                        started.extend(event.ids());
                    }
                    ended.extend(event.ids());
                    if resized {
                        unit.extend(named_by(event));
                    }
                    names.push(named_by(event));
                    if !run.quiet(event) {
                        stands = Some(event.id());
                    }
                }
                // Each place of a triplet is a member; a member taken out of
                // a tuplet may be cut into several.
                match change {
                    Change::Triplet(_) if remade && laying == 0 => members.extend(names),
                    Change::Untuplet if remade => members.push(names.concat()),
                    _ => {}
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
        if let Some((rel, was, change)) = clef
            && let Some(held) = laid.get_mut(rel)
            && let Some((_, event)) = held.iter_mut().rfind(|(start, _)| *start <= was)
            && event.clef_change().is_none()
        {
            *event.clef_change_mut() = Some(change);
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
        // A line may end on a rest taken out. The engraver reads an octave line
        // over chords only, so moving the end to one would change pitches.
        if matches!(change, Change::Remove) {
            let gone: HashSet<Id> = run.items[..changed]
                .iter()
                .map(|item| item.event.id())
                .collect();
            curves.retain(|curve| !gone.contains(&curve.from) && !gone.contains(&curve.to));
        }
        curves.extend(ties.into_iter().map(|(from, to)| Spanner {
            id: mint.id(),
            ..Spanner::new(SpannerKind::Tie, from, to)
        }));

        if reshaped {
            unit = members.concat();
        }
        Ok(Plan {
            blank,
            voices,
            spanners,
            last: stands.or_else(|| unit.last().copied()),
            unit,
            members,
        })
    }

    /// The items of the three units of a triplet, the first of which ends
    /// before the item `first`.
    fn triplet_spans(
        &self,
        run: &Run,
        source: &Source,
        ends: &Ends,
        first: usize,
        apart: &Apart,
    ) -> Result<[Range<usize>; 3], LengthRefusal> {
        let mut spans = [0..first, 0..0, 0..0];
        for member in 1..3 {
            let from = spans[member - 1].end;
            if from >= run.items.len() {
                return Err(LengthRefusal::NotATuplet);
            }
            let length = self.unit_length(run, source, ends, from, run.items.len(), apart);
            spans[member] = from..from + length;
        }
        let taken = &run.items[..spans[2].end];
        let unfit = taken.iter().enumerate().any(|(index, item)| {
            is_tuplet_member(&item.event)
                || is_spacer(&item.event)
                || self.paired(source, run, index)
        });
        // A voice that stops short of its bar leaves a gap the tuplet cannot
        // close.
        let apart = taken
            .windows(2)
            .any(|pair| pair[0].at + pair[0].length != pair[1].at);
        if unfit || apart {
            return Err(LengthRefusal::NotATuplet);
        }
        Ok(spans)
    }

    /// What makes the unit and the two after it one triplet of its value.
    fn tripled(
        &mut self,
        unit: &[EventAt],
        last: Option<Id>,
        apart: &Apart,
    ) -> Result<Tupled, LengthRefusal> {
        const NOT: LengthRefusal = LengthRefusal::NotATuplet;
        let first = *unit.first().ok_or(NOT)?;
        let Some((value, 0)) = self.unit_value(unit) else {
            return Err(NOT);
        };
        if self.free_at(first.part, first.staff, first.measure) {
            // The bar grows or shrinks, so the next two events just take the
            // value.
            let events = &self.voice_at(first).events;
            let taken = events.get(first.event..first.event + 3).ok_or(NOT)?;
            if unit.len() > 1 || taken.iter().any(is_spacer) {
                return Err(NOT);
            }
            let duration = Duration::new(value);
            let ids: Vec<Id> = taken.iter().map(Event::id).collect();
            let members = taken.iter().map(named_by).collect();
            let mut commands: Vec<Command> = taken
                .iter()
                .filter(|event| event.duration() != duration)
                .map(|event| Command::SetDuration {
                    event: event.id(),
                    duration,
                })
                .collect();
            let made = self
                .planned(&commands, |set| set.make_tuplet(&ids, TRIPLET, None))
                .map_err(|_| NOT)?
                .map_err(|_| NOT)?;
            commands.extend(made);
            return Ok(Tupled {
                commands,
                members,
                last,
            });
        }
        let extent = self.names(unit);
        let mut mint = Mint(self.score.unminted());
        let change = Change::Triplet(value);
        let plan = self.movement(first, Some(&extent), change, last, apart, &mut mint)?;
        let members = plan.members.clone();
        let moved = self.moved(plan)?;
        Ok(Tupled {
            commands: moved.commands,
            members,
            last: moved.last,
        })
    }

    /// What takes off the tuplet whose members are `block`.
    fn taken_off(
        &mut self,
        block: &[EventAt],
        last: Option<Id>,
        apart: &Apart,
    ) -> Result<Tupled, LengthRefusal> {
        const NOT: LengthRefusal = LengthRefusal::NotATuplet;
        let first = *block.first().ok_or(NOT)?;
        let voice = self.voice_at(first);
        let events = &voice.events[first.event..first.event + block.len()];
        if voice.tremolo_pair_of(first.event).is_some()
            || events
                .iter()
                .any(|event| event.duration().tuplet().is_none())
        {
            return Err(NOT);
        }
        if self.free_at(first.part, first.staff, first.measure) {
            let members = events.iter().map(named_by).collect();
            let mut commands = Vec::new();
            for event in events {
                commands.push(Command::SetDuration {
                    event: event.id(),
                    duration: plain(event.duration()),
                });
                let flagged = match event {
                    Event::Chord(chord) => chord.tuplet_start || chord.tuplet_stop,
                    Event::Rest(rest) => rest.tuplet_start || rest.tuplet_stop,
                };
                if flagged {
                    commands.push(Command::SetTuplet {
                        event: event.id(),
                        start: false,
                        stop: false,
                    });
                }
            }
            return Ok(Tupled {
                commands: self.mended(commands),
                members,
                last,
            });
        }
        let extent = self.names(block);
        let mut mint = Mint(self.score.unminted());
        let change = Change::Untuplet;
        let plan = self.movement(first, Some(&extent), change, last, apart, &mut mint)?;
        let members = plan.members.clone();
        let moved = self.moved(plan)?;
        Ok(Tupled {
            commands: moved.commands,
            members,
            last: moved.last,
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
        let drums = self.score.parts[run.part].staves[run.staff].drum_bars();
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
            .filter(|&bar| drums.get(run.first + bar) != Some(&true))
            .flat_map(|bar| {
                needed(
                    staves
                        .iter()
                        .filter_map(|held| held.get(bar))
                        .map(|(measure, key, time)| (*measure, key, time)),
                    &tied,
                    // Only whether a sign is needed is kept, which no form
                    // changes.
                    QuarterForm::default(),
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

/// How the mode finds its way through a voice. An [`EventAt`] here stands for
/// its voice by number, which may sit at another index in the next bar.
impl Session {
    /// The event an id names, or names a note or a grace of.
    fn event_holding(&self, id: Id) -> Option<EventAt> {
        match self.score.locate(id)? {
            Located::Grace { event, .. } | Located::GraceNote { event, .. } => Some(event),
            _ => self.event_place(id),
        }
    }

    fn is_grace(&self, id: Id) -> bool {
        matches!(
            self.score.locate(id),
            Some(Located::Grace { .. } | Located::GraceNote { .. })
        )
    }

    /// The events `ids` name in the voice of the earliest, in score order.
    fn events_named(&self, ids: &[Id]) -> Vec<EventAt> {
        let mut found: Vec<EventAt> = ids
            .iter()
            .filter_map(|&id| self.event_holding(id))
            .collect();
        found.sort_unstable_by_key(|at| (at.part, at.staff, at.measure, at.event));
        found.dedup();
        if let Some(&first) = found.first() {
            found.retain(|&at| self.same_voice(at, first));
        }
        found
    }

    fn names(&self, unit: &[EventAt]) -> Vec<Id> {
        unit.iter()
            .filter_map(|&at| self.score.event(at))
            .flat_map(named_by)
            .collect()
    }

    fn voice_at(&self, at: EventAt) -> &Voice {
        &self.score.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice]
    }

    fn same_voice(&self, a: EventAt, b: EventAt) -> bool {
        (a.part, a.staff) == (b.part, b.staff) && self.voice_at(a).number == self.voice_at(b).number
    }

    fn free_at(&self, part: usize, staff: usize, measure: usize) -> bool {
        self.in_force(part, staff, measure)
            .is_some_and(|force| matches!(force.time, TimeSignature::Free))
    }

    /// Whether an event is silence alone.
    fn quiet_at(&self, at: EventAt) -> bool {
        self.score.event(at).is_some_and(|event| {
            is_absorbable(event)
                && !self.score.parts[at.part]
                    .spanners
                    .iter()
                    .any(|spanner| spanner.from == event.id() || spanner.to == event.id())
        })
    }

    /// Whether a bar ends a run in the voice of `at`: it is in free time, or
    /// has nothing but silence there.
    fn bare(&self, at: EventAt, measure: usize) -> bool {
        let number = self.voice_at(at).number;
        let voices = &self.score.parts[at.part].staves[at.staff].measures[measure].voices;
        self.free_at(at.part, at.staff, measure)
            || voices
                .iter()
                .position(|voice| voice.number == number)
                .is_none_or(|voice| {
                    (0..voices[voice].events.len()).all(|event| {
                        self.quiet_at(EventAt {
                            measure,
                            voice,
                            event,
                            ..at
                        })
                    })
                })
    }

    /// The event before or after `at` in its voice, over bars that lack it.
    fn beside(&self, at: EventAt, forward: bool) -> Option<EventAt> {
        let event = if forward {
            Some(at.event + 1).filter(|&event| event < self.voice_at(at).events.len())
        } else {
            at.event.checked_sub(1)
        };
        if let Some(event) = event {
            return Some(EventAt { event, ..at });
        }
        let measures = &self.score.parts[at.part].staves[at.staff].measures;
        let number = self.voice_at(at).number;
        let held = |measure: usize| {
            let voices = &measures[measure].voices;
            let voice = voices
                .iter()
                .position(|voice| voice.number == number && !voice.events.is_empty())?;
            let event = if forward {
                0
            } else {
                voices[voice].events.len() - 1
            };
            Some(EventAt {
                measure,
                voice,
                event,
                ..at
            })
        };
        if forward {
            (at.measure + 1..measures.len()).find_map(held)
        } else {
            (0..at.measure).rev().find_map(held)
        }
    }

    /// [`Session::beside`], passing spacers and what the view does not draw.
    fn shown_beside(&self, at: EventAt, forward: bool) -> Option<EventAt> {
        let mut at = self.beside(at, forward)?;
        while self.score.event(at).is_some_and(is_spacer) || self.not_drawn(at) {
            at = self.beside(at, forward)?;
        }
        Some(at)
    }

    /// The first chord after `at` in its voice, over rests and empty bars.
    fn chord_after(&self, at: EventAt) -> Option<EventAt> {
        let mut next = self.shown_beside(at, true);
        while let Some(at) = next
            && !matches!(self.score.event(at), Some(Event::Chord(_)))
        {
            next = self.shown_beside(at, true);
        }
        next
    }

    /// Whether a tie leads from a note of the chord at `from` to one of the
    /// chord at `to`.
    fn tied(&self, from: EventAt, to: EventAt) -> bool {
        let (Some(Event::Chord(first)), Some(Event::Chord(later))) =
            (self.score.event(from), self.score.event(to))
        else {
            return false;
        };
        self.score.parts[from.part].spanners.iter().any(|tie| {
            tie.kind == SpannerKind::Tie
                && first.notes.iter().any(|note| note.id == tie.from)
                && later.notes.iter().any(|note| note.id == tie.to)
        })
    }

    /// The chords tied to the one at `at`, both ways, and itself.
    fn tied_chain(&self, at: EventAt) -> Vec<EventAt> {
        let mut head = at;
        while let Some(before) = self.beside(head, false)
            && self.tied(before, head)
        {
            head = before;
        }
        let mut chain = vec![head];
        while let Some(&end) = chain.last()
            && let Some(next) = self.beside(end, true)
            && self.tied(end, next)
        {
            chain.push(next);
        }
        chain
    }

    /// The chords a key is for at `at`: those tied to it, and those of `unit`
    /// that go on from them with another instrument, where the note is struck
    /// again and no tie stands.
    fn struck_chain(&self, at: EventAt, unit: &[EventAt]) -> Vec<EventAt> {
        let mut chain = self.tied_chain(at);
        while let Some(&end) = chain.last()
            && let Some(next) = self.beside(end, true)
            && unit.contains(&next)
            && crosses(&self.score.parts[end.part], end.measure, next.measure)
            && matches!(self.score.event(next), Some(Event::Chord(_)))
        {
            chain.extend(self.tied_chain(next));
        }
        chain
    }

    /// The unit that starts at `at`, as going right reads it.
    fn unit_from(&self, at: EventAt, apart: &Apart) -> Vec<EventAt> {
        let voice = self.voice_at(at);
        if let Some((first, second)) = voice.tremolo_pair_of(at.event) {
            return [first, second]
                .map(|event| EventAt { event, ..at })
                .to_vec();
        }
        if is_tuplet_member(&voice.events[at.event]) {
            return vec![at];
        }
        if self.free_at(at.part, at.staff, at.measure) {
            let silent = (at.event..voice.events.len())
                .take_while(|&event| self.quiet_at(EventAt { event, ..at }))
                .count();
            return (at.event..at.event + silent.max(1))
                .map(|event| EventAt { event, ..at })
                .collect();
        }
        let number = voice.number;
        let Some((run, _)) = self.run(at, number, None) else {
            return vec![at];
        };
        let Some(source) = self.run_source(&run) else {
            return vec![at];
        };
        let ends = self.curve_ends(at.part);
        let length = self.unit_length(&run, &source, &ends, 0, run.items.len(), apart);
        let measures = &self.score.parts[at.part].staves[at.staff].measures;
        run.items[..length]
            .iter()
            .zip(&run.places)
            .filter_map(|(item, &event)| {
                let measure = run.first + item.bar;
                let voice = measures[measure]
                    .voices
                    .iter()
                    .position(|voice| voice.number == number)?;
                Some(EventAt {
                    measure,
                    voice,
                    event,
                    ..at
                })
            })
            .collect()
    }

    /// The unit `at` is in, as a click or a move to the left reads it: a tied
    /// pair one value could write is one, as on the page it cannot be told from
    /// a note a barline cut.
    fn unit_over(&self, at: EventAt, apart: &Apart) -> Vec<EventAt> {
        let voice = self.voice_at(at);
        if let Some((event, _)) = voice.tremolo_pair_of(at.event) {
            return self.unit_from(EventAt { event, ..at }, apart);
        }
        if is_tuplet_member(&voice.events[at.event]) {
            return vec![at];
        }
        let free = |measure| self.free_at(at.part, at.staff, measure);
        let quiet = self.quiet_at(at);
        let joined = |from: EventAt, to: EventAt| {
            if quiet {
                // Silence runs on through bars that have music, not into those
                // between one run and the next.
                self.quiet_at(from)
                    && (from.measure == to.measure
                        || from.measure + 1 == to.measure
                            && !free(from.measure)
                            && !free(to.measure)
                            && !self.bare(from, from.measure)
                            && !self.bare(to, to.measure))
            } else {
                let (Some(Event::Chord(first)), Some(Event::Chord(later))) =
                    (self.score.event(from), self.score.event(to))
                else {
                    return false;
                };
                from.measure + 1 >= to.measure
                    && !free(from.measure)
                    && !apart.contains(&later.id)
                    && self.score.parts[at.part].spanners.iter().any(|tie| {
                        tie.kind == SpannerKind::Tie
                            && first.notes.iter().any(|note| note.id == tie.from)
                            && later.notes.iter().any(|note| note.id == tie.to)
                    })
            }
        };
        let mut head = at;
        while let Some(before) = self.beside(head, false)
            && joined(before, head)
        {
            head = before;
        }
        // Read forward from the earliest it might start at, until it is reached.
        loop {
            let unit = self.unit_from(head, apart);
            let reached = unit
                .last()
                .is_none_or(|end| (end.measure, end.event) >= (at.measure, at.event));
            match unit.last().and_then(|&end| self.beside(end, true)) {
                Some(next) if !reached => head = next,
                _ => return unit,
            }
        }
    }

    /// Whether events that were a unit still are: an edit made otherwise may
    /// have parted them, and a change would then join two notes into one.
    fn one_unit(&self, unit: &[EventAt], apart: &Apart) -> bool {
        let Some(&first) = unit.first() else {
            return false;
        };
        if unit.len() == 1 {
            return true;
        }
        if !unit
            .windows(2)
            .all(|pair| self.beside(pair[0], true) == Some(pair[1]))
        {
            return false;
        }
        if unit.iter().all(|&at| self.quiet_at(at))
            || self.voice_at(first).tremolo_pair_of(first.event).is_some()
        {
            return true;
        }
        let Some((run, _)) = self.run(first, self.voice_at(first).number, None) else {
            return false;
        };
        let Some(source) = self.run_source(&run) else {
            return false;
        };
        let ends = self.curve_ends(first.part);
        run.items.get(..unit.len()).is_some_and(|items| {
            items.windows(2).all(|pair| {
                continues(&pair[0], &pair[1], &source, &ends)
                    && !apart.contains(&pair[1].event.id())
            })
        })
    }

    /// The value a unit shows as a whole, with its dots.
    fn unit_value(&self, unit: &[EventAt]) -> Option<(NoteValue, u8)> {
        let first = *unit.first()?;
        let time = self.in_force(first.part, first.staff, first.measure)?.time;
        let written = match (unit.len(), self.score.event(first)?.duration()) {
            (1, written @ Duration::Written { .. }) => written,
            _ => {
                let mut length = Beats::default();
                for &at in unit {
                    let event = self.score.event(at)?;
                    length += if event.duration() == Duration::Measure {
                        self.bar_end(at.measure)
                    } else {
                        event.whole_notes(&self.in_force(at.part, at.staff, at.measure)?.time)
                    };
                }
                filled_value(length, &time)?
            }
        };
        match written {
            Duration::Written { value, dots, .. } => Some((value, dots)),
            _ => None,
        }
    }

    /// The event that ends the run of a unit: `kept` where that is at or after
    /// it, else found anew from it. Never before the unit's own end.
    fn end_of_run(&self, unit: &[EventAt], kept: Option<Id>) -> Option<Id> {
        let (&first, &last) = (unit.first()?, unit.last()?);
        let own = self.score.event(last)?.id();
        let after_own = |at: EventAt| (at.measure, at.event) >= (last.measure, last.event);
        let kept = kept.and_then(|id| Some((id, self.event_place(id)?)));
        match kept {
            Some((id, there))
                if self.same_voice(there, first)
                    && (there.measure, there.event) >= (first.measure, first.event) =>
            {
                Some(if after_own(there) { id } else { own })
            }
            _ => {
                let (run, _) = self.run(first, self.voice_at(first).number, None)?;
                let found = run
                    .items
                    .iter()
                    .rfind(|item| !run.quiet(&item.event))
                    .map(|item| item.event.id());
                found
                    .filter(|&id| self.event_place(id).is_some_and(after_own))
                    .or(Some(own))
            }
        }
    }

    /// Whether `unit` reaches the end of its run.
    fn ends_run(&self, unit: &[EventAt], last: Option<Id>) -> bool {
        match (unit.last(), last.and_then(|id| self.event_place(id))) {
            (Some(end), Some(last)) => (last.measure, last.event) <= (end.measure, end.event),
            _ => true,
        }
    }

    /// `kept`, unless a bar that ends a run stands between the two moments.
    fn kept_over(&self, kept: Option<Id>, a: EventAt, b: EventAt) -> Option<Id> {
        let (from, to) = (a.measure.min(b.measure), a.measure.max(b.measure));
        kept.filter(|_| self.same_voice(a, b) && !(from..=to).any(|measure| self.bare(b, measure)))
    }

    /// The notes to sound on coming to a unit: those of its first piece.
    fn sounded(&self, unit: &[Id]) -> Vec<Id> {
        let first = unit.first().and_then(|&id| self.event_holding(id));
        match first.and_then(|at| self.score.event(at)) {
            Some(Event::Chord(chord)) => chord.notes.iter().map(|note| note.id).collect(),
            _ => Vec::new(),
        }
    }
}

const TRIPLET: TupletRatio = TupletRatio::new(3, 2);

/// A duration without its tuplet ratio.
fn plain(duration: Duration) -> Duration {
    match duration {
        Duration::Written { value, dots, .. } => Duration::dotted(value, dots),
        other => other,
    }
}

/// The pieces of a unit as one event, which takes the `directions` given.
fn one_event(
    mut pieces: Vec<Event>,
    directions: Vec<Direction>,
    ends: &Ends,
    joined: &mut HashMap<Id, Id>,
) -> Event {
    let mut whole = pieces.remove(0);
    *whole.directions_mut() = directions;
    if let Event::Chord(first) = &mut whole {
        // The later pieces stand for notes of the first, matched by the ties
        // between them.
        let mut tied: Vec<Id> = first.notes.iter().map(|note| note.id).collect();
        for piece in &pieces {
            let Event::Chord(piece) = piece else {
                continue;
            };
            joined.insert(piece.id, first.id);
            for (note, reached) in first.notes.iter().zip(&mut tied) {
                if let Some(&(.., to)) = named(ends, *reached)
                    .iter()
                    .find(|&&(kind, starts, _)| kind == SpannerKind::Tie && starts)
                {
                    joined.insert(to, note.id);
                    *reached = to;
                }
            }
        }
        if let Some(Event::Chord(tail)) = pieces.pop() {
            first.fermata = tail.fermata;
            first.articulations.extend(
                tail.articulations
                    .into_iter()
                    .filter(|mark| mark.follows_the_note()),
            );
        }
    }
    whole
}

fn set_tuplet(event: &mut Event, duration: Duration, start: bool, stop: bool) {
    match event {
        Event::Chord(chord) => {
            chord.duration = duration;
            (chord.tuplet_start, chord.tuplet_stop) = (start, stop);
            chord.tuplet_style = TupletStyle::default();
        }
        Event::Rest(rest) => {
            rest.duration = duration;
            (rest.tuplet_start, rest.tuplet_stop) = (start, stop);
            rest.tuplet_style = TupletStyle::default();
        }
    }
}

/// The members of a triplet of `value` made of the items in `spans`. A silence
/// gives one rest.
fn triplet_of(
    run: &Run,
    spans: &[Range<usize>; 3],
    value: NoteValue,
    ends: &Ends,
    joined: &mut HashMap<Id, Id>,
) -> Vec<Event> {
    let duration = Duration::new(value).with_tuplet(TRIPLET);
    spans
        .iter()
        .enumerate()
        .map(|(member, span)| {
            let items = &run.items[span.clone()];
            let at = items[0].at;
            let directions = items
                .iter()
                .flat_map(|item| rehomed(item.event.directions().to_vec(), item.at, at))
                .collect();
            let pieces = items.iter().map(|item| item.event.clone()).collect();
            let mut event = one_event(pieces, directions, ends, joined);
            set_tuplet(&mut event, duration, member == 0, member == 2);
            event
        })
        .collect()
}

/// The members of a tuplet, the events of the first items of the run, each to
/// be written at its plain value.
fn untupled(run: &Run, members: Vec<Event>) -> Vec<Laying> {
    let mut at = run.items[0].at;
    members
        .into_iter()
        .enumerate()
        .map(|(member, mut event)| {
            let duration = plain(event.duration());
            set_tuplet(&mut event, duration, false, false);
            let length = duration.whole_notes(&run.bars[0].time);
            let segment = if run.quiet(&event) {
                Segment::Quiet {
                    spacer: matches!(&event, Event::Rest(rest) if !rest.visible),
                    directions: std::mem::take(event.directions_mut()),
                    value: Some(duration),
                }
            } else {
                Segment::Sound(Box::new(event), Some(duration))
            };
            let laying = Laying {
                segment,
                at,
                length,
                moved: member > 0,
            };
            at += length;
            laying
        })
        .collect()
}

/// The one note a played key makes of the notes of a chord or grace, under the
/// first one's id. A note already at that pitch is kept as it is written.
fn repitched(held: &[Note], key: &Note) -> Note {
    let first = &held[0];
    let note = match held.iter().find(|note| note.placement == key.placement) {
        Some(same) => same.clone(),
        None => Note {
            placement: key.placement,
            // A drum is written with its own head.
            head: match key.placement {
                NotePlacement::Unpitched { .. } => key.head,
                NotePlacement::Pitched(_) => first.head,
            },
            accidental: None,
            accidental_parentheses: false,
            ..first.clone()
        },
    };
    Note {
        id: first.id,
        ..note
    }
}

/// Rests made one note, not yet applied.
struct Sounded {
    commands: Vec<Command>,
    /// The notes of its pieces.
    notes: Vec<Id>,
    /// The rests that are gone, and the piece that ends the note.
    removed: Vec<Id>,
    last: Id,
}

/// What a played key does to the notes of the chords it is for.
#[derive(Clone, Copy)]
enum Struck {
    /// They become its one note.
    Replaces,
    /// Its note joins them, the key before it being held.
    Joins,
}

/// What the keys of a keyboard write.
impl Session {
    /// The commands of `voices` and `spanners`, or `None` where a staff stops
    /// short of a bar they are in, which `rewrite` cannot replace.
    fn rewritten(&self, voices: &[Rewritten], spanners: Vec<Vec<Spanner>>) -> Option<Vec<Command>> {
        let end = voices.iter().map(|voice| voice.measure + 1).max()?;
        let staves = self.score.parts.iter().flat_map(|part| &part.staves);
        staves
            .into_iter()
            .all(|staff| staff.measures.len() >= end)
            .then(|| self.rewrite(voices, spanners))
    }

    /// The voice of each bar `places` are in, as it stands.
    fn voices_at(&self, places: &[EventAt]) -> Vec<Rewritten> {
        let mut voices: Vec<Rewritten> = Vec::new();
        for &at in places {
            if voices.last().is_none_or(|held| held.measure != at.measure) {
                let voice = self.voice_at(at);
                voices.push(Rewritten {
                    part: at.part,
                    staff: at.staff,
                    measure: at.measure,
                    number: voice.number,
                    events: voice.events.clone(),
                });
            }
        }
        voices
    }

    fn spanners(&self) -> Vec<Vec<Spanner>> {
        self.score
            .parts
            .iter()
            .map(|part| part.spanners.clone())
            .collect()
    }

    /// What makes a note of `keys`, one for each chord of `places`, the one note
    /// of that chord, or of its grace group `grace`, or adds it to them. Curves
    /// stay with the note that is left, ties between the chords included.
    fn struck(
        &self,
        places: &[EventAt],
        grace: Option<usize>,
        keys: &[Note],
        struck: Struck,
    ) -> Option<Vec<Command>> {
        let mut voices = self.voices_at(places);
        let mut mint = Mint(self.score.unminted());
        // Each note there was, with the one it becomes.
        let mut kept: HashMap<Id, Id> = HashMap::new();
        let mut changed = false;
        for (&at, key) in places.iter().zip(keys) {
            let voice = voices.iter_mut().find(|held| held.measure == at.measure)?;
            let Some(Event::Chord(chord)) = voice.events.get_mut(at.event) else {
                return None;
            };
            let notes = match grace {
                Some(grace) => &mut chord.graces.get_mut(grace)?.notes,
                None => &mut chord.notes,
            };
            match struck {
                Struck::Replaces => {
                    let note = repitched(notes, key);
                    changed |= notes.iter().any(|held| held.placement != note.placement);
                    kept.extend(notes.iter().map(|held| (held.id, note.id)));
                    *notes = vec![note];
                }
                Struck::Joins => {
                    notes.push(Note {
                        id: mint.id(),
                        ..key.clone()
                    });
                    // From the bottom of the chord up.
                    notes.sort_by_key(|note| {
                        let alter = note.pitch().map(|pitch| pitch.alter_quarters);
                        (staffpos::diatonic(note), alter)
                    });
                }
            }
        }
        let mut spanners = self.spanners();
        let curves = &mut spanners[places.first()?.part];
        let mut tied = HashSet::new();
        curves.retain_mut(|curve| {
            let now = |id: Id| *kept.get(&id).unwrap_or(&id);
            let (from, to) = (now(curve.from), now(curve.to));
            // Between two notes of one chord there is nothing left to join.
            let closed = from == to && curve.from != curve.to;
            let tie = curve.kind == SpannerKind::Tie;
            // A tie out of the chords would now join two pitches.
            let parted =
                tie && changed && kept.contains_key(&curve.from) != kept.contains_key(&curve.to);
            let touched = kept.contains_key(&curve.from);
            (curve.from, curve.to) = (from, to);
            !closed && !parted && !(tie && touched && !tied.insert((from, to)))
        });
        self.rewritten(&voices, spanners)
    }

    /// What makes the rests of `unit` one chord of `note`, as long as they were:
    /// cut and tied at barlines and beats like any note, and a member of a
    /// tuplet in its place. The first piece takes the id of the first rest,
    /// which lines may end on.
    fn sounded_rests(&self, unit: &[EventAt], note: &Note) -> Option<Sounded> {
        let first = *unit.first()?;
        let Some(Event::Rest(rest)) = self.score.event(first) else {
            return None;
        };
        let mut rests = Vec::with_capacity(unit.len());
        for &at in unit {
            rests.push((at, self.onset_of(at)?, self.score.event(at)?));
        }
        let mut mint = Mint(self.score.unminted());

        // Each piece as its bar, its position there and its value.
        let mut spelled = Vec::new();
        let mut used = 0;
        let free = self.free_at(first.part, first.staff, first.measure);
        for share in rests.chunk_by(|a, b| a.0.measure == b.0.measure) {
            let (at, mut position, _) = share[0];
            let time = self.in_force(at.part, at.staff, at.measure)?.time;
            // Alone in its voice, a whole-bar rest is as long as the bar.
            let alone = self.voice_at(at).events.len() == 1;
            let length: Beats = share
                .iter()
                .map(|&(at, _, event)| match event.duration() {
                    Duration::Measure if alone => self.bar_end(at.measure),
                    _ => event.whole_notes(&time),
                })
                .sum();
            let end = position + length;
            used += share.len();
            // One rest written as a value stays that value.
            if let (1, written @ Duration::Written { .. }) = (unit.len(), rest.duration) {
                spelled.push((at.measure, position, written));
            } else if free {
                // With no beat to cut at, silence no one value writes gives
                // its first rest alone.
                if let Some(value) = filled_value(length, &time) {
                    spelled.push((at.measure, position, value));
                } else {
                    spelled.push((at.measure, position, share[0].2.duration()));
                    used = 1;
                }
            } else {
                for value in chord_spelling(position, length, &time)? {
                    spelled.push((at.measure, position, value));
                    position += value.whole_notes(&time);
                }
            }
            // A voice that stops short of its bar leaves a gap no tie crosses.
            if free || end < self.bar_end(at.measure) {
                break;
            }
        }
        // A whole-bar rest is no note value.
        if spelled
            .iter()
            .any(|(.., value)| !matches!(value, Duration::Written { .. }))
        {
            return None;
        }
        rests.truncate(used);
        let unit = &unit[..used];

        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), spelled.first()?.2);
        chord.id = rest.id;
        chord.notes = vec![Note {
            id: mint.id(),
            ..note.clone()
        }];
        chord.tuplet_start = rest.tuplet_start;
        chord.tuplet_stop = rest.tuplet_stop;
        chord.tuplet_style = rest.tuplet_style;
        chord.fermata = rest.fermata;
        chord.clef_change = rest.clef_change;
        chord.cue = rest.cue;
        let mut laid = pieces(&Event::Chord(chord), spelled, &mut mint);

        for &(at, position, event) in &rests {
            let held = laid
                .iter()
                .rposition(|piece| piece.0 == at.measure && piece.1 <= position)
                .or_else(|| laid.iter().position(|piece| piece.0 == at.measure))?;
            let (_, start, piece) = &mut laid[held];
            let moved = rehomed(event.directions().to_vec(), position, *start);
            piece.directions_mut().extend(moved);
        }

        let notes: Vec<Id> = laid.iter().flat_map(|piece| named_by(&piece.2)).collect();
        let last = laid.last()?.2.id();
        let removed = rests[1..].iter().map(|held| held.2.id()).collect();
        let mut spanners = self.spanners();
        spanners[first.part].extend(notes.windows(2).map(|pair| Spanner {
            id: mint.id(),
            ..Spanner::new(SpannerKind::Tie, pair[0], pair[1])
        }));

        let mut voices = self.voices_at(unit);
        for voice in &mut voices {
            let mut taken = unit
                .iter()
                .filter(|at| at.measure == voice.measure)
                .map(|at| at.event);
            let from = taken.next()?;
            let to = taken.next_back().unwrap_or(from);
            let held = laid
                .iter()
                .filter(|piece| piece.0 == voice.measure)
                .map(|piece| piece.2.clone());
            voice.events.splice(from..=to, held);
            // A new note would split a written beam it stands in.
            let beams = if self.free_at(voice.part, voice.staff, voice.measure) {
                mended_beams(&voice.events.iter().collect::<Vec<_>>())
            } else {
                vec![Some(Vec::new()); voice.events.len()]
            };
            for (event, beams) in voice.events.iter_mut().zip(beams) {
                if let (Event::Chord(chord), Some(beams)) = (event, beams) {
                    chord.beams = beams;
                }
            }
        }
        Some(Sounded {
            commands: self.rewritten(&voices, spanners)?,
            notes,
            removed,
            last,
        })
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
    if from == Beats::default()
        && length == bar.time.measure_length()
        && (length != bar.length || bar.short)
    {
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

/// A key of the lengths mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LengthKey {
    Value(NoteValue),
    Dot,
    Tie,
    Tuplet,
    Rest,
    Delete,
    Next,
    Previous,
}

/// What a key of the lengths mode did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum LengthStep {
    Ignored,
    Refused(LengthRefusal),
    /// Already applied where `changed` is there.
    Done {
        changed: Option<Changed>,
        /// The current unit, to select.
        select: Vec<Id>,
        heard: Vec<Id>,
    },
}

/// Where the mode stands.
#[derive(Debug, Clone, Default)]
struct Place {
    /// Every note of every piece of the unit, or its rests; grace notes where
    /// one was chosen.
    current: Vec<Id>,
    /// What `.`, `t` and `9` act on: the unit the last key left. Gone after
    /// any other key, click or edit.
    given: Option<Given>,
    /// The event that ends the run.
    last: Option<Id>,
    played: Played,
    /// Kept here so that Undo and Redo take it along.
    apart: Apart,
}

/// What the next key played does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Played {
    /// It gives the current note its pitch.
    #[default]
    Here,
    /// A key has just given it one, so the next goes on first.
    Onward,
    /// A digit set it and stayed, as it was the last: there is none to go on
    /// to.
    Spent,
}

#[derive(Debug, Clone)]
struct Given {
    unit: Vec<Id>,
    /// Of its own run, which is another than the current one's once Right has
    /// gone over empty bars.
    last: Option<Id>,
    /// Left by `9`, which alone acts on it: again, it takes the triplet off.
    tripled: bool,
}

/// The mode that gives notes their lengths one after another, moving the later
/// music along. Held beside [`KeyEntry`], so that both editors keep one rule.
#[derive(Debug)]
pub struct Lengths {
    place: Place,
    /// A digit was just refused: a dot would fall on the note it did not set.
    refused: bool,
    /// The keys of the chord just played that are still down.
    held: BTreeSet<u8>,
    /// The revision after the last step; another one means that something else
    /// edited.
    seen: u64,
    /// The depth of the undo stack then.
    depth: usize,
    /// Something else has edited since the current unit was read, which may
    /// have parted its pieces.
    edited: bool,
    /// By depth of the undo stack: the state before and after each step.
    steps: BTreeMap<usize, (Place, Place)>,
}

impl Lengths {
    /// Starts on the first note played since entry was switched on and since
    /// the mode last started, else on the selection, else at the caret or the
    /// page's first note. `None` where there is no note there.
    pub fn start(
        session: &Session,
        keys: &mut KeyEntry,
        ids: &[Id],
        bars: Option<&BarRange>,
        voice: Option<u8>,
        page: usize,
    ) -> Option<Self> {
        let score = &session.score;
        // The first chord of the voice in a bar, from a moment in it on.
        let note_in = |part: usize, staff: usize, measure: usize, onset: Beats| {
            let bar = score.parts[part].staves[staff].measures.get(measure)?;
            let index = bar
                .voices
                .iter()
                .position(|held| voice.is_none_or(|voice| held.number == voice))?;
            let time = session.in_force(part, staff, measure)?.time;
            let mut moment = Beats::default();
            for (event, held) in bar.voices[index].events.iter().enumerate() {
                if moment >= onset && matches!(held, Event::Chord(_)) {
                    return Some(EventAt {
                        part,
                        staff,
                        measure,
                        voice: index,
                        event,
                    });
                }
                moment += held.whole_notes(&time);
            }
            None
        };
        let taken = bars.and_then(|range| session.bars_taken(range));
        let chosen: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|&id| session.event_holding(id).is_some())
            .collect();
        let mut graces = Vec::new();
        let played = keys.first_played(session, ids).filter(|_| taken.is_none());
        let at = if let Some(taken) = taken {
            let &(part, staff) = taken.staves.first()?;
            let mut measures = taken.measures;
            measures.find_map(|measure| note_in(part, staff, measure, Beats::default()))?
        } else if let Some(first) = played {
            first
        } else if !chosen.is_empty() {
            let (_, id) = chosen
                .iter()
                .filter_map(|&id| {
                    let at = session.event_holding(id)?;
                    Some(((at.measure, session.onset_of(at)?, at.part, at.staff), id))
                })
                .min()?;
            if session.is_grace(id) {
                graces = chosen;
                graces.retain(|&id| session.is_grace(id));
            }
            session.event_holding(id)?
        } else {
            let pages = &session.layout.pages;
            let shown = pages.get(page.min(pages.len().checked_sub(1)?))?;
            let drawn = |part: usize, staff: usize, measure: usize| {
                shown
                    .systems
                    .iter()
                    .flat_map(|system| &system.staves)
                    .filter(|held| (held.part, held.staff) == (part, staff))
                    .any(|held| held.measures.iter().any(|bar| bar.index == measure))
            };
            // A caret left on another page is no longer where the user is.
            keys.caret(session, voice)
                .filter(|caret| drawn(caret.part, caret.staff, caret.measure))
                .and_then(|caret| {
                    let bars = &score.parts[caret.part].staves[caret.staff].measures;
                    (caret.measure..bars.len()).find_map(|measure| {
                        let from = if measure == caret.measure {
                            caret.onset
                        } else {
                            Beats::default()
                        };
                        note_in(caret.part, caret.staff, measure, from)
                    })
                })
                .or_else(|| {
                    shown
                        .systems
                        .iter()
                        .flat_map(|system| &system.staves)
                        .find_map(|staff| {
                            staff.measures.iter().find_map(|bar| {
                                note_in(staff.part, staff.staff, bar.index, Beats::default())
                            })
                        })
                })?
        };
        let apart = Apart::new();
        let unit = if played.is_some() {
            session.unit_from(at, &apart)
        } else {
            session.unit_over(at, &apart)
        };
        keys.spend_played();
        Some(Self {
            place: Place {
                last: session.end_of_run(&unit, None),
                current: if graces.is_empty() {
                    session.names(&unit)
                } else {
                    graces
                },
                given: None,
                played: Played::Here,
                apart,
            },
            refused: false,
            held: BTreeSet::new(),
            seen: session.revision(),
            depth: session.undo.len(),
            edited: false,
            steps: BTreeMap::new(),
        })
    }

    /// The current unit: what to select once the mode has started.
    pub fn current(&self) -> &[Id] {
        &self.place.current
    }

    /// How long the current unit is written, the pieces it was cut into taken
    /// together, or the current grace note. `None` where it is gone.
    pub fn duration(&self, session: &Session) -> Option<Duration> {
        let ids = &self.place.current;
        let grace = ids.iter().find_map(|&id| {
            let (at, grace) = match session.score.locate(id)? {
                Located::Grace { event, grace } | Located::GraceNote { event, grace, .. } => {
                    (event, grace)
                }
                _ => return None,
            };
            match session.score.event(at)? {
                Event::Chord(chord) => Some(Duration::new(chord.graces.get(grace)?.value)),
                Event::Rest(_) => None,
            }
        });
        if grace.is_some() {
            return grace;
        }
        let unit = session.events_named(ids);
        if let Some((value, dots)) = session.unit_value(&unit) {
            return Some(Duration::dotted(value, dots));
        }
        // Silences that no one value writes, or a bar's rest.
        let events = unit
            .iter()
            .map(|&at| Some((at, session.score.event(at)?)))
            .collect::<Option<Vec<_>>>()?;
        match events.as_slice() {
            [] => None,
            [(_, only)] => Some(only.duration()),
            several => {
                let mut length = Beats::default();
                for &(at, event) in several {
                    let time = session.in_force(at.part, at.staff, at.measure)?.time;
                    length += event.whole_notes(&time);
                }
                Some(Duration::Exact(length))
            }
        }
    }

    /// Acts on one key. `ids`: what is selected. Not the current unit: what a
    /// click chose becomes current first.
    pub fn act(
        &mut self,
        session: &mut Session,
        ids: &[Id],
        key: LengthKey,
    ) -> Result<LengthStep, EditError> {
        if !self.follow(session, ids) {
            return Ok(LengthStep::Ignored);
        }
        let refused = std::mem::take(&mut self.refused);
        session.keeping = session
            .events_named(&self.place.current)
            .first()
            .map(|&at| (at.part, at.staff, session.voice_at(at).number));
        let step = match key {
            LengthKey::Value(value) => self.value(session, value),
            LengthKey::Dot if refused => {
                self.refused = true;
                Ok(LengthStep::Ignored)
            }
            LengthKey::Dot => self.dot(session),
            LengthKey::Tie => self.tie(session),
            LengthKey::Next => Ok(self.go(session, true)),
            LengthKey::Previous => Ok(self.go(session, false)),
            LengthKey::Rest => self.rest(session),
            LengthKey::Delete => self.delete(session),
            LengthKey::Tuplet => self.tuplet(session),
        };
        session.keeping = None;
        // Any other key ends a run of played ones, though it does nothing.
        if self.place.played == Played::Onward {
            self.place.played = Played::Here;
        }
        step
    }

    /// A key of a keyboard going down or up, with `ids` selected. A press is
    /// acted on only where `accept`; a release always is.
    ///
    /// It gives the current note its pitch, and makes a rest a note. One played
    /// straight after goes on to the next note first, so that keys alone run
    /// over a rhythm. A key played while one of the chord before is held joins
    /// that chord.
    pub fn key(
        &mut self,
        session: &mut Session,
        ids: &[Id],
        event: KeyEvent,
        accept: bool,
    ) -> Result<LengthStep, EditError> {
        let key = match event {
            KeyEvent::Down(key) if accept => key,
            KeyEvent::Down(_) => return Ok(LengthStep::Ignored),
            KeyEvent::Up(key) => {
                self.held.remove(&key);
                return Ok(LengthStep::Ignored);
            }
        };
        if !self.follow(session, ids) {
            return Ok(LengthStep::Ignored);
        }
        self.refused = false;
        if self.place.played == Played::Onward && !self.held.is_empty() {
            return self.join(session, key);
        }
        let current = session.events_named(&self.place.current);
        let (Some(&first), Some(&end)) = (current.first(), current.last()) else {
            return Ok(LengthStep::Ignored);
        };
        let graced = self.place.current.iter().any(|&id| session.is_grace(id));
        // The unit the key is for, and the event that ends its run.
        let (target, kept) = match self.place.played {
            Played::Here => (current.clone(), self.place.last),
            Played::Onward => {
                let next = if graced {
                    Some(first)
                } else {
                    let passed = *session.tied_chain(end).last().unwrap_or(&end);
                    session.chord_after(passed)
                };
                let Some(next) = next else {
                    return Ok(self.refuse(LengthRefusal::LastNote));
                };
                let unit = session.unit_from(next, &self.place.apart);
                let last = session.end_of_run(&current, self.place.last);
                let kept = if session.ends_run(&current, last) {
                    session.kept_over(last, first, next)
                } else {
                    last
                };
                (unit, kept)
            }
            Played::Spent => return Ok(self.refuse(LengthRefusal::LastNote)),
        };
        // A grace just chosen; going on from one leads to its note.
        let grace = self
            .place
            .current
            .first()
            .filter(|_| graced && self.place.played == Played::Here)
            .and_then(|&id| match session.score.locate(id)? {
                Located::Grace { grace, .. } | Located::GraceNote { grace, .. } => Some(grace),
                _ => None,
            });
        let Some(&at) = target.first() else {
            return Ok(LengthStep::Ignored);
        };
        let Some(note) = session
            .caret_at(at)
            .and_then(|caret| session.keyed_note(caret, key))
        else {
            return Ok(self.refuse(LengthRefusal::NoPlace));
        };
        let kept = session.end_of_run(&target, kept);

        // What is current once the key is in, and where rests are made a note,
        // those gone and the piece that ends it.
        let (commands, unit, replaced) = if let Some(grace) = grace {
            let Some(commands) =
                session.struck(&[at], Some(grace), slice::from_ref(&note), Struck::Replaces)
            else {
                return Ok(self.refuse(LengthRefusal::NoPlace));
            };
            let unit = match session.score.event(at) {
                Some(Event::Chord(chord)) => chord
                    .graces
                    .get(grace)
                    .and_then(|grace| grace.notes.first())
                    .map(|note| vec![note.id]),
                _ => None,
            };
            (commands, unit.unwrap_or_default(), None)
        } else if matches!(session.score.event(at), Some(Event::Chord(_))) {
            let chain = session.struck_chain(at, &target);
            // The first run of tied chords holds `at`, whose pitch `note` is.
            // One struck again with another instrument is written for its bar.
            let mut own = note.clone();
            let mut notes = vec![own.clone()];
            for pair in chain.windows(2) {
                if !session.tied(pair[0], pair[1]) {
                    let Some(written) = session
                        .caret_at(pair[1])
                        .and_then(|caret| session.keyed_note(caret, key))
                    else {
                        return Ok(self.refuse(LengthRefusal::NoPlace));
                    };
                    own = written;
                }
                notes.push(own.clone());
            }
            let Some(commands) = session.struck(&chain, None, &notes, Struck::Replaces) else {
                return Ok(self.refuse(LengthRefusal::NoPlace));
            };
            let unit = target
                .iter()
                .filter_map(|&at| Some((at, session.score.event(at)?)))
                .flat_map(|(at, event)| match event {
                    Event::Chord(chord) if chain.contains(&at) => vec![chord.notes[0].id],
                    other => named_by(other),
                })
                .collect();
            (commands, unit, None)
        } else {
            let Some(sounded) = session.sounded_rests(&target, &note) else {
                return Ok(self.refuse(LengthRefusal::NoPlace));
            };
            let ends = (sounded.removed, sounded.last);
            (sounded.commands, sounded.notes, Some(ends))
        };
        // The run may end on a rest that is now part of the note.
        let kept = match replaced {
            Some((removed, last)) if kept.is_some_and(|id| removed.contains(&id)) => Some(last),
            _ => kept,
        };
        let mut step = self.finish(
            session,
            commands,
            |session, place| {
                let events = session.events_named(&unit);
                place.last = session.end_of_run(&events, kept);
                place.current = unit;
                place.given = None;
                place.played = Played::Onward;
            },
            false,
        )?;
        if let LengthStep::Done { heard, .. } = &mut step {
            *heard = if grace.is_some() {
                self.place.current.clone()
            } else {
                session.sounded(&self.place.current)
            };
        }
        self.held.insert(key);
        Ok(step)
    }

    /// Adds the note of a key to the chord just played, on every piece tied to
    /// it.
    fn join(&mut self, session: &mut Session, key: u8) -> Result<LengthStep, EditError> {
        let current = session.events_named(&self.place.current);
        let Some(&first) = current.first() else {
            return Ok(LengthStep::Ignored);
        };
        let grace = self
            .place
            .current
            .first()
            .and_then(|&id| match session.score.locate(id)? {
                Located::Grace { grace, .. } | Located::GraceNote { grace, .. } => Some(grace),
                _ => None,
            });
        let Some(note) = session
            .caret_at(first)
            .and_then(|caret| session.keyed_note(caret, key))
        else {
            return Ok(self.refuse(LengthRefusal::NoPlace));
        };
        let chain = match grace {
            Some(_) => vec![first],
            None => session.struck_chain(first, &current),
        };
        let chords: Vec<Chord> = chain
            .iter()
            .filter_map(|&at| match session.score.event(at)? {
                Event::Chord(chord) => Some(chord.clone()),
                Event::Rest(_) => None,
            })
            .collect();
        // Two drums may share a line and a head, where a second note would only
        // be drawn over the first.
        let same = |held: &Note| match (held.placement, note.placement) {
            (
                NotePlacement::Unpitched { display, .. },
                NotePlacement::Unpitched { display: at, .. },
            ) => display == at && held.head == note.head,
            (held, new) => held == new,
        };
        let had = chords.iter().flat_map(|chord| match grace {
            Some(grace) => chord
                .graces
                .get(grace)
                .map_or(&[][..], |grace| &grace.notes),
            None => &chord.notes,
        });
        if chords.is_empty() || had.into_iter().any(same) {
            self.held.insert(key);
            return Ok(LengthStep::Ignored);
        }
        let (commands, added) = if grace.is_some() {
            let Some(commands) =
                session.struck(&chain, grace, slice::from_ref(&note), Struck::Joins)
            else {
                return Ok(self.refuse(LengthRefusal::NoPlace));
            };
            (commands, None)
        } else {
            let ChordAddition {
                commands, added, ..
            } = session.chord_addition(&chords, &note);
            (commands, added.first().copied())
        };
        let graced = grace.is_some();
        let mut step = self.finish(
            session,
            commands,
            |session, place| {
                if !graced {
                    let events = session.events_named(&place.current);
                    place.current = session.names(&events);
                }
                place.played = Played::Onward;
            },
            false,
        )?;
        if let LengthStep::Done { heard, .. } = &mut step {
            // A grace added to sounds by the note that is selected.
            *heard = added.map_or_else(|| self.place.current.clone(), |note| vec![note]);
        }
        self.held.insert(key);
        Ok(step)
    }

    fn refuse(&mut self, refusal: LengthRefusal) -> LengthStep {
        self.place.given = None;
        LengthStep::Refused(refusal)
    }

    /// Forgets which keys are held: mode left, sources changed.
    pub fn release_all(&mut self) {
        self.held.clear();
    }

    /// Takes over what changed since the last step: an edit made otherwise and
    /// what was selected, which every key does first. An editor calls it too
    /// when the selection changes, to show the unit before a key comes. `false`
    /// where no note or rest is selected.
    pub fn follow(&mut self, session: &Session, ids: &[Id]) -> bool {
        if session.revision() != self.seen {
            // A new edit, so what was to be redone is gone.
            if session.redo.is_empty() {
                let kept = self.depth.min(session.undo.len().saturating_sub(1));
                self.steps.retain(|&depth, _| depth <= kept);
            }
            self.place.given = None;
            self.place.played = Played::Here;
            self.refused = false;
            self.edited = true;
            self.seen = session.revision();
            self.depth = session.undo.len();
        }
        let chosen: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|&id| session.event_holding(id).is_some())
            .collect();
        let events = session.events_named(&chosen);
        let Some(&first) = events.first() else {
            return false;
        };
        let graced = chosen.iter().all(|&id| session.is_grace(id));
        let held = session.events_named(&self.place.current);
        let was_graced = self.place.current.iter().any(|&id| session.is_grace(id));
        if graced {
            if chosen.iter().all(|id| self.place.current.contains(id)) {
                return true;
            }
        } else if !was_graced
            && events.iter().all(|at| held.contains(at))
            // A unit a key or a digit made is one, however its pieces read.
            && (!self.edited || session.one_unit(&held, &self.place.apart))
        {
            // With any note added to a chord since.
            self.place.current = session.names(&held);
            self.edited = false;
            return true;
        }
        let unit = session.unit_over(first, &self.place.apart);
        let kept = held
            .first()
            .and_then(|&old| session.kept_over(self.place.last, old, first));
        self.place = Place {
            last: session.end_of_run(&unit, kept),
            current: if graced { chosen } else { session.names(&unit) },
            given: None,
            played: Played::Here,
            apart: std::mem::take(&mut self.place.apart),
        };
        self.refused = false;
        self.edited = false;
        true
    }

    /// Whether everything in `ids` belongs to the current unit, to be asked
    /// after [`Lengths::follow`]. Where more is selected, a key of the mode
    /// would act on a part of it only, so editors give it to the selection.
    pub fn holds(&self, session: &Session, ids: &[Id]) -> bool {
        let current = &self.place.current;
        let graced = current.iter().any(|&id| session.is_grace(id));
        let unit = session.events_named(current);
        ids.iter().all(|&id| {
            if graced {
                current.contains(&id)
            } else {
                !session.is_grace(id)
                    && session
                        .event_holding(id)
                        .is_some_and(|at| unit.contains(&at))
            }
        })
    }

    /// Applies the commands of a step, if it has any, and keeps the states on
    /// both sides of it for Undo and Redo, `to` being where it leads.
    fn finish(
        &mut self,
        session: &mut Session,
        commands: Vec<Command>,
        to: impl FnOnce(&Session, &mut Place),
        sounds: bool,
    ) -> Result<LengthStep, EditError> {
        let before = self.place.clone();
        let changed = if commands.is_empty() {
            None
        } else {
            Some(session.apply(commands)?)
        };
        self.place.played = Played::Here;
        to(session, &mut self.place);
        self.seen = session.revision();
        self.depth = session.undo.len();
        let arrived = sounds && self.place.current.first() != before.current.first();
        if changed.is_some() {
            self.steps.retain(|&depth, _| depth < self.depth);
            self.steps.insert(self.depth, (before, self.place.clone()));
        }
        Ok(LengthStep::Done {
            changed,
            select: self.place.current.clone(),
            heard: if arrived {
                session.sounded(&self.place.current)
            } else {
                Vec::new()
            },
        })
    }

    /// A digit: the length, then on to the next unit of the run.
    fn value(&mut self, session: &mut Session, value: NoteValue) -> Result<LengthStep, EditError> {
        let ids = self.place.current.clone();
        let current = session.events_named(&ids);
        let Some(&first) = current.first() else {
            return Ok(LengthStep::Ignored);
        };
        // A grace has its own value, which moves nothing.
        if ids.iter().any(|&id| session.is_grace(id)) {
            let Ok(commands) = session.revaluing(&ids, value) else {
                return Ok(LengthStep::Refused(LengthRefusal::NoPlace));
            };
            return self.finish(
                session,
                commands,
                |session, place| {
                    let unit = session.unit_over(first, &place.apart);
                    place.last = session.end_of_run(&unit, place.last);
                    place.current = session.names(&unit);
                    place.given = None;
                },
                true,
            );
        }
        let last = session.end_of_run(&current, self.place.last);
        let apart = &self.place.apart;
        let moved = match session.relength_unit(&ids, Duration::new(value), last, apart) {
            Ok(moved) => moved,
            Err(refusal) => {
                self.place.given = None;
                self.refused = true;
                return Ok(LengthStep::Refused(refusal));
            }
        };
        self.finish(
            session,
            moved.commands,
            |session, place| {
                let unit = session.events_named(&moved.unit);
                let next = unit
                    .last()
                    .filter(|_| !session.ends_run(&unit, moved.last))
                    .and_then(|&end| session.shown_beside(end, true));
                if next.is_none() {
                    place.played = Played::Spent;
                }
                place.current = next.map_or_else(
                    || moved.unit.clone(),
                    |next| session.names(&session.unit_from(next, &place.apart)),
                );
                place.given = Some(Given {
                    unit: moved.unit,
                    last: moved.last,
                    tripled: false,
                });
                place.last = moved.last;
            },
            true,
        )
    }

    /// A dot, or its taking off, on the unit just left or else the current one.
    fn dot(&mut self, session: &mut Session) -> Result<LengthStep, EditError> {
        let (ids, kept, left) = match &self.place.given {
            Some(given) if !given.tripled => (given.unit.clone(), given.last, true),
            _ => (self.place.current.clone(), self.place.last, false),
        };
        let target = session.events_named(&ids);
        let Some(&end) = target.last() else {
            return Ok(LengthStep::Ignored);
        };
        if ids.iter().any(|&id| session.is_grace(id)) {
            return Ok(LengthStep::Ignored);
        }
        let Some((value, dots)) = session.unit_value(&target) else {
            return Ok(LengthStep::Refused(LengthRefusal::NoPlace));
        };
        let last = session.end_of_run(&target, kept);
        let duration = Duration::dotted(value, u8::from(dots == 0));
        let moved = match session.relength_unit(&ids, duration, last, &self.place.apart) {
            Ok(moved) => moved,
            Err(refusal) => {
                self.place.given.take_if(|given| given.tripled);
                return Ok(LengthStep::Refused(refusal));
            }
        };
        // Where the current unit is: the one changed, the one right after it,
        // which the change may cut anew, or one the change does not reach.
        let current = session.events_named(&self.place.current);
        let same = current == target;
        let follows = !same && current.first() == session.shown_beside(end, true).as_ref();
        // A dot leaves the note a digit ended on the last.
        let spent = self.place.played == Played::Spent;
        self.finish(
            session,
            moved.commands,
            |session, place| {
                if spent {
                    place.played = Played::Spent;
                }
                if same {
                    place.current.clone_from(&moved.unit);
                } else if follows {
                    let unit = session.events_named(&moved.unit);
                    let next = unit.last().and_then(|&end| session.shown_beside(end, true));
                    // A tuplet's rest may be used up, with nothing after it.
                    place.current = next.map_or_else(
                        || moved.unit.clone(),
                        |next| session.names(&session.unit_from(next, &place.apart)),
                    );
                }
                if same || follows {
                    place.last = moved.last;
                }
                place.given = left.then_some(Given {
                    unit: moved.unit,
                    last: moved.last,
                    tripled: false,
                });
            },
            false,
        )
    }

    /// `0`: a rest of the current note's value before it, or on to the rest
    /// that stands there.
    fn rest(&mut self, session: &mut Session) -> Result<LengthStep, EditError> {
        let current = session.events_named(&self.place.current);
        let graced = self.place.current.iter().any(|&id| session.is_grace(id));
        let Some(&first) = current.first() else {
            return Ok(LengthStep::Ignored);
        };
        if graced || matches!(session.score.event(first), Some(Event::Rest(_))) {
            return Ok(LengthStep::Ignored);
        }
        self.place.given = None;
        // Not one in a bar of silence, which is what is between two runs.
        let standing = session.shown_beside(first, false).filter(|&before| {
            matches!(session.score.event(before), Some(Event::Rest(_)))
                && (before.measure == first.measure
                    || before.measure + 1 == first.measure && !session.bare(before, before.measure))
        });
        if let Some(rest) = standing {
            let kept = self.place.last;
            return self.finish(
                session,
                Vec::new(),
                |session, place| {
                    let unit = session.unit_over(rest, &place.apart);
                    place.last = session.end_of_run(&unit, kept);
                    place.current = session.names(&unit);
                },
                false,
            );
        }
        if is_tuplet_member(&session.voice_at(first).events[first.event]) {
            return Ok(LengthStep::Refused(LengthRefusal::NoRoomInTuplet));
        }
        let value = session
            .unit_value(&current)
            .map_or(NoteValue::Quarter, |(value, _)| value);
        let last = session.end_of_run(&current, self.place.last);
        let apart = &self.place.apart;
        let moved = match session.rest_before(first, Duration::new(value), last, apart) {
            Ok(moved) => moved,
            Err(refusal) => return Ok(LengthStep::Refused(refusal)),
        };
        self.finish(
            session,
            moved.commands,
            |session, place| {
                let unit = session.events_named(&moved.unit);
                place.last = session.end_of_run(&unit, moved.last);
                place.current = moved.unit;
            },
            false,
        )
    }

    /// Delete: the current unit out, and the later music up to it. In a tuplet
    /// a rest is left, as anywhere.
    fn delete(&mut self, session: &mut Session) -> Result<LengthStep, EditError> {
        let ids = self.place.current.clone();
        let current = session.events_named(&ids);
        let Some(&first) = current.first() else {
            return Ok(LengthStep::Ignored);
        };
        self.place.given = None;
        // Taken before the edit, which may take the voice out of the bar.
        let number = session.voice_at(first).number;
        let before = session
            .shown_beside(first, false)
            .and_then(|at| session.score.event(at))
            .map(Event::id);
        // Where the voice goes on once the unit is out.
        let found = |session: &Session| {
            let measures = &session.score.parts[first.part].staves[first.staff].measures;
            (first.measure..measures.len()).find_map(|measure| {
                let voices = &measures[measure].voices;
                let voice = voices.iter().position(|voice| voice.number == number)?;
                let event = if measure == first.measure {
                    first.event
                } else {
                    0
                };
                (event < voices[voice].events.len()).then_some(EventAt {
                    measure,
                    voice,
                    event,
                    ..first
                })
            })
        };
        if ids.iter().any(|&id| session.is_grace(id)) {
            let Some(commands) = session.deletion(&ids) else {
                return Ok(LengthStep::Ignored);
            };
            return self.finish(
                session,
                commands,
                |session, place| {
                    let unit = session.unit_over(first, &place.apart);
                    place.last = session.end_of_run(&unit, place.last);
                    place.current = session.names(&unit);
                },
                false,
            );
        }
        let chords: Vec<Id> = current
            .iter()
            .filter_map(|&at| match session.score.event(at)? {
                Event::Chord(chord) => Some(chord.id),
                Event::Rest(_) => None,
            })
            .collect();
        if is_tuplet_member(&session.voice_at(first).events[first.event]) {
            let Some(commands) = (!chords.is_empty())
                .then(|| session.rest_toggle(&chords))
                .flatten()
            else {
                return Ok(LengthStep::Ignored);
            };
            return self.finish(
                session,
                commands,
                |session, place| {
                    if let Some(rest) = found(session) {
                        place.current = session.names(&[rest]);
                    }
                },
                false,
            );
        }

        let last = session.end_of_run(&current, self.place.last);
        let was_last = session.ends_run(&current, last);
        let moved = match session.removal_of(&current, &chords, last, &self.place.apart) {
            Ok(Some(moved)) => moved,
            Ok(None) => return Ok(LengthStep::Ignored),
            Err(refusal) => return Ok(LengthStep::Refused(refusal)),
        };
        self.finish(
            session,
            moved.commands,
            |session, place| {
                let next = found(session).and_then(|at| match session.score.event(at) {
                    Some(event) if is_spacer(event) => session.shown_beside(at, true),
                    _ => Some(at),
                });
                let before = before.and_then(|id| session.event_place(id));
                // The unit before, where the one taken out ended its run and no
                // silence of a whole bar lies between, or where nothing follows.
                let back = before
                    .filter(|&before| {
                        next.is_none()
                            || was_last
                                && (before.measure..first.measure)
                                    .all(|measure| !session.bare(before, measure))
                    })
                    .map(|before| session.unit_over(before, &place.apart));
                let unit = back.unwrap_or_else(|| {
                    next.map_or_else(Vec::new, |next| session.unit_from(next, &place.apart))
                });
                // Where the end was taken out, the unit before is it: found anew
                // it could reach into the music after a gap just filled.
                let kept = if was_last {
                    unit.last()
                        .and_then(|&at| session.score.event(at))
                        .map(Event::id)
                } else {
                    moved.last
                };
                place.last = session.end_of_run(&unit, kept);
                place.current = session.names(&unit);
            },
            false,
        )
    }

    /// A tie from the last piece of the unit just left, or else of the current
    /// one, to the next chord; or that tie taken off.
    fn tie(&mut self, session: &mut Session) -> Result<LengthStep, EditError> {
        let ids = match &self.place.given {
            Some(given) if !given.tripled => &given.unit,
            _ => &self.place.current,
        };
        if ids.iter().any(|&id| session.is_grace(id)) {
            return Ok(LengthStep::Ignored);
        }
        let Some(&end) = session.events_named(ids).last() else {
            return Ok(LengthStep::Ignored);
        };
        // Both chords held, so that the toggle never ties back.
        let commands = session.beside(end, true).and_then(|next| {
            let (Event::Chord(from), Event::Chord(to)) =
                (session.score.event(end)?, session.score.event(next)?)
            else {
                return None;
            };
            let notes: Vec<Id> = from
                .notes
                .iter()
                .chain(&to.notes)
                .map(|note| note.id)
                .collect();
            let onto = to.id;
            session.tie_toggle(&notes).map(|commands| (commands, onto))
        });
        let spent = self.place.played == Played::Spent;
        match commands {
            Some((commands, onto)) => {
                let ties = commands.iter().any(|command| {
                    matches!(command, Command::AddSpanner { spanner } if spanner.kind == SpannerKind::Tie)
                });
                self.finish(
                    session,
                    commands,
                    |_, place| {
                        if ties {
                            place.apart.insert(onto);
                        } else {
                            place.apart.remove(&onto);
                        }
                        place.given.take_if(|given| given.tripled);
                        if spent {
                            place.played = Played::Spent;
                        }
                    },
                    false,
                )
            }
            None => {
                self.place.given.take_if(|given| given.tripled);
                Ok(LengthStep::Refused(LengthRefusal::NoTie))
            }
        }
    }

    /// `9`: a triplet of the unit just left, or else of the current one, and
    /// the two after it. On a member its tuplet is taken off.
    fn tuplet(&mut self, session: &mut Session) -> Result<LengthStep, EditError> {
        let (ids, kept) = match &self.place.given {
            Some(given) => (given.unit.clone(), given.last),
            None => (self.place.current.clone(), self.place.last),
        };
        if ids.iter().any(|&id| session.is_grace(id)) {
            return Ok(LengthStep::Ignored);
        }
        let target = session.events_named(&ids);
        let Some(&first) = target.first() else {
            return Ok(LengthStep::Ignored);
        };
        let voice = session.voice_at(first);
        let block: Vec<EventAt> = if is_tuplet_member(&voice.events[first.event]) {
            tuplet::block(voice, first.event)
                .map(|event| EventAt { event, ..first })
                .collect()
        } else {
            Vec::new()
        };
        let whole = if block.is_empty() { &target } else { &block };
        let last = session.end_of_run(whole, kept);
        let made = if block.is_empty() {
            session.tripled(&target, last, &self.place.apart)
        } else {
            session.taken_off(&block, last, &self.place.apart)
        };
        let Tupled {
            commands,
            members,
            last,
        } = match made {
            Ok(tupled) => tupled,
            Err(refusal) => {
                self.place.given = None;
                return Ok(LengthStep::Refused(refusal));
            }
        };
        // Where the current unit is in a tuplet taken off: a member of it, or
        // right after it.
        let current = session.events_named(&self.place.current);
        let member = block.iter().position(|at| current.first() == Some(at));
        let follows = block
            .last()
            .is_some_and(|&end| current.first() == session.shown_beside(end, true).as_ref());
        self.finish(
            session,
            commands,
            |session, place| {
                let apart = &place.apart;
                let unit_at = |at: EventAt| session.names(&session.unit_from(at, apart));
                let after = |ids: &[Id]| {
                    let unit = session.events_named(ids);
                    unit.last()
                        .filter(|_| !session.ends_run(&unit, last))
                        .and_then(|&end| session.shown_beside(end, true))
                };
                let ending = members.last().map_or(&[][..], Vec::as_slice);
                if block.is_empty() {
                    let next = after(ending);
                    if next.is_none() {
                        place.played = Played::Spent;
                    }
                    place.current = next.map_or_else(|| ending.to_vec(), unit_at);
                    place.last = last;
                } else if let Some(ids) = member.and_then(|member| members.get(member)) {
                    let first = ids.first().and_then(|&id| session.event_holding(id));
                    place.current = first.map_or_else(|| ids.clone(), unit_at);
                    place.last = last;
                } else if follows {
                    place.current = after(ending).map_or_else(|| ending.to_vec(), unit_at);
                    place.last = last;
                }
                place.given = members.first().map(|unit| Given {
                    unit: unit.clone(),
                    last,
                    tripled: true,
                });
            },
            false,
        )
    }

    /// Right or Left: from unit to unit, and past the end of a run on to the
    /// next music.
    fn go(&mut self, session: &mut Session, forward: bool) -> LengthStep {
        let current = session.events_named(&self.place.current);
        let (Some(&first), Some(&end)) = (current.first(), current.last()) else {
            return LengthStep::Ignored;
        };
        let graced = self.place.current.iter().any(|&id| session.is_grace(id));
        let last = session.end_of_run(&current, self.place.last);
        let (found, over) = if !forward {
            (session.shown_beside(first, false), true)
        } else if graced {
            (Some(first), false)
        } else if !session.ends_run(&current, last) {
            (session.shown_beside(end, true), false)
        } else {
            (session.chord_after(end), true)
        };
        let Some(found) = found else {
            return LengthStep::Ignored;
        };
        let unit = if forward {
            session.unit_from(found, &self.place.apart)
        } else {
            session.unit_over(found, &self.place.apart)
        };
        let Some(&start) = unit.first() else {
            return LengthStep::Ignored;
        };
        let current = session.names(&unit);
        self.place = Place {
            given: (forward && !graced).then(|| Given {
                unit: std::mem::take(&mut self.place.current),
                last,
                tripled: false,
            }),
            last: if over {
                session.end_of_run(&unit, session.kept_over(last, first, start))
            } else {
                last
            },
            current,
            played: Played::Here,
            apart: std::mem::take(&mut self.place.apart),
        };
        LengthStep::Done {
            changed: None,
            select: self.place.current.clone(),
            heard: session.sounded(&self.place.current),
        }
    }

    /// Undoes the last step, or redoes with `redo`, with `ids` selected. A step
    /// of this mode brings its place back with it. `None` where there is nothing
    /// to do.
    pub fn history(&mut self, session: &mut Session, redo: bool, ids: &[Id]) -> Option<History> {
        // Notes an edit made otherwise, so that a stale step is not restored.
        self.follow(session, &[]);
        let had: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|&id| session.score.locate(id).is_some())
            .collect();
        let depth = session.undo.len();
        let changed = if redo { session.redo() } else { session.undo() }?;
        let step = self.steps.get(&if redo { depth + 1 } else { depth });
        let place = step.map(|(before, after)| if redo { after } else { before });
        let select = match place {
            Some(place) => {
                self.place = place.clone();
                self.place.current.clone()
            }
            None => {
                self.place.given = None;
                self.place.played = Played::Here;
                // What was redone or undone is an edit made otherwise.
                self.edited = true;
                Vec::new()
            }
        };
        // A held key joins no chord an undo has come back to.
        self.held.clear();
        self.refused = false;
        self.seen = session.revision();
        self.depth = session.undo.len();
        Some(History {
            changed,
            gone: had
                .into_iter()
                .filter(|&id| session.score.locate(id).is_none())
                .collect(),
            select,
            waiting: false,
        })
    }

    /// A click or a right-click: `.` then means the current note, or the one
    /// under the pointer.
    pub fn touched(&mut self) {
        self.place.given = None;
        self.place.played = Played::Here;
        self.refused = false;
    }

    /// The start of the current unit, to draw the caret at.
    pub fn caret(&self, session: &Session) -> Option<Caret> {
        session.caret_at(*session.events_named(&self.place.current).first()?)
    }
}
