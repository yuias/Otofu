//! Entering an event in insert mode: it goes in at the onset and the later
//! events of the voice move later by its length, while the rests after it
//! take up the push.
//!
//! The plan is one stretch of the voice, from where the rest holding the onset
//! starts to where the push has been absorbed, written again as the rests
//! before the onset, the entered event, whatever the push moved, and what is
//! left of the rest that absorbed the last of it. The stretch runs on into
//! the following bars of the staff when the rests of the first one are not
//! enough, the voice followed by its number and each bar read under its own
//! metre. Events are moved by being removed and inserted again with their
//! ids, which is what keeps their curves, and what lets an undo put back the
//! same things.

use super::{
    Entry, Landing, Mint, Session, is_plain_rest, is_spacer, is_tuplet_member, rehomed,
    silence_rest,
};
use otofu_engrave::place::Spot;
use otofu_model::{
    Beats, Command, Direction, Duration, Event, Id, Spanner, SpannerKind, TimeSignature, VoiceRef,
};
use std::collections::BTreeSet;

/// Whether the push may use an event up: a rest that is only time. A rest
/// carrying a fermata or a clef change says something at that moment, so it is
/// moved rather than absorbed.
fn is_absorbable(event: &Event) -> bool {
    is_plain_rest(event) && event.fermata().is_none() && event.clef_change().is_none()
}

/// One bar of the voice that a push runs through.
struct Stretch<'a> {
    measure: Id,
    events: &'a [Event],
    /// The start of each event, from the start of the bar.
    onsets: Vec<Beats>,
    time: TimeSignature,
    /// How long the events run; the silence after it up to `capacity` is
    /// unwritten.
    filled: Beats,
    /// What the bar holds: its metre, or the length it is written at where
    /// that is more.
    capacity: Beats,
    /// The events from `first` up to `end` are the ones the push takes out.
    first: usize,
    end: usize,
    /// Each absorbed rest's directions, with where the rest stood in the bar.
    spent: Vec<(Beats, Vec<Direction>)>,
}

impl Session {
    /// The bar `index` of a staff as the voice `number` has it, which is
    /// silence where the bar lacks the voice. `previous` is the metre of the
    /// bar before, which holds where this one states none. `None` past the
    /// last bar, and where the bar has no metre to fill.
    fn stretch(
        &self,
        part: usize,
        staff: usize,
        index: usize,
        number: u8,
        previous: &TimeSignature,
    ) -> Option<Stretch<'_>> {
        let measure = self
            .score
            .parts
            .get(part)?
            .staves
            .get(staff)?
            .measures
            .get(index)?;
        let time = measure
            .attributes
            .time
            .clone()
            .unwrap_or_else(|| previous.clone());
        if matches!(time, TimeSignature::Free) {
            return None;
        }
        let events = measure
            .voices
            .iter()
            .find(|voice| voice.number == number)
            .map_or(&[][..], |voice| &voice.events);
        let mut onsets = Vec::with_capacity(events.len());
        let mut filled = Beats::default();
        for event in events {
            onsets.push(filled);
            filled += event.whole_notes(&time);
        }
        Some(Stretch {
            measure: measure.id,
            events,
            onsets,
            capacity: time.measure_length().max(filled),
            time,
            filled,
            first: 0,
            end: events.len(),
            spent: Vec::new(),
        })
    }

    /// What putting `event` in at the landing takes in insert mode, as one
    /// batch; see [`Session::entry`].
    ///
    /// `event` carries the ids its notes are entered under, and `mint` names
    /// the rest of what the batch inserts: once any id is named ahead of
    /// time, every new thing in the batch has to be, or the ones left for
    /// apply time are minted the same numbers.
    ///
    /// For now nothing may straddle a barline, the push has to be absorbed
    /// before the end of the staff, and every bar it runs through has to have
    /// a metre and no tuplet or tremolo pair. A moved whole-bar rest that
    /// would need more than one rest where it lands is refused too. Anything
    /// else answers `None`.
    pub(super) fn insertion(
        &self,
        spot: Spot,
        landing: &Landing,
        event: Event,
        entered: Vec<Id>,
        mint: &mut Mint<impl Iterator<Item = Id>>,
    ) -> Option<Entry> {
        let onset = landing.onset;
        let zero = Beats::from_integer(0);
        let number = landing.at.number;

        // A free bar has no length to fill, so there is nothing to absorb a
        // push into.
        if matches!(landing.time, TimeSignature::Free) {
            return None;
        }
        let length = event.whole_notes(&landing.time);

        // Where the rewritten stretch starts: at the rest the onset is in,
        // or at the onset itself on a note.
        let (first, from) = landing.rest.unwrap_or((landing.first, onset));

        // Walk forward from the onset, bar by bar. A rest absorbs what it
        // can, and so does the silence at the end of a short bar; anything
        // else is carried along behind the entered event.
        let mut absorbed = zero;
        // What is carried, with its length where it stood.
        let mut moved: Vec<(Event, Beats)> = Vec::new();
        let mut bars: Vec<Stretch> = Vec::new();
        // Where the push ends and where the last rest absorbing it ends, in
        // the last bar, and whether that rest was a spacer.
        let (pushed_to, until, spacer_left) = 'walk: loop {
            let index = spot.measure + bars.len();
            let mut bar = if bars.is_empty() {
                Stretch {
                    measure: landing.at.measure,
                    events: landing.events,
                    onsets: landing.onsets.clone(),
                    time: landing.time.clone(),
                    filled: landing.filled,
                    capacity: landing.time.measure_length().max(landing.filled),
                    first,
                    end: landing.events.len(),
                    spent: Vec::new(),
                }
            } else {
                self.stretch(
                    spot.part,
                    spot.staff,
                    index,
                    number,
                    &bars[bars.len() - 1].time,
                )?
            };
            for at in bar.first..bar.events.len() {
                let held = &bar.events[at];
                if is_tuplet_member(held) {
                    return None;
                }
                // A rest holding the onset is cut there: what follows the
                // onset is a bare rest, and what precedes it stays as it was.
                let cut = bars.is_empty()
                    && at == first
                    && landing.rest.is_some()
                    && onset > bar.onsets[at];
                if !cut && !is_absorbable(held) {
                    moved.push((held.clone(), held.whole_notes(&bar.time)));
                    continue;
                }
                let start = if cut { onset } else { bar.onsets[at] };
                let span = bar.onsets[at] + held.whole_notes(&bar.time) - start;
                let directions = if cut {
                    Vec::new()
                } else {
                    held.directions().to_vec()
                };
                bar.spent.push((start, directions));
                if absorbed + span >= length {
                    bar.end = at + 1;
                    let left = (start + (length - absorbed), start + span, is_spacer(held));
                    bars.push(bar);
                    break 'walk left;
                }
                absorbed += span;
            }

            // The silence nobody wrote down, at the end of the bar.
            let start = if bars.is_empty() {
                bar.filled.max(onset)
            } else {
                bar.filled
            };
            if start < bar.capacity {
                let span = bar.capacity - start;
                if absorbed + span >= length {
                    let left = (start + (length - absorbed), bar.capacity, false);
                    bars.push(bar);
                    break 'walk left;
                }
                absorbed += span;
            }
            bars.push(bar);
        };

        // The stretch, as it is written afterwards, each with how long it
        // runs.
        let time = &landing.time;
        let mut standing: Vec<(Event, Beats)> = Vec::new();
        if onset > from {
            let mut durations = time.rests(from, onset - from).into_iter();
            let mut spacer = false;
            if let Some(cut) = landing.events.get(first) {
                // The rest that was cut keeps everything it carried.
                let mut kept = cut.clone();
                spacer = is_spacer(cut);
                if let (Event::Rest(rest), Some(duration)) = (&mut kept, durations.next()) {
                    rest.duration = duration;
                }
                standing.push((kept, zero));
            }
            standing.extend(
                durations.map(|duration| (Event::Rest(silence_rest(spacer, duration)), zero)),
            );
            for (held, span) in &mut standing {
                *span = held.whole_notes(time);
            }
        }
        standing.push((event, length));
        // Explicit beaming does not survive a rhythmic shift.
        for (held, _) in &mut moved {
            if let Event::Chord(chord) = held {
                chord.beams.clear();
            }
        }
        standing.extend(moved);
        let last = bars.len() - 1;
        let time_last = &bars[last].time;
        standing.extend(
            time_last
                .rests(pushed_to, until - pushed_to)
                .into_iter()
                .map(|duration| {
                    let rest = Event::Rest(silence_rest(spacer_left, duration));
                    let span = rest.whole_notes(time_last);
                    (rest, span)
                }),
        );
        for (held, _) in &mut standing {
            mint.adopt(held);
        }

        // Lay the stretch out from where it starts, each bar filled to what
        // it holds. Nothing is cut at a barline, so an event that does not
        // end where a bar ends cannot be taken.
        let mut laid: Vec<Vec<(Beats, Event)>> = bars.iter().map(|_| Vec::new()).collect();
        let (mut at, mut position) = (0, from);
        for (mut held, span) in standing {
            if position + span > bars[at].capacity {
                return None;
            }
            // `Measure` is the length of the bar that holds it, so a moved
            // one is spelled for where it lands.
            if let Event::Rest(rest) = &mut held
                && rest.duration == Duration::Measure
            {
                let mut spelled = bars[at].time.rests(position, span);
                if spelled.len() != 1 {
                    return None;
                }
                rest.duration = spelled.remove(0);
            }
            laid[at].push((position, held));
            position += span;
            if position == bars[at].capacity && at < last {
                at += 1;
                position = zero;
            }
        }
        debug_assert_eq!(
            (at, position),
            (last, until),
            "the stretch must end where it began to end"
        );

        // A direction keeps the bar position it was written at, on whatever
        // now stands there. They go in back to front so that those of
        // earlier rests end up first.
        for (bar, laid) in bars.iter().zip(&mut laid) {
            for (was, directions) in bar.spent.iter().rev() {
                if directions.is_empty() {
                    continue;
                }
                let target = laid.iter().rposition(|(start, _)| start <= was)?;
                let mut merged = rehomed(directions.clone(), *was, laid[target].0);
                merged.extend(laid[target].1.directions().to_vec());
                *laid[target].1.directions_mut() = merged;
            }
        }

        // A curve with an end on an event that is taken out has to go before
        // it, and comes back after the event is in again. A tie into the
        // event at the onset from outside it would now jump over the entered
        // one, so that one does not come back.
        let removed: BTreeSet<Id> = bars
            .iter()
            .flat_map(|bar| &bar.events[bar.first..bar.end])
            .flat_map(Event::ids)
            .collect();
        let at_onset: BTreeSet<Id> = match landing.rest {
            Some(_) => BTreeSet::new(),
            None => landing.events[first].ids().into_iter().collect(),
        };
        let curves: Vec<Spanner> = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .filter(|spanner| removed.contains(&spanner.from) || removed.contains(&spanner.to))
            .copied()
            .collect();

        let mut commands: Vec<Command> = curves
            .iter()
            .map(|spanner| Command::RemoveSpanner { id: spanner.id })
            .collect();
        commands.extend(bars.iter().flat_map(|bar| {
            bar.events[..bar.first]
                .iter()
                .chain(&bar.events[bar.end..])
                .filter_map(|held| match held {
                    Event::Chord(chord) if !chord.beams.is_empty() => Some(Command::SetBeams {
                        chord: chord.id,
                        beams: Vec::new(),
                    }),
                    _ => None,
                })
        }));
        commands.extend(
            bars.iter()
                .flat_map(|bar| &bar.events[bar.first..bar.end])
                .map(|held| Command::RemoveEvent { id: held.id() }),
        );
        // They share one `after` in a bar and so go in backwards, each
        // landing in front of the one before it. In the bars after the first
        // the stretch starts at the front.
        for (bar, laid) in bars.iter().zip(laid) {
            let anchor = bar.first.checked_sub(1).map(|index| bar.events[index].id());
            commands.extend(
                laid.into_iter()
                    .rev()
                    .map(|(_, held)| Command::InsertEvent {
                        voice: VoiceRef {
                            measure: bar.measure,
                            number,
                        },
                        after: anchor,
                        event: held,
                    }),
            );
        }
        commands.extend(
            curves
                .into_iter()
                .filter(|spanner| {
                    spanner.kind != SpannerKind::Tie
                        || !at_onset.contains(&spanner.to)
                        || at_onset.contains(&spanner.from)
                })
                .map(|spanner| Command::AddSpanner { spanner }),
        );
        Some(Entry {
            onset,
            commands,
            entered,
        })
    }
}
