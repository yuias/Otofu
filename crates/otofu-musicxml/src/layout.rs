//! Reads the page size, margins, staff space and lyric size and family a
//! MusicXML file's `<defaults>` declares, the distances it sets its staves and
//! systems apart by, the widths it draws its lines at, the size of its grace
//! notes, the size its staves are drawn at, which measures it numbers, how
//! its even pages' margins differ, whether its measures carry system or page
//! breaks of their own, and the size each page is restated at.
//!
//! Everything else `<defaults>` can carry, such as the other fonts, is out of
//! scope; see the crate documentation.

use std::collections::{BTreeMap, HashSet};

use otofu_format::{
    SourceDistances, SourceLayout, SourceLineWidths, SourceMargins, SourceMeasureNumbers,
    SourcePage,
};
use otofu_model::{Score, SourceBreak};

use crate::tree::Element;

/// Reads the page size, margins and staff space from a document's
/// `<defaults>`, plus the distances, the first system's left margin and the
/// verse baselines, which need no scale. Where `<defaults>` gives even and odd
/// pages their own margins, `margins` is the odd pair and `even_margins` the
/// even pair, if it only moves the page's text sideways (see
/// [`read_even_margins`]). A `<print>` element in a measure can restate
/// `<page-layout>` for a later page, but that restated size and its margins are
/// ignored even though the break itself is read elsewhere (see
/// `Measure::source_break`): honouring a later page's size without the break
/// that puts it in force would misapply it to the wrong page. Only the first
/// measure's `<print>` is read for the first system's margin. The staff size
/// is read twice: the first measure's by [`read_staff_scale`] into the layout,
/// and the sizes restated at later pages by [`read_page_sizes`] into the
/// score's measures.
pub(crate) fn read_source_layout(root: &Element) -> SourceLayout {
    // Distances, the first system's margin and the verse baselines are in
    // tenths of a staff space, so they need no scale.
    let distances = read_distances(root);
    let first_system_indent = read_first_system_indent(root);
    let (lyric_baseline, lyric_verse_gap) = read_verse_baselines(root);
    let lines = read_line_widths(root);
    let grace_size = read_grace_size(root);
    let staff_scale = read_staff_scale(root);
    let measure_numbers = read_measure_numbers(root);
    let Some(defaults) = root.child("defaults") else {
        return SourceLayout {
            distances,
            first_system_indent,
            lyric_baseline,
            lyric_verse_gap,
            lines,
            grace_size,
            staff_scale,
            measure_numbers,
            ..SourceLayout::default()
        };
    };
    // A point size and a family name need no scale to be read.
    let lyric_size_pt = read_lyric_size(defaults);
    let lyric_family = read_lyric_family(defaults);
    // Nothing below can be converted to millimetres without a scale, so a
    // missing or unusable one leaves every millimetre field unset rather than
    // a half-populated mix of scaled and unscaled numbers.
    let Some(mm_per_tenth) = read_scale(defaults) else {
        return SourceLayout {
            lyric_size_pt,
            lyric_family,
            distances,
            first_system_indent,
            lyric_baseline,
            lyric_verse_gap,
            lines,
            grace_size,
            staff_scale,
            measure_numbers,
            ..SourceLayout::default()
        };
    };

    let staff_space_mm = {
        let space = mm_per_tenth * 10.0;
        // Sanity range rather than a schema rule: the surveyed samples span
        // 1.0 to 1.81 mm, and a value far outside that is more likely a unit
        // mistake in the source file than a staff Otofu should reproduce.
        (0.5..=5.0).contains(&space).then_some(space as f32)
    };

    let page = defaults
        .child("page-layout")
        .and_then(|layout| read_page(layout, mm_per_tenth));
    let margins = defaults
        .child("page-layout")
        .and_then(|layout| read_margins(layout, mm_per_tenth, page));
    let even_margins = defaults
        .child("page-layout")
        .zip(margins)
        .and_then(|(layout, odd)| read_even_margins(layout, mm_per_tenth, page, odd));

    // Read from the measures, not from `<defaults>`, so it is set by the
    // caller once the score itself has been built; left `false` here.
    SourceLayout {
        page,
        margins,
        staff_space_mm,
        lyric_size_pt,
        distances,
        system_breaks: false,
        first_system_indent,
        lyric_baseline,
        lyric_verse_gap,
        lyric_family,
        lines,
        grace_size,
        staff_scale,
        measure_numbers,
        even_margins,
    }
}

/// The grace-note size `<defaults><appearance>` states, as a fraction. The
/// first `<note-size type="grace">` is the one read, even where its value is
/// unusable; a size above the full-sized note's is a unit mistake.
fn read_grace_size(root: &Element) -> Option<f32> {
    let percent: f64 = root
        .child("defaults")?
        .child("appearance")?
        .children("note-size")
        .find(|size| size.attribute("type") == Some("grace"))?
        .text()?
        .parse()
        .ok()?;
    let fraction = percent / 100.0;
    (fraction.is_finite() && fraction > 0.0 && fraction <= 1.0).then_some(fraction as f32)
}

/// The size every staff of the score states in its first measure, as a
/// fraction: `<attributes><staff-details><staff-size>`. A `staff-details`
/// with no `number` is staff 1, and a staff that states no size is 100. Finale
/// sets a page's staves at one size and restates it where a page changes. Only
/// the opening size is read here, as the document's staff space; the sizes
/// restated later are read per page by [`read_page_sizes`], as ratios to it.
///
/// `None` where the staves differ, where the size is 100, or where the size's
/// `scaling` (the notation's own scale, which `staff-size` is only a part of)
/// disagrees with it, because the size is then not a plain enlargement.
fn read_staff_scale(root: &Element) -> Option<f32> {
    let mut sizes = Vec::new();
    for part in root.children("part") {
        let Some(measure) = part.children("measure").next() else {
            continue;
        };
        let staves = measure
            .children("attributes")
            .filter_map(|attributes| attributes.child_text("staves")?.parse::<usize>().ok())
            .max()
            .unwrap_or(1)
            .max(1);
        let mut part_sizes = vec![100.0_f64; staves];
        for details in measure
            .children("attributes")
            .flat_map(|attributes| attributes.children("staff-details"))
        {
            let Some(size) = details.child("staff-size") else {
                continue;
            };
            let value: f64 = size.text()?.parse().ok()?;
            if size
                .attribute("scaling")
                .is_some_and(|scaling| scaling.parse::<f64>().ok() != Some(value))
            {
                return None;
            }
            let number = details
                .attribute("number")
                .and_then(|number| number.parse::<usize>().ok())
                .unwrap_or(1);
            if let Some(slot) = number.checked_sub(1).and_then(|i| part_sizes.get_mut(i)) {
                *slot = value;
            }
        }
        sizes.extend(part_sizes);
    }
    let first = *sizes.first()?;
    (first != 100.0 && (10.0..=400.0).contains(&first) && sizes.iter().all(|&size| size == first))
        .then_some((first / 100.0) as f32)
}

/// Sets `Measure::staff_size` where a source page opens at a size other than
/// the page before's, as a ratio to `base`, the scale [`read_staff_scale`] read
/// from the first measure (1.0 where it read none): the document's staff space
/// already includes it.
///
/// Each staff carries a current size, starting at 100 and updated by every
/// `<staff-size>` its measures state. A size stated inside a page therefore
/// takes effect at the next page start, where the size is sampled. Nothing is
/// set where a size does not parse, lies outside 10 to 400 or has a `scaling`
/// that disagrees with it (the cases [`read_staff_scale`] rejects), where the
/// staves disagree at a page start, or where a ratio falls outside what
/// `Measure::staff_size` can hold: the engraver draws a page at one size, so
/// staves of different sizes cannot be told from one page's size.
pub(crate) fn read_page_sizes(root: &Element, score: &mut Score, base: f32) {
    let measure_count = score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .map(|staff| staff.measures.len())
        .max()
        .unwrap_or(0);
    let mut is_start = vec![false; measure_count];
    for staff in score.parts.iter().flat_map(|part| &part.staves) {
        for (index, measure) in staff.measures.iter().enumerate() {
            if measure.source_break == Some(SourceBreak::Page) {
                is_start[index] = true;
            }
        }
    }

    // Every staff of every part, at each page start.
    let mut at_starts: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
    for part in root.children("part") {
        let staves = part
            .children("measure")
            .flat_map(|measure| measure.children("attributes"))
            .filter_map(|attributes| attributes.child_text("staves")?.parse::<usize>().ok())
            .max()
            .unwrap_or(1)
            .max(1);
        let mut sizes = vec![100.0_f64; staves];
        for (index, measure) in part.children("measure").enumerate() {
            for details in measure
                .children("attributes")
                .flat_map(|attributes| attributes.children("staff-details"))
            {
                let Some(size) = details.child("staff-size") else {
                    continue;
                };
                let Some(value) = size.text().and_then(|text| text.parse::<f64>().ok()) else {
                    return;
                };
                if !(10.0..=400.0).contains(&value)
                    || size
                        .attribute("scaling")
                        .is_some_and(|scaling| scaling.parse::<f64>().ok() != Some(value))
                {
                    return;
                }
                let number = details
                    .attribute("number")
                    .and_then(|number| number.parse::<usize>().ok())
                    .unwrap_or(1);
                if let Some(slot) = number.checked_sub(1).and_then(|i| sizes.get_mut(i)) {
                    *slot = value;
                }
            }
            if is_start.get(index) == Some(&true) {
                at_starts.entry(index).or_default().extend(&sizes);
            }
        }
    }

    let mut changes = Vec::new();
    let mut previous = 10000.0_f64;
    for (index, sizes) in &at_starts {
        let size = sizes[0];
        if sizes.iter().any(|&other| other != size) {
            return;
        }
        let ratio = (size / (100.0 * f64::from(base)) * 10000.0).round();
        if !(1000.0..=40000.0).contains(&ratio) {
            return;
        }
        if ratio != previous {
            changes.push((*index, ratio as u16));
        }
        previous = ratio;
    }
    for staff in score.parts.iter_mut().flat_map(|part| &mut part.staves) {
        for &(index, ratio) in &changes {
            if let Some(measure) = staff.measures.get_mut(index) {
                measure.staff_size = Some(ratio);
            }
        }
    }
}

/// The score's choice of measure numbers: the first
/// `<print><measure-numbering>` of the first part. Finale writes the score's
/// choice there and `none` in every other part, so reading any `none` as
/// "hide" would hide the numbers of scores that show them. A later change in
/// the first part is not read: the engraver numbers a whole score one way.
fn read_measure_numbers(root: &Element) -> Option<SourceMeasureNumbers> {
    let numbering = root
        .child("part")?
        .children("measure")
        .filter_map(|measure| measure.child("print")?.child("measure-numbering"))
        .next()?;
    match numbering.text()? {
        "none" => Some(SourceMeasureNumbers::None),
        "system" => Some(SourceMeasureNumbers::System),
        "measure" => Some(SourceMeasureNumbers::Measure),
        _ => None,
    }
}

/// The widths `<defaults><appearance>` states for its lines; see
/// [`SourceLineWidths`]. The first `<line-width>` of a type is the one read,
/// even where its value is unusable. A width above one staff space is a unit
/// mistake: a stem or staff line that thick would hide the notes.
fn read_line_widths(root: &Element) -> SourceLineWidths {
    let Some(appearance) = root
        .child("defaults")
        .and_then(|defaults| defaults.child("appearance"))
    else {
        return SourceLineWidths::default();
    };
    let width = |kind: &str| {
        let tenths: f64 = appearance
            .children("line-width")
            .find(|width| width.attribute("type") == Some(kind))?
            .text()?
            .parse()
            .ok()?;
        let spaces = tenths / 10.0;
        (spaces.is_finite() && spaces > 0.0 && spaces <= 1.0).then_some(spaces as f32)
    };
    SourceLineWidths {
        staff_line: width("staff"),
        stem: width("stem"),
        leger_line: width("leger"),
        thin_barline: width("light barline"),
        hairpin: width("wedge"),
        smart_line: width("ending"),
        dashes: width("dashes"),
        octave_line: width("octave shift"),
        pedal: width("pedal"),
    }
}

/// The family the first `<lyric-font>` with a `font-family` names, `None`
/// where there is none or it names only generic keywords. The attribute is a
/// comma-separated list that may be quoted and may end in a generic fallback
/// (`'Book Antiqua', serif`), so the first entry that is not a keyword is the
/// one a face could answer to.
fn read_lyric_family(defaults: &Element) -> Option<String> {
    const GENERIC: [&str; 9] = [
        "music",
        "engraved",
        "handwritten",
        "text",
        "serif",
        "sans-serif",
        "cursive",
        "fantasy",
        "monospace",
    ];
    defaults
        .children("lyric-font")
        .find_map(|font| font.attribute("font-family"))?
        .split(',')
        .map(|entry| {
            let entry = entry.trim();
            ["\"", "'"]
                .iter()
                .find_map(|quote| entry.strip_prefix(quote)?.strip_suffix(quote))
                .unwrap_or(entry)
                .trim()
        })
        .find(|entry| {
            !entry.is_empty()
                && !GENERIC
                    .iter()
                    .any(|generic| entry.eq_ignore_ascii_case(generic))
        })
        .map(str::to_owned)
}

/// The first `<lyric-font>`'s `font-size` in points, `None` where there is
/// none or it is not a number in a range a page could use. A file can name a
/// font per verse; the first is the one Finale writes for them all. A CSS
/// keyword size (`medium` and the like) names no size Otofu can scale, so it
/// is read as none.
fn read_lyric_size(defaults: &Element) -> Option<f32> {
    let size: f32 = defaults
        .children("lyric-font")
        .find_map(|font| font.attribute("font-size"))?
        .parse()
        .ok()?;
    (size.is_finite() && (4.0..=36.0).contains(&size)).then_some(size)
}

/// The distances a file sets its systems and staves apart by; see
/// [`SourceDistances`].
fn read_distances(root: &Element) -> SourceDistances {
    let defaults = root.child("defaults");
    let default_system = defaults
        .and_then(|defaults| defaults.child("system-layout"))
        .and_then(|layout| read_distance(layout, "system-distance"));
    let default_top_system = defaults
        .and_then(|defaults| defaults.child("system-layout"))
        .and_then(|layout| read_distance(layout, "top-system-distance"));
    // A `<staff-layout>` in `<defaults>` with no `number` applies to every
    // staff, so it stands for both kinds of staff boundary; one numbered
    // above 1 only for the staves inside a part.
    let default_staff = |inside_part: bool| {
        defaults.and_then(|defaults| {
            defaults
                .children("staff-layout")
                .filter(|layout| match layout.attribute("number") {
                    None => true,
                    Some(number) => (number != "1") == inside_part,
                })
                .find_map(|layout| read_distance(layout, "staff-distance"))
        })
    };

    let mut system = Vec::new();
    let mut staff = Vec::new();
    let mut part = Vec::new();
    // Every part may restate a system's `<print>`; the first part that gives
    // a measure a system distance is the one counted.
    let mut systems_seen = HashSet::new();
    let mut page_top = None;
    for (part_index, source_part) in root.children("part").enumerate() {
        for (measure_index, measure) in source_part.children("measure").enumerate() {
            let Some(print) = measure.child("print") else {
                continue;
            };
            if let Some(distance) = print
                .child("system-layout")
                .and_then(|layout| read_distance(layout, "system-distance"))
                && systems_seen.insert(measure_index)
            {
                system.push(distance);
            }
            // The first measure's `<print>` states the distance under the
            // title of page one, which Otofu's heading already places; only
            // a print that opens a later page gives the distance this means.
            if page_top.is_none() && measure_index > 0 && print.attribute("new-page") == Some("yes")
            {
                page_top = print
                    .child("system-layout")
                    .and_then(|layout| read_distance(layout, "top-system-distance"));
            }
            for layout in print.children("staff-layout") {
                let Some(distance) = read_distance(layout, "staff-distance") else {
                    continue;
                };
                match layout.attribute("number").unwrap_or("1") {
                    // The first part's first staff opens the system; there
                    // is nothing above it to be distant from.
                    "1" if part_index == 0 => {}
                    "1" => part.push(distance),
                    _ => staff.push(distance),
                }
            }
        }
    }
    SourceDistances {
        system: median(system).or(default_system),
        staff: median(staff).or_else(|| default_staff(true)),
        part: median(part).or_else(|| default_staff(false)),
        // One score-wide value: the `<defaults>` one where there is one, else
        // the first later page's own, since Otofu keeps a single setting.
        top_system: default_top_system.or(page_top),
    }
}

/// The left margin the source gives its first system, in staff spaces: the
/// first measure's `<print>` of the first part that states one, else the
/// `<defaults>`. Only measure index 0 counts, whatever its number, so a later
/// system's restated margin is not mistaken for the score's opening one.
fn read_first_system_indent(root: &Element) -> Option<f32> {
    let margin = |layout: &Element| {
        layout
            .child("system-layout")
            .and_then(|layout| layout.child("system-margins"))
            .and_then(|margins| read_distance(margins, "left-margin"))
    };
    root.children("part")
        .filter_map(|part| part.children("measure").next())
        .filter_map(|measure| measure.child("print"))
        .find_map(margin)
        .or_else(|| root.child("defaults").and_then(margin))
}

/// Where the source puts its verses: the first verse's baseline and the step
/// to the next, in staff spaces below the staff's top line; see
/// [`SourceLayout::lyric_baseline`] and [`SourceLayout::lyric_verse_gap`].
///
/// A file written by an exporter that places every syllable states one
/// `default-y` per verse, so the median per verse is that value, and a stray
/// syllable the user dragged elsewhere does not move the verse. Verse numbers
/// follow the lyric reader: the `number` attribute, else the lyric's position
/// among the note's `<lyric>` children.
fn read_verse_baselines(root: &Element) -> (Option<f32>, Option<f32>) {
    let mut verses: BTreeMap<u8, Vec<f32>> = BTreeMap::new();
    for note in root
        .children("part")
        .flat_map(|part| part.children("measure"))
        .flat_map(|measure| measure.children("note"))
    {
        for (index, lyric) in note.children("lyric").enumerate() {
            let number = lyric
                .attribute("number")
                .and_then(|number| number.parse().ok())
                .or_else(|| u8::try_from(index + 1).ok());
            let depth = lyric
                .attribute("default-y")
                .and_then(|y| y.parse::<f32>().ok())
                .map(|tenths| -tenths);
            // A positive `default-y` is a verse above the staff, which Otofu
            // does not place; a depth beyond 40 sp is a unit mistake.
            if let (Some(number), Some(depth)) = (number, depth)
                && depth.is_finite()
                && depth > 0.0
                && depth <= 400.0
            {
                verses.entry(number).or_default().push(depth);
            }
        }
    }
    let medians: Vec<f32> = (1..=u8::MAX)
        .map_while(|number| verses.remove(&number).and_then(median))
        .collect();
    let baseline = medians.first().map(|tenths| tenths / 10.0);
    let gap = match (medians.first(), medians.last()) {
        (Some(first), Some(last)) if medians.len() >= 2 => {
            Some((last - first) / (medians.len() - 1) as f32 / 10.0)
        }
        _ => None,
    };
    (baseline, gap.filter(|gap| (0.5..=10.0).contains(gap)))
}

/// A distance element's value in staff spaces, `None` unless it parses to a
/// finite number in a range a page could use. The bound is a sanity check
/// rather than a schema rule: a negative or enormous distance is more likely
/// a mistake in the file than a layout to reproduce.
fn read_distance(layout: &Element, name: &str) -> Option<f32> {
    let tenths: f64 = layout.child_text(name)?.parse().ok()?;
    let spaces = tenths / 10.0;
    (spaces.is_finite() && (0.0..=100.0).contains(&spaces)).then_some(spaces as f32)
}

fn median(mut values: Vec<f32>) -> Option<f32> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f32::total_cmp);
    let middle = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        (values[middle - 1] + values[middle]) / 2.0
    } else {
        values[middle]
    })
}

/// True where any measure of the score, on any part or staff, starts a new
/// system or page in the source.
pub(crate) fn has_system_breaks(score: &Score) -> bool {
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .any(|measure| measure.source_break.is_some())
}

/// `<millimeters>` / `<tenths>`, `None` unless both parse to a finite,
/// positive number.
fn read_scale(defaults: &Element) -> Option<f64> {
    let scaling = defaults.child("scaling")?;
    let millimeters: f64 = scaling.child_text("millimeters")?.parse().ok()?;
    let tenths: f64 = scaling.child_text("tenths")?.parse().ok()?;
    let positive = |value: f64| value.is_finite() && value > 0.0;
    (positive(millimeters) && positive(tenths)).then_some(millimeters / tenths)
}

fn read_page(layout: &Element, mm_per_tenth: f64) -> Option<SourcePage> {
    let height: f64 = layout.child_text("page-height")?.parse().ok()?;
    let width: f64 = layout.child_text("page-width")?.parse().ok()?;
    let positive = |value: f64| value.is_finite() && value > 0.0;
    (positive(height) && positive(width)).then_some(SourcePage {
        width_mm: (width * mm_per_tenth) as f32,
        height_mm: (height * mm_per_tenth) as f32,
    })
}

/// The `<page-margins>` to read when a file states several: `type="both"`
/// first, else `type="odd"` (page 1 is odd, and the first page is the one
/// most of a short score sits on), else one with no `type`, else the first.
fn choose_page_margins(layout: &Element) -> Option<&Element> {
    let with_type = |wanted: &str| {
        layout
            .children("page-margins")
            .find(|element| element.attribute("type") == Some(wanted))
    };
    with_type("both")
        .or_else(|| with_type("odd"))
        .or_else(|| {
            layout
                .children("page-margins")
                .find(|element| element.attribute("type").is_none())
        })
        .or_else(|| layout.children("page-margins").next())
}

fn read_margins(
    layout: &Element,
    mm_per_tenth: f64,
    page: Option<SourcePage>,
) -> Option<SourceMargins> {
    parse_margins(choose_page_margins(layout)?, mm_per_tenth, page)
}

/// The margins of the even pages, where the file mirrors them: it gives `even`
/// and `odd` pages their own `<page-margins>` and none for `both`, and the
/// even pair has the odd pair's top, bottom and combined left and right.
/// Such a page is the odd one moved sideways, which is what Otofu can draw;
/// any other even page would need a line width of its own, so the odd pair
/// stands for every page.
fn read_even_margins(
    layout: &Element,
    mm_per_tenth: f64,
    page: Option<SourcePage>,
    odd: SourceMargins,
) -> Option<SourceMargins> {
    let with_type = |wanted: &str| {
        layout
            .children("page-margins")
            .find(|element| element.attribute("type") == Some(wanted))
    };
    if with_type("both").is_some() || with_type("odd").is_none() {
        return None;
    }
    let even = parse_margins(with_type("even")?, mm_per_tenth, page)?;
    // The source states tenths to a fraction of a tenth at most.
    let tolerance = (0.5 * mm_per_tenth) as f32;
    let alike = |a: f32, b: f32| (a - b).abs() <= tolerance;
    (alike(even.top, odd.top)
        && alike(even.bottom, odd.bottom)
        && alike(even.left + even.right, odd.left + odd.right))
    .then_some(even)
}

fn parse_margins(
    chosen: &Element,
    mm_per_tenth: f64,
    page: Option<SourcePage>,
) -> Option<SourceMargins> {
    let left: f64 = chosen.child_text("left-margin")?.parse().ok()?;
    let right: f64 = chosen.child_text("right-margin")?.parse().ok()?;
    let top: f64 = chosen.child_text("top-margin")?.parse().ok()?;
    let bottom: f64 = chosen.child_text("bottom-margin")?.parse().ok()?;
    let non_negative = |value: f64| value.is_finite() && value >= 0.0;
    if ![left, right, top, bottom].into_iter().all(non_negative) {
        return None;
    }

    let margins = SourceMargins {
        top: (top * mm_per_tenth) as f32,
        right: (right * mm_per_tenth) as f32,
        bottom: (bottom * mm_per_tenth) as f32,
        left: (left * mm_per_tenth) as f32,
    };
    // Margins that would leave no room on the page are more likely a unit or
    // sign mistake than a page Otofu should reproduce; the page size itself
    // is still usable.
    let leaves_no_room = page.is_some_and(|page| {
        margins.left + margins.right >= page.width_mm
            || margins.top + margins.bottom >= page.height_mm
    });
    (!leaves_no_room).then_some(margins)
}
