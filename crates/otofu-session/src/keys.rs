//! Entry from a keyboard, which has no point on the page to aim with.

use crate::{BarRange, Changed, EntryMode, Mint, Session, Toward, insert, is_tuplet_member};
use otofu_engrave::staffpos;
use otofu_model::{
    Beats, Chord, ClefShape, Command, Duration, EditError, Event, EventAt, Id, Key, Located,
    Measure, Note, NotePlacement, NoteValue, Part, Pitch, Rest, Score, Spanner, SpannerKind, Step,
    TimeSignature, Voice,
    percussion::{DRUM_KEYS, drum},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};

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
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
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

/// What a key is entered with: what a click would use.
#[derive(Debug, Clone, Copy)]
pub struct With {
    pub value: NoteValue,
    pub voice: Option<u8>,
    pub mode: EntryMode,
}

/// What a key event did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Pressed {
    /// A release, a press that was not to be acted on, or a note the chord
    /// being held already has.
    Ignored,
    /// The note or rest cannot go where the caret is; nothing changed.
    Refused,
    Entered(KeyedEntry),
}

/// A note a key has entered or added to a chord, or a rest, already applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyedEntry {
    pub changed: Changed,
    /// Every note of the event, all tied pieces, or each piece of a rest: what
    /// to select.
    pub entered: Vec<Id>,
    /// From the start of the measure.
    pub onset: Beats,
    /// The new note only, not its tied continuations: what to sound. Empty for
    /// a rest.
    pub heard: Vec<Id>,
}

/// What adding a note to a chord takes.
pub(crate) struct ChordAddition {
    pub commands: Vec<Command>,
    /// Every note of the pieces once the note is in them.
    pub entered: Vec<Id>,
    /// The new note of each piece.
    pub added: Vec<Id>,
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
    ///
    /// Chords tied on from them count as entered too: a note added to the first
    /// of several tied pieces must not put the next key between them.
    pub fn entered(&mut self, session: &Session, ids: &[Id]) {
        self.held.clear();
        // Ordered by position, which is score order for tied pieces.
        let mut places: BTreeSet<EventAt> = BTreeSet::new();
        let mut reached: Vec<EventAt> = ids
            .iter()
            .filter_map(|&id| session.entry_position(id))
            .map(|(at, _)| at)
            .collect();
        while let Some(at) = reached.pop() {
            if !places.insert(at) {
                continue;
            }
            let Some(Event::Chord(chord)) = session.score.event(at) else {
                continue;
            };
            for tie in &session.score.parts[at.part].spanners {
                if tie.kind == SpannerKind::Tie
                    && chord.notes.iter().any(|note| note.id == tie.from)
                    && let Some((onto, _)) = session.entry_position(tie.to)
                    // The caret stays on the staff of the entry.
                    && onto.staff == at.staff
                {
                    reached.push(onto);
                }
            }
        }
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

        // A note or a tuplet's rest cannot be entered into the middle of, nor a
        // rest at a moment no written rest leads up to, which is where a place
        // in a tuplet since taken off falls.
        let mut start = Beats::default();
        for event in voice_of(&measures[caret.measure].voices, voice).map_or(&[][..], |v| &v.events)
        {
            let end = start + event.whole_notes(&time);
            if start < caret.onset
                && caret.onset < end
                && (matches!(event, Event::Chord(_))
                    || is_tuplet_member(event)
                    || insert::written_rests(&time, start, caret.onset - start).is_none())
            {
                caret.onset = start;
                break;
            }
            start = end;
        }
        Some(caret)
    }

    /// A key going down or up. A press is acted on only where `accept`; a
    /// release always is. A press made while a key of the last entered chord
    /// is down joins that chord, whatever `with` says.
    pub fn key(
        &mut self,
        session: &mut Session,
        event: KeyEvent,
        accept: bool,
        with: With,
    ) -> Result<Pressed, EditError> {
        let key = match event {
            KeyEvent::Down(key) if accept => key,
            KeyEvent::Down(_) => return Ok(Pressed::Ignored),
            KeyEvent::Up(key) => {
                self.held.remove(&key);
                return Ok(Pressed::Ignored);
            }
        };
        if let Some((start, pieces)) = self.open_chord(session) {
            return self.join(session, start, &pieces, key);
        }
        // Resolved, not the raw end of the last entry: overwriting at the end
        // of a bar that has a next one would push that bar's music.
        let Some(caret) = self.caret(session, with.voice) else {
            return Ok(Pressed::Ignored);
        };
        let entry = session.keyed_note(caret, key).and_then(|note| {
            // The pitch is a placeholder for the note that replaces it.
            let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(with.value));
            chord.notes = vec![note];
            session.entry_at(caret, with.voice, Event::Chord(chord), with.mode)
        });
        let Some(entry) = entry else {
            return Ok(Pressed::Refused);
        };
        let changed = session.apply(entry.commands)?;
        self.entered(session, &entry.entered);
        self.held.insert(key);
        Ok(Pressed::Entered(KeyedEntry {
            changed,
            // The first piece is where the sound starts.
            heard: entry.entered.iter().take(1).copied().collect(),
            entered: entry.entered,
            onset: entry.onset,
        }))
    }

    /// Enters a rest of `with.value` at the caret and moves past it.
    pub fn rest(&mut self, session: &mut Session, with: With) -> Result<Pressed, EditError> {
        let Some(caret) = self.caret(session, with.voice) else {
            return Ok(Pressed::Ignored);
        };
        let rest = Event::Rest(Rest::new(Duration::new(with.value)));
        let Some(entry) = session.entry_at(caret, with.voice, rest, with.mode) else {
            return Ok(Pressed::Refused);
        };
        let changed = session.apply(entry.commands)?;
        // This also lets go of held keys, so the next one starts a new chord.
        self.entered(session, &entry.entered);
        Ok(Pressed::Entered(KeyedEntry {
            changed,
            entered: entry.entered,
            onset: entry.onset,
            heard: Vec::new(),
        }))
    }

    /// Forgets which keys are held: mode left, sources changed.
    pub fn release_all(&mut self) {
        self.held.clear();
    }

    /// The chord a further key would join, as its tied pieces and the place it
    /// starts at: the last entry, while a key of it is held and all of it
    /// still stands. An undo takes it away and a redo brings it back.
    fn open_chord(&self, session: &Session) -> Option<(Caret, Vec<Chord>)> {
        if self.held.is_empty() {
            return None;
        }
        let pieces = self
            .trail
            .last()?
            .iter()
            .map(|&id| {
                let (at, _) = session.entry_position(id)?;
                match session.score.event(at)? {
                    Event::Chord(chord) => Some((at, chord.clone())),
                    Event::Rest(_) => None,
                }
            })
            .collect::<Option<Vec<_>>>()?;
        let at = pieces.first()?.0;
        let start = Caret {
            part: at.part,
            staff: at.staff,
            measure: at.measure,
            onset: session.onset_of(at)?,
        };
        Some((start, pieces.into_iter().map(|(_, chord)| chord).collect()))
    }

    /// Adds the note of `key` to every piece of the open chord.
    fn join(
        &mut self,
        session: &mut Session,
        start: Caret,
        pieces: &[Chord],
        key: u8,
    ) -> Result<Pressed, EditError> {
        // Written as at the chord's own place: the caret may already be in a
        // bar with another signature.
        let Some(note) = session.keyed_note(start, key) else {
            return Ok(Pressed::Refused);
        };
        // Two drums may share a line and a head, where a second note would
        // only be drawn over the first.
        let same = |held: &Note| match (held.placement, note.placement) {
            (
                NotePlacement::Unpitched { display, .. },
                NotePlacement::Unpitched { display: at, .. },
            ) => display == at && held.head == note.head,
            (held, new) => held == new,
        };
        if pieces[0].notes.iter().any(same) {
            self.held.insert(key);
            return Ok(Pressed::Ignored);
        }

        let ChordAddition {
            commands,
            entered,
            added,
        } = session.chord_addition(start.part, start.staff, pieces, &note)?;
        let changed = session.apply(commands)?;
        self.held.insert(key);
        Ok(Pressed::Entered(KeyedEntry {
            changed,
            heard: added.into_iter().take(1).collect(),
            entered,
            onset: start.onset,
        }))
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

/// What a key is written as in `part` under `signature`: the note of the
/// signature that sounds it, else a white key's natural, else one of a black
/// key's two names. `None` where the written note is out of range.
fn keyed_pitch(part: &Part, signature: &Key, key: u8) -> Option<Pitch> {
    const NATURALS: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
    // A transposition moves every pitch alike, so any one says by how much.
    let middle = Pitch::new(Step::C, 0, 4);
    let written = i32::from(key) - (part.sounding(middle) - middle.midi_number());
    if !(0..=127).contains(&written) {
        return None;
    }
    let spelled = |alter: &dyn Fn(Step) -> i8| {
        (0..7).map(Step::from_diatonic_index).find_map(|step| {
            let semitones = alter(step);
            let from_c = written - NATURALS[step.diatonic_index() as usize] - i32::from(semitones);
            (from_c % 12 == 0).then(|| Pitch::new(step, semitones, (from_c / 12 - 1) as i8))
        })
    };

    spelled(&|step| signature.alteration(step))
        .or_else(|| spelled(&|_| 0))
        .or_else(|| {
            // The names are taken from the twelve places on the line of fifths
            // from three below the signature to eight above, which leans to
            // sharps so that a minor key has its raised leading note. The two
            // names are twelve places apart, so it is the sharp unless that is
            // past the top.
            let sharp = written % 12 * 7 % 12;
            let top = i32::from(signature.fifths().unwrap_or(0)) + 8;
            let semitones = if sharp <= top { 1 } else { -1 };
            spelled(&|_| semitones)
        })
}

/// The note a drum key is written as: where the part already writes that drum,
/// since every score has its own layout, else where the drum table puts it.
fn keyed_drum(part: &Part, key: u8) -> Option<Note> {
    if !DRUM_KEYS.contains(&key) {
        return None;
    }
    let written = part
        .staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(notes_of)
        .find_map(|note| match note.placement {
            NotePlacement::Unpitched { display, sound } if sound == Some(key) => {
                Some((display, note.head))
            }
            _ => None,
        });
    let (display, head) = written.unwrap_or_else(|| drum(key));
    let mut note = Note::placed(NotePlacement::Unpitched {
        display,
        sound: Some(key),
    });
    note.head = head;
    Some(note)
}

/// What the signs of a staff are written from: the notes of its part that a
/// tie leads to, and each measure with the key and metre in force in it.
pub(crate) fn sign_context(
    score: &Score,
    part: usize,
    staff: usize,
) -> (
    HashSet<Id>,
    impl Iterator<Item = (&Measure, Key, TimeSignature)>,
) {
    let tied = score.parts[part]
        .spanners
        .iter()
        .filter(|spanner| spanner.kind == SpannerKind::Tie)
        .map(|spanner| spanner.to)
        .collect();
    let mut key = Key::default();
    let mut time = TimeSignature::new(4, 4);
    let measures = score.parts[part].staves[staff]
        .measures
        .iter()
        .map(move |measure| {
            if let Some(stated) = &measure.attributes.key {
                key = stated.clone();
            }
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            (measure, key.clone(), time.clone())
        });
    (tied, measures)
}

/// Every note of a measure, graces included.
pub(crate) fn notes_of(measure: &Measure) -> impl Iterator<Item = &Note> {
    measure
        .voices
        .iter()
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .flat_map(|chord| {
            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
            graces.chain(&chord.notes)
        })
}

/// The voice asked for, or the measure's first where none is.
pub(crate) fn voice_of(voices: &[Voice], number: Option<u8>) -> Option<&Voice> {
    match number {
        Some(number) => voices.iter().find(|voice| voice.number == number),
        None => voices.first(),
    }
}

impl Session {
    /// The note a key enters at the caret, or `None` where it has none: no drum
    /// on a percussion staff, or outside the range a pitch is written in.
    fn keyed_note(&self, caret: Caret, key: u8) -> Option<Note> {
        let clef = self.clef_at(caret.part, caret.staff, caret.measure, caret.onset)?;
        let part = &self.score.parts[caret.part];
        if clef.shape == ClefShape::Percussion {
            return keyed_drum(part, key);
        }
        let signature = self.in_force(caret.part, caret.staff, caret.measure)?.key;
        keyed_pitch(part, &signature, key).map(Note::new)
    }

    /// Adds `note` to every piece of a chord, tying the new notes as the
    /// pieces are and printing the signs that leaves missing.
    pub(crate) fn chord_addition(
        &self,
        part: usize,
        staff: usize,
        pieces: &[Chord],
        note: &Note,
    ) -> Result<ChordAddition, EditError> {
        // From the bottom of the chord up, as the engraver orders its notes.
        let height = |note: &Note| {
            let alter = note.pitch().map(|pitch| pitch.alter_quarters);
            (staffpos::diatonic(note), alter)
        };
        let mut mint = Mint(self.score.unminted());
        let mut commands = Vec::new();
        let mut entered = Vec::new();
        let mut added = Vec::new();
        for chord in pieces {
            let index = chord
                .notes
                .iter()
                .take_while(|held| height(held) < height(note))
                .count();
            let id = mint.id();
            commands.push(Command::InsertNote {
                chord: chord.id,
                index,
                note: Note { id, ..note.clone() },
            });
            let mut notes: Vec<Id> = chord.notes.iter().map(|held| held.id).collect();
            notes.insert(index, id);
            entered.extend(notes);
            added.push(id);
        }
        let next = added.iter().skip(1);
        commands.extend(
            added
                .iter()
                .zip(next)
                .map(|(&from, &to)| Command::AddSpanner {
                    spanner: Spanner {
                        id: mint.id(),
                        ..Spanner::new(SpannerKind::Tie, from, to)
                    },
                }),
        );
        let signs = self.missing_signs(part, staff, &commands)?;
        commands.extend(signs);
        Ok(ChordAddition {
            commands,
            entered,
            added,
        })
    }

    /// The signs a batch would leave missing on a staff, in the bars it
    /// changes: a note put in changes how the later ones on its line read.
    /// Signs already printed stay.
    pub(crate) fn missing_signs(
        &self,
        part: usize,
        staff: usize,
        commands: &[Command],
    ) -> Result<Vec<Command>, EditError> {
        let mut after = self.score.clone();
        after.apply_all(commands.to_vec())?;
        // Read after the batch, which may tie the pieces of what it enters.
        let (tied, measures) = sign_context(&after, part, staff);
        let present = &self.score.parts[part].staves[staff].measures;

        let mut signs = Vec::new();
        for (index, (measure, key, time)) in measures.enumerate() {
            // Equality leaves ids out, but a note put where a tied one stood
            // has lost the tie that let it go without a sign.
            let untouched = present.get(index).is_some_and(|held| {
                held == measure
                    && notes_of(held)
                        .map(|note| note.id)
                        .eq(notes_of(measure).map(|note| note.id))
            });
            if untouched {
                continue;
            }
            let mut signed = measure.clone();
            signed.write_accidentals(&key, &time, &tied);
            signs.extend(
                notes_of(measure)
                    .zip(notes_of(&signed))
                    .filter_map(|(note, wanted)| {
                        (note.accidental.is_none() && wanted.accidental.is_some()).then_some(
                            Command::SetAccidental {
                                note: note.id,
                                accidental: wanted.accidental,
                            },
                        )
                    }),
            );
        }
        Ok(signs)
    }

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
    pub(crate) fn bar_end(&self, measure: usize) -> Beats {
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
