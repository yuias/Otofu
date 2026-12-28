//! `<defaults>`, the first measure's `<print>`, and the other places a page
//! setting is written, all from a [`SourceLayout`].

use otofu_format::{SourceLayout, SourceMargins, SourceMeasureNumbers};

use super::Xml;

/// A number as the schema's decimals want it. Rounded, so that a value
/// converted from `f32` or through a scale does not carry float noise.
fn decimal(value: f64) -> String {
    round_decimal(value).to_string()
}

fn round_decimal(value: f64) -> f64 {
    (value * 1e4).round() / 1e4
}

/// Millimetres per tenth, from the staff space; `None` when the layout states
/// none, and nothing given in millimetres can then be written. It is the scale
/// the file states, from the rounded `<millimeters>`, so that a reader gets
/// back the sizes written in tenths.
fn mm_per_tenth(layout: &SourceLayout) -> Option<f64> {
    // Forty tenths are four staff spaces.
    layout
        .staff_space_mm
        .map(|space| round_decimal(f64::from(space) * 4.0) / 40.0)
}

fn page_margins(xml: &mut Xml, kind: &str, margins: &SourceMargins, mm_per_tenth: f64) {
    let SourceMargins {
        top,
        right,
        bottom,
        left,
    } = margins;
    xml.open("page-margins", &[("type", kind)]);
    for (name, value) in [
        ("left-margin", left),
        ("right-margin", right),
        ("top-margin", top),
        ("bottom-margin", bottom),
    ] {
        xml.text(name, &[], &decimal(f64::from(*value) / mm_per_tenth));
    }
    xml.close("page-margins");
}

/// The page, the distances, the line widths and the lyric font. The first
/// system's margin and the measure numbering are in the first measure's
/// `<print>` instead, and the staff size is in `<attributes>`.
pub(super) fn defaults(xml: &mut Xml, layout: &SourceLayout) {
    let SourceLayout {
        page,
        margins,
        staff_space_mm,
        lyric_size_pt,
        distances,
        system_breaks: _,
        states_pages: _,
        first_system_indent: _,
        lyric_baselines: _,
        lyric_verse_gap: _,
        lyric_family,
        lines,
        grace_size,
        staff_scale: _,
        measure_numbers: _,
        even_margins,
    } = layout;
    let scale = mm_per_tenth(layout);
    let page_layout = scale.is_some() && (page.is_some() || margins.is_some());
    let widths = [
        ("staff", lines.staff_line),
        ("stem", lines.stem),
        ("leger", lines.leger_line),
        ("light barline", lines.thin_barline),
        ("wedge", lines.hairpin),
        ("ending", lines.smart_line),
        ("dashes", lines.dashes),
        ("octave shift", lines.octave_line),
        ("pedal", lines.pedal),
    ];
    let appearance = grace_size.is_some() || widths.iter().any(|(_, width)| width.is_some());
    let lyric_font = lyric_size_pt.is_some() || lyric_family.is_some();
    if !(staff_space_mm.is_some()
        || page_layout
        || distances.system.is_some()
        || distances.staff.is_some()
        || distances.part.is_some()
        || distances.top_system.is_some()
        || appearance
        || lyric_font)
    {
        return;
    }

    xml.open("defaults", &[]);
    if let Some(space) = staff_space_mm {
        xml.open("scaling", &[]);
        // Forty tenths are four staff spaces.
        xml.text("millimeters", &[], &decimal(f64::from(*space) * 4.0));
        xml.text("tenths", &[], "40");
        xml.close("scaling");
    }
    if let Some(scale) = scale.filter(|_| page_layout) {
        xml.open("page-layout", &[]);
        if let Some(page) = page {
            xml.text(
                "page-height",
                &[],
                &decimal(f64::from(page.height_mm) / scale),
            );
            xml.text(
                "page-width",
                &[],
                &decimal(f64::from(page.width_mm) / scale),
            );
        }
        if let Some(odd) = margins {
            match even_margins {
                Some(even) => {
                    page_margins(xml, "odd", odd, scale);
                    // The even pages differ in which side the gutter is on
                    // only: the same text width and the same top and bottom.
                    let mirrored = SourceMargins {
                        right: odd.left + odd.right - even.left,
                        left: even.left,
                        ..*odd
                    };
                    page_margins(xml, "even", &mirrored, scale);
                }
                None => page_margins(xml, "both", odd, scale),
            }
        }
        xml.close("page-layout");
    }
    if distances.system.is_some() || distances.top_system.is_some() {
        xml.open("system-layout", &[]);
        if let Some(distance) = distances.system {
            xml.text("system-distance", &[], &decimal(f64::from(distance) * 10.0));
        }
        if let Some(distance) = distances.top_system {
            xml.text(
                "top-system-distance",
                &[],
                &decimal(f64::from(distance) * 10.0),
            );
        }
        xml.close("system-layout");
    }
    // The reader reads a numbered layout above 1 as the staves inside a part,
    // and number 1 as the boundary between parts.
    for (number, distance) in [("2", distances.staff), ("1", distances.part)] {
        if let Some(distance) = distance {
            xml.open("staff-layout", &[("number", number)]);
            xml.text("staff-distance", &[], &decimal(f64::from(distance) * 10.0));
            xml.close("staff-layout");
        }
    }
    if appearance {
        xml.open("appearance", &[]);
        for (kind, width) in widths {
            if let Some(width) = width {
                xml.text(
                    "line-width",
                    &[("type", kind)],
                    &decimal(f64::from(width) * 10.0),
                );
            }
        }
        if let Some(size) = grace_size {
            xml.text(
                "note-size",
                &[("type", "grace")],
                &decimal(f64::from(*size) * 100.0),
            );
        }
        xml.close("appearance");
    }
    if lyric_font {
        let size = lyric_size_pt.map(|size| decimal(f64::from(size)));
        let mut attributes = Vec::new();
        if let Some(family) = lyric_family {
            attributes.push(("font-family", family.as_str()));
        }
        if let Some(size) = &size {
            attributes.push(("font-size", size.as_str()));
        }
        xml.empty("lyric-font", &attributes);
    }
    xml.close("defaults");
}

/// The first system's left margin and the measure numbering, which the reader
/// takes from the first measure of the first part.
pub(super) fn first_print(xml: &mut Xml, layout: &SourceLayout) {
    let SourceLayout {
        page: _,
        margins: _,
        staff_space_mm: _,
        lyric_size_pt: _,
        distances: _,
        system_breaks: _,
        states_pages: _,
        first_system_indent,
        lyric_baselines: _,
        lyric_verse_gap: _,
        lyric_family: _,
        lines: _,
        grace_size: _,
        staff_scale: _,
        measure_numbers,
        even_margins: _,
    } = layout;
    if first_system_indent.is_none() && measure_numbers.is_none() {
        return;
    }
    xml.open("print", &[]);
    if let Some(indent) = first_system_indent {
        // In `<defaults>` it would indent every system.
        xml.open("system-layout", &[]);
        xml.open("system-margins", &[]);
        xml.text("left-margin", &[], &decimal(f64::from(*indent) * 10.0));
        xml.text("right-margin", &[], "0");
        xml.close("system-margins");
        xml.close("system-layout");
    }
    if let Some(numbers) = measure_numbers {
        xml.text(
            "measure-numbering",
            &[],
            match numbers {
                SourceMeasureNumbers::None => "none",
                SourceMeasureNumbers::System => "system",
                SourceMeasureNumbers::Measure => "measure",
            },
        );
    }
    xml.close("print");
}

/// `<staff-size>` as a percentage, where the layout states a scale or the
/// measure carries a page staff size. The model's size is a ratio to the
/// document's staff space, which already holds the layout's scale, so the
/// written size is the product of the two.
pub(super) fn staff_size(layout: &SourceLayout, ratio: Option<u16>) -> Option<String> {
    if layout.staff_scale.is_none() && ratio.is_none() {
        return None;
    }
    let scale = layout.staff_scale.map_or(1.0, f64::from);
    let ratio = ratio.map_or(1.0, |ratio| f64::from(ratio) / 10_000.0);
    Some(decimal(scale * 100.0 * ratio))
}

/// Where a verse's syllables sit below the staff, as the `default-y` of a
/// lyric, in tenths: the verse's own baseline, or for a verse past the stated
/// ones the step per verse below the deepest of them. Without baselines the
/// layout places nothing, and without a step such a verse shares the deepest
/// row.
pub(super) fn lyric_default_y(layout: &SourceLayout, verse: u8) -> Option<String> {
    let baselines = &layout.lyric_baselines;
    let index = usize::from(verse.max(1)) - 1;
    let depth = match baselines.get(index) {
        Some(depth) => f64::from(*depth),
        None => {
            let deepest = f64::from(baselines.iter().copied().reduce(f32::max)?);
            let step = f64::from(layout.lyric_verse_gap.unwrap_or(0.0));
            deepest + (index + 1 - baselines.len()) as f64 * step
        }
    };
    Some(decimal(-depth * 10.0))
}

/// Where a credit sits on the first page, as attributes of its
/// `<credit-words>`. Empty unless the layout states a page, because a position
/// means nothing without one.
pub(super) fn credit_position(layout: &SourceLayout, kind: &str) -> Vec<(&'static str, String)> {
    let (Some(page), Some(scale)) = (layout.page, mm_per_tenth(layout)) else {
        return Vec::new();
    };
    let width = f64::from(page.width_mm) / scale;
    let height = f64::from(page.height_mm) / scale;
    let margin = |side: fn(&SourceMargins) -> f32| {
        layout
            .margins
            .as_ref()
            .map_or(0.0, |margins| f64::from(side(margins)) / scale)
    };
    let (top, bottom) = (margin(|m| m.top), margin(|m| m.bottom));
    let (left, right) = (margin(|m| m.left), margin(|m| m.right));
    // Title and subtitle are centred at the top, the composer and arranger
    // at the top right, the lyricist at the top left, and the rights line at
    // the bottom centre, one line below another.
    let (x, y, justify, valign) = match kind {
        "title" => (width / 2.0, height - top - 30.0, "center", "top"),
        "subtitle" => (width / 2.0, height - top - 60.0, "center", "top"),
        "composer" => (width - right, height - top - 90.0, "right", "top"),
        "arranger" => (width - right, height - top - 120.0, "right", "top"),
        "lyricist" => (left, height - top - 90.0, "left", "top"),
        "rights" => (width / 2.0, bottom + 20.0, "center", "bottom"),
        other => unreachable!("{other} is not a credit type written"),
    };
    vec![
        ("default-x", decimal(x)),
        ("default-y", decimal(y)),
        ("justify", justify.to_owned()),
        ("valign", valign.to_owned()),
    ]
}
