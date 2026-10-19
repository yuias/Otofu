//! Reads the page size, margins, staff space and lyric size a MusicXML
//! file's `<defaults>` declares, and whether its measures carry system or
//! page breaks of their own.
//!
//! Everything else `<defaults>` can carry — system and staff distances, the
//! other fonts, line widths — is out of scope; see the crate documentation.

use otofu_model::Score;

use crate::tree::Element;

/// The page and staff size a MusicXML file's `<defaults>` declares, in
/// millimetres, together with whether its measures carry system or page
/// breaks of their own. Every page/margin/staff field is `None` where the
/// file does not say, or says something unusable.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SourceLayout {
    /// The page's printed size.
    pub page: Option<SourcePage>,
    /// The page's margins, from the file's `<page-margins>`.
    pub margins: Option<SourceMargins>,
    /// One staff space: `<millimeters>` / `<tenths>` x 10.
    pub staff_space_mm: Option<f32>,
    /// The point size of the lyrics, from `<lyric-font>`.
    pub lyric_size_pt: Option<f32>,
    /// Whether any measure of the file starts a new system or page.
    pub system_breaks: bool,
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
/// `<defaults>`. Only `<defaults>` is read; a `<print>` element in a measure
/// can restate `<page-layout>` for a later page, but that restated size is
/// ignored even though the break itself is read elsewhere (see
/// `Measure::source_break`): honouring a later page's size without the
/// break that puts it in force would misapply it to the wrong page.
pub(crate) fn read_source_layout(root: &Element) -> SourceLayout {
    let Some(defaults) = root.child("defaults") else {
        return SourceLayout::default();
    };
    // A point size needs no scale to be read.
    let lyric_size_pt = read_lyric_size(defaults);
    // Nothing below can be converted to millimetres without a scale, so a
    // missing or unusable one leaves every millimetre field unset rather than
    // a half-populated mix of scaled and unscaled numbers.
    let Some(mm_per_tenth) = read_scale(defaults) else {
        return SourceLayout {
            lyric_size_pt,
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
        system_breaks: false,
    }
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
