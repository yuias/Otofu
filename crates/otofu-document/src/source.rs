//! Folding the page settings an imported file declared into [`EngraveOptions`].
//!
//! This lives on the save-format crate, not in the CLI or the web crate,
//! because both must fold a source layout the same way (`otofu save` and the
//! web's File > Open produce documents that should agree), and
//! `otofu-document` is already "the settings a score is engraved with".

use otofu_drawlist::PageSize;
use otofu_engrave::{EngraveOptions, MeasureNumbers, SystemBreaks};
use otofu_format::{
    SourceDistances, SourceLayout, SourceLineWidths, SourceMargins, SourceMeasureNumbers,
    SourcePage,
};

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

/// One typographic point, in millimetres.
const MM_PER_POINT: f32 = 25.4 / 72.0;

/// A text face's cap height as a fraction of its point size. Otofu sizes
/// lyrics by cap height and a source by point size; the face the source
/// asked for is not one Otofu can measure, so this is a typical serif's
/// (Times is 0.662), which is what the sources seen so far use.
const CAP_HEIGHT_PER_EM: f32 = 0.66;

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

/// Replaces the page size, margins, staff space, lyric size and font, staff
/// and system distances, first-system indent, verse positions, line widths,
/// grace-note size, staff scale, measure numbering, mirrored margins and
/// system breaks in `options` with the ones the source file declared, where it
/// declared them. Fields the file did not state, or did not break a system on,
/// are left as they are.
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
    // The file's other distances are tenths of the unscaled staff space, and
    // on a page set at 108 % they are drawn 1.08 times as long (measured on
    // Finale's own output), so the staff, system and part gaps and the first
    // indent keep their staff-space values and grow with the staff.
    if let Some(scale) = layout.staff_scale {
        options.staff.space_mm *= scale;
    }
    // After the staff space, which the conversion depends on: the source's
    // point size is kept at the same printed size whatever staff it sits on.
    if let Some(points) = layout.lyric_size_pt {
        options.lyrics.size = points * MM_PER_POINT * CAP_HEIGHT_PER_EM / options.staff.space_mm;
    }
    // Only a name: whether the asset directory holds the family is the
    // engraver's question, so a document keeps the source's choice either way.
    if let Some(family) = &layout.lyric_family {
        options.lyrics.family = Some(family.clone());
    }
    // Taken as the source states them: boundary needs keep Otofu's own ink
    // (dynamics, tuplet brackets, lyrics) clear at any gap, and a page that
    // needs room closes gaps only down to `least_gaps`, which never widens a
    // gap the source set below its floor.
    let system = &mut options.system;
    if let Some(distance) = layout.distances.system {
        system.gap = distance;
        // The page fill spreads systems from `gap` up to `max_gap`, which
        // must not fall below it.
        system.max_gap = system.max_gap.max(system.gap);
    }
    system.top_gap = layout.distances.top_system.or(system.top_gap);
    if let Some(distance) = layout.distances.staff {
        system.staff_gap = distance;
    }
    if let Some(distance) = layout.distances.part {
        system.part_gap = distance;
    }
    // Taken as stated, even 0: the source's own names are drawn inside its
    // margin, and `plan_indents` still widens the first system where Otofu's
    // names need more room than the margin gives.
    if let Some(indent) = layout.first_system_indent {
        options.part_names.first_indent = indent;
    }
    // Fixes the verses where the source drew them; the engraver still lowers a
    // verse where the sung staff's own ink under it needs Otofu's clearance.
    // A single verse leaves the step between verses as it was.
    if let Some(depth) = layout.lyric_baseline {
        options.lyrics.first_baseline = Some(depth);
        if let Some(step) = layout.lyric_verse_gap {
            options.lyrics.verse_gap = step;
        }
    }
    // Each width the source states replaces Otofu's; the rest stay as they
    // are, so a source that is silent about one keeps the engraver's value.
    let (lines, stated) = (&mut options.lines, &layout.lines);
    lines.staff_line = stated.staff_line.or(lines.staff_line);
    lines.stem = stated.stem.or(lines.stem);
    lines.leger_line = stated.leger_line.or(lines.leger_line);
    lines.thin_barline = stated.thin_barline.or(lines.thin_barline);
    lines.hairpin = stated.hairpin.or(lines.hairpin);
    lines.smart_line = stated.smart_line.or(lines.smart_line);
    lines.dashes = stated.dashes.or(lines.dashes);
    lines.octave_line = stated.octave_line.or(lines.octave_line);
    lines.pedal = stated.pedal.or(lines.pedal);
    options.graces.size = layout.grace_size.or(options.graces.size);
    options.page.even_left = layout
        .even_margins
        .map(|margins| margins.left)
        .or(options.page.even_left);
    if let Some(numbers) = layout.measure_numbers {
        options.measure_numbers.show = match numbers {
            SourceMeasureNumbers::None => MeasureNumbers::None,
            SourceMeasureNumbers::System => MeasureNumbers::SystemStart,
            SourceMeasureNumbers::Measure => MeasureNumbers::Every(1),
        };
    }
    // A source that sets a wider distance between staves than between parts
    // would otherwise invert the nesting; the engine reads
    // staff <= part <= group as a hierarchy.
    system.part_gap = system.part_gap.max(system.staff_gap);
    system.group_gap = system.group_gap.max(system.part_gap);
    // A file that chose its own breaks is followed rather than re-flowed;
    // one that did not (`system_breaks == false`) leaves Otofu's own
    // `SystemStyle::breaks` default in force.
    if layout.system_breaks {
        options.system.breaks = SystemBreaks::AsSource;
    }
}

/// The page settings `options` holds, as a format writes them: the inverse of
/// [`apply_source_layout`] for every field that function sets, except
/// `Every(n)` measure numbering with n != 1, which no source form states.
///
/// `staff_scale` is `None`: the scale is already in `staff_space_mm`.
/// `system_breaks` is false; breaks are score data (`Measure::source_break`).
pub fn source_layout_of(options: &EngraveOptions) -> SourceLayout {
    let EngraveOptions {
        page,
        staff,
        system,
        spacing: _,
        endings: _,
        measure_numbers,
        heading: _,
        part_names,
        lyrics,
        rests: _,
        lines,
        graces,
        // A source has no field for the size of a cue note.
        cues: _,
        parts: _,
    } = options;
    let margins = SourceMargins {
        top: page.margins.top,
        right: page.margins.right,
        bottom: page.margins.bottom,
        left: page.margins.left,
    };
    SourceLayout {
        page: Some(SourcePage {
            width_mm: page.size.width_mm,
            height_mm: page.size.height_mm,
        }),
        margins: Some(margins),
        staff_space_mm: Some(staff.space_mm),
        lyric_size_pt: Some(lyrics.size * staff.space_mm / (MM_PER_POINT * CAP_HEIGHT_PER_EM)),
        distances: SourceDistances {
            system: Some(system.gap),
            staff: Some(system.staff_gap),
            part: Some(system.part_gap),
            top_system: system.top_gap,
        },
        system_breaks: false,
        first_system_indent: Some(part_names.first_indent),
        lyric_baseline: lyrics.first_baseline,
        // `apply_source_layout` takes the step only along with a baseline.
        lyric_verse_gap: lyrics.first_baseline.map(|_| lyrics.verse_gap),
        lyric_family: lyrics.family.clone(),
        lines: SourceLineWidths {
            staff_line: lines.staff_line,
            stem: lines.stem,
            leger_line: lines.leger_line,
            thin_barline: lines.thin_barline,
            hairpin: lines.hairpin,
            smart_line: lines.smart_line,
            dashes: lines.dashes,
            octave_line: lines.octave_line,
            pedal: lines.pedal,
        },
        grace_size: graces.size,
        staff_scale: None,
        measure_numbers: match measure_numbers.show {
            MeasureNumbers::None => Some(SourceMeasureNumbers::None),
            MeasureNumbers::SystemStart => Some(SourceMeasureNumbers::System),
            MeasureNumbers::Every(1) => Some(SourceMeasureNumbers::Measure),
            MeasureNumbers::Every(_) => None,
        },
        // The even pages differ only in which side the gutter is on.
        even_margins: page.even_left.map(|left| SourceMargins {
            right: margins.left + margins.right - left,
            left,
            ..margins
        }),
    }
}

#[cfg(test)]
mod tests {
    use otofu_engrave::LineStyle;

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
            lyric_size_pt: None,
            distances: Default::default(),
            system_breaks: false,
            first_system_indent: None,
            lyric_baseline: None,
            lyric_verse_gap: None,
            lyric_family: None,
            lines: Default::default(),
            grace_size: None,
            staff_scale: None,
            measure_numbers: None,
            even_margins: None,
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
        assert_eq!(options.system.least_gaps, before.system.least_gaps);
        assert_eq!(
            options.part_names.first_indent,
            before.part_names.first_indent
        );
    }

    #[test]
    fn the_source_first_system_margin_replaces_the_first_indent() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            first_system_indent: Some(0.0),
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.part_names.first_indent, 0.0);

        let layout = SourceLayout {
            first_system_indent: Some(12.0),
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.part_names.first_indent, 12.0);
    }

    #[test]
    fn source_verse_baselines_replace_the_ink_rule() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            lyric_baseline: Some(8.2),
            lyric_verse_gap: Some(2.25),
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.lyrics.first_baseline, Some(8.2));
        assert_eq!(options.lyrics.verse_gap, 2.25);
    }

    #[test]
    fn source_line_widths_replace_the_defaults() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            lines: SourceLineWidths {
                staff_line: Some(0.08),
                stem: Some(0.09),
                leger_line: Some(0.1),
                thin_barline: Some(0.11),
                hairpin: Some(0.12),
                smart_line: Some(0.13),
                dashes: Some(0.14),
                octave_line: Some(0.15),
                pedal: Some(0.16),
            },
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(
            options.lines,
            LineStyle {
                staff_line: Some(0.08),
                stem: Some(0.09),
                leger_line: Some(0.1),
                thin_barline: Some(0.11),
                hairpin: Some(0.12),
                smart_line: Some(0.13),
                dashes: Some(0.14),
                octave_line: Some(0.15),
                pedal: Some(0.16),
            }
        );
    }

    #[test]
    fn unstated_line_widths_leave_the_options() {
        let mut options = EngraveOptions::default();
        options.lines.stem = Some(0.2);
        options.lines.pedal = Some(0.3);
        let layout = SourceLayout {
            lines: SourceLineWidths {
                staff_line: Some(0.08),
                pedal: None,
                ..Default::default()
            },
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.lines.staff_line, Some(0.08));
        assert_eq!(options.lines.stem, Some(0.2));
        assert_eq!(options.lines.pedal, Some(0.3));
        assert_eq!(options.lines.hairpin, None);
    }

    #[test]
    fn a_source_staff_scale_multiplies_the_staff_space() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            staff_space_mm: Some(1.0),
            staff_scale: Some(1.08),
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert!((options.staff.space_mm - 1.08).abs() < 1e-6);

        // Without a source space the scale applies to the default one.
        let mut options = EngraveOptions::default();
        let before = options.staff.space_mm;
        let layout = SourceLayout {
            staff_scale: Some(1.08),
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert!((options.staff.space_mm - before * 1.08).abs() < 1e-6);
    }

    #[test]
    fn a_source_staff_scale_converts_lyrics_against_the_scaled_space() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            staff_space_mm: Some(1.0),
            staff_scale: Some(1.08),
            lyric_size_pt: Some(10.0),
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        // 10 pt at a 0.66 cap height is 2.328 mm, which is 2.156 spaces of a
        // 1.08 mm staff: the lyrics keep their printed size.
        let expected = 10.0 * MM_PER_POINT * CAP_HEIGHT_PER_EM / 1.08;
        assert!(
            (options.lyrics.size - expected).abs() < 1e-4,
            "{}",
            options.lyrics.size
        );
    }

    #[test]
    fn a_source_staff_scale_leaves_the_distances_in_staff_spaces() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            staff_scale: Some(1.08),
            distances: SourceDistances {
                system: Some(10.0),
                staff: Some(7.0),
                part: Some(8.0),
                top_system: None,
            },
            first_system_indent: Some(5.0),
            lyric_baseline: Some(8.0),
            lines: SourceLineWidths {
                staff_line: Some(0.1),
                ..Default::default()
            },
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.system.gap, 10.0);
        assert_eq!(options.system.staff_gap, 7.0);
        assert_eq!(options.system.part_gap, 8.0);
        assert_eq!(options.part_names.first_indent, 5.0);
        assert_eq!(options.lyrics.first_baseline, Some(8.0));
        assert_eq!(options.lines.staff_line, Some(0.1));
    }

    #[test]
    fn an_unstated_staff_scale_leaves_the_staff_space() {
        let mut options = EngraveOptions::default();
        let before = options.staff.space_mm;
        apply_source_layout(&mut options, &SourceLayout::default());
        assert_eq!(options.staff.space_mm, before);
    }

    #[test]
    fn a_source_measure_numbering_replaces_the_default() {
        for (source, expected) in [
            (SourceMeasureNumbers::None, MeasureNumbers::None),
            (SourceMeasureNumbers::Measure, MeasureNumbers::Every(1)),
            (SourceMeasureNumbers::System, MeasureNumbers::SystemStart),
        ] {
            let mut options = EngraveOptions::default();
            // Start from something none of the three is, so each is a change.
            options.measure_numbers.show = MeasureNumbers::Every(5);
            let layout = SourceLayout {
                measure_numbers: Some(source),
                ..Default::default()
            };
            apply_source_layout(&mut options, &layout);
            assert_eq!(options.measure_numbers.show, expected);
        }
    }

    #[test]
    fn an_unstated_measure_numbering_leaves_the_options() {
        let mut options = EngraveOptions::default();
        options.measure_numbers.show = MeasureNumbers::Every(5);
        apply_source_layout(&mut options, &SourceLayout::default());
        assert_eq!(options.measure_numbers.show, MeasureNumbers::Every(5));
    }

    #[test]
    fn a_source_grace_size_replaces_the_default() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            grace_size: Some(0.66),
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.graces.size, Some(0.66));
    }

    #[test]
    fn an_unstated_grace_size_leaves_the_options() {
        let mut options = EngraveOptions::default();
        apply_source_layout(&mut options, &SourceLayout::default());
        assert_eq!(options.graces.size, None);

        options.graces.size = Some(0.5);
        apply_source_layout(&mut options, &SourceLayout::default());
        assert_eq!(options.graces.size, Some(0.5));
    }

    #[test]
    fn mirrored_margins_set_the_even_left() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            margins: Some(SourceMargins {
                top: 10.0,
                right: 14.0,
                bottom: 10.0,
                left: 30.0,
            }),
            even_margins: Some(SourceMargins {
                top: 10.0,
                right: 30.0,
                bottom: 10.0,
                left: 14.0,
            }),
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.page.margins.left, 30.0);
        assert_eq!(options.page.even_left, Some(14.0));

        // A source that mirrors nothing leaves the field as it was.
        apply_source_layout(&mut options, &SourceLayout::default());
        assert_eq!(options.page.even_left, Some(14.0));
        let mut options = EngraveOptions::default();
        apply_source_layout(&mut options, &SourceLayout::default());
        assert_eq!(options.page.even_left, None);
    }

    #[test]
    fn a_single_verse_source_keeps_the_verse_gap() {
        let mut options = EngraveOptions::default();
        let before = options.lyrics.verse_gap;
        let layout = SourceLayout {
            lyric_baseline: Some(9.7),
            lyric_verse_gap: None,
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.lyrics.first_baseline, Some(9.7));
        assert_eq!(options.lyrics.verse_gap, before);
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

    #[test]
    fn a_source_lyric_size_keeps_its_printed_size_on_the_source_staff() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            staff_space_mm: Some(1.5875),
            lyric_size_pt: Some(10.0),
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        // 10 pt is 3.528 mm; at a 0.66 cap height that is 2.328 mm of
        // capital, which is 1.467 spaces of a 1.5875 mm staff.
        assert!(
            (options.lyrics.size - 1.467).abs() < 0.001,
            "{}",
            options.lyrics.size
        );
    }

    #[test]
    fn a_source_lyric_family_is_carried_into_the_options() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            lyric_family: Some("Times New Roman".into()),
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.lyrics.family.as_deref(), Some("Times New Roman"));

        // A source that names none leaves the settings' own choice alone.
        options.lyrics.family = Some("Kept".into());
        apply_source_layout(&mut options, &SourceLayout::default());
        assert_eq!(options.lyrics.family.as_deref(), Some("Kept"));
    }

    #[test]
    fn source_distances_replace_the_gaps() {
        let mut options = EngraveOptions::default();
        let before = options.clone();
        let layout = SourceLayout {
            distances: SourceDistances {
                system: Some(10.0),
                staff: Some(7.0),
                part: Some(8.0),
                ..Default::default()
            },
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.system.gap, 10.0);
        assert_eq!(options.system.staff_gap, 7.0);
        assert_eq!(options.system.part_gap, 8.0);
        assert_eq!(options.system.group_gap, before.system.group_gap);
        assert_eq!(options.system.max_gap, before.system.max_gap);
    }

    #[test]
    fn a_tight_source_distance_is_used_as_is() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            distances: SourceDistances {
                system: Some(6.0),
                staff: Some(4.5),
                part: Some(6.5),
                ..Default::default()
            },
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.system.gap, 6.0);
        assert_eq!(options.system.staff_gap, 4.5);
        assert_eq!(options.system.part_gap, 6.5);
    }

    #[test]
    fn a_source_staff_distance_wider_than_its_part_distance_is_capped() {
        let mut options = EngraveOptions::default();
        let layout = SourceLayout {
            distances: SourceDistances {
                staff: Some(7.7),
                part: Some(6.5),
                ..Default::default()
            },
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.system.staff_gap, 7.7);
        assert_eq!(options.system.part_gap, 7.7);
    }

    #[test]
    fn a_source_part_distance_wider_than_the_group_distance_raises_it() {
        let mut options = EngraveOptions::default();
        let wide = options.system.group_gap + 3.0;
        let layout = SourceLayout {
            distances: SourceDistances {
                part: Some(wide),
                ..Default::default()
            },
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.system.group_gap, wide);
    }

    #[test]
    fn a_source_system_distance_past_the_spread_limit_raises_it() {
        let mut options = EngraveOptions::default();
        let wide = options.system.max_gap + 5.0;
        let layout = SourceLayout {
            distances: SourceDistances {
                system: Some(wide),
                ..Default::default()
            },
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.system.gap, wide);
        assert_eq!(options.system.max_gap, wide);
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn a_source_top_distance_sets_the_top_gap_only_where_stated() {
        let mut options = EngraveOptions::default();
        apply_source_layout(&mut options, &SourceLayout::default());
        assert_eq!(options.system.top_gap, None);
        let layout = SourceLayout {
            distances: SourceDistances {
                top_system: Some(7.0),
                ..Default::default()
            },
            ..Default::default()
        };
        apply_source_layout(&mut options, &layout);
        assert_eq!(options.system.top_gap, Some(7.0));
        // A source that is silent leaves the setting as it was.
        apply_source_layout(&mut options, &SourceLayout::default());
        assert_eq!(options.system.top_gap, Some(7.0));
    }

    #[test]
    fn source_layout_of_inverts_apply_source_layout() {
        let full = SourceLayout {
            page: Some(SourcePage {
                width_mm: 215.9,
                height_mm: 279.4,
            }),
            margins: Some(SourceMargins {
                top: 10.0,
                right: 14.0,
                bottom: 11.0,
                left: 30.0,
            }),
            staff_space_mm: Some(1.6),
            lyric_size_pt: Some(11.0),
            distances: SourceDistances {
                system: Some(9.0),
                staff: Some(6.5),
                part: Some(8.0),
                top_system: Some(7.0),
            },
            system_breaks: true,
            first_system_indent: Some(4.5),
            lyric_baseline: Some(8.2),
            lyric_verse_gap: Some(2.25),
            lyric_family: Some("Example Serif".into()),
            lines: SourceLineWidths {
                staff_line: Some(0.08),
                stem: Some(0.09),
                leger_line: Some(0.1),
                thin_barline: Some(0.11),
                hairpin: Some(0.12),
                smart_line: Some(0.13),
                dashes: Some(0.14),
                octave_line: Some(0.15),
                pedal: Some(0.16),
            },
            grace_size: Some(0.66),
            staff_scale: Some(1.08),
            measure_numbers: Some(SourceMeasureNumbers::Measure),
            even_margins: Some(SourceMargins {
                top: 10.0,
                right: 30.0,
                bottom: 11.0,
                left: 14.0,
            }),
        };
        let mut options = EngraveOptions::default();
        apply_source_layout(&mut options, &full);

        let layout = source_layout_of(&options);
        assert_eq!(layout.staff_scale, None);
        assert!(!layout.system_breaks);

        let mut back = EngraveOptions::default();
        apply_source_layout(&mut back, &layout);
        assert_eq!(back.page.size, options.page.size);
        let (a, b) = (back.page.margins, options.page.margins);
        assert!(close(a.top, b.top) && close(a.right, b.right));
        assert!(close(a.bottom, b.bottom) && close(a.left, b.left));
        assert!(close(back.staff.space_mm, options.staff.space_mm));
        assert!(close(back.lyrics.size, options.lyrics.size));
        assert_eq!(back.lyrics.family, options.lyrics.family);
        assert_eq!(back.lyrics.first_baseline, options.lyrics.first_baseline);
        assert!(close(back.lyrics.verse_gap, options.lyrics.verse_gap));
        let (a, b) = (back.system, options.system);
        assert!(close(a.gap, b.gap) && close(a.max_gap, b.max_gap));
        assert!(close(a.staff_gap, b.staff_gap) && close(a.part_gap, b.part_gap));
        assert!(close(a.group_gap, b.group_gap));
        assert_eq!(a.top_gap, Some(7.0));
        assert!(close(
            back.part_names.first_indent,
            options.part_names.first_indent
        ));
        assert_eq!(back.lines, options.lines);
        assert_eq!(back.graces.size, options.graces.size);
        assert_eq!(back.measure_numbers.show, options.measure_numbers.show);
        assert!(close(
            back.page.even_left.expect("mirrored"),
            options.page.even_left.expect("mirrored")
        ));

        // No source states "every fifth measure".
        options.measure_numbers.show = MeasureNumbers::Every(5);
        assert_eq!(source_layout_of(&options).measure_numbers, None);
    }
}
