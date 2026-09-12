//! A document being edited.
//!
//! The engine is not a function from score to pages. It holds a document
//! somebody is working on: the score, the settings it is engraved with, the
//! pages it currently engraves to, and what it would take to undo the last
//! thing that happened to it.
//!
//! # One copy of the truth
//!
//! The front end holds no score state at all. It sends commands and asks for
//! pages, and every question about the music is a call rather than a read of a
//! copy it keeps for itself. A second copy would have to be kept true through
//! every edit and every undo, and undo is exactly where that goes wrong
//! quietly.
//!
//! # What crosses, and when
//!
//! Every edit re-engraves the whole score. Incremental engraving is a large
//! piece of work with a large correctness surface, and a whole score of a few
//! hundred measures engraves inside a frame. What crosses back is not the
//! pages: it is which page numbers now differ, so that the front end redraws
//! those and leaves the rest alone.

use otofu_document::Document;
use otofu_drawlist::{DrawList, Page, PageSize, Point, Rect};
use otofu_engrave::hit::{self, Target};
use otofu_engrave::metrics::Metrics;
use otofu_engrave::place::{self, Spot};
use otofu_engrave::staffpos;
use otofu_engrave::{EngraveOptions, Layout, PageStyle, engrave, to_drawlist};
use otofu_font::{SmuflFont, TextMetrics};
use otofu_model::{
    Accidental, Beats, Blank, Clef, ClefShape, Command, Duration, EditError, Event, EventAt, Id,
    Instrument, Key, Located, Note, NotePlacement, NoteValue, NoteheadShape, Pitch, Score,
    StemDirection, Step, TimeSignature, VoiceRef,
};
use serde::{Deserialize, Serialize};

/// What an edit did to the pages.
///
/// A page is named when its geometry differs, which is not the same as the
/// edit having happened there: a note added early on pushes everything after it
/// along. Where the edit changed how many pages there are, every page from the
/// first difference onwards is named, since page three is no longer the page
/// that was page three.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Changed {
    /// How many pages the score now has, so that a caller can make or drop
    /// whatever it draws them into.
    pub pages: usize,
    /// Which pages to draw again, in order.
    pub redraw: Vec<usize>,
    /// What the edit brought into being, for a caller that wants to select
    /// what it just entered.
    ///
    /// The ids are minted as the commands are applied, so nothing the caller
    /// sent names them. Each inserted event is named, followed by the notes it
    /// holds; nothing is named for an edit that inserted nothing, which
    /// includes undoing an insertion.
    pub added: Vec<Id>,
}

/// What a new document is made of, as the interface asks for one.
///
/// Deliberately not [`Blank`] itself. A person starting a document says what
/// they are writing for and how the paper is turned, and neither is a list of
/// clefs or an [`EngraveOptions`]; this is the shape of the question, and
/// [`NewDocument::document`] is the answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewDocument {
    pub instrument: Instrument,
    /// The key signature, as the number of sharps or a negative number of
    /// flats.
    pub fifths: i8,
    /// The time signature, as it is printed: four over four is `[4, 4]`.
    pub time: (u8, u8),
    pub measures: u32,
    pub page: PageSize,
}

impl Default for NewDocument {
    fn default() -> Self {
        Self {
            instrument: Instrument::default(),
            fifths: 0,
            time: (4, 4),
            measures: 8,
            page: PageSize::A4,
        }
    }
}

impl NewDocument {
    /// The document these settings describe, ready to open or to save.
    pub fn document(&self) -> Document {
        let score = Score::blank(&Blank {
            key: Key::Fifths(self.fifths),
            time: TimeSignature::new(self.time.0.max(1), self.time.1.max(1)),
            measures: self.measures,
            ..Blank::of(self.instrument)
        });
        let defaults = EngraveOptions::default();
        Document::new(
            score,
            EngraveOptions {
                page: PageStyle {
                    size: self.page,
                    ..defaults.page
                },
                ..defaults
            },
        )
    }
}

/// What an [`Id`] turned out to be.
///
/// [`Located`] answers where a thing sits and deliberately carries nothing of
/// what it holds, because an edit only needs to find it. A panel showing a
/// selected note needs the note. This is that answer, and it grows a variant
/// at a time as the interface asks for one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reading {
    /// A note of a chord, or one of its graces: an id naming a note answers
    /// the note rather than the chord around it.
    Note {
        /// The chord it is one of, which is what a stem or a duration is set
        /// on. Nothing for a grace note, which hangs off a chord rather than
        /// being one of it: the group is what carries its value, and that is
        /// `grace`.
        chord: Option<Id>,
        /// The group of ornaments it is one of, or nothing for an ordinary
        /// note. Exactly one of this and `chord` is answered.
        grace: Option<Id>,
        placement: NotePlacement,
        /// What is printed beside it, which is independent of the pitch's own
        /// alteration: a note can sound sharp with nothing written.
        accidental: Option<Accidental>,
        head: NoteheadShape,
    },
    /// The chord itself, which is what a click on a stem or a beam names.
    Chord {
        duration: Duration,
        stem: StemDirection,
    },
    /// A group of ornaments, which a reader sees as one thing: one stem, one
    /// flag, one value however many notes are crushed in.
    Grace {
        value: NoteValue,
        /// The stroke through the stem of an acciaccatura.
        slash: bool,
    },
}

/// Where a new event goes, in the terms [`Command::InsertEvent`] takes.
///
/// A voice is a bare sequence of events and the model keeps no onsets, so the
/// only moments a new event can start at are the boundaries between the ones
/// already there. The duration being entered decides what goes in and never
/// where: putting a note on the fourth beat of an empty bar means filling the
/// first three with rests, which is a different piece of work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Insertion {
    pub voice: VoiceRef,
    /// The event the new one follows, or nothing where it goes at the front of
    /// the voice.
    pub after: Option<Id>,
    /// The moment it will start at, which is the boundary nearest the point
    /// rather than the moment the point named.
    pub onset: Beats,
}

/// A score, its settings, and everything derived from them.
pub struct Session {
    score: Score,
    options: EngraveOptions,
    font: SmuflFont,
    text: Box<dyn TextMetrics>,
    layout: Layout,
    drawing: DrawList,
    /// What would undo each batch already applied, latest last.
    undo: Vec<Vec<Command>>,
    /// What would put back each batch already undone, latest last.
    redo: Vec<Vec<Command>>,
}

impl Session {
    /// Opens a document for editing, engraving it once.
    pub fn open(document: Document, font: SmuflFont, text: Box<dyn TextMetrics>) -> Self {
        let mut session = Self {
            score: document.score,
            options: document.options,
            font,
            text,
            layout: Layout::default(),
            drawing: DrawList::new(),
            undo: Vec::new(),
            redo: Vec::new(),
        };
        session.layout = session.engrave();
        session.drawing = to_drawlist(&session.layout, &session.font);
        session
    }

    /// The document as it would be saved.
    pub fn document(&self) -> Document {
        Document::new(self.score.clone(), self.options.clone())
    }

    /// The score, for reading. Editing goes through [`Session::apply`], so that
    /// nothing changes without the pages being brought up to date with it.
    pub fn score(&self) -> &Score {
        &self.score
    }

    pub fn options(&self) -> &EngraveOptions {
        &self.options
    }

    pub fn page_count(&self) -> usize {
        self.layout.pages.len()
    }

    /// The drawing operations for one page.
    ///
    /// One page at a time on request: a fifteen-page score does not serialise
    /// fifteen pages to draw the one being looked at. The fonts the items refer
    /// to are registered across the whole document, so [`Session::fonts`] is
    /// asked for once rather than page by page.
    pub fn draw(&self, page: usize) -> Option<&Page> {
        self.drawing.pages.get(page)
    }

    /// The fonts every page's items refer to by index.
    pub fn fonts(&self) -> &[otofu_drawlist::FontSpec] {
        &self.drawing.fonts
    }

    /// The engraved geometry, which is what a caller wanting more than a
    /// drawing reads: where a staff sits, where a measure begins.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// What in the score a point on a page lands on.
    ///
    /// `slack` widens every box by that much on all four sides, in staff
    /// spaces. It belongs to the caller because how far a click may miss by
    /// depends on the zoom the page is shown at: a stem is an eighth of a staff
    /// space wide and no mouse reaches one unaided.
    pub fn hit(&self, page: usize, point: Point, slack: f32) -> Option<Target> {
        let page = self.layout.pages.get(page)?;
        let metrics = Metrics::new(&self.font, self.text.as_ref());
        let mut targets = hit::targets(page, &metrics);
        for target in &mut targets {
            target.rect.left -= slack;
            target.rect.top -= slack;
            target.rect.right += slack;
            target.rect.bottom += slack;
        }
        hit::at(&targets, point).copied()
    }

    /// Everything on a page drawn wholly inside a box, which is what a marquee
    /// selects.
    ///
    /// Contained rather than touched. A staff line, a beam and a slur run the
    /// width of a system, so a box that merely meets what it crosses would
    /// gather the staff whatever was dragged over. No slack either: a box is
    /// dragged out and seen while it is dragged, so what it covers is not
    /// something the user can miss by.
    pub fn within(&self, page: usize, box_: Rect) -> Vec<Target> {
        let Some(page) = self.layout.pages.get(page) else {
            return Vec::new();
        };
        let metrics = Metrics::new(&self.font, self.text.as_ref());
        hit::targets(page, &metrics)
            .into_iter()
            .filter(|target| {
                target.rect.left >= box_.left
                    && target.rect.right <= box_.right
                    && target.rect.top >= box_.top
                    && target.rect.bottom <= box_.bottom
            })
            .collect()
    }

    /// Where in the music a point on a page falls, with nothing drawn there.
    ///
    /// The other half of a click: [`Session::hit`] answers what was landed on,
    /// which needs something to be there, and this answers where the point is,
    /// which is what putting a note somewhere needs.
    pub fn spot(&self, page: usize, point: Point) -> Option<Spot> {
        place::spot(self.layout.pages.get(page)?, point)
    }

    /// What a note put at a spot is written as, under the clef and the key in
    /// force there.
    ///
    /// A pitched staff spells the written pitch, which is what was clicked on
    /// and what the model stores. A transposing part sounds something else.
    ///
    /// Both are facts about the score rather than about the page: a clef set
    /// three measures earlier is still the clef, and a note written on the F
    /// line in G major sounds F sharp with nothing printed beside it. Answers
    /// `None` where the spot names no staff of this score.
    ///
    /// A percussion staff has no pitch to spell, so the answer is the position
    /// itself, written the way an unpitched note is written: a step and an
    /// octave read against a treble clef.
    pub fn placement_at(&self, spot: Spot) -> Option<NotePlacement> {
        let force = self.in_force(spot.part, spot.staff, spot.measure)?;
        if force.clef.shape == ClefShape::Percussion {
            let diatonic = spot.position + Clef::TREBLE.bottom_line_position();
            return Some(NotePlacement::Unpitched {
                display: Some((
                    Step::from_diatonic_index(diatonic),
                    diatonic.div_euclid(7) as i8,
                )),
            });
        }
        Some(NotePlacement::Pitched(spell(
            spot.position + force.clef.bottom_line_position(),
            &force.key,
        )))
    }

    /// Where an id sits in the score, for a caller holding one from a click.
    pub fn locate(&self, id: Id) -> Option<Located> {
        self.score.locate(id)
    }

    /// What an id turned out to be, for a caller showing it or editing from it.
    ///
    /// The companion to [`Session::locate`], which answers where a thing sits
    /// and not what it is. Answers `None` for a kind nothing reads yet, since
    /// the variants are added as the interface asks for them.
    pub fn read(&self, id: Id) -> Option<Reading> {
        match self.score.locate(id)? {
            Located::Note { event, .. } => {
                let note = self.score.note(id)?;
                let Event::Chord(chord) = self.score.event(event)? else {
                    return None;
                };
                Some(Reading::Note {
                    chord: Some(chord.id),
                    grace: None,
                    placement: note.placement,
                    accidental: note.accidental,
                    head: note.head,
                })
            }
            Located::GraceNote { event, grace, .. } => {
                let note = self.score.note(id)?;
                let Event::Chord(chord) = self.score.event(event)? else {
                    return None;
                };
                Some(Reading::Note {
                    chord: None,
                    grace: Some(chord.graces.get(grace)?.id),
                    placement: note.placement,
                    accidental: note.accidental,
                    head: note.head,
                })
            }
            Located::Grace { event, grace } => {
                let Event::Chord(chord) = self.score.event(event)? else {
                    return None;
                };
                let held = chord.graces.get(grace)?;
                Some(Reading::Grace {
                    value: held.value,
                    slash: held.slash,
                })
            }
            Located::Chord(at) => {
                let Event::Chord(chord) = self.score.event(at)? else {
                    return None;
                };
                Some(Reading::Chord {
                    duration: chord.duration,
                    stem: chord.stem,
                })
            }
            _ => None,
        }
    }

    /// Where a note lands when it is moved `steps` lines and spaces, upwards
    /// for a positive number.
    ///
    /// The answer goes straight back in a [`Command::SetPlacement`]. It is the
    /// engine's to work out rather than the caller's because spelling the new
    /// position needs the key in force there, which is a fact about the score
    /// several measures back.
    ///
    /// The clef does not come into it. A staff position is a diatonic step
    /// counted from a line the clef decides, so moving by a number of steps
    /// moves the same distance whatever that line is.
    pub fn stepped(&self, note: Id, steps: i32) -> Option<NotePlacement> {
        let (note, at) = self.note_at(note)?;
        let diatonic = staffpos::diatonic(note) + steps;
        match note.placement {
            NotePlacement::Pitched(_) => {
                let key = self.in_force(at.part, at.staff, at.measure)?.key;
                Some(NotePlacement::Pitched(spell(diatonic, &key)))
            }
            // An unpitched note is written as a step and an octave read
            // against a treble clef, and that is what moving it changes.
            NotePlacement::Unpitched { .. } => Some(NotePlacement::Unpitched {
                display: Some((
                    Step::from_diatonic_index(diatonic),
                    diatonic.div_euclid(7) as i8,
                )),
            }),
        }
    }

    /// A note and the event it belongs to, which is what says where to read
    /// the clef and the key from.
    fn note_at(&self, id: Id) -> Option<(&Note, EventAt)> {
        let at = match self.score.locate(id)? {
            Located::Note { event, .. } | Located::GraceNote { event, .. } => event,
            _ => return None,
        };
        Some((self.score.note(id)?, at))
    }

    /// Where a new event goes to start at a spot, in the terms
    /// [`Command::InsertEvent`] takes.
    ///
    /// The point names a moment and the voice has boundaries; this answers the
    /// boundary nearest the moment, and which event that is after. What goes in
    /// is the caller's, and how long it is does not change where it lands.
    ///
    /// `voice` names which voice of the measure to put it in. A voice the
    /// measure does not have yet is answered as an empty one, since inserting
    /// creates it.
    pub fn insertion(&self, spot: Spot, voice: Option<u8>) -> Option<Insertion> {
        let measure = self
            .score
            .parts
            .get(spot.part)?
            .staves
            .get(spot.staff)?
            .measures
            .get(spot.measure)?;
        let time = self.in_force(spot.part, spot.staff, spot.measure)?.time;

        // Without a voice asked for, the measure's first: one whose only voice
        // is numbered two is that voice rather than a new first one, and one
        // with no voices at all is voice one, which is the bar a new score is
        // made of.
        let found = match voice {
            Some(number) => measure.voices.iter().find(|voice| voice.number == number),
            None => measure.voices.first(),
        };
        let number = found.map_or(voice.unwrap_or(1), |voice| voice.number);

        // Where the point fell, as a length. `across` is a fraction of the
        // gap's width and not of its duration, so this is an estimate: it
        // decides which boundary is nearest and answers nothing else.
        let before = as_length(spot.before);
        let wanted = before + spot.across as f64 * (as_length(spot.after) - before);

        let mut boundary = Beats::default();
        // A tie goes to the earlier boundary, since the comparison is strict.
        let mut nearest = (wanted.abs(), None, boundary);
        for event in found.map_or(&[][..], |voice| &voice.events) {
            boundary += event.whole_notes(&time);
            let gap = (as_length(boundary) - wanted).abs();
            if gap < nearest.0 {
                nearest = (gap, Some(event.id()), boundary);
            }
        }

        Some(Insertion {
            voice: VoiceRef {
                measure: measure.id,
                number,
            },
            after: nearest.1,
            onset: nearest.2,
        })
    }

    /// What a measure is read under, which is whatever was last written at or
    /// before it.
    fn in_force(&self, part: usize, staff: usize, measure: usize) -> Option<InForce> {
        let staff = self.score.parts.get(part)?.staves.get(staff)?;
        let mut force = InForce {
            clef: Clef::TREBLE,
            key: Key::C_MAJOR,
            time: TimeSignature::new(4, 4),
        };
        for written in staff.measures.iter().take(measure + 1) {
            if let Some(written) = written.attributes.clef {
                force.clef = written;
            }
            if let Some(written) = &written.attributes.key {
                force.key = written.clone();
            }
            if let Some(written) = &written.attributes.time {
                force.time = written.clone();
            }
        }
        Some(force)
    }

    /// Applies a batch of commands as one gesture, and says what to redraw.
    ///
    /// A refused batch changes nothing: [`Score::apply_all`] rolls back what it
    /// had already done, so there is nothing to re-engrave and nothing to put
    /// on the undo stack.
    pub fn apply(&mut self, commands: Vec<Command>) -> Result<Changed, EditError> {
        let inverses = self.score.apply_all(commands)?;
        let added = self.brought_about(&inverses);
        self.undo.push(inverses);
        // A new edit is a new branch: what was undone is no longer reachable.
        self.redo.clear();
        Ok(Changed {
            added,
            ..self.reengrave()
        })
    }

    /// Undoes the last batch, or answers `None` where there is nothing to undo.
    pub fn undo(&mut self) -> Option<Changed> {
        let inverses = self.undo.pop()?;
        // What goes on the redo stack is what applying the inverses just
        // produced, not the commands that were originally applied. Only an
        // inverse that came back from a successful apply is known to fit the
        // score as it now stands.
        let redo = self.score.apply_all(inverses).ok()?;
        let added = self.brought_about(&redo);
        self.redo.push(redo);
        Some(Changed {
            added,
            ..self.reengrave()
        })
    }

    /// Redoes the last undone batch.
    pub fn redo(&mut self) -> Option<Changed> {
        let commands = self.redo.pop()?;
        let inverses = self.score.apply_all(commands).ok()?;
        let added = self.brought_about(&inverses);
        self.undo.push(inverses);
        Some(Changed {
            added,
            ..self.reengrave()
        })
    }

    /// The ids an applied batch minted, read off the inverses it answered
    /// with.
    ///
    /// An insertion inverts to the removal that undoes it, and a removal names
    /// what it removes, so the inverses are where the new ids surface. An
    /// inserted event is followed by the notes it holds, since entering a
    /// chord is one command and what a caller selects afterwards is the notes.
    fn brought_about(&self, inverses: &[Command]) -> Vec<Id> {
        let mut added = Vec::new();
        for inverse in inverses {
            match inverse {
                Command::RemoveEvent { id } => {
                    added.push(*id);
                    if let Some(Located::Chord(at)) = self.score.locate(*id)
                        && let Some(Event::Chord(chord)) = self.score.event(at)
                    {
                        added.extend(
                            chord
                                .graces
                                .iter()
                                .flat_map(|grace| &grace.notes)
                                .map(|note| note.id),
                        );
                        added.extend(chord.notes.iter().map(|note| note.id));
                    }
                }
                Command::RemoveNote { id } | Command::RemoveSpanner { id } => added.push(*id),
                _ => {}
            }
        }
        added
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Engraves the score again at new settings.
    ///
    /// Not an edit: the music is untouched, so this takes no place on the undo
    /// stack. A page size or a staff size changes nearly every page, which the
    /// answer will say.
    pub fn set_options(&mut self, options: EngraveOptions) -> Changed {
        self.options = options;
        self.reengrave()
    }

    /// Engraves again and says which pages came out different.
    fn reengrave(&mut self) -> Changed {
        let before = std::mem::take(&mut self.layout);
        self.layout = self.engrave();
        self.drawing = to_drawlist(&self.layout, &self.font);
        Changed {
            pages: self.layout.pages.len(),
            redraw: (0..self.layout.pages.len().max(before.pages.len()))
                .filter(|page| before.pages.get(*page) != self.layout.pages.get(*page))
                .filter(|page| *page < self.layout.pages.len())
                .collect(),
            // Re-engraving mints nothing; the caller that applied a batch
            // fills this in from what the batch answered with.
            added: Vec::new(),
        }
    }

    fn engrave(&self) -> Layout {
        engrave(&self.score, &self.font, self.text.as_ref(), &self.options)
    }
}

/// The pitch a place on the diatonic ladder spells under a key.
///
/// What is sounded, not what is printed: a note on the F line in G major
/// sounds F sharp with no accidental beside it.
fn spell(diatonic: i32, key: &Key) -> Pitch {
    let step = Step::from_diatonic_index(diatonic);
    Pitch::new(step, key.alteration(step), diatonic.div_euclid(7) as i8)
}

/// The clef, key and metre a measure is read under, gathered in one walk
/// because every caller wanting one has to make the same one.
struct InForce {
    clef: Clef,
    key: Key,
    time: TimeSignature,
}

/// A length as a number, for comparing one against another.
///
/// Onsets themselves stay exact; this is only ever used to decide which of two
/// boundaries a point is nearer.
fn as_length(beats: Beats) -> f64 {
    *beats.numer() as f64 / *beats.denom() as f64
}
