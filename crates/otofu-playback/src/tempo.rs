use otofu_model::{Beats, DirectionKind, NoteValue, Score, TimeSignature};

use crate::order::ticks;
use crate::{PlayedBar, Tempo, Tick};

/// Quarter notes per minute of a score without a mark.
const DEFAULT: f64 = 120.0;

/// What a mark may ask for; anything else is a misreading of its text.
const RANGE: std::ops::RangeInclusive<f64> = 5.0..=1000.0;

/// What one measure says about the tempo, the same for every time it is played.
#[derive(Clone, Default)]
struct Written {
    /// Marks inside the measure by ascending tick; at most one per tick.
    changes: Vec<(Tick, f64)>,
    /// The tempo in force after the measure's last mark, which can lie past
    /// the measure's end.
    leaving: Option<f64>,
}

/// The tempo at each bar's start and wherever a metronome mark inside it
/// changes it.
///
/// Marks are read in written order, whether or not their bar is played, and
/// each played bar starts at the tempo the score gives there. A repeat thus
/// goes back to the tempo it had the first time, and playing from any bar
/// sounds as if the bars before it had been played in written order.
pub(crate) fn tempos(score: &Score, lengths: &[Tick], bars: &[PlayedBar]) -> Vec<Tempo> {
    let mut written = vec![Written::default(); lengths.len()];
    // (measure, tick in the measure, tempo), in the order of part, staff,
    // voice and event; of marks at one tick the first counts.
    let mut found: Vec<(usize, Tick, f64)> = Vec::new();
    for staff in score.parts.iter().flat_map(|part| &part.staves) {
        let mut time = TimeSignature::new(4, 4);
        for (measure_index, measure) in staff.measures.iter().enumerate() {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            for voice in &measure.voices {
                let mut onset = Beats::default();
                for event in &voice.events {
                    for direction in event.directions() {
                        let DirectionKind::Metronome {
                            beat,
                            dots,
                            per_minute,
                            ..
                        } = &direction.kind
                        else {
                            continue;
                        };
                        if let Some(tempo) = quarters_per_minute(*beat, *dots, per_minute) {
                            found.push((measure_index, ticks(onset + direction.offset), tempo));
                        }
                    }
                    onset += event.whole_notes(&time);
                }
            }
        }
    }
    // Stable, so the first of equal ticks stays first.
    found.sort_by_key(|&(measure, tick, _)| (measure, tick));
    for (measure, tick, tempo) in found {
        let Some(bar) = written.get_mut(measure) else {
            continue;
        };
        if bar.changes.last().is_some_and(|&(last, _)| last == tick) {
            continue;
        }
        // A mark at or past the end of its bar belongs to the bars after it, and
        // a point there would fall on the start of whatever is played next.
        if tick < lengths[measure] {
            bar.changes.push((tick, tempo));
        }
        bar.leaving = Some(tempo);
    }

    // The tempo in force when each measure starts. A mark at a tick already
    // taken is skipped above, so `leaving` is the first mark of the last tick.
    let mut entering = Vec::with_capacity(written.len());
    let mut current = DEFAULT;
    for bar in &written {
        entering.push(current);
        current = bar.leaving.unwrap_or(current);
    }

    let mut tempos: Vec<Tempo> = Vec::new();
    let mut push = |at: Tick, quarters_per_minute: f64| {
        // A later point at the same tick replaces the one before it.
        if tempos.last().is_some_and(|last| last.at == at) {
            tempos.pop();
        }
        if tempos
            .last()
            .is_none_or(|last| last.quarters_per_minute != quarters_per_minute)
        {
            tempos.push(Tempo {
                at,
                quarters_per_minute,
            });
        }
    };
    push(0, DEFAULT);
    for bar in bars {
        push(bar.start, entering[bar.measure]);
        for &(tick, tempo) in &written[bar.measure].changes {
            push(bar.start.saturating_add(tick), tempo);
        }
    }
    tempos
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
