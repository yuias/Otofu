//! Where in the music a point on an empty staff falls.
//!
//! The other half of a click. [`hit`](crate::hit) answers what a point landed
//! on, which needs there to be something there; this answers where a point is,
//! which is what putting a note somewhere needs and what nothing on the page
//! records.
//!
//! # Why an interval and not a beat
//!
//! The engraver spaces a measure by walking its moments and giving each an
//! `x`, so going the other way is that function's inverse. It is only an
//! inverse where the spacing curve is what decided the gap. It often is not:
//! two notes crowded by their accidentals stand as far apart as the ink needs,
//! and no duration put them there. Reading a beat out of such a gap would be
//! inventing one.
//!
//! So the answer is the two moments the point fell between and how far across
//! it fell. What to do with that is the editor's: it knows the duration being
//! entered and can round to it, which is what a user means by clicking a
//! little to the left of a note.

use otofu_drawlist::Point;
use otofu_model::Beats;
use serde::{Deserialize, Serialize};

use crate::layout::{Column, MeasureLayout, PageLayout, StaffLayout};
use crate::staffpos::{self, STAFF_LINES};

/// How far above and below a staff a point still belongs to it: as far as the
/// notes that take up to five ledger lines, which is about as far as notes are
/// ordinarily written (C7 over a treble staff). Where two staves both reach a
/// point the nearer one wins, so neither takes anything past the middle of the
/// gap between them.
const REACH: f32 = 5.5;

/// A place in the music, with no note there yet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// Index of the part, and of the staff within it.
    ///
    /// Both index the score, not the page: engraving a few parts of a large
    /// score still names each staff by where it sits in the score itself.
    pub part: usize,
    pub staff: usize,
    /// Index of the measure within the score. Over a gathered multi-measure rest
    /// it is the first measure the rest stands for.
    pub measure: usize,
    /// Diatonic steps up from the bottom staff line. Reading it as a pitch
    /// needs the clef in force, which is a fact about the score.
    pub position: i32,
    /// The moment at or before the point, and the moment after it.
    ///
    /// A point exactly on a moment opens the gap that follows it, with
    /// `across` at zero, so reading `before + across * (after - before)` gives
    /// that moment back. Before the first moment both are the first; past the
    /// last, `after` is where the measure ends.
    pub before: Beats,
    pub after: Beats,
    /// How far across that gap the point fell, from zero to one. Zero where
    /// the two moments are the same.
    pub across: f32,
}

/// Where `point` falls on `page`, or `None` where it is off the music.
pub fn spot(page: &PageLayout, point: Point) -> Option<Spot> {
    let staff = page
        .systems
        .iter()
        .flat_map(|system| system.staves.iter())
        .filter(|staff| within(staff, point.y))
        .min_by(|a, b| nearness(a, point.y).total_cmp(&nearness(b, point.y)))?;
    let measure = staff
        .measures
        .iter()
        .find(|measure| (measure.left..measure.right).contains(&point.x))?;
    let (before, after, across) = moment(measure, point.x);
    Some(Spot {
        part: staff.part,
        staff: staff.staff,
        measure: measure.index,
        position: position(staff, point.y),
        before,
        after,
        across,
    })
}

/// How far a staff's own five lines span.
const SPAN: f32 = (STAFF_LINES - 1) as f32;

fn within(staff: &StaffLayout, y: f32) -> bool {
    (staff.top - REACH..=staff.top + SPAN + REACH).contains(&y)
}

fn nearness(staff: &StaffLayout, y: f32) -> f32 {
    (y - (staff.top + SPAN * 0.5)).abs()
}

/// The staff position a point sits at, rounded to the nearest line or space.
///
/// Rounded rather than cut off: a click a little under a line means that line,
/// and cutting off would answer the space beneath it.
fn position(staff: &StaffLayout, y: f32) -> i32 {
    staffpos::TOP_POSITION - (2.0 * (y - staff.top)).round() as i32
}

/// The moments of a measure, and where the last gap of the bar runs out.
fn moments(measure: &MeasureLayout) -> (&[Column], f32) {
    // A column at the measure's end is where the bar stops rather than a
    // moment within it: an empty bar is given one so that it has a width, and
    // a multi-measure rest so that it stretches. Columns are in onset order,
    // so the moments are what comes before it.
    let end = measure
        .columns
        .iter()
        .position(|column| column.onset >= measure.length);
    let moments = match end {
        Some(at) => &measure.columns[..at],
        None => &measure.columns[..],
    };
    // The end column stands where a note would if one were written there;
    // failing that it is the barline, which is the padding further out than
    // any note reaches.
    let edge = end.map_or(measure.right, |at| measure.columns[at].x);
    (moments, edge)
}

/// The moments either side of an `x` within a measure.
fn moment(measure: &MeasureLayout, x: f32) -> (Beats, Beats, f32) {
    let (moments, edge) = moments(measure);

    let Some(first) = moments.first() else {
        // Nothing sounds here, so the whole bar is one gap. Reading a point in
        // it proportionally is honest for once: there is no ink to have pushed
        // anything anywhere, so the spacing across an empty bar is even.
        return (
            Beats::default(),
            measure.length,
            across(edge, measure.right, x),
        );
    };
    if x <= first.x {
        return (first.onset, first.onset, 0.0);
    }
    for pair in moments.windows(2) {
        let (left, right) = (pair[0], pair[1]);
        if x < right.x {
            return (left.onset, right.onset, across(left.x, right.x, x));
        }
    }
    // At or past the last moment, the rest of the measure is one gap. A point
    // exactly on that moment opens the gap with nothing across it, as every
    // other moment does.
    let last = *moments.last().expect("there is a first");
    (
        last.onset,
        measure.length.max(last.onset),
        across(last.x, edge, x),
    )
}

/// Where `onset` stands on the page: the way back from [`moment`], through the
/// same columns.
///
/// Between two moments it is proportional to time, which is a guess the page
/// does not contradict: crowded notes stand where their ink needs them, but a
/// line moving across the gap still never goes back. `length` is where the
/// bar's last gap ends, the measure's own for one bar and a multiple of it for
/// a gathered rest, whose one column pair stretches across all of its bars.
/// Before the first moment it stands at that moment, and past `length` at the
/// end of the bar.
pub fn x_at(measure: &MeasureLayout, onset: Beats, length: Beats) -> f32 {
    let (moments, edge) = moments(measure);
    let Some(first) = moments.first() else {
        return measure.left + (edge - measure.left) * share(Beats::default(), length, onset);
    };
    if onset <= first.onset {
        return first.x;
    }
    // Clamped to the segment's far end, which rounding may overshoot by a
    // step and so make the line go back at the next segment.
    let along = |from: Column, to_x: f32, to: Beats| {
        (from.x + (to_x - from.x) * share(from.onset, to, onset)).min(to_x.max(from.x))
    };
    for pair in moments.windows(2) {
        if onset < pair[1].onset {
            return along(pair[0], pair[1].x, pair[1].onset);
        }
    }
    let last = *moments.last().expect("there is a first");
    along(last, edge, length.max(last.onset))
}

/// How far `onset` is from `from` to `to`, from zero to one. Worked out in
/// floats since the difference of two odd fractions may not fit an integer.
fn share(from: Beats, to: Beats, onset: Beats) -> f32 {
    let value = |beats: Beats| *beats.numer() as f32 / *beats.denom() as f32;
    let span = value(to) - value(from);
    if span <= 0.0 {
        return 1.0;
    }
    ((value(onset) - value(from)) / span).clamp(0.0, 1.0)
}

fn across(from: f32, to: f32, x: f32) -> f32 {
    if to <= from {
        return 0.0;
    }
    ((x - from) / (to - from)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::SystemLayout;
    use otofu_drawlist::PageSize;

    /// A page of one-bar systems with their top lines at `tops`, each staff
    /// named by its place in them.
    fn page(tops: &[f32]) -> PageLayout {
        let system = |(staff, &top): (usize, &f32)| SystemLayout {
            staves: vec![StaffLayout {
                staff,
                top,
                measures: vec![MeasureLayout {
                    right: 40.0,
                    length: Beats::from_integer(1),
                    ..MeasureLayout::default()
                }],
                ..StaffLayout::default()
            }],
            ..SystemLayout::default()
        };
        PageLayout {
            size: PageSize::new(210.0, 297.0),
            staff_space_mm: 1.75,
            marks: Vec::new(),
            systems: tops.iter().enumerate().map(system).collect(),
        }
    }

    /// The staff and position `y` falls on.
    fn reached(page: &PageLayout, y: f32) -> Option<(usize, i32)> {
        spot(page, Point::new(10.0, y)).map(|spot| (spot.staff, spot.position))
    }

    #[test]
    fn a_staff_reaches_notes_with_five_ledger_lines_and_no_further() {
        let page = page(&[20.0]);
        // Above the top line at 20, and below the bottom line at 24.
        assert_eq!(reached(&page, 15.0), Some((0, 18)));
        assert_eq!(reached(&page, 14.5), Some((0, 19)));
        assert_eq!(reached(&page, 14.25), None);
        assert_eq!(reached(&page, 29.0), Some((0, -10)));
        assert_eq!(reached(&page, 29.5), Some((0, -11)));
        assert_eq!(reached(&page, 29.75), None);
    }

    #[test]
    fn between_two_staves_the_nearer_one_is_reached() {
        // Ten spaces apart, the middle of the gap at 29.
        let close = page(&[20.0, 34.0]);
        assert_eq!(reached(&close, 28.9), Some((0, -10)));
        assert_eq!(reached(&close, 29.1), Some((1, 18)));
        // Too far apart for either to reach the middle.
        let apart = page(&[20.0, 50.0]);
        assert_eq!(reached(&apart, 37.0), None);
    }
}
