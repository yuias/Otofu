//! First aid for a score a file got wrong.
//!
//! Deliberately small. Repairing arbitrary damage has no end to it, and a
//! guess dressed up as a fix is worse than a refusal — so this only does what
//! can be done without inventing music: it gives ids to things that have none,
//! stops two things sharing one, drops a curve that has nowhere to hang, and
//! makes the staves of a part agree on its changes of instrument.
//!
//! It fixes structure, not music. A tie whose end resolves to a note the writer
//! did not mean is perfectly well formed, and nothing here can see it.

use otofu_model::{Event, EventAt, Id, Located, Rest, Score};

use crate::check::{Problem, Trouble, lint, pointer};

/// One thing that was put right, and what it cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repair {
    pub at: Located,
    pub done: Done,
}

/// What was done about a problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    /// Something without an id was given one.
    Identified,
    /// The later of two things sharing an id was given a fresh one.
    ///
    /// Anything that named the shared id now means the earlier of the two,
    /// which is what the score already did when asked. If the writer meant the
    /// later one, this quietly changed what they meant — which is why it is
    /// reported rather than done silently.
    Renumbered { was: Id, now: Id },
    /// A curve with nowhere to hang was removed.
    Dropped,
    /// A chord holding no notes became a rest of the same length.
    ///
    /// It already sounded nothing; this is what it takes to keep the bar the
    /// length it was, which dropping the event outright would not.
    Silenced,
    /// A change of instrument on the first measure was removed, what plays
    /// there being the part's own.
    Unswitched,
    /// A measure was given the change of instrument the part's first staff
    /// states there, or lost one that staff does not state.
    Switched,
}

impl std::fmt::Display for Repair {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.done {
            Done::Identified => write!(out, "given an id")?,
            Done::Renumbered { was, now } => write!(
                out,
                "renumbered from {} to {}; anything naming {} now means the other one",
                was.number(),
                now.number(),
                was.number()
            )?,
            Done::Dropped => write!(out, "removed, having nowhere to hang")?,
            Done::Silenced => write!(out, "held no notes, so it became a rest of its length")?,
            Done::Unswitched => write!(
                out,
                "lost its change of instrument, the first measure playing the part's own"
            )?,
            Done::Switched => write!(
                out,
                "made to agree with the part's first staff on a change of instrument"
            )?,
        }
        write!(out, "\n  at {}", pointer(&self.at))
    }
}

/// Puts right what can be put right, and says what it did.
///
/// The score is left structurally sound: [`lint`] answers nothing afterwards,
/// which this checks rather than assumes.
pub fn repair(score: &mut Score) -> Vec<Repair> {
    let mut done = Vec::new();
    // Ids first. A curve can only be judged once it is known what its ends
    // name, and that is not known while two things answer to one id.
    identify(score, &mut done);
    renumber(score, &mut done);
    // Before the curves: silencing a chord makes it a rest, which a slur may
    // not end on, and that is a curve for the next pass to drop.
    silence_empty_chords(score, &mut done);
    drop_loose_curves(score, &mut done);
    agree_on_switches(score, &mut done);

    let left = lint(score);
    assert!(
        left.is_empty(),
        "repair left the score unsound, which is a bug here rather than in the file: {left:?}"
    );
    done
}

fn identify(score: &mut Score, done: &mut Vec<Repair>) {
    let unassigned: Vec<Located> = lint(score)
        .into_iter()
        .filter(|problem| problem.trouble == Trouble::Unassigned)
        .map(|problem| problem.at)
        .collect();
    if unassigned.is_empty() {
        return;
    }
    // The model's own pass gives an id to everything that has none, and takes
    // the counter past whatever the file already used.
    score.assign_ids();
    done.extend(unassigned.into_iter().map(|at| Repair {
        at,
        done: Done::Identified,
    }));
}

fn renumber(score: &mut Score, done: &mut Vec<Repair>) {
    loop {
        let repeated = lint(score)
            .into_iter()
            .find_map(|problem| match problem.trouble {
                Trouble::RepeatedId { id, .. } => Some((problem.at, id)),
                _ => None,
            });
        let Some((at, was)) = repeated else { return };
        let now = score.mint();
        set_id(score, at, now);
        done.push(Repair {
            at,
            done: Done::Renumbered { was, now },
        });
    }
}

fn silence_empty_chords(score: &mut Score, done: &mut Vec<Repair>) {
    let empty: Vec<Located> = lint(score)
        .into_iter()
        .filter(|problem| problem.trouble == Trouble::EmptyChord)
        .map(|problem| problem.at)
        .collect();
    for at in empty {
        let Located::Chord(event) = at else {
            unreachable!("only a chord can be an empty chord")
        };
        let held = event_at(score, event);
        let Event::Chord(chord) = held else {
            unreachable!("found as a chord")
        };
        let mut rest = Rest::new(chord.duration);
        // The rest answers to what the chord answered to, so a selection or an
        // undo record holding it still names something.
        rest.id = chord.id;
        rest.tuplet_start = chord.tuplet_start;
        rest.tuplet_stop = chord.tuplet_stop;
        rest.directions = std::mem::take(&mut chord.directions);
        *held = Event::Rest(rest);
        done.push(Repair {
            at,
            done: Done::Silenced,
        });
    }
}

fn drop_loose_curves(score: &mut Score, done: &mut Vec<Repair>) {
    let loose = |problem: &Problem| {
        matches!(
            problem.trouble,
            Trouble::DanglingEnd { .. } | Trouble::WrongEnd { .. }
        )
    };
    let mut doomed: Vec<(usize, usize)> = lint(score)
        .iter()
        .filter(|problem| loose(problem))
        .filter_map(|problem| match problem.at {
            Located::Spanner { part, spanner } => Some((part, spanner)),
            _ => None,
        })
        .collect();
    // Both ends of one curve may be wrong, and a later index shifts when an
    // earlier one is removed.
    doomed.sort_unstable();
    doomed.dedup();
    for (part, spanner) in doomed.into_iter().rev() {
        score.parts[part].spanners.remove(spanner);
        done.push(Repair {
            at: Located::Spanner { part, spanner },
            done: Done::Dropped,
        });
    }
}

/// Takes a change of instrument off the first measure and gives every staff of
/// a part what the first states, which is the one that is read.
fn agree_on_switches(score: &mut Score, done: &mut Vec<Repair>) {
    for (part, held) in score.parts.iter_mut().enumerate() {
        let mut stated: Vec<_> = held.staves.first().map_or_else(Vec::new, |first| {
            first
                .measures
                .iter()
                .map(|measure| measure.attributes.switch.clone())
                .collect()
        });
        if let Some(opening) = stated.first_mut() {
            *opening = None;
        }
        for (staff, held) in held.staves.iter_mut().enumerate() {
            for (measure, held) in held.measures.iter_mut().enumerate() {
                let wanted = stated.get(measure).and_then(Option::as_ref);
                if held.attributes.switch.as_ref() == wanted {
                    continue;
                }
                held.attributes.switch = wanted.cloned();
                done.push(Repair {
                    at: Located::Measure {
                        part,
                        staff,
                        measure,
                    },
                    done: if measure == 0 {
                        Done::Unswitched
                    } else {
                        Done::Switched
                    },
                });
            }
        }
    }
}

/// Writes a fresh id over whatever sits at this place.
fn set_id(score: &mut Score, at: Located, id: Id) {
    match at {
        Located::Info => score.info.id = id,
        Located::Part { part } => score.parts[part].id = id,
        Located::Staff { part, staff } => score.parts[part].staves[staff].id = id,
        Located::Group { group } => score.groups[group].id = id,
        Located::Spanner { part, spanner } => score.parts[part].spanners[spanner].id = id,
        Located::Measure {
            part,
            staff,
            measure,
        } => score.parts[part].staves[staff].measures[measure].id = id,
        Located::Chord(at) => match event_at(score, at) {
            Event::Chord(chord) => chord.id = id,
            Event::Rest(_) => unreachable!("found as a chord"),
        },
        Located::Rest(at) => match event_at(score, at) {
            Event::Rest(rest) => rest.id = id,
            Event::Chord(_) => unreachable!("found as a rest"),
        },
        Located::Note { event: at, note } => match event_at(score, at) {
            Event::Chord(chord) => chord.notes[note].id = id,
            Event::Rest(_) => unreachable!("found as a chord's note"),
        },
        Located::Grace { event: at, grace } => match event_at(score, at) {
            Event::Chord(chord) => chord.graces[grace].id = id,
            Event::Rest(_) => unreachable!("found as a group of graces"),
        },
        Located::GraceNote {
            event: at,
            grace,
            note,
        } => match event_at(score, at) {
            Event::Chord(chord) => chord.graces[grace].notes[note].id = id,
            Event::Rest(_) => unreachable!("found as a grace note"),
        },
    }
}

/// The event sitting at a place, for writing an id over it.
fn event_at(score: &mut Score, at: EventAt) -> &mut Event {
    &mut score.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice].events
        [at.event]
}
