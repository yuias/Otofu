//! Turning a score into positioned page geometry.
//!
//! The engraver works in four steps. It first resolves the attributes in force
//! at every measure, then measures each measure's natural width from a shared
//! rhythmic grid, then breaks the measures into systems and systems into pages,
//! and finally emits the marks. Keeping measurement separate from emission is
//! what makes justification possible: the same measure is measured once and
//! drawn at whatever width the system ends up giving it.

use otofu_drawlist::{PageSize, Point, TextAlign};
use otofu_model::{
    Barline, Beats, Chord, Clef, Event, Measure, NoteValue, Rest, Score, StemDirection,
    TimeSignature, TimeSymbol,
};

use crate::key;
use crate::layout::{
    GlyphMark, Layout, LineMark, Mark, MarkRole, MeasureLayout, PageLayout, StaffLayout,
    SystemLayout, TextMark,
};
use crate::metrics::{Metrics, flag_glyph, key_accidental, time_digit_glyph};
use crate::spacing::Spacing;
use crate::staffpos::{self, MIDDLE_POSITION, STAFF_LINES};

/// Page margins, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Margins {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Default for Margins {
    fn default() -> Self {
        Self {
            top: 20.0,
            right: 15.0,
            bottom: 20.0,
            left: 15.0,
        }
    }
}

/// Everything that controls how a score is laid out on paper.
#[derive(Debug, Clone, PartialEq)]
pub struct EngraveOptions {
    pub page: PageSize,
    /// The physical size of one staff space, which sets the size of everything
    /// else on the page.
    pub staff_space_mm: f32,
    pub margins: Margins,
    pub spacing: Spacing,
    /// Vertical gap between two staves of the same system.
    pub staff_gap: f32,
    /// Vertical gap between two systems.
    pub system_gap: f32,
    /// Height of the title text, in staff spaces.
    pub title_size: f32,
    /// Whether the final system is stretched to the full width like the others.
    pub justify_last_system: bool,
}

impl Default for EngraveOptions {
    fn default() -> Self {
        Self {
            page: PageSize::A4,
            // A common size for a single-instrument part; a full score would
            // use a smaller value.
            staff_space_mm: 1.75,
            margins: Margins::default(),
            spacing: Spacing::default(),
            staff_gap: 8.0,
            system_gap: 10.0,
            title_size: 4.0,
            // A short final system stretched across the page reads as a
            // mistake, so it keeps its natural width.
            justify_last_system: false,
        }
    }
}

/// Space kept between a measure's left edge and its first symbol.
const MEASURE_START_PADDING: f32 = 0.6;
/// Space kept after the last symbol of a measure, before the barline.
const MEASURE_END_PADDING: f32 = 1.2;
/// Space between two symbols of a measure prefix.
const PREFIX_GAP: f32 = 1.0;
/// Smallest gap between the body of one column and the next column's symbols.
const COLUMN_GAP: f32 = 0.4;
/// Gap between a notehead and its first augmentation dot.
const DOT_GAP: f32 = 0.3;
/// Gap between an accidental and whatever stands to its right.
const ACCIDENTAL_GAP: f32 = 0.16;
/// Stem length for a note near the staff, measured from the notehead anchor.
const STEM_LENGTH: f32 = 3.5;

/// The attributes in force for one staff at one measure, and whether each of
/// them has to be printed there.
#[derive(Debug, Clone, Copy)]
struct StaffAttributes {
    clef: Clef,
    fifths: i8,
    time: TimeSignature,
    clef_changed: bool,
    key_changed: bool,
    time_changed: bool,
}

/// Identifies one staff of one part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StaffKey {
    part: usize,
    staff: usize,
}

/// One rhythmic position within a measure, shared by every staff so that
/// simultaneous notes line up vertically.
#[derive(Debug, Clone, Copy)]
struct Column {
    onset: Beats,
    /// Space needed to the left of the column position, for accidentals.
    lead: f32,
    /// Space needed to the right of it, for noteheads and dots.
    body: f32,
}

/// The measured shape of one measure across all staves.
struct MeasurePlan {
    /// Index of the measure within the score, which is not the same as the
    /// number printed above it.
    index: usize,
    number: u32,
    columns: Vec<Column>,
    /// Prefix width when the measure only prints attribute changes.
    prefix_inline: f32,
    /// Prefix width when the measure opens a system and reprints clef and key.
    prefix_at_system_start: f32,
}

/// Engraves `score` into page geometry.
pub fn engrave(score: &Score, font: &otofu_font::SmuflFont, options: &EngraveOptions) -> Layout {
    let metrics = Metrics::new(font);
    let staves = staff_keys(score);
    if staves.is_empty() {
        return Layout::default();
    }

    let attributes = resolve_attributes(score, &staves);
    let measure_count = score.measure_count();
    let plans: Vec<MeasurePlan> = (0..measure_count)
        .map(|index| plan_measure(score, &staves, &attributes, index, &metrics))
        .collect();

    let page_width = options.page.width_mm / options.staff_space_mm;
    let page_height = options.page.height_mm / options.staff_space_mm;
    let left = options.margins.left / options.staff_space_mm;
    let right = page_width - options.margins.right / options.staff_space_mm;
    let top = options.margins.top / options.staff_space_mm;
    let bottom = page_height - options.margins.bottom / options.staff_space_mm;
    let width = (right - left).max(1.0);

    let breaks = break_systems(&plans, options, width);
    let system_height = staff_height(staves.len(), options);

    let mut layout = Layout::default();
    let mut page = new_page(options);
    let mut cursor = top;

    let heading_height = emit_headings(score, &mut page, options, left, right, top);
    cursor += heading_height;

    for (index, range) in breaks.iter().enumerate() {
        let is_last = index + 1 == breaks.len();
        if cursor + system_height > bottom && !page.systems.is_empty() {
            layout
                .pages
                .push(std::mem::replace(&mut page, new_page(options)));
            cursor = top;
        }
        let system = emit_system(
            score,
            &staves,
            &attributes,
            &plans[range.clone()],
            &metrics,
            options,
            left,
            width,
            cursor,
            is_last,
        );
        page.systems.push(system);
        cursor += system_height + options.system_gap;
    }

    layout.pages.push(page);
    layout
}

fn new_page(options: &EngraveOptions) -> PageLayout {
    PageLayout {
        size: options.page,
        staff_space_mm: options.staff_space_mm,
        marks: Vec::new(),
        systems: Vec::new(),
    }
}

fn staff_keys(score: &Score) -> Vec<StaffKey> {
    let mut keys = Vec::new();
    for (part_index, part) in score.parts.iter().enumerate() {
        // A part with no staves still needs one, otherwise its measures would
        // have nowhere to go.
        let count = part.staves.len().max(1);
        for staff in 0..count {
            keys.push(StaffKey {
                part: part_index,
                staff,
            });
        }
    }
    keys
}

fn staff_height(staff_count: usize, options: &EngraveOptions) -> f32 {
    let lines = (STAFF_LINES - 1) as f32;
    staff_count as f32 * lines + (staff_count.saturating_sub(1)) as f32 * options.staff_gap
}

fn measure_of(score: &Score, key: StaffKey, index: usize) -> Option<&Measure> {
    score
        .parts
        .get(key.part)?
        .staves
        .get(key.staff)?
        .measures
        .get(index)
}

/// Walks every staff once to work out which attributes apply where.
///
/// Attributes are inherited from the previous measure, so this cannot be done
/// while laying a measure out in isolation.
fn resolve_attributes(score: &Score, staves: &[StaffKey]) -> Vec<Vec<StaffAttributes>> {
    let measure_count = score.measure_count();
    staves
        .iter()
        .map(|key| {
            let mut current = StaffAttributes {
                clef: Clef::TREBLE,
                fifths: 0,
                time: TimeSignature::new(4, 4),
                clef_changed: true,
                key_changed: false,
                time_changed: true,
            };
            (0..measure_count)
                .map(|index| {
                    let attributes = measure_of(score, *key, index).map(|m| m.attributes);
                    let mut next = current;
                    next.clef_changed = false;
                    next.key_changed = false;
                    next.time_changed = false;
                    if index == 0 {
                        next.clef_changed = true;
                        next.time_changed = true;
                    }
                    if let Some(attributes) = attributes {
                        if let Some(clef) = attributes.clef
                            && clef != current.clef
                        {
                            next.clef = clef;
                            next.clef_changed = true;
                        }
                        if let Some(key) = attributes.key
                            && key.fifths != current.fifths
                        {
                            next.fifths = key.fifths;
                            next.key_changed = true;
                        }
                        if let Some(time) = attributes.time
                            && time != current.time
                        {
                            next.time = time;
                            next.time_changed = true;
                        }
                    }
                    current = next;
                    next
                })
                .collect()
        })
        .collect()
}

fn clef_width(metrics: &Metrics, clef: &Clef) -> f32 {
    metrics.width(clef.shape.glyph_name())
}

fn key_width(metrics: &Metrics, fifths: i8) -> f32 {
    let count = fifths.unsigned_abs().min(7) as f32;
    if count == 0.0 {
        return 0.0;
    }
    count * (metrics.width(key_accidental(fifths).glyph_name()) + 0.1)
}

fn time_width(metrics: &Metrics, time: &TimeSignature) -> f32 {
    match time.symbol {
        TimeSymbol::Common => metrics.width("timeSigCommon"),
        TimeSymbol::Cut => metrics.width("timeSigCutCommon"),
        TimeSymbol::Numeric => {
            digits_width(metrics, time.beats).max(digits_width(metrics, time.beat_type))
        }
    }
}

fn digits(value: u8) -> Vec<u8> {
    if value == 0 {
        return vec![0];
    }
    let mut digits = Vec::new();
    let mut rest = value;
    while rest > 0 {
        digits.push(rest % 10);
        rest /= 10;
    }
    digits.reverse();
    digits
}

fn digits_width(metrics: &Metrics, value: u8) -> f32 {
    digits(value)
        .iter()
        .map(|digit| metrics.width(time_digit_glyph(*digit)))
        .sum()
}

fn prefix_width(metrics: &Metrics, attributes: &StaffAttributes, at_system_start: bool) -> f32 {
    let mut width = MEASURE_START_PADDING;
    if at_system_start || attributes.clef_changed {
        width += clef_width(metrics, &attributes.clef) + PREFIX_GAP;
    }
    if (at_system_start && attributes.fifths != 0) || attributes.key_changed {
        width += key_width(metrics, attributes.fifths) + PREFIX_GAP;
    }
    if attributes.time_changed {
        width += time_width(metrics, &attributes.time) + PREFIX_GAP;
    }
    width
}

/// Onsets and event extents of one measure, merged across every staff.
fn plan_measure(
    score: &Score,
    staves: &[StaffKey],
    attributes: &[Vec<StaffAttributes>],
    index: usize,
    metrics: &Metrics,
) -> MeasurePlan {
    let mut columns: Vec<Column> = Vec::new();
    let mut number = index as u32 + 1;

    for key in staves {
        let Some(measure) = measure_of(score, *key, index) else {
            continue;
        };
        number = measure.number;
        for voice in &measure.voices {
            let mut onset = Beats::from_integer(0);
            for event in &voice.events {
                let (lead, body) = event_extent(metrics, event);
                merge_column(&mut columns, onset, lead, body);
                onset += event.whole_notes();
            }
            // The measure's own end is a column too, so that the last note gets
            // room before the barline.
            merge_column(&mut columns, onset, 0.0, 0.0);
        }
    }

    columns.sort_by_key(|a| a.onset);

    let (prefix_inline, prefix_at_system_start) = staves
        .iter()
        .enumerate()
        .map(|(staff_index, _)| {
            let attributes = attributes[staff_index][index];
            (
                prefix_width(metrics, &attributes, false),
                prefix_width(metrics, &attributes, true),
            )
        })
        .fold((0.0f32, 0.0f32), |acc, item| {
            (acc.0.max(item.0), acc.1.max(item.1))
        });

    MeasurePlan {
        index,
        number,
        columns,
        prefix_inline,
        prefix_at_system_start,
    }
}

fn merge_column(columns: &mut Vec<Column>, onset: Beats, lead: f32, body: f32) {
    match columns.iter_mut().find(|column| column.onset == onset) {
        Some(column) => {
            column.lead = column.lead.max(lead);
            column.body = column.body.max(body);
        }
        None => columns.push(Column { onset, lead, body }),
    }
}

/// How much room an event needs on each side of its column position.
fn event_extent(metrics: &Metrics, event: &Event) -> (f32, f32) {
    match event {
        Event::Chord(chord) => {
            let head = metrics.width(chord.duration.value.notehead_glyph());
            let lead = accidental_columns(chord) as f32 * accidental_advance(metrics, chord);
            (lead, head + dots_width(metrics, chord.duration.dots))
        }
        Event::Rest(rest) => {
            let glyph = rest_glyph(rest);
            (
                0.0,
                metrics.width(glyph) + dots_width(metrics, rest.duration.dots),
            )
        }
    }
}

fn rest_glyph(rest: &Rest) -> &'static str {
    if rest.full_measure {
        NoteValue::Whole.rest_glyph()
    } else {
        rest.duration.value.rest_glyph()
    }
}

fn dots_width(metrics: &Metrics, dots: u8) -> f32 {
    if dots == 0 {
        return 0.0;
    }
    let advance = metrics.width("augmentationDot") + DOT_GAP;
    DOT_GAP + f32::from(dots) * advance
}

fn accidental_advance(metrics: &Metrics, chord: &Chord) -> f32 {
    chord
        .notes
        .iter()
        .filter_map(|note| note.accidental)
        .map(|accidental| metrics.width(accidental.glyph_name()) + ACCIDENTAL_GAP)
        .fold(0.0f32, f32::max)
}

/// How many stacked columns the chord's accidentals need.
///
/// Accidentals closer than a sixth apart would collide, so each one that
/// overlaps the previous is pushed one column further left. This is a
/// deliberately simple rule; refining it is part of the collision work still
/// to come.
fn accidental_columns(chord: &Chord) -> usize {
    accidental_placement(chord)
        .iter()
        .map(|(_, column)| column + 1)
        .max()
        .unwrap_or(0)
}

/// Assigns each accidental-bearing note a stacking column, rightmost first.
fn accidental_placement(chord: &Chord) -> Vec<(usize, usize)> {
    let mut notes: Vec<usize> = (0..chord.notes.len())
        .filter(|index| chord.notes[*index].accidental.is_some())
        .collect();
    // Highest note first: that is the order engravers place accidentals in.
    notes.sort_by_key(|index| std::cmp::Reverse(chord.notes[*index].pitch.diatonic_position()));

    let mut occupied: Vec<i32> = Vec::new();
    let mut placement = Vec::new();
    for index in notes {
        let position = chord.notes[index].pitch.diatonic_position();
        let column = occupied
            .iter()
            .position(|last| (last - position).abs() >= 6)
            .unwrap_or(occupied.len());
        if column == occupied.len() {
            occupied.push(position);
        } else {
            occupied[column] = position;
        }
        placement.push((index, column));
    }
    placement
}

/// Column positions within a measure, given a horizontal stretch factor.
///
/// Returns the offset of every column from the start of the measure's content
/// area, plus the total content width.
fn column_positions(plan: &MeasurePlan, spacing: &Spacing, stretch: f32) -> (Vec<f32>, f32) {
    let mut positions = Vec::with_capacity(plan.columns.len());
    let mut x = 0.0f32;
    for (index, column) in plan.columns.iter().enumerate() {
        if index == 0 {
            x = column.lead;
        } else {
            let previous = &plan.columns[index - 1];
            let duration = column.onset - previous.onset;
            let ideal = spacing.ideal_width(duration) * stretch;
            let required = previous.body + COLUMN_GAP + column.lead;
            x += ideal.max(required);
        }
        positions.push(x);
    }
    let width = positions
        .iter()
        .zip(&plan.columns)
        .map(|(x, column)| x + column.body)
        .fold(0.0f32, f32::max);
    (positions, width + MEASURE_END_PADDING)
}

fn natural_width(plan: &MeasurePlan, spacing: &Spacing, at_system_start: bool) -> f32 {
    let prefix = if at_system_start {
        plan.prefix_at_system_start
    } else {
        plan.prefix_inline
    };
    prefix + column_positions(plan, spacing, 1.0).1
}

/// Greedily fills systems with measures.
fn break_systems(
    plans: &[MeasurePlan],
    options: &EngraveOptions,
    width: f32,
) -> Vec<std::ops::Range<usize>> {
    let mut systems = Vec::new();
    let mut start = 0;
    let mut used = 0.0f32;

    for (index, plan) in plans.iter().enumerate() {
        let at_system_start = index == start;
        let measure_width = natural_width(plan, &options.spacing, at_system_start);
        // A system always takes at least one measure, however wide it is.
        if !at_system_start && used + measure_width > width {
            systems.push(start..index);
            start = index;
            used = natural_width(plan, &options.spacing, true);
        } else {
            used += measure_width;
        }
    }
    if start < plans.len() {
        systems.push(start..plans.len());
    }
    systems
}

/// Finds the stretch factor that makes a system fill `width`.
///
/// The relationship between stretch and width is monotonic but not linear —
/// columns stop stretching once their minimum is exceeded — so it is solved
/// numerically rather than in closed form.
fn solve_stretch(plans: &[MeasurePlan], options: &EngraveOptions, width: f32) -> f32 {
    let total = |stretch: f32| -> f32 {
        plans
            .iter()
            .enumerate()
            .map(|(index, plan)| {
                let prefix = if index == 0 {
                    plan.prefix_at_system_start
                } else {
                    plan.prefix_inline
                };
                prefix + column_positions(plan, &options.spacing, stretch).1
            })
            .sum()
    };

    if total(1.0) >= width {
        return 1.0;
    }
    let mut low = 1.0f32;
    let mut high = 64.0f32;
    for _ in 0..40 {
        let middle = 0.5 * (low + high);
        if total(middle) < width {
            low = middle
        } else {
            high = middle
        }
    }
    0.5 * (low + high)
}

#[allow(clippy::too_many_arguments)]
fn emit_system(
    score: &Score,
    staves: &[StaffKey],
    attributes: &[Vec<StaffAttributes>],
    plans: &[MeasurePlan],
    metrics: &Metrics,
    options: &EngraveOptions,
    left: f32,
    width: f32,
    top: f32,
    is_last: bool,
) -> SystemLayout {
    let stretch = if is_last && !options.justify_last_system {
        1.0
    } else {
        solve_stretch(plans, options, width)
    };

    // Measure boundaries are shared by every staff, which is what keeps
    // barlines aligned down the system.
    let mut edges = Vec::with_capacity(plans.len() + 1);
    let mut x = left;
    edges.push(x);
    for (index, plan) in plans.iter().enumerate() {
        let prefix = if index == 0 {
            plan.prefix_at_system_start
        } else {
            plan.prefix_inline
        };
        x += prefix + column_positions(plan, &options.spacing, stretch).1;
        edges.push(x);
    }
    let right = *edges.last().unwrap_or(&left);

    let staff_span = (STAFF_LINES - 1) as f32;
    let mut system = SystemLayout {
        left,
        right,
        staves: Vec::new(),
        marks: Vec::new(),
    };

    for (staff_index, key) in staves.iter().enumerate() {
        let staff_top = top + staff_index as f32 * (staff_span + options.staff_gap);
        let mut staff = StaffLayout {
            part: key.part,
            staff: key.staff,
            top: staff_top,
            marks: Vec::new(),
            measures: Vec::new(),
        };

        for line in 0..STAFF_LINES {
            let y = staff_top + line as f32;
            staff.marks.push(Mark::Line(LineMark {
                role: MarkRole::StaffLine,
                from: Point::new(left, y),
                to: Point::new(right, y),
                thickness: metrics.staff_line,
            }));
        }

        for (index, plan) in plans.iter().enumerate() {
            staff.measures.push(emit_measure(
                score,
                *key,
                attributes,
                staff_index,
                plan,
                metrics,
                options,
                staff_top,
                edges[index],
                edges[index + 1],
                stretch,
                index == 0,
            ));
        }

        system.staves.push(staff);
    }

    system
}

#[allow(clippy::too_many_arguments)]
fn emit_measure(
    score: &Score,
    key: StaffKey,
    attributes: &[Vec<StaffAttributes>],
    staff_index: usize,
    plan: &MeasurePlan,
    metrics: &Metrics,
    options: &EngraveOptions,
    staff_top: f32,
    left: f32,
    right: f32,
    stretch: f32,
    at_system_start: bool,
) -> MeasureLayout {
    let mut layout = MeasureLayout {
        number: plan.number,
        left,
        right,
        marks: Vec::new(),
    };

    let score_index = plan.index;
    let Some(attributes) = attributes[staff_index].get(score_index).copied() else {
        return layout;
    };

    let mut x = left + MEASURE_START_PADDING;
    if at_system_start || attributes.clef_changed {
        let glyph = attributes.clef.shape.glyph_name();
        let line_position = (i32::from(attributes.clef.line) - 1) * 2;
        layout.marks.push(Mark::Glyph(GlyphMark {
            role: MarkRole::Clef,
            glyph,
            position: Point::new(x, staff_top + staffpos::offset(line_position)),
            scale: 1.0,
        }));
        x += metrics.width(glyph) + PREFIX_GAP;
    }
    if (at_system_start && attributes.fifths != 0) || attributes.key_changed {
        let accidental = key_accidental(attributes.fifths);
        let glyph = accidental.glyph_name();
        for position in key::positions(&attributes.clef, attributes.fifths) {
            layout.marks.push(Mark::Glyph(GlyphMark {
                role: MarkRole::KeySignature,
                glyph,
                position: Point::new(x, staff_top + staffpos::offset(position)),
                scale: 1.0,
            }));
            x += metrics.width(glyph) + 0.1;
        }
        if attributes.fifths != 0 {
            x += PREFIX_GAP;
        }
    }
    if attributes.time_changed {
        emit_time_signature(&mut layout, metrics, &attributes.time, x, staff_top);
        x += time_width(metrics, &attributes.time) + PREFIX_GAP;
    }

    let (offsets, _) = column_positions(plan, &options.spacing, stretch);
    let content_start = x;

    if let Some(measure) = measure_of(score, key, score_index) {
        let voice_count = measure.voices.len();
        for (voice_index, voice) in measure.voices.iter().enumerate() {
            let mut onset = Beats::from_integer(0);
            for event in &voice.events {
                let column = plan.columns.iter().position(|column| column.onset == onset);
                let event_x = match column {
                    Some(index) => content_start + offsets[index],
                    None => content_start,
                };
                match event {
                    Event::Chord(chord) => emit_chord(
                        &mut layout,
                        metrics,
                        chord,
                        &attributes.clef,
                        event_x,
                        staff_top,
                        voice_stem(chord.stem, voice_index, voice_count),
                    ),
                    Event::Rest(rest) => emit_rest(
                        &mut layout,
                        metrics,
                        rest,
                        event_x,
                        staff_top,
                        content_start,
                        right,
                    ),
                }
                onset += event.whole_notes();
            }
        }
        emit_barline(
            &mut layout,
            metrics,
            measure.right_barline,
            right,
            staff_top,
        );
    } else {
        emit_barline(&mut layout, metrics, Barline::Regular, right, staff_top);
    }

    layout
}

fn emit_time_signature(
    layout: &mut MeasureLayout,
    metrics: &Metrics,
    time: &TimeSignature,
    x: f32,
    staff_top: f32,
) {
    let middle = staff_top + staffpos::offset(MIDDLE_POSITION);
    match time.symbol {
        TimeSymbol::Common | TimeSymbol::Cut => {
            let glyph = if time.symbol == TimeSymbol::Cut {
                "timeSigCutCommon"
            } else {
                "timeSigCommon"
            };
            layout.marks.push(Mark::Glyph(GlyphMark {
                role: MarkRole::TimeSignature,
                glyph,
                position: Point::new(x, middle),
                scale: 1.0,
            }));
        }
        TimeSymbol::Numeric => {
            let total = time_width(metrics, time);
            // Numerator and denominator each sit centred in one half of the
            // staff, which is where SMuFL's digit origins expect to be.
            for (value, y) in [
                (time.beats, staff_top + 1.0),
                (time.beat_type, staff_top + 3.0),
            ] {
                let width = digits_width(metrics, value);
                let mut digit_x = x + 0.5 * (total - width);
                for digit in digits(value) {
                    let glyph = time_digit_glyph(digit);
                    layout.marks.push(Mark::Glyph(GlyphMark {
                        role: MarkRole::TimeSignature,
                        glyph,
                        position: Point::new(digit_x, y),
                        scale: 1.0,
                    }));
                    digit_x += metrics.width(glyph);
                }
            }
        }
    }
}

/// Resolves an automatic stem direction.
///
/// With more than one voice on a staff the direction is decided by the voice,
/// not by the notes, so that the voices stay readable as separate lines.
fn voice_stem(stem: StemDirection, voice_index: usize, voice_count: usize) -> StemDirection {
    if stem != StemDirection::Automatic || voice_count < 2 {
        return stem;
    }
    if voice_index.is_multiple_of(2) {
        StemDirection::Up
    } else {
        StemDirection::Down
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_chord(
    layout: &mut MeasureLayout,
    metrics: &Metrics,
    chord: &Chord,
    clef: &Clef,
    x: f32,
    staff_top: f32,
    stem: StemDirection,
) {
    if chord.notes.is_empty() {
        return;
    }
    let glyph = chord.duration.value.notehead_glyph();
    let head_width = metrics.width(glyph);

    let positions: Vec<i32> = chord
        .notes
        .iter()
        .map(|note| staffpos::position(clef, note.pitch))
        .collect();
    let highest = *positions.iter().max().unwrap_or(&0);
    let lowest = *positions.iter().min().unwrap_or(&0);

    let stem_up = match stem {
        StemDirection::Up => true,
        StemDirection::Down | StemDirection::None => false,
        // Notes below the middle line lean upwards; a chord follows whichever
        // of its outer notes is further from the middle.
        StemDirection::Automatic => (MIDDLE_POSITION - lowest) > (highest - MIDDLE_POSITION),
    };

    let mut ledgers: Vec<i32> = Vec::new();
    for position in positions.iter().copied() {
        let y = staff_top + staffpos::offset(position);
        layout.marks.push(Mark::Glyph(GlyphMark {
            role: MarkRole::Notehead,
            glyph,
            position: Point::new(x, y),
            scale: 1.0,
        }));
        for ledger in staffpos::ledger_positions(position) {
            if !ledgers.contains(&ledger) {
                ledgers.push(ledger);
            }
        }
        for dot in 0..chord.duration.dots {
            // A dot never sits on a staff line, so a note on a line pushes its
            // dots into the space above.
            let dot_position = if position % 2 == 0 {
                position + 1
            } else {
                position
            };
            let advance = metrics.width("augmentationDot") + DOT_GAP;
            layout.marks.push(Mark::Glyph(GlyphMark {
                role: MarkRole::AugmentationDot,
                glyph: "augmentationDot",
                position: Point::new(
                    x + head_width + DOT_GAP + f32::from(dot) * advance,
                    staff_top + staffpos::offset(dot_position),
                ),
                scale: 1.0,
            }));
        }
    }

    for ledger in ledgers {
        let y = staff_top + staffpos::offset(ledger);
        layout.marks.push(Mark::Line(LineMark {
            role: MarkRole::LedgerLine,
            from: Point::new(x - metrics.leger_extension, y),
            to: Point::new(x + head_width + metrics.leger_extension, y),
            thickness: metrics.leger_line,
        }));
    }

    for (index, column) in accidental_placement(chord) {
        let Some(accidental) = chord.notes[index].accidental else {
            continue;
        };
        let glyph = accidental.glyph_name();
        let step = accidental_advance(metrics, chord);
        let position = positions[index];
        layout.marks.push(Mark::Glyph(GlyphMark {
            role: MarkRole::Accidental,
            glyph,
            position: Point::new(
                x - ACCIDENTAL_GAP - metrics.width(glyph) - column as f32 * step,
                staff_top + staffpos::offset(position),
            ),
            scale: 1.0,
        }));
    }

    if stem == StemDirection::None || !chord.duration.value.has_stem() {
        return;
    }
    emit_stem(
        layout, metrics, chord, glyph, x, staff_top, highest, lowest, stem_up,
    );
}

#[allow(clippy::too_many_arguments)]
fn emit_stem(
    layout: &mut MeasureLayout,
    metrics: &Metrics,
    chord: &Chord,
    notehead: &str,
    x: f32,
    staff_top: f32,
    highest: i32,
    lowest: i32,
    stem_up: bool,
) {
    let anchor = if stem_up { "stemUpSE" } else { "stemDownNW" };
    let Some((anchor_x, anchor_y)) = metrics.anchor(notehead, anchor) else {
        return;
    };

    // The anchor marks the corner of the stem that touches the notehead, so the
    // stem's centre line is half a stem thickness inside it.
    let stem_x = if stem_up {
        x + anchor_x - metrics.stem * 0.5
    } else {
        x + anchor_x + metrics.stem * 0.5
    };
    let middle_y = staff_top + staffpos::offset(MIDDLE_POSITION);

    let (root_y, tip_y) = if stem_up {
        let root = staff_top + staffpos::offset(lowest) + anchor_y;
        let tip = (staff_top + staffpos::offset(highest) - STEM_LENGTH).min(middle_y);
        (root, tip)
    } else {
        let root = staff_top + staffpos::offset(highest) + anchor_y;
        let tip = (staff_top + staffpos::offset(lowest) + STEM_LENGTH).max(middle_y);
        (root, tip)
    };

    layout.marks.push(Mark::Line(LineMark {
        role: MarkRole::Stem,
        from: Point::new(stem_x, root_y),
        to: Point::new(stem_x, tip_y),
        thickness: metrics.stem,
    }));

    // Flags are only correct while nothing is beamed; beaming replaces them.
    let Some(flag) = flag_glyph(chord.duration.value, stem_up) else {
        return;
    };
    let stem_left = stem_x - metrics.stem * 0.5;
    let flag_anchor = if stem_up { "stemUpNW" } else { "stemDownSW" };
    let (ax, ay) = metrics.anchor(flag, flag_anchor).unwrap_or((0.0, 0.0));
    layout.marks.push(Mark::Glyph(GlyphMark {
        role: MarkRole::Flag,
        glyph: flag,
        position: Point::new(stem_left - ax, tip_y - ay),
        scale: 1.0,
    }));
}

#[allow(clippy::too_many_arguments)]
fn emit_rest(
    layout: &mut MeasureLayout,
    metrics: &Metrics,
    rest: &Rest,
    x: f32,
    staff_top: f32,
    content_start: f32,
    right: f32,
) {
    let glyph = rest_glyph(rest);
    // A whole rest hangs below the second line from the top; every other rest
    // is centred on the middle line.
    let y = if glyph == NoteValue::Whole.rest_glyph() {
        staff_top + 1.0
    } else {
        staff_top + staffpos::offset(MIDDLE_POSITION)
    };
    let position_x = if rest.full_measure {
        // A rest standing for the whole measure belongs in its centre, not at
        // the position its duration would give it.
        0.5 * (content_start + right - metrics.width(glyph))
    } else {
        x
    };
    layout.marks.push(Mark::Glyph(GlyphMark {
        role: MarkRole::Rest,
        glyph,
        position: Point::new(position_x, y),
        scale: 1.0,
    }));
    for dot in 0..rest.duration.dots {
        let advance = metrics.width("augmentationDot") + DOT_GAP;
        layout.marks.push(Mark::Glyph(GlyphMark {
            role: MarkRole::AugmentationDot,
            glyph: "augmentationDot",
            position: Point::new(
                position_x + metrics.width(glyph) + DOT_GAP + f32::from(dot) * advance,
                staff_top + staffpos::offset(MIDDLE_POSITION + 1),
            ),
            scale: 1.0,
        }));
    }
}

fn emit_barline(
    layout: &mut MeasureLayout,
    metrics: &Metrics,
    barline: Barline,
    x: f32,
    staff_top: f32,
) {
    let bottom = staff_top + (STAFF_LINES - 1) as f32;
    let mut push = |x: f32, thickness: f32| {
        layout.marks.push(Mark::Line(LineMark {
            role: MarkRole::Barline,
            from: Point::new(x, staff_top),
            to: Point::new(x, bottom),
            thickness,
        }));
    };
    match barline {
        Barline::None => {}
        Barline::Regular => push(x - metrics.thin_barline * 0.5, metrics.thin_barline),
        Barline::Double => {
            push(
                x - metrics.thin_barline * 1.5 - metrics.barline_separation,
                metrics.thin_barline,
            );
            push(x - metrics.thin_barline * 0.5, metrics.thin_barline);
        }
        Barline::Final => {
            push(
                x - metrics.thick_barline - metrics.barline_separation - metrics.thin_barline * 0.5,
                metrics.thin_barline,
            );
            push(x - metrics.thick_barline * 0.5, metrics.thick_barline);
        }
    }
}

fn emit_headings(
    score: &Score,
    page: &mut PageLayout,
    options: &EngraveOptions,
    left: f32,
    right: f32,
    top: f32,
) -> f32 {
    let mut used = 0.0;
    if let Some(title) = &score.info.title {
        page.marks.push(Mark::Text(TextMark {
            role: MarkRole::Heading,
            content: title.clone(),
            position: Point::new(0.5 * (left + right), top + options.title_size),
            size: options.title_size,
            align: TextAlign::Center,
        }));
        used += options.title_size * 1.8;
    }
    if let Some(composer) = &score.info.composer {
        let size = options.title_size * 0.5;
        page.marks.push(Mark::Text(TextMark {
            role: MarkRole::Heading,
            content: composer.clone(),
            position: Point::new(right, top + used + size),
            size,
            align: TextAlign::End,
        }));
        used += size * 2.0;
    }
    used
}
