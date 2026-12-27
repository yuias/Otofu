use super::score::onsets;
use super::tokens::{Flat, is_word};
use crate::build::{self};
use crate::form::Mark;
use crate::show;
use otofu_model::score::host_rank;
use otofu_model::{Beats, Direction, DirectionKind, Measure, Placement, TimeSignature};

fn word_of(directions: &[Direction], index: usize) -> Option<Mark> {
    show::voice_mark(directions, index).and_then(Result::ok)
}

pub(super) fn distance(a: Beats, b: Beats) -> Beats {
    if a > b { a - b } else { b - a }
}

/// Where a direction is: the voice, the event and the place in its list.
pub(super) type Held = (usize, usize, usize);

/// Each direction of a bar with the moment it stands at.
fn directions_of<'a>(
    measure: &'a Measure,
    time: &TimeSignature,
) -> Vec<(Held, Beats, &'a [Direction])> {
    let mut held = Vec::new();
    for (voice, line) in measure.voices.iter().enumerate() {
        for ((event, at), onset) in line
            .events
            .iter()
            .enumerate()
            .zip(onsets(&line.events, time))
        {
            let directions = at.directions();
            for (index, direction) in directions.iter().enumerate() {
                held.push(((voice, event, index), onset + direction.offset, directions));
            }
        }
    }
    held
}

/// Where the direction nearest to `moment` of those `wanted` is.
pub(super) fn find_direction(
    measure: &Measure,
    time: &TimeSignature,
    moment: Beats,
    wanted: impl Fn(&DirectionKind) -> bool,
) -> Option<Held> {
    directions_of(measure, time)
        .into_iter()
        .filter(|(held, _, directions)| wanted(&directions[held.2].kind))
        .min_by_key(|&(held, at, _)| (distance(at, moment), held))
        .map(|found| found.0)
}

/// Takes the direction nearest to `moment` out of those `wanted`.
pub(super) fn take_direction(
    measure: &mut Measure,
    time: &TimeSignature,
    moment: Beats,
    wanted: impl Fn(&DirectionKind) -> bool,
) -> Option<Direction> {
    let (voice, event, index) = find_direction(measure, time, moment, wanted)?;
    Some(
        measure.voices[voice].events[event]
            .directions_mut()
            .remove(index),
    )
}

/// Takes out the direction that `show` writes as `mark` on the note of the
/// voice `number` at `onset`, of those the voice holds itself where `own`.
pub(super) fn take_word(
    measure: &mut Measure,
    time: &TimeSignature,
    number: u8,
    onset: Beats,
    mark: &Mark,
    own: bool,
) -> Option<Direction> {
    // Where each event starts, by voice.
    let events: Vec<(Beats, u8)> = measure
        .voices
        .iter()
        .flat_map(|voice| {
            onsets(&voice.events, time)
                .into_iter()
                .map(|onset| (onset, voice.number))
        })
        .collect();
    let found = directions_of(measure, time)
        .into_iter()
        .filter(|&((_, _, index), _, directions)| word_of(directions, index).as_ref() == Some(mark))
        .find(|&((voice, _, index), moment, directions)| {
            let holder = measure.voices[voice].number;
            if own && holder != number {
                return false;
            }
            if directions[index].offset == Beats::default() {
                return holder == number && moment == onset;
            }
            // As `show` places words drawn away from their note.
            events
                .iter()
                .min_by_key(|&&(at, voice)| (distance(at, moment), at, voice != holder, voice))
                .is_some_and(|&(at, voice)| {
                    (at, voice) == (onset, number) && distance(at, moment) <= Beats::new(1, 16)
                })
        });
    let (voice, event, index) = found?.0;
    Some(
        measure.voices[voice].events[event]
            .directions_mut()
            .remove(index),
    )
}

/// An event a mark may hang on: its rank, voice, place and onset.
type Host = ((u8, Beats, u8), usize, usize, Beats);

/// Hangs a direction at `moment` on the event of those `among` that ranks
/// first, keeping what stands for the score ahead of the rest.
pub(super) fn hang(
    measure: &mut Measure,
    time: &TimeSignature,
    number: Option<u8>,
    moment: Beats,
    direction: Direction,
    ahead: usize,
) {
    let mut hosts: Vec<Host> = Vec::new();
    for (voice, line) in measure.voices.iter().enumerate() {
        for (event, onset) in onsets(&line.events, time).into_iter().enumerate() {
            let end = onset + line.events[event].whole_notes(time);
            let rank = host_rank(onset, end, line.number, moment);
            hosts.push((rank, voice, event, onset));
        }
    }
    let own = |host: &&Host| number.is_some_and(|number| measure.voices[host.1].number == number);
    let host = hosts
        .iter()
        .filter(own)
        .min_by_key(|host| host.0)
        .or_else(|| hosts.iter().min_by_key(|host| host.0))
        .copied();
    if let Some((_, voice, event, onset)) = host {
        let list = measure.voices[voice].events[event].directions_mut();
        let at = ahead.min(list.len());
        list.insert(
            at,
            Direction {
                offset: moment - onset,
                ..direction
            },
        );
    }
}

/// The words and dynamics of a line, each with the note it is on.
pub(super) fn words_of(flats: &[Flat], onsets: &[Beats]) -> Vec<(Beats, Mark)> {
    flats
        .iter()
        .zip(onsets)
        .flat_map(|(flat, &onset)| {
            flat.marks
                .iter()
                .filter(|mark| is_word(mark))
                .map(move |mark| (onset, mark.clone()))
        })
        .collect()
}

/// The direction a mark of words makes, as on a new note.
pub(super) fn word_direction(mark: &Mark, sung: bool) -> Option<Direction> {
    let words = |text: &str, italic| {
        build::direction(DirectionKind::Words {
            text: text.to_string(),
            italic,
            bold: false,
            size: None,
        })
    };
    Some(match mark {
        Mark::Dynamic(name) => build::direction(DirectionKind::Dynamic(name.clone())),
        Mark::Text(text) => Direction {
            placement: (!sung).then_some(Placement::Below),
            ..words(text, true)
        },
        Mark::Tech(text) => words(text, false),
        _ => return None,
    })
}
