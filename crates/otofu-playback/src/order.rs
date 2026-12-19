use otofu_model::{Barline, Beats, DirectionKind, Duration, Event, Score, TimeSignature, Voice};

use crate::{PPQ, Tick};

/// The measures in the order they are played, repeats and jumps written out.
///
/// A "D.C." or "D.S." acts at the end of the measure that holds its words, once.
/// After it the repeats are not taken, only the last ending of each group is
/// played, and a "Fine" ends the piece. "al Coda" leaves at "To Coda" for the
/// last coda.
///
/// A score is trusted no further than it can be walked: an ending that is never
/// closed, a repeat end without a start, a repeat count of zero or a jump to a
/// mark that is not there all end in a finite order.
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

    // The pass a section is played for the last time: its repeat end's count.
    let total = |end: usize| {
        let highest = ending_of[end].map_or(0, |k| groups[endings[k].group].highest);
        u32::from(marks[end].times.unwrap_or(2)).max(u32::from(highest))
    };
    // The repeat end that sends a measure back, if the section has one.
    let mut closing: Vec<Option<usize>> = vec![None; count];
    for measure in (0..count).rev() {
        closing[measure] = if marks[measure].end {
            Some(measure)
        } else if measure + 1 < count && !marks[measure + 1].start {
            closing[measure + 1]
        } else {
            None
        };
    }

    // "D.S." goes to the nearest segno before it.
    let mut segno_at = vec![None; count];
    let mut latest = None;
    for (measure, mark) in marks.iter().enumerate() {
        if mark.segno {
            latest = Some(measure);
        }
        segno_at[measure] = latest;
    }

    // Leaving for the coda needs one after the leaving point.
    let coda = marks.iter().rposition(|mark| mark.coda);

    let mut order = Vec::new();
    let mut at = 0;
    let mut section = 0;
    let mut pass: u32 = 1;
    let mut went_back = false;
    let mut jumped = false;
    // An "al Coda" jump was taken and its "To Coda" is not yet reached.
    let mut leaving = false;
    // Each mark acts once, which ends a walk that jumps back.
    let mut taken = vec![false; count];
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
            && if jumped {
                ending.end != groups[ending.group].end
            } else {
                !ending.numbers.is_empty()
                    && !ending
                        .numbers
                        .iter()
                        .any(|&number| u32::from(number) == pass)
            }
        {
            if closes(ending.end) {
                section = ending.end + 1;
                pass = 1;
            }
            at = ending.end + 1;
            continue;
        }

        order.push(at);
        if marks[at].end && !jumped {
            // `pass` only grows here, up to a number that fits a byte, and a
            // section only moves forwards, so the walk ends.
            if pass < total(at) {
                at = section;
                pass += 1;
                went_back = true;
                continue;
            }
        }
        if jumped {
            if marks[at].fine {
                break;
            }
            if leaving
                && marks[at].to_coda
                && let Some(coda) = coda.filter(|&coda| coda > at)
            {
                leaving = false;
                at = coda;
                continue;
            }
        }
        // In a repeated section the jump waits for the pass that does not go
        // back.
        if let Some(jump) = marks[at].jump
            && !taken[at]
            && (jumped || closing[at].is_none_or(|end| pass >= total(end)))
        {
            taken[at] = true;
            let target = if jump.da_capo { Some(0) } else { segno_at[at] };
            if let Some(target) = target {
                jumped = true;
                leaving = jump.al_coda;
                at = target;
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

/// What the staves of one measure say about repeats and jumps, any staff
/// counting.
#[derive(Default)]
struct Marks {
    start: bool,
    end: bool,
    times: Option<u8>,
    ending: Option<Vec<u8>>,
    stop: bool,
    jump: Option<Jump>,
    fine: bool,
    to_coda: bool,
    segno: bool,
    /// A coda sign or the word "Coda": where "al Coda" goes on.
    coda: bool,
    /// A coda sign only.
    sign: bool,
}

#[derive(Clone, Copy)]
struct Jump {
    /// "D.C." goes to the start, "D.S." to a segno.
    da_capo: bool,
    al_coda: bool,
}

/// What the words of a direction say about jumps.
enum Words {
    Jump(Jump),
    Fine,
    ToCoda,
    Segno,
    Coda,
}

/// Reads a text as a whole, in any case and with any dots, so that "D. C. al
/// Fine" jumps while "Finale", "accel. molto al fine" and "Capo 4th fret" do not.
/// A sign's character counts as its name.
fn words(text: &str) -> Option<Words> {
    let mut tokens: Vec<String> = Vec::new();
    let mut word = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            word.extend(ch.to_lowercase());
            continue;
        }
        if !word.is_empty() {
            tokens.push(std::mem::take(&mut word));
        }
        match ch {
            '\u{1D10B}' | '\u{E047}' => tokens.push("segno".to_owned()),
            '\u{1D10C}' | '\u{E048}' | '\u{2295}' => tokens.push("coda".to_owned()),
            _ => {}
        }
    }
    if !word.is_empty() {
        tokens.push(word);
    }
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();

    let (da_capo, rest) = match tokens.as_slice() {
        ["d", "c", rest @ ..] | ["dc", rest @ ..] | ["da", "capo", rest @ ..] => (true, rest),
        ["d", "s", rest @ ..] | ["ds", rest @ ..] | ["dal", "segno", rest @ ..] => (false, rest),
        ["fine"] => return Some(Words::Fine),
        ["to" | "al", "coda", ..] => return Some(Words::ToCoda),
        [first, ..] if tokens.iter().all(|token| token == first) => {
            return match *first {
                "segno" => Some(Words::Segno),
                "coda" => Some(Words::Coda),
                _ => None,
            };
        }
        _ => return None,
    };
    Some(Words::Jump(Jump {
        da_capo,
        al_coda: matches!(rest, ["al" | "to", "coda", ..]),
    }))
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
            // Words belong to the bar of the event that holds them, wherever
            // their offset puts them: one written after the last note is
            // attached to it.
            let directions = measure
                .voices
                .iter()
                .flat_map(|voice| &voice.events)
                .flat_map(Event::directions);
            for direction in directions {
                match &direction.kind {
                    DirectionKind::Segno => mark.segno = true,
                    DirectionKind::Coda => {
                        mark.coda = true;
                        mark.sign = true;
                    }
                    DirectionKind::Words { text, .. } => match words(text) {
                        Some(Words::Jump(jump)) => mark.jump = mark.jump.or(Some(jump)),
                        Some(Words::Fine) => mark.fine = true,
                        Some(Words::ToCoda) => mark.to_coda = true,
                        Some(Words::Segno) => mark.segno = true,
                        Some(Words::Coda) => mark.coda = true,
                        None => {}
                    },
                    _ => {}
                }
            }
        }
    }
    // Without a "To Coda", a coda sign before the coda leaves.
    if !marks.iter().any(|mark| mark.to_coda)
        && let Some(first) = marks.iter().position(|mark| mark.sign)
    {
        marks[first].to_coda = true;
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
