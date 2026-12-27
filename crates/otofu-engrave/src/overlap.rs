//! Finds the marks of a staff's direction rows that stand on one another.
//!
//! The engraver tiers directions against each other from the same boxes
//! [`hit::bounds`] answers with, so this reads a finished [`Layout`] with them
//! and says where tiering missed: words over words, a line of dashes through a
//! word, a pedal's star past the system's right edge. It also says where a flag
//! runs into another note's head. It is a measuring tool, for the corpus as
//! much as for tests; it changes nothing.

use std::collections::HashMap;

use otofu_drawlist::Rect;

use crate::hit::bounds;
use crate::layout::{Layout, Mark, MarkKind, MarkRole, MeasureLayout, Source, StaffLayout};
use crate::metrics::Metrics;

/// How far two boxes must reach into one another, in staff spaces, along both
/// axes to count as overlapping. Boxes of marks that only touch differ in the
/// last decimals.
const MIN_OVERLAP: f32 = 0.01;

/// How far an item must stand past the system's right edge to be reported.
const MIN_BEYOND: f32 = 0.05;

/// How far right of a flag's start a head of its own chord can begin: a second
/// across an up stem starts at the stem.
const OWN_HEAD_REACH: f32 = 0.1;

/// Longest text a label keeps.
const LABEL_LENGTH: usize = 24;

/// What a group of marks of one source is, for pairing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ItemClass {
    Text,
    Line,
    Pedal,
    Dynamic,
    Hairpin,
    Fingering,
    Octave,
    Flag,
    Notehead,
}

impl ItemClass {
    /// The lower case name `inspect --overlaps` prints.
    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Line => "line",
            Self::Pedal => "pedal",
            Self::Dynamic => "dynamic",
            Self::Hairpin => "hairpin",
            Self::Fingering => "fingering",
            Self::Octave => "octave",
            Self::Flag => "flag",
            Self::Notehead => "notehead",
        }
    }
}

/// How a finding was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingKind {
    /// Two items overlap and at least one is words, a line or a pedal.
    Row,
    /// Two items overlap and neither is words, a line or a pedal.
    Other,
    /// An item stands past the system's right edge.
    Beyond,
}

impl FindingKind {
    /// The word `inspect --overlaps` prints.
    pub fn name(self) -> &'static str {
        match self {
            Self::Row => "row",
            Self::Other => "other",
            Self::Beyond => "beyond",
        }
    }
}

/// Two items that stand on one another, or one that stands past the edge.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub kind: FindingKind,
    /// Counted from 1.
    pub page: usize,
    /// Counted from 1, on its page.
    pub system: usize,
    /// Counted from 1, in its system.
    pub staff: usize,
    /// The number of the measure under the finding's centre.
    pub measure: u32,
    /// Class and label.
    pub a: (ItemClass, String),
    /// `None` for [`FindingKind::Beyond`].
    pub b: Option<(ItemClass, String)>,
    /// How wide the overlap is, or how far past the edge, in staff spaces.
    pub amount: f32,
}

/// A group of marks of one source that is checked as one thing.
struct Item<'a> {
    class: ItemClass,
    source: Option<Source>,
    marks: Vec<&'a Mark>,
    boxes: Vec<ItemBox<'a>>,
}

struct ItemBox<'a> {
    rect: Rect,
    mark: &'a Mark,
    /// Where a horizontal line runs, which lets the pieces of a dash run or a
    /// pedal line at one height become one box.
    line_y: Option<f32>,
}

/// Every overlap between the items of one staff's rows, or between the rows
/// of two neighbouring staves of one part (which share the gap between the
/// hands), and every item of them past its system's right edge, in page,
/// system, staff order, and every flag standing on another note's head.
///
/// An item is the marks of one source and role on one staff. The pieces of a
/// line at one height are one box, so that something standing in a gap between
/// dashes still counts. Marks of roles that are not rows (notes, slurs,
/// lyrics) are not looked at, flags on heads apart.
pub fn overlaps(layout: &Layout, metrics: &Metrics) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (page_index, page) in layout.pages.iter().enumerate() {
        for (system_index, system) in page.systems.iter().enumerate() {
            let staff_items: Vec<Vec<Item>> = system
                .staves
                .iter()
                .map(|staff| items(staff, metrics))
                .collect();
            for (staff_index, staff) in system.staves.iter().enumerate() {
                let at = |kind, centre: f32, a, b, amount| Finding {
                    kind,
                    page: page_index + 1,
                    system: system_index + 1,
                    staff: staff_index + 1,
                    measure: measure_under(staff, centre),
                    a,
                    b,
                    amount,
                };
                let marks = staff
                    .marks
                    .iter()
                    .chain(staff.measures.iter().flat_map(|measure| &measure.marks));
                for flag in marks.clone() {
                    let MarkKind::Glyph(flag_glyph) = &flag.kind else {
                        continue;
                    };
                    if flag_glyph.role != MarkRole::Flag {
                        continue;
                    }
                    let flag_box = bounds(flag, metrics);
                    for head in marks.clone() {
                        let MarkKind::Glyph(head_glyph) = &head.kind else {
                            continue;
                        };
                        // The flag's own heads stand on its stem, which is
                        // where the flag starts, or left of it.
                        if head_glyph.role != MarkRole::Notehead
                            || head_glyph.position.x <= flag_glyph.position.x + OWN_HEAD_REACH
                        {
                            continue;
                        }
                        if let Some(shared) = intersection(&flag_box, &bounds(head, metrics)) {
                            findings.push(at(
                                FindingKind::Other,
                                (shared.left + shared.right) * 0.5,
                                (ItemClass::Flag, label(flag_glyph.glyph)),
                                Some((ItemClass::Notehead, label(head_glyph.glyph))),
                                shared.width(),
                            ));
                        }
                    }
                }
                let items = &staff_items[staff_index];
                // The next staff's items, where it is of the same part.
                let next: &[Item] = match system.staves.get(staff_index + 1) {
                    Some(below) if below.part == staff.part => &staff_items[staff_index + 1],
                    _ => &[],
                };
                for (index, item) in items.iter().enumerate() {
                    if item.class == ItemClass::Pedal {
                        // A "Ped." on its own star reads as one word.
                        for (first, glyph) in item.boxes.iter().enumerate() {
                            for other in &item.boxes[first + 1..] {
                                if let (MarkKind::Glyph(a), MarkKind::Glyph(b)) =
                                    (&glyph.mark.kind, &other.mark.kind)
                                    && let Some(shared) = intersection(&glyph.rect, &other.rect)
                                {
                                    findings.push(at(
                                        FindingKind::Row,
                                        (shared.left + shared.right) * 0.5,
                                        (ItemClass::Pedal, label(a.glyph)),
                                        Some((ItemClass::Pedal, label(b.glyph))),
                                        shared.width(),
                                    ));
                                }
                            }
                        }
                    }
                    for other in items[index + 1..].iter().chain(next) {
                        if item.source.is_some() && item.source == other.source {
                            continue;
                        }
                        // One finding per pair of items: the boxes that reach
                        // furthest into one another.
                        let shared = item
                            .boxes
                            .iter()
                            .flat_map(|a| other.boxes.iter().map(move |b| (a, b)))
                            .filter_map(|(a, b)| intersection(&a.rect, &b.rect))
                            .max_by(|a, b| a.width().total_cmp(&b.width()));
                        let Some(shared) = shared else { continue };
                        let on_row = |class| {
                            matches!(class, ItemClass::Text | ItemClass::Line | ItemClass::Pedal)
                        };
                        let kind = if on_row(item.class) || on_row(other.class) {
                            FindingKind::Row
                        } else {
                            FindingKind::Other
                        };
                        findings.push(at(
                            kind,
                            (shared.left + shared.right) * 0.5,
                            (item.class, item.label()),
                            Some((other.class, other.label())),
                            shared.width(),
                        ));
                    }
                    if matches!(
                        item.class,
                        ItemClass::Pedal
                            | ItemClass::Line
                            | ItemClass::Text
                            | ItemClass::Dynamic
                            | ItemClass::Hairpin
                    ) {
                        let furthest = item
                            .boxes
                            .iter()
                            .max_by(|a, b| a.rect.right.total_cmp(&b.rect.right));
                        if let Some(furthest) = furthest
                            && furthest.rect.right - system.right > MIN_BEYOND
                        {
                            findings.push(at(
                                FindingKind::Beyond,
                                (furthest.rect.left + furthest.rect.right) * 0.5,
                                (item.class, item.label()),
                                None,
                                furthest.rect.right - system.right,
                            ));
                        }
                    }
                }
            }
        }
    }
    findings
}

/// The items of one staff: its own marks and its measures', grouped by the
/// source and role they were drawn for.
fn items<'a>(staff: &'a StaffLayout, metrics: &Metrics) -> Vec<Item<'a>> {
    let mut groups: Vec<(Option<Source>, Vec<&Mark>)> = Vec::new();
    let mut index: HashMap<(Source, MarkRole), usize> = HashMap::new();
    let marks = staff
        .marks
        .iter()
        .chain(staff.measures.iter().flat_map(|measure| &measure.marks));
    for mark in marks {
        let role = mark.role();
        if !matches!(
            role,
            MarkRole::Direction
                | MarkRole::Pedal
                | MarkRole::Hairpin
                | MarkRole::Fingering
                | MarkRole::OctaveLine
        ) {
            continue;
        }
        match mark.source {
            Some(source) => {
                let group = *index.entry((source, role)).or_insert_with(|| {
                    groups.push((Some(source), Vec::new()));
                    groups.len() - 1
                });
                groups[group].1.push(mark);
            }
            None => groups.push((None, vec![mark])),
        }
    }

    groups
        .into_iter()
        .map(|(source, marks)| {
            let class = class_of(&marks);
            let mut boxes: Vec<ItemBox> = Vec::new();
            for mark in &marks {
                let mut rect = bounds(mark, metrics);
                let line_y = match &mark.kind {
                    MarkKind::Line(line)
                        if matches!(class, ItemClass::Line | ItemClass::Pedal)
                            && (line.from.y - line.to.y).abs() < 1e-3 =>
                    {
                        Some(line.from.y)
                    }
                    _ => None,
                };
                if let Some(y) = line_y
                    && let Some(run) = boxes
                        .iter_mut()
                        .find(|run| run.line_y.is_some_and(|run_y| (run_y - y).abs() < 1e-3))
                {
                    rect = Rect::new(
                        rect.left.min(run.rect.left),
                        rect.top.min(run.rect.top),
                        rect.right.max(run.rect.right),
                        rect.bottom.max(run.rect.bottom),
                    );
                    run.rect = rect;
                    continue;
                }
                boxes.push(ItemBox { rect, mark, line_y });
            }
            Item {
                class,
                source,
                marks,
                boxes,
            }
        })
        .collect()
}

/// What the marks of one source and role are.
fn class_of(marks: &[&Mark]) -> ItemClass {
    match marks[0].role() {
        MarkRole::Pedal => ItemClass::Pedal,
        MarkRole::Hairpin => ItemClass::Hairpin,
        MarkRole::Fingering => ItemClass::Fingering,
        MarkRole::OctaveLine => ItemClass::Octave,
        _ if marks.iter().all(|mark| {
            matches!(&mark.kind, MarkKind::Glyph(glyph) if glyph.glyph.starts_with("dynamic"))
        }) =>
        {
            ItemClass::Dynamic
        }
        _ if marks
            .iter()
            .all(|mark| matches!(mark.kind, MarkKind::Line(_))) =>
        {
            ItemClass::Line
        }
        _ => ItemClass::Text,
    }
}

impl Item<'_> {
    /// The words it sets, the glyph it is, or what class it is.
    fn label(&self) -> String {
        let text = self.marks.iter().find_map(|mark| match &mark.kind {
            MarkKind::Text(text) => Some(text.content.as_str()),
            _ => None,
        });
        match (text, self.marks.as_slice()) {
            (Some(text), _) => label(text),
            (None, [mark]) => match &mark.kind {
                MarkKind::Glyph(glyph) => label(glyph.glyph),
                _ => self.class.name().to_string(),
            },
            _ => self.class.name().to_string(),
        }
    }
}

/// `text` as a label of a tab-separated line: its first characters, with
/// nothing that would break the line.
fn label(text: &str) -> String {
    text.chars()
        .take(LABEL_LENGTH)
        .map(|letter| match letter {
            '\t' | '\n' | '\r' => ' ',
            letter => letter,
        })
        .collect()
}

/// The part of the two boxes that is shared, where it is more than
/// [`MIN_OVERLAP`] on both axes.
fn intersection(a: &Rect, b: &Rect) -> Option<Rect> {
    let shared = Rect::new(
        a.left.max(b.left),
        a.top.max(b.top),
        a.right.min(b.right),
        a.bottom.min(b.bottom),
    );
    (shared.width() > MIN_OVERLAP && shared.height() > MIN_OVERLAP).then_some(shared)
}

/// The number of the measure of `staff` that `x` falls in, or of the nearest
/// one where it falls outside them all. Zero for a staff with no measures.
fn measure_under(staff: &StaffLayout, x: f32) -> u32 {
    let distance = |measure: &MeasureLayout| (measure.left - x).max(x - measure.right).max(0.0);
    staff
        .measures
        .iter()
        .find(|measure| (measure.left..measure.right).contains(&x))
        .or_else(|| {
            staff
                .measures
                .iter()
                .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        })
        .map_or(0, |measure| measure.number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{GlyphMark, LineMark, PageLayout, SystemLayout, TextMark};
    use otofu_drawlist::{FontStyle, PageSize, Point, TextAlign};
    use otofu_model::Id;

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

    fn source(nth: u16) -> Source {
        Source::nth(Id::UNASSIGNED, nth)
    }

    /// Words of one staff space, starting at `x`, on a baseline at `y`.
    fn words(content: &str, x: f32, y: f32, from: Source) -> Mark {
        Mark {
            source: Some(from),
            kind: MarkKind::Text(TextMark {
                role: MarkRole::Direction,
                content: content.to_string(),
                position: Point::new(x, y),
                size: 1.0,
                align: TextAlign::Start,
                style: FontStyle::REGULAR,
                family: None,
            }),
        }
    }

    fn glyph(role: MarkRole, name: &'static str, x: f32, y: f32, from: Source) -> Mark {
        Mark {
            source: Some(from),
            kind: MarkKind::Glyph(GlyphMark {
                role,
                glyph: name,
                position: Point::new(x, y),
                scale: 1.0,
                rotation: 0,
            }),
        }
    }

    fn line(role: MarkRole, from: (f32, f32), to: (f32, f32), of: Source) -> Mark {
        Mark {
            source: Some(of),
            kind: MarkKind::Line(LineMark {
                role,
                from: Point::new(from.0, from.1),
                to: Point::new(to.0, to.1),
                thickness: 0.1,
            }),
        }
    }

    /// One page of one system of one staff, holding two measures each 50
    /// spaces wide, numbered 7 and 8, with `marks` on the staff.
    fn layout_of(marks: Vec<Mark>) -> Layout {
        let measure = |number, left, right| MeasureLayout {
            number,
            left,
            right,
            ..MeasureLayout::default()
        };
        Layout {
            pages: vec![PageLayout {
                size: PageSize::A4,
                staff_space_mm: 1.75,
                marks: Vec::new(),
                systems: vec![SystemLayout {
                    left: 0.0,
                    right: 100.0,
                    staves: vec![StaffLayout {
                        marks,
                        measures: vec![measure(7, 0.0, 50.0), measure(8, 50.0, 100.0)],
                        ..StaffLayout::default()
                    }],
                    marks: Vec::new(),
                }],
            }],
        }
    }

    fn found(marks: Vec<Mark>) -> Option<Vec<Finding>> {
        let font = bravura().or_else(|| {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            None
        })?;
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        Some(overlaps(&layout_of(marks), &metrics))
    }

    #[test]
    fn overlap_reports_words_over_words_as_row() {
        let Some(findings) = found(vec![
            words("Natural Harmonic", 10.0, 5.0, source(1)),
            words("VII", 14.0, 5.0, source(2)),
        ]) else {
            return;
        };
        assert_eq!(findings.len(), 1, "{findings:?}");
        let finding = &findings[0];
        assert_eq!(finding.kind, FindingKind::Row);
        assert_eq!((finding.page, finding.system, finding.staff), (1, 1, 1));
        assert_eq!(finding.a, (ItemClass::Text, "Natural Harmonic".to_string()));
        assert_eq!(finding.b, Some((ItemClass::Text, "VII".to_string())));
        assert!(finding.amount > 1.0, "{finding:?}");
    }

    #[test]
    fn overlap_counts_an_item_in_a_gap_between_dashes() {
        // Two dashes with a gap between them: the word stands in the gap and
        // touches neither dash, but the line is drawn through it.
        let Some(findings) = found(vec![
            line(MarkRole::Direction, (10.0, 5.0), (12.0, 5.0), source(1)),
            line(MarkRole::Direction, (20.0, 5.0), (22.0, 5.0), source(1)),
            words("2", 15.0, 5.3, source(2)),
        ]) else {
            return;
        };
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].kind, FindingKind::Row);
        assert_eq!(findings[0].a, (ItemClass::Line, "line".to_string()));
        assert_eq!(findings[0].b, Some((ItemClass::Text, "2".to_string())));
    }

    #[test]
    fn overlap_ignores_marks_of_one_source() {
        let Some(findings) = found(vec![
            words("Natural", 10.0, 5.0, source(1)),
            words("Harmonic", 12.0, 5.0, source(1)),
        ]) else {
            return;
        };
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[test]
    fn overlap_ignores_tiers_clear_of_each_other() {
        // One above the other, and one beyond the end of the first.
        let Some(findings) = found(vec![
            words("Natural Harmonic", 10.0, 5.0, source(1)),
            words("VII", 12.0, 3.0, source(2)),
            words("XII", 40.0, 5.0, source(3)),
        ]) else {
            return;
        };
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[test]
    fn overlap_reports_dynamic_pairs_as_other() {
        let Some(findings) = found(vec![
            glyph(MarkRole::Direction, "dynamicForte", 10.0, 5.0, source(1)),
            glyph(MarkRole::Direction, "dynamicPiano", 10.2, 5.0, source(2)),
        ]) else {
            return;
        };
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].kind, FindingKind::Other);
        assert_eq!(
            findings[0].a,
            (ItemClass::Dynamic, "dynamicForte".to_string())
        );
        assert_eq!(
            findings[0].b,
            Some((ItemClass::Dynamic, "dynamicPiano".to_string()))
        );
    }

    /// The rows of two staves meet in the gap between them: within one part
    /// their items are compared, between two parts they are not.
    #[test]
    fn overlap_compares_the_rows_of_two_staves_of_one_part() {
        let font = bravura().or_else(|| {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            None
        });
        let Some(font) = font else { return };
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let staff_of = |part, mark| StaffLayout {
            part,
            marks: vec![mark],
            ..StaffLayout::default()
        };
        let with_parts = |lower_part| {
            let mut layout = layout_of(Vec::new());
            layout.pages[0].systems[0].staves = vec![
                staff_of(
                    0,
                    glyph(MarkRole::Direction, "dynamicForte", 10.0, 9.0, source(1)),
                ),
                staff_of(
                    lower_part,
                    glyph(MarkRole::Direction, "dynamicPiano", 10.2, 9.0, source(2)),
                ),
            ];
            overlaps(&layout, &metrics)
        };
        let one_part = with_parts(0);
        assert_eq!(one_part.len(), 1, "{one_part:?}");
        assert_eq!(one_part[0].staff, 1);
        assert!(with_parts(1).is_empty());
    }

    #[test]
    fn beyond_reports_a_pedal_star_past_the_edge() {
        let Some(findings) = found(vec![
            glyph(MarkRole::Pedal, "keyboardPedalUp", 99.0, 5.0, source(1)),
            // Inside the edge: not reported.
            glyph(MarkRole::Pedal, "keyboardPedalPed", 80.0, 5.0, source(2)),
        ]) else {
            return;
        };
        assert_eq!(findings.len(), 1, "{findings:?}");
        let finding = &findings[0];
        assert_eq!(finding.kind, FindingKind::Beyond);
        assert_eq!(finding.a, (ItemClass::Pedal, "keyboardPedalUp".to_string()));
        assert_eq!(finding.b, None);
        assert!(finding.amount > 0.5, "{finding:?}");
        assert_eq!(finding.measure, 8);
    }

    #[test]
    fn overlap_reports_a_pedal_word_on_its_own_star() {
        let Some(findings) = found(vec![
            glyph(MarkRole::Pedal, "keyboardPedalPed", 10.0, 5.0, source(1)),
            glyph(MarkRole::Pedal, "keyboardPedalUp", 10.5, 5.0, source(1)),
        ]) else {
            return;
        };
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].kind, FindingKind::Row);
        assert_eq!(findings[0].a.0, ItemClass::Pedal);
        assert_eq!(findings[0].b.as_ref().map(|b| b.0), Some(ItemClass::Pedal));
    }

    #[test]
    fn overlap_reads_the_measure_number_under_the_finding() {
        let Some(findings) = found(vec![
            words("Natural Harmonic", 10.0, 5.0, source(1)),
            words("VII", 14.0, 5.0, source(2)),
            words("Artificial Harmonic", 60.0, 5.0, source(3)),
            words("1 2 0", 64.0, 5.0, source(4)),
        ]) else {
            return;
        };
        let measures: Vec<u32> = findings.iter().map(|finding| finding.measure).collect();
        assert_eq!(measures, [7, 8], "{findings:?}");
    }

    #[test]
    fn overlap_reports_a_flag_on_another_notes_head() {
        // The flag of a stem rising from the head at x 10, which stands left of
        // it, and a head further on at the flag's height.
        let marks = |next: f32| {
            vec![
                glyph(MarkRole::Notehead, "noteheadBlack", 10.0, 5.0, source(1)),
                glyph(MarkRole::Flag, "flag8thUp", 11.06, 1.46, source(2)),
                glyph(MarkRole::Notehead, "noteheadBlack", next, 4.0, source(3)),
            ]
        };
        let Some(findings) = found(marks(11.6)) else {
            return;
        };
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].kind, FindingKind::Other);
        assert_eq!(findings[0].a.0, ItemClass::Flag);
        assert_eq!(
            findings[0].b.as_ref().map(|b| b.0),
            Some(ItemClass::Notehead)
        );
        assert_eq!(found(marks(12.5)).map(|clear| clear.len()), Some(0));
    }
}
