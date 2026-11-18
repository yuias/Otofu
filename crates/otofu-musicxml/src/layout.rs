//! Reads the page size, margins, staff space and lyric size and family a
//! MusicXML file's `<defaults>` declares, the distances it sets its staves and
//! systems apart by, the widths it draws its lines at, the size of its grace
//! notes, and whether its measures carry system or page breaks of their own.
//!
//! Everything else `<defaults>` can carry, such as the other fonts, is out of
//! scope; see the crate documentation.

use std::collections::{BTreeMap, HashSet};

use otofu_model::Score;

use crate::tree::Element;

/// The page and staff size a MusicXML file's `<defaults>` declares, in
/// millimetres, the distances between its staves and systems, in staff
/// spaces, the widths of its lines, the size of its grace notes, and whether
/// its measures carry system or page breaks of their own. Every
/// page/margin/staff/distance/indent/verse-baseline/grace field is `None`
/// where the file does not say, or says something unusable.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SourceLayout {
    /// The page's printed size.
    pub page: Option<SourcePage>,
    /// The page's margins, from the file's `<page-margins>`.
    pub margins: Option<SourceMargins>,
    /// One staff space: `<millimeters>` / `<tenths>` x 10.
    pub staff_space_mm: Option<f32>,
    /// The point size of the lyrics, from `<lyric-font>`.
    pub lyric_size_pt: Option<f32>,
    /// The distances between staves and between systems.
    pub distances: SourceDistances,
    /// Whether any measure of the file starts a new system or page.
    pub system_breaks: bool,
    /// How far the score's first system is set in from the left page margin,
    /// in staff spaces: the first measure's `<print><system-layout>
    /// <system-margins><left-margin>` (from the first part, in part order,
    /// whose first measure states one), else `<defaults><system-layout>
    /// <system-margins><left-margin>`. In tenths of a staff space, so it needs
    /// no scale.
    pub first_system_indent: Option<f32>,
    /// The first verse's baseline below the staff's top line, in staff spaces:
    /// the median `-default-y / 10` of every verse-1 `<lyric>` that has one.
    /// In tenths of a staff space, so it needs no scale.
    pub lyric_baseline: Option<f32>,
    /// The step from one verse's baseline to the next, in staff spaces:
    /// `(m_n - m_1) / (n - 1)` over the per-verse medians `m_1..m_n` of the
    /// longest run of verses 1..=n that all have one; `None` below two verses.
    pub lyric_verse_gap: Option<f32>,
    /// The family the lyrics are set in, from the first `<lyric-font>` with a
    /// `font-family`: its first entry that is not a generic keyword.
    pub lyric_family: Option<String>,
    /// The widths the file draws its lines at.
    pub lines: SourceLineWidths,
    /// The size a grace note is drawn at, as a fraction of a full-sized
    /// note's, from `<note-size type="grace">` (a percentage) in
    /// `<defaults><appearance>`. Within `(0, 1]`.
    pub grace_size: Option<f32>,
}

/// A page's printed size, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourcePage {
    /// The page's width.
    pub width_mm: f32,
    /// The page's height.
    pub height_mm: f32,
}

/// A page's margins, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceMargins {
    /// Top margin.
    pub top: f32,
    /// Right margin.
    pub right: f32,
    /// Bottom margin.
    pub bottom: f32,
    /// Left margin.
    pub left: f32,
}

/// How far apart a file sets its staves and systems, in staff spaces, each
/// measured from the bottom line above to the top line below.
///
/// A file can restate these per system in a `<print>`, and an exporter that
/// lays the page out itself (Finale does) writes the distances it actually
/// drew there, varying from system to system, while `<defaults>` keeps a
/// house value the page may never use. Otofu's settings hold one number per
/// kind of boundary, so each is the median of the `<print>` values where
/// there are any, which is the distance most systems were drawn at, and the
/// `<defaults>` value otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SourceDistances {
    /// Between two systems.
    pub system: Option<f32>,
    /// Between two staves of one part, such as a piano's two hands.
    pub staff: Option<f32>,
    /// Between the last staff of one part and the first of the next.
    pub part: Option<f32>,
}

/// The line widths a source's `<defaults><appearance>` states, in staff
/// spaces (its `line-width` tenths / 10), `None` where it does not say or
/// says something unusable.
///
/// Finale exports its one smart-line width as type `ending`, and uses it for
/// the dashes of a words line; so `smart_line` is the width of every smart line
/// that has no type of its own, and the octave and pedal lines take it by
/// assumption (no source measured states them separately). `dashes`,
/// `octave_line` and `pedal` are read because a source from another program
/// may state them, and `ending` can mean a repeat ending's line there.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SourceLineWidths {
    /// Type `staff`.
    pub staff_line: Option<f32>,
    /// Type `stem`.
    pub stem: Option<f32>,
    /// Type `leger`: a ledger line's thickness.
    pub leger_line: Option<f32>,
    /// Type `light barline`.
    pub thin_barline: Option<f32>,
    /// Type `wedge`.
    pub hairpin: Option<f32>,
    /// Type `ending`: see above.
    pub smart_line: Option<f32>,
    /// Type `dashes`: words dashes only.
    pub dashes: Option<f32>,
    /// Type `octave shift`.
    pub octave_line: Option<f32>,
    /// Type `pedal`.
    pub pedal: Option<f32>,
}

/// A score and the layout its file declared.
#[derive(Debug, Clone)]
pub struct Imported {
    /// The imported musical content.
    pub score: Score,
    /// The page size, margins and staff space the file's `<defaults>`
    /// declared, where it declared them, and whether any measure carries a
    /// system or page break of its own.
    pub layout: SourceLayout,
}

/// Reads the page size, margins and staff space from a document's
/// `<defaults>`, plus the distances, the first system's left margin and the
/// verse baselines, which need no scale. A `<print>` element in a measure can
/// restate `<page-layout>` for a later page, but that restated size is ignored
/// even though the break itself is read elsewhere (see
/// `Measure::source_break`): honouring a later page's size without the break
/// that puts it in force would misapply it to the wrong page. Only the first
/// measure's `<print>` is read for the first system's margin.
pub(crate) fn read_source_layout(root: &Element) -> SourceLayout {
    // Distances, the first system's margin and the verse baselines are in
    // tenths of a staff space, so they need no scale.
    let distances = read_distances(root);
    let first_system_indent = read_first_system_indent(root);
    let (lyric_baseline, lyric_verse_gap) = read_verse_baselines(root);
    let lines = read_line_widths(root);
    let grace_size = read_grace_size(root);
    let Some(defaults) = root.child("defaults") else {
        return SourceLayout {
            distances,
            first_system_indent,
            lyric_baseline,
            lyric_verse_gap,
            lines,
            grace_size,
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
    let chosen = choose_page_margins(layout)?;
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
