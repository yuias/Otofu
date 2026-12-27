use crate::finding::Finding;
use otofu_document::Document;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{Event, Id, Measure, Score, Voice};
use otofu_session::{BarAt, BarRange, HideEmptyStaves, Rewritten, Session};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

pub(super) fn open(document: &Document, score: Score, font: SmuflFont) -> Session {
    let mut document = document.clone();
    document.score = score;
    // Every bar has to be drawn to be found.
    document.options.rests.consolidate = false;
    document.options.system.hide_empty = HideEmptyStaves::Never;
    Session::open(document, font, Box::new(NominalText))
}

pub(super) fn refused(what: impl std::fmt::Display) -> Vec<Finding> {
    vec![Finding::error("refused", what.to_string())]
}

/// Adds `count` empty bars after the last.
pub(super) fn add_bars(session: &mut Session, mut count: usize) -> Result<(), Vec<Finding>> {
    while count > 0 {
        let score = session.score();
        let part = score
            .parts
            .iter()
            .position(|part| !part.staves.is_empty())
            .ok_or_else(|| refused("the score has no staff"))?;
        let last = score.parts[part].staves[0]
            .measures
            .len()
            .checked_sub(1)
            .ok_or_else(|| refused("the score has no bar"))?;
        // A range adds as many bars as it holds.
        let taken = count.min(last + 1);
        let at = |measure| BarAt {
            part,
            staff: 0,
            measure,
        };
        let range = BarRange {
            from: at(last + 1 - taken),
            to: at(last),
            stack: false,
        };
        let added = session.insert_bars(&range, true).map_err(|refusal| {
            refused(match refusal {
                otofu_session::BarRefusal::Uneven => {
                    "no bar can be added: the staves do not all have as many bars".to_string()
                }
                refusal => format!("no bar can be added: {refusal:?}"),
            })
        })?;
        session.apply(added.commands).map_err(refused)?;
        count -= taken;
    }
    Ok(())
}

/// Every voice of `next` that differs from that of `before`.
pub(super) fn rewritten(before: &Score, next: &Score) -> Vec<Rewritten> {
    let ids = |voice: &Voice| -> Vec<Id> { voice.events.iter().flat_map(Event::ids).collect() };
    let mut voices = Vec::new();
    for (part, (was, is)) in before.parts.iter().zip(&next.parts).enumerate() {
        for (staff, (was, is)) in was.staves.iter().zip(&is.staves).enumerate() {
            for (measure, (was, is)) in was.measures.iter().zip(&is.measures).enumerate() {
                let numbers: BTreeSet<u8> = was
                    .voices
                    .iter()
                    .chain(&is.voices)
                    .map(|voice| voice.number)
                    .collect();
                for number in numbers {
                    let find = |measure: &Measure| {
                        measure
                            .voices
                            .iter()
                            .find(|voice| voice.number == number)
                            .cloned()
                    };
                    let (old, new) = (find(was), find(is));
                    let same = old == new && old.as_ref().map(ids) == new.as_ref().map(ids);
                    if !same {
                        voices.push(Rewritten {
                            part,
                            staff,
                            measure,
                            number,
                            events: new.map_or_else(Vec::new, |voice| voice.events),
                        });
                    }
                }
            }
        }
    }
    voices
}

/// The runs of bars that differ between two scores.
pub(super) fn changed_bars(before: &Score, after: &Score) -> Vec<Range<usize>> {
    let mut changed = BTreeSet::new();
    let ids = |measure: &Measure| -> Vec<Id> {
        measure
            .voices
            .iter()
            .flat_map(|voice| &voice.events)
            .flat_map(Event::ids)
            .collect()
    };
    for (was, is) in before.parts.iter().zip(&after.parts) {
        for (was, is) in was.staves.iter().zip(&is.staves) {
            for (at, is) in is.measures.iter().enumerate() {
                let same = was
                    .measures
                    .get(at)
                    .is_some_and(|was| was == is && ids(was) == ids(is));
                if !same {
                    changed.insert(at);
                }
            }
        }
        // A curve changes the bars at its ends.
        let differ = was
            .spanners
            .iter()
            .filter(|spanner| !is.spanners.contains(spanner))
            .chain(
                is.spanners
                    .iter()
                    .filter(|spanner| !was.spanners.contains(spanner)),
            );
        let ends: HashSet<Id> = differ
            .flat_map(|spanner| [spanner.from, spanner.to])
            .collect();
        for staff in &is.staves {
            for (at, measure) in staff.measures.iter().enumerate() {
                let notes = measure
                    .voices
                    .iter()
                    .flat_map(|voice| &voice.events)
                    .flat_map(Event::ids);
                if notes.into_iter().any(|id| ends.contains(&id)) {
                    changed.insert(at);
                }
            }
        }
    }
    let mut runs: Vec<Range<usize>> = Vec::new();
    for at in changed {
        match runs.last_mut() {
            Some(run) if run.end == at => run.end += 1,
            _ => runs.push(at..at + 1),
        }
    }
    runs
}
