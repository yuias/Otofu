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

use serde::{Deserialize, Serialize};

use std::collections::HashSet;
use std::mem;

use crate::duration::{Duration, NoteValue, NoteheadShape};
use crate::instrument::Instrument;
use crate::pitch::{Accidental, Step};
use crate::score::{
    Arpeggio, Articulation, BarStyle, Barline, BeamAction, Break, Chord, Clef, Direction,
    EndingStop, Event, Fermata, Fingering, Grace, Id, Lyric, Measure, MeasureAttributes, Note,
    NotePlacement, Ornament, Part, PartGroup, Placement, Rest, Score, ScoreInfo, Spanner,
    SpannerKind, StemDirection, Transpose, Tremolo, Voice,
};

/// Where an event sits: which part, which of its staves, which measure of that
/// staff, which voice of that measure, and where in the voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Located {
    /// The title block, which is a field of the score rather than a thing
    /// standing in it, and still answers to an id because it is drawn.
    Info,
    Part {
        part: usize,
    },
    Staff {
        part: usize,
        staff: usize,
    },
    Measure {
        part: usize,
        staff: usize,
        measure: usize,
    },
    Group {
        group: usize,
    },
    Chord(EventAt),
    Rest(EventAt),
    Note {
        event: EventAt,
        note: usize,
    },
    /// One of a chord's ornaments: the group, not a note of it. One stem, one
    /// flag and one value belong to the group.
    Grace {
        event: EventAt,
        grace: usize,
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

impl Located {
    /// What sort of thing sits here, for a refusal that has to name it.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Info => "the title block",
            Self::Part { .. } => "a part",
            Self::Staff { .. } => "a staff",
            Self::Measure { .. } => "a measure",
            Self::Group { .. } => "a group of parts",
            Self::Chord(_) => "a chord",
            Self::Rest(_) => "a rest",
            Self::Note { .. } => "a note",
            Self::Grace { .. } => "a group of grace notes",
            Self::GraceNote { .. } => "a grace note",
            Self::Spanner { .. } => "a tie or a slur",
        }
    }
}

/// A refusal is only as good as what it says, and this one crosses a boundary
/// where the variants themselves do not.
impl std::fmt::Display for EditError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown(id) => write!(out, "nothing answers to id {}", id.number()),
            Self::WrongKind { id, found } => write!(
                out,
                "id {} names {}, which is not what this edits",
                id.number(),
                found.kind()
            ),
            Self::NotInVoice(id) => write!(
                out,
                "id {} is not in the voice being inserted into",
                id.number()
            ),
            Self::StillSpanned { target, spanner } => write!(
                out,
                "id {} is still an end of the curve {}",
                target.number(),
                spanner.number()
            ),
            Self::LastNote(id) => write!(
                out,
                "id {} is the last note of its chord, which must keep one",
                id.number()
            ),
            Self::CrossesParts { from, to } => write!(
                out,
                "ids {} and {} are in different parts, which no curve crosses",
                from.number(),
                to.number()
            ),
            Self::OutOfRange(at) => write!(out, "position {at} is past the end"),
            Self::Taken(id) => write!(
                out,
                "id {} already names something in the score",
                id.number()
            ),
            Self::AcrossDrums => {
                out.write_str("notes cannot move between bars of drums and other bars")
            }
            // Counted from one, since it is read by whoever wrote the batch
            // rather than by whatever indexes it.
            Self::InBatch { index, cause } => {
                write!(out, "command {} of the batch: {cause}", index + 1)
            }
        }
    }
}

impl std::error::Error for EditError {}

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
        if self.info.id == id {
            return Some(Located::Info);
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
                if staff.id == id {
                    return Some(Located::Staff {
                        part: part_index,
                        staff: staff_index,
                    });
                }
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
        if let Some(group) = self.groups.iter().position(|group| group.id == id) {
            return Some(Located::Group { group });
        }
        None
    }

    /// The note an id names, whether it is a chord's own note or one of its
    /// graces.
    ///
    /// Answers `None` where the id names something else, since a caller
    /// reading a note is asking about the music rather than editing it and has
    /// nothing to do with a refusal that names a kind.
    pub fn note(&self, id: Id) -> Option<&Note> {
        match self.locate(id)? {
            Located::Note { event, note } => match self.event(event)? {
                Event::Chord(chord) => chord.notes.get(note),
                Event::Rest(_) => None,
            },
            Located::GraceNote { event, grace, note } => match self.event(event)? {
                Event::Chord(chord) => chord.graces.get(grace)?.notes.get(note),
                Event::Rest(_) => None,
            },
            _ => None,
        }
    }

    /// The event standing at a position, for a caller holding one from
    /// [`Score::locate`].
    pub fn event(&self, at: EventAt) -> Option<&Event> {
        self.parts
            .get(at.part)?
            .staves
            .get(at.staff)?
            .measures
            .get(at.measure)?
            .voices
            .get(at.voice)?
            .events
            .get(at.event)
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
                if notes.id == id {
                    return Some(Located::Grace { event: at, grace });
                }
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

/// Every id a bar answers to: its own and its events'.
fn ids_in_bar(bar: &Measure) -> impl Iterator<Item = Id> + '_ {
    std::iter::once(bar.id).chain(
        bar.voices
            .iter()
            .flat_map(|voice| &voice.events)
            .flat_map(Event::ids),
    )
}

/// Names a voice: which measure it is in, and its own number.
///
/// A `Voice` has no id and does not need one. A measure belongs to exactly one
/// staff of one part, and a voice number is unique within a measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VoiceRef {
    pub measure: Id,
    pub number: u8,
}

/// One reversible change to a score.
///
/// There are two shapes here and only two, which is what keeps the table of
/// inverses mechanical rather than thirty entries to get right one at a time:
///
/// - A `Set` inverts to the same `Set` carrying the old value. That is why a
///   list-valued field is set whole rather than added to an item at a time: an
///   `AddArticulation` would invert to a `RemoveArticulation` naming an index,
///   and the next command in the same batch invalidates the index.
/// - An `Insert` inverts to the matching `Remove`, and back. The removed thing
///   travels inside the inverse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Puts an event into a voice, after the one named or at its front.
    ///
    /// A voice the measure does not have is created. An event carrying ids
    /// already keeps them, which is what lets an undo restore the thing rather
    /// than a copy of it.
    InsertEvent {
        voice: VoiceRef,
        after: Option<Id>,
        event: Event,
    },
    /// Takes an event out, and the voice with it if it was the last one there.
    ///
    /// Refuses while a curve still ends on the event or on one of its notes:
    /// deleting a slurred chord is that removal and the slur's, as one batch.
    RemoveEvent {
        id: Id,
    },

    InsertNote {
        chord: Id,
        index: usize,
        note: Note,
    },
    /// Refuses on a chord holding only one note, which is what the type
    /// promises. Deleting the last note of a chord is `RemoveEvent`.
    RemoveNote {
        id: Id,
    },

    /// Puts a measure at one index of every staff of every part.
    ///
    /// A measure index means the same index across the whole score, so this
    /// takes a position rather than an id: what it makes does not exist yet.
    /// `measures` is read as one entry per part, each holding one per staff;
    /// anything it does not cover is an empty measure, so an empty `measures`
    /// is a blank bar everywhere.
    InsertMeasure {
        at: usize,
        measures: Vec<Vec<Measure>>,
    },
    RemoveMeasure {
        at: usize,
    },
    /// Puts `measures` (by part, then staff) in place of `at..at + removed` on
    /// every staff, and gives each part the curves in `spanners` (its whole
    /// list). One command for a whole run, since an insert or a removal per bar
    /// would walk the score each time. What carries no id is given one.
    /// Inverts to itself with the old bars and lists.
    ///
    /// Checks before changing anything: `OutOfRange` for a bad range or shape
    /// (every staff takes the same number of bars), `Taken` for an id used
    /// outside the replaced bars or twice, `Unknown` for a curve end that is
    /// not there in its part.
    ReplaceMeasures {
        at: usize,
        removed: usize,
        measures: Vec<Vec<Vec<Measure>>>,
        spanners: Vec<Vec<Spanner>>,
    },

    /// The part is the one holding the ends, so it is not named.
    AddSpanner {
        spanner: Spanner,
    },
    /// [`Command::AddSpanner`] at a place in the part's list rather than at
    /// its end, which is what undoes a removal: where lines overlap, which is
    /// listed first can decide how the notes are read.
    InsertSpanner {
        at: usize,
        spanner: Spanner,
    },
    RemoveSpanner {
        id: Id,
    },

    SetDuration {
        event: Id,
        duration: Duration,
    },
    /// A grace note takes no dots, joins no tuplet and occupies no time, so
    /// what it has is a value rather than a [`Duration`] — which is why this
    /// is not `SetDuration`.
    SetGraceValue {
        grace: Id,
        value: NoteValue,
    },
    SetPlacement {
        note: Id,
        placement: NotePlacement,
    },
    SetAccidental {
        note: Id,
        accidental: Option<Accidental>,
    },
    SetNotehead {
        note: Id,
        head: NoteheadShape,
    },
    SetStem {
        chord: Id,
        stem: StemDirection,
    },
    SetBeams {
        chord: Id,
        beams: Vec<BeamAction>,
    },
    SetFlatBeam {
        chord: Id,
        flat: bool,
    },
    SetArticulations {
        chord: Id,
        articulations: Vec<Articulation>,
    },
    SetLyrics {
        chord: Id,
        lyrics: Vec<Lyric>,
    },
    SetGraces {
        chord: Id,
        graces: Vec<Grace>,
    },
    SetDirections {
        event: Id,
        directions: Vec<Direction>,
    },
    /// The clef printed in front of this event, or `None` to stop printing
    /// one. Refuses on anything but a chord or a rest.
    SetClefChange {
        event: Id,
        clef: Option<Clef>,
    },
    /// A pause held over this event, or `None` to remove it. Refuses on
    /// anything but a chord or a rest.
    SetFermata {
        event: Id,
        fermata: Option<Fermata>,
    },
    /// How this chord is rolled, or `None` to take the mark off. Refuses on
    /// anything but a chord.
    SetArpeggio {
        chord: Id,
        arpeggio: Option<Arpeggio>,
    },
    /// This chord's tremolo, or `None` to remove it. Refuses on anything but
    /// a chord.
    SetTremolo {
        chord: Id,
        tremolo: Option<Tremolo>,
    },
    /// The ornament written over (or under) this chord, or `None` to remove
    /// it. Refuses on anything but a chord.
    SetOrnament {
        chord: Id,
        ornament: Option<Ornament>,
    },
    SetTuplet {
        event: Id,
        start: bool,
        stop: bool,
    },
    /// The finger number written against this note, or `None` to take it off.
    /// Refuses on anything but a note of a chord or a grace.
    SetFingering {
        note: Id,
        fingering: Option<Fingering>,
    },
    /// Whether this chord or rest is drawn at cue size. `sounds` is
    /// `Chord::cue_sounds`, carried so that undoing restores an imported
    /// sounding cue exactly; a rest has no such flag, ignores it and answers
    /// `false` in the inverse.
    SetCue {
        event: Id,
        cue: bool,
        sounds: bool,
    },
    /// Whether a note of a chord or a grace is printed.
    SetNoteVisible {
        note: Id,
        visible: bool,
    },
    /// Whether a rest is printed, and whether it keeps its column when it is
    /// not: `spaced` is `Rest::spaced_when_hidden`.
    SetRestVisible {
        rest: Id,
        visible: bool,
        spaced: bool,
    },
    /// Where the source put a rest; `None` leaves it to the engraver.
    SetRestPosition {
        rest: Id,
        position: Option<(Step, i8)>,
    },
    /// The clef, the key and the metre together, because each is an `Option`
    /// meaning "inherit" and three commands could not express setting one
    /// while going on inheriting the others.
    SetAttributes {
        measure: Id,
        attributes: MeasureAttributes,
    },
    SetMeasureNumber {
        measure: Id,
        number: u32,
    },
    /// Adds `by` to the numbers of measures `from..to` on every staff. One
    /// command rather than one `SetMeasureNumber` each, since each of those
    /// walks the whole score to find its id. Inverts to the same shift by
    /// `-by`. Refuses (`OutOfRange`) a range past a staff's end, or a number
    /// that would leave `u32`, before changing anything.
    ShiftMeasureNumbers {
        from: usize,
        to: usize,
        by: i32,
    },
    /// The breaks before the measure, in the score and in its part, and the
    /// staff size its page is drawn at; set together, since a size is only
    /// followed from a page start.
    SetMeasureLayout {
        measure: Id,
        system_break: Option<Break>,
        part_break: Option<Break>,
        staff_size: Option<u16>,
    },
    /// Replaces everything a measure holds, in one command rather than one
    /// insert and one removal per event. The measure's own old ids may come
    /// back in `voices`; what carries none is given one. Refuses (`Taken`) an
    /// id the rest of the score has, or one used twice within `voices`, and
    /// (`StillSpanned`) a curve ending on an id that `voices` leaves out; a
    /// refusal changes nothing.
    SetVoices {
        measure: Id,
        voices: Vec<Voice>,
    },
    SetLeftBarline {
        measure: Id,
        barline: Option<Barline>,
    },
    SetRightBarline {
        measure: Id,
        barline: Barline,
    },
    SetEnding {
        measure: Id,
        start: Option<Vec<u8>>,
        stop: Option<EndingStop>,
    },
    SetRepeatTimes {
        measure: Id,
        times: Option<u8>,
    },
    SetMultipleRest {
        measure: Id,
        count: Option<u32>,
    },
    /// Prints a bar of one staff in slashes, or with `None` as written. The
    /// notes stay as they are either way.
    SetBarStyle {
        measure: Id,
        style: Option<BarStyle>,
    },
    SetSpannerPlacement {
        spanner: Id,
        placement: Option<Placement>,
    },
    /// Changes what the part sounds, not what is printed: the model holds the
    /// written pitch. Rewriting the notes as well is the editor's own gesture.
    SetTranspose {
        part: Id,
        transpose: Option<Transpose>,
    },
    /// The parts of the score, in this order: `parts` holds those that are new
    /// or differ, and `groups` replaces all groups, which name parts by
    /// position, so that both change in one step. Inverts to itself.
    ///
    /// What carries no id in `parts` or `groups` is given one, and a new part
    /// needs one to be named in `order` (see [`Score::unminted`]). Refuses,
    /// changing nothing: (`Unknown`) an id of `order` that is neither a part
    /// here nor one of `parts`, a part of `parts` that `order` leaves out, and
    /// a curve of `parts` ending outside its part; (`Taken`) an id used twice;
    /// (`OutOfRange`) an order of no parts, or a group past its end.
    SetParts {
        order: Vec<Id>,
        parts: Vec<Part>,
        groups: Vec<PartGroup>,
    },
    /// All that says what a part is called, since a name and its printed form
    /// change together: the printed form left as it was would go on being
    /// drawn.
    SetPartLabel {
        part: Id,
        label: PartLabel,
    },
    /// Both names of a group of parts: they are one label written twice, and
    /// setting one without the other leaves a system captioned two different
    /// things.
    SetGroupNames {
        group: Id,
        name: Option<String>,
        abbreviation: Option<String>,
    },
    SetInfo {
        info: ScoreInfo,
    },
}

/// The fields of a [`Part`] that [`Command::SetPartLabel`] sets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartLabel {
    pub name: Option<String>,
    pub abbreviation: Option<String>,
    pub name_display: Option<String>,
    pub abbreviation_display: Option<String>,
    pub print_name: bool,
    pub print_abbreviation: bool,
    pub instrument: Option<Instrument>,
}

impl PartLabel {
    /// What `part` holds now.
    pub fn of(part: &Part) -> Self {
        Self {
            name: part.name.clone(),
            abbreviation: part.abbreviation.clone(),
            name_display: part.name_display.clone(),
            abbreviation_display: part.abbreviation_display.clone(),
            print_name: part.print_name,
            print_abbreviation: part.print_abbreviation,
            instrument: part.instrument,
        }
    }
}

/// Why a command was refused.
///
/// A command that fails changes nothing, so a refusal is always safe to report
/// and retry differently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// Nothing in the score answers to this id.
    Unknown(Id),
    /// Something does, but not the sort of thing this command edits.
    WrongKind { id: Id, found: Located },
    /// The event named as a position is not in the voice being inserted into.
    NotInVoice(Id),
    /// A curve still ends on what would be removed.
    StillSpanned { target: Id, spanner: Id },
    /// A chord must keep at least one note.
    LastNote(Id),
    /// A spanner's two ends are in different parts, which no curve crosses.
    CrossesParts { from: Id, to: Id },
    /// A position past the end of what it indexes.
    OutOfRange(usize),
    /// An inserted thing carries an id something in the score already has,
    /// which would leave two things answering to one id.
    Taken(Id),
    /// A batch would bring notes from a bar of drums to one that is not, or
    /// the reverse, where neither can be read. The score's own commands do not
    /// answer this; whoever plans an edit that moves notes may.
    AcrossDrums,
    /// Which command of a batch was refused, and what was wrong with it.
    ///
    /// A batch is one gesture and a gesture over a selection is as long as the
    /// selection, so a refusal that names only an id leaves a caller to work
    /// out which of twenty commands carried it.
    InBatch { index: usize, cause: Box<EditError> },
}

impl Score {
    /// Applies one command and answers the command that undoes it.
    ///
    /// The inverse is answered rather than worked out by the caller because for
    /// most commands it is not knowable in advance: an insert mints the ids its
    /// removal will name, and every `Set` inverts to the old value, which only
    /// the score has.
    pub fn apply(&mut self, command: Command) -> Result<Command, EditError> {
        match command {
            Command::InsertEvent {
                voice,
                after,
                event,
            } => self.insert_event(voice, after, event),
            Command::RemoveEvent { id } => self.remove_event(id),
            Command::InsertNote { chord, index, note } => self.insert_note(chord, index, note),
            Command::RemoveNote { id } => self.remove_note(id),
            Command::InsertMeasure { at, measures } => self.insert_measure(at, measures),
            Command::RemoveMeasure { at } => self.remove_measure(at),
            Command::ReplaceMeasures {
                at,
                removed,
                measures,
                spanners,
            } => self.replace_measures(at, removed, measures, spanners),
            Command::AddSpanner { spanner } => self.add_spanner(spanner, None),
            Command::InsertSpanner { at, spanner } => self.add_spanner(spanner, Some(at)),
            Command::RemoveSpanner { id } => self.remove_spanner(id),

            Command::SetDuration { event, duration } => {
                let was = match self.event_mut(event)? {
                    Event::Chord(chord) => mem::replace(&mut chord.duration, duration),
                    Event::Rest(rest) => mem::replace(&mut rest.duration, duration),
                };
                Ok(Command::SetDuration {
                    event,
                    duration: was,
                })
            }
            Command::SetGraceValue { grace, value } => Ok(Command::SetGraceValue {
                grace,
                value: mem::replace(&mut self.grace_mut(grace)?.value, value),
            }),
            Command::SetPlacement { note, placement } => Ok(Command::SetPlacement {
                note,
                placement: mem::replace(&mut self.note_mut(note)?.placement, placement),
            }),
            Command::SetAccidental { note, accidental } => Ok(Command::SetAccidental {
                note,
                accidental: mem::replace(&mut self.note_mut(note)?.accidental, accidental),
            }),
            Command::SetNotehead { note, head } => Ok(Command::SetNotehead {
                note,
                head: mem::replace(&mut self.note_mut(note)?.head, head),
            }),
            Command::SetStem { chord, stem } => Ok(Command::SetStem {
                chord,
                stem: mem::replace(&mut self.chord_mut(chord)?.stem, stem),
            }),
            Command::SetBeams { chord, beams } => Ok(Command::SetBeams {
                chord,
                beams: mem::replace(&mut self.chord_mut(chord)?.beams, beams),
            }),
            Command::SetFlatBeam { chord, flat } => Ok(Command::SetFlatBeam {
                chord,
                flat: mem::replace(&mut self.chord_mut(chord)?.flat_beam, flat),
            }),
            Command::SetArticulations {
                chord,
                articulations,
            } => Ok(Command::SetArticulations {
                chord,
                articulations: mem::replace(
                    &mut self.chord_mut(chord)?.articulations,
                    articulations,
                ),
            }),
            Command::SetLyrics { chord, lyrics } => Ok(Command::SetLyrics {
                chord,
                lyrics: mem::replace(&mut self.chord_mut(chord)?.lyrics, lyrics),
            }),
            Command::SetGraces { chord, graces } => {
                let was = mem::replace(&mut self.chord_mut(chord)?.graces, graces);
                // As for an insertion: ids named ahead are not handed out
                // again once an undo has taken these graces away.
                self.assign_ids();
                Ok(Command::SetGraces { chord, graces: was })
            }
            Command::SetDirections { event, directions } => {
                let was = match self.event_mut(event)? {
                    Event::Chord(chord) => mem::replace(&mut chord.directions, directions),
                    Event::Rest(rest) => mem::replace(&mut rest.directions, directions),
                };
                Ok(Command::SetDirections {
                    event,
                    directions: was,
                })
            }
            Command::SetClefChange { event, clef } => {
                let was = mem::replace(self.event_mut(event)?.clef_change_mut(), clef);
                Ok(Command::SetClefChange { event, clef: was })
            }
            Command::SetFermata { event, fermata } => {
                let was = mem::replace(self.event_mut(event)?.fermata_mut(), fermata);
                Ok(Command::SetFermata {
                    event,
                    fermata: was,
                })
            }
            Command::SetArpeggio { chord, arpeggio } => Ok(Command::SetArpeggio {
                chord,
                arpeggio: mem::replace(&mut self.chord_mut(chord)?.arpeggio, arpeggio),
            }),
            Command::SetTremolo { chord, tremolo } => Ok(Command::SetTremolo {
                chord,
                tremolo: mem::replace(&mut self.chord_mut(chord)?.tremolo, tremolo),
            }),
            Command::SetOrnament { chord, ornament } => Ok(Command::SetOrnament {
                chord,
                ornament: mem::replace(&mut self.chord_mut(chord)?.ornament, ornament),
            }),
            Command::SetTuplet { event, start, stop } => {
                let (was_start, was_stop) = match self.event_mut(event)? {
                    Event::Chord(chord) => (
                        mem::replace(&mut chord.tuplet_start, start),
                        mem::replace(&mut chord.tuplet_stop, stop),
                    ),
                    Event::Rest(rest) => (
                        mem::replace(&mut rest.tuplet_start, start),
                        mem::replace(&mut rest.tuplet_stop, stop),
                    ),
                };
                Ok(Command::SetTuplet {
                    event,
                    start: was_start,
                    stop: was_stop,
                })
            }
            Command::SetFingering { note, fingering } => Ok(Command::SetFingering {
                note,
                fingering: mem::replace(&mut self.note_mut(note)?.fingering, fingering),
            }),
            Command::SetCue { event, cue, sounds } => {
                let (was_cue, was_sounds) = match self.event_mut(event)? {
                    Event::Chord(chord) => (
                        mem::replace(&mut chord.cue, cue),
                        mem::replace(&mut chord.cue_sounds, sounds),
                    ),
                    Event::Rest(rest) => (mem::replace(&mut rest.cue, cue), false),
                };
                Ok(Command::SetCue {
                    event,
                    cue: was_cue,
                    sounds: was_sounds,
                })
            }
            Command::SetNoteVisible { note, visible } => Ok(Command::SetNoteVisible {
                note,
                visible: mem::replace(&mut self.note_mut(note)?.visible, visible),
            }),
            Command::SetRestVisible {
                rest,
                visible,
                spaced,
            } => {
                let target = self.rest_mut(rest)?;
                Ok(Command::SetRestVisible {
                    rest,
                    visible: mem::replace(&mut target.visible, visible),
                    spaced: mem::replace(&mut target.spaced_when_hidden, spaced),
                })
            }
            Command::SetRestPosition { rest, position } => Ok(Command::SetRestPosition {
                rest,
                position: mem::replace(&mut self.rest_mut(rest)?.position, position),
            }),
            Command::SetAttributes {
                measure,
                attributes,
            } => Ok(Command::SetAttributes {
                measure,
                attributes: mem::replace(&mut self.measure_mut(measure)?.attributes, attributes),
            }),
            Command::SetMeasureNumber { measure, number } => Ok(Command::SetMeasureNumber {
                measure,
                number: mem::replace(&mut self.measure_mut(measure)?.number, number),
            }),
            Command::ShiftMeasureNumbers { from, to, by } => {
                self.shift_measure_numbers(from, to, by)
            }
            Command::SetMeasureLayout {
                measure,
                system_break,
                part_break,
                staff_size,
            } => {
                let target = self.measure_mut(measure)?;
                Ok(Command::SetMeasureLayout {
                    measure,
                    system_break: mem::replace(&mut target.system_break, system_break),
                    part_break: mem::replace(&mut target.part_break, part_break),
                    staff_size: mem::replace(&mut target.staff_size, staff_size),
                })
            }
            Command::SetVoices { measure, voices } => self.set_voices(measure, voices),
            Command::SetLeftBarline { measure, barline } => Ok(Command::SetLeftBarline {
                measure,
                barline: mem::replace(&mut self.measure_mut(measure)?.left_barline, barline),
            }),
            Command::SetRightBarline { measure, barline } => Ok(Command::SetRightBarline {
                measure,
                barline: mem::replace(&mut self.measure_mut(measure)?.right_barline, barline),
            }),
            Command::SetEnding {
                measure,
                start,
                stop,
            } => {
                let target = self.measure_mut(measure)?;
                Ok(Command::SetEnding {
                    measure,
                    start: mem::replace(&mut target.ending_start, start),
                    stop: mem::replace(&mut target.ending_stop, stop),
                })
            }
            Command::SetRepeatTimes { measure, times } => Ok(Command::SetRepeatTimes {
                measure,
                times: mem::replace(&mut self.measure_mut(measure)?.repeat_times, times),
            }),
            Command::SetMultipleRest { measure, count } => Ok(Command::SetMultipleRest {
                measure,
                count: mem::replace(&mut self.measure_mut(measure)?.multiple_rest, count),
            }),
            Command::SetBarStyle { measure, style } => Ok(Command::SetBarStyle {
                measure,
                style: mem::replace(&mut self.measure_mut(measure)?.style, style),
            }),
            Command::SetSpannerPlacement { spanner, placement } => {
                Ok(Command::SetSpannerPlacement {
                    spanner,
                    placement: mem::replace(&mut self.spanner_mut(spanner)?.placement, placement),
                })
            }
            Command::SetTranspose { part, transpose } => Ok(Command::SetTranspose {
                part,
                transpose: mem::replace(&mut self.part_mut(part)?.transpose, transpose),
            }),
            Command::SetParts {
                order,
                parts,
                groups,
            } => self.set_parts(order, parts, groups),
            Command::SetPartLabel { part, label } => {
                let target = self.part_mut(part)?;
                let was = PartLabel::of(target);
                target.name = label.name;
                target.abbreviation = label.abbreviation;
                target.name_display = label.name_display;
                target.abbreviation_display = label.abbreviation_display;
                target.print_name = label.print_name;
                target.print_abbreviation = label.print_abbreviation;
                target.instrument = label.instrument;
                Ok(Command::SetPartLabel { part, label: was })
            }
            Command::SetGroupNames {
                group,
                name,
                abbreviation,
            } => {
                let target = self.group_mut(group)?;
                Ok(Command::SetGroupNames {
                    group,
                    name: mem::replace(&mut target.name, name),
                    abbreviation: mem::replace(&mut target.abbreviation, abbreviation),
                })
            }
            Command::SetInfo { mut info } => {
                // The title block is the same thing before and after its words
                // change, so its id stays with the score rather than being
                // whatever the caller happened to build the replacement with.
                info.id = self.info.id;
                Ok(Command::SetInfo {
                    info: mem::replace(&mut self.info, info),
                })
            }
        }
    }

    /// Applies a batch, answering the inverses that undo it, latest first.
    ///
    /// A user's gesture is a batch rather than a command: putting a note at a
    /// beat is an insert and a rest, and deleting a slurred chord is the slur's
    /// removal and the chord's. If one command fails the inverses collected so
    /// far are replayed, so a half-applied gesture is not a state the editor
    /// can reach.
    pub fn apply_all(&mut self, commands: Vec<Command>) -> Result<Vec<Command>, EditError> {
        let mut inverses = Vec::with_capacity(commands.len());
        for command in commands {
            match self.apply(command) {
                Ok(inverse) => inverses.push(inverse),
                Err(error) => {
                    let index = inverses.len();
                    for inverse in inverses.into_iter().rev() {
                        // Undoing what was just done cannot itself fail, and if
                        // it somehow did there would be nothing left to try.
                        let _ = self.apply(inverse);
                    }
                    return Err(EditError::InBatch {
                        index,
                        cause: Box::new(error),
                    });
                }
            }
        }
        inverses.reverse();
        Ok(inverses)
    }
}

/// Resolving an id to the thing it names, refusing anything of another sort.
impl Score {
    fn found(&self, id: Id) -> Result<Located, EditError> {
        self.locate(id).ok_or(EditError::Unknown(id))
    }

    fn event_mut(&mut self, id: Id) -> Result<&mut Event, EditError> {
        let at = match self.found(id)? {
            Located::Chord(at) | Located::Rest(at) => at,
            found => return Err(EditError::WrongKind { id, found }),
        };
        Ok(self.at_mut(at))
    }

    fn chord_mut(&mut self, id: Id) -> Result<&mut Chord, EditError> {
        match self.found(id)? {
            Located::Chord(at) => match self.at_mut(at) {
                Event::Chord(chord) => Ok(chord),
                Event::Rest(_) => unreachable!("located as a chord"),
            },
            found => Err(EditError::WrongKind { id, found }),
        }
    }

    fn grace_mut(&mut self, id: Id) -> Result<&mut Grace, EditError> {
        match self.found(id)? {
            Located::Grace { event, grace } => match self.at_mut(event) {
                Event::Chord(chord) => Ok(&mut chord.graces[grace]),
                Event::Rest(_) => unreachable!("located inside a chord"),
            },
            found => Err(EditError::WrongKind { id, found }),
        }
    }

    fn rest_mut(&mut self, id: Id) -> Result<&mut Rest, EditError> {
        match self.found(id)? {
            Located::Rest(at) => match self.at_mut(at) {
                Event::Rest(rest) => Ok(rest),
                Event::Chord(_) => unreachable!("located as a rest"),
            },
            found => Err(EditError::WrongKind { id, found }),
        }
    }

    fn note_mut(&mut self, id: Id) -> Result<&mut Note, EditError> {
        match self.found(id)? {
            Located::Note { event, note } => match self.at_mut(event) {
                Event::Chord(chord) => Ok(&mut chord.notes[note]),
                Event::Rest(_) => unreachable!("located as a chord's note"),
            },
            Located::GraceNote { event, grace, note } => match self.at_mut(event) {
                Event::Chord(chord) => Ok(&mut chord.graces[grace].notes[note]),
                Event::Rest(_) => unreachable!("located as a grace note"),
            },
            found => Err(EditError::WrongKind { id, found }),
        }
    }

    fn measure_mut(&mut self, id: Id) -> Result<&mut Measure, EditError> {
        match self.found(id)? {
            Located::Measure {
                part,
                staff,
                measure,
            } => Ok(&mut self.parts[part].staves[staff].measures[measure]),
            found => Err(EditError::WrongKind { id, found }),
        }
    }

    fn part_mut(&mut self, id: Id) -> Result<&mut Part, EditError> {
        match self.found(id)? {
            Located::Part { part } => Ok(&mut self.parts[part]),
            found => Err(EditError::WrongKind { id, found }),
        }
    }

    fn group_mut(&mut self, id: Id) -> Result<&mut PartGroup, EditError> {
        match self.found(id)? {
            Located::Group { group } => Ok(&mut self.groups[group]),
            found => Err(EditError::WrongKind { id, found }),
        }
    }

    fn spanner_mut(&mut self, id: Id) -> Result<&mut Spanner, EditError> {
        match self.found(id)? {
            Located::Spanner { part, spanner } => Ok(&mut self.parts[part].spanners[spanner]),
            found => Err(EditError::WrongKind { id, found }),
        }
    }

    fn at_mut(&mut self, at: EventAt) -> &mut Event {
        &mut self.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice].events
            [at.event]
    }
}

/// The insertions and removals, which are the commands that do not simply
/// swap a field for a value.
impl Score {
    fn insert_event(
        &mut self,
        voice: VoiceRef,
        after: Option<Id>,
        event: Event,
    ) -> Result<Command, EditError> {
        self.refuse_if_taken(event.ids())?;
        let Located::Measure {
            part,
            staff,
            measure,
        } = self.found(voice.measure)?
        else {
            return Err(EditError::WrongKind {
                id: voice.measure,
                found: self.found(voice.measure)?,
            });
        };

        let index = match after {
            Some(id) => {
                let at = match self.found(id)? {
                    Located::Chord(at) | Located::Rest(at) => at,
                    _ => return Err(EditError::NotInVoice(id)),
                };
                let same = at.part == part && at.staff == staff && at.measure == measure;
                let target = &self.parts[part].staves[staff].measures[measure];
                if !same || target.voices[at.voice].number != voice.number {
                    return Err(EditError::NotInVoice(id));
                }
                at.event + 1
            }
            None => 0,
        };

        let target = &mut self.parts[part].staves[staff].measures[measure];
        // Voices are held in ascending order of number, so that one removed
        // from the middle and put back by an undo lands where it was.
        let slot = match target
            .voices
            .iter()
            .position(|held| held.number == voice.number)
        {
            Some(slot) => slot,
            None => {
                let slot = target
                    .voices
                    .iter()
                    .position(|held| held.number > voice.number)
                    .unwrap_or(target.voices.len());
                target.voices.insert(slot, Voice::new(voice.number));
                slot
            }
        };
        let events = &mut target.voices[slot].events;
        if index > events.len() {
            return Err(EditError::OutOfRange(index));
        }
        events.insert(index, event);
        // An event carrying ids already keeps them, which is what makes an undo
        // restore the thing rather than a copy of it; only what has none is
        // given any, and a freed id is never handed out twice.
        self.assign_ids();

        let inserted =
            match &self.parts[part].staves[staff].measures[measure].voices[slot].events[index] {
                Event::Chord(chord) => chord.id,
                Event::Rest(rest) => rest.id,
            };
        Ok(Command::RemoveEvent { id: inserted })
    }

    fn remove_event(&mut self, id: Id) -> Result<Command, EditError> {
        let at = match self.found(id)? {
            Located::Chord(at) | Located::Rest(at) => at,
            found => return Err(EditError::WrongKind { id, found }),
        };
        self.refuse_if_spanned(at.part, self.event_ids(at))?;

        let measure_id = self.parts[at.part].staves[at.staff].measures[at.measure].id;
        let voice = &mut self.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice];
        let number = voice.number;
        let after = at
            .event
            .checked_sub(1)
            .map(|before| match &voice.events[before] {
                Event::Chord(chord) => chord.id,
                Event::Rest(rest) => rest.id,
            });
        let event = voice.events.remove(at.event);
        if voice.events.is_empty() {
            self.parts[at.part].staves[at.staff].measures[at.measure]
                .voices
                .remove(at.voice);
        }
        Ok(Command::InsertEvent {
            voice: VoiceRef {
                measure: measure_id,
                number,
            },
            after,
            event,
        })
    }

    fn insert_note(&mut self, chord: Id, index: usize, note: Note) -> Result<Command, EditError> {
        let target = self.chord_mut(chord)?;
        if index > target.notes.len() {
            return Err(EditError::OutOfRange(index));
        }
        target.notes.insert(index, note);
        self.assign_ids();
        let inserted = self.chord_mut(chord)?.notes[index].id;
        Ok(Command::RemoveNote { id: inserted })
    }

    fn remove_note(&mut self, id: Id) -> Result<Command, EditError> {
        let (at, index) = match self.found(id)? {
            Located::Note { event, note } => (event, note),
            found => return Err(EditError::WrongKind { id, found }),
        };
        self.refuse_if_spanned(at.part, vec![id])?;

        let Event::Chord(chord) = self.at_mut(at) else {
            unreachable!("located as a chord's note")
        };
        if chord.notes.len() == 1 {
            return Err(EditError::LastNote(id));
        }
        let chord_id = chord.id;
        let note = chord.notes.remove(index);
        Ok(Command::InsertNote {
            chord: chord_id,
            index,
            note,
        })
    }

    fn insert_measure(
        &mut self,
        at: usize,
        measures: Vec<Vec<Measure>>,
    ) -> Result<Command, EditError> {
        if self
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .any(|staff| at > staff.measures.len())
        {
            return Err(EditError::OutOfRange(at));
        }
        self.refuse_if_taken(measures.iter().flatten().flat_map(|measure| {
            std::iter::once(measure.id).chain(
                measure
                    .voices
                    .iter()
                    .flat_map(|voice| &voice.events)
                    .flat_map(Event::ids),
            )
        }))?;
        for (part_index, part) in self.parts.iter_mut().enumerate() {
            for (staff_index, staff) in part.staves.iter_mut().enumerate() {
                let given = measures
                    .get(part_index)
                    .and_then(|staves| staves.get(staff_index))
                    .cloned();
                // What is not supplied is a blank bar, which is what "add a
                // bar here" means; it takes the number of the bar it displaces.
                let measure = given.unwrap_or_else(|| {
                    let number = match staff.measures.get(at) {
                        Some(displaced) => displaced.number,
                        None => staff.measures.last().map_or(1, |last| last.number + 1),
                    };
                    Measure::new(number)
                });
                staff.measures.insert(at, measure);
            }
        }
        self.assign_ids();
        Ok(Command::RemoveMeasure { at })
    }

    fn shift_measure_numbers(
        &mut self,
        from: usize,
        to: usize,
        by: i32,
    ) -> Result<Command, EditError> {
        let undo = by.checked_neg().ok_or(EditError::OutOfRange(from))?;
        if from > to {
            return Err(EditError::OutOfRange(from));
        }
        let staves = || self.parts.iter().flat_map(|part| &part.staves);
        if staves().any(|staff| to > staff.measures.len()) {
            return Err(EditError::OutOfRange(to));
        }
        // Checked before the first write so that a refusal changes nothing.
        for staff in staves() {
            for (index, measure) in staff.measures[from..to].iter().enumerate() {
                if measure.number.checked_add_signed(by).is_none() {
                    return Err(EditError::OutOfRange(from + index));
                }
            }
        }
        for staff in self.parts.iter_mut().flat_map(|part| &mut part.staves) {
            for measure in &mut staff.measures[from..to] {
                measure.number = measure.number.saturating_add_signed(by);
            }
        }
        Ok(Command::ShiftMeasureNumbers { from, to, by: undo })
    }

    /// Refuses an insertion carrying an id the score already has. Insertions
    /// keep the ids they carry so that an undo restores the thing itself, and
    /// that is only sound while nothing else answers to them.
    fn refuse_if_taken(&self, carried: impl IntoIterator<Item = Id>) -> Result<(), EditError> {
        let held: HashSet<Id> = self.ids().collect();
        match carried
            .into_iter()
            .find(|id| id.is_assigned() && held.contains(id))
        {
            Some(id) => Err(EditError::Taken(id)),
            None => Ok(()),
        }
    }

    fn set_parts(
        &mut self,
        order: Vec<Id>,
        mut parts: Vec<Part>,
        groups: Vec<PartGroup>,
    ) -> Result<Command, EditError> {
        if order.is_empty() {
            return Err(EditError::OutOfRange(0));
        }
        if let Some(group) = groups.iter().find(|group| group.end > order.len()) {
            return Err(EditError::OutOfRange(group.end));
        }
        let mut named = HashSet::new();
        for &id in &order {
            if !named.insert(id) {
                return Err(EditError::Taken(id));
            }
            if !parts.iter().chain(&self.parts).any(|part| part.id == id) {
                return Err(EditError::Unknown(id));
            }
        }
        if let Some(part) = parts.iter().find(|part| !named.contains(&part.id)) {
            return Err(EditError::Unknown(part.id));
        }
        // Over the score as it will be: what a part that goes, or one that is
        // replaced, held is free again, so that an inverse fits.
        let kept = self
            .parts
            .iter()
            .filter(|held| named.contains(&held.id) && !parts.iter().any(|new| new.id == held.id));
        let mut held = HashSet::from([self.info.id]);
        let twice = kept
            .chain(&parts)
            .flat_map(Part::ids)
            .chain(groups.iter().map(|group| group.id))
            .find(|&id| id.is_assigned() && !held.insert(id));
        if let Some(id) = twice {
            return Err(EditError::Taken(id));
        }
        for part in &parts {
            let inside: HashSet<Id> = part
                .staves
                .iter()
                .flat_map(|staff| &staff.measures)
                .flat_map(|measure| &measure.voices)
                .flat_map(|voice| &voice.events)
                .flat_map(Event::ids)
                .filter(|id| id.is_assigned())
                .collect();
            let outside = part
                .spanners
                .iter()
                .flat_map(|spanner| [spanner.from, spanner.to])
                .find(|end| !inside.contains(end));
            if let Some(end) = outside {
                return Err(EditError::Unknown(end));
            }
        }

        let was: Vec<Id> = self.parts.iter().map(|part| part.id).collect();
        let mut old = mem::take(&mut self.parts);
        let mut dropped = Vec::new();
        for id in order {
            let had = old.iter().position(|part| part.id == id);
            let had = had.map(|at| old.remove(at));
            match parts.iter().position(|part| part.id == id) {
                Some(at) => {
                    self.parts.push(parts.remove(at));
                    dropped.extend(had);
                }
                None => self.parts.extend(had),
            }
        }
        dropped.extend(old);
        let groups = mem::replace(&mut self.groups, groups);
        // Also moves the counter past the ids that an undo takes out again.
        self.assign_ids();
        Ok(Command::SetParts {
            order: was,
            parts: dropped,
            groups,
        })
    }

    fn set_voices(&mut self, measure: Id, voices: Vec<Voice>) -> Result<Command, EditError> {
        let Located::Measure {
            part,
            staff,
            measure: index,
        } = self.found(measure)?
        else {
            return Err(EditError::WrongKind {
                id: measure,
                found: self.found(measure)?,
            });
        };
        let held = &self.parts[part].staves[staff].measures[index].voices;
        let old: Vec<Id> = held
            .iter()
            .flat_map(|voice| &voice.events)
            .flat_map(Event::ids)
            .collect();
        let carried: Vec<Id> = voices
            .iter()
            .flat_map(|voice| &voice.events)
            .flat_map(Event::ids)
            .filter(|id| id.is_assigned())
            .collect();

        // The bar's own ids are the ones allowed to come back, so they do not
        // count as taken; anything else the score holds does. One id used
        // twice within `voices` would leave two things answering to it.
        let own: HashSet<Id> = old.iter().copied().collect();
        let elsewhere: HashSet<Id> = self.ids().filter(|id| !own.contains(id)).collect();
        let mut seen = HashSet::new();
        if let Some(&id) = carried
            .iter()
            .find(|id| elsewhere.contains(id) || !seen.insert(**id))
        {
            return Err(EditError::Taken(id));
        }
        // A curve may end on an event that is kept, since the id still names it.
        let kept: HashSet<Id> = carried.into_iter().collect();
        self.refuse_if_spanned(
            part,
            old.into_iter().filter(|id| !kept.contains(id)).collect(),
        )?;

        let was = mem::replace(
            &mut self.parts[part].staves[staff].measures[index].voices,
            voices,
        );
        self.assign_ids();
        Ok(Command::SetVoices {
            measure,
            voices: was,
        })
    }

    fn remove_measure(&mut self, at: usize) -> Result<Command, EditError> {
        if self
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .any(|staff| at >= staff.measures.len())
        {
            return Err(EditError::OutOfRange(at));
        }
        for part_index in 0..self.parts.len() {
            let ids: Vec<Id> = self.parts[part_index]
                .staves
                .iter()
                .flat_map(|staff| &staff.measures[at].voices)
                .flat_map(|voice| &voice.events)
                .flat_map(Event::ids)
                .collect();
            self.refuse_if_spanned(part_index, ids)?;
        }
        let measures = self
            .parts
            .iter_mut()
            .map(|part| {
                part.staves
                    .iter_mut()
                    .map(|staff| staff.measures.remove(at))
                    .collect()
            })
            .collect();
        Ok(Command::InsertMeasure { at, measures })
    }

    fn replace_measures(
        &mut self,
        at: usize,
        removed: usize,
        measures: Vec<Vec<Vec<Measure>>>,
        spanners: Vec<Vec<Spanner>>,
    ) -> Result<Command, EditError> {
        let end = at.checked_add(removed).ok_or(EditError::OutOfRange(at))?;
        if self
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .any(|staff| end > staff.measures.len())
        {
            return Err(EditError::OutOfRange(end));
        }
        // One count for every staff: the inverse has only one `removed`.
        let added = measures.iter().flatten().next().map_or(0, Vec::len);
        let shaped = spanners.len() == self.parts.len()
            && measures.len() == self.parts.len()
            && measures.iter().zip(&self.parts).all(|(staves, part)| {
                staves.len() == part.staves.len() && staves.iter().all(|bars| bars.len() == added)
            });
        if !shaped {
            return Err(EditError::OutOfRange(at));
        }

        // The replaced bars' ids and the curves' may come back.
        let leaving: HashSet<Id> = self
            .parts
            .iter()
            .flat_map(|part| {
                let bars = part
                    .staves
                    .iter()
                    .flat_map(|staff| &staff.measures[at..end]);
                part.spanners
                    .iter()
                    .map(|spanner| spanner.id)
                    .chain(bars.flat_map(ids_in_bar))
            })
            .collect();
        let staying: HashSet<Id> = self.ids().filter(|id| !leaving.contains(id)).collect();
        let mut seen = HashSet::new();
        if let Some(id) = measures
            .iter()
            .flatten()
            .flatten()
            .flat_map(ids_in_bar)
            .chain(spanners.iter().flatten().map(|spanner| spanner.id))
            .find(|&id| id.is_assigned() && (staying.contains(&id) || !seen.insert(id)))
        {
            return Err(EditError::Taken(id));
        }
        for ((part, staves), curves) in self.parts.iter().zip(&measures).zip(&spanners) {
            let ends: HashSet<Id> = part
                .staves
                .iter()
                .flat_map(|staff| staff.measures[..at].iter().chain(&staff.measures[end..]))
                .chain(staves.iter().flatten())
                .flat_map(|bar| &bar.voices)
                .flat_map(|voice| &voice.events)
                .flat_map(Event::ids)
                .collect();
            if let Some(id) = curves
                .iter()
                .flat_map(|curve| [curve.from, curve.to])
                .find(|id| !id.is_assigned() || !ends.contains(id))
            {
                return Err(EditError::Unknown(id));
            }
        }

        let measures = self
            .parts
            .iter_mut()
            .zip(measures)
            .map(|(part, staves)| {
                part.staves
                    .iter_mut()
                    .zip(staves)
                    .map(|(staff, bars)| staff.measures.splice(at..end, bars).collect())
                    .collect()
            })
            .collect();
        let spanners = self
            .parts
            .iter_mut()
            .zip(spanners)
            .map(|(part, curves)| mem::replace(&mut part.spanners, curves))
            .collect();
        // Also moves the counter past ids named ahead, which an undo takes out
        // of the score and a redo brings back.
        self.assign_ids();
        Ok(Command::ReplaceMeasures {
            at,
            removed: added,
            measures,
            spanners,
        })
    }

    fn add_spanner(&mut self, spanner: Spanner, at: Option<usize>) -> Result<Command, EditError> {
        self.refuse_if_taken([spanner.id])?;
        let wants = |id: Id, found: Located| match (spanner.kind, found) {
            (SpannerKind::Tie | SpannerKind::Glissando { .. }, Located::Note { event, .. })
            | (
                SpannerKind::Tie | SpannerKind::Glissando { .. },
                Located::GraceNote { event, .. },
            ) => Ok(event.part),
            (SpannerKind::Slur, Located::Chord(event))
            | (SpannerKind::OctaveLine { .. }, Located::Chord(event))
            | (SpannerKind::TrillLine, Located::Chord(event)) => Ok(event.part),
            (_, found) => Err(EditError::WrongKind { id, found }),
        };
        let from = wants(spanner.from, self.found(spanner.from)?)?;
        let to = wants(spanner.to, self.found(spanner.to)?)?;
        if from != to {
            return Err(EditError::CrossesParts {
                from: spanner.from,
                to: spanner.to,
            });
        }
        let at = at.unwrap_or(self.parts[from].spanners.len());
        if at > self.parts[from].spanners.len() {
            return Err(EditError::OutOfRange(at));
        }
        self.parts[from].spanners.insert(at, spanner);
        self.assign_ids();
        let id = self.parts[from].spanners[at].id;
        Ok(Command::RemoveSpanner { id })
    }

    fn remove_spanner(&mut self, id: Id) -> Result<Command, EditError> {
        match self.found(id)? {
            Located::Spanner { part, spanner } => Ok(Command::InsertSpanner {
                at: spanner,
                spanner: self.parts[part].spanners.remove(spanner),
            }),
            found => Err(EditError::WrongKind { id, found }),
        }
    }

    fn event_ids(&self, at: EventAt) -> Vec<Id> {
        self.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice].events[at.event]
            .ids()
    }

    fn refuse_if_spanned(&self, part: usize, ids: Vec<Id>) -> Result<(), EditError> {
        for spanner in &self.parts[part].spanners {
            for &id in &ids {
                if spanner.from == id || spanner.to == id {
                    return Err(EditError::StillSpanned {
                        target: id,
                        spanner: spanner.id,
                    });
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::duration::{Beats, Duration, NoteValue};
    use crate::pitch::Pitch;
    use crate::score::{
        Articulation, Barline, BeamAction, Chord, Clef, Direction, DirectionKind, EndingStop,
        FermataShape, GlissandoLine, Grace, Key, Lyric, LyricAlign, Measure, MeasureAttributes,
        Note, OrnamentKind, Part, PartGroup, Placement, Rest, ScoreInfo, Spanner, SpannerKind,
        Staff, StemDirection, Syllabic, TimeSignature, Transpose, Voice,
    };

    /// One voice holding one event.
    fn voice_of(event: Event) -> Voice {
        let mut voice = Voice::new(1);
        voice.events.push(event);
        voice
    }

    fn measure_of(number: u32, event: Event) -> Measure {
        let mut measure = Measure::new(number);
        measure.voices.push(voice_of(event));
        measure
    }

    fn half(step: Step) -> Event {
        Event::Chord(Chord::single(
            Pitch::new(step, 0, 4),
            Duration::new(NoteValue::Half),
        ))
    }

    /// One part of two staves and two measures. The upper staff opens with a
    /// chord of two notes carrying an ornament, tied across itself; the lower
    /// staff rests throughout.
    ///
    /// Deliberately odd music: every field a command below sets holds a value
    /// of its own here, and a different one from what the command puts there.
    /// With a fixture left at its defaults, a `Set` that answered its type's
    /// default instead of the value it displaced would undo correctly by
    /// accident, and the round-trip test would pass while proving nothing.
    fn score() -> Score {
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Half));
        chord.notes[0].accidental = Some(Accidental::Flat);
        chord.notes[0].head = NoteheadShape::Diamond;
        chord.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
        chord
            .graces
            .push(Grace::single(Pitch::new(Step::B, 0, 3), NoteValue::Eighth));
        chord.stem = StemDirection::Up;
        chord.beams = vec![BeamAction::End];
        chord.flat_beam = true;
        chord.articulations = vec![Articulation::Accent];
        chord.lyrics = vec![Lyric {
            number: 1,
            text: "sing".to_owned(),
            syllabic: Syllabic::Single,
            extend: false,
            align: LyricAlign::Center,
        }];
        chord.tuplet_stop = true;

        let rest = || {
            let mut rest = Rest::new(Duration::new(NoteValue::Half));
            rest.position = Some((Step::G, 4));
            rest.directions = vec![Direction {
                kind: DirectionKind::Words {
                    text: "dolce".to_owned(),
                    italic: true,
                    bold: false,
                    size: None,
                },
                placement: None,
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            }];
            Event::Rest(rest)
        };

        let mut first = measure_of(1, Event::Chord(chord));
        first.attributes = MeasureAttributes {
            clef: Some(Clef::TREBLE),
            key: Some(Key::Fifths(-1)),
            time: Some(TimeSignature::new(4, 4)),
            ..MeasureAttributes::default()
        };
        first.left_barline = Some(Barline::Double);
        first.right_barline = Barline::RepeatEnd;
        first.ending_start = Some(vec![1]);
        first.ending_stop = Some(EndingStop::Open);
        first.repeat_times = Some(2);
        first.multiple_rest = Some(2);

        let mut score = Score {
            info: ScoreInfo {
                title: Some("Before".to_owned()),
                ..ScoreInfo::default()
            },
            parts: vec![Part {
                name: Some("Flute".to_owned()),
                abbreviation: Some("Fl.".to_owned()),
                transpose: Some(Transpose {
                    chromatic: 2,
                    diatonic: 1,
                    octave_change: 0,
                }),
                staves: vec![
                    Staff::new(vec![first, measure_of(2, half(Step::D))]),
                    Staff::new(vec![measure_of(1, rest()), measure_of(2, rest())]),
                ],
                ..Part::default()
            }],
            // One group over the one part, so that a command naming a group has
            // something to name.
            groups: vec![PartGroup {
                first: 0,
                end: 1,
                name: Some("Winds".to_owned()),
                abbreviation: Some("Ww.".to_owned()),
                ..PartGroup::default()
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
            .push(Spanner::new(SpannerKind::Tie, from, to).with_placement(Some(Placement::Below)));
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

    /// Ids the commands below are built from, read out of the fixture.
    struct Named {
        part: Id,
        group: Id,
        measure: Id,
        chord: Id,
        next: Id,
        note: Id,
        rest: Id,
        spanner: Id,
    }

    fn named(score: &Score) -> Named {
        let chord = chord_of(score);
        Named {
            next: match &score.parts[0].staves[0].measures[1].voices[0].events[0] {
                Event::Chord(chord) => chord.id,
                Event::Rest(_) => unreachable!("a chord was put there"),
            },
            part: score.parts[0].id,
            group: score.groups[0].id,
            measure: score.parts[0].staves[0].measures[0].id,
            chord: chord.id,
            note: chord.notes[0].id,
            rest: match &score.parts[0].staves[1].measures[0].voices[0].events[0] {
                Event::Rest(rest) => rest.id,
                Event::Chord(_) => unreachable!("a rest was put there"),
            },
            spanner: score.parts[0].spanners[0].id,
        }
    }

    /// One of every command, against the fixture above.
    ///
    /// A new command belongs here as a row rather than as a test of its own:
    /// what is being asked of all of them is the same question.
    fn every_command(score: &Score) -> Vec<(&'static str, Command)> {
        let at = named(score);
        let new = score.unminted().next().expect("ids do not run out");
        vec![
            (
                "InsertEvent",
                Command::InsertEvent {
                    voice: VoiceRef {
                        measure: at.measure,
                        number: 1,
                    },
                    after: Some(at.chord),
                    event: Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))),
                },
            ),
            (
                "InsertEvent into a voice the measure has not got",
                Command::InsertEvent {
                    voice: VoiceRef {
                        measure: at.measure,
                        number: 2,
                    },
                    after: None,
                    event: Event::Rest(Rest::new(Duration::new(NoteValue::Whole))),
                },
            ),
            ("RemoveEvent", Command::RemoveEvent { id: at.rest }),
            (
                "InsertNote",
                Command::InsertNote {
                    chord: at.chord,
                    index: 1,
                    note: Note::new(Pitch::new(Step::G, 0, 4)),
                },
            ),
            (
                "ReplaceMeasures",
                Command::ReplaceMeasures {
                    at: 0,
                    removed: 2,
                    measures: vec![vec![
                        vec![measure_of(3, half(Step::F))],
                        vec![measure_of(3, half(Step::A))],
                    ]],
                    spanners: vec![Vec::new()],
                },
            ),
            (
                "SetRestPosition",
                Command::SetRestPosition {
                    rest: at.rest,
                    position: Some((Step::D, 5)),
                },
            ),
            (
                "InsertMeasure",
                Command::InsertMeasure {
                    at: 1,
                    measures: Vec::new(),
                },
            ),
            ("RemoveMeasure", Command::RemoveMeasure { at: 1 }),
            (
                "AddSpanner",
                Command::AddSpanner {
                    spanner: Spanner::new(SpannerKind::Slur, at.chord, at.next),
                },
            ),
            (
                "InsertSpanner",
                Command::InsertSpanner {
                    at: 0,
                    spanner: Spanner::new(SpannerKind::Slur, at.chord, at.next),
                },
            ),
            ("RemoveSpanner", Command::RemoveSpanner { id: at.spanner }),
            (
                "SetDuration",
                Command::SetDuration {
                    event: at.chord,
                    duration: Duration::dotted(NoteValue::Quarter, 1),
                },
            ),
            (
                "SetPlacement",
                Command::SetPlacement {
                    note: at.note,
                    placement: NotePlacement::Pitched(Pitch::new(Step::F, 0, 5)),
                },
            ),
            (
                "SetAccidental",
                Command::SetAccidental {
                    note: at.note,
                    accidental: Some(Accidental::Sharp),
                },
            ),
            (
                "SetNotehead",
                Command::SetNotehead {
                    note: at.note,
                    head: NoteheadShape::Cross,
                },
            ),
            (
                "SetStem",
                Command::SetStem {
                    chord: at.chord,
                    stem: StemDirection::Down,
                },
            ),
            (
                "SetBeams",
                Command::SetBeams {
                    chord: at.chord,
                    beams: vec![BeamAction::Begin],
                },
            ),
            (
                "SetFlatBeam",
                Command::SetFlatBeam {
                    chord: at.chord,
                    flat: false,
                },
            ),
            (
                "SetArticulations",
                Command::SetArticulations {
                    chord: at.chord,
                    articulations: vec![Articulation::Staccato],
                },
            ),
            (
                "SetLyrics",
                Command::SetLyrics {
                    chord: at.chord,
                    lyrics: vec![Lyric {
                        number: 1,
                        text: "la".to_owned(),
                        syllabic: Syllabic::Single,
                        extend: false,
                        align: LyricAlign::Center,
                    }],
                },
            ),
            (
                "SetGraces",
                Command::SetGraces {
                    chord: at.chord,
                    graces: Vec::new(),
                },
            ),
            (
                "SetDirections",
                Command::SetDirections {
                    event: at.rest,
                    directions: vec![Direction {
                        kind: DirectionKind::Dynamic("mf".to_owned()),
                        placement: None,
                        source_height: None,
                        offset: Beats::from_integer(0),
                        shift: 0,
                        align: None,
                    }],
                },
            ),
            (
                "SetClefChange",
                Command::SetClefChange {
                    event: at.chord,
                    clef: Some(Clef::BASS),
                },
            ),
            (
                "SetFermata",
                Command::SetFermata {
                    event: at.chord,
                    fermata: Some(Fermata::default()),
                },
            ),
            (
                "SetArpeggio",
                Command::SetArpeggio {
                    chord: at.chord,
                    arpeggio: Some(Arpeggio::Together),
                },
            ),
            (
                "SetTremolo",
                Command::SetTremolo {
                    chord: at.chord,
                    tremolo: Some(Tremolo::single(3)),
                },
            ),
            (
                "SetOrnament",
                Command::SetOrnament {
                    chord: at.chord,
                    ornament: Some(Ornament::new(OrnamentKind::Trill)),
                },
            ),
            (
                "SetTuplet",
                Command::SetTuplet {
                    event: at.chord,
                    start: true,
                    stop: false,
                },
            ),
            (
                "SetFingering",
                Command::SetFingering {
                    note: at.note,
                    fingering: Some(Fingering {
                        text: "3".to_owned(),
                        placement: None,
                    }),
                },
            ),
            (
                "SetCue",
                Command::SetCue {
                    event: at.chord,
                    cue: true,
                    sounds: true,
                },
            ),
            (
                "SetNoteVisible",
                Command::SetNoteVisible {
                    note: at.note,
                    visible: false,
                },
            ),
            (
                "SetRestVisible",
                Command::SetRestVisible {
                    rest: at.rest,
                    visible: false,
                    spaced: true,
                },
            ),
            (
                "SetAttributes",
                Command::SetAttributes {
                    measure: at.measure,
                    attributes: MeasureAttributes {
                        clef: Some(Clef::BASS),
                        key: Some(Key::Fifths(3)),
                        time: Some(TimeSignature::new(6, 8)),
                        ..MeasureAttributes::default()
                    },
                },
            ),
            (
                "SetMeasureNumber",
                Command::SetMeasureNumber {
                    measure: at.measure,
                    number: 12,
                },
            ),
            (
                "ShiftMeasureNumbers",
                Command::ShiftMeasureNumbers {
                    from: 0,
                    to: 2,
                    by: 3,
                },
            ),
            (
                "SetVoices",
                Command::SetVoices {
                    measure: at.measure,
                    voices: {
                        // The tie ends on the first chord, so it has to stay.
                        let mut voices = score.parts[0].staves[0].measures[0].voices.clone();
                        voices.push(voice_of(Event::Rest(Rest::new(Duration::new(
                            NoteValue::Whole,
                        )))));
                        voices[1].number = 2;
                        voices
                    },
                },
            ),
            (
                "SetMeasureLayout",
                Command::SetMeasureLayout {
                    measure: at.measure,
                    system_break: Some(Break::Page),
                    part_break: Some(Break::Never),
                    staff_size: Some(9259),
                },
            ),
            (
                "SetLeftBarline",
                Command::SetLeftBarline {
                    measure: at.measure,
                    barline: Some(Barline::RepeatStart),
                },
            ),
            (
                "SetRightBarline",
                Command::SetRightBarline {
                    measure: at.measure,
                    barline: Barline::Final,
                },
            ),
            (
                "SetEnding",
                Command::SetEnding {
                    measure: at.measure,
                    start: Some(vec![1, 2]),
                    stop: Some(EndingStop::Hooked),
                },
            ),
            (
                "SetRepeatTimes",
                Command::SetRepeatTimes {
                    measure: at.measure,
                    times: Some(3),
                },
            ),
            (
                "SetMultipleRest",
                Command::SetMultipleRest {
                    measure: at.measure,
                    count: Some(4),
                },
            ),
            (
                "SetBarStyle",
                Command::SetBarStyle {
                    measure: at.measure,
                    style: Some(BarStyle::Slashes),
                },
            ),
            (
                "SetSpannerPlacement",
                Command::SetSpannerPlacement {
                    spanner: at.spanner,
                    placement: Some(Placement::Above),
                },
            ),
            (
                "SetTranspose",
                Command::SetTranspose {
                    part: at.part,
                    transpose: Some(Transpose {
                        chromatic: -2,
                        diatonic: -1,
                        octave_change: 0,
                    }),
                },
            ),
            (
                "SetParts",
                Command::SetParts {
                    order: vec![new, at.part],
                    parts: vec![Part {
                        id: new,
                        source_id: "P2".to_owned(),
                        staves: vec![Staff::new(vec![measure_of(
                            1,
                            Event::Rest(Rest::new(Duration::new(NoteValue::Whole))),
                        )])],
                        ..Part::default()
                    }],
                    groups: Vec::new(),
                },
            ),
            (
                "SetPartLabel",
                Command::SetPartLabel {
                    part: at.part,
                    label: PartLabel {
                        name: Some("Clarinet".to_owned()),
                        name_display: Some("Clarinet\nin B♭".to_owned()),
                        print_abbreviation: false,
                        instrument: Some(Instrument::ClarinetBFlat),
                        ..PartLabel::of(&score.parts[0])
                    },
                },
            ),
            (
                "SetGroupNames",
                Command::SetGroupNames {
                    group: at.group,
                    name: Some("Woodwind".to_owned()),
                    abbreviation: Some("Wwd.".to_owned()),
                },
            ),
            (
                "SetInfo",
                Command::SetInfo {
                    info: ScoreInfo {
                        title: Some("A Study".to_owned()),
                        ..ScoreInfo::default()
                    },
                },
            ),
        ]
    }

    fn whole_rest() -> Event {
        Event::Rest(Rest::new(Duration::new(NoteValue::Whole)))
    }

    /// Parts and groups as they are, ids among them, which equality ignores.
    fn exact(score: &Score) -> String {
        format!("{:?}{:?}", score.parts, score.groups)
    }

    /// The fixture with a second and a third part of a rest each, the three in
    /// one group.
    fn three_parts() -> Score {
        let mut score = score();
        for name in ["Oboe", "Cello"] {
            score.parts.push(Part {
                name: Some(name.to_owned()),
                staves: vec![Staff::new(vec![measure_of(1, whole_rest())])],
                ..Part::default()
            });
        }
        score.groups[0].end = 3;
        score.assign_ids();
        score
    }

    /// A part whose own id is named ahead and whose insides are not.
    fn new_part(id: Id) -> Part {
        Part {
            id,
            staves: vec![Staff::new(vec![measure_of(1, whole_rest())])],
            ..Part::default()
        }
    }

    #[test]
    fn set_parts_inverts_ids_included() {
        let mut score = three_parts();
        let before = exact(&score);
        let [flute, oboe, cello] = [0, 1, 2].map(|at| score.parts[at].id);
        let new = score.unminted().next().expect("an id");
        // The oboe goes, a part comes, the cello changes and moves up.
        let changed = Part {
            name: Some("Violoncello".to_owned()),
            ..score.parts[2].clone()
        };
        let inverse = score
            .apply(Command::SetParts {
                order: vec![cello, new, flute],
                parts: vec![changed, new_part(new)],
                groups: Vec::new(),
            })
            .expect("accepted");
        let names: Vec<_> = score.parts.iter().map(|part| part.name.clone()).collect();
        assert_eq!(
            names,
            [
                Some("Violoncello".to_owned()),
                None,
                Some("Flute".to_owned())
            ]
        );
        assert!(score.parts[1].ids().all(Id::is_assigned));
        assert!(score.parts.iter().all(|part| part.id != oboe));
        let after = exact(&score);

        let redo = score.apply(inverse).expect("the inverse fits");
        assert_eq!(exact(&score), before);
        let undo = score.apply(redo).expect("and its own");
        assert_eq!(exact(&score), after);
        score.apply(undo).expect("and again");
        assert_eq!(exact(&score), before);
    }

    #[test]
    fn set_parts_refuses_before_changing() {
        let mut score = three_parts();
        let before = exact(&score);
        let next_id = score.next_id;
        let [flute, oboe, cello] = [0, 1, 2].map(|at| score.parts[at].id);
        let ids = [flute, oboe, cello];
        let new = score.unminted().next().expect("an id");
        let taken = score.parts[1].staves[0].id;
        let elsewhere = score.parts[0].spanners[0].from;
        let group = |end| PartGroup {
            first: 0,
            end,
            ..PartGroup::default()
        };
        let set = |order: &[Id], parts: Vec<Part>, groups: Vec<PartGroup>| Command::SetParts {
            order: order.to_vec(),
            parts,
            groups,
        };
        let mut shared = new_part(new);
        shared.staves[0].id = taken;
        let mut spanned = new_part(new);
        spanned.spanners.push(Spanner::new(
            SpannerKind::Slur,
            elsewhere,
            score.parts[0].spanners[0].to,
        ));

        for (command, refused) in [
            (set(&[], Vec::new(), Vec::new()), EditError::OutOfRange(0)),
            (
                set(&ids, Vec::new(), vec![group(4)]),
                EditError::OutOfRange(4),
            ),
            (
                set(&[flute, new], Vec::new(), Vec::new()),
                EditError::Unknown(new),
            ),
            (
                set(&ids, vec![new_part(new)], Vec::new()),
                EditError::Unknown(new),
            ),
            (
                set(&[flute, flute], Vec::new(), Vec::new()),
                EditError::Taken(flute),
            ),
            (
                set(&[flute, oboe, new], vec![shared], Vec::new()),
                EditError::Taken(taken),
            ),
            (
                set(&[new], vec![spanned], Vec::new()),
                EditError::Unknown(elsewhere),
            ),
        ] {
            assert_eq!(score.apply(command), Err(refused));
            assert_eq!(exact(&score), before);
            assert_eq!(score.next_id, next_id);
        }
    }

    #[test]
    fn set_parts_never_gives_an_id_out_again() {
        let mut score = three_parts();
        let flute = score.parts[0].id;
        let new = score.unminted().next().expect("an id");
        let inverse = score
            .apply(Command::SetParts {
                order: vec![flute, new],
                parts: vec![new_part(new)],
                groups: Vec::new(),
            })
            .expect("accepted");
        let given = score.parts[1].ids().map(Id::number).max().expect("ids");
        score.apply(inverse).expect("undone");
        assert!(score.mint().number() > given);
    }

    #[test]
    fn every_command_is_undone_by_the_inverse_it_answers() {
        let before = score();
        for (name, command) in every_command(&before) {
            let mut edited = before.clone();
            let inverse = edited
                .apply(command)
                .unwrap_or_else(|error| panic!("{name} was refused: {error:?}"));
            edited
                .apply(inverse)
                .unwrap_or_else(|error| panic!("{name}'s inverse was refused: {error:?}"));
            assert_eq!(edited, before, "{name} was not undone");
        }
    }

    #[test]
    fn a_measure_layout_is_undone_to_the_three_values_it_replaced() {
        let mut score = score();
        let measure = score.parts[0].staves[0].measures[0].id;
        let layout = |system_break, part_break, staff_size| Command::SetMeasureLayout {
            measure,
            system_break,
            part_break,
            staff_size,
        };
        let held = layout(Some(Break::System), Some(Break::Page), Some(8000));
        score.apply(held.clone()).expect("applied");

        let changed = layout(Some(Break::Never), None, Some(12000));
        let inverse = score.apply(changed.clone()).expect("applied");
        assert_eq!(inverse, held);
        assert_eq!(score.apply(inverse).expect("undone"), changed);
        let target = &score.parts[0].staves[0].measures[0];
        assert_eq!(
            (target.system_break, target.part_break, target.staff_size),
            (Some(Break::System), Some(Break::Page), Some(8000))
        );
    }

    #[test]
    fn every_command_does_something() {
        let before = score();
        for (name, command) in every_command(&before) {
            let mut edited = before.clone();
            edited
                .apply(command)
                .unwrap_or_else(|error| panic!("{name} was refused: {error:?}"));
            assert_ne!(edited, before, "{name} left the score as it found it");
        }
    }

    #[test]
    fn a_shift_past_the_end_or_below_zero_changes_nothing() {
        let before = score();
        let numbers = |score: &Score| -> Vec<u32> {
            score.parts[0]
                .staves
                .iter()
                .flat_map(|staff| staff.measures.iter().map(|measure| measure.number))
                .collect()
        };
        assert_eq!(numbers(&before), [1, 2, 1, 2]);

        for (command, refused_at) in [
            // Past the end of every staff.
            (
                Command::ShiftMeasureNumbers {
                    from: 0,
                    to: 3,
                    by: 1,
                },
                3,
            ),
            // Below zero, on the first measure written.
            (
                Command::ShiftMeasureNumbers {
                    from: 0,
                    to: 2,
                    by: -2,
                },
                0,
            ),
            // Its inverse could not be written.
            (
                Command::ShiftMeasureNumbers {
                    from: 1,
                    to: 2,
                    by: i32::MIN,
                },
                1,
            ),
            (
                Command::ShiftMeasureNumbers {
                    from: 2,
                    to: 1,
                    by: 1,
                },
                2,
            ),
        ] {
            let mut edited = before.clone();
            let error = edited
                .apply(command.clone())
                .expect_err("the shift should be refused");
            assert_eq!(error, EditError::OutOfRange(refused_at), "{command:?}");
            assert_eq!(edited, before, "{command:?}");
        }

        // Only the last staff holds the number that overflows, so the staves
        // before it would already have moved had the check come after the write.
        let mut edited = before.clone();
        edited.parts[0].staves[1].measures[1].number = u32::MAX;
        let held = edited.clone();
        let error = edited
            .apply(Command::ShiftMeasureNumbers {
                from: 0,
                to: 2,
                by: 1,
            })
            .expect_err("a shift past u32 should be refused");
        assert_eq!(error, EditError::OutOfRange(1));
        assert_eq!(edited, held);
    }

    fn saved(score: &Score) -> String {
        serde_json::to_string(score).expect("a score serialises")
    }

    #[test]
    fn replace_measures_changes_the_number_of_bars() {
        let before = score();
        // The second bar of both staves, for more, fewer and as many bars.
        for count in [3, 0, 1] {
            let mut ahead = before.unminted();
            let mut next = || ahead.next().expect("ids never run out");
            // Two chords named ahead and tied, as a split note is, among
            // things that carry no id.
            let mut upper: Vec<Measure> = (0..count)
                .map(|number| measure_of(2 + number, half(Step::F)))
                .collect();
            let lower: Vec<Measure> = (0..count)
                .map(|number| measure_of(2 + number, half(Step::A)))
                .collect();
            let mut spanners = before.parts[0].spanners.clone();
            let mut named_ahead = Vec::new();
            if count > 1 {
                for bar in &mut upper[..2] {
                    let Event::Chord(chord) = &mut bar.voices[0].events[0] else {
                        unreachable!("a chord was put there")
                    };
                    chord.id = next();
                    chord.notes[0].id = next();
                    named_ahead.extend([chord.id, chord.notes[0].id]);
                }
                spanners.push(Spanner::new(
                    SpannerKind::Tie,
                    named_ahead[1],
                    named_ahead[3],
                ));
            }

            let mut edited = before.clone();
            let inverse = edited
                .apply(Command::ReplaceMeasures {
                    at: 1,
                    removed: 1,
                    measures: vec![vec![upper, lower]],
                    spanners: vec![spanners],
                })
                .unwrap_or_else(|error| panic!("{count} bars were refused: {error}"));

            for staff in &edited.parts[0].staves {
                assert_eq!(staff.measures.len(), 1 + count as usize);
            }
            let ids: Vec<Id> = edited.ids().collect();
            assert!(ids.iter().all(|id| id.is_assigned()));
            assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len());
            assert!(named_ahead.iter().all(|id| ids.contains(id)));

            let after = saved(&edited);
            let redo = edited
                .apply(inverse)
                .unwrap_or_else(|error| panic!("{count} bars were not undone: {error}"));
            assert_eq!(saved(&edited), saved(&before), "{count} bars");
            // The redo still holds the ids, so they are not handed out again.
            let fresh = edited.unminted().next().expect("ids never run out");
            assert!(named_ahead.iter().all(|&id| id.number() < fresh.number()));
            edited
                .apply(redo)
                .unwrap_or_else(|error| panic!("{count} bars were not redone: {error}"));
            assert_eq!(saved(&edited), after, "{count} bars");
        }
    }

    #[test]
    fn replace_measures_refuses_before_changing() {
        let before = score();
        let at = named(&before);
        let fresh = before.unminted().next().expect("ids never run out");
        let spanners = before.parts[0].spanners.clone();
        let bars = |upper: Vec<Measure>, lower: Vec<Measure>| vec![vec![upper, lower]];
        let bar = || measure_of(2, half(Step::F));
        let bar_with = |id: Id| {
            let mut bar = bar();
            bar.id = id;
            bar
        };
        let replace = |at: usize, removed: usize, measures, spanners| Command::ReplaceMeasures {
            at,
            removed,
            measures,
            spanners,
        };
        // The fault is on the last staff wherever it can be, so that a write
        // made as the checks go would show.
        let second =
            |lower: Measure| replace(1, 1, bars(vec![bar()], vec![lower]), vec![spanners.clone()]);
        let good = || bars(vec![bar()], vec![bar()]);
        let mut short = before.clone();
        short.parts[0].staves[1].measures.pop();
        let mut curve = spanners[0];
        curve.id = fresh;

        for (score, command, expected) in [
            (
                &before,
                replace(1, 2, good(), vec![spanners.clone()]),
                EditError::OutOfRange(3),
            ),
            (
                &before,
                replace(1, usize::MAX, good(), vec![spanners.clone()]),
                EditError::OutOfRange(1),
            ),
            // Past the end of one staff only.
            (
                &short,
                replace(1, 1, good(), vec![spanners.clone()]),
                EditError::OutOfRange(2),
            ),
            (
                &before,
                replace(1, 1, Vec::new(), vec![spanners.clone()]),
                EditError::OutOfRange(1),
            ),
            (
                &before,
                replace(1, 1, vec![vec![vec![bar()]]], vec![spanners.clone()]),
                EditError::OutOfRange(1),
            ),
            (
                &before,
                replace(
                    1,
                    1,
                    bars(vec![bar()], vec![bar(), bar()]),
                    vec![spanners.clone()],
                ),
                EditError::OutOfRange(1),
            ),
            (
                &before,
                replace(1, 1, good(), Vec::new()),
                EditError::OutOfRange(1),
            ),
            // Held by a kept bar, by a part, and twice by what comes in.
            (
                &before,
                second(bar_with(at.measure)),
                EditError::Taken(at.measure),
            ),
            (
                &before,
                second(bar_with(at.part)),
                EditError::Taken(at.part),
            ),
            (
                &before,
                replace(
                    1,
                    1,
                    bars(vec![bar_with(fresh)], vec![bar_with(fresh)]),
                    vec![spanners.clone()],
                ),
                EditError::Taken(fresh),
            ),
            (
                &before,
                replace(1, 1, good(), vec![vec![curve, curve]]),
                EditError::Taken(fresh),
            ),
            // The tie's ends go out with their bar and do not come back.
            (
                &before,
                replace(0, 1, good(), vec![spanners.clone()]),
                EditError::Unknown(spanners[0].from),
            ),
        ] {
            let mut edited = score.clone();
            let error = edited
                .apply(command.clone())
                .expect_err("this should be refused");
            assert_eq!(error, expected, "{command:?}");
            assert_eq!(saved(&edited), saved(score), "{command:?}");
        }
    }

    #[test]
    fn set_voices_refuses_a_spanned_event_and_a_taken_id() {
        let before = score();
        let at = named(&before);
        let fresh = before.unminted().next().expect("ids never run out");
        let rest_with = |id: Id| {
            let mut rest = Rest::new(Duration::new(NoteValue::Whole));
            rest.id = id;
            voice_of(Event::Rest(rest))
        };
        let refused = |voices: Vec<Voice>| {
            let mut score = before.clone();
            let error = score
                .apply(Command::SetVoices {
                    measure: at.measure,
                    voices,
                })
                .expect_err("this should be refused");
            assert_eq!(score, before, "a refusal changed the score");
            error
        };

        assert_eq!(
            refused(Vec::new()),
            EditError::StillSpanned {
                target: at.note,
                spanner: at.spanner,
            }
        );
        // Held by the next bar, by a part, and by the bar itself.
        for taken in [at.next, at.part, at.measure] {
            assert_eq!(refused(vec![rest_with(taken)]), EditError::Taken(taken));
        }
        // Twice within the new voices themselves.
        let mut twice = rest_with(fresh);
        twice.events.extend(rest_with(fresh).events);
        assert_eq!(refused(vec![twice]), EditError::Taken(fresh));
        let mut other = rest_with(fresh);
        other.number = 2;
        assert_eq!(
            refused(vec![rest_with(fresh), other]),
            EditError::Taken(fresh)
        );
    }

    #[test]
    fn set_voices_may_keep_the_bars_own_ids() {
        let before = score();
        let at = named(&before);
        // The chord the tie ends on stays, so the tie stays; what carries no
        // id is given one.
        let mut voices = before.parts[0].staves[0].measures[0].voices.clone();
        voices[0]
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
        let mut after = before.clone();
        let inverse = after
            .apply(Command::SetVoices {
                measure: at.measure,
                voices,
            })
            .expect("the bar's own ids are not taken");

        let held = &after.parts[0].staves[0].measures[0].voices[0].events;
        assert_eq!(held[0].id(), at.chord);
        assert!(held[1].id().is_assigned());
        let ids: Vec<Id> = after.ids().filter(|id| id.is_assigned()).collect();
        assert_eq!(
            ids.len(),
            ids.iter().collect::<HashSet<_>>().len(),
            "an id is answered to twice"
        );
        assert_eq!(after.parts[0].spanners, before.parts[0].spanners);

        after.apply(inverse).expect("the undo is accepted");
        assert_eq!(after, before);
    }

    #[test]
    fn a_failed_batch_leaves_the_score_as_it_found_it() {
        let before = score();
        let at = named(&before);
        let mut edited = before.clone();

        // The second command names a chord where it wants a note, so the batch
        // cannot finish and the first must be taken back.
        let refused = edited.apply_all(vec![
            Command::SetMeasureNumber {
                measure: at.measure,
                number: 9,
            },
            Command::SetNotehead {
                note: at.chord,
                head: NoteheadShape::Cross,
            },
        ]);
        // The refusal says which of the batch it stumbled on as well as what
        // was wrong with it: a gesture over a selection is as long as the
        // selection, and an id alone does not say where in it to look.
        let Err(EditError::InBatch { index, cause }) = refused else {
            panic!("the batch should have been refused with its position");
        };
        assert_eq!(index, 1);
        assert!(matches!(*cause, EditError::WrongKind { .. }));
        assert_eq!(edited, before);
    }

    #[test]
    fn a_batch_is_undone_by_its_inverses_in_the_order_they_come_back() {
        let before = score();
        let at = named(&before);
        let mut edited = before.clone();

        // Deleting a slurred chord is the curve's removal and the chord's, in
        // that order: the chord cannot go while the curve still ends on it.
        let inverses = edited
            .apply_all(vec![
                Command::RemoveSpanner { id: at.spanner },
                Command::RemoveEvent { id: at.chord },
            ])
            .expect("the batch should apply");
        assert_ne!(edited, before);

        for inverse in inverses {
            edited.apply(inverse).expect("the inverse should apply");
        }
        assert_eq!(edited, before);
    }

    #[test]
    fn undoing_removals_leaves_the_curves_listed_as_they_were() {
        let mut score = score();
        let at = named(&score);
        for kind in [SpannerKind::Slur, SpannerKind::TrillLine, SpannerKind::Slur] {
            score
                .apply(Command::AddSpanner {
                    spanner: Spanner::new(kind, at.chord, at.next),
                })
                .expect("the curve goes on");
        }
        let ids = |score: &Score| -> Vec<Id> {
            score.parts[0]
                .spanners
                .iter()
                .map(|spanner| spanner.id)
                .collect()
        };
        let before = ids(&score);

        // Two that are not neighbours, the first of the list among them.
        let inverses = score
            .apply_all(vec![
                Command::RemoveSpanner { id: before[0] },
                Command::RemoveSpanner { id: before[2] },
            ])
            .expect("the batch should apply");
        let redo = score
            .apply_all(inverses)
            .expect("the inverses should apply");
        assert_eq!(ids(&score), before);

        let inverses = score.apply_all(redo).expect("the redo should apply");
        assert_eq!(ids(&score), [before[1], before[3]]);
        score.apply_all(inverses).expect("and be undone again");
        assert_eq!(ids(&score), before);
    }

    #[test]
    fn a_curve_cannot_go_past_the_end_of_the_list() {
        let mut score = score();
        let at = named(&score);
        let before = score.clone();
        let refused = score.apply(Command::InsertSpanner {
            at: 2,
            spanner: Spanner::new(SpannerKind::Slur, at.chord, at.next),
        });
        assert_eq!(refused, Err(EditError::OutOfRange(2)));
        assert_eq!(score, before);
    }

    #[test]
    fn undoing_a_curve_and_the_chord_it_held_leaves_the_curve_attached() {
        let mut score = score();
        let at = named(&score);
        let (from, to) = {
            let spanner = &score.parts[0].spanners[0];
            (spanner.from, spanner.to)
        };

        let inverses = score
            .apply_all(vec![
                Command::RemoveSpanner { id: at.spanner },
                Command::RemoveEvent { id: at.chord },
            ])
            .expect("the batch should apply");
        for inverse in inverses {
            score.apply(inverse).expect("the inverse should apply");
        }

        // Equality alone would not catch this: a part compares its curves by
        // where their ends sit, and two ends that resolve to nothing resolve
        // to nothing alike.
        assert!(
            score.locate(from).is_some() && score.locate(to).is_some(),
            "the restored curve is hanging on notes that are no longer there"
        );
    }

    #[test]
    fn undoing_a_measure_removal_restores_the_measures_and_not_copies() {
        let mut score = score();
        let ids: Vec<Id> = score.parts[0]
            .staves
            .iter()
            .map(|staff| staff.measures[1].id)
            .collect();

        let inverse = score
            .apply(Command::RemoveMeasure { at: 1 })
            .expect("nothing spans the second measure");
        assert!(ids.iter().all(|id| score.locate(*id).is_none()));

        score.apply(inverse).expect("the inverse should apply");
        for id in ids {
            assert!(
                matches!(score.locate(id), Some(Located::Measure { measure: 1, .. })),
                "a measure came back as a fresh one, so a selection lost it"
            );
        }
    }

    #[test]
    fn a_chord_a_curve_still_ends_on_cannot_be_removed() {
        let mut score = score();
        let at = named(&score);
        assert_eq!(
            score.apply(Command::RemoveEvent { id: at.chord }),
            Err(EditError::StillSpanned {
                target: at.note,
                spanner: at.spanner
            })
        );
    }

    #[test]
    fn the_last_note_of_a_chord_cannot_be_removed() {
        let mut score = score();
        let rest = named(&score).rest;
        // The lower staff's rest is turned into a chord of one note, which is
        // then the only thing holding that chord together.
        let single = Chord::single(Pitch::new(Step::A, 0, 3), Duration::new(NoteValue::Half));
        let inverse = score
            .apply(Command::RemoveEvent { id: rest })
            .expect("the rest is not spanned");
        let Command::InsertEvent { voice, after, .. } = inverse else {
            unreachable!("removing an event undoes as an insertion")
        };
        score
            .apply(Command::InsertEvent {
                voice,
                after,
                event: Event::Chord(single),
            })
            .expect("the chord should go in");

        let only = match &score.parts[0].staves[1].measures[0].voices[0].events[0] {
            Event::Chord(chord) => chord.notes[0].id,
            Event::Rest(_) => unreachable!("a chord was just put there"),
        };
        assert_eq!(
            score.apply(Command::RemoveNote { id: only }),
            Err(EditError::LastNote(only))
        );
    }

    #[test]
    fn undoing_a_removal_restores_the_thing_and_not_a_copy_of_it() {
        let mut score = score();
        let rest = named(&score).rest;
        let inverse = score
            .apply(Command::RemoveEvent { id: rest })
            .expect("removable");
        assert_eq!(score.locate(rest), None);

        score.apply(inverse).expect("the inverse should apply");
        assert!(
            score.locate(rest).is_some(),
            "the id a selection was holding stopped naming anything"
        );
    }

    #[test]
    fn a_spanner_cannot_reach_between_two_parts() {
        let mut score = score();
        let here = named(&score).chord;
        score.parts.push(Part {
            staves: vec![Staff::new(vec![{
                let mut measure = Measure::new(1);
                let mut voice = Voice::new(1);
                voice.events.push(Event::Chord(Chord::single(
                    Pitch::new(Step::D, 0, 4),
                    Duration::new(NoteValue::Half),
                )));
                measure.voices.push(voice);
                measure
            }])],
            ..Part::default()
        });
        score.assign_ids();
        let there = match &score.parts[1].staves[0].measures[0].voices[0].events[0] {
            Event::Chord(chord) => chord.id,
            Event::Rest(_) => unreachable!("a chord was put there"),
        };
        assert_eq!(
            score.apply(Command::AddSpanner {
                spanner: Spanner::new(SpannerKind::Slur, here, there),
            }),
            Err(EditError::CrossesParts {
                from: here,
                to: there
            })
        );
    }

    #[test]
    fn a_glissando_joins_two_notes() {
        let mut score = score();
        let at = named(&score);
        let next_note = match &score.parts[0].staves[0].measures[1].voices[0].events[0] {
            Event::Chord(chord) => chord.notes[0].id,
            Event::Rest(_) => unreachable!("a chord was put there"),
        };
        let kind = SpannerKind::Glissando {
            line: GlissandoLine::Wavy,
        };
        let inverse = score
            .apply(Command::AddSpanner {
                spanner: Spanner::new(kind, at.note, next_note),
            })
            .expect("a glissando may join two notes");
        let added = score.parts[0]
            .spanners
            .last()
            .expect("the spanner was added");
        assert_eq!(
            (added.kind, added.from, added.to),
            (kind, at.note, next_note)
        );
        // Its inverse takes it away again.
        score.apply(inverse).expect("the inverse should apply");
        assert!(
            score.parts[0]
                .spanners
                .iter()
                .all(|spanner| spanner.kind != kind)
        );
    }

    #[test]
    fn a_glissando_cannot_join_two_chords() {
        let mut score = score();
        let at = named(&score);
        assert_eq!(
            score.apply(Command::AddSpanner {
                spanner: Spanner::new(
                    SpannerKind::Glissando {
                        line: GlissandoLine::Straight
                    },
                    at.chord,
                    at.next,
                ),
            }),
            Err(EditError::WrongKind {
                id: at.chord,
                found: Located::Chord(upper(0)),
            })
        );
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
    fn the_things_drawn_against_no_event_are_found_too() {
        // A staff line, a brace and the title are drawn like anything else, so
        // a click on one has to land somewhere. Each is a place `locate` can
        // reach rather than a gap in what an id can name.
        let mut score = score();
        score.groups.push(PartGroup {
            first: 0,
            end: 1,
            ..PartGroup::default()
        });
        score.assign_ids();

        assert_eq!(score.locate(score.info.id), Some(Located::Info));
        assert_eq!(
            score.locate(score.parts[0].staves[1].id),
            Some(Located::Staff { part: 0, staff: 1 })
        );
        assert_eq!(
            score.locate(score.groups[0].id),
            Some(Located::Group { group: 0 })
        );
    }

    #[test]
    fn retitling_leaves_the_title_block_the_same_thing() {
        // The words change; what a selection or an undo record is holding does
        // not. A caller builds the replacement without a score to hand, so the
        // id it carries is whatever `ScoreInfo::default` gave it.
        let mut score = score();
        score.assign_ids();
        let was = score.info.id;

        let undo = score
            .apply(Command::SetInfo {
                info: ScoreInfo {
                    title: Some("A Study".to_owned()),
                    ..ScoreInfo::default()
                },
            })
            .expect("the title should be settable");
        assert_eq!(score.info.id, was);
        assert_eq!(score.info.title.as_deref(), Some("A Study"));

        score.apply(undo).expect("the undo should apply");
        assert_eq!(score.info.id, was);
    }

    #[test]
    fn a_refusal_says_which_id_and_what_was_wrong_with_it() {
        // It crosses a boundary the variants themselves do not, so the words
        // are the whole of what the far side gets.
        let mut score = score();
        score.assign_ids();
        let measure = score.parts[0].staves[0].measures[0].id;

        let refused = score
            .apply(Command::SetAccidental {
                note: measure,
                accidental: None,
            })
            .expect_err("a measure is not a note");
        let said = refused.to_string();
        assert!(
            said.contains(&measure.number().to_string()),
            "the refusal does not name the id: {said}"
        );
        assert!(
            said.contains("a measure"),
            "the refusal does not say what was found: {said}"
        );

        let missing = score.mint();
        assert_eq!(
            score
                .apply(Command::SetAccidental {
                    note: missing,
                    accidental: None,
                })
                .expect_err("nothing answers to it")
                .to_string(),
            format!("nothing answers to id {}", missing.number())
        );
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

    #[test]
    fn an_event_carrying_an_id_the_score_has_is_refused() {
        let mut score = score();
        let rest = named(&score).rest;
        let lower = &score.parts[0].staves[1].measures[0];
        let voice = VoiceRef {
            measure: lower.id,
            number: lower.voices[0].number,
        };
        let copy = lower.voices[0].events[0].clone();
        let before = score.clone();

        assert_eq!(
            score.apply(Command::InsertEvent {
                voice,
                after: Some(rest),
                event: copy,
            }),
            Err(EditError::Taken(rest))
        );
        assert_eq!(score, before, "a refused insert changed the score");
    }

    #[test]
    fn a_measure_or_spanner_carrying_a_taken_id_is_refused() {
        let mut score = score();
        let at = named(&score);
        let copies: Vec<Measure> = score.parts[0]
            .staves
            .iter()
            .map(|staff| staff.measures[1].clone())
            .collect();
        let first = copies[0].id;
        assert_eq!(
            score.apply(Command::InsertMeasure {
                at: 2,
                measures: vec![copies],
            }),
            Err(EditError::Taken(first))
        );

        let spanner = score.parts[0].spanners[0];
        assert_eq!(
            score.apply(Command::AddSpanner { spanner }),
            Err(EditError::Taken(at.spanner))
        );
        assert_eq!(
            EditError::Taken(at.spanner).to_string(),
            format!(
                "id {} already names something in the score",
                at.spanner.number()
            )
        );
    }

    #[test]
    fn set_graces_moves_the_id_counter() {
        let mut score = score();
        let chord = chord_of(&score).id;
        let mut ids = score.unminted();
        let mut grace = Grace::single(Pitch::new(Step::D, 0, 4), NoteValue::Eighth);
        grace.id = ids.next().expect("an id");
        grace.notes[0].id = ids.next().expect("an id");
        let largest = grace.notes[0].id;

        let inverse = score
            .apply(Command::SetGraces {
                chord,
                graces: vec![grace],
            })
            .expect("a chord takes graces");
        score.apply(inverse).expect("and gives them back");

        let next = score.unminted().next().expect("an id");
        assert!(next > largest, "{next:?} was handed out already");
    }

    #[test]
    fn unminted_ids_are_kept_by_the_insert_carrying_them() {
        let mut score = score();
        let rest = named(&score).rest;
        let lower = &score.parts[0].staves[1].measures[0];
        let voice = VoiceRef {
            measure: lower.id,
            number: lower.voices[0].number,
        };
        let mut chord = Chord::single(Pitch::new(Step::G, 0, 3), Duration::new(NoteValue::Half));
        chord.notes.push(Note::new(Pitch::new(Step::B, 0, 3)));
        let mut unminted = score.unminted();
        chord.id = unminted.next().expect("endless");
        for note in &mut chord.notes {
            note.id = unminted.next().expect("endless");
        }
        let event = Event::Chord(chord);
        let carried = event.ids();

        let inverse = score
            .apply(Command::InsertEvent {
                voice,
                after: Some(rest),
                event,
            })
            .expect("fresh ids are not taken");
        assert_eq!(inverse, Command::RemoveEvent { id: carried[0] });
        for id in &carried {
            assert!(
                score.locate(*id).is_some(),
                "id {} was not kept",
                id.number()
            );
        }

        let later = score.mint();
        assert!(carried.iter().all(|id| later > *id));
        let mut all = score.ids().collect::<Vec<_>>();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count, "two things answer to one id");
    }

    #[test]
    fn set_clef_change_inverts() {
        let mut score = score();
        let at = named(&score);
        let clef_change = |score: &Score| -> Option<Clef> {
            match score.locate(at.chord) {
                Some(Located::Chord(pos)) => match score.event(pos) {
                    Some(Event::Chord(chord)) => chord.clef_change,
                    _ => unreachable!("a chord was put there"),
                },
                _ => unreachable!("the chord is still there"),
            }
        };
        assert_eq!(clef_change(&score), None);

        let inverse = score
            .apply(Command::SetClefChange {
                event: at.chord,
                clef: Some(Clef::BASS),
            })
            .expect("a chord takes a clef change");
        assert_eq!(clef_change(&score), Some(Clef::BASS));

        score.apply(inverse).expect("the inverse applies");
        assert_eq!(clef_change(&score), None);

        let refused = score.apply(Command::SetClefChange {
            event: at.note,
            clef: Some(Clef::TREBLE),
        });
        assert!(matches!(refused, Err(EditError::WrongKind { .. })));
    }

    #[test]
    fn flat_beam_command_undoes() {
        let mut score = score();
        let chord = named(&score).chord;
        let before = score.clone();
        let inverse = score
            .apply(Command::SetFlatBeam { chord, flat: false })
            .expect("a chord takes it");
        assert!(!chord_of(&score).flat_beam);
        score.apply(inverse).expect("the inverse applies");
        assert_eq!(score, before);
    }

    #[test]
    fn set_cue_undo_restores_a_sounding_cue() {
        let mut score = score();
        let at = named(&score);
        let sounding = |score: &Score| {
            let chord = chord_of(score);
            (chord.cue, chord.cue_sounds)
        };
        score
            .apply(Command::SetCue {
                event: at.chord,
                cue: true,
                sounds: true,
            })
            .expect("a chord takes a cue");
        assert_eq!(sounding(&score), (true, true));

        let before = score.clone();
        let inverse = score
            .apply(Command::SetCue {
                event: at.chord,
                cue: false,
                sounds: false,
            })
            .expect("a chord takes a cue");
        assert_eq!(sounding(&score), (false, false));
        score.apply(inverse).expect("the inverse applies");
        assert_eq!(score, before);
    }

    #[test]
    fn set_cue_on_a_rest_answers_silent() {
        let mut score = score();
        let at = named(&score);
        let inverse = score
            .apply(Command::SetCue {
                event: at.rest,
                cue: true,
                sounds: true,
            })
            .expect("a rest takes a cue");
        assert_eq!(
            inverse,
            Command::SetCue {
                event: at.rest,
                cue: false,
                sounds: false,
            }
        );
    }

    #[test]
    fn set_fingering_refuses_a_chord_id() {
        let mut score = score();
        let at = named(&score);
        let finger = Some(Fingering {
            text: "2".to_owned(),
            placement: Some(Placement::Below),
        });

        let inverse = score
            .apply(Command::SetFingering {
                note: at.note,
                fingering: finger.clone(),
            })
            .expect("a note takes a fingering");
        assert_eq!(chord_of(&score).notes[0].fingering, finger);
        score.apply(inverse).expect("the inverse applies");
        assert_eq!(chord_of(&score).notes[0].fingering, None);

        for id in [at.chord, at.rest] {
            let refused = score.apply(Command::SetFingering {
                note: id,
                fingering: finger.clone(),
            });
            assert!(matches!(refused, Err(EditError::WrongKind { .. })));
        }
    }

    #[test]
    fn set_fermata_inverts() {
        // A fermata sits on a chord or a rest, so both are exercised here
        // rather than in `every_command`, which only ever touches the chord.
        let mut score = score();
        let at = named(&score);
        let fermata_of = |score: &Score, event: Id| -> Option<Fermata> {
            match score.locate(event) {
                Some(Located::Chord(pos) | Located::Rest(pos)) => {
                    score.event(pos).and_then(Event::fermata)
                }
                _ => unreachable!("the event is still there"),
            }
        };
        let mark = Fermata {
            shape: FermataShape::Long,
            placement: Some(Placement::Below),
        };

        let inverse = score
            .apply(Command::SetFermata {
                event: at.chord,
                fermata: Some(mark),
            })
            .expect("a chord takes a fermata");
        assert_eq!(fermata_of(&score, at.chord), Some(mark));
        score.apply(inverse).expect("the inverse applies");
        assert_eq!(fermata_of(&score, at.chord), None);

        let inverse = score
            .apply(Command::SetFermata {
                event: at.rest,
                fermata: Some(mark),
            })
            .expect("a rest takes a fermata");
        assert_eq!(fermata_of(&score, at.rest), Some(mark));
        score.apply(inverse).expect("the inverse applies");
        assert_eq!(fermata_of(&score, at.rest), None);

        let refused = score.apply(Command::SetFermata {
            event: at.note,
            fermata: Some(mark),
        });
        assert!(matches!(refused, Err(EditError::WrongKind { .. })));
    }

    #[test]
    fn set_arpeggio_inverts() {
        let mut score = score();
        let at = named(&score);
        let roll = Arpeggio::Rolled { direction: None };

        let inverse = score
            .apply(Command::SetArpeggio {
                chord: at.chord,
                arpeggio: Some(roll),
            })
            .expect("a chord takes an arpeggio");
        assert_eq!(chord_of(&score).arpeggio, Some(roll));
        score.apply(inverse).expect("the inverse applies");
        assert_eq!(chord_of(&score).arpeggio, None);

        let refused = score.apply(Command::SetArpeggio {
            chord: at.rest,
            arpeggio: Some(roll),
        });
        assert!(matches!(refused, Err(EditError::WrongKind { .. })));

        let refused = score.apply(Command::SetArpeggio {
            chord: at.note,
            arpeggio: Some(roll),
        });
        assert!(matches!(refused, Err(EditError::WrongKind { .. })));
    }

    #[test]
    fn set_ornament_inverts() {
        let mut score = score();
        let at = named(&score);
        let mark = Ornament::new(OrnamentKind::Turn);

        let inverse = score
            .apply(Command::SetOrnament {
                chord: at.chord,
                ornament: Some(mark),
            })
            .expect("a chord takes an ornament");
        assert_eq!(chord_of(&score).ornament, Some(mark));
        score.apply(inverse).expect("the inverse applies");
        assert_eq!(chord_of(&score).ornament, None);

        let refused = score.apply(Command::SetOrnament {
            chord: at.rest,
            ornament: Some(mark),
        });
        assert!(matches!(refused, Err(EditError::WrongKind { .. })));

        let refused = score.apply(Command::SetOrnament {
            chord: at.note,
            ornament: Some(mark),
        });
        assert!(matches!(refused, Err(EditError::WrongKind { .. })));
    }

    #[test]
    fn set_tremolo_inverts() {
        let mut score = score();
        let at = named(&score);
        let tremolo = Tremolo::single(4);

        let inverse = score
            .apply(Command::SetTremolo {
                chord: at.chord,
                tremolo: Some(tremolo),
            })
            .expect("a chord takes a tremolo");
        assert_eq!(chord_of(&score).tremolo, Some(tremolo));
        score.apply(inverse).expect("the inverse applies");
        assert_eq!(chord_of(&score).tremolo, None);

        let refused = score.apply(Command::SetTremolo {
            chord: at.rest,
            tremolo: Some(tremolo),
        });
        assert!(matches!(refused, Err(EditError::WrongKind { .. })));

        let refused = score.apply(Command::SetTremolo {
            chord: at.note,
            tremolo: Some(tremolo),
        });
        assert!(matches!(refused, Err(EditError::WrongKind { .. })));
    }
}
