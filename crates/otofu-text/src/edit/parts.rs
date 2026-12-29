//! The lines that stand before the bars: titles, parts and groups.
//!
//! What a `part` or `group` line comes to is worked out on a copy of the score,
//! by [`otofu_session::parts`] where the editors do the same, and put in as one
//! command.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use otofu_document::{Document, Sound};
use otofu_model::{
    Beats, Clef, ClefShape, Command, DirectionKind, Event, GroupSymbol, Id, Instrument,
    NameLanguage, PartGroup, Score, SpannerKind, Staff, Transpose,
};
use otofu_session::parts::{self, NewPart, PartRefusal, Parted, metres, rules};
use otofu_session::{BarChange, Parts};

use super::lost::{Lost, add_lost};
use super::metre::Metred;
use super::script_error;
use super::session::{Work, refusal_words};
use crate::build;
use crate::check::check;
use crate::finding::Finding;
use crate::form::{self, Field, Interval, PartItem, PartSpec, Statement, SwitchSpec};
use crate::place;
use crate::show;

/// Carries out a header, `part` or `group` line. What says only what is so
/// already changes nothing. `said` holds the groups that lines of this script
/// have named, which a later one does not replace. `replaced` gets the parts
/// that `instrument=` gives something else to play.
pub(super) fn carry(
    work: &mut Work,
    statement: &Statement,
    line: usize,
    said: &mut HashSet<Id>,
    metred: &mut Metred,
    lost: &mut Lost,
    replaced: &mut HashSet<Id>,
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
                (Some(at), Some(spec)) => alter(work, at, spec, line, metred, lost, replaced),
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
    instrument: Option<Instrument>,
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
                PartItem::Instrument(instrument) => said.instrument = Some(*instrument),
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
    // What the instrument gives where the line says nothing.
    let table = said.instrument.map(|instrument| {
        NewPart::of(
            instrument,
            rules::name_language(score, Some(instrument), NameLanguage::English),
        )
    });
    let table = table.unwrap_or_else(|| NewPart {
        instrument: None,
        source_id: String::new(),
        name: None,
        short: None,
        clefs: vec![Clef::TREBLE],
        transpose: None,
    });
    let part = NewPart {
        source_id: id.to_string(),
        name: spec.name.as_deref().map_or(table.name, filled),
        short: said.short.map_or(table.short, filled),
        clefs: said.clefs.map_or(table.clefs, <[Clef]>::to_vec),
        transpose: said.sounds.map_or(table.transpose, build::transpose_of),
        instrument: table.instrument,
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
    replaced: &mut HashSet<Id>,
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
    // What it played before the line. A part that plays the instrument named
    // already is left as it is, with its number and clefs, and at most has the
    // instrument written down.
    let had = parts::played(score, at);
    let instrument = said.instrument.filter(|&new| had != Some(new));
    let stated = said
        .instrument
        .filter(|&new| had == Some(new) && part.instrument.is_none());
    if let (Some(new), Some(clefs)) = (instrument, said.clefs)
        && clefs.len() != new.row().clefs.len()
    {
        let staves = |count: usize| match count {
            1 => "1 staff".to_string(),
            _ => format!("{count} staves"),
        };
        let message = format!(
            "{} has {} and clefs= names {}: leave clefs= out",
            form::instrument_name(new),
            staves(new.row().clefs.len()),
            clefs.len()
        );
        return Err(script_error("bad-item", line, message));
    }
    let sounded = part.transpose;

    // The instrument first, so that what else the line says wins over it.
    if let Some(new) = instrument {
        change_instrument(work, at, new, line, metred, lost)?;
        if parts::played(work.score(), at) != had {
            replaced.insert(work.score().parts[at].id);
        }
    }

    let part = &work.score().parts[at];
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
    if let Some(new) = staves {
        change_staves(work, at, new, line, metred, lost)?;
    }
    if name.is_some() || short.is_some() || stated.is_some() {
        // A new name that reads as an instrument is left to say it; under any
        // other the part keeps the one it had.
        let keeps = name
            .as_ref()
            .filter(|_| said.instrument.is_none())
            .map(|name| {
                let reads = name
                    .as_deref()
                    .is_some_and(|name| Instrument::from_name(name, None).is_some());
                had.filter(|_| !reads)
            });
        change_parts(work, line, |score| {
            let part = &mut score.parts[at];
            if let Some(keeps) = keeps.or(stated.map(Some)) {
                part.instrument = keeps;
            }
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
            change_parts(work, line, |score| parts::retranspose(score, at, new))?;
        }
    }
    // Said once for the line, whether `sounds=` or `instrument=` brought it
    // about.
    let part = &work.score().parts[at];
    let now = part.transpose.and_then(Interval::of);
    if now != sounded.and_then(Interval::of) {
        let interval = now.unwrap_or(Interval::UNISON);
        let events = || {
            part.staves
                .iter()
                .flat_map(|staff| &staff.measures)
                .flat_map(|measure| &measure.voices)
                .flat_map(|voice| &voice.events)
        };
        let sung = events().any(|event| matches!(event, Event::Chord(_)));
        let named = events()
            .flat_map(Event::directions)
            .any(|direction| matches!(direction.kind, DirectionKind::Harmony(_)));
        if sung || named {
            // Chord names are put over a part to be read with another as often
            // as with its own notes, so where they went is said.
            let what = match named {
                true => format!(
                    "its notes, key signatures and chord names are written anew for \
                     sounds={interval}, so that it sounds as before: the chord names are now in \
                     its written pitch"
                ),
                false => format!(
                    "its notes and key signatures are written anew for sounds={interval}, so that \
                     it sounds as before"
                ),
            };
            lost.push(told("respelled", Some(&id), what));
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
    let faulty = faulty_bars(&before);
    // A refusal leaves the copy, and so the score, as it was.
    let parted = change_parts(work, line, |score| {
        parts::set_staves(score, at, clefs, &faulty)
    })?
    .map_err(|refusal| staves_refused(refusal, line))?;
    tell_parted(work, at, &before, parted, metred, lost);
    Ok(())
}

/// Makes the part at `at` one of `instrument`, as the editors do, and says what
/// went and what moved.
fn change_instrument(
    work: &mut Work,
    at: usize,
    instrument: Instrument,
    line: usize,
    metred: &mut Metred,
    lost: &mut Lost,
) -> Result<(), Finding> {
    let before = work.score().clone();
    let language = rules::name_language(&before, Some(instrument), NameLanguage::English);
    let made = change_parts(work, line, |score| {
        parts::change_to(score, at, instrument, language)
    })?
    .map_err(|refusal| staves_refused(refusal, line))?;
    tell_parted(work, at, &before, made.parted, metred, lost);
    // The clefs the part changed to go with the clef it started in.
    let all = 0..before.measure_count();
    tell_clefs(work, at, &before, all, lost);
    tell_octaves(work, at, made.octaves, instrument, lost);
    Ok(())
}

/// Names the clef changes of the part at `at` within `bars` that are gone since
/// `before`.
fn tell_clefs(work: &Work, at: usize, before: &Score, bars: Range<usize>, lost: &mut Lost) {
    let after = work.score();
    let id = &place::part_ids(after)[at];
    let staves = before.parts[at].staves.iter().zip(&after.parts[at].staves);
    for (number, (was, is)) in staves.enumerate() {
        let kept = clef_change_bars(is);
        for bar in clef_change_bars(was) {
            if bars.contains(&bar) && !kept.contains(&bar) {
                let finding = Finding::hint("lost", "a clef change of the bar");
                let mut finding = finding.at_bar(before, bar);
                finding.part = Some(id.clone());
                finding.staff = (before.parts[at].staves.len() > 1).then_some(number + 1);
                lost.push((finding, None));
            }
        }
    }
}

/// Says that the notes of the part at `at` moved to lie within `instrument`.
fn tell_octaves(work: &Work, at: usize, octaves: i8, instrument: Instrument, lost: &mut Lost) {
    if octaves == 0 {
        return;
    }
    let count = octaves.unsigned_abs();
    let what = format!(
        "its notes are moved {count} {} {}, into the range of {}",
        if count == 1 { "octave" } else { "octaves" },
        if octaves < 0 { "down" } else { "up" },
        form::instrument_name(instrument)
    );
    let id = &place::part_ids(work.score())[at];
    lost.push(told("respelled", Some(id), what));
}

/// The clefs that the staves of a part are to start a bar in, where an
/// `instrument:` line there names the instrument. `None` for a staff that the
/// instrument has no clef for, which reads what the bars before it leave.
pub(super) struct Clefs {
    bar: usize,
    part: usize,
    staves: Vec<Option<Clef>>,
}

/// The clef each bar of `staff` starts in.
fn opening_clefs(staff: &Staff) -> Vec<Clef> {
    let start = Beats::from_integer(0);
    let mut running = Clef::TREBLE;
    metres(staff)
        .iter()
        .zip(&staff.measures)
        .map(|(time, measure)| {
            let changes = measure.clef_changes(time);
            let opening = match changes.first() {
                Some(&(onset, clef)) if onset == start => clef,
                _ => measure.attributes.clef.unwrap_or(running),
            };
            running = changes.last().map_or(opening, |&(_, clef)| clef);
            running = measure.closing_clef.unwrap_or(running);
            opening
        })
        .collect()
}

/// States the clef of each `instrument:` line's bar where it is read in another,
/// or where a `clef=` of an earlier bar of the script would run on into it: the
/// clef is the instrument's unless the bar's own line starts with one. `earlier` tells
/// whether the script writes a clef on a part's staff before a bar. Before the
/// lines go in, so that those of later bars are held against it. Answers the
/// measures that were given one, for [`tidy_clefs`].
pub(super) fn state_clefs(
    work: &mut Work,
    held: &Clefs,
    earlier: impl Fn(usize, usize, usize) -> bool,
) -> Result<Vec<Id>, Vec<Finding>> {
    let mut commands = Vec::new();
    let mut stated = Vec::new();
    let staves = &work.score().parts[held.part].staves;
    for (index, (staff, &clef)) in staves.iter().zip(&held.staves).enumerate() {
        let (Some(clef), Some(measure)) = (clef, staff.measures.get(held.bar)) else {
            continue;
        };
        let other = opening_clefs(staff).get(held.bar) != Some(&clef);
        if other || measure.attributes.clef.is_none() && earlier(held.part, index, held.bar) {
            let mut attributes = measure.attributes.clone();
            attributes.clef = Some(clef);
            stated.push(measure.id);
            commands.push(Command::SetAttributes {
                measure: measure.id,
                attributes,
            });
        }
    }
    work.apply(commands)?;
    Ok(stated)
}

/// Takes off each clef of [`state_clefs`] that says what the bar before leaves
/// in force, now that the lines are in.
pub(super) fn tidy_clefs(work: &mut Work, stated: &[Id]) -> Result<(), Vec<Finding>> {
    let mut commands = Vec::new();
    for staff in work.score().parts.iter().flat_map(|part| &part.staves) {
        let mut running = Clef::TREBLE;
        for (measure, time) in staff.measures.iter().zip(metres(staff)) {
            if stated.contains(&measure.id) && measure.attributes.clef == Some(running) {
                let mut attributes = measure.attributes.clone();
                attributes.clef = None;
                commands.push(Command::SetAttributes {
                    measure: measure.id,
                    attributes,
                });
            }
            running = measure.attributes.clef.unwrap_or(running);
            let changes = measure.clef_changes(&time);
            running = changes.last().map_or(running, |&(_, clef)| clef);
            running = measure.closing_clef.unwrap_or(running);
        }
    }
    work.apply(commands)
}

/// Carries out an `instrument:` line under the bar at `bar` for the part at
/// `at`, by the change an editor makes: from there to the part's next change.
/// What says only what is so already changes nothing. Answers the clefs to
/// hold the bar to, where the line changes to an instrument it names.
pub(super) fn switch(
    work: &mut Work,
    bar: usize,
    at: usize,
    spec: Option<&SwitchSpec>,
    line: usize,
    next: Option<usize>,
    lost: &mut Lost,
) -> Result<Option<Clefs>, Finding> {
    let score = work.score();
    let id = place::part_ids(score)[at].clone();
    let part = &score.parts[at];
    let Some(before) = bar.checked_sub(1) else {
        let named = spec.and_then(|spec| spec.instrument);
        let message = build::first_bar_switch(&id, named);
        return Err(script_error("bad-item", line, message));
    };
    let count = part.measure_count();
    // A bar that the part's staves do not reach has nothing to change.
    if bar >= count {
        return Err(script_error(
            "refused",
            line,
            "not every staff has this bar",
        ));
    }
    let end = part
        .stretches()
        .iter()
        .map(|(run, _)| run.start)
        .find(|&start| start > bar)
        .unwrap_or(count);
    // A change to drums or from them is refused over notes, so it reaches no
    // further than to where the script says another thing.
    let drums = part
        .staves
        .iter()
        .any(|staff| staff.drum_bars().get(bar) == Some(&true));
    let end = match spec.and_then(|spec| spec.instrument) {
        Some(instrument) if instrument.is_drums() != drums => end.min(next.unwrap_or(end)),
        _ => end,
    };
    let bars = bar..end;
    let held = score.clone();

    let Some(spec) = spec else {
        let stated = part
            .staves
            .first()
            .and_then(|staff| staff.measures.get(bar));
        if stated.is_none_or(|measure| measure.attributes.switch.is_none()) {
            return Ok(None);
        }
        let made = change_parts(work, line, |score| parts::drop_switch(score, at, bar))?
            .map_err(|refusal| switch_refused(refusal, line))?;
        let heard = parts::playing(work.score(), at, bar);
        tell_clefs(work, at, &held, bar + 1..end, lost);
        if let Some(heard) = heard {
            tell_octaves(work, at, made.octaves, heard, lost);
        }
        tell_ties(work, at, &held, lost);
        return Ok(None);
    };

    let said = build::switch_said(
        score,
        at,
        &parts::state_at(part, before),
        parts::playing(score, at, before),
        spec,
    );
    // Whether the bar plays what the line says already. A line without a name
    // leaves the instrument to the part's name, which may tell what plays.
    let so = |score: &Score| {
        let part = &score.parts[at];
        let now = parts::state_at(part, bar);
        let heard = match spec.instrument {
            // A change that names no instrument does not say the one the
            // line does, whatever the part's name makes of it.
            Some(instrument) => match part.switch_at(bar) {
                Some(switch) => switch.instrument == Some(instrument),
                None => parts::playing(score, at, bar) == Some(instrument),
            },
            None => now.instrument.is_none_or(|held| {
                Instrument::from_name(&score.part_name(at), said.transpose) == Some(held)
            }),
        };
        heard
            && Transpose::between(now.transpose, said.transpose).is_none()
            && build::same_short(part, &now, &said)
    };
    if so(score) {
        return Ok(None);
    }

    // A change that names no instrument, read as the one the line names, is
    // passed over by `play`, clefs and all.
    let unnamed = part
        .switch_at(bar)
        .is_some_and(|switch| switch.instrument.is_none())
        && parts::playing(score, at, bar) == spec.instrument;
    let mut octaves = 0;
    if let Some(instrument) = spec.instrument {
        let language = rules::name_language(score, Some(instrument), NameLanguage::English);
        let made = change_parts(work, line, |score| {
            parts::play(score, at, bars.clone(), instrument, language)
        })?
        .map_err(|refusal| switch_refused(refusal, line))?;
        octaves = made.octaves;
    }
    // `play` states what the instrument does, and passes over bars that play it.
    if !so(work.score()) {
        change_parts(work, line, |score| {
            parts::restate_switch(score, at, bars.clone(), said.clone());
        })?;
    }
    tell_clefs(work, at, &held, bar + 1..end, lost);
    if let Some(instrument) = spec.instrument {
        tell_octaves(work, at, octaves, instrument, lost);
    }
    tell_ties(work, at, &held, lost);
    Ok(spec.instrument.map(|instrument| {
        let row = instrument.row();
        let staves = &work.score().parts[at].staves;
        let staves = staves.iter().enumerate().map(|(index, staff)| {
            let own = row.clefs.get(index)?;
            match unnamed {
                true => Some(*own),
                // As `play` has left it, which may be a clef the instrument
                // reads besides its own.
                false => opening_clefs(staff).get(bar).copied(),
            }
        });
        Clefs {
            bar,
            part: at,
            staves: staves.collect(),
        }
    }))
}

/// Names the ties of the part at `at` that are gone since `before`, taken off
/// where they would join two instruments.
fn tell_ties(work: &Work, at: usize, before: &Score, lost: &mut Lost) {
    let after = work.score();
    let kept: HashSet<Id> = after.parts[at]
        .spanners
        .iter()
        .map(|spanner| spanner.id)
        .collect();
    let id = &place::part_ids(after)[at];
    let part = &before.parts[at];
    let place_of = |note: Id| {
        part.staves.iter().enumerate().find_map(|(staff, held)| {
            let bar = held.measures.iter().position(|measure| {
                let events = measure.voices.iter().flat_map(|voice| &voice.events);
                events.flat_map(Event::ids).any(|held| held == note)
            })?;
            Some((staff, bar))
        })
    };
    for tie in &part.spanners {
        if tie.kind != SpannerKind::Tie || kept.contains(&tie.id) {
            continue;
        }
        let (Some((_, from)), Some((staff, to))) = (place_of(tie.from), place_of(tie.to)) else {
            continue;
        };
        let what = match place::number(before, from) {
            Some(number) => format!("the tie from bar {number}"),
            None => "a tie".to_string(),
        };
        let mut finding = Finding::hint("lost", what).at_bar(before, to);
        finding.part = Some(id.clone());
        finding.staff = (part.staves.len() > 1).then_some(staff + 1);
        lost.push((finding, None));
    }
}

/// The bars, counted from 0, in which the clef of `staff` changes after its
/// start.
fn clef_change_bars(staff: &Staff) -> Vec<usize> {
    let start = Beats::from_integer(0);
    metres(staff)
        .iter()
        .zip(&staff.measures)
        .enumerate()
        .filter(|&(bar, (time, measure))| {
            measure.closing_clef.is_some()
                || bar > 0 && measure.attributes.clef.is_some()
                || measure
                    .clef_changes(time)
                    .iter()
                    .any(|&(onset, _)| bar > 0 || onset > start)
        })
        .map(|(bar, _)| bar)
        .collect()
}

/// Why a line that changes the instrument inside a piece cannot be carried out.
fn switch_refused(refusal: PartRefusal, line: usize) -> Finding {
    let why = match refusal {
        PartRefusal::Drums => build::PERCUSSION_SWITCH,
        PartRefusal::LastPart | PartRefusal::Gone => "the instrument there cannot change",
    };
    script_error("bad-item", line, why)
}

fn staves_refused(refusal: PartRefusal, line: usize) -> Finding {
    let why = match refusal {
        PartRefusal::Drums => {
            "a part with notes does not change to or from percussion; add a new part"
        }
        PartRefusal::LastPart | PartRefusal::Gone => "the staves of this part cannot change",
    };
    script_error("bad-item", line, why)
}

/// Says what became of the staves of the part at `at`, which `before` is the
/// score of, and notes the bars in which those added rest short.
fn tell_parted(
    work: &mut Work,
    at: usize,
    before: &Score,
    parted: Parted,
    metred: &mut Metred,
    lost: &mut Lost,
) {
    let held = before.parts[at].staves.len();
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
        lose("the ties, slurs and other lines between the staves that parted".to_string());
    }
    if parted.returned {
        lose("the drawing of its notes on a staff that parted from theirs".to_string());
    }
    lose_marks(lost, before, parted.homeless);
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
    let sung = symbol == GroupSymbol::Bracket && build::over_singers(score, first, end);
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
            .map_or(symbol != GroupSymbol::Line && !sung, |held| held.barline),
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

/// What the user chose for a part that the script took away, or gave another
/// instrument among `replaced`, and that goes with that.
pub(super) fn follow(
    document: &Document,
    before: &Score,
    after: &Score,
    replaced: &HashSet<Id>,
) -> Vec<Finding> {
    let has = |id: Id| after.parts.iter().any(|part| part.id == id);
    let mut notes = Vec::new();
    for (part, name) in before.parts.iter().zip(place::part_ids(before)) {
        let mut lose = |what: &str| {
            let (finding, _) = told("lost", Some(&name), what);
            add_lost(&mut notes, finding);
        };
        if has(part.id) {
            let chosen = |sound: &Sound| sound.part == part.id && sound.program.is_some();
            if replaced.contains(&part.id) && document.sounds.iter().any(chosen) {
                lose("the sound chosen for it");
            }
            continue;
        }
        if document.sounds.iter().any(|sound| sound.part == part.id) {
            lose("the instrument and volume chosen for it");
        }
        let names = |parts: &Parts| matches!(parts, Parts::Only(ids) if ids.contains(&part.id));
        if document
            .part_layouts
            .iter()
            .any(|layout| names(&layout.parts))
        {
            lose("the page settings of its own part");
        }
    }
    notes
}
