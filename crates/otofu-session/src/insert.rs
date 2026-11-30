//! Entering an event in insert mode: it goes in at the onset and the later
//! events of the voice move later by its length, while the rests after it
//! take up the push.
//!
//! The plan is one stretch of the voice, from where the rest holding the onset
//! starts to where the push has been absorbed, written again as the rests
//! before the onset, the entered event, whatever the push moved, and what is
//! left of the rest that absorbed the last of it. Events are moved by being
//! removed and inserted again with their ids, which is what keeps their
//! curves, and what lets an undo put back the same things.

use super::{
    Entry, Landing, Mint, Session, is_plain_rest, is_spacer, is_tuplet_member, rehomed,
    silence_rest,
};
use otofu_model::{Beats, Command, Direction, Event, Id, Spanner, SpannerKind, TimeSignature};
use std::collections::BTreeSet;

/// Whether the push may use an event up: a rest that is only time. A rest
/// carrying a fermata or a clef change says something at that moment, so it is
/// moved rather than absorbed.
fn is_absorbable(event: &Event) -> bool {
    is_plain_rest(event) && event.fermata().is_none() && event.clef_change().is_none()
}

impl Session {
    /// What putting `event` in at the landing takes in insert mode, as one
    /// batch; see [`Session::entry`].
    ///
    /// `event` carries the ids its notes are entered under, and `mint` names
    /// the rest of what the batch inserts: once any id is named ahead of
    /// time, every new thing in the batch has to be, or the ones left for
    /// apply time are minted the same numbers.
    ///
    /// For now the push has to be absorbed within the bar of the onset, and
    /// that bar has to have a metre. Anything else answers `None`.
    pub(super) fn insertion(
        &self,
        landing: &Landing,
        event: Event,
        entered: Vec<Id>,
        mint: &mut Mint<impl Iterator<Item = Id>>,
    ) -> Option<Entry> {
        let events = landing.events;
        let onsets = &landing.onsets;
        let time = &landing.time;
        let onset = landing.onset;
        let zero = Beats::from_integer(0);

        // A free bar has no length to fill, so there is nothing to absorb a
        // push into.
        if matches!(time, TimeSignature::Free) {
            return None;
        }
        // A bar written longer than its metre keeps the length it has, and
        // one written shorter has unwritten silence at its end.
        let capacity = time.measure_length().max(landing.filled);
        let length = event.whole_notes(time);

        // Where the rewritten stretch starts: at the rest the onset is in,
        // or at the onset itself on a note.
        let (first, from) = landing.rest.unwrap_or((landing.first, onset));

        // Walk forward from the onset. A rest absorbs what it can; anything
        // else is carried along behind the entered event.
        let mut absorbed = zero;
        let mut moved: Vec<Event> = Vec::new();
        // Each absorbed rest's directions, with where the rest stood.
        let mut spent: Vec<(Beats, Vec<Direction>)> = Vec::new();
        // Where the push ends, where the last rest absorbing it ends, and
        // whether that rest was a spacer.
        let mut left: Option<(Beats, Beats, bool)> = None;
        let mut end = events.len();
        for index in first..events.len() {
            let held = &events[index];
            if is_tuplet_member(held) {
                return None;
            }
            // A rest holding the onset is cut there: what follows the onset
            // is a bare rest, and what precedes it stays as it was.
            let cut = index == first && landing.rest.is_some() && onset > onsets[index];
            if !cut && !is_absorbable(held) {
                moved.push(held.clone());
                continue;
            }
            let start = if cut { onset } else { onsets[index] };
            let span = onsets[index] + held.whole_notes(time) - start;
            let directions = if cut {
                Vec::new()
            } else {
                held.directions().to_vec()
            };
            spent.push((start, directions));
            if absorbed + span >= length {
                left = Some((start + (length - absorbed), start + span, is_spacer(held)));
                end = index + 1;
                break;
            }
            absorbed += span;
        }
        if left.is_none() {
            // The silence nobody wrote down, at the end of the bar.
            let start = landing.filled.max(onset);
            if absorbed + (capacity - start) < length {
                return None;
            }
            left = Some((start + (length - absorbed), capacity, false));
        }
        let (pushed_to, until, spacer_left) = left?;

        // The stretch, as it is written afterwards.
        let mut standing: Vec<Event> = Vec::new();
        if onset > from {
            let mut durations = time.rests(from, onset - from).into_iter();
            let mut spacer = false;
            if let Some(cut) = events.get(first) {
                // The rest that was cut keeps everything it carried.
                let mut kept = cut.clone();
                spacer = is_spacer(cut);
                if let (Event::Rest(rest), Some(duration)) = (&mut kept, durations.next()) {
                    rest.duration = duration;
                }
                standing.push(kept);
            }
            standing.extend(durations.map(|duration| Event::Rest(silence_rest(spacer, duration))));
        }
        standing.push(event);
        // Explicit beaming does not survive a rhythmic shift.
        for held in &mut moved {
            if let Event::Chord(chord) = held {
                chord.beams.clear();
            }
        }
        standing.extend(moved);
        standing.extend(
            time.rests(pushed_to, until - pushed_to)
                .into_iter()
                .map(|duration| Event::Rest(silence_rest(spacer_left, duration))),
        );
        for held in &mut standing {
            mint.adopt(held);
        }

        // A direction keeps the bar position it was written at, on whatever
        // now stands there. They go in back to front so that those of
        // earlier rests end up first.
        let mut starts = Vec::with_capacity(standing.len());
        let mut at = from;
        for held in &standing {
            starts.push(at);
            at += held.whole_notes(time);
        }
        debug_assert_eq!(at, until, "the stretch must end where it began to end");
        for (was, directions) in spent.into_iter().rev() {
            if directions.is_empty() {
                continue;
            }
            let target = starts.iter().rposition(|start| *start <= was)?;
            let mut merged = rehomed(directions, was, starts[target]);
            merged.extend(standing[target].directions().to_vec());
            *standing[target].directions_mut() = merged;
        }

        // A curve with an end on an event that is taken out has to go before
        // it, and comes back after the event is in again. A tie into the
        // event at the onset from outside it would now jump over the entered
        // one, so that one does not come back.
        let removed: BTreeSet<Id> = events[first..end].iter().flat_map(Event::ids).collect();
        let at_onset: BTreeSet<Id> = match landing.rest {
            Some(_) => BTreeSet::new(),
            None => events[first].ids().into_iter().collect(),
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
        commands.extend(events[..first].iter().chain(&events[end..]).filter_map(
            |held| match held {
                Event::Chord(chord) if !chord.beams.is_empty() => Some(Command::SetBeams {
                    chord: chord.id,
                    beams: Vec::new(),
                }),
                _ => None,
            },
        ));
        commands.extend(
            events[first..end]
                .iter()
                .map(|held| Command::RemoveEvent { id: held.id() }),
        );
        // They share one `after` and so go in backwards, each landing in
        // front of the one before it.
        let anchor = first.checked_sub(1).map(|index| events[index].id());
        commands.extend(standing.into_iter().rev().map(|held| Command::InsertEvent {
            voice: landing.at,
            after: anchor,
            event: held,
        }));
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
