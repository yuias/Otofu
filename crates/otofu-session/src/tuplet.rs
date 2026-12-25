//! Tuplet blocks: a run of members that is one tuplet, and the rhythm inside
//! it. A block's span never changes, so what is changed inside is accounted
//! for in inside time, the written time of its members, which the ratio does
//! not enter into.

use super::insert::parts_blocks;
use super::{Laid, RhythmRefusal, Stretch, is_tuplet_member, walk};
use otofu_model::{
    Beats, Command, Duration, Event, Id, NoteValue, Rest, TimeSignature, TupletRatio, TupletStyle,
    Voice,
};
use std::collections::BTreeMap;
use std::ops::Range;

/// The events of the tuplet holding the member at `index` of a voice.
pub(super) fn block(voice: &Voice, index: usize) -> Range<usize> {
    let joined = |next: usize| {
        is_tuplet_member(&voice.events[next - 1])
            && is_tuplet_member(&voice.events[next])
            && !parts_blocks(voice, next)
    };
    let mut first = index;
    while first > 0 && joined(first) {
        first -= 1;
    }
    let mut end = index + 1;
    while end < voice.events.len() && joined(end) {
        end += 1;
    }
    first..end
}

/// The written length of a duration, without its ratio.
fn inside_length(duration: Duration, time: &TimeSignature) -> Beats {
    match duration {
        Duration::Written { value, dots, .. } => Duration::dotted(value, dots).whole_notes(time),
        other => other.whole_notes(time),
    }
}

/// Silence inside a block from `from` for `length`, both in inside time counted
/// from the block's start. The metre says nothing there, so each rest is the
/// longest undotted value that fits and starts at a multiple of itself; `None`
/// where there is none.
fn inside_rests(ratio: TupletRatio, from: Beats, length: Beats) -> Option<Vec<Rest>> {
    let (mut at, mut left) = (from, length);
    let mut rests = Vec::new();
    while left > Beats::default() {
        let value = NoteValue::ALL.into_iter().find(|value| {
            let span = value.whole_notes();
            span <= left && (at / span).is_integer()
        })?;
        rests.push(Rest::new(Duration::new(value).with_tuplet(ratio)));
        at += value.whole_notes();
        left -= value.whole_notes();
    }
    Some(rests)
}

fn flags(event: &Event) -> (bool, bool, TupletStyle) {
    match event {
        Event::Chord(chord) => (chord.tuplet_start, chord.tuplet_stop, chord.tuplet_style),
        Event::Rest(rest) => (rest.tuplet_start, rest.tuplet_stop, rest.tuplet_style),
    }
}

/// Puts the flags of the block `members` on the two ends of `laid`, the block
/// as it will stand. A new rest carries its flags and the style with it, and
/// the answer is what the events that stay need. A block without flags stays
/// without.
fn reflag(members: &[Event], laid: &mut [Laid]) -> Vec<Command> {
    let (Some(first), Some(last)) = (members.first(), members.last()) else {
        return Vec::new();
    };
    let (opens, _, style) = flags(first);
    let (_, closes, _) = flags(last);
    let end = laid.len().saturating_sub(1);

    let mut commands = Vec::new();
    for (index, piece) in laid.iter_mut().enumerate() {
        let (start, stop) = (opens && index == 0, closes && index == end);
        match piece {
            Laid::New(rest) => {
                rest.tuplet_start = start;
                rest.tuplet_stop = stop;
                if start {
                    rest.tuplet_style = style;
                }
            }
            Laid::Kept(id) => {
                let held = members.iter().find(|member| member.id() == *id);
                if let Some((had_start, had_stop, _)) = held.map(flags)
                    && (had_start, had_stop) != (start, stop)
                {
                    commands.push(Command::SetTuplet {
                        event: *id,
                        start,
                        stop,
                    });
                }
            }
        }
    }
    commands
}

/// What giving members of one block new durations takes: the block as it will
/// stand, and the flags to move. `silent` says which rests may be taken up.
pub(super) fn resized_block(
    members: &[Event],
    changed: &BTreeMap<Id, Duration>,
    time: &TimeSignature,
    silent: impl Fn(&Event) -> bool,
) -> Result<(Vec<Laid>, Vec<Command>), RhythmRefusal> {
    // A flag without a ratio leaves no inside time to account in.
    let ratio = members
        .iter()
        .map(|event| event.duration().tuplet())
        .collect::<Option<Vec<_>>>()
        .and_then(|ratios| ratios.first().copied())
        .ok_or(RhythmRefusal::NoRoomInTuplet)?;

    let stretches: Vec<Stretch> = members
        .iter()
        .map(|event| Stretch {
            had: inside_length(event.duration(), time),
            now: changed
                .get(&event.id())
                .map(|&duration| inside_length(duration, time)),
            absorbable: silent(event),
            stands: vec![Laid::Kept(event.id())],
        })
        .collect();
    let span = stretches.iter().map(|stretch| stretch.had).sum();
    let mut laid = walk(stretches, span, |from, length| {
        inside_rests(ratio, from, length)
    })
    .ok_or(RhythmRefusal::NoRoomInTuplet)?;
    let commands = reflag(members, &mut laid);
    Ok((laid, commands))
}
