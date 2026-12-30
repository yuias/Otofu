//! What a window shows of its document: which page, and at what zoom.

use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
};

use otofu_drawlist::{DrawItem, FontKind, FontSpec, FontStyle, Page, Point, Rect, Text, TextAlign};
use otofu_engrave::{
    EngraveOptions, Target,
    layout::{MarkRole, Source},
    paint::TEXT_FONT_FAMILY,
};
use otofu_font::TextMetrics;
use otofu_model::{
    Accidental, Clef, Command, Duration, EditError, Event, EventAt, Hairpin, Id, Instrument,
    Located, NameLanguage, NoteValue, NoteheadShape, QuarterForm, Score, ScoreInfo, TimeSignature,
    TupletRatio,
};
use otofu_playback::Moment;
use otofu_session::{
    Aim, Bar, BarAt, BarChange, BarEdit, BarMarks, BarRange, BarRefusal, BreakSign, CaretLine,
    Changed, EntryMode, GraceRefusal, Graced, HeldBars, KeyEntry, KeyEvent, Leave as TypeLeave,
    LengthKey, LengthRefusal, LengthStep, Lengths, LineGrip, LineKind, LineStop, MarkChange,
    Marked, PartEdit, PartRefusal, PartsDone, PlaceMarks, Pressed, Reading, RhythmRefusal,
    StaffText, TempoText, TextKind, Toward, TypeLine, TypePlace, TypeSpot, With,
};

use crate::{
    actions::Action,
    dialogs::new_score::interface_names,
    doc::Doc,
    i18n::{Msg, tr, trf},
    playback::Selected,
    prefs::Paper,
    status::{self, Hint},
};

/// How far off a click may land and still pick a mark, in logical points.
const HIT_SLACK: f32 = 3.0;

/// The most notes one gesture sounds: what two hands play at once. More is a
/// passage, which would only be a noise when sounded together.
const MOST_HEARD: usize = 10;

/// The clefs a staff of pitched notes can be given, in the order menus and
/// dialogs offer them.
pub const CLEFS: [(Clef, Msg); 6] = [
    (Clef::TREBLE, Msg::MapClefTreble),
    (Clef::BASS, Msg::MapClefBass),
    (Clef::ALTO, Msg::MapClefAlto),
    (
        Clef {
            line: 4,
            ..Clef::ALTO
        },
        Msg::MapClefTenor,
    ),
    (
        Clef {
            octave_change: -1,
            ..Clef::TREBLE
        },
        Msg::MapClefTreble8vb,
    ),
    (
        Clef {
            octave_change: -1,
            ..Clef::BASS
        },
        Msg::MapClefBass8vb,
    ),
];

/// The heads the Notehead key cycles through and the page menu offers, in the
/// web editor's order.
pub const HEADS: [NoteheadShape; 8] = [
    NoteheadShape::Normal,
    NoteheadShape::X,
    NoteheadShape::CircleX,
    NoteheadShape::Diamond,
    NoteheadShape::Triangle,
    NoteheadShape::Cross,
    NoteheadShape::Slash,
    NoteheadShape::Square,
];

/// The dynamics the page menu offers, softest first and then the accents.
pub const DYNAMICS: [(&str, Msg); 11] = [
    ("ppp", Msg::DynamicPpp),
    ("pp", Msg::DynamicPp),
    ("p", Msg::DynamicP),
    ("mp", Msg::DynamicMp),
    ("mf", Msg::DynamicMf),
    ("f", Msg::DynamicF),
    ("ff", Msg::DynamicFf),
    ("fff", Msg::DynamicFff),
    ("fp", Msg::DynamicFp),
    ("sf", Msg::DynamicSf),
    ("sfz", Msg::DynamicSfz),
];

/// What the status line is about. The words are chosen when it is read.
#[derive(Debug, Clone)]
enum Status {
    Opened {
        name: String,
        count: usize,
    },
    Nothing,
    /// A click on a staff where the engine would not enter a note.
    Refused,
    /// The note just entered waits to be a grace of the next one.
    GraceWaiting,
    /// No note follows for a grace to lead to.
    GraceNoNote,
    /// The document was just written to its file.
    Saved,
    /// The view was just written to this file, by name.
    Exported(String),
    /// The picks, as they are now.
    Selection,
    /// What the next click enters, as it is now.
    Entering,
    Entered {
        value: NoteValue,
        /// Whether a rest went in rather than a note.
        rest: bool,
        onset: otofu_model::Beats,
        /// The mode that click used, which an Option click turns around.
        mode: EntryMode,
    },
    Typing(MarkRole),
    TypingVerse(u8),
    /// The field along the notes holds what is no chord name.
    NotChord,
    /// Syllables that had no note left.
    LeftOver(usize),
    Cleared,
    Retyped(String),
    /// What the engine refused, in its own words.
    Failed(String),
    /// Why a command on the selected bars did nothing.
    BarsRefused(BarRefusal),
    /// Why a value or a dot was not put on.
    RhythmRefused(RhythmRefusal),
    /// The lengths mode found no note to start on.
    LengthsNone,
    /// Why a key of the lengths mode did nothing.
    LengthsRefused(LengthRefusal),
    /// What a change of the parts did, which the page may not show at once.
    /// With nothing to say of it the line is empty.
    Parts {
        /// The message that says the part was added, removed or moved.
        done: Option<Msg>,
        /// The part's name, empty where it has none, and its place, which the
        /// line is worded from when it is read.
        label: String,
        at: usize,
        octaves: i8,
        /// What the message of the octaves names, where only some bars of the
        /// part may have moved.
        instrument: Option<Instrument>,
        parted: bool,
        /// The bars whose tempo, rehearsal mark or sign is gone.
        homeless: Vec<u32>,
    },
    /// A part with notes was asked to change to or from drums.
    DrumsRefused,
    /// Bars with notes would go to or from drums.
    SwitchDrumsRefused,
}

impl Status {
    /// What an edit that could not be applied says.
    fn failed(error: EditError) -> Self {
        match error {
            EditError::AcrossDrums => Self::SwitchDrumsRefused,
            _ => Self::Failed(error.to_string()),
        }
    }
}

/// Where the chord or rest an id names, or a note or grace of which it names,
/// stands.
fn event_of(score: &Score, id: Id) -> Option<EventAt> {
    match score.locate(id)? {
        Located::Chord(at)
        | Located::Rest(at)
        | Located::Note { event: at, .. }
        | Located::Grace { event: at, .. }
        | Located::GraceNote { event: at, .. } => Some(at),
        _ => None,
    }
}

/// Whether the pick is of a note or rest itself, not of a mark written on it.
fn is_note_ink(pick: &Pick) -> bool {
    pick.source.attachment().is_none()
        && matches!(
            pick.role,
            MarkRole::Notehead
                | MarkRole::Rest
                | MarkRole::Accidental
                | MarkRole::AugmentationDot
                | MarkRole::Stem
                | MarkRole::Flag
                | MarkRole::Beam
                | MarkRole::LedgerLine
        )
}

fn entry_mode_name(mode: EntryMode) -> &'static str {
    tr(match mode {
        EntryMode::Insert => Msg::EntryInsert,
        EntryMode::Overwrite => Msg::EntryOverwrite,
    })
}

/// One thing the selection holds: what was clicked on and what the engine
/// says it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub source: Source,
    pub role: MarkRole,
    pub reading: Option<Reading>,
    /// The bars selected from a click on a staff line: a staff line is drawn
    /// once across its system, so its source names the whole staff, and the
    /// bar is what the click meant. A pick with bars is the only one held.
    pub bars: Option<PickedBars>,
}

/// A selected block of bars, and what it holds in the score as it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct PickedBars {
    pub range: BarRange,
    pub held: HeldBars,
}

/// A source as the page's drawing list names it.
pub fn drawn(source: Source) -> otofu_drawlist::Source {
    otofu_drawlist::Source {
        id: source.id.number(),
        nth: source.nth,
    }
}

/// What the zoom follows as the window changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Width,
    Page,
}

/// The widest a fitted page is drawn, against its printed size: past this a
/// wide window spends its width on a page too large to read whole.
const FIT_MOST: f32 = 2.0;
/// The room kept around the sheet, in logical points, widened on both sides by
/// the palette's reach so that a page fitted to the width does not run under
/// it.
const GUTTER: (f32, f32) = (160.0, 76.0);
/// The zoom range is this far either side of the printed size.
const ZOOM_RANGE: f32 = 4.0;
const ZOOM_IN: f32 = 1.25;
const ZOOM_OUT: f32 = 0.8;

/// Logical points per staff space at which the page is its printed size on a
/// screen of the CSS reference density (96 points per inch).
pub fn printed_size(page: &Page) -> f32 {
    page.staff_space_mm * 96.0 / 25.4
}

/// The zoom at which `page` fills the room that is left once the gutter is
/// taken off, kept within a quarter and `FIT_MOST` times its printed size.
fn fitted(fit: Fit, page: &Page, room: (f32, f32)) -> f32 {
    let across = (room.0 - GUTTER.0) / (page.size.width_mm / page.staff_space_mm);
    let down = (room.1 - GUTTER.1) / (page.size.height_mm / page.staff_space_mm);
    let wanted = match fit {
        Fit::Width => across,
        Fit::Page => across.min(down),
    };
    let printed = printed_size(page);
    wanted.min(printed * FIT_MOST).max(printed / ZOOM_RANGE)
}

/// One zoom step, kept within the zoom range.
fn stepped(zoom: f32, page: &Page, factor: f32) -> f32 {
    let printed = printed_size(page);
    (zoom * factor)
        .max(printed / ZOOM_RANGE)
        .min(printed * ZOOM_RANGE)
}

/// What replaces the document, and so has to wait until its edits are saved or
/// given up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    Close,
    /// Start a score from the New Score dialog.
    New,
    Open,
    /// Import a MusicXML file.
    Import,
    /// Import a MIDI file, always through its options dialog.
    ImportMidi,
}

/// A piece of text being typed over. Until it is committed it is not part of
/// the score.
#[derive(Debug, Clone, PartialEq)]
pub struct Typing {
    /// What in the score the text is, which names it to `wording` and
    /// `rewording` and the ink to the page. A field along the notes is named by
    /// `along` instead, and holds its note here.
    pub source: Source,
    pub role: MarkRole,
    /// What the field holds now.
    pub text: String,
    /// The ink it stands over, in staff spaces on the page shown.
    pub rect: Rect,
    /// Cap height, in staff spaces.
    pub size: f32,
    pub align: TextAlign,
    pub font: FontSpec,
    /// Set for a field that goes from note to note.
    pub along: Option<Along>,
}

/// Where a field that goes along the notes stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Along {
    pub at: TypePlace,
    /// The field's text at the last call to the session, or as it set it.
    pub(crate) was: String,
    /// The text the field was given at `at`, which `Leave::Join` is told in
    /// place of `was`. Empty where it came with the rest of a text that was cut,
    /// since what is written there has not been opened.
    given: String,
    /// The page `at` is drawn on.
    pub page: usize,
    /// The note selected when typing ends.
    owner: Id,
    /// The ink of the syllable or chord name, where one is written.
    ink: Option<Source>,
    /// Which typing this is, so that the field tells a new one from a move.
    pub(crate) run: u64,
    /// Changes with each place and text the field is given.
    pub(crate) stop: u64,
    /// Whether the text given is to be selected whole.
    pub(crate) whole: bool,
}

/// What the status line says while the field along the notes stands at `at`.
fn typing_status(at: TypePlace) -> Status {
    match at {
        TypePlace::Syllable { verse, .. } => Status::TypingVerse(verse),
        TypePlace::ChordName { .. } => Status::Typing(MarkRole::ChordSymbol),
    }
}

/// What the app has to do once the editor has acted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    None,
    /// The page shown has to be drawn again.
    Redraw,
    /// The paper colour is a preference of the app, not of the document.
    Paper(Paper),
    /// Ask the window to close. Unsaved edits are asked about when the close
    /// request arrives, whichever way it was made.
    Close,
    /// Pick a file to replace the document with.
    Leave(Leave),
    /// The same, but the document has edits to ask about first.
    Unsaved(Leave),
    /// Show the File Info dialog.
    FileInfo,
    /// Show the Page Layout dialog.
    Layout,
    /// Show the Time Signature dialog for the bars held.
    TimeSignature,
    /// Show the Change Instrument dialog for the bars held.
    ChangeInstrument,
    /// Show the Tuplet dialog for the notes and rests held.
    Tuplet,
    /// Show the Ending Numbers dialog for the bars held.
    EndingNumbers,
    /// Show the Custom Key dialog for the bars held.
    CustomKey,
    /// Show the Text dialog for what is held, on the kind given where the
    /// request settles it.
    Text(Option<TextKind>),
    /// Show the Tempo Mark dialog for what is held.
    Tempo,
    /// Pick a file and write the PDF.
    ExportPdf,
    ExportMusicXml,
    /// Write the document, to a file picked first when `as_new` or when it has
    /// none yet.
    Save {
        as_new: bool,
    },
}

/// An end of a line that a press took hold of.
struct HeldEnd {
    grip: LineGrip,
    /// The page it was taken up on; a drag does not go to another.
    page: usize,
    /// Set once the pointer has gone past the slip, which makes it a drag.
    moved: bool,
    /// Where the pointer has it now.
    stop: Option<LineStop>,
}

/// The open document and how it is being looked at.
pub struct Editor {
    doc: Doc,
    index: usize,
    /// Logical points per staff space.
    zoom: f32,
    /// `None` once the zoom has been set by hand.
    fit: Option<Fit>,
    /// The workspace's size in logical points, once it has been measured.
    room: Option<(f32, f32)>,
    picks: Vec<Pick>,
    hovered: Option<Source>,
    /// The bar under the pointer, where it rests on a staff line.
    hovered_bar: Option<BarAt>,
    status: Status,
    /// Where the page should scroll to once it is next drawn, in staff
    /// spaces: the entry that navigation moved the selection to.
    reveal: Option<Rect>,
    /// The selected bars on the page shown, after a command that moved
    /// systems: the page scrolls where the window holds none of them.
    reveal_bars: Vec<Rect>,
    /// Whether a click puts a note in rather than selecting.
    entering: bool,
    /// Whether a click pushes what is there along or writes over it.
    mode: EntryMode,
    /// The value a click enters, kept while selecting so that the mode comes
    /// back where it was left. Grace notes have `grace_value` instead.
    value: NoteValue,
    /// The voice a new note joins, or the bar's own.
    voice: Option<u8>,
    /// Whether a click enters a rest; off outside entry. Keys are not affected.
    rests: bool,
    /// Whether a click enters a grace note; off outside entry, and never on
    /// with `rests`.
    gracing: bool,
    /// The value in force while `gracing`, so that switching it off gives
    /// `value` back.
    grace_value: NoteValue,
    /// Where a keyboard's next note goes, and which of its keys are held.
    keys: KeyEntry,
    /// The mode that gives notes their lengths one after another, where it is
    /// on, never together with `entering`. The selection is its current note.
    lengths: Option<Lengths>,
    /// Set when a click edited the page shown, for the window to draw it again.
    redraw: bool,
    /// The action opening the dialog that a double-click on a mark asked for,
    /// until the window takes it.
    double_clicked: Option<Action>,
    /// The notes that the last gesture, or the keys since, are to be heard
    /// as, until the window asks for them.
    heard: Vec<Id>,
    /// What a press on a note found, kept until the drag starts: a click that
    /// never slips needs none of it.
    grabbed: Option<Target>,
    /// The notes a drag is moving; empty outside a drag.
    dragged: Vec<Id>,
    /// How far the pointer has taken them, in lines and spaces (up is positive).
    drag_steps: i32,
    /// The end of a line under the press, instead of a note.
    held_end: Option<HeldEnd>,
    /// Whether the pointer rests where a press would take hold of an end.
    over_end: bool,
    /// The text being typed into, if any.
    typing: Option<Typing>,
    /// Numbers the runs and stops of [`Along`].
    stops: u64,
    /// Where the last right-click landed, kept while it is over text so that
    /// Edit Text opens what a double-click there would.
    context_text: Option<Point>,
    /// [`Editor::line_rows`], with the selection it was asked about. The menu
    /// is built on every frame it is open, and working these out over a large
    /// selection takes longer than a frame.
    line_rows: RefCell<Option<LineRows>>,
    /// [`Editor::key_form`], with the revision and the preference it was found
    /// for: finding it reads every note, and the page menu asks on every frame.
    key_form: Cell<Option<((u64, QuarterForm), QuarterForm)>>,
}

/// A selection, and the lines the menu offers for it with their ticks.
type LineRows = (Vec<Source>, Vec<(LineKind, bool)>);

impl Editor {
    /// Shows the first page, fitted to the width.
    pub fn new(doc: Doc) -> Self {
        let zoom = printed_size(doc.session().draw(0).expect("a score has a first page"));
        let status = Status::Opened {
            name: doc.name().to_owned(),
            count: doc.session().page_count(),
        };
        Self {
            doc,
            index: 0,
            zoom,
            fit: Some(Fit::Width),
            room: None,
            picks: Vec::new(),
            hovered: None,
            hovered_bar: None,
            status,
            reveal: None,
            reveal_bars: Vec::new(),
            entering: false,
            mode: EntryMode::Insert,
            value: NoteValue::Quarter,
            voice: None,
            rests: false,
            gracing: false,
            grace_value: NoteValue::Eighth,
            keys: KeyEntry::default(),
            lengths: None,
            redraw: false,
            double_clicked: None,
            heard: Vec::new(),
            grabbed: None,
            dragged: Vec::new(),
            drag_steps: 0,
            held_end: None,
            over_end: false,
            typing: None,
            stops: 0,
            context_text: None,
            line_rows: RefCell::new(None),
            key_form: Cell::new(None),
        }
    }

    pub fn doc(&self) -> &Doc {
        &self.doc
    }

    /// An edit made through this has to be followed by [`Editor::settle`].
    pub fn doc_mut(&mut self) -> &mut Doc {
        &mut self.doc
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn page(&self) -> Option<&Page> {
        self.doc.session().draw(self.index)
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn fit(&self) -> Option<Fit> {
        self.fit
    }

    /// The zoom as a percentage of the printed size.
    pub fn percent(&self) -> u32 {
        self.page().map_or(100, |page| {
            (self.zoom / printed_size(page) * 100.0).round() as u32
        })
    }

    /// Shows another page. A page the score does not have is ignored.
    pub fn show(&mut self, wanted: usize) {
        if wanted < self.doc.session().page_count() {
            self.index = wanted;
            self.refit();
        }
    }

    pub fn picks(&self) -> &[Pick] {
        &self.picks
    }

    /// The selection as the page's drawing list names its sources, which is
    /// what is drawn in the selection colour. Selected bars are not in it:
    /// their source is the whole staff's, and the page draws the bars
    /// themselves ([`Editor::picked_bars`]).
    pub fn selected(&self) -> HashSet<otofu_drawlist::Source> {
        self.picks
            .iter()
            .filter(|pick| pick.bars.is_none())
            .map(|pick| drawn(pick.source))
            .collect()
    }

    pub fn hovered(&self) -> Option<otofu_drawlist::Source> {
        self.hovered.map(drawn)
    }

    /// The bar under the pointer, as drawn on the page shown.
    pub fn hovered_bar(&self) -> Option<Bar> {
        let range = BarRange::one(self.hovered_bar?);
        self.doc
            .session()
            .bars_in(self.index, &range)
            .into_iter()
            .next()
    }

    /// The selected bars drawn on the page shown.
    pub fn picked_bars(&self) -> Vec<Bar> {
        self.bars().map_or_else(Vec::new, |bars| {
            self.doc.session().bars_in(self.index, &bars.range)
        })
    }

    /// What a Play starts from: the selected bars, or else the earliest of
    /// the selected things that stand somewhere in the music. A mark answers
    /// for the note, chord or rest it belongs to, and a slur for its first
    /// chord. A part's name, a title, a clef and a barline stand nowhere, and
    /// bars the pages no longer draw count as nothing selected.
    pub fn selected_to_play(&self) -> Option<Selected> {
        let session = self.doc.session();
        if let Some(bars) = self.bars() {
            return Some(Selected::Bars(session.bars_taken(&bars.range)?));
        }
        self.picks
            .iter()
            .filter_map(|pick| session.moment(pick.source.id))
            .min()
            .map(|(measure, onset)| Selected::From(Moment { measure, onset }))
    }

    /// The part of the selection: that of its first pick, or of the bar the
    /// selected bars began at.
    pub fn selected_part(&self) -> Option<Id> {
        let score = self.doc.session().score();
        let pick = self.picks.first()?;
        let at = match &pick.bars {
            Some(bars) => bars.range.from.part,
            None => match score.locate(pick.source.id)? {
                Located::Part { part }
                | Located::Staff { part, .. }
                | Located::Measure { part, .. }
                | Located::Spanner { part, .. } => part,
                _ => event_of(score, pick.source.id)?.part,
            },
        };
        score.parts.get(at).map(|part| part.id)
    }

    /// Whether a block of bars is what is selected.
    pub fn holds_bars(&self) -> bool {
        self.bars().is_some()
    }

    /// The selected block of bars, where that is what is held.
    fn bars(&self) -> Option<&PickedBars> {
        self.picks.first()?.bars.as_ref()
    }

    /// Says on the status line that the view was written to `path`.
    pub fn exported(&mut self, path: &std::path::Path) {
        let name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        self.status = Status::Exported(name);
    }

    /// Says on the status line that the document was just saved.
    pub fn saved(&mut self) {
        self.status = Status::Saved;
    }

    /// The status line: what the selection is, or what the last gesture did.
    /// It is worded here, not when the gesture happened, so a change of
    /// language reaches it at once.
    pub fn status(&self) -> String {
        match &self.status {
            Status::Opened { name, count } => trf(
                Msg::StatusOpened,
                &[("name", name), ("count", &count.to_string())],
            ),
            Status::Nothing => tr(Msg::StatusNothing).to_owned(),
            Status::Refused => tr(Msg::StatusRefused).to_owned(),
            Status::GraceWaiting => tr(Msg::StatusGraceWaiting).to_owned(),
            Status::GraceNoNote => tr(Msg::StatusGraceNoNote).to_owned(),
            Status::Saved => trf(Msg::StatusSaved, &[("name", self.doc.name())]),
            Status::Exported(name) => trf(Msg::StatusExported, &[("name", name)]),
            Status::Selection => self
                .length_status()
                .unwrap_or_else(|| status::describe(&self.picks)),
            Status::Entering => {
                let voice = self.voice.map_or_else(
                    || tr(Msg::VoiceAuto).to_owned(),
                    |number| number.to_string(),
                );
                let value = if self.rests {
                    status::rest_name(self.value())
                } else if self.gracing {
                    let value = status::value_name(self.value());
                    trf(Msg::ValueAsGrace, &[("value", &value)])
                } else {
                    status::value_name(self.value())
                };
                trf(
                    Msg::StatusEntering,
                    &[
                        ("value", &value),
                        ("voice", &voice),
                        ("mode", entry_mode_name(self.mode)),
                    ],
                )
            }
            Status::Entered {
                value,
                rest,
                onset,
                mode,
            } => trf(
                Msg::StatusEntered,
                &[
                    (
                        "value",
                        &if *rest {
                            status::rest_name(*value)
                        } else {
                            status::value_name(*value)
                        },
                    ),
                    ("onset", &status::fraction(*onset)),
                    ("mode", entry_mode_name(*mode)),
                ],
            ),
            Status::Typing(role) => trf(Msg::StatusTyping, &[("role", &status::role_name(*role))]),
            Status::NotChord => tr(Msg::StatusNotChord).to_owned(),
            Status::TypingVerse(number) => {
                trf(Msg::StatusVerse, &[("number", &number.to_string())])
            }
            Status::LeftOver(count) => trf(Msg::StatusLeftOver, &[("count", &count.to_string())]),
            Status::Cleared => tr(Msg::StatusCleared).to_owned(),
            Status::Retyped(text) => trf(Msg::StatusRetyped, &[("text", text)]),
            Status::Failed(message) => message.clone(),
            Status::BarsRefused(refusal) => {
                let message = match refusal {
                    BarRefusal::EveryBar => Msg::StatusEveryBar,
                    BarRefusal::Uneven => Msg::StatusUnevenBars,
                    BarRefusal::NotBars => Msg::StatusNotBars,
                    BarRefusal::Metre => Msg::StatusBarsMetre,
                    BarRefusal::Drums => Msg::StatusSwitchDrums,
                    // `perform` never stores this one, since it says nothing.
                    BarRefusal::Gone => Msg::StatusNothing,
                    BarRefusal::NoFirstEnding => Msg::StatusNoFirstEnding,
                    BarRefusal::EndingNumbers => Msg::StatusEndingNumbers,
                    BarRefusal::Crosses { number } => {
                        return trf(Msg::StatusBarsCrossing, &[("number", &number.to_string())]);
                    }
                    BarRefusal::HasNotes => Msg::StatusHasNotes,
                    BarRefusal::NoRoom { number } => {
                        return trf(Msg::StatusBarsNoRoom, &[("number", &number.to_string())]);
                    }
                };
                tr(message).to_owned()
            }
            Status::RhythmRefused(refusal) => tr(match refusal {
                RhythmRefusal::NoRoom => Msg::StatusNoRoom,
                RhythmRefusal::NoRoomInTuplet => Msg::StatusNoRoomInTuplet,
                RhythmRefusal::NotATuplet => Msg::StatusNotATuplet,
            })
            .to_owned(),
            Status::LengthsNone => tr(Msg::StatusLengthsNone).to_owned(),
            Status::LengthsRefused(refusal) => {
                let message = match *refusal {
                    LengthRefusal::NoRoom => Msg::StatusLengthsNoRoom,
                    LengthRefusal::NoRoomInTuplet => Msg::StatusNoRoomInTuplet,
                    LengthRefusal::NotATuplet => Msg::StatusNotATuplet,
                    LengthRefusal::Crosses { number } => {
                        return trf(Msg::StatusBarsCrossing, &[("number", &number.to_string())]);
                    }
                    LengthRefusal::NoTie => Msg::StatusLengthsNoTie,
                    LengthRefusal::LastNote => {
                        let key = Action::Enter.keys(crate::MAC).join("+");
                        return trf(Msg::StatusLengthsLast, &[("key", &key)]);
                    }
                    LengthRefusal::NoPlace => Msg::StatusRefused,
                };
                tr(message).to_owned()
            }
            Status::Parts {
                done,
                label,
                at,
                octaves,
                instrument,
                parted,
                homeless,
            } => {
                let part = match label.is_empty() {
                    true => trf(Msg::ViewPartUnnamed, &[("number", &(at + 1).to_string())]),
                    false => label.clone(),
                };
                let done = done.map(|msg| trf(msg, &[("part", &part)]));
                let octaves = (*octaves != 0).then(|| {
                    let message = match (octaves.unsigned_abs(), *octaves < 0) {
                        (1, true) => Msg::StatusPartsOctaveDown,
                        (1, false) => Msg::StatusPartsOctaveUp,
                        (_, true) => Msg::StatusPartsOctavesDown,
                        (_, false) => Msg::StatusPartsOctavesUp,
                    };
                    let count = octaves.unsigned_abs().to_string();
                    let moved = instrument.map_or(part.as_str(), |instrument| {
                        instrument.row().name(interface_names())
                    });
                    trf(message, &[("part", moved), ("count", &count)])
                });
                let parted = parted.then(|| tr(Msg::StatusPartsParted).to_owned());
                let lost = match homeless.as_slice() {
                    [] => None,
                    [bar] => Some(trf(Msg::StatusPartsLostBar, &[("bar", &bar.to_string())])),
                    bars => {
                        let bars: Vec<String> = bars.iter().map(u32::to_string).collect();
                        Some(trf(Msg::StatusPartsLostBars, &[("bars", &bars.join(", "))]))
                    }
                };
                let said: Vec<String> = [done, octaves, parted, lost]
                    .into_iter()
                    .flatten()
                    .collect();
                said.join(" \u{b7} ")
            }
            Status::DrumsRefused => tr(Msg::StatusPartsDrums).to_owned(),
            Status::SwitchDrumsRefused => tr(Msg::StatusSwitchDrums).to_owned(),
        }
    }

    /// The status line of the lengths mode: the note it is at, or that none is
    /// selected. `None` outside the mode, and where something else or more is
    /// selected, which is described as while selecting.
    fn length_status(&self) -> Option<String> {
        let lengths = self.lengths.as_ref()?;
        if self.picks.is_empty() {
            return Some(tr(Msg::StatusLengthsNone).to_owned());
        }
        let session = self.doc.session();
        let score = session.score();
        let current = lengths.current();
        let events: Vec<EventAt> = current
            .iter()
            .filter_map(|&id| event_of(score, id))
            .collect();
        if !(self.picks.iter().all(is_note_ink) && self.unit_alone()) {
            return None;
        }
        let mut pitches: Vec<String> = Vec::new();
        for &id in current {
            if let Some(Reading::Note { placement, .. }) = session.read(id) {
                let pitch = status::spelled(placement);
                // Once for all the pieces of a tied note.
                if !pitches.contains(&pitch) {
                    pitches.push(pitch);
                }
            }
        }
        let what = if !pitches.is_empty() {
            pitches.join(" ")
        } else if events
            .iter()
            .all(|&at| matches!(score.event(at), Some(Event::Rest(_))))
        {
            tr(Msg::RoleRest).to_owned()
        } else {
            return None;
        };
        let value = status::duration_name(lengths.duration(session)?);
        Some(trf(
            Msg::StatusLengths,
            &[("what", &what), ("value", &value)],
        ))
    }

    /// What the keys offer for the selection, or for entering notes.
    pub fn hints(&self, mac: bool) -> Vec<Hint> {
        // A field being typed in has the keys.
        let on = self.lengths.is_some() && self.bars().is_none() && self.typing.is_none();
        if on && self.unit_alone() {
            return status::length_hints(!self.picks.is_empty(), mac);
        }
        status::hints(
            &self.doc.session().held(&self.ids()),
            self.entering.then_some(!self.picks.is_empty()),
            // A grace click neither inserts nor overwrites.
            (!self.gracing).then_some(self.mode),
            self.bars().is_some(),
            mac,
        )
    }

    /// What the selection resolves to, which says what the signs can act on.
    pub fn held(&self) -> otofu_session::Held {
        self.doc.session().held(&self.ids())
    }

    pub fn entering(&self) -> bool {
        self.entering
    }

    /// The value the palette shows, which is what goes in next.
    pub fn value(&self) -> NoteValue {
        if self.gracing {
            self.grace_value
        } else {
            self.value
        }
    }

    pub fn voice(&self) -> Option<u8> {
        self.voice
    }

    pub fn mode(&self) -> EntryMode {
        self.mode
    }

    pub fn rests(&self) -> bool {
        self.rests
    }

    pub fn gracing(&self) -> bool {
        self.gracing
    }

    /// Whether the lengths mode is on.
    pub fn setting_lengths(&self) -> bool {
        self.lengths.is_some()
    }

    /// Whether the palette's value buttons are the digits of the lengths mode,
    /// rather than the choice of what goes in next.
    pub fn values_are_keys(&self) -> bool {
        self.bars().is_none() && self.unit_alone()
    }

    /// The value the palette marks: in the lengths mode the current note's,
    /// which is none where no one value writes it, else the one that goes in
    /// next.
    pub fn shown_value(&self) -> Option<NoteValue> {
        if !self.values_are_keys() {
            return Some(self.value());
        }
        if !self.holds_event() {
            return None;
        }
        match self.lengths.as_ref()?.duration(self.doc.session())? {
            Duration::Written { value, .. } => Some(value),
            _ => None,
        }
    }

    /// Whether the lengths mode is on and nothing but its current unit, or
    /// nothing at all, is selected, bars aside.
    fn unit_alone(&self) -> bool {
        self.lengths
            .as_ref()
            .is_some_and(|lengths| lengths.holds(self.doc.session(), &self.ids()))
    }

    /// Whether a note or rest is among what is selected.
    fn holds_event(&self) -> bool {
        let score = self.doc.session().score();
        self.ids()
            .into_iter()
            .any(|id| event_of(score, id).is_some())
    }

    /// In the lengths mode, makes what has just been selected the current note,
    /// so that the caret, the status and the palette show it before a key comes.
    fn follow_selection(&mut self) {
        if self.bars().is_some() {
            return;
        }
        let ids = self.ids();
        let Some(lengths) = &mut self.lengths else {
            return;
        };
        if !lengths.follow(self.doc.session(), &ids) {
            return;
        }
        // A click on one piece of a note cut at a barline is a click on the
        // note.
        if !matches!(self.picks.as_slice(), [only] if is_note_ink(only)) {
            return;
        }
        let current = lengths.current().to_vec();
        let score = self.doc.session().score();
        let mut events = current.iter().filter_map(|&id| event_of(score, id));
        let first = events.next();
        if events.any(|at| Some(at) != first) {
            self.select(&current);
        }
    }

    /// Selects the notes or rests the lengths mode names.
    fn select(&mut self, ids: &[Id]) {
        // Left as they are where they are these already: a grace chosen by its
        // stem is picked no other way.
        let held = self.ids();
        let same = held.len() == ids.len() && ids.iter().all(|id| held.contains(id));
        if same && self.bars().is_none() {
            return;
        }
        let session = self.doc.session();
        self.picks = ids
            .iter()
            .filter_map(|&id| match session.read(id) {
                Some(Reading::Grace { .. }) => Some(self.pick(Source::new(id), MarkRole::Stem)),
                _ => self.owner_pick(id),
            })
            .collect();
    }

    /// Starts the lengths mode, or starts it anew where it is on with no note or
    /// rest selected.
    fn start_lengths(&mut self) {
        self.commit_text();
        if self.lengths.is_some() && self.bars().is_none() && self.holds_event() {
            return;
        }
        let ids = self.ids();
        let bars = self.bars().map(|bars| bars.range);
        // Before entry is left, which is what says where playing began.
        let started = Lengths::start(
            self.doc.session(),
            &mut self.keys,
            &ids,
            bars.as_ref(),
            self.voice,
            self.index,
        );
        let Some(lengths) = started else {
            self.status = Status::LengthsNone;
            return;
        };
        if self.entering {
            self.set_mode(false);
        }
        let current = lengths.current().to_vec();
        self.lengths = Some(lengths);
        self.select(&current);
        self.describe();
        if let Some(&first) = current.first() {
            self.follow_caret(first);
        }
    }

    /// The key of the lengths mode `action` is, where it goes to the mode: it is
    /// on, no bars are selected, and nothing but the current unit, or nothing
    /// at all, is selected. The arrows go to it from several notes too, to one
    /// of which they lead. A mark is acted on as while selecting.
    fn length_key(&self, action: Action) -> Option<LengthKey> {
        let on = self.lengths.is_some() && self.bars().is_none();
        let arrow = matches!(action, Action::Next | Action::Previous);
        let taken = if arrow {
            self.picks.is_empty() || self.holds_event()
        } else {
            self.unit_alone()
        };
        if !on || !taken {
            return None;
        }
        Some(match action {
            Action::Value(value) => LengthKey::Value(value),
            Action::Dot => LengthKey::Dot,
            Action::Tie => LengthKey::Tie,
            Action::Tuplet => LengthKey::Tuplet,
            Action::EnterRest => LengthKey::Rest,
            Action::Next => LengthKey::Next,
            Action::Previous => LengthKey::Previous,
            // A selected mark comes off by itself, as while selecting.
            Action::Delete => {
                let picks: Vec<_> = self.picks.iter().map(|p| (p.source, p.role)).collect();
                if self.doc.session().erasure(&picks).is_some() {
                    return None;
                }
                LengthKey::Delete
            }
            _ => return None,
        })
    }

    /// Selects and shows what a key of the lengths mode did, or says why it did
    /// nothing. Returns whether the page shown has to be drawn again.
    fn length_step(&mut self, step: Result<LengthStep, EditError>) -> bool {
        match step {
            // The status stays: it may still say why the key before was refused.
            Ok(LengthStep::Ignored) => false,
            Ok(LengthStep::Refused(refusal)) => {
                self.status = Status::LengthsRefused(refusal);
                false
            }
            Ok(LengthStep::Done {
                changed,
                select,
                heard,
            }) => {
                // Before `settle`, which follows the selection.
                self.select(&select);
                let redraw = changed.is_some_and(|changed| self.settle(&changed));
                self.describe();
                // Added rather than replaced, as for the keys of entry.
                self.heard.extend(heard);
                if let Some(&first) = select.first() {
                    self.follow_caret(first);
                }
                redraw
            }
            Err(error) => {
                self.status = Status::failed(error);
                false
            }
        }
    }

    /// Switches between entering and selecting. Entering starts with nothing
    /// held, since a click is about to mean something else.
    fn set_mode(&mut self, entering: bool) {
        if entering {
            // Only on switching on: asking again, with nothing held, would
            // send the caret back to the start of the page. Read before the
            // selection is cleared, since that says where to start.
            if !self.entering {
                let ids = self.ids();
                let bars = self.bars().map(|bars| bars.range);
                self.keys
                    .start(self.doc.session(), &ids, bars.as_ref(), self.index);
            }
            self.picks.clear();
            self.announce();
        } else {
            self.keys.release_all();
            self.rests = false;
            self.gracing = false;
            self.describe();
        }
        self.entering = entering;
    }

    /// Chooses what the next click enters. It does not touch the selection:
    /// only the value keys do that, and not while entering.
    pub fn choose_value(&mut self, value: NoteValue) {
        if self.gracing {
            self.grace_value = value;
        } else {
            self.value = value;
        }
        if self.entering {
            self.announce();
        }
    }

    pub fn choose_voice(&mut self, voice: Option<u8>) {
        self.voice = voice;
        if self.entering {
            self.announce();
        }
    }

    /// Makes clicks enter rests or notes; nothing outside entry, where there
    /// is no click to enter with.
    pub fn choose_rests(&mut self, rests: bool) {
        if self.entering {
            self.rests = rests;
            self.gracing &= !rests;
            self.announce();
        }
    }

    /// Makes clicks enter grace notes, or notes again; nothing outside entry.
    pub fn choose_gracing(&mut self, gracing: bool) {
        if self.entering {
            self.gracing = gracing;
            self.rests &= !gracing;
            self.announce();
        }
    }

    /// What the status line says while entering.
    fn announce(&mut self) {
        // A waiting grace note is what the next note entered leads to, unless
        // the click is set to enter something else.
        let waits =
            !self.rests && !self.gracing && self.keys.grace_waits(self.doc.session(), self.voice);
        self.status = match waits {
            true => Status::GraceWaiting,
            false => Status::Entering,
        };
    }

    /// Whether the page shown was edited by a click since this was last asked.
    pub fn take_redraw(&mut self) -> bool {
        std::mem::take(&mut self.redraw)
    }

    /// The notes to sound for what the gestures since the last call did: the
    /// note entered, or the chord it joined; a notehead or stem clicked; the
    /// notes moved or given an accidental; and each note a keyboard's key
    /// added. Selecting more than one thing, bars, rests and marks, undo, redo
    /// and paste sound nothing.
    pub fn take_heard(&mut self) -> Vec<Id> {
        std::mem::take(&mut self.heard)
    }

    fn hear(&mut self, notes: Vec<Id>) {
        self.heard = if notes.len() <= MOST_HEARD {
            notes
        } else {
            Vec::new()
        };
    }

    /// The notes of the chord that `id`, a note or the chord itself, is in.
    fn chord_notes(&self, id: Id) -> Vec<Id> {
        let score = self.doc.session().score();
        let at = match score.locate(id) {
            Some(Located::Chord(at) | Located::Note { event: at, .. }) => at,
            _ => return Vec::new(),
        };
        match score.event(at) {
            Some(Event::Chord(chord)) => chord.notes.iter().map(|note| note.id).collect(),
            _ => Vec::new(),
        }
    }

    /// Puts a note or rest where a click fell, at `point` on the page shown.
    /// Nothing is picked: in this mode the click is about where the point is
    /// rather than about what is drawn there.
    fn place(&mut self, point: Point, mode: EntryMode) {
        let with = With {
            mode,
            ..self.with()
        };
        let entry = self
            .doc
            .placing(&self.keys, self.index, point, with, self.rests);
        let Some(entry) = entry else {
            let on_staff = self.doc.session().spot(self.index, point).is_some();
            self.status = if on_staff {
                Status::Refused
            } else {
                Status::Nothing
            };
            return;
        };
        let Some(changed) = self.carry_out(Some(entry.commands)) else {
            return;
        };
        self.keys.entered(self.doc.session(), &entry.entered);
        self.redraw |= self.settle(&changed);
        // What went in is what the next gesture is about, so a run of notes
        // can be respelled or stepped without clicking each one again.
        self.picks = entry
            .entered
            .iter()
            .filter_map(|&id| self.owner_pick(id))
            .collect();
        // An entry of one note, or of its tied pieces, is the one note; the
        // chord is for where an entry joins a chord.
        if let Some(&first) = entry.entered.first() {
            let notes = self.chord_notes(first);
            self.hear(notes);
        }
        self.status = Status::Entered {
            value: self.value(),
            rest: self.rests,
            onset: entry.onset,
            mode,
        };
    }

    /// Adds the note at `point` to the chord nearest it.
    fn add_to_chord(&mut self, point: Point) {
        let session = self.doc.session();
        let Some(entry) = session.chording(self.index, point, self.voice) else {
            self.status = match session.spot(self.index, point) {
                Some(_) => Status::Refused,
                None => Status::Nothing,
            };
            return;
        };
        let Some(changed) = self.carry_out(Some(entry.commands)) else {
            return;
        };
        self.keys.entered(self.doc.session(), &entry.entered);
        self.redraw |= self.settle(&changed);
        self.picks = entry
            .entered
            .iter()
            .map(|&id| self.pick(Source::new(id), MarkRole::Notehead))
            .collect();
        if let Some(&added) = entry.entered.first() {
            let notes = self.chord_notes(added);
            self.hear(notes);
        }
        // The value chosen says nothing about a note that takes the chord's.
        self.describe();
    }

    /// Puts a grace note before the note at or right of `point`, or with
    /// `join` adds its note to the grace nearest there.
    fn grace_at(&mut self, point: Point, join: bool) {
        let session = self.doc.session();
        let value = self.value();
        let entry = match session.gracing(self.index, point, value, self.voice, join) {
            Ok(entry) => entry,
            Err(refusal) => {
                // A click off every staff is refused as having no place; it
                // says what any entry click there does.
                self.status = match (session.spot(self.index, point), refusal) {
                    (None, _) => Status::Nothing,
                    (Some(_), GraceRefusal::NoNote) => Status::GraceNoNote,
                    (Some(_), GraceRefusal::NoPlace) => Status::Refused,
                };
                return;
            }
        };
        let Some(changed) = self.carry_out(Some(entry.commands)) else {
            return;
        };
        self.keys.entered(self.doc.session(), &entry.entered);
        self.redraw |= self.settle(&changed);
        self.picks = entry
            .entered
            .iter()
            .filter_map(|&id| self.owner_pick(id))
            .collect();
        // The new note alone: a grace note is in no chord of the score.
        self.hear(entry.entered);
        self.describe();
    }

    /// Acts on a key of a MIDI keyboard going down or up. A press enters a
    /// note while entering, or gives the current note its pitch in the lengths
    /// mode, where `accept` and nothing more than that note is selected; a
    /// release always counts. Returns whether the page shown has to be drawn
    /// again.
    pub fn key(&mut self, event: KeyEvent, accept: bool) -> bool {
        let ids = self.ids();
        let alone = !self.holds_bars() && self.unit_alone();
        if let Some(lengths) = &mut self.lengths {
            let step = self
                .doc
                .length_played(lengths, &ids, event, accept && alone);
            return self.length_step(step);
        }
        let accept = accept && self.entering;
        let with = self.with();
        let pressed = self.doc.key(&mut self.keys, event, accept, with);
        self.keyed(pressed, false)
    }

    /// Alt+G: turns what is held into grace notes or back, or has the note
    /// just entered wait for the one it leads to. Returns whether the page
    /// shown has to be drawn again.
    fn grace(&mut self) -> bool {
        let ids = self.ids();
        match self.doc.grace(&mut self.keys, &ids, self.entering) {
            Ok(Graced::Entered(entry)) => {
                let redraw = self.settle(&entry.changed);
                self.picks = entry
                    .entered
                    .iter()
                    .filter_map(|&id| self.owner_pick(id))
                    .collect();
                self.follow_selection();
                if let Some(&first) = entry.entered.first() {
                    self.follow_caret(first);
                }
                return redraw;
            }
            // Nothing is edited, but the caret moves between the start of the
            // waiting note and its end.
            Ok(Graced::Waiting) => {
                self.status = Status::GraceWaiting;
                self.follow_caret(ids[0]);
            }
            Ok(Graced::Dropped) => {
                self.announce();
                self.follow_caret(ids[0]);
            }
            Ok(Graced::Refused(GraceRefusal::NoNote)) => self.status = Status::GraceNoNote,
            Ok(Graced::Refused(GraceRefusal::NoPlace)) => self.status = Status::Refused,
            Err(error) => self.status = Status::failed(error),
        }
        false
    }

    /// What a key enters is written with.
    fn with(&self) -> With {
        With {
            value: self.value(),
            voice: self.voice,
            mode: self.mode,
        }
    }

    /// Selects and shows what a key entered, or says why it did not. Returns
    /// whether the page shown has to be drawn again.
    fn keyed(&mut self, pressed: Result<Pressed, EditError>, rest: bool) -> bool {
        let entry = match pressed {
            Ok(Pressed::Entered(entry)) => entry,
            Ok(Pressed::Refused) => {
                self.status = Status::Refused;
                return false;
            }
            Ok(Pressed::Ignored) => return false,
            Err(error) => {
                self.status = Status::failed(error);
                return false;
            }
        };
        let redraw = self.settle(&entry.changed);
        self.picks = entry
            .entered
            .iter()
            .filter_map(|&id| self.owner_pick(id))
            .collect();
        // Added rather than replaced: several keys may arrive before the
        // window next asks what to sound.
        self.heard.extend(entry.heard);
        self.status = Status::Entered {
            value: self.value(),
            rest,
            onset: entry.onset,
            mode: self.mode,
        };
        if let Some(&first) = entry.entered.first() {
            self.follow_caret(first);
        }
        redraw
    }

    /// Turns to the caret, which may have left the page of what it follows,
    /// and has it scrolled into view. A caret on a staff that is not drawn
    /// leaves `note` to be shown.
    fn follow_caret(&mut self, note: Id) {
        let caret = self.caret_line().map(|line| {
            let rect = Rect::new(line.x, line.top, line.x, line.bottom);
            (line.page, rect)
        });
        if let Some((page, rect)) = caret.or_else(|| self.doc.session().drawn_at(note)) {
            self.show(page);
            self.reveal = Some(rect);
        }
    }

    /// Where a keyboard's next note goes, or where the current note of the
    /// lengths mode starts, as drawn: none while selecting, or where the staff
    /// it is on is not drawn.
    pub fn caret_line(&self) -> Option<CaretLine> {
        let session = self.doc.session();
        let caret = if self.entering {
            self.keys.caret(session, self.voice)?
        } else {
            // Asked every frame, so selecting stops here.
            let lengths = self.lengths.as_ref()?;
            if self.holds_bars() || self.picks.is_empty() || !self.unit_alone() {
                return None;
            }
            lengths.caret(session)?
        };
        session.caret_line(&caret)
    }

    /// Forgets which keys are held, when the release of one may never come.
    pub fn release_keys(&mut self) {
        self.keys.release_all();
        if let Some(lengths) = &mut self.lengths {
            lengths.release_all();
        }
    }

    /// The ids of what is picked, each once: a note's notehead and its
    /// accidental are separate picks of one id. Selected bars are the notes
    /// and rests in them.
    pub(crate) fn ids(&self) -> Vec<Id> {
        if let Some(bars) = self.bars() {
            return bars.held.ids.clone();
        }
        let mut ids = Vec::new();
        for pick in &self.picks {
            if !ids.contains(&pick.source.id) {
                ids.push(pick.source.id);
            }
        }
        ids
    }

    /// What is picked, for the gestures that tell a mark from the note,
    /// chord or rest it is written on. Selected bars hold no marks.
    fn sources(&self) -> Vec<Source> {
        match self.bars() {
            Some(bars) => bars.held.ids.iter().copied().map(Source::new).collect(),
            None => self.picks.iter().map(|pick| pick.source).collect(),
        }
    }

    /// Carries out an edit of marks, letting go of a selected mark that it took
    /// off or moved.
    fn remark(&mut self, commands: Option<Vec<Command>>) -> Option<Changed> {
        let commands = commands?;
        let held: Vec<Source> = self.picks.iter().map(|pick| pick.source).collect();
        let kept = self.doc.session().still_picked(&held, &commands);
        let changed = self.carry_out(Some(commands))?;
        self.picks.retain(|pick| kept.contains(&pick.source));
        Some(changed)
    }

    /// Sends what a gesture method of the session answered, as one batch so
    /// that one undo puts all of it back. The session answers nothing where
    /// the gesture would change nothing, and nothing is sent then.
    fn carry_out(&mut self, commands: Option<Vec<Command>>) -> Option<Changed> {
        match self.doc.apply(commands?) {
            Ok(changed) => Some(changed),
            Err(error) => {
                self.status = Status::failed(error);
                None
            }
        }
    }

    /// Applies a change of rhythm, or says why there is none.
    fn apply_rhythm(&mut self, edit: Result<Vec<Command>, RhythmRefusal>) -> Option<Changed> {
        match edit {
            // An empty batch would still be a step to undo.
            Ok(commands) => self.carry_out((!commands.is_empty()).then_some(commands)),
            Err(refusal) => {
                self.status = Status::RhythmRefused(refusal);
                None
            }
        }
    }

    /// Applies a tuplet made, changed or taken off and moves entry on past it.
    /// Whether the page shown has to be drawn again.
    fn retupled(&mut self, edit: Result<Vec<Command>, RhythmRefusal>) -> bool {
        let Some(changed) = self.apply_rhythm(edit) else {
            return false;
        };
        // Taking a tuplet off or changing it can take away rests that were held.
        let score = self.doc.session().score();
        self.picks
            .retain(|pick| score.locate(pick.source.id).is_some());
        let ids = self.ids();
        // The next note goes to the tuplet's next place, and a MIDI key still
        // held starts no chord there.
        if self.entering {
            self.keys.rewritten(self.doc.session(), &ids);
        }
        let redraw = self.settle(&changed);
        if self.entering {
            self.announce();
            if let Some(&first) = ids.first() {
                self.follow_caret(first);
            }
        }
        redraw
    }

    /// What the Tuplet dialog is to act on: the selection, the entry mode in
    /// force and, where all of it is in one tuplet, that tuplet's ratio; `None`
    /// where the menu does not offer it.
    pub fn tuplet_asked(&self) -> Option<(Vec<Id>, Option<EntryMode>, Option<TupletRatio>)> {
        let held = self.held();
        if held.chords.is_empty() && held.rests.is_empty() || self.bars().is_some() {
            return None;
        }
        let ids = self.ids();
        let had = self.doc.session().tuplet_ratio(&ids);
        // Held in tuplets whose ratio cannot be changed, there is nothing to ask.
        let offered = had.is_some() || !self.marked().tuplet;
        offered.then(|| (ids, self.entering.then_some(self.mode), had))
    }

    /// Makes the tuplet the Tuplet dialog asks for, of what it was opened on.
    pub fn make_tuplet(&mut self, ids: &[Id], ratio: TupletRatio, entering: Option<EntryMode>) {
        let edit = self.doc.session().make_tuplet(ids, ratio, entering);
        self.redraw |= self.retupled(edit);
    }

    /// Gives the tuplet the Tuplet dialog was opened on its new ratio.
    pub fn change_tuplet(&mut self, ids: &[Id], ratio: TupletRatio) {
        let edit = self.doc.session().change_tuplet(ids, ratio);
        self.redraw |= self.retupled(edit);
    }

    /// What the Ending Numbers dialog is to act on, the bars held and the
    /// numbers of their ending; `None` where the menu does not offer it.
    pub fn ending_asked(&self) -> Option<(BarRange, Vec<u8>)> {
        let numbers = self.bar_marks()?.ending?;
        Some((self.bars()?.range, numbers))
    }

    /// Gives the ending the Ending Numbers dialog was opened on `numbers`.
    pub fn number_ending(&mut self, range: &BarRange, numbers: &[u8]) {
        let edit = self.doc.session().number_ending(range, numbers);
        if let Some(changed) = self.apply_bars(edit) {
            self.redraw |= self.settle(&changed);
        }
    }

    /// What the Custom Key dialog is to act on, the bars held and the signs of
    /// their key, none where it cannot be typed; `None` where the menu does not
    /// offer it.
    pub fn key_asked(&self) -> Option<(BarRange, String)> {
        let key = self.bar_marks()?.key?;
        Some((self.bars()?.range, key.signs().unwrap_or_default()))
    }

    /// Puts `key` on the bars the Custom Key dialog was opened on.
    pub fn change_key(&mut self, range: &BarRange, key: &otofu_model::Key) {
        let edit = self.doc.session().change_key(range, key);
        if let Some(changed) = self.apply_bars(edit) {
            self.redraw |= self.settle(&changed);
        }
    }

    /// Divides the music of the held bars by `time`, as the Time Signature
    /// dialog asks.
    pub fn change_metre(&mut self, time: &TimeSignature) {
        let Some(range) = self.bars().map(|bars| bars.range) else {
            return;
        };
        let edit = self.doc.session().change_metre(&range, time);
        if let Some(changed) = self.apply_bars(edit) {
            self.redraw |= self.settle(&changed);
        }
    }

    /// What the Text dialog is to act on and the words it opens with; `None`
    /// where the menu does not offer it.
    pub fn text_asked(&self) -> Option<(Vec<Source>, StaffText)> {
        let sources = self.sources();
        let held = self.doc.session().place_marks(&sources)?;
        Some((sources, held.text))
    }

    /// What the Tempo Mark dialog is to act on and the tempo it opens with;
    /// `None` where the menu does not offer it.
    pub fn tempo_asked(&self) -> Option<(Vec<Source>, TempoText)> {
        let sources = self.sources();
        let held = self.doc.session().place_marks(&sources)?;
        Some((sources, held.tempo))
    }

    /// What a double-click has asked for since this was last asked: the Tempo
    /// Mark dialog, or the Text dialog on a dynamic.
    pub fn take_double_clicked(&mut self) -> Option<Action> {
        self.double_clicked.take()
    }

    /// Makes the change a dialog of marks asks for, to what it was opened on.
    pub fn set_mark(&mut self, sources: &[Source], change: &MarkChange) {
        let commands = self.doc.session().mark_set(sources, change);
        if let Some(changed) = self.remark(commands) {
            self.redraw |= self.settle(&changed);
        }
    }

    /// The place navigation moved to, once: the page scrolls it into view.
    pub fn take_reveal(&mut self) -> Option<Rect> {
        self.reveal.take()
    }

    fn describe(&mut self) {
        self.follow_selection();
        self.status = Status::Selection;
    }

    /// The pick of a note or rest itself, or nothing for a chord's own id.
    fn owner_pick(&self, id: Id) -> Option<Pick> {
        let role = match self.doc.session().read(id) {
            Some(Reading::Note { .. }) => MarkRole::Notehead,
            None => MarkRole::Rest,
            Some(_) => return None,
        };
        Some(self.pick(Source::new(id), role))
    }

    fn pick(&self, source: Source, role: MarkRole) -> Pick {
        Pick {
            source,
            role,
            reading: self.doc.session().read(source.id),
            bars: None,
        }
    }

    /// The pick of a block of bars, made from the staff line `target` that was
    /// clicked, or `None` where the pages draw none of it.
    fn pick_bars(&self, target: Target, range: BarRange) -> Option<Pick> {
        let held = self.doc.session().bars_held(&range)?;
        Some(Pick {
            bars: Some(PickedBars { range, held }),
            ..self.pick(target.source, target.role)
        })
    }

    /// The pick a hit makes: on a staff line, the bar under `point`, or
    /// `None` where the point names no bar.
    fn pick_at(&self, target: Target, point: Point) -> Option<Pick> {
        if target.role != MarkRole::StaffLine {
            return Some(self.pick(target.source, target.role));
        }
        let bar = self.doc.session().bar_at(self.index, point)?;
        self.pick_bars(target, BarRange::one(bar.into()))
    }

    /// Tells the lengths mode of a click or another choice of a note, after
    /// which a dot means the note chosen, not the one the last key left.
    fn touched(&mut self) {
        if let Some(lengths) = &mut self.lengths {
            lengths.touched();
        }
    }

    /// A click at `point` on the page shown, in staff spaces. Shift adds to
    /// the selection what is hit, or takes it away where it is held already;
    /// on a staff line it extends the selected bars to the bar clicked.
    /// While entering, Shift adds the note to a chord instead, and `alternate`
    /// (Option or Alt) makes this one click use the other entry mode; selecting
    /// ignores it.
    pub fn click(&mut self, point: Point, additive: bool, alternate: bool) {
        self.touched();
        // Before the click enters anything, since an overwrite can take away
        // the note being typed on.
        if self.entering && self.along().is_some() {
            self.commit_text();
        }
        // Before the others: with the Grace button on, Shift makes a grace
        // chord and the other entry mode says nothing.
        if self.entering && self.gracing {
            self.grace_at(point, additive);
            return;
        }
        if self.entering && additive {
            self.add_to_chord(point);
            return;
        }
        if self.entering {
            self.place(point, self.click_mode(alternate));
            return;
        }
        let target = self
            .doc
            .session()
            .hit(self.index, point, HIT_SLACK / self.zoom);
        let Some(target) = target else {
            // A miss with shift down is a miss, not a reason to drop what is held.
            if !additive {
                self.picks.clear();
            }
            self.status = Status::Nothing;
            return;
        };
        let Some(found) = self.pick_at(target, point) else {
            if !additive {
                self.picks.clear();
            }
            self.status = Status::Nothing;
            return;
        };
        let extended = match (&found.bars, self.bars()) {
            (Some(to), Some(from)) if additive => self.pick_bars(
                target,
                BarRange {
                    to: to.range.to,
                    ..from.range
                },
            ),
            _ => None,
        };
        // Bars and notes are not held together: what a command would act on
        // twice, or not at all, could not be told from the page.
        if !additive || found.bars.is_some() || self.bars().is_some() {
            // Adding to a selection or taking from it is not a note played.
            if !additive {
                let notes = match (found.role, &found.reading) {
                    (MarkRole::Notehead, Some(Reading::Note { .. })) => vec![found.source.id],
                    (MarkRole::Stem, Some(Reading::Chord { .. })) => {
                        self.chord_notes(found.source.id)
                    }
                    _ => Vec::new(),
                };
                self.hear(notes);
            }
            self.picks = vec![extended.unwrap_or(found)];
        } else if let Some(at) = self.picks.iter().position(|p| p.source == found.source) {
            self.picks.remove(at);
        } else {
            self.picks.push(found);
        }
        self.describe();
    }

    /// The mode one click enters in: the chosen one, or with `alternate` the
    /// other.
    fn click_mode(&self, alternate: bool) -> EntryMode {
        match (self.mode, alternate) {
            (EntryMode::Insert, false) | (EntryMode::Overwrite, true) => EntryMode::Insert,
            _ => EntryMode::Overwrite,
        }
    }

    /// The ink of what a click at `point` on the page shown would enter, with
    /// `additive` and `alternate` as [`Editor::click`] takes them: none outside
    /// entry, or while text is being typed, which a click would end first.
    pub fn preview(&mut self, point: Point, additive: bool, alternate: bool) -> Vec<DrawItem> {
        if !self.entering || self.typing().is_some() || self.along().is_some() {
            return Vec::new();
        }
        let aim = Aim {
            with: With {
                mode: self.click_mode(alternate),
                ..self.with()
            },
            rest: self.rests,
            gracing: self.gracing,
            additive,
        };
        self.doc.preview(&self.keys, self.index, point, aim)
    }

    /// A marquee over `area` on the page shown, in staff spaces. Everything
    /// drawn wholly inside it is selected, so a box over two chords takes
    /// their notes, stems and accidentals alike.
    pub fn sweep(&mut self, area: Rect, additive: bool) {
        if self.entering {
            return;
        }
        self.touched();
        let mut gathered = if additive && self.bars().is_none() {
            std::mem::take(&mut self.picks)
        } else {
            Vec::new()
        };
        for target in self.doc.session().within(self.index, area) {
            if !gathered.iter().any(|p| p.source == target.source) {
                gathered.push(self.pick(target.source, target.role));
            }
        }
        self.picks = gathered;
        self.describe();
    }

    /// The pointer is at `point` on the page shown, or off it. On a staff line
    /// what it rests on is the bar under it
    /// rather than the staff, whose lines run the width of every system; while
    /// entering a bar is not shown, since a click there enters a note.
    pub fn hover(&mut self, point: Option<Point>) {
        let session = self.doc.session();
        let target = point.and_then(|point| {
            session
                .hit(self.index, point, HIT_SLACK / self.zoom)
                .map(|target| (target, point))
        });
        // Only over a line, to spare every other frame a second hit test.
        self.over_end = target.is_some_and(|(target, point)| {
            matches!(
                target.role,
                MarkRole::Hairpin
                    | MarkRole::Slur
                    | MarkRole::OctaveLine
                    | MarkRole::TrillLine
                    | MarkRole::Pedal
            ) && session
                .line_grip(self.index, point, HIT_SLACK / self.zoom)
                .is_some()
        });
        (self.hovered, self.hovered_bar) = match target {
            Some((target, point)) if target.role == MarkRole::StaffLine => (
                None,
                session
                    .bar_at(self.index, point)
                    .filter(|_| !self.entering)
                    .map(BarAt::from),
            ),
            Some((target, _)) => (Some(target.source), None),
            None => (None, None),
        };
    }

    /// Says what the selection is, or what the next click enters.
    fn refresh_status(&mut self) {
        if self.entering {
            self.announce();
        } else {
            self.describe();
        }
    }

    /// A press at `point` on the page shown. True when it landed on a note's
    /// own drawing, a rest that can move or an end of a line, which makes the
    /// gesture a drag candidate rather than a marquee. A mark written on the note (a
    /// fingering, an articulation) is no candidate: marks must not move notes.
    /// It asks in both modes, since what is under the pointer means the same to
    /// each.
    pub fn grab(&mut self, point: Point) -> bool {
        let target = self
            .doc
            .session()
            .hit(self.index, point, HIT_SLACK / self.zoom)
            .filter(|target| {
                let session = self.doc.session();
                let id = [target.source.id];
                // A gathered rest does not move, which only the session knows.
                target.source.attachment().is_none()
                    && (matches!(session.read(id[0]), Some(Reading::Note { .. }))
                        || target.role == MarkRole::Rest
                            && (session.rest_moving(&id, 1).is_some()
                                || session.rest_moving(&id, -1).is_some()))
            });
        self.grabbed = target;
        self.held_end = None;
        if target.is_none() {
            self.held_end = self
                .doc
                .session()
                .line_grip(self.index, point, HIT_SLACK / self.zoom)
                .map(|grip| HeldEnd {
                    grip,
                    page: self.index,
                    moved: false,
                    stop: None,
                });
        }
        target.is_some() || self.held_end.is_some()
    }

    /// The pointer has gone past the slip with a note or rest grabbed, and
    /// stands `steps` lines and spaces from where it went down. The first call
    /// decides what moves: the selected notes if the grabbed one is among them,
    /// likewise the selected rests for a rest, otherwise what was grabbed
    /// alone, which a plain click would have selected. Nothing is edited until
    /// the drop.
    pub fn drag(&mut self, steps: i32) {
        if self.dragged.is_empty() {
            let Some(target) = self.grabbed else { return };
            let held = self.held();
            let alike = if target.role == MarkRole::Rest {
                held.rests
            } else {
                held.notes
            };
            if alike.contains(&target.source.id) {
                self.dragged = alike;
            } else {
                self.picks = vec![self.pick(target.source, target.role)];
                self.dragged = vec![target.source.id];
                self.refresh_status();
            }
        }
        self.drag_steps = steps;
    }

    /// The release of a drag, `steps` from the press: one batch, so one undo
    /// puts everything back. Nothing is sent where the pointer came back.
    pub fn drop_at(&mut self, steps: i32) {
        let rests = self
            .grabbed
            .is_some_and(|target| target.role == MarkRole::Rest);
        let ids = std::mem::take(&mut self.dragged);
        self.abandon();
        let session = self.doc.session();
        let commands = if rests {
            session.rest_moving(&ids, steps)
        } else {
            session.moving(&ids, steps)
        };
        if let Some(changed) = self.carry_out(commands) {
            self.redraw |= self.settle(&changed);
            // Dragging a block of bars changes every note in it.
            if self.bars().is_none() && !rests {
                self.hear(ids);
            }
        }
    }

    /// Whether the press took hold of an end of a line, so that the pointer
    /// goes to [`Editor::drag_end`] and [`Editor::drop_end`].
    pub fn holds_end(&self) -> bool {
        self.held_end.is_some()
    }

    pub fn over_end(&self) -> bool {
        self.over_end
    }

    /// The pointer has gone past the slip with an end grabbed, and stands at
    /// `point`. Nothing is edited until the drop.
    pub fn drag_end(&mut self, point: Point) {
        if self.held_end.as_ref().is_some_and(|held| !held.moved) {
            // Before the drag counts as under way, since this edit would end it.
            self.commit_text();
        }
        let Some(held) = &mut self.held_end else {
            return;
        };
        held.moved = true;
        held.stop = (held.page == self.index)
            .then(|| {
                let session = self.doc.session();
                session.line_stop(&held.grip, self.index, point)
            })
            .flatten();
    }

    /// Where the end being dragged would stop, to be shown as the caret is.
    pub fn end_stop(&self) -> Option<&CaretLine> {
        Some(&self.held_end.as_ref()?.stop.as_ref()?.drawn)
    }

    /// The release of an end at `point`: one batch, after which the line is
    /// selected. Nothing is sent where the end would stay where it was.
    pub fn drop_end(&mut self, point: Point) {
        let Some(held) = self.held_end.take() else {
            return;
        };
        if held.page != self.index {
            return;
        }
        let session = self.doc.session();
        let Some(moved) = session
            .line_stop(&held.grip, self.index, point)
            .and_then(|stop| session.line_move(&held.grip, &stop))
        else {
            return;
        };
        let Some(changed) = self.carry_out(Some(moved.commands)) else {
            return;
        };
        self.redraw |= self.settle(&changed);
        // A pick needs the role of its ink, which only the pages know. The
        // part of a hairpin after a system break goes by another name, so the
        // page shown may not have it.
        let session = self.doc.session();
        let all = Rect::new(f32::MIN, f32::MIN, f32::MAX, f32::MAX);
        let ink = std::iter::once(self.index)
            .chain(0..session.page_count())
            .find_map(|page| {
                let targets = session.within(page, all);
                targets.into_iter().find(|ink| ink.source == moved.line)
            });
        if let Some(ink) = ink {
            self.picks = vec![self.pick(ink.source, ink.role)];
            self.refresh_status();
        }
    }

    /// Gives up a drag without editing. A release that follows is not a drop,
    /// and a move that follows does not start another drag.
    fn abandon(&mut self) {
        self.dragged.clear();
        self.drag_steps = 0;
        self.grabbed = None;
        self.held_end = None;
    }

    /// Whether a drag is under way, which Escape answers before anything else.
    pub fn dragging(&self) -> bool {
        !self.dragged.is_empty() || self.held_end.as_ref().is_some_and(|held| held.moved)
    }

    /// The ids of the notes or rests a drag has lifted, as the page's drawing list
    /// numbers them: a note's head and accidental share only that.
    pub fn lifted(&self) -> HashSet<u64> {
        self.dragged.iter().map(|id| id.number()).collect()
    }

    /// How far a drag has taken them, in lines and spaces.
    pub fn drag_steps(&self) -> i32 {
        self.drag_steps
    }

    /// A right-click at `point` on the page shown settles what the page menu
    /// acts on. What is held stays held, so that a menu over several notes
    /// acts on all of them, and a miss leaves the selection alone.
    pub fn context(&mut self, point: Point) {
        self.touched();
        let target = self
            .doc
            .session()
            .hit(self.index, point, HIT_SLACK / self.zoom);
        // Whether the point is over text is a property of the point, not of
        // the selection, so it is settled before the selection's early exits.
        self.context_text = target
            .filter(|target| {
                let session = self.doc.session();
                !self.entering
                    && (session.type_at(target.source, target.role).is_some()
                        || session
                            .wording(target.source.id, target.source.nth, target.role)
                            .is_some())
            })
            .map(|_| point);
        let Some(target) = target else { return };
        let Some(found) = self.pick_at(target, point) else {
            return;
        };
        // A right-click on something held keeps the selection it belongs to:
        // for selected bars, their staff lines and the notes and rests in them.
        let held = match (&found.bars, self.bars()) {
            (Some(bar), Some(_)) => self
                .picked_bars()
                .iter()
                .any(|held| BarAt::from(*held) == bar.range.to),
            (None, Some(_)) => {
                let held = self.held();
                let id = found.source.id;
                found.source.attachment().is_none()
                    && [held.notes, held.chords, held.graces, held.rests]
                        .iter()
                        .any(|held| held.contains(&id))
            }
            _ => self.picks.iter().any(|pick| pick.source == found.source),
        };
        if held {
            return;
        }
        self.picks = vec![found];
        self.refresh_status();
    }

    /// Whether the page menu's Edit Text applies to where it was opened.
    pub fn can_edit_text(&self) -> bool {
        self.context_text.is_some()
    }

    /// A double-click at `point` on the page shown, after the clicks it is
    /// made of: on a staff line, selects the bar on every staff; on text, opens
    /// it for typing.
    pub fn double_click(&mut self, point: Point) {
        let target = self
            .doc
            .session()
            .hit(self.index, point, HIT_SLACK / self.zoom)
            .filter(|target| target.role == MarkRole::StaffLine && !self.entering);
        let stacked = target.zip(self.bars()).and_then(|(target, bars)| {
            let range = BarRange {
                stack: true,
                ..bars.range
            };
            self.pick_bars(target, range)
        });
        match stacked {
            Some(stacked) => {
                self.picks = vec![stacked];
                self.describe();
            }
            None => self.open_text(point),
        }
    }

    /// Opens the text at `point` on the page shown for
    /// typing, if the point is over text a person wrote. A syllable opens the
    /// field that goes on to the next note. A metronome mark or a dynamic held
    /// alone asks for its dialog instead. A measure number and
    /// a dynamic are drawn from something other than plain letters, and a
    /// source alone cannot tell a chord's lyric from its words, so the session
    /// is asked what the mark says.
    pub fn open_text(&mut self, point: Point) {
        if self.entering {
            return;
        }
        let session = self.doc.session();
        let Some(target) = session.hit(self.index, point, HIT_SLACK / self.zoom) else {
            return;
        };
        if let Some(at) = session.type_at(target.source, target.role) {
            self.type_along(at);
            return;
        }
        let Some(text) = session.wording(target.source.id, target.source.nth, target.role) else {
            // No words to type over: a metronome mark is drawn from a value
            // and a rate, a dynamic partly in the music font.
            let alone = self.sources() == [target.source];
            self.double_clicked = self.place_marks().filter(|_| alone).and_then(|there| {
                if there.metronome {
                    Some(Action::Tempo)
                } else {
                    there.dynamic.then_some(Action::Text)
                }
            });
            return;
        };
        let Some(page) = self.page() else { return };
        // A lyric draws its hyphen under the same source, so the run to stand
        // over is the one that says what the session says.
        let source = Some(drawn(target.source));
        let runs: Vec<&Text> = page
            .items
            .iter()
            .filter(|item| item.source == source)
            .filter_map(|item| match &item.draw {
                DrawItem::Text(run) => Some(run),
                _ => None,
            })
            .collect();
        let Some(run) = runs
            .iter()
            .copied()
            .find(|run| run.content == text)
            .or(runs.first().copied())
        else {
            return;
        };

        let font = session.fonts()[run.font.0].clone();
        let family = Some(font.family.as_str());
        let library = self.doc.text_fonts();
        // The box the engraver clears for the run, which the hit test uses too.
        let width =
            library.width_in(family, &run.content, font.style.italic, font.style.bold) * run.size;
        let left = match run.align {
            TextAlign::Start => run.origin.x,
            TextAlign::Center => run.origin.x - width / 2.0,
            TextAlign::End => run.origin.x - width,
        };
        let rect = Rect::new(
            left,
            run.origin.y - run.size,
            left + width,
            run.origin.y + run.size * library.descent_in(family),
        );
        let typing = Typing {
            source: target.source,
            role: target.role,
            text: text.to_owned(),
            rect,
            size: run.size,
            align: run.align,
            font,
            along: None,
        };
        self.status = Status::Typing(typing.role);
        self.typing = Some(typing);
        self.picks.clear();
    }

    /// The text being typed into.
    pub fn typing(&self) -> Option<&Typing> {
        self.typing.as_ref()
    }

    /// For the field to edit the text in place.
    pub fn typing_mut(&mut self) -> Option<&mut Typing> {
        self.typing.as_mut()
    }

    /// The ink being typed over, which is not drawn while the field stands
    /// there.
    pub fn muted(&self) -> Option<otofu_drawlist::Source> {
        let typing = self.typing.as_ref()?;
        match &typing.along {
            Some(along) => along.ink.map(drawn),
            None => Some(drawn(typing.source)),
        }
    }

    fn along(&self) -> Option<&Along> {
        self.typing.as_ref()?.along.as_ref()
    }

    /// Where typing `line` would start on the selection; `None` where the page
    /// menu does not offer it.
    pub fn type_start(&self, line: TypeLine) -> Option<TypePlace> {
        self.doc.session().type_start(&self.sources(), line)
    }

    /// Opens the field that goes along the notes at `at`. Whether it did.
    fn type_along(&mut self, at: TypePlace) -> bool {
        self.stops += 1;
        let opened = self.stand(at, None, self.stops);
        // While entering, the selection is not typing's to change.
        if opened && !self.entering {
            self.picks.clear();
        }
        opened
    }

    /// Stands the field of run `run` at `at`, with `text` in it, or what is
    /// written there, selected whole. Whether `at` is drawn.
    fn stand(&mut self, at: TypePlace, text: Option<String>, run: u64) -> bool {
        let Some(spot) = self.doc.session().type_spot(&at) else {
            return false;
        };
        self.stops += 1;
        let whole = text.is_none();
        let text = text.unwrap_or_else(|| spot.text.clone());
        self.typing = Some(Typing {
            source: Source::new(spot.owner),
            role: match at {
                TypePlace::Syllable { .. } => MarkRole::Lyric,
                TypePlace::ChordName { .. } => MarkRole::ChordSymbol,
            },
            text: text.clone(),
            // The rest is filled in by `place_field`.
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            size: spot.size,
            align: spot.align,
            font: FontSpec {
                kind: FontKind::Text,
                family: TEXT_FONT_FAMILY.to_owned(),
                style: FontStyle::REGULAR,
            },
            along: Some(Along {
                at,
                was: text.clone(),
                given: text,
                page: spot.page,
                owner: spot.owner,
                ink: spot.ink,
                run,
                stop: self.stops,
                whole,
            }),
        });
        self.place_field(spot);
        true
    }

    /// Puts the field where its place is drawn now, and turns to it.
    fn place_field(&mut self, spot: TypeSpot) {
        let Some(typing) = &mut self.typing else {
            return;
        };
        let Some(along) = &mut typing.along else {
            return;
        };
        along.page = spot.page;
        along.owner = spot.owner;
        along.ink = spot.ink;
        let at = along.at;
        typing.rect = Rect::new(spot.x, spot.baseline - spot.size, spot.x, spot.baseline);
        typing.size = spot.size;
        typing.align = spot.align;
        typing.font.family = spot.family.unwrap_or_else(|| TEXT_FONT_FAMILY.to_owned());
        self.status = typing_status(at);
        self.show(spot.page);
        self.reveal = Some(Rect::new(
            spot.x - 2.0 * spot.size,
            spot.baseline - 2.0 * spot.size,
            spot.x + 2.0 * spot.size,
            spot.baseline + spot.size,
        ));
    }

    /// Gives the session what the field along the notes holds and how it is
    /// left, applies what it answers and puts the field where it says.
    pub fn type_on(&mut self, leave: TypeLeave) {
        let Some(typing) = &self.typing else { return };
        let Some(along) = &typing.along else { return };
        let (at, run, owner) = (along.at, along.run, along.owner);
        let text = typing.text.clone();
        let session = self.doc.session();
        let was = match leave {
            TypeLeave::Join => &along.given,
            _ => &along.was,
        };
        let Ok(typed) = session.typed(&at, was, &text, leave) else {
            // Refused, the text stays in the field. It counts as seen, or the
            // session would be asked again in every frame.
            if let Some(along) = self.typing.as_mut().and_then(|t| t.along.as_mut()) {
                along.was = text;
            }
            self.status = Status::NotChord;
            return;
        };
        // An empty batch would still be a step to undo.
        if !typed.commands.is_empty() {
            let Some(changed) = self.remark(Some(typed.commands)) else {
                self.typing = None;
                return;
            };
            self.redraw |= self.settle(&changed);
        }
        let Some(to) = typed.to else {
            self.end_typing(owner);
            return;
        };
        // Left where it was, the field keeps its cursor and its own undo.
        if to == at && typed.text.as_deref() == Some(text.as_str()) {
            if let Some(along) = self.typing.as_mut().and_then(|t| t.along.as_mut()) {
                along.was = text;
                // A changed text is no longer the one that was refused.
                if leave == TypeLeave::Stay {
                    self.status = typing_status(at);
                }
            }
            return;
        }
        // Past a piece that is no chord name the field stays at it, holding
        // the text from it on, which the session would refuse as it stands.
        let rest = typed
            .text
            .clone()
            .filter(|_| matches!(to, TypePlace::ChordName { .. }));
        let cut = leave != TypeLeave::Join && typed.text.is_some();
        let stood = self.stand(to, typed.text, run);
        if let Some(along) = self.typing.as_mut().and_then(|t| t.along.as_mut()) {
            if cut {
                along.given.clear();
            }
            along.whole &= typed.left_over.is_none();
        }
        if !stood {
            self.end_typing(owner);
        } else if rest.is_some_and(|rest| {
            let session = self.doc.session();
            session.typed(&to, &rest, &rest, TypeLeave::End).is_err()
        }) {
            self.status = Status::NotChord;
        } else if let Some(count @ 1..) = typed.left_over {
            self.status = Status::LeftOver(count);
        }
    }

    /// Closes the field along the notes and selects `owner`, the note it was
    /// at, unless a click elsewhere has picked something or notes are being
    /// entered.
    fn end_typing(&mut self, owner: Id) {
        self.typing = None;
        if !self.entering && self.picks.is_empty() {
            self.picks = self.owner_pick(owner).into_iter().collect();
        }
        self.refresh_status();
    }

    /// Puts what was typed into the score, or nothing where it is unchanged.
    pub fn commit_text(&mut self) {
        if self.along().is_some() {
            self.type_on(TypeLeave::End);
            // Still up, the field holds what is no chord name, which has
            // nowhere to go once the field is left.
            if let Some(owner) = self.along().map(|along| along.owner) {
                self.end_typing(owner);
                self.status = Status::NotChord;
            }
            return;
        }
        let Some(at) = self.typing.take() else { return };
        let session = self.doc.session();
        let commands = session.rewording(at.source.id, at.source.nth, at.role, &at.text);
        if commands.as_ref().is_some_and(Vec::is_empty) {
            self.refresh_status();
            return;
        }
        let Some(changed) = self.carry_out(commands) else {
            return;
        };
        self.redraw |= self.settle(&changed);
        // Emptying a credit or a name takes it off the page, so what was
        // selected may no longer be drawn. Nothing is held afterwards either
        // way: the gesture was about the text, not about the ink.
        self.picks.clear();
        self.status = match at.text.is_empty() {
            true => Status::Cleared,
            false => Status::Retyped(at.text),
        };
    }

    /// Replaces the title block, as one step to undo.
    pub fn set_info(&mut self, info: ScoreInfo) {
        let Some(changed) = self.carry_out(Some(vec![Command::SetInfo { info }])) else {
            return;
        };
        self.redraw |= self.settle(&changed);
    }

    /// Sets the shown view's page layout, as one step to undo.
    pub fn set_options(&mut self, options: EngraveOptions) {
        let Some(changed) = self.doc.set_options(options) else {
            return;
        };
        self.redraw |= self.settle(&changed);
    }

    /// One change of the parts, as one step to undo. A text being typed on
    /// the page is committed first, as a step of its own. `None` where nothing
    /// changed; a refusal is said on the status line.
    pub fn edit_parts(&mut self, edit: &PartEdit, names: NameLanguage) -> Option<PartsDone> {
        self.commit_text();
        // Read before the edit, after which a removed part has no row.
        let removed = match *edit {
            PartEdit::Remove { part } => self.named_row(part),
            _ => None,
        };
        let done = match self.doc.edit_parts(edit, names) {
            Ok(done) => done?,
            Err(PartRefusal::Drums) => {
                self.status = match edit {
                    PartEdit::PlayBars { .. }
                    | PartEdit::PlaySwitch { .. }
                    | PartEdit::DropSwitch { .. } => Status::SwitchDrumsRefused,
                    _ => Status::DrumsRefused,
                };
                return None;
            }
            // The only part's remove is off, and a part that is gone has no
            // row to ask it from.
            Err(PartRefusal::LastPart | PartRefusal::Gone) => return None,
        };
        self.redraw |= self.settle(&done.changed);
        // After `settle`, which words the line from the selection.
        if self.entering {
            self.announce();
        }
        let verb = match edit {
            PartEdit::Add { .. } => Some(Msg::StatusPartsAdded),
            PartEdit::Remove { .. } => Some(Msg::StatusPartsRemoved),
            PartEdit::Move { .. } => Some(Msg::StatusPartsMoved),
            _ => None,
        };
        let told = verb.is_some() || done.octaves != 0 || done.parted || !done.homeless.is_empty();
        // With nothing to say and nothing held, the line would read that nothing
        // is there, which after a change of the parts sounds like its failure.
        if told || !self.entering && self.picks.is_empty() {
            let (label, at) = removed
                .or_else(|| self.named_row(done.part?))
                .unwrap_or_default();
            self.status = Status::Parts {
                done: verb,
                label,
                at,
                octaves: done.octaves,
                instrument: done.instrument,
                parted: done.parted,
                homeless: done.homeless.clone(),
            };
        }
        Some(done)
    }

    /// The name of the row of `part`, and its place.
    fn named_row(&self, part: Id) -> Option<(String, usize)> {
        let rows = self.doc.session().part_rows();
        let at = rows.iter().position(|row| row.id == part)?;
        Some((rows[at].label.clone(), at))
    }

    /// Enters what one of a part's two fields reads, the short one with
    /// `short`; the other stays as the score has it.
    pub fn rename_part(
        &mut self,
        part: Id,
        short: bool,
        text: &str,
        names: NameLanguage,
    ) -> Option<PartsDone> {
        // Before the row is read: a name being typed on the page would be put
        // back by what the row said before it.
        self.commit_text();
        let rows = self.doc.session().part_rows();
        let row = rows.into_iter().find(|row| row.id == part)?;
        let (mut name, mut abbreviation) = (row.name, row.short);
        let held = if short { &abbreviation } else { &name };
        if text == held.as_deref().unwrap_or_default() {
            return self.edit_parts(&PartEdit::Print { part, short }, names);
        }
        match short {
            true => abbreviation = Some(text.to_owned()),
            false => name = Some(text.to_owned()),
        }
        let edit = PartEdit::Rename {
            part,
            name,
            short: abbreviation,
        };
        self.edit_parts(&edit, names)
    }

    /// Lets go of what is held by a place in the list of parts, or was made for
    /// one part: the list is another one.
    fn parts_changed(&mut self) {
        self.abandon();
        self.hovered = None;
        self.hovered_bar = None;
        self.context_text = None;
        self.lengths = None;
        if self.entering {
            self.set_mode(false);
        }
        let score = self.doc.session().score();
        // Bars are found again by their staves, in `settle`.
        self.picks
            .retain(|pick| pick.bars.is_some() || score.locate(pick.source.id).is_some());
    }

    /// Gives up the edit. Nothing was applied, so the text stands as it was.
    pub fn abandon_text(&mut self) {
        let Some(typing) = self.typing.take() else {
            return;
        };
        match typing.along {
            Some(along) => self.end_typing(along.owner),
            None => self.refresh_status(),
        }
    }

    /// The head the Notehead submenu marks: the first held note's, since a
    /// choice sets every held note to it whatever each started as.
    pub fn head(&self) -> Option<NoteheadShape> {
        let first = *self.held().notes.first()?;
        match self.doc.session().read(first) {
            Some(Reading::Note { head, .. }) => Some(head),
            _ => None,
        }
    }

    /// The form of the signs the quarter-tone keys write in this score.
    pub(crate) fn key_form(&self) -> QuarterForm {
        let session = self.doc.session();
        let asked = (session.revision(), self.doc.preferred_quarter_form());
        if let Some((found_for, form)) = self.key_form.get()
            && found_for == asked
        {
            return form;
        }
        let form = if session.quarter_sign(1).is_some_and(Accidental::is_arrowed) {
            QuarterForm::Arrows
        } else {
            QuarterForm::Stein
        };
        self.key_form.set(Some((asked, form)));
        form
    }

    /// Whether only ornaments are held, which the accidental keys then put
    /// their sign over.
    pub fn holds_ornaments_only(&self) -> bool {
        // The session answers for no other selection, whichever the sign.
        let session = self.doc.session();
        session
            .ornament_sign(&self.sources(), Accidental::Sharp)
            .is_some()
    }

    /// The lines that choosing would do something about for the selection,
    /// each with whether it would be taken off.
    pub fn line_rows(&self) -> Vec<(LineKind, bool)> {
        const KINDS: [LineKind; 14] = [
            LineKind::OctaveUp,
            LineKind::OctaveDown,
            LineKind::TwoOctavesUp,
            LineKind::TwoOctavesDown,
            LineKind::Trill,
            LineKind::Pedal,
            LineKind::PedalLine,
            LineKind::Glissando,
            LineKind::GlissandoWavy,
            LineKind::DashedSlur,
            LineKind::Line,
            LineKind::DashedLine,
            LineKind::Bracket,
            LineKind::DashedBracket,
        ];
        let sources = self.sources();
        if let Some((asked, rows)) = &*self.line_rows.borrow()
            && *asked == sources
        {
            return rows.clone();
        }
        let session = self.doc.session();
        let ticked = session.line_marks(&sources);
        let rows: Vec<(LineKind, bool)> = KINDS
            .into_iter()
            .filter(|&kind| session.line_toggle(&sources, kind).is_some())
            .map(|kind| (kind, ticked.contains(&kind)))
            .collect();
        self.line_rows.replace(Some((sources, rows.clone())));
        rows
    }

    /// What flipping the held lines takes; `None` unless marks alone are held
    /// and some are solid or dashed lines or brackets.
    pub fn line_flip(&self) -> Option<Vec<Command>> {
        self.doc.session().line_flip(&self.sources())
    }

    /// What the page menu ticks for the selection.
    pub fn marked(&self) -> Marked {
        self.doc.session().marked(&self.ids())
    }

    /// What the page menu ticks under Text and Signs; `None` where it is not
    /// offered.
    pub fn place_marks(&self) -> Option<PlaceMarks> {
        self.doc.session().place_marks(&self.sources())
    }

    /// What the page menu ticks for the held bars.
    pub fn bar_marks(&self) -> Option<BarMarks> {
        self.doc.session().bar_marks(&self.bars()?.range)
    }

    /// The held bars and what plays the first of them, which the Change
    /// Instrument dialog opens on. `None` where they take no other instrument.
    pub fn instrument_asked(&self) -> Option<(BarRange, Option<Instrument>)> {
        let marks = self.bar_marks()?;
        marks
            .takes_instrument
            .then(|| Some((self.bars()?.range, marks.instrument)))?
    }

    /// The one note, chord, grace or rest held, with the clef in force there,
    /// which the page menu offers to change. `None` with bars held, which have
    /// a Clef of their own.
    pub fn clef_here(&self) -> Option<(Id, Clef)> {
        if self.bars().is_some() {
            return None;
        }
        let held = self.held();
        let mut events = held.chords.iter().chain(&held.graces).chain(&held.rests);
        let (Some(&id), None) = (events.next(), events.next()) else {
            return None;
        };
        Some((id, self.doc.session().clef_there(id)?))
    }

    /// Moves the selection to the entry next to its last pick, showing the
    /// page it is on. Nothing changes where there is nowhere to go. While
    /// entering, the caret moves too, and with nothing picked the move starts
    /// from it.
    fn navigate(&mut self, toward: Toward) {
        self.touched();
        // From selected bars, the side the move leaves them by.
        let anchor = match (self.bars(), toward) {
            (Some(bars), Toward::Next | Toward::NextMeasure) => bars.held.ids.last().copied(),
            (Some(bars), _) => bars.held.ids.first().copied(),
            (None, _) => self.picks.last().map(|pick| pick.source.id),
        };
        let session = self.doc.session();
        let found = if self.entering {
            self.keys.step(session, anchor, toward, self.voice)
        } else {
            anchor.and_then(|anchor| session.adjacent(anchor, toward))
        };
        let Some(id) = found else { return };
        let source = Source::new(id);
        let role = match session.read(id) {
            Some(Reading::Note { .. }) => MarkRole::Notehead,
            _ => MarkRole::Rest,
        };
        let found = self.pick(source, role);
        let drawn_at = session.drawn_at(id);
        self.picks = vec![found];
        self.describe();
        if let Some((page, rect)) = drawn_at {
            self.show(page);
            self.reveal = Some(rect);
        }
    }

    /// Brings the view up to date with an edit. Returns whether the page shown
    /// has to be drawn again.
    pub fn settle(&mut self, changed: &Changed) -> bool {
        self.line_rows.replace(None);
        // An edit under a drag can change which ink the grip names.
        self.held_end.take_if(|held| held.moved);
        let last = changed.pages.saturating_sub(1);
        let moved = self.index > last;
        if moved {
            self.index = last;
        }
        self.refit();
        if changed.parts {
            self.parts_changed();
        }
        // What is still there stays picked, `history` having dropped what an
        // undo removed, but may now read as something else.
        let session = self.doc.session();
        self.keys.refresh(session, self.index);
        self.picks.retain_mut(|pick| {
            pick.reading = session.read(pick.source.id);
            let Some(bars) = &mut pick.bars else {
                return true;
            };
            // Only where the parts changed: a command on bars names its own
            // staves, which may be more than were held.
            if changed.parts {
                match session.range_on(&bars.range, bars.held.staves) {
                    Some(range) => bars.range = range,
                    None => return false,
                }
            }
            // An undo can take away the bars an entry appended.
            match session.bars_held(&bars.range) {
                Some(held) => {
                    bars.held = held;
                    true
                }
                None => false,
            }
        });
        self.describe();
        // Parts that trade places can draw the same ink for other ids.
        let redraw = moved || changed.parts || changed.redraw.contains(&self.index);
        // The edit may have moved what a field along the notes stands on.
        if let Some(along) = self
            .typing
            .as_ref()
            .and_then(|typing| typing.along.as_ref())
        {
            match self.doc.session().type_spot(&along.at) {
                Some(spot) => self.place_field(spot),
                None => self.typing = None,
            }
        }
        redraw
    }

    /// Tells the view how large the workspace is, so that a fit follows the
    /// window.
    pub fn resize(&mut self, width: f32, height: f32) {
        self.room = Some((width, height));
        self.refit();
    }

    pub fn zoom_in(&mut self) {
        self.step(ZOOM_IN);
    }

    pub fn zoom_out(&mut self) {
        self.step(ZOOM_OUT);
    }

    /// Sets the zoom to a percentage of the printed size.
    pub fn zoom_to_percent(&mut self, percent: u32) {
        if let Some(page) = self.page() {
            self.zoom = printed_size(page) * percent as f32 / 100.0;
            self.fit = None;
        }
    }

    pub fn fit_to(&mut self, fit: Fit) {
        self.fit = Some(fit);
        self.refit();
    }

    /// Selects every bar on every staff shown.
    fn select_all(&mut self) {
        let session = self.doc.session();
        let Some(range) = session.all_bars() else {
            return;
        };
        let Some(held) = session.bars_held(&range) else {
            return;
        };
        self.touched();
        // As a click on the top staff's line would pick them.
        let staff = Source::new(held.staves.0);
        self.picks = vec![Pick {
            bars: Some(PickedBars { range, held }),
            ..self.pick(staff, MarkRole::StaffLine)
        }];
        self.describe();
    }

    /// After a command that moved systems: turns to the selected bars where the
    /// page shown has none of them left, and has them scrolled into view where
    /// the window shows none.
    fn follow_bars(&mut self) {
        let Some(range) = self.bars().map(|bars| bars.range) else {
            return;
        };
        if self.picked_bars().is_empty() {
            let session = self.doc.session();
            let page =
                (0..session.page_count()).find(|&page| !session.bars_in(page, &range).is_empty());
            let Some(page) = page else { return };
            self.show(page);
        }
        self.reveal_bars = self
            .picked_bars()
            .iter()
            .map(|bar| Rect::new(bar.left, bar.top, bar.right, bar.bottom))
            .collect();
    }

    /// The bars to keep in view once the page is next drawn, in staff spaces.
    pub fn take_reveal_bars(&mut self) -> Vec<Rect> {
        std::mem::take(&mut self.reveal_bars)
    }

    /// The signs of the breaks on the page shown, which show while bars are
    /// selected.
    pub fn break_signs(&self) -> Vec<BreakSign> {
        match self.bars() {
            Some(_) => self.doc.session().breaks_on(self.index),
            None => Vec::new(),
        }
    }

    /// Applies what a command on bars made and selects the bars it names, or
    /// says why there was nothing to apply.
    fn apply_bars(&mut self, edit: Result<BarEdit, BarRefusal>) -> Option<Changed> {
        match edit {
            Ok(edit) => {
                // An empty batch would still be a step to undo.
                let commands = (!edit.commands.is_empty()).then_some(edit.commands);
                let changed = self.carry_out(commands);
                if changed.is_some() {
                    // Before `settle`, which would otherwise read the old
                    // range and select bars that slid into its place.
                    match edit.select {
                        Some(select) => {
                            if let Some(bars) = self.picks.first_mut().and_then(|p| p.bars.as_mut())
                            {
                                bars.range = select;
                            }
                        }
                        None => self.picks.clear(),
                    }
                }
                changed
            }
            Err(BarRefusal::Gone) => None,
            Err(refusal) => {
                self.status = Status::BarsRefused(refusal);
                None
            }
        }
    }

    /// The selected bars as text for the clipboard, or nothing where no bars
    /// are held.
    pub fn copied(&self) -> Option<String> {
        self.doc.session().copy_bars(&self.bars()?.range)
    }

    /// Puts the bars `text` holds over the selected ones. Nothing happens
    /// where no bars are held, so a paste into a text field or an empty
    /// selection leaves the score alone.
    pub fn paste(&mut self, text: &str) -> Effect {
        let Some(bars) = self.bars() else {
            return Effect::None;
        };
        let edit = self.doc.session().paste_bars(&bars.range, text);
        match self.apply_bars(edit) {
            Some(changed) if self.settle(&changed) => Effect::Redraw,
            _ => Effect::None,
        }
    }

    /// Acts on one action. The ones whose feature has not been built yet do
    /// nothing.
    pub fn perform(&mut self, action: Action) -> Effect {
        if let Some(key) = self.length_key(action) {
            let ids = self.ids();
            let lengths = self.lengths.as_mut().expect("the mode takes the key");
            let step = self.doc.length(lengths, &ids, key);
            return if self.length_step(step) {
                Effect::Redraw
            } else {
                Effect::None
            };
        }
        let changed = match action {
            Action::Undo => return self.history(false),
            Action::Redo => return self.history(true),
            Action::Enter => {
                self.lengths = None;
                self.set_mode(true);
                None
            }
            Action::Lengths if !self.dragging() => {
                self.start_lengths();
                None
            }
            Action::EntryMode if self.entering => {
                self.mode = match self.mode {
                    EntryMode::Insert => EntryMode::Overwrite,
                    EntryMode::Overwrite => EntryMode::Insert,
                };
                self.announce();
                None
            }
            // Escape's other meaning waits for a drag to give up the pointer.
            Action::Select if self.dragging() => {
                self.abandon();
                None
            }
            Action::Select if self.entering => {
                self.set_mode(false);
                None
            }
            // What is selected stays, which is the current note.
            Action::Select if self.lengths.is_some() => {
                self.lengths = None;
                self.describe();
                None
            }
            Action::Deselect => {
                self.touched();
                self.picks.clear();
                self.describe();
                None
            }
            Action::Next => {
                self.navigate(Toward::Next);
                None
            }
            Action::Previous => {
                self.navigate(Toward::Previous);
                None
            }
            Action::NextMeasure => {
                self.navigate(Toward::NextMeasure);
                None
            }
            Action::PreviousMeasure => {
                self.navigate(Toward::PreviousMeasure);
                None
            }
            Action::NavUp => {
                self.navigate(Toward::Up);
                None
            }
            Action::NavDown => {
                self.navigate(Toward::Down);
                None
            }
            // Entry moves no bars, though a right-click can have selected some.
            Action::Up | Action::Down => {
                let up = action == Action::Up;
                return self.perform(match (self.bars().is_some() && !self.entering, up) {
                    (true, true) => Action::Bars(BarChange::Previous),
                    (true, false) => Action::Bars(BarChange::Next),
                    (false, true) => Action::PitchUp,
                    (false, false) => Action::PitchDown,
                });
            }
            Action::PitchUp | Action::PitchDown | Action::OctaveUp | Action::OctaveDown => {
                let steps = match action {
                    Action::PitchUp => 1,
                    Action::PitchDown => -1,
                    Action::OctaveUp => 7,
                    _ => -7,
                };
                let session = self.doc.session();
                let held = session.held(&self.ids());
                let notes = held.notes;
                // With no note held the arrows move the rests, but not those
                // of selected bars, where the notes alone are meant, and not
                // while entering.
                let commands = if notes.is_empty() && !self.entering && self.bars().is_none() {
                    session.rest_moving(&held.rests, steps)
                } else {
                    session.moving(&notes, steps)
                };
                let changed = self.carry_out(commands);
                // Selected bars are a passage, not notes to hear.
                if changed.is_some() && self.bars().is_none() && !notes.is_empty() {
                    self.hear(notes);
                }
                changed
            }
            Action::Sharp
            | Action::Flat
            | Action::Natural
            | Action::Quarter(_)
            | Action::QuarterSign(_) => {
                let session = self.doc.session();
                let accidental = match action {
                    Action::Sharp => Some(Accidental::Sharp),
                    Action::Flat => Some(Accidental::Flat),
                    Action::Quarter(quarters) => session.quarter_sign(quarters),
                    Action::QuarterSign(sign) => Some(sign),
                    _ => Some(Accidental::Natural),
                };
                let Some(accidental) = accidental else {
                    return Effect::None;
                };
                if let Some(commands) = session.ornament_sign(&self.sources(), accidental) {
                    self.remark(Some(commands))
                } else {
                    let notes = session.held(&self.ids()).notes;
                    let commands = session.accidental_toggle(&self.ids(), accidental);
                    let changed = self.carry_out(commands);
                    if changed.is_some() && self.bars().is_none() {
                        self.hear(notes);
                    }
                    changed
                }
            }
            Action::Tie => {
                let commands = self.doc.session().tie_toggle(&self.ids());
                self.carry_out(commands)
            }
            Action::Slur => {
                let commands = self.doc.session().slur_toggle(&self.ids());
                self.carry_out(commands)
            }
            Action::Crescendo | Action::Diminuendo => {
                let shape = match action {
                    Action::Crescendo => Hairpin::Crescendo,
                    _ => Hairpin::Diminuendo,
                };
                let commands = self.doc.session().hairpin_toggle(&self.sources(), shape);
                self.remark(commands)
            }
            Action::Line(kind) => {
                let commands = self.doc.session().line_toggle(&self.sources(), kind);
                self.remark(commands)
            }
            Action::Dynamic(text) => {
                let commands = self.doc.session().dynamic_set(&self.sources(), text);
                self.remark(commands)
            }
            Action::Rehearsal(style) => {
                let change = MarkChange::Rehearsal(style);
                let commands = self.doc.session().mark_set(&self.sources(), &change);
                self.remark(commands)
            }
            Action::Repeat(sign) => {
                let change = MarkChange::Repeat(sign);
                let commands = self.doc.session().mark_set(&self.sources(), &change);
                self.remark(commands)
            }
            Action::Articulation(mark) => {
                let commands = self
                    .doc
                    .session()
                    .articulation_menu_toggle(&self.ids(), mark);
                self.remark(commands)
            }
            Action::ChordMark(mark) => {
                let commands = self.doc.session().chord_mark_toggle(&self.ids(), mark);
                self.remark(commands)
            }
            Action::TremoloPair(strokes) => {
                let commands = self.doc.session().tremolo_pair_toggle(&self.ids(), strokes);
                self.remark(commands)
            }
            Action::Fermata => {
                let commands = self.doc.session().fermata_toggle(&self.ids());
                self.remark(commands)
            }
            Action::Dot => {
                let ids = self.ids();
                let entered = self
                    .entering
                    .then(|| self.doc.dot(&mut self.keys, &ids, self.mode));
                match entered {
                    None | Some(Ok(Pressed::Ignored)) => {
                        let edit = self.doc.session().dot_toggle(&ids, 1);
                        self.apply_rhythm(edit)
                    }
                    Some(Ok(Pressed::Entered(entry))) => {
                        self.picks = entry
                            .entered
                            .iter()
                            .filter_map(|&id| self.owner_pick(id))
                            .collect();
                        let redraw = self.settle(&entry.changed);
                        if let Some(&first) = entry.entered.first() {
                            self.follow_caret(first);
                        }
                        return if redraw { Effect::Redraw } else { Effect::None };
                    }
                    Some(Ok(Pressed::Refused)) => {
                        // Worded as for a dot on a selection, which tells a
                        // full tuplet from a full measure.
                        let refusal = self.doc.session().dot_toggle(&ids, 1).err();
                        self.status =
                            Status::RhythmRefused(refusal.unwrap_or(RhythmRefusal::NoRoom));
                        None
                    }
                    Some(Err(error)) => {
                        self.status = Status::failed(error);
                        None
                    }
                }
            }
            Action::DoubleDot => {
                let edit = self.doc.session().dot_toggle(&self.ids(), 2);
                self.apply_rhythm(edit)
            }
            // With no chord held, the stem keys turn the held slurs and ties.
            Action::Stem | Action::StemAuto => {
                // A line's ink names the event it hangs on, so this comes
                // before the stems.
                let flipped = (action == Action::Stem).then(|| self.line_flip()).flatten();
                let (session, ids) = (self.doc.session(), self.ids());
                if flipped.is_some() {
                    self.remark(flipped)
                } else if session.held(&ids).chords.is_empty() {
                    let commands = match action {
                        Action::Stem => session.curve_flip(&ids),
                        _ => session.curve_auto(&ids),
                    };
                    self.remark(commands)
                } else {
                    let commands = match action {
                        Action::Stem => session.stem_flip(&ids),
                        _ => session.stem_auto(&ids),
                    };
                    self.carry_out(commands)
                }
            }
            Action::StaffUp | Action::StaffDown => {
                let down = action == Action::StaffDown;
                let commands = self.doc.session().cross_staff(&self.ids(), down);
                self.carry_out(commands)
            }
            Action::Beam | Action::BeamAuto | Action::SecondaryBeam | Action::FlatBeam => {
                let (session, ids) = (self.doc.session(), self.ids());
                let commands = match action {
                    Action::Beam => session.beam_toggle(&ids),
                    Action::SecondaryBeam => session.secondary_toggle(&ids),
                    Action::FlatBeam => session.flat_toggle(&ids),
                    _ => session.beam_auto(&ids),
                };
                self.carry_out(commands)
            }
            Action::Head => {
                let next = self.head().map(|head| {
                    let at = HEADS.iter().position(|&each| each == head);
                    HEADS[(at.expect("HEADS lists every shape") + 1) % HEADS.len()]
                });
                let commands =
                    next.and_then(|next| self.doc.session().reheading(&self.ids(), next));
                self.carry_out(commands)
            }
            Action::EditText => {
                if let Some(point) = self.context_text {
                    self.open_text(point);
                }
                None
            }
            Action::Lyrics | Action::ChordNames => {
                let line = match action {
                    Action::Lyrics => TypeLine::Lyrics,
                    _ => TypeLine::ChordNames,
                };
                return match self.type_start(line) {
                    Some(at) if self.type_along(at) => Effect::Redraw,
                    _ => Effect::None,
                };
            }
            Action::Notehead(head) => {
                let commands = self.doc.session().reheading(&self.ids(), head);
                self.carry_out(commands)
            }
            Action::Breath => {
                let commands = self.doc.session().breath_toggle(&self.ids());
                self.remark(commands)
            }
            Action::Cue => {
                let commands = self.doc.session().cue_toggle(&self.ids());
                self.carry_out(commands)
            }
            Action::Hide => {
                let commands = self.doc.session().hide_toggle(&self.ids());
                self.carry_out(commands)
            }
            Action::RestAuto => {
                let commands = self.doc.session().rest_auto(&self.ids());
                self.carry_out(commands)
            }
            Action::Fingering(finger) => {
                let commands = self.doc.session().refingering(&self.ids(), finger);
                self.carry_out(commands)
            }
            // While entering, a digit chooses what the next click puts in rather
            // than changing the note just entered, which is still selected.
            Action::Value(value) if self.entering => {
                self.choose_value(value);
                None
            }
            Action::Value(value) => {
                let edit = self.doc.session().revaluing(&self.ids(), value);
                self.apply_rhythm(edit)
            }
            Action::EnterRest if self.entering => {
                let with = self.with();
                let pressed = self.doc.rest(&mut self.keys, with);
                // Already settled, and the status says what went in.
                return if self.keyed(pressed, true) {
                    Effect::Redraw
                } else {
                    Effect::None
                };
            }
            // Selected bars are a passage, not notes to make graces of.
            Action::Grace if self.bars().is_none() && !self.picks.is_empty() => {
                return if self.grace() {
                    Effect::Redraw
                } else {
                    Effect::None
                };
            }
            Action::GraceSlash => {
                let commands = self.doc.session().grace_slash(&self.ids());
                self.carry_out(commands)
            }
            // With bars held there is no one run of notes to make a tuplet of.
            Action::Tuplet if self.bars().is_none() => {
                let (session, ids) = (self.doc.session(), self.ids());
                let edit = if session.marked(&ids).tuplet {
                    session.take_tuplet(&ids)
                } else {
                    let entering = self.entering.then_some(self.mode);
                    session.make_tuplet(&ids, TupletRatio::new(3, 2), entering)
                };
                return if self.retupled(edit) {
                    Effect::Redraw
                } else {
                    Effect::None
                };
            }
            Action::TupletOther if self.tuplet_asked().is_some() => return Effect::Tuplet,
            Action::Text if self.place_marks().is_some() => return Effect::Text(None),
            Action::DynamicOther if self.place_marks().is_some() => {
                return Effect::Text(Some(TextKind::Dynamic));
            }
            Action::Tempo if self.place_marks().is_some() => return Effect::Tempo,
            // The bars stay selected, as places rather than what filled them.
            Action::Delete | Action::Rest if self.bars().is_some() => {
                // A gathered rest made notes is drawn bar by bar.
                if action == Action::Rest
                    && let Some(bars) = self.picks.iter_mut().find_map(|pick| pick.bars.as_mut())
                    && let Some(range) = self.doc.session().bars_spanned(&bars.range)
                {
                    bars.range = range;
                }
                let (session, ids) = (self.doc.session(), self.ids());
                let commands = match action {
                    Action::Delete => session.deletion(&ids),
                    _ => session.rest_toggle(&ids),
                };
                self.carry_out(commands)
            }
            Action::InsertBarsBefore | Action::InsertBarsAfter | Action::RemoveBars
                if self.bars().is_some() =>
            {
                let range = self.bars().expect("guarded").range;
                let session = self.doc.session();
                let edit = match action {
                    Action::RemoveBars => session.remove_bars(&range),
                    _ => session.insert_bars(&range, action == Action::InsertBarsAfter),
                };
                self.apply_bars(edit)
            }
            Action::Bars(change) if self.bars().is_some() => {
                let range = self.bars().expect("guarded").range;
                let edit = self.doc.session().change_bars(&range, change);
                let changed = self.apply_bars(edit);
                let moves = matches!(
                    change,
                    BarChange::SystemBreak
                        | BarChange::PageBreak
                        | BarChange::Previous
                        | BarChange::Next
                        | BarChange::OneSystem
                        | BarChange::PerSystem(_)
                        | BarChange::ClearBreaks
                );
                if moves && let Some(changed) = changed {
                    // Settled first, so that the bars are looked for on the
                    // pages the command made.
                    let redraw = self.settle(&changed);
                    self.follow_bars();
                    return if redraw { Effect::Redraw } else { Effect::None };
                }
                changed
            }
            // Entry has no selection of bars of its own, as a sweep there has none.
            Action::SelectAll if !self.entering => {
                self.select_all();
                None
            }
            Action::TimeSignature if self.bars().is_some() => return Effect::TimeSignature,
            Action::EndingNumbers if self.ending_asked().is_some() => {
                return Effect::EndingNumbers;
            }
            Action::CustomKey if self.key_asked().is_some() => return Effect::CustomKey,
            Action::ChangeInstrument if self.instrument_asked().is_some() => {
                return Effect::ChangeInstrument;
            }
            Action::ClefHere(clef) => {
                let commands = self
                    .clef_here()
                    .and_then(|(id, _)| self.doc.session().change_clef_at(id, clef));
                self.carry_out(commands)
            }
            Action::Delete => {
                let picks: Vec<_> = self.picks.iter().map(|p| (p.source, p.role)).collect();
                match self.doc.session().erasure(&picks) {
                    // Nothing the engine can take off: keep the selection.
                    Some(erasure) if erasure.commands.is_empty() => None,
                    // Marks alone: they come off and what they sat on is
                    // selected, so that a second Delete takes that.
                    Some(erasure) => {
                        let changed = self.carry_out(Some(erasure.commands));
                        if changed.is_some() {
                            self.picks = erasure
                                .owners
                                .into_iter()
                                .filter_map(|id| self.owner_pick(id))
                                .collect();
                        }
                        changed
                    }
                    None => {
                        let commands = self.doc.session().deletion(&self.ids());
                        let changed = self.carry_out(commands);
                        // Cleared rather than moved onto the rests that refill
                        // the gap, so the next key does not act on something
                        // nobody chose.
                        if changed.is_some() {
                            self.picks.clear();
                        }
                        changed
                    }
                }
            }
            Action::Rest => {
                let commands = self.doc.session().rest_toggle(&self.ids());
                let changed = self.carry_out(commands);
                if let Some(changed) = &changed {
                    // What replaced the selection is selected, so that a
                    // second press toggles back.
                    self.picks = changed
                        .added
                        .iter()
                        .filter_map(|&id| self.owner_pick(id))
                        .collect();
                    if self.entering {
                        self.keys.rewritten(self.doc.session(), &changed.added);
                    }
                }
                changed
            }
            Action::Paper(paper) => return Effect::Paper(paper),
            Action::Quit => return Effect::Close,
            Action::New => return self.leaving(Leave::New),
            Action::Open => return self.leaving(Leave::Open),
            Action::FileInfo => return Effect::FileInfo,
            Action::Layout => return Effect::Layout,
            Action::ShowView(view) => {
                let Some(changed) = self.doc.show_view(view) else {
                    return Effect::None;
                };
                // The selection and the hover name ink of the view just left.
                self.picks.clear();
                self.hovered = None;
                self.show(0);
                self.settle(&changed);
                return Effect::Redraw;
            }
            Action::ImportMusicXml => return self.leaving(Leave::Import),
            Action::ImportMidi => return self.leaving(Leave::ImportMidi),
            Action::ExportPdf => return Effect::ExportPdf,
            Action::ExportMusicXml => return Effect::ExportMusicXml,
            Action::Save => return Effect::Save { as_new: false },
            Action::SaveAs => return Effect::Save { as_new: true },
            // The page drawn follows the view, so none of these needs a redraw.
            Action::PreviousPage => {
                if let Some(before) = self.index.checked_sub(1) {
                    self.show(before);
                }
                None
            }
            Action::NextPage => {
                self.show(self.index + 1);
                None
            }
            Action::ZoomIn => {
                self.zoom_in();
                None
            }
            Action::ZoomOut => {
                self.zoom_out();
                None
            }
            Action::ZoomTo(percent) => {
                self.zoom_to_percent(percent);
                None
            }
            Action::FitTo(fit) => {
                self.fit_to(fit);
                None
            }
            _ => None,
        };
        let effect = match changed {
            Some(changed) if self.settle(&changed) => Effect::Redraw,
            _ => Effect::None,
        };
        // `settle` describes the selection; while entering the line says what
        // the next click does instead.
        if self.entering && matches!(action, Action::Deselect | Action::Delete | Action::Rest) {
            self.announce();
        }
        effect
    }

    /// Undoes or redoes, keeping the selection to what still exists. While
    /// entering, a note that waits again is selected, and so is the last entry
    /// standing where the whole selection went.
    fn history(&mut self, redo: bool) -> Effect {
        // Selected bars are a range, which `settle` reads again.
        let ids = if self.bars().is_some() {
            Vec::new()
        } else {
            self.ids()
        };
        let history = match &mut self.lengths {
            Some(lengths) => self.doc.length_history(lengths, redo, &ids),
            None => self.doc.history(&mut self.keys, redo, &ids, self.entering),
        };
        let Some(history) = history else {
            return Effect::None;
        };
        if history.select.is_empty() {
            self.picks
                .retain(|pick| !history.gone.contains(&pick.source.id));
        } else if self.lengths.is_some() {
            self.select(&history.select);
        } else {
            self.picks = history
                .select
                .iter()
                .filter_map(|&id| self.owner_pick(id))
                .collect();
        }
        let redraw = self.settle(&history.changed);
        if history.waiting {
            self.status = Status::GraceWaiting;
        } else if self.entering && !history.gone.is_empty() && self.picks.is_empty() {
            self.announce();
        }
        if let Some(&first) = history.select.first() {
            self.follow_caret(first);
        }
        if redraw { Effect::Redraw } else { Effect::None }
    }

    /// The window title: the file's name, marked while it has unsaved edits.
    pub fn title(&self) -> String {
        let name = self.doc.name();
        if self.doc.unsaved() {
            format!("\u{2022} {name}")
        } else {
            name.to_owned()
        }
    }

    fn leaving(&self, leave: Leave) -> Effect {
        if self.doc.unsaved() {
            Effect::Unsaved(leave)
        } else {
            Effect::Leave(leave)
        }
    }

    /// Stepping stops the zoom following the window.
    fn step(&mut self, factor: f32) {
        if let Some(page) = self.page() {
            self.zoom = stepped(self.zoom, page, factor);
            self.fit = None;
        }
    }

    fn refit(&mut self) {
        if let (Some(fit), Some(room), Some(page)) = (self.fit, self.room, self.page()) {
            self.zoom = fitted(fit, page, room);
        }
    }
}

#[cfg(test)]
mod tests {
    use otofu_drawlist::PageSize;
    use otofu_model::{Event, Instrument};
    use otofu_session::NewDocument;

    use super::*;
    use crate::assets::Fonts;

    fn a4() -> Page {
        Page::new(PageSize::new(210.0, 297.0), 1.6)
    }

    #[test]
    fn fit_width_stops_at_twice_printed_size() {
        let page = a4();
        let printed = printed_size(&page);
        // Wide enough that the width alone would ask for far more.
        assert_eq!(fitted(Fit::Width, &page, (100_000.0, 800.0)), printed * 2.0);
        // Inside the limits the page takes the width the gutter leaves.
        let width = fitted(Fit::Width, &page, (1000.0, 800.0));
        assert!((width - 840.0 / (210.0 / 1.6)).abs() < 1e-4);
        // A window narrower than the gutter still shows a page.
        assert_eq!(fitted(Fit::Width, &page, (100.0, 800.0)), printed / 4.0);
        // Fitting the page also respects the height.
        let whole = fitted(Fit::Page, &page, (1000.0, 800.0));
        assert!((whole - 724.0 / (297.0 / 1.6)).abs() < 1e-4);
        assert!(whole < width);
    }

    #[test]
    fn zoom_steps_stay_within_a_quarter_and_four_times() {
        let page = a4();
        let printed = printed_size(&page);
        assert!((stepped(printed, &page, ZOOM_IN) - printed * 1.25).abs() < 1e-4);
        assert!((stepped(printed, &page, ZOOM_OUT) - printed * 0.8).abs() < 1e-4);
        let mut zoom = printed;
        for _ in 0..40 {
            zoom = stepped(zoom, &page, ZOOM_IN);
        }
        assert_eq!(zoom, printed * 4.0);
        for _ in 0..40 {
            zoom = stepped(zoom, &page, ZOOM_OUT);
        }
        assert_eq!(zoom, printed / 4.0);
    }

    #[test]
    fn the_page_index_follows_a_shrinking_score() {
        let Ok(fonts) = Fonts::load() else {
            eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
            return;
        };
        let settings = NewDocument {
            measures: 300,
            ..NewDocument::default()
        };
        let mut editor = Editor::new(Doc::new_blank(&settings, &fonts));
        let pages = editor.doc().session().page_count();
        assert!(
            pages > 2,
            "the score stopped being long enough to prove this"
        );
        editor.show(pages - 1);
        assert_eq!(editor.index(), pages - 1);
        // A page the score does not have is ignored.
        editor.show(pages);
        assert_eq!(editor.index(), pages - 1);

        let shrunk = Changed {
            pages: pages - 2,
            redraw: vec![],
            ..Changed::default()
        };
        assert!(editor.settle(&shrunk), "the page shown changed");
        assert_eq!(editor.index(), pages - 3);

        let same = Changed {
            pages: pages - 2,
            redraw: vec![0],
            ..Changed::default()
        };
        assert!(!editor.settle(&same));
        assert_eq!(editor.index(), pages - 3);
    }

    /// The selected bars drawn on the page shown, as staff and measure.
    fn picked(editor: &Editor) -> Vec<(usize, usize)> {
        editor
            .picked_bars()
            .iter()
            .map(|bar| (bar.staff, bar.measure))
            .collect()
    }

    /// A hover or a click on a staff line names the bar under it, never the
    /// whole staff; a click elsewhere drops it, and entering shows no bar.
    #[test]
    fn a_staff_line_hovers_and_selects_one_bar() {
        let Ok(fonts) = Fonts::load() else {
            eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
            return;
        };
        crate::i18n::Locale::En.set();
        let settings = NewDocument {
            measures: 4,
            ..NewDocument::default()
        };
        let mut editor = Editor::new(Doc::new_blank(&settings, &fonts));
        let (point, index, number) = {
            let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
            let second = &staff.measures[1];
            // The fourth line near the bar's end, clear of its centred rest.
            let point = Point::new(second.right - 1.0, staff.top + 3.0);
            (point, second.index, second.number)
        };
        let target = editor
            .doc()
            .session()
            .hit(0, point, 0.0)
            .expect("premise: something under the point");
        assert_eq!(target.role, MarkRole::StaffLine, "premise: a staff line");

        editor.hover(Some(point));
        assert_eq!(editor.hovered(), None, "the staff is not hovered");
        let hovered = editor.hovered_bar().expect("the bar is hovered");
        assert_eq!(hovered.measure, index);

        editor.click(point, false, false);
        assert!(
            editor.selected().is_empty(),
            "the staff is not drawn selected"
        );
        assert_eq!(picked(&editor), [(0, index)]);
        assert_eq!(editor.status(), format!("Measure {number}"));

        // A click on nothing drops the bar.
        editor.click(Point::new(-50.0, -50.0), false, false);
        assert_eq!(picked(&editor), []);

        editor.perform(Action::Enter);
        editor.hover(Some(point));
        assert_eq!(editor.hovered_bar(), None, "no bar while entering");
    }

    /// Shift extends the selected bars, a double-click takes every staff, and
    /// the commands act on what the bars hold and leave them selected.
    #[test]
    fn selected_bars_extend_and_take_commands() {
        let Ok(fonts) = Fonts::load() else {
            eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
            return;
        };
        crate::i18n::Locale::En.set();
        let settings = NewDocument {
            measures: 4,
            instruments: vec![Instrument::Piano],
            ..NewDocument::default()
        };
        let mut editor = Editor::new(Doc::new_blank(&settings, &fonts));
        let on = |editor: &Editor, staff: usize, measure: usize| {
            let staff = &editor.doc().session().layout().pages[0].systems[0].staves[staff];
            // Clear of the centred rest and of the final barline.
            Point::new(staff.measures[measure].right - 2.5, staff.top + 3.0)
        };

        editor.click(on(&editor, 0, 2), false, false);
        editor.click(on(&editor, 0, 1), true, false);
        assert_eq!(picked(&editor), [(0, 1), (0, 2)]);
        assert_eq!(editor.status(), "Measures 2–3");
        // The first bar clicked stays put.
        editor.click(on(&editor, 1, 3), true, false);
        assert_eq!(picked(&editor), [(0, 2), (0, 3), (1, 2), (1, 3)]);

        editor.click(on(&editor, 0, 1), false, false);
        editor.double_click(on(&editor, 0, 1));
        assert_eq!(picked(&editor), [(0, 1), (1, 1)]);
        // Extending keeps every staff.
        editor.click(on(&editor, 0, 2), true, false);
        assert_eq!(picked(&editor), [(0, 1), (0, 2), (1, 1), (1, 2)]);
        editor.context(on(&editor, 1, 2));
        assert_eq!(picked(&editor).len(), 4, "a right-click inside keeps them");

        let kinds = |editor: &Editor| -> Vec<Vec<bool>> {
            let staves = &editor.doc().session().score().parts[0].staves;
            let chord = |measure: &otofu_model::Measure| {
                matches!(measure.voices[0].events[..], [Event::Chord(_)])
            };
            staves
                .iter()
                .map(|staff| staff.measures.iter().map(chord).collect())
                .collect()
        };
        let inside = vec![vec![false, true, true, false]; 2];
        let blank = vec![vec![false; 4]; 2];
        editor.perform(Action::Rest);
        assert_eq!(kinds(&editor), inside);
        let before = editor.held().notes;
        editor.perform(Action::PitchUp);
        assert_eq!(editor.held().notes, before, "the same bars are held");
        editor.perform(Action::Delete);
        assert_eq!(kinds(&editor), blank);
        assert_eq!(picked(&editor).len(), 4, "cleared bars stay selected");
        editor.perform(Action::Undo);
        assert_eq!(kinds(&editor), inside);
        assert_eq!(editor.held().notes, before);

        editor.context(on(&editor, 0, 0));
        assert_eq!(picked(&editor), [(0, 0)], "a right-click outside replaces");
    }
}
