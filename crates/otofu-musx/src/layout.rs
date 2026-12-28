//! Finale's page and system layout, as the source layout a front end folds
//! into its own settings, and the system and page starts that become
//! `Measure::system_break`, and the size a page is drawn at when it is not the
//! score's, as `Measure::staff_size`.
//!
//! Three units meet here. Page sizes, page margins and a system's side margins
//! are in page EVPU (288 to the inch). A system's own distances and lyric
//! baselines are in that system's EVPU, 24 to a space of its staves whatever
//! their scale; the scale `s` below turns them into page EVPU. Line widths are
//! in 1/1536 of a space.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use otofu_format::{
    SourceDistances, SourceLayout, SourceLineWidths, SourceMargins, SourceMeasureNumbers,
    SourcePage,
};
use otofu_model::{Break, Event, Score};

use crate::enigma::{Element, Enigma};
use crate::score::{StaffAddr, StaffMap};

pub(crate) const EVPU_PER_SPACE: f64 = 24.0;
const MM_PER_EVPU: f64 = 25.4 / 288.0;
const EFIX_PER_SPACE: f64 = 1536.0;
/// The `^nfx` bit for a size that does not scale with the staff.
pub(crate) const NFX_FIXED_SIZE: u32 = 0x40;

/// A page that holds systems.
struct Page {
    cmper: i32,
    first_system: i32,
    /// `None` when the page states no usable scale.
    percent: Option<f64>,
}

/// A system's scale: page EVPU per system EVPU.
struct Scale {
    /// (`staffHeight`, `ssysPercent`), which is what two systems share when
    /// they are drawn at one size.
    size: (i32, i32),
    s: f64,
    page: i32,
}

/// A staff in one system.
struct Placed<'a> {
    staff: i32,
    addr: &'a StaffAddr,
    /// The reference line's place below the system's first staff, negative
    /// downward.
    from_top: f64,
    /// The top and bottom lines against the reference line.
    top: f64,
    bottom: f64,
}

/// A record's field when it is a positive number.
fn positive(record: &Element, name: &str) -> Option<f64> {
    record.small(name).filter(|value| *value > 0).map(f64::from)
}

/// The pages that hold systems.
fn pages(enigma: &Enigma) -> Vec<Page> {
    // A blank page states `firstSystem` -1 and holds no system.
    enigma
        .others_of("pageSpec")
        .filter_map(|(&(cmper, _), record)| {
            Some(Page {
                cmper,
                first_system: record.small("firstSystem").filter(|first| *first > 0)?,
                percent: positive(record, "percent"),
            })
        })
        .collect()
}

fn systems(enigma: &Enigma) -> Vec<(i32, &Element)> {
    enigma
        .others_of("staffSystemSpec")
        .map(|(&(cmper, _), record)| (cmper, record))
        .collect()
}

/// Each system's scale. A system with no usable scale takes no part in
/// anything measured in spaces of the page.
fn scales(systems: &[(i32, &Element)], pages: &[Page]) -> Vec<Option<Scale>> {
    systems
        .iter()
        .map(|&(cmper, record)| {
            let page = pages.iter().rev().find(|page| page.first_system <= cmper)?;
            let height = positive(record, "staffHeight")?;
            let reduction = positive(record, "ssysPercent")?;
            Some(Scale {
                size: (record.small("staffHeight")?, record.small("ssysPercent")?),
                // 6144 is four spaces of 1536.
                s: height / 6144.0 * reduction / 100.0 * page.percent? / 100.0,
                page: page.cmper,
            })
        })
        .collect()
}

/// The scale `s` of the (staff height, system percentage) pair most of the
/// given systems have, ties to the earliest of them.
fn mode_scale<'a>(scales: impl Iterator<Item = &'a Scale>) -> Option<f64> {
    let mut tally: Vec<((i32, i32), usize, f64)> = Vec::new();
    for scale in scales {
        match tally.iter_mut().find(|(size, _, _)| *size == scale.size) {
            Some((_, count, _)) => *count += 1,
            None => tally.push((scale.size, 1, scale.s)),
        }
    }
    tally
        .iter()
        .fold(None, |best: Option<&((i32, i32), usize, f64)>, entry| {
            if best.is_none_or(|best| entry.1 > best.1) {
                Some(entry)
            } else {
                best
            }
        })
        .map(|(_, _, s)| *s)
}

/// One space of the system drawn most often, in page EVPU, ties to the
/// lowest-numbered system: every field the front end multiplies by its one
/// staff space is divided by it. The scale `s` that sets it is the space over
/// [`EVPU_PER_SPACE`].
pub(crate) fn staff_space(enigma: &Enigma) -> Option<f64> {
    let scales = scales(&systems(enigma), &pages(enigma));
    mode_scale(scales.iter().flatten()).map(|s| EVPU_PER_SPACE * s)
}

/// The size in points that a text states, as it prints. A size scales with
/// the staff by the scale `s` unless it is fixed; with no usable scale a
/// scaled size is unknown.
pub(crate) fn printed_points(stated: f64, fixed: bool, scale: Option<f64>) -> Option<f64> {
    if fixed {
        Some(stated)
    } else {
        scale.map(|s| stated * s)
    }
}

/// Reads the layout, and sets `Measure::system_break` where a system or page
/// starts and `Measure::staff_size` where a page is drawn at another size than
/// the page before.
pub(crate) fn read(enigma: &Enigma, staff_map: &StaffMap, score: &mut Score) -> SourceLayout {
    let pages = pages(enigma);
    let systems = systems(enigma);
    let scales = scales(&systems, &pages);
    let space = staff_space(enigma);

    // Page size and margins are page 1's: the first page is the only one the
    // front end can apply them to.
    let first_page = enigma.other("pageSpec", 1, 0);
    let page = first_page.and_then(|record| {
        Some(SourcePage {
            width_mm: (f64::from(record.small("width")?) * MM_PER_EVPU) as f32,
            height_mm: (f64::from(record.small("height")?) * MM_PER_EVPU) as f32,
        })
    });
    // The top and right margins are stored with their sign reversed.
    let margins = first_page.map(|record| {
        let edge = |name: &str, sign: f64| {
            (sign * f64::from(record.small(name).unwrap_or(0)) * MM_PER_EVPU) as f32
        };
        SourceMargins {
            top: edge("margTop", -1.0),
            right: edge("margRight", -1.0),
            bottom: edge("margBottom", 1.0),
            left: edge("margLeft", 1.0),
        }
    });
    let first_system_indent = space
        .zip(systems.iter().find(|(cmper, _)| *cmper == 1))
        .map(|(space, (_, record))| (f64::from(record.small("left").unwrap_or(0)) / space) as f32);

    // Each system's staves, with their lines against the reference line.
    let placed: Vec<Vec<Placed>> = systems
        .iter()
        .map(|&(cmper, record)| {
            let scaling = record.flag("hasStaffScaling");
            enigma
                .others
                .get("instUsed")
                .into_iter()
                .flat_map(|records| records.range((cmper, i32::MIN)..=(cmper, i32::MAX)))
                .filter_map(|(_, used)| {
                    let staff = used.small("inst")?;
                    let addr = staff_map.staves.get(&staff)?;
                    let (top, bottom) = staff_lines(enigma.other("staffSpec", staff, 0)?);
                    let percent = if scaling {
                        enigma
                            .detail("staffSize", (cmper, staff, 0))
                            .and_then(|record| record.small("staffPercent"))
                            .map_or(1.0, |percent| f64::from(percent) / 100.0)
                    } else {
                        1.0
                    };
                    Some(Placed {
                        staff,
                        addr,
                        from_top: f64::from(used.small("distFromTop").unwrap_or(0)),
                        top: top * percent,
                        bottom: bottom * percent,
                    })
                })
                .collect()
        })
        .collect();

    // Bottom line to top line, from the top-to-top distances.
    let (mut staff_gaps, mut part_gaps) = (Vec::new(), Vec::new());
    for staves in &placed {
        for pair in staves.windows(2) {
            let gap = (pair[0].from_top - pair[1].from_top + pair[0].bottom - pair[1].top)
                / EVPU_PER_SPACE;
            if pair[0].addr.part == pair[1].addr.part {
                staff_gaps.push(gap);
            } else {
                part_gaps.push(gap);
            }
        }
    }
    // Each side of a gap between two systems is in its own system's units.
    let mut system_gaps = Vec::new();
    if let Some(space) = space {
        for index in 1..systems.len() {
            let (Some(above), Some(below)) = (&scales[index - 1], &scales[index]) else {
                continue;
            };
            let (Some(last), Some(first)) = (placed[index - 1].last(), placed[index].first())
            else {
                continue;
            };
            if above.page != below.page {
                continue;
            }
            let field =
                |index: usize, name: &str| f64::from(systems[index].1.small(name).unwrap_or(0));
            let above_side = -field(index - 1, "bottom") + last.bottom;
            let below_side = -field(index, "distanceToPrev") - field(index, "top") - first.top;
            system_gaps.push((above_side * above.s + below_side * below.s) / space);
        }
    }

    // Lyric baselines: per lyric number, the depth below the staff's top line
    // at each (system, staff) that sings it. Verses, sections and choruses
    // share one numbering, in that order (as the lyric reader numbers them),
    // and each kind has baseline records of its own.
    let highest = |tag: &str| {
        enigma
            .texts
            .get(tag)
            .and_then(|texts| texts.keys().next_back().copied())
            .unwrap_or(0)
    };
    let (verses, sections) = (highest("verse"), highest("section"));
    let offsets = |tag: &str| -> HashMap<(i32, i32, i32), f64> {
        enigma
            .details_of(tag)
            .filter_map(|(&(first, second, _), record)| {
                Some((
                    (first, second, record.small("lyricNumber")?),
                    f64::from(record.small("basedisp").unwrap_or(0)),
                ))
            })
            .collect()
    };
    let kinds = ["Verse", "Section", "Chorus"].map(|kind| {
        (
            offsets(&format!("baselinesLyrics{kind}")),
            offsets(&format!("baselinesSysLyrics{kind}")),
        )
    });
    let kind_of = |number: i32| {
        if number <= verses {
            (&kinds[0], number)
        } else if number <= verses + sections {
            (&kinds[1], number - verses)
        } else {
            (&kinds[2], number - verses - sections)
        }
    };
    let mut depths: BTreeMap<i32, Vec<f64>> = BTreeMap::new();
    for (&(cmper, record), staves) in systems.iter().zip(&placed) {
        let measures = record.small("startMeas").unwrap_or(0)..record.small("endMeas").unwrap_or(0);
        for staff in staves {
            let sung: BTreeSet<i32> = score.parts[staff.addr.part].staves[staff.addr.staff]
                .measures
                .iter()
                .filter(|measure| measures.contains(&(measure.number as i32)))
                .flat_map(|measure| &measure.voices)
                .flat_map(|voice| &voice.events)
                .filter_map(|event| match event {
                    Event::Chord(chord) => Some(chord),
                    Event::Rest(_) => None,
                })
                .flat_map(|chord| &chord.lyrics)
                .map(|lyric| i32::from(lyric.number))
                .collect();
            for number in sung {
                let ((staff_offsets, system_offsets), own) = kind_of(number);
                let offset = |offsets: &HashMap<_, f64>, first, second| {
                    offsets.get(&(first, second, own)).copied().unwrap_or(0.0)
                };
                // The baseline starts half the bottom line down, and each of the
                // three records moves it.
                let position = staff.bottom / 2.0
                    + offset(staff_offsets, 0, 0)
                    + offset(staff_offsets, 0, staff.staff)
                    + offset(system_offsets, cmper, staff.staff);
                depths
                    .entry(number)
                    .or_default()
                    .push((staff.top - position) / EVPU_PER_SPACE);
            }
        }
    }
    let numbered: BTreeMap<i32, f64> = depths
        .into_iter()
        .filter_map(|(number, depths)| Some((number, median(depths)?)))
        .collect();
    // Finale gives each system its own rows, so a lyric sung in another
    // passage can sit on an earlier one's row: each keeps its own depth
    // rather than a step by number.
    let lyric_baselines: Vec<f32> = (1..)
        .map_while(|number| numbered.get(&number).map(|depth| *depth as f32))
        .collect();
    // The font and size below come from the verses' own texts.
    let medians: BTreeMap<i32, f64> = numbered
        .into_iter()
        .filter(|(number, _)| *number <= verses)
        .collect();
    let lyric_verse_gap = match lyric_baselines.as_slice() {
        [first, .., last] => Some((last - first) / (lyric_baselines.len() - 1) as f32),
        _ => None,
    }
    .filter(|gap| (0.5..=10.0).contains(gap));
    let font_name = |id: i32| {
        enigma
            .other("fontName", id, 0)
            .and_then(|record| record.text_of("name"))
    };
    // A text sets its own font; the option is the font of one that does not.
    let lyric_family = medians
        .keys()
        .next()
        .and_then(|verse| enigma.text("verse", *verse))
        .and_then(|raw| leading_font(raw, &font_name))
        .or_else(|| {
            enigma
                .options
                .child("fontOptions")
                .into_iter()
                .flat_map(|fonts| fonts.children_named("font"))
                .find(|font| font.attr("type") == Some("lyricVerse"))
                .and_then(|font| font.small("fontID"))
                .and_then(font_name)
        })
        .map(str::to_owned);

    // The first used verse's own size, else the option's; a size is fixed when
    // either the text's `^nfx` or the option says so.
    let lyric_option = enigma
        .options
        .child("fontOptions")
        .into_iter()
        .flat_map(|fonts| fonts.children_named("font"))
        .find(|font| font.attr("type") == Some("lyricVerse"));
    let (text_size, text_nfx) = medians
        .keys()
        .next()
        .and_then(|verse| enigma.text("verse", *verse))
        .map_or((None, 0), leading_size);
    let stated_pt = text_size.or_else(|| {
        lyric_option
            .and_then(|font| font.int("fontSize"))
            .filter(|size| *size > 0)
            .map(|size| size as f64)
    });
    let fixed_size = text_nfx & NFX_FIXED_SIZE != 0
        || lyric_option
            .and_then(|font| font.child("efx"))
            .is_some_and(|efx| efx.flag("absolute"));
    // The scale is the one that sets the staff space, as 24 system EVPU.
    let lyric_size_pt = stated_pt.and_then(|stated| {
        printed_points(
            stated,
            fixed_size,
            space.map(|space| space / EVPU_PER_SPACE),
        )
        .map(|points| points as f32)
    });

    let width = |block: &str, name: &str| {
        enigma
            .options
            .child(block)
            .and_then(|options| options.small(name))
            .filter(|width| *width > 0)
            .map(|width| (f64::from(width) / EFIX_PER_SPACE) as f32)
    };
    let lines = SourceLineWidths {
        staff_line: width("lineCurveOptions", "staffLineWidth"),
        stem: width("stemOptions", "stemWidth"),
        leger_line: width("lineCurveOptions", "legerLineWidth"),
        thin_barline: width("barlineOptions", "barlineWidth"),
        hairpin: width("smartShapeOptions", "crescLineWidth"),
        smart_line: width("smartShapeOptions", "smartLineWidth"),
        dashes: None,
        octave_line: None,
        pedal: None,
    };
    let grace_size = enigma
        .options
        .child("graceNoteOptions")
        .and_then(|options| options.small("gracePerc"))
        .filter(|percent| (1..=100).contains(percent))
        .map(|percent| percent as f32 / 100.0);

    // `multipleOf` numbers every nth measure, but no variant states n.
    let measure_numbers = enigma
        .others_of("measNumbRegion")
        .next()
        .and_then(|(_, region)| region.child("scoreData"))
        .and_then(|numbering| {
            let multiple = numbering.flag("multipleOf");
            let incidence = numbering.small("incidence").unwrap_or(0);
            if multiple && incidence == 1 {
                Some(SourceMeasureNumbers::Measure)
            } else if numbering.flag("startOfLine") {
                Some(SourceMeasureNumbers::System)
            } else if multiple && incidence > 1 {
                None
            } else {
                Some(SourceMeasureNumbers::None)
            }
        });

    // A page starts a system, so its first system is a page break; the first
    // page and the first measure need none.
    let mut breaks: HashMap<i32, Break> = HashMap::new();
    for &(cmper, record) in &systems {
        if let Some(start) = record.small("startMeas").filter(|start| *start > 1) {
            let on_page_start = pages
                .iter()
                .any(|page| page.cmper > 1 && page.first_system == cmper);
            let kind = if on_page_start {
                Break::Page
            } else {
                Break::System
            };
            breaks.insert(start, kind);
        }
    }

    // A page is drawn at the size most of its systems have, as a ratio to the
    // score's space; a system of another size on it is not scaled separately.
    // A page with no usable scale keeps the size of the page before.
    let mut page_sizes: HashMap<i32, u16> = HashMap::new();
    if let Some(space) = space {
        let mut previous = 10000;
        for page in &pages {
            let Some(s) = mode_scale(scales.iter().flatten().filter(|s| s.page == page.cmper))
            else {
                continue;
            };
            let ratio = (s * EVPU_PER_SPACE / space * 10000.0).round();
            // Out of the range the model's `staff_size` allows: the file's
            // sizes are not trusted at all.
            if !(1000.0..=40000.0).contains(&ratio) {
                page_sizes.clear();
                break;
            }
            let ratio = ratio as u16;
            let start = systems
                .iter()
                .find(|(cmper, _)| *cmper == page.first_system)
                .and_then(|(_, record)| record.small("startMeas"));
            if let (true, Some(start)) = (ratio != previous, start) {
                page_sizes.insert(start, ratio);
                previous = ratio;
            }
        }
    }
    for measure in score
        .parts
        .iter_mut()
        .flat_map(|part| &mut part.staves)
        .flat_map(|staff| &mut staff.measures)
    {
        measure.system_break = breaks.get(&(measure.number as i32)).copied();
        measure.staff_size = page_sizes.get(&(measure.number as i32)).copied();
    }

    // An optimised system lists only the staves it shows. The score's staves
    // it leaves out are marked hidden over its measures; the engraver honours
    // that only where the staff is empty, as Finale hides only empty staves.
    // A system that lists no staff at all is not an optimised one.
    for &(cmper, record) in &systems {
        let listed: BTreeSet<i32> = enigma
            .others
            .get("instUsed")
            .into_iter()
            .flat_map(|records| records.range((cmper, i32::MIN)..=(cmper, i32::MAX)))
            .filter_map(|(_, used)| used.small("inst"))
            .collect();
        if listed.is_empty() {
            continue;
        }
        let measures = record.small("startMeas").unwrap_or(0)..record.small("endMeas").unwrap_or(0);
        for (staff, addr) in &staff_map.staves {
            if listed.contains(staff) {
                continue;
            }
            for measure in &mut score.parts[addr.part].staves[addr.staff].measures {
                if measures.contains(&(measure.number as i32)) {
                    measure.hidden_in_source = true;
                }
            }
        }
    }

    SourceLayout {
        page,
        margins,
        staff_space_mm: space.map(|space| (space * MM_PER_EVPU) as f32),
        lyric_size_pt,
        distances: SourceDistances {
            system: median(system_gaps).map(|gap| gap as f32),
            staff: median(staff_gaps).map(|gap| gap as f32),
            part: median(part_gaps).map(|gap| gap as f32),
            top_system: None,
        },
        system_breaks: systems.len() > 1,
        states_pages: true,
        first_system_indent,
        lyric_baselines,
        lyric_verse_gap,
        lyric_family,
        lines,
        grace_size,
        // The system and page reductions are already in `staff_space_mm`; the
        // pages drawn at another size carry their ratio to it in
        // `Measure::staff_size`.
        staff_scale: None,
        measure_numbers,
        // No sample mirrors its margins.
        even_margins: None,
    }
}

/// The median; the mean of the middle two for an even count.
fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    Some(if values.is_empty() {
        return None;
    } else if values.len().is_multiple_of(2) {
        (values[middle - 1] + values[middle]) / 2.0
    } else {
        values[middle]
    })
}

/// The font a text's leading commands name: `^fontid(n)` by its font number,
/// `^font(name)` by name.
fn leading_font<'a>(
    mut raw: &'a str,
    font_name: &impl Fn(i32) -> Option<&'a str>,
) -> Option<&'a str> {
    while let Some(tag) = raw.strip_prefix('^') {
        let (name, rest) = tag.split_once('(')?;
        let (args, after) = rest.split_once(')')?;
        match name {
            "fontid" => return font_name(args.trim().parse().ok()?),
            // The second argument, when there is one, is a character-set code.
            "font" => return Some(args.rsplit_once(',').map_or(args, |(name, _)| name).trim()),
            _ => raw = after,
        }
    }
    None
}

/// The point size (when stated) and `^nfx` style (0 when stated none) of a
/// text's leading commands.
fn leading_size(mut raw: &str) -> (Option<f64>, u32) {
    let (mut size, mut nfx) = (None, 0);
    while let Some((name, rest)) = raw.strip_prefix('^').and_then(|tag| tag.split_once('(')) {
        let Some((args, after)) = rest.split_once(')') else {
            break;
        };
        match name {
            "size" => size = args.trim().parse().ok().filter(|size: &f64| *size > 0.0),
            "nfx" => nfx = args.trim().parse().unwrap_or(0),
            _ => {}
        }
        raw = after;
    }
    (size, nfx)
}

/// A staff's top and bottom lines against its reference line, in EVPU:
/// negative downward.
fn staff_lines(spec: &Element) -> (f64, f64) {
    let custom: Vec<i32> = spec
        .child("customStaff")
        .into_iter()
        .flat_map(|staff| staff.children_named("staffLine"))
        .filter_map(Element::value)
        .collect();
    match (custom.iter().min(), custom.iter().max()) {
        // Lines 11 to 15 are the standard five.
        (Some(&lowest), Some(&highest)) => (
            EVPU_PER_SPACE * f64::from(11 - lowest),
            EVPU_PER_SPACE * f64::from(11 - highest),
        ),
        _ => {
            let lines = spec.small("staffLines").unwrap_or(5);
            let spacing = spec.small("lineSpace").unwrap_or(24);
            (0.0, -f64::from(lines - 1) * f64::from(spacing))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_staff_lines_follow_the_staff_kind() {
        let enigma = Enigma::parse(
            r#"<finale xmlns="http://www.makemusic.com/2012/finale"><others>
  <staffSpec cmper="1"/>
  <staffSpec cmper="2"><staffLines>4</staffLines><lineSpace>36</lineSpace></staffSpec>
  <staffSpec cmper="3"><customStaff><staffLine>13</staffLine></customStaff></staffSpec>
  <staffSpec cmper="4"><customStaff>
    <staffLine>11</staffLine><staffLine>12</staffLine><staffLine>13</staffLine>
    <staffLine>14</staffLine><staffLine>15</staffLine>
  </customStaff></staffSpec>
</others></finale>"#,
        )
        .unwrap();
        let lines = |staff| staff_lines(enigma.other("staffSpec", staff, 0).unwrap());
        // No lines stated is Finale's standard staff.
        assert_eq!(lines(1), (0.0, -96.0));
        assert_eq!(lines(2), (0.0, -108.0));
        // One line, the middle one, sits two spaces below the top of a five-line staff.
        assert_eq!(lines(3), (-48.0, -48.0));
        assert_eq!(lines(4), (0.0, -96.0));
    }
}
