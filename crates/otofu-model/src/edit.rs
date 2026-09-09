//! Changing a score, and undoing the change.
//!
//! Every edit names its targets by [`Id`], so the first thing this module has
//! to do is say where an id sits. That is [`Score::locate`].
//!
//! It is a walk, not an index. An index from id to position is a
//! derived fact, and every command, [`Score::assign_ids`] and any loader would
//! have to keep it true — three places that can each be wrong in a way nothing
//! notices until a selection lands on the wrong note. The walk is linear in the
//! score's events, and re-engraving the whole score after the edit costs far
//! more than finding the thing that was edited.

use crate::score::{Event, Id, Score};

/// Where an event sits: which part, which of its staves, which measure of that
/// staff, which voice of that measure, and where in the voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventAt {
    pub part: usize,
    pub staff: usize,
    pub measure: usize,
    /// Index within the measure's voices, not the voice's own number.
    pub voice: usize,
    pub event: usize,
}

/// What an [`Id`] turned out to name, and where it sits.
///
/// An `Id` is a bare number and knows nothing of what it names, so a command
/// handed the wrong sort of id has to be caught somewhere. It is caught here: a
/// chord and a rest are told apart because the commands that edit them are
/// different, and asking for one and finding the other is a mistake rather
/// than something to work around.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Located {
    Part {
        part: usize,
    },
    Measure {
        part: usize,
        staff: usize,
        measure: usize,
    },
    Chord(EventAt),
    Rest(EventAt),
    Note {
        event: EventAt,
        note: usize,
    },
    /// A note of one of a chord's ornaments.
    GraceNote {
        event: EventAt,
        grace: usize,
        note: usize,
    },
    Spanner {
        part: usize,
        spanner: usize,
    },
}

impl Score {
    /// What this id names, if anything in the score still does.
    ///
    /// Answers `None` for an id that was never handed out, and for one whose
    /// thing has since been deleted — an undo record may still be holding it,
    /// and [`Id`] promises never to hand it to something else.
    pub fn locate(&self, id: Id) -> Option<Located> {
        if !id.is_assigned() {
            return None;
        }
        for (part_index, part) in self.parts.iter().enumerate() {
            if part.id == id {
                return Some(Located::Part { part: part_index });
            }
            if let Some(spanner) = part.spanners.iter().position(|span| span.id == id) {
                return Some(Located::Spanner {
                    part: part_index,
                    spanner,
                });
            }
            for (staff_index, staff) in part.staves.iter().enumerate() {
                for (measure_index, measure) in staff.measures.iter().enumerate() {
                    if measure.id == id {
                        return Some(Located::Measure {
                            part: part_index,
                            staff: staff_index,
                            measure: measure_index,
                        });
                    }
                    for (voice_index, voice) in measure.voices.iter().enumerate() {
                        for (event_index, event) in voice.events.iter().enumerate() {
                            let at = EventAt {
                                part: part_index,
                                staff: staff_index,
                                measure: measure_index,
                                voice: voice_index,
                                event: event_index,
                            };
                            if let Some(found) = locate_in_event(event, id, at) {
                                return Some(found);
                            }
                        }
                    }
                }
            }
        }
        None
    }
}

fn locate_in_event(event: &Event, id: Id, at: EventAt) -> Option<Located> {
    match event {
        Event::Chord(chord) => {
            if chord.id == id {
                return Some(Located::Chord(at));
            }
            if let Some(note) = chord.notes.iter().position(|note| note.id == id) {
                return Some(Located::Note { event: at, note });
            }
            chord.graces.iter().enumerate().find_map(|(grace, notes)| {
                let note = notes.notes.iter().position(|note| note.id == id)?;
                Some(Located::GraceNote {
                    event: at,
                    grace,
                    note,
                })
            })
        }
        Event::Rest(rest) => (rest.id == id).then_some(Located::Rest(at)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::duration::{Duration, NoteValue};
    use crate::pitch::{Pitch, Step};
    use crate::score::{
        Chord, Grace, Measure, Note, Part, Rest, Spanner, SpannerKind, Staff, Voice,
    };

    /// One part of two staves: the upper carries a chord of two notes with an
    /// ornament, the lower a rest, and a tie runs between the two staves.
    fn score() -> Score {
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Half));
        chord.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
        chord
            .graces
            .push(Grace::single(Pitch::new(Step::B, 0, 3), NoteValue::Eighth));
        let mut upper = Measure::new(1);
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(chord));
        upper.voices.push(voice);

        let mut lower = Measure::new(1);
        let mut voice = Voice::new(1);
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
        lower.voices.push(voice);

        let mut score = Score {
            parts: vec![Part {
                staves: vec![
                    Staff {
                        measures: vec![upper],
                    },
                    Staff {
                        measures: vec![lower],
                    },
                ],
                ..Part::default()
            }],
            ..Score::default()
        };
        score.assign_ids();

        let notes = &match &score.parts[0].staves[0].measures[0].voices[0].events[0] {
            Event::Chord(chord) => chord,
            Event::Rest(_) => unreachable!("a chord was put there"),
        }
        .notes;
        let (from, to) = (notes[0].id, notes[1].id);
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Tie, from, to));
        score.assign_ids();
        score
    }

    fn chord_of(score: &Score) -> &Chord {
        match &score.parts[0].staves[0].measures[0].voices[0].events[0] {
            Event::Chord(chord) => chord,
            Event::Rest(_) => unreachable!("a chord was put there"),
        }
    }

    fn upper(event: usize) -> EventAt {
        EventAt {
            part: 0,
            staff: 0,
            measure: 0,
            voice: 0,
            event,
        }
    }

    #[test]
    fn every_kind_of_thing_is_found_where_it_sits() {
        let score = score();
        let chord = chord_of(&score);

        assert_eq!(
            score.locate(score.parts[0].id),
            Some(Located::Part { part: 0 })
        );
        assert_eq!(
            score.locate(score.parts[0].staves[1].measures[0].id),
            Some(Located::Measure {
                part: 0,
                staff: 1,
                measure: 0
            })
        );
        assert_eq!(score.locate(chord.id), Some(Located::Chord(upper(0))));
        assert_eq!(
            score.locate(chord.notes[1].id),
            Some(Located::Note {
                event: upper(0),
                note: 1
            })
        );
        assert_eq!(
            score.locate(chord.graces[0].notes[0].id),
            Some(Located::GraceNote {
                event: upper(0),
                grace: 0,
                note: 0
            })
        );
        assert_eq!(
            score.locate(score.parts[0].spanners[0].id),
            Some(Located::Spanner {
                part: 0,
                spanner: 0
            })
        );
    }

    #[test]
    fn a_chord_and_a_rest_are_told_apart() {
        let score = score();
        let rest = match &score.parts[0].staves[1].measures[0].voices[0].events[0] {
            Event::Rest(rest) => rest.id,
            Event::Chord(_) => unreachable!("a rest was put there"),
        };
        assert!(matches!(score.locate(rest), Some(Located::Rest(_))));
        assert!(matches!(
            score.locate(chord_of(&score).id),
            Some(Located::Chord(_))
        ));
    }

    #[test]
    fn an_id_naming_nothing_is_not_found() {
        let mut score = score();
        assert_eq!(score.locate(Id::UNASSIGNED), None);
        // Minted but never attached to anything, as an id freed by a deletion
        // is: the score promises never to hand it out again.
        let fresh = score.mint();
        assert_eq!(score.locate(fresh), None);
    }
}
