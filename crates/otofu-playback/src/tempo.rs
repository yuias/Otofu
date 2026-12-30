use std::ops::RangeInclusive;

use otofu_model::score::{TempoChange, tempo_change};
use otofu_model::{
    Articulation, Beats, DirectionKind, Event, FermataShape, NoteValue, Score, TimeSignature,
};

use crate::order::ticks;
use crate::{PPQ, PlayedBar, Tempo, Tick};

/// Quarter notes per minute of a score without a mark.
const DEFAULT: f64 = 120.0;

/// What a mark may ask for; anything else is a misreading of its text.
const RANGE: RangeInclusive<f64> = 5.0..=1000.0;

/// A gradual change moves the tempo once per eighth note.
const STEP: Tick = PPQ / 2;

/// How far a gradual change goes, in bars from the one it is written in, when
/// nothing ends it sooner.
const REACH: usize = 4;

/// What the tempo is divided by while a hold lasts: a fermata of a very short,
/// short, normal, long or very long shape. Ascending, so that the largest of
/// overlapping holds is the last open one.
const DIVISORS: [f64; 5] = [1.25, 1.5, 2.0, 3.0, 4.0];
/// A caesura divides by as much as a long fermata does.
const CAESURA: usize = 3;

/// The last eighth note of an event, where a caesura breaks the sound.
const BREAK: Tick = PPQ / 2;

/// What a text or a mark asks of the tempo.
#[derive(Clone, Copy)]
enum Ask {
    /// A tempo, in quarter notes per minute.
    Set(f64),
    /// "a tempo": the tempo from before the gradual changes.
    Resume,
    /// "Tempo I": the first tempo of the score.
    First,
    /// "rit.", "accel.": the tempo times `factor`, reached by the end of its
    /// line, if any.
    Gradual { factor: f64, until: Option<Tick> },
}

/// Something that asks, at a moment of the written score.
struct Item {
    /// Ticks from the start of the score.
    at: Tick,
    /// Written past the end of its bar, so `at` is the start of the next one.
    /// What the next bar writes at that moment is the better answer.
    moved: bool,
    /// A metronome mark, which a word at the same moment gives way to.
    mark: bool,
    /// The measure it is written in.
    measure: usize,
    ask: Ask,
}

/// A gradual change that has begun and not yet ended.
struct Ramp {
    at: Tick,
    from: f64,
    to: f64,
    factor: f64,
    /// Where it ends if nothing ends it sooner.
    end: Tick,
}

/// The tempo at each bar's start and wherever a mark, a word, a step of a
/// gradual change or a hold changes it inside the bar.
///
/// Everything is read in written order, whether or not its bar is played, and
/// each played bar starts at the tempo the score gives there. A repeat thus
/// goes back to the tempo it had the first time, and playing from any bar
/// sounds as if the bars before it had been played in written order. Holds
/// only bend the tempo: ticks stay notated time.
pub(crate) fn tempos(score: &Score, lengths: &[Tick], bars: &[PlayedBar]) -> Vec<Tempo> {
    let starts: Vec<Tick> = std::iter::once(0)
        .chain(lengths.iter().scan(0, |at: &mut Tick, length| {
            *at = at.saturating_add(*length);
            Some(*at)
        }))
        .collect();

    let mut items: Vec<Item> = Vec::new();
    // (start, end, index in `DIVISORS`) of each event with a fermata, and of
    // each caesura's last eighth note.
    let mut fermatas: Vec<(Tick, Tick, usize)> = Vec::new();
    let mut holds: Vec<(Tick, Tick, usize)> = Vec::new();
    // In the order of part, staff, voice and event, which decides between
    // asks of the same kind at one moment.
    for staff in score.parts.iter().flat_map(|part| &part.staves) {
        let mut time = TimeSignature::new(4, 4);
        // Dashes and brackets that extend the words just before them, and where
        // each one ends: both in this staff only. A line is told by whether it
        // is a bracket and by its number.
        let mut dashed: Vec<(usize, (bool, u8))> = Vec::new();
        let mut stops: Vec<((bool, u8), Tick)> = Vec::new();
        for (measure_index, measure) in staff.measures.iter().enumerate() {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            let (Some(&start), Some(&length)) =
                (starts.get(measure_index), lengths.get(measure_index))
            else {
                continue;
            };
            // A mark at or past the end of its bar belongs to the bars after it.
            let moment = |at: Beats| {
                let tick = ticks(at);
                if tick < length {
                    (start.saturating_add(tick), false)
                } else {
                    (start.saturating_add(length), true)
                }
            };
            for voice in &measure.voices {
                let mut onset = Beats::default();
                for event in &voice.events {
                    let end = onset + event.whole_notes(&time);
                    let (from, to) = (ticks(onset), ticks(end).min(length));
                    let silent =
                        matches!(event, Event::Chord(chord) if chord.cue && !chord.cue_sounds);
                    if from < to && !silent {
                        if let Some(fermata) = event.fermata() {
                            let divisor = match fermata.shape {
                                FermataShape::VeryShort => 0,
                                FermataShape::Short => 1,
                                FermataShape::Normal => 2,
                                FermataShape::Long => 3,
                                FermataShape::VeryLong => 4,
                            };
                            fermatas.push((
                                start.saturating_add(from),
                                start.saturating_add(to),
                                divisor,
                            ));
                        }
                        if let Event::Chord(chord) = event
                            && chord
                                .articulations
                                .iter()
                                .any(|mark| matches!(mark, Articulation::Caesura(_)))
                        {
                            let begin = to.saturating_sub(BREAK).max(from);
                            holds.push((
                                start.saturating_add(begin),
                                start.saturating_add(to),
                                CAESURA,
                            ));
                        }
                    }
                    let directions = event.directions();
                    for (index, direction) in directions.iter().enumerate() {
                        let (at, moved) = moment(onset + direction.offset);
                        match &direction.kind {
                            DirectionKind::Metronome {
                                beat,
                                dots,
                                per_minute,
                                ..
                            } => {
                                if let Some(tempo) = quarters_per_minute(*beat, *dots, per_minute) {
                                    items.push(Item {
                                        at,
                                        moved,
                                        mark: true,
                                        measure: measure_index,
                                        ask: Ask::Set(tempo),
                                    });
                                }
                            }
                            DirectionKind::Words { text, .. } => {
                                let Some(ask) = word_ask(text, &time) else {
                                    continue;
                                };
                                // A line written with the words, at the same spot.
                                if let (Ask::Gradual { .. }, Some(next)) =
                                    (ask, directions.get(index + 1))
                                    && next.offset == direction.offset
                                {
                                    match next.kind {
                                        DirectionKind::DashesStart { number } => {
                                            dashed.push((items.len(), (false, number)));
                                        }
                                        DirectionKind::BracketStart { number, .. } => {
                                            dashed.push((items.len(), (true, number)));
                                        }
                                        _ => {}
                                    }
                                }
                                items.push(Item {
                                    at,
                                    moved,
                                    mark: false,
                                    measure: measure_index,
                                    ask,
                                });
                            }
                            DirectionKind::DashesStop { number } => {
                                stops.push(((false, *number), at));
                            }
                            DirectionKind::BracketStop { number, .. } => {
                                // A bracket is drawn over the note its stop
                                // hangs on, so it lasts as long as dashes over
                                // the same notes.
                                let over = direction.offset == Beats::default();
                                let at = if over { moment(end).0 } else { at };
                                stops.push(((true, *number), at));
                            }
                            _ => {}
                        }
                    }
                    onset = end;
                }
            }
        }
        stops.sort_unstable();
        for (index, line) in dashed {
            let at = items[index].at;
            // The first stop of that line after the start.
            let found = stops.partition_point(|&stop| stop <= (line, at));
            if let Some(&(found_line, stop)) = stops.get(found)
                && found_line == line
                && let Ask::Gradual { until, .. } = &mut items[index].ask
            {
                *until = Some(stop);
            }
        }
    }

    let base = written_tempo(&mut items, &starts);
    let held: Vec<(Tick, Tick)> = fermatas
        .iter()
        .chain(&holds)
        .map(|&(from, to, _)| (from, to))
        .collect();
    let holds = hold_divisors(&mut fermatas, holds);

    // Both are steps in written ticks, so the tempo that holds is the one in
    // force under the hold at each point of either.
    let mut written: Vec<(Tick, f64)> = Vec::with_capacity(base.len() + holds.len());
    let (mut next_tempo, mut next_hold) = (0, 0);
    while let Some(at) = [
        base.get(next_tempo).map(|point| point.0),
        holds.get(next_hold).map(|point| point.0),
    ]
    .into_iter()
    .flatten()
    .min()
    {
        while base.get(next_tempo).is_some_and(|point| point.0 == at) {
            next_tempo += 1;
        }
        while holds.get(next_hold).is_some_and(|point| point.0 == at) {
            next_hold += 1;
        }
        // The first tempo is at 0, so one has begun by any `at`.
        let tempo = base[next_tempo - 1].1;
        let divisor = next_hold.checked_sub(1).map_or(1.0, |last| holds[last].1);
        put(&mut written, at, clamped(tempo / divisor));
    }

    // A hold that ends at a beat is on what stands before it, and graces that
    // lead to the beat come after that: it is over when they start.
    let ends_at = |beat: Tick| {
        held.iter().any(|&(_, to)| to == beat)
            && !held.iter().any(|&(from, to)| from < beat && beat < to)
    };
    let mut tempos = vec![(0, DEFAULT)];
    for (index, bar) in bars.iter().enumerate() {
        let (start, end) = (starts[bar.measure], starts[bar.measure + 1]);
        let mut freed: Vec<(Tick, Tick)> = bar
            .leads
            .iter()
            .filter(|&&(beat, _)| beat > 0)
            .map(|&(beat, lead)| (start + beat - lead, start + beat))
            .collect();
        if let Some(&(0, lead)) = bars.get(index + 1).and_then(|next| next.leads.first()) {
            freed.push((end - lead, end));
        }
        freed.retain(|&(_, beat)| ends_at(beat));

        let inside = |point: &(Tick, f64)| start < point.0 && point.0 < end;
        let from = written.partition_point(|point| point.0 <= start);
        let mut points: Vec<Tick> = std::iter::once(start)
            .chain(
                written[from..]
                    .iter()
                    .take_while(|point| point.0 < end)
                    .map(|point| point.0),
            )
            .collect();
        if !freed.is_empty() {
            points.extend(freed.iter().flat_map(|&(from, to)| [from, to]));
            points.extend(
                base.iter()
                    .filter(|point| inside(point))
                    .map(|point| point.0),
            );
            points.retain(|&at| at < end);
            points.sort_unstable();
            points.dedup();
        }
        for at in points {
            let free = freed.iter().any(|&(from, to)| (from..to).contains(&at));
            let steps = if free { &base } else { &written };
            let tempo = steps[steps.partition_point(|point| point.0 <= at) - 1].1;
            put(&mut tempos, bar.start.saturating_add(at - start), tempo);
        }
    }
    tempos
        .into_iter()
        .map(|(at, quarters_per_minute)| Tempo {
            at,
            quarters_per_minute,
        })
        .collect()
}

/// The tempo the marks and words give, as steps in ticks from the start of the
/// score, without the holds. The first is at 0.
fn written_tempo(items: &mut [Item], starts: &[Tick]) -> Vec<(Tick, f64)> {
    // A metronome mark beats a word at the same moment, and a mark written
    // there beats one that only reaches it from the bar before. The sort is
    // stable, so the first part and staff win among the rest.
    items.sort_by_key(|item| (item.at, item.moved, !item.mark));

    let mut steps = vec![(0, DEFAULT)];
    let mut now = DEFAULT;
    let mut first: Option<f64> = None;
    // The tempo before the gradual changes since a tempo was last set.
    let mut before: Option<f64> = None;
    let mut ramp: Option<Ramp> = None;
    let mut last = None;
    for item in items.iter() {
        if last == Some(item.at) {
            continue;
        }
        last = Some(item.at);
        if let Some(done) = ramp.take_if(|ramp| ramp.end <= item.at) {
            now = run(&mut steps, &done, done.end);
            // Music that goes on after a "rit." without a word is meant to be
            // back in tempo: scores write far fewer "a tempo" than "rit.", and
            // a piece would otherwise get slower with each one. A faster tempo
            // stays, since an "accel." leads to it.
            if done.factor < 1.0
                && let Some(tempo) = before.take()
            {
                now = tempo;
                put(&mut steps, done.end, tempo);
            }
        }
        match item.ask {
            Ask::Gradual { factor, until } => {
                // Another part's "rit." a little later is the same change,
                // not a second one on top.
                if ramp
                    .as_ref()
                    .is_some_and(|ramp| (ramp.factor > 1.0) == (factor > 1.0))
                {
                    continue;
                }
                if let Some(running) = ramp.take() {
                    now = run(&mut steps, &running, item.at);
                }
                before.get_or_insert(now);
                let reach = starts[(item.measure + REACH).min(starts.len() - 1)];
                ramp = Some(Ramp {
                    at: item.at,
                    from: now,
                    to: clamped(now * factor),
                    factor,
                    end: until.map_or(reach, |until| until.min(reach)),
                });
            }
            ask => {
                if let Some(running) = ramp.take() {
                    now = run(&mut steps, &running, item.at);
                }
                let tempo = match ask {
                    Ask::Set(tempo) => {
                        first.get_or_insert(tempo);
                        before = None;
                        tempo
                    }
                    Ask::First => {
                        before = None;
                        first.unwrap_or(DEFAULT)
                    }
                    // Without a gradual change before it there is nothing to
                    // go back to.
                    _ => match before.take() {
                        Some(tempo) => tempo,
                        None => continue,
                    },
                };
                now = tempo;
                put(&mut steps, item.at, tempo);
            }
        }
    }
    if let Some(done) = ramp {
        run(&mut steps, &done, done.end);
        if done.factor < 1.0
            && let Some(tempo) = before
        {
            put(&mut steps, done.end, tempo);
        }
    }
    steps
}

/// Puts the steps of a gradual change from its start to `end`, which it reaches
/// its new tempo at, and answers that tempo. A change with no length does
/// nothing.
fn run(steps: &mut Vec<(Tick, f64)>, ramp: &Ramp, end: Tick) -> f64 {
    let count = end.saturating_sub(ramp.at).div_ceil(STEP);
    if count == 0 {
        return ramp.from;
    }
    for step in 0..count {
        let tempo = ramp.from + (ramp.to - ramp.from) * (step + 1) as f64 / count as f64;
        put(steps, ramp.at.saturating_add(step * STEP), tempo);
    }
    ramp.to
}

/// The divisor of the tempo at each tick that changes it, as steps. The
/// fermatas of one moment are one hold, the shortest event's; of those that end
/// together only the shortest event counts, so a whole note under a fermata is
/// held no longer than the quarter in another part that ends with it. Holds that
/// still overlap count once, with the largest divisor.
fn hold_divisors(
    fermatas: &mut [(Tick, Tick, usize)],
    mut holds: Vec<(Tick, Tick, usize)>,
) -> Vec<(Tick, f64)> {
    fermatas.sort_by_key(|&(from, to, _)| (from, to));
    let mut shortest: Vec<_> = fermatas
        .chunk_by(|a, b| a.0 == b.0)
        .map(|moment| moment[0])
        .collect();
    shortest.sort_by_key(|&(from, to, _)| (to, from));
    holds.extend(
        shortest
            .chunk_by(|a, b| a.1 == b.1)
            .filter_map(|ending| ending.last().copied()),
    );
    // (tick, divisor, opens)
    let mut edges: Vec<(Tick, usize, bool)> = holds
        .iter()
        .flat_map(|&(from, to, divisor)| [(from, divisor, true), (to, divisor, false)])
        .collect();
    edges.sort_by_key(|edge| edge.0);
    let mut open = [0_usize; DIVISORS.len()];
    let mut steps: Vec<(Tick, f64)> = Vec::new();
    for group in edges.chunk_by(|a, b| a.0 == b.0) {
        for &(_, divisor, opens) in group {
            if opens {
                open[divisor] += 1;
            } else {
                open[divisor] -= 1;
            }
        }
        let divisor = open
            .iter()
            .rposition(|&count| count > 0)
            .map_or(1.0, |largest| DIVISORS[largest]);
        if steps.last().map_or(1.0, |last| last.1) != divisor {
            steps.push((group[0].0, divisor));
        }
    }
    steps
}

/// What a text asks of the tempo, if it has a word that does. The words are
/// whole: "largamente" is not "largo", and "Waltz tempo" is not "a tempo".
/// A gradual change comes before the others, since "rit. al Adagio" slows
/// first; of tempo words the longest counts.
fn word_ask(text: &str, time: &TimeSignature) -> Option<Ask> {
    let factor = match tempo_change(text) {
        Some(TempoChange::Slower) => Some(0.75),
        Some(TempoChange::Faster) => Some(1.33),
        Some(TempoChange::Refused) => return None,
        None => None,
    };
    if let Some(factor) = factor {
        return Some(Ask::Gradual {
            factor,
            until: None,
        });
    }
    let text = text.to_lowercase();
    let words: Vec<&str> = text
        .split(|ch: char| !ch.is_alphabetic())
        .filter(|word| !word.is_empty())
        .collect();
    if let Some(phrase) = words.windows(2).find_map(|pair| match pair {
        ["a", "tempo"] => Some(Ask::Resume),
        ["tempo", "i" | "primo"] => Some(Ask::First),
        _ => None,
    }) {
        return Some(phrase);
    }
    let (_, per_minute) = words
        .iter()
        .filter_map(|word| {
            let per_minute = match *word {
                "grave" => 40.0,
                "largo" => 50.0,
                "lento" => 54.0,
                "larghetto" => 62.0,
                "adagio" => 70.0,
                "andante" => 80.0,
                "andantino" => 88.0,
                "moderato" => 108.0,
                "allegretto" => 114.0,
                "allegro" => 132.0,
                "vivace" => 164.0,
                "presto" => 184.0,
                "prestissimo" => 200.0,
                _ => return None,
            };
            Some((word.chars().count(), per_minute))
        })
        // The first of equal length.
        .fold(None, |best: Option<(usize, f64)>, found| match best {
            Some(best) if best.0 >= found.0 => Some(best),
            _ => Some(found),
        })?;
    // The beat of the metre, which is a dotted quarter in 6/8.
    let beat = time.beat_length();
    let quarters = per_minute * 4.0 * *beat.numer() as f64 / *beat.denom() as f64;
    RANGE.contains(&quarters).then_some(Ask::Set(quarters))
}

/// Puts a point; a later one at the same tick replaces the one before it, and
/// one that repeats the tempo before it adds nothing.
fn put(points: &mut Vec<(Tick, f64)>, at: Tick, tempo: f64) {
    if points.last().is_some_and(|last| last.0 == at) {
        points.pop();
    }
    if points.last().is_none_or(|last| last.1 != tempo) {
        points.push((at, tempo));
    }
}

fn clamped(tempo: f64) -> f64 {
    tempo.clamp(*RANGE.start(), *RANGE.end())
}

/// The rate in quarter notes per minute, `None` where the text has no number or
/// the result is out of range.
fn quarters_per_minute(beat: NoteValue, dots: u8, per_minute: &str) -> Option<f64> {
    let beats = number(per_minute)?;
    let dotted = 2.0 - 0.5_f64.powi(i32::from(dots));
    let beat = beat.whole_notes();
    let quarters = beats * dotted * 4.0 * *beat.numer() as f64 / *beat.denom() as f64;
    RANGE.contains(&quarters).then_some(quarters)
}

/// The first number in a text: "c. 120", "ca.120", "120-132" and "= 96.5" give
/// 120, 120, 120 and 96.5. Full-width digits count as digits.
fn number(text: &str) -> Option<f64> {
    let digit = |ch: char| match ch {
        '0'..='9' => Some(ch),
        '\u{ff10}'..='\u{ff19}' => char::from_u32(u32::from(ch) - 0xff10 + u32::from('0')),
        _ => None,
    };
    let mut chars = text
        .chars()
        .skip_while(|&ch| digit(ch).is_none())
        .peekable();
    let mut found = String::new();
    while let Some(ch) = chars.next() {
        if let Some(ch) = digit(ch) {
            found.push(ch);
        } else if ch == '.'
            && !found.contains('.')
            && chars.peek().is_some_and(|&next| digit(next).is_some())
        {
            // A point only counts between digits, so "ca.120" is not ".120".
            found.push(ch);
        } else {
            break;
        }
    }
    found.parse().ok()
}
