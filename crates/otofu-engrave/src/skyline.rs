//! A system's ink seen from above and from below, column by column.
//!
//! Two systems stacked on a page only have to clear each other where their ink
//! stands over the same part of the line: a low bass note at the start of one
//! system and a hairpin near the end of the next do not meet. Measuring the
//! whole vertical extent of each system, as a single pair of numbers, makes
//! them stack anyway. A skyline keeps one pair of numbers per column of the
//! page instead.

use otofu_drawlist::{PathCommand, Point};

use crate::layout::{Mark, MarkKind, SystemLayout, TextMark};
use crate::metrics::Metrics;

/// Width of one skyline column, in staff spaces.
pub(crate) const SKYLINE_COLUMN: f32 = 0.5;

/// How far every piece of ink is widened sideways before it is mapped to
/// columns, so that ink a little apart sideways still has to clear vertically
/// while ink further apart may interleave. Finale lets a stem stand 0.44
/// spaces beside a beam it rises past; with two paddings and a column's width
/// that only fits at this value.
const SIDE_PADDING: f32 = 0.2;

/// Steps a curve is cut into. Eight chords follow a note's slur closely enough
/// that the skyline never reaches above or below the curve by more than the
/// stroke does, and never beyond the control points `system_extent` uses.
const CURVE_STEPS: usize = 8;

/// A system's ink seen from above and from below, one value per column of
/// the page (column `c` covers page x `[c, c + 1) * SKYLINE_COLUMN`), relative
/// to the system's first staff's top line.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Skyline {
    /// Topmost ink per column; `f32::INFINITY` where the column has none.
    pub top: Vec<f32>,
    /// Bottommost ink per column; `f32::NEG_INFINITY` where it has none.
    pub bottom: Vec<f32>,
}

impl Skyline {
    /// A skyline of `columns` columns with no ink in any.
    pub(crate) fn new(columns: usize) -> Self {
        Self {
            top: vec![f32::INFINITY; columns],
            bottom: vec![f32::NEG_INFINITY; columns],
        }
    }

    /// Records ink over page x `[left, right]` and y `[high, low]`, widened
    /// sideways by [`SIDE_PADDING`]. Columns past either edge of the page take
    /// the ink of the edge column, so ink hanging over the margin still counts.
    pub(crate) fn cover(&mut self, left: f32, right: f32, high: f32, low: f32) {
        let Some(last) = self.top.len().checked_sub(1) else {
            return;
        };
        let column = |x: f32| (x / SKYLINE_COLUMN).floor().clamp(0.0, last as f32) as usize;
        for c in column(left - SIDE_PADDING)..=column(right + SIDE_PADDING) {
            self.top[c] = self.top[c].min(high);
            self.bottom[c] = self.bottom[c].max(low);
        }
    }

    /// Records a stroked segment. A segment narrower than one column is one
    /// piece of ink; a longer one is covered column by column, each column
    /// taking the heights the segment has within it, so that a long slope does
    /// not claim the whole of its height over its whole length.
    fn cover_segment(&mut self, from: Point, to: Point, thickness: f32) {
        let half = thickness * 0.5;
        let (from, to) = if from.x <= to.x {
            (from, to)
        } else {
            (to, from)
        };
        if to.x - from.x <= SKYLINE_COLUMN {
            self.cover(
                from.x - half,
                to.x + half,
                from.y.min(to.y) - half,
                from.y.max(to.y) + half,
            );
            return;
        }
        let height_at = |x: f32| from.y + (to.y - from.y) * (x - from.x) / (to.x - from.x);
        // Columns past the page's edges add nothing `cover` would not clamp
        // to anyway, and bounding the walk keeps a stray far-off line cheap.
        let columns = self.top.len() as f32;
        let first = (from.x / SKYLINE_COLUMN).floor().max(-1.0) as i64;
        let last = (to.x / SKYLINE_COLUMN).floor().min(columns) as i64;
        for c in first..=last {
            let left = (c as f32 * SKYLINE_COLUMN).max(from.x);
            let right = ((c + 1) as f32 * SKYLINE_COLUMN).min(to.x);
            if left > right {
                continue;
            }
            let (a, b) = (height_at(left), height_at(right));
            self.cover(left, right, a.min(b) - half, a.max(b) + half);
        }
    }

    /// Records the ink of one mark. Text is covered down to its baseline or
    /// to its descenders, as `depth` says; width and alignment come from the
    /// hit box either way.
    pub(crate) fn add_mark(&mut self, mark: &Mark, metrics: &Metrics, depth: TextDepth) {
        match &mark.kind {
            MarkKind::Glyph(glyph) => {
                let rect = crate::hit::glyph_bounds(glyph, metrics);
                self.cover(rect.left, rect.right, rect.top, rect.bottom);
            }
            MarkKind::Line(line) => self.cover_segment(line.from, line.to, line.thickness),
            MarkKind::Path(shape) => {
                let thickness = shape.stroke.unwrap_or(0.0);
                cover_path(self, &shape.path.commands, thickness);
            }
            MarkKind::Text(text) => {
                let rect = crate::hit::bounds(mark, metrics);
                let low = match depth {
                    TextDepth::Descent => rect.bottom,
                    TextDepth::Ink => text_ink_bottom(text, metrics),
                };
                self.cover(rect.left, rect.right, text.position.y - text.size, low);
            }
        }
    }

    /// Topmost ink of `self` over the columns where `footprint` has ink;
    /// `None` where they share no column.
    pub(crate) fn highest_where(&self, footprint: &Skyline) -> Option<f32> {
        self.shared_columns(footprint)
            .map(|c| self.top[c])
            .reduce(f32::min)
    }

    /// Bottommost ink of `self` over the columns where `footprint` has ink;
    /// `None` where they share no column.
    pub(crate) fn lowest_where(&self, footprint: &Skyline) -> Option<f32> {
        self.shared_columns(footprint)
            .map(|c| self.bottom[c])
            .reduce(f32::max)
    }

    /// Whether some column holds ink in both.
    pub(crate) fn shares_a_column(&self, other: &Skyline) -> bool {
        self.shared_columns(other).next().is_some()
    }

    /// The columns where both skylines have ink.
    fn shared_columns<'a>(&'a self, other: &'a Skyline) -> impl Iterator<Item = usize> + 'a {
        self.top
            .iter()
            .zip(&other.top)
            .enumerate()
            .filter(|(_, (mine, theirs))| mine.is_finite() && theirs.is_finite())
            .map(|(column, _)| column)
    }
}

/// The page y the glyphs of `text` actually reach below its baseline
/// (`TextMetrics::ink_descent_in`, in cap heights, times the text size).
pub(crate) fn text_ink_bottom(text: &TextMark, metrics: &Metrics) -> f32 {
    let hang = metrics.text.ink_descent_in(
        text.family.as_deref(),
        &text.content,
        text.style.italic,
        text.style.bold,
    );
    text.position.y + text.size * hang
}

/// How far a line of text reaches below its baseline in a skyline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextDepth {
    /// To the descenders, as `hit::bounds` and so `mark_extent` measure it:
    /// needs between the staves of one system, which must agree with row
    /// placement. The one exception is a staff's intrusion into the next, which
    /// reads a verse by its ink (see `boundary_ink_needs`).
    Descent,
    /// To the lowest ink of the glyphs actually set, as the clearance a
    /// lyric needs from the staff beneath it, and as stacking systems reads
    /// it (agreeing with `system_extent`): a line with no descender reaches
    /// no lower than its baseline. Never deeper than `Descent`.
    Ink,
}

/// The skyline of `system` (drawn at the origin, as `emit_system` returns
/// it) over `columns` columns. Every mark in `system.marks()` counts.
///
/// How far each mark reaches vertically is never more than the system's whole
/// extent reaches, so a skyline can only ask for less room than the extent
/// does: glyphs use their rotated box, text its line box without descent, and
/// curves the points they pass through, which lie inside their control points.
pub(crate) fn system_skyline(system: &SystemLayout, metrics: &Metrics, columns: usize) -> Skyline {
    marks_skyline(system.marks(), metrics, columns, TextDepth::Ink)
}

/// The skyline of `marks` over `columns` columns, with text reaching as far
/// below its baseline as `depth` says.
pub(crate) fn marks_skyline<'a>(
    marks: impl IntoIterator<Item = &'a Mark>,
    metrics: &Metrics,
    columns: usize,
    depth: TextDepth,
) -> Skyline {
    let mut skyline = Skyline::new(columns);
    for mark in marks {
        skyline.add_mark(mark, metrics, depth);
    }
    skyline
}

/// Columns a skyline over a system reaching to page x `right` needs.
pub(crate) fn columns_to(right: f32) -> usize {
    (right.max(0.0) / SKYLINE_COLUMN).ceil() as usize + 2
}

/// Calls `chord` for every straight piece of `commands`, with each bezier
/// cut into `CURVE_STEPS` chords and a `Close` joined back to its start.
///
/// The points lie on the curve, so what they bound is the curve itself and
/// not the hull of its control points. Needs between staves and the placement
/// of rows both measure curves through this, so that they agree.
pub(crate) fn for_each_chord(commands: &[PathCommand], mut chord: impl FnMut(Point, Point)) {
    let mut start: Option<Point> = None;
    let mut current: Option<Point> = None;
    for command in commands {
        match *command {
            PathCommand::MoveTo(point) => {
                start = Some(point);
                current = Some(point);
            }
            PathCommand::LineTo(point) => {
                if let Some(from) = current {
                    chord(from, point);
                }
                current = Some(point);
            }
            PathCommand::QuadTo { control, to } => {
                if let Some(from) = current {
                    let mut previous = from;
                    for step in 1..=CURVE_STEPS {
                        let t = step as f32 / CURVE_STEPS as f32;
                        let u = 1.0 - t;
                        let point = Point::new(
                            u * u * from.x + 2.0 * u * t * control.x + t * t * to.x,
                            u * u * from.y + 2.0 * u * t * control.y + t * t * to.y,
                        );
                        chord(previous, point);
                        previous = point;
                    }
                }
                current = Some(to);
            }
            PathCommand::CubicTo {
                control1,
                control2,
                to,
            } => {
                if let Some(from) = current {
                    let mut previous = from;
                    for step in 1..=CURVE_STEPS {
                        let t = step as f32 / CURVE_STEPS as f32;
                        let u = 1.0 - t;
                        let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        let point = Point::new(
                            a * from.x + b * control1.x + c * control2.x + d * to.x,
                            a * from.y + b * control1.y + c * control2.y + d * to.y,
                        );
                        chord(previous, point);
                        previous = point;
                    }
                }
                current = Some(to);
            }
            PathCommand::Close => {
                if let Some(to) = start {
                    if let Some(from) = current {
                        chord(from, to);
                    }
                    current = Some(to);
                }
            }
        }
    }
}

/// Covers a path as the chords of its flattened outline, each stroked with
/// `thickness`. A filled path is covered by its outline alone, which is
/// where its extreme points are.
fn cover_path(skyline: &mut Skyline, commands: &[PathCommand], thickness: f32) {
    for_each_chord(commands, |from, to| {
        skyline.cover_segment(from, to, thickness);
    });
}

/// The least top-to-top distance at which no column's ink of `lower` comes
/// within `clearance` below `upper`'s ink in the same column:
/// `max_c(upper.bottom[c] + clearance - lower.top[c])` over columns where
/// both have ink; `f32::NEG_INFINITY` where none do.
pub(crate) fn skyline_clearance(upper: &Skyline, lower: &Skyline, clearance: f32) -> f32 {
    upper
        .bottom
        .iter()
        .zip(&lower.top)
        .filter(|(bottom, top)| bottom.is_finite() && top.is_finite())
        .map(|(bottom, top)| bottom + clearance - top)
        .fold(f32::NEG_INFINITY, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{LineMark, Mark, MarkRole, PathMark};
    use otofu_drawlist::Path;

    /// Loads Bravura, or `None` after explaining why the test is skipped.
    fn bravura() -> Option<otofu_font::SmuflFont> {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return None;
        };
        Some(
            otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
                panic!(
                    "found assets at {} but could not load them: {error}",
                    assets.display()
                )
            }),
        )
    }

    fn line(from: (f32, f32), to: (f32, f32), thickness: f32) -> Mark {
        LineMark {
            role: MarkRole::Stem,
            from: Point::new(from.0, from.1),
            to: Point::new(to.0, to.1),
            thickness,
        }
        .into()
    }

    fn system(marks: Vec<Mark>) -> SystemLayout {
        SystemLayout {
            left: 0.0,
            right: 100.0,
            staves: Vec::new(),
            marks,
        }
    }

    /// Skyline of a hand-built system, or `None` when there is no font to
    /// build the metrics from.
    fn skyline_of(marks: Vec<Mark>) -> Option<Skyline> {
        let font = bravura()?;
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        Some(system_skyline(&system(marks), &metrics, 260))
    }

    /// An upper system with a line at y 4 and a stem at x 10 hanging to y 12,
    /// against a lower one whose stem, at `stem_x`, reaches up to y -8 from a
    /// line at y 0.
    fn clearance_with_lower_stem_at(stem_x: f32) -> Option<f32> {
        let font = bravura()?;
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let upper = system(vec![
            line((0.0, 4.0), (100.0, 4.0), 0.0),
            line((10.0, 4.0), (10.0, 12.0), 0.0),
        ]);
        let lower = system(vec![
            line((0.0, 0.0), (100.0, 0.0), 0.0),
            line((stem_x, -8.0), (stem_x, 0.0), 0.0),
        ]);
        Some(skyline_clearance(
            &system_skyline(&upper, &metrics, 260),
            &system_skyline(&lower, &metrics, 260),
            1.0,
        ))
    }

    #[test]
    fn ink_in_different_columns_interleaves() {
        let Some(clearance) = clearance_with_lower_stem_at(50.0) else {
            return;
        };
        // The whole-extent distance would be 12 + 1 + 8 = 21.
        assert!((clearance - 13.0).abs() < 1e-4, "got {clearance}");
    }

    #[test]
    fn ink_closer_sideways_than_the_clearance_still_counts() {
        let Some(clearance) = clearance_with_lower_stem_at(10.4) else {
            return;
        };
        assert!((clearance - 21.0).abs() < 1e-4, "got {clearance}");
    }

    #[test]
    fn ink_further_sideways_than_the_clearance_interleaves() {
        let Some(clearance) = clearance_with_lower_stem_at(12.0) else {
            return;
        };
        assert!((clearance - 13.0).abs() < 1e-4, "got {clearance}");
    }

    #[test]
    fn systems_with_no_ink_in_common_columns_ask_for_nothing() {
        let Some(font) = bravura() else { return };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let upper = system(vec![line((0.0, 0.0), (5.0, 0.0), 0.0)]);
        let lower = system(vec![line((50.0, 0.0), (60.0, 0.0), 0.0)]);
        let clearance = skyline_clearance(
            &system_skyline(&upper, &metrics, 260),
            &system_skyline(&lower, &metrics, 260),
            1.0,
        );
        assert_eq!(clearance, f32::NEG_INFINITY);
    }

    #[test]
    fn a_sloped_line_is_covered_column_by_column() {
        let Some(skyline) = skyline_of(vec![line((0.0, 6.0), (20.0, 8.0), 0.0)]) else {
            return;
        };
        assert!(
            skyline.bottom[1] < 6.2,
            "column 1 reaches {}, the line is near 6 there",
            skyline.bottom[1]
        );
        let last = skyline
            .bottom
            .iter()
            .rposition(|bottom| bottom.is_finite())
            .expect("the line has ink");
        assert!(
            (skyline.bottom[last] - 8.0).abs() < 0.1,
            "last covered column reaches {}, the line ends at 8",
            skyline.bottom[last]
        );
    }

    #[test]
    fn a_curve_is_bounded_by_its_curve_not_its_control_points() {
        let mut path = Path::new();
        path.move_to(0.0, 0.0);
        path.cubic_to(5.0, 8.0, 15.0, 8.0, 20.0, 0.0);
        let mark: Mark = PathMark {
            role: MarkRole::Slur,
            path,
            stroke: None,
        }
        .into();
        let Some(skyline) = skyline_of(vec![mark]) else {
            return;
        };
        let deepest = skyline
            .bottom
            .iter()
            .copied()
            .filter(|bottom| bottom.is_finite())
            .fold(f32::NEG_INFINITY, f32::max);
        // The curve peaks at three quarters of its controls' height.
        assert!((deepest - 6.0).abs() < 0.05, "deepest ink at {deepest}");
    }

    #[test]
    fn for_each_chord_follows_a_cubic() {
        let mut path = Path::new();
        path.move_to(0.0, 0.0);
        path.cubic_to(5.0, 8.0, 15.0, 8.0, 20.0, 0.0);
        let mut chords = 0;
        let mut deepest = f32::NEG_INFINITY;
        for_each_chord(&path.commands, |from, to| {
            chords += 1;
            deepest = deepest.max(from.y).max(to.y);
        });
        assert_eq!(chords, CURVE_STEPS);
        // The curve peaks at three quarters of its controls' height.
        assert!(
            (deepest - 6.0).abs() < 0.05,
            "deepest chord end at {deepest}"
        );
    }

    #[test]
    fn a_closed_path_covers_the_chord_back_to_its_start() {
        let mut path = Path::new();
        path.move_to(0.0, 0.0);
        path.line_to(10.0, 0.0);
        path.line_to(10.0, 5.0);
        path.close();
        let mark: Mark = PathMark {
            role: MarkRole::Slur,
            path,
            stroke: None,
        }
        .into();
        let Some(skyline) = skyline_of(vec![mark]) else {
            return;
        };
        // The closing chord runs from (10, 5) back to the origin, so the
        // column over x = 5 sees it near y 2.5 (a little deeper, once the
        // neighbouring columns' padding is counted) and nothing lower.
        let column = (5.0 / SKYLINE_COLUMN) as usize;
        assert!(skyline.bottom[column] > 2.0 && skyline.bottom[column] < 3.5);
        assert!(skyline.top[column] < 0.5);
    }

    #[test]
    fn a_systems_text_is_covered_down_to_its_ink() {
        let font_marks = {
            let mark: Mark = crate::layout::TextMark {
                role: MarkRole::Lyric,
                content: "la".to_string(),
                position: Point::new(20.0, 3.0),
                size: 1.5,
                align: otofu_drawlist::TextAlign::Start,
                style: otofu_drawlist::FontStyle::REGULAR,
                family: None,
            }
            .into();
            vec![mark]
        };
        let Some(skyline) = skyline_of(font_marks) else {
            return;
        };
        let column = (20.5 / SKYLINE_COLUMN) as usize;
        // Nominal metrics see no glyphs, so they answer the face's reserve.
        use otofu_font::TextMetrics;
        let ink = 3.0 + 1.5 * otofu_font::NominalText.descent();
        assert!((skyline.bottom[column] - ink).abs() < 1e-4);
        assert!((skyline.top[column] - 1.5).abs() < 1e-4);
    }

    #[test]
    fn text_with_descent_reaches_below_its_baseline() {
        let Some(font) = bravura() else { return };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let mark: Mark = crate::layout::TextMark {
            role: MarkRole::Lyric,
            content: "gy".to_string(),
            position: Point::new(20.0, 3.0),
            size: 1.5,
            align: otofu_drawlist::TextAlign::Start,
            style: otofu_drawlist::FontStyle::REGULAR,
            family: None,
        }
        .into();
        let column = (20.5 / SKYLINE_COLUMN) as usize;
        let deepest = |depth| marks_skyline([&mark], &metrics, 260, depth).bottom[column];
        let expected = 3.0 + 1.5 * metrics.text.descent();
        assert!((deepest(TextDepth::Descent) - expected).abs() < 1e-4);
    }

    /// Two stems, at x 10 reaching up to y -8 and at x 50 reaching up to y -2,
    /// both standing on a line at y 0.
    fn two_stems() -> Vec<Mark> {
        vec![
            line((10.0, -8.0), (10.0, 0.0), 0.0),
            line((50.0, -2.0), (50.0, 0.0), 0.0),
        ]
    }

    /// A skyline with ink over page x `[left, right]` and no height worth
    /// reading, as a row's footprint is.
    fn footprint(left: f32, right: f32) -> Skyline {
        let mut footprint = Skyline::new(260);
        footprint.cover(left, right, 0.0, 0.0);
        footprint
    }

    #[test]
    fn highest_where_reads_only_the_footprints_columns() {
        let Some(font) = bravura() else { return };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let skyline = marks_skyline(&two_stems(), &metrics, 260, TextDepth::Ink);
        let near = skyline
            .highest_where(&footprint(48.0, 52.0))
            .expect("the footprint stands over the second stem");
        assert!((near + 2.0).abs() < 1e-4, "got {near}");
        assert_eq!(skyline.highest_where(&footprint(80.0, 90.0)), None);
    }

    #[test]
    fn lowest_where_mirrors_it() {
        let Some(font) = bravura() else { return };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let marks = [
            line((10.0, 0.0), (10.0, 8.0), 0.0),
            line((50.0, 0.0), (50.0, 2.0), 0.0),
        ];
        let skyline = marks_skyline(&marks, &metrics, 260, TextDepth::Ink);
        let near = skyline
            .lowest_where(&footprint(48.0, 52.0))
            .expect("the footprint stands over the second stem");
        assert!((near - 2.0).abs() < 1e-4, "got {near}");
        assert_eq!(skyline.lowest_where(&footprint(80.0, 90.0)), None);
    }

    #[test]
    fn footprints_close_sideways_share_a_column() {
        let first = footprint(10.0, 12.0);
        assert!(first.shares_a_column(&footprint(12.3, 14.0)));
        assert!(!first.shares_a_column(&footprint(14.0, 16.0)));
    }

    #[test]
    fn columns_to_reaches_past_the_right_edge() {
        assert_eq!(columns_to(10.0), 22);
        assert_eq!(columns_to(10.2), 23);
        assert_eq!(columns_to(-3.0), 2);
    }

    #[test]
    fn no_columns_gives_an_empty_skyline() {
        let Some(font) = bravura() else { return };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let sky = system_skyline(
            &system(vec![line((0.0, 0.0), (10.0, 0.0), 0.0)]),
            &metrics,
            0,
        );
        assert_eq!(sky, Skyline::default());
    }
}
