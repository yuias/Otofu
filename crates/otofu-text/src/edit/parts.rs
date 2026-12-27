//! The lines that stand before the bars: titles, parts and groups.
//!
//! No command of the session adds, removes or renames a part, so the score is
//! changed as it stands and the session opened anew.

use std::collections::{HashMap, HashSet};

use otofu_document::Document;
use otofu_model::score::host_rank;
use otofu_model::{
    Accidental, Barline, Beats, Clef, ClefShape, DirectionKind, Duration, Event, GroupSymbol, Id,
    Key, Measure, MeasureAttributes, NotePlacement, Part, PartGroup, Rest, Score, Staff,
    TimeSignature, Transpose, Voice,
};
use otofu_session::{BarChange, Parts};

use super::lost::{Lost, add_lost};
use super::metre::{Metred, longest};
use super::score::{metres, onsets};
use super::script_error;
use super::session::{Work, refusal_words};
use crate::build;
use crate::check::check;
use crate::finding::Finding;
use crate::form::{self, Field, Interval, ItemValue, PartItem, PartSpec, Statement};
use crate::place;
use crate::show;

/// A part and staff, counted from 0.
type StaffAt = (usize, usize);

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
                (Some(at), Some(spec)) => alter(work, at, spec, line, lost),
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

/// Changes which parts there are, so that those that stay are called as before:
/// a name made of a part's place would otherwise pass to a neighbour.
fn change_parts(work: &mut Work, change: impl FnOnce(&mut Score)) {
    let names: HashMap<Id, String> = work
        .score()
        .parts
        .iter()
        .map(|part| part.id)
        .zip(place::part_ids(work.score()))
        .collect();
    work.change(|score| {
        change(score);
        let moved = score
            .parts
            .iter()
            .zip(place::part_ids(score))
            .any(|(part, now)| names.get(&part.id).is_some_and(|was| *was != now));
        if moved {
            for part in &mut score.parts {
                if let Some(was) = names.get(&part.id) {
                    part.source_id.clone_from(was);
                }
            }
        }
    });
}

/// The staves of a part that comes in, and the bars that are short of their
/// metre. What stands on the bar lines is as the top staff of `top` has it, the
/// key is as the part reads it, and every bar rests.
fn resting(
    score: &Score,
    top: usize,
    clefs: &[Clef],
    transpose: Option<Transpose>,
) -> (Vec<Staff>, Vec<usize>) {
    let staves: Vec<(&Staff, Vec<TimeSignature>)> = score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .map(|staff| (staff, metres(staff)))
        .collect();
    let head = &score.parts[top].staves[0];
    let head_times = metres(head);
    let reference = show::key_reference(score);
    let written_of = |key: &Key| transpose.map_or_else(|| key.clone(), |by| by.written_key(key));
    let concert_of = |part: usize, key: &Key| {
        let by = score.parts[part].transpose;
        by.map_or_else(|| key.clone(), |by| by.concert_key(key))
    };
    let mut concert =
        reference.map_or_else(Key::default, |(part, _)| concert_of(part, &Key::default()));
    let mut built: Vec<Staff> = clefs.iter().map(|_| Staff::new(Vec::new())).collect();
    let mut short = Vec::new();
    let faulty: HashSet<usize> = check(score)
        .into_iter()
        .filter(|finding| finding.code == "bar-short")
        .filter_map(|finding| finding.position)
        .collect();
    for index in 0..score.measure_count() {
        let Some((from, time)) = std::iter::once((head, &head_times))
            .chain(staves.iter().map(|(staff, times)| (*staff, times)))
            .find_map(|(staff, times)| Some((staff.measures.get(index)?, times.get(index)?)))
        else {
            continue;
        };
        let held = reference.and_then(|(part, staff)| {
            let measure = score.parts[part].staves[staff].measures.get(index)?;
            Some((part, &measure.attributes))
        });
        let stated = held.and_then(|(part, held)| Some((part, held.key.as_ref()?)));
        if let Some((part, key)) = stated {
            concert = concert_of(part, key);
        }
        let key = written_of(&concert);
        let key = (stated.is_some() || index == 0 && key != Key::default()).then_some(key);

        let metre = time.measure_length();
        let played = staves
            .iter()
            .filter_map(|(staff, times)| longest(staff.measures.get(index)?, times.get(index)?))
            .map(|(_, length)| length)
            .max();
        // A bar `lint` tells to be short is at fault rather than short, or
        // nothing says it is meant: a whole-bar rest claims no length for it.
        let lacking = faulty.contains(&(index + 1));
        let length = match played {
            Some(length)
                if !lacking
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
                    key_hidden: held.is_some_and(|(_, held)| held.key_hidden),
                    time_hidden: from.attributes.time_hidden,
                },
                voices: vec![voice],
                left_barline: from.left_barline,
                right_barline: from.right_barline,
                ending_start: from.ending_start.clone(),
                ending_stop: from.ending_stop,
                multiple_rest: from.multiple_rest,
                repeat_times: from.repeat_times,
                source_break: from.source_break,
                staff_size: from.staff_size,
                ..Measure::default()
            });
        }
    }
    (built, short)
}

/// The bar items on a measure, each with its moment and the voice, event and
/// direction that hold it.
fn items_of(measure: &Measure, time: &TimeSignature) -> Vec<(ItemValue, Beats, [usize; 3])> {
    let mut found = Vec::new();
    for (voice, held) in measure.voices.iter().enumerate() {
        for (event, (held, onset)) in held
            .events
            .iter()
            .zip(onsets(&held.events, time))
            .enumerate()
        {
            let directions = held.directions();
            for index in 0..directions.len() {
                if let Some((value, offset)) = show::score_item(directions, index) {
                    found.push((value, onset + offset, [voice, event, index]));
                }
            }
        }
    }
    found
}

/// Moves what belongs to the bar line from the staff `from` to `to`. What one
/// of the staves `seen` says at the same moment goes instead. Gives the bars
/// with a mark that found no note or rest to stand on.
fn rehome(score: &mut Score, from: StaffAt, to: StaffAt, seen: &[StaffAt]) -> Vec<usize> {
    let staff = |(part, staff): StaffAt| &score.parts[part].staves[staff];
    let times = metres(staff(from));
    let to_times = metres(staff(to));
    let seen: Vec<(&Staff, Vec<TimeSignature>)> = seen
        .iter()
        .map(|&at| (staff(at), metres(staff(at))))
        .collect();
    let said: Vec<Vec<(ItemValue, Beats)>> = (0..times.len())
        .map(|bar| {
            seen.iter()
                .filter_map(|(staff, times)| Some((staff.measures.get(bar)?, times.get(bar)?)))
                .flat_map(|(measure, time)| items_of(measure, time))
                .map(|(value, moment, _)| (value, moment))
                .collect()
        })
        .collect();

    let mut homeless = Vec::new();
    for (bar, time) in times.iter().enumerate() {
        let found = items_of(&score.parts[from.0].staves[from.1].measures[bar], time);
        if found.is_empty() {
            continue;
        }
        // From the back, so that the places before stay as they were found.
        let mut taken = Vec::new();
        for (value, moment, [voice, event, index]) in found.into_iter().rev() {
            let measure = &mut score.parts[from.0].staves[from.1].measures[bar];
            let onset = onsets(&measure.voices[voice].events, time)[event];
            let direction = measure.voices[voice].events[event]
                .directions_mut()
                .remove(index);
            if !said[bar].contains(&(value, moment)) {
                // A metronome mark has its own moment of playback, which is
                // not where it stands.
                taken.push((moment, onset + direction.offset, direction));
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
        for (moment, own, mut direction) in taken.into_iter().rev() {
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
                let count = placed.entry((voice, event)).or_default();
                held.insert((*count).min(held.len()), direction);
                *count += 1;
            }
        }
    }
    homeless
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
    let (top, _) = work
        .first_staff()
        .map_err(|why| script_error("refused", line, why))?;
    let score = work.score();
    let at = match said.before {
        Some(before) => place::part_ids(score)
            .iter()
            .position(|held| held == before)
            .ok_or_else(|| unknown(score, before, line))?,
        None => score.parts.len(),
    };
    let clefs = said.clefs.unwrap_or(&[Clef::TREBLE]);
    let transpose = said.sounds.and_then(build::transpose_of);
    let (staves, short) = resting(score, top, clefs, transpose);
    let part = Part {
        source_id: id.to_string(),
        name: spec.name.as_deref().and_then(filled),
        abbreviation: said.short.and_then(filled),
        transpose,
        staves,
        ..Part::default()
    };
    let before = score.clone();
    let mut homeless = Vec::new();
    change_parts(work, |score| {
        for group in &mut score.groups {
            // Only one that has parts on both sides takes the new part in.
            if at <= group.first {
                group.first += 1;
                group.end += 1;
            } else if at < group.end {
                group.end += 1;
            }
        }
        score.parts.insert(at, part);
        if at <= top {
            homeless = rehome(score, (top + 1, 0), (at, 0), &[]);
        }
    });
    lose_marks(lost, &before, homeless);
    for staff in &work.score().parts[at].staves {
        metred.short.extend(
            short
                .iter()
                .filter_map(|&bar| staff.measures.get(bar))
                .map(|measure| measure.id),
        );
    }
    Ok(())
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

fn remove(work: &mut Work, at: usize, line: usize, lost: &mut Lost) -> Result<(), Finding> {
    let score = work.score();
    let kept = score
        .parts
        .iter()
        .enumerate()
        .find(|(index, part)| *index != at && !part.staves.is_empty());
    let Some((kept, _)) = kept else {
        return Err(script_error(
            "refused",
            line,
            "a score keeps one part at least: write the line of the new part first, then the \
             one that takes this away",
        ));
    };
    let id = place::part_ids(score)[at].clone();
    let top = work
        .first_staff()
        .map_err(|why| script_error("refused", line, why))?
        .0;

    let named = score.parts[at]
        .staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .flat_map(Event::directions)
        .any(|direction| matches!(direction.kind, DirectionKind::Harmony(_)));
    if named {
        lost.push(told("lost", Some(&id), "the chord names that stood on it"));
    }
    for group in &score.groups {
        if group.symbol != GroupSymbol::None && group.contains(at) && group.len() == 2 {
            let what = format!(
                "the {} over {}, which is left with one part",
                symbol_name(group.symbol),
                span_of(score, group)
            );
            lost.push(told("lost", None, what));
        }
    }

    let before = score.clone();
    let mut homeless = Vec::new();
    change_parts(work, |score| {
        let to = (kept, 0);
        // What another staff says already is not said twice.
        let others: Vec<StaffAt> = match at == top {
            true => vec![to],
            false => (0..score.parts.len())
                .filter(|&part| part != at)
                .flat_map(|part| {
                    (0..score.parts[part].staves.len()).map(move |staff| (part, staff))
                })
                .collect(),
        };
        for staff in 0..score.parts[at].staves.len() {
            homeless.extend(rehome(score, (at, staff), to, &others));
        }
        // What some files write on the top staff alone stays on the top staff.
        if at == top {
            let from = score.parts[at].staves[0].measures.clone();
            for (held, from) in score.parts[kept].staves[0].measures.iter_mut().zip(from) {
                held.left_barline = held.left_barline.or(from.left_barline);
                if held.right_barline == Barline::Regular {
                    held.right_barline = from.right_barline;
                }
                held.ending_start = held.ending_start.take().or(from.ending_start);
                held.ending_stop = held.ending_stop.or(from.ending_stop);
                held.repeat_times = held.repeat_times.or(from.repeat_times);
                held.source_break = held.source_break.or(from.source_break);
                held.staff_size = held.staff_size.or(from.staff_size);
                if held.attributes.time.is_none() {
                    held.attributes.time = from.attributes.time;
                    held.attributes.time_hidden = from.attributes.time_hidden;
                }
            }
        }
        score.groups.retain_mut(|group| {
            let size = group.len();
            if at < group.first {
                group.first -= 1;
                group.end -= 1;
            } else if at < group.end {
                group.end -= 1;
            }
            // A group with no symbol only carries a name for its parts.
            let left = group.len();
            left > 1 || left == 1 && (size == 1 || group.symbol == GroupSymbol::None)
        });
        score.parts.remove(at);
    });
    lose_marks(lost, &before, homeless);
    Ok(())
}

fn alter(
    work: &mut Work,
    at: usize,
    spec: &PartSpec,
    line: usize,
    lost: &mut Lost,
) -> Result<(), Finding> {
    let said = Said::of(spec);
    let score = work.score();
    let ids = place::part_ids(score);
    let id = ids[at].clone();
    let part = &score.parts[at];
    let refused = |message: String| Err(script_error("bad-item", line, message));

    // Everything is looked at before anything is changed.
    if let Some(before) = said.before {
        let next = ids
            .iter()
            .position(|held| held == before)
            .ok_or_else(|| unknown(score, before, line))?;
        if next != at + 1 {
            return refused(format!(
                "moving a part is not supported yet: add a part where {id} is to stand, copy \
                 the bars over and take {id} out"
            ));
        }
    }
    let mut clefs = Vec::new();
    if let Some(new) = said.clefs {
        if new.len() != part.staves.len() {
            let bars = place::bar_refs(score);
            let (first, last) = match (bars.first(), bars.last()) {
                (Some(first), Some(last)) => (first.to_string(), last.to_string()),
                _ => ("1".to_string(), "1".to_string()),
            };
            let staff = if part.staves.len() > 1 { ".1" } else { "" };
            return refused(format!(
                "changing the number of staves of a part is not supported yet: add a new part \
                 with the staves wanted, copy the bars over, as `copy {first}-{last} {id}{staff} \
                 to {first} NEW`, and take {id} out with `part {id} none`"
            ));
        }
        for (staff, (held, &clef)) in part.staves.iter().zip(new).enumerate() {
            let held = show::first_clef(held);
            // As `show` writes it, which has treble for a clef without a name.
            if form::clef_name(held).unwrap_or("treble")
                == form::clef_name(clef).unwrap_or("treble")
            {
                continue;
            }
            if percussion(held) != percussion(clef) {
                return refused(
                    "a staff does not change to or from percussion; add a new part".to_string(),
                );
            }
            clefs.push((staff, clef));
        }
    }

    let name = spec.name.as_deref().map(filled);
    let name = name.filter(|name| *name != part.name.clone().filter(|held| !held.is_empty()));
    let short = said.short.map(filled);
    let short =
        short.filter(|short| *short != part.abbreviation.clone().filter(|held| !held.is_empty()));
    if name.is_some() || short.is_some() {
        work.change(|score| {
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
        });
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
            work.change(|score| retranspose(score, at, new));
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
    Ok(())
}

/// The concert key of each bar as the other parts have it, from a staff that
/// does not transpose where there is one.
fn concert_keys(score: &Score, but: usize) -> Vec<Option<Key>> {
    let staves = || {
        score
            .parts
            .iter()
            .enumerate()
            .filter(|&(part, _)| part != but)
            .flat_map(|(_, part)| part.staves.iter().map(move |staff| (part, staff)))
            .filter(|(_, staff)| !percussion(show::first_clef(staff)))
    };
    let plain = |part: &Part| part.transpose.is_none_or(|by| by.chromatic % 12 == 0);
    let Some((part, staff)) = staves()
        .find(|&(part, _)| plain(part))
        .or_else(|| staves().next())
    else {
        return Vec::new();
    };
    let mut written = Key::default();
    staff
        .measures
        .iter()
        .map(|measure| {
            if let Some(key) = &measure.attributes.key {
                written = key.clone();
            }
            Some(
                part.transpose
                    .map_or_else(|| written.clone(), |by| by.concert_key(&written)),
            )
        })
        .collect()
}

/// Puts the part at `at` in the transposition `new` and writes its notes, chord
/// names and keys so that it sounds as it did.
fn retranspose(score: &mut Score, at: usize, new: Option<Transpose>) {
    let ids: HashSet<Id> = score.parts[at]
        .staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .flat_map(Event::ids)
        .collect();
    let mut courtesy = HashSet::new();
    score.read_signs(|note, needed| {
        if ids.contains(&note.id) && needed.is_none() && note.accidental.is_some() {
            courtesy.insert(note.id);
        }
    });

    let others = concert_keys(score, at);
    let part = &mut score.parts[at];
    let old = part.transpose;
    part.transpose = new;
    for staff in &mut part.staves {
        if percussion(show::first_clef(staff)) {
            continue;
        }
        let mut written = Key::default();
        for (index, measure) in staff.measures.iter_mut().enumerate() {
            let stated = measure.attributes.key.clone();
            if let Some(key) = &stated {
                written = key.clone();
            }
            let mut concert = old.map_or_else(|| written.clone(), |by| by.concert_key(&written));
            // A part's own key may be the enharmonic of the score's, which the
            // score's then stands for.
            if let Some(Some(score_key)) = others.get(index)
                && let (Some(own), Some(said)) = (concert.fifths(), score_key.fifths())
                && (own - said).rem_euclid(12) == 0
            {
                concert = score_key.clone();
            }
            let key = new.map_or_else(|| concert.clone(), |by| by.written_key(&concert));
            if stated.is_some() || index == 0 && key != Key::default() {
                measure.attributes.key = Some(key.clone());
            }
            let Some(mut by) = Transpose::between(old, new) else {
                continue;
            };
            // Where the new key is the enharmonic of the interval's, the notes
            // are spelled as that key has them.
            if let (Some(from), Some(to)) = (written.fifths(), key.fifths()) {
                let steps = (7 * i32::from(by.chromatic) - i32::from(to) + i32::from(from)) / 12;
                by.diatonic = i8::try_from(steps).unwrap_or(by.diatonic);
            }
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
            work.change(|score| {
                for group in score.groups.iter_mut().filter(|group| group.id == id) {
                    group.name.clone_from(&name);
                }
            });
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
    work.change(|score| {
        let at = score
            .groups
            .iter()
            .position(|group| gone.contains(&group.id))
            .unwrap_or(score.groups.len());
        score.groups.retain(|group| !gone.contains(&group.id));
        score.groups.insert(at, group);
    });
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
