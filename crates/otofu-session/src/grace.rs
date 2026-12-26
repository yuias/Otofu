//! Grace notes: notes turned into the graces of the note after them and back,
//! a click that puts one in, and the strokes through their stems.
//!
//! A grace takes no time, so a note that becomes one gives its time up as
//! Delete does, and a grace that becomes a note again takes it back as Insert
//! does.

use crate::curves::{following, places};
use crate::keys::voice_of;
use crate::{Caret, Entry, EntryMode, Mint, Session};
use otofu_drawlist::Point;
use otofu_engrave::hit;
use otofu_engrave::layout::MarkRole;
use otofu_engrave::metrics::Metrics;
use otofu_engrave::place::Spot;
use otofu_engrave::staffpos;
use otofu_model::{
    Beats, Chord, Command, Duration, EditError, Event, EventAt, Grace, Id, Note, NoteValue, Pitch,
    Step,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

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

impl Session {
    /// What a click with the Grace button on takes: a grace note of `value`
    /// leading to the first chord whose heads reach as far right as `point`, in
    /// its bar and in `voice`, or in the bar's first voice. It goes after the
    /// graces whose heads stand left of the point. With `join` the note goes
    /// into the grace nearest the point instead. [`Entry::entered`] names the
    /// new note alone, and `onset` is that of the chord led to.
    pub fn gracing(
        &self,
        page: usize,
        point: Point,
        value: NoteValue,
        voice: Option<u8>,
        join: bool,
    ) -> Result<Entry, GraceRefusal> {
        let spot = self.spot(page, point).ok_or(GraceRefusal::NoPlace)?;
        let measure = &self.score.parts[spot.part].staves[spot.staff].measures[spot.measure];
        let events = &voice_of(&measure.voices, voice)
            .ok_or(GraceRefusal::NoNote)?
            .events;
        let time = self
            .in_force(spot.part, spot.staff, spot.measure)
            .ok_or(GraceRefusal::NoPlace)?
            .time;
        let mut chords = events
            .iter()
            .scan(Beats::default(), |end, event| {
                let onset = *end;
                *end += event.whole_notes(&time);
                Some((onset, event))
            })
            .filter_map(|(onset, event)| match event {
                Event::Chord(chord) => Some((onset, chord)),
                Event::Rest(_) => None,
            });

        // Where each head is drawn, from its left edge to its right.
        let metrics = Metrics::with_lines(&self.font, self.text.as_ref(), &self.engraved.lines);
        let heads: HashMap<Id, (f32, f32)> = hit::targets(&self.layout.pages[page], &metrics)
            .into_iter()
            .filter(|target| target.role == MarkRole::Notehead)
            .map(|target| (target.source.id, (target.rect.left, target.rect.right)))
            .collect();
        let span = |notes: &[Note]| {
            notes
                .iter()
                .filter_map(|note| heads.get(&note.id).copied())
                .reduce(|(left, right), (l, r)| (left.min(l), right.max(r)))
        };

        // Read at the chord, not at the point: a clef or an octave line
        // starting between the two would put the note on another line.
        let placed = |onset| {
            self.placement_at(Spot {
                before: onset,
                ..spot
            })
            .map(Note::placed)
            .ok_or(GraceRefusal::NoPlace)
        };
        let mut mint = Mint(self.score.unminted());
        let (onset, chord, graces, entered) = if join {
            let distance = |grace: &Grace| {
                let (left, right) = span(&grace.notes)?;
                Some(((left + right) * 0.5 - point.x).abs())
            };
            let (_, onset, chord, index) = chords
                .flat_map(|(onset, chord)| {
                    chord
                        .graces
                        .iter()
                        .enumerate()
                        .filter_map(move |(index, grace)| {
                            Some((distance(grace)?, onset, chord, index))
                        })
                })
                .min_by(|(a, ..), (b, ..)| a.total_cmp(b))
                .ok_or(GraceRefusal::NoNote)?;
            let mut graces = chord.graces.clone();
            let grace = &mut graces[index];
            // Drawn on another staff than the one clicked.
            if chord.staff_shift.saturating_add(grace.staff_shift) != 0 {
                return Err(GraceRefusal::NoPlace);
            }
            let mut note = placed(onset)?;
            let line = staffpos::diatonic(&note);
            if grace
                .notes
                .iter()
                .any(|held| staffpos::diatonic(held) == line)
            {
                return Err(GraceRefusal::NoPlace);
            }
            note.id = mint.id();
            // A grace is drawn with the head of its first note, which the new
            // one may come to be.
            if let Some(first) = grace.notes.first() {
                note.head = first.head;
                note.filled = first.filled;
            }
            let entered = note.id;
            let index = grace
                .notes
                .iter()
                .take_while(|held| staffpos::diatonic(held) < line)
                .count();
            grace.notes.insert(index, note);
            (onset, chord, graces, entered)
        } else {
            let (onset, chord) = chords
                .find(|(_, chord)| span(&chord.notes).is_some_and(|(_, right)| right >= point.x))
                .ok_or(GraceRefusal::NoNote)?;
            if chord.staff_shift != 0 {
                return Err(GraceRefusal::NoPlace);
            }
            let mut note = placed(onset)?;
            let grace = mint.id();
            note.id = mint.id();
            let entered = note.id;
            let index = chord
                .graces
                .iter()
                .take_while(|held| span(&held.notes).is_some_and(|(_, right)| right < point.x))
                .count();
            let mut graces = chord.graces.clone();
            graces.insert(
                index,
                Grace {
                    id: grace,
                    notes: vec![note],
                    value,
                    slash: false,
                    staff_shift: 0,
                },
            );
            restroked(&mut graces);
            (onset, chord, graces, entered)
        };

        let commands = self
            .mended_and_signed(
                vec![Command::SetGraces {
                    chord: chord.id,
                    graces,
                }],
                &BTreeSet::from([(spot.part, spot.staff)]),
            )
            .map_err(|_| GraceRefusal::NoPlace)?;
        Ok(Entry {
            onset,
            commands,
            entered: vec![entered],
        })
    }
}
