//! Entry from a keyboard, which has no point on the page to aim with.

use crate::{BarRange, Session, Toward, is_tuplet_member};
use otofu_model::{Beats, Duration, Event, EventAt, Id, Located, TimeSignature, Voice};
use serde::Serialize;
use std::collections::BTreeSet;

/// A place in the score to enter at, exact where a click is approximate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caret {
    pub part: usize,
    pub staff: usize,
    pub measure: usize,
    /// From the start of the measure.
    pub onset: Beats,
}

/// The caret as drawn, in the page's staff spaces.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CaretLine {
    pub page: usize,
    pub x: f32,
    pub top: f32,
    pub bottom: f32,
}

/// A key of a MIDI keyboard going down or up, by its note number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    Down(u8),
    Up(u8),
}

impl KeyEvent {
    /// One MIDI 1.0 message as Web MIDI delivers it.
    pub fn from_midi1(bytes: &[u8]) -> Option<Self> {
        let &[status, key @ 0..=127, velocity @ 0..=127] = bytes else {
            return None;
        };
        match status & 0xF0 {
            0x90 if velocity > 0 => Some(Self::Down(key)),
            // Many keyboards release a key as a note-on of no velocity.
            0x80 | 0x90 => Some(Self::Up(key)),
            _ => None,
        }
    }

    /// One UMP message. Only MIDI 1.0 channel voice (type 0x2) is read.
    pub fn from_ump(words: &[u32]) -> Option<Self> {
        let &[word] = words else {
            return None;
        };
        if word >> 28 != 0x2 {
            return None;
        }
        let [_, status, key, velocity] = word.to_be_bytes();
        Self::from_midi1(&[status, key, velocity])
    }
}

/// Where the next key of a keyboard goes, and which keys are held.
///
/// The place is remembered by ids rather than as a [`Caret`], so that it
/// follows the music through edits, undo and redo.
#[derive(Debug, Default)]
pub struct KeyEntry {
    /// A measure and an onset in it: the place while no entered event exists.
    origin: Option<(Id, Beats)>,
    /// The events of each entry, latest last, tied pieces in score order. Ids
    /// that no longer exist stay, since a redo brings them back.
    trail: Vec<Vec<Id>>,
    /// The keys of the last entered chord that are still down.
    held: BTreeSet<u8>,
}

impl KeyEntry {
    /// Entry mode was switched on with this selection, `page` shown.
    pub fn start(&mut self, session: &Session, ids: &[Id], bars: Option<&BarRange>, page: usize) {
        let taken = bars.and_then(|range| session.bars_taken(range));
        // Selected bars are a place of their own, even where they hold just
        // what was entered last.
        if taken.is_none() && !ids.is_empty() {
            let last = self
                .trail
                .iter()
                .rev()
                .find(|entry| entry.iter().any(|&id| session.entry_position(id).is_some()));
            let kept = last.is_some_and(|entry| {
                ids.iter().all(|&id| {
                    session
                        .entry_position(id)
                        .and_then(|(at, _)| session.score.event(at))
                        .is_some_and(|event| entry.contains(&event.id()))
                })
            });
            if kept {
                return;
            }
        }

        let top_bar = taken.and_then(|taken| {
            let &(part, staff) = taken.staves.first()?;
            session.place(part, staff, taken.measures.start, Beats::default())
        });
        let earliest = || {
            let (measure, onset, part, staff) = ids
                .iter()
                .filter_map(|&id| {
                    // A curve stands where it begins.
                    let id = match session.score.locate(id)? {
                        Located::Spanner { part, spanner } => {
                            session.score.parts[part].spanners[spanner].from
                        }
                        _ => id,
                    };
                    let (at, _) = session.entry_position(id)?;
                    Some((at.measure, session.onset_of(at)?, at.part, at.staff))
                })
                .min()?;
            session.place(part, staff, measure, onset)
        };
        self.origin = top_bar
            .or_else(earliest)
            .or_else(|| session.first_bar(page));
        self.trail.clear();
    }

    /// Something else entered these notes or rests: a click, a rest toggle.
    pub fn entered(&mut self, session: &Session, ids: &[Id]) {
        self.held.clear();
        // Ordered by position, which is score order for tied pieces.
        let places: BTreeSet<EventAt> = ids
            .iter()
            .filter_map(|&id| session.entry_position(id))
            .map(|(at, _)| at)
            .collect();
        let events: Vec<Id> = places
            .into_iter()
            .filter_map(|at| session.score.event(at))
            .map(Event::id)
            .collect();
        if !events.is_empty() {
            self.trail.push(events);
        }
    }

    /// An arrow. Answers what to select, or `None` to keep the selection.
    pub fn step(
        &mut self,
        session: &Session,
        selected: Option<Id>,
        toward: Toward,
        voice: Option<u8>,
    ) -> Option<Id> {
        self.held.clear();
        let caret = self.caret(session, voice);
        let anchor = match selected {
            Some(id) => id,
            None => session.event_before(caret?, voice)?,
        };
        let (at, _) = session.entry_position(anchor)?;
        let time = session.in_force(at.part, at.staff, at.measure)?.time;
        let end = session.onset_of(at)? + session.score.event(at)?.whole_notes(&time);
        // Past the end of the music the event before the caret is itself the
        // previous one.
        let past = selected.is_none()
            && caret.is_some_and(|caret| (at.measure, end) <= (caret.measure, caret.onset));
        let found = if past && toward == Toward::Previous {
            session.landed(at)
        } else {
            session.adjacent(anchor, toward)
        };
        // With nothing further to the right, the caret goes past the anchor.
        let target = match found {
            Some(id) => id,
            None if toward == Toward::Next => anchor,
            None => return None,
        };
        let (onto, _) = session.entry_position(target)?;
        let onset = match found {
            Some(_) => session.onset_of(onto)?,
            None => end,
        };
        self.origin = session.place(onto.part, onto.staff, onto.measure, onset);
        self.trail.clear();
        found
    }

    /// After any edit, undo or change of view.
    pub fn refresh(&mut self, session: &Session, page: usize) {
        let shown = self.raw(session).is_some_and(|caret| {
            session
                .engraved
                .parts
                .covers(session.score.parts[caret.part].id)
        });
        if !shown {
            self.origin = session.first_bar(page);
            self.trail.clear();
        }
    }

    /// Where the next key goes in `voice`, or `None` before [`KeyEntry::start`].
    pub fn caret(&self, session: &Session, voice: Option<u8>) -> Option<Caret> {
        let mut caret = self.raw(session)?;
        let measures = &session.score.parts[caret.part].staves[caret.staff].measures;
        let mut time = session
            .in_force(caret.part, caret.staff, caret.measure)?
            .time;
        if !matches!(time, TimeSignature::Free)
            && caret.measure + 1 < measures.len()
            && caret.onset >= session.bar_end(caret.measure)
        {
            caret.measure += 1;
            caret.onset = Beats::default();
            time = session
                .in_force(caret.part, caret.staff, caret.measure)?
                .time;
        }

        // A note or a tuplet's rest cannot be entered into the middle of.
        let mut start = Beats::default();
        for event in voice_of(&measures[caret.measure].voices, voice).map_or(&[][..], |v| &v.events)
        {
            let end = start + event.whole_notes(&time);
            if start < caret.onset
                && caret.onset < end
                && (matches!(event, Event::Chord(_)) || is_tuplet_member(event))
            {
                caret.onset = start;
                break;
            }
            start = end;
        }
        Some(caret)
    }

    /// Forgets which keys are held: mode left, sources changed.
    pub fn release_all(&mut self) {
        self.held.clear();
    }

    /// The end of the latest entered event that still exists, else the origin:
    /// the caret before it is moved off a full bar or out of an event.
    fn raw(&self, session: &Session) -> Option<Caret> {
        let after_last = self
            .trail
            .iter()
            .rev()
            .flat_map(|entry| entry.iter().rev())
            .find_map(|&id| {
                let (at, _) = session.entry_position(id)?;
                let time = session.in_force(at.part, at.staff, at.measure)?.time;
                Some(Caret {
                    part: at.part,
                    staff: at.staff,
                    measure: at.measure,
                    onset: session.onset_of(at)? + session.score.event(at)?.whole_notes(&time),
                })
            });
        after_last.or_else(|| {
            let (id, onset) = self.origin?;
            match session.score.locate(id)? {
                Located::Measure {
                    part,
                    staff,
                    measure,
                } => Some(Caret {
                    part,
                    staff,
                    measure,
                    onset,
                }),
                _ => None,
            }
        })
    }
}

/// The voice asked for, or the measure's first where none is.
fn voice_of(voices: &[Voice], number: Option<u8>) -> Option<&Voice> {
    match number {
        Some(number) => voices.iter().find(|voice| voice.number == number),
        None => voices.first(),
    }
}

impl Session {
    /// A place named by its measure's id, which outlives a change of index.
    fn place(
        &self,
        part: usize,
        staff: usize,
        measure: usize,
        onset: Beats,
    ) -> Option<(Id, Beats)> {
        let written = self.score.parts.get(part)?.staves.get(staff)?;
        Some((written.measures.get(measure)?.id, onset))
    }

    /// The start of the first bar of the top staff on `page`, or on the last
    /// page where there are fewer.
    fn first_bar(&self, page: usize) -> Option<(Id, Beats)> {
        let pages = &self.layout.pages;
        let held = pages.get(page.min(pages.len().checked_sub(1)?))?;
        let staff = held.systems.first()?.staves.first()?;
        let measure = staff.measures.first()?.index;
        self.place(staff.part, staff.staff, measure, Beats::default())
    }

    /// Where the music of a measure ends: its longest voice on any staff, or
    /// the metre's length where none says.
    fn bar_end(&self, measure: usize) -> Beats {
        let mut longest = Beats::default();
        let mut metre = Beats::default();
        for (part, held) in self.score.parts.iter().enumerate() {
            for (staff, held) in held.staves.iter().enumerate() {
                let (Some(written), Some(force)) = (
                    held.measures.get(measure),
                    self.in_force(part, staff, measure),
                ) else {
                    continue;
                };
                metre = metre.max(force.time.measure_length());
                // A voice that is one whole-bar rest says nothing about how
                // long the bar is, or a pickup bar beside one would never be
                // full. The engraver reads bars the same way.
                for voice in written.voices.iter().filter(|voice| {
                    !matches!(voice.events.as_slice(), [Event::Rest(rest)] if rest.duration == Duration::Measure)
                }) {
                    longest = longest.max(voice.length(&force.time));
                }
            }
        }
        if longest > Beats::default() {
            longest
        } else {
            metre
        }
    }

    /// What an arrow starts from with nothing selected: the event of the voice
    /// holding the caret, or the last one before it. A bar without the voice
    /// answers with its first, as [`Session::adjacent`] carries on into one.
    fn event_before(&self, caret: Caret, voice: Option<u8>) -> Option<Id> {
        let measures = &self.score.parts[caret.part].staves[caret.staff].measures;
        (0..=caret.measure).rev().find_map(|index| {
            let voices = &measures.get(index)?.voices;
            let events = &voice_of(voices, voice).or_else(|| voices.first())?.events;
            if index < caret.measure {
                return events.last().map(Event::id);
            }
            let time = self.in_force(caret.part, caret.staff, index)?.time;
            let mut start = Beats::default();
            events
                .iter()
                .take_while(|event| {
                    let begun = start <= caret.onset;
                    start += event.whole_notes(&time);
                    begun
                })
                .last()
                .map(Event::id)
        })
    }
}
