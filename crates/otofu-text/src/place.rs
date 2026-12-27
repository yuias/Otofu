//! The one place that turns the names a person or a script gives to places in
//! a score into indices, and indices back into those names.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use otofu_model::{Beats, Score, Staff, TimeSignature};

use crate::finding::Finding;
use crate::form::BarRef;

/// The number printed on the bar at `index`, as the first staff that has the
/// bar gives it.
pub fn number(score: &Score, index: usize) -> Option<u32> {
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .find_map(|staff| staff.measures.get(index))
        .map(|measure| measure.number)
}

/// What the bar at `index` is called: its number, or its position where
/// another bar has that number too.
pub fn bar_refs(score: &Score) -> Vec<BarRef> {
    let numbers: Vec<Option<u32>> = (0..score.measure_count())
        .map(|index| number(score, index))
        .collect();
    let mut held: HashMap<u32, usize> = HashMap::new();
    for &number in numbers.iter().flatten() {
        *held.entry(number).or_default() += 1;
    }
    numbers
        .into_iter()
        .enumerate()
        .map(|(index, number)| match number {
            Some(number) if held[&number] == 1 => BarRef::Number(number),
            _ => BarRef::Position(index + 1),
        })
        .collect()
}

/// The bars named by `text`, as indices: `5`, `5-8`, `5-`, `#15` or `all`.
/// A number is the one printed on the bar, `#` a position counted from 1.
pub fn bars(score: &Score, text: &str) -> Result<Range<usize>, Finding> {
    let count = score.measure_count();
    let text = text.trim();
    if text == "all" {
        return Ok(0..count);
    }
    let (first, last) = match text.split_once('-') {
        Some((first, last)) => (first, Some(last)),
        None => (text, None),
    };
    let start = bar(score, first)?;
    let end = match last {
        None => start + 1,
        Some("") => count,
        Some(last) => bar(score, last)? + 1,
    };
    if end <= start {
        return Err(Finding::error(
            "bar-range",
            format!("the bars {text} run backwards"),
        ));
    }
    Ok(start..end)
}

/// The index of the one bar named by `text`.
fn bar(score: &Score, text: &str) -> Result<usize, Finding> {
    let count = score.measure_count();
    let malformed = || {
        Finding::error(
            "bar-range",
            format!("\"{text}\" names no bar; write 5, 5-8, 5-, #15 or all"),
        )
    };
    if let Some(position) = text.strip_prefix('#') {
        let position: usize = position.parse().map_err(|_| malformed())?;
        return match (1..=count).contains(&position) {
            true => Ok(position - 1),
            false => Err(Finding::error(
                "bar-unknown",
                format!("there is no bar #{position}; the score has {count} bars"),
            )),
        };
    }
    let wanted: u32 = text.parse().map_err(|_| malformed())?;
    let found: Vec<usize> = (0..count)
        .filter(|&index| number(score, index) == Some(wanted))
        .collect();
    match found[..] {
        [index] => Ok(index),
        [] => {
            let last = count.checked_sub(1).and_then(|last| number(score, last));
            Err(Finding::error(
                "bar-unknown",
                match last {
                    Some(last) => format!("there is no bar {wanted}; the last is {last}"),
                    None => format!("there is no bar {wanted}; the score has none"),
                },
            ))
        }
        _ => {
            let positions: Vec<String> = found
                .iter()
                .map(|index| format!("#{}", index + 1))
                .collect();
            Err(Finding::error(
                "bar-repeated",
                format!(
                    "{} bars are numbered {wanted}; say which: {}",
                    found.len(),
                    positions.join(", ")
                ),
            ))
        }
    }
}

/// What each part is called, in the order of the parts: its source id where
/// that is letters, digits, `_` and `-` and no other part has it, else
/// `P<position>`, or the next such name no part holds.
pub fn part_ids(score: &Score) -> Vec<String> {
    let mut seen = HashSet::new();
    let usable: Vec<bool> = score
        .parts
        .iter()
        .map(|part| {
            let id = part.source_id.as_str();
            !id.is_empty()
                && id
                    .chars()
                    .all(|next| next.is_alphanumeric() || matches!(next, '_' | '-'))
                && seen.insert(id)
        })
        .collect();
    let mut taken: HashSet<String> = score
        .parts
        .iter()
        .zip(&usable)
        .filter(|(_, usable)| **usable)
        .map(|(part, _)| part.source_id.clone())
        .collect();
    score
        .parts
        .iter()
        .zip(usable)
        .enumerate()
        .map(|(index, (part, usable))| {
            if usable {
                return part.source_id.clone();
            }
            let id = (index + 1..)
                .map(|number| format!("P{number}"))
                .find(|id| !taken.contains(id))
                .expect("an unbounded range has an unused number");
            taken.insert(id.clone());
            id
        })
        .collect()
}

/// The index of the part called `id`.
pub fn part(score: &Score, id: &str) -> Result<usize, Finding> {
    let ids = part_ids(score);
    ids.iter().position(|known| known == id).ok_or_else(|| {
        Finding::error(
            "part-unknown",
            format!("there is no part {id}; the parts are: {}", ids.join(", ")),
        )
    })
}

/// The part and staff, as indices, named by `text`: `P1.2` is the second staff
/// of P1. The `.1` may be left out for a part with one staff.
pub fn staff(score: &Score, text: &str) -> Result<(usize, usize), Finding> {
    let (id, staff) = match text.split_once('.') {
        Some((id, staff)) => (id, Some(staff)),
        None => (text, None),
    };
    let index = part(score, id)?;
    let count = score.parts[index].staves.len();
    let found = match staff {
        None => (count == 1).then_some(0),
        Some(staff) => staff
            .parse::<usize>()
            .ok()
            .filter(|staff| (1..=count).contains(staff))
            .map(|staff| staff - 1),
    };
    match found {
        Some(staff) => Ok((index, staff)),
        None => {
            let names: Vec<String> = (1..=count).map(|staff| format!("{id}.{staff}")).collect();
            let message = match staff {
                None if count > 1 => {
                    format!("{id} has {count} staves; name one: {}", names.join(" or "))
                }
                _ => format!(
                    "{text} names no staff of {id}, which has: {}",
                    names.join(", ")
                ),
            };
            Err(Finding::error("staff-unknown", message))
        }
    }
}

/// The number the text form gives to the voice a source numbers `source`:
/// counted from the lowest voice on that staff anywhere in the score, so that
/// a lower staff's 5 and 6 are 1 and 2.
pub fn voice_number(staff: &Staff, source: u8) -> u8 {
    let lowest = staff
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .filter(|voice| !voice.events.is_empty())
        .map(|voice| voice.number)
        .min()
        .unwrap_or(source);
    source.saturating_sub(lowest).saturating_add(1)
}

/// The beat `onset` falls on, counted from 1 in the lower number of the metre,
/// quarters where there is none.
pub fn beat(onset: Beats, time: &TimeSignature) -> String {
    beat_number(onset * i64::from(time.beat_type().max(1)) + 1)
}

/// A beat as it is written: `3`, `3.5`, or `2+1/3` where no decimal is exact.
pub fn beat_number(at: Beats) -> String {
    let (whole, rest) = (at.to_integer(), at.fract());
    if rest == Beats::from_integer(0) {
        return whole.to_string();
    }
    let mut left = *rest.denom();
    for factor in [2, 5] {
        while left % factor == 0 {
            left /= factor;
        }
    }
    if left != 1 {
        return format!("{whole}+{}/{}", rest.numer(), rest.denom());
    }
    let mut digits = String::new();
    let mut remainder = *rest.numer();
    while remainder != 0 {
        remainder *= 10;
        digits.push_str(&(remainder / rest.denom()).to_string());
        remainder %= rest.denom();
    }
    format!("{whole}.{digits}")
}
