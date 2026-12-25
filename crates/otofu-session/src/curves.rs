//! Ties and slurs, and the repair of the ties an edit cuts.

use crate::Session;
use crate::keys::{notes_of, sign_context};
use otofu_model::{Command, EventAt, Id, Score, SpannerKind};
use std::collections::{BTreeSet, HashMap, HashSet};

/// The event after `at` in its voice: past the bar's last, the first event of
/// the voice of the same number in the next bar of the staff. No other voice
/// stands in, since a tie cannot be said to go on into it.
fn following(score: &Score, at: EventAt) -> Option<EventAt> {
    let measures = &score.parts[at.part].staves[at.staff].measures;
    let voice = &measures[at.measure].voices[at.voice];
    if at.event + 1 < voice.events.len() {
        return Some(EventAt {
            event: at.event + 1,
            ..at
        });
    }
    let measure = at.measure + 1;
    let voices = &measures.get(measure)?.voices;
    let next = voices.iter().position(|held| held.number == voice.number)?;
    (!voices[next].events.is_empty()).then_some(EventAt {
        measure,
        voice: next,
        event: 0,
        ..at
    })
}

/// [`following`] looking back.
#[expect(
    dead_code,
    reason = "nothing reaches back until ties and slurs can be toggled"
)]
fn preceding(score: &Score, at: EventAt) -> Option<EventAt> {
    if let Some(event) = at.event.checked_sub(1) {
        return Some(EventAt { event, ..at });
    }
    let measures = &score.parts[at.part].staves[at.staff].measures;
    let number = measures[at.measure].voices[at.voice].number;
    let measure = at.measure.checked_sub(1)?;
    let voices = &measures[measure].voices;
    let voice = voices.iter().position(|held| held.number == number)?;
    let event = voices[voice].events.len().checked_sub(1)?;
    Some(EventAt {
        measure,
        voice,
        event,
        ..at
    })
}

/// Where everything a chord or rest answers to sits, graces included.
fn places(score: &Score) -> HashMap<Id, EventAt> {
    let mut places = HashMap::new();
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            for (measure, held) in held.measures.iter().enumerate() {
                for (voice, held) in held.voices.iter().enumerate() {
                    for (event, held) in held.events.iter().enumerate() {
                        let at = EventAt {
                            part,
                            staff,
                            measure,
                            voice,
                            event,
                        };
                        places.extend(held.ids().into_iter().map(|id| (id, at)));
                    }
                }
            }
        }
    }
    places
}

impl Session {
    /// `commands`, and what the ties they leave behind need: a tie they pull
    /// apart from the note it led to comes off, and a note no tie leads to any
    /// more prints the sign its pitch needs.
    ///
    /// A batch the score refuses comes back as it is, for
    /// [`Session::apply`] to report.
    pub(super) fn mended(&self, mut commands: Vec<Command>) -> Vec<Command> {
        let ties: Vec<_> = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .filter(|spanner| spanner.kind == SpannerKind::Tie)
            .collect();
        // Spares the copy of the score where there is nothing to repair.
        if ties.is_empty() || commands.is_empty() {
            return commands;
        }
        let mut after = self.score.clone();
        if after.apply_all(commands.clone()).is_err() {
            return commands;
        }

        let before = places(&self.score);
        let now = places(&after);
        let joined = |score: &Score, places: &HashMap<Id, EventAt>, from: Id, to: Id| {
            let (Some(&from), Some(&to)) = (places.get(&from), places.get(&to)) else {
                return false;
            };
            following(score, from) == Some(to)
        };
        // A tie that never joined neighbours, such as one across staves, is as
        // the source wrote it and stays.
        let parted: Vec<Id> = after
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .filter(|tie| {
                tie.kind == SpannerKind::Tie
                    && joined(&self.score, &before, tie.from, tie.to)
                    && !joined(&after, &now, tie.from, tie.to)
            })
            .map(|tie| tie.id)
            .collect();
        commands.extend(parted.iter().map(|&id| Command::RemoveSpanner { id }));
        // Off the copy too, so that the notes they led to get their signs.
        for part in &mut after.parts {
            part.spanners
                .retain(|spanner| !parted.contains(&spanner.id));
        }

        let tied: HashSet<Id> = after
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .filter(|spanner| spanner.kind == SpannerKind::Tie)
            .map(|spanner| spanner.to)
            .collect();
        let freed: HashSet<Id> = ties
            .iter()
            .map(|tie| tie.to)
            .filter(|to| !tied.contains(to))
            .collect();
        let staves: BTreeSet<(usize, usize)> = freed
            .iter()
            .filter_map(|id| now.get(id))
            .map(|at| (at.part, at.staff))
            .collect();
        for (part, staff) in staves {
            let (arrived, measures) = sign_context(&after, part, staff);
            for (measure, key, time) in measures {
                if !notes_of(measure).any(|note| freed.contains(&note.id)) {
                    continue;
                }
                let mut signed = measure.clone();
                signed.write_accidentals(&key, &time, &arrived);
                // Only the freed notes: what else is unsigned was so before.
                commands.extend(notes_of(measure).zip(notes_of(&signed)).filter_map(
                    |(note, wanted)| {
                        (freed.contains(&note.id)
                            && note.accidental.is_none()
                            && wanted.accidental.is_some())
                        .then_some(Command::SetAccidental {
                            note: note.id,
                            accidental: wanted.accidental,
                        })
                    },
                ));
            }
        }
        commands
    }
}
