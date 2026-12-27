//! `time=`, which changes what stands at the head of the bars and leaves their
//! music, and the measuring of those bars once the script is through.

use std::collections::{HashMap, HashSet};

use otofu_model::{Beats, Command, Duration, Event, Id, Measure, Score, TimeSignature};

use super::score::metres;
use super::session::Work;
use crate::build;
use crate::finding::Finding;
use crate::place;

/// The bars `time=` has put under another metre. They are measured at the end,
/// since a later line may write them anew or put the old metre back.
#[derive(Default)]
pub(super) struct Metred {
    changes: Vec<Change>,
    /// The change that reaches each measure, by its id.
    bars: HashMap<Id, usize>,
    /// Measures of bars the script calls short.
    pub(super) short: HashSet<Id>,
}

/// One `time=`: its line, and the first and last measure of the top staff it
/// holds over.
struct Change {
    line: usize,
    first: Id,
    last: Id,
}

impl Metred {
    /// Passes over the bars whose music a verb has put anew, which it has
    /// divided or checked itself.
    pub(super) fn remade(&mut self, before: &Score, after: &Score) {
        let voices = |score: &Score| -> HashMap<Id, Vec<otofu_model::Voice>> {
            staves(score)
                .flat_map(|staff| &staff.measures)
                .filter(|measure| self.bars.contains_key(&measure.id))
                .map(|measure| (measure.id, measure.voices.clone()))
                .collect()
        };
        let (was, is) = (voices(before), voices(after));
        self.bars.retain(|id, _| was.get(id) == is.get(id));
    }

    /// Refuses music that no longer fits its metre. Where it all does, the
    /// beams written for the old one go.
    pub(super) fn settle(&self, work: &mut Work, original: &Score, findings: &mut Vec<Finding>) {
        if self.bars.is_empty() {
            return;
        }
        // The metre each measure had, and whether its bar was short of it.
        let mut was: HashMap<Id, (TimeSignature, bool)> = HashMap::new();
        let metres_of: Vec<Vec<TimeSignature>> = staves(original).map(metres).collect();
        for bar in 0..original.measure_count() {
            let of_bar = staves(original)
                .zip(&metres_of)
                .filter_map(|(staff, times)| longest(staff.measures.get(bar)?, &times[bar]))
                .map(|(_, length)| length)
                .max();
            for (staff, times) in staves(original).zip(&metres_of) {
                if let Some(measure) = staff.measures.get(bar) {
                    let short = of_bar.is_some_and(|held| held < times[bar].measure_length());
                    was.insert(measure.id, (times[bar].clone(), short));
                }
            }
        }

        let score = work.score();
        let refs = place::bar_refs(score);
        let index = |id: Id| {
            staves(score).find_map(|staff| staff.measures.iter().position(|held| held.id == id))
        };
        let mut unbeamed = Vec::new();
        let mut found = Vec::new();
        for (part, held) in score.parts.iter().enumerate() {
            for (staff, held) in held.staves.iter().enumerate() {
                let times = metres(held);
                for (bar, measure) in held.measures.iter().enumerate() {
                    let Some(&change) = self.bars.get(&measure.id) else {
                        continue;
                    };
                    let time = &times[bar];
                    let old = was.get(&measure.id);
                    if old.is_some_and(|old| old.0 == *time) {
                        continue;
                    }
                    for event in measure.voices.iter().flat_map(|voice| &voice.events) {
                        if let Event::Chord(chord) = event
                            && !chord.beams.is_empty()
                        {
                            unbeamed.push(Command::SetBeams {
                                chord: chord.id,
                                beams: Vec::new(),
                            });
                        }
                    }
                    let Some((number, length)) = longest(measure, time) else {
                        continue;
                    };
                    let full = time.measure_length();
                    let short = self.short.contains(&measure.id) || old.is_some_and(|old| old.1);
                    if !time.is_printed() || length == full || length < full && short {
                        continue;
                    }
                    let Some(mut finding) =
                        build::length_finding(length, full, time, false, true, false)
                    else {
                        continue;
                    };
                    let change = &self.changes[change];
                    if let (Some(first), Some(last)) = (index(change.first), index(change.last)) {
                        let bars = match first == last {
                            true => refs[first].to_string(),
                            false => format!("{}-{}", refs[first], refs[last]),
                        };
                        finding.message.push_str(&format!(
                            "; `rebar {bars} {}/{}`, in place of time=, divides the music of \
                             these bars again",
                            time.beats(),
                            time.beat_type()
                        ));
                    }
                    let mut finding = finding.at_bar(score, bar).on_staff(score, part, staff);
                    finding.voice = Some(place::voice_number(held, number));
                    finding.line = (change.line > 0).then_some(change.line);
                    found.push(finding);
                }
            }
        }
        if found.is_empty()
            && let Err(refused) = work.apply(unbeamed)
        {
            findings.extend(refused);
        }
        // Bar by bar, since only so many are shown.
        found.sort_by_key(|finding| finding.position);
        findings.extend(found);
    }
}

fn staves(score: &Score) -> impl Iterator<Item = &otofu_model::Staff> {
    score.parts.iter().flat_map(|part| &part.staves)
}

/// The voice of `measure` that says how long it is, one that rests the whole
/// bar saying nothing of it.
pub(super) fn longest(measure: &Measure, time: &TimeSignature) -> Option<(u8, Beats)> {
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

/// Puts `time` from the bar at `bar` to the next change of metre, on every
/// staff.
pub(super) fn set_time(
    work: &mut Work,
    bar: usize,
    time: &TimeSignature,
    line: usize,
    metred: &mut Metred,
) -> Result<(), String> {
    let score = work.score();
    let times: Vec<Vec<TimeSignature>> = staves(score).map(metres).collect();
    let count = score.measure_count();
    let end = (bar + 1..count)
        .find(|&at| {
            staves(score).zip(&times).any(|(staff, times)| {
                staff
                    .measures
                    .get(at)
                    .and_then(|measure| measure.attributes.time.as_ref())
                    .is_some_and(|stated| times.get(bar) != Some(stated))
            })
        })
        .unwrap_or(count);

    let mut commands = Vec::new();
    for (staff, times) in staves(score).zip(&times) {
        for (at, measure) in staff.measures.iter().enumerate().take(end + 1).skip(bar) {
            let mut attributes = measure.attributes.clone();
            if at == bar {
                attributes.time = (at == 0 || times[at - 1] != *time).then(|| time.clone());
            } else if at < end || attributes.time.as_ref() == Some(time) {
                attributes.time = None;
            }
            if attributes.time != measure.attributes.time {
                attributes.time_hidden = false;
                commands.push(Command::SetAttributes {
                    measure: measure.id,
                    attributes,
                });
            }
        }
    }

    let change = metred.changes.len();
    let top = staves(score).next().ok_or("the score has no staff")?;
    let (Some(first), Some(last)) = (
        top.measures.get(bar),
        top.measures
            .get(end.min(top.measures.len()).saturating_sub(1)),
    ) else {
        return Err("the top staff has no such bar".into());
    };
    metred.changes.push(Change {
        line,
        first: first.id,
        last: last.id,
    });
    for staff in staves(score) {
        for measure in staff.measures.iter().take(end).skip(bar) {
            metred.bars.insert(measure.id, change);
        }
    }

    commands.extend(work.session().split_rests(&[bar, end]));
    work.apply(commands)
        .map_err(|findings| findings[0].message.clone())
}
