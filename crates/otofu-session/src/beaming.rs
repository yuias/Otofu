//! Beams set by hand: breaking and joining them between notes, and giving them
//! back to the metre.
//!
//! One written marker switches a whole voice of a bar to the written grouping,
//! so a change writes out every group of the voice as it is drawn.

use super::{Located, Session};
use otofu_engrave::beam;
use otofu_model::{BeamAction, Command, Event, Id, Voice};
use std::collections::BTreeMap;

impl Session {
    /// What joining the held notes under one beam takes, or breaking the beam
    /// where they all are under one already. A note with no held neighbour is
    /// joined to the note before it, or parted from it.
    ///
    /// `None` where no beam can go between any of them: over a rest, a
    /// barline, or a quarter or longer.
    pub fn beam_toggle(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let mut held: BTreeMap<(usize, usize, usize, usize), Vec<usize>> = BTreeMap::new();
        for chord in self.held(ids).chords {
            let Located::Chord(at) = self.score.locate(chord)? else {
                continue;
            };
            held.entry((at.part, at.staff, at.measure, at.voice))
                .or_default()
                .push(at.event);
        }

        // Each voice with where its groups join a chord to the one before it,
        // and the joins the command is about.
        let mut voices = Vec::new();
        for ((part, staff, measure, voice), events) in held {
            let time = self.in_force(part, staff, measure)?.time;
            let voice = &self.score.parts[part].staves[staff].measures[measure].voices[voice];
            let mut joined = vec![false; voice.events.len()];
            for group in beam::groups(voice, &time) {
                for pair in group.events.windows(2) {
                    joined[pair[1]] = pair[1] == pair[0] + 1;
                }
            }
            let can = |at: usize| at > 0 && beamable(&voice.events[at - 1..=at]);
            let within: Vec<usize> = events
                .iter()
                .copied()
                .filter(|&at| at > 0 && events.contains(&(at - 1)) && can(at))
                .collect();
            let about = if within.is_empty() {
                events.into_iter().filter(|&at| can(at)).collect()
            } else {
                within
            };
            voices.push((voice, joined, about));
        }
        let breaks = voices
            .iter()
            .all(|(_, joined, about)| about.iter().all(|&at| joined[at]));
        let commands: Vec<Command> = voices
            .into_iter()
            .filter(|(.., about)| !about.is_empty())
            .flat_map(|(voice, was, about)| {
                let mut joined = was.clone();
                for at in about {
                    joined[at] = !breaks;
                }
                written(voice, &was, &joined)
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// What taking the written beams off the voices of the held notes takes, in
    /// the bars those are in, so that the metre beams them.
    ///
    /// `None` where they have none.
    pub fn beam_auto(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let mut voices = BTreeMap::new();
        for chord in self.held(ids).chords {
            let Located::Chord(at) = self.score.locate(chord)? else {
                continue;
            };
            let voice = &self.score.parts[at.part].staves[at.staff].measures[at.measure].voices;
            voices.insert((at.part, at.staff, at.measure, at.voice), &voice[at.voice]);
        }
        let commands: Vec<Command> = voices
            .values()
            .flat_map(|voice| &voice.events)
            .filter_map(|event| match event {
                Event::Chord(chord) if !chord.beams.is_empty() => Some(Command::SetBeams {
                    chord: chord.id,
                    beams: Vec::new(),
                }),
                _ => None,
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }
}

/// Whether every one of `events` can stand under a beam.
fn beamable(events: &[Event]) -> bool {
    events.iter().all(|event| {
        matches!(event, Event::Chord(chord) if !chord.is_hidden()) && beam::levels(event) > 0
    })
}

/// Writes the beams of `voice` so that a chord is joined to the one before it
/// where `joined` says, where the groups were as `was` says. A group that stays
/// as it is written keeps its deeper levels.
fn written(voice: &Voice, was: &[bool], joined: &[bool]) -> Vec<Command> {
    let count = voice.events.len();
    let mut beams: Vec<Option<Vec<BeamAction>>> = vec![None; count];
    let mut start = 0;
    while start < count {
        let end = (start + 1..count).find(|&at| !joined[at]).unwrap_or(count);
        let same = was[start..end] == joined[start..end] && !was.get(end).is_some_and(|&on| on);
        for at in start..end {
            let Event::Chord(chord) = &voice.events[at] else {
                continue;
            };
            let wanted = match end - start {
                1 => Vec::new(),
                _ => levels_of(&voice.events[start..end], at - start),
            };
            if !(same && chord.beams.is_empty() == wanted.is_empty()) && chord.beams != wanted {
                beams[at] = Some(wanted);
            }
        }
        start = end;
    }

    // With no marker left the metre would beam the voice again. A stub on a
    // chord of its own marks it as written and is drawn as its flag.
    let marked = voice.events.iter().zip(&beams).any(|(event, wanted)| {
        matches!(event, Event::Chord(chord) if !wanted.as_ref().unwrap_or(&chord.beams).is_empty())
    });
    if !marked && let Some(at) = (1..count).find(|&at| was[at] && !joined[at]) {
        beams[at] = Some(vec![BeamAction::ForwardHook]);
    }
    voice
        .events
        .iter()
        .zip(beams)
        .filter_map(|(event, beams)| {
            Some(Command::SetBeams {
                chord: event.id(),
                beams: beams?,
            })
        })
        .collect()
}

/// The markers of the chord at `at` in a group of two or more, for each level
/// its value has.
fn levels_of(group: &[Event], at: usize) -> Vec<BeamAction> {
    let depth = beam::levels;
    (0..depth(&group[at]))
        .map(|level| {
            let behind = at > 0 && depth(&group[at - 1]) > level;
            let ahead = group.get(at + 1).is_some_and(|next| depth(next) > level);
            match (behind, ahead) {
                (true, true) => BeamAction::Continue,
                (false, true) => BeamAction::Begin,
                (true, false) => BeamAction::End,
                (false, false) if at == 0 => BeamAction::ForwardHook,
                (false, false) => BeamAction::BackwardHook,
            }
        })
        .collect()
}
