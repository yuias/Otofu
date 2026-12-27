//! The lines that change the bars themselves, by the commands the editors have.
//!
//! The session takes a range of bars and finds it on the page. It is opened so
//! that every bar of every staff is drawn by itself, and [`Work::range`] refuses
//! a range that would take anything else.

use std::collections::HashMap;
use std::ops::Range;

use otofu_model::{Id, Score, TimeSignature, Voice};
use otofu_session::{BarChange, BarRefusal};

use super::lost::{Lost, cut};
use super::metre::Metred;
use super::score::metres;
use super::script_error;
use super::session::{Work, refusal_words};
use super::transpose;
use crate::check::check;
use crate::finding::Finding;
use crate::form::{BarRef, Bars, StaffRef, Verb};
use crate::place;

/// A refusal of the verb on `line`, at the bar at `bar`.
pub(super) fn refusal(score: &Score, line: usize, bar: usize, why: impl Into<String>) -> Finding {
    let mut finding = script_error("refused", line, why);
    if bar < score.measure_count() {
        finding = finding.at_bar(score, bar);
    }
    finding
}

/// What `place` makes of a name in the script, on the line that has it.
pub(super) fn named<T>(found: Result<T, Finding>, line: usize) -> Result<T, Finding> {
    found.map_err(|mut finding| {
        finding.line = (line > 0).then_some(line);
        finding
    })
}

pub(super) fn bars(score: &Score, bars: &Bars, line: usize) -> Result<Range<usize>, Finding> {
    named(place::bars(score, &bars.to_string()), line)
}

fn staff(score: &Score, staff: &StaffRef, line: usize) -> Result<(usize, usize), Finding> {
    named(place::staff(score, &staff.to_string()), line)
}

pub(super) fn carry(
    work: &mut Work,
    verb: &Verb,
    line: usize,
    metred: &mut Metred,
    lost: &mut Lost,
) -> Result<(), Finding> {
    let before = work.score().clone();
    let count = before.measure_count();
    let uneven = before
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .any(|held| held.measures.len() != count);
    if uneven {
        let why = refusal_words(BarRefusal::Uneven);
        return Err(script_error(
            "refused",
            line,
            format!("{}: {why}", verb.word()),
        ));
    }
    match verb {
        Verb::Insert {
            count: added,
            after,
            bar,
        } => {
            let at = named(place::bars(&before, &bar.to_string()), line)?.start;
            work.insert(at, *after, *added as usize)
                .map_err(|why| refusal(&before, line, at, format!("no bar can be added: {why}")))?;
            cut(&before, work.score(), lost);
        }
        Verb::Delete(said) => {
            let span = bars(&before, said, line)?;
            let fail = |why: String| refusal(&before, line, span.start, why);
            let staff = work.first_staff().map_err(fail)?;
            let range = work.range(staff, staff, span.clone(), true).map_err(fail)?;
            let edit = work
                .session()
                .remove_bars(&range)
                .map_err(|why| fail(refusal_words(why)))?;
            work.apply(edit.commands)
                .map_err(|findings| fail(findings[0].message.clone()))?;
            cut(&before, work.score(), lost);
        }
        Verb::Copy {
            bars: said,
            from,
            to,
            onto,
        } => {
            let span = bars(&before, said, line)?;
            let from = from
                .as_ref()
                .map(|held| staff(&before, held, line))
                .transpose()?;
            let onto = match onto {
                Some(held) => Some(staff(&before, held, line)?),
                None => from,
            };
            // The number after the last bar is that of a bar still to come.
            let last = count
                .checked_sub(1)
                .and_then(|at| place::number(&before, at));
            let appends = match *to {
                BarRef::Number(wanted) => {
                    last.and_then(|last| last.checked_add(1)) == Some(wanted)
                        && !(0..count).any(|at| place::number(&before, at) == Some(wanted))
                }
                BarRef::Position(position) => position == count + 1,
            };
            let at = match appends {
                true => count,
                false => named(place::bars(&before, &to.to_string()), line)?.start,
            };
            let fail = |why: String| refusal(&before, line, span.start, why);
            let top = work.first_staff().map_err(fail)?;
            let range = work
                .range(
                    from.unwrap_or(top),
                    from.unwrap_or(top),
                    span.clone(),
                    from.is_none(),
                )
                .map_err(fail)?;
            let copied = work
                .session()
                .copy_bars(&range)
                .ok_or_else(|| fail("these bars cannot be copied".to_string()))?;
            if appends {
                work.add_bars(1).map_err(fail)?;
            }
            let row = onto.unwrap_or(top);
            let range = work
                .range(row, row, at..at + 1, onto.is_none())
                .map_err(fail)?;
            let edit = work.session().paste_bars(&range, &copied).map_err(|why| {
                let unlike = (why == BarRefusal::Metre)
                    .then(|| unlike(work.score(), from.unwrap_or(top), row, &span, at))
                    .flatten();
                match unlike {
                    Some((bar, message)) => refusal(work.score(), line, bar, message),
                    None => fail(refusal_words(why)),
                }
            })?;
            work.apply(edit.commands)
                .map_err(|findings| fail(findings[0].message.clone()))?;
            if let Some((bar, wrong)) = made_wrong(&before, work.score()) {
                let why = format!(
                    "copy would leave bar {} of the wrong length ({wrong}); copy bars that are \
                     full, onto every staff where the bar they go into is short",
                    place::bar_refs(work.score())[bar]
                );
                return Err(refusal(&before, line, bar.min(count - 1), why));
            }
            cut(&before, work.score(), lost);
            metred.remade(&before, work.score());
        }
        Verb::Rebar {
            bars: said,
            beats,
            unit,
        } => {
            let span = bars(&before, said, line)?;
            let fail = |why: String| refusal(&before, line, span.start, why);
            let staff = work.first_staff().map_err(fail)?;
            let range = work.range(staff, staff, span.clone(), true).map_err(fail)?;
            let change = BarChange::Time {
                beats: *beats,
                unit: *unit,
            };
            let edit = work.session().change_bars(&range, change).map_err(|why| {
                // The bar at fault where the refusal tells, not the first named.
                let at = match why {
                    BarRefusal::Crosses { number } => {
                        (span.start..count).find(|&at| place::number(&before, at) == Some(number))
                    }
                    BarRefusal::FreeTime => free_bar(&before, span.start),
                    _ => None,
                };
                refusal(&before, line, at.unwrap_or(span.start), refusal_words(why))
            })?;
            work.apply(edit.commands)
                .map_err(|findings| fail(findings[0].message.clone()))?;
            if let Some((bar, wrong)) = made_wrong(&before, work.score()) {
                return Err(fail(format!(
                    "rebar would leave bar {} of the wrong length ({wrong}). Where the music \
                     of bars {said} is not a whole number of {beats}/{unit} bars, take more bars \
                     in, as far as the last one, which is filled out with rests",
                    place::bar_refs(work.score())[bar]
                )));
            }
            metred.remade(&before, work.score());
        }
        Verb::Transpose(said) => transpose::carry(work, said, line, lost)?,
    }
    Ok(())
}

/// The first bar a verb has made too long or too short, with its index among
/// those of `after`, and its staff with what `lint` says of it. A bar that was
/// reported already, and reads as it did, is not the verb's doing. One that the
/// verb left alone is, where it was fine beside what the verb has changed.
fn made_wrong(before: &Score, after: &Score) -> Option<(usize, String)> {
    let faults = |score: &Score| {
        let ids = place::part_ids(score);
        // `lint` looks past what the source hid and what is gathered into one
        // rest, which a verb writes into all the same.
        let mut seen = score.clone();
        for measure in seen
            .parts
            .iter_mut()
            .flat_map(|part| &mut part.staves)
            .flat_map(|staff| &mut staff.measures)
        {
            measure.hidden_in_source = false;
            measure.multiple_rest = None;
        }
        check(&seen)
            .into_iter()
            .filter(|finding| matches!(finding.code, "bar-long" | "bar-short"))
            .filter_map(|finding| {
                let part = ids
                    .iter()
                    .position(|id| Some(id) == finding.part.as_ref())?;
                let (staff, bar) = (finding.staff? - 1, finding.position? - 1);
                let held = &score.parts[part].staves[staff];
                let measure = &held.measures[bar];
                let name = match score.parts[part].staves.len() {
                    1 => ids[part].clone(),
                    _ => format!("{}.{}", ids[part], staff + 1),
                };
                let reads = (
                    (part, staff, measure.id),
                    measure.voices.clone(),
                    metres(held).swap_remove(bar),
                );
                Some((reads, bar, format!("{name}: {}", finding.message)))
            })
            .collect::<Vec<_>>()
    };
    let was: Vec<_> = faults(before).into_iter().map(|held| held.0).collect();
    faults(after)
        .into_iter()
        .find(|(reads, ..)| !was.contains(reads) && !left_at_an_end(before, after, reads.0.2))
        .map(|(_, bar, said)| (bar, said))
}

/// Whether the measure `id` is of the first or the last bar, which reads as it
/// did on every staff: what that has cost it is seen to once the script is
/// through.
fn left_at_an_end(before: &Score, after: &Score, id: Id) -> bool {
    let staves = || before.parts.iter().flat_map(|part| &part.staves);
    let Some(at) = staves().find_map(|staff| {
        staff
            .measures
            .iter()
            .position(|measure| measure.id == id)
            .filter(|&at| at == 0 || at + 1 == staff.measures.len())
    }) else {
        return false;
    };
    let held: HashMap<Id, &Vec<Voice>> = after
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .map(|measure| (measure.id, &measure.voices))
        .collect();
    staves()
        .filter_map(|staff| staff.measures.get(at))
        .all(|measure| held.get(&measure.id) == Some(&&measure.voices))
}

/// The first bar from `from` on that is in free time on some staff.
fn free_bar(score: &Score, from: usize) -> Option<usize> {
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .filter_map(|staff| {
            metres(staff)
                .iter()
                .skip(from)
                .position(|time| *time == TimeSignature::Free)
        })
        .min()
        .map(|at| from + at)
}

/// The first bar a copy of `span` cannot go into since it is not as long, with
/// what to say of it. Bars past the end are as the last one.
fn unlike(
    score: &Score,
    from: (usize, usize),
    onto: (usize, usize),
    span: &Range<usize>,
    at: usize,
) -> Option<(usize, String)> {
    let names = place::bar_refs(score);
    let of = |(part, staff): (usize, usize)| metres(&score.parts[part].staves[staff]);
    let (source, target) = (of(from), of(onto));
    span.clone().zip(at..).find_map(|(one, other)| {
        let other = other.min(target.len().checked_sub(1)?);
        let (copied, held) = (source.get(one)?, &target[other]);
        let free = |time: &TimeSignature| *time == TimeSignature::Free;
        let unlike = free(copied) != free(held) || copied.measure_length() != held.measure_length();
        unlike.then(|| {
            let message = format!(
                "bar {} is in {} and bar {} in {}: a copy goes into bars as long; rebar one of \
                 them first",
                names[one],
                crate::form::metre(copied),
                names[other],
                crate::form::metre(held)
            );
            (other, message)
        })
    })
}
