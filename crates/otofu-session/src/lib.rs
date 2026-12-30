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

use otofu_document::{Document, Sound, kept_layouts, kept_sounds, part_options};
use otofu_drawlist::{DrawList, Page, PageSize, Point, Rect};
use otofu_engrave::beam;
use otofu_engrave::hit::{self, Target};
use otofu_engrave::layout::{Attached, MarkKind, MarkRole, Source};
use otofu_engrave::metrics::Metrics;
use otofu_engrave::place::{self, Spot};
use otofu_engrave::staffpos;
use otofu_engrave::{EngraveOptions, Layout, PageStyle, RestStyle, engrave, to_drawlist};
use otofu_font::{SmuflFont, TextMetrics};
use otofu_model::{
    Accidental, Arpeggio, Articulation, BarStyle, BeamAction, Beats, Blank, BreathShape,
    CaesuraShape, Chord, Clef, ClefShape, Command, Direction, DirectionKind, Duration, EditError,
    Event, EventAt, Fermata, Fingering, Grace, Id, Instrument, InstrumentSwitch, Key, Located,
    Measure, MeasureAttributes, NameLanguage, Note, NotePlacement, NoteValue, NoteheadShape,
    Ornament, OrnamentKind, Part, PartLabel, Pitch, QuarterForm, Rest, RollDirection, Score,
    ScoreInfo, SlideLength, SpannerKind, StemDirection, Step, TREMOLO_PAIR_RATIO, TimeSignature,
    TimeSymbol, Tremolo, TupletRatio, VoiceRef, read_bar_through,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::mem::discriminant;

mod bars;
mod beaming;
mod brackets;
mod breaks;
mod change;
mod clip;
mod crossing;
mod curves;
mod grace;
mod hairpins;
mod hidden;
mod insert;
mod keys;
mod lengths;
mod lines;
mod marks;
pub mod parts;
mod preview;
mod rebar;
mod rewrite;
mod switches;
mod tuplet;
mod typing;

pub use bars::{BarEdit, BarRefusal};
pub use beaming::{BeamMarks, keep_beams};
use breaks::Tried;
pub use breaks::{BreakKind, BreakSign};
pub use change::{BarChange, BarMarks, StaffBracket, read_ending_numbers};
use change::{bar_staves, needed};
use curves::places;
pub use grace::GraceRefusal;
pub use keys::{Caret, CaretLine, Graced, History, KeyEntry, KeyEvent, KeyedEntry, Pressed, With};
use keys::{lacking_signs, notes_of, sign_context, voice_of};
pub use lengths::{LengthKey, LengthRefusal, LengthStep, Lengths, Moved};
use lines::Displacement;
pub use lines::{GripEnd, LineGrip, LineKind, LineMove, LineStop};
pub use marks::{
    MarkChange, PlaceMarks, RehearsalStyle, RepeatSign, StaffText, TempoText, TextKind,
};
pub use preview::Aim;
// What a caller that addresses bars sets before it opens a session.
pub use otofu_engrave::{HideEmptyStaves, Parts};
pub use parts::{PartEdit, PartRefusal, PartRow, PartsDone, SwitchRow, follow_parts};
pub use rewrite::Rewritten;
pub use typing::{
    Leave, TypeLine, TypePlace, TypeRefusal, TypeSpot, Typed, chord_name_paste, lyric_paste,
};

/// A drawn bar of a [`BarRange`], and the score's measures it stands for:
/// several for a gathered rest.
struct Covered<'a> {
    page: usize,
    staff: &'a otofu_engrave::layout::StaffLayout,
    measure: &'a otofu_engrave::layout::MeasureLayout,
    span: std::ops::Range<usize>,
}

/// Where a moment of the score stands on the pages shown: the line a playhead
/// is drawn as. `system` is the box of the system it is in, which is what
/// scrolling to it reveals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Playhead {
    pub page: usize,
    pub x: f32,
    /// The first staff's top line and the last staff's bottom line.
    pub top: f32,
    pub bottom: f32,
    pub system: Rect,
}

/// Lines every staff is drawn with.
const STAFF_LINES: usize = 5;

/// How many steps from the middle line a rest can be moved, which keeps it from
/// being sent off the page.
const REST_REACH: i32 = 14;

/// One measure of one staff as drawn on a page: what a hover or a click on a
/// staff line names. Indices are the score's; `number` is the printed one.
/// The box runs from the measure's left to its right edge and from the top
/// staff line to the bottom one, in staff spaces; `line` is the staff-line
/// thickness, for drawing the bar's own segment of the lines over them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Bar {
    pub part: usize,
    pub staff: usize,
    pub measure: usize,
    pub number: u32,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub line: f32,
}

/// Why a change of rhythm was not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RhythmRefusal {
    /// The measure has no room for it.
    NoRoom,
    /// The tuplet has no room for it, or it is a two-note tremolo.
    NoRoomInTuplet,
    /// What is selected cannot be one tuplet.
    NotATuplet,
}

/// One measure of one staff, by the score's indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarAt {
    pub part: usize,
    pub staff: usize,
    pub measure: usize,
}

impl From<Bar> for BarAt {
    fn from(bar: Bar) -> Self {
        Self {
            part: bar.part,
            staff: bar.staff,
            measure: bar.measure,
        }
    }
}

/// A block of bars: every measure between two bars' on every staff between
/// theirs, whichever of the two comes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarRange {
    /// The bar the selection began at, which stays put when it is extended.
    pub from: BarAt,
    pub to: BarAt,
    /// Every staff shown rather than those between the two bars'. Kept apart
    /// from the bars, so that extending the range keeps every staff in it.
    pub stack: bool,
}

impl BarRange {
    pub fn one(bar: BarAt) -> Self {
        Self {
            from: bar,
            to: bar,
            stack: false,
        }
    }
}

/// The measures a [`BarRange`] covers, a gathered rest counting as every bar
/// it stands for, and the staves it takes as (part, staff): those between its
/// corners in the view shown, or all of them for a stacked range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarsTaken {
    pub measures: std::ops::Range<usize>,
    pub staves: Vec<(usize, usize)>,
}

/// What a [`BarRange`] holds in the score as it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HeldBars {
    /// The printed numbers of its first and last measures.
    pub first: u32,
    pub last: u32,
    /// Every note, grace note and rest in it, staff by staff, for the gestures
    /// that take a selection's ids.
    pub ids: Vec<Id>,
    /// The staves of the range's `from` and `to`, by which
    /// [`Session::range_on`] finds it again when parts have moved.
    pub staves: (Id, Id),
}

/// What an edit did to the pages.
///
/// A page is named when its geometry differs, or what [`Session::draw`] shows
/// of the hidden notes on it, which is not the same as the edit having happened
/// there: a note added early on pushes everything after it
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
    /// Whether the list of parts is another one, so that what a front end holds
    /// by a part's place, or has open on one, is to be looked at again.
    pub parts: bool,
}

/// What a new document is made of, as the interface asks for one.
///
/// Deliberately not [`Blank`] itself. A person starting a document says what
/// they are writing for and how the paper is turned, and neither is a list of
/// clefs or an [`EngraveOptions`]; this is the shape of the question, and
/// [`NewDocument::document`] is the answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewDocument {
    /// The parts, from the top. None at all is a piano.
    pub instruments: Vec<Instrument>,
    /// The language of the names put into the score.
    pub names: NameLanguage,
    /// The key signature as it sounds, as the number of sharps or a negative
    /// number of flats.
    pub fifths: i8,
    /// The time signature, as it is printed: four over four is `[4, 4]`.
    pub time: (u8, u8),
    /// The sign printed in place of the numbers. Only the one that stands for
    /// `time` is taken.
    #[serde(default)]
    pub symbol: TimeSymbol,
    pub measures: u32,
    pub page: PageSize,
}

impl Default for NewDocument {
    fn default() -> Self {
        Self {
            instruments: vec![Instrument::default()],
            names: NameLanguage::English,
            fifths: 0,
            time: (4, 4),
            symbol: TimeSymbol::Numeric,
            measures: 8,
            page: PageSize::A4,
        }
    }
}

impl NewDocument {
    /// The document these settings describe, ready to open or to save.
    pub fn document(&self) -> Document {
        // The parts are put in under a plain staff, from which each reads the
        // key and the bar lines as its own, also where the first is a drum or
        // transposes. That staff then goes.
        let (beats, unit) = (self.time.0.max(1), self.time.1.max(1));
        let symbol = TimeSymbol::standing_for(beats, unit)
            .filter(|&sign| sign == self.symbol)
            .unwrap_or_default();
        let mut score = Score::blank(&Blank {
            clefs: vec![Clef::TREBLE],
            key: Key::Fifths(self.fifths),
            time: TimeSignature::new(beats, unit).with_symbol(symbol),
            measures: self.measures,
        });
        let piano = [Instrument::Piano];
        let instruments = match self.instruments.is_empty() {
            true => &piano[..],
            false => &self.instruments[..],
        };
        for (number, &instrument) in (1..).zip(instruments) {
            let mut part = parts::NewPart::of(instrument, self.names);
            part.source_id = format!("P{number}");
            parts::put_in(&mut score, number, part, &HashSet::new());
        }
        parts::take_out(&mut score, 0).expect("a part was put in under it");
        // Names, numbers and brackets as they come to a score of one part that
        // gets the others.
        let mut first = score.clone();
        first.parts.truncate(1);
        first.groups.clear();
        parts::rules::dressed(&mut score, &parts::rules::follows(&first), self.names);

        let defaults = EngraveOptions::default();
        Document::new(
            score,
            EngraveOptions {
                page: PageStyle {
                    size: self.page,
                    ..defaults.page
                },
                // Every bar of a new score rests, so consolidating would show
                // one long bar with a count over it and no measures to put a
                // note into. A score being written is read bar by bar; it can
                // be turned back on when there is music to extract parts from.
                rests: RestStyle {
                    consolidate: false,
                    ..defaults.rests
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

/// Which way [`Session::adjacent`] moves from one entry to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Toward {
    /// The next event in the same voice, carrying on into the next measure
    /// where this one runs out.
    Next,
    /// The previous event in the same voice, carrying on into the previous
    /// measure where this one runs out.
    Previous,
    /// The first event of the next measure, on the same staff and voice.
    NextMeasure,
    /// The first event of the previous measure, on the same staff and voice.
    PreviousMeasure,
    /// The next note up: within a chord first, then onto the staff above.
    Up,
    /// The next note down: within a chord first, then onto the staff below.
    Down,
}

/// How an entered event treats what already stands where it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryMode {
    /// Later events of the voice move later by the entered length; rests absorb it.
    Insert,
    /// The entered event replaces what it covers; the bar keeps its length.
    Overwrite,
}

/// What putting an event in at a spot takes.
///
/// One batch, so one undo takes the whole gesture back: a note entered into
/// silence replaces the rests that were there with the rests either side of
/// it, which is several commands and one thing the user did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Where the event ends up, in whole notes from the start of its measure.
    pub onset: Beats,
    /// What to send to [`Session::apply`], unread.
    pub commands: Vec<Command>,
    /// What to select once the batch is applied: every note of every tied
    /// piece of the entered event, piece by piece (a rest's own id for each
    /// piece of an entered rest).
    ///
    /// Named before the batch runs, since the batch carries these ids already.
    /// `Changed::added` is no substitute: it also names every event the batch
    /// re-inserted.
    pub entered: Vec<Id>,
}

/// What a selection resolves to, as the gestures below read it.
///
/// A selection holds ids as clicks and sweeps gathered them: a note answers
/// for its chord, and two notes of one chord are one stem and one duration, not
/// two commands that undo separately. Every list is in the order the ids were
/// given, each id once.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Held {
    /// The notes held, grace notes included.
    pub notes: Vec<Id>,
    /// The chords the held notes belong to, and any chord held itself.
    pub chords: Vec<Id>,
    /// The groups of ornaments the held grace notes belong to, and any group
    /// held itself. A group is kept apart from the chords because its value is
    /// set by a different command: a grace takes no dots and joins no tuplet.
    pub graces: Vec<Id>,
    /// The rests held. A rest has no reading of its own, so these are found in
    /// the score rather than from what a click named it.
    pub rests: Vec<Id>,
    /// The ties and slurs held.
    pub curves: Vec<Id>,
    /// The octave lines, trill lines and glissandi held.
    pub lines: Vec<Id>,
}

/// What the page menu ticks for a selection.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Marked {
    /// Some chord is held and every held chord has a breath mark.
    pub breath: bool,
    /// The marks every held chord has.
    pub articulations: Vec<Articulation>,
    /// Some chord or rest is held and every one has a fermata.
    pub fermata: bool,
    /// Some chord or rest is held and every one is a cue.
    pub cue: bool,
    /// Some chord or rest is held that [`Session::hide_toggle`] acts on, and
    /// every such one is hidden.
    pub hidden: bool,
    /// Some chord with a written value is held and every one has two dots;
    /// with no chord held, the same of the rests.
    pub double_dot: bool,
    /// Some chord or rest is held and every one is in a tuplet, which a
    /// two-note tremolo is not.
    pub tuplet: bool,
    /// The first held chord note's fingering as written ("3", "12").
    pub fingering: Option<String>,
    /// The dynamic a choice would replace: the first there is where
    /// [`Session::dynamic_set`] would write, part by part.
    pub dynamic: Option<String>,
    /// The marks every held chord that can have them has.
    pub chord_marks: Vec<ChordMark>,
    /// Some held chord has two notes or more, which an arpeggio needs.
    pub arpeggio: bool,
    /// What is held can be, or already is, two-note tremolos: see
    /// [`Session::tremolo_pair_toggle`].
    pub tremolo_pair: bool,
    /// The strokes of those tremolos, where all of it is in ones with as many.
    pub tremolo_pair_strokes: Option<u8>,
    /// Some grace is held and every held one has a stroke.
    pub grace_slash: bool,
    /// The curves beside the head every held chord has in some length, each
    /// named by its short one.
    pub curves: Vec<Articulation>,
}

/// A mark that stands on a chord and that [`Session::chord_mark_toggle`] puts
/// on or takes off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChordMark {
    /// A caesura of any shape; one put on here is the normal one.
    Caesura,
    Ornament(OrnamentKind),
    Arpeggio(Arpeggio),
    /// Strokes through one chord's stem, not those between two chords.
    Tremolo(u8),
}

impl ChordMark {
    /// What the page menu offers, which is all it can tick.
    const OFFERED: [Self; 14] = {
        use OrnamentKind as O;
        const fn rolled(direction: Option<RollDirection>) -> ChordMark {
            ChordMark::Arpeggio(Arpeggio::Rolled { direction })
        }
        [
            Self::Caesura,
            Self::Ornament(O::Trill),
            Self::Ornament(O::InvertedMordent),
            Self::Ornament(O::Mordent),
            Self::Ornament(O::Turn),
            Self::Ornament(O::InvertedTurn),
            Self::Ornament(O::DelayedTurn),
            rolled(None),
            rolled(Some(RollDirection::Up)),
            rolled(Some(RollDirection::Down)),
            Self::Arpeggio(Arpeggio::Together),
            Self::Tremolo(1),
            Self::Tremolo(2),
            Self::Tremolo(3),
        ]
    };

    /// Whether `chord` has the mark, or `None` where it cannot have it.
    /// `paired` says it is one of a two-note tremolo.
    fn on(self, chord: &Chord, paired: bool) -> Option<bool> {
        match self {
            Self::Caesura => Some(chord.articulations.iter().any(is_caesura)),
            Self::Ornament(kind) => Some(chord.ornament.is_some_and(|had| had.kind == kind)),
            Self::Arpeggio(arpeggio) => {
                (chord.notes.len() > 1).then(|| chord.arpeggio == Some(arpeggio))
            }
            Self::Tremolo(strokes) => {
                (!paired).then(|| chord.tremolo.is_some_and(|had| had.strokes == strokes))
            }
        }
    }
}

/// Whether a menu's item for `mark` stands for `held` too: a curve beside the
/// head has one item for all its lengths.
fn same_menu_item(held: Articulation, mark: Articulation) -> bool {
    held == mark
        || (mark.is_slide() && std::mem::discriminant(&held) == std::mem::discriminant(&mark))
}

/// The staff of the bar `target` is a slash of, given [`Session::slashed_bars`].
/// The bar's other marks under the same id, such as its clef, are not slashes.
fn slash_of(slashed: &HashMap<Id, Id>, target: &Target) -> Option<Id> {
    matches!(target.role, MarkRole::Notehead | MarkRole::AugmentationDot)
        .then(|| slashed.get(&target.source.id).copied())
        .flatten()
}

fn is_caesura(mark: &Articulation) -> bool {
    matches!(mark, Articulation::Caesura(_))
}

/// What Delete takes when the selection holds marks and nothing that names a
/// note, chord or rest itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Erasure {
    /// Empty where no held mark is one this can take off; the caller then does
    /// nothing and keeps the selection.
    pub commands: Vec<Command>,
    /// What the erased marks were written on, for the caller to select so that
    /// Delete again removes it: every note of the chord for a chord's mark, the
    /// note for a fingering, the rest for a rest's. Each once, in the order
    /// first met; ids that no longer exist are dropped.
    pub owners: Vec<Id>,
}

/// Which engraving of the document a session shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum View {
    #[default]
    Score,
    /// One part on its own, named by the part's id.
    Part(Id),
}

/// A part the front end can offer to show on its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartView {
    pub id: Id,
    /// `Part::name`, with the name of the part's group first where the part is
    /// named only by its players' numbers ("Horns in F 1 2"). `None` for a
    /// part the source left unnamed, whatever group it is in, which the front
    /// end labels by its number in this list, counting from 1.
    pub name: Option<String>,
}

/// One entry of the undo or redo stack.
enum Record {
    /// What would undo (or redo) a batch of commands.
    Score {
        commands: Vec<Command>,
        aside: Aside,
    },
    /// A view's own settings before (on the undo stack) or after (on the redo
    /// stack) a change. `None` for a part with no settings of its own, which
    /// then follows the score's again.
    Layout {
        view: View,
        options: Option<Box<EngraveOptions>>,
    },
}

/// What an edit of the score changed outside it, as it was before (on the undo
/// stack) or after (on the redo stack), to be swapped with what is there.
#[derive(Default)]
struct Aside {
    /// The score's filter of parts, where the edit added one to it.
    filter: Option<Parts>,
    /// The programs chosen for parts, where the edit dropped them.
    programs: Vec<(Id, Option<u8>)>,
    /// The source's page count, where the edit gave it up.
    source_pages: Option<Option<u16>>,
}

/// A score, its settings, and everything derived from them.
pub struct Session {
    score: Score,
    /// The score's own settings, whichever view is shown.
    options: EngraveOptions,
    part_layouts: Vec<EngraveOptions>,
    /// The sounds chosen. Not pruned: an entry for a part the score has not is
    /// kept, and [`Session::sounds`] and [`Session::document`] leave it out, so
    /// it comes back with its part.
    sounds: Vec<Sound>,
    view: View,
    /// What the shown view is engraved with: `options` for the score,
    /// [`part_options`] for a part.
    engraved: EngraveOptions,
    font: SmuflFont,
    text: Box<dyn TextMetrics>,
    layout: Layout,
    drawing: DrawList,
    /// The pages that have something hidden to show on a screen.
    faint: BTreeMap<usize, hidden::Faint>,
    /// What a change of breaks was last tried with, which applying the same
    /// commands need not engrave again. Only while nothing has changed since:
    /// every change goes through [`Session::redraw`], which drops it.
    tried: Cell<Option<Tried>>,
    /// Whether the score is engraved as it changes: see
    /// [`Session::open_undrawn`].
    drawn: bool,
    /// What would undo each edit already made, latest last.
    undo: Vec<Record>,
    /// What would put back each edit already undone, latest last.
    redo: Vec<Record>,
    /// Changes to the document since it was opened; see [`Session::revision`].
    revision: u64,
    /// How many of those changes were of sounds.
    sound_changes: u64,
    /// The voice, by part, staff and number, that the lengths mode is setting,
    /// while it plans an edit. See [`Session::held_in_place`].
    keeping: Option<(usize, usize, u8)>,
    /// The application's choice, not the document's: see
    /// [`Session::set_quarter_form`].
    preferred_form: QuarterForm,
    /// The last preview of an entry, which a pointer moving within one place
    /// asks for again.
    previewed: Option<preview::Previewed>,
}

impl Session {
    /// Opens a document for editing, engraving it once.
    pub fn open(document: Document, font: SmuflFont, text: Box<dyn TextMetrics>) -> Self {
        let mut session = Self::unengraved(document, font, text);
        session.drawn = true;
        session.layout = session.engrave(&session.score);
        session.drawing = to_drawlist(&session.layout, &session.font);
        session.faint = session.faint_pages();
        session
    }

    /// Opens a document to be changed by commands and never looked at: there
    /// are no pages, and neither this nor an edit engraves.
    ///
    /// Ranges of bars are then taken from the score, so the document's
    /// settings must gather no rests and hide no staff, which puts every bar
    /// of every staff on the page by itself.
    pub fn open_undrawn(document: Document, font: SmuflFont, text: Box<dyn TextMetrics>) -> Self {
        debug_assert!(
            !document.options.rests.consolidate
                && document.options.system.hide_empty == HideEmptyStaves::Never
        );
        Self::unengraved(document, font, text)
    }

    /// The session of a document before anything is engraved.
    fn unengraved(document: Document, font: SmuflFont, text: Box<dyn TextMetrics>) -> Self {
        let sounds = kept_sounds(&document.sounds, &document.score);
        let part_layouts = kept_layouts(&document.part_layouts, &document.score);
        let engraved = EngraveOptions {
            parts: parts::kept_filter(&document.options.parts, &document.score),
            ..document.options.clone()
        };
        Self {
            score: document.score,
            engraved,
            options: document.options,
            part_layouts,
            sounds,
            view: View::Score,
            font,
            text,
            layout: Layout::default(),
            drawing: DrawList::new(),
            faint: BTreeMap::new(),
            tried: Cell::new(None),
            drawn: false,
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            sound_changes: 0,
            keeping: None,
            preferred_form: QuarterForm::default(),
            previewed: None,
        }
    }

    /// Which signs quarter tones get where the score prints neither form, or
    /// both. Nothing already written changes, so it is no edit: nothing to
    /// save and no Undo step.
    pub fn set_quarter_form(&mut self, preferred: QuarterForm) {
        self.preferred_form = preferred;
    }

    /// The sign Otofu picks in this score for an alteration of `quarters`:
    /// what a quarter-tone key gives. `None` past a double sharp or flat.
    /// Reads every note.
    pub fn quarter_sign(&self, quarters: i8) -> Option<Accidental> {
        Accidental::of_quarters(quarters, self.quarter_form())
    }

    /// The form a command writes quarter-tone signs in. Reads every note.
    fn quarter_form(&self) -> QuarterForm {
        self.score.quarter_form(self.preferred_form)
    }

    /// Closes the session and gives its font back, to open another with.
    pub fn into_font(self) -> SmuflFont {
        self.font
    }

    /// How many changes the document has had since it was opened: each applied
    /// batch, undo, redo, settings change and change of a sound counts one; a
    /// view switch or a refused batch counts none. Front ends compare it with
    /// the value they last saved or kept a recovery copy at.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// [`Session::revision`] without the changes of sounds, which alter
    /// neither the score nor what is drawn. What is made from the score, such
    /// as a performance, is still right while this stays the same.
    pub fn music_revision(&self) -> u64 {
        self.revision - self.sound_changes
    }

    /// The sounds chosen for the parts as they would be saved: one entry for
    /// each part that has a choice, in the order they were chosen.
    pub fn sounds(&self) -> Vec<Sound> {
        kept_sounds(&self.sounds, &self.score)
    }

    /// What sounds for the part `part`: its entry, or the default.
    pub fn sound(&self, part: Id) -> Sound {
        self.sounds
            .iter()
            .find(|sound| sound.part == part)
            .copied()
            .unwrap_or_else(|| Sound::new(part))
    }

    /// Sets the sound of `sound.part`, held to the range. Not an edit: it is
    /// not on the undo stack, so undo and redo leave it, and a redo that is
    /// waiting stays. It counts as a change of the document, which is then
    /// unsaved. Whether anything changed: false for an id that is no part of
    /// the score, and for a sound the part already has.
    pub fn set_sound(&mut self, sound: Sound) -> bool {
        let sound = sound.checked();
        if !self.score.parts.iter().any(|part| part.id == sound.part)
            || self.sound(sound.part) == sound
        {
            return false;
        }
        let at = self
            .sounds
            .iter()
            .position(|entry| entry.part == sound.part);
        match (at, sound.is_default()) {
            (Some(at), true) => {
                self.sounds.remove(at);
            }
            (Some(at), false) => self.sounds[at] = sound,
            (None, false) => self.sounds.push(sound),
            (None, true) => {}
        }
        self.revision += 1;
        self.sound_changes += 1;
        true
    }

    /// The music font the session engraves with, for a front end that draws
    /// glyph outlines from it.
    pub fn music_font(&self) -> &SmuflFont {
        &self.font
    }

    /// The document as it would be saved.
    ///
    /// The document's own settings in every view: showing a part does not
    /// change what is saved.
    pub fn document(&self) -> Document {
        let mut options = self.options.clone();
        options.parts = parts::kept_filter(&options.parts, &self.score);
        let mut document = Document::new(self.score.clone(), options);
        document.part_layouts = kept_layouts(&self.part_layouts, &self.score);
        document.sounds = self.sounds();
        document
    }

    /// The score, for reading. Editing goes through [`Session::apply`], so that
    /// nothing changes without the pages being brought up to date with it.
    pub fn score(&self) -> &Score {
        &self.score
    }

    /// The score's title block, for a dialog that shows and edits every
    /// credit at once rather than the one [`Session::wording`] reads by id
    /// and role.
    pub fn info(&self) -> &ScoreInfo {
        &self.score.info
    }

    /// The score's own settings, whichever view is shown. What the shown view
    /// is engraved with is [`Session::view_options`].
    pub fn options(&self) -> &EngraveOptions {
        &self.options
    }

    pub fn view(&self) -> View {
        self.view
    }

    /// Every part, in score order.
    pub fn part_views(&self) -> Vec<PartView> {
        self.score
            .parts
            .iter()
            .enumerate()
            .map(|(index, part)| PartView {
                id: part.id,
                name: part
                    .name
                    .as_ref()
                    .map(|name| match self.score.group_name_of(index, name) {
                        Some(group) => format!("{group} {name}"),
                        None => name.clone(),
                    }),
            })
            .collect()
    }

    /// Shows `view`, engraving it again. Not an edit: nothing goes on the undo
    /// stack and [`Session::document`] is unchanged. `None`, with nothing
    /// changed, where `view` names an id that is no part of the score.
    pub fn set_view(&mut self, view: View) -> Option<Changed> {
        if let View::Part(id) = view
            && !self.score.parts.iter().any(|part| part.id == id)
        {
            return None;
        }
        self.view = view;
        Some(self.reengrave())
    }

    /// The settings the shown view is engraved with.
    pub fn view_options(&self) -> &EngraveOptions {
        &self.engraved
    }

    fn engraved_for(&self, view: View) -> EngraveOptions {
        match view {
            View::Score => EngraveOptions {
                parts: parts::kept_filter(&self.options.parts, &self.score),
                ..self.options.clone()
            },
            View::Part(id) => part_options(&self.options, &self.part_layouts, id),
        }
    }

    pub fn page_count(&self) -> usize {
        self.layout.pages.len()
    }

    /// The drawing operations for one page, as a screen shows it: with what is
    /// hidden drawn in light grey. [`Session::drawing`] is the page as it is
    /// printed.
    ///
    /// One page at a time on request: a fifteen-page score does not serialise
    /// fifteen pages to draw the one being looked at. The fonts the items refer
    /// to are registered across the whole document, so [`Session::fonts`] is
    /// asked for once rather than page by page.
    pub fn draw(&self, page: usize) -> Option<&Page> {
        match self.faint.get(&page) {
            Some(faint) => Some(&faint.page),
            None => self.drawing.pages.get(page),
        }
    }

    /// Every page at once, with the fonts its items name, for a backend that
    /// writes the whole document in one file.
    pub fn drawing(&self) -> &DrawList {
        &self.drawing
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

    /// The bar of a staff a point on a page falls in: the measure whose
    /// width holds the point, on the staff whose lines are nearest it within
    /// half a space of them. Answers `None` off every staff.
    ///
    /// A staff line is drawn once across its whole system, so hovering or
    /// picking it names no measure; this is what a hover or a click on a
    /// staff line shows and selects instead, one bar as a selection tool does.
    pub fn bar_at(&self, page: usize, point: Point) -> Option<Bar> {
        let page = self.layout.pages.get(page)?;
        let span = (STAFF_LINES - 1) as f32;
        let (system, staff) = page
            .systems
            .iter()
            .filter(|system| (system.left..=system.right).contains(&point.x))
            .flat_map(|system| system.staves.iter().map(move |staff| (system, staff)))
            .filter(|(_, staff)| (staff.top - 0.5..=staff.top + span + 0.5).contains(&point.y))
            .min_by(|a, b| {
                let away = |staff: &otofu_engrave::layout::StaffLayout| {
                    (point.y - (staff.top + span * 0.5)).abs()
                };
                away(a.1).total_cmp(&away(b.1))
            })?;
        let measure = staff
            .measures
            .iter()
            .find(|measure| measure.left <= point.x && point.x < measure.right)
            .or_else(|| staff.measures.last().filter(|_| point.x <= system.right))?;
        Some(self.bar_of(staff, measure))
    }

    /// The bars of `range` drawn on `page`, a box for each on every staff.
    pub fn bars_in(&self, page: usize, range: &BarRange) -> Vec<Bar> {
        self.covered(range)
            .into_iter()
            .filter(|bar| bar.page == page)
            .map(|bar| self.bar_of(bar.staff, bar.measure))
            .collect()
    }

    /// Where `onset` of `measure` stands in the view shown, or `None` where
    /// the pages draw no such measure.
    ///
    /// Onset zero is the left of the music, after a system's clef and key. A
    /// gathered rest is one drawn bar, so the line crosses it in proportion
    /// to the measures passed. An onset past the bar's end stands at its end.
    pub fn playhead(&self, measure: usize, onset: Beats) -> Option<Playhead> {
        let (page, system, x) = self.drawn_moment(measure, onset)?;
        let (staff, last) = (system.staves.first()?, system.staves.last()?);
        let (top, bottom) = (staff.top, last.top + (STAFF_LINES - 1) as f32);
        Some(Playhead {
            page,
            x,
            top,
            bottom,
            system: Rect::new(system.left, top, system.right, bottom),
        })
    }

    /// Where a keyboard's next key goes, as drawn: as high as the caret's own
    /// staff, at the x [`Session::playhead`] answers. `None` where the pages
    /// leave that staff out.
    pub fn caret_line(&self, caret: &Caret) -> Option<CaretLine> {
        let (page, system, x) = self.drawn_moment(caret.measure, caret.onset)?;
        let staff = system
            .staves
            .iter()
            .find(|staff| (staff.part, staff.staff) == (caret.part, caret.staff))?;
        Some(CaretLine {
            page,
            x,
            top: staff.top,
            bottom: staff.top + (STAFF_LINES - 1) as f32,
        })
    }

    /// The page, the system and the x a moment is drawn at.
    fn drawn_moment(
        &self,
        measure: usize,
        onset: Beats,
    ) -> Option<(usize, &otofu_engrave::layout::SystemLayout, f32)> {
        if measure >= self.score.measure_count() {
            return None;
        }
        // Every staff of a system is drawn with the same measures.
        let start = |system: &otofu_engrave::layout::SystemLayout| {
            Some(system.staves.first()?.measures.first()?.index)
        };
        let systems = self
            .layout
            .pages
            .iter()
            .enumerate()
            .flat_map(|(page, held)| held.systems.iter().map(move |system| (page, system)))
            .filter_map(|(page, system)| Some((page, system, start(system)?)));
        let mut held = None;
        let mut end = self.score.measure_count();
        for (page, system, first) in systems {
            if first > measure {
                end = first;
                break;
            }
            held = Some((page, system));
        }
        let (page, system) = held?;
        let staff = system.staves.first()?;
        let nth = staff
            .measures
            .iter()
            .rposition(|drawn| drawn.index <= measure)?;
        let drawn = &staff.measures[nth];
        let next = staff.measures.get(nth + 1).map_or(end, |next| next.index);

        // Measures after the first of a gathered rest add whole bars.
        let bars = Beats::from_integer((measure - drawn.index) as i64);
        let length = drawn.length * Beats::from_integer((next - drawn.index) as i64);
        let x = place::x_at(drawn, drawn.length * bars + onset, length);
        Some((page, system, x))
    }

    /// What `range` holds, or `None` where the pages draw nothing of it: an
    /// undo took its measures away, say.
    pub fn bars_held(&self, range: &BarRange) -> Option<HeldBars> {
        let covered = self.covered(range);
        let number = |bar: &Covered, at: usize| {
            self.score.parts[bar.staff.part].staves[bar.staff.staff].measures[at].number
        };
        let first = covered.iter().min_by_key(|bar| bar.span.start)?;
        let last = covered.iter().max_by_key(|bar| bar.span.end)?;
        let (first, last) = (
            number(first, first.span.start),
            number(last, last.span.end - 1),
        );
        let mut spans: Vec<_> = covered
            .iter()
            .map(|bar| (bar.staff.part, bar.staff.staff, bar.span.clone()))
            .collect();
        // Staff by staff, where the layout goes system by system.
        spans.sort_by_key(|(part, staff, span)| (*part, *staff, span.start));
        let mut ids = Vec::new();
        for (part, staff, span) in spans {
            let measures = &self.score.parts[part].staves[staff].measures;
            for event in measures[span]
                .iter()
                .flat_map(|measure| &measure.voices)
                .flat_map(|voice| &voice.events)
            {
                match event {
                    Event::Chord(chord) => {
                        let graces = chord.graces.iter().flat_map(|group| &group.notes);
                        ids.extend(graces.chain(&chord.notes).map(|note| note.id));
                    }
                    Event::Rest(rest) => ids.push(rest.id),
                }
            }
        }
        let staff_id = |bar: BarAt| {
            let part = self.score.parts.get(bar.part);
            part.and_then(|part| part.staves.get(bar.staff))
                .map_or(Id::UNASSIGNED, |staff| staff.id)
        };
        Some(HeldBars {
            first,
            last,
            ids,
            staves: (staff_id(range.from), staff_id(range.to)),
        })
    }

    /// `range` on the staves with the ids `staves`, those of its `from` and
    /// `to`, wherever they stand now. `None` where one of them is gone.
    pub fn range_on(&self, range: &BarRange, staves: (Id, Id)) -> Option<BarRange> {
        let on = |bar: BarAt, id: Id| {
            self.score
                .parts
                .iter()
                .enumerate()
                .find_map(|(part, held)| {
                    let staff = held.staves.iter().position(|staff| staff.id == id)?;
                    Some(BarAt { part, staff, ..bar })
                })
        };
        Some(BarRange {
            from: on(range.from, staves.0)?,
            to: on(range.to, staves.1)?,
            ..*range
        })
    }

    /// What playing `range` sounds, or `None` where the pages draw none of it
    /// any more.
    pub fn bars_taken(&self, range: &BarRange) -> Option<BarsTaken> {
        let staves = self.rows(range);
        (!staves.is_empty()).then_some(BarsTaken {
            measures: self.span(range)?,
            staves,
        })
    }

    /// Every drawn bar of `range`. A gathered rest is in it where any measure
    /// it stands for is, and a staff left out of a system is not, since
    /// nothing shows that it would be edited.
    fn covered(&self, range: &BarRange) -> Vec<Covered<'_>> {
        debug_assert!(self.drawn, "there are no pages to find bars on");
        let key = |bar: &BarAt| (bar.part, bar.staff);
        let (top, bottom) = (
            key(&range.from).min(key(&range.to)),
            key(&range.from).max(key(&range.to)),
        );
        let first = range.from.measure.min(range.to.measure);
        let last = range.from.measure.max(range.to.measure);

        let systems: Vec<_> = self
            .layout
            .pages
            .iter()
            .enumerate()
            .flat_map(|(page, held)| held.systems.iter().map(move |system| (page, system)))
            .collect();
        // Every staff of a system is drawn with the same measures, but for the
        // one that stands in for a part without any.
        let start = |at: usize| {
            let staves = &systems.get(at)?.1.staves;
            Some(
                staves
                    .iter()
                    .find_map(|staff| staff.measures.first())?
                    .index,
            )
        };
        let mut covered = Vec::new();
        for (at, (page, system)) in systems.iter().enumerate() {
            for staff in &system.staves {
                let row = (staff.part, staff.staff);
                if !range.stack && !(top..=bottom).contains(&row) {
                    continue;
                }
                let Some(held) = self.score.parts[staff.part].staves.get(staff.staff) else {
                    continue;
                };
                // A staff may hold fewer measures than the system draws.
                let len = held.measures.len();
                let end = start(at + 1).unwrap_or(len);
                for (nth, measure) in staff.measures.iter().enumerate() {
                    let next = staff.measures.get(nth + 1).map_or(end, |next| next.index);
                    let next = next.min(len);
                    if measure.index <= last && first < next && measure.index < next {
                        covered.push(Covered {
                            page: *page,
                            staff,
                            measure,
                            span: measure.index..next,
                        });
                    }
                }
            }
        }
        covered
    }

    fn bar_of(
        &self,
        staff: &otofu_engrave::layout::StaffLayout,
        measure: &otofu_engrave::layout::MeasureLayout,
    ) -> Bar {
        let metrics = Metrics::with_lines(&self.font, self.text.as_ref(), &self.engraved.lines);
        Bar {
            part: staff.part,
            staff: staff.staff,
            measure: measure.index,
            number: measure.number,
            left: measure.left,
            right: measure.right,
            top: staff.top,
            bottom: staff.top + (STAFF_LINES - 1) as f32,
            line: metrics.staff_line,
        }
    }

    /// What in the score a point on a page lands on.
    ///
    /// `slack` widens every box by that much on all four sides, in staff
    /// spaces. It belongs to the caller because how far a click may miss by
    /// depends on the zoom the page is shown at: a stem is an eighth of a staff
    /// space wide and no mouse reaches one unaided.
    ///
    /// A click on a slash means its bar, so it is answered as one on the staff's
    /// lines is.
    pub fn hit(&self, page: usize, point: Point, slack: f32) -> Option<Target> {
        let faint = self.faint_marks(page);
        let page = self.layout.pages.get(page)?;
        let metrics = Metrics::with_lines(&self.font, self.text.as_ref(), &self.engraved.lines);
        let mut targets = hit::targets_with(page, faint, &metrics);
        for target in &mut targets {
            target.rect.left -= slack;
            target.rect.top -= slack;
            target.rect.right += slack;
            target.rect.bottom += slack;
        }
        let slashed = self.slashed_bars();
        let first = *hit::at(&targets, point)?;
        let Some(staff) = slash_of(&slashed, &first) else {
            return Some(first);
        };
        // A note or rest of another voice beside the slash is what was meant:
        // the slash is drawn first and would take every click near both.
        let beside = targets.iter().find(|target| {
            matches!(
                target.role,
                MarkRole::Notehead
                    | MarkRole::Rest
                    | MarkRole::Accidental
                    | MarkRole::AugmentationDot
            ) && slash_of(&slashed, target).is_none()
                && target.rect.contains(point)
        });
        Some(beside.copied().unwrap_or(Target {
            source: Source::new(staff),
            role: MarkRole::StaffLine,
            ..first
        }))
    }

    /// Each bar printed with a slash on each beat, with its staff. The slashes
    /// carry the bar's id as if it were a note's, which no caller may take it
    /// for.
    fn slashed_bars(&self) -> HashMap<Id, Id> {
        let staves = self.score.parts.iter().flat_map(|part| &part.staves);
        staves
            .flat_map(|staff| {
                let bars = staff.measures.iter();
                bars.filter(|bar| bar.style == Some(BarStyle::Slashes))
                    .map(|bar| (bar.id, staff.id))
            })
            .collect()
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
        let faint = self.faint_marks(page);
        let Some(page) = self.layout.pages.get(page) else {
            return Vec::new();
        };
        let metrics = Metrics::with_lines(&self.font, self.text.as_ref(), &self.engraved.lines);
        let slashed = self.slashed_bars();
        hit::targets_with(page, faint, &metrics)
            .into_iter()
            .filter(|target| {
                slash_of(&slashed, target).is_none()
                    && target.rect.left >= box_.left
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
    ///
    /// `None` on the letters of a title or a credit too: they can stand within
    /// reach of a staff's ledger lines, and a click on them means the text
    /// rather than a high note.
    pub fn spot(&self, page: usize, point: Point) -> Option<Spot> {
        let spot = place::spot(self.layout.pages.get(page)?, point)?;
        let heading = self
            .hit(page, point, 0.0)
            .is_some_and(|target| target.role == MarkRole::Heading);
        (!heading).then_some(spot)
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
        let mut force = self.in_force(spot.part, spot.staff, spot.measure)?;
        force.clef = self.clef_at(spot.part, spot.staff, spot.measure, spot.before)?;
        let shift =
            Displacement::of(&self.score, spot.part, spot.staff).at((spot.measure, spot.before));
        Some(placement_for(&force, spot.position + 7 * i32::from(shift)))
    }

    /// Where an event starts in its measure, counted in its own voice.
    fn onset_of(&self, at: EventAt) -> Option<Beats> {
        let time = self.in_force(at.part, at.staff, at.measure)?.time;
        Some(
            self.score.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice].events
                [..at.event]
                .iter()
                .map(|event| event.whole_notes(&time))
                .sum(),
        )
    }

    /// The measure and onset an id stands at, which is where playing from it
    /// starts. A note, a rest and a chord stand at their event; a grace note
    /// at the beat it leads to, which is its chord's; a tie or a slur where it
    /// begins. `None` for what has no place in the music: a part, a group,
    /// the title, a staff, a measure with its clef and barlines.
    pub fn moment(&self, id: Id) -> Option<(usize, Beats)> {
        let at = match self.score.locate(id)? {
            Located::Chord(at)
            | Located::Rest(at)
            | Located::Note { event: at, .. }
            | Located::Grace { event: at, .. }
            | Located::GraceNote { event: at, .. } => at,
            Located::Spanner { part, spanner } => {
                return self.moment(self.score.parts[part].spanners[spanner].from);
            }
            _ => return None,
        };
        Some((at.measure, self.onset_of(at)?))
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

    /// The entry next to `id` in the direction `toward` asks for. `id` may
    /// name a note (in a chord), a chord, a rest, a grace note or a group of
    /// them.
    ///
    /// [`Toward::Next`] and [`Toward::Previous`] stop on every grace note, in
    /// playing order before the chord they lead to; a move by measure lands on
    /// the chord.
    ///
    /// The answer is always a note id — the highest by staff position of a
    /// chord or a grace — or a rest's own id, never a chord's or a group's.
    ///
    /// `None` where there is nowhere to go: past either end of the score for
    /// [`Toward::Next`] and [`Toward::Previous`], past the end of the staff
    /// for [`Toward::NextMeasure`], and where moving [`Toward::Up`] or
    /// [`Toward::Down`] off the edge of a chord finds no staff above or below
    /// to land on. [`Toward::PreviousMeasure`] in the first measure drawn
    /// goes to that measure's first event, and is `None` on it.
    pub fn adjacent(&self, id: Id, toward: Toward) -> Option<Id> {
        let (at, note) = self.entry_position(id)?;
        let (grace, note) = match self.score.locate(id)? {
            Located::Grace { grace, .. } => (Some(grace), None),
            Located::GraceNote { grace, note, .. } => (Some(grace), Some(note)),
            _ => (None, note),
        };
        match toward {
            Toward::Next => match grace {
                Some(grace) => self.landed_grace(at, grace + 1).or_else(|| self.landed(at)),
                None => self
                    .step(at, true)
                    .and_then(|found| self.landed_grace(found, 0).or_else(|| self.landed(found))),
            },
            Toward::Previous => {
                // From the chord itself, all of its graces are still before it.
                match grace
                    .unwrap_or_else(|| self.graces_at(at).len())
                    .checked_sub(1)
                {
                    Some(before) => self.landed_grace(at, before),
                    None => self.step(at, false).and_then(|found| self.landed(found)),
                }
            }
            Toward::NextMeasure => self
                .measure_start(at, true)
                .and_then(|found| self.landed(found)),
            Toward::PreviousMeasure => self
                .measure_start(at, false)
                // No measure before is drawn: the start of this one.
                .or_else(|| (at.event > 0).then_some(EventAt { event: 0, ..at }))
                .and_then(|found| self.landed(found)),
            Toward::Up => self.vertical(at, grace, note, true),
            Toward::Down => self.vertical(at, grace, note, false),
        }
    }

    /// Where `id` sits for the purpose of moving from it: the event it
    /// belongs to, and which of its notes, where it names one in particular.
    /// A grace note or a group of them resolves to the event of the chord
    /// they are crushed against.
    fn entry_position(&self, id: Id) -> Option<(EventAt, Option<usize>)> {
        match self.score.locate(id)? {
            Located::Note { event, note } => Some((event, Some(note))),
            Located::Chord(event) | Located::Rest(event) => Some((event, None)),
            Located::Grace { event, .. } | Located::GraceNote { event, .. } => Some((event, None)),
            _ => None,
        }
    }

    /// What [`Session::adjacent`] answers for landing on `at`: a chord's
    /// highest note by staff position, or a rest's own id.
    fn landed(&self, at: EventAt) -> Option<Id> {
        match self.score.event(at)? {
            Event::Chord(chord) => Some(highest(chord).id),
            Event::Rest(rest) => Some(rest.id),
        }
    }

    /// The graces leading to the event at `at`. A rest has none.
    fn graces_at(&self, at: EventAt) -> &[Grace] {
        match self.score.event(at) {
            Some(Event::Chord(chord)) => &chord.graces,
            _ => &[],
        }
    }

    /// What [`Session::adjacent`] answers for landing on a grace at `at`.
    fn landed_grace(&self, at: EventAt, grace: usize) -> Option<Id> {
        let notes = &self.graces_at(at).get(grace)?.notes;
        Some(notes[*note_order(notes).last()?].id)
    }

    /// The next or previous event in the same voice, skipping spacer rests
    /// and carrying into the adjoining measure where this one runs out.
    fn step(&self, at: EventAt, forward: bool) -> Option<EventAt> {
        let mut at = at;
        loop {
            at = self.step_once(at, forward)?;
            if !is_spacer(self.score.event(at)?) && !self.not_drawn(at) {
                return Some(at);
            }
        }
    }

    /// One step within the voice, or onto the far end of the adjoining
    /// measure where this one runs out — its first event moving forward, its
    /// last moving backward, so a step backward across a barline continues
    /// rather than restarting the measure it lands in.
    fn step_once(&self, at: EventAt, forward: bool) -> Option<EventAt> {
        let staff = &self.score.parts[at.part].staves[at.staff];
        let events = &staff.measures[at.measure].voices[at.voice].events;
        if forward {
            if at.event + 1 < events.len() {
                return Some(EventAt {
                    event: at.event + 1,
                    ..at
                });
            }
        } else if let Some(event) = at.event.checked_sub(1) {
            return Some(EventAt { event, ..at });
        }
        let (measure, voice) = self.adjoining(at, forward)?;
        let events = &staff.measures[measure].voices[voice].events;
        if events.is_empty() {
            return None;
        }
        let event = if forward { 0 } else { events.len() - 1 };
        Some(EventAt {
            measure,
            voice,
            event,
            ..at
        })
    }

    /// The first event of the next or previous measure, on the same staff and
    /// voice.
    fn measure_start(&self, at: EventAt, forward: bool) -> Option<EventAt> {
        let mut at = at;
        loop {
            let (measure, voice) = self.adjoining(at, forward)?;
            let events =
                &self.score.parts[at.part].staves[at.staff].measures[measure].voices[voice].events;
            if events.is_empty() {
                return None;
            }
            at = EventAt {
                measure,
                voice,
                event: 0,
                ..at
            };
            if !self.not_drawn(at) {
                return Some(at);
            }
        }
    }

    /// Whether the shown layout draws nothing for the measure at `at`: it lies
    /// inside the multi-measure rest of an earlier one, or its staff is left
    /// out of its system (`HideEmptyStaves`). A selection landing there would
    /// highlight nothing and an entry would go into a bar nobody sees, so moves
    /// follow what is drawn.
    fn not_drawn(&self, at: EventAt) -> bool {
        // Read from the layout, not the score: what is gathered depends on the
        // view shown.
        let covering = self
            .layout
            .pages
            .iter()
            .flat_map(|page| &page.systems)
            .flat_map(|system| &system.staves)
            .filter(|staff| staff.part == at.part && staff.staff == at.staff)
            .flat_map(|staff| &staff.measures)
            .map(|measure| measure.index)
            .filter(|index| *index <= at.measure)
            .max();
        covering.is_some_and(|index| index < at.measure)
    }

    /// The next or previous measure on the same staff, and which of its
    /// voices carries on `at`'s: the one with the same number, or the
    /// measure's first voice where it has none of that number. `None` past
    /// either end of the staff, or into a measure with no voice at all.
    fn adjoining(&self, at: EventAt, forward: bool) -> Option<(usize, usize)> {
        let staff = &self.score.parts[at.part].staves[at.staff];
        let number = staff.measures[at.measure].voices[at.voice].number;
        let measure = if forward {
            at.measure.checked_add(1)?
        } else {
            at.measure.checked_sub(1)?
        };
        let target = staff.measures.get(measure)?;
        if target.voices.is_empty() {
            return None;
        }
        let voice = target
            .voices
            .iter()
            .position(|held| held.number == number)
            .unwrap_or(0);
        Some((measure, voice))
    }

    /// [`Toward::Up`] or [`Toward::Down`] from `at`, within the chord there or
    /// within its `grace` where one is named. `note` indexes its notes where
    /// `id` named one in particular; a whole chord or grace navigates as its
    /// highest note would. Within it this is the next note in that direction by
    /// staff position; from its edge, or from a rest, it crosses onto the staff
    /// above or below.
    fn vertical(
        &self,
        at: EventAt,
        grace: Option<usize>,
        note: Option<usize>,
        up: bool,
    ) -> Option<Id> {
        let Event::Chord(chord) = self.score.event(at)? else {
            return self.crossing(at, up);
        };
        let notes = match grace {
            Some(grace) => &chord.graces.get(grace)?.notes,
            None => &chord.notes,
        };
        let order = note_order(notes);
        let index = note.unwrap_or(*order.last().expect("a chord holds at least one note"));
        let position = order.iter().position(|&candidate| candidate == index)?;
        if up {
            if let Some(&next) = order.get(position + 1) {
                return Some(notes[next].id);
            }
        } else if position > 0 {
            return Some(notes[order[position - 1]].id);
        }
        self.crossing(at, up)
    }

    /// Crosses from `at` onto the staff above or below, landing on what is
    /// sounding at `at`'s onset in the same measure: a chord's lowest note
    /// moving up, its highest moving down, or a rest's own id. `None` where
    /// there is no such staff or nothing sounding there at that onset.
    fn crossing(&self, at: EventAt, up: bool) -> Option<Id> {
        let target = self.staff_event_at_onset(at, up)?;
        match self.score.event(target)? {
            Event::Rest(rest) => Some(rest.id),
            Event::Chord(chord) => Some(if up { lowest(chord) } else { highest(chord) }.id),
        }
    }

    /// The event on the staff above or below `at`'s, in score order across
    /// parts, in the same measure, sounding at `at`'s onset — the event whose
    /// span covers where `at` starts, including one that started earlier and
    /// is still sounding. The lowest-numbered voice that has one answers: a
    /// staff need have no voice 1, since MusicXML numbers a piano's lower
    /// staff from 5.
    fn staff_event_at_onset(&self, at: EventAt, up: bool) -> Option<EventAt> {
        let (part, staff) = self.adjacent_staff(at.part, at.staff, up)?;
        let measure = self.score.parts[part].staves[staff]
            .measures
            .get(at.measure)?;
        let origin_time = self.in_force(at.part, at.staff, at.measure)?.time;
        let origin_events = &self.score.parts[at.part].staves[at.staff].measures[at.measure].voices
            [at.voice]
            .events;
        let onset: Beats = origin_events[..at.event]
            .iter()
            .map(|event| event.whole_notes(&origin_time))
            .sum();

        let time = self.in_force(part, staff, at.measure)?.time;
        let mut voices: Vec<usize> = (0..measure.voices.len()).collect();
        voices.sort_by_key(|&voice| measure.voices[voice].number);
        for voice in voices {
            let mut acc = Beats::default();
            for (index, event) in measure.voices[voice].events.iter().enumerate() {
                let span = event.whole_notes(&time);
                if acc <= onset && onset < acc + span {
                    return Some(EventAt {
                        part,
                        staff,
                        measure: at.measure,
                        voice,
                        event: index,
                    });
                }
                acc += span;
            }
        }
        None
    }

    /// The staff above or below `staff` of `part`, in score order across
    /// the parts shown: every staff of the first part, then every staff of the
    /// next, and so on.
    fn adjacent_staff(&self, part: usize, staff: usize, up: bool) -> Option<(usize, usize)> {
        let order: Vec<(usize, usize)> = self
            .score
            .parts
            .iter()
            .enumerate()
            .filter(|(_, held)| self.engraved.parts.covers(held.id))
            .flat_map(|(index, held)| (0..held.staves.len()).map(move |inner| (index, inner)))
            .collect();
        let position = order.iter().position(|&entry| entry == (part, staff))?;
        if up {
            position.checked_sub(1).map(|index| order[index])
        } else {
            order.get(position + 1).copied()
        }
    }

    /// What a piece of written text says, for a caller holding the source and
    /// the role a click answered with.
    ///
    /// Not part of [`Session::read`], which takes an id alone: one id names all
    /// six credits of a title block, so the `nth` beside it is half the
    /// question. The role is the other half, because an event numbers each kind
    /// of its marks in a list of its own and the source cannot tell them apart.
    ///
    /// A part's name is answered as printed, or as [`Part::name`] has it where
    /// it is printed over several lines, which a field cannot hold.
    ///
    /// Answers `None` for anything that no field can stand over: a measure
    /// number and an ending are drawn from something other than a string, and
    /// a dynamic partly in the music font, so it is typed in the Text dialog.
    /// A lyric is typed along the notes instead, through [`Session::typed`].
    pub fn wording(&self, id: Id, nth: u16, role: MarkRole) -> Option<&str> {
        match self.written(id, nth, role)? {
            Written::Credit(text) | Written::Label(text) => text.as_deref(),
            Written::Said(text) => Some(text),
        }
    }

    /// What setting that text to something else takes.
    ///
    /// The commands go straight to [`Session::apply`]. Several of them replace
    /// a whole block or list — a title block, an event's directions — because that
    /// is the shape the model offers; building the replacement is the engine's
    /// work rather than the caller's, since only the engine holds the rest of
    /// what goes in it.
    ///
    /// Empty text clears a credit or a name, which stops it being drawn at all.
    ///
    /// Text set to what [`Session::wording`] answers takes no command, but for
    /// a part's name that the source hides, which is printed. A part's name set
    /// to anything else is printed as typed, and the part keeps the instrument
    /// that its names said, see [`Score::instrument_of`].
    /// The short name under a change of instrument is retyped alone; empty
    /// text prints none there, not the part's own.
    /// Blank words or rehearsal mark take the direction off, since kept they
    /// would be a mark nobody can see or click. A rehearsal mark goes as
    /// [`Session::erasure`] takes it off.
    pub fn rewording(&self, id: Id, nth: u16, role: MarkRole, text: &str) -> Option<Vec<Command>> {
        let blank = |text: &str| (!text.is_empty()).then(|| text.to_owned());
        // A part's name has more to say about this, below.
        if role != MarkRole::PartName && self.wording(id, nth, role) == Some(text) {
            return Some(Vec::new());
        }
        let command = match self.written(id, nth, role)? {
            Written::Credit(_) => {
                let mut info = self.score.info.clone();
                *credit_mut(&mut info, nth)? = blank(text);
                Command::SetInfo { info }
            }
            Written::Label(_) => match self.score.locate(id)? {
                Located::Part { part: at } => {
                    let part = self.score.parts.get(at)?;
                    // The printed form stays for the same text, which sets
                    // nothing but a name that the source hides.
                    if text == self.wording(id, nth, role).unwrap_or_default() {
                        let label = parts::printed(part, nth == Part::ABBREVIATION);
                        let printed = label.map(|label| Command::SetPartLabel {
                            part: part.id,
                            label,
                        });
                        return Some(printed.into_iter().collect());
                    }
                    let mut label = PartLabel::of(part);
                    label.instrument = parts::played(&self.score, at);
                    parts::relabel(&mut label, nth == Part::ABBREVIATION, text);
                    Command::SetPartLabel {
                        part: part.id,
                        label,
                    }
                }
                Located::Measure { part, measure, .. } => {
                    if text == self.wording(id, nth, role).unwrap_or_default() {
                        return Some(Vec::new());
                    }
                    // Every staff states the switch, beside a clef and a key
                    // of its own. Empty text is kept, since `None` would
                    // bring back the part's name.
                    let staves = &self.score.parts.get(part)?.staves;
                    let commands = staves.iter().filter_map(|staff| {
                        let held = staff.measures.get(measure)?;
                        let mut attributes = held.attributes.clone();
                        attributes.switch.as_mut()?.short = Some(text.to_owned());
                        Some(Command::SetAttributes {
                            measure: held.id,
                            attributes,
                        })
                    });
                    return Some(commands.collect());
                }
                Located::Group { group } => {
                    let group = self.score.groups.get(group)?;
                    let (mut name, mut abbreviation) =
                        (group.name.clone(), group.abbreviation.clone());
                    *label_mut(&mut name, &mut abbreviation, nth) = blank(text);
                    Command::SetGroupNames {
                        group: group.id,
                        name,
                        abbreviation,
                    }
                }
                _ => return None,
            },
            Written::Said(_) => {
                let at = listed(id, nth, Attached::Direction)?;
                if text.trim().is_empty() {
                    // Nothing is rewritten for a mark that is no rehearsal mark.
                    let rehearsals = self.rehearsals_erased(&HashSet::from([(id, at)]));
                    if !rehearsals.is_empty() {
                        return Some(marks::set_directions(rehearsals).collect());
                    }
                }
                let mut directions = self.event_of(id)?.directions().to_vec();
                if text.trim().is_empty() {
                    let had = self.event_of(id)?.directions();
                    directions.remove(at);
                    marks::left_alone(had, [at], &mut directions);
                } else {
                    let (DirectionKind::Words { text: said, .. }
                    | DirectionKind::Rehearsal { text: said, .. }) =
                        &mut directions.get_mut(at)?.kind
                    else {
                        return None;
                    };
                    *said = text.to_owned();
                }
                Command::SetDirections {
                    event: id,
                    directions,
                }
            }
        };
        Some(vec![command])
    }

    /// What deleting a selection takes, as one batch of commands.
    ///
    /// The selection is whatever a marquee or a click gathered: chords, rests,
    /// notes, grace notes and grace groups in any mix, an id nothing answers
    /// to any more silently dropped rather than refused. Selecting every note
    /// of a chord is the same as selecting the chord itself, so a caller does
    /// not have to work that out first. A run of graces that loses one has its
    /// strokes set anew: one left alone is slashed where it has a flag, and
    /// several are not.
    ///
    /// One batch, so one undo restores everything the gesture touched: the
    /// curves that ended on what is gone, the words and dynamics that move to
    /// what is left, and the rests that keep every voice its length.
    ///
    /// A tuplet member cannot merely vanish — the ratio it belongs to still
    /// claims its share of the bar — so it is replaced in place by a rest of
    /// its own duration instead of being removed and slid over, unless the
    /// whole voice around it is going too, in which case it is removed
    /// outright with everything else: there is no bar left for its ratio to
    /// hold a place in.
    ///
    /// Answers `None` where nothing in the selection still names anything, or
    /// where carrying it out would leave the score exactly as it stood —
    /// deleting the one whole-measure rest of an otherwise empty voice, say,
    /// refills to the same rest it took out.
    pub fn deletion(&self, ids: &[Id]) -> Option<Vec<Command>> {
        self.removal(ids).map(|commands| self.mended(commands))
    }

    /// [`Session::deletion`] before what it leaves behind is mended, for a
    /// caller that puts more in the batch.
    fn removal(&self, ids: &[Id]) -> Option<Vec<Command>> {
        #[derive(Default)]
        struct EventSel {
            whole: bool,
            notes: BTreeSet<Id>,
            grace_whole: BTreeSet<Id>,
            grace_notes: BTreeMap<Id, BTreeSet<Id>>,
        }

        let mut by_event: BTreeMap<EventAt, EventSel> = BTreeMap::new();
        for &id in ids {
            match self.score.locate(id) {
                Some(Located::Chord(at)) | Some(Located::Rest(at)) => {
                    by_event.entry(at).or_default().whole = true;
                }
                Some(Located::Note { event, .. }) => {
                    by_event.entry(event).or_default().notes.insert(id);
                }
                Some(Located::Grace { event, grace }) => {
                    if let Some(Event::Chord(chord)) = self.score.event(event)
                        && let Some(group) = chord.graces.get(grace)
                    {
                        by_event
                            .entry(event)
                            .or_default()
                            .grace_whole
                            .insert(group.id);
                    }
                }
                Some(Located::GraceNote { event, grace, .. }) => {
                    if let Some(Event::Chord(chord)) = self.score.event(event)
                        && let Some(group) = chord.graces.get(grace)
                    {
                        by_event
                            .entry(event)
                            .or_default()
                            .grace_notes
                            .entry(group.id)
                            .or_default()
                            .insert(id);
                    }
                }
                _ => {}
            }
        }

        // A chord whose notes are all selected is the chord being selected;
        // the alternative is a `RemoveNote` that would refuse for taking the
        // last one.
        for (at, sel) in by_event.iter_mut() {
            if sel.whole || sel.notes.is_empty() {
                continue;
            }
            if let Some(Event::Chord(chord)) = self.score.event(*at)
                && sel.notes.len() >= chord.notes.len()
            {
                sel.whole = true;
            }
        }

        let mut removed_ids: BTreeSet<Id> = BTreeSet::new();
        let mut whole_by_voice: BTreeMap<(usize, usize, usize, usize), BTreeSet<usize>> =
            BTreeMap::new();
        let mut tuplet_by_voice: BTreeMap<(usize, usize, usize, usize), BTreeMap<usize, Chord>> =
            BTreeMap::new();
        let mut note_removals: BTreeSet<Id> = BTreeSet::new();
        let mut grace_edits: BTreeMap<Id, Vec<Grace>> = BTreeMap::new();

        let mut whole_counts: BTreeMap<(usize, usize, usize, usize), usize> = BTreeMap::new();
        for (at, _) in by_event.iter().filter(|(_, sel)| sel.whole) {
            *whole_counts
                .entry((at.part, at.staff, at.measure, at.voice))
                .or_default() += 1;
        }

        for (at, sel) in &by_event {
            let Some(event) = self.score.event(*at) else {
                continue;
            };
            if sel.whole {
                let key = (at.part, at.staff, at.measure, at.voice);
                // With the whole voice going, no tuplet is left for a member
                // to hold its place in, a rest of one included.
                let emptied = whole_counts[&key]
                    == self.score.parts[at.part].staves[at.staff].measures[at.measure].voices
                        [at.voice]
                        .events
                        .len();
                if is_tuplet_member(event) && !emptied {
                    match event {
                        // Already what deleting it would produce.
                        Event::Rest(_) => {}
                        Event::Chord(chord) => {
                            removed_ids.extend(event.ids());
                            tuplet_by_voice
                                .entry(key)
                                .or_default()
                                .insert(at.event, chord.clone());
                        }
                    }
                } else {
                    removed_ids.extend(event.ids());
                    whole_by_voice.entry(key).or_default().insert(at.event);
                }
                continue;
            }

            for &note_id in &sel.notes {
                note_removals.insert(note_id);
                removed_ids.insert(note_id);
            }

            if sel.grace_whole.is_empty() && sel.grace_notes.is_empty() {
                continue;
            }
            let Event::Chord(chord) = event else { continue };
            let mut changed = false;
            let mut new_graces: Vec<Grace> = chord
                .graces
                .iter()
                .filter_map(|group| {
                    if sel.grace_whole.contains(&group.id) {
                        changed = true;
                        removed_ids.insert(group.id);
                        removed_ids.extend(group.notes.iter().map(|note| note.id));
                        return None;
                    }
                    if let Some(doomed) = sel.grace_notes.get(&group.id) {
                        let mut trimmed = group.clone();
                        let before = trimmed.notes.len();
                        trimmed.notes.retain(|note| !doomed.contains(&note.id));
                        if trimmed.notes.len() != before {
                            changed = true;
                            removed_ids.extend(doomed.iter().copied());
                        }
                        if trimmed.notes.is_empty() {
                            removed_ids.insert(trimmed.id);
                            return None;
                        }
                        return Some(trimmed);
                    }
                    Some(group.clone())
                })
                .collect();
            if changed {
                if new_graces.len() != chord.graces.len() {
                    grace::restroked(&mut new_graces);
                }
                grace_edits.insert(chord.id, new_graces);
            }
        }

        // Every curve with an end among the ids just gathered goes, whatever
        // else it takes: a slur left with one end and no other is not a
        // curve, it is a mistake waiting to be drawn.
        let mut spanner_removals: Vec<Command> = Vec::new();
        for part in &self.score.parts {
            for spanner in &part.spanners {
                if removed_ids.contains(&spanner.from) || removed_ids.contains(&spanner.to) {
                    spanner_removals.push(Command::RemoveSpanner { id: spanner.id });
                }
            }
        }

        let mut voice_keys: BTreeSet<(usize, usize, usize, usize)> =
            whole_by_voice.keys().copied().collect();
        voice_keys.extend(tuplet_by_voice.keys().copied());

        // Deleting either chord of a two-chord tremolo — or both at once —
        // breaks the pair: `is_tuplet_member` puts a pair's chords through
        // `tuplet_by_voice`, so every touched slot is found there, except in a
        // voice emptied outright, which leaves nothing of a pair to repair.
        // A chord going in this batch has its stored clone
        // brought down to its sounding value before `plan_voice` ever turns
        // it into a rest; a chord left standing gets the same by command,
        // and loses the flag naming the departed one its other half.
        let mut pair_repairs = Vec::new();
        for (&key, tuplet) in &mut tuplet_by_voice {
            let (part, staff, measure_index, voice_index) = key;
            let voice =
                &self.score.parts[part].staves[staff].measures[measure_index].voices[voice_index];
            let mut pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
            for &idx in tuplet.keys() {
                if let Some(pair) = voice.tremolo_pair_of(idx) {
                    pairs.insert(pair);
                }
            }
            for (first, second) in pairs {
                match tuplet.get_mut(&first) {
                    Some(chord) => chord.duration = broken_pair_duration(chord.duration),
                    None => {
                        if let Event::Chord(chord) = &voice.events[first] {
                            pair_repairs.push(Command::SetTremolo {
                                chord: chord.id,
                                tremolo: None,
                            });
                            pair_repairs.push(Command::SetDuration {
                                event: chord.id,
                                duration: broken_pair_duration(chord.duration),
                            });
                        }
                    }
                }
                match tuplet.get_mut(&second) {
                    Some(chord) => chord.duration = broken_pair_duration(chord.duration),
                    None => {
                        if let Event::Chord(chord) = &voice.events[second] {
                            pair_repairs.push(Command::SetDuration {
                                event: chord.id,
                                duration: broken_pair_duration(chord.duration),
                            });
                        }
                    }
                }
            }
        }

        let (empty_whole, empty_tuplet) = (BTreeSet::new(), BTreeMap::new());

        let mut direction_sets = Vec::new();
        let mut refill_inserts = Vec::new();
        let mut tuplet_inserts = Vec::new();
        let mut removes = Vec::new();
        for key in voice_keys {
            let whole = whole_by_voice.get(&key).unwrap_or(&empty_whole);
            let tuplet = tuplet_by_voice.get(&key).unwrap_or(&empty_tuplet);
            let plan = self.plan_voice(key, whole, tuplet);
            direction_sets.extend(plan.directions);
            refill_inserts.extend(plan.refill);
            tuplet_inserts.extend(plan.tuplet);
            removes.extend(plan.removes);
        }

        let mut commands = spanner_removals;
        commands.extend(direction_sets);
        commands.extend(refill_inserts);
        commands.extend(tuplet_inserts);
        commands.extend(removes);
        commands.extend(
            note_removals
                .into_iter()
                .map(|id| Command::RemoveNote { id }),
        );
        commands.extend(
            grace_edits
                .into_iter()
                .map(|(chord, graces)| Command::SetGraces { chord, graces }),
        );
        commands.extend(pair_repairs);

        (!commands.is_empty()).then_some(commands)
    }

    /// What Delete takes off when the selection holds marks, as one batch.
    ///
    /// `None` where any pick names the thing itself — a notehead, a rest, an
    /// accidental, a dot, a stem, a flag, a beam or a ledger line — and the
    /// caller runs [`Session::deletion`] instead. Anything else is a mark: a
    /// pick of one this cannot take off answers `Some` with no commands, so
    /// that pressing Delete over it does not delete the note it hangs on.
    ///
    /// Taking off an octave line moves the pitches under it, so that no note
    /// moves on the page.
    ///
    /// Every mark of one owner and one list goes in a single `Set…` command:
    /// a second would name indices the first one moved. One batch, so one undo
    /// restores everything.
    ///
    /// A rehearsal mark goes from every staff that holds it, and the letters or
    /// numbers after it move back.
    ///
    /// A syllable leaves the others where they are, and the hyphens beside it
    /// are put right.
    ///
    /// Ink of any part of a pedal takes the whole of it, changes included.
    ///
    /// Ink of dashes or a line bracket takes both of its ends.
    ///
    /// A tie, a slur, a hairpin, a pedal or a line has no owner to select next:
    /// it hangs on two, and neither is the obvious one.
    pub fn erasure(&self, picks: &[(Source, MarkRole)]) -> Option<Erasure> {
        #[derive(Default)]
        struct Taken {
            articulations: BTreeSet<usize>,
            directions: BTreeSet<usize>,
            fermata: bool,
            ornament: bool,
            arpeggio: bool,
            tremolo: bool,
            fingering: bool,
            syllables: BTreeSet<usize>,
        }

        if picks.iter().any(|(source, role)| {
            matches!(
                role,
                MarkRole::Notehead
                    | MarkRole::Rest
                    | MarkRole::Accidental
                    | MarkRole::AugmentationDot
                    | MarkRole::Stem
                    | MarkRole::Flag
                    | MarkRole::Beam
                    | MarkRole::LedgerLine
            )
            // The slur from grace notes is drawn by rule and names the first
            // of them, so it is that note which is held.
            || *role == MarkRole::Slur
                && matches!(
                    self.score.locate(source.id),
                    Some(Located::GraceNote { .. })
                )
        }) {
            return None;
        }

        fn wanted_of(taken: &mut Vec<(Id, Taken)>, id: Id) -> &mut Taken {
            let at = match taken.iter().position(|(held, _)| *held == id) {
                Some(at) => at,
                None => {
                    taken.push((id, Taken::default()));
                    taken.len() - 1
                }
            };
            &mut taken[at].1
        }

        // A curve that goes on over a system break is picked once per system.
        let picked: HashSet<Id> = picks.iter().map(|(source, _)| source.id).collect();
        let mut commands: Vec<Command> = self
            .curves()
            .filter(|curve| picked.contains(&curve.id))
            .map(|curve| Command::RemoveSpanner { id: curve.id })
            .collect();
        commands.extend(self.lines_removed(&picked));

        // A vector rather than a map, so that owners come out in the order the
        // picks first named them.
        let mut taken: Vec<(Id, Taken)> = Vec::new();
        for (source, _) in picks {
            let Some((kind, index)) = source.attachment() else {
                continue;
            };
            let wanted = wanted_of(&mut taken, source.id);
            match kind {
                Attached::Articulation => {
                    wanted.articulations.insert(index);
                }
                Attached::Direction => {
                    wanted.directions.insert(index);
                }
                Attached::Fermata => wanted.fermata = true,
                Attached::Ornament => wanted.ornament = true,
                Attached::Arpeggio => wanted.arpeggio = true,
                Attached::Tremolo => wanted.tremolo = true,
                Attached::Fingering => wanted.fingering = true,
                Attached::Lyric => {
                    wanted.syllables.insert(index);
                }
            }
        }

        // So do dashes and brackets; the words they go on from stay.
        for (event, index) in self.line_ends_picked(picks.iter().map(|&(source, _)| source)) {
            wanted_of(&mut taken, event).directions.insert(index);
        }

        // A hairpin goes whole, whichever of its ends the ink names.
        let hairpins = self.picked_hairpins(picks.iter().map(|&(source, _)| source));
        for end in hairpins.iter().flat_map(hairpins::Wedge::ends) {
            wanted_of(&mut taken, end.event)
                .directions
                .insert(end.index);
        }

        for mark in self
            .picked_pedals(picks.iter().map(|(source, _)| *source))
            .into_iter()
            .flatten()
        {
            wanted_of(&mut taken, mark.event)
                .directions
                .insert(mark.index);
        }

        let picked: HashSet<(Id, usize)> = taken
            .iter()
            .flat_map(|(id, wanted)| wanted.directions.iter().map(|&index| (*id, index)))
            .collect();
        let mut rehearsals = self.rehearsals_erased(&picked);

        let mut lyric_lists = typing::LyricLists::new();
        for (id, wanted) in &taken {
            // From the end, so that the places still to go stay good.
            for &index in wanted.syllables.iter().rev() {
                self.remove_syllable(&mut lyric_lists, *id, index);
            }
        }

        let mut owners: Vec<Id> = Vec::new();
        for (id, wanted) in &taken {
            let before = commands.len();
            // A `SetDirections` that takes ends of hairpins and pedals alone
            // selects nothing.
            let mut unowned = 0;
            let mut owner_ids = vec![*id];
            if wanted.fingering {
                if self
                    .score
                    .note(*id)
                    .is_some_and(|note| note.fingering.is_some())
                {
                    commands.push(Command::SetFingering {
                        note: *id,
                        fingering: None,
                    });
                }
            } else if let Some(event) = self.event_of(*id) {
                // One list for the event, with what the rehearsal marks did.
                let rehearsed = rehearsals.remove(id);
                let mut directions: Vec<Direction> = event
                    .directions()
                    .iter()
                    .enumerate()
                    .filter_map(|(index, direction)| match &rehearsed {
                        Some(slots) => Some((index, slots[index].as_ref()?)),
                        None => Some((index, direction)),
                    })
                    .filter(|(index, direction)| {
                        !(wanted.directions.contains(index)
                            && matches!(
                                direction.kind,
                                DirectionKind::Dynamic(_)
                                    | DirectionKind::Words { .. }
                                    | DirectionKind::Metronome { .. }
                                    | DirectionKind::Rehearsal { .. }
                                    | DirectionKind::Segno
                                    | DirectionKind::Coda
                                    | DirectionKind::HairpinStart { .. }
                                    | DirectionKind::HairpinStop { .. }
                                    | DirectionKind::DashesStart { .. }
                                    | DirectionKind::DashesStop { .. }
                                    | DirectionKind::BracketStart { .. }
                                    | DirectionKind::BracketStop { .. }
                                    | DirectionKind::PedalDown { .. }
                                    | DirectionKind::PedalUp
                                    | DirectionKind::PedalChange
                                    | DirectionKind::Harmony(_)
                            ))
                    })
                    .map(|(_, direction)| direction.clone())
                    .collect();
                marks::left_alone(
                    event.directions(),
                    wanted.directions.iter().copied(),
                    &mut directions,
                );
                if directions != event.directions() {
                    let written = event.directions().iter().enumerate().any(|(index, held)| {
                        wanted.directions.contains(&index)
                            && matches!(
                                held.kind,
                                DirectionKind::Dynamic(_)
                                    | DirectionKind::Words { .. }
                                    | DirectionKind::Metronome { .. }
                                    | DirectionKind::Rehearsal { .. }
                                    | DirectionKind::Segno
                                    | DirectionKind::Coda
                                    | DirectionKind::Harmony(_)
                            )
                    });
                    unowned = usize::from(!written);
                    commands.push(Command::SetDirections {
                        event: *id,
                        directions,
                    });
                }

                match event {
                    Event::Chord(chord) => {
                        owner_ids = chord.notes.iter().map(|note| note.id).collect();
                        if !wanted.syllables.is_empty()
                            && let Some(lyrics) = lyric_lists.remove(id)
                            && lyrics != chord.lyrics
                        {
                            commands.push(Command::SetLyrics { chord: *id, lyrics });
                        }
                        let articulations: Vec<_> = chord
                            .articulations
                            .iter()
                            .enumerate()
                            .filter(|(index, _)| !wanted.articulations.contains(index))
                            .map(|(_, articulation)| *articulation)
                            .collect();
                        if articulations.len() != chord.articulations.len() {
                            commands.push(Command::SetArticulations {
                                chord: *id,
                                articulations,
                            });
                        }
                        if wanted.fermata && chord.fermata.is_some() {
                            commands.push(Command::SetFermata {
                                event: *id,
                                fermata: None,
                            });
                        }
                        if wanted.ornament && chord.ornament.is_some() {
                            commands.push(Command::SetOrnament {
                                chord: *id,
                                ornament: None,
                            });
                        }
                        if wanted.arpeggio && chord.arpeggio.is_some() {
                            commands.push(Command::SetArpeggio {
                                chord: *id,
                                arpeggio: None,
                            });
                        }
                        if wanted.tremolo && chord.tremolo.is_some() {
                            // The pair's other chord keeps its value under the
                            // pairing ratio unless it is brought down too, as
                            // `deletion` does for a chord it leaves standing.
                            commands.push(Command::SetTremolo {
                                chord: *id,
                                tremolo: None,
                            });
                            if let Some(Located::Chord(at)) = self.score.locate(*id) {
                                let voice = &self.score.parts[at.part].staves[at.staff].measures
                                    [at.measure]
                                    .voices[at.voice];
                                for slot in voice
                                    .tremolo_pair_of(at.event)
                                    .into_iter()
                                    .flat_map(|(first, second)| [first, second])
                                {
                                    if let Event::Chord(chord) = &voice.events[slot] {
                                        commands.push(Command::SetDuration {
                                            event: chord.id,
                                            duration: broken_pair_duration(chord.duration),
                                        });
                                    }
                                }
                            }
                        }
                    }
                    Event::Rest(rest) => {
                        if wanted.fermata && rest.fermata.is_some() {
                            commands.push(Command::SetFermata {
                                event: *id,
                                fermata: None,
                            });
                        }
                    }
                }
            }
            if commands.len() - before > unowned {
                for owner in owner_ids {
                    if !owners.contains(&owner) {
                        owners.push(owner);
                    }
                }
            }
        }

        // What is left changes events nothing was picked on.
        commands.extend(marks::set_directions(rehearsals));
        commands.extend(self.set_lyrics(lyric_lists));

        Some(Erasure {
            commands: self.mended(commands),
            owners,
        })
    }

    /// What toggling a selection between notes and rests takes, as one batch.
    ///
    /// The selection is whatever a marquee or a click gathered: chords, rests
    /// and notes in any mix, a note answering for its chord. A grace note or
    /// group, and any id nothing answers to any more, is silently dropped
    /// rather than refused. A mixed selection toggles each event by its own
    /// kind — a chord becomes a rest, a rest becomes a note — all in one
    /// batch, so one undo restores everything the gesture touched.
    ///
    /// A chord keeps its place and its duration, becoming a rest of the same
    /// length; its directions move to the rest, and its lyrics, articulations
    /// and graces go with it, since a rest has none of those to carry them.
    /// A tie or a slur ending on the chord or one of its notes goes first,
    /// since a rest cannot still hold one.
    ///
    /// A rest becomes a note of the same duration, on the middle line of the
    /// staff, spelled under the key and clef in force there the way a click
    /// on that line would be, with no printed accidental. A rest with no
    /// written value of its own — a whole-measure rest, or a length no run of
    /// values expresses — becomes one only where the metre gives its length a
    /// single written value of at most one dot; a spacer rest, and one whose
    /// length fits no such value, is left alone.
    ///
    /// Answers `None` where nothing in the selection still names anything, or
    /// where every event it resolves to is left untouched.
    pub fn rest_toggle(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let mut targets: BTreeSet<EventAt> = BTreeSet::new();
        for &id in ids {
            match self.score.locate(id) {
                Some(Located::Chord(at)) | Some(Located::Rest(at)) => {
                    targets.insert(at);
                }
                Some(Located::Note { event, .. }) => {
                    targets.insert(event);
                }
                _ => {}
            }
        }

        let mut spanner_removals = Vec::new();
        // Both ends of a curve may be targets, and it can go only once.
        let mut removed = HashSet::new();
        let mut inserts = Vec::new();
        let mut removes = Vec::new();
        let mut pair_repairs = Vec::new();
        // Each rest turned into a chord, with where its insertion sits in
        // `inserts`, for the markers the chord is to carry.
        let mut fresh: Vec<(EventAt, usize)> = Vec::new();
        // The same with where each stands, for the octave lines over it.
        let mut entered = Vec::new();

        for &at in &targets {
            let Some(event) = self.score.event(at) else {
                continue;
            };
            let measure = &self.score.parts[at.part].staves[at.staff].measures[at.measure];
            let voice = VoiceRef {
                measure: measure.id,
                number: measure.voices[at.voice].number,
            };

            match event {
                Event::Chord(chord) => {
                    let ends = event.ids();
                    for part in &self.score.parts {
                        for spanner in &part.spanners {
                            if (ends.contains(&spanner.from) || ends.contains(&spanner.to))
                                && removed.insert(spanner.id)
                            {
                                spanner_removals.push(Command::RemoveSpanner { id: spanner.id });
                            }
                        }
                    }
                    let mut rest = Rest::new(chord.duration);
                    rest.tuplet_start = chord.tuplet_start;
                    rest.tuplet_stop = chord.tuplet_stop;
                    rest.tuplet_style = chord.tuplet_style;
                    rest.directions = chord.directions.clone();
                    rest.clef_change = chord.clef_change;
                    // A fermata is held over the onset, not the note, so it
                    // stays; an arpeggio and a tremolo are chord-only and are
                    // simply not there to carry.
                    rest.fermata = chord.fermata;

                    // Turning either chord of a two-chord tremolo into a rest
                    // breaks the pair: this slot drops straight to its
                    // sounding value with no ratio, and a partner left
                    // standing (not itself among the targets) is brought down
                    // to match by command, losing the flag naming this one
                    // its other half.
                    let voice_events = &measure.voices[at.voice].events;
                    if let Some((first, second)) =
                        measure.voices[at.voice].tremolo_pair_of(at.event)
                    {
                        rest.duration = broken_pair_duration(chord.duration);
                        let partner_index = if at.event == first { second } else { first };
                        let partner_at = EventAt {
                            event: partner_index,
                            ..at
                        };
                        if !targets.contains(&partner_at)
                            && let Some(Event::Chord(partner)) = voice_events.get(partner_index)
                        {
                            pair_repairs.push(Command::SetDuration {
                                event: partner.id,
                                duration: broken_pair_duration(partner.duration),
                            });
                            if at.event == second {
                                pair_repairs.push(Command::SetTremolo {
                                    chord: partner.id,
                                    tremolo: None,
                                });
                            }
                        }
                    }

                    inserts.push(Command::InsertEvent {
                        voice,
                        after: Some(chord.id),
                        event: Event::Rest(rest),
                    });
                    removes.push(Command::RemoveEvent { id: chord.id });
                }
                Event::Rest(rest) => {
                    if !rest.visible {
                        continue;
                    }
                    let mut force = self.in_force(at.part, at.staff, at.measure)?;
                    let duration = match rest.duration.value() {
                        Some(_) => rest.duration,
                        None => {
                            match filled_value(rest.duration.whole_notes(&force.time), &force.time)
                            {
                                Some(duration) => duration,
                                None => continue,
                            }
                        }
                    };
                    let onset: Beats = measure.voices[at.voice].events[..at.event]
                        .iter()
                        .map(|event| event.whole_notes(&force.time))
                        .sum();
                    force.clef = self.clef_at(at.part, at.staff, at.measure, onset)?;
                    let placement = placement_for(&force, staffpos::MIDDLE_POSITION);
                    let chord = Chord {
                        id: Id::UNASSIGNED,
                        duration,
                        notes: vec![Note::placed(placement)],
                        stem: StemDirection::Automatic,
                        staff_shift: 0,
                        beams: Vec::new(),
                        flat_beam: false,
                        tuplet_start: rest.tuplet_start,
                        tuplet_stop: rest.tuplet_stop,
                        tuplet_style: rest.tuplet_style,
                        articulations: Vec::new(),
                        directions: rest.directions.clone(),
                        clef_change: rest.clef_change,
                        fermata: rest.fermata,
                        arpeggio: None,
                        tremolo: None,
                        ornament: None,
                        lyrics: Vec::new(),
                        graces: Vec::new(),
                        spaced_when_hidden: true,
                        cue: rest.cue,
                        cue_sounds: false,
                    };
                    fresh.push((at, inserts.len()));
                    entered.push((inserts.len(), at.part, at.staff, (at.measure, onset)));
                    inserts.push(Command::InsertEvent {
                        voice,
                        after: Some(rest.id),
                        event: Event::Chord(chord),
                    });
                    removes.push(Command::RemoveEvent { id: rest.id });
                }
            }
        }

        // A chord with no marker would split the written group it comes back
        // into, so it takes the group's marker and the neighbours are mended.
        // This reads the voice as the whole batch leaves it, since a chord
        // turned into a rest beside it ends the group too.
        let mut beam_sets = Vec::new();
        let mut fresh_left = &fresh[..];
        while let Some(&(first, _)) = fresh_left.first() {
            let in_voice = fresh_left
                .iter()
                .take_while(|(at, _)| {
                    (at.part, at.staff, at.measure, at.voice)
                        == (first.part, first.staff, first.measure, first.voice)
                })
                .count();
            let (group, rest) = fresh_left.split_at(in_voice);
            fresh_left = rest;

            let Some(force) = self.in_force(first.part, first.staff, first.measure) else {
                continue;
            };
            let before = &self.score.parts[first.part].staves[first.staff].measures[first.measure]
                .voices[first.voice]
                .events;
            let mut standing: Vec<Event> = before.clone();
            for (index, event) in standing.iter_mut().enumerate() {
                let here = EventAt {
                    event: index,
                    ..first
                };
                if let Some(&(_, place)) = group.iter().find(|(at, _)| *at == here)
                    && let Command::InsertEvent { event: made, .. } = &inserts[place]
                {
                    *event = made.clone();
                } else if let Event::Chord(chord) = event
                    && targets.contains(&here)
                {
                    *event = Event::Rest(Rest::new(chord.duration));
                }
            }
            let places: Vec<usize> = group.iter().map(|(at, _)| at.event).collect();
            let changed = rejoined_beams(&force.time, before, &mut standing, &places);
            for (&(_, place), &index) in group.iter().zip(&places) {
                if let Command::InsertEvent { event: made, .. } = &mut inserts[place]
                    && let Event::Chord(chord) = &mut standing[index]
                    && let Event::Chord(made) = made
                {
                    made.beams = std::mem::take(&mut chord.beams);
                }
            }
            beam_sets.extend(changed.into_iter().map(|(index, beams)| Command::SetBeams {
                chord: before[index].id(),
                beams,
            }));
        }

        let first_insert = spanner_removals.len();
        let mut commands = spanner_removals;
        commands.extend(inserts);
        commands.extend(removes);
        commands.extend(pair_repairs);
        commands.extend(beam_sets);

        (!commands.is_empty()).then(|| {
            let mut commands = self.mended(commands);
            for (index, ..) in &mut entered {
                *index += first_insert;
            }
            self.entered_under_lines(&mut commands, &entered);
            commands
        })
    }

    /// What one voice loses to a batch of removals: the rests that refill it,
    /// the directions that move off what is gone, and the removals
    /// themselves — sorted into the phase each belongs to in the batch
    /// [`Session::deletion`] assembles, since [`otofu_model::Score::apply_all`]
    /// checks every command against the score as it stands.
    ///
    /// `whole` is the plain event indices a deletion takes out outright,
    /// before a trailing run of plain rests it may pull in with it. `tuplet`
    /// is the tuplet members this same deletion is replacing in place rather
    /// than removing, each with the chord it is replacing.
    ///
    /// A voice where every event is in one of the two, or folded in as a
    /// trailing rest, is emptied rather than partly rewritten: past its first
    /// it disappears outright, and a tuplet member going that way is removed
    /// rather than turned into a rest, since there is no bar left for its
    /// ratio to hold a place in.
    fn plan_voice(
        &self,
        key: (usize, usize, usize, usize),
        whole: &BTreeSet<usize>,
        tuplet: &BTreeMap<usize, Chord>,
    ) -> VoicePlan {
        let (part, staff, measure_index, voice_index) = key;
        let measure = &self.score.parts[part].staves[staff].measures[measure_index];
        let voice = &measure.voices[voice_index];
        let events = &voice.events;
        let time = self
            .in_force(part, staff, measure_index)
            .expect("a located voice sits under a metre in force")
            .time;
        let free = matches!(time, TimeSignature::Free);
        let voice_len = voice.length(&time);
        let voice_ref = VoiceRef {
            measure: measure.id,
            number: voice.number,
        };

        let restful = |idx: usize| match &events[idx] {
            Event::Rest(rest) => {
                rest.visible
                    && !rest.tuplet_start
                    && !rest.tuplet_stop
                    && rest.duration.tuplet().is_none()
            }
            Event::Chord(_) => false,
        };

        // A trailing run of plain rests among what survives `whole` is pulled
        // into the same rewrite, so an edit just before a silent bar's end
        // does not leave two runs of rests where a reader expects one. A
        // tuplet member stops the run rather than being folded through it —
        // selected or not, it keeps its own slot in the bar.
        let mut plain_removed = whole.clone();
        if !free && !plain_removed.is_empty() {
            for idx in (0..events.len()).rev() {
                if plain_removed.contains(&idx) {
                    continue;
                }
                if restful(idx) {
                    plain_removed.insert(idx);
                    continue;
                }
                break;
            }
        }

        // Emptied is decided after that fold, with a selected tuplet member
        // counting the same as a plain one gone: only an untouched survivor —
        // a tuplet rest nobody asked to remove included — blocks it.
        let all_gone =
            (0..events.len()).all(|idx| plain_removed.contains(&idx) || tuplet.contains_key(&idx));
        if all_gone {
            // A voice past the bar's first disappears outright; the first is
            // refilled so the bar it stands in keeps its length. The first is
            // the lowest numbered rather than number 1: MusicXML numbers the
            // voices of a piano's lower staff from 5. `Free` has no length to
            // refill to, so it disappears the same way.
            let past_first = measure
                .voices
                .iter()
                .any(|other| other.number < voice.number && !other.events.is_empty());
            if past_first || free {
                // A change in this voice still governs every voice of the
                // staff from its onset on; dropping it silently along with
                // the voice would switch what a surviving voice reads at and
                // after that moment with nothing shown for it.
                let mut direction_sets = Vec::new();
                let mut onset = Beats::default();
                for event in events {
                    if let Some(clef) = event.clef_change()
                        && let Some(target) =
                            sibling_event_at_onset(measure, voice_index, onset, &time)
                    {
                        direction_sets.push(Command::SetClefChange {
                            event: target,
                            clef: Some(clef),
                        });
                    }
                    onset += event.whole_notes(&time);
                }
                return VoicePlan {
                    directions: direction_sets,
                    removes: events
                        .iter()
                        .map(|event| Command::RemoveEvent { id: event.id() })
                        .collect(),
                    ..VoicePlan::default()
                };
            }
            let mut onset = Beats::default();
            let onto_refill: Vec<Direction> = events
                .iter()
                .flat_map(|event| {
                    let from = onset;
                    onset += event.whole_notes(&time);
                    rehomed(event.directions().to_vec(), from, Beats::default())
                })
                .collect();
            // The clef in force at the end of what is gone is what the
            // refill should read in, so the closest (last) change wins.
            let onto_refill_clef = events.iter().rev().find_map(|event| event.clef_change());
            let is_spacer = events
                .iter()
                .all(|event| matches!(event, Event::Rest(rest) if !rest.visible));
            let mut result: Vec<Event> = time
                .rests(Beats::default(), voice_len)
                .into_iter()
                .map(|duration| Event::Rest(silence_rest(is_spacer, duration)))
                .collect();
            prepend_directions(&mut result, &onto_refill);
            if let Some(clef) = onto_refill_clef
                && let Some(first) = result.first_mut()
            {
                *first.clef_change_mut() = Some(clef);
            }
            if result == *events {
                return VoicePlan::default();
            }
            let anchor = events.last().map(|event| event.id());
            return VoicePlan {
                refill: result
                    .into_iter()
                    .rev()
                    .map(|event| Command::InsertEvent {
                        voice: voice_ref,
                        after: anchor,
                        event,
                    })
                    .collect(),
                removes: events
                    .iter()
                    .map(|event| Command::RemoveEvent { id: event.id() })
                    .collect(),
                ..VoicePlan::default()
            };
        }

        // Not every event goes: a survivor here includes a tuplet member
        // being replaced, since it keeps its slot; only `plain_removed`
        // frees any time to refill.
        let survivors: Vec<usize> = (0..events.len())
            .filter(|idx| !plain_removed.contains(idx))
            .collect();

        // Directions of a removed event move to the next surviving event.
        // Where none follows, they go onto the first refill rest — except
        // under `Free`, which has no refill to hold them, so they go onto the
        // previous surviving event instead; a voice with no survivor in
        // either direction would already have been emptied above. One that
        // lands on a tuplet member being replaced follows it into the rest
        // that member becomes, since a `SetDirections` on a chord this same
        // batch is about to remove would only be thrown away.
        // Onsets in the voice as it stood before this deletion, used below to
        // work out how far a moved direction's offset must shift.
        let mut onset = Beats::default();
        let onsets: Vec<Beats> = events
            .iter()
            .map(|event| {
                let this = onset;
                onset += event.whole_notes(&time);
                this
            })
            .collect();

        // Where each survivor lands once the removed events ahead of it are
        // gone: the removal compacts the voice, so a carried or trailing
        // direction's target onset is this, not the survivor's original one.
        let mut acc = Beats::default();
        let mut survivor_onset: BTreeMap<usize, Beats> = BTreeMap::new();
        for &idx in &survivors {
            survivor_onset.insert(idx, acc);
            acc += events[idx].whole_notes(&time);
        }
        let survivors_len = acc;

        let mut carried: BTreeMap<usize, Vec<Direction>> = BTreeMap::new();
        let mut trailing: BTreeMap<usize, Vec<Direction>> = BTreeMap::new();
        let mut onto_refill: Vec<Direction> = Vec::new();
        for &idx in &plain_removed {
            let directions = events[idx].directions().to_vec();
            if directions.is_empty() {
                continue;
            }
            let from = onsets[idx];
            match survivors.iter().find(|&&later| later > idx) {
                Some(&later) => carried.entry(later).or_default().extend(rehomed(
                    directions,
                    from,
                    survivor_onset[&later],
                )),
                None if free => {
                    if let Some(&earlier) = survivors.iter().rev().find(|&&e| e < idx) {
                        trailing.entry(earlier).or_default().extend(rehomed(
                            directions,
                            from,
                            survivor_onset[&earlier],
                        ));
                    }
                }
                None => onto_refill.extend(rehomed(directions, from, survivors_len)),
            }
        }

        let mut tuplet_rests: BTreeMap<usize, Rest> = tuplet
            .iter()
            .map(|(&idx, chord)| {
                let mut rest = Rest::new(chord.duration);
                rest.tuplet_start = chord.tuplet_start;
                rest.tuplet_stop = chord.tuplet_stop;
                rest.tuplet_style = chord.tuplet_style;
                rest.directions = chord.directions.clone();
                rest.clef_change = chord.clef_change;
                // Unlike a clef change, a fermata belongs to the note being
                // deleted, not to the bar from here on, so it is not carried
                // onto the rest that keeps the tuplet's ratio in place.
                (idx, rest)
            })
            .collect();

        // A clef change is a single fact rather than a list of directions
        // that accumulate, so a survivor already carrying one keeps its own
        // instead of an incoming one overwriting it. Unlike a direction, one
        // with nothing after it under `Free` has no sensible place to travel
        // to and is simply dropped rather than moving backward.
        let mut carried_clef: BTreeMap<usize, Clef> = BTreeMap::new();
        let mut onto_refill_clef: Option<Clef> = None;
        for &idx in &plain_removed {
            let Some(clef) = events[idx].clef_change() else {
                continue;
            };
            match survivors.iter().find(|&&later| later > idx) {
                Some(&later) => {
                    carried_clef.insert(later, clef);
                }
                None if free => {}
                None => onto_refill_clef = Some(clef),
            }
        }

        // A survivor's final directions are what carried in ahead of its own,
        // followed by what trailed in behind them.
        let directions_for = |idx: usize, own: &[Direction]| -> Option<Vec<Direction>> {
            let prepend = carried.get(&idx);
            let append = trailing.get(&idx);
            if prepend.is_none() && append.is_none() {
                return None;
            }
            let mut merged = prepend.cloned().unwrap_or_default();
            merged.extend(own.iter().cloned());
            if let Some(append) = append {
                merged.extend(append.iter().cloned());
            }
            Some(merged)
        };

        let mut direction_sets = Vec::new();
        for &idx in &survivors {
            if let Some(rest) = tuplet_rests.get_mut(&idx) {
                if let Some(merged) = directions_for(idx, &rest.directions) {
                    rest.directions = merged;
                }
                if rest.clef_change.is_none()
                    && let Some(&clef) = carried_clef.get(&idx)
                {
                    rest.clef_change = Some(clef);
                }
                continue;
            }
            if let Some(merged) = directions_for(idx, events[idx].directions()) {
                direction_sets.push(Command::SetDirections {
                    event: events[idx].id(),
                    directions: merged,
                });
            }
            if events[idx].clef_change().is_none()
                && let Some(&clef) = carried_clef.get(&idx)
            {
                direction_sets.push(Command::SetClefChange {
                    event: events[idx].id(),
                    clef: Some(clef),
                });
            }
        }

        let freed_len: Beats = plain_removed
            .iter()
            .map(|&idx| events[idx].whole_notes(&time))
            .sum();
        let refill = if free {
            Vec::new()
        } else {
            time.rests(survivors_len, freed_len)
        };
        let is_spacer = plain_removed
            .iter()
            .all(|&idx| matches!(&events[idx], Event::Rest(rest) if !rest.visible));
        let mut refill_events: Vec<Event> = refill
            .into_iter()
            .map(|duration| Event::Rest(silence_rest(is_spacer, duration)))
            .collect();
        if !free {
            prepend_directions(&mut refill_events, &onto_refill);
        }
        if let Some(clef) = onto_refill_clef
            && let Some(first) = refill_events.first_mut()
        {
            *first.clef_change_mut() = Some(clef);
        }

        let mut result: Vec<Event> = Vec::with_capacity(survivors.len() + refill_events.len());
        for &idx in &survivors {
            if let Some(rest) = tuplet_rests.get(&idx) {
                result.push(Event::Rest(rest.clone()));
                continue;
            }
            let mut event = events[idx].clone();
            if let Some(merged) = directions_for(idx, event.directions()) {
                *event.directions_mut() = merged;
            }
            if event.clef_change().is_none()
                && let Some(&clef) = carried_clef.get(&idx)
            {
                *event.clef_change_mut() = Some(clef);
            }
            result.push(event);
        }
        result.extend(refill_events.iter().cloned());

        if result == *events {
            return VoicePlan::default();
        }

        // What a removed chord left of a written group is a start or an end
        // without its other half. The refill rests only follow the survivors,
        // so the survivors' own ids are all that can need a command.
        let standing: Vec<&Event> = result.iter().collect();
        let mut mended = mended_beams(&standing);
        // One written beam switches a metred bar to written grouping, so
        // mending away the last would make the engraver beam by the metre
        // what the source wrote flagged. A leftover marker is the lesser harm.
        let keeps_written = result
            .iter()
            .zip(&mended)
            .any(|(event, beams)| match event {
                Event::Chord(chord) => !beams.as_ref().unwrap_or(&chord.beams).is_empty(),
                Event::Rest(_) => false,
            });
        if !free && !keeps_written {
            mended.fill(None);
        }
        direction_sets.extend(
            mended
                .into_iter()
                .zip(&survivors)
                .filter_map(|(beams, &idx)| {
                    beams.map(|beams| Command::SetBeams {
                        chord: events[idx].id(),
                        beams,
                    })
                }),
        );

        let anchor = events.last().map(|event| event.id());
        let refill_commands = refill_events
            .into_iter()
            .rev()
            .map(|event| Command::InsertEvent {
                voice: voice_ref,
                after: anchor,
                event,
            })
            .collect();
        // Anchored to the chord each replaces rather than to the voice's own
        // end, so a tuplet member at the tail keeps its place ahead of the
        // refill instead of the refill landing in front of it.
        let tuplet_commands = tuplet
            .iter()
            .map(|(idx, chord)| Command::InsertEvent {
                voice: voice_ref,
                after: Some(chord.id),
                event: Event::Rest(
                    tuplet_rests
                        .remove(idx)
                        .expect("a rest was built above for every tuplet replacement"),
                ),
            })
            .collect();
        let mut removes: Vec<Command> = plain_removed
            .iter()
            .map(|&idx| Command::RemoveEvent {
                id: events[idx].id(),
            })
            .collect();
        removes.extend(
            tuplet
                .values()
                .map(|chord| Command::RemoveEvent { id: chord.id }),
        );

        VoicePlan {
            directions: direction_sets,
            refill: refill_commands,
            tuplet: tuplet_commands,
            removes,
        }
    }

    /// Which piece of written text a source and a role name, if any.
    fn written(&self, id: Id, nth: u16, role: MarkRole) -> Option<Written<'_>> {
        match role {
            MarkRole::Heading if self.score.info.id == id => {
                Written::Credit(credit(&self.score.info, nth)?)
            }
            MarkRole::PartName | MarkRole::GroupName => match self.score.locate(id)? {
                Located::Part { part } => {
                    let part = self.score.parts.get(part)?;
                    Written::Label(parts::field_text(part, nth == Part::ABBREVIATION))
                }
                Located::Group { group } => {
                    let group = self.score.groups.get(group)?;
                    Written::Label(label(&group.name, &group.abbreviation, nth))
                }
                // A short name printed under a change of instrument.
                Located::Measure {
                    part,
                    staff,
                    measure,
                } if role == MarkRole::PartName && nth == Part::ABBREVIATION => {
                    let part = self.score.parts.get(part)?;
                    let held = part.staves.get(staff)?.measures.get(measure)?;
                    let switch = held.attributes.switch.as_ref()?;
                    // Without one of its own, the part's is what is printed.
                    Written::Label(match switch.short {
                        Some(_) => &switch.short,
                        None => parts::field_text(part, true),
                    })
                }
                _ => return None,
            },
            MarkRole::Direction => match &self
                .event_of(id)?
                .directions()
                .get(listed(id, nth, Attached::Direction)?)?
                .kind
            {
                // A dynamic's letters are drawn from the music font, one glyph
                // each, so no field can stand over it.
                DirectionKind::Words { text, .. } | DirectionKind::Rehearsal { text, .. } => {
                    Written::Said(text)
                }
                _ => return None,
            },
            _ => return None,
        }
        .into()
    }

    /// The event an id names, whichever kind it is.
    fn event_of(&self, id: Id) -> Option<&Event> {
        match self.score.locate(id)? {
            Located::Chord(at) | Located::Rest(at) => self.score.event(at),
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
                // Another line is another drum.
                sound: None,
            }),
        }
    }

    /// What moving a selection of notes to new pitches takes, as one batch of
    /// commands.
    ///
    /// For every id that resolves to a note under [`Session::stepped`] —
    /// duplicates read once, a grace note included, anything else dropped —
    /// the batch holds the [`Command::SetPlacement`] that move answers and
    /// the [`Command::SetAccidental`] that clears what was printed beside it,
    /// exactly as [`Session::stepped`] is meant to be used. First in the
    /// batch, before any of that, is a [`Command::RemoveSpanner`] for every
    /// tie broken by the move.
    ///
    /// A tie holds one note into a next of the same pitch, so moving either
    /// end to a different pitch makes it claim something no longer true and
    /// it is removed. The one pairing spared is both ends among `notes`: they
    /// move by the same `steps` in this same call, and the later one takes the
    /// pitch of the one struck, since the key of its own bar may spell the
    /// place it moves to otherwise. A slur's ends are chords rather than
    /// notes, so a note id can never match one and the kind is still checked,
    /// to say so rather than to rely on it.
    ///
    /// The batch ends with the sign of each note such a tie led to, where its
    /// pitch needs one now that it is struck again.
    ///
    /// `None` where nothing would change: `steps` is zero, or no id resolves
    /// to a note.
    pub fn moving(&self, notes: &[Id], steps: i32) -> Option<Vec<Command>> {
        if steps == 0 {
            return None;
        }
        let mut placements: BTreeMap<Id, NotePlacement> = BTreeMap::new();
        for &id in notes {
            if let Some(placement) = self.stepped(id, steps) {
                placements.entry(id).or_insert(placement);
            }
        }
        if placements.is_empty() {
            return None;
        }

        let mut spanner_removals = Vec::new();
        let mut tied_from = HashMap::new();
        for part in &self.score.parts {
            for spanner in &part.spanners {
                if spanner.kind != SpannerKind::Tie {
                    continue;
                }
                let (from, to) = (spanner.from, spanner.to);
                if placements.contains_key(&from) != placements.contains_key(&to) {
                    spanner_removals.push(Command::RemoveSpanner { id: spanner.id });
                } else if placements.contains_key(&from)
                    // Ends written apart, as an enharmonic tie is, stay apart.
                    && self.score.note(from).map(|note| note.placement)
                        == self.score.note(to).map(|note| note.placement)
                {
                    tied_from.insert(to, from);
                }
            }
        }
        for &to in tied_from.keys() {
            let mut struck = to;
            // Guards against a file whose ties run in a circle.
            let mut seen = HashSet::from([struck]);
            while let Some(&from) = tied_from.get(&struck)
                && seen.insert(from)
            {
                struck = from;
            }
            placements.insert(to, placements[&struck]);
        }

        let mut commands = spanner_removals;
        for (note, placement) in placements {
            commands.push(Command::SetPlacement { note, placement });
            commands.push(Command::SetAccidental {
                note,
                accidental: None,
            });
        }
        Some(self.mended(commands))
    }

    /// What moving rests `steps` lines and spaces takes, upwards for a
    /// positive number. Each starts from where it is drawn, so that the first
    /// step from the engraver's own place does not jump, and states that place
    /// from then on.
    ///
    /// Rests drawn as one move as one. A rest with no mark of its own, as in a
    /// gathered rest, is left alone, and so is one a step would take out of
    /// reach of the staff.
    ///
    /// `None` where nothing would change.
    pub fn rest_moving(&self, rests: &[Id], steps: i32) -> Option<Vec<Command>> {
        if steps == 0 {
            return None;
        }
        let mut commands = Vec::new();
        for (at, group) in self.rests_held(rests) {
            // The one that carries the mark: in a bar of slashes, which leaves
            // the first voice unprinted, not the first of the group.
            let Some((rest, from)) = group
                .iter()
                .find_map(|rest| Some((rest, self.drawn_position(rest.id, at)?)))
            else {
                continue;
            };
            let to = from.saturating_add(steps);
            let out = |position: i32| position.saturating_sub(staffpos::MIDDLE_POSITION).abs();
            // A file may state a place further out, which can still come back.
            if out(to) > REST_REACH && out(to) > out(from) {
                continue;
            }
            let Some(mut clef) = self
                .onset_of(at)
                .and_then(|onset| self.clef_at(at.part, at.staff, at.measure, onset))
            else {
                continue;
            };
            // As the engraver reads a rest there, where there are no pitches.
            if clef.shape == ClefShape::Percussion {
                clef = Clef::TREBLE;
            }
            let diatonic = to + clef.bottom_line_position();
            commands.push(Command::SetRestPosition {
                rest: rest.id,
                position: Some((
                    Step::from_diatonic_index(diatonic),
                    diatonic.div_euclid(7) as i8,
                )),
            });
        }
        (!commands.is_empty()).then_some(commands)
    }

    /// What puts the held rests back where the engraver has them, with those
    /// drawn as one with them: a place any of them states would hold the mark.
    ///
    /// `None` where none of these states a place.
    pub fn rest_auto(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let commands: Vec<Command> = self
            .rests_held(ids)
            .into_iter()
            .flat_map(|(_, group)| group)
            .filter(|rest| rest.position.is_some())
            .map(|rest| Command::SetRestPosition {
                rest: rest.id,
                position: None,
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// Each held rest, with where it stands and the rests drawn as one with it,
    /// it among them and in voice order; every such group once.
    ///
    /// Rests are drawn as one, as the engraver tells it, where the visible ones
    /// of a bar that start together are several and all as long.
    fn rests_held(&self, ids: &[Id]) -> Vec<(EventAt, Vec<&Rest>)> {
        let held = self.held(ids).rests;
        if held.is_empty() {
            return Vec::new();
        }
        let places = places(&self.score);
        let mut seen = HashSet::new();
        held.iter()
            .filter_map(|id| {
                let at = *places.get(id)?;
                let Event::Rest(rest) = self.score.event(at)? else {
                    return None;
                };
                let measure = &self.score.parts[at.part].staves[at.staff].measures[at.measure];
                let mut group = vec![rest];
                if rest.visible && measure.voices.len() > 1 {
                    let time = self.in_force(at.part, at.staff, at.measure)?.time;
                    let onset = self.onset_of(at)?;
                    let together: Vec<&Rest> = measure
                        .voices
                        .iter()
                        .filter_map(|voice| {
                            let mut next = Beats::default();
                            voice.events.iter().find_map(|event| {
                                let start = next;
                                next += event.whole_notes(&time);
                                match event {
                                    Event::Rest(other) if other.visible && start == onset => {
                                        Some(other)
                                    }
                                    _ => None,
                                }
                            })
                        })
                        .collect();
                    if together.len() > 1
                        && together.iter().all(|other| other.duration == rest.duration)
                    {
                        group = together;
                    }
                }
                seen.insert(group[0].id).then_some((at, group))
            })
            .collect()
    }

    /// The line or space the rest `rest`, at `at`, is drawn on, printed or
    /// grey, counted from the staff's bottom line. `None` where it has no mark
    /// of its own.
    fn drawn_position(&self, rest: Id, at: EventAt) -> Option<i32> {
        self.layout
            .pages
            .iter()
            .enumerate()
            .find_map(|(number, page)| {
                page.systems
                    .iter()
                    .flat_map(|system| &system.staves)
                    .filter(|staff| staff.part == at.part && staff.staff == at.staff)
                    .find_map(|staff| {
                        let drawn = staff
                            .measures
                            .iter()
                            .find(|drawn| drawn.index == at.measure)?;
                        let mut marks = drawn.marks.iter().chain(self.faint_marks(number));
                        marks.find_map(|mark| match &mark.kind {
                            // The count over a gathered rest has the same role
                            // and names the first of its rests.
                            MarkKind::Glyph(glyph)
                                if glyph.role == MarkRole::Rest
                                    && glyph.glyph.starts_with("rest")
                                    && mark.source.is_some_and(|source| source.id == rest) =>
                            {
                                let below_top = ((glyph.position.y - staff.top) * 2.0).round();
                                Some(staffpos::TOP_POSITION - below_top as i32)
                            }
                            _ => None,
                        })
                    })
            })
    }

    /// What a selection resolves to, for a front end to gate its menus, its
    /// palette and its hints on.
    ///
    /// An id that names nothing a gesture touches is dropped.
    pub fn held(&self, ids: &[Id]) -> Held {
        enum Kind {
            Note { chord: Id },
            GraceNote { group: Id },
            Chord,
            Grace,
            Rest,
            Curve,
            Line,
        }

        // Looked up in one pass over the score: front ends ask on every frame,
        // and a block of bars holds too many ids to search for one at a time.
        let wanted: HashSet<Id> = ids.iter().copied().collect();
        let mut kinds: HashMap<Id, Kind> = HashMap::new();
        let mut found = |id: Id, kind: Kind| {
            if wanted.contains(&id) {
                kinds.insert(id, kind);
            }
        };
        for event in self
            .score
            .parts
            .iter()
            .filter(|_| !wanted.is_empty())
            .flat_map(|part| &part.staves)
            .flat_map(|staff| &staff.measures)
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
        {
            match event {
                Event::Chord(chord) => {
                    found(chord.id, Kind::Chord);
                    for held in &chord.notes {
                        found(held.id, Kind::Note { chord: chord.id });
                    }
                    for group in &chord.graces {
                        found(group.id, Kind::Grace);
                        for held in &group.notes {
                            found(held.id, Kind::GraceNote { group: group.id });
                        }
                    }
                }
                Event::Rest(rest) => found(rest.id, Kind::Rest),
            }
        }
        for curve in self.curves().filter(|_| !wanted.is_empty()) {
            found(curve.id, Kind::Curve);
        }
        for line in self.lines().filter(|_| !wanted.is_empty()) {
            found(line.id, Kind::Line);
        }

        let mut held = Held::default();
        let mut seen = HashSet::new();
        let mut once = |list: &mut Vec<Id>, id: Id| {
            if seen.insert(id) {
                list.push(id);
            }
        };
        for &id in ids {
            match kinds.get(&id) {
                Some(Kind::Note { chord }) => {
                    once(&mut held.notes, id);
                    once(&mut held.chords, *chord);
                }
                Some(Kind::GraceNote { group }) => {
                    once(&mut held.notes, id);
                    once(&mut held.graces, *group);
                }
                Some(Kind::Chord) => once(&mut held.chords, id),
                Some(Kind::Grace) => once(&mut held.graces, id),
                Some(Kind::Rest) => once(&mut held.rests, id),
                Some(Kind::Curve) => once(&mut held.curves, id),
                Some(Kind::Line) => once(&mut held.lines, id),
                None => {}
            }
        }
        held
    }

    /// What setting an accidental on a selection takes, as one batch.
    ///
    /// Every held note is given the sign's alteration on its own step and
    /// octave and prints the sign. Where every one of them already prints it,
    /// it comes off and the note is altered as it then reads: Finale's own
    /// toggle, so a misplaced sharp comes off with the key that put it there
    /// rather than a separate one. Notes tied together sound as one, so a held
    /// note stands for its whole chain, of which only the first prints a sign.
    /// An unpitched note takes the sign alone.
    ///
    /// Other notes keep their pitch: their signs are added or removed where
    /// this changes whether one is needed.
    ///
    /// `None` where nothing would change.
    pub fn accidental_toggle(&self, ids: &[Id], accidental: Accidental) -> Option<Vec<Command>> {
        let mut tied_from: HashMap<Id, Id> = HashMap::new();
        let mut tied_to: HashMap<Id, Id> = HashMap::new();
        for spanner in self.score.parts.iter().flat_map(|part| &part.spanners) {
            if spanner.kind == SpannerKind::Tie {
                tied_from.insert(spanner.to, spanner.from);
                tied_to.insert(spanner.from, spanner.to);
            }
        }
        // Looked up in one pass: a block of bars holds too many notes to
        // search for one at a time.
        let mut written: HashMap<Id, (usize, usize, &Note)> = HashMap::new();
        for (part, held) in self.score.parts.iter().enumerate() {
            for (staff, held) in held.staves.iter().enumerate() {
                for note in held.measures.iter().flat_map(notes_of) {
                    written.insert(note.id, (part, staff, note));
                }
            }
        }

        // Every note to alter, under the first of its chain of ties.
        let mut chains: HashMap<Id, Id> = HashMap::new();
        let mut staves = BTreeSet::new();
        let mut printed = true;
        for held in self.held(ids).notes {
            let pitched = written
                .get(&held)
                .is_some_and(|(_, _, note)| note.pitch().is_some());
            let mut first = held;
            if pitched {
                // Guards against a file whose ties run in a circle.
                let mut seen = HashSet::from([first]);
                while let Some(&from) = tied_from.get(&first)
                    && seen.insert(from)
                {
                    first = from;
                }
            }
            printed &= written
                .get(&first)
                .is_some_and(|(_, _, note)| note.accidental == Some(accidental));
            let mut next = Some(first);
            while let Some(id) = next
                && let Some(&(part, staff, _)) = written.get(&id)
                && chains.insert(id, first).is_none()
            {
                staves.insert((part, staff));
                next = tied_to.get(&id).copied().filter(|_| pitched);
            }
        }
        let wanted = (!printed).then_some(accidental);

        // Signs hold to the barline, so no other bar can change.
        let mut bars = BTreeSet::new();
        let mut tied = HashSet::new();
        for (part, staff) in staves {
            let (arrived, measures) = sign_context(&self.score, part, staff);
            tied.extend(arrived);
            bars.extend(
                measures
                    .enumerate()
                    .filter(|(_, (measure, _, _))| {
                        notes_of(measure).any(|note| chains.contains_key(&note.id))
                    })
                    .map(|(index, _)| (part, index)),
            );
        }
        // Every staff of those parts, since a chord drawn on another staff is
        // read by that staff's key and notes.
        let held: HashMap<usize, Vec<Vec<_>>> = bars
            .iter()
            .map(|&(part, _)| {
                let staves = (0..self.score.parts[part].staves.len())
                    .map(|staff| sign_context(&self.score, part, staff).1.collect())
                    .collect();
                (part, staves)
            })
            .collect();
        // A tie may lead to a staff above, so a chain begins in the earliest
        // measure rather than on the first staff.
        let bars: Vec<Vec<_>> = bars
            .iter()
            .map(|&(part, index)| {
                held[&part]
                    .iter()
                    .filter_map(|staff| staff.get(index))
                    .collect()
            })
            .collect();
        // What each chain reads as with no sign, taken where it begins.
        let mut read: HashMap<Id, i8> = HashMap::new();
        if wanted.is_none() {
            for bar in &bars {
                let mut measures: Vec<Measure> = bar.iter().map(|held| held.0.clone()).collect();
                let force = bar.iter().map(|(_, key, time)| (key, time));
                let staves = &mut bar_staves(&mut measures, force);
                read_bar_through(staves, &tied, |note, _, in_force| {
                    if let Some(first) = chains.get(&note.id)
                        && let NotePlacement::Pitched(pitch) = &mut note.placement
                    {
                        if *first == note.id {
                            read.insert(note.id, in_force);
                        }
                        if let Some(&alter) = read.get(first) {
                            pitch.alter_quarters = alter;
                        }
                    }
                });
            }
        }

        let mut commands = Vec::new();
        let form = self.quarter_form();
        for bar in bars {
            let mut after: Vec<Measure> = bar.iter().map(|held| held.0.clone()).collect();
            let force = bar.iter().map(|(_, key, time)| (key, time));
            read_bar_through(&mut bar_staves(&mut after, force), &tied, |note, _, _| {
                if let Some(first) = chains.get(&note.id)
                    && let NotePlacement::Pitched(pitch) = &mut note.placement
                {
                    let alter = match wanted {
                        Some(sign) => Some(sign.quarters()),
                        None => read.get(first).copied(),
                    };
                    pitch.alter_quarters = alter.unwrap_or(pitch.alter_quarters);
                }
            });
            let needed_before = needed(
                bar.iter().map(|(measure, key, time)| (*measure, key, time)),
                &tied,
                form,
            );
            let needed_after = needed(
                after
                    .iter()
                    .zip(&bar)
                    .map(|(measure, (_, key, time))| (measure, key, time)),
                &tied,
                form,
            );

            for (note, altered) in bar
                .iter()
                .flat_map(|(measure, _, _)| notes_of(measure))
                .zip(after.iter().flat_map(notes_of))
            {
                let before = needed_before.get(&note.id).copied().flatten();
                let now = needed_after.get(&note.id).copied().flatten();
                let sign = match chains.get(&note.id) {
                    // With the sign off, a note after a tie over the barline
                    // still has to say what it now is. A drum keeps the sign
                    // it had there, so takes none.
                    Some(&first) if first == note.id => wanted.or_else(|| altered.pitch().and(now)),
                    Some(_) => None,
                    None => match (before, now) {
                        (None, Some(needed)) => note.accidental.or(Some(needed)),
                        (Some(_), None) => None,
                        // Courtesy signs stay.
                        _ => note.accidental,
                    },
                };
                if altered.placement != note.placement {
                    commands.push(Command::SetPlacement {
                        note: note.id,
                        placement: altered.placement,
                    });
                }
                if sign != note.accidental {
                    commands.push(Command::SetAccidental {
                        note: note.id,
                        accidental: sign,
                    });
                }
            }
        }
        (!commands.is_empty()).then_some(commands)
    }

    /// What dotting a selection takes, as one batch.
    ///
    /// The dots go on the held chords with a written duration, or, where no
    /// chord is held, on the held rests with one: a rest beside a chord is not
    /// dotted, since a dot on selected bars would then mostly be refused.
    ///
    /// `dots` is 1 for the key and 2 for the menu item. With 1 the first of
    /// those decides for all of them, the same rule as the stem, for the same
    /// reason: they take one dot if it has none and lose their dots otherwise.
    /// With 2 they take two, or lose them where all have two, which is what
    /// the menu ticks. The key does not cycle 0, 1, 2, which would make taking
    /// a dot off, the common case, cost two presses. A whole-measure rest and a
    /// captured length have no value to dot, and a chord keeps its value and
    /// its tuplet.
    ///
    /// An empty batch where nothing held has a value to dot, and a refusal
    /// where a measure or a tuplet cannot take the change.
    pub fn dot_toggle(&self, ids: &[Id], dots: u8) -> Result<Vec<Command>, RhythmRefusal> {
        let written = dottable(&self.held_events(ids));
        let Some(&(_, _, first, _)) = written.first() else {
            return Ok(Vec::new());
        };
        let off = if dots == 1 {
            first != 0
        } else {
            written.iter().all(|&(_, _, had, _)| had == dots)
        };
        let dots = if off { 0 } else { dots };
        // A rest that is or will be dotted must not give up its room to a push
        // from another, even where it already has the dots asked for.
        let held: HashSet<Id> = written
            .iter()
            .filter(|&&(_, _, had, _)| had != 0 || dots != 0)
            .map(|&(event, ..)| event)
            .collect();
        let changes: Vec<(Id, Duration)> = written
            .into_iter()
            .filter(|&(_, _, had, _)| had != dots)
            .map(|(event, value, _, tuplet)| {
                (
                    event,
                    Duration::Written {
                        value,
                        dots,
                        tuplet,
                    },
                )
            })
            .collect();
        self.resized(&changes, &held)
    }

    /// What flipping a selection's stems takes, as one batch.
    ///
    /// Every held chord's stem goes to the direction opposite the first
    /// chord's, all to the one that first leaves: flipping each from its own
    /// would scatter a selection rather than settle it.
    ///
    /// [`StemDirection::Automatic`] names no direction until the engraver draws
    /// one, so the direction to flip away from is read off the drawn stem in
    /// the layout rather than off the stored value.
    ///
    /// `None` where the first chord's stem is `None`, or `Automatic` over a
    /// chord that draws no stem at all (a whole note).
    pub fn stem_flip(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let chords = self.held(ids).chords;
        let Reading::Chord { stem, .. } = self.read(*chords.first()?)? else {
            return None;
        };
        let wanted = match stem {
            StemDirection::Up => StemDirection::Down,
            StemDirection::Down => StemDirection::Up,
            StemDirection::None => return None,
            StemDirection::Automatic => {
                let source = Some(Source::new(chords[0]));
                // The stem and the chord's ledger lines share one source, so
                // the line marked as a stem is the one to read. It is drawn
                // from the notehead out: a tip above the root is a stem up.
                let (from, to) = self
                    .layout
                    .pages
                    .iter()
                    .flat_map(Layout::page_marks)
                    .filter(|mark| mark.source == source)
                    .find_map(|mark| match &mark.kind {
                        MarkKind::Line(line) if line.role == MarkRole::Stem => {
                            Some((line.from, line.to))
                        }
                        _ => None,
                    })?;
                if to.y < from.y {
                    StemDirection::Down
                } else {
                    StemDirection::Up
                }
            }
        };
        self.stemming(&chords, wanted)
    }

    /// What setting a selection's stems back to automatic takes, rather than
    /// round to whatever [`Session::stem_flip`] would go to next.
    ///
    /// `None` where no held chord has a stem set.
    pub fn stem_auto(&self, ids: &[Id]) -> Option<Vec<Command>> {
        self.stemming(&self.held(ids).chords, StemDirection::Automatic)
    }

    /// `SetStem` to `wanted` on each of `chords` not already there.
    fn stemming(&self, chords: &[Id], wanted: StemDirection) -> Option<Vec<Command>> {
        let commands: Vec<Command> = chords
            .iter()
            .filter(|&&chord| {
                matches!(self.read(chord), Some(Reading::Chord { stem, .. }) if stem != wanted)
            })
            .map(|&chord| Command::SetStem {
                chord,
                stem: wanted,
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// What giving every held note the notehead `head` takes, as one batch: a
    /// pick rather than a cycle, so each note starts from whatever it was.
    /// Another head on a drum's line is another drum, so the sound its source
    /// gave it goes.
    ///
    /// `None` where no held note would change.
    pub fn reheading(&self, ids: &[Id], head: NoteheadShape) -> Option<Vec<Command>> {
        let commands: Vec<Command> = self
            .held(ids)
            .notes
            .into_iter()
            .filter(|&note| self.score.note(note).is_some_and(|note| note.head != head))
            .flat_map(|note| {
                let silenced = match self.score.note(note).map(|note| note.placement) {
                    Some(NotePlacement::Unpitched {
                        display,
                        sound: Some(_),
                    }) => Some(Command::SetPlacement {
                        note,
                        placement: NotePlacement::Unpitched {
                            display,
                            sound: None,
                        },
                    }),
                    _ => None,
                };
                [Some(Command::SetNotehead { note, head }), silenced]
            })
            .flatten()
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// The held chords, then the held rests, as the events they are.
    fn held_events(&self, ids: &[Id]) -> Vec<&Event> {
        let held = self.held(ids);
        held.chords
            .into_iter()
            .chain(held.rests)
            .filter_map(|id| self.event_of(id))
            .collect()
    }

    /// What is held on the top held staff of each part: its chords, or its
    /// rests where no chord is held there, each under its voice number and
    /// place.
    fn top_held(&self, ids: &[Id]) -> Vec<BTreeMap<(u8, EventAt), Id>> {
        let holds = self.held(ids);
        let places = places(&self.score);
        // Ordered so that the first group of a part is that of its top staff,
        // its chords before its rests.
        type Groups = BTreeMap<(usize, bool), BTreeMap<(u8, EventAt), Id>>;
        let mut parts: BTreeMap<usize, Groups> = BTreeMap::new();
        let chords = holds.chords.iter().map(|&id| (id, false));
        for (id, rest) in chords.chain(holds.rests.iter().map(|&id| (id, true))) {
            let Some(&at) = places.get(&id) else {
                continue;
            };
            let measure = &self.score.parts[at.part].staves[at.staff].measures[at.measure];
            parts
                .entry(at.part)
                .or_default()
                .entry((at.staff, rest))
                .or_default()
                .insert((measure.voices[at.voice].number, at), id);
        }
        parts
            .into_values()
            .filter_map(|groups| groups.into_values().next())
            .collect()
    }

    /// What Shift-click takes in entry mode: the note at `point` added to the
    /// chord nearest it in `voice`, or in the bar's first voice. It joins that
    /// chord alone, not the ones tied to it, and unlike other entries
    /// [`Entry::entered`] names only the new note.
    ///
    /// On a percussion staff the note is unpitched and names no drum, as a
    /// clicked one is.
    ///
    /// `None` where the point is off every staff, where the voice is not in the
    /// bar, where what is nearest is a rest or a chord drawn on another staff,
    /// or where the chord already has a note on that line or space.
    pub fn chording(&self, page: usize, point: Point, voice: Option<u8>) -> Option<Entry> {
        let spot = self.spot(page, point)?;
        let staff = self.score.parts.get(spot.part)?.staves.get(spot.staff)?;
        let voices = &staff.measures.get(spot.measure)?.voices;
        let time = self.in_force(spot.part, spot.staff, spot.measure)?.time;
        let wanted = pointed(spot);
        let gap = |onset: Beats| (as_length(onset) - wanted).abs();
        // `min_by` answers the first of equals, so the earlier one.
        let (onset, event) = voice_of(voices, voice)?
            .events
            .iter()
            .scan(Beats::default(), |end, event| {
                let onset = *end;
                *end += event.whole_notes(&time);
                Some((onset, event))
            })
            .min_by(|(a, _), (b, _)| gap(*a).total_cmp(&gap(*b)))?;
        let Event::Chord(chord) = event else {
            return None;
        };
        // Drawn on another staff than the one clicked.
        if chord.staff_shift != 0 {
            return None;
        }
        // Read at the chord, not at the point: a clef or an octave line
        // starting between the two would put the note on another line.
        let note = Note::placed(self.placement_at(Spot {
            before: onset,
            ..spot
        })?);
        let line = staffpos::diatonic(&note);
        if chord
            .notes
            .iter()
            .any(|held| staffpos::diatonic(held) == line)
        {
            return None;
        }
        let addition = self.chord_addition(std::slice::from_ref(chord), &note);
        Some(Entry {
            onset,
            commands: addition.commands,
            entered: addition.added,
        })
    }

    /// Puts a comma after every held chord that has no breath mark, in place
    /// of a caesura, since the engraver draws only the first mark that follows
    /// a note. Takes the breath marks off where every held chord has one.
    ///
    /// `None` where nothing would change.
    pub fn breath_toggle(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let chords: Vec<&Chord> = self
            .held_events(ids)
            .into_iter()
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(chord),
                Event::Rest(_) => None,
            })
            .collect();
        let is_breath = |mark: &Articulation| matches!(mark, Articulation::BreathMark(_));
        let take_off = !chords.is_empty()
            && chords
                .iter()
                .all(|chord| chord.articulations.iter().any(is_breath));
        let commands: Vec<Command> = chords
            .into_iter()
            .filter_map(|chord| {
                let mut articulations = chord.articulations.clone();
                if take_off {
                    articulations.retain(|mark| !is_breath(mark));
                } else if articulations.iter().any(is_breath) {
                    return None;
                } else {
                    articulations.retain(|mark| !mark.follows_the_note());
                    articulations.push(Articulation::BreathMark(BreathShape::Comma));
                }
                Some(Command::SetArticulations {
                    chord: chord.id,
                    articulations,
                })
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// Where a new dynamic goes, one event for each part: the earliest of
    /// what [`Session::top_held`] answers. Of those starting together, one
    /// with a dynamic comes before one without, then the lowest voice. With
    /// each is the place of its dynamic among its directions.
    fn dynamic_targets(&self, ids: &[Id]) -> Vec<(Id, Option<usize>)> {
        self.top_held(ids)
            .into_iter()
            .filter_map(|events| {
                // Onsets are worked out in the first held bar alone.
                let bar = events.keys().map(|&(_, at)| at.measure).min()?;
                events
                    .into_iter()
                    .filter(|&((_, at), _)| at.measure == bar)
                    .filter_map(|((voice, at), id)| {
                        let dynamic = self
                            .score
                            .event(at)?
                            .directions()
                            .iter()
                            .position(is_dynamic);
                        Some(((self.onset_of(at)?, dynamic.is_none(), voice), id, dynamic))
                    })
                    .min_by_key(|&(order, ..)| order)
                    .map(|(_, id, dynamic)| (id, dynamic))
            })
            .collect()
    }

    /// Writes the dynamic `text` over what is held, once for each part on its
    /// top held staff: on the first held chord, or rest where no chord is held.
    /// A dynamic already there takes the text and keeps everything else about
    /// it. No text takes the dynamics off every held chord and rest.
    ///
    /// With marks alone held, one or more of them a dynamic, those dynamics
    /// are set or taken off instead.
    ///
    /// `None` where nothing would change.
    pub fn dynamic_set(&self, held: &[Source], text: Option<&str>) -> Option<Vec<Command>> {
        // The directions to change, by event. An event with none gets one.
        let mut changes: BTreeMap<Id, BTreeSet<usize>> = BTreeMap::new();
        if held.iter().all(|source| source.attachment().is_some()) {
            for source in held {
                if let Some((Attached::Direction, index)) = source.attachment()
                    && self
                        .event_of(source.id)
                        .and_then(|event| event.directions().get(index))
                        .is_some_and(is_dynamic)
                {
                    changes.entry(source.id).or_default().insert(index);
                }
            }
        }
        if changes.is_empty() {
            let ids: Vec<Id> = held.iter().map(|source| source.id).collect();
            if text.is_some() {
                for (event, dynamic) in self.dynamic_targets(&ids) {
                    changes.entry(event).or_default().extend(dynamic);
                }
            } else {
                for event in self.held_events(&ids) {
                    let dynamics = event
                        .directions()
                        .iter()
                        .enumerate()
                        .filter(|(_, direction)| is_dynamic(direction))
                        .map(|(index, _)| index);
                    changes.insert(event.id(), dynamics.collect());
                }
            }
        }

        let commands: Vec<Command> = changes
            .into_iter()
            .filter_map(|(event, indices)| {
                let had = self.event_of(event)?.directions();
                let mut directions: Vec<Direction> = had
                    .iter()
                    .enumerate()
                    .filter_map(|(index, direction)| {
                        if !indices.contains(&index) {
                            return Some(direction.clone());
                        }
                        text.map(|text| Direction {
                            kind: DirectionKind::Dynamic(text.to_owned()),
                            ..direction.clone()
                        })
                    })
                    .collect();
                if let Some(text) = text
                    && indices.is_empty()
                {
                    directions.push(Direction {
                        kind: DirectionKind::Dynamic(text.to_owned()),
                        placement: None,
                        source_height: None,
                        offset: Beats::from_integer(0),
                        shift: 0,
                        align: None,
                    });
                }
                (directions != had).then_some(Command::SetDirections { event, directions })
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// Puts `mark` on every held chord that lacks it, or takes it off where
    /// every one has it. It takes the place of the marks it cannot stand with,
    /// those of its set: the short notes, the accents, stress and unstress,
    /// the bowings, the plus and the rings of open and half stopped, the two
    /// tonguings, the slides into a note, and the slides out of it in any
    /// length. A mark of no set stands with any.
    ///
    /// `None` where nothing would change.
    pub fn articulation_toggle(&self, ids: &[Id], mark: Articulation) -> Option<Vec<Command>> {
        self.articulations_toggled(ids, mark, |held, mark| held == mark)
    }

    /// What choosing a mark in a menu takes: as
    /// [`Session::articulation_toggle`], but a curve beside the head counts in
    /// any length, since the menu has one item for it. Where every held chord
    /// has it, all lose it; else those without it get the one given.
    pub fn articulation_menu_toggle(&self, ids: &[Id], mark: Articulation) -> Option<Vec<Command>> {
        self.articulations_toggled(ids, mark, same_menu_item)
    }

    /// [`Session::articulation_toggle`], `same` saying whether a mark a chord
    /// holds counts as the one asked for.
    fn articulations_toggled(
        &self,
        ids: &[Id],
        mark: Articulation,
        same: fn(Articulation, Articulation) -> bool,
    ) -> Option<Vec<Command>> {
        use Articulation as A;
        // Marks are stored from the note outwards.
        let rank = |mark: Articulation| match mark {
            A::Staccato | A::Staccatissimo | A::Spiccato => 0,
            A::Tenuto => 1,
            A::Accent | A::Marcato | A::SoftAccent | A::Stress | A::Unstress => 2,
            A::Harmonic
            | A::OpenString
            | A::ThumbPosition
            | A::SnapPizzicato
            | A::Fingernails
            | A::Stopped
            | A::HalfStopped
            | A::Open
            | A::DoubleTongue
            | A::TripleTongue => 3,
            A::UpBow | A::DownBow => 4,
            // The slides stand last but for a breath, in the order of the
            // note: a cut note that is joined again lists them the same.
            A::Scoop | A::Plop => 5,
            A::Doit(_) | A::Falloff(_) => 6,
            A::BreathMark(_) | A::Caesura(_) => 7,
        };
        use SlideLength::{Long, Medium, Short};
        let sets: [&[Articulation]; 8] = [
            &[A::Staccato, A::Staccatissimo, A::Spiccato],
            &[A::Accent, A::Marcato, A::SoftAccent],
            &[A::Stress, A::Unstress],
            &[A::UpBow, A::DownBow],
            &[A::Stopped, A::HalfStopped, A::Open],
            &[A::DoubleTongue, A::TripleTongue],
            &[A::Scoop, A::Plop],
            &[
                A::Doit(Short),
                A::Doit(Medium),
                A::Doit(Long),
                A::Falloff(Short),
                A::Falloff(Medium),
                A::Falloff(Long),
            ],
        ];
        let replaced = sets
            .into_iter()
            .find(|set| set.contains(&mark))
            .unwrap_or_default();
        let chords: Vec<&Chord> = self
            .held_events(ids)
            .into_iter()
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(chord),
                Event::Rest(_) => None,
            })
            .collect();
        let has = |chord: &Chord| chord.articulations.iter().any(|&held| same(held, mark));
        let take_off = chords.iter().all(|chord| has(chord));
        let commands: Vec<Command> = chords
            .into_iter()
            .filter_map(|chord| {
                let mut articulations = chord.articulations.clone();
                if take_off {
                    articulations.retain(|&held| !same(held, mark));
                } else if has(chord) {
                    return None;
                } else {
                    articulations.retain(|held| !replaced.contains(held));
                    let at = articulations
                        .iter()
                        .position(|&held| rank(held) > rank(mark))
                        .unwrap_or(articulations.len());
                    articulations.insert(at, mark);
                }
                Some(Command::SetArticulations {
                    chord: chord.id,
                    articulations,
                })
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// The chords at `places`, each with whether it is one of a two-note
    /// tremolo.
    fn chords_at<'a>(
        &'a self,
        places: &'a BTreeSet<EventAt>,
    ) -> impl Iterator<Item = (&'a Chord, bool)> {
        places.iter().filter_map(|&at| {
            let Event::Chord(chord) = self.score.event(at)? else {
                return None;
            };
            let voice =
                &self.score.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice];
            Some((chord, voice.tremolo_pair_of(at.event).is_some()))
        })
    }

    /// Puts `mark` on every held chord that can have it, or takes it off where
    /// all have it. It takes the place of the mark it cannot stand with: a
    /// caesura that of a breath mark, an ornament, arpeggio or tremolo that of
    /// another. An ornament changed to another kind keeps its side and signs.
    ///
    /// `None` where nothing would change.
    pub fn chord_mark_toggle(&self, ids: &[Id], mark: ChordMark) -> Option<Vec<Command>> {
        let places = self.held_places(ids);
        let chords: Vec<(&Chord, bool)> = self
            .chords_at(&places)
            .filter_map(|(chord, paired)| Some((chord, mark.on(chord, paired)?)))
            .collect();
        let take_off = chords.iter().all(|&(_, has)| has);
        let commands: Vec<Command> = chords
            .into_iter()
            .filter(|&(_, has)| take_off || !has)
            .map(|(chord, _)| match mark {
                ChordMark::Caesura => {
                    let mut articulations = chord.articulations.clone();
                    if take_off {
                        articulations.retain(|held| !is_caesura(held));
                    } else {
                        articulations.retain(|held| !held.follows_the_note());
                        articulations.push(Articulation::Caesura(CaesuraShape::Normal));
                    }
                    Command::SetArticulations {
                        chord: chord.id,
                        articulations,
                    }
                }
                ChordMark::Ornament(kind) => Command::SetOrnament {
                    chord: chord.id,
                    ornament: (!take_off).then(|| Ornament {
                        kind,
                        ..chord.ornament.unwrap_or(Ornament::new(kind))
                    }),
                },
                ChordMark::Arpeggio(arpeggio) => Command::SetArpeggio {
                    chord: chord.id,
                    arpeggio: (!take_off).then_some(arpeggio),
                },
                ChordMark::Tremolo(strokes) => Command::SetTremolo {
                    chord: chord.id,
                    tremolo: (!take_off).then(|| Tremolo::single(strokes)),
                },
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// The held chords as two-note tremolos, each with the strokes it has if
    /// it is one already: the pairs they belong to, and the others two by two.
    /// `None` unless all of what is held goes into such pairs.
    fn tremolo_pairs(&self, ids: &[Id]) -> Option<Vec<([&Chord; 2], Option<u8>)>> {
        // A grace is held apart from its chord, so it has no place below.
        if !self.held(ids).graces.is_empty() {
            return None;
        }
        let tied: HashSet<Id> = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .filter(|spanner| spanner.kind == SpannerKind::Tie)
            .flat_map(|spanner| [spanner.from, spanner.to])
            .collect();
        // In the order of the music, so that the two of a pair come together.
        let mut places = self.held_places(ids).into_iter().peekable();
        let mut pairs = Vec::new();
        while let Some(at) = places.next() {
            let voice =
                &self.score.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice];
            let chord = |index: usize| match voice.events.get(index) {
                Some(Event::Chord(chord)) => Some(chord),
                _ => None,
            };
            if let Some((first, second)) = voice.tremolo_pair_of(at.event) {
                places.next_if_eq(&EventAt {
                    event: second,
                    ..at
                });
                let first = chord(first)?;
                pairs.push(([first, chord(second)?], Some(first.tremolo?.strokes)));
                continue;
            }
            let next = places.next_if_eq(&EventAt {
                event: at.event + 1,
                ..at
            })?;
            let two = [chord(at.event)?, chord(next.event)?];
            let fits = voice.tremolo_pair_of(next.event).is_none()
                && two[0].duration == two[1].duration
                && paired_duration(two[0].duration).is_some()
                && two.iter().all(|chord| {
                    !chord.tuplet_start
                        && !chord.tuplet_stop
                        && !chord.notes.iter().any(|note| tied.contains(&note.id))
                });
            if !fits {
                return None;
            }
            pairs.push((two, None));
        }
        (!pairs.is_empty()).then_some(pairs)
    }

    /// Makes a two-note tremolo of `strokes` out of each two held chords, or
    /// gives the ones held that many strokes; where all have them already,
    /// takes them off. The notes sound as long as before either way. One chord
    /// of a tremolo stands for both.
    ///
    /// `None` where some of what is held cannot be in one: a rest or a grace,
    /// a chord with no neighbour of its voice and bar held with it, two
    /// different values, one shorter than an eighth, a tuplet or a tied note.
    pub fn tremolo_pair_toggle(&self, ids: &[Id], strokes: u8) -> Option<Vec<Command>> {
        let pairs = self.tremolo_pairs(ids)?;
        let take_off = pairs.iter().all(|&(_, had)| had == Some(strokes));
        let mut commands = Vec::new();
        for ([first, second], had) in pairs {
            if take_off {
                commands.push(Command::SetTremolo {
                    chord: first.id,
                    tremolo: None,
                });
                for chord in [first, second] {
                    commands.push(Command::SetDuration {
                        event: chord.id,
                        duration: broken_pair_duration(chord.duration),
                    });
                    // A file may bracket the pair as a tuplet, which without
                    // the ratio would leave a bracket over two plain notes.
                    if chord.tuplet_start || chord.tuplet_stop {
                        commands.push(Command::SetTuplet {
                            event: chord.id,
                            start: false,
                            stop: false,
                        });
                    }
                }
            } else if had != Some(strokes) {
                commands.push(Command::SetTremolo {
                    chord: first.id,
                    tremolo: Some(Tremolo::alternating(strokes)),
                });
                if had.is_some() {
                    continue;
                }
                for chord in [first, second] {
                    commands.push(Command::SetDuration {
                        event: chord.id,
                        duration: paired_duration(chord.duration)?,
                    });
                }
                if second.tremolo.is_some() {
                    commands.push(Command::SetTremolo {
                        chord: second.id,
                        tremolo: None,
                    });
                }
            }
        }
        (!commands.is_empty()).then_some(commands)
    }

    /// Puts `sign` over every held ornament, or takes it off where all have it.
    ///
    /// `None` where anything but ornaments is held, or nothing would change.
    pub fn ornament_sign(&self, held: &[Source], sign: Accidental) -> Option<Vec<Command>> {
        // A set, since a chord may have one command only.
        let chords: BTreeSet<Id> = held
            .iter()
            .map(|source| {
                matches!(source.attachment(), Some((Attached::Ornament, _))).then_some(source.id)
            })
            .collect::<Option<_>>()?;
        let ornaments: Vec<(Id, Ornament)> = chords
            .into_iter()
            .filter_map(|id| match self.event_of(id)? {
                Event::Chord(chord) => Some((id, chord.ornament?)),
                Event::Rest(_) => None,
            })
            .collect();
        let take_off = ornaments
            .iter()
            .all(|(_, ornament)| ornament.accidental_above == Some(sign));
        let accidental_above = (!take_off).then_some(sign);
        let commands: Vec<Command> = ornaments
            .into_iter()
            .filter(|(_, ornament)| ornament.accidental_above != accidental_above)
            .map(|(chord, ornament)| Command::SetOrnament {
                chord,
                ornament: Some(Ornament {
                    accidental_above,
                    ..ornament
                }),
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// Puts a fermata over every held chord and rest that has none, or takes
    /// them off where every one has one. One already there keeps its shape.
    ///
    /// `None` where nothing would change.
    pub fn fermata_toggle(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let events = self.held_events(ids);
        let take_off = events.iter().all(|event| event.fermata().is_some());
        let fermata = (!take_off).then(Fermata::default);
        let commands: Vec<Command> = events
            .into_iter()
            .filter(|event| take_off || event.fermata().is_none())
            .map(|event| Command::SetFermata {
                event: event.id(),
                fermata,
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// Those of `picks` that name the same thing once `commands` are applied.
    /// A pick names a mark by its place in a list of its chord or rest, which
    /// taking off or adding another can give to a different mark. A direction
    /// turned or reworded in its place is still the one picked.
    pub fn still_picked(&self, picks: &[Source], commands: &[Command]) -> Vec<Source> {
        let same_mark = |source: Source| {
            let Some((kind, at)) = source.attachment() else {
                // A line taken off is gone, where a changed one comes back
                // under its id.
                let last = commands.iter().rev().find_map(|command| match command {
                    Command::RemoveSpanner { id } if *id == source.id => Some(true),
                    Command::AddSpanner { spanner } if spanner.id == source.id => Some(false),
                    _ => None,
                });
                return last != Some(true);
            };
            let Some(event) = self.event_of(source.id) else {
                return true;
            };
            // Past the end is a mark a part view repeats. It moves along as the
            // list before it grows, and changes with the list it comes from.
            let count = event.directions().len();
            if kind == Attached::Direction && at >= count {
                return commands.iter().all(|command| match command {
                    Command::SetDirections { event, directions } => {
                        *event == source.id && directions.len() == count
                    }
                    _ => true,
                });
            }
            commands.iter().all(|command| match command {
                Command::SetDirections { event, directions }
                    if kind == Attached::Direction && *event == source.id =>
                {
                    let had = self.event_of(*event).map_or(&[][..], Event::directions);
                    directions.get(..=at) == had.get(..=at)
                        // The same words or sign, with words added after it.
                        || directions.len() > had.len()
                            && directions.get(..at) == had.get(..at)
                            && matches!(
                                (directions.get(at), had.get(at)),
                                (Some(new), Some(old)) if new.kind == old.kind
                            )
                        || directions.len() == had.len()
                            && discriminant(&directions[at].kind) == discriminant(&had[at].kind)
                }
                Command::SetArticulations {
                    chord,
                    articulations,
                } if kind == Attached::Articulation && *chord == source.id => {
                    let Event::Chord(had) = event else {
                        return true;
                    };
                    let had = &had.articulations;
                    articulations.get(..=at) == had.get(..=at)
                        || articulations.len() == had.len() && articulations[at] == had[at]
                }
                Command::SetFermata { event, fermata }
                    if kind == Attached::Fermata && *event == source.id =>
                {
                    fermata.is_some()
                }
                Command::SetOrnament { chord, ornament }
                    if kind == Attached::Ornament && *chord == source.id =>
                {
                    ornament.is_some()
                }
                Command::SetArpeggio { chord, arpeggio }
                    if kind == Attached::Arpeggio && *chord == source.id =>
                {
                    arpeggio.is_some()
                }
                Command::SetTremolo { chord, tremolo }
                    if kind == Attached::Tremolo && *chord == source.id =>
                {
                    tremolo.is_some()
                }
                // By verse, since removing a syllable beside this one changes
                // how it is hyphenated.
                Command::SetLyrics { chord, lyrics }
                    if kind == Attached::Lyric && *chord == source.id =>
                {
                    let Event::Chord(had) = event else {
                        return true;
                    };
                    lyrics.get(at).map(|lyric| lyric.number)
                        == had.lyrics.get(at).map(|lyric| lyric.number)
                }
                _ => true,
            })
        };
        picks
            .iter()
            .copied()
            .filter(|&source| same_mark(source))
            .collect()
    }

    /// Makes every held chord and rest a cue, or makes them full size where
    /// every one already is. An event whose `cue` already equals the target is
    /// left alone, an imported sounding cue included. Anything sent says
    /// `sounds: false`: the editor has no way to show the difference, which
    /// only reaches MusicXML's `<cue/>`.
    ///
    /// `None` where nothing would change.
    pub fn cue_toggle(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let cues: Vec<(Id, bool)> = self
            .held_events(ids)
            .into_iter()
            .map(|event| match event {
                Event::Chord(chord) => (chord.id, chord.cue),
                Event::Rest(rest) => (rest.id, rest.cue),
            })
            .collect();
        let all_cues = !cues.is_empty() && cues.iter().all(|&(_, cue)| cue);
        let wanted = !all_cues;
        let commands: Vec<Command> = cues
            .into_iter()
            .filter(|&(_, cue)| cue != wanted)
            .map(|(event, _)| Command::SetCue {
                event,
                cue: wanted,
                sounds: false,
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// Gives every held note of a chord the finger `finger` (1 to 5), or takes
    /// its fingering off for `None`; a pick, like [`Session::reheading`]. A
    /// fingering that changes keeps the side its source asked for. Grace notes
    /// are skipped: the engraver does not draw their fingering.
    ///
    /// `None` where no held note would change.
    pub fn refingering(&self, ids: &[Id], finger: Option<u8>) -> Option<Vec<Command>> {
        let text = finger.map(|finger| finger.to_string());
        let commands: Vec<Command> = self
            .held(ids)
            .notes
            .into_iter()
            .filter(|&note| matches!(self.read(note), Some(Reading::Note { chord: Some(_), .. })))
            .filter_map(|note| {
                let had = self.score.note(note)?.fingering.as_ref();
                if had.map(|had| &had.text) == text.as_ref() {
                    return None;
                }
                Some(Command::SetFingering {
                    note,
                    fingering: text.clone().map(|text| Fingering {
                        text,
                        placement: had.and_then(|had| had.placement),
                    }),
                })
            })
            .collect();
        (!commands.is_empty()).then_some(commands)
    }

    /// The held chords and rests that can be hidden or shown: a held note
    /// means its chord. A hidden rest that keeps no room only fills a gap in a
    /// voice, and is not for showing.
    fn hideable(&self, ids: &[Id]) -> Vec<&Event> {
        let mut events = self.held_events(ids);
        events.retain(
            |event| !matches!(event, Event::Rest(rest) if !rest.visible && !rest.spaced_when_hidden),
        );
        events
    }

    /// Hides the held chords and rests, or shows them where every one is
    /// hidden. A hidden one keeps its time and its room, and is left off the
    /// printed page. A chord goes whole; grace notes held alone are left as
    /// they are.
    ///
    /// `None` where nothing would change.
    pub fn hide_toggle(&self, ids: &[Id]) -> Option<Vec<Command>> {
        let events = self.hideable(ids);
        let visible = events.iter().all(|event| unprinted(event));
        let mut commands = Vec::new();
        for event in events {
            match event {
                Event::Chord(chord) => commands.extend(
                    chord
                        .notes
                        .iter()
                        .filter(|note| note.visible != visible)
                        .map(|note| Command::SetNoteVisible {
                            note: note.id,
                            visible,
                        }),
                ),
                Event::Rest(rest) if rest.visible != visible => {
                    commands.push(Command::SetRestVisible {
                        rest: rest.id,
                        visible,
                        spaced: !visible,
                    });
                }
                Event::Rest(_) => {}
            }
        }
        (!commands.is_empty()).then_some(commands)
    }

    /// What the page menu ticks for `ids`.
    pub fn marked(&self, ids: &[Id]) -> Marked {
        let events = self.held_events(ids);
        let chords: Vec<&Chord> = events
            .iter()
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(chord),
                Event::Rest(_) => None,
            })
            .collect();
        let places = self.held_places(ids);
        let placed: Vec<(&Chord, bool)> = self.chords_at(&places).collect();
        let pairs = self.tremolo_pairs(ids);
        Marked {
            tremolo_pair: pairs.is_some(),
            tremolo_pair_strokes: pairs.and_then(|pairs| {
                let had = pairs.first()?.1;
                pairs
                    .iter()
                    .all(|&(_, strokes)| strokes == had)
                    .then_some(had)?
            }),
            tuplet: !places.is_empty() && places.iter().all(|&at| self.in_tuplet(at)),
            breath: !chords.is_empty()
                && chords.iter().all(|chord| {
                    chord
                        .articulations
                        .iter()
                        .any(|mark| matches!(mark, Articulation::BreathMark(_)))
                }),
            articulations: chords.first().map_or_else(Vec::new, |first| {
                first
                    .articulations
                    .iter()
                    .copied()
                    .filter(|mark| {
                        chords
                            .iter()
                            .all(|chord| chord.articulations.contains(mark))
                    })
                    .collect()
            }),
            fermata: !events.is_empty() && events.iter().all(|event| event.fermata().is_some()),
            cue: !events.is_empty()
                && events.iter().all(|event| match event {
                    Event::Chord(chord) => chord.cue,
                    Event::Rest(rest) => rest.cue,
                }),
            hidden: {
                let held = self.hideable(ids);
                !held.is_empty() && held.iter().all(|event| unprinted(event))
            },
            double_dot: {
                let written = dottable(&events);
                !written.is_empty() && written.iter().all(|&(_, _, dots, _)| dots == 2)
            },
            fingering: self
                .held(ids)
                .notes
                .into_iter()
                .find(|&note| matches!(self.read(note), Some(Reading::Note { chord: Some(_), .. })))
                .and_then(|note| self.score.note(note)?.fingering.as_ref())
                .map(|fingering| fingering.text.clone()),
            dynamic: self
                .dynamic_targets(ids)
                .into_iter()
                .find_map(|(event, dynamic)| {
                    match &self.event_of(event)?.directions()[dynamic?].kind {
                        DirectionKind::Dynamic(text) => Some(text.clone()),
                        _ => None,
                    }
                }),
            chord_marks: ChordMark::OFFERED
                .into_iter()
                .filter(|mark| {
                    let mut held = placed
                        .iter()
                        .filter_map(|&(chord, paired)| mark.on(chord, paired))
                        .peekable();
                    held.peek().is_some() && held.all(|has| has)
                })
                .collect(),
            arpeggio: chords.iter().any(|chord| chord.notes.len() > 1),
            grace_slash: self.graces_slashed(ids),
            curves: [
                Articulation::Scoop,
                Articulation::Plop,
                Articulation::Doit(SlideLength::Short),
                Articulation::Falloff(SlideLength::Short),
            ]
            .into_iter()
            .filter(|&curve| {
                !chords.is_empty()
                    && chords.iter().all(|chord| {
                        chord
                            .articulations
                            .iter()
                            .any(|&held| same_menu_item(held, curve))
                    })
            })
            .collect(),
        }
    }

    /// What setting a selection's value takes, as one batch: a
    /// [`Command::SetDuration`] on each held chord and a
    /// [`Command::SetGraceValue`] on each held group of graces, which undo
    /// together.
    ///
    /// The chords take the written value without dots, and so do the rests
    /// with a written value where neither a chord nor a grace is held: the
    /// rule of the dot, since a rest beside them would mostly have no room. A
    /// tuplet member keeps its ratio.
    ///
    /// An empty batch where nothing held would change, and a refusal where a
    /// measure or a tuplet cannot take the change.
    pub fn revaluing(&self, ids: &[Id], value: NoteValue) -> Result<Vec<Command>, RhythmRefusal> {
        let held = self.held(ids);
        let plain = Duration::new(value);
        let mut rests = held.rests;
        // A whole-bar rest has no written value to change.
        rests.retain(|&id| {
            held.chords.is_empty()
                && held.graces.is_empty()
                && matches!(
                    self.event_of(id).map(Event::duration),
                    Some(Duration::Written { .. })
                )
        });
        let changes: Vec<(Id, Duration)> = held
            .chords
            .iter()
            .chain(&rests)
            .filter_map(|&event| {
                let had = self.event_of(event)?.duration();
                let duration = had.tuplet().map_or(plain, |ratio| plain.with_tuplet(ratio));
                (had != duration).then_some((event, duration))
            })
            .collect();
        // A selected rest must not give up its room to a push from another.
        let mut commands = self.resized(&changes, &rests.into_iter().collect())?;
        commands.extend(
            held.graces
                .into_iter()
                .filter(|&grace| {
                    matches!(self.read(grace), Some(Reading::Grace { value: had, .. }) if had != value)
                })
                .map(|grace| Command::SetGraceValue { grace, value }),
        );
        Ok(commands)
    }

    /// What giving chords and rests new durations takes, with the rests of
    /// each bar rewritten so that it still adds up. The rests in `held` are
    /// never taken up; every rest being changed must be among them.
    ///
    /// A longer chord pushes what follows it later, and the plain rests after
    /// it in the bar take up the push, as in insert mode; a shorter one pulls
    /// what follows earlier, as deleting does, and the length it gave up joins
    /// the first rests after it, or the end of the bar. Either way those rests
    /// are spelled again, so a dot taken off undoes the dot put on. The push
    /// stops at the barline: where the
    /// rests after a chord, and the bar's unwritten end, are too short for it,
    /// the whole batch is refused rather than the bar overfilled or a note
    /// written over. A bar in free time has no length to fill, so it just
    /// grows or shrinks.
    ///
    /// A tuplet is one stretch of fixed length in its bar, in free time too:
    /// a change to a member is made room for inside it, by the same rule. A
    /// two-note tremolo takes none.
    ///
    /// [`RhythmRefusal::NoRoom`] where some bar has no room, which includes
    /// silence that no written rest can spell,
    /// [`RhythmRefusal::NoRoomInTuplet`] likewise for a tuplet, and an empty
    /// batch where nothing would change.
    fn resized(
        &self,
        changes: &[(Id, Duration)],
        held: &HashSet<Id>,
    ) -> Result<Vec<Command>, RhythmRefusal> {
        let silent = self.silence(held);

        let mut by_voice: BTreeMap<(usize, usize, usize, usize), BTreeMap<Id, Duration>> =
            BTreeMap::new();
        for &(id, duration) in changes {
            let Some(Located::Chord(at) | Located::Rest(at)) = self.score.locate(id) else {
                continue;
            };
            by_voice
                .entry((at.part, at.staff, at.measure, at.voice))
                .or_default()
                .insert(id, duration);
        }

        let mut sets = Vec::new();
        let mut removes = Vec::new();
        let mut inserts = Vec::new();
        for ((part, staff, measure, voice), changed) in by_voice {
            let written = &self.score.parts[part].staves[staff].measures[measure];
            let voice = &written.voices[voice];
            let at = VoiceRef {
                measure: written.id,
                number: voice.number,
            };
            let Some(force) = self.in_force(part, staff, measure) else {
                continue;
            };
            let time = force.time;
            sets.extend(
                changed
                    .iter()
                    .map(|(&event, &duration)| Command::SetDuration { event, duration }),
            );

            // Each tuplet with a changed member, under where it starts.
            let mut blocks = BTreeMap::new();
            for (index, event) in voice.events.iter().enumerate() {
                if !changed.contains_key(&event.id()) {
                    continue;
                }
                if voice.tremolo_pair_of(index).is_some() {
                    return Err(RhythmRefusal::NoRoomInTuplet);
                }
                if is_tuplet_member(event) {
                    let range = tuplet::block(voice, index);
                    blocks.insert(range.start, range);
                }
            }

            let mut stretches = Vec::new();
            let mut index = 0;
            while index < voice.events.len() {
                if let Some(range) = blocks.remove(&index) {
                    index = range.end;
                    let members = &voice.events[range];
                    let (stands, flags) = tuplet::resized_block(members, &changed, &time, &silent)?;
                    sets.extend(flags);
                    stretches.push(Stretch {
                        had: members.iter().map(|e| e.whole_notes(&time)).sum(),
                        now: None,
                        absorbable: false,
                        stands,
                    });
                    continue;
                }
                let event = &voice.events[index];
                index += 1;
                stretches.push(Stretch {
                    had: event.whole_notes(&time),
                    now: changed
                        .get(&event.id())
                        .map(|duration| duration.whole_notes(&time)),
                    absorbable: silent(event) && !is_tuplet_member(event),
                    stands: vec![Laid::Kept(event.id())],
                });
            }

            let laid = bar_walk(stretches, &time, self.bar_end(measure))?;
            let (removed, inserted) = relaid(at, &voice.events, laid);
            removes.extend(removed);
            inserts.extend(inserted);
        }
        let mut commands = sets;
        commands.extend(removes);
        commands.extend(inserts);
        Ok(if commands.is_empty() {
            commands
        } else {
            self.mended(commands)
        })
    }

    /// Which rests a change of rhythm may take up: one that says nothing at
    /// its moment, so that taking it up moves nothing a reader would miss, and
    /// is not among `held`.
    fn silence<'a>(&self, held: &'a HashSet<Id>) -> impl Fn(&Event) -> bool + 'a {
        // A spacer stays, since the rests that replace it would show, and so
        // does a rest a line (an octave line, say) ends on, which the model
        // refuses to remove.
        let spanned: BTreeSet<Id> = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .flat_map(|spanner| [spanner.from, spanner.to])
            .collect();
        move |event: &Event| {
            matches!(event, Event::Rest(_))
                && !is_spacer(event)
                && event.fermata().is_none()
                && event.clef_change().is_none()
                && event.directions().is_empty()
                && !spanned.contains(&event.id())
                && !held.contains(&event.id())
        }
    }

    /// What a click in entry mode takes: where the point falls, what a note
    /// put there is written as, and a chord of that one note and `value`
    /// entered at the spot. With `rest`, a rest of `value` instead.
    ///
    /// Ink is not picked: in this mode the click is about where the point is
    /// rather than about what is drawn there, which is the other half of what
    /// a click means and the reason [`Session::spot`] and [`Session::hit`]
    /// answer separately. A heading is the exception `spot` makes.
    ///
    /// `None` where the point is off every staff, or where [`Session::entry`]
    /// answers nothing there for `mode`.
    pub fn placing(
        &self,
        page: usize,
        point: Point,
        value: NoteValue,
        voice: Option<u8>,
        mode: EntryMode,
        rest: bool,
    ) -> Option<Entry> {
        let spot = self.spot(page, point)?;
        if rest {
            let rest = Event::Rest(Rest::new(Duration::new(value)));
            return self.entry(spot, voice, rest, mode);
        }
        let entry = |placement| {
            let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(value));
            chord.notes = vec![Note::placed(placement)];
            self.entry(spot, voice, Event::Chord(chord), mode)
        };
        let placement = self.placement_at(spot)?;
        let entered = entry(placement)?;
        // The note stands where it was clicked by the lines over it once it is
        // in: the point is rounded to a start, which may be under an octave
        // line where the point itself is not, and the batch may move a line's
        // ends over what it enters.
        let clicked =
            Displacement::of(&self.score, spot.part, spot.staff).at((spot.measure, spot.before));
        let by = self
            .shift_of_entered(spot, &entered)
            .map_or(0, |shift| shift.saturating_sub(clicked));
        match placement {
            NotePlacement::Pitched(pitch) if by != 0 => entry(NotePlacement::Pitched(Pitch {
                octave: pitch.octave + by,
                ..pitch
            })),
            _ => Some(entered),
        }
    }

    /// The page an id is drawn on and the union of its hit boxes there, for a
    /// front end to bring it into view.
    ///
    /// The first page that draws it, where a thing spans several. `None` where
    /// nothing drawn answers to the id.
    pub fn drawn_at(&self, id: Id) -> Option<(usize, Rect)> {
        // Finding the page from the marks first spares building every other
        // page's hit boxes, which on a long score is most of the layout.
        let (index, page) = self
            .layout
            .pages
            .iter()
            .enumerate()
            .find(|&(index, page)| {
                Layout::page_marks(page)
                    .chain(self.faint_marks(index))
                    .any(|mark| mark.source.is_some_and(|source| source.id == id))
            })?;
        let metrics = Metrics::with_lines(&self.font, self.text.as_ref(), &self.engraved.lines);
        hit::targets_with(page, self.faint_marks(index), &metrics)
            .into_iter()
            .filter(|target| target.source.id == id)
            .map(|target| target.rect)
            .reduce(|union, rect| {
                Rect::new(
                    union.left.min(rect.left),
                    union.top.min(rect.top),
                    union.right.max(rect.right),
                    union.bottom.max(rect.bottom),
                )
            })
            .map(|rect| (index, rect))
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

    /// What putting `event` in at a spot takes, as one batch.
    ///
    /// In [`EntryMode::Overwrite`] the new event writes over what it covers, so
    /// the bar keeps its length. In [`EntryMode::Insert`] the later events of
    /// the voice move later by its length instead, and the rests after it
    /// absorb the push; see the `insert` module.
    ///
    /// **Into silence** — a run of rests, an empty bar, or the space past the
    /// last event of a short one — the point is rounded to the grid the
    /// entered value sets, counted from the start of the measure. That is what
    /// makes the fourth beat of an empty bar reachable at all.
    ///
    /// **On a note** the point is rounded to the nearest start of an event,
    /// since a voice is a bare sequence and the model keeps no onsets; past
    /// the last event of a full voice it rounds to that last event.
    ///
    /// **Into a tuplet**, which a two-note tremolo is not, the event takes the
    /// ratio and the tuplet keeps its span. A point on a rest is rounded to
    /// the start of a rest or the grid of the entered value counted from the
    /// tuplet's start, where the event fits in the rests there if it fits at
    /// all, and a point on a note to the nearest start of a member, or to the
    /// place after the tuplet. Overwrite replaces every member the event overlaps. Insert
    /// takes up rests only, except on a note that opens the tuplet, where the
    /// event goes before the tuplet and pushes it. What is left of a member
    /// written over is silence, and the other members stay. An event running
    /// past the tuplet answers `None`.
    ///
    /// Outside a tuplet, on a note or into silence, overwrite replaces
    /// everything starting before the new event ends, together with the rests
    /// right after it, and writes the stretch again as rests before the event,
    /// the event, and rests up to where the replaced stretch ended. A curve
    /// ending on a replaced chord goes with it.
    ///
    /// Overwrite answers `None` where the event would run past both the
    /// written voice and the bar, or would cut into a tuplet from outside or
    /// into a two-chord tremolo pair. Insert splits what would straddle a
    /// barline into tied pieces, and appends bars to every staff where the
    /// rests of the staff to its end cannot absorb the push. It moves a tuplet
    /// or a tremolo pair whole, and a bar in free time takes in what reaches it without a push
    /// going further. It answers `None` where a chord cannot be spelled in
    /// written values at the cut, where appending needs staves of unequal
    /// length or one ending on a closing clef, where the point is inside a
    /// tremolo pair, and where one or a tuplet would be left across a barline.
    ///
    /// A rest written as long as the bar, entered at its start, is written as
    /// a whole-bar rest, unless the bar is in free time or its voice is
    /// overfull.
    ///
    /// `voice` names which voice of the measure to put it in, or nothing for
    /// the measure's first. A voice the measure has not got yet is an empty
    /// one, since inserting creates it.
    pub fn entry(
        &self,
        spot: Spot,
        voice: Option<u8>,
        event: Event,
        mode: EntryMode,
    ) -> Option<Entry> {
        self.signed_entry(spot, voice, event, mode, false)
    }

    /// [`Session::entry`] with the event starting exactly where the caret
    /// stands, rather than rounded as the point of a click is.
    ///
    /// In silence the onset is kept even off the grid of the entered value.
    /// Within a note it still rounds to the start of an event. In a tuplet it
    /// is kept as it is. At or past the end of the bar, and at the end of a
    /// voice in free time, there is nothing to write over, so both modes
    /// insert: into the next bar, one appended where the staff has none, or
    /// onto the end of the free bar.
    pub fn entry_at(
        &self,
        caret: Caret,
        voice: Option<u8>,
        event: Event,
        mode: EntryMode,
    ) -> Option<Entry> {
        self.signed_entry(spot_at(caret), voice, event, mode, true)
    }

    fn signed_entry(
        &self,
        spot: Spot,
        voice: Option<u8>,
        event: Event,
        mode: EntryMode,
        exact: bool,
    ) -> Option<Entry> {
        let mut mint = Mint(self.score.unminted());
        let mut entry = self.entry_in(spot, voice, event, mode, exact, &mut mint)?;
        entry.commands = self.mended(entry.commands);
        Some(entry)
    }

    /// The batch of an entry before its ties are mended, for a caller
    /// that changes it first and names what it adds from the same `mint`.
    fn entry_in(
        &self,
        spot: Spot,
        voice: Option<u8>,
        mut event: Event,
        mode: EntryMode,
        exact: bool,
        mint: &mut Mint<impl Iterator<Item = Id>>,
    ) -> Option<Entry> {
        let landing = self.landing(spot, voice, &event, exact)?;

        // A tuplet keeps its length, so what is entered in one is placed by
        // rules of its own. Only a plain written value is: room for a new
        // tuplet is asked for with an exact rest, which may stand right before
        // another one.
        if let Duration::Written {
            value,
            tuplet: None,
            ..
        } = event.duration()
            && let Some((members, onset)) = self.place_in_tuplet(spot, &landing, value, exact)
        {
            // Insert replaces no note, so on one that opens the tuplet it goes
            // before the tuplet.
            let held = &landing.events[members.start];
            let before = mode == EntryMode::Insert
                && onset < landing.onsets[members.start] + held.whole_notes(&landing.time)
                && matches!(held, Event::Chord(_));
            if !before {
                return self.enter_in_tuplet(
                    Landing { onset, ..landing },
                    members,
                    event,
                    mode,
                    mint,
                );
            }
        }

        // Only a whole-bar rest is centred, and gathered by a part view. This
        // follows the landing, where the written value still sets the grid a
        // click rounds to.
        let bar = landing.time.measure_length();
        if is_plain_rest(&event)
            && matches!(event.duration(), Duration::Written { .. })
            && event.whole_notes(&landing.time) == bar
            && !matches!(landing.time, TimeSignature::Free)
            // An onset at the end of a full bar is the start of the next one.
            && (landing.onset == Beats::default() || landing.onset == landing.room)
            && landing.filled <= bar
            && let Event::Rest(rest) = &mut event
        {
            rest.duration = Duration::Measure;
        }

        // Everything the batch inserts is named here rather than at apply
        // time, so that the entered notes are known before the batch runs.
        // Naming only some of them would let the rest be minted the same
        // numbers at apply time.
        mint.adopt(&mut event);
        let at_end = exact
            && (landing.onset >= landing.room.max(landing.filled)
                || (matches!(landing.time, TimeSignature::Free)
                    && landing.onset == landing.filled));
        if mode == EntryMode::Insert || at_end {
            return self.insertion(spot, &landing, event, mint);
        }
        let entered = match &event {
            Event::Chord(chord) => chord.notes.iter().map(|note| note.id).collect(),
            Event::Rest(rest) => vec![rest.id],
        };

        let Landing {
            events,
            ref onsets,
            ref time,
            filled,
            room,
            onset,
            first,
            from,
            ..
        } = landing;

        let length = event.whole_notes(time);

        // Everything that starts before the new event ends is written over,
        // and so are the bare rests right after it, so the leftover reads as
        // one stretch of silence rather than as rests spelled piece by piece.
        // A rest carrying a clef change, a fermata or a direction stays: the
        // rewrite would move what it carries to an earlier moment.
        let bare = |event: &Event| {
            is_plain_rest(event)
                && event.clef_change().is_none()
                && event.fermata().is_none()
                && event.directions().is_empty()
        };
        let after = onset + length;
        let mut last = first;
        while last < events.len() && onsets[last] < after {
            last += 1;
        }
        while last < events.len() && bare(&events[last]) {
            last += 1;
        }
        let to = match last.checked_sub(1) {
            Some(end) if end >= first => end_of(onsets, filled, end),
            // Past the last event: the silence nobody wrote down runs to the
            // end of the bar.
            _ => room,
        };

        // Running past both what is written and the bar would overfill it.
        // A tuplet or a two-chord tremolo pair cut through is no longer one,
        // so neither is written over.
        if (after > to && after > room) || events[first..last].iter().any(is_tuplet_member) {
            return None;
        }

        let run = Silence {
            first,
            last,
            from,
            to,
        };
        let commands = self.write_over(&landing, run, event, mint, |from, length| {
            Some(
                time.rests(from, length)
                    .into_iter()
                    .map(Rest::new)
                    .collect(),
            )
        })?;
        // An onset no written value reaches, a triplet's in another voice say,
        // would leave rests that cannot be written, which insert refuses too.
        // The entered rest may have no written value: [`Session::make_tuplet`]
        // asks for room with one, and replaces it.
        let unwritable = |command: &Command| {
            matches!(
                command,
                Command::InsertEvent { event: Event::Rest(rest), .. }
                    if matches!(rest.duration, Duration::Exact(_)) && !entered.contains(&rest.id)
            )
        };
        if exact && commands.iter().any(unwritable) {
            return None;
        }
        Some(Entry {
            onset,
            commands,
            entered,
        })
    }

    /// Where an entered `event` falls: the voice of the measure it goes in,
    /// what that voice holds, and the start of the first event it writes over.
    ///
    /// Where `exact`, `spot.before` is the onset itself: it is not snapped to
    /// the grid in silence, nor rounded back from the end of a full voice.
    ///
    /// `None` where the spot names no measure, or the metre in force there is
    /// unknown, or a full voice has no event to round to.
    fn landing(
        &self,
        spot: Spot,
        voice: Option<u8>,
        event: &Event,
        exact: bool,
    ) -> Option<Landing<'_>> {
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
        let at = VoiceRef {
            measure: measure.id,
            number: found.map_or(voice.unwrap_or(1), |voice| voice.number),
        };
        let events = found.map_or(&[][..], |voice| &voice.events);

        let wanted = pointed(spot);

        let room = self.room_in(spot.measure, &time);
        let mut onsets = Vec::with_capacity(events.len());
        let mut before = Beats::default();
        for event in events {
            onsets.push(before);
            before += event.whole_notes(&time);
        }
        let filled = self.voice_run(events, spot.measure, &time);

        // The end of a full voice, or of one in free time, is a place of its
        // own to an exact onset. Past a full voice it stays past, for insert to
        // refuse, rather than being rounded onto the last event.
        let ending = exact
            && ((spot.before >= filled && filled >= room)
                || (spot.before == filled && matches!(time, TimeSignature::Free)));
        // Where the new event starts, and the first event it writes over.
        let (first, from, onset, rest) = if ending {
            (events.len(), spot.before, spot.before, None)
        } else {
            match silence_around(events, &onsets, filled, room, wanted) {
                Some(run) => {
                    let onset = if exact {
                        spot.before
                    } else {
                        snapped(run.from, run.to, grid(event, &time), wanted)
                    };
                    // The rest holding the onset: what insert splits, where
                    // overwrite takes the whole run. Past the last event it is
                    // the unwritten space, which starts where the voice ends.
                    let holding = (run.first..run.last)
                        .find(|&index| {
                            onsets[index] <= onset && onset < end_of(&onsets, filled, index)
                        })
                        .map_or((events.len(), filled), |index| (index, onsets[index]));
                    // Rests before the caret may have been entered as they
                    // stand, so they are not spelled again.
                    let (first, from) = if exact {
                        holding
                    } else {
                        (run.first, run.from)
                    };
                    (first, from, onset, Some(holding))
                }
                None => {
                    // A tie goes to the earlier start, since the comparison is
                    // strict. The end of a full voice counts as a candidate so a
                    // point past the last event rounds there, and then writes
                    // over the last event: nothing starts at the end itself.
                    let mut nearest = (f64::INFINITY, 0);
                    for index in 0..=events.len() {
                        let start = onsets.get(index).copied().unwrap_or(filled);
                        let gap = (as_length(start) - wanted).abs();
                        if gap < nearest.0 {
                            nearest = (gap, index);
                        }
                    }
                    let index = nearest.1.min(events.len().checked_sub(1)?);
                    (index, onsets[index], onsets[index], None)
                }
            }
        };

        Some(Landing {
            at,
            events,
            onsets,
            time,
            filled,
            room,
            onset,
            first,
            from,
            rest,
        })
    }

    /// Writes a stretch of a voice again with an event standing in it at
    /// `onset`: rests before it, the event, rests after it up to `run.to`.
    /// `spell` writes the silence from a moment for a length, and `None` there
    /// is the answer here.
    fn write_over(
        &self,
        landing: &Landing,
        run: Silence,
        mut event: Event,
        mint: &mut Mint<impl Iterator<Item = Id>>,
        spell: impl Fn(Beats, Beats) -> Option<Vec<Rest>>,
    ) -> Option<Vec<Command>> {
        let Landing {
            at,
            events,
            ref time,
            onset,
            ..
        } = *landing;
        let length = event.whole_notes(time);

        // A curve with an end on a chord written over goes with it, since the
        // model refuses to remove an event a curve still ends on.
        let replaced: BTreeSet<Id> = events[run.first..run.last]
            .iter()
            .flat_map(Event::ids)
            .collect();
        let mut commands: Vec<Command> = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .filter(|spanner| replaced.contains(&spanner.from) || replaced.contains(&spanner.to))
            .map(|spanner| Command::RemoveSpanner { id: spanner.id })
            .collect();

        let mut standing: Vec<Event> = spell(run.from, onset - run.from)?
            .into_iter()
            .map(Event::Rest)
            .collect();

        // A fermata belongs to the onset it sits on, and grace notes lead into
        // it: only the event that began exactly where the entered event begins
        // hands them on; one cut short before or after it hands on neither.
        let mut acc = run.from;
        for replaced in &events[run.first..run.last] {
            if acc == onset {
                *event.fermata_mut() = replaced.fermata();
                if let (Event::Chord(entered), Event::Chord(was)) = (&mut event, replaced)
                    && entered.graces.is_empty()
                {
                    entered.graces.clone_from(&was.graces);
                    // New ids, since these go in while the old ones are there.
                    for grace in &mut entered.graces {
                        grace.id = mint.id();
                        for note in &mut grace.notes {
                            note.id = mint.id();
                        }
                    }
                }
                break;
            }
            acc += replaced.whole_notes(time);
        }

        let entered = standing.len();
        standing.push(event);
        let after = onset + length;
        if after < run.to {
            standing.extend(spell(after, run.to - after)?.into_iter().map(Event::Rest));
        }

        // A dynamic under a whole-measure rest is common at a section start,
        // and dropping it silently is the one outcome worth ruling out. It
        // goes on whatever now stands first, which is where a reader would
        // look for it.
        let mut carried_from = run.from;
        let carried: Vec<Direction> = events[run.first..run.last]
            .iter()
            .flat_map(|event| {
                let from = carried_from;
                carried_from += event.whole_notes(time);
                // Whatever stands first begins where the run did.
                rehomed(event.directions().to_vec(), from, run.from)
            })
            .collect();
        if !carried.is_empty()
            && let Some(first) = standing.first_mut()
        {
            let mut kept = carried;
            kept.extend(first.directions().to_vec());
            *first.directions_mut() = kept;
        }

        // A change is a single fact rather than a list, so it only lands on
        // what now stands first where that event has none of its own; the
        // last one among what is replaced is the one that was governing this
        // stretch right up to where the new event begins.
        let onto_written = events[run.first..run.last]
            .iter()
            .rev()
            .find_map(Event::clef_change);
        if let Some(clef) = onto_written
            && let Some(first) = standing.first_mut()
            && first.clef_change().is_none()
        {
            *first.clef_change_mut() = Some(clef);
        }

        // The entered chord would split a written group it stands in, so it
        // takes the group's marker and the markers around it are mended.
        let entered_at = run.first + entered;
        let mut voice_after: Vec<Event> = events[..run.first]
            .iter()
            .chain(&standing)
            .chain(&events[run.last..])
            .cloned()
            .collect();
        let mended = rejoined_beams(time, events, &mut voice_after, &[entered_at]);
        if let (Event::Chord(entered), Event::Chord(rejoined)) =
            (&mut standing[entered], &voice_after[entered_at])
        {
            entered.beams.clone_from(&rejoined.beams);
        }

        // The replacements go in before the events they replace come out, so
        // the voice never empties and is never rebuilt around them. They share
        // one `after` and so go in backwards, each landing in front of the one
        // before it.
        let anchor = run.first.checked_sub(1).map(|index| events[index].id());
        commands.extend(standing.into_iter().rev().map(|mut event| {
            mint.adopt(&mut event);
            Command::InsertEvent {
                voice: at,
                after: anchor,
                event,
            }
        }));
        commands.extend(
            events[run.first..run.last]
                .iter()
                .map(|event| Command::RemoveEvent { id: event.id() }),
        );
        commands.extend(mended.into_iter().map(|(index, beams)| Command::SetBeams {
            chord: voice_after[index].id(),
            beams,
        }));
        Some(commands)
    }

    /// What a measure is read under, which is whatever was last written at or
    /// before it.
    ///
    /// A clef stated mid-measure outlives the measure it stands in: a later
    /// measure with no clef of its own inherits what that change left in
    /// force, not the measure's own opening clef. This mirrors the
    /// engraver's `resolve_attributes` exactly, so the two agree on where a
    /// following measure's prefix clef comes from.
    fn in_force(&self, part: usize, staff: usize, measure: usize) -> Option<InForce> {
        let mut force = self.entering(part, staff, measure)?;
        // A measure past the end states nothing.
        if let Some(written) = self.score.parts[part].staves[staff].measures.get(measure) {
            force.state(&written.attributes);
        }
        Some(force)
    }

    /// What a measure inherits, before anything it states itself.
    fn entering(&self, part: usize, staff: usize, measure: usize) -> Option<InForce> {
        let staff = self.score.parts.get(part)?.staves.get(staff)?;
        let mut force = InForce {
            clef: Clef::TREBLE,
            key: Key::C_MAJOR,
            time: TimeSignature::new(4, 4),
            switch: None,
        };
        for written in staff.measures.iter().take(measure) {
            force.state(&written.attributes);
            // The change is read under the metre the measure itself states.
            if let Some((_, clef)) = written.clef_changes(&force.time).last() {
                force.clef = *clef;
            }
        }
        Some(force)
    }

    /// The clef in force at `onset` within a measure: the measure's own, or
    /// the last change at or before that moment in any voice, the first
    /// voice in `measure.voices` order winning a tie at one onset — the same
    /// rule the engraver's `StaffAttributes::clef_at` applies.
    fn clef_at(&self, part: usize, staff: usize, measure: usize, onset: Beats) -> Option<Clef> {
        let force = self.in_force(part, staff, measure)?;
        let written = self
            .score
            .parts
            .get(part)?
            .staves
            .get(staff)?
            .measures
            .get(measure)?;
        Some(
            written
                .clef_changes(&force.time)
                .into_iter()
                .rev()
                .find(|(at, _)| *at <= onset)
                .map_or(force.clef, |(_, clef)| clef),
        )
    }

    /// Applies a batch of commands as one gesture, and says what to redraw.
    ///
    /// A note the batch leaves needing a sign, one that relied on an earlier
    /// note now gone or moved among them, is given it in the same step. A note
    /// that stood so before, as an import may leave one, is left alone, and no
    /// printed sign is taken off.
    ///
    /// A note the batch brings to a bar of another transposition, or cuts off a
    /// longer one into such a bar, is written again to sound as it did, and a
    /// tie it brings over a change of instrument is taken off.
    ///
    /// A refused batch changes nothing: [`Score::apply_all`] rolls back what it
    /// had already done, so there is nothing to re-engrave and nothing to put
    /// on the undo stack.
    pub fn apply(&mut self, commands: Vec<Command>) -> Result<Changed, EditError> {
        self.apply_after(commands, 0)
    }

    /// [`Session::apply`] for a batch whose first `taken_back` commands undo
    /// earlier edits: the notes are where those leave them.
    pub(crate) fn apply_after(
        &mut self,
        commands: Vec<Command>,
        taken_back: usize,
    ) -> Result<Changed, EditError> {
        self.apply_replacing(commands, None, Pitches::Kept { taken_back })
    }

    /// [`Session::apply`] for commands whose pitches are those of the bars they
    /// put the notes in, as a script writes them.
    pub fn apply_written(&mut self, commands: Vec<Command>) -> Result<Changed, EditError> {
        self.apply_replacing(commands, None, Pitches::Written)
    }

    /// [`Session::apply`], where `replaced` is a part that the commands give
    /// another instrument: the program chosen for it goes in the same step.
    fn apply_replacing(
        &mut self,
        commands: Vec<Command>,
        replaced: Option<Id>,
        pitches: Pitches,
    ) -> Result<Changed, EditError> {
        let tried = self.tried.take().filter(|tried| tried.commands == commands);
        let parts = reparts(&commands);
        let had: Vec<Id> = self.score.parts.iter().map(|part| part.id).collect();
        // Taken before the batch changes anything, since it may remove the only
        // quarter-tone sign the score prints.
        let form = self.quarter_form();
        // Bars removed from the start make a later instrument the part's own,
        // for which a program chosen for the one before is not.
        let cuts = commands
            .iter()
            .any(|command| matches!(command, Command::RemoveMeasure { .. }));
        let turned: Vec<(Id, Option<Instrument>)> = commands
            .iter()
            .filter(|_| cuts)
            .filter_map(|command| match command {
                Command::SetPartLabel { part, .. } | Command::SetTranspose { part, .. } => {
                    let at = self.score.parts.iter().position(|held| held.id == *part)?;
                    Some((*part, parts::played(&self.score, at)))
                }
                _ => None,
            })
            .collect();
        let (taken_back, keep_sound) = match pitches {
            Pitches::Kept { taken_back } => (taken_back, true),
            Pitches::Written => (0, false),
        };
        let inverses = carried_out(&mut self.score, commands, taken_back, keep_sound, form)?;
        let added = self.brought_about(&inverses);
        let mut aside = Aside::default();
        if parts && let Some(filter) = parts::widened(&self.options.parts, &had, &self.score) {
            aside.filter = Some(std::mem::replace(&mut self.options.parts, filter));
        }
        let replaced: Vec<Id> = turned
            .into_iter()
            .filter(|&(part, was)| {
                let at = self.score.parts.iter().position(|held| held.id == part);
                at.is_some_and(|at| parts::played(&self.score, at) != was)
            })
            .map(|(part, _)| part)
            .chain(replaced)
            .collect();
        // The entry stays in its place, so that Undo gives back the same list.
        for sound in &mut self.sounds {
            if replaced.contains(&sound.part) && sound.program.is_some() {
                aside.programs.push((sound.part, sound.program.take()));
            }
        }
        // With its last page break gone the score no longer has the source's
        // pages. Kept, their count would squeeze the music at the next break.
        let pages = &mut self.options.page.source_pages;
        if pages.is_some() && otofu_engrave::source_pages(&self.score).is_none() {
            aside.source_pages = Some(pages.take());
        }
        self.undo.push(Record::Score {
            commands: inverses,
            aside,
        });
        // A new edit is a new branch: what was undone is no longer reachable.
        self.redo.clear();
        self.revision += 1;
        Ok(Changed {
            added,
            parts,
            ..self.redraw(tried)
        })
    }

    /// Puts back what `aside` holds, and leaves in it what was there.
    fn swap_aside(&mut self, aside: &mut Aside) {
        if let Some(filter) = &mut aside.filter {
            std::mem::swap(filter, &mut self.options.parts);
        }
        if let Some(pages) = &mut aside.source_pages {
            std::mem::swap(pages, &mut self.options.page.source_pages);
        }
        for (part, program) in &mut aside.programs {
            match self.sounds.iter_mut().find(|sound| sound.part == *part) {
                Some(sound) => std::mem::swap(program, &mut sound.program),
                None => {
                    if let Some(chosen) = program.take() {
                        self.sounds.push(Sound {
                            program: Some(chosen),
                            ..Sound::new(*part)
                        });
                    }
                }
            }
        }
    }

    /// Undoes the last edit, or answers `None` where there is nothing to undo.
    pub fn undo(&mut self) -> Option<Changed> {
        let changed = match self.undo.pop()? {
            Record::Score {
                commands: inverses,
                mut aside,
            } => {
                // What goes on the redo stack is what applying the inverses
                // just produced, not the commands that were originally
                // applied. Only an inverse that came back from a successful
                // apply is known to fit the score as it now stands.
                let parts = reparts(&inverses);
                let redo = self.score.apply_all(inverses).ok()?;
                let added = self.brought_about(&redo);
                self.swap_aside(&mut aside);
                self.redo.push(Record::Score {
                    commands: redo,
                    aside,
                });
                Changed {
                    added,
                    parts,
                    ..self.reengrave()
                }
            }
            Record::Layout { view, options } => {
                let swapped = self.swap_layout(view, options);
                self.redo.push(Record::Layout {
                    view,
                    options: swapped,
                });
                self.reengrave()
            }
        };
        self.revision += 1;
        Some(changed)
    }

    /// Redoes the last undone edit.
    pub fn redo(&mut self) -> Option<Changed> {
        let changed = match self.redo.pop()? {
            Record::Score {
                commands,
                mut aside,
            } => {
                let parts = reparts(&commands);
                let inverses = self.score.apply_all(commands).ok()?;
                let added = self.brought_about(&inverses);
                self.swap_aside(&mut aside);
                self.undo.push(Record::Score {
                    commands: inverses,
                    aside,
                });
                Changed {
                    added,
                    parts,
                    ..self.reengrave()
                }
            }
            Record::Layout { view, options } => {
                let swapped = self.swap_layout(view, options);
                self.undo.push(Record::Layout {
                    view,
                    options: swapped,
                });
                self.reengrave()
            }
        };
        self.revision += 1;
        Some(changed)
    }

    /// The ids an applied batch minted, read off the inverses it answered
    /// with.
    ///
    /// An insertion inverts to the removal that undoes it, and a removal names
    /// what it removes, so the inverses are where the new ids surface. An
    /// inserted event is followed by the notes it holds, since entering a
    /// chord is one command and what a caller selects afterwards is the notes.
    fn brought_about(&self, inverses: &[Command]) -> Vec<Id> {
        // A spanner taken off and put back was there before.
        let restored: HashSet<Id> = inverses
            .iter()
            .filter_map(|inverse| match inverse {
                Command::InsertSpanner { spanner, .. } => Some(spanner.id),
                _ => None,
            })
            .collect();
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
                Command::RemoveSpanner { id } if restored.contains(id) => {}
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

    /// Sets the shown view's settings as one undoable edit: the score's in the
    /// score view, the part's own in a part view. `None`, with nothing pushed,
    /// where they equal what the view already has.
    ///
    /// The view's `parts` is not the caller's to change, so it is put back.
    /// A page size or a staff size changes nearly every page, which the answer
    /// will say.
    pub fn set_options(&mut self, mut options: EngraveOptions) -> Option<Changed> {
        options.parts = self.engraved.parts.clone();
        if options == self.engraved {
            return None;
        }
        // Kept with the parts that are gone, which Undo may bring back.
        options.parts = match self.view {
            View::Score => self.options.parts.clone(),
            View::Part(id) => Parts::Only(vec![id]),
        };
        let before = self.swap_layout(self.view, Some(Box::new(options)));
        self.undo.push(Record::Layout {
            view: self.view,
            options: before,
        });
        // A new edit is a new branch: what was undone is no longer reachable.
        self.redo.clear();
        self.revision += 1;
        Some(self.reengrave())
    }

    /// Stores `options` as `view`'s own settings, with `None` removing a part's
    /// entry, and answers what was stored before. The shown view is derived
    /// again when it is next engraved.
    fn swap_layout(
        &mut self,
        view: View,
        options: Option<Box<EngraveOptions>>,
    ) -> Option<Box<EngraveOptions>> {
        match view {
            View::Score => {
                options.map(|options| Box::new(std::mem::replace(&mut self.options, *options)))
            }
            View::Part(id) => {
                let own = Parts::Only(vec![id]);
                let at = self
                    .part_layouts
                    .iter()
                    .position(|entry| entry.parts == own);
                match (at, options) {
                    (Some(at), Some(options)) => Some(Box::new(std::mem::replace(
                        &mut self.part_layouts[at],
                        *options,
                    ))),
                    (Some(at), None) => Some(Box::new(self.part_layouts.remove(at))),
                    (None, Some(options)) => {
                        self.part_layouts.push(*options);
                        None
                    }
                    (None, None) => None,
                }
            }
        }
    }

    /// What the shown view writes out as MusicXML: the whole score, or the
    /// shown part alone.
    pub fn shown_score(&self) -> Cow<'_, Score> {
        match self.view {
            View::Score => Cow::Borrowed(&self.score),
            View::Part(id) => Cow::Owned(
                self.score
                    .part_alone(id)
                    .expect("a shown part is a part of the score"),
            ),
        }
    }

    /// Engraves again and says which pages came out different.
    fn reengrave(&mut self) -> Changed {
        self.redraw(None)
    }

    /// [`Session::reengrave`], where `tried` is what the score as it now stands
    /// was engraved to already, if its settings are still the same.
    fn redraw(&mut self, tried: Option<Tried>) -> Changed {
        self.tried.set(None);
        // A part that is gone, by an edit or by Undo, is not shown any more.
        if let View::Part(id) = self.view
            && !self.score.parts.iter().any(|part| part.id == id)
        {
            self.view = View::Score;
        }
        self.engraved = self.engraved_for(self.view);
        if !self.drawn {
            return Changed::default();
        }
        let before = std::mem::take(&mut self.layout);
        self.layout = match tried {
            Some(tried) if tried.engraved == self.engraved => tried.layout,
            _ => self.engrave(&self.score),
        };
        self.drawing = to_drawlist(&self.layout, &self.font);
        let faint = self.faint_pages();
        let shown = std::mem::replace(&mut self.faint, faint);
        Changed {
            pages: self.layout.pages.len(),
            redraw: (0..self.layout.pages.len().max(before.pages.len()))
                .filter(|page| {
                    let marks = |held: &BTreeMap<usize, hidden::Faint>| {
                        held.get(page).map(|faint| &faint.marks)
                            != self.faint.get(page).map(|faint| &faint.marks)
                    };
                    // A hidden note can change with nothing printed changing.
                    before.pages.get(*page) != self.layout.pages.get(*page) || marks(&shown)
                })
                .filter(|page| *page < self.layout.pages.len())
                .collect(),
            // Re-engraving mints nothing; the caller that applied a batch
            // fills this and `parts` in from what the batch answered with.
            added: Vec::new(),
            parts: false,
        }
    }

    /// Engraves `score`, the session's own or a copy tried out, as the shown
    /// view does.
    fn engrave(&self, score: &Score) -> Layout {
        // The marks a part view repeats are only drawn: the score never holds
        // them, so a source naming one points past the end of its list.
        let score = match self.view {
            View::Score => Cow::Borrowed(score),
            View::Part(id) => Cow::Owned(score.with_shared_marks(id)),
        };
        engrave(&score, &self.font, self.text.as_ref(), &self.engraved)
    }
}

/// What [`Session::apply_replacing`] is told about the pitches of a batch.
enum Pitches {
    /// A note the batch moves keeps its sound. The first `taken_back` commands
    /// undo earlier edits, so they move nothing.
    Kept { taken_back: usize },
    /// Each is written for the bar it goes to.
    Written,
}

/// Whether a batch puts another list of parts in.
fn reparts(commands: &[Command]) -> bool {
    commands
        .iter()
        .any(|command| matches!(command, Command::SetParts { .. }))
}

/// The indices of the notes of a chord or a grace, ordered by staff position,
/// lowest first.
fn note_order(notes: &[Note]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by_key(|&index| staffpos::diatonic(&notes[index]));
    order
}

/// The chord's highest note by staff position — what a click on the chord,
/// or a step onto it, answers.
fn highest(chord: &Chord) -> &Note {
    chord
        .notes
        .iter()
        .max_by_key(|note| staffpos::diatonic(note))
        .expect("a chord holds at least one note")
}

/// The chord's lowest note by staff position.
fn lowest(chord: &Chord) -> &Note {
    chord
        .notes
        .iter()
        .min_by_key(|note| staffpos::diatonic(note))
        .expect("a chord holds at least one note")
}

fn is_dynamic(direction: &Direction) -> bool {
    matches!(direction.kind, DirectionKind::Dynamic(_))
}

/// Whether an event holds its place without being seen, which
/// [`Session::step`] passes over rather than stopping on.
fn is_spacer(event: &Event) -> bool {
    matches!(event, Event::Rest(rest) if !rest.visible)
}

/// Whether nothing of a chord's notes, or of a rest, is printed.
fn unprinted(event: &Event) -> bool {
    match event {
        Event::Chord(chord) => chord.is_hidden(),
        Event::Rest(rest) => !rest.visible,
    }
}

/// The event of another voice of `measure` that starts at `onset` and holds
/// no change of its own, the first such voice in `measure.voices` order —
/// where a whole voice carrying a change is removed, this is what the change
/// moves onto instead of the reading of every other voice silently switching.
fn sibling_event_at_onset(
    measure: &Measure,
    skip: usize,
    onset: Beats,
    time: &TimeSignature,
) -> Option<Id> {
    for (index, voice) in measure.voices.iter().enumerate() {
        if index == skip {
            continue;
        }
        let mut acc = Beats::default();
        for event in &voice.events {
            if acc == onset {
                if event.clef_change().is_none() {
                    return Some(event.id());
                }
                break;
            }
            if acc > onset {
                break;
            }
            acc += event.whole_notes(time);
        }
    }
    None
}

/// The pitch a place on the diatonic ladder spells under a key.
///
/// What is sounded, not what is printed: a note on the F line in G major
/// sounds F sharp with no accidental beside it.
fn spell(diatonic: i32, key: &Key) -> Pitch {
    let step = Step::from_diatonic_index(diatonic);
    Pitch::altered(
        step,
        key.alteration_quarters(step),
        diatonic.div_euclid(7) as i8,
    )
}

/// What a note at a staff position is written as, under the clef and key
/// [`Session::in_force`] read there.
///
/// A percussion staff has no pitch to spell, so the answer is the position
/// itself, written the way an unpitched note is written: a step and an
/// octave read against a treble clef.
/// What applying a batch does to a score, the mending of changes of instrument
/// and the signs it leaves notes needing included. Answers what undoes it; a
/// refused batch leaves the score as it was.
///
/// The preview of an entry carries its batch out on a copy with this, so that
/// it shows what the click would leave.
fn carried_out(
    score: &mut Score,
    mut commands: Vec<Command>,
    taken_back: usize,
    keep_sound: bool,
    form: QuarterForm,
) -> Result<Vec<Command>, EditError> {
    let lacked = lacking_signs(score, form);
    let mut before = switches::Before::of(score);
    let rest = commands.split_off(taken_back);
    let mut first = score.apply_all(commands)?;
    if let Some(before) = &mut before
        && taken_back > 0
    {
        before.taken_back(score);
    }
    let mut inverses = match score.apply_all(rest) {
        Ok(inverses) => inverses,
        Err(refused) => {
            score
                .apply_all(first)
                .expect("what was just applied is taken back");
            return Err(refused);
        }
    };
    inverses.append(&mut first);
    // Only an edit that moves notes can do that, and a script states where
    // its notes stand.
    if keep_sound
        && before
            .as_ref()
            .is_some_and(|before| before.brought_across(score))
    {
        score
            .apply_all(inverses)
            .expect("what was just applied is taken back");
        return Err(EditError::AcrossDrums);
    }
    if let Some(before) = before {
        let mut mended = before.mend(score, keep_sound);
        mended.append(&mut inverses);
        inverses = mended;
    }
    let signs = lacking_signs(score, form)
        .into_iter()
        // A note left as it was stays unsigned, also where the batch has
        // changed which form of quarter-tone sign it would get.
        .filter(|&(note, (placement, sign))| {
            lacked
                .get(&note)
                .is_none_or(|&(was, old)| (was, old.quarters()) != (placement, sign.quarters()))
        })
        .map(|(note, (_, sign))| Command::SetAccidental {
            note,
            accidental: Some(sign),
        })
        .collect();
    let mut undone = score
        .apply_all(signs)
        .expect("a sign goes on a note just read");
    undone.append(&mut inverses);
    Ok(undone)
}

fn placement_for(force: &InForce, position: i32) -> NotePlacement {
    if force.clef.shape == ClefShape::Percussion {
        let diatonic = position + Clef::TREBLE.bottom_line_position();
        return NotePlacement::Unpitched {
            display: Some((
                Step::from_diatonic_index(diatonic),
                diatonic.div_euclid(7) as i8,
            )),
            sound: None,
        };
    }
    NotePlacement::Pitched(spell(
        position + force.clef.bottom_line_position(),
        &force.key,
    ))
}

/// The written value of at most one dot whose length under `time` is exactly
/// `length`, if the metre's grid has one.
///
/// Used to give a written value to a whole-measure or otherwise unwritten
/// rest becoming a note: a length like five quarters in a row has none, and
/// [`Session::rest_toggle`] leaves a rest like that alone rather than guess.
fn filled_value(length: Beats, time: &TimeSignature) -> Option<Duration> {
    NoteValue::ALL
        .into_iter()
        .flat_map(|value| (0..=1u8).map(move |dots| Duration::dotted(value, dots)))
        .find(|duration| duration.whole_notes(time) == length)
}

/// What [`Session::plan_voice`] answers for one voice, split by the phase
/// each command belongs to in the batch [`Session::deletion`] assembles.
#[derive(Default)]
struct VoicePlan {
    directions: Vec<Command>,
    refill: Vec<Command>,
    tuplet: Vec<Command>,
    removes: Vec<Command>,
}

/// The clef, key, metre and instrument a measure is read under, gathered in one
/// walk because every caller wanting one has to make the same one.
struct InForce {
    clef: Clef,
    key: Key,
    time: TimeSignature,
    /// `None` where the part plays its own.
    switch: Option<InstrumentSwitch>,
}

impl InForce {
    /// Takes what a measure states, leaving what it inherits.
    fn state(&mut self, attributes: &MeasureAttributes) {
        if let Some(clef) = attributes.clef {
            self.clef = clef;
        }
        if let Some(key) = &attributes.key {
            self.key = key.clone();
        }
        if let Some(time) = &attributes.time {
            self.time = time.clone();
        }
        if let Some(switch) = &attributes.switch {
            self.switch = Some(switch.clone());
        }
    }
}

/// The written beam markers a voice needs so that every group is whole, for
/// the voice as it will stand. A bar in free time keeps its written beams
/// instead of having them recomputed, so a move or a removal in it leaves
/// markers whose partner went elsewhere.
///
/// Groups are read the way the score states them (see [`beam::written_runs`]):
/// rests stand inside one, and so does a hidden chord with a marker. A run of
/// one chord is no group and loses its beams; a longer run is written Begin,
/// Continue.., End. A chord whose outermost marker changes keeps no deeper
/// levels, since those pair it with the neighbours it no longer has. Returns
/// the new beams of each event that has to change, and `None` for the others.
fn mended_beams(events: &[&Event]) -> Vec<Option<Vec<BeamAction>>> {
    let mut mended = vec![None; events.len()];
    for run in beam::written_runs(events.iter().copied(), false) {
        let count = run.len();
        for (place, at) in run.into_iter().enumerate() {
            let wanted = match place {
                _ if count == 1 => None,
                0 => Some(BeamAction::Begin),
                place if place + 1 == count => Some(BeamAction::End),
                _ => Some(BeamAction::Continue),
            };
            if let Event::Chord(chord) = events[at]
                && chord.beams.first().copied() != wanted
            {
                mended[at] = Some(wanted.into_iter().collect());
            }
        }
    }
    mended
}

/// Joins each of the `fresh` chords that is under no beam yet, and stands where
/// no chord of `before` began, to the chords beside it that the metre beams it
/// with. Answers whether any was; the markers are still to be mended.
fn join_by_metre(
    time: &TimeSignature,
    before: &[Event],
    standing: &mut [Event],
    fresh: &[usize],
) -> bool {
    let onsets = |events: &[Event]| {
        let mut at = Beats::default();
        events
            .iter()
            .map(|event| {
                let onset = at;
                at += event.whole_notes(time);
                onset
            })
            .collect::<Vec<_>>()
    };
    let taken: HashSet<Beats> = onsets(before)
        .into_iter()
        .zip(before)
        .filter_map(|(at, event)| matches!(event, Event::Chord(_)).then_some(at))
        .collect();
    let starts = onsets(standing);
    let mut plain = otofu_model::Voice::new(1);
    plain.events = standing.to_vec();
    for event in &mut plain.events {
        if let Event::Chord(chord) = event {
            chord.beams.clear();
        }
    }
    let groups = beam::groups(&plain, time);

    let mut joined = false;
    for &index in fresh {
        let bare = matches!(&standing[index], Event::Chord(chord) if chord.beams.is_empty());
        if !bare || taken.contains(&starts[index]) {
            continue;
        }
        let Some(group) = groups.iter().find(|group| group.events.contains(&index)) else {
            continue;
        };
        let (behind, ahead) = (
            index.checked_sub(1).filter(|at| group.events.contains(at)),
            Some(index + 1).filter(|at| group.events.contains(at)),
        );
        let marker = |event: &Event| match event {
            Event::Chord(chord) => chord.beams.first().copied(),
            Event::Rest(_) => None,
        };
        // What a neighbour is to its other side stays.
        let marks = [
            behind.map(|at| match marker(&standing[at]) {
                Some(BeamAction::Continue | BeamAction::End) => (at, BeamAction::Continue),
                _ => (at, BeamAction::Begin),
            }),
            ahead.map(|at| match marker(&standing[at]) {
                Some(BeamAction::Begin | BeamAction::Continue) => (at, BeamAction::Continue),
                _ => (at, BeamAction::End),
            }),
            Some((
                index,
                match (behind, ahead) {
                    (None, _) => BeamAction::Begin,
                    (_, None) => BeamAction::End,
                    _ => BeamAction::Continue,
                },
            )),
        ];
        for (at, action) in marks.into_iter().flatten() {
            if let Event::Chord(chord) = &mut standing[at] {
                chord.beams = vec![action];
            }
        }
        joined = true;
    }
    joined
}

/// Puts chords written into a metred bar back into the group they stand in.
///
/// A bar with written beams is grouped by them alone, so a chord written in
/// with no marker splits the group it stands in. `standing` is the voice as it
/// will stand and `fresh` the indices in it of the events just written, and
/// `before` is the voice they replace. A fresh chord that can take a beam and
/// stands next to a group that ran across its spot is given a marker, and
/// every marker the bar then needs is mended: the fresh chords are rewritten in
/// `standing`, and the markers of any other chord that change are returned.
/// A chord written where none began joins its neighbours by the metre as well,
/// so that entry goes on beaming in a bar with one beam set by hand.
///
/// Nothing changes, and nothing is returned, in a bar in free time (a split is
/// what is written there), in a voice with no written beam, or when no fresh
/// chord joins a group.
fn rejoined_beams(
    time: &TimeSignature,
    before: &[Event],
    standing: &mut [Event],
    fresh: &[usize],
) -> Vec<(usize, Vec<BeamAction>)> {
    let written = |event: &Event| matches!(event, Event::Chord(chord) if !chord.beams.is_empty());
    if matches!(time, TimeSignature::Free) || !before.iter().any(written) {
        return Vec::new();
    }

    // The neighbouring chord is read as it stands, so a run of fresh chords
    // joins one after the other. Rests in between do not end a group.
    let marker = |event: &Event| match event {
        Event::Chord(chord) => Some(chord.beams.first().copied()),
        Event::Rest(_) => None,
    };
    let mut joined = false;
    for &index in fresh {
        let Event::Chord(chord) = &standing[index] else {
            continue;
        };
        if !chord.beams.is_empty() || beam::levels(&standing[index]) == 0 {
            continue;
        }
        let behind = standing[..index].iter().rev().find_map(marker).flatten();
        let ahead = standing[index + 1..].iter().find_map(marker).flatten();
        if matches!(behind, Some(BeamAction::Begin | BeamAction::Continue))
            || matches!(ahead, Some(BeamAction::Continue | BeamAction::End))
        {
            if let Event::Chord(chord) = &mut standing[index] {
                chord.beams = vec![BeamAction::Continue];
            }
            joined = true;
        }
    }
    let was: Vec<Vec<BeamAction>> = standing
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.beams.clone(),
            Event::Rest(_) => Vec::new(),
        })
        .collect();
    joined |= join_by_metre(time, before, standing, fresh);
    if !joined {
        return Vec::new();
    }

    let mut mended = mended_beams(&standing.iter().collect::<Vec<_>>());
    // One written beam switches a metred bar to written grouping, so mending
    // away the last would make the engraver beam by the metre what the source
    // wrote flagged.
    let keeps_written = standing
        .iter()
        .zip(&mended)
        .any(|(event, beams)| match event {
            Event::Chord(chord) => !beams.as_ref().unwrap_or(&chord.beams).is_empty(),
            Event::Rest(_) => false,
        });
    if !keeps_written {
        mended.fill(None);
    }

    let mut changed = Vec::new();
    for ((index, event), beams) in standing.iter_mut().enumerate().zip(mended) {
        let Event::Chord(chord) = event else {
            continue;
        };
        if let Some(beams) = beams {
            chord.beams = beams;
        }
        if !fresh.contains(&index) && chord.beams != was[index] {
            changed.push((index, chord.beams.clone()));
        }
    }
    changed
}

/// What dots go on among `events`, with what each is written as: the chords
/// with a written value, or, where there is no chord, the rests with one.
fn dottable(events: &[&Event]) -> Vec<(Id, NoteValue, u8, Option<TupletRatio>)> {
    let chords = events.iter().any(|event| matches!(event, Event::Chord(_)));
    events
        .iter()
        .filter(|event| matches!(event, Event::Chord(_)) == chords)
        .filter_map(|event| match event.duration() {
            Duration::Written {
                value,
                dots,
                tuplet,
            } => Some((event.id(), value, dots, tuplet)),
            _ => None,
        })
        .collect()
}

/// Whether an event belongs to a tuplet, by either the ratio its duration
/// carries or the bracket starting or ending there. A deletion cannot slide
/// one out without breaking the ratio for every other member, so it is
/// replaced in place with a rest instead.
fn is_tuplet_member(event: &Event) -> bool {
    match event {
        Event::Chord(chord) => {
            chord.duration.tuplet().is_some() || chord.tuplet_start || chord.tuplet_stop
        }
        Event::Rest(rest) => {
            rest.duration.tuplet().is_some() || rest.tuplet_start || rest.tuplet_stop
        }
    }
}

/// What each of two chords of `duration` is written with in a two-note
/// tremolo of the two: the value of both together, under the ratio that keeps
/// its sounding length. `None` in a tuplet, or where no value fits.
fn paired_duration(duration: Duration) -> Option<Duration> {
    let Duration::Written {
        value,
        dots,
        tuplet: None,
    } = duration
    else {
        return None;
    };
    Some(Duration::Written {
        value: NoteValue::ALL
            .into_iter()
            // Pairs written with flags are not drawn as one.
            .find(|longer| longer.halved() == Some(value) && longer.flag_count() == 0)?,
        dots,
        tuplet: Some(TREMOLO_PAIR_RATIO),
    })
}

/// A slot of a broken two-chord tremolo pair, brought down to its sounding
/// value with the pairing ratio dropped. Anything not written under
/// [`TREMOLO_PAIR_RATIO`] is returned unchanged, and a value with no shorter
/// step (the shortest written value already) is left as it is, since halving
/// it further has nowhere to go.
fn broken_pair_duration(duration: Duration) -> Duration {
    match duration {
        Duration::Written {
            value,
            dots,
            tuplet: Some(ratio),
        } if ratio == TREMOLO_PAIR_RATIO => match value.halved() {
            Some(halved) => Duration::Written {
                value: halved,
                dots,
                tuplet: None,
            },
            None => duration,
        },
        _ => duration,
    }
}

/// A stretch of a voice as [`walk`] reads it: one event, or a whole tuplet.
struct Stretch {
    had: Beats,
    /// The length it is changed to.
    now: Option<Beats>,
    /// A rest that a push may take up, and that what a change frees may join.
    absorbable: bool,
    /// What stands for it unless it is taken up.
    stands: Vec<Laid>,
}

/// One event of a voice as it will stand.
enum Laid {
    Kept(Id),
    New(Rest),
}

/// The voice as it stands once the changed stretches have their new lengths,
/// the absorbable rests giving up or taking in the difference. `limit` is what
/// the stretches may run to, and `spell` writes silence from a position for a
/// length. `None` where there is no room, or no rest spells the silence.
fn walk(
    stretches: Vec<Stretch>,
    limit: Beats,
    spell: impl Fn(Beats, Beats) -> Option<Vec<Rest>>,
) -> Option<Vec<Laid>> {
    let filled: Beats = stretches.iter().map(|stretch| stretch.had).sum();
    let mut laid = Vec::new();
    // Silence still to be written (positive) or push still to be taken up
    // (negative), carried along the voice. `dirty` says a change reached it: a
    // run of rests nothing reached is left as it was written, however it is
    // spelled.
    let mut slack = Beats::default();
    let mut dirty = false;
    let mut run: Vec<Stretch> = Vec::new();
    let mut pos = Beats::default();
    let flush = |slack: &mut Beats,
                 dirty: &mut bool,
                 run: &mut Vec<Stretch>,
                 pos: &mut Beats,
                 laid: &mut Vec<Laid>|
     -> Option<()> {
        if !*dirty {
            *pos += *slack;
            *slack = Beats::default();
            laid.extend(run.drain(..).flat_map(|stretch| stretch.stands));
            return Some(());
        }
        run.clear();
        if *slack < Beats::default() {
            return Some(());
        }
        laid.extend(spell(*pos, *slack)?.into_iter().map(Laid::New));
        *pos += *slack;
        *slack = Beats::default();
        *dirty = false;
        Some(())
    };
    for stretch in stretches {
        if stretch.absorbable {
            slack += stretch.had;
            run.push(stretch);
            continue;
        }
        // Silence given up with no rest reached yet travels on, and what
        // follows moves earlier.
        if !(dirty && run.is_empty() && slack > Beats::default()) {
            flush(&mut slack, &mut dirty, &mut run, &mut pos, &mut laid)?;
        }
        if let Some(now) = stretch.now {
            // Measured into the slack rather than `pos`: a push still owed
            // moves this event later.
            slack += stretch.had - now;
            dirty = true;
        }
        pos += stretch.now.unwrap_or(stretch.had);
        laid.extend(stretch.stands);
    }
    // `pos + slack` is always where the voice ended before, so a push nothing
    // took up shows as `pos` running past it. It may use the unwritten end of a
    // short voice but not cross the limit. Silence left over runs to where the
    // voice ended, or to the limit where an overfull bar ran past it.
    if pos > limit && pos > filled {
        return None;
    }
    if slack > Beats::default() {
        slack = (filled.min(limit) - pos).max(Beats::default());
    }
    flush(&mut slack, &mut dirty, &mut run, &mut pos, &mut laid)?;
    Some(laid)
}

/// The events of a bar as they will stand, from its voice's stretches. A bar
/// in free time has no length to fill, so it just grows or shrinks. `end` is
/// where the bar's music ends on any staff: a pickup or another bar shorter
/// than its metre must not grow in one voice alone.
fn bar_walk(
    stretches: Vec<Stretch>,
    time: &TimeSignature,
    end: Beats,
) -> Result<Vec<Laid>, RhythmRefusal> {
    if matches!(time, TimeSignature::Free) {
        return Ok(stretches
            .into_iter()
            .flat_map(|stretch| stretch.stands)
            .collect());
    }
    walk(stretches, time.measure_length().min(end), |from, length| {
        let spelled = insert::written_rests(time, from, length)?;
        Some(spelled.into_iter().map(Rest::new).collect())
    })
    .ok_or(RhythmRefusal::NoRoom)
}

/// What turns the voice holding `events` into `laid`: the removal of what is
/// not kept, and the insertion of the new rests, each after the kept event
/// before it.
fn relaid(at: VoiceRef, events: &[Event], laid: Vec<Laid>) -> (Vec<Command>, Vec<Command>) {
    let mut kept = HashSet::new();
    let mut after = None;
    let mut inserts = Vec::new();
    for piece in laid {
        match piece {
            Laid::Kept(id) => {
                kept.insert(id);
                after = Some(id);
            }
            Laid::New(rest) => inserts.push(Command::InsertEvent {
                voice: at,
                after,
                event: Event::Rest(rest),
            }),
        }
    }
    // Backwards, so that rests sharing an anchor end up in order.
    inserts.reverse();
    let removes = events
        .iter()
        .filter(|event| !kept.contains(&event.id()))
        .map(|event| Command::RemoveEvent { id: event.id() })
        .collect();
    (removes, inserts)
}

/// A caret as the spot [`Session::entry_in`] takes, the onset kept exactly.
fn spot_at(caret: Caret) -> Spot {
    Spot {
        part: caret.part,
        staff: caret.staff,
        measure: caret.measure,
        // Entry does not read it: the event already says where its notes
        // stand.
        position: staffpos::MIDDLE_POSITION,
        before: caret.onset,
        after: caret.onset,
        across: 0.0,
    }
}

/// A rest refilling freed time: a spacer where every event it replaces held
/// its place without being seen, and an ordinary rest otherwise.
fn silence_rest(spacer: bool, duration: Duration) -> Rest {
    if spacer {
        Rest::spacer(duration)
    } else {
        Rest::new(duration)
    }
}

/// Moves `directions` from an event at onset `from` to one at onset `to`,
/// keeping each at the bar position it was written at: a direction's offset
/// is measured from the event it hangs on, so re-homing it onto a different
/// event without adjusting the offset would silently drag it to wherever that
/// event sits.
fn rehomed(directions: Vec<Direction>, from: Beats, to: Beats) -> Vec<Direction> {
    if from == to {
        return directions;
    }
    directions
        .into_iter()
        .map(|mut direction| {
            direction.offset += from - to;
            direction
        })
        .collect()
}

/// Puts `directions` ahead of whatever the first event already carries. Does
/// nothing where there is nothing to move or nowhere to put it.
fn prepend_directions(events: &mut [Event], directions: &[Direction]) {
    if directions.is_empty() {
        return;
    }
    if let Some(first) = events.first_mut() {
        let mut merged = directions.to_vec();
        merged.extend(first.directions().to_vec());
        *first.directions_mut() = merged;
    }
}

/// A length as a number, for comparing one against another.
///
/// Onsets themselves stay exact; this is only ever used to decide which of two
/// boundaries a point is nearer.
/// A piece of written text, kept apart by what setting it takes rather than by
/// what it says.
enum Written<'a> {
    /// One of the six credits of a title block, which is set by replacing the
    /// whole block.
    Credit(&'a Option<String>),
    /// A part's or a group's name, either the full one or the abbreviation,
    /// which are set as a pair.
    Label(&'a Option<String>),
    Said(&'a String),
}

/// The index into a chord's or rest's list that a source of `kind` names. A
/// source of another kind, or one naming the thing itself, names none.
fn listed(id: Id, nth: u16, kind: Attached) -> Option<usize> {
    match Source::nth(id, nth).attachment()? {
        (found, index) if found == kind => Some(index),
        _ => None,
    }
}

/// Which credit an `nth` beside a title block's id names.
fn credit(info: &ScoreInfo, nth: u16) -> Option<&Option<String>> {
    Some(match nth {
        ScoreInfo::TITLE => &info.title,
        ScoreInfo::SUBTITLE => &info.subtitle,
        ScoreInfo::COMPOSER => &info.composer,
        ScoreInfo::ARRANGER => &info.arranger,
        ScoreInfo::LYRICIST => &info.lyricist,
        ScoreInfo::COPYRIGHT => &info.copyright,
        _ => return None,
    })
}

fn credit_mut(info: &mut ScoreInfo, nth: u16) -> Option<&mut Option<String>> {
    Some(match nth {
        ScoreInfo::TITLE => &mut info.title,
        ScoreInfo::SUBTITLE => &mut info.subtitle,
        ScoreInfo::COMPOSER => &mut info.composer,
        ScoreInfo::ARRANGER => &mut info.arranger,
        ScoreInfo::LYRICIST => &mut info.lyricist,
        ScoreInfo::COPYRIGHT => &mut info.copyright,
        _ => return None,
    })
}

/// Which of a part's or a group's two names an `nth` beside its id names. The
/// abbreviation is the only one that is not the full name, so anything else
/// reads as the full one.
fn label<'a>(
    name: &'a Option<String>,
    abbreviation: &'a Option<String>,
    nth: u16,
) -> &'a Option<String> {
    match nth {
        Part::ABBREVIATION => abbreviation,
        _ => name,
    }
}

fn label_mut<'a>(
    name: &'a mut Option<String>,
    abbreviation: &'a mut Option<String>,
    nth: u16,
) -> &'a mut Option<String> {
    match nth {
        Part::ABBREVIATION => abbreviation,
        _ => name,
    }
}

/// Where an entered event falls in a voice: see [`Session::landing`].
struct Landing<'a> {
    at: VoiceRef,
    events: &'a [Event],
    /// The start of each event, from the start of the measure.
    onsets: Vec<Beats>,
    time: TimeSignature,
    /// How long the events run, which is less than a bar where the voice is
    /// short and more where it is overfull.
    filled: Beats,
    /// How long it may run, see [`Session::room_in`].
    room: Beats,
    /// Where the entered event starts.
    onset: Beats,
    /// The first event an overwrite writes over, and where that stretch
    /// begins. An insert reads `rest` instead.
    first: usize,
    from: Beats,
    /// Where the onset fell in silence: the index of the rest that holds it
    /// and where that rest starts, or `events.len()` and `filled` where it
    /// fell in the space past the last event. `None` where it fell on a note.
    rest: Option<(usize, Beats)>,
}

/// Hands out the ids an entry names before it is applied.
struct Mint<I: Iterator<Item = Id>>(I);

impl<I: Iterator<Item = Id>> Mint<I> {
    fn id(&mut self) -> Id {
        self.0.next().expect("unminted ids do not run out")
    }

    /// Gives every id in `event` that has none one: the event's, its notes',
    /// and its graces' and their notes'.
    fn adopt(&mut self, event: &mut Event) {
        for id in ids_mut(event) {
            if !id.is_assigned() {
                *id = self.id();
            }
        }
    }

    /// Gives every id in `event` a new one, and answers each old id with the
    /// one that replaced it.
    fn renew(&mut self, event: &mut Event) -> Vec<(Id, Id)> {
        ids_mut(event)
            .into_iter()
            .map(|id| (std::mem::replace(id, self.id()), *id))
            .collect()
    }
}

/// The ids of an event in the order [`Event::ids`] lists them.
fn ids_mut(event: &mut Event) -> Vec<&mut Id> {
    match event {
        Event::Chord(chord) => {
            let mut ids = vec![&mut chord.id];
            ids.extend(chord.notes.iter_mut().map(|note| &mut note.id));
            for grace in &mut chord.graces {
                ids.push(&mut grace.id);
                ids.extend(grace.notes.iter_mut().map(|note| &mut note.id));
            }
            ids
        }
        Event::Rest(rest) => vec![&mut rest.id],
    }
}

/// A stretch of a voice to write again, as indices into its events and the
/// moments it runs between. [`silence_around`] finds one holding only rests;
/// an entry widens it over whatever the entered event covers.
struct Silence {
    /// The first event of the run, and one past the last. Equal where the
    /// silence is the space past the voice's last event, which removes
    /// nothing.
    first: usize,
    last: usize,
    from: Beats,
    to: Beats,
}

/// A rest that can be rewritten on its own, which a rest inside a tuplet
/// cannot.
fn is_plain_rest(event: &Event) -> bool {
    matches!(event, Event::Rest(_)) && !is_tuplet_member(event)
}

/// Where the event `index` of a voice ends: where the next one starts, since a
/// whole-bar rest is as long as `filled` says rather than as its metre.
fn end_of(onsets: &[Beats], filled: Beats, index: usize) -> Beats {
    onsets.get(index + 1).copied().unwrap_or(filled)
}

/// The run of rests a moment falls in, or nothing where it falls on a note.
///
/// A bar often reads as several rests in a row, and entering a note into the
/// first of them has to answer for all of them: rewriting only the one it
/// landed in leaves the bar longer than its metre. A rest inside a tuplet is
/// not part of a run, because rewriting one means rewriting the tuplet.
fn silence_around(
    events: &[Event],
    onsets: &[Beats],
    filled: Beats,
    room: Beats,
    wanted: f64,
) -> Option<Silence> {
    let restful = |index: usize| is_plain_rest(&events[index]);

    let landed = (0..events.len()).find(|&index| {
        let end = end_of(onsets, filled, index);
        as_length(onsets[index]) <= wanted && wanted < as_length(end)
    });
    let Some(landed) = landed else {
        // Past everything written. The rest of the bar is silence nobody has
        // written down, and an empty voice is the whole of it.
        return (filled < room).then_some(Silence {
            first: events.len(),
            last: events.len(),
            from: filled,
            to: room,
        });
    };
    if !restful(landed) {
        return None;
    }

    let mut first = landed;
    while first > 0 && restful(first - 1) {
        first -= 1;
    }
    let mut last = landed + 1;
    while last < events.len() && restful(last) {
        last += 1;
    }
    Some(Silence {
        first,
        last,
        from: onsets[first],
        to: end_of(onsets, filled, last - 1),
    })
}

/// The grid an entered event rounds to, which is its own written value.
///
/// A whole-measure rest and a captured length set no grid of their own, so
/// they fall back to the beat — the coarsest thing that is always meaningful.
fn grid(event: &Event, time: &TimeSignature) -> Beats {
    match event.duration().value() {
        Some(value) => value.whole_notes(),
        None => Beats::new(1, time.beat_type().max(1) as i64),
    }
}

/// The grid position nearest `wanted`, kept inside `[from, to)`.
fn snapped(from: Beats, to: Beats, step: Beats, wanted: f64) -> Beats {
    if step <= Beats::default() {
        return from;
    }
    let steps = ((wanted - as_length(from)) / as_length(step)).round() as i64;
    let mut onset = from + step * Beats::from_integer(steps.max(0));
    while onset >= to && onset > from {
        onset -= step;
    }
    onset.max(from)
}

/// Where the point of a spot falls, as a length from the start of its measure.
/// `across` is a fraction of the gap's width and not of its duration, so this
/// is an estimate: it says which moment was meant and nothing more exact than
/// that.
fn pointed(spot: Spot) -> f64 {
    let before = as_length(spot.before);
    (before + spot.across as f64 * (as_length(spot.after) - before)).max(0.0)
}

fn as_length(beats: Beats) -> f64 {
    *beats.numer() as f64 / *beats.denom() as f64
}
