//! Voices written again a bar at a time, by a caller that says what each is to
//! hold rather than what to change in it.

use std::collections::{BTreeSet, HashMap, HashSet};

use otofu_model::{ClefShape, Command, Event, Id, Measure, Spanner, SpannerKind, Voice};

use crate::change::needed;
use crate::keys::{notes_of, sign_context};
use crate::{Mint, Session};

/// One voice of one bar as it is to read. An event with an id is the one
/// already there.
#[derive(Debug, Clone)]
pub struct Rewritten {
    pub part: usize,
    pub staff: usize,
    pub measure: usize,
    /// The voice's number as the score holds it.
    pub number: u8,
    pub events: Vec<Event>,
}

impl Session {
    /// Puts the voices in place of those there, or takes one out where it has
    /// no events, which may leave a bar with no voice at all. `spanners` is
    /// each part's whole list afterwards. The batch is one undo step, and is
    /// empty where nothing would differ.
    ///
    /// Everything is taken as given: events get no stems, beams or directions
    /// from those they replace, no curve is dropped, and under an octave line
    /// the pitches are those that sound. What carries no id is given one, so a
    /// curve names only events and notes named ahead from [`Score::unminted`].
    ///
    /// The bars written, and those where a tie now starts or stops leading to a
    /// note, get the signs their notes need. A note left with the pitch and
    /// sign it had keeps a courtesy sign, or the lack of a needed one, unless
    /// what it needs changes. A note moved to another pitch with its sign still
    /// on it gets the one it needs now, and keeps the old one only as a
    /// courtesy that was one before and names the new pitch. A new note, or one
    /// given another sign, shows the sign given, replaced by the one it needs
    /// where it needs one.
    ///
    /// A declared rest over a bar that changes is split, in the part of that
    /// bar alone.
    ///
    /// [`Score::unminted`]: otofu_model::Score::unminted
    ///
    /// # Panics
    ///
    /// Where a voice names no bar of the score, or `spanners` has fewer lists
    /// than the score has parts.
    pub fn rewrite(&self, voices: &[Rewritten], spanners: Vec<Vec<Spanner>>) -> Vec<Command> {
        // The caller named its ids from the same counter.
        let named: HashSet<Id> = voices
            .iter()
            .flat_map(|voice| &voice.events)
            .flat_map(Event::ids)
            .chain(spanners.iter().flatten().map(|spanner| spanner.id))
            .collect();
        let mut mint = Mint(self.score.unminted().filter(|id| !named.contains(id)));

        let mut bars: Vec<Vec<Vec<Measure>>> = self
            .score
            .parts
            .iter()
            .map(|part| {
                part.staves
                    .iter()
                    .map(|staff| staff.measures.clone())
                    .collect()
            })
            .collect();
        for voice in voices {
            let held = &mut bars[voice.part][voice.staff][voice.measure].voices;
            let there = held.iter().position(|held| held.number == voice.number);
            if voice.events.is_empty() {
                if let Some(slot) = there {
                    held.remove(slot);
                }
                continue;
            }
            let mut events = voice.events.clone();
            events.iter_mut().for_each(|event| mint.adopt(event));
            if let Some(slot) = there {
                held[slot].events = events;
            } else {
                let number = voice.number;
                // Where `Command::InsertEvent` puts a voice it creates.
                let slot = held
                    .iter()
                    .position(|held| held.number > number)
                    .unwrap_or(held.len());
                held.insert(slot, Voice { number, events });
            }
        }

        for (part, rows) in bars.iter_mut().enumerate() {
            let tied: HashSet<Id> = spanners[part]
                .iter()
                .filter(|spanner| spanner.kind == SpannerKind::Tie)
                .map(|spanner| spanner.to)
                .collect();
            let was_tied = self.score.parts[part].tied_to();
            let retied: HashSet<Id> = was_tied.symmetric_difference(&tied).copied().collect();
            let held_bars: Vec<Vec<_>> = (0..rows.len())
                .map(|staff| sign_context(&self.score, part, staff).1.collect())
                .collect();
            let mut percussion = vec![false; rows.len()];
            for at in 0..rows.iter().map(Vec::len).max().unwrap_or(0) {
                let mut touched = Vec::new();
                for (staff, held) in held_bars.iter().enumerate() {
                    let Some((old, _, _)) = held.get(at) else {
                        touched.push(false);
                        continue;
                    };
                    if let Some(clef) = old.attributes.clef {
                        percussion[staff] = clef.shape == ClefShape::Percussion;
                    }
                    let written = voices
                        .iter()
                        .any(|voice| (voice.part, voice.staff, voice.measure) == (part, staff, at));
                    touched.push(written || notes_of(old).any(|note| retied.contains(&note.id)));
                }
                if !touched.contains(&true) {
                    continue;
                }
                // Of the whole part, since a chord drawn on another staff is
                // read by that staff's key and notes.
                let before = needed(
                    held_bars
                        .iter()
                        .filter_map(|held| held.get(at))
                        .map(|(measure, key, time)| (*measure, key, time)),
                    &was_tied,
                );
                let now = needed(
                    rows.iter().zip(&held_bars).filter_map(|(row, held)| {
                        let (_, key, time) = held.get(at)?;
                        Some((row.get(at)?, key, time))
                    }),
                    &tied,
                );
                for (staff, (row, held)) in rows.iter_mut().zip(&held_bars).enumerate() {
                    let (Some((old, _, _)), Some(new)) = (held.get(at), row.get_mut(at)) else {
                        continue;
                    };
                    // Some imports write a drum staff with pitched notes.
                    if percussion[staff]
                        || !touched[staff]
                            && notes_of(old).all(|note| before.get(&note.id) == now.get(&note.id))
                    {
                        continue;
                    }
                    let held: HashMap<Id, _> = notes_of(old)
                        .map(|note| {
                            let sign = (note.accidental, note.accidental_parentheses);
                            (note.id, (note.placement, sign))
                        })
                        .collect();
                    let notes = new
                        .voices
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
                        let needs = now.get(&note.id).copied().flatten();
                        let sign = (note.accidental, note.accidental_parentheses);
                        let kept = held.get(&note.id).filter(|&&(_, old)| old == sign);
                        let Some(&(placement, _)) = kept else {
                            if needs.is_some() {
                                note.accidental = needs;
                            }
                            continue;
                        };
                        let needed = before.get(&note.id).copied().flatten();
                        // A note that moved took the old pitch's sign along.
                        let moved = placement != note.placement;
                        let misnames = note.accidental.is_some_and(|sign| {
                            note.pitch()
                                .is_none_or(|pitch| pitch.alter_quarters != sign.alter() * 2)
                        });
                        if needed != needs || moved && needs.is_some() {
                            // Parentheses mark a reminder, which a sign that
                            // is now needed or gone is not.
                            if needed.is_some() != needs.is_some() {
                                note.accidental_parentheses = false;
                            }
                            note.accidental = needs;
                        } else if moved && misnames {
                            note.accidental = None;
                            note.accidental_parentheses = false;
                        }
                    }
                }
            }
        }

        // Equality of music passes over ids, which the caller's curves name.
        let ids = |bar: &Measure| -> Vec<Id> {
            bar.voices
                .iter()
                .flat_map(|voice| &voice.events)
                .flat_map(Event::ids)
                .collect()
        };
        // The changed bars of each part.
        let changed: Vec<BTreeSet<usize>> = self
            .score
            .parts
            .iter()
            .zip(&bars)
            .map(|(part, rows)| {
                part.staves
                    .iter()
                    .zip(rows)
                    .flat_map(|(staff, row)| staff.measures.iter().zip(row).enumerate())
                    .filter(|(_, (old, new))| old != new || ids(old) != ids(new))
                    .map(|(at, _)| at)
                    .collect()
            })
            .collect();
        let curved = self
            .score
            .parts
            .iter()
            .map(|part| &part.spanners)
            .ne(&spanners);
        let first = changed.iter().flatten().min().copied();
        if first.is_none() && !curved {
            return Vec::new();
        }
        // With curves alone to change, no bar is replaced.
        let at = first.unwrap_or(0);
        let end = changed.iter().flatten().max().map_or(0, |last| last + 1);
        for row in bars.iter_mut().flatten() {
            row.truncate(end);
            row.drain(..at);
        }
        let mut commands = vec![Command::ReplaceMeasures {
            at,
            removed: end - at,
            measures: bars,
            spanners,
        }];
        // A part with nothing new in it rests as long as it did, whatever the
        // others now play.
        for (part, changed) in self.score.parts.iter().zip(changed) {
            let cuts: BTreeSet<usize> = changed.iter().flat_map(|&at| [at, at + 1]).collect();
            if cuts.is_empty() {
                continue;
            }
            let own: HashSet<Id> = part
                .staves
                .iter()
                .flat_map(|staff| &staff.measures)
                .map(|bar| bar.id)
                .collect();
            let splits = self.split_rests(&cuts.into_iter().collect::<Vec<_>>());
            commands.extend(splits.into_iter().filter(|split| {
                matches!(split, Command::SetMultipleRest { measure, .. } if own.contains(measure))
            }));
        }
        commands
    }
}
