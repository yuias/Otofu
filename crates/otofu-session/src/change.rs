//! Changes of what stands on the bars a [`BarRange`] chooses: barlines,
//! repeat signs and endings. Like the other commands on bars these reach every
//! staff of the score, and the range stays selected.

use super::{BarEdit, BarRange, BarRefusal, Session};
use otofu_model::{Barline, Command, EndingStop, Measure};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// A change of what stands on the selected bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BarChange {
    /// `Regular`, `Double` or `Final`, at the right of the last bar.
    Barline(Barline),
    /// Repeats the selected bars, or takes their repeat off.
    Repeat,
    /// How many times the repeat closing on the last bar is played.
    Times(u8),
    /// Makes the selected bars the first ending, which closes the repeat, or
    /// takes their bracket off.
    FirstEnding,
    /// Makes the selected bars the ending after a first one, or takes their
    /// bracket off.
    SecondEnding,
}

/// What the page menu ticks for selected bars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarMarks {
    pub barline: Barline,
    pub repeat: bool,
    pub first_ending: bool,
    pub second_ending: bool,
    /// `None` where the last bar closes no repeat.
    pub times: Option<u8>,
}

/// One ending of the score as playback reads it, any staff counting.
struct Ending<'a> {
    start: usize,
    /// Its last bar: the first to stop an ending or close a repeat, or else the
    /// one before the next ending.
    end: usize,
    /// Where its bracket stops, which can lie past a repeat sign inside it.
    stop: Option<usize>,
    numbers: &'a [u8],
}

impl Session {
    /// Makes `change` to the bars `range` covers, on every staff of the score.
    /// No commands where the bars already are that way or cannot take it.
    /// A second ending with no first one before it is refused.
    pub fn change_bars(&self, range: &BarRange, change: BarChange) -> Result<BarEdit, BarRefusal> {
        let span = self.span(range).ok_or(BarRefusal::Gone)?;
        let len = self.even_len().ok_or(BarRefusal::Uneven)?;
        let marks = self.marks_of(range, &span);
        let (a, b) = (span.start, span.end);
        let staves = || self.score.parts.iter().flat_map(|part| &part.staves);
        // What a bar at `at` closes with once it has no repeat sign.
        let plain = |at: usize| {
            if at + 1 == len {
                Barline::Final
            } else {
                Barline::Regular
            }
        };
        let endings = self.endings(len);
        let overlaps = |ending: &Ending| ending.start < b && ending.end >= a;
        // The endings this change takes off, the one it writes, and the bar
        // where an ending may go on following one that goes.
        let mut gone = vec![false; endings.len()];
        let mut added = None;
        let mut stays = None;
        let mut commands = Vec::new();
        // The measure indices a new sign now stands before, which a declared
        // rest cannot run over.
        let mut cuts = Vec::new();

        match change {
            BarChange::Barline(style @ (Barline::Regular | Barline::Double | Barline::Final)) => {
                for staff in staves() {
                    let bar = &staff.measures[b - 1];
                    if bar.right_barline != style {
                        set_right(&mut commands, bar, style);
                    }
                }
                // A first ending whose repeat goes would keep the next from
                // being played.
                if self.closes_repeat(b - 1) {
                    for (gone, ending) in gone.iter_mut().zip(&endings) {
                        *gone = ending.end == b - 1 && ending.numbers.contains(&1);
                    }
                }
                if style != Barline::Regular && !commands.is_empty() {
                    cuts.push(b);
                }
            }
            BarChange::Barline(_) => {}
            BarChange::Repeat if marks.repeat => {
                // A later ending right after the range belongs to the repeat
                // too, even without a first one inside it.
                for (gone, ending) in gone.iter_mut().zip(&endings) {
                    *gone = span.contains(&ending.start)
                        || ending.start == b && !ending.numbers.contains(&1);
                }
                for staff in staves() {
                    let first = &staff.measures[a];
                    if first.left_barline == Some(Barline::RepeatStart) {
                        commands.push(Command::SetLeftBarline {
                            measure: first.id,
                            barline: None,
                        });
                    }
                    let last = &staff.measures[b - 1];
                    if last.right_barline == Barline::RepeatEnd {
                        set_right(&mut commands, last, plain(b - 1));
                    }
                }
            }
            BarChange::Repeat => {
                // Only a first ending closing on the last bar still fits.
                for (gone, ending) in gone.iter_mut().zip(&endings) {
                    let fits = ending.start >= a
                        && ending.end == b - 1
                        && ending.numbers.contains(&1)
                        && (ending.stop == Some(b - 1) || self.closes_repeat(b - 1));
                    *gone = overlaps(ending) && !fits;
                }
                for staff in staves() {
                    for (at, bar) in (a..b).zip(&staff.measures[a..b]) {
                        if at > a && bar.left_barline == Some(Barline::RepeatStart) {
                            commands.push(Command::SetLeftBarline {
                                measure: bar.id,
                                barline: None,
                            });
                        }
                        if at + 1 < b && bar.right_barline == Barline::RepeatEnd {
                            set_right(&mut commands, bar, Barline::Regular);
                        }
                    }
                    // A repeat from the start of the score needs no sign there.
                    let first = &staff.measures[a];
                    if a > 0 && first.left_barline != Some(Barline::RepeatStart) {
                        commands.push(Command::SetLeftBarline {
                            measure: first.id,
                            barline: Some(Barline::RepeatStart),
                        });
                    }
                    let last = &staff.measures[b - 1];
                    if last.right_barline != Barline::RepeatEnd {
                        set_right(&mut commands, last, Barline::RepeatEnd);
                    }
                }
                cuts.extend([a, b]);
            }
            BarChange::FirstEnding | BarChange::SecondEnding => {
                let first = change == BarChange::FirstEnding;
                let on = if first {
                    marks.first_ending
                } else {
                    marks.second_ending
                };
                if !on {
                    added = Some(if first {
                        stays = Some(b);
                        (span.clone(), vec![1], EndingStop::Hooked)
                    } else {
                        // Playback would never reach it otherwise.
                        let before = endings
                            .iter()
                            .find(|ending| ending.end + 1 == a && self.closes_repeat(ending.end))
                            .ok_or(BarRefusal::NoFirstEnding)?;
                        let highest = before.numbers.iter().copied().max().unwrap_or(1);
                        let number = highest.saturating_add(1);
                        (span.clone(), vec![number], EndingStop::Open)
                    });
                    for staff in staves() {
                        for (at, bar) in (a..b).zip(&staff.measures[a..b]) {
                            // Going back into the ending would skip it.
                            if first && bar.left_barline == Some(Barline::RepeatStart) {
                                commands.push(Command::SetLeftBarline {
                                    measure: bar.id,
                                    barline: None,
                                });
                            }
                            let closing = first && at + 1 == b;
                            if closing && bar.right_barline != Barline::RepeatEnd {
                                set_right(&mut commands, bar, Barline::RepeatEnd);
                            } else if !closing && bar.right_barline == Barline::RepeatEnd {
                                set_right(&mut commands, bar, plain(at));
                            }
                        }
                    }
                    cuts.extend([a, b]);
                }
                for (gone, ending) in gone.iter_mut().zip(&endings) {
                    *gone = overlaps(ending);
                }
            }
            BarChange::Times(times) => {
                if marks.times.is_some_and(|now| now != times) {
                    // Twice is what a repeat plays unless told otherwise.
                    let stored = (times != 2).then_some(times);
                    for staff in staves() {
                        let bar = &staff.measures[b - 1];
                        if bar.repeat_times != stored {
                            commands.push(Command::SetRepeatTimes {
                                measure: bar.id,
                                times: stored,
                            });
                        }
                    }
                }
            }
        }
        // An ending left following one that goes would never be played.
        for next in 1..endings.len() {
            let start = endings[next].start;
            if gone[next - 1] && start == endings[next - 1].end + 1 && stays != Some(start) {
                gone[next] = true;
            }
        }
        let gone: Vec<&Ending> = endings
            .iter()
            .zip(gone)
            .filter_map(|(ending, gone)| gone.then_some(ending))
            .collect();
        // The repeat sign closing an ending that goes goes with it. Before `b`
        // the change writes the signs itself.
        for ending in &gone {
            let at = ending.end;
            // Not the sign of a later section, which an ending that is never
            // closed runs into.
            let later = staves().any(|staff| {
                staff.measures[ending.start + 1..=at]
                    .iter()
                    .any(|bar| bar.left_barline == Some(Barline::RepeatStart))
            });
            if at < b || later {
                continue;
            }
            for staff in staves() {
                let bar = &staff.measures[at];
                if bar.right_barline == Barline::RepeatEnd {
                    set_right(&mut commands, bar, plain(at));
                }
            }
        }
        commands.extend(self.write_endings(&gone, added));
        commands.extend(self.split_rests(&cuts));

        Ok(BarEdit {
            commands,
            select: Some(*range),
        })
    }

    /// What applies to the bars `range` covers, or `None` where the pages draw
    /// none of it or the staves differ in length.
    pub fn bar_marks(&self, range: &BarRange) -> Option<BarMarks> {
        let span = self.span(range)?;
        self.even_len()?;
        Some(self.marks_of(range, &span))
    }

    /// Read from the top staff shown, as the engraver reads endings and repeat
    /// counts. `range` must be drawn and `span` within every staff.
    fn marks_of(&self, range: &BarRange, span: &Range<usize>) -> BarMarks {
        let (part, staff) = self.rows(&BarRange {
            stack: true,
            ..*range
        })[0];
        let measures = &self.score.parts[part].staves[staff].measures;
        let (first, last) = (&measures[span.start], &measures[span.end - 1]);
        let closes = last.right_barline == Barline::RepeatEnd;
        // A sign inside means another section repeats, not these bars as one.
        let split = measures[span.clone()].windows(2).any(|pair| {
            pair[0].right_barline == Barline::RepeatEnd
                || pair[1].left_barline == Some(Barline::RepeatStart)
        });
        // The numbers of the one bracket that runs over exactly these bars.
        let bracket = first.ending_start.as_ref().filter(|_| {
            let bars = &measures[span.clone()];
            last.ending_stop.is_some()
                && bars[..bars.len() - 1]
                    .iter()
                    .all(|bar| bar.ending_stop.is_none())
                && bars[1..].iter().all(|bar| bar.ending_start.is_none())
        });
        BarMarks {
            barline: last.right_barline,
            repeat: closes
                && !split
                && (span.start == 0 || first.left_barline == Some(Barline::RepeatStart)),
            first_ending: bracket.is_some_and(|numbers| numbers.contains(&1)),
            second_ending: bracket
                .is_some_and(|numbers| !numbers.is_empty() && !numbers.contains(&1)),
            times: closes.then(|| last.repeat_times.unwrap_or(2)),
        }
    }

    /// The endings of the score in order, `len` being its measures.
    fn endings(&self, len: usize) -> Vec<Ending<'_>> {
        let staves = || self.score.parts.iter().flat_map(|part| &part.staves);
        let starts: Vec<(usize, &[u8])> = (0..len)
            .filter_map(|at| {
                let numbers =
                    staves().find_map(|staff| staff.measures[at].ending_start.as_deref())?;
                Some((at, numbers))
            })
            .collect();
        starts
            .iter()
            .enumerate()
            .map(|(nth, &(start, numbers))| {
                let limit = starts.get(nth + 1).map_or(len, |next| next.0) - 1;
                let stops =
                    |at: usize| staves().any(|staff| staff.measures[at].ending_stop.is_some());
                Ending {
                    start,
                    end: (start..=limit)
                        .find(|&at| stops(at) || self.closes_repeat(at))
                        .unwrap_or(limit),
                    stop: (start..=limit).find(|&at| stops(at)),
                    numbers,
                }
            })
            .collect()
    }

    /// Whether a repeat closes on the measure at `at` on any staff.
    fn closes_repeat(&self, at: usize) -> bool {
        self.score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .any(|staff| staff.measures[at].right_barline == Barline::RepeatEnd)
    }

    /// Takes the marks of the `gone` endings off every staff and writes the
    /// `added` one: its bars, numbers and how it stops.
    fn write_endings(
        &self,
        gone: &[&Ending],
        added: Option<(Range<usize>, Vec<u8>, EndingStop)>,
    ) -> Vec<Command> {
        let mut commands = Vec::new();
        for staff in self.score.parts.iter().flat_map(|part| &part.staves) {
            for (at, bar) in staff.measures.iter().enumerate() {
                let mut start = bar.ending_start.clone();
                let mut stop = bar.ending_stop;
                if gone.iter().any(|ending| ending.start == at) {
                    start = None;
                }
                if gone.iter().any(|ending| ending.stop == Some(at)) {
                    stop = None;
                }
                if let Some((span, numbers, kind)) = &added
                    && span.contains(&at)
                {
                    start = (at == span.start).then(|| numbers.clone());
                    stop = (at + 1 == span.end).then_some(*kind);
                }
                // One command for both, since it writes the two together.
                if start != bar.ending_start || stop != bar.ending_stop {
                    commands.push(Command::SetEnding {
                        measure: bar.id,
                        start,
                        stop,
                    });
                }
            }
        }
        commands
    }

    /// Splits in two each declared rest that runs over one of the measure
    /// indices `at`, given in ascending order.
    fn split_rests(&self, at: &[usize]) -> Vec<Command> {
        let mut commands = Vec::new();
        for staff in self.score.parts.iter().flat_map(|part| &part.staves) {
            for (start, bar) in staff.measures.iter().enumerate() {
                let Some(count) = bar.multiple_rest else {
                    continue;
                };
                let end = start + count as usize;
                let mut edges = vec![start];
                edges.extend(
                    at.iter()
                        .copied()
                        .filter(|&cut| start < cut && cut < end && cut < staff.measures.len()),
                );
                if edges.len() == 1 {
                    continue;
                }
                edges.push(end);
                // A piece of one bar keeps its count, since an empty measure is
                // silence only under one.
                commands.extend(edges.windows(2).map(|piece| Command::SetMultipleRest {
                    measure: staff.measures[piece[0]].id,
                    count: Some((piece[1] - piece[0]) as u32),
                }));
            }
        }
        commands
    }
}

/// Writes the barline at the right of `bar`. A count of times says nothing once
/// the repeat it belongs to has gone, so it goes too.
fn set_right(commands: &mut Vec<Command>, bar: &Measure, barline: Barline) {
    commands.push(Command::SetRightBarline {
        measure: bar.id,
        barline,
    });
    if bar.right_barline == Barline::RepeatEnd && bar.repeat_times.is_some() {
        commands.push(Command::SetRepeatTimes {
            measure: bar.id,
            times: None,
        });
    }
}
