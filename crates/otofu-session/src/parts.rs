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
    NameLanguage, NotePlacement, Part, PartGroup, PartLabel, Rest, Score, Staff, StemDirection,
    TimeSignature, Transpose, Voice,
};
use serde::{Deserialize, Serialize};

use crate::bars::plays;
use crate::change::state_keys;
use crate::{Changed, Pitches, Session};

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
            PartEdit::Add { instrument, .. } | PartEdit::Change { instrument, .. } => {
                Some(instrument)
            }
            _ => None,
        };
        let language = rules::name_language(before, instrument, names);
        let mut after = before.clone();
        let (mut octaves, mut parted, mut replaced) = (0, false, None);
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
            parted,
            homeless,
        }))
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
            let pitched = !percussion(first_clef(own));
            for (staff, &clef) in added.iter_mut().zip(&clefs[held..]) {
                for (measure, own) in staff.measures.iter_mut().zip(&own.measures) {
                    measure.staff_size = own.staff_size;
                    measure.part_break = own.part_break;
                    measure.attributes.switch.clone_from(&own.attributes.switch);
                    if pitched && !percussion(clef) {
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
            for measure in &mut staff.measures {
                measure.part_break = None;
                if let Some(switch) = &mut measure.attributes.switch {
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

/// What the part at `at` plays, for a change to another: its instrument as
/// [`Score::instrument_of`] has it, but a "Bass" with no words to sing is read
/// as the voice and is the string bass, as it sounds under that name.
pub fn played(score: &Score, at: usize) -> Option<Instrument> {
    let part = score.parts.get(at)?;
    match score.instrument_of(at) {
        Some(Instrument::Bass)
            if part.instrument.is_none() && part.transpose.is_none() && !sung(part) =>
        {
            Some(Instrument::DoubleBass)
        }
        found => found,
    }
}

fn sung(part: &Part) -> bool {
    events(part).any(|event| matches!(event, Event::Chord(chord) if !chord.lyrics.is_empty()))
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
        .filter_map(|(note, transpose)| Some(Transpose::sounding(transpose, note.pitch()?)))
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
            if let NotePlacement::Pitched(pitch) = &mut note.placement {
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
/// back; the other stretches stay. Staves and drums are for the whole part.
///
/// A sound chosen for the part is the document's, and is for the caller to
/// drop.
pub fn change_to(
    score: &mut Score,
    at: usize,
    instrument: Instrument,
    names: NameLanguage,
) -> Result<InstrumentChange, PartRefusal> {
    let part = score.parts.get(at).ok_or(PartRefusal::Gone)?;
    if part.instrument == Some(instrument) {
        return Ok(InstrumentChange::default());
    }
    let row = instrument.row();
    // Both are asked of the part as it was.
    let old = played(score, at);
    let name = score.part_name(at);
    let renamed = name.is_empty()
        || old.is_some_and(|old| {
            let read = Instrument::from_name(&name, part.transpose);
            // As in `played`, for a name that was stored as the string bass.
            read == Some(old)
                || old == Instrument::DoubleBass
                    && read == Some(Instrument::Bass)
                    && part.transpose.is_none()
                    && !sung(part)
        });
    let first_clefs: Vec<Clef> = part.staves.iter().map(first_clef).collect();

    let parted = set_staves(score, at, row.clefs, &HashSet::new())?;
    // Asked before the part says anything else: a way back is known by saying
    // what the part does.
    let own = own_bars(&score.parts[at]);
    if Transpose::between(score.parts[at].transpose, row.transpose).is_some() {
        respell(score, at, &own, row.transpose);
    }

    let part = &mut score.parts[at];
    part.transpose = row.transpose;
    // A plain staff is a choice of a staff, not an instrument to name.
    let choice = matches!(instrument, Instrument::TrebleStaff | Instrument::BassStaff);
    if renamed {
        part.name = (!choice).then(|| row.name(names).to_owned());
        part.abbreviation = (!choice).then(|| row.short_name(names).to_owned());
        part.name_display = None;
        part.abbreviation_display = None;
        // A name that has just been put in is printed, whatever the source
        // said of the one before.
        if !choice {
            part.print_name = true;
            part.print_abbreviation = true;
        }
    }
    part.instrument = (!choice).then_some(instrument);
    say_own(part, &own);

    let octaves = match row.range {
        // Notes are not moved for the instrument the part plays already.
        Some(range) if old != Some(instrument) => fit_bars(score, at, &own, range),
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
            start_in(staff, clef, before.is_some(), &own);
        }
    }
    drop_unchanged(part);
    Ok(InstrumentChange { octaves, parted })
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
    let back = InstrumentSwitch {
        instrument: part.instrument,
        transpose: part.transpose,
        short: None,
    };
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

/// Writes `clef` at the start of a staff and wherever its bars `own` come
/// again, and where `alone` says so takes out every other change in them. The
/// other bars go on being read as they were.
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
                if mine && alone || index == 0 && place == 0 {
                    *event.clef_change_mut() = None;
                }
            }
        }
        if index == 0 {
            measure.attributes.clef = Some(clef);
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
/// stands. A reminder stays one.
fn signed_anew(score: &mut Score, ids: &HashSet<Id>, change: impl FnOnce(&mut Score)) {
    let mut courtesy = HashSet::new();
    score.read_signs(|note, needed| {
        if ids.contains(&note.id) && needed.is_none() && note.accidental.is_some() {
            courtesy.insert(note.id);
        }
    });
    change(score);
    score.read_signs(|note, needed| {
        if !ids.contains(&note.id) {
            return;
        }
        let kept = note
            .pitch()
            .filter(|pitch| courtesy.contains(&note.id) && pitch.alter_quarters % 2 == 0)
            .and_then(|pitch| Accidental::from_alter(pitch.alter_quarters / 2));
        // Brackets mark a reminder, which a sign that is needed is not.
        note.accidental_parentheses &= needed.is_none() && kept.is_some();
        note.accidental = needed.or(kept);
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

/// The staff the concert key is read from: a pitched one that sounds as
/// written in every bar where there is one.
pub fn key_reference(score: &Score) -> Option<(usize, usize)> {
    let staves = || {
        score.parts.iter().enumerate().flat_map(|(part, held)| {
            held.staves
                .iter()
                .enumerate()
                .filter(|(_, staff)| !percussion(first_clef(staff)))
                .map(move |(staff, _)| (part, staff))
        })
    };
    staves()
        .find(|&(part, _)| sounds_as_written(&score.parts[part]))
        .or_else(|| staves().next())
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
        _ => one == other,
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
    let reference = key_reference(score);
    let written_of = |key: &Key| transpose.map_or_else(|| key.clone(), |by| by.written_key(key));
    let transposes = reference.map_or_else(Vec::new, |(part, _)| score.parts[part].transposes());
    let transposed = |bar: usize| transposes.get(bar).copied().flatten();
    let concert_of = |bar: usize, key: &Key| {
        transposed(bar).map_or_else(|| key.clone(), |by| by.concert_key(key))
    };
    // The key the reference writes, what sounds there, and what the new staves
    // state last, with whether that is printed.
    let mut written = Key::default();
    let mut concert = concert_of(0, &written);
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
        let held = reference.and_then(|(part, staff)| {
            let measure = score.parts[part].staves[staff].measures.get(index)?;
            Some(&measure.attributes)
        });
        let stated = held.and_then(|held| held.key.as_ref());
        if let Some(key) = stated {
            written = key.clone();
        }
        // Where the reference changes instrument, it may write the same key
        // otherwise, or another key with the same signature.
        let turns = index > 0 && transposed(index) != transposed(index - 1);
        if stated.is_some() || turns {
            let now = concert_of(index, &written);
            if !(turns && same_sound(&now, &concert)) {
                concert = now;
            }
        }
        let key = written_of(&concert);
        let states = match turns {
            true => key != said,
            false => stated.is_some() || index == 0 && key != Key::default(),
        };
        let key_hidden = match turns && stated.is_none() {
            true => states && hidden,
            false => held.is_some_and(|held| held.key_hidden),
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

/// The concert key of each bar as the other parts have it, from a staff chosen
/// as [`key_reference`] chooses one.
fn concert_keys(score: &Score, but: usize) -> Vec<Option<Key>> {
    let staves = || {
        score
            .parts
            .iter()
            .enumerate()
            .filter(|&(part, _)| part != but)
            .flat_map(|(_, part)| part.staves.iter().map(move |staff| (part, staff)))
            .filter(|(_, staff)| !percussion(first_clef(staff)))
    };
    let Some((part, staff)) = staves()
        .find(|&(part, _)| sounds_as_written(part))
        .or_else(|| staves().next())
    else {
        return Vec::new();
    };
    let mut written = Key::default();
    staff
        .measures
        .iter()
        .zip(part.transposes())
        .map(|(measure, transpose)| {
            if let Some(key) = &measure.attributes.key {
                written = key.clone();
            }
            Some(transpose.map_or_else(|| written.clone(), |by| by.concert_key(&written)))
        })
        .collect()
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
    let others = concert_keys(score, at);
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
            if percussion(first_clef(staff)) {
                continue;
            }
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
                    key = new.map_or_else(|| concert.clone(), |by| by.written_key(&concert));
                }
                // Where one transposition gives way to another, before or after
                // this, what was not stated may have to be, and the reverse.
                let turns =
                    index > 0 && (from != old[index - 1] || becomes(index) != becomes(index - 1));
                if turns {
                    let one = slice::from_mut(measure);
                    state_keys(one, Some(&said), slice::from_ref(&key));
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
                    let Event::Chord(chord) = event else {
                        continue;
                    };
                    let graces = chord.graces.iter_mut().flat_map(|grace| &mut grace.notes);
                    for note in graces.chain(&mut chord.notes) {
                        if let NotePlacement::Pitched(pitch) = &mut note.placement {
                            *pitch = pitch.transposed(by, &key);
                        }
                    }
                }
            }
        }
    });
}
