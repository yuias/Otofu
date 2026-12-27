//! Repeat signs, barlines and endings, which every staff has alike.
//!
//! An item says how one bar is to be, where the editors' commands toggle what a
//! run of bars has, so these write the measures themselves.

use otofu_model::{Barline, Command, EndingStop, Measure};

use super::session::Work;
use crate::form::Repeat;

/// The measure at `bar` of every staff that has it.
fn measures<'a>(work: &'a Work, bar: usize) -> impl Iterator<Item = &'a Measure> {
    work.score()
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .filter_map(move |staff| staff.measures.get(bar))
}

fn top<'a>(work: &'a Work) -> &'a [Measure] {
    let staff = work
        .score()
        .parts
        .first()
        .and_then(|part| part.staves.first());
    staff.map_or(&[], |staff| &staff.measures)
}

/// Writes the barline at the right of `measure`. A count of times says nothing
/// once the repeat it belongs to has gone, so it goes too.
fn set_right(commands: &mut Vec<Command>, measure: &Measure, barline: Barline) {
    commands.push(Command::SetRightBarline {
        measure: measure.id,
        barline,
    });
    if barline != Barline::RepeatEnd && measure.repeat_times.is_some() {
        commands.push(Command::SetRepeatTimes {
            measure: measure.id,
            times: None,
        });
    }
}

/// Applies `commands`, ending a gathered rest where a sign now stands at one of
/// the bars of `cuts`.
fn apply(work: &mut Work, mut commands: Vec<Command>, cuts: &[usize]) -> Result<(), String> {
    commands.extend(work.session().split_rests(cuts));
    work.apply(commands)
        .map_err(|findings| findings[0].message.clone())
}

pub(super) fn repeat(work: &mut Work, bar: usize, repeat: Option<Repeat>) -> Result<(), String> {
    let opens = matches!(repeat, Some(Repeat::Start | Repeat::Both));
    let closes = matches!(repeat, Some(Repeat::End | Repeat::Both));
    let last = bar + 1 == work.score().measure_count();
    let mut commands = Vec::new();
    for measure in measures(work, bar) {
        if opens != (measure.left_barline == Some(Barline::RepeatStart)) {
            commands.push(Command::SetLeftBarline {
                measure: measure.id,
                barline: opens.then_some(Barline::RepeatStart),
            });
        }
        if closes == (measure.right_barline == Barline::RepeatEnd) {
            continue;
        }
        let barline = match (closes, last) {
            (true, _) => Barline::RepeatEnd,
            (false, true) => Barline::Final,
            (false, false) => Barline::Regular,
        };
        set_right(&mut commands, measure, barline);
        // A bracket that ends here turns down where the music goes back.
        if measure.ending_stop.is_some() {
            commands.push(Command::SetEnding {
                measure: measure.id,
                start: measure.ending_start.clone(),
                stop: Some(match closes {
                    true => EndingStop::Hooked,
                    false => EndingStop::Open,
                }),
            });
        }
    }
    let cuts: Vec<usize> = [opens.then_some(bar), closes.then_some(bar + 1)]
        .into_iter()
        .flatten()
        .collect();
    apply(work, commands, &cuts)
}

pub(super) fn times(work: &mut Work, bar: usize, times: Option<u8>) -> Result<(), String> {
    let closes = top(work)
        .get(bar)
        .is_some_and(|measure| measure.right_barline == Barline::RepeatEnd);
    if !closes {
        return Err(
            "times= belongs to the bar that ends a repeat: write repeat=end with it".into(),
        );
    }
    let stored = times.filter(|&times| times != 2);
    let commands = measures(work, bar)
        .filter(|measure| measure.repeat_times != stored)
        .map(|measure| Command::SetRepeatTimes {
            measure: measure.id,
            times: stored,
        })
        .collect();
    apply(work, commands, &[])
}

pub(super) fn barline(work: &mut Work, bar: usize, barline: Barline) -> Result<(), String> {
    if top(work)
        .get(bar)
        .is_some_and(|measure| measure.right_barline == Barline::RepeatEnd)
    {
        return Err(
            "this bar ends a repeat, and its barline is that of the repeat: write repeat=none \
             with line="
                .into(),
        );
    }
    let mut commands = Vec::new();
    for measure in measures(work, bar) {
        if measure.right_barline != barline {
            set_right(&mut commands, measure, barline);
        }
    }
    let cuts = [bar + 1];
    let cuts = &cuts[..usize::from(barline != Barline::Regular)];
    apply(work, commands, cuts)
}

/// Puts the bar at `bar` under a bracket of `numbers`, or under none. Bars that
/// follow each other with the same numbers are under one.
pub(super) fn ending(work: &mut Work, bar: usize, numbers: Option<&[u8]>) -> Result<(), String> {
    let top = top(work);
    // The numbers each bar stands under, as `show` reads them.
    let mut open: Option<&[u8]> = None;
    let mut old: Vec<Option<&[u8]>> = Vec::with_capacity(top.len());
    for (at, measure) in top.iter().enumerate() {
        if let Some(start) = &measure.ending_start {
            open = Some(start.as_slice()).filter(|numbers| !numbers.is_empty());
        }
        old.push(open);
        // A bracket nothing closes covers the bar it opens on.
        let closed = top[at..]
            .iter()
            .enumerate()
            .find_map(|(after, measure)| match () {
                () if measure.ending_stop.is_some() => Some(true),
                () if after > 0 && measure.ending_start.is_some() => Some(false),
                () => None,
            });
        if measure.ending_stop.is_some() || closed != Some(true) {
            open = None;
        }
    }
    if bar >= old.len() {
        return Err("the top staff has no such bar".into());
    }
    let mut new = old.clone();
    new[bar] = numbers;
    // The brackets that touch the bar, which are written anew.
    let held = |at: usize| old[at].is_some() || new[at].is_some();
    let mut first = bar;
    while first > 0 && held(first - 1) {
        first -= 1;
    }
    let mut last = bar;
    while last + 1 < old.len() && held(last + 1) {
        last += 1;
    }
    // Two brackets of the same numbers that stood side by side stay two.
    let parted = |one: usize, next: usize| {
        one != bar
            && next != bar
            && top[one].ending_stop.is_some()
            && top[next].ending_start.is_some()
    };

    let mut commands = Vec::new();
    for at in first..=last {
        let measure = &top[at];
        let (start, stop) = match new[at] {
            None => (None, None),
            Some(numbers) => {
                let opens = at == 0 || new[at - 1] != Some(numbers) || parted(at - 1, at);
                let closes =
                    at + 1 == new.len() || new[at + 1] != Some(numbers) || parted(at, at + 1);
                let stop = match measure.right_barline {
                    Barline::RepeatEnd => EndingStop::Hooked,
                    _ => measure.ending_stop.unwrap_or(EndingStop::Open),
                };
                (opens.then(|| numbers.to_vec()), closes.then_some(stop))
            }
        };
        if (&start, stop) == (&measure.ending_start, measure.ending_stop) {
            continue;
        }
        commands.extend(
            measures(work, at)
                .filter(|held| (&held.ending_start, held.ending_stop) != (&start, stop))
                .map(|held| Command::SetEnding {
                    measure: held.id,
                    start: start.clone(),
                    stop,
                }),
        );
    }
    apply(work, commands, &[first, last + 1])
}
