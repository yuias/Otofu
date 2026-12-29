use crate::finding::Finding;
use otofu_document::Document;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{Command, Event, Id, Measure, Score, Voice};
use otofu_session::{BarAt, BarRange, BarRefusal, HideEmptyStaves, Rewritten, Session};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

/// The score as the script has it so far, and the session that changes it,
/// opened when the first change needs it. Nothing of it is engraved, which
/// would take longer than all the rest of an edit.
pub(super) struct Work<'a> {
    document: &'a Document,
    /// What there is until the session is open.
    score: Score,
    font: Option<SmuflFont>,
    session: Option<Session>,
    /// Whether anything has been applied.
    pub(super) touched: bool,
}

impl<'a> Work<'a> {
    pub(super) fn new(document: &'a Document, font: SmuflFont) -> Self {
        let mut score = document.score.clone();
        score.assign_ids();
        Self {
            document,
            score,
            font: Some(font),
            session: None,
            touched: false,
        }
    }

    pub(super) fn score(&self) -> &Score {
        self.session.as_ref().map_or(&self.score, Session::score)
    }

    pub(super) fn session(&mut self) -> &mut Session {
        let Self {
            document,
            score,
            font,
            session,
            ..
        } = self;
        session.get_or_insert_with(|| {
            let mut document = document.clone();
            document.score = std::mem::take(score);
            // A bar is named by the page, so every bar of every staff has to be
            // on it, each by itself.
            document.options.rests.consolidate = false;
            document.options.system.hide_empty = HideEmptyStaves::Never;
            document.options.parts = Default::default();
            let font = font.take().expect("the session is opened once");
            Session::open_undrawn(document, font, Box::new(NominalText))
        })
    }

    /// Changes the score where no command of the session does, which the
    /// session is closed for and opened anew when next needed.
    pub(super) fn change(&mut self, change: impl FnOnce(&mut Score)) {
        if let Some(session) = self.session.take() {
            self.score = session.score().clone();
            self.font = Some(session.into_font());
        }
        change(&mut self.score);
        self.score.assign_ids();
        self.touched = true;
    }

    pub(super) fn apply(&mut self, commands: Vec<Command>) -> Result<(), Vec<Finding>> {
        if commands.is_empty() {
            return Ok(());
        }
        // A script writes each note for the bar it names.
        self.session().apply_written(commands).map_err(refused)?;
        self.touched = true;
        Ok(())
    }

    /// The first staff, by which a bar is chosen for what reaches every staff.
    pub(super) fn first_staff(&self) -> Result<(usize, usize), String> {
        let parts = &self.score().parts;
        parts
            .iter()
            .position(|part| !part.staves.is_empty())
            .map(|part| (part, 0))
            .ok_or_else(|| "the score has no staff".to_string())
    }

    /// The range of the session that takes the bars of `bars` on the staves
    /// from `from` to `to`, or on every staff where `stack` says so.
    pub(super) fn range(
        &mut self,
        from: (usize, usize),
        to: (usize, usize),
        bars: Range<usize>,
        stack: bool,
    ) -> Result<BarRange, String> {
        let at = |(part, staff), measure| BarAt {
            part,
            staff,
            measure,
        };
        let range = BarRange {
            from: at(from, bars.start),
            to: at(to, bars.end.saturating_sub(1)),
            stack,
        };
        // The session finds a range on the page. A bar it would take with a
        // neighbour, or does not draw, must not pass for the one named.
        let drawn = self.session().bars_spanned(&range);
        match drawn {
            Some(drawn) if drawn == range => Ok(range),
            _ => Err("these bars cannot be reached one by one".to_string()),
        }
    }

    /// Puts `count` empty bars on every staff before or after the bar at `at`.
    pub(super) fn insert(&mut self, at: usize, after: bool, count: usize) -> Result<(), String> {
        let staff = self.first_staff()?;
        let start = at + usize::from(after);
        let mut range = self.range(staff, staff, at..at + 1, false)?;
        let mut after = after;
        let mut held = 0;
        while held < count {
            let added = self
                .session()
                .insert_bars(&range, after)
                .map_err(refusal_words)?;
            self.apply(added.commands)
                .map_err(|findings| findings[0].message.clone())?;
            held += range.to.measure - range.from.measure + 1;
            if held < count {
                // A range adds as many bars as it holds, and what is in now is
                // empty alike.
                let take = (count - held).min(held);
                range = self.range(staff, staff, start..start + take, false)?;
                after = true;
            }
        }
        Ok(())
    }

    /// Adds `count` empty bars after the last.
    pub(super) fn add_bars(&mut self, count: usize) -> Result<(), String> {
        let last = self
            .score()
            .measure_count()
            .checked_sub(1)
            .ok_or_else(|| "the score has no bar".to_string())?;
        self.insert(last, true, count)
            .map_err(|why| format!("no bar can be added: {why}"))
    }
}

/// Why the session did nothing to bars, in the words of the text.
pub(super) fn refusal_words(refusal: BarRefusal) -> String {
    match refusal {
        BarRefusal::EveryBar => "every bar would go, and a score keeps one at least",
        BarRefusal::Uneven => "not every staff has as many bars",
        BarRefusal::Metre => "a bar copied is not as long as the bar it would go in",
        BarRefusal::Drums => "notes do not go from bars of drums to others, or the reverse",
        BarRefusal::Gone => "these bars cannot be reached",
        BarRefusal::FreeTime => "the bars are in free time, which has no barlines to move",
        BarRefusal::HasNotes => "the first bar has notes, so it cannot be made shorter",
        BarRefusal::Crosses { number } => {
            return format!(
                "bar {number} holds something that cannot be cut at a new barline, such as a \
                 tuplet or a length no note value writes"
            );
        }
        BarRefusal::NotBars => "the copy of the bars could not be read",
        BarRefusal::NoFirstEnding => "a second ending needs a first one before it",
        BarRefusal::EndingNumbers => {
            "the first ending needs number 1, and each number can be used once"
        }
        BarRefusal::NoRoom { number } => {
            return format!("the bars from bar {number} do not fit on one system");
        }
    }
    .to_string()
}

pub(super) fn refused(what: impl std::fmt::Display) -> Vec<Finding> {
    vec![Finding::error("refused", what.to_string())]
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

/// The runs of bars that differ between two scores, told by their ids, since
/// bars come and go. A bar that is only numbered anew has not changed.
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
    for is in &after.parts {
        // Parts come and go, so they are told by their ids too.
        let Some(was) = before.parts.iter().find(|was| was.id == is.id) else {
            // A part that came in rests; what has been written into it counts.
            for staff in &is.staves {
                for (at, measure) in staff.measures.iter().enumerate() {
                    let written =
                        measure
                            .voices
                            .iter()
                            .flat_map(|voice| &voice.events)
                            .any(|event| {
                                matches!(event, Event::Chord(_)) || !event.directions().is_empty()
                            });
                    if written {
                        changed.insert(at);
                    }
                }
            }
            continue;
        };
        for (was, is) in was.staves.iter().zip(&is.staves) {
            let held: HashMap<Id, &Measure> = was
                .measures
                .iter()
                .map(|measure| (measure.id, measure))
                .collect();
            for (at, is) in is.measures.iter().enumerate() {
                let same = held.get(&is.id).is_some_and(|&was| {
                    let mut was_numbered = was.clone();
                    was_numbered.number = is.number;
                    was_numbered == *is && ids(was) == ids(is)
                });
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
    runs(changed)
}

/// The indices, given in ascending order, as runs.
pub(super) fn runs(indices: impl IntoIterator<Item = usize>) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for at in indices {
        match runs.last_mut() {
            Some(run) if run.end == at => run.end += 1,
            _ => runs.push(at..at + 1),
        }
    }
    runs
}
