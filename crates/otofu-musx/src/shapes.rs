//! Smart shapes: Finale keeps slurs, hairpins, lines and lyric extensions in
//! one kind of record. This module reads the ends of a shape and builds the
//! hairpins and the custom lines; slurs and lyric extensions are read where
//! their notes are.

use std::collections::{HashMap, HashSet};
use std::mem::{Discriminant, discriminant};

use otofu_model::{Beats, Direction, DirectionKind, Hairpin, LineEnd, Placement, Score};

use crate::enigma::{Element, Enigma};
use crate::entries::EntryMap;
use crate::marks::{EventAt, PedalGlyph, anchor, pedal_text};
use crate::score::StaffMap;
use crate::text;

/// The entry a shape's start or end (`startTermSeg`, `endTermSeg`) is attached
/// to. Finale writes no entry, or 0, for an end that hangs on a measure.
pub(crate) fn end_entry(shape: &Element, end: &str) -> Option<i32> {
    let number = shape.child(end)?.child("endPt")?.int("entryNum")?;
    i32::try_from(number).ok().filter(|&number| number != 0)
}

/// A shape's end as (staff, measure, EDU into the measure), for a shape
/// attached to a position rather than to an entry.
pub(crate) fn end_position(shape: &Element, end: &str) -> Option<(i32, i32, i32)> {
    let point = shape.child(end)?.child("endPt")?;
    Some((
        point.small("inst")?,
        point.small("meas")?,
        point.small("edu").unwrap_or(0),
    ))
}

/// Where something sits along a staff: its measure's index and the distance
/// from the measure's start in whole notes.
type Position = (usize, Beats);

/// What a numbered span draws. Each kind keeps its own numbers on a staff.
enum Line {
    /// A crescendo or diminuendo; the two share their numbers.
    Hairpin(Hairpin),
    Dashes,
    /// A line bracket; its ends turn as the style's caps say.
    Bracket {
        start: LineEnd,
        end: LineEnd,
        dashed: bool,
    },
}

/// One line whose two ends both found an event.
struct Span {
    line: Line,
    /// Words that sit just before the opening on its event.
    words: Option<DirectionKind>,
    placement: Option<Placement>,
    /// The two ends' positions, which the numbers go by: two ends can land on
    /// the same event and still be a different distance apart.
    start: Position,
    end: Position,
    from: (EventAt, Beats),
    to: (EventAt, Beats),
}

/// The numbers of one kind of span on one staff (part, staff, kind) are drawn
/// from a pool of their own.
type Pool = (usize, usize, Discriminant<Line>);

/// The position of an event plus an offset from its onset; `None` when no
/// metre is in force there.
fn position(score: &Score, (at, offset): (EventAt, Beats)) -> Option<Position> {
    let measures = &score.parts[at.part].staves[at.staff].measures;
    let time = measures[..=at.measure]
        .iter()
        .rev()
        .find_map(|measure| measure.attributes.time.as_ref())?;
    let onset: Beats = measures[at.measure].voices[at.voice].events[..at.event]
        .iter()
        .map(|event| event.whole_notes(time))
        .sum();
    Some((at.measure, onset + offset))
}

/// Gives each span the lowest number that no span of its kind still open on
/// its staff holds, and puts its directions on the events at its ends. For a
/// span with words, the words come directly before its opening on the same
/// event, which is how the engraver finds the words a line extends.
fn place(mut spans: Vec<Span>, score: &mut Score) {
    // Stable, so lines that start together keep Finale's order.
    spans.sort_by_key(|span| span.start);

    // Per staff and kind, the spans still open and the numbers they hold.
    // Starts come in order, so a number freed for one span is free for every
    // later one.
    let mut open: HashMap<Pool, Vec<(Position, u8)>> = HashMap::new();
    for span in spans {
        let held = open
            .entry((
                span.from.0.part,
                span.from.0.staff,
                discriminant(&span.line),
            ))
            .or_default();
        held.retain(|&(end, _)| end > span.start);
        let Some(number) =
            (1..=u8::MAX).find(|number| !held.iter().any(|&(_, taken)| taken == *number))
        else {
            continue;
        };
        held.push((span.end, number));

        let (opening, closing) = match span.line {
            Line::Hairpin(shape) => (
                DirectionKind::HairpinStart { number, shape },
                DirectionKind::HairpinStop { number },
            ),
            Line::Dashes => (
                DirectionKind::DashesStart { number },
                DirectionKind::DashesStop { number },
            ),
            Line::Bracket { start, end, dashed } => (
                DirectionKind::BracketStart {
                    number,
                    end: start,
                    dashed,
                },
                DirectionKind::BracketStop { number, end },
            ),
        };
        // Spans go in by start, so on an event where one closes and the next
        // opens, the stop is already there when the start follows.
        for ((at, offset), kinds) in [
            (span.from, span.words.into_iter().chain([opening]).collect()),
            (span.to, vec![closing]),
        ] as [((EventAt, Beats), Vec<DirectionKind>); 2]
        {
            score.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice].events
                [at.event]
                .directions_mut()
                .extend(kinds.into_iter().map(|kind| Direction {
                    kind,
                    placement: span.placement,
                    source_height: None,
                    offset,
                    shift: 0,
                    align: None,
                }));
        }
    }
}

/// The shapes some measure mark names, as (measure, shape number). A shape no
/// mark names on its start measure is dead: musxdom applies shapes through the
/// marks, and the dead ones duplicate or overlap live shapes (112's m43 would
/// show three "Ped."; a dead wedge can overlap a live one).
fn marked_shapes(enigma: &Enigma) -> HashSet<(i32, i32)> {
    enigma
        .others_of("smartShapeMeasMark")
        .filter_map(|(&(measure, _), mark)| Some((measure, mark.small("shapeNum")?)))
        .collect()
}

/// Puts each hairpin on the events at its two ends, on the side the heights of
/// its ends ask for (see [`placement`]). A hairpin is dropped when
/// it is hidden, when no measure mark names it on its start measure, when its
/// ends are on two staves, or when an end finds no event. Every other shape
/// type is left to the pass that reads it.
pub(crate) fn hairpins(enigma: &Enigma, staff_map: &StaffMap, score: &mut Score) {
    let marked = marked_shapes(enigma);
    let mut spans = Vec::new();
    for (&(number, _), shape) in enigma.others_of("smartShape") {
        let kind = match shape.text_of("shapeType") {
            Some("cresc") => Hairpin::Crescendo,
            Some("decresc") => Hairpin::Diminuendo,
            _ => continue,
        };
        if shape.flag("hidden") {
            continue;
        }
        let (Some(start), Some(end)) = (
            end_position(shape, "startTermSeg"),
            end_position(shape, "endTermSeg"),
        ) else {
            continue;
        };
        if start.0 != end.0 || !marked.contains(&(start.1, number)) {
            continue;
        }
        let land = |(staff, measure, edu): (i32, i32, i32)| {
            let measure = usize::try_from(measure - 1).ok()?;
            anchor(score, staff_map, staff, measure, None, i64::from(edu))
        };
        let (Some(from), Some(to)) = (land(start), land(end)) else {
            continue;
        };
        let (Some(start), Some(end)) = (position(score, from), position(score, to)) else {
            continue;
        };
        spans.push(Span {
            line: Line::Hairpin(kind),
            words: None,
            placement: placement(enigma, shape),
            start,
            end,
            from,
            to,
        });
    }
    place(spans, score);
}

/// What a custom line style draws, as the reader maps it.
enum LineClass {
    /// Words, when the style has text, then a line of dashes.
    Dashes { words: Option<DirectionKind> },
    /// Words, when the style has text, then a line bracket with these ends.
    Bracket {
        words: Option<DirectionKind>,
        start: LineEnd,
        end: LineEnd,
        dashed: bool,
    },
    /// Words alone: the style draws no line after them.
    Words(DirectionKind),
    /// The pedal going down at the start, and up at the end when `release`
    /// says so. `line` asks for the bracket under the passage.
    Pedal { line: bool, release: bool },
}

/// A style's words as a line shows them: music-font characters are gone
/// already, so a parenthesis pair they emptied is removed, and so is an opening
/// parenthesis left at the end whose closing one sat in a music-font run.
/// `None` when nothing is left.
fn line_words(words: DirectionKind) -> Option<DirectionKind> {
    let DirectionKind::Words {
        text,
        italic,
        bold,
        size,
    } = words
    else {
        return None;
    };
    let mut kept = String::new();
    let mut rest = text.as_str();
    while let Some(open) = rest.find('(') {
        let after = &rest[open + 1..];
        if let Some(tail) = after.trim_start_matches(' ').strip_prefix(')') {
            kept.push_str(&rest[..open]);
            rest = tail;
        } else {
            kept.push_str(&rest[..=open]);
            rest = after;
        }
    }
    kept.push_str(rest);
    let text = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.strip_suffix('(').unwrap_or(&text).trim_end();
    (!text.is_empty()).then(|| DirectionKind::Words {
        text: text.to_owned(),
        italic,
        bold,
        size,
    })
}

/// How the end of a line turns, from a cap and the length of its hook. Finale's
/// vertical axis points up, so a negative length hangs the hook down. Every hook
/// in the files seen is negative, so the other sign is unverified. An arrowhead
/// has no counterpart and reads as a plain end.
fn cap_end(style: &Element, cap: &str, length: &str) -> LineEnd {
    if style.text_of(cap) != Some("hook") {
        return LineEnd::None;
    }
    match style.small(length) {
        Some(length) if length < 0 => LineEnd::Down,
        Some(length) if length > 0 => LineEnd::Up,
        _ => LineEnd::None,
    }
}

/// Reads a custom line style by what it holds, not by its number, which is a
/// file's own. `None` for a style the reader does not map: the shape is
/// skipped.
fn classify(enigma: &Enigma, style: &Element, scale: Option<f64>) -> Option<LineClass> {
    let chunks_of = |field: &str| {
        let raw = enigma.text("smartShapeText", style.small(field)?)?;
        Some(text::chunks(raw, enigma)).filter(|chunks| !chunks.is_empty())
    };
    // Finale draws a solid or dashed line only when it has a width; a style
    // with no parameters is a holder for text. Inferred from the files seen,
    // which split cleanly, and not checked against a Finale rendering.
    let drawn = |params: &str| {
        style
            .child(params)
            .and_then(|params| params.small("lineWidth"))
            .is_some_and(|width| width > 0)
    };

    // A pedal line's texts are the pedal marks themselves, which words would
    // drop as music glyphs.
    if chunks_of("leftStartRawTextID")
        .and_then(|chunks| pedal_text(&chunks))
        .is_some_and(|glyph| glyph == PedalGlyph::Ped)
    {
        let release = chunks_of("rightEndRawTextID")
            .and_then(|chunks| pedal_text(&chunks))
            .is_some_and(|glyph| glyph == PedalGlyph::Release);
        let line = match style.text_of("lineStyle") {
            Some("solid") => drawn("solidParams"),
            Some("dashed") => drawn("dashedParams"),
            _ => false,
        };
        return Some(LineClass::Pedal { line, release });
    }

    // A style with no text draws a bare line; one whose text leaves nothing
    // after the music glyphs are dropped is not a line of words.
    let words = match chunks_of("leftStartRawTextID").or_else(|| chunks_of("centerFullRawTextID")) {
        Some(chunks) => Some(line_words(text::words(&chunks, scale)?)?),
        None => None,
    };

    let caps = || {
        (
            cap_end(style, "lineCapStartType", "lineCapStartHookLength"),
            cap_end(style, "lineCapEndType", "lineCapEndHookLength"),
        )
    };
    match style.text_of("lineStyle")? {
        // Only a bracket has ends to turn, so a hook makes the line one.
        "dashed" if drawn("dashedParams") => Some(match caps() {
            (LineEnd::None, LineEnd::None) => LineClass::Dashes { words },
            (start, end) => LineClass::Bracket {
                words,
                start,
                end,
                dashed: true,
            },
        }),
        "solid" if drawn("solidParams") => {
            let arrow = ["lineCapStartType", "lineCapEndType"].iter().any(|cap| {
                matches!(
                    style.text_of(cap),
                    Some("arrowheadPreset" | "arrowheadCustom")
                )
            });
            // A line with an arrowhead and no words would read as a plain
            // line without its head.
            if words.is_none() && arrow {
                return None;
            }
            let (start, end) = caps();
            Some(LineClass::Bracket {
                words,
                start,
                end,
                dashed: false,
            })
        }
        "dashed" | "solid" => words.map(LineClass::Words),
        "char"
            if style
                .child("charParams")
                .and_then(|params| params.small("lineChar"))
                == Some(32) =>
        {
            words.map(LineClass::Words)
        }
        _ => None,
    }
}

/// The event an end of a shape hangs on and its offset: the entry's event for
/// an end attached to an entry, else the event at the end's position as a
/// hairpin's is. `None` when the end finds no event, which includes an entry
/// that became no event of its own.
fn land(
    score: &Score,
    staff_map: &StaffMap,
    entry_map: &EntryMap,
    shape: &Element,
    end: &str,
) -> Option<(EventAt, Beats)> {
    if let Some(number) = end_entry(shape, end) {
        let addr = entry_map.entries.get(&number)?;
        let at = EventAt {
            part: addr.part,
            staff: addr.staff,
            measure: addr.measure,
            voice: addr.voice,
            event: addr.event,
        };
        return Some((at, Beats::from_integer(0)));
    }
    let (staff, measure, edu) = end_position(shape, end)?;
    anchor(
        score,
        staff_map,
        staff,
        usize::try_from(measure - 1).ok()?,
        None,
        i64::from(edu),
    )
}

/// The side a shape attached to positions is drawn on, by where its ends are
/// adjusted: above when both are at or above the top line, below when both are
/// under the bottom line, else left to the engraver. The heights are measured
/// from the top line, upwards. A height that is not switched on counts as 0.
/// `None` for a shape attached to entries, which has no heights.
fn placement(enigma: &Enigma, shape: &Element) -> Option<Placement> {
    if shape.flag("entryBased") {
        return None;
    }
    let height = |end: &str| {
        let end = shape.child(end)?;
        let adjust = end.child("endPtAdj").filter(|adjust| adjust.flag("on"));
        let y = adjust.and_then(|adjust| adjust.small("y")).unwrap_or(0);
        let staff = end.child("endPt")?.small("inst")?;
        Some((y, staff))
    };
    let (start, end) = (height("startTermSeg")?, height("endTermSeg")?);
    if start.0 >= 0 && end.0 >= 0 {
        return Some(Placement::Above);
    }
    let under_bottom_line = |(y, staff): (i32, i32)| {
        let spec = enigma.other("staffSpec", staff, 0);
        let lines = spec.and_then(|spec| spec.small("staffLines")).unwrap_or(5);
        let space = spec.and_then(|spec| spec.small("lineSpace")).unwrap_or(24);
        y < -(lines - 1) * space
    };
    (under_bottom_line(start) && under_bottom_line(end)).then_some(Placement::Below)
}

/// Puts each custom line on the events at its two ends: its words, if the
/// style has any, then the line; a pedal line puts the pedal down and up. A line is dropped when its style is not one the
/// reader maps (see [`classify`]), when it is hidden, when no measure mark names
/// it on its start measure, when its ends are on two staves, when an end finds
/// no event, or when it runs backwards, which Finale does not draw.
pub(crate) fn lines(
    enigma: &Enigma,
    staff_map: &StaffMap,
    entry_map: &EntryMap,
    scale: Option<f64>,
    score: &mut Score,
) {
    let marked = marked_shapes(enigma);
    let mut spans = Vec::new();
    for (&(number, _), shape) in enigma.others_of("smartShape") {
        if shape.text_of("shapeType") != Some("smartLine") || shape.flag("hidden") {
            continue;
        }
        let Some(class) = shape
            .small("lineStyleID")
            .and_then(|id| enigma.other("ssLineStyle", id, 0))
            .and_then(|style| classify(enigma, style, scale))
        else {
            continue;
        };
        let (Some(from), Some(to)) = (
            land(score, staff_map, entry_map, shape, "startTermSeg"),
            land(score, staff_map, entry_map, shape, "endTermSeg"),
        ) else {
            continue;
        };
        if (from.0.part, from.0.staff) != (to.0.part, to.0.staff) {
            continue;
        }
        let start_measure = i32::try_from(from.0.measure + 1).ok();
        if !start_measure.is_some_and(|measure| marked.contains(&(measure, number))) {
            continue;
        }
        // Positions of measures decide; two entries of one voice in one
        // measure by their order, as Finale compares them.
        let entry_based = end_entry(shape, "startTermSeg").is_some();
        if to.0.measure < from.0.measure
            || (entry_based
                && to.0.measure == from.0.measure
                && to.0.voice == from.0.voice
                && to.0.event < from.0.event)
        {
            continue;
        }
        let placement = placement(enigma, shape);
        let (words, line) = match class {
            LineClass::Dashes { words } => (words, Line::Dashes),
            LineClass::Words(words) => {
                let (at, offset) = from;
                score.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice].events
                    [at.event]
                    .directions_mut()
                    .push(Direction {
                        kind: words,
                        placement,
                        source_height: None,
                        offset,
                        shift: 0,
                        align: None,
                    });
                continue;
            }
            LineClass::Bracket {
                words,
                start,
                end,
                dashed,
            } => (words, Line::Bracket { start, end, dashed }),
            LineClass::Pedal { line, release } => {
                // A line shows where the pedal comes up, so it needs an end.
                let ends = [(from, DirectionKind::PedalDown { line })]
                    .into_iter()
                    .chain((release || line).then_some((to, DirectionKind::PedalUp)));
                for ((at, offset), kind) in ends {
                    score.parts[at.part].staves[at.staff].measures[at.measure].voices[at.voice]
                        .events[at.event]
                        .directions_mut()
                        .push(Direction {
                            kind,
                            placement,
                            source_height: None,
                            offset,
                            shift: 0,
                            align: None,
                        });
                }
                continue;
            }
        };
        let (Some(start), Some(end)) = (position(score, from), position(score, to)) else {
            continue;
        };
        spans.push(Span {
            line,
            words,
            placement,
            start,
            end,
            from,
            to,
        });
    }
    place(spans, score);
}
