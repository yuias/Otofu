use super::script_error;
use super::shown::Written;
use crate::build::At;
use crate::finding::Finding;
use crate::form::{
    self, BarRef, ChordName, Field, Item, Line, PartItem, StaffRef, Statement, Syllable, Token,
};
use crate::place;
use otofu_model::{Clef, Score};
use std::collections::HashSet;

/// What the lines under one bar line of the script say.
pub(super) struct Block<'a> {
    pub(super) bar: usize,
    /// Of its first bar line.
    pub(super) line: usize,
    pub(super) short: bool,
    pub(super) items: Vec<(&'a Item, usize)>,
    pub(super) voices: Vec<(At, &'a [Token], usize)>,
    pub(super) lyrics: Vec<(At, u8, &'a [Syllable], usize)>,
    pub(super) chords: Vec<(At, &'a [ChordName], usize)>,
}

fn unsupported(line: usize, what: &str) -> Finding {
    script_error(
        "bad-item",
        line,
        format!("changing {what} is not supported yet"),
    )
}

fn same_item(held: &PartItem, said: &PartItem) -> bool {
    let names = |clefs: &[Clef]| -> Vec<_> { clefs.iter().copied().map(form::clef_name).collect() };
    match (held, said) {
        (PartItem::Clefs(held), PartItem::Clefs(said)) => names(held) == names(said),
        _ => held == said,
    }
}

/// The blocks of the script, the bars it names found in `score`, and how many
/// bars it adds after the last. A line that would change the header, a part or
/// a group is refused.
pub(super) fn blocks<'a>(
    score: &Score,
    written: &Written,
    lines: &'a [Line],
    broken: &HashSet<usize>,
    findings: &mut Vec<Finding>,
) -> (Vec<Block<'a>>, usize) {
    let ids = place::part_ids(score);
    let count = score.measure_count();
    let last = count.checked_sub(1).and_then(|at| place::number(score, at));
    let mut blocks: Vec<Block> = Vec::new();
    let mut added = 0;
    let mut current: Option<usize> = None;
    let mut early = false;
    // A bar line that could not be placed takes its lines with it.
    let mut lost = false;
    for line in lines {
        let number = line.number;
        if broken.contains(&number) && !matches!(line.statement, Statement::Bar { .. }) {
            continue;
        }
        match &line.statement {
            Statement::Header { field, value } => {
                let info = &score.info;
                let held = match field {
                    Field::Title => &info.title,
                    Field::Subtitle => &info.subtitle,
                    Field::Composer => &info.composer,
                    Field::Arranger => &info.arranger,
                    Field::Lyricist => &info.lyricist,
                    Field::Copyright => &info.copyright,
                };
                let held = held.as_ref().filter(|held| !held.is_empty());
                if value.as_ref().filter(|value| !value.is_empty()) != held {
                    findings.push(unsupported(number, &format!("the {}", field.name())));
                }
            }
            Statement::Part { id, part } => {
                let shown = written.header.iter().find_map(|statement| match statement {
                    Statement::Part {
                        id: held,
                        part: Some(spec),
                    } if held == id => Some(spec),
                    _ => None,
                });
                // What a line leaves out stays.
                let same = match (part, shown) {
                    (Some(part), Some(shown)) => {
                        part.name
                            .as_ref()
                            .is_none_or(|name| shown.name.as_ref() == Some(name))
                            && part
                                .items
                                .iter()
                                .all(|item| shown.items.iter().any(|held| same_item(held, item)))
                    }
                    _ => false,
                };
                if !same {
                    findings.push(unsupported(number, &format!("the part {id}")));
                }
            }
            Statement::Group {
                symbol,
                first,
                last,
                name,
            } => {
                let same = written.header.iter().any(|statement| {
                    matches!(statement, Statement::Group {
                        symbol: held,
                        first: from,
                        last: to,
                        name: called,
                    } if held == symbol
                        && from == first
                        && to == last
                        && (name.is_none() || called == name))
                });
                if !same {
                    findings.push(unsupported(number, &format!("the group {first}-{last}")));
                }
            }
            Statement::Bar { bar, short, items } => {
                let next = last.map_or(1, |last| last.saturating_add(added as u32 + 1));
                let new = (added > 0)
                    .then(|| match *bar {
                        BarRef::Number(wanted) => last
                            .filter(|&last| wanted > last && wanted < next)
                            .map(|last| count + (wanted - last - 1) as usize),
                        BarRef::Position(position) => {
                            (position > count && position <= count + added).then(|| position - 1)
                        }
                    })
                    .flatten();
                let appends = match *bar {
                    BarRef::Number(wanted) => {
                        wanted == next
                            && !(0..count).any(|at| place::number(score, at) == Some(wanted))
                    }
                    BarRef::Position(position) => position == count + added + 1,
                };
                let index = match new {
                    Some(index) => Ok(index),
                    None if appends => {
                        added += 1;
                        Ok(count + added - 1)
                    }
                    None => place::bars(score, &bar.to_string()).map(|bars| bars.start),
                };
                lost = false;
                let index = match index {
                    Ok(index) => index,
                    Err(mut finding) => {
                        finding.line = (number > 0).then_some(number);
                        findings.push(finding);
                        lost = true;
                        continue;
                    }
                };
                let slot = blocks
                    .iter()
                    .position(|block| block.bar == index)
                    .unwrap_or_else(|| {
                        blocks.push(Block {
                            bar: index,
                            line: number,
                            short: false,
                            items: Vec::new(),
                            voices: Vec::new(),
                            lyrics: Vec::new(),
                            chords: Vec::new(),
                        });
                        blocks.len() - 1
                    });
                current = Some(slot);
                blocks[slot].short |= short;
                blocks[slot]
                    .items
                    .extend(items.iter().map(|item| (item, number)));
            }
            Statement::Voice { staff, voice, .. } | Statement::Lyrics { staff, voice, .. } => {
                if lost {
                    continue;
                }
                let held = staff_line(score, &ids, current, staff, *voice, number, &mut early);
                let (slot, at) = match held {
                    Ok(held) => held,
                    Err(finding) => {
                        findings.extend(finding.map(|finding| *finding));
                        continue;
                    }
                };
                let block = &mut blocks[slot];
                let repeated = match &line.statement {
                    Statement::Voice { events, .. } => {
                        let held = block.voices.iter().find(|held| held.0 == at);
                        let held = held.map(|held| held.2);
                        if held.is_none() {
                            block.voices.push((at, events, number));
                        }
                        held
                    }
                    Statement::Lyrics {
                        verse, syllables, ..
                    } => {
                        let held = block
                            .lyrics
                            .iter()
                            .find(|held| held.0 == at && held.1 == *verse)
                            .map(|held| held.3);
                        if held.is_none() {
                            block.lyrics.push((at, *verse, syllables, number));
                        }
                        held
                    }
                    _ => None,
                };
                if let Some(first) = repeated {
                    findings.push(script_error(
                        "voice-repeated",
                        number,
                        format!(
                            "the bar already has this line (line {first}); a second voice is v2, \
                             the lower staff of a piano P1.2, a second verse lyrics2"
                        ),
                    ));
                }
            }
            Statement::Chords { staff, chords } => {
                if lost {
                    continue;
                }
                let held = staff_line(score, &ids, current, staff, 1, number, &mut early);
                let (slot, at) = match held {
                    Ok(held) => held,
                    Err(finding) => {
                        findings.extend(finding.map(|finding| *finding));
                        continue;
                    }
                };
                let block = &mut blocks[slot];
                if block.chords.iter().any(|held| held.0 == at) {
                    findings.push(script_error(
                        "voice-repeated",
                        number,
                        "the bar already has chord names for this staff; put them on one line",
                    ));
                    continue;
                }
                block.chords.push((at, chords, number));
            }
            // A verb ends the lines it is given.
            Statement::Verb(_) | Statement::Comment(_) => {}
        }
    }
    (blocks, added)
}

/// The block a staff line belongs to and the staff it names. `Err(None)` where
/// the error has been said.
fn staff_line(
    score: &Score,
    ids: &[String],
    current: Option<usize>,
    staff: &StaffRef,
    voice: u8,
    line: usize,
    early: &mut bool,
) -> Result<(usize, At), Option<Box<Finding>>> {
    let Some(current) = current else {
        let said = std::mem::replace(early, true);
        return Err((!said).then(|| {
            Box::new(script_error(
                "bar-order",
                line,
                "a line of music stands under its bar: write its bar line before it",
            ))
        }));
    };
    let index = |id: &str| ids.iter().position(|held| held == id);
    // A part may be called something that ends like a voice number.
    let suffixed = (staff.staff.is_none() && voice > 1)
        .then(|| index(&format!("{}v{voice}", staff.part)))
        .flatten();
    let (part, voice) = match suffixed {
        Some(part) => (part, 1),
        None => match index(&staff.part) {
            Some(part) => (part, voice),
            None => {
                let message = format!(
                    "there is no part {}; the parts are: {}",
                    staff.part,
                    ids.join(", ")
                );
                return Err(Some(Box::new(script_error("part-unknown", line, message))));
            }
        },
    };
    let name = match staff.staff {
        Some(staff) => format!("{}.{staff}", ids[part]),
        None => ids[part].clone(),
    };
    match place::staff(score, &name) {
        Ok((_, staff)) => Ok((current, At { part, staff, voice })),
        Err(mut finding) => {
            finding.line = (line > 0).then_some(line);
            Err(Some(Box::new(finding)))
        }
    }
}
