//! Beams set by hand: breaking and joining them between notes, and giving them
//! back to the metre.
//!
//! One written marker switches a whole voice of a bar to the written grouping,
//! so a change writes out every group of the voice as it is drawn.

use super::{Located, Session, mended_beams};
use otofu_engrave::beam;
use otofu_model::{BeamAction, Chord, Command, Event, Id, Measure, Score, TimeSignature, Voice};
use std::collections::{BTreeMap, HashMap, HashSet};

/// What the Beams menu ticks; `None` where the item does nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BeamMarks {
    /// Whether the secondary beams are broken at every place the held notes
    /// name.
    pub secondary: Option<bool>,
    /// Whether every group with a held note has a level beam.
    pub flat: Option<bool>,
}

/// How the chords of a voice are beamed to one another.
#[derive(Clone, PartialEq)]
struct Beaming {
    /// Whether each chord is under one beam with the one before it.
    joined: Vec<bool>,
    /// The inner levels of that beam broken before each chord, a bit for each.
    parted: Vec<u8>,
}

/// One voice of a bar that has held chords.
struct Beamed<'a> {
    voice: &'a Voice,
    beaming: Beaming,
    held: Vec<usize>,
}

impl Beamed<'_> {
    /// Where a secondary break can go: before each held chord whose neighbour
    /// before it is not held, is under one beam with it, and where both have
    /// two beams or more. Each with the levels a break there takes.
    fn places(&self) -> impl Iterator<Item = (usize, u8)> {
        self.held.iter().filter_map(|&at| {
            let before = at.checked_sub(1)?;
            let depth =
                beam::levels(&self.voice.events[before]).min(beam::levels(&self.voice.events[at]));
            (self.beaming.joined[at] && !self.held.contains(&before) && depth >= 2).then(|| {
                (
                    at,
                    (1..depth.min(8)).fold(0, |mask, level| mask | 1 << level),
                )
            })
        })
    }
}

/// Whether every place is broken from the second beam on; `None` without one.
fn all_parted(voices: &[Beamed]) -> Option<bool> {
    let mut places = voices
        .iter()
        .flat_map(|voice| {
            voice
                .places()
                .map(|(at, levels)| voice.beaming.parted[at] & levels == levels)
        })
        .peekable();
    places.peek()?;
    Some(places.all(|parted| parted))
}

/// The chords of each group with a held chord.
fn held_groups<'a>(voices: &[Beamed<'a>]) -> Vec<Vec<&'a Chord>> {
    let mut groups = Vec::new();
    for Beamed {
        voice,
        beaming,
        held,
    } in voices
    {
        let count = voice.events.len();
        let mut start = 0;
        while start < count {
            let end = (start + 1..count)
                .find(|&at| !beaming.joined[at])
                .unwrap_or(count);
            if end - start > 1 && held.iter().any(|at| (start..end).contains(at)) {
                groups.push(
                    voice.events[start..end]
                        .iter()
                        .filter_map(|event| match event {
                            Event::Chord(chord) => Some(chord),
                            Event::Rest(_) => None,
                        })
                        .collect(),
                );
            }
            start = end;
        }
    }
    groups
}

/// Whether each group is drawn level, which one chord asking makes it; `None`
/// without a group.
fn all_flat(groups: &[Vec<&Chord>]) -> Option<bool> {
    (!groups.is_empty()).then(|| {
        groups
            .iter()
            .all(|group| group.iter().any(|chord| chord.flat_beam))
    })
}

impl Session {
    /// The voices the held chords are in, as they are beamed.
    fn beamed(&self, ids: &[Id]) -> Option<Vec<Beamed<'_>>> {
        let mut held: BTreeMap<(usize, usize, usize, usize), Vec<usize>> = BTreeMap::new();
        for chord in self.held(ids).chords {
            let Located::Chord(at) = self.score.locate(chord)? else {
                continue;
            };
            held.entry((at.part, at.staff, at.measure, at.voice))
                .or_default()
                .push(at.event);
        }

        let mut voices = Vec::new();
        for ((part, staff, measure, voice), held) in held {
            let time = self.in_force(part, staff, measure)?.time;
            let voice = &self.score.parts[part].staves[staff].measures[measure].voices[voice];
            let mut beaming = Beaming {
                joined: vec![false; voice.events.len()],
                parted: vec![0; voice.events.len()],
            };
            for group in beam::groups(voice, &time) {
                for pair in group.events.windows(2) {
                    let (before, at) = (pair[0], pair[1]);
                    if at != before + 1 {
                        continue;
                    }
                    beaming.joined[at] = true;
                    if let (Event::Chord(before), Event::Chord(chord)) =
                        (&voice.events[before], &voice.events[at])
                    {
                        beaming.parted[at] = (1..8)
                            .filter(|&level| beam::breaks(&before.beams, &chord.beams, level))
                            .fold(0, |mask, level| mask | 1 << level);
                    }
                }
            }
            voices.push(Beamed {
                voice,
                beaming,
                held,
            });
        }
        Some(voices)
    }

    /// What joining the held notes under one beam takes, or breaking the beam
    /// where they all are under one already. A note with no held neighbour is
    /// joined to the note before it, or parted from it.
    ///
    /// `None` where no beam can go between any of them: over a rest, a
    /// barline, or a quarter or longer.
    pub fn beam_toggle(&self, ids: &[Id]) -> Option<Vec<Command>> {
        // Each voice with the joins the command is about.
        let voices: Vec<(Beamed, Vec<usize>)> = self
            .beamed(ids)?
            .into_iter()
            .map(|beamed| {
                let events = &beamed.held;
                let can = |at: usize| at > 0 && beamable(&beamed.voice.events[at - 1..=at]);
                let within: Vec<usize> = events
                    .iter()
                    .copied()
                    .filter(|&at| at > 0 && events.contains(&(at - 1)) && can(at))
                    .collect();
                let about = if within.is_empty() {
                    events.iter().copied().filter(|&at| can(at)).collect()
                } else {
                    within
                };
                (beamed, about)
            })
            .collect();
        let breaks = voices
            .iter()
            .all(|(beamed, about)| about.iter().all(|&at| beamed.beaming.joined[at]));
        let commands: Vec<Command> = voices
            .into_iter()
            .filter(|(_, about)| !about.is_empty())
            .flat_map(|(Beamed { voice, beaming, .. }, about)| {
                let mut wanted = beaming.clone();
                for at in about {
                    wanted.joined[at] = !breaks;
                }
                // A secondary break stays between notes that stay under one
                // beam; two newly joined are joined in full.
                for (at, parted) in wanted.parted.iter_mut().enumerate() {
                    if !(beaming.joined[at] && wanted.joined[at]) {
                        *parted = 0;
                    }
                }
                written(voice, &beaming, &wanted)
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// What the Beams menu shows of the held notes.
    pub fn beam_marks(&self, ids: &[Id]) -> BeamMarks {
        let Some(voices) = self.beamed(ids) else {
            return BeamMarks::default();
        };
        BeamMarks {
            secondary: all_parted(&voices),
            flat: all_flat(&held_groups(&voices)),
        }
    }

    /// What making the beams of the groups with held notes level takes, or
    /// giving them their slopes again where all are level. Every chord of a
    /// group is marked, so that it stays level when cut in two or when a note
    /// goes.
    ///
    /// `None` where no held note is under a beam.
    pub fn flat_toggle(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let voices = self.beamed(ids)?;
        let groups = held_groups(&voices);
        let flat = !all_flat(&groups)?;
        let commands: Vec<Command> = groups
            .into_iter()
            .flatten()
            .filter(|chord| chord.flat_beam != flat)
            .map(|chord| Command::SetFlatBeam {
                chord: chord.id,
                flat,
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// What breaking the secondary beams before the held notes takes, or
    /// joining them where every such place is broken already. The outermost
    /// beam stays as it is.
    ///
    /// `None` where there is no place for a break.
    pub fn secondary_toggle(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let voices = self.beamed(ids)?;
        let join = all_parted(&voices)?;
        let commands: Vec<Command> = voices
            .iter()
            .flat_map(|beamed| {
                let mut wanted = beamed.beaming.clone();
                for (at, levels) in beamed.places() {
                    wanted.parted[at] = if join { 0 } else { levels };
                }
                // A voice with nothing to change stays beamed by the metre.
                if wanted == beamed.beaming {
                    Vec::new()
                } else {
                    written(beamed.voice, &beamed.beaming, &wanted)
                }
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// What makes written beams agree with the values again after `commands`:
    /// a value changed to one that takes no beam leaves its group, and the
    /// inner levels of a group the batch changed are written anew. A secondary
    /// break between notes that stay under one beam stays.
    pub(super) fn evened_beams(&self, commands: &[Command]) -> Vec<Command> {
        let mut events = HashSet::new();
        let mut voices = HashSet::new();
        for command in commands {
            match command {
                Command::SetDuration { event: id, .. }
                | Command::RemoveEvent { id }
                | Command::SetBeams { chord: id, .. } => {
                    events.insert(*id);
                }
                Command::InsertEvent { voice, .. } => {
                    voices.insert((voice.measure, voice.number));
                }
                _ => {}
            }
        }
        if events.is_empty() && voices.is_empty() {
            return Vec::new();
        }
        // Without a change of value only deeper levels can come to disagree.
        let revalues = commands
            .iter()
            .any(|command| matches!(command, Command::SetDuration { .. }));
        let touched: Vec<(Id, &Voice)> = measures(&self.score)
            .flat_map(|measure| measure.voices.iter().map(move |voice| (measure.id, voice)))
            .filter(|(measure, voice)| {
                voice
                    .events
                    .iter()
                    .any(|event| written_on(event).len() > usize::from(!revalues))
                    && (voices.contains(&(*measure, voice.number))
                        || voice
                            .events
                            .iter()
                            .any(|event| events.contains(&event.id())))
            })
            .collect();
        // Spares the copy of the score where no such beam is near.
        if touched.is_empty() {
            return Vec::new();
        }
        let mut after = self.score.clone();
        if after.apply_all(commands.to_vec()).is_err() {
            return Vec::new();
        }
        let now: HashMap<(Id, u8), &Voice> = measures(&after)
            .flat_map(|measure| {
                measure
                    .voices
                    .iter()
                    .map(|voice| ((measure.id, voice.number), voice))
            })
            .collect();
        touched
            .into_iter()
            .filter_map(|(measure, was)| Some(evened(was, now.get(&(measure, was.number))?)))
            .flatten()
            .collect()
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

fn measures(score: &Score) -> impl Iterator<Item = &Measure> {
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
}

fn written_on(event: &Event) -> &[BeamAction] {
    match event {
        Event::Chord(chord) => &chord.beams,
        Event::Rest(_) => &[],
    }
}

/// [`Session::evened_beams`] for one voice, as it was and as it will be.
fn evened(was: &Voice, now: &Voice) -> Vec<Command> {
    let events = &now.events;
    let count = events.len();
    let stood: HashMap<Id, usize> = was
        .events
        .iter()
        .enumerate()
        .map(|(at, event)| (event.id(), at))
        .collect();
    let revalued = |at: usize| {
        stood
            .get(&events[at].id())
            .is_some_and(|&old| was.events[old].duration() != events[at].duration())
    };
    // Whether the batch changed a chord or what stands beside it.
    let disturbed = |at: usize| {
        stood.get(&events[at].id()).is_none_or(|&old| {
            let beside = |events: &[Event], at: Option<usize>| Some(events.get(at?)?.id());
            revalued(at)
                || written_on(&was.events[old]) != written_on(&events[at])
                || beside(&was.events, old.checked_sub(1)) != beside(events, at.checked_sub(1))
                || beside(&was.events, Some(old + 1)) != beside(events, Some(at + 1))
        })
    };
    // The values alone, since a written level counts as one of a chord's beams.
    let mut bare = events.clone();
    for event in &mut bare {
        if let Event::Chord(chord) = event {
            chord.beams.clear();
        }
    }
    let mut beams: Vec<Vec<BeamAction>> = events
        .iter()
        .map(|event| written_on(event).to_vec())
        .collect();

    // A value changed to one that takes no beam leaves its group, and the
    // rest of the group is paired again.
    let flagless: Vec<usize> = (0..count)
        .filter(|&at| !beams[at].is_empty() && beam::levels(&bare[at]) == 0 && revalued(at))
        .collect();
    let outer = |at: usize| beams[at].first().copied();
    let runs: Vec<(usize, usize)> = flagless
        .iter()
        .map(|&at| {
            use BeamAction::{Begin, Continue, End};
            let (mut start, mut end) = (at, at);
            if matches!(outer(at), Some(Begin | Continue | End)) {
                while start > 0
                    && outer(start) != Some(Begin)
                    && matches!(outer(start - 1), Some(Begin | Continue))
                {
                    start -= 1;
                }
                while end + 1 < count
                    && outer(end) != Some(End)
                    && matches!(outer(end + 1), Some(Continue | End))
                {
                    end += 1;
                }
            }
            (start, end + 1)
        })
        .collect();
    for &at in &flagless {
        beams[at].clear();
    }
    for (start, end) in runs {
        let mut run = events[start..end].to_vec();
        for (event, beams) in run.iter_mut().zip(&beams[start..end]) {
            if let Event::Chord(chord) = event {
                chord.beams.clone_from(beams);
            }
        }
        let mended = mended_beams(&run.iter().collect::<Vec<_>>());
        for (at, mended) in (start..end).zip(mended) {
            if let Some(mended) = mended {
                beams[at] = mended;
            }
        }
    }

    // What the mending above rewrote needs its deeper levels as well.
    let remade: Vec<bool> = (0..count)
        .map(|at| beams[at] != written_on(&events[at]))
        .collect();
    let mut voice = now.clone();
    for (event, beams) in voice.events.iter_mut().zip(&beams) {
        if let Event::Chord(chord) = event {
            chord.beams.clone_from(beams);
        }
    }
    // Free time beams nothing by itself, so the metre is not asked for: with no
    // written beam left there is no group to see to.
    let groups = beam::groups(&voice, &TimeSignature::Free);
    let mut grouped = vec![false; count];
    for group in &groups {
        let members = &group.events;
        for &at in members {
            grouped[at] = true;
        }
        // A group that states the outer level alone, and holds no changed
        // value, says nothing to disagree with its values; a beam the source
        // wrote over a value with no flag is left as it says.
        if !members.iter().any(|&at| disturbed(at) || remade[at])
            || members.iter().all(|&at| {
                beams[at].len() < 2 && written_on(&events[at]).len() < 2 && !revalued(at)
            })
            || members.iter().any(|&at| beam::levels(&bare[at]) == 0)
        {
            continue;
        }
        let parted: Vec<u8> = (0..members.len())
            .map(|place| {
                let before = place.checked_sub(1).map(|before| members[before]);
                before.map_or(0, |before| {
                    held_apart(
                        was,
                        &stood,
                        events[before].id(),
                        events[members[place]].id(),
                    )
                })
            })
            .collect();
        let start = members[0];
        let alone = &bare[start..start + members.len()];
        let new: Vec<Vec<BeamAction>> = (0..members.len())
            .map(|place| {
                let mut levels = levels_of(alone, &parted, place);
                if let (Some(level), Some(&outer)) =
                    (levels.first_mut(), beams[members[place]].first())
                {
                    *level = outer;
                }
                levels
            })
            .collect();
        for (&at, new) in members.iter().zip(new) {
            beams[at] = new;
        }
    }
    for at in 0..count {
        if !grouped[at] && beams[at].len() > 1 && disturbed(at) && beam::levels(&bare[at]) > 0 {
            beams[at].truncate(1);
        }
    }

    // With no marker left the metre would beam the voice again, so a stub,
    // drawn as a flag, keeps it as written.
    if !flagless.is_empty()
        && beams.iter().all(Vec::is_empty)
        && let Some(at) = (0..count).find(|&at| beam::levels(&bare[at]) > 0)
    {
        beams[at] = vec![BeamAction::ForwardHook];
    }
    events
        .iter()
        .zip(beams)
        .filter(|(event, beams)| written_on(event) != beams.as_slice())
        .map(|(event, beams)| Command::SetBeams {
            chord: event.id(),
            beams,
        })
        .collect()
}

/// The inner levels broken anywhere between two chords of `voice` that were
/// under one beam, so that a break next to a note that goes stays.
fn held_apart(voice: &Voice, stood: &HashMap<Id, usize>, first: Id, second: Id) -> u8 {
    use BeamAction::{Begin, Continue, End};
    let (Some(&first), Some(&second)) = (stood.get(&first), stood.get(&second)) else {
        return 0;
    };
    let mut parted = 0;
    for at in first + 1..=second {
        let (before, after) = (
            written_on(&voice.events[at - 1]),
            written_on(&voice.events[at]),
        );
        if !matches!(before.first(), Some(Begin | Continue))
            || !matches!(after.first(), Some(Continue | End))
        {
            return 0;
        }
        parted |= (1..8)
            .filter(|&level| beam::breaks(before, after, level))
            .fold(0, |mask, level| mask | 1 << level);
    }
    parted
}

/// Whether every one of `events` can stand under a beam.
fn beamable(events: &[Event]) -> bool {
    events.iter().all(|event| {
        matches!(event, Event::Chord(chord) if !chord.is_hidden()) && beam::levels(event) > 0
    })
}

/// Writes the beams of `voice` as `wanted` says, where they were as `was`
/// says. A group that stays as it is written keeps its deeper levels.
fn written(voice: &Voice, was: &Beaming, wanted: &Beaming) -> Vec<Command> {
    let count = voice.events.len();
    let mut beams: Vec<Option<Vec<BeamAction>>> = vec![None; count];
    let mut start = 0;
    while start < count {
        let end = (start + 1..count)
            .find(|&at| !wanted.joined[at])
            .unwrap_or(count);
        let same = was.joined[start..end] == wanted.joined[start..end]
            && was.parted[start..end] == wanted.parted[start..end]
            && !was.joined.get(end).is_some_and(|&on| on);
        for at in start..end {
            let Event::Chord(chord) = &voice.events[at] else {
                continue;
            };
            let new = match end - start {
                1 => Vec::new(),
                _ => levels_of(
                    &voice.events[start..end],
                    &wanted.parted[start..end],
                    at - start,
                ),
            };
            if !(same && chord.beams.is_empty() == new.is_empty()) && chord.beams != new {
                beams[at] = Some(new);
            }
        }
        start = end;
    }

    // With no marker left the metre would beam the voice again. A stub on a
    // chord of its own marks it as written and is drawn as its flag.
    let marked = voice.events.iter().zip(&beams).any(|(event, new)| {
        matches!(event, Event::Chord(chord) if !new.as_ref().unwrap_or(&chord.beams).is_empty())
    });
    if !marked && let Some(at) = (1..count).find(|&at| was.joined[at] && !wanted.joined[at]) {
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
/// its value has, with the levels broken before each chord of the group as
/// `parted` says.
fn levels_of(group: &[Event], parted: &[u8], at: usize) -> Vec<BeamAction> {
    let depth = beam::levels;
    (0..depth(&group[at]))
        .map(|level| {
            // A file can state more levels than the mask has bits; a break
            // names none of those past them.
            let bit = 1u8.checked_shl(level.into()).unwrap_or(0);
            let parts = |at: usize| parted[at] & bit != 0;
            let behind = at > 0 && depth(&group[at - 1]) > level && !parts(at);
            let ahead = group
                .get(at + 1)
                .is_some_and(|next| depth(next) > level && !parts(at + 1));
            match (behind, ahead) {
                (true, true) => BeamAction::Continue,
                (false, true) => BeamAction::Begin,
                (true, false) => BeamAction::End,
                // A stub is written the way it is drawn: ahead for the first
                // of the group and for the first after a break at this level
                // or an outer one, unless that is the last.
                (false, false)
                    if at == 0
                        || (at + 1 < group.len()
                            && parted[at] & (u8::MAX >> 7u8.saturating_sub(level)) != 0) =>
                {
                    BeamAction::ForwardHook
                }
                (false, false) => BeamAction::BackwardHook,
            }
        })
        .collect()
}
