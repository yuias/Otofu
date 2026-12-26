//! Grace notes: notes turned into the graces of the note after them and back,
//! and the strokes through their stems.
//!
//! A grace takes no time, so a note that becomes one gives its time up as
//! Delete does, and a grace that becomes a note again takes it back as Insert
//! does.

use crate::curves::{following, places};
use crate::{Caret, Entry, EntryMode, Mint, Session};
use otofu_model::{
    Chord, Command, Duration, EditError, Event, EventAt, Grace, Id, Note, NoteValue, Pitch, Step,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Why no grace note was made or turned back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GraceRefusal {
    /// No note follows directly for it to lead to.
    NoNote,
    /// It cannot go there.
    NoPlace,
}

/// Gives a run whose number of graces an edit changed its strokes: one alone
/// that has a flag is slashed, and several are not.
pub(crate) fn restroked(run: &mut [Grace]) {
    let alone = run.len() == 1;
    for grace in run {
        grace.slash = alone && grace.value.whole_notes() < NoteValue::Quarter.whole_notes();
    }
}

/// `chords` as graces leading to a chord drawn `shift` staves below its own,
/// in playing order: the graces of each, then the chord itself. A quarter or
/// longer becomes an eighth, since a grace with a quarter's head is rarely
/// meant.
pub(crate) fn as_run<'a>(
    chords: impl IntoIterator<Item = &'a Chord>,
    shift: i8,
    mint: &mut Mint<impl Iterator<Item = Id>>,
) -> Vec<Grace> {
    let mut run = Vec::new();
    for chord in chords {
        // A grace is placed from the chord it leads to.
        let across = chord.staff_shift.saturating_sub(shift);
        run.extend(chord.graces.iter().map(|grace| Grace {
            staff_shift: grace.staff_shift.saturating_add(across),
            ..grace.clone()
        }));
        run.push(Grace {
            id: mint.id(),
            notes: chord
                .notes
                .iter()
                .map(|note| Note {
                    // No fingering is drawn on a grace.
                    fingering: None,
                    ..note.clone()
                })
                .collect(),
            value: chord
                .duration
                .value()
                .filter(|value| value.whole_notes() < NoteValue::Quarter.whole_notes())
                .unwrap_or(NoteValue::Eighth),
            slash: false,
            staff_shift: across,
        });
    }
    run
}

impl Session {
    /// Turns the held chords into grace notes of the note after them or, with
    /// graces alone held, those back into notes. `entered` names their notes,
    /// and `onset` is where the note led to, or the first note turned back,
    /// comes to stand in its bar. `&mut` only to plan on a changed score: the
    /// score is left as it was.
    pub fn grace_toggle(&mut self, ids: &[Id]) -> Result<Entry, GraceRefusal> {
        let held = self.held(ids);
        if !held.chords.is_empty() {
            self.made_graces(&held.chords)
        } else if !held.graces.is_empty() {
            self.made_notes(ids)
        } else {
            Err(GraceRefusal::NoPlace)
        }
    }

    /// Puts a stroke through the held graces, or takes it off where all have
    /// one.
    pub fn grace_slash(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let slash = !self.graces_slashed(ids);
        let (held, chords) = self.held_graces(ids);
        let commands: Vec<Command> = chords
            .into_iter()
            .filter_map(|chord| {
                let mut graces = chord.graces.clone();
                let mut changed = false;
                for grace in &mut graces {
                    if held.contains(&grace.id) && grace.slash != slash {
                        grace.slash = slash;
                        changed = true;
                    }
                }
                changed.then_some(Command::SetGraces {
                    chord: chord.id,
                    graces,
                })
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// Whether some grace is held and every held one has a stroke.
    pub(crate) fn graces_slashed(&self, ids: &[Id]) -> bool {
        let (held, chords) = self.held_graces(ids);
        !held.is_empty()
            && chords
                .iter()
                .flat_map(|chord| &chord.graces)
                .all(|grace| grace.slash || !held.contains(&grace.id))
    }

    /// The held graces, and the chords they lead to in score order.
    fn held_graces(&self, ids: &[Id]) -> (HashSet<Id>, Vec<&Chord>) {
        let held: HashSet<Id> = self.held(ids).graces.into_iter().collect();
        let chords = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| &staff.measures)
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(chord),
                Event::Rest(_) => None,
            })
            .filter(|chord| chord.graces.iter().any(|grace| held.contains(&grace.id)))
            .collect();
        (held, chords)
    }

    /// `then`, worked out on the score as `first` leaves it. The layout stays
    /// that of the score as it is, so `then` must not read it.
    pub(crate) fn planned<T>(
        &mut self,
        first: &[Command],
        then: impl FnOnce(&Self) -> T,
    ) -> Result<T, EditError> {
        let mut score = self.score.clone();
        score.apply_all(first.to_vec())?;
        let held = std::mem::replace(&mut self.score, score);
        let answer = then(self);
        self.score = held;
        Ok(answer)
    }

    /// `commands`, what they leave behind mended, and the signs that the
    /// `staves` then lack.
    pub(crate) fn mended_and_signed(
        &self,
        commands: Vec<Command>,
        staves: &BTreeSet<(usize, usize)>,
    ) -> Result<Vec<Command>, EditError> {
        let mut commands = self.mended(commands);
        for &(part, staff) in staves {
            let signs = self.missing_signs(part, staff, &commands)?;
            commands.extend(signs);
        }
        Ok(commands)
    }

    /// Each held chord as a grace of the first chord after it that is not held.
    fn made_graces(&mut self, held: &[Id]) -> Result<Entry, GraceRefusal> {
        let found = places(&self.score);
        let taken: BTreeSet<EventAt> = held
            .iter()
            .filter_map(|id| found.get(id).copied())
            .collect();
        // Each chord led to, with the held chords that lead to it.
        let mut runs: BTreeMap<EventAt, Vec<&Chord>> = BTreeMap::new();
        let mut staves = BTreeSet::new();
        for &at in &taken {
            let mut next = following(&self.score, at);
            while let Some(there) = next
                && taken.contains(&there)
            {
                next = following(&self.score, there);
            }
            let target = next
                .filter(|there| there.measure <= at.measure + 1)
                .filter(|&there| matches!(self.score.event(there), Some(Event::Chord(_))))
                .ok_or(GraceRefusal::NoNote)?;
            if let Some(Event::Chord(chord)) = self.score.event(at) {
                runs.entry(target).or_default().push(chord);
                staves.insert((at.part, at.staff));
            }
        }

        let converted: Vec<Id> = runs.values().flatten().map(|chord| chord.id).collect();
        let mut commands = self.removal(&converted).ok_or(GraceRefusal::NoPlace)?;
        // The rests that refill the bars are named along with the graces.
        let mut mint = Mint(self.score.unminted());
        for command in &mut commands {
            if let Command::InsertEvent { event, .. } = command {
                mint.adopt(event);
            }
        }
        let mut entered = Vec::new();
        let mut led_to = None;
        for (&at, chords) in &runs {
            let Some(Event::Chord(target)) = self.score.event(at) else {
                continue;
            };
            let mut run = as_run(chords.iter().copied(), target.staff_shift, &mut mint);
            run.extend_from_slice(&target.graces);
            restroked(&mut run);
            entered.extend(
                chords
                    .iter()
                    .flat_map(|chord| &chord.notes)
                    .map(|note| note.id),
            );
            led_to.get_or_insert(target.id);
            commands.push(Command::SetGraces {
                chord: target.id,
                graces: run,
            });
        }
        let led_to = led_to.ok_or(GraceRefusal::NoPlace)?;

        let commands = self
            .mended_and_signed(commands, &staves)
            .map_err(|_| GraceRefusal::NoPlace)?;
        let onset = self
            .planned(&commands, |session| {
                let at = places(&session.score).get(&led_to).copied()?;
                session.onset_of(at)
            })
            .map_err(|_| GraceRefusal::NoPlace)?
            .ok_or(GraceRefusal::NoPlace)?;
        Ok(Entry {
            onset,
            commands,
            entered,
        })
    }

    /// Each held grace as a note again, put in as Insert puts one, right before
    /// the chord it led to. The graces before it go with it.
    fn made_notes(&mut self, ids: &[Id]) -> Result<Entry, GraceRefusal> {
        let (held, chords) = self.held_graces(ids);
        let turned: Vec<(Id, Id)> = chords
            .iter()
            .flat_map(|chord| {
                chord
                    .graces
                    .iter()
                    .filter(|grace| held.contains(&grace.id))
                    .map(|grace| (chord.id, grace.id))
            })
            .collect();

        let mut commands: Vec<Command> = Vec::new();
        let mut entered = Vec::new();
        let mut onset = None;
        // One at a time: each note put in pushes the chord the next one comes
        // out of, so each is planned on the score the ones before leave.
        for (chord, grace) in turned {
            let (stays, caret, voice, made) = self
                .planned(&commands, |session| session.taken_out(chord, grace))
                .ok()
                .flatten()
                .ok_or(GraceRefusal::NoPlace)?;
            commands.push(Command::SetGraces {
                chord,
                graces: stays,
            });
            let entry = self
                .planned(&commands, |session| {
                    session.entry_at(caret, Some(voice), Event::Chord(made), EntryMode::Insert)
                })
                .ok()
                .flatten()
                .ok_or(GraceRefusal::NoPlace)?;
            commands.extend(entry.commands);
            entered.extend(entry.entered);
            onset.get_or_insert(entry.onset);
        }
        Ok(Entry {
            onset: onset.ok_or(GraceRefusal::NoPlace)?,
            commands,
            entered,
        })
    }

    /// The grace `grace` as a chord of its own, with where it goes in and in
    /// which voice, and the graces left on `chord`.
    fn taken_out(&self, chord: Id, grace: Id) -> Option<(Vec<Grace>, Caret, u8, Chord)> {
        let at = places(&self.score).get(&chord).copied()?;
        let Some(Event::Chord(led_to)) = self.score.event(at) else {
            return None;
        };
        let index = led_to.graces.iter().position(|held| held.id == grace)?;
        let group = &led_to.graces[index];
        let mut before = led_to.graces[..index].to_vec();
        let mut stays = led_to.graces[index + 1..].to_vec();
        restroked(&mut before);
        restroked(&mut stays);
        for held in &mut before {
            held.staff_shift = held.staff_shift.saturating_sub(group.staff_shift);
        }

        let mut made = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(group.value));
        made.notes = group.notes.clone();
        made.staff_shift = led_to.staff_shift.saturating_add(group.staff_shift);
        made.graces = before;

        let caret = Caret {
            part: at.part,
            staff: at.staff,
            measure: at.measure,
            onset: self.onset_of(at)?,
        };
        let measure = &self.score.parts[at.part].staves[at.staff].measures[at.measure];
        Some((stays, caret, measure.voices[at.voice].number, made))
    }
}
