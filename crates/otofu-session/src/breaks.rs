//! Where the systems start: the changes of selected bars that move bars between
//! systems or hold them on one, the signs an editor shows for them, and the
//! range of every bar, to lay a score out anew.
//!
//! What a change writes is planned as what each bar is to hold, so that a bar
//! two rules reach is written once. A change that sets a line closer than the
//! engraver would by itself is tried on a copy of the score first.

use super::bars::stronger;
use super::{BarAt, BarRange, BarRefusal, Session};
use otofu_drawlist::Point;
use otofu_engrave::layout::{MarkKind, MarkRole, SystemLayout};
use otofu_engrave::{EngraveOptions, Layout, kept_systems};
use otofu_model::{Break, Command};
use serde::Serialize;
use std::collections::BTreeMap;
use std::ops::Range;

/// What [`Session::breaks_on`] marks at the end of a system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BreakKind {
    /// The next system starts at a system break.
    System,
    /// The next system starts a page by a page break or a change of staff size.
    Page,
    /// The system's bars are held together.
    Kept,
}

/// A sign of a break, which is shown to an editor and never drawn into the
/// page.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct BreakSign {
    pub kind: BreakKind,
    /// The right end of the system's top staff line, in staff spaces.
    pub at: Point,
}

/// A change of breaks tried on a copy of the score, for [`Session::redraw`].
pub(super) struct Tried {
    pub(super) commands: Vec<Command>,
    /// What it was engraved with: taking the last page break off changes that.
    pub(super) engraved: EngraveOptions,
    pub(super) layout: Layout,
}

/// What a bar is to hold in the shown view's break field.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wanted {
    pub(super) kind: Option<Break>,
    /// The staff size in the score view, `None` to leave each staff's own.
    pub(super) size: Option<Option<u16>>,
}

/// By measure index; a measure not named is left as it is.
type Plan = BTreeMap<usize, Wanted>;

impl Session {
    /// Every bar on every staff of the shown view, or `None` where there is
    /// none.
    pub fn all_bars(&self) -> Option<BarRange> {
        let any = BarAt {
            part: 0,
            staff: 0,
            measure: 0,
        };
        let rows = self.rows(&BarRange {
            from: any,
            to: any,
            stack: true,
        });
        let len = rows
            .iter()
            .map(|&(part, staff)| self.score.parts[part].staves[staff].measures.len())
            .max()
            .filter(|&len| len > 0)?;
        let at = |(part, staff): (usize, usize), measure| BarAt {
            part,
            staff,
            measure,
        };
        Some(BarRange {
            from: at(*rows.first()?, 0),
            to: at(*rows.last()?, len - 1),
            stack: true,
        })
    }

    /// The signs of the systems of `page`: where one ends at a written break of
    /// the shown view, and where its bars are held together.
    pub fn breaks_on(&self, page: usize) -> Vec<BreakSign> {
        let systems: Vec<(usize, &SystemLayout)> = self
            .layout
            .pages
            .iter()
            .enumerate()
            .flat_map(|(page, held)| held.systems.iter().map(move |system| (page, system)))
            .collect();
        let bars: Vec<Vec<usize>> = systems
            .iter()
            .map(|&(_, system)| bars_of(system).collect())
            .collect();
        let kept = kept_systems(&self.score, &self.engraved, &bars);
        let mut signs = Vec::new();
        for (nth, &(on, system)) in systems.iter().enumerate() {
            let Some(top) = system.staves.first().filter(|_| on == page) else {
                continue;
            };
            // The lines run past the last barline where a key or metre is
            // announced.
            let right = top
                .marks
                .iter()
                .find_map(|mark| match &mark.kind {
                    MarkKind::Line(line) if line.role == MarkRole::StaffLine => Some(line.to.x),
                    _ => None,
                })
                .unwrap_or(system.right);
            let mut sign = |kind| {
                signs.push(BreakSign {
                    kind,
                    at: Point::new(right, top.top),
                });
            };
            let next = bars.get(nth + 1).and_then(|next| next.first().copied());
            match next.and_then(|next| self.break_at(next)) {
                Some(Break::System) => sign(BreakKind::System),
                Some(Break::Page) => sign(BreakKind::Page),
                Some(Break::Never) | None => {}
            }
            if kept[nth] {
                sign(BreakKind::Kept);
            }
        }
        signs
    }

    /// The first measure of every system drawn: none in a session opened
    /// undrawn.
    pub(super) fn system_starts(&self) -> Vec<usize> {
        starts_of(&self.layout)
    }

    /// The first measure of every bar drawn that starts in `span`, a gathered
    /// rest being one bar.
    fn bar_firsts(&self, span: Range<usize>) -> Vec<usize> {
        // An undrawn session gathers no rests.
        if !self.drawn {
            return span.collect();
        }
        self.layout
            .pages
            .iter()
            .flat_map(|page| &page.systems)
            .flat_map(bars_of)
            .filter(|index| span.contains(index))
            .collect()
    }

    /// Whether the marks, as the engraver reads them, make the bars of `span` a
    /// system of their own.
    pub(super) fn stands_apart(&self, span: &Range<usize>) -> bool {
        let len = self.score.measure_count();
        let ends = |at: usize| at == 0 || at == len || self.break_at(at).is_some();
        ends(span.start)
            && ends(span.end)
            && self
                .bar_firsts(span.start + 1..span.end)
                .into_iter()
                .all(|at| {
                    self.break_at(at).is_none()
                        && self.break_staves().any(|staff| {
                            let bar = &staff.measures[at];
                            self.break_field(bar) == Some(Break::Never)
                        })
                })
    }

    /// Whether the bars of `span` are held together, as `stands_apart` alone
    /// does not say of a single bar.
    fn is_held(&self, span: Range<usize>) -> bool {
        self.bar_firsts(span.clone()).len() > 1 && self.stands_apart(&span)
    }

    /// Takes off what holds the bars of `span` apart: their `Never`s, and the
    /// system breaks before and after them. A break stays where the bars beyond
    /// it are held together, which they would no longer be without it, and so
    /// does a page break, which `group` leaves alone too.
    pub(super) fn release(&self, span: &Range<usize>) -> Vec<Command> {
        let none = Wanted {
            kind: None,
            size: None,
        };
        let mut plan: Plan = (span.start + 1..span.end).map(|at| (at, none)).collect();
        let len = self.score.measure_count();
        let breaks = |at: &usize| self.break_at(*at).is_some();
        let before = (1..span.start).rev().find(breaks).unwrap_or(0);
        let after = (span.end + 1..len).find(breaks).unwrap_or(len);
        for (at, beyond) in [
            (span.start, before..span.start),
            (span.end, span.end..after),
        ] {
            if self.break_at(at) == Some(Break::System) && !self.is_held(beyond) {
                plan.insert(at, none);
            }
        }
        self.write_layouts(&plan)
    }

    /// Moves the bars from the start of the system of `span`'s last bar to that
    /// bar onto the system before. Nothing in the first system.
    pub(super) fn move_back(&self, span: &Range<usize>) -> Result<Vec<Command>, BarRefusal> {
        let starts = self.system_starts();
        let Some(nth) = starts
            .iter()
            .rposition(|&at| at < span.end)
            .filter(|&nth| nth > 0)
        else {
            return Ok(Vec::new());
        };
        let (before, first) = (starts[nth - 1], starts[nth]);
        let mut plan = Plan::new();
        self.start(&mut plan, before);
        hold(&mut plan, before + 1..span.end);
        if span.end < self.score.measure_count() {
            self.carry(&mut plan, first, span.end);
        }
        let commands = self.write_layouts(&plan);
        self.trial(&commands, std::slice::from_ref(&(before..span.end)))?;
        Ok(commands)
    }

    /// Moves the bars from `span`'s first bar to the end of its system onto the
    /// system after. Nothing in the last system, or where that bar starts its
    /// system.
    pub(super) fn move_on(&self, span: &Range<usize>) -> Vec<Command> {
        let starts = self.system_starts();
        let a = span.start;
        let Some(nth) = starts.iter().rposition(|&at| at <= a) else {
            return Vec::new();
        };
        let Some(&next) = starts.get(nth + 1).filter(|_| starts[nth] != a) else {
            return Vec::new();
        };
        let len = self.score.measure_count();
        let end = starts.get(nth + 2).copied().unwrap_or(len);
        let mut plan = Plan::new();
        self.carry(&mut plan, next, a);
        self.unbreak(&mut plan, next);
        // With nothing written after it the music flows on. Otherwise the
        // joined system is held together, unless that cannot fit: then it is
        // left to divide.
        if end == len || self.break_at(end).is_some() {
            let mut held = plan.clone();
            hold(&mut held, a + 1..end);
            let commands = self.write_layouts(&held);
            if self
                .trial(&commands, std::slice::from_ref(&(a..end)))
                .is_ok()
            {
                return commands;
            }
        }
        // What held the next system together goes too: left behind, a break put
        // in later could make a kept system of it again.
        let never = |at: usize| {
            self.break_staves()
                .any(|staff| self.break_field(&staff.measures[at]) == Some(Break::Never))
        };
        for at in (a + 1..end).filter(|&at| never(at)) {
            let none = Wanted {
                kind: None,
                size: None,
            };
            plan.entry(at).or_insert(none);
        }
        self.write_layouts(&plan)
    }

    /// Makes each of `groups`, which follow one another, a system of its own.
    pub(super) fn group(&self, groups: &[Range<usize>]) -> Result<Vec<Command>, BarRefusal> {
        let mut plan = Plan::new();
        for group in groups {
            self.start(&mut plan, group.start);
            hold(&mut plan, group.start + 1..group.end);
        }
        if let Some(last) = groups.last() {
            self.start(&mut plan, last.end);
        }
        let commands = self.write_layouts(&plan);
        self.trial(&commands, groups)?;
        Ok(commands)
    }

    /// Sets `count` bars to a system from `span`'s first bar. One bar, or one
    /// gathered rest, stands for every bar from it on.
    pub(super) fn per_system(
        &self,
        span: &Range<usize>,
        count: u8,
    ) -> Result<Vec<Command>, BarRefusal> {
        if count == 0 {
            return Ok(Vec::new());
        }
        let end = if self.bar_firsts(span.clone()).len() == 1 {
            self.score.measure_count()
        } else {
            span.end
        };
        let firsts: Vec<usize> = self
            .bar_firsts(span.start..end)
            .into_iter()
            .step_by(usize::from(count))
            .collect();
        let ends = firsts.iter().skip(1).copied().chain([end]);
        let groups: Vec<Range<usize>> = firsts.iter().zip(ends).map(|(&a, b)| a..b).collect();
        self.group(&groups)
    }

    /// Starts a system at the measure `at`. A break already there stays as it
    /// is, a page's with its staff size.
    fn start(&self, plan: &mut Plan, at: usize) {
        if at > 0 && at < self.score.measure_count() && self.break_at(at).is_none() {
            let system = Wanted {
                kind: Some(Break::System),
                size: None,
            };
            plan.insert(at, system);
        }
    }

    /// Takes the break of the measure `at` off, with its staff size. The first
    /// bar holds none; its size is the opening page's.
    fn unbreak(&self, plan: &mut Plan, at: usize) {
        if at > 0 && at < self.score.measure_count() && self.break_at(at).is_some() {
            let none = Wanted {
                kind: None,
                size: Some(None),
            };
            plan.insert(at, none);
        }
    }

    /// Starts a system at `to` with the break of `from` and, unless it has one
    /// of its own, its staff size. What `from` holds then is the caller's to
    /// plan.
    fn carry(&self, plan: &mut Plan, from: usize, to: usize) {
        let held = self.break_at(to);
        let kind = stronger(self.break_at(from), held).or(Some(Break::System));
        let size = self.size_at(from).filter(|_| self.size_at(to).is_none());
        if kind != held || size.is_some() {
            let size = size.map(Some);
            plan.insert(to, Wanted { kind, size });
        }
    }

    /// Engraves a copy of the score with `commands` applied, and refuses where
    /// one of `groups` does not come out as a system of exactly its bars. Keeps
    /// the pages for applying `commands`, which would come out the same.
    fn trial(&self, commands: &[Command], groups: &[Range<usize>]) -> Result<(), BarRefusal> {
        if !self.drawn {
            return Ok(());
        }
        // With nothing to write, what is drawn tells: bars held together long
        // ago may no longer fit.
        let starts = if commands.is_empty() {
            self.system_starts()
        } else {
            let mut score = self.score.clone();
            score
                .apply_all(commands.to_vec())
                .expect("breaks go on the score's own bars");
            let layout = self.engrave(&score);
            let starts = starts_of(&layout);
            self.tried.set(Some(Tried {
                commands: commands.to_vec(),
                engraved: self.engraved.clone(),
                layout,
            }));
            starts
        };
        let len = self.score.measure_count();
        let whole = |group: &Range<usize>| {
            let nth = starts.iter().position(|&at| at == group.start);
            nth.is_some_and(|nth| starts.get(nth + 1).copied().unwrap_or(len) == group.end)
        };
        match groups.iter().find(|group| !whole(group)) {
            None => Ok(()),
            Some(group) => Err(BarRefusal::NoRoom {
                number: self
                    .break_staves()
                    .next()
                    .map_or(0, |staff| staff.measures[group.start].number),
            }),
        }
    }
}

/// Keeps the bars of `inside` on the system of the bar before them, taking
/// their breaks off.
fn hold(plan: &mut Plan, inside: Range<usize>) {
    for at in inside {
        let never = Wanted {
            kind: Some(Break::Never),
            size: Some(None),
        };
        plan.insert(at, never);
    }
}

/// The first measure of each bar `system` draws, which every staff that has
/// any draws alike.
fn bars_of(system: &SystemLayout) -> impl Iterator<Item = usize> {
    let drawn = system
        .staves
        .iter()
        .find(|staff| !staff.measures.is_empty());
    drawn
        .into_iter()
        .flat_map(|staff| &staff.measures)
        .map(|measure| measure.index)
}

fn starts_of(layout: &Layout) -> Vec<usize> {
    layout
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .filter_map(|system| bars_of(system).next())
        .collect()
}
