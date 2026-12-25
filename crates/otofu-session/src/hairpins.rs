//! Hairpins. Not spanners: each is a start and a stop among the directions of
//! two events, which nothing but their order on the staff joins.

use crate::Session;
use crate::bars::paired;
use crate::curves::places;
use otofu_engrave::layout::{Attached, Source};
use otofu_model::{
    Beats, Command, Direction, DirectionKind, Event, EventAt, Hairpin, Id, Located, Staff,
    TimeSignature,
};
use std::collections::BTreeMap;

/// An end of a hairpin: one direction of an event.
#[derive(Debug, Clone, Copy)]
pub(super) struct End {
    pub(super) event: Id,
    pub(super) index: usize,
    /// The bar, and the moment in it with the direction's own offset counted.
    at: (usize, Beats),
}

/// A hairpin, paired over the whole staff. `stop` is `None` for a start that
/// nothing closes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wedge {
    number: u8,
    shape: Hairpin,
    /// The voice it starts in.
    voice: u8,
    start: End,
    stop: Option<End>,
}

impl Wedge {
    pub(super) fn ends(&self) -> impl Iterator<Item = End> + use<> {
        std::iter::once(self.start).chain(self.stop)
    }
}

/// The hairpins of a staff in order, and the stops no start takes with their
/// numbers.
fn wedges(staff: &Staff) -> (Vec<Wedge>, Vec<(u8, End)>) {
    // In the order of the measures, voices, events and directions, which is
    // the order the engraver pairs them in.
    let mut ends = Vec::new();
    let mut time = TimeSignature::new(4, 4);
    for (bar, measure) in staff.measures.iter().enumerate() {
        if let Some(stated) = &measure.attributes.time {
            time = stated.clone();
        }
        for voice in &measure.voices {
            let mut onset = Beats::from_integer(0);
            for event in &voice.events {
                for (index, direction) in event.directions().iter().enumerate() {
                    let (number, shape) = match direction.kind {
                        DirectionKind::HairpinStart { number, shape } => (number, Some(shape)),
                        DirectionKind::HairpinStop { number } => (number, None),
                        _ => continue,
                    };
                    let end = End {
                        event: event.id(),
                        index,
                        at: (bar, onset + direction.offset),
                    };
                    ends.push((number, shape, voice.number, end));
                }
                onset += event.whole_notes(&time);
            }
        }
    }

    let lines: Vec<(u8, bool)> = ends
        .iter()
        .map(|&(number, shape, ..)| (number, shape.is_some()))
        .collect();
    let mut lone: Vec<bool> = lines.iter().map(|&(_, opens)| !opens).collect();
    let mut wedges = Vec::new();
    for (start, stop) in paired(&lines) {
        let (number, shape, voice, end) = ends[start];
        if let Some(stop) = stop {
            lone[stop] = false;
        }
        wedges.extend(shape.map(|shape| Wedge {
            number,
            shape,
            voice,
            start: end,
            stop: stop.map(|stop| ends[stop].3),
        }));
    }
    let stops = ends
        .into_iter()
        .zip(lone)
        .filter(|&(_, lone)| lone)
        .map(|((number, .., end), _)| (number, end))
        .collect();
    (wedges, stops)
}

/// The directions of the events being rewritten. One taken off is left as
/// `None`, so that the indices of the others stay what the wedges name, and
/// each event gets one `SetDirections`.
type Rewritten = BTreeMap<Id, Vec<Option<Direction>>>;

impl Session {
    fn slots<'a>(&self, rewritten: &'a mut Rewritten, event: Id) -> &'a mut Vec<Option<Direction>> {
        rewritten.entry(event).or_insert_with(|| {
            self.event_of(event)
                .into_iter()
                .flat_map(Event::directions)
                .cloned()
                .map(Some)
                .collect()
        })
    }

    /// Where `source` names an end of a hairpin.
    fn hairpin_end(&self, source: Source) -> Option<(EventAt, usize)> {
        let (Attached::Direction, index) = source.attachment()? else {
            return None;
        };
        let (Located::Chord(at) | Located::Rest(at)) = self.score.locate(source.id)? else {
            return None;
        };
        let direction = self.score.event(at)?.directions().get(index)?;
        matches!(
            direction.kind,
            DirectionKind::HairpinStart { .. } | DirectionKind::HairpinStop { .. }
        )
        .then_some((at, index))
    }

    /// The hairpins with an end among `sources`, each once. A stop that no
    /// start pairs with is not one.
    pub(super) fn picked_hairpins(&self, sources: impl Iterator<Item = Source>) -> Vec<Wedge> {
        let mut picked: Vec<Wedge> = Vec::new();
        for source in sources {
            let Some((at, index)) = self.hairpin_end(source) else {
                continue;
            };
            let found = wedges(&self.score.parts[at.part].staves[at.staff])
                .0
                .into_iter()
                .find(|wedge| {
                    wedge
                        .ends()
                        .any(|end| end.event == source.id && end.index == index)
                });
            if let Some(found) = found
                && !picked.iter().any(|wedge| {
                    (wedge.start.event, wedge.start.index) == (found.start.event, found.start.index)
                })
            {
                picked.push(found);
            }
        }
        picked
    }

    /// Draws a hairpin over what is held, one for each part on its top held
    /// staff, or takes those off where every one is already there. It runs from
    /// the first held chord to the start of the last, over the length of a
    /// chord held alone, and replaces the hairpins of its voice that it
    /// overlaps.
    ///
    /// With marks alone held, one or more of them a hairpin, those hairpins are
    /// turned to `shape` instead, or taken off where all have it already.
    ///
    /// `None` where nothing would change.
    pub fn hairpin_toggle(&self, held: &[Source], shape: Hairpin) -> Option<Vec<Command>> {
        let mut rewritten = Rewritten::new();
        if held.iter().all(|source| source.attachment().is_some())
            && held
                .iter()
                .any(|&source| self.hairpin_end(source).is_some())
        {
            let picked = self.picked_hairpins(held.iter().copied());
            let take_off = picked.iter().all(|wedge| wedge.shape == shape);
            for wedge in picked {
                if take_off {
                    for end in wedge.ends() {
                        self.slots(&mut rewritten, end.event)[end.index] = None;
                    }
                } else if wedge.shape != shape {
                    let start = wedge.start;
                    if let Some(direction) =
                        &mut self.slots(&mut rewritten, start.event)[start.index]
                    {
                        direction.kind = DirectionKind::HairpinStart {
                            number: wedge.number,
                            shape,
                        };
                    }
                }
            }
        } else {
            /// The hairpin wanted in one part, and what its staff has.
            struct Aim {
                voice: u8,
                first: Id,
                last: Id,
                /// The bar and moment of each end.
                start: (usize, Beats),
                stop: (usize, Beats),
                /// From the onset of `last`.
                reach: Beats,
                wedges: Vec<Wedge>,
                stops: Vec<(u8, End)>,
            }
            impl Aim {
                fn joins(&self, wedge: &Wedge) -> bool {
                    wedge.voice == self.voice
                        && wedge.start.event == self.first
                        && wedge.stop.is_some_and(|stop| stop.event == self.last)
                }
            }

            let ids: Vec<Id> = held.iter().map(|source| source.id).collect();
            let holds = self.held(&ids);
            let places = places(&self.score);
            // Ordered so that the first group of a part is that of its top
            // staff, its chords before its rests, in the lowest voice.
            type Groups = BTreeMap<(usize, bool, u8), BTreeMap<EventAt, Id>>;
            let mut parts: BTreeMap<usize, Groups> = BTreeMap::new();
            let chords = holds.chords.iter().map(|&id| (id, false));
            for (id, rest) in chords.chain(holds.rests.iter().map(|&id| (id, true))) {
                let Some(&at) = places.get(&id) else {
                    continue;
                };
                let measure = &self.score.parts[at.part].staves[at.staff].measures[at.measure];
                let group = (at.staff, rest, measure.voices[at.voice].number);
                parts
                    .entry(at.part)
                    .or_default()
                    .entry(group)
                    .or_default()
                    .insert(at, id);
            }

            // The onset and length of the event at `at`.
            let timed = |at: EventAt| {
                let time = self.in_force(at.part, at.staff, at.measure)?.time;
                let measure = &self.score.parts[at.part].staves[at.staff].measures[at.measure];
                let events = &measure.voices[at.voice].events;
                let onset: Beats = events[..at.event]
                    .iter()
                    .map(|event| event.whole_notes(&time))
                    .sum();
                Some((onset, events[at.event].whole_notes(&time)))
            };
            let mut aims = Vec::new();
            for groups in parts.into_values() {
                let Some(((staff, _, voice), events)) = groups.into_iter().next() else {
                    continue;
                };
                let (Some((&from, &first)), Some((&to, &last))) =
                    (events.first_key_value(), events.last_key_value())
                else {
                    continue;
                };
                let (begins, length) = timed(from)?;
                // A stop at the start of the only chord would cover nothing.
                let reach = if first == last {
                    length
                } else {
                    Beats::from_integer(0)
                };
                let (wedges, stops) = wedges(&self.score.parts[from.part].staves[staff]);
                aims.push(Aim {
                    voice,
                    first,
                    last,
                    start: (from.measure, begins),
                    stop: (to.measure, timed(to)?.0 + reach),
                    reach,
                    wedges,
                    stops,
                });
            }

            let take_off = aims.iter().all(|aim| {
                aim.wedges
                    .iter()
                    .any(|wedge| aim.joins(wedge) && wedge.shape == shape)
            });
            for aim in &aims {
                let there = |wedge: &Wedge| aim.joins(wedge) && wedge.shape == shape;
                if !take_off && aim.wedges.iter().any(there) {
                    continue;
                }
                // Two at once in one voice mean nothing, so those overlapping
                // by more than a shared moment make way. A start with no stop
                // has only its own moment.
                let replaced = |wedge: &Wedge| {
                    wedge.voice == aim.voice
                        && (aim.joins(wedge)
                            || wedge.start.at < aim.stop
                                && match wedge.stop {
                                    Some(stop) => aim.start < stop.at,
                                    None => aim.start <= wedge.start.at,
                                })
                };
                let goes = |wedge: &Wedge| {
                    if take_off {
                        there(wedge)
                    } else {
                        replaced(wedge)
                    }
                };
                for wedge in aim.wedges.iter().filter(|wedge| goes(wedge)) {
                    for end in wedge.ends() {
                        self.slots(&mut rewritten, end.event)[end.index] = None;
                    }
                }
                if take_off {
                    continue;
                }

                // A number to itself over the bars it covers, not merely a
                // pairing that comes out right over the staff: the engraver
                // pairs one system at a time.
                let meets = |from: usize, to: usize| from <= aim.stop.0 && aim.start.0 <= to;
                let kept = aim.wedges.iter().filter(|wedge| {
                    !goes(wedge)
                        && meets(
                            wedge.start.at.0,
                            wedge.stop.map_or(usize::MAX, |stop| stop.at.0),
                        )
                });
                let lone = aim
                    .stops
                    .iter()
                    .filter(|(_, stop)| meets(stop.at.0, stop.at.0));
                let taken: Vec<u8> = kept
                    .map(|wedge| wedge.number)
                    .chain(lone.map(|&(number, _)| number))
                    .collect();
                let number = (1..=u8::MAX).find(|number| !taken.contains(number))?;
                let direction = |kind, offset| Direction {
                    kind,
                    placement: None,
                    source_height: None,
                    offset,
                    shift: 0,
                    align: None,
                };
                // The start first: where both are on one event, the stop must
                // follow it to pair.
                self.slots(&mut rewritten, aim.first).push(Some(direction(
                    DirectionKind::HairpinStart { number, shape },
                    Beats::from_integer(0),
                )));
                self.slots(&mut rewritten, aim.last).push(Some(direction(
                    DirectionKind::HairpinStop { number },
                    aim.reach,
                )));
            }
        }

        let commands: Vec<Command> = rewritten
            .into_iter()
            .map(|(event, directions)| Command::SetDirections {
                event,
                directions: directions.into_iter().flatten().collect(),
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }
}
