//! Beams set by hand: breaking and joining them between notes, and giving them
//! back to the metre.
//!
//! One written marker switches a whole voice of a bar to the written grouping,
//! so a change writes out every group of the voice as it is drawn.
//!
//! A beam runs over rests, so what stands next to a chord here is the chord
//! before or after it, whatever rests are between.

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

/// How the chords of a voice are beamed to one another, by their order among
/// its chords.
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
    /// The chords of the voice; `beaming` and `held` count in these.
    chords: Vec<&'a Event>,
    beaming: Beaming,
    held: Vec<usize>,
}

impl Beamed<'_> {
    /// Whether the chord at `at` can be joined to the one before it, or is
    /// joined already. A quarter rest or longer ends a beam, as in Finale,
    /// unless the beam is written over it.
    fn can_join(&self, at: usize) -> bool {
        if at == 0 || !beamable(&self.chords[at - 1..=at]) {
            return false;
        }
        let [before, chord] = [at - 1, at].map(|at| self.chords[at].id());
        self.beaming.joined[at]
            || self
                .voice
                .events
                .iter()
                .skip_while(|event| event.id() != before)
                .skip(1)
                .take_while(|event| event.id() != chord)
                .all(|rest| {
                    rest.duration()
                        .value()
                        .is_some_and(|value| value.flag_count() > 0)
                })
    }
}

impl Beamed<'_> {
    /// Where a secondary break can go: before each held chord whose neighbour
    /// before it is not held, is under one beam with it, and where both have
    /// two beams or more. Each with the levels a break there takes.
    fn places(&self) -> impl Iterator<Item = (usize, u8)> {
        self.held.iter().filter_map(|&at| {
            let before = at.checked_sub(1)?;
            let depth = beam::levels(self.chords[before]).min(beam::levels(self.chords[at]));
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
        chords,
        beaming,
        held,
        ..
    } in voices
    {
        let count = chords.len();
        let mut start = 0;
        while start < count {
            let end = (start + 1..count)
                .find(|&at| !beaming.joined[at])
                .unwrap_or(count);
            if end - start > 1 && held.iter().any(|at| (start..end).contains(at)) {
                groups.push(
                    chords[start..end]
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
            let places: Vec<usize> = (0..voice.events.len())
                .filter(|&at| matches!(voice.events[at], Event::Chord(_)))
                .collect();
            let chords: Vec<&Event> = places.iter().map(|&at| &voice.events[at]).collect();
            let nth = |at: usize| places.binary_search(&at).ok();
            let mut beaming = Beaming {
                joined: vec![false; chords.len()],
                parted: vec![0; chords.len()],
            };
            for group in beam::groups(voice, &time) {
                for at in group.events.iter().skip(1).filter_map(|&at| nth(at)) {
                    beaming.joined[at] = true;
                    if let (Event::Chord(before), Event::Chord(chord)) =
                        (chords[at - 1], chords[at])
                    {
                        beaming.parted[at] = (1..8)
                            .filter(|&level| beam::breaks(&before.beams, &chord.beams, level))
                            .fold(0, |mask, level| mask | 1 << level);
                    }
                }
            }
            voices.push(Beamed {
                voice,
                held: held.into_iter().filter_map(nth).collect(),
                chords,
                beaming,
            });
        }
        Some(voices)
    }

    /// What joining the held notes under one beam takes, or breaking the beam
    /// where they all are under one already. A note with no held neighbour is
    /// joined to the note before it, or parted from it.
    ///
    /// A beam joined over rests runs on past them.
    ///
    /// `None` where no beam can go between any of them: over a barline, a
    /// quarter or longer, or a quarter rest or longer.
    pub fn beam_toggle(&self, ids: &[Id]) -> Option<Vec<Command>> {
        // Each voice with the joins the command is about.
        let voices: Vec<(Beamed, Vec<usize>)> = self
            .beamed(ids)?
            .into_iter()
            .map(|beamed| {
                let held = &beamed.held;
                let can = |at: usize| beamed.can_join(at);
                let within: Vec<usize> = held
                    .iter()
                    .copied()
                    .filter(|&at| at > 0 && held.contains(&(at - 1)) && can(at))
                    .collect();
                let about = if within.is_empty() {
                    held.iter().copied().filter(|&at| can(at)).collect()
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
            .flat_map(
                |(
                    Beamed {
                        chords, beaming, ..
                    },
                    about,
                )| {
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
                    written(&chords, &beaming, &wanted)
                },
            )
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
                    written(&beamed.chords, &beamed.beaming, &wanted)
                }
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// What makes written beams agree with the values again after `commands`:
    /// a value changed to one that takes no beam leaves its group, a group the
    /// batch changed is given its start and end, and its inner levels are
    /// written anew. A secondary break between notes that stay under one beam
    /// stays.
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
        // Without an event that changes, comes or goes only deeper levels can
        // come to disagree.
        let revalues = commands.iter().any(|command| {
            matches!(
                command,
                Command::SetDuration { .. }
                    | Command::RemoveEvent { .. }
                    | Command::InsertEvent { .. }
            )
        });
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

/// Writes on each voice of `bar` that has no written beam those it is drawn
/// with under `time`, so that it keeps them where nothing beams by the beat.
pub(super) fn write_drawn_beams(bar: &mut Measure, time: &TimeSignature) {
    for voice in &mut bar.voices {
        if voice
            .events
            .iter()
            .any(|event| !written_on(event).is_empty())
        {
            continue;
        }
        for group in beam::groups(voice, time) {
            let members: Vec<&Event> = group.events.iter().map(|&at| &voice.events[at]).collect();
            let parted = vec![0; members.len()];
            let beams: Vec<_> = (0..members.len())
                .map(|at| levels_of(&members, &parted, at))
                .collect();
            for (&at, beams) in group.events.iter().zip(beams) {
                if let Event::Chord(chord) = &mut voice.events[at] {
                    chord.beams = beams;
                }
            }
        }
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
    let chords: Vec<&Event> = events
        .iter()
        .filter(|event| matches!(event, Event::Chord(_)))
        .collect();
    let count = chords.len();
    let stood: HashMap<Id, usize> = was
        .events
        .iter()
        .enumerate()
        .map(|(at, event)| (event.id(), at))
        .collect();
    let revalued = |at: usize| {
        stood
            .get(&chords[at].id())
            .is_some_and(|&old| was.events[old].duration() != chords[at].duration())
    };
    let chord = |event: &&Event| matches!(event, Event::Chord(_));
    // Whether the batch changed a chord, or which chords it is under one beam
    // with, rests or no.
    let disturbed = |at: usize| {
        stood.get(&chords[at].id()).is_none_or(|&old| {
            let held = &was.events[old];
            let before = was.events[..old].iter().rev().find(chord);
            let before_now = at.checked_sub(1).map(|at| chords[at]);
            let after = was.events[old + 1..].iter().find(chord);
            let after_now = chords.get(at + 1).copied();
            revalued(at)
                || written_on(held) != written_on(chords[at])
                || before.filter(|before| joined(before, held)).map(Event::id)
                    != before_now
                        .filter(|before| joined(before, chords[at]))
                        .map(Event::id)
                || after.filter(|after| joined(held, after)).map(Event::id)
                    != after_now
                        .filter(|after| joined(chords[at], after))
                        .map(Event::id)
        })
    };
    // The values alone, since a written level counts as one of a chord's beams.
    let mut bare: Vec<Event> = chords.iter().map(|&event| event.clone()).collect();
    for event in &mut bare {
        if let Event::Chord(chord) = event {
            chord.beams.clear();
        }
    }
    let mut beams: Vec<Vec<BeamAction>> = chords
        .iter()
        .map(|event| written_on(event).to_vec())
        .collect();
    let stamped = |beams: &[Vec<BeamAction>]| {
        let mut stamped: Vec<Event> = bare.clone();
        for (event, beams) in stamped.iter_mut().zip(beams) {
            if let Event::Chord(chord) = event {
                chord.beams.clone_from(beams);
            }
        }
        stamped
    };

    // A value changed to one that takes no beam leaves its group, and the
    // rest of the group is paired again.
    let flagless: Vec<usize> = (0..count)
        .filter(|&at| !beams[at].is_empty() && beam::levels(&bare[at]) == 0 && revalued(at))
        .collect();
    let outer = |at: usize| beams[at].first().copied();
    let mut runs: Vec<(usize, usize)> = flagless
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
    // So is a group that lost or gained a chord at an end, to a rest or a note
    // written in: it would be left with a start or an end alone.
    runs.extend(
        beam::written_runs(&stamped(&beams), false)
            .into_iter()
            .filter(|run| run.iter().any(|&at| disturbed(at)))
            .filter_map(|run| Some((*run.first()?, *run.last()? + 1))),
    );
    for (start, end) in runs {
        let run = &stamped(&beams)[start..end];
        let mended = mended_beams(&run.iter().collect::<Vec<_>>());
        for (at, mended) in (start..end).zip(mended) {
            if let Some(mended) = mended {
                beams[at] = mended;
            }
        }
    }

    // What the mending above rewrote needs its deeper levels as well.
    let remade: Vec<bool> = (0..count)
        .map(|at| beams[at] != written_on(chords[at]))
        .collect();
    // The groups the score states, which a hidden chord stays in though its
    // beam is not drawn.
    let groups = beam::written_runs(&stamped(&beams), false);
    let mut grouped = vec![false; count];
    for members in groups.iter().filter(|run| run.len() >= 2) {
        for &at in members {
            grouped[at] = true;
        }
        // A group that states the outer level alone, and holds no changed
        // value, says nothing to disagree with its values; a beam the source
        // wrote over a value with no flag is left as it says.
        if !members.iter().any(|&at| disturbed(at) || remade[at])
            || members
                .iter()
                .all(|&at| beams[at].len() < 2 && written_on(chords[at]).len() < 2 && !revalued(at))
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
                        chords[before].id(),
                        chords[members[place]].id(),
                    )
                })
            })
            .collect();
        let alone: Vec<&Event> = members.iter().map(|&at| &bare[at]).collect();
        let new: Vec<Vec<BeamAction>> = (0..members.len())
            .map(|place| {
                let mut levels = levels_of(&alone, &parted, place);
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
    if chords.iter().any(|chord| !written_on(chord).is_empty())
        && beams.iter().all(Vec::is_empty)
        && let Some(at) = (0..count).find(|&at| beam::levels(&bare[at]) > 0)
    {
        beams[at] = vec![BeamAction::ForwardHook];
    }
    chords
        .iter()
        .zip(beams)
        .filter(|(event, beams)| written_on(event) != beams.as_slice())
        .map(|(event, beams)| Command::SetBeams {
            chord: event.id(),
            beams,
        })
        .collect()
}

/// Whether the markers put two chords under one beam.
fn joined(first: &Event, second: &Event) -> bool {
    use BeamAction::{Begin, Continue, End};
    matches!(written_on(first).first(), Some(Begin | Continue))
        && matches!(written_on(second).first(), Some(Continue | End))
}

/// Keeps the written beams of a voice where notes and rests changed places:
/// `events` are written over `was` slot for slot, with the rhythm as it was. A
/// note in a rest's place under a beam joins it, and each group keeps its
/// start, its end and its levels.
pub fn keep_beams(was: &[Event], events: &mut [Event]) {
    // A note in a slot another held is that one to the beam, which keeps a
    // break beside it.
    let was = Voice {
        number: 1,
        events: was
            .iter()
            .zip(events.iter())
            .map(|(old, new)| {
                let mut old = old.clone();
                match &mut old {
                    Event::Chord(chord) => chord.id = new.id(),
                    Event::Rest(rest) => rest.id = new.id(),
                }
                old
            })
            .collect(),
    };
    for at in 0..events.len() {
        let open = |side: Option<&Event>, markers: [BeamAction; 2]| {
            side.is_some_and(|event| {
                written_on(event)
                    .first()
                    .is_some_and(|marker| markers.contains(marker))
            })
        };
        let chord = |event: &&Event| matches!(event, Event::Chord(_));
        let joins = matches!(was.events[at], Event::Rest(_))
            && beamable(&[&events[at]])
            && written_on(&events[at]).is_empty()
            && open(
                events[..at].iter().rev().find(chord),
                [BeamAction::Begin, BeamAction::Continue],
            )
            && open(
                events[at + 1..].iter().find(chord),
                [BeamAction::Continue, BeamAction::End],
            );
        if joins && let Event::Chord(chord) = &mut events[at] {
            chord.beams = vec![BeamAction::Continue];
        }
    }
    let now = Voice {
        number: 1,
        events: events.to_vec(),
    };
    for command in evened(&was, &now) {
        if let Command::SetBeams { chord, beams } = command
            && let Some(Event::Chord(held)) = events.iter_mut().find(|event| event.id() == chord)
        {
            held.beams = beams;
        }
    }
}

/// The inner levels broken anywhere between two chords of `voice` that were
/// under one beam, so that a break next to a note that goes stays.
fn held_apart(voice: &Voice, stood: &HashMap<Id, usize>, first: Id, second: Id) -> u8 {
    use BeamAction::{Begin, Continue, End};
    let (Some(&first), Some(&second)) = (stood.get(&first), stood.get(&second)) else {
        return 0;
    };
    let mut parted = 0;
    let chords: Vec<&Event> = voice
        .events
        .get(first..=second)
        .unwrap_or_default()
        .iter()
        .filter(|event| matches!(event, Event::Chord(_)))
        .collect();
    for pair in chords.windows(2) {
        let (before, after) = (written_on(pair[0]), written_on(pair[1]));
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
fn beamable(events: &[&Event]) -> bool {
    events.iter().all(|event| {
        matches!(event, Event::Chord(chord) if !chord.is_hidden()) && beam::levels(event) > 0
    })
}

/// Writes the beams of a voice's `chords` as `wanted` says, where they were as
/// `was` says. A group that stays as it is written keeps its deeper levels.
fn written(chords: &[&Event], was: &Beaming, wanted: &Beaming) -> Vec<Command> {
    let count = chords.len();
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
            let Event::Chord(chord) = chords[at] else {
                continue;
            };
            let new = match end - start {
                1 => Vec::new(),
                _ => levels_of(&chords[start..end], &wanted.parted[start..end], at - start),
            };
            if !(same && chord.beams.is_empty() == new.is_empty()) && chord.beams != new {
                beams[at] = Some(new);
            }
        }
        start = end;
    }

    // With no marker left the metre would beam the voice again. A stub on a
    // chord of its own marks it as written and is drawn as its flag.
    let marked = chords.iter().zip(&beams).any(|(event, new)| {
        matches!(event, Event::Chord(chord) if !new.as_ref().unwrap_or(&chord.beams).is_empty())
    });
    if !marked && let Some(at) = (1..count).find(|&at| was.joined[at] && !wanted.joined[at]) {
        beams[at] = Some(vec![BeamAction::ForwardHook]);
    }
    chords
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
fn levels_of(group: &[&Event], parted: &[u8], at: usize) -> Vec<BeamAction> {
    let depth = beam::levels;
    (0..depth(group[at]))
        .map(|level| {
            // A file can state more levels than the mask has bits; a break
            // names none of those past them.
            let bit = 1u8.checked_shl(level.into()).unwrap_or(0);
            let parts = |at: usize| parted[at] & bit != 0;
            let behind = at > 0 && depth(group[at - 1]) > level && !parts(at);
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
