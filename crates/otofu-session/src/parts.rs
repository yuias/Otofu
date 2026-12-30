//! The parts of a score, changed on a copy of it. An edit is planned here, by
//! the editors and by the text form, and [`between`] makes of the two scores the
//! one command that carries it out.
//!
//! What the score says over all its parts is read from the top staff, so it goes
//! where the top goes.

pub mod rules;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::slice;

use otofu_document::{Document, kept_layouts, kept_sounds};
use otofu_engrave::Parts;
use otofu_model::score::{host_rank, is_for_the_score, is_sign_words, is_tempo_words};
use otofu_model::{
    Accidental, Barline, BeamAction, Beats, Clef, ClefShape, Command, Direction, DirectionKind,
    Duration, Event, Id, Instrument, InstrumentSwitch, Key, Measure, MeasureAttributes,
    NameLanguage, Note, NotePlacement, Part, PartGroup, PartLabel, QuarterForm, Rest, Score,
    SpannerKind, Staff, StemDirection, TimeSignature, Transpose, Voice,
};
use serde::{Deserialize, Serialize};

use crate::bars::{cut_ties, places, plays};
use crate::change::{split_rests_in, state_keys};
use crate::keys::notes_of;
use crate::switches::crosses;
use crate::{BarRange, Changed, Pitches, Session};

/// A part and staff, counted from 0.
type StaffAt = (usize, usize);

/// The bars, counted from 0, whose tempo, rehearsal mark or sign found no note
/// or rest to stand on, and is gone.
pub type Homeless = Vec<usize>;

/// A part to be put in.
#[derive(Debug, Clone)]
pub struct NewPart {
    /// [`Instrument::TrebleStaff`] and [`Instrument::BassStaff`] are choices
    /// only, which the part does not hold.
    pub instrument: Option<Instrument>,
    /// Where empty, the first of `P1`, `P2` and so on that no part has.
    pub source_id: String,
    pub name: Option<String>,
    pub short: Option<String>,
    /// One for each staff, from the top.
    pub clefs: Vec<Clef>,
    pub transpose: Option<Transpose>,
}

/// What putting a part in came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutIn {
    /// The bars, counted from 0, in which the new part rests for less than the
    /// metre, as the others do.
    pub short: Vec<usize>,
    pub homeless: Homeless,
}

/// Why the parts were left as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartRefusal {
    /// A score keeps one part at least.
    LastPart,
    /// A part with notes does not change to or from drums.
    Drums,
    /// There is no such part.
    Gone,
}

/// What giving a part another number of staves came to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parted {
    /// The staves, counted from 0 as they were, that are now parts of their
    /// own, which stand below the part in this order.
    pub split: Vec<usize>,
    /// The staves that held nothing but rests and are gone.
    pub dropped: Vec<usize>,
    /// The curves taken away, their ends being on staves that parted.
    pub curves: usize,
    /// Whether notes drawn on another staff are drawn on their own again,
    /// that staff not being one of their part any more.
    pub returned: bool,
    /// The bars, counted from 0, in which the added staves rest for less than
    /// the metre, as the others do.
    pub short: Vec<usize>,
    pub homeless: Homeless,
}

/// What a change of instrument came to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstrumentChange {
    /// The octaves the notes moved by to lie within the new instrument.
    pub octaves: i8,
    pub parted: Parted,
}

/// One change of the parts, as an editor asks for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartEdit {
    /// A part of rests at its place in the order of the score; where the parts
    /// stand in no order that tells one, below the part `below`, else last.
    Add {
        instrument: Instrument,
        below: Option<Id>,
    },
    Remove {
        part: Id,
    },
    /// `to`: the place it has afterwards, from 0; past the last is the last.
    Move {
        part: Id,
        to: usize,
    },
    Change {
        part: Id,
        instrument: Instrument,
    },
    /// What the part's two fields read now. One that reads as it did keeps its
    /// printed form; `None` or an empty text takes the name off.
    Rename {
        part: Id,
        name: Option<String>,
        short: Option<String>,
    },
    /// One of the part's two fields was entered reading what it did, `short`
    /// for the short name: it is printed where the source hid it.
    Print {
        part: Id,
        short: bool,
    },
    /// The bars of `bars` are given to `instrument`, in the part of the top
    /// selected staff, on all its staves: see [`play`]. One bar goes on to the
    /// part's next change of instrument, or to the end.
    PlayBars {
        bars: BarRange,
        instrument: Instrument,
    },
    /// Another instrument for the stretch that starts at `measure`, a measure of
    /// the part's first staff that states a change.
    PlaySwitch {
        part: Id,
        measure: Id,
        instrument: Instrument,
    },
    /// Takes that change off: see [`drop_switch`].
    DropSwitch {
        part: Id,
        measure: Id,
    },
}

/// What a [`PartEdit`] came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PartsDone {
    pub changed: Changed,
    /// The part to select: the one added, moved, changed or renamed, or the one
    /// that now stands where the removed one did.
    pub part: Option<Id>,
    /// The octaves the notes of a changed part moved by.
    pub octaves: i8,
    /// Where only some bars of the part may have changed, what plays them now,
    /// which a message names rather than the part.
    pub instrument: Option<Instrument>,
    /// Whether curves between staves that parted were taken away.
    pub parted: bool,
    /// The numbers of the bars whose tempo, rehearsal mark or sign found no
    /// place to stand, and is gone: see [`Homeless`].
    pub homeless: Vec<u32>,
}

/// A part as a list of them shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartRow {
    pub id: Id,
    /// What a message calls the part: its name on one line, with that of its
    /// group where its own is only a number. Empty where it has none.
    pub label: String,
    /// What the field of each name reads, and what [`PartEdit::Rename`] is
    /// compared with.
    pub name: Option<String>,
    pub short: Option<String>,
    /// The part's own, else the one it is taken to be by its name or staves.
    pub instrument: Option<Instrument>,
    /// Its changes of instrument inside the piece, in order.
    pub switches: Vec<SwitchRow>,
}

/// A change of instrument as a list of parts shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitchRow {
    /// The measure of the part's first staff that states it.
    pub measure: Id,
    /// The printed number of that measure.
    pub number: u32,
    pub instrument: Option<Instrument>,
}

impl Session {
    /// Every part, in score order, whichever view is shown.
    pub fn part_rows(&self) -> Vec<PartRow> {
        let score = self.score();
        score
            .parts
            .iter()
            .enumerate()
            .map(|(at, part)| {
                let field = |abbreviation| {
                    let text = field_text(part, abbreviation).clone();
                    text.filter(|text| !text.is_empty())
                };
                PartRow {
                    id: part.id,
                    label: score.part_name(at).replace('\n', " "),
                    name: field(false),
                    short: field(true),
                    instrument: played(score, at),
                    switches: part
                        .stretches()
                        .into_iter()
                        .skip(1)
                        .filter_map(|(bars, _)| {
                            let measure = part.staves.first()?.measures.get(bars.start)?;
                            Some(SwitchRow {
                                measure: measure.id,
                                number: measure.number,
                                instrument: playing(score, at, bars.start),
                            })
                        })
                        .collect(),
                }
            })
            .collect()
    }

    /// Plans `edit` on the full score, whichever view is shown, and applies it
    /// as one step of Undo. `names` is the setting for the language of names,
    /// which a score with names of the table goes before. `Ok(None)`, with
    /// nothing pushed, where nothing would change.
    pub fn edit_parts(
        &mut self,
        edit: &PartEdit,
        names: NameLanguage,
    ) -> Result<Option<PartsDone>, PartRefusal> {
        let before = &self.score;
        let place = |id: Id| {
            let at = before.parts.iter().position(|part| part.id == id);
            at.ok_or(PartRefusal::Gone)
        };
        let followed = rules::follows(before);
        let instrument = match *edit {
            PartEdit::Add { instrument, .. }
            | PartEdit::Change { instrument, .. }
            | PartEdit::PlayBars { instrument, .. }
            | PartEdit::PlaySwitch { instrument, .. } => Some(instrument),
            _ => None,
        };
        let language = rules::name_language(before, instrument, names);
        let mut after = before.clone();
        let (mut octaves, mut parted, mut replaced) = (0, false, None);
        let mut said = None;
        let homeless;
        let selected = match *edit {
            PartEdit::Add { instrument, below } => {
                let at = rules::placed_in(before, instrument, below);
                let part = NewPart::of(instrument, language);
                homeless = put_in(&mut after, at, part, &HashSet::new()).homeless;
                after.parts.get(at).map(|part| part.id)
            }
            PartEdit::Remove { part } => {
                let at = place(part)?;
                homeless = take_out(&mut after, at)?;
                let next = after.parts.get(at).or(after.parts.last());
                next.map(|part| part.id)
            }
            PartEdit::Move { part, to } => {
                let at = place(part)?;
                let last = after.parts.len() - 1;
                homeless = move_to(&mut after, at, to.min(last));
                Some(part)
            }
            PartEdit::Change { part, instrument } => {
                let at = place(part)?;
                let made = change_to(&mut after, at, instrument, language)?;
                octaves = made.octaves;
                parted = made.parted.curves > 0;
                // A part that goes on playing what it did keeps its program.
                replaced = (played(before, at) != played(&after, at)).then_some(part);
                homeless = made.parted.homeless;
                Some(part)
            }
            PartEdit::Rename {
                part,
                ref name,
                ref short,
            } => return self.rename_part(part, name.as_deref(), short.as_deref()),
            PartEdit::Print { part, short } => return self.print_name(part, short),
            PartEdit::PlayBars { .. }
            | PartEdit::PlaySwitch { .. }
            | PartEdit::DropSwitch { .. } => {
                let (at, bars) = match *edit {
                    PartEdit::PlayBars { ref bars, .. } => self.taken_to_play(bars),
                    PartEdit::PlaySwitch { part, measure, .. }
                    | PartEdit::DropSwitch { part, measure } => {
                        let at = place(part)?;
                        stretch_of(&before.parts[at], measure).map(|bars| (at, bars))
                    }
                    _ => None,
                }
                .ok_or(PartRefusal::Gone)?;
                let start = bars.start;
                let made = match *edit {
                    PartEdit::PlayBars { instrument, .. }
                    | PartEdit::PlaySwitch { instrument, .. } => {
                        play(&mut after, at, bars, instrument, language)?
                    }
                    _ => drop_switch(&mut after, at, start)?,
                };
                octaves = made.octaves;
                parted = made.parted.curves > 0;
                homeless = made.parted.homeless;
                said = instrument.or_else(|| playing(&after, at, start));
                let part = before.parts[at].id;
                replaced = (played(before, at) != played(&after, at)).then_some(part);
                Some(part)
            }
        };
        rules::dressed(&mut after, &followed, language);
        let command = between(before, &after);
        if let Command::SetParts {
            order,
            parts,
            groups,
        } = &command
            && parts.is_empty()
            && order.iter().eq(before.parts.iter().map(|part| &part.id))
            // Their ids too, which equality of the model passes over.
            && format!("{groups:?}") == format!("{:?}", before.groups)
        {
            return Ok(None);
        }
        let homeless = bar_numbers(before, homeless);
        let changed = self
            .apply_replacing(vec![command], replaced, Pitches::Kept { taken_back: 0 })
            .expect("a plan made on the score fits it");
        Ok(Some(PartsDone {
            changed,
            part: selected,
            octaves,
            instrument: said,
            parted,
            homeless,
        }))
    }

    /// The part and the bars that [`PartEdit::PlayBars`] changes for `range`.
    fn taken_to_play(&self, range: &BarRange) -> Option<(usize, Range<usize>)> {
        let mut bars = self.span(range)?;
        self.even_len()?;
        let &(at, _) = self.rows(range).first()?;
        if bars.len() == 1 {
            let stretches = self.score.parts[at].stretches();
            let mut ends = stretches.iter().map(|(run, _)| run.end);
            bars.end = ends.find(|&end| end > bars.start)?;
        }
        Some((at, bars))
    }

    /// A rename runs none of the rules of the parts, and changes no list of
    /// them: it is the command a name typed on the page is.
    fn rename_part(
        &mut self,
        id: Id,
        name: Option<&str>,
        short: Option<&str>,
    ) -> Result<Option<PartsDone>, PartRefusal> {
        let at = self.score.parts.iter().position(|part| part.id == id);
        let at = at.ok_or(PartRefusal::Gone)?;
        let part = &self.score.parts[at];
        let mut label = PartLabel::of(part);
        let mut retyped = false;
        for (abbreviation, text) in [(false, name), (true, short)] {
            let text = text.unwrap_or_default();
            if text
                != field_text(part, abbreviation)
                    .as_deref()
                    .unwrap_or_default()
            {
                relabel(&mut label, abbreviation, text);
                retyped = true;
            }
        }
        if !retyped {
            return Ok(None);
        }
        label.instrument = played(&self.score, at);
        Ok(Some(self.label_part(id, label)))
    }

    fn print_name(&mut self, id: Id, short: bool) -> Result<Option<PartsDone>, PartRefusal> {
        let part = self.score.parts.iter().find(|part| part.id == id);
        let label = printed(part.ok_or(PartRefusal::Gone)?, short);
        Ok(label.map(|label| self.label_part(id, label)))
    }

    fn label_part(&mut self, id: Id, label: PartLabel) -> PartsDone {
        let changed = self
            .apply(vec![Command::SetPartLabel { part: id, label }])
            .expect("the part is there");
        PartsDone {
            changed,
            part: Some(id),
            octaves: 0,
            instrument: None,
            parted: false,
            homeless: Vec::new(),
        }
    }
}

/// The label of `part` with one of its names printed, `short` for the short
/// one. `None` where that is printed already, or there is none.
pub(crate) fn printed(part: &Part, short: bool) -> Option<PartLabel> {
    let mut label = PartLabel::of(part);
    let print = match short {
        true => &mut label.print_abbreviation,
        false => &mut label.print_name,
    };
    let named = field_text(part, short)
        .as_deref()
        .is_some_and(|text| !text.is_empty());
    if *print || !named {
        return None;
    }
    *print = true;
    Some(label)
}

/// The numbers of the bars at `bars`, counted from 0, each once and in the
/// order of the score.
fn bar_numbers(score: &Score, mut bars: Homeless) -> Vec<u32> {
    bars.sort_unstable();
    bars.dedup();
    let staves = || score.parts.iter().flat_map(|part| &part.staves);
    bars.into_iter()
        .filter_map(|bar| staves().find_map(|staff| staff.measures.get(bar)))
        .map(|measure| measure.number)
        .collect()
}

/// What the field of one of a part's names reads: the form that is printed
/// where it is on one line, else the name.
pub(crate) fn field_text(part: &Part, abbreviation: bool) -> &Option<String> {
    let (name, printed) = match abbreviation {
        true => (&part.abbreviation, &part.abbreviation_display),
        false => (&part.name, &part.name_display),
    };
    match printed {
        Some(text) if !text.contains('\n') => printed,
        _ => name,
    }
}

/// Puts a name typed into its field: it is printed as typed, and none where the
/// text is empty.
pub(crate) fn relabel(label: &mut PartLabel, abbreviation: bool, text: &str) {
    let text = (!text.is_empty()).then(|| text.to_owned());
    if abbreviation {
        label.abbreviation = text;
        label.abbreviation_display = None;
        label.print_abbreviation = true;
    } else {
        label.name = text;
        label.name_display = None;
        label.print_name = true;
    }
}

/// The filter as far as `score` has the parts it names: all parts where it has
/// none of them.
pub(crate) fn kept_filter(filter: &Parts, score: &Score) -> Parts {
    let Parts::Only(ids) = filter else {
        return Parts::All;
    };
    let kept: Vec<Id> = ids
        .iter()
        .copied()
        .filter(|&id| score.parts.iter().any(|part| part.id == id))
        .collect();
    match kept.is_empty() && !ids.is_empty() {
        true => Parts::All,
        false => Parts::Only(kept),
    }
}

/// What a filter becomes when an edit leaves `score` with parts other than
/// `had`: a new part joins it. `None` where it stays as it is, which it also
/// does where it names none of `had`, since all parts are shown then.
pub(crate) fn widened(filter: &Parts, had: &[Id], score: &Score) -> Option<Parts> {
    let Parts::Only(shown) = filter else {
        return None;
    };
    if !shown.iter().any(|id| had.contains(id)) {
        return None;
    }
    let new: Vec<Id> = score
        .parts
        .iter()
        .map(|part| part.id)
        .filter(|id| !had.contains(id) && !shown.contains(id))
        .collect();
    (!new.is_empty()).then(|| Parts::Only(shown.iter().copied().chain(new).collect()))
}

/// Puts right what `document` keeps by part outside its score, which was
/// `before`, for a change that is not undone: what is of a part that is gone is
/// left out, and a new part joins a filter of the parts.
pub fn follow_parts(document: &mut Document, before: &Score) {
    let had: Vec<Id> = before.parts.iter().map(|part| part.id).collect();
    let score = &document.score;
    if let Some(filter) = widened(&document.options.parts, &had, score) {
        document.options.parts = filter;
    }
    document.options.parts = kept_filter(&document.options.parts, score);
    document.sounds = kept_sounds(&document.sounds, score);
    // A new part may be given a number that settings left in the file name.
    let held = kept_layouts(&document.part_layouts, before);
    document.part_layouts = kept_layouts(&held, score);
}

impl NewPart {
    /// A part of `instrument` as the table has it, named in `names`. A plain
    /// staff has no name.
    pub fn of(instrument: Instrument, names: NameLanguage) -> Self {
        let row = instrument.row();
        let choice = matches!(instrument, Instrument::TrebleStaff | Instrument::BassStaff);
        Self {
            instrument: Some(instrument),
            source_id: String::new(),
            name: (!choice).then(|| row.name(names).to_owned()),
            short: (!choice).then(|| row.short_name(names).to_owned()),
            clefs: row.clefs.to_vec(),
            transpose: row.transpose,
        }
    }
}

/// Puts a part of rests in at the place `at`, which may be past the last. Every
/// thing in it has an id when this answers.
///
/// `faulty` holds the bars, counted from 0, whose shortness is a mistake: a
/// whole-bar rest stands in them, which claims no length for it.
pub fn put_in(score: &mut Score, at: usize, part: NewPart, faulty: &HashSet<usize>) -> PutIn {
    let at = at.min(score.parts.len());
    let top = top_part(score);
    let (staves, short) = top.map_or_else(Default::default, |top| {
        resting(score, top, &part.clefs, part.transpose, faulty)
    });
    let source_id = match part.source_id.is_empty() {
        false => part.source_id,
        true => free_source_id(score),
    };
    let held = Part {
        id: score.unminted().next().expect("ids do not run out"),
        source_id,
        name: part.name,
        abbreviation: part.short,
        transpose: part.transpose,
        instrument: part.instrument.filter(|instrument| {
            !matches!(instrument, Instrument::TrebleStaff | Instrument::BassStaff)
        }),
        staves,
        ..Part::default()
    };
    for group in &mut score.groups {
        widen(group, at);
    }
    let heads = !held.staves.is_empty() && top.is_some_and(|top| at <= top);
    score.parts.insert(at, held);
    let homeless = match top {
        Some(top) if heads => rehome(score, (top + 1, 0), (at, 0), &[], false),
        _ => Vec::new(),
    };
    score.assign_ids();
    PutIn { short, homeless }
}

/// Takes the part at `at` out. A group it leaves with one part goes.
pub fn take_out(score: &mut Score, at: usize) -> Result<Homeless, PartRefusal> {
    if at >= score.parts.len() {
        return Err(PartRefusal::Gone);
    }
    let kept = score
        .parts
        .iter()
        .enumerate()
        .find(|(index, part)| *index != at && !part.staves.is_empty());
    let Some((kept, _)) = kept else {
        return Err(PartRefusal::LastPart);
    };
    let top = top_part(score);
    let to = (kept, 0);
    // What another staff says already is not said twice.
    let others: Vec<StaffAt> = match top == Some(at) {
        true => vec![to],
        false => (0..score.parts.len())
            .filter(|&part| part != at)
            .flat_map(|part| (0..score.parts[part].staves.len()).map(move |staff| (part, staff)))
            .collect(),
    };
    let mut homeless = Vec::new();
    for staff in 0..score.parts[at].staves.len() {
        homeless.extend(rehome(score, (at, staff), to, &others, false));
    }
    if top == Some(at) {
        hand_bar_lines(score, (at, 0), to);
    }
    score.groups.retain_mut(|group| without(group, at));
    score.parts.remove(at);
    Ok(homeless)
}

/// Moves the part at `from` so that it stands at `to`. It leaves the groups it
/// is moved out of, and joins those that have parts on both sides of its new
/// place. Where another part comes to head the score, that one takes what stood
/// over the score and it does not say itself.
///
/// # Panics
///
/// Where `from` or `to` is no place of a part.
pub fn move_to(score: &mut Score, from: usize, to: usize) -> Homeless {
    assert!(to < score.parts.len(), "no place {to} for a part");
    if from == to {
        return Vec::new();
    }
    let top = top_part(score);
    score.groups.retain_mut(|group| {
        // Within its group the part changes nothing of which parts are in it.
        if group.contains(from) && group.contains(to) {
            return true;
        }
        // A group of one part is that part's own.
        if group.len() == 1 && group.first == from {
            (group.first, group.end) = (to, to + 1);
            return true;
        }
        if !without(group, from) {
            return false;
        }
        widen(group, to);
        true
    });
    let part = score.parts.remove(from);
    score.parts.insert(to, part);

    let (Some(was), Some(now)) = (top, top_part(score)) else {
        return Vec::new();
    };
    // Where the part that headed the score stands now.
    let was = if was == from {
        to
    } else {
        let left = was - usize::from(from < was);
        left + usize::from(to <= left)
    };
    if was == now {
        return Vec::new();
    }
    // Only the top staff is read for what stands over the score: what the
    // part has on a staff below stays with its music.
    let homeless = rehome(score, (was, 0), (now, 0), &[(now, 0)], true);
    hand_bar_lines(score, (was, 0), (now, 0));
    homeless
}

/// Gives the part at `at` a staff for each of `clefs`, from the top. Staves
/// added rest, and change instrument where the part does. Of those taken away,
/// each that holds more than rests becomes a part below, without instrument or
/// name; where its music and that of a staff it parts from went on on each
/// other, rests fill the bar instead. A staff goes to or from percussion, taking
/// the new clef, only in a part without notes, and the whole part then plays one
/// instrument throughout; else nothing is changed.
/// A pitched clef that stays pitched is not written here.
///
/// `faulty` is as in [`put_in`].
pub fn set_staves(
    score: &mut Score,
    at: usize,
    clefs: &[Clef],
    faulty: &HashSet<usize>,
) -> Result<Parted, PartRefusal> {
    let part = score.parts.get(at).ok_or(PartRefusal::Gone)?;
    let held = part.staves.len();
    let drums: Vec<(usize, Clef)> = part
        .staves
        .iter()
        .zip(clefs)
        .enumerate()
        .filter(|(_, (staff, clef))| percussion(first_clef(staff)) != percussion(**clef))
        .map(|(staff, (_, &clef))| (staff, clef))
        .collect();
    if !drums.is_empty() && events(part).any(|event| matches!(event, Event::Chord(_))) {
        return Err(PartRefusal::Drums);
    }
    let top = top_part(score);
    let transpose = part.transpose;
    let mut parted = Parted::default();

    // A staff that is now of drums, or no longer is, has other clefs and keys
    // throughout, which a stretch of another instrument could not be read by.
    // There is no note whose sound this could change.
    if !drums.is_empty() {
        let measures = score.parts[at]
            .staves
            .iter_mut()
            .flat_map(|staff| &mut staff.measures);
        for measure in measures {
            measure.attributes.switch = None;
        }
    }

    for (staff, clef) in drums {
        // Read while this staff is still the other kind, so that the key is
        // not asked of it.
        let keys = (!percussion(clef))
            .then(|| top.map(|top| resting(score, top, &[clef], transpose, faulty).0))
            .flatten();
        let staff = &mut score.parts[at].staves[staff];
        let all = 0..staff.measures.len();
        start_in(staff, clef, true, &[all]);
        for (bar, measure) in staff.measures.iter_mut().enumerate() {
            let rested = keys
                .as_ref()
                .and_then(|staves| staves[0].measures.get(bar))
                .map(|rested| &rested.attributes);
            measure.attributes.key = rested.and_then(|rested| rested.key.clone());
            measure.attributes.key_hidden = rested.is_some_and(|rested| rested.key_hidden);
        }
    }

    if clefs.len() > held {
        let Some(top) = top else {
            // No part has a staff to rest alongside.
            let added = clefs[held..].iter().map(|_| Staff::new(Vec::new()));
            score.parts[at].staves.extend(added);
            score.assign_ids();
            return Ok(parted);
        };
        let (mut added, short) = resting(score, top, &clefs[held..], transpose, faulty);
        // The part's own key may be written otherwise than the score's, its
        // staff may be of its own size, and its breaks are its own.
        if let Some(own) = score.parts[at].staves.first() {
            let pitched = !first_clef(own).is_percussion();
            let drums = own.drum_bars();
            // Bars that turn to drums or back do so on every staff.
            let mixed = drums.contains(&true) && drums.contains(&false);
            for (staff, &clef) in added.iter_mut().zip(&clefs[held..]) {
                if mixed {
                    let turned = runs(drums.iter().map(|&drum| drum != clef.is_percussion()));
                    let other = match clef.is_percussion() {
                        true => Clef::TREBLE,
                        false => Clef::PERCUSSION,
                    };
                    start_in(staff, other, true, &turned);
                }
                for (measure, own) in staff.measures.iter_mut().zip(&own.measures) {
                    measure.staff_size = own.staff_size;
                    measure.part_break = own.part_break;
                    measure.attributes.switch.clone_from(&own.attributes.switch);
                    if mixed || pitched && !clef.is_percussion() {
                        measure.attributes.key.clone_from(&own.attributes.key);
                        measure.attributes.key_hidden = own.attributes.key_hidden;
                    }
                }
            }
        }
        parted.short = short;
        score.parts[at].staves.extend(added);
    } else if clefs.len() < held {
        let kept = clefs.len();
        // What an empty staff says over the score is said on the one that
        // stays, where it does not already.
        for staff in kept..held {
            let chords = staff_events(&score.parts[at].staves[staff])
                .any(|event| matches!(event, Event::Chord(_)));
            if !chords && kept > 0 {
                let homeless = rehome(score, (at, staff), (at, 0), &[(at, 0)], false);
                parted.homeless.extend(homeless);
            }
        }
        (parted.split, parted.dropped) = (kept..held).partition(|&staff| {
            staff_events(&score.parts[at].staves[staff])
                .any(|event| matches!(event, Event::Chord(_)) || !event.directions().is_empty())
        });
        part_off(score, at, kept, &mut parted);
    }
    score.assign_ids();
    Ok(parted)
}

/// Takes the staves from `kept` on out of the part at `at`: those in
/// `parted.split` into parts below it, the others away.
fn part_off(score: &mut Score, at: usize, kept: usize, parted: &mut Parted) {
    let part = &score.parts[at];
    let count = part.staves.len();
    // Which part a staff goes to: 0 for the one that stays, none for a staff
    // that goes.
    let goes_to: Vec<Option<usize>> = (0..count)
        .map(|staff| {
            if staff < kept {
                return Some(0);
            }
            let at = parted.split.iter().position(|&split| split == staff)?;
            Some(at + 1)
        })
        .collect();
    let homes: HashMap<Id, usize> = part
        .staves
        .iter()
        .enumerate()
        .flat_map(|(at, staff)| {
            staff_events(staff)
                .flat_map(Event::ids)
                .map(move |id| (id, at))
        })
        .collect();
    let ids: HashSet<Id> = homes.keys().copied().collect();
    let goes = |id: Id| homes.get(&id).and_then(|&staff| goes_to[staff]);
    let mut spanners = vec![Vec::new(); parted.split.len() + 1];
    for &spanner in &part.spanners {
        match (goes(spanner.from), goes(spanner.to)) {
            (Some(from), Some(to)) if from == to => spanners[from].push(spanner),
            _ => parted.curves += 1,
        }
    }
    // The staff something `shift` staves from `home` is drawn on.
    let drawn = |home: usize, shift: i8| {
        home.checked_add_signed(shift.into())
            .filter(|&to| to < count)
    };
    let shift = |from: usize, to: usize| (to as i32 - from as i32) as i8;
    // By the part a staff goes to, the bars in which its music goes on on a
    // staff of another, so that the barline does not lack it where they part: a
    // chord drawn across, or a voice that takes over after unprinted rests.
    let mut carried_over = HashSet::new();
    for (home, staff) in part.staves.iter().enumerate() {
        let Some(own) = goes_to[home] else {
            continue;
        };
        for (bar, measure) in staff.measures.iter().enumerate() {
            let chords = || {
                measure
                    .voices
                    .iter()
                    .flat_map(|voice| &voice.events)
                    .filter_map(|event| match event {
                        Event::Chord(chord) => Some(chord),
                        Event::Rest(_) => None,
                    })
            };
            for chord in chords() {
                let on = drawn(home, chord.staff_shift).and_then(|on| goes_to[on]);
                if let Some(other) = on.filter(|&other| other != own) {
                    carried_over.extend([(own, bar), (other, bar)]);
                }
            }
            let unprinted = measure.voices.iter().any(|voice| {
                let sounds = |event: &Event| matches!(event, Event::Chord(_));
                let hidden = |event: &Event| matches!(event, Event::Rest(rest) if !rest.visible);
                voice.events.iter().any(sounds) && voice.events.iter().any(hidden)
            });
            if unprinted {
                let others = goes_to.iter().flatten().filter(|&&other| other != own);
                carried_over.extend(others.map(|&other| (other, bar)));
            }
        }
    }
    // Each such bar is as long as the longest music in it, as rests that come
    // in are.
    let lengths: Vec<Beats> = if carried_over.is_empty() {
        Vec::new()
    } else {
        let staves: Vec<(&Staff, Vec<TimeSignature>)> = score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .map(|staff| (staff, metres(staff)))
            .collect();
        (0..score.measure_count())
            .map(|bar| {
                staves
                    .iter()
                    .filter_map(|(staff, times)| {
                        let time = times.get(bar)?;
                        let (_, length) = longest(staff.measures.get(bar)?, time)?;
                        Some(length.min(time.measure_length()))
                    })
                    .max()
                    .unwrap_or_default()
            })
            .collect()
    };
    let strays = |staff: &Staff, home: usize| {
        staff_events(staff).any(|event| {
            let Event::Chord(chord) = event else {
                return false;
            };
            let on = drawn(home, chord.staff_shift).unwrap_or(home);
            let graces = chord
                .graces
                .iter()
                .map(|grace| drawn(on, grace.staff_shift).unwrap_or(on));
            std::iter::once(on)
                .chain(graces)
                .any(|on| goes_to[on] != goes_to[home])
        })
    };
    parted.returned = part
        .staves
        .iter()
        .enumerate()
        .any(|(home, staff)| goes_to[home].is_some() && strays(staff, home));

    let change = |score: &mut Score| {
        let part = &mut score.parts[at];
        for (home, staff) in part.staves.iter_mut().enumerate() {
            let stays = |on: usize| goes_to[on] == goes_to[home];
            for voice in staff.measures.iter_mut().flat_map(|bar| &mut bar.voices) {
                // Where the beam that is open starts, and whether a chord
                // under it has come home.
                let (mut start, mut came) = (0, false);
                for index in 0..voice.events.len() {
                    let Event::Chord(chord) = &mut voice.events[index] else {
                        continue;
                    };
                    let was = drawn(home, chord.staff_shift).unwrap_or(home);
                    let now = if stays(was) { was } else { home };
                    chord.staff_shift = shift(home, now);
                    came |= now != was;
                    for grace in &mut chord.graces {
                        let led = drawn(was, grace.staff_shift).unwrap_or(was);
                        let led = if stays(led) { led } else { home };
                        grace.staff_shift = shift(now, led);
                    }
                    let goes_on = matches!(
                        chord.beams.first(),
                        Some(BeamAction::Begin | BeamAction::Continue)
                    );
                    if goes_on {
                        continue;
                    }
                    // Stems set for a beam between two staves do not suit one.
                    if came {
                        for event in &mut voice.events[start..=index] {
                            if let Event::Chord(chord) = event {
                                chord.stem = StemDirection::Automatic;
                            }
                        }
                    }
                    (start, came) = (index + 1, false);
                }
            }
            let times = metres(staff);
            let bars = staff.measures.iter_mut().zip(times).zip(&lengths);
            for (bar, ((measure, time), &length)) in bars.enumerate() {
                if !goes_to[home].is_some_and(|own| carried_over.contains(&(own, bar))) {
                    continue;
                }
                // Once one voice shows where the bar ends, the rests of the
                // others would only run into it.
                let mut ended = measure
                    .voices
                    .iter()
                    .any(|voice| voice.length(&time) >= length);
                for voice in &mut measure.voices {
                    let held = voice.length(&time);
                    let sounds = voice
                        .events
                        .iter()
                        .any(|event| matches!(event, Event::Chord(_)));
                    if !sounds || held >= length {
                        continue;
                    }
                    let fill = if ended { Rest::spacer } else { Rest::new };
                    let rests = time.rests(held, length - held);
                    voice
                        .events
                        .extend(rests.into_iter().map(|rest| Event::Rest(fill(rest))));
                    ended = true;
                }
            }
        }

        let further = part.staves.split_off(kept);
        let transpose = part.transpose;
        let mut spanners = spanners.into_iter();
        part.spanners = spanners.next().unwrap_or_default();
        let split = further
            .into_iter()
            .zip(kept..)
            .filter(|(_, staff)| goes_to[*staff].is_some());
        for (number, ((mut staff, _), spanners)) in split.zip(spanners).enumerate() {
            // A lower staff's voices are numbered after those above it, which
            // a part of its own has none of.
            let mut numbers: Vec<u8> = staff
                .measures
                .iter()
                .flat_map(|measure| &measure.voices)
                .map(|voice| voice.number)
                .collect();
            numbers.sort_unstable();
            numbers.dedup();
            // The breaks of the part it leaves are not those of its own, nor
            // are the names. Its notes go on sounding as they did.
            let drums = staff.drum_bars();
            for (bar, measure) in staff.measures.iter_mut().enumerate() {
                measure.part_break = None;
                // A change to drums or back still says what plays: without its
                // instrument it could say nothing new and be dropped.
                let turns = drums[bar] || bar > 0 && drums[bar - 1];
                if let Some(switch) = &mut measure.attributes.switch
                    && !turns
                {
                    switch.instrument = None;
                    switch.short = None;
                }
            }
            if numbers.first().is_some_and(|&first| first > 1) {
                for voice in staff.measures.iter_mut().flat_map(|bar| &mut bar.voices) {
                    let rank = numbers.binary_search(&voice.number).unwrap_or_default();
                    voice.number = rank as u8 + 1;
                }
            }
            let place = at + 1 + number;
            let mut own = Part {
                id: score.unminted().next().expect("ids do not run out"),
                source_id: free_source_id(score),
                transpose,
                staves: vec![staff],
                spanners,
                ..Part::default()
            };
            drop_unchanged(&mut own);
            for group in &mut score.groups {
                widen(group, place);
            }
            score.parts.insert(place, own);
            if kept > 0 {
                hand_bar_lines(score, (at, 0), (place, 0));
            }
        }
    };
    // A note that goes home, or that a curve no longer ties, is read anew.
    if parted.returned || parted.curves > 0 {
        signed_anew(score, &ids, change);
    } else {
        change(score);
    }
}

/// What the part at `at` plays, for a change to another: see
/// [`Score::played_instrument`].
pub fn played(score: &Score, at: usize) -> Option<Instrument> {
    score.played_instrument(at)
}

/// Moves every note of the part at `at` by the same number of octaves, from
/// four down to four up, to where the fewest of those it plays sound outside
/// `range`: of several such, by the fewest octaves, and down rather than up.
/// Answers the octaves.
pub fn fit(score: &mut Score, at: usize, range: (u8, u8)) -> i8 {
    let all = 0..score.parts[at].measure_count();
    fit_bars(score, at, &[all], range)
}

/// [`fit`] for the notes in the bars `bars` alone.
fn fit_bars(score: &mut Score, at: usize, bars: &[Range<usize>], range: (u8, u8)) -> i8 {
    let part = &score.parts[at];
    let range = i32::from(range.0)..=i32::from(range.1);
    let transposes = part.transposes();
    // A drum that a file writes as a pitch stays on its line.
    let struck: HashSet<Id> = part.staves.iter().flat_map(Staff::drum_notes).collect();
    let heard: Vec<i32> = part
        .staves
        .iter()
        .flat_map(|staff| staff.measures.iter().zip(&transposes).enumerate())
        .filter(|&(bar, _)| within(bars, bar))
        .flat_map(|(_, (measure, &transpose))| {
            let events = measure.voices.iter().flat_map(|voice| &voice.events);
            events.map(move |event| (event, transpose))
        })
        .filter_map(|(event, transpose)| match event {
            // A cue of another player's music is not played.
            Event::Chord(chord) if !chord.cue || chord.cue_sounds => Some((chord, transpose)),
            _ => None,
        })
        .flat_map(|(chord, transpose)| {
            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
            let notes = graces.chain(&chord.notes);
            notes.map(move |note| (note, transpose))
        })
        .filter(|(note, _)| !struck.contains(&note.id))
        // A range is in semitones: a quarter tone counts as the one below it.
        .filter_map(|(note, transpose)| {
            Some(Transpose::sounding_quarters(transpose, note.pitch()?).div_euclid(2))
        })
        .collect();
    let octaves = (-4i8..=4)
        .min_by_key(|&octaves| {
            let outside = heard
                .iter()
                .filter(|&&midi| !range.contains(&(midi + 12 * i32::from(octaves))))
                .count();
            (outside, octaves.unsigned_abs(), octaves)
        })
        .unwrap_or_default();
    if octaves == 0 {
        return 0;
    }
    let chords = score.parts[at]
        .staves
        .iter_mut()
        .flat_map(|staff| staff.measures.iter_mut().enumerate())
        .filter(|&(bar, _)| within(bars, bar))
        .flat_map(|(_, measure)| &mut measure.voices)
        .flat_map(|voice| &mut voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        });
    for chord in chords {
        let graces = chord.graces.iter_mut().flat_map(|grace| &mut grace.notes);
        for note in graces.chain(&mut chord.notes) {
            if let NotePlacement::Pitched(pitch) = &mut note.placement
                && !struck.contains(&note.id)
            {
                pitch.octave = pitch.octave.saturating_add(octaves);
            }
        }
    }
    octaves
}

/// Makes the part at `at` one of `instrument`: its staves, transposition and
/// key, clef and name follow, and it sounds as before, moved by whole octaves
/// where the new instrument could not play it. A name of one's own stays, and
/// those put in are of the language `names`. A part that holds the instrument
/// already is left as it is.
///
/// Where the part changes instrument inside the piece, the notes, clefs and
/// keys changed are those of the bars that play its own, also where that comes
/// back; the other stretches stay. Staves and drums are for the whole part. A
/// tie whose notes the octaves would leave at two pitches is taken off.
///
/// A sound chosen for the part is the document's, and is for the caller to
/// drop.
pub fn change_to(
    score: &mut Score,
    at: usize,
    instrument: Instrument,
    names: NameLanguage,
) -> Result<InstrumentChange, PartRefusal> {
    change_part(score, at, instrument, names, None)
}

/// [`change_to`], moving by octaves the notes of the bars `moved` where those
/// are given, else of all that play the part's own.
fn change_part(
    score: &mut Score,
    at: usize,
    instrument: Instrument,
    names: NameLanguage,
    moved: Option<&[Range<usize>]>,
) -> Result<InstrumentChange, PartRefusal> {
    let part = score.parts.get(at).ok_or(PartRefusal::Gone)?;
    if part.instrument == Some(instrument) {
        return Ok(InstrumentChange::default());
    }
    let row = instrument.row();
    // Both are asked of the part as it was.
    let old = played(score, at);
    let renamed = renames(score, at, old);
    let joined = split_ties(score);
    let first_clefs: Vec<Clef> = part.staves.iter().map(first_clef).collect();
    // Read while the name and the staves tell it, and written once nothing can
    // refuse the change. The ways back follow the part; the others do not.
    let told = renamed.then(|| {
        let own = own_bars(part);
        names_read(score, at, |bar| !within(&own, bar))
    });

    let parted = set_staves(score, at, row.clefs, &HashSet::new())?;
    // Asked before the part says anything else: a way back is known by saying
    // what the part does.
    let own = own_bars(&score.parts[at]);
    if Transpose::between(score.parts[at].transpose, row.transpose).is_some() {
        respell(score, at, &own, row.transpose);
    }
    if let Some(told) = told {
        pin_names(&mut score.parts[at], &told);
    }

    let part = &mut score.parts[at];
    part.transpose = row.transpose;
    // A plain staff is a choice of a staff, not an instrument to name.
    let choice = matches!(instrument, Instrument::TrebleStaff | Instrument::BassStaff);
    if renamed {
        rename_to(part, instrument, names);
    }
    part.instrument = (!choice).then_some(instrument);
    say_own(part, &own);
    if renamed {
        let new = own_state(part);
        let switches = part
            .staves
            .iter_mut()
            .flat_map(|staff| &mut staff.measures)
            .filter_map(|measure| measure.attributes.switch.as_mut());
        for switch in switches {
            if brings_back(switch, &new) {
                switch.short = None;
            }
        }
    }

    let octaves = match row.range {
        // Notes are not moved for the instrument the part plays already.
        Some(range) if old != Some(instrument) => fit_bars(score, at, moved.unwrap_or(&own), range),
        _ => 0,
    };

    let part = &mut score.parts[at];
    for (index, (staff, &clef)) in part.staves.iter_mut().zip(row.clefs).enumerate() {
        let opening = first_clefs.get(index);
        let before = old.and_then(|old| old.row().clefs.get(index)).or(opening);
        // Where both instruments start in one clef, the clefs stay as written:
        // unless the part opens in another, which the new instrument is not
        // known to read. Only a C clef on a bass instrument is, such as the
        // tenor clef of a cello part that goes to a bassoon.
        let unread = old != Some(instrument)
            && opening.is_some_and(|&opening| {
                opening != clef && !(opening.shape == ClefShape::C && clef == Clef::BASS)
            });
        if before != Some(&clef) || unread {
            // Bars of the other kind, as a file may have without a change of
            // instrument, keep their clef: notes there could not be read by
            // the new one.
            let (drums, struck) = (staff.drum_bars(), staff.drum_notes());
            let other = |bar: usize| {
                let turned = |note: &Note| struck.contains(&note.id) != clef.is_percussion();
                drums[bar] != clef.is_percussion() || notes_of(&staff.measures[bar]).any(turned)
            };
            let same = runs((0..drums.len()).map(|bar| within(&own, bar) && !other(bar)));
            start_in(staff, clef, before.is_some(), &same);
        }
    }
    drop_unchanged(part);
    untie(score, at, &[], &joined);
    Ok(InstrumentChange { octaves, parted })
}

/// Whether the names of the part at `at` go with a change of its own instrument
/// from `old`: it has none, or its name reads as `old`.
fn renames(score: &Score, at: usize, old: Option<Instrument>) -> bool {
    let part = &score.parts[at];
    let name = score.part_name(at);
    name.is_empty()
        || old.is_some_and(|old| {
            let read = Instrument::from_name(&name, part.transpose);
            // As in `played`, for a name that was stored as the string bass.
            read == Some(old)
                || old == Instrument::DoubleBass
                    && read == Some(Instrument::Bass)
                    && part.transpose.is_none()
                    && !part.sung()
        })
}

/// Puts the table's names of `instrument` on a part; a plain staff has none.
fn rename_to(part: &mut Part, instrument: Instrument, names: NameLanguage) {
    let row = instrument.row();
    let choice = matches!(instrument, Instrument::TrebleStaff | Instrument::BassStaff);
    part.name = (!choice).then(|| row.name(names).to_owned());
    part.abbreviation = (!choice).then(|| row.short_name(names).to_owned());
    part.name_display = None;
    part.abbreviation_display = None;
    // A name that has just been put in is printed, whatever the source said of
    // the one before.
    if !choice {
        part.print_name = true;
        part.print_abbreviation = true;
    }
}

/// Gives the bars `bars` of the part at `at`, which are not none, to
/// `instrument`. Their notes, chord names, keys and clefs are written for it and
/// sound as before, but move by whole octaves where it could not play them, and
/// what played after them comes back there. From the first bar it becomes the
/// part's own, with the names that go with it, and over every bar this is
/// [`change_to`]. Bars that play it already are left as they are.
///
/// Bars go to drums or from them only without notes. They then read a percussion
/// clef on every staff of the part and are in an open key that is not printed,
/// and the bar after them states its clef and key again.
pub fn play(
    score: &mut Score,
    at: usize,
    bars: Range<usize>,
    instrument: Instrument,
    names: NameLanguage,
) -> Result<InstrumentChange, PartRefusal> {
    let part = score.parts.get(at).ok_or(PartRefusal::Gone)?;
    let (a, b, len) = (bars.start, bars.end, part.measure_count());
    // A plain staff is a choice of a new staff, not something to play.
    let choice = matches!(instrument, Instrument::TrebleStaff | Instrument::BassStaff);
    if a >= b || b > len || choice {
        return Err(PartRefusal::Gone);
    }
    let row = instrument.row();
    let to_drums = instrument.is_drums();
    let moved: Vec<Range<usize>> = players_in(score, at, bars.clone())
        .into_iter()
        .filter(|&(_, held)| held != Some(instrument))
        .map(|(run, _)| run)
        .collect();
    if moved.is_empty() {
        return Ok(InstrumentChange::default());
    }
    // Looked at before anything is changed, since a caller keeps the score it
    // gave also where this refuses.
    refuse_turning(part, bars.clone(), |_| to_drums)?;
    let own_drums = part
        .staves
        .iter()
        .any(|staff| first_clef(staff).is_percussion());
    // A part that itself turns, with notes only in bars that do not, cannot
    // change as a whole, which would write every staff anew.
    let turns_around_notes = (a, b) == (0, len) && own_drums != to_drums && sounding(part);
    let joined = split_ties(score);

    store_instrument(score, at);

    let part = &score.parts[at];
    let made = if turns_around_notes {
        let new = InstrumentSwitch {
            instrument: Some(instrument),
            transpose: row.transpose,
            short: Some(row.short_name(names).to_owned()),
        };
        lead(score, at, len, instrument, &new, names);
        let octaves = row
            .range
            .map_or(0, |range| fit_bars(score, at, &moved, range));
        // The staves of the new instrument, which no bar turns for now.
        let parted = set_staves(score, at, row.clefs, &HashSet::new())?;
        InstrumentChange { octaves, parted }
    } else if (a, b) == (0, len) {
        // Every stretch goes back to the part's own, which then changes.
        let own = own_state(part);
        let told = played(score, at);
        let others: Vec<Range<usize>> = part
            .stretches()
            .into_iter()
            .filter(|&(_, switch)| plays(part, switch) != plays(part, None))
            .map(|(run, _)| run)
            .collect();
        let told = told.filter(|&told| told.is_drums() == own_drums);
        for run in others {
            restage(score, at, run, &own, told);
        }
        if score.parts[at].instrument == Some(instrument) {
            let range = row.range;
            InstrumentChange {
                octaves: range.map_or(0, |range| fit_bars(score, at, &moved, range)),
                ..InstrumentChange::default()
            }
        } else {
            change_part(score, at, instrument, names, Some(&moved))?
        }
    } else {
        let before = a
            .checked_sub(1)
            .map(|bar| (playing(score, at, bar), state_at(part, bar)));
        let new = match before {
            // What plays before goes on, which takes a change off.
            Some((held, state)) if held == Some(instrument) => state,
            _ if part.instrument == Some(instrument) => own_state(part),
            _ => InstrumentSwitch {
                instrument: Some(instrument),
                transpose: row.transpose,
                short: Some(row.short_name(names).to_owned()),
            },
        };
        if a == 0 {
            lead(score, at, b, instrument, &new, names);
        } else {
            restage(score, at, bars, &new, Some(instrument));
        }
        InstrumentChange {
            octaves: row
                .range
                .map_or(0, |range| fit_bars(score, at, &moved, range)),
            ..InstrumentChange::default()
        }
    };
    untie(score, at, &[a, b], &joined);
    part_rests(score, at, &[a, b]);
    Ok(made)
}

/// Stores what the part at `at` plays where only its name told it, so that a
/// way back can name it, as an export has to.
fn store_instrument(score: &mut Score, at: usize) {
    if score.parts[at].instrument.is_none() {
        let own = own_bars(&score.parts[at]);
        let told = played(score, at);
        let part = &mut score.parts[at];
        part.instrument = told;
        say_own(part, &own);
    }
}

/// States `new` as it stands over the bars `bars` of the part at `at`, which are
/// not none and not the first: the music there is written for its transposition
/// and sounds as before, and the clefs stay. For what [`play`], which states
/// what its instrument does, cannot come to: another transposition or short
/// name, or no instrument.
pub fn restate_switch(score: &mut Score, at: usize, bars: Range<usize>, new: InstrumentSwitch) {
    let joined = split_ties(score);
    store_instrument(score, at);
    let part = &score.parts[at];
    let after = (bars.end < part.measure_count()).then(|| state_at(part, bars.end));
    respell_to(score, at, &bars, new.transpose);
    switch_over(&mut score.parts[at], &bars, Some(&new), after);
    let edges = [bars.start, bars.end];
    untie(score, at, &edges, &joined);
    part_rests(score, at, &edges);
}

/// Takes off the change of instrument the measure at `measure` of the part at
/// `at` states: what plays before it goes on, to where the stretch ended, and
/// the music there is written for that as [`play`] writes it. Nothing where the
/// measure states none. Refused, as [`play`] refuses, where bars with notes
/// would turn to drums or back.
pub fn drop_switch(
    score: &mut Score,
    at: usize,
    measure: usize,
) -> Result<InstrumentChange, PartRefusal> {
    let stretch = score.parts.get(at).and_then(|part| {
        let mut stretches = part.stretches().into_iter().skip(1);
        stretches.find(|(run, _)| run.start == measure)
    });
    let (Some((bars, _)), Some(before)) = (stretch, measure.checked_sub(1)) else {
        return Ok(InstrumentChange::default());
    };
    let end = bars.end;
    let new = state_at(&score.parts[at], before);
    // What plays before goes on, so the stretch is of drums where the bar
    // before it is, whatever a file says plays there.
    let drums: Vec<bool> = score.parts[at]
        .staves
        .iter()
        .map(|staff| staff.drum_bars().get(before) == Some(&true))
        .collect();
    refuse_turning(&score.parts[at], bars.clone(), |staff| drums[staff])?;
    let instrument = playing(score, at, before)
        .filter(|&instrument| drums.first() == Some(&instrument.is_drums()));
    let held = playing(score, at, measure);
    let joined = split_ties(score);
    restage(score, at, bars.clone(), &new, instrument);
    let range = instrument
        .filter(|_| held != instrument)
        .and_then(|instrument| instrument.row().range);
    let octaves = range.map_or(0, |range| fit_bars(score, at, &[bars], range));
    untie(score, at, &[measure, end], &joined);
    part_rests(score, at, &[measure, end]);
    Ok(InstrumentChange {
        octaves,
        ..InstrumentChange::default()
    })
}

/// Writes the bars `bars` of the part at `at`, not the first among them, for
/// `new`, which is stated there; the bar after them plays what it did.
/// `instrument` is what `new` plays, where that is known.
fn restage(
    score: &mut Score,
    at: usize,
    bars: Range<usize>,
    new: &InstrumentSwitch,
    instrument: Option<Instrument>,
) {
    let part = &score.parts[at];
    let after = (bars.end < part.measure_count()).then(|| state_at(part, bars.end));
    let held = players_in(score, at, bars.clone());
    let was = Was::of(score, at);
    respell_to(score, at, &bars, new.transpose);
    switch_over(&mut score.parts[at], &bars, Some(new), after);
    clef_over(score, at, &bars, instrument, &held);
    turn_keys(score, at, &bars, &was);
}

/// [`restage`] from the first bar to the bar `end`: what states the change there
/// is the part's own, and `end`, where there is such a bar, states what was.
fn lead(
    score: &mut Score,
    at: usize,
    end: usize,
    instrument: Instrument,
    new: &InstrumentSwitch,
    names: NameLanguage,
) {
    let bars = 0..end;
    let held = players_in(score, at, bars.clone());
    let old = played(score, at);
    // Where what the part played is not known, no name is put on it, which the
    // way back to that would be read by.
    let renamed =
        new.instrument != score.parts[at].instrument && old.is_some() && renames(score, at, old);
    let lost = plays(&score.parts[at], None)
        .2
        .unwrap_or_default()
        .to_owned();
    if renamed {
        let told = names_read(score, at, |_| true);
        pin_names(&mut score.parts[at], &told);
    }
    let mut after = state_at(&score.parts[at], end);
    let was = Was::of(score, at);
    respell_to(score, at, &bars, new.transpose);

    let part = &mut score.parts[at];
    if renamed {
        rename_to(part, instrument, names);
    }
    part.transpose = new.transpose;
    part.instrument = new.instrument;
    let own = plays(part, None).2.map(str::to_owned);
    // Every switch after goes on printing what it did, also the way back at
    // `end`, which has no name of its own and so printed the one the part loses.
    let restate = |switch: &mut InstrumentSwitch| {
        if brings_back(switch, new) && (renamed || switch.short.is_none() || switch.short == own) {
            switch.short = None;
        } else if renamed && switch.short.is_none() {
            switch.short = Some(lost.clone());
        }
    };
    let measures = part.staves.iter_mut().flat_map(|staff| &mut staff.measures);
    measures
        .filter_map(|measure| measure.attributes.switch.as_mut())
        .for_each(restate);
    restate(&mut after);
    switch_over(part, &bars, None, Some(after));
    clef_over(score, at, &bars, Some(instrument), &held);
    turn_keys(score, at, &bars, &was);
}

/// What the switches that start at the bars `of` picks read and print by the
/// name of the part at `at`.
struct Told {
    short: String,
    instruments: Vec<(usize, Option<Instrument>)>,
}

/// See [`Told`].
fn names_read(score: &Score, at: usize, of: impl Fn(usize) -> bool) -> Told {
    let part = &score.parts[at];
    Told {
        short: plays(part, None).2.unwrap_or_default().to_owned(),
        instruments: part
            .stretches()
            .into_iter()
            .skip(1)
            .filter(|(bars, _)| of(bars.start))
            .map(|(bars, _)| (bars.start, playing(score, at, bars.start)))
            .collect(),
    }
}

/// Writes into those switches, before that name goes, the instrument where they
/// name none and the short name where they state none.
fn pin_names(part: &mut Part, told: &Told) {
    for staff in &mut part.staves {
        for &(bar, instrument) in &told.instruments {
            let stated = staff.measures.get_mut(bar);
            if let Some(switch) = stated.and_then(|measure| measure.attributes.switch.as_mut()) {
                switch.instrument = switch.instrument.or(instrument);
                switch.short.get_or_insert_with(|| told.short.clone());
            }
        }
    }
}

/// Whether `switch` plays what the part's own `own` does. Where the part is
/// renamed for that, it is a way back whatever short name it states: one stored
/// when another rename took it from the part cannot be told from one typed.
fn brings_back(switch: &InstrumentSwitch, own: &InstrumentSwitch) -> bool {
    (switch.instrument, switch.transpose) == (own.instrument, own.transpose)
}

/// States `new` at the start of `bars` on every staff and nothing else inside
/// them, and `after` at the bar following where that states nothing. A switch
/// that then says what is in force already goes.
fn switch_over(
    part: &mut Part,
    bars: &Range<usize>,
    new: Option<&InstrumentSwitch>,
    after: Option<InstrumentSwitch>,
) {
    for staff in &mut part.staves {
        for (index, measure) in staff.measures.iter_mut().enumerate() {
            let stated = &mut measure.attributes.switch;
            if bars.contains(&index) {
                *stated = new.filter(|_| index == bars.start).cloned();
            } else if index == bars.end && stated.is_none() {
                stated.clone_from(&after);
            }
        }
    }
    drop_unchanged(part);
}

/// [`respell`] for those of `bars` that transpose otherwise than `new`.
fn respell_to(score: &mut Score, at: usize, bars: &Range<usize>, new: Option<Transpose>) {
    let transposes = score.parts[at].transposes();
    let mut runs: Vec<Range<usize>> = Vec::new();
    for bar in bars.clone() {
        if Transpose::between(transposes[bar], new).is_none() {
            continue;
        }
        match runs.last_mut() {
            Some(run) if run.end == bar => run.end += 1,
            _ => runs.push(bar..bar + 1),
        }
    }
    if !runs.is_empty() {
        respell(score, at, &runs, new);
    }
}

/// Gives the bars `bars` of each staff of the part at `at` the clef of
/// `instrument`, or where that is not known the one read before them. `held` is
/// what played them; where that reads the same clef and they open in it, all
/// clefs stay as written.
fn clef_over(
    score: &mut Score,
    at: usize,
    bars: &Range<usize>,
    instrument: Option<Instrument>,
    held: &[(Range<usize>, Option<Instrument>)],
) {
    for (index, staff) in score.parts[at].staves.iter_mut().enumerate() {
        let drums = staff.drum_bars();
        let clef = match instrument {
            Some(instrument) => {
                let clefs = instrument.row().clefs;
                let own = clefs.get(index).copied();
                // Drums take every staff of the part.
                let own = own.or_else(|| instrument.is_drums().then_some(Clef::PERCUSSION));
                // A staff the instrument has no clef for keeps its own, which
                // where it was of drums is what it read around them.
                own.or_else(|| {
                    let turned = bars.clone().any(|bar| drums.get(bar) == Some(&true));
                    turned.then(|| pitched_clef(staff, index, &drums, bars.start))
                })
            }
            None => bars.start.checked_sub(1).map(|bar| clefs_at(staff, bar).1),
        };
        let Some(clef) = clef else {
            continue;
        };
        let turns = bars
            .clone()
            .any(|bar| drums.get(bar) == Some(&!clef.is_percussion()));
        let read = clefs_at(staff, bars.start).0;
        // A bass instrument reads a C clef too, as in `change_to`.
        let reads = read == clef || read.shape == ClefShape::C && clef == Clef::BASS;
        let stays = !turns
            && reads
            && held.iter().all(|&(_, held)| {
                held.is_some_and(|held| {
                    let other = held.row().clefs.get(index);
                    other.is_none_or(|&other| other == clef)
                })
            });
        if !stays {
            start_in(staff, clef, true, slice::from_ref(bars));
        }
    }
}

/// The clef of the pitched bars of the staff at `index` next to those from
/// `from`: the last before them, else the first after.
fn pitched_clef(staff: &Staff, index: usize, drums: &[bool], from: usize) -> Clef {
    let before = (0..from).rev().find(|&bar| drums.get(bar) == Some(&false));
    if let Some(bar) = before {
        return clefs_at(staff, bar).1;
    }
    match (from..drums.len()).find(|&bar| !drums[bar]) {
        Some(bar) => clefs_at(staff, bar).0,
        None if index == 0 => Clef::TREBLE,
        None => Clef::BASS,
    }
}

/// Whether the part has a note.
fn sounding(part: &Part) -> bool {
    events(part).any(|event| matches!(event, Event::Chord(_)))
}

/// Refuses to take the bars `bars` of `part` to drums or from them, `to` saying
/// which each staff is to be of, where a note there would turn with them: a
/// pitch cannot be read as a drum, nor a drum as a pitch.
fn refuse_turning(
    part: &Part,
    bars: Range<usize>,
    to: impl Fn(usize) -> bool,
) -> Result<(), PartRefusal> {
    for (index, staff) in part.staves.iter().enumerate() {
        let (struck, to) = (staff.drum_notes(), to(index));
        let turns = bars
            .clone()
            .filter_map(|bar| staff.measures.get(bar))
            .flat_map(notes_of)
            .any(|note| struck.contains(&note.id) != to);
        if turns {
            return Err(PartRefusal::Drums);
        }
    }
    Ok(())
}

/// The runs of the places at which `within` says yes.
fn runs(within: impl Iterator<Item = bool>) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for (at, _) in within.enumerate().filter(|&(_, within)| within) {
        match runs.last_mut() {
            Some(run) if run.end == at => run.end += 1,
            _ => runs.push(at..at + 1),
        }
    }
    runs
}

/// The key in force in each bar of a staff, and whether the statement that
/// brought it is hidden.
fn keys_of(staff: &Staff) -> Vec<(Key, bool)> {
    let mut running = (Key::default(), false);
    staff
        .measures
        .iter()
        .map(|measure| {
            if let Some(key) = &measure.attributes.key {
                running = (key.clone(), measure.attributes.key_hidden);
            }
            running.clone()
        })
        .collect()
}

/// How the staves of a part read before bars of it change, for putting the keys
/// right where bars turn to drums or back.
struct Was {
    drums: Vec<Vec<bool>>,
    keys: Vec<Vec<(Key, bool)>>,
    /// What sounds as the key of each bar.
    concert: Vec<Key>,
}

impl Was {
    fn of(score: &Score, at: usize) -> Self {
        let part = &score.parts[at];
        let drums: Vec<Vec<bool>> = part.staves.iter().map(Staff::drum_bars).collect();
        // What the other parts say, and where none is pitched there, what this
        // one did.
        let told = bar_keys(score, Some(at));
        let concert = told.into_iter().map(|bar| bar.concert).collect();
        Self {
            keys: part.staves.iter().map(keys_of).collect(),
            drums,
            concert,
        }
    }
}

/// Where bars of the part at `at` have turned to drums or back since `was`,
/// states their keys: an open one that is not printed for drums, the concert
/// key as the instrument writes it for bars that are no longer, and for the bar
/// after `bars` the key it had. Chord names in bars that are no longer of drums
/// are put in the written pitch.
fn turn_keys(score: &mut Score, at: usize, bars: &Range<usize>, was: &Was) {
    let part = &mut score.parts[at];
    let transposes = part.transposes();
    let written = |bar: usize, key: &Key| {
        transposes[bar].map_or_else(|| key.clone(), |by| by.written_key(key))
    };
    for (index, staff) in part.staves.iter_mut().enumerate() {
        let drums = staff.drum_bars();
        let (before, keys) = (&was.drums[index], &was.keys[index]);
        if drums == *before {
            continue;
        }
        let now = keys_of(staff);
        let last = (bars.end + 1).min(staff.measures.len());
        let mut said = bars.start.checked_sub(1).map(|bar| now[bar].0.clone());
        for bar in bars.start..last {
            let turned = before[bar] && !drums[bar];
            let after_drums = !drums[bar] && bar > 0 && drums[bar - 1];
            let (key, hidden) = if drums[bar] {
                (Key::default(), true)
            } else if turned {
                (written(bar, &was.concert[bar]), false)
            } else if bar < bars.end {
                now[bar].clone()
            } else {
                keys[bar].clone()
            };
            // Said at the head of every run of drums, so that a later change of
            // the key before it does not run on into the run.
            let head = drums[bar] && (bar == 0 || !drums[bar - 1]);
            // The first pitched bar after drums states its key even where that
            // is the open one they were in, since what looks for a change of
            // key looks for a statement.
            let states = head || after_drums || said.as_ref() != Some(&key);
            let measure = &mut staff.measures[bar];
            let hidden = hidden && !(after_drums && measure.attributes.key.is_none());
            measure.attributes.key = states.then(|| key.clone());
            measure.attributes.key_hidden = states && hidden;
            said = Some(key);
            if !turned || bar >= bars.end {
                continue;
            }
            let Some(by) = Transpose::between(None, transposes[bar]) else {
                continue;
            };
            let by = spelled_in(by, &was.concert[bar], &written(bar, &was.concert[bar]));
            let events = measure
                .voices
                .iter_mut()
                .flat_map(|voice| &mut voice.events);
            for direction in events.flat_map(Event::directions_mut) {
                if let DirectionKind::Harmony(harmony) = &mut direction.kind {
                    *harmony = harmony.transposed(by);
                }
            }
        }
    }
}

/// The clefs the bar at `bar` of a staff starts and ends in.
fn clefs_at(staff: &Staff, bar: usize) -> (Clef, Clef) {
    let mut found = (Clef::TREBLE, Clef::TREBLE);
    for (measure, time) in staff.measures.iter().zip(metres(staff)).take(bar + 1) {
        let opening = measure.attributes.clef.unwrap_or(found.1);
        let changes = measure.clef_changes(&time);
        let start = match changes.first() {
            Some(&(onset, clef)) if onset == Beats::from_integer(0) => clef,
            _ => opening,
        };
        found = (start, changes.last().map_or(opening, |&(_, clef)| clef));
    }
    found
}

/// What plays the bar at `bar` of the part at `at`: [`played`] where that is the
/// part's own.
pub fn playing(score: &Score, at: usize, bar: usize) -> Option<Instrument> {
    match score.parts.get(at)?.switch_at(bar) {
        Some(_) => score.instrument_at(at, bar),
        None => played(score, at),
    }
}

/// The runs of `bars`, one for each stretch, and what plays each.
fn players_in(
    score: &Score,
    at: usize,
    bars: Range<usize>,
) -> Vec<(Range<usize>, Option<Instrument>)> {
    let stretches = score.parts[at].stretches().into_iter();
    stretches
        .filter_map(|(run, _)| {
            let run = run.start.max(bars.start)..run.end.min(bars.end);
            (!run.is_empty()).then(|| (run.clone(), playing(score, at, run.start)))
        })
        .collect()
}

/// The part's own as a switch that comes back to it states it.
fn own_state(part: &Part) -> InstrumentSwitch {
    InstrumentSwitch {
        instrument: part.instrument,
        transpose: part.transpose,
        short: None,
    }
}

/// What plays the bar at `bar`, as a switch states it.
pub fn state_at(part: &Part, bar: usize) -> InstrumentSwitch {
    let switch = part.switch_at(bar).cloned();
    switch.unwrap_or_else(|| own_state(part))
}

/// The stretch of the part that starts at the measure `measure` of its first
/// staff, which states a change of instrument.
fn stretch_of(part: &Part, measure: Id) -> Option<Range<usize>> {
    let measures = &part.staves.first()?.measures;
    let mut stretches = part.stretches().into_iter().skip(1);
    let (bars, _) = stretches.find(|(bars, _)| {
        let held = measures.get(bars.start);
        held.is_some_and(|held| held.id == measure)
    })?;
    Some(bars)
}

/// The ties whose two notes do not sound one pitch.
fn split_ties(score: &Score) -> HashSet<Id> {
    let mut split = HashSet::new();
    for part in &score.parts {
        if !part.spanners.iter().any(|s| s.kind == SpannerKind::Tie) {
            continue;
        }
        let transposes = part.transposes();
        let heard: HashMap<Id, i32> = part
            .staves
            .iter()
            .flat_map(|staff| staff.measures.iter().zip(&transposes))
            .flat_map(|(measure, &by)| notes_of(measure).map(move |note| (note, by)))
            .filter_map(|(note, by)| {
                Some((note.id, Transpose::sounding_quarters(by, note.pitch()?)))
            })
            .collect();
        let ties = part.spanners.iter().filter(|s| s.kind == SpannerKind::Tie);
        split.extend(
            ties.filter(|tie| heard.get(&tie.from) != heard.get(&tie.to))
                .map(|tie| tie.id),
        );
    }
    split
}

/// Takes off, with the sign each second note then needs, the ties that now join
/// two pitches and are not among `split`, which did before, and those of the
/// part at `at` that run over one of the bar lines `edges` to another
/// instrument: nobody plays one note on two.
fn untie(score: &mut Score, at: usize, edges: &[usize], split: &HashSet<Id>) {
    let places = places(score);
    let mut cut = split_ties(score);
    cut.retain(|tie| !split.contains(tie));
    let over = cut_ties(score, &places, |from, to| {
        from.part == at
            && crosses(&score.parts[at], from.measure, to.measure)
            && edges
                .iter()
                .any(|&edge| from.measure < edge && edge <= to.measure)
    });
    cut.extend(over.into_iter().map(|(tie, ..)| tie));
    if cut.is_empty() {
        return;
    }
    let commands = cut_ties(score, &places, |_, _| true)
        .into_iter()
        .filter(|(tie, ..)| cut.contains(tie))
        .flat_map(|(tie, note, sign)| {
            let sign = sign.map(|sign| Command::SetAccidental {
                note,
                accidental: Some(sign),
            });
            std::iter::once(Command::RemoveSpanner { id: tie }).chain(sign)
        })
        .collect();
    score
        .apply_all(commands)
        .expect("a tie and its note were just read");
}

/// Splits the declared rests of the part at `at` that run over one of the bar
/// lines `edges`, given in ascending order.
fn part_rests(score: &mut Score, at: usize, edges: &[usize]) {
    let commands = split_rests_in(score.parts[at].staves.iter(), edges);
    score.apply_all(commands).expect("a measure was just read");
}

/// The runs of bars in which the part plays its own instrument, a way back to
/// it included.
fn own_bars(part: &Part) -> Vec<Range<usize>> {
    part.stretches()
        .into_iter()
        .filter(|&(_, switch)| plays(part, switch) == plays(part, None))
        .map(|(bars, _)| bars)
        .collect()
}

/// Makes the switches that bring the part's own back, at the starts of `own`,
/// say what that now is. They state no short name, so that they print the
/// part's even where that is renamed or numbered afterwards.
fn say_own(part: &mut Part, own: &[Range<usize>]) {
    let back = own_state(part);
    for staff in &mut part.staves {
        for bars in own {
            let stated = staff.measures.get_mut(bars.start);
            if let Some(switch) = stated.and_then(|measure| measure.attributes.switch.as_mut()) {
                *switch = back.clone();
            }
        }
    }
}

/// Takes off each switch that says what is in force already, which is never
/// stored.
fn drop_unchanged(part: &mut Part) {
    let mut unchanged = Vec::new();
    let mut running = None;
    for (bars, switch) in part.stretches().into_iter().skip(1) {
        if plays(part, switch) == plays(part, running) {
            unchanged.push(bars.start);
        } else {
            running = switch;
        }
    }
    for staff in &mut part.staves {
        for &bar in &unchanged {
            if let Some(measure) = staff.measures.get_mut(bar) {
                measure.attributes.switch = None;
            }
        }
    }
}

/// Whether one of `bars` holds the bar at `index`.
fn within(bars: &[Range<usize>], index: usize) -> bool {
    bars.iter().any(|run| run.contains(&index))
}

/// The command that makes `before` into `after`. Parts are compared by id and
/// content, the ids inside them included.
pub fn between(before: &Score, after: &Score) -> Command {
    let held: HashMap<Id, &Part> = before.parts.iter().map(|part| (part.id, part)).collect();
    let parts = after
        .parts
        .iter()
        // Equality of the model passes over ids, which the written form has.
        .filter(|part| {
            held.get(&part.id)
                .is_none_or(|was| format!("{was:?}") != format!("{part:?}"))
        })
        .cloned()
        .collect();
    Command::SetParts {
        order: after.parts.iter().map(|part| part.id).collect(),
        parts,
        groups: after.groups.clone(),
    }
}

fn staff_events(staff: &Staff) -> impl Iterator<Item = &Event> {
    staff
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
}

fn events(part: &Part) -> impl Iterator<Item = &Event> {
    part.staves.iter().flat_map(staff_events)
}

/// The first of `P1`, `P2` and so on that no part has.
fn free_source_id(score: &Score) -> String {
    (1..)
        .map(|number| format!("P{number}"))
        .find(|free| score.parts.iter().all(|held| held.source_id != *free))
        .expect("there are more numbers than parts")
}

/// Moves or stretches `group` for a part coming in at `at`. Only a group with
/// parts on both sides takes it in.
fn widen(group: &mut PartGroup, at: usize) {
    if at <= group.first {
        group.first += 1;
        group.end += 1;
    } else if at < group.end {
        group.end += 1;
    }
}

/// The clef each event of a staff is read through.
fn clefs_read(staff: &Staff) -> Vec<Clef> {
    let times = metres(staff);
    let mut running = Clef::TREBLE;
    let mut read = Vec::new();
    for (measure, time) in staff.measures.iter().zip(&times) {
        let start = measure.attributes.clef.unwrap_or(running);
        let changes = measure.clef_changes(time);
        for voice in &measure.voices {
            for onset in onsets(&voice.events, time) {
                let change = changes.iter().rev().find(|&&(at, _)| at <= onset);
                read.push(change.map_or(start, |&(_, clef)| clef));
            }
        }
        running = changes.last().map_or(start, |&(_, clef)| clef);
    }
    read
}

/// Writes `clef` at the start of each run of the bars `own` of a staff, and
/// where `alone` says so takes out every other change in them. The other bars
/// go on being read as they were.
fn start_in(staff: &mut Staff, clef: Clef, alone: bool, own: &[Range<usize>]) {
    let read = clefs_read(staff);
    let times = metres(staff);
    // The clef a bar ends in, as it was and as it will stand.
    let (mut was, mut is) = (Clef::TREBLE, Clef::TREBLE);
    for (index, (measure, time)) in staff.measures.iter_mut().zip(&times).enumerate() {
        let ends_in = |measure: &Measure, start: Clef| {
            let changes = measure.clef_changes(time);
            changes.last().map_or(start, |&(_, clef)| clef)
        };
        let opening = measure.attributes.clef.unwrap_or(was);
        was = ends_in(measure, opening);
        let mine = within(own, index);
        if mine && alone {
            measure.attributes.clef = None;
            measure.closing_clef = None;
        }
        for voice in &mut measure.voices {
            for (place, event) in voice.events.iter_mut().enumerate() {
                if mine && (alone || index == 0 && place == 0) {
                    *event.clef_change_mut() = None;
                }
            }
        }
        if index == 0 {
            if mine {
                measure.attributes.clef = Some(clef);
            }
        } else if mine != within(own, index - 1) {
            let wanted = if mine { clef } else { opening };
            measure.attributes.clef = (is != wanted).then_some(wanted);
        }
        is = ends_in(measure, measure.attributes.clef.unwrap_or(is));
    }
    let now = clefs_read(staff);
    let events = staff
        .measures
        .iter_mut()
        .flat_map(|measure| &mut measure.voices)
        .flat_map(|voice| &mut voice.events);
    for (event, (was, is)) in events.zip(read.into_iter().zip(now)) {
        // A rest's height is given as a pitch, which another clef would put
        // somewhere else on the staff.
        if let Event::Rest(rest) = event
            && was != is
        {
            rest.position = None;
        }
    }
}

/// Makes `change`, then gives each note among `ids` the sign it needs where it
/// stands. A reminder stays one: with its own sign where that still names the
/// pitch, else with one of the same kind. A needed quarter-tone sign that the
/// note's own does not decide is left off: the preference between the two forms
/// is the session's, whose pass for missing signs adds it.
fn signed_anew(score: &mut Score, ids: &HashSet<Id>, change: impl FnOnce(&mut Score)) {
    let mut courtesy = HashMap::new();
    score.read_signs(QuarterForm::default(), |note, needed| {
        if ids.contains(&note.id)
            && needed.is_none()
            && let Some(sign) = note.accidental
        {
            courtesy.insert(note.id, sign);
        }
    });
    change(score);
    score.read_signs(QuarterForm::default(), |note, needed| {
        if !ids.contains(&note.id) {
            return;
        }
        let kept = courtesy
            .get(&note.id)
            .zip(note.pitch())
            .and_then(|(&was, pitch)| {
                if was.quarters() == pitch.alter_quarters {
                    return Some(was);
                }
                let form = if was.is_arrowed() {
                    QuarterForm::Arrows
                } else {
                    QuarterForm::Stein
                };
                Accidental::of_quarters(pitch.alter_quarters, form)
            });
        // Brackets mark a reminder, which a sign that is needed is not.
        note.accidental_parentheses &= needed.is_none() && kept.is_some();
        // The pass for missing signs passes over a hidden note.
        let left = note.visible
            && needed.is_some_and(|needed| {
                needed.quarters() % 2 != 0
                    && !needed.is_arrowed()
                    && note.accidental != Some(needed)
            });
        note.accidental = if left { None } else { needed.or(kept) };
    });
}

/// The part whose first staff is the top of the score.
fn top_part(score: &Score) -> Option<usize> {
    score.parts.iter().position(|part| !part.staves.is_empty())
}

/// Shrinks or moves `group` for the part at `at` leaving its place, and says
/// whether it stays.
fn without(group: &mut PartGroup, at: usize) -> bool {
    let size = group.len();
    if at < group.first {
        group.first -= 1;
        group.end -= 1;
    } else if at < group.end {
        group.end -= 1;
    }
    // A group with no symbol only carries a name for its parts.
    let left = group.len();
    left > 1 || left == 1 && (size == 1 || group.symbol == otofu_model::GroupSymbol::None)
}

/// What some files write on the top staff alone goes to the staff `to`, where
/// that has none. `to` is of another part, so `part_break` stays behind.
fn hand_bar_lines(score: &mut Score, from: StaffAt, to: StaffAt) {
    let from = score.parts[from.0].staves[from.1].measures.clone();
    for (held, from) in score.parts[to.0].staves[to.1].measures.iter_mut().zip(from) {
        held.left_barline = held.left_barline.or(from.left_barline);
        if held.right_barline == Barline::Regular {
            held.right_barline = from.right_barline;
        }
        held.ending_start = held.ending_start.take().or(from.ending_start);
        held.ending_stop = held.ending_stop.or(from.ending_stop);
        held.repeat_times = held.repeat_times.or(from.repeat_times);
        held.system_break = held.system_break.or(from.system_break);
        held.staff_size = held.staff_size.or(from.staff_size);
        if held.attributes.time.is_none() {
            held.attributes.time = from.attributes.time;
            held.attributes.time_hidden = from.attributes.time_hidden;
        }
    }
}

/// The metre of each bar of a staff.
pub fn metres(staff: &Staff) -> Vec<TimeSignature> {
    let mut time = TimeSignature::new(4, 4);
    staff
        .measures
        .iter()
        .map(|measure| {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            time.clone()
        })
        .collect()
}

/// The moment each event of a voice starts at.
pub fn onsets(events: &[Event], time: &TimeSignature) -> Vec<Beats> {
    let mut onset = Beats::from_integer(0);
    events
        .iter()
        .map(|event| {
            let at = onset;
            onset += event.whole_notes(time);
            at
        })
        .collect()
}

/// The voice of `measure` that says how long it is, one that rests the whole
/// bar saying nothing of it.
pub fn longest(measure: &Measure, time: &TimeSignature) -> Option<(u8, Beats)> {
    measure
        .voices
        .iter()
        .filter(|voice| {
            !voice
                .events
                .iter()
                .all(|event| event.duration() == Duration::Measure)
        })
        .map(|voice| (voice.number, voice.length(time)))
        .max_by_key(|&(_, length)| length)
}

/// The clef at the start of a staff.
pub fn first_clef(staff: &Staff) -> Clef {
    let Some(measure) = staff.measures.first() else {
        return Clef::TREBLE;
    };
    let time = metres(staff).swap_remove(0);
    match measure.clef_changes(&time).first() {
        Some(&(onset, clef)) if onset == Beats::from_integer(0) => clef,
        _ => measure.attributes.clef.unwrap_or(Clef::TREBLE),
    }
}

/// The key of one bar of the score, and the staff that tells it.
#[derive(Debug, Clone)]
pub struct BarKey {
    /// By part and staff, counted from 0. `None` where no staff is pitched in
    /// the bar.
    pub staff: Option<(usize, usize)>,
    /// The key that staff writes in the bar, and what it transposes by there.
    pub written: Key,
    pub transpose: Option<Transpose>,
    /// Whether the bar states a key on that staff, and its flag that keeps a
    /// key from being printed.
    pub stated: bool,
    pub hidden: bool,
    /// What sounds. An instrument that writes the key as its enharmonic twin
    /// does not change it. A bar that no staff is pitched in has that of the
    /// bar before it, or else of the first after.
    pub concert: Key,
}

/// The key of every bar, told in each by a staff that is pitched in it: one
/// pitched throughout that sounds as written where there is one. A staff that
/// is of drums in some bars tells only in its others, after those that never
/// are, and the staves of the part `last` only where no other part's can.
pub fn bar_keys(score: &Score, last: Option<usize>) -> Vec<BarKey> {
    struct Teller<'a> {
        at: (usize, usize),
        staff: &'a Staff,
        drums: Vec<bool>,
        transposes: Vec<Option<Transpose>>,
        written: Key,
    }
    let mut tellers: Vec<Teller> = score
        .parts
        .iter()
        .enumerate()
        .flat_map(|(part, held)| {
            held.staves
                .iter()
                .enumerate()
                .filter_map(move |(staff, measures)| {
                    let drums = measures.drum_bars();
                    let pitched = drums.is_empty() || drums.contains(&false);
                    pitched.then(|| Teller {
                        at: (part, staff),
                        staff: measures,
                        drums,
                        transposes: held.transposes(),
                        written: Key::default(),
                    })
                })
        })
        .collect();
    // Stable, so that of equals the first of the score tells.
    tellers.sort_by_key(|teller| {
        let part = teller.at.0;
        (
            Some(part) == last,
            teller.drums.contains(&true),
            !sounds_as_written(&score.parts[part]),
        )
    });

    let mut concert: Option<Key> = None;
    // The staff that told the last key, with what it wrote and transposed by.
    let mut before: Option<((usize, usize), Option<Transpose>, Key)> = None;
    let mut keys: Vec<(BarKey, Option<Key>)> = Vec::new();
    for bar in 0..score.measure_count() {
        for teller in &mut tellers {
            let measure = teller.staff.measures.get(bar);
            if let Some(key) = measure.and_then(|measure| measure.attributes.key.as_ref()) {
                teller.written = key.clone();
            }
        }
        let teller = tellers
            .iter()
            .find(|teller| teller.drums.get(bar) != Some(&true));
        let mut key = BarKey {
            staff: None,
            written: Key::default(),
            transpose: None,
            stated: false,
            hidden: false,
            concert: Key::default(),
        };
        if let Some(teller) = teller {
            let attributes = teller.staff.measures.get(bar).map(|held| &held.attributes);
            key.staff = Some(teller.at);
            key.written = teller.written.clone();
            key.transpose = teller.transposes.get(bar).copied().flatten();
            key.stated = attributes.is_some_and(|held| held.key.is_some());
            key.hidden = attributes.is_some_and(|held| held.key_hidden);
            let told = key
                .transpose
                .map_or_else(|| key.written.clone(), |by| by.concert_key(&key.written));
            let keeps = before.as_ref().zip(concert.as_ref()).is_some_and(
                |((staff, by, written), concert)| {
                    let other = *by != key.transpose || *staff != teller.at;
                    *by == key.transpose && *written == key.written
                        || other && same_sound(&told, concert)
                },
            );
            if !keeps {
                concert = Some(told);
            }
            before = Some((teller.at, key.transpose, key.written.clone()));
        }
        let told = concert.clone().filter(|_| key.staff.is_some());
        keys.push((key, told.or_else(|| concert.clone())));
    }

    let mut held = keys
        .iter()
        .find_map(|(_, concert)| concert.clone())
        .unwrap_or_default();
    keys.into_iter()
        .map(|(key, concert)| {
            held = concert.unwrap_or_else(|| held.clone());
            BarKey {
                concert: held.clone(),
                ..key
            }
        })
        .collect()
}

/// Whether a part writes every key as it sounds, under each of its instruments.
fn sounds_as_written(part: &Part) -> bool {
    part.transposes()
        .iter()
        .all(|by| by.is_none_or(|by| by.chromatic % 12 == 0))
}

/// Whether two concert keys are one, or enharmonics of one.
fn same_sound(one: &Key, other: &Key) -> bool {
    match (one.fifths(), other.fifths()) {
        (Some(one), Some(other)) => (one - other).rem_euclid(12) == 0,
        _ => one.same_as(other),
    }
}

fn percussion(clef: Clef) -> bool {
    clef.shape == ClefShape::Percussion
}

/// The staves of a part that comes in, and the bars in which they are short of
/// their metre. What stands on the bar lines is as the top staff of `top` has
/// it, the key is as the part reads it, and every bar rests.
fn resting(
    score: &Score,
    top: usize,
    clefs: &[Clef],
    transpose: Option<Transpose>,
    faulty: &HashSet<usize>,
) -> (Vec<Staff>, Vec<usize>) {
    let staves: Vec<(&Staff, Vec<TimeSignature>)> = score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .map(|staff| (staff, metres(staff)))
        .collect();
    let head = &score.parts[top].staves[0];
    let head_times = metres(head);
    let told = bar_keys(score, None);
    let written_of = |key: &Key| transpose.map_or_else(|| key.clone(), |by| by.written_key(key));
    let concert_of =
        |by: Option<Transpose>, key: &Key| by.map_or_else(|| key.clone(), |by| by.concert_key(key));
    // What sounds, and what the new staves state last, with whether that is
    // printed.
    let mut concert = told.first().map_or_else(Key::default, |first| {
        match first.staff {
            Some(_) => concert_of(first.transpose, &Key::default()),
            // No staff is pitched there.
            None => first.concert.clone(),
        }
    });
    let (mut said, mut hidden) = (Key::default(), false);
    let mut built: Vec<Staff> = clefs.iter().map(|_| Staff::new(Vec::new())).collect();
    let mut short = Vec::new();
    for index in 0..score.measure_count() {
        let Some((from, time)) = std::iter::once((head, &head_times))
            .chain(staves.iter().map(|(staff, times)| (*staff, times)))
            .find_map(|(staff, times)| Some((staff.measures.get(index)?, times.get(index)?)))
        else {
            continue;
        };
        // Where the staff that tells the key changes instrument, or another
        // takes over, the same key may be written otherwise, or another with
        // the same signature.
        let now = &told[index];
        let teller = now.staff.map(|staff| (staff, now.transpose));
        let turns = index > 0
            && teller.is_some()
            && teller
                != told[index - 1]
                    .staff
                    .map(|staff| (staff, told[index - 1].transpose));
        if teller.is_some() && (now.stated || turns) {
            let sounds = concert_of(now.transpose, &now.written);
            if !(turns && same_sound(&sounds, &concert)) {
                concert = sounds;
            }
        }
        let key = written_of(&concert);
        let states = match turns {
            true => key != said,
            false => now.stated || index == 0 && key != Key::default(),
        };
        let key_hidden = match turns && !now.stated {
            true => states && hidden,
            false => now.hidden,
        };
        if states {
            (said, hidden) = (key.clone(), key_hidden);
        }
        let key = states.then_some(key);

        let metre = time.measure_length();
        let played = staves
            .iter()
            .filter_map(|(staff, times)| longest(staff.measures.get(index)?, times.get(index)?))
            .map(|(_, length)| length)
            .max();
        let length = match played {
            Some(length)
                if !faulty.contains(&index)
                    && time.is_printed()
                    && length < metre
                    && length > Beats::from_integer(0) =>
            {
                short.push(index);
                length
            }
            _ => metre,
        };
        let rests = if length == metre {
            vec![Duration::Measure]
        } else {
            // The rests of a pickup lead up to the bar line.
            let start = match index {
                0 => metre - length,
                _ => Beats::from_integer(0),
            };
            time.rests(start, length)
        };

        for (staff, &clef) in built.iter_mut().zip(clefs) {
            let mut voice = Voice::new(1);
            voice.events = rests
                .iter()
                .map(|&duration| Event::Rest(Rest::new(duration)))
                .collect();
            staff.measures.push(Measure {
                number: from.number,
                attributes: MeasureAttributes {
                    clef: (index == 0).then_some(clef),
                    key: key.clone().filter(|_| !percussion(clef)),
                    time: from.attributes.time.clone(),
                    key_hidden,
                    time_hidden: from.attributes.time_hidden,
                    switch: None,
                },
                voices: vec![voice],
                left_barline: from.left_barline,
                right_barline: from.right_barline,
                ending_start: from.ending_start.clone(),
                ending_stop: from.ending_stop,
                multiple_rest: from.multiple_rest,
                repeat_times: from.repeat_times,
                system_break: from.system_break,
                staff_size: from.staff_size,
                ..Measure::default()
            });
        }
    }
    (built, short)
}

/// Whether a direction stands over the score rather than over its staff. The
/// words of a sign are bold, and are taken in whatever else they are.
fn over_the_score(directions: &[Direction], index: usize) -> bool {
    is_for_the_score(directions, index)
        || matches!(&directions[index].kind,
            DirectionKind::Words { text, bold: true, .. } if is_sign_words(text))
}

/// The directions of a measure that stand over the score, each with its moment
/// and the voice, event and place in the list that hold it.
fn over_of(measure: &Measure, time: &TimeSignature) -> Vec<(Beats, [usize; 3])> {
    let mut found = Vec::new();
    for (voice, held) in measure.voices.iter().enumerate() {
        for (event, (held, onset)) in held
            .events
            .iter()
            .zip(onsets(&held.events, time))
            .enumerate()
        {
            let directions = held.directions();
            for (index, direction) in directions.iter().enumerate() {
                if !over_the_score(directions, index) {
                    continue;
                }
                // A metronome mark stands with the words written before it,
                // wherever its own offset puts its playback.
                let offset = match direction.kind {
                    DirectionKind::Metronome { .. } => index
                        .checked_sub(1)
                        .filter(|&before| is_tempo_words(directions, before))
                        .map_or(direction.offset, |before| directions[before].offset),
                    _ => direction.offset,
                };
                found.push((onset + offset, [voice, event, index]));
            }
        }
    }
    found
}

/// Whether two marks say the same, however each is set.
fn says(one: &DirectionKind, other: &DirectionKind) -> bool {
    use DirectionKind::{Coda, Metronome, Rehearsal, Segno, Words};
    match (one, other) {
        (Words { text, .. }, Words { text: other, .. }) => {
            text.trim().to_lowercase() == other.trim().to_lowercase()
        }
        (Rehearsal { text, .. }, Rehearsal { text: other, .. }) => text == other,
        (
            Metronome {
                beat,
                dots,
                per_minute,
                ..
            },
            Metronome {
                beat: other_beat,
                dots: other_dots,
                per_minute: other_per_minute,
                ..
            },
        ) => (beat, dots, per_minute) == (other_beat, other_dots, other_per_minute),
        (Segno, Segno) | (Coda, Coda) => true,
        _ => false,
    }
}

/// Moves what stands over the score from the staff `from` to `to`. What one of
/// the staves `seen` says at the same moment is not said again: it goes with
/// `from`, or stays there where `stays` says the staff does.
fn rehome(
    score: &mut Score,
    from: StaffAt,
    to: StaffAt,
    seen: &[StaffAt],
    stays: bool,
) -> Homeless {
    let staff = |(part, staff): StaffAt| &score.parts[part].staves[staff];
    let times = metres(staff(from));
    let to_times = metres(staff(to));
    let seen: Vec<(&Staff, Vec<TimeSignature>)> = seen
        .iter()
        .map(|&at| (staff(at), metres(staff(at))))
        .collect();
    let said: Vec<Vec<(DirectionKind, Beats)>> = (0..times.len())
        .map(|bar| {
            seen.iter()
                .filter_map(|(staff, times)| Some((staff.measures.get(bar)?, times.get(bar)?)))
                .flat_map(|(measure, time)| {
                    over_of(measure, time)
                        .into_iter()
                        .map(|(moment, [voice, event, index])| {
                            let held = &measure.voices[voice].events[event];
                            (held.directions()[index].kind.clone(), moment)
                        })
                })
                .collect()
        })
        .collect();

    let mut homeless = Vec::new();
    for (bar, time) in times.iter().enumerate() {
        let found = over_of(&score.parts[from.0].staves[from.1].measures[bar], time);
        if found.is_empty() {
            continue;
        }
        // From the back, so that the places before stay as they were found.
        let mut taken = Vec::new();
        for (moment, [voice, event, index]) in found.into_iter().rev() {
            let measure = &mut score.parts[from.0].staves[from.1].measures[bar];
            let onset = onsets(&measure.voices[voice].events, time)[event];
            let held = &mut measure.voices[voice].events[event];
            let kind = &held.directions()[index].kind;
            let twice = said[bar]
                .iter()
                .any(|(said, then)| *then == moment && says(said, kind));
            if twice && stays {
                continue;
            }
            // The words of a metronome mark, where they stay behind because
            // the other staff says them already.
            let directions = held.directions();
            let left = (stays && matches!(kind, DirectionKind::Metronome { .. }))
                .then(|| index.checked_sub(1))
                .flatten()
                .filter(|&before| is_tempo_words(directions, before))
                .map(|before| &directions[before].kind)
                .filter(|words| {
                    said[bar]
                        .iter()
                        .any(|(said, then)| *then == moment && says(said, words))
                })
                .cloned();
            let direction = held.directions_mut().remove(index);
            if !twice {
                // A metronome mark has its own moment of playback, which is
                // not where it stands.
                taken.push((moment, onset + direction.offset, direction, left));
            }
        }
        if taken.is_empty() {
            continue;
        }
        let Some(measure) = score.parts[to.0].staves[to.1].measures.get_mut(bar) else {
            homeless.push(bar);
            continue;
        };
        let mut placed: HashMap<(usize, usize), usize> = HashMap::new();
        for (moment, own, mut direction, left) in taken.into_iter().rev() {
            let host = measure
                .voices
                .iter()
                .enumerate()
                .flat_map(|(voice, held)| {
                    let starts = onsets(&held.events, &to_times[bar]);
                    let ends =
                        held.events.iter().zip(&starts).map(|(event, &start)| {
                            (start, start + event.whole_notes(&to_times[bar]))
                        });
                    ends.enumerate()
                        .map(|(event, (start, end))| {
                            let rank = host_rank(start, end, held.number, moment);
                            (rank, voice, event, start)
                        })
                        .collect::<Vec<_>>()
                })
                .min_by_key(|&(rank, ..)| rank);
            let Some((_, voice, event, onset)) = host else {
                homeless.push(bar);
                continue;
            };
            direction.offset = own - onset;
            let held = measure.voices[voice].events[event].directions_mut();
            // A rehearsal mark goes last, which stacks it outside the note's
            // own; the rest go before them, as in a new score.
            if matches!(direction.kind, DirectionKind::Rehearsal { .. }) {
                held.push(direction);
            } else {
                // A metronome mark goes right after the words of its tempo:
                // those moved with it, or the same ones already there.
                let beside = left.and_then(|words| {
                    held.iter().position(|direction| {
                        says(&direction.kind, &words) && onset + direction.offset == moment
                    })
                });
                let count = placed.entry((voice, event)).or_default();
                let at = beside.map_or(*count, |words| words + 1).min(held.len());
                held.insert(at, direction);
                if at <= *count {
                    *count += 1;
                }
            }
        }
    }
    homeless
}

/// Puts the part at `at` in the transposition `new` and writes its notes, chord
/// names and keys so that it sounds as it did. A stretch of another instrument
/// stays as it is.
pub fn retranspose(score: &mut Score, at: usize, new: Option<Transpose>) {
    let own = own_bars(&score.parts[at]);
    respell(score, at, &own, new);
    let part = &mut score.parts[at];
    part.transpose = new;
    say_own(part, &own);
    drop_unchanged(part);
}

/// `by`, taken from music written in the key `from` to music written in `to`.
/// Where `to` is the enharmonic of the key the interval leads to, the notes are
/// spelled as it has them.
pub(super) fn spelled_in(mut by: Transpose, from: &Key, to: &Key) -> Transpose {
    if let (Some(from), Some(to)) = (from.fifths(), to.fifths()) {
        let turn = 7 * i32::from(by.chromatic) - i32::from(to) + i32::from(from);
        // Between two concert keys there is no such spelling to follow.
        if turn % 12 == 0 {
            by.diatonic = i8::try_from(turn / 12).unwrap_or(by.diatonic);
        }
    }
    by
}

/// Writes the notes, chord names and keys of the bars `bars` of the part at
/// `at` for the transposition `new`, so that they sound as they did. Giving the
/// part or its switches that transposition is left to the caller.
fn respell(score: &mut Score, at: usize, bars: &[Range<usize>], new: Option<Transpose>) {
    // As the other parts have it, where one is pitched.
    let others: Vec<Option<Key>> = bar_keys(score, Some(at))
        .into_iter()
        .map(|bar| {
            let theirs = bar.staff.filter(|&(part, _)| part != at);
            let written = &bar.written;
            theirs.map(|_| {
                bar.transpose
                    .map_or_else(|| written.clone(), |by| by.concert_key(written))
            })
        })
        .collect();
    let ids: HashSet<Id> = score.parts[at]
        .staves
        .iter()
        .flat_map(|staff| staff.measures.iter().enumerate())
        .filter(|&(bar, _)| within(bars, bar))
        .flat_map(|(_, measure)| &measure.voices)
        .flat_map(|voice| &voice.events)
        .flat_map(Event::ids)
        .collect();
    signed_anew(score, &ids, |score| {
        let part = &mut score.parts[at];
        let old = part.transposes();
        let becomes = |bar: usize| if within(bars, bar) { new } else { old[bar] };
        for staff in &mut part.staves {
            let drums = staff.drum_bars();
            let struck = staff.drum_notes();
            // The key in force in each bar, as the staff is now.
            let mut running = Key::default();
            let keys: Vec<Key> = staff
                .measures
                .iter()
                .map(|measure| {
                    if let Some(key) = &measure.attributes.key {
                        running = key.clone();
                    }
                    running.clone()
                })
                .collect();
            let mut written = Key::default();
            // The key the staff states last as it will stand, and whether that
            // is printed.
            let (mut said, mut hidden) = (Key::default(), false);
            for (index, measure) in staff.measures.iter_mut().enumerate() {
                let stated = measure.attributes.key.clone();
                if let Some(key) = &stated {
                    written = key.clone();
                }
                let (from, mine) = (old[index], within(bars, index));
                // A bar of drums has no key or transposition. The bar after
                // them is held against their open key, and states a printed
                // one. A file may go back to pitches inside such a bar.
                if drums[index] {
                    (said, hidden) = (written.clone(), false);
                    if mine && let Some(by) = Transpose::between(from, new) {
                        repitch(measure, &struck, by, &written);
                    }
                    continue;
                }
                let mut key = written.clone();
                if mine {
                    let mut concert =
                        from.map_or_else(|| written.clone(), |by| by.concert_key(&written));
                    // A part's own key may be the enharmonic of the score's,
                    // which the score's then stands for.
                    if let Some(Some(score_key)) = others.get(index)
                        && same_sound(&concert, score_key)
                    {
                        concert = score_key.clone();
                    }
                    // A key signature pushed past seven accidentals comes back
                    // the other way round. The bars beside these say which way
                    // it was, where theirs is written as the key here: another
                    // one would not have led to it.
                    let beside = bars
                        .iter()
                        .find(|run| run.contains(&index))
                        .filter(|_| Transpose::between(from, new).is_some())
                        .into_iter()
                        .flat_map(|run| [run.start.checked_sub(1), Some(run.end)])
                        .flatten()
                        .filter(|&bar| drums.get(bar) == Some(&false))
                        .find_map(|bar| {
                            let (theirs, &by) = (keys.get(bar)?, old.get(bar)?);
                            let sounds =
                                by.map_or_else(|| theirs.clone(), |by| by.concert_key(theirs));
                            let here = from
                                .map_or_else(|| sounds.clone(), |from| from.written_key(&sounds));
                            let alike = Transpose::between(by, new).is_none();
                            (alike && same_sound(&sounds, &concert) && here == written)
                                .then(|| theirs.clone())
                        });
                    key = beside.unwrap_or_else(|| {
                        new.map_or_else(|| concert.clone(), |by| by.written_key(&concert))
                    });
                }
                // Where one transposition gives way to another, before or after
                // this, what was not stated may have to be, and the reverse.
                let turns = index > 0
                    && (from != old[index - 1]
                        || becomes(index) != becomes(index - 1)
                        || drums[index - 1]);
                if turns {
                    let one = slice::from_mut(measure);
                    // After drums the key is stated even where it is theirs.
                    let after_drums = index > 0 && drums[index - 1];
                    let said = (!after_drums).then_some(&said);
                    state_keys(one, said, slice::from_ref(&key));
                    if stated.is_none() || measure.attributes.key.is_none() {
                        measure.attributes.key_hidden = measure.attributes.key.is_some() && hidden;
                    }
                } else if stated.is_some() || index == 0 && key != Key::default() {
                    measure.attributes.key = Some(key.clone());
                }
                if let Some(stated) = &measure.attributes.key {
                    (said, hidden) = (stated.clone(), measure.attributes.key_hidden);
                }
                if !mine {
                    continue;
                }
                let Some(by) = Transpose::between(from, new) else {
                    continue;
                };
                let by = spelled_in(by, &written, &key);
                for event in measure
                    .voices
                    .iter_mut()
                    .flat_map(|voice| &mut voice.events)
                {
                    for direction in event.directions_mut() {
                        if let DirectionKind::Harmony(harmony) = &mut direction.kind {
                            *harmony = harmony.transposed(by);
                        }
                    }
                }
                repitch(measure, &struck, by, &key);
            }
        }
    });
}

/// Moves the pitches of a bar by `by`, spelled by `key`, leaving the notes of
/// `struck`, which are drums.
fn repitch(measure: &mut Measure, struck: &HashSet<Id>, by: Transpose, key: &Key) {
    let events = measure
        .voices
        .iter_mut()
        .flat_map(|voice| &mut voice.events);
    for event in events {
        let Event::Chord(chord) = event else {
            continue;
        };
        let graces = chord.graces.iter_mut().flat_map(|grace| &mut grace.notes);
        for note in graces.chain(&mut chord.notes) {
            if let NotePlacement::Pitched(pitch) = &mut note.placement
                && !struck.contains(&note.id)
            {
                *pitch = pitch.transposed(by, key);
            }
        }
    }
}
