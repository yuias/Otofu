//! Bars that are short of their metre for where they stand, such as a pickup,
//! which an edit can take from them without writing into them.

use std::collections::{HashMap, HashSet};

use otofu_model::score::is_for_the_score;
use otofu_model::{Beats, Command, Duration, Event, Id, Rest, Score, Voice};

use super::lengths::bar_length;
use super::score::{lowest_voice, metres};
use super::session::Work;
use crate::check::bar_lengths;
use crate::finding::{Finding, Severity};
use crate::place;

/// A bar of a staff that `lint` finds too long or too short.
struct Fault {
    part: Id,
    staff: usize,
    measure: Id,
    bar: usize,
    /// Of the voice at fault: the one that runs over, or the longest.
    length: Beats,
    finding: Finding,
}

impl Fault {
    /// Whether both say the same of the same bar, whatever its notes are.
    fn same(&self, other: &Fault) -> bool {
        (self.part, self.staff, self.measure, self.length)
            == (other.part, other.staff, other.measure, other.length)
    }
}

fn faults(score: &Score) -> Vec<Fault> {
    let ids = place::part_ids(score);
    bar_lengths(score)
        .into_iter()
        .filter_map(|finding| {
            let part = ids
                .iter()
                .position(|id| Some(id) == finding.part.as_ref())?;
            let (staff, bar) = (finding.staff? - 1, finding.position? - 1);
            let held = &score.parts[part].staves[staff];
            let measure = held.measures.get(bar)?;
            let time = metres(held).swap_remove(bar);
            let number = finding
                .voice
                .map(|voice| lowest_voice(held).saturating_add(voice.saturating_sub(1)));
            let length = measure
                .voices
                .iter()
                .filter(|voice| number.is_none_or(|number| voice.number == number))
                .map(|voice| voice.length(&time))
                .max()?;
            Some(Fault {
                part: score.parts[part].id,
                staff,
                measure: measure.id,
                bar,
                length,
                finding,
            })
        })
        .collect()
}

/// The measures of the bar at `bar`, staff by staff.
fn column(score: &Score, bar: usize) -> impl Iterator<Item = Id> + '_ {
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .filter_map(move |staff| staff.measures.get(bar))
        .map(|measure| measure.id)
}

/// The bars that are wrong in `after` and were not in `before`: first those the
/// edit has done, then those `lint` only passes over no longer. `declared`
/// holds the measures of bars the script calls short.
fn made_wrong(before: &Score, after: &Score, declared: &HashSet<Id>) -> (Vec<Fault>, Vec<Fault>) {
    let was = faults(before);
    let wrong: HashSet<Id> = was
        .iter()
        .flat_map(|fault| column(before, fault.bar))
        .collect();
    let old_parts: HashSet<Id> = before.parts.iter().map(|part| part.id).collect();
    // A third part ends what `lint` passes over in two parts that are two
    // hands, which adding it has not spoilt.
    let added = after.parts.iter().any(|part| !old_parts.contains(&part.id));
    let without_new = added.then(|| {
        let mut score = after.clone();
        score.parts.retain(|part| old_parts.contains(&part.id));
        faults(&score)
    });
    let lengths = |score: &Score| -> HashMap<Id, Beats> {
        score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| {
                let times = metres(staff);
                staff.measures.iter().zip(times).map(|(measure, time)| {
                    let written = measure.voices.iter().map(|voice| voice.length(&time)).max();
                    (measure.id, written.unwrap_or_default())
                })
            })
            .collect()
    };
    let (held, holds) = (lengths(before), lengths(after));
    let (excused, done): (Vec<Fault>, Vec<Fault>) = faults(after)
        .into_iter()
        .filter(|fault| {
            let old = was.iter().any(|was| was.same(fault));
            // A bar the script says is short, and has made so, is as wished.
            let wished = declared.contains(&fault.measure)
                && held.get(&fault.measure) != holds.get(&fault.measure);
            // A new part rests as the others play, wrong bars and all.
            let as_played = !old_parts.contains(&fault.part)
                && column(after, fault.bar).any(|measure| wrong.contains(&measure));
            !(old || wished || as_played)
        })
        .partition(|fault| {
            old_parts.contains(&fault.part)
                && without_new
                    .as_ref()
                    .is_some_and(|without| !without.iter().any(|other| other.same(fault)))
        });
    (done, excused)
}

/// The length that every staff of the bar at `bar` stops at, where all that say
/// anything of it stop short of their metre alike.
fn short_alike(score: &Score, bar: usize) -> Option<Beats> {
    let mut alike = None;
    for staff in score.parts.iter().flat_map(|part| &part.staves) {
        let measure = staff.measures.get(bar)?;
        let time = metres(staff).swap_remove(bar);
        let longest = measure
            .voices
            .iter()
            .filter(|voice| !rests_the_bar(voice))
            .map(|voice| voice.length(&time))
            .max();
        let Some(longest) = longest else {
            continue;
        };
        if longest >= time.measure_length() || alike.is_some_and(|held| held != longest) {
            return None;
        }
        alike = Some(longest);
    }
    alike
}

fn rests_the_bar(voice: &Voice) -> bool {
    voice
        .events
        .iter()
        .all(|event| event.duration() == Duration::Measure)
}

/// Fills the bar at `bar`, in which every voice stops at `length`, with rests
/// before its notes where `front` says so, and else after them.
fn fill(score: &mut Score, bar: usize, length: Beats, front: bool) {
    for staff in score.parts.iter_mut().flat_map(|part| &mut part.staves) {
        let time = metres(staff).swap_remove(bar);
        let metre = time.measure_length();
        let Some(measure) = staff.measures.get_mut(bar) else {
            continue;
        };
        let first = measure.voices.iter().map(|voice| voice.number).min();
        for voice in &mut measure.voices {
            let whole = rests_the_bar(voice);
            let gap = match front || whole {
                true => metre - length,
                false => metre - voice.length(&time),
            };
            if whole {
                // Chord names over a whole rest stand at beats of the pickup,
                // which now ends the bar.
                for event in &mut voice.events {
                    let directions = event.directions_mut();
                    for at in 0..directions.len() {
                        if front && !is_for_the_score(directions, at) {
                            directions[at].offset += gap;
                        }
                    }
                }
                continue;
            }
            let from = match front {
                true => Beats::default(),
                false => metre - gap,
            };
            let mut rests: Vec<Event> = time
                .rests(from, gap)
                .into_iter()
                .map(|duration| {
                    let mut rest = Rest::new(duration);
                    // A further voice is silent where it has nothing to say.
                    rest.visible = first == Some(voice.number);
                    Event::Rest(rest)
                })
                .collect();
            if front {
                // A tempo or a rehearsal mark stays at the head of its bar.
                if let (Some(note), Some(rest)) = (voice.events.first_mut(), rests.first_mut()) {
                    let held = note.directions_mut();
                    let marks: Vec<bool> = (0..held.len())
                        .map(|at| held[at].offset == Beats::default() && is_for_the_score(held, at))
                        .collect();
                    let mut marks = marks.into_iter();
                    let (stay, keep) = std::mem::take(held)
                        .into_iter()
                        .partition(|_| marks.next() == Some(true));
                    *held = keep;
                    *rest.directions_mut() = stay;
                }
                voice.events.splice(0..0, rests);
            } else {
                // A sign at the barline goes on standing there.
                let end = voice.length(&time);
                if let Some(last) = voice.events.last_mut() {
                    let onset = end - last.whole_notes(&time);
                    let directions = last.directions_mut();
                    for at in 0..directions.len() {
                        if onset + directions[at].offset >= length
                            && is_for_the_score(directions, at)
                        {
                            directions[at].offset += gap;
                        }
                    }
                }
                voice.events.extend(rests);
            }
            let silent = voice.events.iter().all(|event| {
                matches!(event, Event::Rest(rest) if rest.visible && !rest.cue
                    && rest.directions.is_empty() && rest.fermata.is_none()
                    && rest.duration.tuplet().is_none())
            });
            if silent {
                voice.events.truncate(1);
                if let Event::Rest(rest) = &mut voice.events[0] {
                    rest.duration = Duration::Measure;
                }
            }
        }
    }
}

/// A first bar numbered 0 is a pickup by its number. Once it is a full bar, the
/// bars are counted from 1, up to where the source counts anew.
fn count_from_one(work: &mut Work) -> Result<bool, Vec<Finding>> {
    let score = work.score();
    let numbers: Vec<u32> = score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .next()
        .map_or_else(Vec::new, |staff| {
            staff
                .measures
                .iter()
                .map(|measure| measure.number)
                .collect()
        });
    let Some(time) = score
        .parts
        .first()
        .and_then(|part| part.staves.first())
        .and_then(|staff| metres(staff).first().cloned())
    else {
        return Ok(false);
    };
    if numbers.first() != Some(&0) || bar_length(score, 0, &time) < time.measure_length() {
        return Ok(false);
    }
    let to = (1..numbers.len())
        .find(|&at| numbers[at] < numbers[at - 1])
        .unwrap_or(numbers.len());
    work.apply(vec![Command::ShiftMeasureNumbers { from: 0, to, by: 1 }])?;
    Ok(true)
}

/// What is to be said of a bar that stays wrong: what to do instead.
fn advice(before: &Score, after: &Score, fault: &Fault) -> String {
    let bar = fault.bar;
    let now = &place::bar_refs(after)[bar];
    let measures = |score: &Score| -> Vec<Id> {
        score
            .parts
            .iter()
            .find(|part| part.id == fault.part)
            .and_then(|part| part.staves.get(fault.staff))
            .map_or_else(Vec::new, |staff| {
                staff.measures.iter().map(|measure| measure.id).collect()
            })
    };
    let (was, is) = (measures(before), measures(after));
    let full = format!("write bar {now} in full on every staff");
    let found = was.iter().position(|&id| id == fault.measure);
    let Some(at) = found.filter(|_| fault.finding.code == "bar-short") else {
        return format!("{full} in the same script");
    };
    let old = &place::bar_refs(before)[at];
    let earlier = bar.checked_sub(1).and_then(|bar| is.get(bar));
    let later = is.get(bar + 1);
    let parted_before = earlier != at.checked_sub(1).and_then(|at| was.get(at));
    let parted_after = later != was.get(at + 1);
    let new = |id: Option<&Id>| id.is_some_and(|id| !was.contains(id));
    let why = "it may be short only beside what stood next to it";
    if parted_before && new(earlier) {
        format!("{why}, so insert after bar {old} instead, or {full} after the insert")
    } else if parted_after && new(later) {
        format!("{why}, so insert before bar {old} instead, or {full} after the insert")
    } else if parted_before || parted_after {
        format!("{why}, so delete bar {old} too, or {full} in the same script")
    } else {
        format!(
            "it was right so only with what the edit changes around it, such as a barline, \
             repeat sign, ending, part or voice: leave that as it is, or {full} in the same \
             script"
        )
    }
}

/// Puts right what the edit has spoilt of bars it did not write, where a plain
/// repair does, and refuses the rest.
pub(super) fn settle(
    work: &mut Work,
    original: &Score,
    declared: &HashSet<Id>,
    line: Option<usize>,
    hints: &mut Vec<(Finding, Option<Id>)>,
) -> Vec<Finding> {
    let (mut wrong, mut excused) = made_wrong(original, work.score(), declared);
    let ends = |score: &Score| {
        let first = score.parts.iter().flat_map(|part| &part.staves).next();
        let measures = first.map_or(&[][..], |staff| &staff.measures);
        (
            column(score, 0).collect::<HashSet<Id>>(),
            column(score, measures.len().saturating_sub(1)).collect::<HashSet<Id>>(),
        )
    };
    let (opening, closing) = ends(original);
    let mut filled = Vec::new();
    for fault in &wrong {
        let (score, bar) = (work.score(), fault.bar);
        let front = bar > 0 && opening.contains(&fault.measure);
        let back = bar + 1 < score.measure_count() && closing.contains(&fault.measure);
        if filled.iter().any(|&(held, _)| held == bar) || !(front || back) {
            continue;
        }
        let Some(length) = short_alike(score, bar) else {
            continue;
        };
        work.change(|score| fill(score, bar, length, front));
        filled.push((bar, front));
    }
    if !filled.is_empty() {
        (wrong, excused) = made_wrong(original, work.score(), declared);
    }
    if !wrong.is_empty() {
        return refusals(original, work.score(), wrong, line);
    }
    // Bars put before the pickup leave the first bar a full one, whoever has
    // filled the pickup.
    let pickup_moved = !column(work.score(), 0).any(|measure| opening.contains(&measure));
    let counted = match pickup_moved {
        true => count_from_one(work),
        false => Ok(false),
    };
    let counted = match counted {
        Ok(counted) => counted,
        Err(refused) => return refused,
    };
    let score = work.score();
    let mut hint = |bar: usize, said: &str| {
        let finding = Finding::hint("filled", said).at_bar(score, bar);
        hints.push((finding, column(score, bar).next()));
    };
    for &(bar, front) in &filled {
        hint(
            bar,
            match front {
                true => {
                    "the pickup has bars before it now and is a full bar: rests were put before \
                     its notes"
                }
                false => {
                    "the last bar was short and has bars after it now: rests were put after its \
                     notes"
                }
            },
        );
    }
    if counted {
        hint(
            0,
            "with no pickup to open the piece, its bars are counted from 1",
        );
    }
    hints.extend(excused.into_iter().map(|fault| {
        let mut finding = fault.finding;
        finding.severity = Severity::Hint;
        finding.message.push_str(
            "; the bar is as it was, which `lint` passed over while two parts read as two hands",
        );
        (finding, column(work.score(), fault.bar).next())
    }));
    Vec::new()
}

/// One error a bar, which names no staff where more than one is at fault.
fn refusals(before: &Score, after: &Score, wrong: Vec<Fault>, line: Option<usize>) -> Vec<Finding> {
    let mut said: Vec<(usize, Finding)> = Vec::new();
    for fault in wrong {
        if let Some((_, finding)) = said.iter_mut().find(|held| held.0 == fault.bar) {
            (finding.part, finding.staff, finding.voice) = (None, None, None);
            continue;
        }
        let advice = advice(before, after, &fault);
        let mut finding = fault.finding;
        finding.message = format!("{}; {advice}", finding.message);
        finding.line = line;
        said.push((fault.bar, finding));
    }
    said.into_iter().map(|(_, finding)| finding).collect()
}
