//! Placing a file's time and key signature meta events at the measures they
//! change, and defaulting where the file states none.

use otofu_model::{Beats, Key, TimeSignature};
use otofu_quantise::MetreMap;

use crate::TimeChoice;
use crate::parse::Parsed;

/// The file's metre before any staff is quantised against it: the file's own
/// time signature changes, or a constant one the Time Signature: Set choice
/// picked. Shared by [`crate::build::build`] and [`crate::inferred_keys`] so
/// both lay measures out the same way.
pub(crate) fn base_metre(time: &TimeChoice, parsed: &Parsed) -> MetreMap {
    match time {
        TimeChoice::Set(time) => MetreMap::constant(time.clone()),
        TimeChoice::UseTheFiles => place_time_signatures(&parsed.time_signatures),
    }
}

/// Lays a sorted list of time signature changes onto the measures they
/// belong to.
///
/// A change exactly on a barline takes effect there; one that falls in the
/// middle of a measure has no barline yet to start at, so it moves to the
/// next one, and the measure it interrupts keeps the metre it was already
/// notated under. A file that states none opens in 4/4.
pub(crate) fn place_time_signatures(raw: &[(Beats, TimeSignature)]) -> MetreMap {
    let default = TimeSignature::new(4, 4);
    let mut changes = vec![(0usize, default.clone())];
    let mut index = 0usize;
    let mut start = Beats::from_integer(0);
    let mut current = default;
    for (at, time) in raw {
        while start < *at {
            start += current.measure_length();
            index += 1;
        }
        match changes.last_mut() {
            Some((last_index, last_time)) if *last_index == index => *last_time = time.clone(),
            _ => changes.push((index, time.clone())),
        }
        current = time.clone();
    }
    MetreMap::new(changes)
}

/// Lays a sorted list of key signature changes onto the measures `metre`
/// already lays out, by the same next-barline rule [`place_time_signatures`]
/// follows. A file that states none opens in C major.
pub(crate) fn place_key_signatures(raw: &[(Beats, Key)], metre: &MetreMap) -> Vec<(usize, Key)> {
    let mut changes = vec![(0usize, Key::C_MAJOR)];
    let mut index = 0usize;
    let mut start = Beats::from_integer(0);
    for (at, key) in raw {
        while start < *at {
            start += metre.at(index).measure_length();
            index += 1;
        }
        match changes.last_mut() {
            Some((last_index, last_key)) if *last_index == index => *last_key = key.clone(),
            _ => changes.push((index, key.clone())),
        }
    }
    changes
}

/// The key in force at a measure, under a list [`place_key_signatures`] built
/// — or the `Set` choice's single constant entry.
pub(crate) fn key_at(changes: &[(usize, Key)], measure: usize) -> Key {
    changes
        .iter()
        .rev()
        .find(|(index, _)| *index <= measure)
        .map_or(Key::C_MAJOR, |(_, key)| key.clone())
}
