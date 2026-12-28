//! The lines that stand before the bars: titles, parts and groups.
//!
//! What a `part` or `group` line comes to is worked out on a copy of the score,
//! by [`otofu_session::parts`] where the editors do the same, and put in as one
//! command.

use std::collections::{HashMap, HashSet};

use otofu_document::Document;
use otofu_model::{Clef, ClefShape, DirectionKind, Event, GroupSymbol, Id, PartGroup, Score};
use otofu_session::parts::{self, NewPart, PartRefusal};
use otofu_session::{BarChange, Parts};

use super::lost::{Lost, add_lost};
use super::metre::Metred;
use super::script_error;
use super::session::{Work, refusal_words};
use crate::build;
use crate::check::check;
use crate::finding::Finding;
use crate::form::{self, Field, Interval, PartItem, PartSpec, Statement};
use crate::place;
use crate::show;

/// Carries out a header, `part` or `group` line. What says only what is so
/// already changes nothing. `said` holds the groups that lines of this script
/// have named, which a later one does not replace.
pub(super) fn carry(
    work: &mut Work,
    statement: &Statement,
    line: usize,
    said: &mut HashSet<Id>,
    metred: &mut Metred,
    lost: &mut Lost,
) -> Result<(), Finding> {
    match statement {
        Statement::Header { field, value } => {
            header(work, *field, value.as_deref());
            Ok(())
        }
        Statement::Part { id, part } => {
            let held = place::part_ids(work.score())
                .iter()
                .position(|held| held == id);
            match (held, part) {
                (Some(at), Some(spec)) => alter(work, at, spec, line, metred, lost),
                (Some(at), None) => remove(work, at, line, lost),
                (None, Some(spec)) => add(work, id, spec, line, metred, lost),
                (None, None) => Err(unknown(work.score(), id, line)),
            }
        }
        Statement::Group {
            symbol,
            first,
            last,
            name,
        } => group(
            work,
            *symbol,
            (first, last),
            name.as_deref(),
            line,
            said,
            lost,
        ),
        _ => Ok(()),
    }
}

fn unknown(score: &Score, id: &str, line: usize) -> Finding {
    script_error(
        "part-unknown",
        line,
        format!(
            "there is no part {id}; the parts are: {}",
            place::part_ids(score).join(", ")
        ),
    )
}

/// A hint on something of the part called `id` that the edit took away or wrote
/// anew.
fn told(code: &'static str, id: Option<&str>, what: impl Into<String>) -> (Finding, Option<Id>) {
    let mut finding = Finding::hint(code, what);
    finding.part = id.map(str::to_string);
    (finding, None)
}

fn header(work: &mut Work, field: Field, value: Option<&str>) {
    let of = |info: &mut otofu_model::ScoreInfo, new: Option<Option<String>>| {
        let held = match field {
            Field::Title => &mut info.title,
            Field::Subtitle => &mut info.subtitle,
            Field::Composer => &mut info.composer,
            Field::Arranger => &mut info.arranger,
            Field::Lyricist => &mut info.lyricist,
            Field::Copyright => &mut info.copyright,
        };
        match new {
            Some(new) => *held = new,
            None => return held.clone().filter(|held| !held.is_empty()),
        }
        None
    };
    let value = value.filter(|value| !value.is_empty()).map(str::to_string);
    if of(&mut work.score().info.clone(), None) != value {
        work.change(|score| {
            of(&mut score.info, Some(value));
        });
    }
}

/// What a part line says, each thing once.
#[derive(Default)]
struct Said<'a> {
    clefs: Option<&'a [Clef]>,
    short: Option<&'a str>,
    sounds: Option<Interval>,
    before: Option<&'a str>,
}

impl<'a> Said<'a> {
    fn of(spec: &'a PartSpec) -> Self {
        let mut said = Self::default();
        for item in &spec.items {
            match item {
                PartItem::Clefs(clefs) if !clefs.is_empty() => said.clefs = Some(clefs),
                PartItem::Clefs(_) => {}
                PartItem::Short(short) => said.short = Some(short),
                PartItem::Sounds(interval) => said.sounds = Some(*interval),
                PartItem::Before(id) => said.before = Some(id),
            }
        }
        said
    }
}

fn filled(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

fn percussion(clef: Clef) -> bool {
    clef.shape == ClefShape::Percussion
}

/// Changes the parts or the groups on a copy of the score and puts in what
/// differs, so that the parts that stay are called as before: a name made of a
/// part's place would otherwise pass to a neighbour.
fn change_parts<T>(
    work: &mut Work,
    line: usize,
    change: impl FnOnce(&mut Score) -> T,
) -> Result<T, Finding> {
    let before = work.score();
    let names: HashMap<Id, String> = before
        .parts
        .iter()
        .map(|part| part.id)
        .zip(place::part_ids(before))
        .collect();
    let mut after = before.clone();
    let made = change(&mut after);
    let moved = after
        .parts
        .iter()
        .zip(place::part_ids(&after))
        .any(|(part, now)| names.get(&part.id).is_some_and(|was| *was != now));
    if moved {
        for part in &mut after.parts {
            if let Some(was) = names.get(&part.id) {
                part.source_id.clone_from(was);
            }
        }
    }
    let command = parts::between(before, &after);
    work.apply(vec![command])
        .map_err(|findings| script_error("refused", line, findings[0].message.clone()))?;
    Ok(made)
}

fn lose_marks(lost: &mut Lost, before: &Score, bars: Vec<usize>) {
    for bar in bars {
        let what = "a tempo, rehearsal mark or sign of the bar";
        let finding = Finding::hint("lost", what).at_bar(before, bar);
        lost.push((finding, None));
    }
}

fn add(
    work: &mut Work,
    id: &str,
    spec: &PartSpec,
    line: usize,
    metred: &mut Metred,
    lost: &mut Lost,
) -> Result<(), Finding> {
    let said = Said::of(spec);
    work.first_staff()
        .map_err(|why| script_error("refused", line, why))?;
    let score = work.score();
    let at = match said.before {
        Some(before) => place_of(score, before, line)?,
        None => score.parts.len(),
    };
    let faulty = faulty_bars(score);
    let part = NewPart {
        instrument: None,
        source_id: id.to_string(),
        name: spec.name.as_deref().and_then(filled),
        short: said.short.and_then(filled),
        clefs: said.clefs.unwrap_or(&[Clef::TREBLE]).to_vec(),
        transpose: said.sounds.and_then(build::transpose_of),
    };
    let before = score.clone();
    let put = change_parts(work, line, |score| parts::put_in(score, at, part, &faulty))?;
    lose_marks(lost, &before, put.homeless);
    for staff in &work.score().parts[at].staves {
        metred.short.extend(
            put.short
                .iter()
                .filter_map(|&bar| staff.measures.get(bar))
                .map(|measure| measure.id),
        );
    }
    Ok(())
}

/// The bars, counted from 0, whose shortness is a mistake, which rests that
/// come in do not take over.
fn faulty_bars(score: &Score) -> HashSet<usize> {
    check(score)
        .into_iter()
        .filter(|finding| finding.code == "bar-short")
        .filter_map(|finding| Some(finding.position? - 1))
        .collect()
}

/// The place that `before=` names: that of the part, and past the last for
/// `none`.
fn place_of(score: &Score, before: &str, line: usize) -> Result<usize, Finding> {
    let ids = place::part_ids(score);
    match ids.iter().position(|held| held == before) {
        Some(at) => Ok(at),
        None if before == "none" => Ok(ids.len()),
        None => Err(unknown(score, before, line)),
    }
}

fn symbol_name(symbol: GroupSymbol) -> &'static str {
    match symbol {
        GroupSymbol::Brace => "brace",
        GroupSymbol::Line => "line",
        GroupSymbol::Bracket | GroupSymbol::None => "bracket",
    }
}

fn span_of(score: &Score, group: &PartGroup) -> String {
    let ids = place::part_ids(score);
    let id = |at: usize| ids.get(at).map_or("?", String::as_str);
    format!("{}-{}", id(group.first), id(group.end.saturating_sub(1)))
}

/// What is said of a group that is left with one part and goes.
fn lose_group(lost: &mut Lost, score: &Score, group: &PartGroup) {
    let what = format!(
        "the {} over {}, which is left with one part",
        symbol_name(group.symbol),
        span_of(score, group)
    );
    lost.push(told("lost", None, what));
}

fn remove(work: &mut Work, at: usize, line: usize, lost: &mut Lost) -> Result<(), Finding> {
    let before = work.score().clone();
    // A refusal leaves the copy, and so the score, as it was.
    let homeless =
        change_parts(work, line, |score| parts::take_out(score, at))?.map_err(|refusal| {
            let why = match refusal {
                PartRefusal::LastPart => {
                    "a score keeps one part at least: write the line of the new part first, \
                     then the one that takes this away"
                }
                PartRefusal::Drums | PartRefusal::Gone => "this part cannot be taken out",
            };
            script_error("refused", line, why)
        })?;
    let named = before.parts[at]
        .staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .flat_map(Event::directions)
        .any(|direction| matches!(direction.kind, DirectionKind::Harmony(_)));
    if named {
        let id = &place::part_ids(&before)[at];
        lost.push(told("lost", Some(id), "the chord names that stood on it"));
    }
    for group in &before.groups {
        if group.symbol != GroupSymbol::None && group.contains(at) && group.len() == 2 {
            lose_group(lost, &before, group);
        }
    }
    lose_marks(lost, &before, homeless);
    Ok(())
}

fn alter(
    work: &mut Work,
    at: usize,
    spec: &PartSpec,
    line: usize,
    metred: &mut Metred,
    lost: &mut Lost,
) -> Result<(), Finding> {
    let said = Said::of(spec);
    let score = work.score();
    let ids = place::part_ids(score);
    let id = ids[at].clone();
    let part = &score.parts[at];

    // Everything is looked at before anything is changed.
    // What it stands before afterwards, `None` for the end, where `before=`
    // asks for another place. Kept by id: parting a staff puts parts in.
    let target = match said.before {
        Some(before) => {
            let next = place_of(score, before, line)?;
            (next - usize::from(next > at) != at).then(|| score.parts.get(next).map(|part| part.id))
        }
        None => None,
    };
    // Another number of staves, or to or from percussion.
    let mut staves = None;
    let mut clefs = Vec::new();
    if let Some(new) = said.clefs {
        let mut drums = false;
        for (staff, (held, &clef)) in part.staves.iter().zip(new).enumerate() {
            let held = show::first_clef(held);
            if percussion(held) != percussion(clef) {
                drums = true;
            }
            // As `show` writes it, which has treble for a clef without a name.
            else if form::clef_name(held).unwrap_or("treble")
                != form::clef_name(clef).unwrap_or("treble")
            {
                clefs.push((staff, clef));
            }
        }
        if drums || new.len() != part.staves.len() {
            staves = Some(new);
        }
    }

    let name = spec.name.as_deref().map(filled);
    let name = name.filter(|name| *name != part.name.clone().filter(|held| !held.is_empty()));
    let short = said.short.map(filled);
    let short =
        short.filter(|short| *short != part.abbreviation.clone().filter(|held| !held.is_empty()));
    // The staves first, since this alone can be refused.
    if let Some(new) = staves {
        change_staves(work, at, new, line, metred, lost)?;
    }
    if name.is_some() || short.is_some() {
        change_parts(work, line, |score| {
            let part = &mut score.parts[at];
            // The printed form of a name goes before the name itself.
            if let Some(name) = name {
                part.name = name;
                part.name_display = None;
                part.print_name = true;
            }
            if let Some(short) = short {
                part.abbreviation = short;
                part.abbreviation_display = None;
                part.print_abbreviation = true;
            }
        })?;
    }

    for (staff, clef) in clefs {
        if work.score().measure_count() == 0 {
            break;
        }
        let fail = |why: String| script_error("refused", line, why);
        let range = work
            .range((at, staff), (at, staff), 0..1, false)
            .map_err(fail)?;
        let edit = work
            .session()
            .change_bars(&range, BarChange::Clef(clef))
            .map_err(|why| fail(refusal_words(why)))?;
        work.apply(edit.commands)
            .map_err(|findings| fail(findings[0].message.clone()))?;
        if form::clef_name(show::first_clef(&work.score().parts[at].staves[staff]))
            != form::clef_name(clef)
        {
            return Err(fail(format!("the clef of {id} cannot be changed")));
        }
    }

    if let Some(interval) = said.sounds {
        let held = work.score().parts[at].transpose;
        let new = build::transpose_of(interval);
        if held.and_then(Interval::of) != new.and_then(Interval::of) {
            let events = || {
                work.score().parts[at]
                    .staves
                    .iter()
                    .flat_map(|staff| &staff.measures)
                    .flat_map(|measure| &measure.voices)
                    .flat_map(|voice| &voice.events)
            };
            let sung = events().any(|event| matches!(event, Event::Chord(_)));
            let named = events()
                .flat_map(Event::directions)
                .any(|direction| matches!(direction.kind, DirectionKind::Harmony(_)));
            change_parts(work, line, |score| parts::retranspose(score, at, new))?;
            if sung || named {
                // Chord names are put over a part to be read with another as
                // often as with its own notes, so where they went is said.
                let what = match named {
                    true => format!(
                        "its notes, key signatures and chord names are written anew for \
                         sounds={interval}, so that it sounds as before: the chord names are now \
                         in its written pitch"
                    ),
                    false => format!(
                        "its notes and key signatures are written anew for sounds={interval}, so \
                         that it sounds as before"
                    ),
                };
                lost.push(told("respelled", Some(&id), what));
            }
        }
    }

    // Last, since all the above finds the part at the place it has.
    if let Some(target) = target {
        let before = work.score().clone();
        let next = before
            .parts
            .iter()
            .position(|part| Some(part.id) == target)
            .unwrap_or(before.parts.len());
        let to = next - usize::from(next > at);
        let homeless = change_parts(work, line, |score| parts::move_to(score, at, to))?;
        for group in &before.groups {
            let stays = |held: &PartGroup| held.id == group.id;
            if group.symbol != GroupSymbol::None && !work.score().groups.iter().any(stays) {
                lose_group(lost, &before, group);
            }
        }
        lose_marks(lost, &before, homeless);
    }
    Ok(())
}

/// Gives the part at `at` a staff for each of `clefs`, or takes it to or from
/// percussion, and says what went.
fn change_staves(
    work: &mut Work,
    at: usize,
    clefs: &[Clef],
    line: usize,
    metred: &mut Metred,
    lost: &mut Lost,
) -> Result<(), Finding> {
    let before = work.score().clone();
    let held = before.parts[at].staves.len();
    let faulty = faulty_bars(&before);
    // A refusal leaves the copy, and so the score, as it was.
    let parted = change_parts(work, line, |score| {
        parts::set_staves(score, at, clefs, &faulty)
    })?
    .map_err(|refusal| {
        let why = match refusal {
            PartRefusal::Drums => {
                "a part with notes does not change to or from percussion; add a new part"
            }
            PartRefusal::LastPart | PartRefusal::Gone => "the staves of this part cannot change",
        };
        script_error("bad-item", line, why)
    })?;

    let after = work.score();
    for staff in after.parts[at].staves.iter().skip(held) {
        metred.short.extend(
            parted
                .short
                .iter()
                .filter_map(|&bar| staff.measures.get(bar))
                .map(|measure| measure.id),
        );
    }
    let ids = place::part_ids(after);
    let id = &ids[at];
    let mut lose = |what: String| lost.push(told("lost", Some(id), what));
    let numbered = |staff: &usize| format!("{id}.{}", staff + 1);
    // The new parts stand right below, in the order of their staves.
    for (staff, new) in parted.split.iter().zip(&ids[at + 1..]) {
        lose(format!(
            "its staff {}, which is now a part of its own, {new}",
            numbered(staff)
        ));
    }
    for staff in &parted.dropped {
        lose(format!(
            "its staff {}, which held only rests",
            numbered(staff)
        ));
    }
    if parted.curves > 0 {
        lose("the ties and slurs between the staves that parted".to_string());
    }
    if parted.returned {
        lose("the drawing of its notes on a staff that parted from theirs".to_string());
    }
    lose_marks(lost, &before, parted.homeless);
    Ok(())
}

/// Adds a group, or gives a name to the one there is. It takes the place of the
/// groups of its symbol that lie within it or cross it; one around it stays.
fn group(
    work: &mut Work,
    symbol: GroupSymbol,
    (first, last): (&str, &str),
    name: Option<&str>,
    line: usize,
    said: &mut HashSet<Id>,
    lost: &mut Lost,
) -> Result<(), Finding> {
    let score = work.score();
    let ids = place::part_ids(score);
    let index = |id: &str| ids.iter().position(|held| held == id);
    // Ids may hold dashes themselves.
    let range = format!("{first}-{last}");
    let ends = range
        .match_indices('-')
        .find_map(|(at, _)| Some((index(&range[..at])?, index(&range[at + 1..])?)));
    let Some((first, last)) = ends.filter(|(first, last)| first <= last) else {
        return Err(script_error(
            "part-unknown",
            line,
            format!(
                "{range} is not a run of parts from the upper to the lower; the parts are: {}",
                ids.join(", ")
            ),
        ));
    };
    let end = last + 1;
    let name = name.map(filled);

    let filled_name = |group: &PartGroup| group.name.clone().filter(|held| !held.is_empty());
    let same: Vec<&PartGroup> = score
        .groups
        .iter()
        .filter(|group| group.symbol == symbol && group.first == first && group.end == end)
        .collect();
    // Of two over the same parts, the one the line reads as.
    let there = same
        .iter()
        .find(|group| name.as_ref().is_none_or(|name| *name == filled_name(group)))
        .or(same.first());
    if let Some(group) = there {
        let id = group.id;
        said.insert(id);
        if let Some(name) = name.clone().filter(|name| *name != filled_name(group)) {
            change_parts(work, line, |score| {
                for group in score.groups.iter_mut().filter(|group| group.id == id) {
                    group.name.clone_from(&name);
                }
            })?;
        }
        return Ok(());
    }

    let met: Vec<&PartGroup> = score
        .groups
        .iter()
        .filter(|group| {
            group.symbol == symbol
                && !said.contains(&group.id)
                && group.first < end
                && first < group.end
                && !(group.first <= first && end <= group.end)
        })
        .collect();
    let within = |group: &PartGroup| first <= group.first && group.end <= end;
    // One inside another that goes stays where it is, inside the new one.
    let replaced: Vec<&PartGroup> = met
        .iter()
        .copied()
        .filter(|group| {
            !within(group)
                || !met.iter().any(|other| {
                    other.id != group.id
                        && within(other)
                        && other.first <= group.first
                        && group.end <= other.end
                })
        })
        .collect();
    for group in &replaced {
        let what = format!(
            "the {} over {}, which this one takes the place of",
            symbol_name(symbol),
            span_of(score, group)
        );
        lost.push(told("lost", None, what));
    }
    // What a line leaves out stays.
    let held = match replaced[..] {
        [one] => Some(one.clone()),
        _ => None,
    };
    let gone: HashSet<Id> = replaced.iter().map(|group| group.id).collect();
    let group = PartGroup {
        id: Id::UNASSIGNED,
        first,
        end,
        symbol,
        name: match name {
            Some(name) => name,
            None => held.as_ref().and_then(|held| held.name.clone()),
        },
        abbreviation: held.as_ref().and_then(|held| held.abbreviation.clone()),
        barline: held
            .as_ref()
            .map_or(symbol != GroupSymbol::Line, |held| held.barline),
    };
    change_parts(work, line, |score| {
        let at = score
            .groups
            .iter()
            .position(|group| gone.contains(&group.id))
            .unwrap_or(score.groups.len());
        score.groups.retain(|group| !gone.contains(&group.id));
        score.groups.insert(at, group);
    })?;
    let added = work
        .score()
        .groups
        .iter()
        .find(|group| group.symbol == symbol && group.first == first && group.end == end);
    said.extend(added.map(|group| group.id));
    Ok(())
}

/// Puts right what a document keeps by part outside the score, `before` being
/// the score it was opened with. Gives what the user chose and lost.
pub(super) fn follow(document: &mut Document, before: &Score, after: &Score) -> Vec<Finding> {
    let has = |score: &Score, id: Id| score.parts.iter().any(|part| part.id == id);
    let removed: Vec<(Id, String)> = before
        .parts
        .iter()
        .map(|part| part.id)
        .zip(place::part_ids(before))
        .filter(|&(id, _)| !has(after, id))
        .collect();
    let added: Vec<Id> = after
        .parts
        .iter()
        .map(|part| part.id)
        .filter(|&id| !has(before, id))
        .collect();
    let mut notes = Vec::new();
    let names = |parts: &Parts, id: Id| matches!(parts, Parts::Only(ids) if ids.contains(&id));
    for (id, name) in &removed {
        let mut lose = |what: &str| {
            let (finding, _) = told("lost", Some(name), what);
            add_lost(&mut notes, finding);
        };
        if document.sounds.iter().any(|sound| sound.part == *id) {
            lose("the instrument and volume chosen for it");
        }
        if document
            .part_layouts
            .iter()
            .any(|layout| names(&layout.parts, *id))
        {
            lose("the page settings of its own part");
        }
        document.sounds.retain(|sound| sound.part != *id);
    }
    // A new part may be given a number that settings left in the file name.
    let stale: Vec<Id> = removed
        .iter()
        .map(|(id, _)| *id)
        .chain(added.iter().copied())
        .collect();
    document
        .part_layouts
        .retain(|layout| !stale.iter().any(|&id| names(&layout.parts, id)));
    if let Parts::Only(shown) = &mut document.options.parts {
        shown.retain(|&id| has(after, id));
        shown.extend(added);
        if shown.is_empty() {
            document.options.parts = Parts::All;
        }
    }
    notes
}
