//! The items of the bar lines.

use otofu_model::{Barline, Beats, Key, Score};
use otofu_session::BarChange;

use super::barlines;
use super::blocks::Block;
use super::metre::{self, Metred};
use super::script_error;
use super::session::{Work, refusal_words};
use super::shown::{Written, read_shown};
use crate::finding::Finding;
use crate::form::{self, Item, ItemValue};
use crate::show;

/// A word item that waits for the lines of its bar: the bar, the item and the
/// line of the script.
pub(super) type Queued<'a> = (usize, &'a Item, usize);

/// Whether the bar at `bar` already is as `item` says, `written` being what
/// `show` writes of `score`.
fn holds(score: &Score, written: &Written, bar: usize, item: &Item) -> bool {
    let shown = &written.bars[bar];
    let one = |held: &Item| held.value.word() == item.value.word();
    let top = score
        .parts
        .first()
        .and_then(|part| part.staves.first())
        .and_then(|staff| staff.measures.get(bar));
    // The key or metre in force at the bar.
    let in_force = |word: &str| {
        written.bars[..=bar]
            .iter()
            .rev()
            .flat_map(|bar| &bar.items)
            .find(|held| held.value.word() == word)
    };
    match &item.value {
        ItemValue::Key(said) => {
            in_force("key").is_some_and(|held| held.value == ItemValue::Key(*said))
        }
        ItemValue::Time(said) => in_force("time").is_some_and(|held| {
            matches!(&held.value, ItemValue::Time(held) if form::metre(held) == form::metre(said))
        }),
        ItemValue::Barline(Some(barline)) => {
            top.is_some_and(|top| top.right_barline == *barline)
        }
        // With no beat, `none` is for every one of the bar.
        ItemValue::Tempo(None)
        | ItemValue::TempoChange(None)
        | ItemValue::Rehearsal(None)
        | ItemValue::Metronome(None)
        | ItemValue::Sign(None) => !shown.items.iter().any(|held| {
            one(held) && (item.beat == Beats::from_integer(1) || held.beat == item.beat)
        }),
        ItemValue::Repeat(None)
        | ItemValue::Times(None)
        | ItemValue::Ending(None)
        | ItemValue::Barline(None) => !shown.items.iter().any(one),
        // Twice is what a repeat plays unless told otherwise.
        ItemValue::Times(Some(2)) => !shown
            .items
            .iter()
            .any(|held| one(held) && held.value != item.value),
        // A sign given no beat stands wherever it stands.
        ItemValue::Sign(_) if item.beat == Beats::from_integer(0) => {
            shown.items.iter().any(|held| held.value == item.value)
        }
        _ => shown.items.contains(item),
    }
}

/// Where an item stands among those of its bar line, so that what one rests on
/// is done before it, however the line is written.
fn rank(value: &ItemValue) -> u8 {
    match value {
        ItemValue::Time(_) => 0,
        ItemValue::Key(_) => 1,
        ItemValue::Repeat(_) => 2,
        ItemValue::Times(_) => 3,
        ItemValue::Barline(_) => 4,
        ItemValue::Ending(_) => 5,
        _ => 6,
    }
}

/// Carries out the items of a block that are not so already. What is written
/// over the staff is left in `queued` until the lines are in, so that it is
/// placed among the notes that will be there.
pub(super) fn items<'a>(
    work: &mut Work,
    written: &mut Written,
    block: &Block<'a>,
    queued: &mut Vec<Queued<'a>>,
    metred: &mut Metred,
    findings: &mut Vec<Finding>,
) {
    let bar = block.bar;
    let mut items = block.items.clone();
    items.sort_by_key(|(item, _)| rank(&item.value));
    for (item, line) in items {
        if written.bars.get(bar).is_none() {
            break;
        }
        // One that says again what an earlier line took away is to be heard.
        let after_another = queued
            .iter()
            .any(|held| held.0 == bar && held.1.value.word() == item.value.word());
        if !after_another && holds(work.score(), written, bar, item) {
            continue;
        }
        let done = match &item.value {
            ItemValue::Time(time) => metre::set_time(work, bar, time, line, metred),
            ItemValue::Key(fifths) => set_key(work, bar, *fifths),
            ItemValue::Repeat(repeat) => barlines::repeat(work, bar, *repeat),
            ItemValue::Times(times) => barlines::times(work, bar, *times),
            ItemValue::Barline(barline) => {
                barlines::barline(work, bar, barline.unwrap_or(Barline::Regular))
            }
            ItemValue::Ending(numbers) => barlines::ending(work, bar, numbers.as_deref()),
            _ => {
                queued.push((bar, item, line));
                continue;
            }
        };
        let done = done.and_then(|()| {
            *written = read_shown(work.score());
            match holds(work.score(), written, bar, item) {
                true => Ok(()),
                false => Err(format!("the score cannot take {item} here")),
            }
        });
        if let Err(why) = done {
            let mut finding = script_error("refused", line, why).at_bar(work.score(), bar);
            finding.line = (line > 0).then_some(line);
            findings.push(finding);
        }
    }
}

/// Puts the concert key of `fifths` from the bar at `bar` to the next change.
fn set_key(work: &mut Work, bar: usize, fifths: i8) -> Result<(), String> {
    let score = work.score();
    // The staff `show` reads the key from, so that it reads back as written.
    let staff = show::key_reference(score).ok_or("no staff takes a key")?;
    let concert = Key::Fifths(fifths);
    let written = match score.parts[staff.0].transpose {
        Some(by) => by.written_key(&concert),
        None => concert,
    };
    let written = written.fifths().ok_or("this part cannot write that key")?;
    let range = work.range(staff, staff, bar..bar + 1, false)?;
    let edit = work
        .session()
        .change_bars(&range, BarChange::Key(written))
        .map_err(refusal_words)?;
    work.apply(edit.commands)
        .map_err(|findings| findings[0].message.clone())
}
