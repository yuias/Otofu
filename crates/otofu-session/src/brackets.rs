//! Solid and dashed lines and line brackets. Like hairpins they are not
//! spanners: each is a start and a stop among the directions of two events.
//! Unlike them they are paired in the order they sound.

use crate::Session;
use crate::bars::paired;
use crate::hairpins::Rewritten;
use crate::lines::{LineKind, bar_lengths, barred};
use crate::marks::{Sounding, plain_mark, set_directions, standing_at};
use otofu_engrave::layout::{Attached, Source};
use otofu_model::score::{is_sign_words, is_tempo_words};
use otofu_model::{
    Beats, Command, Direction, DirectionKind, Id, LineEnd, Located, Placement, Staff, TimeSignature,
};
use std::collections::BTreeMap;

/// A bar, and a moment in it.
type Moment = (usize, Beats);

/// An event of a staff, and when it sounds.
#[derive(Debug, Clone, Copy)]
struct Under {
    event: Id,
    voice: u8,
    at: Moment,
    length: Beats,
}

/// One end of a line: a direction of an event.
#[derive(Debug, Clone, Copy)]
struct End {
    on: Under,
    index: usize,
    offset: Beats,
}

impl End {
    fn moment(self) -> Moment {
        (self.on.at.0, self.on.at.1 + self.offset)
    }
}

struct Line {
    kind: LineKind,
    number: u8,
    start: End,
    /// `None` for a start that nothing closes.
    stop: Option<End>,
    /// Where what the line covers ends.
    reach: Moment,
    /// Taken off by the batch being made.
    gone: bool,
}

/// The dashes and brackets of one staff.
struct Drawn {
    lines: Vec<Line>,
    /// The number and bar of each stop that no start takes.
    lone: Vec<(u8, usize)>,
    events: Vec<Under>,
    lengths: Vec<Option<Beats>>,
}

/// The notes of one staff that a line goes over, first to last in one voice.
struct Aim {
    first: Under,
    last: Under,
    end: Moment,
}

impl Aim {
    /// Whether `line` goes over just these notes.
    fn covered_by(&self, line: &Line) -> bool {
        line.start.on.voice == self.first.voice
            && line.stop.is_some()
            && line.start.moment() == self.first.at
            && line.reach == self.end
    }

    /// Whether `line` is over any of these notes. A start with no stop has only
    /// its own moment.
    fn overlapped_by(&self, line: &Line) -> bool {
        let from = line.start.moment();
        line.start.on.voice == self.first.voice
            && from < self.end
            && match line.stop {
                Some(_) => self.first.at < line.reach,
                None => self.first.at <= from,
            }
    }
}

/// Whether `kind` opens or closes dashes or a bracket, as whether it is a
/// bracket, its number, and whether it opens.
fn line_end(kind: &DirectionKind) -> Option<(bool, u8, bool)> {
    match *kind {
        DirectionKind::DashesStart { number } => Some((false, number, true)),
        DirectionKind::DashesStop { number } => Some((false, number, false)),
        DirectionKind::BracketStart { number, .. } => Some((true, number, true)),
        DirectionKind::BracketStop { number, .. } => Some((true, number, false)),
        _ => None,
    }
}

/// Which of the four lines a start and its stop draw. A dashed bracket with no
/// hook looks like dashes and is read as them.
fn drawn_as(start: &DirectionKind, stop: Option<&DirectionKind>) -> LineKind {
    let DirectionKind::BracketStart { end, dashed, .. } = *start else {
        return LineKind::DashedLine;
    };
    let hooked = end != LineEnd::None
        || matches!(stop, Some(&DirectionKind::BracketStop { end, .. }) if end != LineEnd::None);
    match (dashed, hooked) {
        (false, false) => LineKind::Line,
        (false, true) => LineKind::Bracket,
        (true, false) => LineKind::DashedLine,
        (true, true) => LineKind::DashedBracket,
    }
}

/// Whether `words`, listed right before `start`, are the words its line goes
/// on from, as the engraver joins them.
fn opens(words: &Direction, start: &Direction) -> bool {
    matches!(words.kind, DirectionKind::Words { .. })
        && words.offset == start.offset
        && (words.placement == Some(Placement::Below))
            == (start.placement == Some(Placement::Below))
}

/// The hook that turns towards the staff from the side `placement` names.
fn hook_towards_staff(placement: Option<Placement>) -> LineEnd {
    if placement == Some(Placement::Below) {
        LineEnd::Up
    } else {
        LineEnd::Down
    }
}

/// The start and stop of a line of `kind`, the stop to hang on an event of
/// `length`. A line after words has no hook where it leaves them.
fn ends_of(
    kind: LineKind,
    number: u8,
    placement: Option<Placement>,
    worded: bool,
    length: Beats,
) -> (Direction, Direction) {
    let (start, stop, reach) = if kind == LineKind::DashedLine {
        (
            DirectionKind::DashesStart { number },
            DirectionKind::DashesStop { number },
            length,
        )
    } else {
        let hook = if matches!(kind, LineKind::Bracket | LineKind::DashedBracket) {
            hook_towards_staff(placement)
        } else {
            LineEnd::None
        };
        (
            DirectionKind::BracketStart {
                number,
                end: if worded { LineEnd::None } else { hook },
                dashed: kind == LineKind::DashedBracket,
            },
            DirectionKind::BracketStop { number, end: hook },
            // A bracket is drawn to the right edge of the note it stops on.
            Beats::default(),
        )
    };
    let direction = |kind, offset| Direction {
        placement,
        offset,
        ..plain_mark(kind)
    };
    (direction(start, Beats::default()), direction(stop, reach))
}

/// The last words of `list` at the start of its event that a new line can go on
/// from. Tempo words and repeat signs are read for the whole score, and words
/// that already open a line keep it.
fn words_for_a_line(list: &[Direction]) -> Option<usize> {
    (0..list.len()).rev().find(|&index| {
        let DirectionKind::Words { text, bold, .. } = &list[index].kind else {
            return false;
        };
        list[index].offset == Beats::default()
            && !is_tempo_words(list, index)
            && !(*bold && is_sign_words(text))
            && !list
                .get(index + 1)
                .is_some_and(|next| matches!(line_end(&next.kind), Some((_, _, true))))
    })
}

fn drawn(staff: &Staff) -> Drawn {
    let mut events = Vec::new();
    let mut ends: Vec<(bool, u8, bool, End, &DirectionKind)> = Vec::new();
    let mut time = TimeSignature::new(4, 4);
    for (bar, measure) in staff.measures.iter().enumerate() {
        if let Some(stated) = &measure.attributes.time {
            time = stated.clone();
        }
        for voice in &measure.voices {
            let mut onset = Beats::default();
            for event in &voice.events {
                let on = Under {
                    event: event.id(),
                    voice: voice.number,
                    at: (bar, onset),
                    length: event.whole_notes(&time),
                };
                events.push(on);
                for (index, direction) in event.directions().iter().enumerate() {
                    if let Some((bracket, number, opening)) = line_end(&direction.kind) {
                        let end = End {
                            on,
                            index,
                            offset: direction.offset,
                        };
                        ends.push((bracket, number, opening, end, &direction.kind));
                    }
                }
                onset += on.length;
            }
        }
    }
    // Stable, so that a start stays before its stop where both are at one
    // moment.
    ends.sort_by_key(|(.., end, _)| end.moment());

    let lengths = bar_lengths(staff);
    let mut lines = Vec::new();
    let mut lone = Vec::new();
    for family in [false, true] {
        let of: Vec<_> = ends.iter().filter(|end| end.0 == family).collect();
        let pairing: Vec<(u8, bool)> = of.iter().map(|end| (end.1, end.2)).collect();
        let mut taken: Vec<bool> = pairing.iter().map(|&(_, opening)| opening).collect();
        for (start, stop) in paired(&pairing) {
            let &(_, number, _, from, kind) = of[start];
            let to = stop.map(|stop| {
                taken[stop] = true;
                (of[stop].3, of[stop].4)
            });
            let reach = match to {
                None => from.moment(),
                Some((end, _)) if family && end.offset == Beats::default() => {
                    (end.on.at.0, end.on.at.1 + end.on.length)
                }
                Some((end, _)) => end.moment(),
            };
            lines.push(Line {
                kind: drawn_as(kind, to.map(|(_, kind)| kind)),
                number,
                start: from,
                stop: to.map(|(end, _)| end),
                reach: barred(reach, &lengths),
                gone: false,
            });
        }
        lone.extend(
            of.iter()
                .zip(taken)
                .filter(|&(_, taken)| !taken)
                .map(|(end, _)| (end.1, end.3.on.at.0)),
        );
    }
    Drawn {
        lines,
        lone,
        events,
        lengths,
    }
}

impl Drawn {
    /// The line with an end at `index` of `event`'s directions.
    fn line_at(&self, event: Id, index: usize) -> Option<usize> {
        self.lines.iter().position(|line| {
            [Some(line.start), line.stop]
                .into_iter()
                .flatten()
                .any(|end| end.on.event == event && end.index == index)
        })
    }

    /// A number that no other dashes, bracket or lone stop has in the bars
    /// `from` to `to`: `keep` where it is free, else the lowest. A line that
    /// only begins before them or ends after them counts.
    fn free_number(
        &self,
        skip: Option<usize>,
        (from, to): (usize, usize),
        keep: Option<u8>,
    ) -> Option<u8> {
        let meets = |first: usize, last: usize| first <= to && from <= last;
        let taken: Vec<u8> = self
            .lines
            .iter()
            .enumerate()
            .filter(|&(at, line)| {
                Some(at) != skip
                    && !line.gone
                    && meets(
                        line.start.on.at.0,
                        line.stop.map_or(usize::MAX, |stop| stop.on.at.0),
                    )
            })
            .map(|(_, line)| line.number)
            .chain(
                self.lone
                    .iter()
                    .filter(|&&(_, bar)| meets(bar, bar))
                    .map(|&(number, _)| number),
            )
            .collect();
        keep.into_iter()
            .chain(1..=u8::MAX)
            .find(|number| !taken.contains(number))
    }
}

/// The start of dashes or a bracket at `moment` that no words open, which words
/// entered there go before; that on `preferred` where there are several.
pub(super) fn bare_line(
    events: &[Sounding<'_>],
    moment: Beats,
    preferred: Id,
) -> Option<(Id, usize)> {
    standing_at(events, moment)
        .filter(|&(event, index)| {
            let directions = event.directions();
            matches!(line_end(&directions[index].kind), Some((_, _, true)))
                && !directions[..index].last().is_some_and(|before| {
                    matches!(before.kind, DirectionKind::Words { .. })
                        && before.offset == directions[index].offset
                })
        })
        .map(|(event, index)| (event.id(), index))
        .min_by_key(|&(event, _)| event != preferred)
}

impl Session {
    /// The staff of the end of dashes or a bracket that `source` names.
    fn line_ink(&self, source: Source) -> Option<(usize, usize, usize)> {
        let (Attached::Direction, index) = source.attachment()? else {
            return None;
        };
        let (Located::Chord(at) | Located::Rest(at)) = self.score.locate(source.id)? else {
            return None;
        };
        let direction = self.score.event(at)?.directions().get(index)?;
        line_end(&direction.kind).map(|_| (at.part, at.staff, index))
    }

    /// The lines with an end among `sources`, staff by staff, each once.
    fn picked_lines(&self, sources: impl Iterator<Item = Source>) -> Vec<(Drawn, Vec<usize>)> {
        let mut staves: BTreeMap<(usize, usize), Vec<(Id, usize)>> = BTreeMap::new();
        for source in sources {
            if let Some((part, staff, index)) = self.line_ink(source) {
                let ends = staves.entry((part, staff)).or_default();
                ends.push((source.id, index));
            }
        }
        staves
            .into_iter()
            .filter_map(|((part, staff), ends)| {
                let drawn = drawn(&self.score.parts[part].staves[staff]);
                let mut picked: Vec<usize> = ends
                    .into_iter()
                    .filter_map(|(event, index)| drawn.line_at(event, index))
                    .collect();
                picked.sort_unstable();
                picked.dedup();
                (!picked.is_empty()).then_some((drawn, picked))
            })
            .collect()
    }

    /// The held lines, where marks alone are held and some are lines.
    fn lines_alone(&self, held: &[Source]) -> Option<Vec<(Drawn, Vec<usize>)>> {
        if !held.iter().all(|source| source.attachment().is_some()) {
            return None;
        }
        let picked = self.picked_lines(held.iter().copied());
        (!picked.is_empty()).then_some(picked)
    }

    /// Where a new line over the held notes and rests goes: one for each part
    /// on its top held staff, in the lowest voice held there.
    fn line_aims(&self, held: &[Source]) -> Vec<(Drawn, Aim)> {
        let ids: Vec<Id> = held.iter().map(|source| source.id).collect();
        self.top_held(&ids)
            .into_iter()
            .filter_map(|events| {
                let (&(voice, at), &first) = events.first_key_value()?;
                let (_, &last) = events
                    .iter()
                    .take_while(|&(&(number, _), _)| number == voice)
                    .last()?;
                let drawn = drawn(&self.score.parts[at.part].staves[at.staff]);
                let under = |id: Id| drawn.events.iter().find(|on| on.event == id).copied();
                let (first, last) = (under(first)?, under(last)?);
                let end = barred((last.at.0, last.at.1 + last.length), &drawn.lengths);
                Some((drawn, Aim { first, last, end }))
            })
            .collect()
    }

    /// Both ends of each line with ink among `sources`.
    pub(super) fn line_ends_picked(
        &self,
        sources: impl Iterator<Item = Source>,
    ) -> Vec<(Id, usize)> {
        self.picked_lines(sources)
            .iter()
            .flat_map(|(drawn, picked)| picked.iter().map(|&at| &drawn.lines[at]))
            .flat_map(|line| [Some(line.start), line.stop].into_iter().flatten())
            .map(|end| (end.on.event, end.index))
            .collect()
    }

    /// [`Session::line_toggle`] for the four lines.
    ///
    /// With marks alone held, one or more of them a line, those lines are turned
    /// to `kind`, or taken off where all are of it. Over notes, a line of `kind`
    /// over just those comes off where every staff has one; a line of another
    /// kind over just those is turned; else a line is drawn, in place of those
    /// of its kind that it overlaps in its voice.
    pub(super) fn direction_line_toggle(
        &self,
        held: &[Source],
        kind: LineKind,
    ) -> Option<Vec<Command>> {
        let mut rewritten = Rewritten::new();
        if let Some(picked) = self.lines_alone(held) {
            let take_off = picked
                .iter()
                .all(|(drawn, picked)| picked.iter().all(|&at| drawn.lines[at].kind == kind));
            for (mut drawn, picked) in picked {
                for at in picked {
                    if take_off {
                        self.take_off(&mut drawn.lines[at], &mut rewritten);
                    } else if drawn.lines[at].kind != kind {
                        self.turn_line(&mut drawn, at, kind, &mut rewritten)?;
                    }
                }
            }
        } else {
            let aims = self.line_aims(held);
            let take_off = aims.iter().all(|(drawn, aim)| {
                drawn
                    .lines
                    .iter()
                    .any(|line| aim.covered_by(line) && line.kind == kind)
            });
            for (mut drawn, aim) in aims {
                let there = |line: &Line| aim.covered_by(line) && line.kind == kind;
                if !take_off && drawn.lines.iter().any(there) {
                    continue;
                }
                for line in &mut drawn.lines {
                    let goes = if take_off {
                        there(line)
                    } else {
                        line.kind == kind && aim.overlapped_by(line)
                    };
                    if goes {
                        self.take_off(line, &mut rewritten);
                    }
                }
                if take_off {
                    continue;
                }
                match drawn.lines.iter().position(|line| aim.covered_by(line)) {
                    Some(at) => self.turn_line(&mut drawn, at, kind, &mut rewritten)?,
                    None => self.draw_line(&drawn, &aim, kind, &mut rewritten)?,
                }
            }
        }
        let commands: Vec<Command> = set_directions(rewritten).collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// The kinds of the four that [`Session::line_toggle`] would take off.
    pub(super) fn direction_line_marks(&self, held: &[Source]) -> Vec<LineKind> {
        // The kinds there for each line held, or for the notes of each staff.
        let there: Vec<Vec<LineKind>> = match self.lines_alone(held) {
            Some(picked) => picked
                .iter()
                .flat_map(|(drawn, picked)| picked.iter().map(|&at| vec![drawn.lines[at].kind]))
                .collect(),
            None => self
                .line_aims(held)
                .iter()
                .map(|(drawn, aim)| {
                    let covering = drawn.lines.iter().filter(|line| aim.covered_by(line));
                    covering.map(|line| line.kind).collect()
                })
                .collect(),
        };
        [
            LineKind::Line,
            LineKind::DashedLine,
            LineKind::Bracket,
            LineKind::DashedBracket,
        ]
        .into_iter()
        .filter(|kind| !there.is_empty() && there.iter().all(|kinds| kinds.contains(kind)))
        .collect()
    }

    fn take_off(&self, line: &mut Line, rewritten: &mut Rewritten) {
        for end in [Some(line.start), line.stop].into_iter().flatten() {
            self.slots(rewritten, end.on.event)[end.index] = None;
        }
        line.gone = true;
    }

    /// Writes a new line over `aim`. Its removals are to be made first, since
    /// the list of the first event is closed up to put the start in its place.
    fn draw_line(
        &self,
        drawn: &Drawn,
        aim: &Aim,
        kind: LineKind,
        rewritten: &mut Rewritten,
    ) -> Option<()> {
        let number = drawn.free_number(None, (aim.first.at.0, aim.last.at.0), None)?;
        let slots = self.slots(rewritten, aim.first.event);
        slots.retain(Option::is_some);
        let list: Vec<Direction> = slots.iter().flatten().cloned().collect();
        let words = words_for_a_line(&list);
        let place = match (words, list.last().map(|last| &last.kind)) {
            (Some(words), _) => words + 1,
            // A line right after words is read as theirs, which would take
            // tempo words from the score.
            (None, Some(DirectionKind::Words { .. })) => 0,
            (None, _) => list.len(),
        };
        let placement = words.and_then(|words| list[words].placement);
        let (start, stop) = ends_of(kind, number, placement, words.is_some(), aim.last.length);
        slots.insert(place, Some(start));
        self.slots(rewritten, aim.last.event).push(Some(stop));
        Some(())
    }

    /// Writes the line at `at` anew as `kind` over the same notes.
    fn turn_line(
        &self,
        drawn: &mut Drawn,
        at: usize,
        kind: LineKind,
        rewritten: &mut Rewritten,
    ) -> Option<()> {
        let line = &drawn.lines[at];
        let start = line.start;
        // The last note under the line, which a file may stop on the next one.
        let last = line.stop.map(|stop| {
            drawn
                .events
                .iter()
                .filter(|on| {
                    on.voice == stop.on.voice && on.at >= start.on.at && on.at < line.reach
                })
                .max_by_key(|on| on.at)
                .copied()
                .unwrap_or(stop.on)
        });
        let number = drawn.free_number(
            Some(at),
            (start.on.at.0, last.unwrap_or(start.on).at.0),
            Some(line.number),
        )?;

        let slots = self.slots(rewritten, start.on.event);
        let old = slots[start.index].clone()?;
        let worded = slots[..start.index]
            .iter()
            .flatten()
            .next_back()
            .is_some_and(|words| opens(words, &old));
        let length = last.map_or_else(Beats::default, |last| last.length);
        let (mut opening, closing) = ends_of(kind, number, old.placement, worded, length);
        opening.offset = old.offset;
        slots[start.index] = Some(opening);
        if let (Some(stop), Some(last)) = (line.stop, last) {
            if stop.on.event == last.event {
                self.slots(rewritten, last.event)[stop.index] = Some(closing);
            } else {
                self.slots(rewritten, stop.on.event)[stop.index] = None;
                self.slots(rewritten, last.event).push(Some(closing));
            }
        }

        let line = &mut drawn.lines[at];
        (line.kind, line.number) = (kind, number);
        Some(())
    }

    /// Turns the held lines, their words and their hooks to the side opposite
    /// the first one's.
    ///
    /// `None` unless marks alone are held and some are lines.
    pub fn line_flip(&self, held: &[Source]) -> Option<Vec<Command>> {
        let picked = self.lines_alone(held)?;
        let (first, index) = held
            .iter()
            .find_map(|&source| Some((source, self.line_ink(source)?.2)))?;
        let below = picked.iter().find_map(|(drawn, _)| {
            let start = drawn.lines[drawn.line_at(first.id, index)?].start;
            let direction = self
                .event_of(start.on.event)?
                .directions()
                .get(start.index)?;
            Some(direction.placement == Some(Placement::Below))
        })?;
        let placement = Some(if below {
            Placement::Above
        } else {
            Placement::Below
        });

        let mut rewritten = Rewritten::new();
        for (drawn, picked) in &picked {
            for line in picked.iter().map(|&at| &drawn.lines[at]) {
                let slots = self.slots(&mut rewritten, line.start.on.event);
                let (before, from) = slots.split_at_mut(line.start.index);
                if let Some(words) = before.iter_mut().rev().flatten().next()
                    && opens(words, from[0].as_ref()?)
                {
                    words.placement = placement;
                    // An imported height would keep it on the old side.
                    words.source_height = None;
                }
                for end in [Some(line.start), line.stop].into_iter().flatten() {
                    let direction = self.slots(&mut rewritten, end.on.event)[end.index].as_mut()?;
                    direction.placement = placement;
                    direction.source_height = None;
                    if let DirectionKind::BracketStart { end, .. }
                    | DirectionKind::BracketStop { end, .. } = &mut direction.kind
                        && *end != LineEnd::None
                    {
                        *end = hook_towards_staff(placement);
                    }
                }
            }
        }
        Some(set_directions(rewritten).collect())
    }

    /// Puts `words` before the start at `index` of `event`, which no words
    /// open, and turns the line to their side.
    pub(super) fn open_with_words(
        &self,
        (part, staff): (usize, usize),
        (event, index): (Id, usize),
        mut words: Direction,
        rewritten: &mut Rewritten,
    ) -> Option<()> {
        let drawn = drawn(&self.score.parts[part].staves[staff]);
        let stop = drawn
            .line_at(event, index)
            .and_then(|at| drawn.lines[at].stop)
            .map(|stop| (stop.on.event, stop.index));
        for (event, index) in [Some((event, index)), stop].into_iter().flatten() {
            let direction = self.slots(rewritten, event)[index].as_mut()?;
            direction.placement = words.placement;
            direction.source_height = None;
            match &mut direction.kind {
                DirectionKind::BracketStart { end, .. } => *end = LineEnd::None,
                DirectionKind::BracketStop { end, .. } if *end != LineEnd::None => {
                    *end = hook_towards_staff(words.placement);
                }
                _ => {}
            }
        }
        let slots = self.slots(rewritten, event);
        words.offset = slots[index].as_ref()?.offset;
        slots.insert(index, Some(words));
        Some(())
    }
}
