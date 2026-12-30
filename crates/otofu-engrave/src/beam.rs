//! Deciding which notes share beams, and where those beams go.
//!
//! Beaming carries meaning: it shows the reader where the beats are. A source
//! file may state it explicitly, and when it does that choice is respected —
//! but most files say nothing, so the grouping is reconstructed from the metre
//! instead.

use crate::{plan::drawn_value, tuplet};
use otofu_model::{BeamAction, Beats, Event, TimeSignature, Voice};

/// A run of chords of one voice that share at least one beam.
///
/// Always holds two or more chords; a lone short note keeps its flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// Indices into the voice's events, in order. A written beam runs over
    /// rests, which are not among them.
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
        return written_groups(voice);
    }
    // Beaming shows a reader where the beats are, and under *senza misura*
    // there are none to show; grouping anyway would assert a metre the writer
    // refused to state. Every short note keeps its own flag unless the source
    // beamed it, which the branch above honours.
    match time {
        TimeSignature::Free => Vec::new(),
        TimeSignature::Measured { .. } => metrical_groups(voice, time),
    }
}

fn has_written_beams(event: &Event) -> bool {
    matches!(event, Event::Chord(chord) if !chord.beams.is_empty())
}

/// A hidden chord is drawn with no stem of its own, so it can never carry a
/// beam: both groupings treat it as a break, whatever the source wrote on it.
fn is_hidden_chord(event: &Event) -> bool {
    matches!(event, Event::Chord(chord) if chord.is_hidden())
}

/// The chords each written beam joins, as indices into `events`, a lone one
/// included.
///
/// The outermost markers say where a beam starts and stops, so a rest carries
/// it on; a chord without a marker ends it, and one that never closes ends at
/// its last marked chord. A hidden chord ends it only where `hidden_ends`: it
/// has no stem to draw a beam from, but its markers are still in the score.
pub fn written_runs<'a>(
    events: impl IntoIterator<Item = &'a Event>,
    hidden_ends: bool,
) -> Vec<Vec<usize>> {
    let mut runs = Vec::new();
    let mut current: Vec<usize> = Vec::new();

    for (index, event) in events.into_iter().enumerate() {
        let Event::Chord(chord) = event else {
            continue;
        };
        let action = chord
            .beams
            .first()
            .copied()
            .filter(|_| !(hidden_ends && chord.is_hidden()));
        match action {
            Some(BeamAction::Begin) => {
                runs.push(std::mem::take(&mut current));
                current.push(index);
            }
            Some(BeamAction::Continue) => current.push(index),
            Some(BeamAction::End) => {
                current.push(index);
                runs.push(std::mem::take(&mut current));
            }
            // A hook on the outermost level is not a group of its own, and
            // anything else ends whatever run was open.
            _ => runs.push(std::mem::take(&mut current)),
        }
    }
    runs.push(current);
    runs.retain(|run| !run.is_empty());
    runs
}

/// Follows the begin/continue/end markers the source supplied.
fn written_groups(voice: &Voice) -> Vec<Group> {
    written_runs(&voice.events, true)
        .into_iter()
        .filter(|run| run.len() >= 2)
        .map(|events| Group { events })
        .collect()
}

/// Groups notes by the beat, which is what a reader expects when the source
/// expressed no preference. A tuplet over several beats is one group all the
/// same: none of its notes need fall on a beat for a break to show.
fn metrical_groups(voice: &Voice, time: &TimeSignature) -> Vec<Group> {
    let beats = beat_starts(time);
    let tuplets = tuplet::groups(voice);
    let mut beat = 0;
    let mut groups = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut current_beat: Option<i64> = None;
    let mut onset = Beats::from_integer(0);

    for (index, event) in voice.events.iter().enumerate() {
        let length = event.whole_notes(time);
        let tuplet = tuplets.iter().find(|tuplet| tuplet.events.contains(&index));
        if tuplet.is_none_or(|tuplet| tuplet.events[0] == index) {
            beat = beat_index(&beats, onset);
        }
        // A rest, or anything long enough to stand on its own, breaks the
        // run; a hidden chord does too, since it is drawn with no stem.
        if levels(event) == 0 || is_hidden_chord(event) {
            finish(&mut groups, &mut current);
            current_beat = None;
            onset += length;
            continue;
        }

        if current_beat != Some(beat) {
            finish(&mut groups, &mut current);
            current_beat = Some(beat);
        }
        current.push(index);
        onset += length;
    }
    finish(&mut groups, &mut current);
    groups
}

/// Where each beat of a measure starts, from its beginning.
///
/// A metre that states its own grouping — `3+2/8` — is beamed the way it is
/// written, which is the only reason to write it that way. Everything else is
/// divided evenly by [`TimeSignature::beat_length`], and the list runs a
/// measure's length so that a bar which overflows still finds a bucket.
fn beat_starts(time: &TimeSignature) -> Vec<Beats> {
    let mut starts = vec![Beats::from_integer(0)];
    let groups = time.groups();
    if groups.len() > 1 {
        let beat_type = time.beat_type().max(1) as i64;
        let mut at = Beats::from_integer(0);
        for group in groups {
            at += Beats::new(*group as i64, beat_type);
            starts.push(at);
        }
        return starts;
    }
    let beat = time.beat_length();
    let length = time.measure_length();
    let mut at = beat;
    while at < length {
        starts.push(at);
        at += beat;
    }
    starts.push(at);
    starts
}

/// Which beat an onset falls in.
///
/// Past the last boundary the measure has overflowed its metre, and every
/// remaining beat is counted at the divided length so that a run of notes after
/// the bar should have ended still breaks somewhere sensible.
fn beat_index(starts: &[Beats], onset: Beats) -> i64 {
    match starts.iter().rposition(|start| *start <= onset) {
        Some(index) if index + 1 < starts.len() => index as i64,
        _ => {
            let last = starts.last().copied().unwrap_or_default();
            let beat = starts
                .windows(2)
                .last()
                .map(|pair| pair[1] - pair[0])
                .unwrap_or_else(|| Beats::new(1, 4));
            starts.len() as i64 - 1 + ((onset - last) / beat).floor().to_integer()
        }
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

/// However far the notes travel, a beam rises this much and no less.
///
/// Not a fraction of what the notes do: measured off the Finale-set piano
/// score the page layout was measured against, no beam over four pages rose by
/// anything but zero or exactly half a space, and that held whether its outer
/// notes were a second apart or two octaves. A beam says which way the music
/// goes, not how far.
///
/// A slant that is not a whole number of half spaces could not put both ends
/// of the beam on the staff's grid either.
const SLOPE_RISE: f32 = 0.5;

/// The length a stem carrying `levels` beams needs when a single beam asks for
/// `min_stem`.
///
/// Each beam past the second adds one `beam_step`, so a sixteenth group's
/// shortest stem stays at the plain minimum and a thirty-second group's is one
/// step longer. Measured over 14 Finale samples, the shortest stem of a
/// two-beam group was 3.5 spaces, the same as a one-beam group's.
fn stem_length(min_stem: f32, levels: u8, beam_step: f32) -> f32 {
    min_stem + f32::from(levels.saturating_sub(2)) * beam_step
}

/// One step of the grid a beam end lands on: half a staff space.
///
/// A beam sits on a line, hangs under one, or fills a space; what it never
/// does is stop a quarter of the way through one. Every one of the 188 beam
/// ends measured on the reference sat on this grid, and the beam is half a
/// space thick, so both of its edges do.
const GRID: f32 = 0.5;

/// Moves `y` on to the grid `origin` sits on, away from the notes.
///
/// Away rather than to the nearest, because the line has already been slid
/// until the tightest stem is exactly as long as it was asked to be, and
/// rounding towards the notes would take that stem under it. So a group pays
/// at most half a space of extra stem for landing where it should.
pub(crate) fn on_grid(y: f32, origin: f32, stem_up: bool) -> f32 {
    let steps = (y - origin) / GRID;
    let nearest = steps.round();
    // Already there, give or take what the arithmetic left behind.
    let stepped = if (steps - nearest).abs() < 1e-4 {
        nearest
    } else if stem_up {
        steps.floor()
    } else {
        steps.ceil()
    };
    origin + stepped * GRID
}

/// Whether a group turns around inside itself, which is drawn flat.
///
/// A note higher than both outer notes, or lower than both, is a shape no
/// slant describes: the beam would claim the music travels one way while the
/// middle of the group goes the other. The reference draws these horizontal.
fn turns(stems: &[Stem]) -> bool {
    let (Some(first), Some(last)) = (stems.first(), stems.last()) else {
        return false;
    };
    let low = first.reference_y.min(last.reference_y);
    let high = first.reference_y.max(last.reference_y);
    // Positions land on a half-space grid, so anything genuinely outside the
    // pair is further out than this.
    const OUTSIDE: f32 = 0.01;
    stems
        .iter()
        .any(|stem| stem.reference_y < low - OUTSIDE || stem.reference_y > high + OUTSIDE)
}

/// Places the outermost beam over a group of stems, level where `flat` asks
/// for it.
///
/// `min_stem` is the length the shortest stem in the group ends up with; every
/// other stem comes out longer, which is what gives a beamed group its slant.
///
/// A stem carrying several beams needs more length, since the beams stack from
/// the outermost one back towards the notehead and it is the innermost that has
/// to clear it. `beam_step` is the distance from one beam to the next; see
/// [`stem_length`] for how much of it each stem takes on.
pub fn place(stems: &[Stem], stem_up: bool, min_stem: f32, beam_step: f32, flat: bool) -> BeamLine {
    let first = stems.first().copied().unwrap_or(Stem {
        x: 0.0,
        reference_y: 0.0,
        levels: 1,
    });
    let last = stems.last().copied().unwrap_or(first);
    let span = last.x - first.x;

    let rise = last.reference_y - first.reference_y;
    let limited = if flat || rise == 0.0 || span == 0.0 || turns(stems) {
        0.0
    } else {
        rise.signum() * SLOPE_RISE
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
            let length = stem_length(min_stem, stem.levels, beam_step);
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
    // Noteheads sit on the staff's own grid, so one of them is the grid: a
    // group reaching across two staves takes the first note's, since a beam is
    // one straight edge and cannot answer to both.
    line.y0 = on_grid(line.y0, first.reference_y, stem_up);
    line
}

/// How far a cross-staff beam slants over its whole group, in spaces.
const CROSS_STAFF_RISE: f32 = 1.0;

/// The least space kept between a cross-staff group's primary beam and the
/// top of the lower staff. Fitted to the reference with that beam alone: the
/// beams under it stand nearer.
const CROSS_STAFF_CLEARANCE: f32 = 2.5;

/// Places the beam of a group whose stems point both ways, across two staves.
///
/// The reference hangs such a beam from the up-stems, which belong to the
/// lower staff, at their normal length, and stretches the down-stems to meet
/// it; down-stems never constrain it. It slants by a fixed rise towards the
/// last note, and keeps a margin
/// above the lower staff so the beam does not crowd its top line, but never
/// lifts it past the down-stems' normal length. Only where the up-stems would
/// hang the beam above that does it settle midway between the two, leaving
/// both stem sets shorter than normal.
///
/// `stems` must hold at least one stem in each direction. `lower_staff_top`
/// is the top line of the staff the up-stems stand on, and `thickness` that
/// of one beam. The line is not put on the notehead grid, since a beam
/// hanging from the lower staff's stems is not measured from either staff.
pub fn place_between(
    stems: &[Stem],
    up: &[bool],
    min_stem: f32,
    beam_step: f32,
    thickness: f32,
    lower_staff_top: f32,
    flat: bool,
) -> BeamLine {
    let first = stems.first().copied().unwrap_or(Stem {
        x: 0.0,
        reference_y: 0.0,
        levels: 1,
    });
    let last = stems.last().copied().unwrap_or(first);
    let span = last.x - first.x;
    let rise = last.reference_y - first.reference_y;
    let slope = if flat || rise == 0.0 || span == 0.0 || turns(stems) {
        0.0
    } else {
        rise.signum() * CROSS_STAFF_RISE / span
    };

    let mut y_up = f32::INFINITY;
    let mut y_down = f32::NEG_INFINITY;
    for (stem, stem_up) in stems.iter().zip(up) {
        let length = stem_length(min_stem, stem.levels, beam_step);
        let along = slope * (stem.x - first.x);
        if *stem_up {
            y_up = y_up.min(stem.reference_y - length - along);
        } else {
            y_down = y_down.max(stem.reference_y + length - along);
        }
    }

    let lowest = y_up + slope.max(0.0) * span + thickness;
    let clamped = y_up - (lowest - (lower_staff_top - CROSS_STAFF_CLEARANCE)).max(0.0);
    let y0 = if y_up >= y_down {
        clamped.max(y_down)
    } else {
        0.5 * (y_up + y_down)
    };
    BeamLine {
        x0: first.x,
        y0,
        slope,
    }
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

/// Whether the beam of `level` (0 the outermost) is written as broken between
/// two neighbours: both state the level, the first as `End` or a hook, the
/// second as `Begin` or a hook. A level either leaves out is joined.
///
/// Both sides are needed because a chord often has only the outermost level
/// written, and a half-written pair says nothing about the break.
pub fn breaks(before: &[BeamAction], after: &[BeamAction], level: u8) -> bool {
    use BeamAction::{BackwardHook, Begin, End, ForwardHook};
    let level = usize::from(level);
    matches!(before.get(level), Some(End | ForwardHook | BackwardHook))
        && matches!(after.get(level), Some(Begin | ForwardHook | BackwardHook))
}

/// Works out which beams to draw over a group.
///
/// `beams` holds the written levels of each stem, empty where there are none.
///
/// Level zero always spans the whole group. Deeper levels only cover the runs
/// of notes short enough to need them, parted where they are written as broken,
/// and a run of one becomes a hook.
pub fn segments(stems: &[Stem], beams: &[&[BeamAction]]) -> Vec<Segment> {
    let mut segments = Vec::new();
    if stems.len() < 2 {
        return segments;
    }
    let deepest = stems.iter().map(|stem| stem.levels).max().unwrap_or(1);
    let parted = |at: usize, level: u8| level > 0 && breaks(beams[at - 1], beams[at], level);

    for level in 0..deepest {
        let covers = |at: usize| stems.get(at).is_some_and(|stem| stem.levels > level);
        let mut start = 0;
        for index in (0..stems.len()).filter(|&at| covers(at)) {
            if index == 0 || !covers(index - 1) || parted(index, level) {
                start = index;
            }
            if covers(index + 1) && !parted(index + 1, level) {
                continue;
            }
            // A lone short note hooks towards the notes it is beamed with:
            // those ahead for the first of the group, and for the first after
            // a break at this level or an outer one, those behind otherwise.
            let hook = (start == index).then(|| {
                let opens = index == 0
                    || (index + 1 < stems.len() && (1..=level).any(|outer| parted(index, outer)));
                if opens { Hook::Forward } else { Hook::Backward }
            });
            segments.push(Segment {
                level,
                start,
                end: index,
                hook,
            });
        }
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eighths(count: usize) -> Voice {
        let mut voice = Voice::new(1);
        for _ in 0..count {
            voice.events.push(Event::Chord(Chord::single(
                Pitch::new(Step::B, 0, 4),
                Duration::new(NoteValue::Eighth),
            )));
        }
        voice
    }

    fn shapes(groups: &[Group]) -> Vec<usize> {
        groups.iter().map(|group| group.events.len()).collect()
    }

    #[test]
    fn an_additive_metre_beams_the_groups_it_writes() {
        let five = TimeSignature::grouped(vec![3, 2], 8);
        assert_eq!(shapes(&groups(&eighths(5), &five)), vec![3, 2]);

        // The same five eighths under an ungrouped 5/8 have no stated
        // grouping to follow, and 5 is not compound, so each is its own beat.
        let flat = TimeSignature::new(5, 8);
        assert!(groups(&eighths(5), &flat).is_empty());
    }

    #[test]
    fn a_bar_past_its_metre_still_breaks_somewhere() {
        // Nine eighths in 4/4 overflow by one: the four beats group in pairs
        // and the ninth stands alone rather than joining the last of them.
        assert_eq!(
            shapes(&groups(&eighths(9), &TimeSignature::new(4, 4))),
            vec![2, 2, 2, 2]
        );
        // Past a stated grouping the last group's length carries on, so two
        // eighths beyond 3+2/8 make a group of their own.
        assert_eq!(
            shapes(&groups(&eighths(7), &TimeSignature::grouped(vec![3, 2], 8))),
            vec![3, 2, 2]
        );
    }

    #[test]
    fn senza_misura_beams_nothing_by_the_beat() {
        assert!(groups(&eighths(4), &TimeSignature::Free).is_empty());
    }

    #[test]
    fn an_even_metre_still_groups_by_its_beat() {
        // Six eighths in 6/8 are two dotted beats; in 3/4 they are three.
        assert_eq!(
            shapes(&groups(&eighths(6), &TimeSignature::new(6, 8))),
            vec![3, 3]
        );
        assert_eq!(
            shapes(&groups(&eighths(6), &TimeSignature::new(3, 4))),
            vec![2, 2, 2]
        );
    }
    use otofu_model::{Chord, Duration, NoteValue, Pitch, Rest, Step, TupletRatio};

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

    /// Where a level group of up-stems puts its beam.
    fn level_beam_y(levels: u8) -> f32 {
        let stems = [stem(0.0, 0.0, levels), stem(4.0, 0.0, levels)];
        place(&stems, true, 3.5, 0.75, false).y0
    }

    #[test]
    fn a_stem_carrying_two_beams_is_as_long_as_one_carrying_one() {
        // Finale's sixteenth groups keep the plain minimum; only the third
        // beam asks for more.
        assert_eq!(level_beam_y(2), level_beam_y(1));
        // A whole space rather than the beam step itself: the third beam asks
        // for three quarters more, and the group then lands on the staff grid.
        assert_eq!(level_beam_y(1) - level_beam_y(3), 1.0);
    }

    #[test]
    fn the_deepest_stem_of_a_group_is_what_lifts_its_beam() {
        // A run of sixteenths with one thirty-second in it: the beam clears the
        // thirty-second's third beam, not the sixteenths' two.
        let mixed = [stem(0.0, 0.0, 2), stem(2.0, 0.0, 3), stem(4.0, 0.0, 2)];
        let shallow = [stem(0.0, 0.0, 2), stem(2.0, 0.0, 2), stem(4.0, 0.0, 2)];
        let beam_y = |stems: &[Stem]| place(stems, true, 3.5, 0.75, false).y0;
        assert_eq!(beam_y(&shallow) - beam_y(&mixed), 1.0);
    }

    /// How far the beam rises over the group, in staff spaces.
    fn rise_of(stems: &[Stem]) -> f32 {
        let line = place(stems, true, 3.5, 0.75, false);
        line.y_at(stems.last().unwrap().x) - line.y_at(stems[0].x)
    }

    #[test]
    fn a_beam_rises_half_a_space_however_far_the_notes_go() {
        // A second and two octaves, which any table would separate and the
        // reference does not.
        assert_eq!(rise_of(&[stem(0.0, 0.0, 1), stem(4.0, -0.5, 1)]), -0.5);
        assert_eq!(rise_of(&[stem(0.0, 0.0, 1), stem(4.0, -7.0, 1)]), -0.5);
        // Downwards is the same rule with the other sign.
        assert_eq!(rise_of(&[stem(0.0, 0.0, 1), stem(4.0, 3.0, 1)]), 0.5);
        // Level notes leave the beam level.
        assert_eq!(rise_of(&[stem(0.0, 0.0, 1), stem(4.0, 0.0, 1)]), 0.0);
    }

    #[test]
    fn a_beam_lands_on_the_staffs_own_grid() {
        // A stem length that is not a whole number of half spaces, so the beam
        // would otherwise stop a quarter of the way through a space.
        let level = [stem(0.0, 0.0, 1), stem(4.0, 0.0, 1)];
        // Nearer the grid line it came from than the one it goes to, so
        // rounding to whichever is closest would shorten the stem.
        let line = place(&level, true, 3.6, 0.75, false);
        assert_eq!(line.y0, -4.0, "an up-stem group moves away from the notes");
        let line = place(&level, false, 3.6, 0.75, false);
        assert_eq!(line.y0, 4.0, "and a down-stem group the other way");
        // A length already on the grid is left alone.
        assert_eq!(place(&level, true, 3.5, 0.75, false).y0, -3.5);
    }

    #[test]
    fn a_group_that_turns_around_inside_itself_is_drawn_flat() {
        // Out and back: the middle note is above both ends, so no slant
        // describes where the music goes.
        let arch = [stem(0.0, 0.0, 1), stem(2.0, -3.0, 1), stem(4.0, -1.0, 1)];
        assert_eq!(rise_of(&arch), 0.0);
        // The same three notes in order still slant.
        let climb = [stem(0.0, 0.0, 1), stem(2.0, -1.0, 1), stem(4.0, -3.0, 1)];
        assert_eq!(rise_of(&climb), -0.5);
        // A note level with an outer one is inside the pair, not outside it.
        let repeats = [stem(0.0, 0.0, 1), stem(2.0, 0.0, 1), stem(4.0, -2.0, 1)];
        assert_eq!(rise_of(&repeats), -0.5);
    }

    #[test]
    fn simple_metre_beams_within_the_beat() {
        let voice = voice(vec![chord(NoteValue::Eighth); 8]);
        let groups = groups(&voice, &TimeSignature::new(4, 4));
        assert_eq!(groups.len(), 4);
        assert!(groups.iter().all(|group| group.events.len() == 2));
    }

    #[test]
    fn a_tuplet_over_two_beats_is_one_group() {
        let mut events = vec![chord(NoteValue::Eighth); 5];
        for (index, event) in events.iter_mut().enumerate() {
            let Event::Chord(chord) = event else {
                unreachable!()
            };
            chord.duration = chord.duration.with_tuplet(TupletRatio::new(5, 4));
            chord.tuplet_start = index == 0;
            chord.tuplet_stop = index == 4;
        }
        events.extend(vec![chord(NoteValue::Eighth); 4]);
        let groups = groups(&voice(events), &TimeSignature::new(4, 4));
        let shapes: Vec<_> = groups.into_iter().map(|group| group.events).collect();
        assert_eq!(shapes, [vec![0, 1, 2, 3, 4], vec![5, 6], vec![7, 8]]);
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

    /// A voice spelled a token for each event: `b`egin, `c`ontinue, `e`nd or
    /// `-` for no marker on an eighth, `h` before it for a hidden chord, and
    /// `r`, `q` or `s` for a rest, a hidden one or a spacer.
    fn spelled(spec: &str) -> Voice {
        let events = spec
            .split(' ')
            .map(|token| match token {
                "r" => rest(NoteValue::Eighth),
                "q" => {
                    let mut hidden = Rest::new(Duration::new(NoteValue::Eighth));
                    hidden.visible = false;
                    Event::Rest(hidden)
                }
                "s" => Event::Rest(Rest::spacer(Duration::new(NoteValue::Eighth))),
                token => {
                    let mut event = chord(NoteValue::Eighth);
                    if let Event::Chord(chord) = &mut event {
                        chord.notes[0].visible = !token.starts_with('h');
                        chord.beams = match token.trim_start_matches('h') {
                            "b" => vec![BeamAction::Begin],
                            "c" => vec![BeamAction::Continue],
                            "e" => vec![BeamAction::End],
                            _ => Vec::new(),
                        };
                    }
                    event
                }
            })
            .collect();
        voice(events)
    }

    fn written_shapes(spec: &str) -> Vec<Vec<usize>> {
        groups(&spelled(spec), &TimeSignature::new(4, 4))
            .into_iter()
            .map(|group| group.events)
            .collect()
    }

    #[test]
    fn beam_over_rests_one_written_group_runs_past_them() {
        assert_eq!(written_shapes("b r c r r e"), [[0, 2, 5]]);
        // A hidden rest and a spacer are rests all the same.
        assert_eq!(written_shapes("b q s e"), [[0, 3]]);
        // Before any mark there is nothing for a rest to carry.
        assert_eq!(written_shapes("r b r e r"), [[1, 3]]);
    }

    #[test]
    fn beam_over_rests_stops_where_the_levels_say() {
        assert_eq!(written_shapes("b r e r b r e"), [[0, 2], [4, 6]]);
        // A chord without a marker ends it, and so does a hidden one.
        assert_eq!(written_shapes("b r c r - r c r e"), [[0, 2], [6, 8]]);
        assert_eq!(written_shapes("b r c r hc r c r e"), [[0, 2], [6, 8]]);
    }

    #[test]
    fn beam_over_rests_marks_that_never_close_end_at_the_last_marked_chord() {
        assert_eq!(written_shapes("b r c r r"), [[0, 2]]);
        assert!(written_shapes("b r r").is_empty());
    }

    #[test]
    fn a_hidden_chord_breaks_the_metrical_group() {
        let mut events = vec![chord(NoteValue::Sixteenth); 4];
        let Event::Chord(hidden) = &mut events[1] else {
            unreachable!()
        };
        hidden.notes[0].visible = false;
        let groups = groups(&voice(events), &TimeSignature::new(4, 4));
        assert_eq!(
            groups.len(),
            1,
            "the two chords after the hidden one still beam together"
        );
        assert_eq!(groups[0].events, vec![2, 3]);
    }

    #[test]
    fn a_hidden_chord_breaks_a_written_beam_even_when_marked_continue() {
        // The source still wrote `Continue` across it — a hidden chord never
        // joins a beam whatever the markers say, since it is drawn with no
        // stem to hang one from.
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
        let Event::Chord(hidden) = &mut events[2] else {
            unreachable!()
        };
        hidden.notes[0].visible = false;
        let groups = groups(&voice(events), &TimeSignature::new(4, 4));
        assert_eq!(
            groups.len(),
            1,
            "only the run before the hidden chord is long enough to beam"
        );
        assert_eq!(groups[0].events, vec![0, 1]);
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
        let line = place(&stems, true, 3.5, 0.75, false);
        let rise = line.y_at(6.0) - line.y_at(0.0);
        assert_eq!(
            rise, -SLOPE_RISE,
            "the notes rise four spaces and the beam half of one"
        );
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
        let segments = segments(&stems, &[Default::default(); 3]);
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
    fn a_beam_between_staves_hangs_from_the_up_stems_and_slants_towards_the_last_note() {
        // Down-stems never constrain it: the up-stem keeps its normal length,
        // the down-stem is stretched to meet the beam.
        let stems = [stem(0.0, 10.0, 1), stem(4.0, 0.0, 1)];
        let line = place_between(&stems, &[true, false], 3.5, 0.75, 0.5, 100.0, false);
        assert_eq!(line.y0, 6.5);
        assert_eq!(line.slope, -0.25);
        assert!(line.y_at(4.0) - 0.0 > 3.5, "the down-stem is stretched");
    }

    #[test]
    fn a_beam_between_staves_with_room_to_spare_shortens_neither_stem() {
        // Twenty spaces apart is far more than either stem asks for, and the
        // up stem carries a third beam, so it needs `min_stem` plus one more
        // `beam_step`; both come out with room left over.
        let stems = [stem(0.0, 20.0, 3), stem(4.0, 0.0, 1)];
        let line = place_between(&stems, &[true, false], 3.5, 0.75, 0.5, 100.0, false);
        assert!(20.0 - line.y0 >= 4.25, "the up-stem is not shortened");
        assert!(
            line.y_at(4.0) - 0.0 >= 3.5,
            "the down-stem is not shortened"
        );
    }

    #[test]
    fn a_beam_between_staves_that_sit_close_settles_midway_and_shortens_both_stems() {
        // The up-stem would hang the beam above where the down-stem's normal
        // length reaches, so the beam splits the difference.
        let stems = [stem(0.0, 5.0, 1), stem(4.0, 4.0, 1)];
        let line = place_between(&stems, &[true, false], 3.5, 0.75, 0.5, 100.0, false);
        assert_eq!(line.slope, -0.25);
        assert_eq!(line.y0, 5.0);
        assert!((line.y0 - 5.0).abs() < 3.5, "the up-stem comes out short");
        assert!(
            (line.y_at(4.0) - 4.0).abs() < 3.5,
            "the down-stem comes out short"
        );
    }

    #[test]
    fn a_beam_between_staves_keeps_clear_of_the_lower_staff() {
        let stems = [stem(0.0, 10.0, 1), stem(4.0, 0.0, 1)];
        let line = place_between(&stems, &[true, false], 3.5, 0.75, 0.5, 8.0, false);
        // The beam's lower edge ends up 2.5 above the staff top, which is
        // higher than the up-stem alone would put it but no higher than the
        // down-stem's normal length.
        assert_eq!(line.y0, 5.0);
        assert!(line.y0.max(line.y_at(4.0)) + 0.5 <= 8.0 - 2.5 + 1e-4);
    }

    #[test]
    fn a_rising_beam_between_staves_keeps_its_low_end_clear_of_the_lower_staff() {
        // The beam slants down to the up-stem at the right, so it is that end
        // the margin above the lower staff is kept at.
        let stems = [stem(0.0, 0.0, 1), stem(4.0, 10.0, 1)];
        let line = place_between(&stems, &[false, true], 3.5, 0.75, 0.5, 9.0, false);
        assert_eq!(line.slope, 0.25);
        assert!((line.y_at(4.0) + 0.5 - (9.0 - 2.5)).abs() < 1e-4);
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
        let segments = segments(&stems, &[Default::default(); 2]);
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

    /// A stem for each number of beams given, a space apart.
    fn stems(levels: &[u8]) -> Vec<Stem> {
        levels
            .iter()
            .enumerate()
            .map(|(at, &levels)| Stem {
                x: at as f32,
                reference_y: 0.0,
                levels,
            })
            .collect()
    }

    /// The written levels of each stem, a letter for each: `b`egin,
    /// `c`ontinue, `e`nd, `f`orward and bac`k`ward hook.
    fn written(chords: &str) -> Vec<Vec<BeamAction>> {
        chords
            .split(' ')
            .map(|chord| {
                chord
                    .chars()
                    .map(|letter| match letter {
                        'b' => BeamAction::Begin,
                        'c' => BeamAction::Continue,
                        'e' => BeamAction::End,
                        'f' => BeamAction::ForwardHook,
                        'k' => BeamAction::BackwardHook,
                        _ => unreachable!(),
                    })
                    .collect()
            })
            .collect()
    }

    /// Each drawn beam as its level, first and last stem, and stub direction.
    fn beams_of(levels: &[u8], chords: &str) -> Vec<(u8, usize, usize, Option<Hook>)> {
        let written = written(chords);
        assert_eq!(written.len(), levels.len(), "{chords}");
        let written: Vec<&[BeamAction]> = written.iter().map(Vec::as_slice).collect();
        segments(&stems(levels), &written)
            .into_iter()
            .map(|beam| (beam.level, beam.start, beam.end, beam.hook))
            .collect()
    }

    fn unwritten(levels: &[u8]) -> Vec<(u8, usize, usize, Option<Hook>)> {
        let written: Vec<&[BeamAction]> = vec![&[]; levels.len()];
        segments(&stems(levels), &written)
            .into_iter()
            .map(|beam| (beam.level, beam.start, beam.end, beam.hook))
            .collect()
    }

    #[test]
    fn a_secondary_break_parts_only_the_inner_beams() {
        // Sixteenths broken in the middle, also where the second half is
        // written as two hooks side by side.
        assert_eq!(
            beams_of(&[2; 4], "bb ce cb ee"),
            [(0, 0, 3, None), (1, 0, 1, None), (1, 2, 3, None)]
        );
        // The outermost level written as ended and begun again parts nothing
        // here: it is what a group is made of.
        assert_eq!(
            beams_of(&[2; 4], "bb ee bb ee"),
            [(0, 0, 3, None), (1, 0, 1, None), (1, 2, 3, None)]
        );
        // Thirty-seconds: the level written as broken is the one that parts.
        assert_eq!(
            beams_of(&[3; 4], "bbb ceb cbb eee"),
            [
                (0, 0, 3, None),
                (1, 0, 1, None),
                (1, 2, 3, None),
                (2, 0, 3, None)
            ]
        );
        assert_eq!(
            beams_of(&[3; 4], "bbb cce ccb eee"),
            [
                (0, 0, 3, None),
                (1, 0, 3, None),
                (2, 0, 1, None),
                (2, 2, 3, None)
            ]
        );
    }

    #[test]
    fn a_secondary_break_needs_both_sides_to_say_so() {
        for chords in [
            // One side says the level stops or starts and the other does not.
            "bb ce cc ee",
            "bb cc cb ee",
            // One side leaves the level out, or a file writes the first alone.
            "bb ce c ee",
            "bb c cb ee",
            "b c c e",
            // A level that is begun and never ended.
            "bb cb cc ee",
            "bb cb cb eb",
            // A hook in the middle of a beam that runs on.
            "bb cf cc ee",
            "bb ck cc ee",
        ] {
            assert_eq!(beams_of(&[2; 4], chords), unwritten(&[2; 4]), "{chords}");
        }
    }

    #[test]
    fn a_stub_after_a_secondary_break_points_away_from_it() {
        use Hook::{Backward, Forward};
        let inner = |levels: &[u8], chords: &str| -> Vec<(u8, usize, usize, Option<Hook>)> {
            let mut beams = beams_of(levels, chords);
            beams.retain(|beam| beam.0 > 0);
            beams
        };
        // Before the second note: the first of the group points into it.
        assert_eq!(
            inner(&[2; 4], "be cb cc ee"),
            [(1, 0, 0, Some(Forward)), (1, 1, 3, None)]
        );
        // Before the last note, which has nothing ahead to point at.
        assert_eq!(
            inner(&[2; 4], "bb cc ce eb"),
            [(1, 0, 2, None), (1, 3, 3, Some(Backward))]
        );
        // Between an eighth and the break a stub points back as ever.
        assert_eq!(
            inner(&[1, 2, 2, 2], "b ce cb ee"),
            [(1, 1, 1, Some(Backward)), (1, 2, 3, None)]
        );
        // After the break it points ahead, at the eighth.
        assert_eq!(
            inner(&[2, 2, 2, 1], "bb ce cb e"),
            [(1, 0, 1, None), (1, 2, 2, Some(Forward))]
        );
        // So does a deeper stub where only an outer level is broken: its
        // neighbour behind has no beam of that depth to say anything about.
        assert_eq!(
            inner(&[2, 2, 3, 2], "bb ce cbf ee"),
            [(1, 0, 1, None), (1, 2, 3, None), (2, 2, 2, Some(Forward)),]
        );
    }

    #[test]
    fn a_flat_beam_keeps_the_shortest_stem() {
        let stems = [stem(0.0, 4.0, 1), stem(3.0, 2.0, 1), stem(6.0, 0.0, 1)];
        for up in [true, false] {
            let sloped = place(&stems, up, 3.5, 0.75, false);
            assert!(sloped.slope != 0.0);
            let line = place(&stems, up, 3.5, 0.75, true);
            assert_eq!(line.slope, 0.0);
            // The note nearest the beam has the plain stem, the others longer.
            assert_eq!(line.y0, if up { -3.5 } else { 7.5 });
        }
    }
}
