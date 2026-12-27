use super::blocks::Block;
use super::voices::Change;
use super::{Editing, StaffAt};
use crate::build::{self};
use otofu_model::{Beats, Duration, Event, Rest, Score, TimeSignature};
use std::collections::BTreeMap;

/// How long the bar at `bar` is: its metre, or less where every voice stops
/// short.
pub(super) fn bar_length(score: &Score, bar: usize, time: &TimeSignature) -> Beats {
    let longest = score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .filter_map(|staff| staff.measures.get(bar))
        .flat_map(|measure| &measure.voices)
        .filter(|voice| {
            !voice
                .events
                .iter()
                .all(|event| event.duration() == Duration::Measure)
        })
        .map(|voice| voice.length(time))
        .max();
    match longest {
        Some(longest) if !time.is_printed() => longest,
        Some(longest) => longest.min(time.measure_length()),
        None => time.measure_length(),
    }
}

impl Editing {
    /// [`bar_length`] with the lines in.
    pub(super) fn length(&self, bar: usize, time: &TimeSignature) -> Beats {
        bar_length(&self.next, bar, time)
    }

    /// Refuses a line that changes the rhythm of its voice and does not fill
    /// the bar.
    pub(super) fn measure(&mut self, block: &Block, changes: &[&Change], new: bool) {
        let bar = block.bar;
        let measured: Vec<&&Change> = changes
            .iter()
            .filter(|change| (change.rhythm || new) && !change.removed)
            .collect();
        let Some(first) = measured.first() else {
            return;
        };
        let time = self.time(first.staff, bar);
        if !time.is_printed() {
            return;
        }
        let metre = time.measure_length();
        // By staff, the longest of the voices that say how long the bar is.
        let longest = |score: &Score, time: &TimeSignature| {
            let mut longest: BTreeMap<StaffAt, Beats> = BTreeMap::new();
            for (part, held) in score.parts.iter().enumerate() {
                for (staff, held) in held.staves.iter().enumerate() {
                    let voices = held.measures.get(bar).map(|measure| &measure.voices);
                    for voice in voices.into_iter().flatten() {
                        if voice
                            .events
                            .iter()
                            .all(|event| event.duration() == Duration::Measure)
                        {
                            continue;
                        }
                        let length = voice.length(time);
                        let held = longest.entry((part, staff)).or_insert(length);
                        *held = (*held).max(length);
                    }
                }
            }
            longest
        };
        let now = longest(&self.next, &time);
        let was = longest(&self.before, &time);
        let was = was.values().copied().max().unwrap_or(metre);
        let expected = match now.values().copied().max() {
            Some(longest) if block.short => longest.min(metre),
            _ => metre,
        };
        for change in &measured {
            let length = change.laid.length;
            if length == expected {
                continue;
            }
            let own = now.get(&change.staff).is_none_or(|&held| length >= held);
            let finding =
                build::length_finding(length, expected, &time, block.short, own, bar == 0);
            if let Some(finding) = finding {
                self.fail(finding, bar, change.staff, change.voice, change.line);
            }
        }
        // A short bar that grows or shrinks takes every staff with it.
        if (block.short || was < metre) && expected != was && !new {
            for (&staff, &length) in &now {
                let given = changes.iter().any(|change| change.staff == staff);
                if given || length == expected {
                    continue;
                }
                let finding =
                    build::length_finding(length, expected, &time, block.short, true, bar == 0);
                if let Some(mut finding) = finding {
                    finding
                        .message
                        .push_str("; send the line of this staff too");
                    self.fail(finding, bar, staff, 1, measured[0].line);
                }
            }
        }
    }

    /// The staves a new short bar leaves resting rest as long as it is.
    pub(super) fn pickup_rests(&mut self, block: &Block) {
        let bar = block.bar;
        for part in 0..self.next.parts.len() {
            for staff in 0..self.next.parts[part].staves.len() {
                if !self.reaches((part, staff), bar) {
                    continue;
                }
                let time = self.time((part, staff), bar);
                let length = self.length(bar, &time);
                let measure = &self.next.parts[part].staves[staff].measures[bar];
                let resting = measure.voices.len() == 1
                    && matches!(&measure.voices[0].events[..], [Event::Rest(rest)]
                        if rest.duration == Duration::Measure);
                if !time.is_printed() || length >= time.measure_length() || !resting {
                    continue;
                }
                let rests: Vec<Event> = time
                    .rests(Beats::default(), length)
                    .into_iter()
                    .map(|duration| {
                        let mut rest = Rest::new(duration);
                        rest.id = self.mint();
                        Event::Rest(rest)
                    })
                    .collect();
                self.next.parts[part].staves[staff].measures[bar].voices[0].events = rests;
            }
        }
    }
}
