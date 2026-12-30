//! Entry from a keyboard, which has no point on the page to aim with, and the
//! note that waits to be a grace of the next one entered.

use crate::curves::{following, places};
use crate::grace::{as_run, restroked};
use crate::lines::{Displacement, octaves_on};
use crate::{
    BarRange, Changed, Entry, EntryMode, GraceRefusal, Mint, Record, Session, Toward, filled_value,
    insert, is_tuplet_member, spot_at,
};
use otofu_drawlist::Point;
use otofu_engrave::place::Spot;
use otofu_engrave::staffpos;
use otofu_model::{
    Accidental, Beats, Chord, ClefShape, Command, Duration, EditError, Event, EventAt, Grace, Id,
    Key, Located, Measure, Note, NotePlacement, NoteValue, Part, Pitch, QuarterForm, Rest, Score,
    Spanner, SpannerKind, Step, TimeSignature, Transpose, Voice,
    percussion::{DRUM_KEYS, drum},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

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

/// What [`KeyEntry::history`] did, and what it leaves to select.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct History {
    pub changed: Changed,
    /// Those of the selection that it removed.
    pub gone: Vec<Id>,
    /// What to select in place of the whole selection; empty to keep what is
    /// left of it.
    pub select: Vec<Id>,
    /// Whether a note waits to be a grace of the next one entered.
    pub waiting: bool,
}

/// What [`KeyEntry::grace`] did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Graced {
    /// The note just entered now waits for the note it leads to.
    Waiting,
    /// It no longer waits.
    Dropped,
    Refused(GraceRefusal),
    /// Already applied, as a key's entry is.
    Entered(KeyedEntry),
}

/// Where the note that joins the waiting ones comes from.
#[derive(Clone, Copy)]
enum Struck {
    /// A key, which names a pitch.
    Key(u8),
    /// A click at this staff position, which names a place on the page.
    Click(i32),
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
    /// Each entry, latest last. Those whose events no longer exist stay, since
    /// a redo brings them back.
    trail: Vec<Trailed>,
    /// How long the trail was when entry was last switched on, or when the
    /// lengths mode last started: what was played since is still to be given
    /// its lengths.
    mark: usize,
    /// The keys of the last entered chord that are still down.
    held: BTreeSet<u8>,
    /// The revision the latest entry left the document at, and how many undo
    /// records it and the keys joining it made.
    made: Option<(u64, usize)>,
    /// Whether `made` covers an entry alone, which a dot can take back and
    /// enter again: not a rest or a tuplet made of one.
    reenterable: bool,
}

#[derive(Debug)]
struct Trailed {
    /// Tied pieces in score order.
    events: Vec<Id>,
    /// Whether their notes wait to be graces of the next one entered, which
    /// counts only while this is the latest entry that stands. It stays set
    /// once a note has taken them, so that they wait again when an undo brings
    /// them back.
    waits: bool,
    /// Pieces it had before a dot entered it again, which an undo brings back.
    former: Vec<Id>,
}

impl KeyEntry {
    /// Entry mode was switched on with this selection, `page` shown.
    pub fn start(&mut self, session: &Session, ids: &[Id], bars: Option<&BarRange>, page: usize) {
        for entry in &mut self.trail {
            entry.waits = false;
        }
        self.mark = self.trail.len();
        let taken = bars.and_then(|range| session.bars_taken(range));
        // Selected bars are a place of their own, even where they hold just
        // what was entered last.
        if taken.is_none() && !ids.is_empty() {
            let kept = self.standing(session).is_some_and(|last| {
                ids.iter().all(|&id| {
                    session
                        .entry_position(id)
                        .and_then(|(at, _)| session.score.event(at))
                        .is_some_and(|event| self.trail[last].events.contains(&event.id()))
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
        self.forget();
    }

    /// Something else entered these notes or rests: a click, a rest toggle.
    ///
    /// Chords tied on from them count as entered too: a note added to the first
    /// of several tied pieces must not put the next key between them.
    pub fn entered(&mut self, session: &Session, ids: &[Id]) {
        self.held.clear();
        self.stop_waiting(session);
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
        self.made = (!events.is_empty()).then(|| (session.revision(), 1));
        self.reenterable = true;
        if !events.is_empty() {
            self.trail.push(Trailed {
                events,
                waits: false,
                former: Vec::new(),
            });
        }
    }

    /// [`KeyEntry::entered`] for what an edit made of the selection, a rest or
    /// a tuplet, which [`KeyEntry::dot`] is not to enter again.
    pub fn rewritten(&mut self, session: &Session, ids: &[Id]) {
        self.entered(session, ids);
        self.reenterable = false;
    }

    /// A dot while entering. Where `ids` are what was entered last and nothing
    /// was edited since, takes that entry back and enters it again with a dot,
    /// or without, as `mode` has it, in one step. [`Pressed::Ignored`]
    /// elsewhere, for the dot to act as it does on any selection.
    pub fn dot(
        &mut self,
        session: &mut Session,
        ids: &[Id],
        mode: EntryMode,
    ) -> Result<Pressed, EditError> {
        let Some((mut commands, entry, records)) = self.dotted(session, ids, mode) else {
            return Ok(Pressed::Ignored);
        };
        let Some(entry) = entry else {
            return Ok(Pressed::Refused);
        };
        let taken_back = commands.len();
        commands.extend(entry.commands);
        let changed = session.apply_after(commands, taken_back)?;
        let old = self.trail.pop();
        self.entered(session, &entry.entered);
        if let (Some(old), Some(new)) = (old, self.trail.last_mut()) {
            new.former = old.former.into_iter().chain(old.events).collect();
            new.former.retain(|id| !new.events.contains(id));
        }
        // The next dot goes back past this one to before the entry.
        self.made = Some((session.revision(), records + 1));
        Ok(Pressed::Entered(KeyedEntry {
            changed,
            entered: entry.entered,
            onset: entry.onset,
            heard: Vec::new(),
        }))
    }

    /// What [`KeyEntry::dot`] sends: the commands that take the entry back, the
    /// entry that follows them, `None` where it cannot go there, and how many
    /// undo records were taken back.
    fn dotted(
        &self,
        session: &mut Session,
        ids: &[Id],
        mode: EntryMode,
    ) -> Option<(Vec<Command>, Option<Entry>, usize)> {
        let last = &self.trail[self.standing(session)?];
        let (revision, records) = self.made?;
        if !self.reenterable || last.waits || revision != session.revision() {
            return None;
        }
        let held = session.held(ids);
        let selected: BTreeSet<Id> = held.chords.iter().chain(&held.rests).copied().collect();
        let events: BTreeSet<Id> = last.events.iter().copied().collect();
        if !held.graces.is_empty() || selected != events {
            return None;
        }

        let &first = last.events.first()?;
        let (at, _) = session.entry_position(first)?;
        let time = session.in_force(at.part, at.staff, at.measure)?.time;
        let mut length = Beats::default();
        for &id in &last.events {
            let (piece, _) = session.entry_position(id)?;
            let time = session
                .in_force(piece.part, piece.staff, piece.measure)?
                .time;
            length += session.score.event(piece)?.whole_notes(&time);
        }
        let event = session.score.event(at)?;
        // One piece says its own value, a tuplet's ratio aside; several add up
        // to what was entered, and so does a whole-bar rest.
        let written = match event.duration() {
            whole @ Duration::Written { .. } if last.events.len() == 1 => whole,
            _ => filled_value(length, &time)?,
        };
        let Duration::Written { value, dots, .. } = written else {
            return None;
        };
        let duration = Duration::dotted(value, u8::from(dots == 0));
        let again = match event {
            Event::Chord(chord) if chord.graces.is_empty() => {
                let mut again = Chord::single(Pitch::new(Step::C, 0, 4), duration);
                again.id = chord.id;
                again.notes.clone_from(&chord.notes);
                Event::Chord(again)
            }
            Event::Rest(rest) => {
                let mut again = Rest::new(duration);
                again.id = rest.id;
                again.visible = rest.visible;
                again.position = rest.position;
                Event::Rest(again)
            }
            Event::Chord(_) => return None,
        };
        let voice = session.score.parts[at.part].staves[at.staff].measures[at.measure].voices
            [at.voice]
            .number;
        let mut caret = session.caret_at(at)?;

        let commands = session.taking_back(records)?;
        let entry = session
            .planned(&commands, |back| {
                // Whatever the entry did not bring, such as the chord a click
                // added a note to, is still there.
                if events.iter().any(|&id| back.entry_position(id).is_some()) {
                    return None;
                }
                let measures = &back.score.parts[at.part].staves[at.staff].measures;
                // The entry added its bar: it goes past the end of the one
                // before, as it did then.
                if caret.measure >= measures.len() {
                    caret.measure = measures.len() - 1;
                    let time = back.in_force(at.part, at.staff, caret.measure)?.time;
                    let events = voice_of(&measures[caret.measure].voices, Some(voice))
                        .map_or(&[][..], |held| &held.events);
                    let filled = back.voice_run(events, caret.measure, &time);
                    caret.onset = match time {
                        TimeSignature::Free => filled,
                        _ => filled.max(back.room_in(caret.measure, &time)),
                    };
                }
                Some(back.entry_at(caret, Some(voice), again, mode))
            })
            .ok()??;
        Some((commands, entry, records))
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
        self.stop_waiting(session);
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
        self.forget();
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
            self.forget();
        }
    }

    fn forget(&mut self) {
        self.trail.clear();
        self.mark = 0;
    }

    /// The first event entered since entry was switched on, in the voice of the
    /// latest one, where nothing or just the latest entry is selected.
    pub(crate) fn first_played(&self, session: &Session, ids: &[Id]) -> Option<EventAt> {
        let standing = self.standing(session).filter(|&last| last >= self.mark)?;
        let latest = &self.trail[standing];
        if !ids.is_empty() {
            let held = session.held(ids);
            let selected: BTreeSet<Id> = held.chords.iter().chain(&held.rests).copied().collect();
            if !held.graces.is_empty() || selected != latest.events.iter().copied().collect() {
                return None;
            }
        }
        let voice = |at: EventAt| {
            let measure = &session.score.parts[at.part].staves[at.staff].measures[at.measure];
            (at.part, at.staff, measure.voices[at.voice].number)
        };
        let places = |entry: &Trailed| {
            entry
                .events
                .iter()
                .filter_map(|&id| session.entry_position(id))
                .map(|(at, _)| at)
                .collect::<Vec<_>>()
        };
        let wanted = voice(*places(latest).first()?);
        self.trail[self.mark..=standing]
            .iter()
            .flat_map(places)
            .find(|&at| voice(at) == wanted)
    }

    /// The lengths mode has started, so that starting it again does not go back
    /// to what [`KeyEntry::first_played`] named.
    pub(crate) fn spend_played(&mut self) {
        self.mark = self.trail.len();
    }

    /// Where the next key goes in `voice`, or `None` before [`KeyEntry::start`].
    pub fn caret(&self, session: &Session, voice: Option<u8>) -> Option<Caret> {
        // The note a waiting one leads to takes its place.
        if let Some(waiting) = self.waiting(session)
            && session.in_voice(waiting[0].0, voice)
        {
            return session.caret_at(waiting[0].0);
        }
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
        let waiting = self
            .waiting(session)
            .filter(|waiting| session.in_voice(waiting[0].0, with.voice));
        let entry = if let Some(waiting) = waiting {
            session.joined(&waiting, Struck::Key(key), with)
        } else {
            // Resolved, not the raw end of the last entry: overwriting at the
            // end of a bar that has a next one would push that bar's music.
            let Some(caret) = self.caret(session, with.voice) else {
                return Ok(Pressed::Ignored);
            };
            session.keyed_note(caret, key).and_then(|note| {
                // The pitch is a placeholder for the note that replaces it.
                let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(with.value));
                chord.notes = vec![note];
                session.entry_at(caret, with.voice, Event::Chord(chord), with.mode)
            })
        };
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
        // The rest goes in after a waiting note, not in its place.
        self.stop_waiting(session);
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

    /// Alt+G. `entering` says whether a note may wait: the one just entered,
    /// with no note after it, becomes a grace of the next one entered there.
    pub fn grace(
        &mut self,
        session: &mut Session,
        ids: &[Id],
        entering: bool,
    ) -> Result<Graced, EditError> {
        let chords: BTreeSet<Id> = session.held(ids).chords.into_iter().collect();
        let just_entered = self.standing(session).filter(|&last| {
            entering
                && !chords.is_empty()
                && self.trail[last]
                    .events
                    .iter()
                    .copied()
                    .collect::<BTreeSet<_>>()
                    == chords
        });
        let mut instead = None;
        if let Some(last) = just_entered
            && let Some(entered) = chords_of(session, &self.trail[last].events)
        {
            if self.trail[last].waits {
                self.trail[last].waits = false;
                return Ok(Graced::Dropped);
            }
            let next = entered
                .last()
                .and_then(|&(at, _)| following(&session.score, at));
            match next.and_then(|at| session.score.event(at)) {
                Some(Event::Chord(main)) => {
                    let main = main.id;
                    instead = self.taken_back(session, &entered, main);
                }
                _ => {
                    self.trail[last].waits = true;
                    self.held.clear();
                    return Ok(Graced::Waiting);
                }
            }
        }
        let took_back = instead.is_some();
        let toggled = || session.grace_toggle(ids).map(|entry| (entry, 0));
        let (entry, taken_back) = match instead.map_or_else(toggled, Ok) {
            Ok(entry) => entry,
            Err(refusal) => return Ok(Graced::Refused(refusal)),
        };
        let changed = session.apply_after(entry.commands, taken_back)?;
        self.rewritten(session, &entry.entered);
        // Undos bring back the note taken in, and then those that waited for
        // it, all entered after the one they now lead to: that one goes below.
        if took_back {
            let taken_in = self.trail.len() - 2;
            let from = self.trail[..taken_in]
                .iter()
                .rposition(|entry| !entry.waits)
                .map_or(0, |index| index + 1);
            self.trail[from..].rotate_right(1);
        }
        Ok(Graced::Entered(KeyedEntry {
            changed,
            entered: entry.entered,
            onset: entry.onset,
            heard: Vec::new(),
        }))
    }

    /// Undoes the last step, or redoes with `redo`, with `ids` selected.
    /// `None` where there is nothing to do.
    pub fn history(
        &mut self,
        session: &mut Session,
        redo: bool,
        ids: &[Id],
        entering: bool,
    ) -> Option<History> {
        let had: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|&id| session.score.locate(id).is_some())
            .collect();
        let waited = self.waiting(session).is_some();
        let changed = if redo { session.redo() } else { session.undo() }?;
        let gone: Vec<Id> = had
            .iter()
            .copied()
            .filter(|&id| session.score.locate(id).is_none())
            .collect();
        let waiting = entering && self.waiting(session).is_some();
        let lost = !had.is_empty() && gone.len() == had.len();
        // A waiting note is what the next gesture is about. A redo that makes it
        // a grace again keeps its ids, but the note that takes it is the one to
        // select.
        let select = match self.standing(session) {
            Some(last) if entering && (waited || waiting || lost) => self.trail[last]
                .events
                .iter()
                .filter_map(|&id| session.entry_position(id))
                .filter_map(|(at, _)| session.score.event(at))
                .flat_map(|event| match event {
                    Event::Chord(chord) => chord.notes.iter().map(|note| note.id).collect(),
                    Event::Rest(rest) => vec![rest.id],
                })
                .collect(),
            _ => Vec::new(),
        };
        Some(History {
            changed,
            gone,
            select,
            waiting,
        })
    }

    /// The latest entry taken back and its note made a grace of `main`, so
    /// that the rest of the music is as it was before the note went in, with
    /// how many of the commands take it back. `None` where undoing what was
    /// done last would not take the note out again.
    fn taken_back(
        &self,
        session: &mut Session,
        entered: &[(EventAt, Chord)],
        main: Id,
    ) -> Option<(Entry, usize)> {
        let (revision, records) = self.made?;
        if revision != session.revision() {
            return None;
        }
        let mut commands = session.taking_back(records)?;
        let now = places(&session.score);
        // How far octave lines displace each entered chord.
        let shifts = entered
            .iter()
            .map(|&(at, _)| session.shift_at(at))
            .collect::<Option<Vec<_>>>()?;

        let (then, notes, onset) = session
            .planned(&commands, |back| {
                let found = places(&back.score);
                let at = *found.get(&main)?;
                let Some(Event::Chord(target)) = back.score.event(at) else {
                    return None;
                };
                // A Shift-click or a turned grace, say, is undone with the
                // note still there.
                let stays = entered.iter().any(|(_, chord)| {
                    found.contains_key(&chord.id)
                        || chord.notes.iter().any(|note| found.contains_key(&note.id))
                });
                if stays {
                    return None;
                }

                // Waiting notes that the entry took as its graces are back at
                // full size, to be silenced and made graces again.
                let waited: BTreeSet<EventAt> = entered
                    .iter()
                    .flat_map(|(_, chord)| &chord.graces)
                    .flat_map(|grace| &grace.notes)
                    .filter_map(|note| {
                        let at = *found.get(&note.id)?;
                        let Some(Event::Chord(chord)) = back.score.event(at) else {
                            return None;
                        };
                        chord
                            .notes
                            .iter()
                            .any(|held| held.id == note.id)
                            .then_some(at)
                    })
                    .collect();
                let ids: Vec<Id> = waited
                    .iter()
                    .filter_map(|&at| back.score.event(at))
                    .map(Event::id)
                    .collect();
                let mut then = if ids.is_empty() {
                    Vec::new()
                } else {
                    back.rest_toggle(&ids)?
                };
                let mut mint = Mint(back.score.unminted());
                for command in &mut then {
                    if let Command::InsertEvent { event, .. } = command {
                        mint.adopt(event);
                    }
                }

                let mut chords = Vec::new();
                for &at in &waited {
                    if let Some(Event::Chord(chord)) = back.score.event(at) {
                        chords.push((chord.clone(), back.shift_at(at)?));
                    }
                }
                for (&(place, ref chord), &shift) in entered.iter().zip(&shifts) {
                    let mut chord = chord.clone();
                    // A note written over hands its graces on, and is back
                    // with them.
                    let handed = back.score.parts[place.part].staves[place.staff]
                        .measures
                        .get(place.measure)
                        .into_iter()
                        .flat_map(|measure| &measure.voices)
                        .flat_map(|voice| &voice.events)
                        .any(|event| {
                            matches!(event, Event::Chord(covered)
                                if !now.contains_key(&covered.id) && covered.graces == chord.graces)
                        });
                    if !waited.is_empty() || handed {
                        chord.graces.clear();
                    }
                    chords.push((chord, shift));
                }

                let mut silent = back.score.clone();
                silent.apply_all(then.clone()).ok()?;
                let onset = back.onset_of(at)?;
                let there = Displacement::of(&silent, at.part, at.staff).at((at.measure, onset));
                let mut run = Vec::new();
                for (chord, shift) in &chords {
                    let from = run.len();
                    run.extend(as_run([chord], target.staff_shift, &mut mint));
                    displace(&mut run[from..], there - shift);
                }
                run.extend_from_slice(&target.graces);
                restroked(&mut run);
                then.push(Command::SetGraces {
                    chord: main,
                    graces: run,
                });
                let notes = chords
                    .iter()
                    .flat_map(|(chord, _)| &chord.notes)
                    .map(|note| note.id)
                    .collect();
                Some((then, notes, onset))
            })
            .ok()??;
        let back = commands.len();
        commands.extend(then);
        let entry = Entry {
            onset,
            commands,
            entered: notes,
        };
        Some((entry, back))
    }

    /// [`Session::placing`], except that a note going in at the start or the
    /// end of a waiting one takes its place, with that one as its grace.
    pub fn placing(
        &self,
        session: &mut Session,
        page: usize,
        point: Point,
        with: With,
        rest: bool,
    ) -> Option<Entry> {
        let entry = session.placing(page, point, with.value, with.voice, with.mode, rest);
        let Some(waiting) = self
            .waiting(session)
            .filter(|waiting| !rest && session.in_voice(waiting[0].0, with.voice))
        else {
            return entry;
        };
        let spot = session.spot(page, point)?;
        let start = session.caret_at(waiting[0].0)?;
        let &(last, ref chord) = waiting.last()?;
        let time = session.in_force(last.part, last.staff, last.measure)?.time;
        let end = session.onset_of(last)? + chord.duration.whole_notes(&time);
        let there = (spot.measure, entry.as_ref()?.onset);
        let beside = (spot.part, spot.staff) == (start.part, start.staff)
            && (there == (start.measure, start.onset) || there == (last.measure, end));
        if !beside {
            return entry;
        }
        session.joined(&waiting, Struck::Click(spot.position), with)
    }

    /// The latest entry any of which still exists, as an index in the trail: the
    /// one the caret is after. An undo takes it away and a redo brings it back.
    fn standing(&self, session: &Session) -> Option<usize> {
        self.trail.iter().rposition(|entry| {
            entry
                .events
                .iter()
                .any(|&id| session.entry_position(id).is_some())
        })
    }

    /// Whether a note entered in `voice` takes a waiting note as its grace.
    pub fn grace_waits(&self, session: &Session, voice: Option<u8>) -> bool {
        self.waiting(session)
            .is_some_and(|waiting| session.in_voice(waiting[0].0, voice))
    }

    /// The chords that wait to be graces of the next note.
    fn waiting(&self, session: &Session) -> Option<Vec<(EventAt, Chord)>> {
        let last = &self.trail[self.standing(session)?];
        if !last.waits {
            return None;
        }
        chords_of(session, &last.events)
    }

    /// Ends the waiting of every note still in the score. One already taken as
    /// a grace keeps it for the undo that brings it back.
    fn stop_waiting(&mut self, session: &Session) {
        for entry in &mut self.trail {
            entry.waits = entry.waits && chords_of(session, &entry.events).is_none();
        }
    }

    /// Forgets which keys are held: mode left, sources changed.
    pub fn release_all(&mut self) {
        self.held.clear();
    }

    /// The chord a further key would join, as its tied pieces and the place it
    /// starts at: the last entry, while a key of it is held.
    fn open_chord(&self, session: &Session) -> Option<(Caret, Vec<Chord>)> {
        if self.held.is_empty() {
            return None;
        }
        // Not the latest that stands: a held key joins no chord an undo has
        // come back to.
        let pieces = chords_of(session, &self.trail.last()?.events)?;
        let start = session.caret_at(pieces.first()?.0)?;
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
        } = session.chord_addition(pieces, &note);
        let made = self
            .made
            .filter(|&(revision, _)| revision == session.revision());
        let changed = session.apply(commands)?;
        self.made = made.map(|(_, records)| (session.revision(), records + 1));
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
            .flat_map(|entry| entry.former.iter().rev().chain(entry.events.iter().rev()))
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

/// The chords `events` name, while all of them exist.
fn chords_of(session: &Session, events: &[Id]) -> Option<Vec<(EventAt, Chord)>> {
    events
        .iter()
        .map(|&id| {
            let (at, _) = session.entry_position(id)?;
            match session.score.event(at)? {
                Event::Chord(chord) => Some((at, chord.clone())),
                Event::Rest(_) => None,
            }
        })
        .collect()
}

/// Moves the notes of `graces` by `by` octaves, which keeps them in place on
/// the page where the displacement of an octave line changes by as much.
fn displace(graces: &mut [Grace], by: i8) {
    for note in graces.iter_mut().flat_map(|grace| &mut grace.notes) {
        note.placement = octaves_on(note.placement, by);
    }
}

/// What a key is written as in a bar that transposes `transpose`, under
/// `signature`: the note of the signature that sounds it, else a white key's
/// natural, else one of a black key's two names. `None` where the written note
/// is out of range.
fn keyed_pitch(transpose: Option<Transpose>, signature: &Key, key: u8) -> Option<Pitch> {
    const NATURALS: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
    // A transposition moves every pitch alike, so any one says by how much.
    let middle = Pitch::new(Step::C, 0, 4);
    let shift = Transpose::sounding_quarters(transpose, middle) - middle.quarters();
    let written = i32::from(key) - shift / 2;
    if !(0..=127).contains(&written) {
        return None;
    }
    let spelled = |alter: &dyn Fn(Step) -> i8| {
        (0..7).map(Step::from_diatonic_index).find_map(|step| {
            let quarters = alter(step);
            let from_c =
                written - NATURALS[step.diatonic_index() as usize] - i32::from(quarters / 2);
            // A key struck is a whole semitone, which a step altered by a
            // quarter tone cannot name.
            (quarters % 2 == 0 && from_c % 12 == 0)
                .then(|| Pitch::altered(step, quarters, (from_c / 12 - 1) as i8))
        })
    };

    spelled(&|step| signature.alteration_quarters(step))
        .or_else(|| spelled(&|_| 0))
        .or_else(|| {
            // The names are taken from the twelve places on the line of fifths
            // from three below the signature to eight above, which leans to
            // sharps so that a minor key has its raised leading note. The two
            // names are twelve places apart, so it is the sharp unless that is
            // past the top.
            let sharp = written % 12 * 7 % 12;
            let top = i32::from(signature.fifths().unwrap_or(0)) + 8;
            let quarters = if sharp <= top { 2 } else { -2 };
            spelled(&|_| quarters)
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
    let tied = score.parts[part].tied_to();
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

/// The printed notes that need a sign and have none, each with where it stands
/// and the sign. A hidden note and a drum take none.
pub(crate) fn lacking_signs(
    score: &mut Score,
    preferred: QuarterForm,
) -> BTreeMap<Id, (NotePlacement, Accidental)> {
    let mut lacking = BTreeMap::new();
    score.read_signs(preferred, |note, sign| {
        if let (true, None, Some(sign)) = (note.visible, note.accidental, sign) {
            lacking.insert(note.id, (note.placement, sign));
        }
    });
    lacking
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
    /// The commands that undo the last `records` edits, or `None` where one of
    /// them is not of the score.
    fn taking_back(&self, records: usize) -> Option<Vec<Command>> {
        let mut commands = Vec::new();
        for record in self.undo.iter().rev().take(records) {
            let Record::Score {
                commands: inverses, ..
            } = record
            else {
                return None;
            };
            commands.extend(inverses.iter().cloned());
        }
        Some(commands)
    }

    pub(crate) fn caret_at(&self, at: EventAt) -> Option<Caret> {
        Some(Caret {
            part: at.part,
            staff: at.staff,
            measure: at.measure,
            onset: self.onset_of(at)?,
        })
    }

    /// Whether what is entered in `voice` goes into the voice of `at`.
    fn in_voice(&self, at: EventAt, voice: Option<u8>) -> bool {
        let voices = &self.score.parts[at.part].staves[at.staff].measures[at.measure].voices;
        voice_of(voices, voice).is_some_and(|held| held.number == voices[at.voice].number)
    }

    /// How many octaves octave lines displace what stands at `at`.
    fn shift_at(&self, at: EventAt) -> Option<i8> {
        let onset = self.onset_of(at)?;
        Some(Displacement::of(&self.score, at.part, at.staff).at((at.measure, onset)))
    }

    /// The entry of a note with the `waiting` ones as its graces, at their
    /// start. Their time goes silent first, so that nothing moves. `None`
    /// where the note cannot go there.
    fn joined(
        &mut self,
        waiting: &[(EventAt, Chord)],
        struck: Struck,
        with: With,
    ) -> Option<Entry> {
        let at = waiting.first()?.0;
        let start = self.caret_at(at)?;
        let voice =
            self.score.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice].number;
        let shifts = waiting
            .iter()
            .map(|&(at, _)| self.shift_at(at))
            .collect::<Option<Vec<_>>>()?;
        let ids: Vec<Id> = waiting.iter().map(|(_, chord)| chord.id).collect();
        let mut commands = self.rest_toggle(&ids)?;
        let mut mint = Mint(self.score.unminted());
        for command in &mut commands {
            if let Command::InsertEvent { event, .. } = command {
                mint.adopt(event);
            }
        }

        let entry = self
            .planned(&commands, |silent| {
                let spot = spot_at(start);
                let note = match struck {
                    Struck::Key(key) => silent.keyed_note(start, key)?,
                    Struck::Click(position) => {
                        Note::placed(silent.placement_at(Spot { position, ..spot })?)
                    }
                };
                // `shift` is the displacement where the note comes to stand.
                let entry = |note: Note, shift: i8| {
                    // The entry names the graces along with all it puts in.
                    let mut unnamed = Mint(std::iter::repeat(Id::UNASSIGNED));
                    let mut run = Vec::new();
                    for ((_, chord), had) in waiting.iter().zip(&shifts) {
                        let from = run.len();
                        run.extend(as_run([chord], 0, &mut unnamed));
                        displace(&mut run[from..], shift - had);
                    }
                    restroked(&mut run);
                    let mut chord =
                        Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(with.value));
                    chord.notes = vec![note];
                    chord.graces = run;
                    silent.entry_at(start, Some(voice), Event::Chord(chord), with.mode)
                };
                let tried = entry(note.clone(), 0)?;
                let shift = silent.shift_of_entered(spot, &tried).unwrap_or(0);
                let mut note = note;
                if let Struck::Click(_) = struck {
                    let clicked = Displacement::of(&silent.score, at.part, at.staff)
                        .at((start.measure, start.onset));
                    note.placement = octaves_on(note.placement, shift - clicked);
                }
                entry(note, shift)
            })
            .ok()??;
        commands.extend(entry.commands);
        Some(Entry { commands, ..entry })
    }

    /// The note a key enters at the caret, or `None` where it has none: no drum
    /// on a percussion staff, or outside the range a pitch is written in.
    pub(crate) fn keyed_note(&self, caret: Caret, key: u8) -> Option<Note> {
        let clef = self.clef_at(caret.part, caret.staff, caret.measure, caret.onset)?;
        let part = &self.score.parts[caret.part];
        if clef.shape == ClefShape::Percussion {
            return keyed_drum(part, key);
        }
        let force = self.in_force(caret.part, caret.staff, caret.measure)?;
        let transpose = force
            .switch
            .map_or(part.transpose, |switch| switch.transpose);
        keyed_pitch(transpose, &force.key, key).map(Note::new)
    }

    /// Adds `note` to every piece of a chord, tying the new notes as the
    /// pieces are.
    pub(crate) fn chord_addition(&self, pieces: &[Chord], note: &Note) -> ChordAddition {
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
        // An edit since the keys went down may have put something between two
        // pieces. Those a change of instrument parts are tied here too: the tie
        // tells what note the later one is to sound, and is then taken off.
        let places = places(&self.score);
        let at = |chord: &Chord| places.get(&chord.id).copied();
        commands.extend(pieces.windows(2).zip(added.windows(2)).filter_map(|pair| {
            let ([one, next], &[from, to]) = pair else {
                return None;
            };
            let follows = at(one).and_then(|one| following(&self.score, one)) == at(next);
            follows.then(|| Command::AddSpanner {
                spanner: Spanner {
                    id: mint.id(),
                    ..Spanner::new(SpannerKind::Tie, from, to)
                },
            })
        }));
        ChordAddition {
            commands,
            entered,
            added,
        }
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

    /// How long a voice entered in the bar `measure` may run: the metre's
    /// length, or less where the bar's music ends short of it, as in a pickup.
    pub(crate) fn room_in(&self, measure: usize, time: &TimeSignature) -> Beats {
        match time {
            TimeSignature::Free => time.measure_length(),
            _ => self.bar_end(measure).min(time.measure_length()),
        }
    }

    /// How long `events`, a voice of the bar `measure`, run. A whole-bar rest
    /// is as long as the bar, which may be less than the metre.
    pub(crate) fn voice_run(
        &self,
        events: &[Event],
        measure: usize,
        time: &TimeSignature,
    ) -> Beats {
        match events {
            [Event::Rest(rest)] if rest.duration == Duration::Measure => {
                self.room_in(measure, time)
            }
            _ => events.iter().map(|event| event.whole_notes(time)).sum(),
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
