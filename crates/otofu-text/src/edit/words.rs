//! The items written over the staff: tempo words, metronome marks, rehearsal
//! marks and repeat signs.
//!
//! They are directions on events, so they are put in once the lines are, among
//! the notes that are there then. `show` reads them from every staff; a new one
//! goes on the top staff.

use std::collections::{HashMap, HashSet};

use otofu_model::score::host_rank;
use otofu_model::{Beats, Command, Direction, DirectionKind, Event, Id, Score, TimeSignature};

use super::items::Queued;
use super::lengths::bar_length;
use super::score::{metres, onsets};
use super::script_error;
use super::session::Work;
use crate::build::score_mark;
use crate::finding::Finding;
use crate::form::{Item, ItemValue};
use crate::place;
use crate::show::{score_item, tidy_item};

/// Where the items of a bar stand among those at one moment.
fn rank(value: &ItemValue) -> u8 {
    match value {
        ItemValue::Tempo(_) => 0,
        ItemValue::Metronome(_) => 1,
        ItemValue::TempoChange(_) => 2,
        ItemValue::Rehearsal(_) => 3,
        _ => 4,
    }
}

/// A direction that is a bar item: its event, its place in the list, what it
/// says and the beat `show` puts it on.
struct Found {
    event: Id,
    index: usize,
    value: ItemValue,
    beat: Beats,
}

/// Every bar item of the bar at `bar`, staff by staff from the top.
fn found(score: &Score, bar: usize) -> Vec<Found> {
    let mut timed = Vec::new();
    for staff in score.parts.iter().flat_map(|part| &part.staves) {
        let Some(measure) = staff.measures.get(bar) else {
            continue;
        };
        let time = metres(staff)[bar].clone();
        for voice in &measure.voices {
            for (event, onset) in voice.events.iter().zip(onsets(&voice.events, &time)) {
                timed.push((event, onset, time.clone()));
            }
        }
    }
    let starts: Vec<Beats> = timed.iter().map(|held| held.1).collect();
    let end = timed
        .iter()
        .map(|(event, onset, time)| *onset + event.whole_notes(time))
        .max()
        .unwrap_or_default();
    let mut found = Vec::new();
    for (event, onset, time) in timed {
        let directions = event.directions();
        for index in 0..directions.len() {
            let Some((value, offset)) = score_item(directions, index) else {
                continue;
            };
            let moment = tidy_item(&value, onset + offset, starts.iter().copied(), end);
            found.push(Found {
                event: event.id(),
                index,
                value,
                beat: moment * i64::from(time.beat_type().max(1)) + 1,
            });
        }
    }
    found
}

/// The beat-th moment of a bar of `length`, or why there is none.
fn moment_of(item: &Item, length: Beats, time: &TimeSignature) -> Result<Beats, String> {
    if item.beat == Beats::from_integer(0) {
        return Ok(length);
    }
    let moment = (item.beat - 1) / i64::from(time.beat_type().max(1));
    let in_words = matches!(item.value, ItemValue::Sign(Some(sign)) if sign.words().is_some());
    if moment > length || moment == length && !in_words {
        return Err(format!(
            "{}@{} is past the bar",
            item.value.word(),
            place::beat_number(item.beat)
        ));
    }
    Ok(moment)
}

/// Writes `new` in the place of what a direction said, leaving how it is drawn.
fn say(direction: &mut Direction, new: &ItemValue) {
    match (&mut direction.kind, new) {
        (
            DirectionKind::Words { text, .. },
            ItemValue::Tempo(Some(new)) | ItemValue::TempoChange(Some(new)),
        )
        | (DirectionKind::Rehearsal { text, .. }, ItemValue::Rehearsal(Some(new))) => {
            text.clone_from(new);
        }
        (
            DirectionKind::Metronome {
                beat,
                dots,
                per_minute,
                ..
            },
            ItemValue::Metronome(Some(mark)),
        ) => {
            (*beat, *dots) = (mark.beat, mark.dots);
            per_minute.clone_from(&mark.per_minute);
        }
        _ => {}
    }
}

/// The directions of the events being changed, one taken off leaving its place
/// until all are done.
type Lists = HashMap<Id, Vec<Option<Direction>>>;

fn list<'a>(lists: &'a mut Lists, id: Id, event: Option<&Event>) -> &'a mut Vec<Option<Direction>> {
    lists.entry(id).or_insert_with(|| {
        event.map_or_else(Vec::new, |event| {
            event.directions().iter().cloned().map(Some).collect()
        })
    })
}

/// The commands that make the bar at `bar` say what `item` says.
fn place_item(score: &Score, bar: usize, item: &Item) -> Result<Vec<Command>, String> {
    let top = score
        .parts
        .iter()
        .find_map(|part| part.staves.first())
        .ok_or("the score has no staff")?;
    let time = metres(top)
        .get(bar)
        .cloned()
        .ok_or("there is no such bar")?;
    let length = bar_length(score, bar, &time);
    let held = found(score, bar);
    let word = item.value.word();
    let taken_off = matches!(
        item.value,
        ItemValue::Tempo(None)
            | ItemValue::TempoChange(None)
            | ItemValue::Rehearsal(None)
            | ItemValue::Metronome(None)
            | ItemValue::Sign(None)
    );
    let sign = matches!(item.value, ItemValue::Sign(Some(_)));
    let matching: Vec<&Found> = held
        .iter()
        .filter(|held| held.value.word() == word)
        .filter(|held| {
            if taken_off {
                item.beat == Beats::from_integer(1) || held.beat == item.beat
            } else if sign {
                // Signs stand side by side; only the same one is moved.
                held.value == item.value
            } else {
                held.beat == item.beat
            }
        })
        .collect();
    let moment = match taken_off {
        true => None,
        false => Some(moment_of(item, length, &time)?),
    };

    let event = |id: Id| {
        score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .filter_map(|staff| staff.measures.get(bar))
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .find(|event| event.id() == id)
    };
    let mut lists = Lists::new();
    // The one already there takes the new words, and keeps its place.
    let mut kept = false;
    for held in &matching {
        let slot = &mut list(&mut lists, held.event, event(held.event))[held.index];
        match slot {
            Some(direction) if !kept && !taken_off && !sign => {
                say(direction, &item.value);
                kept = true;
            }
            _ => *slot = None,
        }
    }

    if let Some(moment) = moment
        && !kept
    {
        let (_, mark) = score_mark(&item.value, moment == length).ok_or("nothing to write")?;
        let measure = &top.measures[bar];
        let (host, onset) = measure
            .voices
            .iter()
            .flat_map(|voice| {
                voice
                    .events
                    .iter()
                    .zip(onsets(&voice.events, &time))
                    .map(move |(event, onset)| (voice.number, event, onset))
            })
            .min_by_key(|&(number, event, onset)| {
                host_rank(onset, onset + event.whole_notes(&time), number, moment)
            })
            .map(|(_, event, onset)| (event.id(), onset))
            .ok_or("the top staff has nothing in this bar to write it over")?;
        let offset = moment - onset;
        // Tempo words stand right before their metronome mark.
        let there: Vec<(usize, u8)> = event(host).map_or_else(Vec::new, |event| {
            let directions = event.directions();
            (0..directions.len())
                .filter(|&index| directions[index].offset == offset)
                .filter_map(|index| Some((index, rank(&score_item(directions, index)?.0))))
                .collect()
        });
        let new = rank(&item.value);
        let at = there
            .iter()
            .find(|held| held.1 > new)
            .map(|held| held.0)
            .or_else(|| there.last().map(|held| held.0 + 1))
            .unwrap_or(0);
        let list = list(&mut lists, host, event(host));
        list.insert(at.min(list.len()), Some(Direction { offset, ..mark }));
    }

    Ok(lists
        .into_iter()
        .filter_map(|(id, list)| {
            let directions: Vec<Direction> = list.into_iter().flatten().collect();
            let was = event(id).map_or(&[][..], Event::directions);
            (directions != was).then_some(Command::SetDirections {
                event: id,
                directions,
            })
        })
        .collect())
}

/// Puts the queued items into their bars, in the order they were written.
///
/// What goes into one bar says nothing of another, so the commands of bars that
/// differ are applied together: each apply goes over the whole score.
pub(super) fn words(work: &mut Work, queued: &[Queued], findings: &mut Vec<Finding>) {
    let mut held = Vec::new();
    let mut bars = HashSet::new();
    for &(bar, item, line) in queued {
        // The second item of a bar is placed among what the first left there.
        if bars.contains(&bar) {
            if let Err(refused) = work.apply(std::mem::take(&mut held)) {
                findings.extend(refused);
            }
            bars.clear();
        }
        match place_item(work.score(), bar, item) {
            Ok(commands) => {
                held.extend(commands);
                bars.insert(bar);
            }
            Err(why) => {
                let code = match why.ends_with("is past the bar") {
                    true => "beat-range",
                    false => "refused",
                };
                let mut finding = script_error(code, line, why).at_bar(work.score(), bar);
                finding.line = (line > 0).then_some(line);
                findings.push(finding);
            }
        }
    }
    if let Err(refused) = work.apply(held) {
        findings.extend(refused);
    }
}
