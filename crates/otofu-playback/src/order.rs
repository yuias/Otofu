use otofu_model::{Barline, Beats, Duration, Event, Score, TimeSignature, Voice};

use crate::{PPQ, Tick};

/// The measures in the order they are played, repeats written out.
///
/// A score is trusted no further than it can be walked: an ending that is never
/// closed, a repeat end without a start or a repeat count of zero all end in a
/// finite order.
pub fn played_order(score: &Score) -> Vec<usize> {
    let marks = marks(score);
    let count = marks.len();

    // An ending runs to the first of its stop, a repeat end, or the measure
    // before the next ending.
    let starts: Vec<usize> = (0..count)
        .filter(|&measure| marks[measure].ending.is_some())
        .collect();
    let mut endings: Vec<Ending> = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    let mut ending_of = vec![None; count];
    for (k, &start) in starts.iter().enumerate() {
        let limit = starts.get(k + 1).map_or(count, |next| *next) - 1;
        let end = (start..=limit)
            .find(|&measure| marks[measure].stop || marks[measure].end)
            .unwrap_or(limit);
        let numbers = marks[start].ending.clone().unwrap_or_default();
        // Endings that follow each other directly share the repeat they close.
        let follows = endings
            .last()
            .is_some_and(|last: &Ending| last.end + 1 == start);
        if !follows {
            groups.push(Group { end, highest: 0 });
        }
        let group = groups.len() - 1;
        groups[group].end = end;
        groups[group].highest = groups[group]
            .highest
            .max(numbers.iter().copied().max().unwrap_or(0));
        ending_of[start..=end].fill(Some(endings.len()));
        endings.push(Ending {
            start,
            end,
            numbers,
            group,
        });
    }

    // Leaving `last` forwards starts a new section when it closes a repeat or
    // the last ending of a group. A repeat end inside a group, followed by the
    // next ending, does not.
    let closes = |last: usize| match ending_of[last] {
        Some(k) => last == groups[endings[k].group].end,
        None => marks[last].end,
    };

    let mut order = Vec::new();
    let mut at = 0;
    let mut section = 0;
    let mut pass: u32 = 1;
    let mut went_back = false;
    while at < count {
        // Going back to the section's start does not begin it again.
        if marks[at].start && !went_back {
            section = at;
            pass = 1;
        }
        went_back = false;

        let ending = ending_of[at]
            .map(|k| &endings[k])
            .filter(|ending| ending.start == at);
        if let Some(ending) = ending
            && !ending.numbers.is_empty()
            && !ending
                .numbers
                .iter()
                .any(|&number| u32::from(number) == pass)
        {
            if closes(ending.end) {
                section = ending.end + 1;
                pass = 1;
            }
            at = ending.end + 1;
            continue;
        }

        order.push(at);
        if marks[at].end {
            let highest = ending_of[at].map_or(0, |k| groups[endings[k].group].highest);
            let total = u32::from(marks[at].times.unwrap_or(2)).max(u32::from(highest));
            // `pass` only grows here, up to a number that fits a byte, and a
            // section only moves forwards, so the walk ends.
            if pass < total {
                at = section;
                pass += 1;
                went_back = true;
                continue;
            }
        }
        if closes(at) {
            section = at + 1;
            pass = 1;
        }
        at += 1;
    }
    order
}

/// The length of each measure in ticks, for every measure any staff has.
///
/// A bar lasts as long as its longest voice, leaving out a voice that is only a
/// whole-measure rest, as the engraver does; a bar with no other voice lasts as
/// the metre says. A pickup bar is therefore as short as it is written.
pub fn bar_lengths(score: &Score) -> Vec<Tick> {
    let count = score.measure_count();
    let mut longest: Vec<Option<Beats>> = vec![None; count];
    let mut metre = vec![Beats::default(); count];
    for staff in score.parts.iter().flat_map(|part| &part.staves) {
        let mut time = TimeSignature::new(4, 4);
        for (index, measure) in staff.measures.iter().enumerate() {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            metre[index] = metre[index].max(time.measure_length());
            for voice in measure.voices.iter().filter(|voice| !is_whole_rest(voice)) {
                let length = voice.length(&time);
                longest[index] = longest[index].max(Some(length));
            }
        }
    }
    longest
        .into_iter()
        .zip(metre)
        .map(|(longest, metre)| {
            ticks(
                longest
                    .filter(|length| *length > Beats::default())
                    .unwrap_or(metre),
            )
        })
        .collect()
}

/// A voice that is one rest lasting the measure says nothing about how long
/// the measure is.
fn is_whole_rest(voice: &Voice) -> bool {
    matches!(voice.events.as_slice(), [Event::Rest(rest)] if rest.duration == Duration::Measure)
}

/// Whole notes to ticks, rounded once.
pub(crate) fn ticks(length: Beats) -> Tick {
    let (numer, denom) = (i128::from(*length.numer()), i128::from(*length.denom()));
    if numer <= 0 {
        return 0;
    }
    let ticks = (2 * numer * 4 * i128::from(PPQ) + denom) / (2 * denom);
    Tick::try_from(ticks).unwrap_or(Tick::MAX)
}

/// What the staves of one measure say about repeats, any staff counting.
#[derive(Default)]
struct Marks {
    start: bool,
    end: bool,
    times: Option<u8>,
    ending: Option<Vec<u8>>,
    stop: bool,
}

fn marks(score: &Score) -> Vec<Marks> {
    let mut marks: Vec<Marks> = (0..score.measure_count())
        .map(|_| Marks::default())
        .collect();
    for staff in score.parts.iter().flat_map(|part| &part.staves) {
        for (mark, measure) in marks.iter_mut().zip(&staff.measures) {
            mark.start |= measure.left_barline == Some(Barline::RepeatStart);
            mark.end |= measure.right_barline == Barline::RepeatEnd;
            mark.stop |= measure.ending_stop.is_some();
            mark.times = mark.times.or(measure.repeat_times);
            if mark.ending.is_none() {
                mark.ending.clone_from(&measure.ending_start);
            }
        }
    }
    marks
}

struct Ending {
    start: usize,
    end: usize,
    numbers: Vec<u8>,
    group: usize,
}

/// Endings that follow each other directly.
struct Group {
    end: usize,
    highest: u8,
}
