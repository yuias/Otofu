//! What a point on an engraved page lands on.
//!
//! Every mark says what in the score it draws; this turns that into an answer
//! to a click. The boxes are computed from the marks rather than stored on
//! them, so a mark and the box it is picked by cannot disagree, and a
//! [`Layout`] stays as small as it is for a question asked once per click.
//!
//! The boxes are ink, not click targets: a stem is an eighth of a staff space
//! wide, which no mouse can be expected to hit. Padding them is the caller's,
//! because how far a click may miss by depends on the zoom the page is shown
//! at, which the engraver knows nothing about.

use otofu_drawlist::{Point, Rect, TextAlign, rotate_quarter_turns};
use serde::{Deserialize, Serialize};

use crate::layout::{Layout, Mark, MarkKind, MarkRole, PageLayout, Source};
use crate::metrics::Metrics;

/// Something on the page that can be picked, and where it sits.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub rect: Rect,
    /// What in the score this draws.
    pub source: Source,
    /// Which aspect of it, so that a caller can tell a click on a note from a
    /// click on its accidental.
    pub role: MarkRole,
}

/// Everything on `page` that can be picked, readiest first.
///
/// A mark that names nothing in the score is left out: the systemic barline is
/// drawn because a system has more than one staff, and there is nothing for
/// selecting it to mean.
pub fn targets(page: &PageLayout, metrics: &Metrics) -> Vec<Target> {
    let mut targets: Vec<Target> = Layout::page_marks(page)
        .filter_map(|mark| {
            Some(Target {
                rect: bounds(mark, metrics),
                source: mark.source?,
                role: mark.role(),
            })
        })
        .collect();
    // Stable, so that marks of one rank stay in the order they were drawn.
    targets.sort_by_key(|target| rank(target.role));
    targets
}

/// What `point` lands on, or `None` where nothing is drawn.
///
/// The first target whose box holds the point, which is why [`targets`] hands
/// them back in the order it does.
pub fn at(targets: &[Target], point: Point) -> Option<&Target> {
    targets.iter().find(|target| target.rect.contains(point))
}

/// Which of several overlapping marks a click is likelier to have meant.
///
/// Area alone gets this wrong. A stem is thinner than a notehead and therefore
/// smaller, but it runs from the notehead's edge, so a click in the middle of a
/// note would pick the stem. What decides it is what the mark is: a reader
/// clicks a note, and reaches its stem through the note rather than instead of
/// it.
fn rank(role: MarkRole) -> u8 {
    match role {
        // What a click is nearly always for: one thing at one moment.
        MarkRole::Notehead
        | MarkRole::Rest
        | MarkRole::Accidental
        | MarkRole::AugmentationDot
        | MarkRole::Articulation
        | MarkRole::Fermata
        | MarkRole::Ornament
        | MarkRole::Arpeggio
        | MarkRole::Tremolo => 0,
        // Words, which are picked to be retyped.
        MarkRole::Lyric
        | MarkRole::Direction
        | MarkRole::ChordSymbol
        | MarkRole::Heading
        | MarkRole::MeasureNumber
        | MarkRole::PartName
        | MarkRole::GroupName => 1,
        // Marks over a run of events. Their boxes hold everything they span,
        // so they come after what they span.
        MarkRole::Tie
        | MarkRole::Slur
        | MarkRole::Tuplet
        | MarkRole::Hairpin
        | MarkRole::Pedal
        | MarkRole::Ending
        | MarkRole::OctaveLine
        | MarkRole::TrillLine => 2,
        // What the measure prints about how it is read.
        MarkRole::Clef | MarkRole::KeySignature | MarkRole::TimeSignature => 3,
        // A chord's own furniture, reached through the chord.
        MarkRole::Stem | MarkRole::Flag | MarkRole::Beam | MarkRole::LedgerLine => 4,
        MarkRole::Barline | MarkRole::Brace | MarkRole::Bracket => 5,
        // The page under everything else.
        MarkRole::StaffLine => 6,
    }
}

/// The box a glyph mark's ink fills, its rotation about `position` applied.
///
/// Shared with [`crate::plan`], which asks it of marks already on the page
/// rather than of one it is about to place, for the same reason `bounds` uses
/// it: a rotated glyph's box is the corners of the plain one, turned.
pub(crate) fn glyph_bounds(glyph: &crate::layout::GlyphMark, metrics: &Metrics) -> Rect {
    let (left, right) = metrics.horizontal_extent(glyph.glyph);
    let (above, below) = metrics.vertical_extent(glyph.glyph);
    let corners = [(left, above), (right, above), (left, below), (right, below)]
        .map(|(x, y)| rotate_quarter_turns(x * glyph.scale, y * glyph.scale, glyph.rotation));
    let xs = corners.map(|(x, _)| x);
    let ys = corners.map(|(_, y)| y);
    Rect::new(
        glyph.position.x + xs.into_iter().fold(f32::MAX, f32::min),
        glyph.position.y + ys.into_iter().fold(f32::MAX, f32::min),
        glyph.position.x + xs.into_iter().fold(f32::MIN, f32::max),
        glyph.position.y + ys.into_iter().fold(f32::MIN, f32::max),
    )
}

/// The ink of one mark.
///
/// A glyph is bounded by the font's own box rather than by its advance width,
/// which for a clef is a good deal narrower than the shape. A curve is bounded
/// by its control points, which hold it by the convex hull property without
/// flattening anything.
pub fn bounds(mark: &Mark, metrics: &Metrics) -> Rect {
    match &mark.kind {
        MarkKind::Glyph(glyph) => glyph_bounds(glyph, metrics),
        MarkKind::Line(line) => {
            // Half the stroke on every side. Along the line that is half a
            // thickness too generous, which is the width of a stem.
            let half = line.thickness * 0.5;
            Rect::new(
                line.from.x.min(line.to.x) - half,
                line.from.y.min(line.to.y) - half,
                line.from.x.max(line.to.x) + half,
                line.from.y.max(line.to.y) + half,
            )
        }
        MarkKind::Path(shape) => shape.path.commands.iter().flat_map(path_points).fold(
            Rect::new(f32::MAX, f32::MAX, f32::MIN, f32::MIN),
            |rect, point| {
                Rect::new(
                    rect.left.min(point.x),
                    rect.top.min(point.y),
                    rect.right.max(point.x),
                    rect.bottom.max(point.y),
                )
            },
        ),
        MarkKind::Text(text) => {
            let width = metrics
                .text
                .width(&text.content, text.style.italic, text.style.bold)
                * text.size;
            // The position is the anchor the backend aligns against, so where
            // the words start depends on which end of them it names.
            let left = match text.align {
                TextAlign::Start => text.position.x,
                TextAlign::Center => text.position.x - width * 0.5,
                TextAlign::End => text.position.x - width,
            };
            Rect::new(
                left,
                text.position.y - text.size,
                left + width,
                // Letters hang below their baseline, and a lyric's descenders
                // are what would otherwise touch the staff beneath it.
                text.position.y + text.size * metrics.text.descent(),
            )
        }
    }
}

/// Every point a path command reaches, control points included.
pub(crate) fn path_points(command: &otofu_drawlist::PathCommand) -> Vec<Point> {
    use otofu_drawlist::PathCommand as Command;
    match command {
        Command::MoveTo(point) | Command::LineTo(point) => vec![*point],
        Command::QuadTo { control, to } => vec![*control, *to],
        Command::CubicTo {
            control1,
            control2,
            to,
        } => vec![*control1, *control2, *to],
        Command::Close => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::GlyphMark;
    use crate::metrics::Metrics;

    /// Loads Bravura, or `None` after explaining why the test is skipped.
    fn bravura() -> Option<otofu_font::SmuflFont> {
        let assets = otofu_font::assets_dir()?;
        Some(
            otofu_font::SmuflFont::load_bravura(&assets).unwrap_or_else(|error| {
                panic!(
                    "found assets at {} but could not load them: {error}",
                    assets.display()
                )
            }),
        )
    }

    #[test]
    fn a_quarter_turn_stands_a_wiggle_segment_upright() {
        let Some(font) = bravura() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);

        let glyph = |rotation| GlyphMark {
            role: MarkRole::Ending,
            glyph: "wiggleArpeggiatoUp",
            position: Point::new(0.0, 0.0),
            scale: 1.0,
            rotation,
        };
        let flat = bounds(&MarkKind::Glyph(glyph(0)).into(), &metrics);
        let upright = bounds(&MarkKind::Glyph(glyph(1)).into(), &metrics);

        // Lying flat the segment is Bravura's own shape: about a staff space
        // wide and short. Stood up a quarter turn it becomes the shape a short
        // arpeggio needs instead: about a staff space tall and narrow.
        assert!(
            flat.width() > flat.height(),
            "flat should be wider than it is tall: {flat:?}"
        );
        assert!(
            upright.height() > upright.width(),
            "turned a quarter should be taller than it is wide: {upright:?}"
        );
        // Rotation turns the box about the origin rather than resizing it, so
        // the two boxes have the same extent, only swapped between axes.
        assert!((upright.height() - flat.width()).abs() < 1e-4);
        assert!((upright.width() - flat.height()).abs() < 1e-4);
    }
}
