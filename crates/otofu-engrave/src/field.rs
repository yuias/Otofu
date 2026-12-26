//! Where a text typed along the notes will stand, read off a finished layout.

use std::collections::BTreeMap;

use crate::layout::{MarkKind, MarkRole, Source, StaffLayout};
use crate::metrics::Metrics;
use crate::plan::{EngraveOptions, lyric_family, mark_extent};
use crate::staffpos::STAFF_LINES;

/// The row a typed text stands on.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldLine {
    pub baseline: f32,
    /// Cap height.
    pub size: f32,
    /// As in [`TextMark::family`](crate::layout::TextMark::family).
    pub family: Option<String>,
}

/// The row of `verse` under `staff`: where the system has it, else where the
/// engraver is expected to put it for a first syllable. `verse_of` tells which
/// verse a lyric's ink belongs to.
pub fn verse_line(
    staff: &StaffLayout,
    verse: u8,
    verse_of: impl Fn(Source) -> Option<u8>,
    options: &EngraveOptions,
    metrics: &Metrics,
) -> FieldLine {
    let style = &options.lyrics;
    let mut rows = BTreeMap::new();
    for mark in &staff.marks {
        // Lines too: a verse held over from the system before may have no
        // letters here.
        let baseline = match &mark.kind {
            MarkKind::Text(text) => text.position.y,
            MarkKind::Line(line) => line.from.y,
            MarkKind::Glyph(_) | MarkKind::Path(_) => continue,
        };
        if mark.role() == MarkRole::Lyric
            && let Some(verse) = mark.source.and_then(&verse_of)
        {
            rows.entry(verse).or_insert(baseline);
        }
    }
    let baseline =
        rows.get(&verse)
            .copied()
            .or_else(|| {
                let depth = staff.top + style.fixed_depth(verse)?;
                // Low notes push all the verses of a system down together.
                let pushed = rows.iter().find_map(|(verse, baseline)| {
                    Some(baseline - staff.top - style.fixed_depth(*verse)?)
                });
                Some(depth + pushed.unwrap_or(0.0))
            })
            .or_else(|| {
                let (_, above) = rows.range(..verse).next_back()?;
                Some(above + style.verse_gap)
            })
            // A verse before all others takes the first one's row.
            .or_else(|| rows.values().next().copied())
            .unwrap_or_else(|| {
                // The ink the engraver measures before it sets the lyrics: curves,
                // octave lines and rows of directions come after them.
                let early = staff.marks.iter().filter(|mark| {
                    matches!(mark.role(), MarkRole::StaffLine | MarkRole::TrillLine)
                });
                staff
                    .measures
                    .iter()
                    .flat_map(|measure| &measure.marks)
                    .filter(|mark| mark.role() != MarkRole::Barline)
                    .chain(early)
                    .map(|mark| mark_extent(mark, metrics).1)
                    .fold(staff.top + (STAFF_LINES - 1) as f32, f32::max)
                    + style.gap
            });
    FieldLine {
        baseline,
        size: style.size,
        family: lyric_family(metrics, options).map(str::to_owned),
    }
}
