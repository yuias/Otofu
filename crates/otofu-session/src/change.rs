//! Changes of what stands on the bars a [`BarRange`] chooses: barlines and
//! repeat signs. Like the other commands on bars these reach every staff of
//! the score, and the range stays selected.

use super::{BarEdit, BarRange, BarRefusal, Session};
use otofu_model::{Barline, Command, Measure};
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
}

/// What the page menu ticks for selected bars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarMarks {
    pub barline: Barline,
    pub repeat: bool,
    /// `None` where the last bar closes no repeat.
    pub times: Option<u8>,
}

impl Session {
    /// Makes `change` to the bars `range` covers, on every staff of the score.
    /// No commands where the bars already are that way or cannot take it.
    pub fn change_bars(&self, range: &BarRange, change: BarChange) -> Result<BarEdit, BarRefusal> {
        let span = self.span(range).ok_or(BarRefusal::Gone)?;
        let len = self.even_len().ok_or(BarRefusal::Uneven)?;
        let marks = self.marks_of(range, &span);
        let (a, b) = (span.start, span.end);
        let staves = || self.score.parts.iter().flat_map(|part| &part.staves);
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
                if style != Barline::Regular && !commands.is_empty() {
                    cuts.push(b);
                }
            }
            BarChange::Barline(_) => {}
            BarChange::Repeat if marks.repeat => {
                let plain = if b == len {
                    Barline::Final
                } else {
                    Barline::Regular
                };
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
                        set_right(&mut commands, last, plain);
                    }
                }
            }
            BarChange::Repeat => {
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
        BarMarks {
            barline: last.right_barline,
            repeat: closes
                && !split
                && (span.start == 0 || first.left_barline == Some(Barline::RepeatStart)),
            times: closes.then(|| last.repeat_times.unwrap_or(2)),
        }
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
