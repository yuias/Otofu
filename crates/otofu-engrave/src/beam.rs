//! Deciding which notes share beams, and where those beams go.
//!
//! Beaming carries meaning: it shows the reader where the beats are. A source
//! file may state it explicitly, and when it does that choice is respected —
//! but most files say nothing, so the grouping is reconstructed from the metre
//! instead.

use crate::plan::drawn_value;
use otofu_model::{BeamAction, Beats, Event, TimeSignature, Voice};

/// A run of consecutive events in one voice that share at least one beam.
///
/// Always holds two or more events; a lone short note keeps its flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// Indices into the voice's events, in order.
    pub events: Vec<usize>,
}

/// How many beams an event carries, or zero when it takes none.
pub fn levels(event: &Event) -> u8 {
    match event {
        Event::Chord(chord) => {
            let written = chord.beams.len() as u8;
            written.max(drawn_value(&chord.duration).flag_count())
        }
        Event::Rest(_) => 0,
    }
}

/// Splits a voice into beam groups.
///
/// A single written beam anywhere in the voice switches the whole voice to the
/// written grouping. Exporters either record beams throughout or not at all, so
/// this matches what files actually contain; a file that beams only part of a
/// voice would lose the grouping on the rest of it.
pub fn groups(voice: &Voice, time: &TimeSignature) -> Vec<Group> {
    if voice.events.iter().any(has_written_beams) {
        written_groups(voice)
    } else {
        metrical_groups(voice, time)
    }
}

fn has_written_beams(event: &Event) -> bool {
    matches!(event, Event::Chord(chord) if !chord.beams.is_empty())
}

/// Follows the begin/continue/end markers the source supplied.
fn written_groups(voice: &Voice) -> Vec<Group> {
    let mut groups = Vec::new();
    let mut current: Vec<usize> = Vec::new();

    for (index, event) in voice.events.iter().enumerate() {
        let action = match event {
            Event::Chord(chord) => chord.beams.first().copied(),
            Event::Rest(_) => None,
        };
        match action {
            Some(BeamAction::Begin) => {
                finish(&mut groups, &mut current);
                current.push(index);
            }
            Some(BeamAction::Continue) => current.push(index),
            Some(BeamAction::End) => {
                current.push(index);
                finish(&mut groups, &mut current);
            }
            // A hook on the outermost level is not a group of its own, and
            // anything else ends whatever run was open.
            _ => finish(&mut groups, &mut current),
        }
    }
    finish(&mut groups, &mut current);
    groups
}

/// Groups notes by the beat, which is what a reader expects when the source
/// expressed no preference.
fn metrical_groups(voice: &Voice, time: &TimeSignature) -> Vec<Group> {
    let beat = beat_length(time);
    let mut groups = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut current_beat: Option<i64> = None;
    let mut onset = Beats::from_integer(0);

    for (index, event) in voice.events.iter().enumerate() {
        let length = event.whole_notes(time);
        // A rest, or anything long enough to stand on its own, breaks the run.
        if levels(event) == 0 {
            finish(&mut groups, &mut current);
            current_beat = None;
            onset += length;
            continue;
        }

        let bucket = (onset / beat).floor().to_integer();
        if current_beat != Some(bucket) {
            finish(&mut groups, &mut current);
            current_beat = Some(bucket);
        }
        current.push(index);
        onset += length;
    }
    finish(&mut groups, &mut current);
    groups
}

/// The unit notes are beamed within.
///
/// Compound metres beat in dotted values, so 6/8 groups in threes rather than
/// showing six separate eighths. 3/8 counts among them: its bar is one beat,
/// and its three eighths are beamed together rather than left standing apart.
fn beat_length(time: &TimeSignature) -> Beats {
    let beat_type = time.beat_type().max(1) as i64;
    let beats = time.beats().max(1) as i64;
    let compound = beat_type >= 8 && beats >= 3 && beats % 3 == 0;
    if compound {
        Beats::new(3, beat_type)
    } else {
        Beats::new(1, beat_type)
    }
}

fn finish(groups: &mut Vec<Group>, current: &mut Vec<usize>) {
    if current.len() >= 2 {
        groups.push(Group {
            events: std::mem::take(current),
        });
    } else {
        current.clear();
    }
}

/// One stem taking part in a beam.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stem {
    /// Centre of the stem.
    pub x: f32,
    /// The notehead the stem grows from, on the beam side of the chord.
    pub reference_y: f32,
    pub levels: u8,
}

/// The straight line the outermost beam follows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeamLine {
    pub x0: f32,
    pub y0: f32,
    pub slope: f32,
}

impl BeamLine {
    pub fn y_at(&self, x: f32) -> f32 {
        self.y0 + self.slope * (x - self.x0)
    }
}

/// How much of the vertical distance between the outer notes the beam takes
/// on. Beams are deliberately far flatter than the notes they cover.
const SLOPE_FRACTION: f32 = 0.25;
/// A slope below this reads as a crooked horizontal, so it is either taken up
/// to this or flattened away entirely.
const MIN_SLOPE_RISE: f32 = 0.25;
/// However far the notes travel, the beam rises no more than this.
const MAX_SLOPE_RISE: f32 = 1.5;

/// Places the outermost beam over a group of stems.
///
/// `min_stem` is the length the shortest stem in the group ends up with; every
/// other stem comes out longer, which is what gives a beamed group its slant.
///
/// A stem carrying more than one beam needs that much more length, since the
/// beams stack from the outermost one back towards the notehead and it is the
/// innermost that has to clear it. `beam_step` is the distance from one beam to
/// the next, so a stem of `levels` beams is lengthened by `levels - 1` of them.
pub fn place(stems: &[Stem], stem_up: bool, min_stem: f32, beam_step: f32) -> BeamLine {
    let first = stems.first().copied().unwrap_or(Stem {
        x: 0.0,
        reference_y: 0.0,
        levels: 1,
    });
    let last = stems.last().copied().unwrap_or(first);
    let span = last.x - first.x;

    let rise = last.reference_y - first.reference_y;
    let limited = if rise == 0.0 || span == 0.0 {
        0.0
    } else {
        rise.signum() * (rise.abs() * SLOPE_FRACTION).clamp(MIN_SLOPE_RISE, MAX_SLOPE_RISE)
    };
    let slope = if span == 0.0 { 0.0 } else { limited / span };

    let mut line = BeamLine {
        x0: first.x,
        y0: first.reference_y,
        slope,
    };
    // Slide the line until the tightest stem is exactly `min_stem` long, which
    // puts the beam as close to the notes as the shortest stem allows.
    let shift = stems
        .iter()
        .map(|stem| {
            let length = min_stem + f32::from(stem.levels.saturating_sub(1)) * beam_step;
            let target = if stem_up {
                stem.reference_y - length
            } else {
                stem.reference_y + length
            };
            target - line.y_at(stem.x)
        })
        .fold(None::<f32>, |acc, value| {
            Some(match acc {
                None => value,
                Some(current) if stem_up => current.min(value),
                Some(current) => current.max(value),
            })
        })
        .unwrap_or(0.0);
    line.y0 += shift;
    line
}

/// A stub drawn on one side of a stem where a full beam has nowhere to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hook {
    Forward,
    Backward,
}

/// One drawn beam: a level, and the stems it runs between.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// Zero is the beam nearest the stem ends; deeper levels sit inside it.
    pub level: u8,
    pub start: usize,
    pub end: usize,
    /// Set when the run covers a single stem and the beam becomes a stub.
    pub hook: Option<Hook>,
}

/// Works out which beams to draw over a group.
///
/// Level zero always spans the whole group. Deeper levels only cover the runs
/// of notes short enough to need them, and a run of one becomes a hook pointing
/// into the group.
pub fn segments(stems: &[Stem]) -> Vec<Segment> {
    let mut segments = Vec::new();
    if stems.len() < 2 {
        return segments;
    }
    let deepest = stems.iter().map(|stem| stem.levels).max().unwrap_or(1);

    for level in 0..deepest {
        let mut start: Option<usize> = None;
        for index in 0..=stems.len() {
            let covered = index < stems.len() && stems[index].levels > level;
            match (covered, start) {
                (true, None) => start = Some(index),
                (false, Some(from)) => {
                    let to = index - 1;
                    let hook = if from == to {
                        // A lone short note hooks towards the rest of the
                        // group, which is the only side a beam could come from.
                        Some(if from == 0 {
                            Hook::Forward
                        } else {
                            Hook::Backward
                        })
                    } else {
                        None
                    };
                    segments.push(Segment {
                        level,
                        start: from,
                        end: to,
                        hook,
                    });
                    start = None;
                }
                _ => {}
            }
        }
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;
    use otofu_model::{Chord, Duration, NoteValue, Pitch, Rest, Step};

    fn chord(value: NoteValue) -> Event {
        Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 5),
            Duration::new(value),
        ))
    }

    fn rest(value: NoteValue) -> Event {
        Event::Rest(Rest::new(Duration::new(value)))
    }

    fn voice(events: Vec<Event>) -> Voice {
        Voice { number: 1, events }
    }

    fn stem(x: f32, reference_y: f32, levels: u8) -> Stem {
        Stem {
            x,
            reference_y,
            levels,
        }
    }

    #[test]
    fn a_stem_carrying_two_beams_reaches_further_than_one_carrying_one() {
        // Level, so that the only thing separating the two lines is the depth
        // the beams stack to.
        let flat = [stem(0.0, 0.0, 1), stem(4.0, 0.0, 1)];
        let deep = [stem(0.0, 0.0, 2), stem(4.0, 0.0, 2)];
        let one = place(&flat, true, 3.5, 0.75);
        let two = place(&deep, true, 3.5, 0.75);
        assert_eq!(one.y0 - two.y0, 0.75);
    }

    #[test]
    fn the_deepest_stem_of_a_group_is_what_lifts_its_beam() {
        // A run of eighths with one sixteenth in it: the beam clears the
        // sixteenth's second beam, not the eighths' single one.
        let mixed = [stem(0.0, 0.0, 1), stem(2.0, 0.0, 2), stem(4.0, 0.0, 1)];
        let shallow = [stem(0.0, 0.0, 1), stem(2.0, 0.0, 1), stem(4.0, 0.0, 1)];
        assert_eq!(
            place(&shallow, true, 3.5, 0.75).y0 - place(&mixed, true, 3.5, 0.75).y0,
            0.75
        );
    }

    #[test]
    fn simple_metre_beams_within_the_beat() {
        let voice = voice(vec![chord(NoteValue::Eighth); 8]);
        let groups = groups(&voice, &TimeSignature::new(4, 4));
        assert_eq!(groups.len(), 4);
        assert!(groups.iter().all(|group| group.events.len() == 2));
    }

    #[test]
    fn compound_metre_beams_in_threes() {
        let voice = voice(vec![chord(NoteValue::Eighth); 6]);
        let groups = groups(&voice, &TimeSignature::new(6, 8));
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].events, vec![0, 1, 2]);
        assert_eq!(groups[1].events, vec![3, 4, 5]);
    }

    #[test]
    fn a_bar_of_three_eighths_is_one_group() {
        let voice = voice(vec![chord(NoteValue::Eighth); 3]);
        let groups = groups(&voice, &TimeSignature::new(3, 8));
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].events, vec![0, 1, 2]);
    }

    #[test]
    fn three_quarters_to_a_bar_still_beam_by_the_beat() {
        let voice = voice(vec![chord(NoteValue::Eighth); 6]);
        let groups = groups(&voice, &TimeSignature::new(3, 4));
        assert_eq!(groups.len(), 3);
        assert!(groups.iter().all(|group| group.events.len() == 2));
    }

    #[test]
    fn a_rest_breaks_the_group() {
        let voice = voice(vec![
            chord(NoteValue::Sixteenth),
            rest(NoteValue::Sixteenth),
            chord(NoteValue::Sixteenth),
            chord(NoteValue::Sixteenth),
        ]);
        let groups = groups(&voice, &TimeSignature::new(4, 4));
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].events, vec![2, 3]);
    }

    #[test]
    fn a_lone_short_note_keeps_its_flag() {
        let voice = voice(vec![chord(NoteValue::Quarter), chord(NoteValue::Eighth)]);
        assert!(groups(&voice, &TimeSignature::new(4, 4)).is_empty());
    }

    #[test]
    fn written_beams_win_over_the_metre() {
        let mut events = vec![chord(NoteValue::Eighth); 4];
        for (index, action) in [
            BeamAction::Begin,
            BeamAction::Continue,
            BeamAction::Continue,
            BeamAction::End,
        ]
        .into_iter()
        .enumerate()
        {
            if let Event::Chord(chord) = &mut events[index] {
                chord.beams = vec![action];
            }
        }
        let groups = groups(&voice(events), &TimeSignature::new(4, 4));
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].events, vec![0, 1, 2, 3]);
    }

    #[test]
    fn the_beam_slants_far_less_than_the_notes() {
        let stems = [
            Stem {
                x: 0.0,
                reference_y: 4.0,
                levels: 1,
            },
            Stem {
                x: 6.0,
                reference_y: 0.0,
                levels: 1,
            },
        ];
        let line = place(&stems, true, 3.5, 0.75);
        let rise = line.y_at(6.0) - line.y_at(0.0);
        assert!((-MAX_SLOPE_RISE..0.0).contains(&rise), "rise was {rise}");
        // The higher note is the one that ends up with the shortest stem.
        assert!((line.y_at(6.0) - (0.0 - 3.5)).abs() < 1e-4);
        assert!(line.y_at(0.0) < 4.0 - 3.5);
    }

    #[test]
    fn a_lone_sixteenth_inside_an_eighth_group_gets_a_hook() {
        let stems = [
            Stem {
                x: 0.0,
                reference_y: 0.0,
                levels: 1,
            },
            Stem {
                x: 2.0,
                reference_y: 0.0,
                levels: 2,
            },
            Stem {
                x: 4.0,
                reference_y: 0.0,
                levels: 1,
            },
        ];
        let segments = segments(&stems);
        assert_eq!(
            segments[0],
            Segment {
                level: 0,
                start: 0,
                end: 2,
                hook: None
            }
        );
        assert_eq!(
            segments[1],
            Segment {
                level: 1,
                start: 1,
                end: 1,
                hook: Some(Hook::Backward)
            }
        );
    }

    #[test]
    fn a_run_of_sixteenths_gets_a_full_second_beam() {
        let stems = [
            Stem {
                x: 0.0,
                reference_y: 0.0,
                levels: 2,
            },
            Stem {
                x: 2.0,
                reference_y: 0.0,
                levels: 2,
            },
        ];
        let segments = segments(&stems);
        assert_eq!(segments.len(), 2);
        assert_eq!(
            segments[1],
            Segment {
                level: 1,
                start: 0,
                end: 1,
                hook: None
            }
        );
    }
}
