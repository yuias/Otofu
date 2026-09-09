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

use crate::layout::{MeasureLayout, PageLayout, StaffLayout};
use crate::staffpos::{self, STAFF_LINES};

/// How far above and below a staff a click still belongs to it.
///
/// Ledger lines reach further than this, but two spaces is where one staff's
/// music stops looking like its neighbour's. Between two staves of a grand
/// staff the nearer one wins whatever this is.
const REACH: f32 = 2.0;

/// A place in the music, with no note there yet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// Index of the part, and of the staff within it.
    pub part: usize,
    pub staff: usize,
    /// Index of the measure within that staff.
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
    let (index, measure) = staff
        .measures
        .iter()
        .enumerate()
        .find(|(_, measure)| (measure.left..measure.right).contains(&point.x))?;
    let (before, after, across) = moment(measure, point.x);
    Some(Spot {
        part: staff.part,
        staff: staff.staff,
        measure: index,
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

/// The moments either side of an `x` within a measure.
fn moment(measure: &MeasureLayout, x: f32) -> (Beats, Beats, f32) {
    let Some(first) = measure.columns.first() else {
        // Nothing sounds here, so the whole measure is one gap.
        return (Beats::default(), measure.length, 0.0);
    };
    if x <= first.x {
        return (first.onset, first.onset, 0.0);
    }
    for pair in measure.columns.windows(2) {
        let (left, right) = (pair[0], pair[1]);
        if x < right.x {
            return (left.onset, right.onset, across(left.x, right.x, x));
        }
    }
    // At or past the last moment, the rest of the measure is one gap and the
    // barline is where it ends. A point exactly on that moment opens the gap
    // with nothing across it, as every other moment does.
    let last = *measure.columns.last().expect("there is a first");
    (
        last.onset,
        measure.length.max(last.onset),
        across(last.x, measure.right, x),
    )
}

fn across(from: f32, to: f32, x: f32) -> f32 {
    if to <= from {
        return 0.0;
    }
    ((x - from) / (to - from)).clamp(0.0, 1.0)
}
