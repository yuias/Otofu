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
    targets_with(page, &[], metrics)
}

/// [`targets`] with `faint` marks, which a screen shows over the page, picked
/// like the page's own: by the same order, after the printed ones of a rank.
pub fn targets_with(page: &PageLayout, faint: &[Mark], metrics: &Metrics) -> Vec<Target> {
    let mut targets: Vec<Target> = Layout::page_marks(page)
        .chain(faint)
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
        | MarkRole::Tremolo
        | MarkRole::Fingering
        | MarkRole::BreathMark
        | MarkRole::Slide => 0,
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
        | MarkRole::TrillLine
        | MarkRole::Glissando => 2,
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
            // The family the run was laid out in, so its ink is the width
            // the engraver cleared and the backends draw.
            let family = text.family.as_deref();
            let width =
                metrics
                    .text
                    .width_in(family, &text.content, text.style.italic, text.style.bold)
                    * text.size;
            // The position is the anchor the backend aligns against, so where
            // the words start depends on which end of them it names.
            let left = match text.align {
                TextAlign::Start => text.position.x,
                TextAlign::Center => text.position.x - width * 0.5,
                TextAlign::End => text.position.x - width,
            };
            let rise = metrics.text.music_rise_in(family, &text.content);
            Rect::new(
                left,
                text.position.y - text.size * rise.max(1.0),
                left + width,
                // Letters hang below their baseline, and a lyric's descenders
                // are what would otherwise touch the staff beneath it.
                text.position.y + text.size * metrics.text.descent_in(family),
            )
        }
    }
}

/// Every point a path command reaches, control points included.
pub(crate) fn path_points(
    command: &otofu_drawlist::PathCommand,
) -> impl Iterator<Item = Point> + use<> {
    use otofu_drawlist::PathCommand as Command;
    let points = match command {
        Command::MoveTo(point) | Command::LineTo(point) => [Some(*point), None, None],
        Command::QuadTo { control, to } => [Some(*control), Some(*to), None],
        Command::CubicTo {
            control1,
            control2,
            to,
        } => [Some(*control1), Some(*control2), Some(*to)],
        Command::Close => [None; 3],
    };
    points.into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::GlyphMark;
    use crate::metrics::Metrics;
    use crate::plan::{EngraveOptions, HideEmptyStaves, engrave};
    use otofu_model::{
        Barline, Chord, Clef, Duration, Event, Key, Measure, NoteValue, Part, Pitch, Rest, Score,
        ScoreInfo, Staff, Step, TimeSignature, Voice,
    };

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

    /// Two single-staff parts, one resting throughout after its first bar, so
    /// under `Always` it is left out of every system but the first.
    fn hidden_staff_score() -> Score {
        const COUNT: u32 = 24;
        let note = || {
            Event::Chord(Chord::single(
                Pitch::new(Step::C, 0, 4),
                Duration::new(NoteValue::Whole),
            ))
        };
        let measure = |number: u32, first: bool, event: Event| {
            let mut measure = Measure::new(number);
            if first {
                measure.attributes.clef = Some(Clef::TREBLE);
                measure.attributes.key = Some(Key::C_MAJOR);
                measure.attributes.time = Some(TimeSignature::new(4, 4));
            }
            if number == COUNT {
                measure.right_barline = Barline::Final;
            }
            let mut voice = Voice::new(1);
            voice.events.push(event);
            measure.voices.push(voice);
            measure
        };
        let part1: Vec<Measure> = (1..=COUNT).map(|n| measure(n, n == 1, note())).collect();
        let part2: Vec<Measure> = (1..=COUNT)
            .map(|n| {
                measure(
                    n,
                    n == 1,
                    if n == 1 {
                        note()
                    } else {
                        Event::Rest(Rest::new(Duration::Measure))
                    },
                )
            })
            .collect();
        let mut score = Score {
            info: ScoreInfo::default(),
            parts: vec![
                Part {
                    source_id: "P1".into(),
                    name: Some("Flute".into()),
                    staves: vec![Staff::new(part1)],
                    ..Part::default()
                },
                Part {
                    source_id: "P2".into(),
                    name: Some("Oboe".into()),
                    staves: vec![Staff::new(part2)],
                    ..Part::default()
                },
            ],
            ..Score::default()
        };
        score.assign_ids();
        score
    }

    #[test]
    fn a_faint_rest_is_picked_before_the_staff_line_behind_it() {
        let Some(font) = bravura() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let layout = engrave(
            &hidden_staff_score(),
            &font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        );
        let page = &layout.pages[0];
        let line = *targets(page, &metrics)
            .iter()
            .find(|target| target.role == MarkRole::StaffLine)
            .expect("a staff has lines");
        let point = Point::new(
            (line.rect.left + line.rect.right) * 0.5,
            (line.rect.top + line.rect.bottom) * 0.5,
        );
        let mut rest: Mark = MarkKind::Glyph(GlyphMark {
            role: MarkRole::Rest,
            glyph: "restQuarter",
            // The glyph starts at its origin, a hair to the right of it.
            position: Point::new(point.x - 0.5, point.y),
            scale: 1.0,
            rotation: 0,
        })
        .into();
        rest.source = Some(line.source);

        let targets = targets_with(page, &[rest], &metrics);

        assert_eq!(
            at(&targets, point).map(|hit| hit.role),
            Some(MarkRole::Rest)
        );
    }

    #[test]
    fn a_grid_of_points_over_a_page_with_a_hidden_staff_never_panics() {
        let Some(font) = bravura() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);

        let score = hidden_staff_score();
        let mut options = EngraveOptions::default();
        options.system.hide_empty = HideEmptyStaves::Always;
        let layout = engrave(&score, &font, &otofu_font::NominalText, &options);
        let system_count: usize = layout.pages.iter().map(|page| page.systems.len()).sum();
        assert!(
            system_count >= 2,
            "premise: the score breaks into more than one system, so a later \
             system leaves the resting part out"
        );

        for page in &layout.pages {
            let targets = targets(page, &metrics);
            let width = page.size.width_mm / page.staff_space_mm;
            let height = page.size.height_mm / page.staff_space_mm;
            let mut y = 0.0;
            while y < height {
                let mut x = 0.0;
                while x < width {
                    // Not asserted on: a point over a hidden staff simply
                    // lands on nothing. The point is that this never panics.
                    let _ = at(&targets, Point::new(x, y));
                    x += 4.0;
                }
                y += 4.0;
            }
        }
    }
}
