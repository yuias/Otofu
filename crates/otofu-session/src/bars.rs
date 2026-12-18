//! Commands on whole bars chosen by a [`BarRange`]: what to apply and what to
//! select once it has been.
//!
//! A measure index means the same bar in every staff of the score, so these
//! reach every staff whichever ones the range names; the range's staves only
//! say what to select afterwards.

use super::{BarAt, BarRange, Mint, Session};
use otofu_model::{Barline, Command, Duration, Event, Id, Measure, Rest, Voice};
use serde::Serialize;
use std::ops::Range;

/// What a command on selected bars takes, and what to select once it is
/// applied.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BarEdit {
    pub commands: Vec<Command>,
    pub select: Option<BarRange>,
}

/// Why a command on bars did nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BarRefusal {
    /// Every bar of the score would go.
    EveryBar,
    /// The staves do not all have the same number of measures.
    Uneven,
    /// The text is not a copy of bars made by this build's format version.
    NotBars,
    /// A copied bar is not as long as the bar it would go in.
    Metre,
    /// The range is not drawn any more.
    Gone,
}

impl Session {
    /// Adds as many empty bars as `range` holds, before it or after it, on
    /// every staff of the score.
    pub fn insert_bars(&self, range: &BarRange, after: bool) -> Result<BarEdit, BarRefusal> {
        let span = self.span(range).ok_or(BarRefusal::Gone)?;
        let len = self.even_len().ok_or(BarRefusal::Uneven)?;
        let count = span.len();
        let at = if after { span.end } else { span.start };
        let mut mint = Mint(self.score.unminted());
        let mut commands = self.blank_bars(at, count, &mut mint);

        let staves = || self.score.parts.iter().flat_map(|part| &part.staves);

        // The numbers count on from the bars before, until the source starts
        // counting again: what follows that is numbered by its own run.
        let numbers: Vec<u32> = staves().next().map_or_else(Vec::new, |staff| {
            staff.measures.iter().map(|bar| bar.number).collect()
        });
        let restarts_here = at > 0 && at < len && numbers[at] < numbers[at - 1];
        if at < len && !restarts_here {
            let stop = (at + 1..len)
                .find(|&bar| numbers[bar] < numbers[bar - 1])
                .unwrap_or(len);
            commands.push(Command::ShiftMeasureNumbers {
                from: at + count,
                to: stop + count,
                by: count as i32,
            });
        }

        // A declared rest the new bars land inside has to cover them too.
        for staff in staves() {
            for (first, bar) in staff.measures.iter().enumerate() {
                if let Some(bars) = bar.multiple_rest
                    && first < at
                    && at < first + bars as usize
                {
                    commands.push(Command::SetMultipleRest {
                        measure: bar.id,
                        count: Some(bars + count as u32),
                    });
                }
            }
        }

        let last = at + count - 1;
        let (from, to) = if range.from.measure <= range.to.measure {
            (at, last)
        } else {
            (last, at)
        };
        Ok(BarEdit {
            commands,
            select: Some(BarRange {
                from: BarAt {
                    measure: from,
                    ..range.from
                },
                to: BarAt {
                    measure: to,
                    ..range.to
                },
                stack: range.stack,
            }),
        })
    }

    /// The measures `range` covers: from the first one drawn in it to the end
    /// of the last, a gathered rest counting as every bar it stands for.
    fn span(&self, range: &BarRange) -> Option<Range<usize>> {
        let covered = self.covered(range);
        let start = covered.iter().map(|bar| bar.span.start).min()?;
        let end = covered.iter().map(|bar| bar.span.end).max()?;
        Some(start..end)
    }

    /// How many measures every staff has, or `None` where they differ or there
    /// is no staff.
    fn even_len(&self) -> Option<usize> {
        let mut lengths = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .map(|staff| staff.measures.len());
        let first = lengths.next()?;
        lengths.all(|len| len == first).then_some(first)
    }

    /// `count` empty bars put in at `at` on every staff, which read as the bar
    /// before them: they state no clef, key or metre. Each holds one whole-bar
    /// rest in the lowest voice number its neighbour has.
    fn blank_bars(
        &self,
        at: usize,
        count: usize,
        mint: &mut Mint<impl Iterator<Item = Id>>,
    ) -> Vec<Command> {
        let mut commands = Vec::new();
        // These move something off the bar that was last or first, so they
        // follow the insertions.
        let mut moved = Vec::new();
        for step in 0..count {
            let measures = self
                .score
                .parts
                .iter()
                .map(|part| {
                    part.staves
                        .iter()
                        .map(|staff| {
                            let ending = at == staff.measures.len();
                            let beside = &staff.measures[at.saturating_sub(1)];
                            let counted = step as u32 + u32::from(at > 0);
                            let mut measure = Measure::new(beside.number.saturating_add(counted));
                            measure.id = mint.id();
                            let mut whole = Event::Rest(Rest::new(Duration::Measure));
                            mint.adopt(&mut whole);
                            let number = beside.voices.iter().map(|voice| voice.number).min();
                            measure.voices.push(Voice {
                                number: number.unwrap_or(1),
                                events: vec![whole],
                            });

                            if step == 0 && at == 0 {
                                // The old first bar is where a page starts at a
                                // new size, so the size goes to the new one.
                                measure.attributes = beside.attributes.clone();
                                measure.staff_size = beside.staff_size;
                                if beside.staff_size.is_some() {
                                    moved.push(Command::SetMeasureLayout {
                                        measure: beside.id,
                                        source_break: beside.source_break,
                                        staff_size: None,
                                    });
                                }
                            }
                            if step == 0 && ending {
                                // A clef closing the staff is not read once a bar
                                // follows it.
                                measure.attributes.clef = beside.closing_clef;
                            }
                            if step + 1 == count && ending && beside.right_barline == Barline::Final
                            {
                                measure.right_barline = Barline::Final;
                                moved.push(Command::SetRightBarline {
                                    measure: beside.id,
                                    barline: Barline::Regular,
                                });
                            }
                            measure
                        })
                        .collect()
                })
                .collect();
            commands.push(Command::InsertMeasure {
                at: at + step,
                measures,
            });
        }
        commands.extend(moved);
        commands
    }
}
