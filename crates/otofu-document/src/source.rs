//! Folding an imported MusicXML source layout into [`EngraveOptions`].
//!
//! This lives on the save-format crate, not in the CLI or the web crate,
//! because both must fold a source layout the same way (`otofu save` and the
//! web's File > Open produce documents that should agree), and
//! `otofu-document` is already "the settings a score is engraved with".

use otofu_drawlist::PageSize;
use otofu_engrave::{EngraveOptions, SystemBreaks};
use otofu_musicxml::SourceLayout;

/// Named paper sizes to snap an imported page to, each tried in both
/// portrait and landscape.
const NAMED_SIZES: &[PageSize] = &[
    PageSize::A3,
    PageSize::A4,
    PageSize::A5,
    PageSize::JIS_B4,
    PageSize::JIS_B5,
    PageSize::LETTER,
    PageSize::LEGAL,
    PageSize::TABLOID,
];

/// How close a source page's dimensions must be to a named size, in each of
/// width and height, to be treated as that size rather than its own.
const SNAP_TOLERANCE_MM: f32 = 0.5;

/// The named size closest to `width_mm` x `height_mm`, in either orientation,
/// if one is within [`SNAP_TOLERANCE_MM`] on both dimensions.
///
/// A MusicXML file states its page in tenths of a millimetre derived from a
/// scale, so a Letter page from Finale comes out as 215.84 x 279.42 rather
/// than exactly 215.9 x 279.4; snapping is what makes it render as a named
/// paper size rather than a slightly-off custom one.
fn snap_to_named_size(width_mm: f32, height_mm: f32) -> Option<PageSize> {
    let close = |a: f32, b: f32| (a - b).abs() <= SNAP_TOLERANCE_MM;
    NAMED_SIZES
        .iter()
        .flat_map(|&size| [size, size.landscape()])
        .find(|size| close(size.width_mm, width_mm) && close(size.height_mm, height_mm))
}

/// Replaces the page size, margins, staff space and system breaks in
/// `options` with the ones the source file declared, where it declared them.
/// Fields the file did not state, or did not break a system on, are left as
/// they are.
pub fn apply_source_layout(options: &mut EngraveOptions, layout: &SourceLayout) {
    if let Some(page) = layout.page {
        options.page.size = snap_to_named_size(page.width_mm, page.height_mm).unwrap_or(PageSize {
            width_mm: page.width_mm,
            height_mm: page.height_mm,
        });
    }
    if let Some(margins) = layout.margins {
        options.page.margins.top = margins.top;
        options.page.margins.right = margins.right;
        options.page.margins.bottom = margins.bottom;
        options.page.margins.left = margins.left;
    }
    if let Some(space_mm) = layout.staff_space_mm {
        options.staff.space_mm = space_mm;
    }
    // A file that chose its own breaks is followed rather than re-flowed;
    // one that did not (`system_breaks == false`) leaves Otofu's own
    // `SystemStyle::breaks` default in force.
    if layout.system_breaks {
        options.system.breaks = SystemBreaks::AsSource;
    }
}

#[cfg(test)]
mod tests {
    use otofu_musicxml::{SourceMargins, SourcePage};

    use super::*;

    #[test]
    fn default_layout_changes_nothing() {
        let mut options = EngraveOptions::default();
        let before = options.clone();
        apply_source_layout(&mut options, &SourceLayout::default());
        assert_eq!(options, before);
    }

    #[test]
    fn letter_snaps() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            page: Some(SourcePage {
                width_mm: 215.84,
                height_mm: 279.42,
            }),
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.page.size, PageSize::LETTER);
    }

    #[test]
    fn odd_size_kept() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            page: Some(SourcePage {
                width_mm: 279.4,
                height_mm: 355.6,
            }),
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(
            options.page.size,
            PageSize {
                width_mm: 279.4,
                height_mm: 355.6,
            }
        );
    }

    #[test]
    fn staff_and_margins_applied() {
        let mut options = EngraveOptions::default();
        let before = options.clone();
        let layout = SourceLayout {
            page: None,
            margins: Some(SourceMargins {
                top: 12.7,
                right: 12.7,
                bottom: 12.7,
                left: 12.7,
            }),
            staff_space_mm: Some(1.5875),
            system_breaks: false,
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.page.margins.top, 12.7);
        assert_eq!(options.page.margins.right, 12.7);
        assert_eq!(options.page.margins.bottom, 12.7);
        assert_eq!(options.page.margins.left, 12.7);
        assert_eq!(options.staff.space_mm, 1.5875);
        // Nothing else in the options moved.
        assert_eq!(options.page.size, before.page.size);
        assert_eq!(options.page.overflow, before.page.overflow);
        assert_eq!(
            options.system.least_gap_scale,
            before.system.least_gap_scale
        );
    }

    #[test]
    fn source_breaks_switch_to_as_source() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            system_breaks: true,
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.system.breaks, otofu_engrave::SystemBreaks::AsSource);
    }

    #[test]
    fn no_source_breaks_leaves_own() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            system_breaks: false,
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.system.breaks, otofu_engrave::SystemBreaks::Own);
    }
}
