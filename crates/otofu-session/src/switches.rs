//! What an edit has to put right where it brings music over a change of
//! instrument, so that no command needs to know of one.

use std::collections::{HashMap, HashSet};

use otofu_model::{
    Command, Event, Id, Key, NotePlacement, Part, Pitch, Score, SpannerKind, Staff, Transpose,
};

use crate::bars::{cut_ties, places, plays};
use crate::keys::notes_of;
use crate::parts::spelled_in;

/// Whether the bars `from` and `to` of `part` are played by two instruments.
pub(crate) fn crosses(part: &Part, from: usize, to: usize) -> bool {
    let at = |bar| {
        let (instrument, transpose, _) = plays(part, part.switch_at(bar));
        (instrument, transpose)
    };
    from != to && at(from) != at(to)
}

/// A note where it stands, with what its pitch is read by there.
struct Standing {
    measure: Id,
    transpose: Option<Transpose>,
    key: Key,
    /// On a percussion staff, where some imports write a pitch for the line a
    /// drum is on.
    drum: bool,
    placement: NotePlacement,
}

/// Every note of the score, graces included.
fn standing(score: &Score) -> HashMap<Id, Standing> {
    let mut notes = HashMap::new();
    for part in &score.parts {
        let transposes = part.transposes();
        for staff in &part.staves {
            let mut key = Key::default();
            let drums = staff.drum_notes();
            for (measure, &transpose) in staff.measures.iter().zip(&transposes) {
                if let Some(stated) = &measure.attributes.key {
                    key = stated.clone();
                }
                notes.extend(notes_of(measure).map(|note| {
                    let standing = Standing {
                        measure: measure.id,
                        transpose,
                        key: key.clone(),
                        drum: drums.contains(&note.id),
                        placement: note.placement,
                    };
                    (note.id, standing)
                }));
            }
        }
    }
    notes
}

/// The note each tie of the score leads from, by the one it leads to.
fn tied_from(score: &Score) -> HashMap<Id, Id> {
    score
        .parts
        .iter()
        .flat_map(|part| &part.spanners)
        .filter(|spanner| spanner.kind == SpannerKind::Tie)
        .map(|tie| (tie.to, tie.from))
        .collect()
}

/// Whether two placements differ by whole octaves at most, which is how a
/// batch moves a note that goes under or out of an octave line and keeps its
/// place on the page. No edit moves a note by an octave of the user's choosing
/// and to another bar at once.
fn same_but_octave(a: NotePlacement, b: NotePlacement) -> bool {
    match (a, b) {
        (NotePlacement::Pitched(a), NotePlacement::Pitched(b)) => {
            Pitch {
                octave: b.octave,
                ..a
            } == b
        }
        _ => a == b,
    }
}

/// `pitch`, written where `from` stands, as it is written to sound the same
/// where `to` does.
fn rewritten_for(pitch: Pitch, from: &Standing, to: &Standing) -> Pitch {
    if from.drum || to.drum {
        return pitch;
    }
    Transpose::between(from.transpose, to.transpose).map_or(pitch, |by| {
        pitch.transposed(spelled_in(by, &from.key, &to.key), &to.key)
    })
}

/// The score as it was before a batch.
pub(crate) struct Before {
    notes: HashMap<Id, Standing>,
    /// The ties that joined two instruments already, as a file may have them.
    crossing: HashSet<Id>,
}

impl Before {
    /// `None` where no part changes its instrument and no staff turns to drums
    /// or back, and nothing can come over a change.
    pub(crate) fn of(score: &Score) -> Option<Self> {
        let turns = |part: &Part| part.staves.iter().any(Staff::turns_drums);
        if !score
            .parts
            .iter()
            .any(|part| part.switches() || turns(part))
        {
            return None;
        }
        let places = places(score);
        let crossing = cut_ties(score, &places, |from, to| {
            crosses(&score.parts[from.part], from.measure, to.measure)
        });
        Some(Self {
            notes: standing(score),
            crossing: crossing.into_iter().map(|(tie, ..)| tie).collect(),
        })
    }

    /// Where a batch begins by taking edits back, a note is where that leaves
    /// it, in `score`. One it takes out altogether stays known as it was, for
    /// the rest of the batch to put in again.
    pub(crate) fn taken_back(&mut self, score: &Score) {
        self.notes.extend(standing(score));
    }

    /// Whether the batch has brought a note, in `score` as it has left it,
    /// from a bar of drums to one that is not, or the reverse: one that stands
    /// in another measure than it did, or a new piece that a tie leads to from
    /// one of the other kind. Neither a drum nor a pitch can be read there.
    pub(crate) fn brought_across(&self, score: &Score) -> bool {
        let now = standing(score);
        let tied = tied_from(score);
        now.iter().any(|(&id, is)| match self.notes.get(&id) {
            Some(was) => was.measure != is.measure && was.drum != is.drum,
            None => {
                let head = self.head_of(id, &tied);
                head != id && now.get(&head).is_some_and(|head| head.drum != is.drum)
            }
        })
    }

    /// The first note of the chain of ties that leads to `id` through notes the
    /// batch has put in.
    fn head_of(&self, id: Id, tied: &HashMap<Id, Id>) -> Id {
        let mut source = id;
        // Bounded, since a faulty file may tie in a circle.
        for _ in 0..tied.len() {
            match tied.get(&source) {
                Some(&from) if !self.notes.contains_key(&source) => source = from,
                _ => break,
            }
        }
        source
    }

    /// Writes again, in `score` as the batch has left it, the notes that now
    /// stand in a bar of another transposition, where `keep_sound` says the
    /// batch has not written them for it, and takes off the ties it has brought
    /// over a change. Answers what undoes this.
    pub(crate) fn mend(&self, score: &mut Score, keep_sound: bool) -> Vec<Command> {
        let mut undo = if keep_sound {
            let commands = self.repitched(score);
            score
                .apply_all(commands)
                .expect("a bar keeps its own events")
        } else {
            Vec::new()
        };

        let places = places(score);
        let commands = cut_ties(score, &places, |from, to| {
            crosses(&score.parts[from.part], from.measure, to.measure)
        })
        .into_iter()
        .filter(|(tie, ..)| !self.crossing.contains(tie))
        .flat_map(|(tie, note, sign)| {
            let sign = sign.map(|sign| Command::SetAccidental {
                note,
                accidental: Some(sign),
            });
            std::iter::once(Command::RemoveSpanner { id: tie }).chain(sign)
        })
        .collect();
        let mut cut = score
            .apply_all(commands)
            .expect("a tie and its note were just read");
        cut.append(&mut undo);
        cut
    }

    /// The bars with the notes that no longer sound as they did written again.
    /// Their signs are taken off, for the pass that adds missing ones.
    fn repitched(&self, score: &Score) -> Vec<Command> {
        let now = standing(score);
        let mut written: HashMap<Id, Pitch> = HashMap::new();
        for (&id, is) in &now {
            // One the batch gave another pitch is written for where it is.
            if let Some(was) = self.notes.get(&id)
                && was.measure != is.measure
                && same_but_octave(was.placement, is.placement)
                && let NotePlacement::Pitched(pitch) = is.placement
            {
                let to = rewritten_for(pitch, was, is);
                if to != pitch {
                    written.insert(id, to);
                }
            }
        }

        // A new note a tie leads to may be a piece cut off a longer one, still
        // written for the bar that one was in.
        let tied = tied_from(score);
        for (&id, is) in now.iter().filter(|(id, _)| !self.notes.contains_key(id)) {
            let source = self.head_of(id, &tied);
            let Some(head) = now.get(&source).filter(|_| source != id) else {
                continue;
            };
            let copied = self.notes.get(&source).unwrap_or(head).placement;
            let (NotePlacement::Pitched(pitch), NotePlacement::Pitched(held)) =
                (is.placement, head.placement)
            else {
                continue;
            };
            // Another pitch than the one copied was chosen for this bar.
            if !same_but_octave(is.placement, copied) {
                continue;
            }
            let held = written.get(&source).copied().unwrap_or(held);
            let to = rewritten_for(held, head, is);
            if to != pitch {
                written.insert(id, to);
            }
        }

        score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| &staff.measures)
            .filter(|measure| notes_of(measure).any(|note| written.contains_key(&note.id)))
            .map(|measure| {
                let mut voices = measure.voices.clone();
                let notes = voices
                    .iter_mut()
                    .flat_map(|voice| &mut voice.events)
                    .filter_map(|event| match event {
                        Event::Chord(chord) => Some(chord),
                        Event::Rest(_) => None,
                    })
                    .flat_map(|chord| {
                        let graces = chord.graces.iter_mut().flat_map(|grace| &mut grace.notes);
                        graces.chain(&mut chord.notes)
                    });
                for note in notes {
                    if let Some(&pitch) = written.get(&note.id) {
                        note.placement = NotePlacement::Pitched(pitch);
                        note.accidental = None;
                        note.accidental_parentheses = false;
                    }
                }
                Command::SetVoices {
                    measure: measure.id,
                    voices,
                }
            })
            .collect()
    }
}
