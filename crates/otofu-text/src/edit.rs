//! A script carried out on a score that exists.
//!
//! A line of the script is compared with the line `show` writes for the same
//! voice of the same bar, and only the difference is carried out. What the two
//! share stays as the score holds it, so a line sent back changes nothing, and
//! what the form cannot write lasts as long as the note that has it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

use otofu_document::Document;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::score::{host_rank, is_for_the_score};
use otofu_model::{
    Accidental, Beats, Clef, Command, Direction, DirectionKind, Duration, Event, Harmony, Id,
    Lyric, LyricAlign, Measure, Note, NotePlacement, Pitch, Placement, Rest, Score, Spanner,
    SpannerKind, StemDirection, Step, Syllabic, TimeSignature, TupletRatio, Voice,
};
use otofu_session::{BarAt, BarRange, HideEmptyStaves, Rewritten, Session};

use crate::build::{self, At, Element, Laid, LaidVoice, Spot, Staffing};
use crate::check::check;
use crate::finding::Finding;
use crate::form::{
    self, BarRef, Body, ChordName, Field, Head, Item, ItemValue, Length, LineKind, Mark, PartItem,
    Script, SignMark, StaffRef, Statement, Syllable, Token,
};
use crate::place;
use crate::show;

/// What an edit came to.
#[derive(Debug)]
pub struct Outcome {
    pub document: Document,
    /// The runs of bars that changed, as indices into the new score.
    pub changed: Vec<Range<usize>>,
    /// What was lost, then what the checks find in the bars that changed.
    pub notes: Vec<Finding>,
}

/// Carries `script` out on `document`. All of it goes in, or nothing does and
/// every error is given.
pub fn edit(document: Document, script: &Script, font: SmuflFont) -> Result<Outcome, Vec<Finding>> {
    carry_out(document, script, &HashSet::new(), font)
}

/// As [`edit`], on the text of a script, whose errors of reading are given with
/// those of carrying it out.
pub fn edit_text(document: Document, text: &str, font: SmuflFont) -> Result<Outcome, Vec<Finding>> {
    let mut read = form::read(text);
    // `show` writes no clef for a part without a staff, which the reader, that
    // makes new parts, does not take.
    let lines: Vec<&str> = text.lines().collect();
    let ids = place::part_ids(&document.score);
    read.faults.retain(|fault| {
        let words: Vec<&str> = fault
            .finding
            .line
            .and_then(|line| lines.get(line - 1))
            .map(|line| line.split_whitespace().collect())
            .unwrap_or_default();
        let staffless = words.first() == Some(&"part")
            && ids
                .iter()
                .position(|id| words.get(1) == Some(&id.as_str()))
                .is_some_and(|part| document.score.parts[part].staves.is_empty());
        !(staffless && words.contains(&"clefs=") && fault.finding.message.starts_with("clefs="))
    });
    if read.faults.is_empty() {
        return carry_out(document, &read.script, &HashSet::new(), font);
    }
    // The reader is the one `new` reads with, which has no verbs.
    for fault in &mut read.faults {
        let message = &mut fault.finding.message;
        if message.contains("which new does not do")
            && let Some((verb, _)) = message.split_once(' ')
        {
            *message = format!("{verb} is not supported yet");
        }
    }
    let broken: HashSet<usize> = read
        .faults
        .iter()
        .filter_map(|fault| fault.finding.line)
        .collect();
    // Beats are counted in the metre the score has there, which a script that
    // changes bars need not say.
    let score = &document.score;
    let times = score
        .parts
        .first()
        .and_then(|part| part.staves.first())
        .map(metres)
        .unwrap_or_default();
    let mut findings: Vec<Finding> = read
        .faults
        .into_iter()
        .map(|fault| {
            let mut finding = fault.finding;
            if let Some(onset) = fault.onset {
                let index = match (finding.bar, finding.position) {
                    (Some(bar), _) => (0..score.measure_count())
                        .find(|&index| place::number(score, index) == Some(bar)),
                    (None, position) => position.map(|position| position.saturating_sub(1)),
                };
                let time = index
                    .and_then(|index| times.get(index))
                    .or(times.last())
                    .cloned()
                    .unwrap_or_else(|| TimeSignature::new(4, 4));
                finding.beat = Some(place::beat(onset, &time));
            }
            finding
        })
        .collect();
    if let Err(more) = carry_out(document, &read.script, &broken, font) {
        findings.extend(more);
    }
    findings.sort_by_key(|finding| finding.line);
    Err(findings)
}

/// A staff, counted from 0.
type StaffAt = (usize, usize);

/// What `show` writes of one bar.
#[derive(Default)]
struct Shown {
    items: Vec<Item>,
    /// By the voice's number in the text.
    voices: HashMap<(StaffAt, u8), Vec<Token>>,
    lyrics: HashMap<(StaffAt, u8, u8), Vec<Syllable>>,
    chords: HashMap<StaffAt, Vec<ChordName>>,
    /// The comments on what the bar holds besides: the place and one thing.
    also: Vec<(String, String)>,
}

struct Written {
    /// The lines before the first bar.
    header: Vec<Statement>,
    bars: Vec<Shown>,
}

/// The whole score as `show` writes it, sorted by bar and line.
fn read_shown(score: &Score) -> Written {
    let ids = place::part_ids(score);
    let at = |staff: &StaffRef| {
        let part = ids
            .iter()
            .position(|id| *id == staff.part)
            .expect("show names the parts there are");
        (part, staff.staff.map_or(0, |staff| staff - 1))
    };
    let mut written = Written {
        header: Vec::new(),
        bars: Vec::new(),
    };
    for line in show::script(score, 0..score.measure_count(), &[]).lines {
        if let Statement::Bar { items, .. } = line.statement {
            written.bars.push(Shown {
                items,
                ..Shown::default()
            });
            continue;
        }
        let Some(bar) = written.bars.last_mut() else {
            written.header.push(line.statement);
            continue;
        };
        match line.statement {
            Statement::Voice {
                staff,
                voice,
                events,
            } => {
                bar.voices.insert((at(&staff), voice), events);
            }
            Statement::Lyrics {
                staff,
                voice,
                verse,
                syllables,
            } => {
                bar.lyrics.insert((at(&staff), voice, verse), syllables);
            }
            Statement::Chords { staff, chords } => {
                bar.chords.insert(at(&staff), chords);
            }
            Statement::Comment(text) => {
                if let Some((place, what)) = text.split_once(" also has: ") {
                    bar.also.extend(
                        what.split(", ")
                            .map(|what| (place.to_string(), what.to_string())),
                    );
                }
            }
            _ => {}
        }
    }
    written
}

/// What the lines under one bar line of the script say.
struct Block<'a> {
    bar: usize,
    short: bool,
    items: Vec<(&'a Item, usize)>,
    voices: Vec<(At, &'a [Token], usize)>,
    lyrics: Vec<(At, u8, &'a [Syllable], usize)>,
    chords: Vec<(At, &'a [ChordName], usize)>,
}

fn script_error(code: &'static str, line: usize, message: impl Into<String>) -> Finding {
    let mut finding = Finding::error(code, message);
    finding.line = (line > 0).then_some(line);
    finding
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
fn blocks<'a>(
    score: &Score,
    written: &Written,
    script: &'a Script,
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
    for line in &script.lines {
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
            Statement::Comment(_) => {}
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

/// The metre of each bar of a staff.
fn metres(staff: &otofu_model::Staff) -> Vec<TimeSignature> {
    let mut time = TimeSignature::new(4, 4);
    staff
        .measures
        .iter()
        .map(|measure| {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            time.clone()
        })
        .collect()
}

/// The lowest voice number on a staff, which the text calls 1.
fn lowest_voice(staff: &otofu_model::Staff) -> u8 {
    staff
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .filter(|voice| !voice.events.is_empty())
        .map(|voice| voice.number)
        .min()
        .unwrap_or(1)
}

fn source_voice(score: &Score, (part, staff): StaffAt, voice: u8) -> u8 {
    lowest_voice(&score.parts[part].staves[staff]).saturating_add(voice.saturating_sub(1))
}

/// The bar items of the script, each of which has to say what is so already.
fn items(score: &Score, written: &Written, blocks: &[Block], findings: &mut Vec<Finding>) {
    let mut key = None;
    let mut time = None;
    // The key and metre in force at each bar.
    let in_force: Vec<(Option<i8>, Option<String>)> = written
        .bars
        .iter()
        .map(|bar| {
            for item in &bar.items {
                match &item.value {
                    ItemValue::Key(fifths) => key = Some(*fifths),
                    ItemValue::Time(said) => time = Some(form::metre(said)),
                    _ => {}
                }
            }
            (key, time.clone())
        })
        .collect();
    for block in blocks {
        let (Some(shown), Some((key, time))) =
            (written.bars.get(block.bar), in_force.get(block.bar))
        else {
            continue;
        };
        let top = score
            .parts
            .first()
            .and_then(|part| part.staves.first())
            .and_then(|staff| staff.measures.get(block.bar));
        for &(item, line) in &block.items {
            let one = |held: &Item| held.value.word() == item.value.word();
            let holds = match &item.value {
                ItemValue::Key(said) => *key == Some(*said),
                ItemValue::Time(said) => time.as_ref() == Some(&form::metre(said)),
                ItemValue::Barline(Some(barline)) => {
                    top.is_some_and(|top| top.right_barline == *barline)
                }
                ItemValue::Tempo(None)
                | ItemValue::TempoChange(None)
                | ItemValue::Rehearsal(None)
                | ItemValue::Metronome(None)
                | ItemValue::Sign(None) => !shown
                    .items
                    .iter()
                    .any(|held| one(held) && held.beat == item.beat),
                ItemValue::Repeat(None)
                | ItemValue::Times(None)
                | ItemValue::Ending(None)
                | ItemValue::Barline(None) => !shown.items.iter().any(one),
                // A sign given no beat stands wherever it stands.
                ItemValue::Sign(_) if item.beat == Beats::from_integer(0) => {
                    shown.items.iter().any(|held| held.value == item.value)
                }
                _ => shown.items.contains(item),
            };
            if !holds {
                let mut finding =
                    unsupported(line, &format!("{}=", item.value.word())).at_bar(score, block.bar);
                finding.line = (line > 0).then_some(line);
                findings.push(finding);
            }
        }
    }
}

/// What a token is, which decides whether it can be an event already there.
#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Notes,
    Rest,
    Space,
    Unwritable,
}

/// A token of a voice line with what it takes from those before it said, so
/// that two that mean the same are equal.
#[derive(Clone, PartialEq)]
struct Flat {
    /// The clefs written before it.
    clefs: Vec<Clef>,
    /// The tuplet it is in, and whether it is the first and the last of it.
    tuplet: Option<(TupletRatio, bool, bool)>,
    sort: Sort,
    length: Option<Length>,
    /// From the lowest up, each with whether it is tied.
    heads: Vec<Head>,
    marks: Vec<Mark>,
    graces: Vec<Grace>,
}

#[derive(Clone, PartialEq)]
struct Grace {
    slash: bool,
    length: Option<Length>,
    heads: Vec<Head>,
    marks: Vec<Mark>,
}

/// The heads from the lowest up, with a tie of the whole chord put on each.
fn normal(heads: &[Head], marks: &[Mark]) -> (Vec<Head>, Vec<Mark>) {
    let mut heads = heads.to_vec();
    heads.sort_by_key(|head| (head.pitch.diatonic_position(), head.pitch.alter_quarters));
    let mut marks = marks.to_vec();
    if marks.contains(&Mark::Tie) && !heads.is_empty() {
        heads.iter_mut().for_each(|head| head.tie = true);
        marks.retain(|mark| *mark != Mark::Tie);
    }
    // Words keep their order, in which they are stacked.
    marks.sort_by_key(|mark| (!is_word(mark)).then(|| mark.to_string()));
    (heads, marks)
}

/// The events of a line, and the clefs after the last.
fn flatten(tokens: &[Token]) -> (Vec<Flat>, Vec<Clef>) {
    fn walk(
        tokens: &[Token],
        ratio: Option<TupletRatio>,
        value: &mut Option<Length>,
        clefs: &mut Vec<Clef>,
        flats: &mut Vec<Flat>,
    ) {
        for token in tokens {
            let event = match token {
                Token::Clef(clef) => {
                    clefs.push(*clef);
                    continue;
                }
                Token::Tuplet { ratio, events } => {
                    let first = flats.len();
                    walk(events, Some(*ratio), value, clefs, flats);
                    let count = flats.len();
                    for (at, flat) in flats.iter_mut().enumerate().skip(first) {
                        if let Some(tuplet) = &mut flat.tuplet {
                            tuplet.1 |= at == first;
                            tuplet.2 |= at + 1 == count;
                        }
                    }
                    continue;
                }
                Token::Event(event) => event,
            };
            let length = event.length.or(*value);
            *value = length.filter(|length| matches!(length, Length::Value { .. }));
            let mut graces = Vec::new();
            for group in &event.graces {
                let mut carried = None;
                for note in &group.notes {
                    carried = note.length.or(carried);
                    let Body::Notes(heads) = &note.body else {
                        continue;
                    };
                    let (heads, marks) = normal(heads, &note.marks);
                    graces.push(Grace {
                        slash: group.slash,
                        length: carried,
                        heads,
                        marks,
                    });
                }
            }
            let (sort, heads) = match &event.body {
                Body::Notes(heads) => (Sort::Notes, heads.as_slice()),
                Body::Rest => (Sort::Rest, [].as_slice()),
                Body::Space => (Sort::Space, [].as_slice()),
                Body::Unwritable => (Sort::Unwritable, [].as_slice()),
            };
            let (heads, marks) = normal(heads, &event.marks);
            flats.push(Flat {
                clefs: std::mem::take(clefs),
                tuplet: ratio.map(|ratio| (ratio, false, false)),
                sort,
                length,
                heads,
                marks,
                graces,
            });
        }
    }
    let mut flats = Vec::new();
    let mut clefs = Vec::new();
    walk(tokens, None, &mut None, &mut clefs, &mut flats);
    (flats, clefs)
}

/// The tokens with a note in the place of each `x`, which takes the marks a
/// note does.
fn stood_in(tokens: &[Token]) -> Vec<Token> {
    tokens
        .iter()
        .map(|token| match token {
            Token::Tuplet { ratio, events } => Token::Tuplet {
                ratio: *ratio,
                events: stood_in(events),
            },
            Token::Event(event) if event.body == Body::Unwritable => Token::Event(form::Event {
                body: Body::Notes(vec![Head {
                    pitch: Pitch::new(Step::C, 0, 4),
                    sign: SignMark::Needed,
                    tie: false,
                }]),
                ..event.clone()
            }),
            token => token.clone(),
        })
        .collect()
}

/// A voice of a bar that a line changes.
struct Change {
    bar: usize,
    staff: StaffAt,
    /// As the text numbers it.
    voice: u8,
    /// As the score numbers it.
    number: u8,
    line: usize,
    old: Vec<Flat>,
    new: Vec<Flat>,
    old_trailing: Vec<Clef>,
    new_trailing: Vec<Clef>,
    laid: LaidVoice,
    /// Whether the line takes the voice out.
    removed: bool,
    /// Whether the onsets or lengths differ.
    rhythm: bool,
}

/// An event with the moment it starts at.
fn onsets(events: &[Event], time: &TimeSignature) -> Vec<Beats> {
    let mut onset = Beats::from_integer(0);
    events
        .iter()
        .map(|event| {
            let at = onset;
            onset += event.whole_notes(time);
            at
        })
        .collect()
}

fn events_of(measure: &Measure, number: u8) -> &[Event] {
    measure
        .voices
        .iter()
        .find(|voice| voice.number == number)
        .map_or(&[], |voice| &voice.events)
}

/// The lengths of the events of a voice and the tuplets they are in.
fn rhythm(events: &[Event], time: &TimeSignature) -> Vec<(Beats, Option<TupletRatio>)> {
    events
        .iter()
        .map(|event| (event.whole_notes(time), event.duration().tuplet()))
        .collect()
}

fn pitches(notes: &[Note]) -> Vec<Pitch> {
    let mut pitches: Vec<Pitch> = notes.iter().filter_map(Note::pitch).collect();
    pitches.sort_by_key(|pitch| (pitch.diatonic_position(), pitch.alter_quarters));
    pitches
}

/// The notes of a chord from the lowest up, as the heads of its token are.
fn from_lowest(notes: &[Note]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by_key(|&at| {
        notes[at]
            .pitch()
            .map(|pitch| (pitch.diatonic_position(), pitch.alter_quarters))
    });
    order
}

/// The syllables held by events that are gone, and where they were.
struct Orphaned {
    bar: usize,
    staff: StaffAt,
    number: u8,
    onset: Beats,
    lyrics: Vec<Lyric>,
}

struct Editing {
    /// The score with the added bars, before any line.
    before: Score,
    next: Score,
    written: Written,
    ids: Box<dyn Iterator<Item = Id>>,
    findings: Vec<Finding>,
    lost: Vec<Finding>,
    orphaned: Vec<Orphaned>,
    /// By part, staff, and bar.
    metres: Vec<Vec<Vec<TimeSignature>>>,
}

fn word_of(directions: &[Direction], index: usize) -> Option<Mark> {
    show::voice_mark(directions, index).and_then(Result::ok)
}

fn is_word(mark: &Mark) -> bool {
    matches!(mark, Mark::Dynamic(_) | Mark::Text(_) | Mark::Tech(_))
}

fn distance(a: Beats, b: Beats) -> Beats {
    if a > b { a - b } else { b - a }
}

/// Where a direction is: the voice, the event and the place in its list.
type Held = (usize, usize, usize);

/// Each direction of a bar with the moment it stands at.
fn directions_of<'a>(
    measure: &'a Measure,
    time: &TimeSignature,
) -> Vec<(Held, Beats, &'a [Direction])> {
    let mut held = Vec::new();
    for (voice, line) in measure.voices.iter().enumerate() {
        for ((event, at), onset) in line
            .events
            .iter()
            .enumerate()
            .zip(onsets(&line.events, time))
        {
            let directions = at.directions();
            for (index, direction) in directions.iter().enumerate() {
                held.push(((voice, event, index), onset + direction.offset, directions));
            }
        }
    }
    held
}

/// Where the direction nearest to `moment` of those `wanted` is.
fn find_direction(
    measure: &Measure,
    time: &TimeSignature,
    moment: Beats,
    wanted: impl Fn(&DirectionKind) -> bool,
) -> Option<Held> {
    directions_of(measure, time)
        .into_iter()
        .filter(|(held, _, directions)| wanted(&directions[held.2].kind))
        .min_by_key(|&(held, at, _)| (distance(at, moment), held))
        .map(|found| found.0)
}

/// Takes the direction nearest to `moment` out of those `wanted`.
fn take_direction(
    measure: &mut Measure,
    time: &TimeSignature,
    moment: Beats,
    wanted: impl Fn(&DirectionKind) -> bool,
) -> Option<Direction> {
    let (voice, event, index) = find_direction(measure, time, moment, wanted)?;
    Some(
        measure.voices[voice].events[event]
            .directions_mut()
            .remove(index),
    )
}

/// Takes out the direction that `show` writes as `mark` on the note of the
/// voice `number` at `onset`, of those the voice holds itself where `own`.
fn take_word(
    measure: &mut Measure,
    time: &TimeSignature,
    number: u8,
    onset: Beats,
    mark: &Mark,
    own: bool,
) -> Option<Direction> {
    // Where each event starts, by voice.
    let events: Vec<(Beats, u8)> = measure
        .voices
        .iter()
        .flat_map(|voice| {
            onsets(&voice.events, time)
                .into_iter()
                .map(|onset| (onset, voice.number))
        })
        .collect();
    let found = directions_of(measure, time)
        .into_iter()
        .filter(|&((_, _, index), _, directions)| word_of(directions, index).as_ref() == Some(mark))
        .find(|&((voice, _, index), moment, directions)| {
            let holder = measure.voices[voice].number;
            if own && holder != number {
                return false;
            }
            if directions[index].offset == Beats::default() {
                return holder == number && moment == onset;
            }
            // As `show` places words drawn away from their note.
            events
                .iter()
                .min_by_key(|&&(at, voice)| (distance(at, moment), at, voice != holder, voice))
                .is_some_and(|&(at, voice)| {
                    (at, voice) == (onset, number) && distance(at, moment) <= Beats::new(1, 16)
                })
        });
    let (voice, event, index) = found?.0;
    Some(
        measure.voices[voice].events[event]
            .directions_mut()
            .remove(index),
    )
}

/// An event a mark may hang on: its rank, voice, place and onset.
type Host = ((u8, Beats, u8), usize, usize, Beats);

/// Hangs a direction at `moment` on the event of those `among` that ranks
/// first, keeping what stands for the score ahead of the rest.
fn hang(
    measure: &mut Measure,
    time: &TimeSignature,
    number: Option<u8>,
    moment: Beats,
    direction: Direction,
    ahead: usize,
) {
    let mut hosts: Vec<Host> = Vec::new();
    for (voice, line) in measure.voices.iter().enumerate() {
        for (event, onset) in onsets(&line.events, time).into_iter().enumerate() {
            let end = onset + line.events[event].whole_notes(time);
            let rank = host_rank(onset, end, line.number, moment);
            hosts.push((rank, voice, event, onset));
        }
    }
    let own = |host: &&Host| number.is_some_and(|number| measure.voices[host.1].number == number);
    let host = hosts
        .iter()
        .filter(own)
        .min_by_key(|host| host.0)
        .or_else(|| hosts.iter().min_by_key(|host| host.0))
        .copied();
    if let Some((_, voice, event, onset)) = host {
        let list = measure.voices[voice].events[event].directions_mut();
        let at = ahead.min(list.len());
        list.insert(
            at,
            Direction {
                offset: moment - onset,
                ..direction
            },
        );
    }
}

/// The words and dynamics of a line, each with the note it is on.
fn words_of(flats: &[Flat], onsets: &[Beats]) -> Vec<(Beats, Mark)> {
    flats
        .iter()
        .zip(onsets)
        .flat_map(|(flat, &onset)| {
            flat.marks
                .iter()
                .filter(|mark| is_word(mark))
                .map(move |mark| (onset, mark.clone()))
        })
        .collect()
}

/// The direction a mark of words makes, as on a new note.
fn word_direction(mark: &Mark, sung: bool) -> Option<Direction> {
    let words = |text: &str, italic| {
        build::direction(DirectionKind::Words {
            text: text.to_string(),
            italic,
            bold: false,
            size: None,
        })
    };
    Some(match mark {
        Mark::Dynamic(name) => build::direction(DirectionKind::Dynamic(name.clone())),
        Mark::Text(text) => Direction {
            placement: (!sung).then_some(Placement::Below),
            ..words(text, true)
        },
        Mark::Tech(text) => words(text, false),
        _ => return None,
    })
}

/// The clefs `show` writes within a bar, and where.
fn clef_tokens(flats: &[Flat], onsets: &[Beats]) -> Vec<(Beats, Clef)> {
    flats
        .iter()
        .zip(onsets)
        .skip(1)
        .filter_map(|(flat, &onset)| Some((onset, *flat.clefs.last()?)))
        .collect()
}

/// The clef a staff reads in as the bar at `index` starts, before what the bar
/// states, and at its end.
fn clef_before(score: &Score, (part, staff): StaffAt, index: usize) -> Clef {
    let mut time = TimeSignature::new(4, 4);
    let mut clef = Clef::TREBLE;
    for measure in score.parts[part].staves[staff].measures.iter().take(index) {
        if let Some(stated) = &measure.attributes.time {
            time = stated.clone();
        }
        if let Some(stated) = measure.attributes.clef {
            clef = stated;
        }
        if let Some(&(_, changed)) = measure.clef_changes(&time).last() {
            clef = changed;
        }
        clef = measure.closing_clef.unwrap_or(clef);
    }
    clef
}

/// What `show` names that goes with the note or bar that has it.
const OF_EVENTS: [&str; 14] = [
    "a two-note tremolo",
    "a mid-bar clef",
    "a clef of another kind",
    "a tuplet without number or bracket",
    "a fingering of other text",
    "cue notes",
    "hidden notes",
    "noteheads of another shape",
    "an arpeggio with an arrow or bracket",
    "an ornament with a sign",
    "a delayed or slashed turn",
    "a fermata of another shape",
    "a breath mark of another shape",
    "two syllables of one verse",
];

/// What the form cannot write of an event, which goes with it.
fn unwritten(event: &Event) -> Vec<&'static str> {
    use otofu_model::{Arpeggio, FermataShape, NoteheadShape};
    let mut held = Vec::new();
    if event
        .fermata()
        .is_some_and(|fermata| fermata.shape != FermataShape::Normal)
    {
        held.push("a fermata of another shape");
    }
    match event {
        Event::Rest(rest) => {
            if rest.cue {
                held.push("cue notes");
            }
        }
        Event::Chord(chord) => {
            if chord.cue {
                held.push("cue notes");
            }
            if chord.notes.iter().any(|note| !note.visible) {
                held.push("hidden notes");
            }
            if chord
                .notes
                .iter()
                .any(|note| note.head != NoteheadShape::Normal || note.filled.is_some())
            {
                held.push("noteheads of another shape");
            }
            if chord
                .arpeggio
                .is_some_and(|held| held != Arpeggio::Rolled { direction: None })
            {
                held.push("an arpeggio with an arrow or bracket");
            }
            if let Some(ornament) = chord.ornament {
                if ornament.accidental_above.is_some() || ornament.accidental_below.is_some() {
                    held.push("an ornament with a sign");
                } else if !form::ORNAMENTS
                    .iter()
                    .any(|(_, named)| *named == ornament.kind)
                {
                    held.push("a delayed or slashed turn");
                }
            }
            if chord.articulations.iter().any(|articulation| {
                !form::ARTICULATIONS
                    .iter()
                    .any(|(_, named)| named == articulation)
            }) {
                held.push("a breath mark of another shape");
            }
        }
    }
    held
}

fn sign_of(pitch: Pitch) -> Option<Accidental> {
    Accidental::from_alter(pitch.alter_quarters / 2)
}

/// Prints what `?` and `=` ask for, or takes it off again.
fn set_sign(note: &mut Note, sign: SignMark) {
    note.accidental = match sign {
        SignMark::Needed => None,
        _ => note.pitch().and_then(sign_of),
    };
    note.accidental_parentheses = sign == SignMark::Bracketed;
}

/// Prints what `?` and `=` ask of the notes of a new event, its grace notes
/// among them.
fn ask_signs(event: &mut Event, flat: &Flat) {
    let Event::Chord(chord) = event else {
        return;
    };
    let graces = chord.graces.iter_mut().zip(&flat.graces);
    for (notes, heads) in graces
        .map(|(grace, flat)| (&mut grace.notes, &flat.heads))
        .chain([(&mut chord.notes, &flat.heads)])
    {
        let order = from_lowest(notes);
        for (at, head) in order.into_iter().zip(heads) {
            if head.sign != SignMark::Needed {
                set_sign(&mut notes[at], head.sign);
            }
        }
    }
}

/// Puts on `event` what the line says of it now and did not before. The rest
/// stays, whether the form can write it or not.
fn apply_marks(event: &mut Event, old: &Flat, new: &Flat, laid: &Event) {
    let changed = |wanted: fn(&Mark) -> bool| {
        !old.marks
            .iter()
            .filter(|mark| wanted(mark))
            .eq(new.marks.iter().filter(|mark| wanted(mark)))
    };
    if changed(|mark| *mark == Mark::Fermata) {
        *event.fermata_mut() = laid.fermata();
    }
    match (event, laid) {
        (Event::Rest(rest), Event::Rest(_)) => {
            if old.sort != new.sort {
                rest.visible = new.sort == Sort::Rest;
            }
        }
        (Event::Chord(chord), Event::Chord(laid)) => {
            let order = from_lowest(&chord.notes);
            for ((&at, was), is) in order.iter().zip(&old.heads).zip(&new.heads) {
                if was.sign != is.sign {
                    set_sign(&mut chord.notes[at], is.sign);
                }
            }
            if changed(|mark| matches!(mark, Mark::Articulation(_))) {
                let nameable = |articulation: &otofu_model::Articulation| {
                    form::ARTICULATIONS
                        .iter()
                        .any(|(_, named)| named == articulation)
                };
                chord
                    .articulations
                    .retain(|held| !nameable(held) || laid.articulations.contains(held));
                for &articulation in &laid.articulations {
                    if !chord.articulations.contains(&articulation) {
                        chord.articulations.push(articulation);
                    }
                }
            }
            if changed(|mark| matches!(mark, Mark::Ornament(_))) {
                chord.ornament = laid.ornament;
            }
            if changed(|mark| *mark == Mark::Arpeggio) {
                chord.arpeggio = laid.arpeggio;
            }
            if changed(|mark| matches!(mark, Mark::Tremolo(_))) {
                chord.tremolo = laid.tremolo;
            }
            if changed(|mark| matches!(mark, Mark::Finger(_))) {
                let fingered = from_lowest(&laid.notes);
                for (&at, &from) in order.iter().zip(&fingered) {
                    chord.notes[at].fingering = laid.notes[from].fingering.clone();
                }
            }
            if changed(|mark| matches!(mark, Mark::Staff(_))) {
                chord.staff_shift = laid.staff_shift;
            }
        }
        _ => {}
    }
}

impl Editing {
    fn mint(&mut self) -> Id {
        self.ids.next().expect("unminted ids do not run out")
    }

    fn lose(&mut self, bar: usize, staff: Option<StaffAt>, voice: Option<u8>, what: &str) {
        let mut finding = Finding::hint("lost", what).at_bar(&self.before, bar);
        if let Some((part, staff)) = staff {
            finding = finding.on_staff(&self.before, part, staff);
        }
        finding.voice = voice;
        add_lost(&mut self.lost, finding);
    }

    fn fail(&mut self, mut finding: Finding, bar: usize, staff: StaffAt, voice: u8, line: usize) {
        finding = finding
            .at_bar(&self.before, bar)
            .on_staff(&self.before, staff.0, staff.1);
        finding.voice = Some(voice);
        finding.line = (line > 0).then_some(line);
        self.findings.push(finding);
    }

    fn time(&self, (part, staff): StaffAt, bar: usize) -> TimeSignature {
        self.metres[part][staff][bar].clone()
    }

    /// Whether the staff of `bar` is there to be written.
    fn reaches(&self, (part, staff): StaffAt, bar: usize) -> bool {
        bar < self.before.parts[part].staves[staff].measures.len()
    }

    /// Lays out the voice lines of a block that change something.
    fn changes(&mut self, block: &Block, sung: &HashSet<StaffAt>) -> Vec<Change> {
        let mut changes = Vec::new();
        for &(at, tokens, line) in &block.voices {
            let staff = (at.part, at.staff);
            if !self.reaches(staff, block.bar) {
                let finding = Finding::error("bar-unknown", "this staff has no such bar");
                self.fail(finding, block.bar, staff, at.voice, line);
                continue;
            }
            let time = self.time(staff, block.bar);
            let number = source_voice(&self.before, staff, at.voice);
            let shown = self.written.bars[block.bar].voices.get(&(staff, at.voice));
            let (old, old_trailing) = flatten(shown.map_or(&[], Vec::as_slice));
            let measure = &self.before.parts[at.part].staves[at.staff].measures[block.bar];
            let held = events_of(measure, number);

            let removed = tokens.is_empty();
            let mut tokens = tokens.to_vec();
            if removed {
                let others = measure
                    .voices
                    .iter()
                    .any(|voice| voice.number != number && !voice.events.is_empty());
                // A staff keeps its first voice, which rests where it is
                // taken out.
                if !held.is_empty() && (at.voice == 1 || !others) {
                    tokens = self.rests(block, staff);
                }
            }
            let (new, new_trailing) = flatten(&tokens);
            if (&new, &new_trailing) == (&old, &old_trailing) {
                continue;
            }

            let on = Staffing {
                staff: at.staff,
                staves: self.before.parts[at.part].staves.len(),
                sung: sung.contains(&staff),
            };
            let mut found = Vec::new();
            let laid = build::lay(&stood_in(&tokens), &time, on, &mut found);
            let lengths: Vec<_> = laid
                .events
                .iter()
                .map(|laid| {
                    let event = &laid.event;
                    (event.whole_notes(&time), event.duration().tuplet())
                })
                .collect();
            let differs = lengths != rhythm(held, &time);
            // A bar that holds a tuplet the form would not write keeps it as
            // long as the rhythm stands.
            found.retain(|finding| differs || finding.code != "tuplet-count");
            let failed = !found.is_empty();
            for finding in found {
                self.fail(finding, block.bar, staff, at.voice, line);
            }
            if failed {
                continue;
            }
            changes.push(Change {
                bar: block.bar,
                staff,
                voice: at.voice,
                number,
                line,
                old,
                new,
                old_trailing,
                new_trailing,
                laid,
                removed,
                rhythm: differs,
            });
        }
        changes
    }

    /// The rests of a whole bar, or of a short one.
    fn rests(&self, block: &Block, staff: StaffAt) -> Vec<Token> {
        let rest = |length| {
            Token::Event(form::Event {
                graces: Vec::new(),
                body: Body::Rest,
                length: Some(length),
                marks: Vec::new(),
            })
        };
        let time = self.time(staff, block.bar);
        let longest = self.longest(block.bar, &time);
        match longest {
            Some(length) if time.is_printed() && length < time.measure_length() => {
                let from = match block.bar {
                    0 => time.measure_length() - length,
                    _ => Beats::default(),
                };
                time.rests(from, length)
                    .into_iter()
                    .map(|duration| {
                        rest(match duration {
                            Duration::Written { value, dots, .. } => Length::Value { value, dots },
                            Duration::Measure => Length::Bar,
                            Duration::Exact(length) => Length::Exact(length),
                        })
                    })
                    .collect()
            }
            _ => vec![rest(Length::Bar)],
        }
    }

    /// The longest voice of the bar at `bar` over all staves, those that rest
    /// the whole bar aside.
    fn longest(&self, bar: usize, time: &TimeSignature) -> Option<Beats> {
        self.before
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .filter_map(|staff| staff.measures.get(bar))
            .flat_map(|measure| &measure.voices)
            .filter(|voice| {
                !voice
                    .events
                    .iter()
                    .all(|event| event.duration() == Duration::Measure)
            })
            .map(|voice| voice.length(time))
            .max()
    }

    /// Puts the voices of one staff of one bar as its lines have them.
    fn merge(&mut self, staff: StaffAt, bar: usize, changes: &[&Change], sung: bool) {
        let (part, held) = staff;
        let time = self.time(staff, bar);
        let mut measure = self.next.parts[part].staves[held].measures[bar].clone();
        let zero = Beats::default();

        // Words and dynamics first, while every event is where `show` saw it.
        // Those to hang once the new events are in place, by voice and moment.
        let mut pending: Vec<(u8, Beats, Direction)> = Vec::new();
        for change in changes {
            let old_at = onsets(events_of(&measure, change.number), &time);
            let new_at = laid_onsets(change, &time);
            let old = words_of(&change.old, &old_at);
            let mut new = words_of(&change.new, &new_at);
            for (onset, mark) in old {
                let kept = new.iter().position(|held| *held == (onset, mark.clone()));
                match kept {
                    Some(at) => {
                        new.remove(at);
                        // It stays on its note, which may not be where it was
                        // drawn from before. One another voice holds stays put.
                        if change.rhythm
                            && let Some(direction) =
                                take_word(&mut measure, &time, change.number, onset, &mark, true)
                        {
                            let direction = Direction {
                                offset: zero,
                                ..direction
                            };
                            pending.push((change.number, onset, direction));
                        }
                    }
                    None => {
                        take_word(&mut measure, &time, change.number, onset, &mark, false);
                    }
                }
            }
            for (onset, mark) in new {
                if let Some(direction) = word_direction(&mark, sung) {
                    pending.push((change.number, onset, direction));
                }
            }
        }

        // Directions of events that are gone, by voice and moment.
        let mut orphans: Vec<(u8, Beats, Direction, bool)> = Vec::new();
        let mut clefs: Vec<(u8, Beats, Clef)> = Vec::new();
        for change in changes {
            let old: Vec<Event> = events_of(&measure, change.number).to_vec();
            let old_at = onsets(&old, &time);
            let new_at = laid_onsets(change, &time);
            let shown_clefs = clef_tokens(&change.old, &old_at);
            let new_clefs = clef_tokens(&change.new, &new_at);
            let mut used = vec![false; old.len()];
            let mut events = Vec::new();
            let mut moved_pitch = false;
            for (index, (new, laid)) in change.new.iter().zip(&change.laid.events).enumerate() {
                let length = laid.event.whole_notes(&time);
                let found = (0..old.len()).find(|&at| {
                    let (Some(flat), event) = (change.old.get(at), &old[at]) else {
                        return false;
                    };
                    !used[at]
                        && old_at[at] == new_at[index]
                        && event.whole_notes(&time) == length
                        && event.duration().tuplet() == laid.event.duration().tuplet()
                        && flat.length == new.length
                        && match (new.sort, event) {
                            (Sort::Unwritable, _) => flat.sort == Sort::Unwritable,
                            (Sort::Notes, Event::Chord(chord)) => {
                                flat.sort == Sort::Notes
                                    && pitches(&chord.notes)
                                        == new
                                            .heads
                                            .iter()
                                            .map(|head| head.pitch)
                                            .collect::<Vec<_>>()
                            }
                            (Sort::Rest | Sort::Space, Event::Rest(_)) => true,
                            _ => false,
                        }
                });
                let event = match found {
                    Some(at) => {
                        used[at] = true;
                        let mut event = old[at].clone();
                        let flat = &change.old[at];
                        apply_marks(&mut event, flat, new, &laid.event);
                        if flat.graces != new.graces {
                            self.graces(&mut event, flat, new, &laid.event);
                        }
                        if flat.tuplet != new.tuplet {
                            set_tuplet(&mut event, &laid.event);
                        }
                        event
                    }
                    None => {
                        if new.sort == Sort::Unwritable {
                            let finding = Finding::error(
                                "unwritable",
                                "x stands for what show cannot write, and only where that \
                                 still stands; write notes or rests",
                            );
                            self.fail(finding, bar, staff, change.voice, change.line);
                        }
                        let mut event = self.new_event(&laid.event);
                        ask_signs(&mut event, new);
                        // The same slot keeps how it was beamed and bracketed.
                        if !change.rhythm
                            && let Some(was) = old.get(index)
                        {
                            take_slot(&mut event, was);
                        }
                        event
                    }
                };
                moved_pitch |= match &event {
                    Event::Chord(chord) => !old.iter().zip(&old_at).any(|(was, &onset)| {
                        onset == new_at[index]
                            && matches!(was, Event::Chord(was)
                                    if pitches(&was.notes) == pitches(&chord.notes))
                    }),
                    Event::Rest(_) => false,
                };
                events.push(event);
            }

            for (at, was) in old.iter().enumerate() {
                if used[at] {
                    continue;
                }
                let mut directions = was.directions();
                // With the rhythm as it was, the new event in the same slot
                // takes them over just as they stood.
                if !change.rhythm
                    && let Some(event) = events.get_mut(at)
                {
                    event.directions_mut().extend_from_slice(directions);
                    directions = &[];
                }
                for (index, direction) in directions.iter().enumerate() {
                    let for_score = is_for_the_score(directions, index);
                    orphans.push((
                        change.number,
                        old_at[at] + direction.offset,
                        direction.clone(),
                        for_score,
                    ));
                }
                if let Some(clef) = was.clef_change()
                    && !shown_clefs.contains(&(old_at[at], clef))
                {
                    clefs.push((change.number, old_at[at], clef));
                }
                if let Event::Chord(chord) = was
                    && !chord.lyrics.is_empty()
                {
                    self.orphaned.push(Orphaned {
                        bar,
                        staff,
                        number: change.number,
                        onset: old_at[at],
                        lyrics: chord.lyrics.clone(),
                    });
                }
                // Where nothing stands in its slot, what only it had is gone.
                for what in unwritten(was) {
                    self.lose(bar, Some(staff), Some(change.voice), what);
                }
            }

            // A clef the line wrote and writes no longer, or writes anew.
            for (event, &onset) in events.iter_mut().zip(&new_at) {
                for &(at, clef) in &shown_clefs {
                    if at == onset
                        && !new_clefs.contains(&(at, clef))
                        && event.clef_change() == Some(clef)
                    {
                        *event.clef_change_mut() = None;
                    }
                }
                for &(at, clef) in &new_clefs {
                    // Written anew, or written still over a note that is new.
                    let held = old
                        .iter()
                        .zip(&old_at)
                        .any(|(was, &held)| held == at && was.clef_change() == Some(clef));
                    if at == onset && (held || !shown_clefs.contains(&(at, clef))) {
                        *event.clef_change_mut() = Some(clef);
                    }
                }
            }

            // Beams and stems follow the notes.
            if change.rhythm || moved_pitch {
                for event in &mut events {
                    if let Event::Chord(chord) = event {
                        if change.rhythm {
                            chord.beams.clear();
                        }
                        chord.stem = StemDirection::Automatic;
                    }
                }
            }

            let slot = measure
                .voices
                .iter()
                .position(|voice| voice.number == change.number);
            match slot {
                Some(slot) if events.is_empty() => {
                    measure.voices.remove(slot);
                }
                Some(slot) => measure.voices[slot].events = events,
                None if events.is_empty() => {}
                None => {
                    let at = measure
                        .voices
                        .iter()
                        .position(|voice| voice.number > change.number)
                        .unwrap_or(measure.voices.len());
                    measure.voices.insert(
                        at,
                        Voice {
                            number: change.number,
                            events,
                        },
                    );
                }
            }
        }

        let mut ahead = 0;
        for (number, moment, direction, for_score) in orphans {
            // Bar items and chord names belong to the staff, not to a voice.
            let own = !for_score && !matches!(direction.kind, DirectionKind::Harmony(_));
            let at = if for_score { ahead } else { usize::MAX };
            hang(
                &mut measure,
                &time,
                own.then_some(number),
                moment,
                direction,
                at,
            );
            ahead += usize::from(for_score);
        }
        for (number, moment, direction) in pending {
            hang(
                &mut measure,
                &time,
                Some(number),
                moment,
                direction,
                usize::MAX,
            );
        }
        for (number, moment, clef) in clefs {
            let Some(voice) = measure
                .voices
                .iter_mut()
                .find(|voice| voice.number == number)
            else {
                continue;
            };
            let at = onsets(&voice.events, &time)
                .iter()
                .position(|&onset| onset >= moment);
            if let Some(at) = at {
                *voice.events[at].clef_change_mut() = Some(clef);
            }
        }
        self.next.parts[part].staves[held].measures[bar] = measure;
        self.clef(staff, bar, changes);
    }

    /// The clef a line opens with is the bar's. One left out stays.
    fn clef(&mut self, staff: StaffAt, bar: usize, changes: &[&Change]) {
        for change in changes {
            if change.new_trailing != change.old_trailing
                && !change.new_trailing.is_empty()
                && !change.new.is_empty()
            {
                let finding = Finding::error(
                    "bad-mark",
                    "no note follows clef=; put it on the line of the next bar",
                );
                self.fail(finding, bar, staff, change.voice, change.line);
            }
        }
        let leading = |flats: &[Flat], trailing: &[Clef]| {
            flats
                .first()
                .map_or(trailing, |flat| &flat.clefs)
                .last()
                .copied()
        };
        let Some(clef) = changes.iter().find_map(|change| {
            let new = leading(&change.new, &change.new_trailing);
            new.filter(|_| new != leading(&change.old, &change.old_trailing))
        }) else {
            return;
        };
        let previous = clef_before(&self.next, staff, bar);
        let time = self.time(staff, bar);
        let measure = &mut self.next.parts[staff.0].staves[staff.1].measures[bar];
        measure.attributes.clef = (bar == 0 || clef != previous).then_some(clef);
        for voice in &mut measure.voices {
            let at = onsets(&voice.events, &time);
            for (event, onset) in voice.events.iter_mut().zip(at) {
                if onset == Beats::default() {
                    *event.clef_change_mut() = None;
                }
                // The height of a rest was given as a pitch in the old clef.
                if let Event::Rest(rest) = event {
                    rest.position = None;
                }
            }
        }
    }

    /// An event as laid out, with ids of its own and without the marks that are
    /// hung by where they stand.
    fn new_event(&mut self, laid: &Event) -> Event {
        let mut event = laid.clone();
        event.directions_mut().clear();
        *event.clef_change_mut() = None;
        match &mut event {
            Event::Chord(chord) => {
                chord.id = self.mint();
                for note in &mut chord.notes {
                    note.id = self.mint();
                }
                for grace in &mut chord.graces {
                    grace.id = self.mint();
                    for note in &mut grace.notes {
                        note.id = self.mint();
                    }
                }
            }
            Event::Rest(rest) => rest.id = self.mint(),
        }
        event
    }

    /// The grace notes of a note that is kept, those that are the same staying
    /// as they are.
    fn graces(&mut self, event: &mut Event, old: &Flat, new: &Flat, laid: &Event) {
        let laid = self.new_event(laid);
        let (Event::Chord(chord), Event::Chord(laid)) = (event, laid) else {
            return;
        };
        let mut held: Vec<Option<otofu_model::Grace>> = chord.graces.drain(..).map(Some).collect();
        for (mut grace, flat) in laid.graces.into_iter().zip(&new.graces) {
            let same = |was: &Grace| {
                was.slash == flat.slash
                    && was.length == flat.length
                    && was.heads.len() == flat.heads.len()
                    && was
                        .heads
                        .iter()
                        .zip(&flat.heads)
                        .all(|(a, b)| a.pitch == b.pitch)
            };
            let found = (0..held.len())
                .find(|&at| held[at].is_some() && old.graces.get(at).is_some_and(same));
            if let Some(at) = found
                && let Some(mut kept) = held[at].take()
            {
                let order = from_lowest(&kept.notes);
                for ((&note, was), is) in order.iter().zip(&old.graces[at].heads).zip(&flat.heads) {
                    if was.sign != is.sign {
                        set_sign(&mut kept.notes[note], is.sign);
                    }
                }
                kept.staff_shift = grace.staff_shift;
                grace = kept;
            } else {
                for (note, head) in grace.notes.iter_mut().zip(&flat.heads) {
                    if head.sign != SignMark::Needed {
                        set_sign(note, head.sign);
                    }
                }
            }
            chord.graces.push(grace);
        }
    }
}

fn laid_onsets(change: &Change, time: &TimeSignature) -> Vec<Beats> {
    let mut onset = Beats::default();
    change
        .laid
        .events
        .iter()
        .map(|laid: &Laid| {
            let at = onset;
            onset += laid.event.whole_notes(time);
            at
        })
        .collect()
}

fn set_tuplet(event: &mut Event, from: &Event) {
    let (start, stop) = match from {
        Event::Chord(chord) => (chord.tuplet_start, chord.tuplet_stop),
        Event::Rest(rest) => (rest.tuplet_start, rest.tuplet_stop),
    };
    match event {
        Event::Chord(chord) => (chord.tuplet_start, chord.tuplet_stop) = (start, stop),
        Event::Rest(rest) => (rest.tuplet_start, rest.tuplet_stop) = (start, stop),
    }
}

/// What belongs to the place of an event in its voice rather than to its note.
fn take_slot(event: &mut Event, was: &Event) {
    let (start, stop, style) = match was {
        Event::Chord(chord) => (chord.tuplet_start, chord.tuplet_stop, chord.tuplet_style),
        Event::Rest(rest) => (rest.tuplet_start, rest.tuplet_stop, rest.tuplet_style),
    };
    match event {
        Event::Chord(chord) => {
            (chord.tuplet_start, chord.tuplet_stop, chord.tuplet_style) = (start, stop, style);
            if let Event::Chord(was) = was {
                chord.beams.clone_from(&was.beams);
            }
        }
        Event::Rest(rest) => {
            (rest.tuplet_start, rest.tuplet_stop, rest.tuplet_style) = (start, stop, style);
        }
    }
}

/// What `show` writes of the curves and lines of one note or rest.
struct Noted {
    number: u8,
    bar: usize,
    voice: usize,
    event: usize,
    grace: Option<usize>,
    onset: Beats,
    length: Beats,
    line: Option<usize>,
    pitches: Vec<Pitch>,
    around: build::Around,
    lines: Vec<Mark>,
}

fn around(heads: &[Head], marks: &[Mark]) -> build::Around {
    let count = |wanted: Mark| marks.iter().filter(|mark| **mark == wanted).count();
    build::Around {
        tied: heads.iter().map(|head| head.tie).collect(),
        signs: Vec::new(),
        slur_ends: count(Mark::SlurEnd),
        slur_starts: count(Mark::SlurStart),
    }
}

/// The notes and rests of a staff of `score` with what reaches from each, the
/// voices of `changes` as their new lines have it and the rest as `show` does.
fn noted(
    score: &Score,
    written: &[Shown],
    times: &[TimeSignature],
    staff: StaffAt,
    changes: &[Change],
) -> Vec<Noted> {
    let measures = &score.parts[staff.0].staves[staff.1].measures;
    let lowest = lowest_voice(&score.parts[staff.0].staves[staff.1]);
    let mut noted = Vec::new();
    for (bar, measure) in measures.iter().enumerate() {
        for (voice, held) in measure.voices.iter().enumerate() {
            let change = changes.iter().find(|change| {
                (change.staff, change.bar, change.number) == (staff, bar, held.number)
            });
            let shown;
            let flats = match change {
                Some(change) => &change.new,
                None => {
                    let number = held.number.saturating_sub(lowest).saturating_add(1);
                    let tokens = written
                        .get(bar)
                        .and_then(|bar| bar.voices.get(&(staff, number)));
                    shown = flatten(tokens.map_or(&[], Vec::as_slice)).0;
                    &shown
                }
            };
            let line = change.map(|change| change.line);
            let mut onset = Beats::default();
            for (event, held_event) in held.events.iter().enumerate() {
                let flat = flats.get(event);
                let length = held_event.whole_notes(&times[bar]);
                let mut push = |grace, pitches, around, lines| {
                    noted.push(Noted {
                        number: held.number,
                        bar,
                        voice,
                        event,
                        grace,
                        onset,
                        length,
                        line,
                        pitches,
                        around,
                        lines,
                    });
                };
                if let Event::Chord(chord) = held_event {
                    for (index, grace) in chord.graces.iter().enumerate() {
                        let flat = flat.and_then(|flat| flat.graces.get(index));
                        let around = flat
                            .map_or_else(Default::default, |flat| around(&flat.heads, &flat.marks));
                        push(Some(index), pitches(&grace.notes), around, Vec::new());
                    }
                }
                let held_pitches = match held_event {
                    Event::Chord(chord) => pitches(&chord.notes),
                    Event::Rest(_) => Vec::new(),
                };
                let around =
                    flat.map_or_else(Default::default, |flat| around(&flat.heads, &flat.marks));
                let lines = flat.map_or_else(Vec::new, |flat| {
                    let mut lines: Vec<Mark> = flat
                        .marks
                        .iter()
                        .filter(|mark| {
                            matches!(mark, Mark::Start(_) | Mark::End { .. } | Mark::PedalChange)
                        })
                        .cloned()
                        .collect();
                    // Ends before the change of pedal, and starts after it, as
                    // `show` writes them.
                    lines.sort_by_key(|mark| match mark {
                        Mark::End { .. } => 0,
                        Mark::PedalChange => 1,
                        _ => 2,
                    });
                    // A line of one note opens before it closes.
                    let opens: Vec<LineKind> = lines
                        .iter()
                        .filter_map(|mark| match mark {
                            Mark::Start(line) => Some(*line),
                            _ => None,
                        })
                        .collect();
                    lines.sort_by_key(|mark| {
                        matches!(mark, Mark::End { line, .. } if opens.contains(line)).then_some(3)
                    });
                    lines
                });
                push(None, held_pitches, around, lines);
                onset += length;
            }
        }
    }
    noted
}

/// What the marks of a staff join.
struct Paired {
    /// Ties and slurs, by the ids of their ends, with where the ends are.
    curves: Vec<Curve>,
    joined: Vec<build::Joined>,
    changes: Vec<(Spot, (usize, Beats), usize)>,
    errors: Vec<build::Error>,
}

/// A curve between two things of a score.
#[derive(Clone, Copy)]
struct Curve {
    kind: SpannerKind,
    from: Id,
    to: Id,
    /// Where its ends are: bar, voice, onset and grace.
    starts: Place,
    ends: Place,
}

type Place = (usize, u8, Beats, Option<usize>);

fn id_at(score: &Score, spot: Spot) -> Id {
    let event = &score.parts[spot.part].staves[spot.staff].measures[spot.bar].voices[spot.voice]
        .events[spot.event];
    match (event, spot.grace, spot.note) {
        (Event::Chord(chord), Some(grace), Some(note)) => {
            let notes = &chord.graces[grace].notes;
            notes[from_lowest(notes)[note]].id
        }
        (Event::Chord(chord), Some(grace), None) => chord.graces[grace].id,
        (Event::Chord(chord), None, Some(note)) => chord.notes[from_lowest(&chord.notes)[note]].id,
        (event, ..) => event.id(),
    }
}

fn pair(score: &Score, staff: StaffAt, noted: &[Noted]) -> Paired {
    let (part, held) = staff;
    let mut voices: BTreeMap<u8, Vec<Element>> = BTreeMap::new();
    for note in noted {
        voices.entry(note.number).or_default().push(Element {
            bar: note.bar,
            voice: note.voice,
            event: note.event,
            grace: note.grace,
            onset: note.onset,
            length: note.length,
            line: note.line,
            pitches: note.pitches.clone(),
            around: Some(&note.around),
            lines: &note.lines,
        });
    }
    let mut curves = Vec::new();
    let mut errors = Vec::new();
    let mut reached = HashSet::new();
    for (&voice, elements) in &voices {
        let at = At {
            part,
            staff: held,
            voice,
        };
        let error = |code, message, reach, element: &Element| build::Error {
            code,
            message,
            at,
            bar: element.bar,
            onset: element.onset,
            line: element.line,
            reach,
        };
        build::ties(at, elements, &mut curves, &mut reached, &mut errors, &error);
        build::slurs(at, elements, &mut curves, &mut errors, &error);
    }
    let lines = build::lines(part, held, &voices, &mut errors);

    let place = |spot: Spot| {
        let voice =
            &score.parts[spot.part].staves[spot.staff].measures[spot.bar].voices[spot.voice];
        let element = voices[&voice.number]
            .iter()
            .find(|element| {
                (element.bar, element.event, element.grace) == (spot.bar, spot.event, spot.grace)
            })
            .expect("a spot is that of an element");
        (spot.bar, voice.number, element.onset, spot.grace)
    };
    let curve = |kind, from: Spot, to: Spot| Curve {
        kind,
        from: id_at(score, from),
        to: id_at(score, to),
        starts: place(from),
        ends: place(to),
    };
    let mut paired: Vec<Curve> = curves
        .into_iter()
        .map(|held| curve(held.kind, held.from, held.to))
        .collect();
    let mut joined = Vec::new();
    for held in lines.joined {
        match held.line {
            LineKind::Octave(octaves) => paired.push(curve(
                SpannerKind::OctaveLine { octaves },
                held.from,
                held.to,
            )),
            _ => joined.push(held),
        }
    }
    Paired {
        curves: paired,
        joined,
        changes: lines.changes,
        errors,
    }
}

fn kind_name(kind: SpannerKind) -> &'static str {
    match kind {
        SpannerKind::Tie => "tie",
        SpannerKind::Slur => "slur",
        SpannerKind::OctaveLine { .. } => "octave line",
        SpannerKind::Glissando { .. } => "glissando",
        SpannerKind::TrillLine => "trill line",
    }
}

/// The ids of a part's events and grace notes, and of their notes, each with
/// the event that holds it.
fn holders(part: &otofu_model::Part) -> HashMap<Id, (Id, usize, usize, u8)> {
    let mut holders = HashMap::new();
    for (staff, held) in part.staves.iter().enumerate() {
        for (bar, measure) in held.measures.iter().enumerate() {
            for voice in &measure.voices {
                for event in &voice.events {
                    let mut put = |id, holder| {
                        holders.insert(id, (holder, staff, bar, voice.number));
                    };
                    match event {
                        Event::Chord(chord) => {
                            put(chord.id, chord.id);
                            chord.notes.iter().for_each(|note| put(note.id, chord.id));
                            for grace in &chord.graces {
                                put(grace.id, grace.id);
                                grace.notes.iter().for_each(|note| put(note.id, grace.id));
                            }
                        }
                        Event::Rest(rest) => put(rest.id, rest.id),
                    }
                }
            }
        }
    }
    holders
}

impl Editing {
    /// Ties, slurs, octave lines, hairpins and pedals of the staves the changes
    /// are on: what the lines join now and did not before is added, and what
    /// they join no longer is taken out.
    fn joins(&mut self, changes: &[Change]) {
        let staves: BTreeSet<StaffAt> = changes.iter().map(|change| change.staff).collect();
        let parts: BTreeSet<usize> = staves.iter().map(|&(part, _)| part).collect();
        for part in parts {
            let mut old_curves = Vec::new();
            let mut new_curves = Vec::new();
            for &staff in staves.iter().filter(|staff| staff.0 == part) {
                let times = self.metres[part][staff.1].clone();
                let old = noted(&self.before, &self.written.bars, &times, staff, &[]);
                let old = pair(&self.before, staff, &old);
                let new = noted(&self.next, &self.written.bars, &times, staff, changes);
                let new = pair(&self.next, staff, &new);
                self.errors(staff, changes, &old.errors, &new.errors);
                self.directions(staff, changes, &old, &new);
                old_curves.extend(old.curves);
                new_curves.extend(new.curves);
            }
            self.curves(part, &staves, changes, &old_curves, new_curves);
        }
    }

    /// Says what a line leaves open.
    fn errors(
        &mut self,
        staff: StaffAt,
        changes: &[Change],
        old: &[build::Error],
        new: &[build::Error],
    ) {
        for error in new {
            let held = old.iter().any(|held| {
                (held.code, held.at.voice, held.bar, held.onset)
                    == (error.code, error.at.voice, error.bar, error.onset)
            });
            // What is left open on a bar no line wrote is what a line took
            // away, and is lost rather than at fault.
            let change = changes.iter().find(|change| {
                (change.staff, change.bar, change.number) == (staff, error.bar, error.at.voice)
            });
            let (false, Some(change)) = (held, change) else {
                continue;
            };
            let mut finding = Finding::error(error.code, error.message.clone());
            finding.beat = Some(place::beat(error.onset, &self.time(staff, error.bar)));
            self.fail(finding, error.bar, staff, change.voice, change.line);
        }
    }

    fn curves(
        &mut self,
        part: usize,
        staves: &BTreeSet<StaffAt>,
        changes: &[Change],
        old: &[Curve],
        new: Vec<Curve>,
    ) {
        let was = holders(&self.before.parts[part]);
        let is = holders(&self.next.parts[part]);
        let same_kind = |a: SpannerKind, b: SpannerKind| {
            std::mem::discriminant(&a) == std::mem::discriminant(&b)
        };
        let key = |curve: &Curve| (curve.from, curve.to);
        let changed = |staff: usize, bar: usize, number: u8| {
            changes.iter().any(|change| {
                (change.staff, change.bar, change.number) == ((part, staff), bar, number)
            })
        };
        // The new curves that nothing holds yet.
        let mut free: Vec<bool> = new
            .iter()
            .map(|curve| {
                !old.iter()
                    .any(|held| key(held) == key(curve) && held.kind == curve.kind)
            })
            .collect();

        let spanners = self.before.parts[part].spanners.clone();
        let mut kept = Vec::new();
        for mut spanner in spanners {
            let ends = (was.get(&spanner.from), was.get(&spanner.to));
            let (Some(&from), Some(&to)) = ends else {
                kept.push(spanner);
                continue;
            };
            if !staves.contains(&(part, from.1)) && !staves.contains(&(part, to.1)) {
                kept.push(spanner);
                continue;
            }
            let normal = match spanner.kind {
                SpannerKind::Tie => (spanner.from, spanner.to),
                _ => (from.0, to.0),
            };
            let survives = is.contains_key(&spanner.from) && is.contains_key(&spanner.to);
            let shown = old
                .iter()
                .find(|held| same_kind(held.kind, spanner.kind) && key(held) == normal);
            let Some(shown) = shown else {
                // The form cannot write it, so it stays with its notes.
                if survives {
                    kept.push(spanner);
                } else {
                    let name = kind_name(spanner.kind);
                    let article = if name.starts_with('o') { "an" } else { "a" };
                    let what = format!("{article} {name}");
                    self.lose(from.2, Some((part, from.1)), None, &what);
                }
                continue;
            };
            if new
                .iter()
                .any(|held| same_kind(held.kind, spanner.kind) && key(held) == normal)
            {
                kept.push(spanner);
                continue;
            }
            // The same curve with an end that moved, or whose note is new.
            let candidates = |wanted: &dyn Fn(&Curve) -> bool| {
                (0..new.len()).find(|&at| {
                    free[at] && same_kind(new[at].kind, spanner.kind) && wanted(&new[at])
                })
            };
            let found = candidates(&|held| (held.starts, held.ends) == (shown.starts, shown.ends))
                .or_else(|| candidates(&|held| held.from == normal.0 || held.to == normal.1));
            match found {
                Some(at) => {
                    free[at] = false;
                    spanner.kind = new[at].kind;
                    spanner.from = new[at].from;
                    spanner.to = new[at].to;
                    kept.push(spanner);
                }
                // Both ends on lines that were written again: the lines say it
                // is gone.
                None => {
                    if !(changed(from.1, from.2, from.3) && changed(to.1, to.2, to.3)) {
                        let number = place::number(&self.before, from.2).unwrap_or_default();
                        let what = format!("the {} from bar {number}", kind_name(spanner.kind));
                        self.lose(to.2, Some((part, to.1)), None, &what);
                    }
                }
            }
        }
        for (curve, free) in new.iter().zip(free) {
            if free {
                let mut spanner = Spanner::new(curve.kind, curve.from, curve.to);
                spanner.id = self.mint();
                kept.push(spanner);
            }
        }
        self.next.parts[part].spanners = kept;
    }

    /// The directions of hairpins and pedals.
    fn directions(&mut self, staff: StaffAt, changes: &[Change], old: &Paired, new: &Paired) {
        let (part, held) = staff;
        let same = |a: &build::Joined, b: &build::Joined| {
            (a.line, a.starts, a.ends) == (b.line, b.starts, b.ends)
        };
        // Whether the note at `spot` is one of a voice with new rhythm.
        let reset = |score: &Score, spot: Spot| {
            let measure = &score.parts[part].staves[held].measures[spot.bar];
            let number = measure.voices[spot.voice].number;
            changes.iter().any(|change| {
                (change.staff, change.bar, change.number) == (staff, spot.bar, number)
                    && change.rhythm
            })
        };
        let written = |bar: usize| {
            changes
                .iter()
                .any(|change| change.staff == staff && change.bar == bar)
        };
        let start_of = |line: LineKind| {
            move |kind: &DirectionKind| match kind {
                DirectionKind::HairpinStart { shape, .. } => {
                    line == match shape {
                        otofu_model::Hairpin::Crescendo => LineKind::Cresc,
                        otofu_model::Hairpin::Diminuendo => LineKind::Dim,
                    }
                }
                DirectionKind::PedalDown { .. } => line == LineKind::Pedal,
                _ => false,
            }
        };

        // Those to hang, with where. Each end is seen to on its own, so that
        // the one that stays is not touched.
        let mut hung: Vec<(Spot, Beats, Direction)> = Vec::new();
        let mut partners = vec![false; new.joined.len()];
        for joined in &old.joined {
            let kept = new.joined.iter().find(|held| same(held, joined));
            // Otherwise the same line with one of its ends elsewhere.
            let partner = kept.is_none().then(|| {
                (0..new.joined.len()).find(|&at| {
                    let held = &new.joined[at];
                    !partners[at]
                        && held.line == joined.line
                        && (held.starts == joined.starts || held.ends == joined.ends)
                        && !old.joined.iter().any(|was| same(was, held))
                })
            });
            let partner = partner.flatten();
            if let Some(at) = partner {
                partners[at] = true;
            }
            let now = kept.or_else(|| partner.map(|at| &new.joined[at]));
            let (from, to) = (joined.starts, joined.ends);
            let start_stays = now.is_some_and(|now| now.starts == from);
            let stop_stays = now.is_some_and(|now| now.ends == to);
            // An end that stays is hung again where its note is new.
            let start_moves = !start_stays || now.is_some_and(|now| reset(&self.next, now.from));
            let stop_moves = !stop_stays || now.is_some_and(|now| reset(&self.next, now.to));
            if !start_moves && !stop_moves {
                continue;
            }

            let time = self.time(staff, from.0);
            let measure = &mut self.next.parts[part].staves[held].measures[from.0];
            let number = find_direction(measure, &time, from.1, start_of(joined.line)).and_then(
                |(voice, event, index)| match measure.voices[voice].events[event].directions()
                    [index]
                    .kind
                {
                    DirectionKind::HairpinStart { number, .. } => Some(number),
                    _ => None,
                },
            );
            let start = start_moves
                .then(|| take_direction(measure, &time, from.1, start_of(joined.line)))
                .flatten();
            let time = self.time(staff, to.0);
            let measure = &mut self.next.parts[part].staves[held].measures[to.0];
            let stop = stop_moves
                .then(|| {
                    take_direction(measure, &time, to.1, |kind| match kind {
                        DirectionKind::HairpinStop { number: held } => Some(*held) == number,
                        DirectionKind::PedalUp => joined.line == LineKind::Pedal,
                        _ => false,
                    })
                })
                .flatten();

            let Some(now) = now else {
                if !(written(from.0) && written(to.0)) {
                    let number = place::number(&self.before, from.0).unwrap_or_default();
                    let name = match joined.line {
                        LineKind::Cresc => "crescendo",
                        LineKind::Dim => "diminuendo",
                        _ => "pedal",
                    };
                    self.lose(
                        to.0,
                        Some(staff),
                        None,
                        &format!("the {name} from bar {number}"),
                    );
                }
                continue;
            };
            let (mut new_start, mut new_stop) = build::line_ends(now);
            if let (
                Some(number),
                DirectionKind::HairpinStart { number: first, .. },
                DirectionKind::HairpinStop { number: last },
            ) = (number, &mut new_start.kind, &mut new_stop.kind)
            {
                (*first, *last) = (number, number);
            }
            if start_moves {
                let direction = start.filter(|_| start_stays).unwrap_or(new_start);
                hung.push((now.from, Beats::default(), direction));
            }
            if stop_moves {
                let direction = stop.filter(|_| stop_stays).unwrap_or(new_stop);
                hung.push((now.to, now.offset, direction));
            }
        }
        for (at, joined) in new.joined.iter().enumerate() {
            if partners[at] || old.joined.iter().any(|held| same(held, joined)) {
                continue;
            }
            let (mut start, mut stop) = build::line_ends(joined);
            let used: HashSet<u8> = self.next.parts[part].staves[held].measures
                [joined.starts.0..=joined.ends.0]
                .iter()
                .flat_map(|measure| &measure.voices)
                .flat_map(|voice| &voice.events)
                .flat_map(Event::directions)
                .filter_map(|direction| match direction.kind {
                    DirectionKind::HairpinStart { number, .. } => Some(number),
                    _ => None,
                })
                .collect();
            let free = (1..=u8::MAX).find(|number| !used.contains(number));
            for direction in [&mut start, &mut stop] {
                match &mut direction.kind {
                    DirectionKind::HairpinStart { number, .. }
                    | DirectionKind::HairpinStop { number } => *number = free.unwrap_or(1),
                    _ => {}
                }
            }
            hung.push((joined.from, Beats::default(), start));
            hung.push((joined.to, joined.offset, stop));
        }
        for &(spot, at, _) in &old.changes {
            let kept = new.changes.iter().any(|held| held.1 == at);
            if !kept {
                let time = self.time(staff, at.0);
                let measure = &mut self.next.parts[spot.part].staves[spot.staff].measures[at.0];
                take_direction(measure, &time, at.1, |kind| {
                    *kind == DirectionKind::PedalChange
                });
            }
        }
        for &(spot, at, _) in &new.changes {
            if !old.changes.iter().any(|held| held.1 == at) {
                let change = build::direction(DirectionKind::PedalChange);
                hung.push((spot, Beats::default(), change));
            }
        }
        for (spot, offset, direction) in hung {
            let measure = &mut self.next.parts[spot.part].staves[spot.staff].measures[spot.bar];
            measure.voices[spot.voice].events[spot.event]
                .directions_mut()
                .push(Direction {
                    offset,
                    ..direction
                });
        }
    }
}

/// A note of one voice of a staff, in the order they are sung.
#[derive(Clone, Copy)]
struct Sung {
    bar: usize,
    voice: usize,
    event: usize,
}

/// The chords and rests of the voice `number` of a staff, rests as `None`.
fn sung(score: &Score, (part, staff): StaffAt, number: u8) -> Vec<(usize, Option<Sung>)> {
    let mut sung = Vec::new();
    for (bar, measure) in score.parts[part].staves[staff].measures.iter().enumerate() {
        for (voice, held) in measure.voices.iter().enumerate() {
            if held.number != number {
                continue;
            }
            for (event, held) in held.events.iter().enumerate() {
                let at = matches!(held, Event::Chord(_)).then_some(Sung { bar, voice, event });
                sung.push((bar, at));
            }
        }
    }
    sung
}

fn lyrics_at(score: &mut Score, (part, staff): StaffAt, at: Sung) -> &mut Vec<Lyric> {
    match &mut score.parts[part].staves[staff].measures[at.bar].voices[at.voice].events[at.event] {
        Event::Chord(chord) => &mut chord.lyrics,
        Event::Rest(_) => unreachable!("only chords are sung"),
    }
}

/// The notes a tie of the text leads to.
fn tied_into(score: &Score, part: usize) -> HashSet<Id> {
    let pitches: HashMap<Id, Option<Pitch>> = score.parts[part]
        .staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .flat_map(|chord| {
            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
            graces.chain(&chord.notes)
        })
        .map(|note| (note.id, note.pitch()))
        .collect();
    score.parts[part]
        .spanners
        .iter()
        .filter(|spanner| {
            spanner.kind == SpannerKind::Tie
                && pitches.get(&spanner.from) == pitches.get(&spanner.to)
        })
        .map(|spanner| spanner.to)
        .collect()
}

/// Whether each chord of the voice in the bar is struck, in order.
fn struck(score: &Score, staff: StaffAt, bar: usize, number: u8) -> Vec<(Beats, bool)> {
    let reached = tied_into(score, staff.0);
    let time = metres(&score.parts[staff.0].staves[staff.1])[bar].clone();
    let measure = &score.parts[staff.0].staves[staff.1].measures[bar];
    let events = events_of(measure, number);
    events
        .iter()
        .zip(onsets(events, &time))
        .filter_map(|(event, onset)| match event {
            Event::Chord(chord) => Some((
                onset,
                !chord.notes.iter().all(|note| reached.contains(&note.id)),
            )),
            Event::Rest(_) => None,
        })
        .collect()
}

fn goes_on(syllabic: Syllabic) -> bool {
    matches!(syllabic, Syllabic::Begin | Syllabic::Middle)
}

fn syllabic(before: bool, after: bool) -> Syllabic {
    match (before, after) {
        (false, false) => Syllabic::Single,
        (false, true) => Syllabic::Begin,
        (true, true) => Syllabic::Middle,
        (true, false) => Syllabic::End,
    }
}

impl Editing {
    /// Gives the syllables of events that are gone to what now stands at their
    /// onsets, unless the script gives the verse again.
    fn carry_lyrics(&mut self, blocks: &[Block]) {
        for orphaned in std::mem::take(&mut self.orphaned) {
            let Orphaned {
                bar,
                staff,
                number,
                onset,
                lyrics,
            } = orphaned;
            let given: HashSet<u8> = blocks
                .iter()
                .filter(|block| block.bar == bar)
                .flat_map(|block| &block.lyrics)
                .filter(|(at, ..)| {
                    (at.part, at.staff) == staff
                        && source_voice(&self.before, staff, at.voice) == number
                })
                .map(|&(_, verse, ..)| verse)
                .collect();
            let time = self.time(staff, bar);
            let measure = &mut self.next.parts[staff.0].staves[staff.1].measures[bar];
            let chord = measure
                .voices
                .iter_mut()
                .find(|voice| voice.number == number)
                .and_then(|voice| {
                    let at = onsets(&voice.events, &time)
                        .iter()
                        .position(|&held| held == onset)?;
                    match &mut voice.events[at] {
                        Event::Chord(chord) => Some(chord),
                        Event::Rest(_) => None,
                    }
                });
            match chord {
                Some(chord) => chord.lyrics = lyrics,
                None => {
                    for lyric in lyrics.iter().filter(|lyric| !given.contains(&lyric.number)) {
                        let what = format!("the syllable \"{}\"", lyric.text);
                        let voice = place::voice_number(
                            &self.before.parts[staff.0].staves[staff.1],
                            number,
                        );
                        self.lose(bar, Some(staff), Some(voice), &what);
                    }
                }
            }
        }
    }

    /// The word lines of the script.
    fn lyrics(&mut self, blocks: &[Block]) {
        let mut lines: Vec<(usize, At, u8, &[Syllable], usize)> = blocks
            .iter()
            .flat_map(|block| {
                block
                    .lyrics
                    .iter()
                    .map(|&(at, verse, syllables, line)| (block.bar, at, verse, syllables, line))
            })
            .collect();
        lines.sort_by_key(|line| line.0);
        for (bar, at, verse, syllables, line) in lines {
            let staff = (at.part, at.staff);
            if !self.reaches(staff, bar) {
                let finding = Finding::error("bar-unknown", "this staff has no such bar");
                self.fail(finding, bar, staff, at.voice, line);
                continue;
            }
            let number = source_voice(&self.before, staff, at.voice);
            let shown = self.written.bars[bar].lyrics.get(&(staff, at.voice, verse));
            let now = struck(&self.next, staff, bar, number);
            let notes = now.iter().filter(|held| held.1).count();
            let fits = syllables.is_empty() || syllables.len() == notes;
            let same = match shown {
                Some(shown) => shown == syllables,
                None => fits && syllables.iter().all(|held| *held == Syllable::Nothing),
            };
            if same && now == struck(&self.before, staff, bar, number) {
                continue;
            }
            if !fits {
                let count = |count: usize, one: &str| match count {
                    1 => format!("1 {one}"),
                    _ => format!("{count} {one}s"),
                };
                let message = format!(
                    "{} for {}: _ holds the syllable before, * is none; rests and notes a tie \
                     leads to take none",
                    count(syllables.len(), "syllable"),
                    count(notes, "note")
                );
                let finding = Finding::error("lyrics-count", message);
                self.fail(finding, bar, staff, at.voice, line);
                continue;
            }
            let next_held = self
                .written
                .bars
                .get(bar + 1)
                .and_then(|next| next.lyrics.get(&(staff, at.voice, verse)))
                .is_some_and(|next| next.first() == Some(&Syllable::Held));
            let shown = shown.cloned().unwrap_or_default();
            if !self.set_verse(staff, bar, number, verse, &shown, syllables, next_held) {
                let finding = Finding::error(
                    "lyrics-held",
                    "_ holds the syllable before, and there is none; * is no syllable",
                );
                self.fail(finding, bar, staff, at.voice, line);
            }
        }
    }

    /// Puts a verse's syllables of one bar on its struck notes, `shown` being
    /// those it had, and sets right the syllables on either side. A syllable
    /// that reads as before stays as it is, since a source says more of one
    /// than the words do. False where `_` has nothing to hold.
    #[allow(clippy::too_many_arguments)]
    fn set_verse(
        &mut self,
        staff: StaffAt,
        bar: usize,
        number: u8,
        verse: u8,
        shown: &[Syllable],
        syllables: &[Syllable],
        next_held: bool,
    ) -> bool {
        let line = sung(&self.next, staff, number);
        let now = struck(&self.next, staff, bar, number);
        let mut found = true;
        // Whether `_` came after the syllable on the note at each onset.
        let followed = |syllables: &[Syllable], at: usize| match syllables.get(at + 1) {
            Some(next) => *next == Syllable::Held,
            None => next_held,
        };
        let was_followed: HashMap<Beats, bool> = struck(&self.before, staff, bar, number)
            .into_iter()
            .filter(|held| held.1)
            .enumerate()
            .map(|(at, (onset, _))| (onset, followed(shown, at)))
            .collect();

        let of_verse = |score: &mut Score, at: Sung| {
            lyrics_at(score, staff, at)
                .iter()
                .find(|lyric| lyric.number == verse)
                .cloned()
        };
        let extend = |score: &mut Score, at: Sung, extend: bool| {
            if let Some(lyric) = lyrics_at(score, staff, at)
                .iter_mut()
                .find(|lyric| lyric.number == verse)
            {
                lyric.extend = extend;
            }
        };

        // The last syllable before the bar, and the one `_` would hold, which
        // a rest ends.
        let mut before: Option<Sung> = None;
        let mut held: Option<Sung> = None;
        for &(_, at) in line.iter().filter(|&&(of, _)| of < bar) {
            let Some(at) = at else {
                held = None;
                continue;
            };
            if of_verse(&mut self.next, at).is_some() {
                (before, held) = (Some(at), Some(at));
            }
        }
        let carried = before
            .and_then(|at| of_verse(&mut self.next, at))
            .is_some_and(|lyric| goes_on(lyric.syllabic));
        let mut hyphen = carried;
        // The hyphen the bar ended with before.
        let mut was_hyphen = carried;
        if shown.first() == Some(&Syllable::Held)
            && syllables.first() != Some(&Syllable::Held)
            && let Some(at) = held
        {
            extend(&mut self.next, at, false);
        }

        let mut chords = now.iter();
        let mut index = 0;
        for &(_, at) in line.iter().filter(|&&(of, _)| of == bar) {
            let Some(at) = at else {
                held = None;
                continue;
            };
            let Some(&(onset, struck)) = chords.next() else {
                break;
            };
            let old = of_verse(&mut self.next, at);
            let starts_with = was_hyphen;
            if let Some(old) = &old {
                was_hyphen = goes_on(old.syllabic);
            }
            // A tied note keeps what it had unless the verse goes.
            if !struck && !syllables.is_empty() {
                hyphen = old.map_or(hyphen, |old| goes_on(old.syllabic));
                continue;
            }
            let syllable = syllables.get(index);
            let holds_on = followed(syllables, index);
            index += 1;
            let lyrics = lyrics_at(&mut self.next, staff, at);
            let place = lyrics.iter().position(|lyric| lyric.number == verse);
            match syllable {
                Some(Syllable::Text { text, hyphen: on }) => {
                    let same = old
                        .as_ref()
                        .is_some_and(|old| old.text == *text && goes_on(old.syllabic) == *on);
                    let lyric = Lyric {
                        number: verse,
                        text: text.clone(),
                        syllabic: match &old {
                            Some(old) if same && starts_with == hyphen => old.syllabic,
                            _ => syllabic(hyphen, *on),
                        },
                        extend: old.as_ref().is_some_and(|old| {
                            same && was_followed.get(&onset) == Some(&holds_on) && old.extend
                        }),
                        align: old.map_or_else(LyricAlign::default, |old| old.align),
                    };
                    match place {
                        Some(place) => lyrics[place] = lyric,
                        None => {
                            let at = lyrics
                                .iter()
                                .position(|held| held.number > verse)
                                .unwrap_or(lyrics.len());
                            lyrics.insert(at, lyric);
                        }
                    }
                    hyphen = *on;
                    held = Some(at);
                }
                other => {
                    lyrics.retain(|lyric| lyric.number != verse);
                    if other == Some(&Syllable::Held) {
                        match held {
                            Some(at) => extend(&mut self.next, at, true),
                            None => found = false,
                        }
                    } else {
                        held = None;
                    }
                }
            }
        }
        if next_held && let Some(at) = held {
            extend(&mut self.next, at, true);
        }

        let after = line
            .iter()
            .filter(|&&(of, _)| of > bar)
            .filter_map(|&(_, at)| at)
            .find(|&at| of_verse(&mut self.next, at).is_some());
        if hyphen != was_hyphen
            && let Some(at) = after
            && let Some(lyric) = lyrics_at(&mut self.next, staff, at)
                .iter_mut()
                .find(|lyric| lyric.number == verse)
        {
            lyric.syllabic = syllabic(hyphen, goes_on(lyric.syllabic));
        }
        found
    }

    /// The chord name lines of the script.
    fn chords(&mut self, blocks: &[Block]) {
        for block in blocks {
            for &(at, chords, line) in &block.chords {
                let staff = (at.part, at.staff);
                let bar = block.bar;
                if !self.reaches(staff, bar) {
                    let finding = Finding::error("bar-unknown", "this staff has no such bar");
                    self.fail(finding, bar, staff, 1, line);
                    continue;
                }
                let shown = self.written.bars[bar]
                    .chords
                    .get(&staff)
                    .cloned()
                    .unwrap_or_default();
                // A name is the same written as `show` writes it, which parsing
                // it again need not give back, or spelled another way.
                let spelled = |name: &str| {
                    Harmony::parse(name).map_or_else(|| name.to_string(), |harmony| harmony.typed())
                };
                let mut gone = shown;
                let mut wanted = chords.to_vec();
                for exact in [true, false] {
                    wanted.retain(|chord| {
                        let found = gone.iter().position(|held| {
                            held.beat == chord.beat
                                && match exact {
                                    true => held.name == chord.name,
                                    false => spelled(&held.name) == spelled(&chord.name),
                                }
                        });
                        found.map(|at| gone.remove(at)).is_none()
                    });
                }
                let time = self.time(staff, bar);
                let beat_type = i64::from(time.beat_type().max(1));
                let length = self.length(bar, &time);
                for chord in gone {
                    let measure = &mut self.next.parts[at.part].staves[at.staff].measures[bar];
                    let moment = (chord.beat - 1) / beat_type;
                    take_direction(measure, &time, moment, |kind| {
                        matches!(kind, DirectionKind::Harmony(harmony)
                            if harmony.typed() == chord.name)
                    });
                }
                for chord in wanted {
                    let moment = (chord.beat - 1) / beat_type;
                    let harmony = Harmony::parse(&chord.name);
                    let finding = match &harmony {
                        None => Some(Finding::error(
                            "chord-name",
                            format!(
                                "\"{}\" is no chord name; write them as C, Am7, F#m7(b5), G7/B \
                                 or N.C.",
                                chord.name
                            ),
                        )),
                        Some(_) if moment >= length => Some(Finding::error(
                            "beat-range",
                            format!(
                                "{}@{} is past the bar",
                                chord.name,
                                place::beat_number(chord.beat)
                            ),
                        )),
                        Some(_) => None,
                    };
                    if let Some(finding) = finding {
                        self.fail(finding, bar, staff, 1, line);
                        continue;
                    }
                    if let Some(harmony) = harmony {
                        let measure = &mut self.next.parts[at.part].staves[at.staff].measures[bar];
                        let mark = build::direction(DirectionKind::Harmony(harmony));
                        hang(measure, &time, None, moment, mark, usize::MAX);
                    }
                }
            }
        }
    }

    /// How long the bar at `bar` is: its metre, or less where every voice
    /// stops short.
    fn length(&self, bar: usize, time: &TimeSignature) -> Beats {
        let voices = || {
            self.next
                .parts
                .iter()
                .flat_map(|part| &part.staves)
                .filter_map(|staff| staff.measures.get(bar))
                .flat_map(|measure| &measure.voices)
        };
        let longest = voices()
            .filter(|voice| {
                !voice
                    .events
                    .iter()
                    .all(|event| event.duration() == Duration::Measure)
            })
            .map(|voice| voice.length(time))
            .max();
        match longest {
            Some(longest) if !time.is_printed() => longest,
            Some(longest) => longest.min(time.measure_length()),
            None => time.measure_length(),
        }
    }

    /// Refuses a line that changes the rhythm of its voice and does not fill
    /// the bar.
    fn measure(&mut self, block: &Block, changes: &[&Change], new: bool) {
        let bar = block.bar;
        let measured: Vec<&&Change> = changes
            .iter()
            .filter(|change| (change.rhythm || new) && !change.removed)
            .collect();
        let Some(first) = measured.first() else {
            return;
        };
        let time = self.time(first.staff, bar);
        if !time.is_printed() {
            return;
        }
        let metre = time.measure_length();
        // By staff, the longest of the voices that say how long the bar is.
        let longest = |score: &Score, time: &TimeSignature| {
            let mut longest: BTreeMap<StaffAt, Beats> = BTreeMap::new();
            for (part, held) in score.parts.iter().enumerate() {
                for (staff, held) in held.staves.iter().enumerate() {
                    let voices = held.measures.get(bar).map(|measure| &measure.voices);
                    for voice in voices.into_iter().flatten() {
                        if voice
                            .events
                            .iter()
                            .all(|event| event.duration() == Duration::Measure)
                        {
                            continue;
                        }
                        let length = voice.length(time);
                        let held = longest.entry((part, staff)).or_insert(length);
                        *held = (*held).max(length);
                    }
                }
            }
            longest
        };
        let now = longest(&self.next, &time);
        let was = longest(&self.before, &time);
        let was = was.values().copied().max().unwrap_or(metre);
        let expected = match now.values().copied().max() {
            Some(longest) if block.short => longest.min(metre),
            _ => metre,
        };
        for change in &measured {
            let length = change.laid.length;
            if length == expected {
                continue;
            }
            let own = now.get(&change.staff).is_none_or(|&held| length >= held);
            let finding =
                build::length_finding(length, expected, &time, block.short, own, bar == 0);
            if let Some(finding) = finding {
                self.fail(finding, bar, change.staff, change.voice, change.line);
            }
        }
        // A short bar that grows or shrinks takes every staff with it.
        if (block.short || was < metre) && expected != was && !new {
            for (&staff, &length) in &now {
                let given = changes.iter().any(|change| change.staff == staff);
                if given || length == expected {
                    continue;
                }
                let finding =
                    build::length_finding(length, expected, &time, block.short, true, bar == 0);
                if let Some(mut finding) = finding {
                    finding
                        .message
                        .push_str("; send the line of this staff too");
                    self.fail(finding, bar, staff, 1, measured[0].line);
                }
            }
        }
    }

    /// The staves a new short bar leaves resting rest as long as it is.
    fn pickup_rests(&mut self, block: &Block) {
        let bar = block.bar;
        for part in 0..self.next.parts.len() {
            for staff in 0..self.next.parts[part].staves.len() {
                if !self.reaches((part, staff), bar) {
                    continue;
                }
                let time = self.time((part, staff), bar);
                let length = self.length(bar, &time);
                let measure = &self.next.parts[part].staves[staff].measures[bar];
                let resting = measure.voices.len() == 1
                    && matches!(&measure.voices[0].events[..], [Event::Rest(rest)]
                        if rest.duration == Duration::Measure);
                if !time.is_printed() || length >= time.measure_length() || !resting {
                    continue;
                }
                let rests: Vec<Event> = time
                    .rests(Beats::default(), length)
                    .into_iter()
                    .map(|duration| {
                        let mut rest = Rest::new(duration);
                        rest.id = self.mint();
                        Event::Rest(rest)
                    })
                    .collect();
                self.next.parts[part].staves[staff].measures[bar].voices[0].events = rests;
            }
        }
    }

    /// Refuses a new note on a staff of drums, which the form cannot write yet.
    fn drums(&mut self, changes: &[Change]) {
        for change in changes {
            let (part, staff) = change.staff;
            let measures = &self.before.parts[part].staves[staff].measures;
            let drums = measures
                .iter()
                .flat_map(|measure| &measure.voices)
                .flat_map(|voice| &voice.events)
                .any(|event| {
                    matches!(event, Event::Chord(chord) if chord
                        .notes
                        .iter()
                        .any(|note| matches!(note.placement, NotePlacement::Unpitched { .. })))
                });
            let pitched = |flats: &[Flat]| flats.iter().any(|flat| flat.sort == Sort::Notes);
            if drums && pitched(&change.new) && !pitched(&change.old) {
                let finding = Finding::error("unwritable", "drum notes cannot be written yet");
                self.fail(finding, change.bar, change.staff, change.voice, change.line);
            }
        }
    }
}

fn open(document: &Document, score: Score, font: SmuflFont) -> Session {
    let mut document = document.clone();
    document.score = score;
    // Every bar has to be drawn to be found.
    document.options.rests.consolidate = false;
    document.options.system.hide_empty = HideEmptyStaves::Never;
    Session::open(document, font, Box::new(NominalText))
}

fn refused(what: impl std::fmt::Display) -> Vec<Finding> {
    vec![Finding::error("refused", what.to_string())]
}

/// Adds `count` empty bars after the last.
fn add_bars(session: &mut Session, mut count: usize) -> Result<(), Vec<Finding>> {
    while count > 0 {
        let score = session.score();
        let part = score
            .parts
            .iter()
            .position(|part| !part.staves.is_empty())
            .ok_or_else(|| refused("the score has no staff"))?;
        let last = score.parts[part].staves[0]
            .measures
            .len()
            .checked_sub(1)
            .ok_or_else(|| refused("the score has no bar"))?;
        // A range adds as many bars as it holds.
        let taken = count.min(last + 1);
        let at = |measure| BarAt {
            part,
            staff: 0,
            measure,
        };
        let range = BarRange {
            from: at(last + 1 - taken),
            to: at(last),
            stack: false,
        };
        let added = session.insert_bars(&range, true).map_err(|refusal| {
            refused(match refusal {
                otofu_session::BarRefusal::Uneven => {
                    "no bar can be added: the staves do not all have as many bars".to_string()
                }
                refusal => format!("no bar can be added: {refusal:?}"),
            })
        })?;
        session.apply(added.commands).map_err(refused)?;
        count -= taken;
    }
    Ok(())
}

/// Every voice of `next` that differs from that of `before`.
fn rewritten(before: &Score, next: &Score) -> Vec<Rewritten> {
    let ids = |voice: &Voice| -> Vec<Id> { voice.events.iter().flat_map(Event::ids).collect() };
    let mut voices = Vec::new();
    for (part, (was, is)) in before.parts.iter().zip(&next.parts).enumerate() {
        for (staff, (was, is)) in was.staves.iter().zip(&is.staves).enumerate() {
            for (measure, (was, is)) in was.measures.iter().zip(&is.measures).enumerate() {
                let numbers: BTreeSet<u8> = was
                    .voices
                    .iter()
                    .chain(&is.voices)
                    .map(|voice| voice.number)
                    .collect();
                for number in numbers {
                    let find = |measure: &Measure| {
                        measure
                            .voices
                            .iter()
                            .find(|voice| voice.number == number)
                            .cloned()
                    };
                    let (old, new) = (find(was), find(is));
                    let same = old == new && old.as_ref().map(ids) == new.as_ref().map(ids);
                    if !same {
                        voices.push(Rewritten {
                            part,
                            staff,
                            measure,
                            number,
                            events: new.map_or_else(Vec::new, |voice| voice.events),
                        });
                    }
                }
            }
        }
    }
    voices
}

/// The runs of bars that differ between two scores.
fn changed_bars(before: &Score, after: &Score) -> Vec<Range<usize>> {
    let mut changed = BTreeSet::new();
    let ids = |measure: &Measure| -> Vec<Id> {
        measure
            .voices
            .iter()
            .flat_map(|voice| &voice.events)
            .flat_map(Event::ids)
            .collect()
    };
    for (was, is) in before.parts.iter().zip(&after.parts) {
        for (was, is) in was.staves.iter().zip(&is.staves) {
            for (at, is) in is.measures.iter().enumerate() {
                let same = was
                    .measures
                    .get(at)
                    .is_some_and(|was| was == is && ids(was) == ids(is));
                if !same {
                    changed.insert(at);
                }
            }
        }
        // A curve changes the bars at its ends.
        let differ = was
            .spanners
            .iter()
            .filter(|spanner| !is.spanners.contains(spanner))
            .chain(
                is.spanners
                    .iter()
                    .filter(|spanner| !was.spanners.contains(spanner)),
            );
        let ends: HashSet<Id> = differ
            .flat_map(|spanner| [spanner.from, spanner.to])
            .collect();
        for staff in &is.staves {
            for (at, measure) in staff.measures.iter().enumerate() {
                let notes = measure
                    .voices
                    .iter()
                    .flat_map(|voice| &voice.events)
                    .flat_map(Event::ids);
                if notes.into_iter().any(|id| ends.contains(&id)) {
                    changed.insert(at);
                }
            }
        }
    }
    let mut runs: Vec<Range<usize>> = Vec::new();
    for at in changed {
        match runs.last_mut() {
            Some(run) if run.end == at => run.end += 1,
            _ => runs.push(at..at + 1),
        }
    }
    runs
}

fn carry_out(
    mut document: Document,
    script: &Script,
    broken: &HashSet<usize>,
    font: SmuflFont,
) -> Result<Outcome, Vec<Finding>> {
    let mut score = document.score.clone();
    score.assign_ids();
    let mut written = read_shown(&score);
    let mut findings = Vec::new();
    let (blocks, added) = blocks(&score, &written, script, broken, &mut findings);
    let original = score.clone();
    let mut font = Some(font);
    let mut session = None;
    if added > 0 {
        let font = font.take().expect("the font is taken once");
        let mut opened = open(&document, score, font);
        add_bars(&mut opened, added)?;
        score = opened.score().clone();
        written = read_shown(&score);
        session = Some(opened);
    }
    items(&score, &written, &blocks, &mut findings);

    let metres = score
        .parts
        .iter()
        .map(|part| part.staves.iter().map(metres).collect())
        .collect();
    let sung: HashSet<StaffAt> = score
        .parts
        .iter()
        .enumerate()
        .flat_map(|(part, held)| {
            held.staves
                .iter()
                .enumerate()
                .filter(|(_, staff)| {
                    staff
                        .measures
                        .iter()
                        .flat_map(|measure| &measure.voices)
                        .flat_map(|voice| &voice.events)
                        .any(|event| {
                            matches!(event, Event::Chord(chord) if !chord.lyrics.is_empty())
                        })
                })
                .map(move |(staff, _)| (part, staff))
        })
        .chain(
            blocks
                .iter()
                .flat_map(|block| &block.lyrics)
                .map(|(at, ..)| (at.part, at.staff)),
        )
        .collect();
    let mut editing = Editing {
        next: score.clone(),
        ids: Box::new(score.unminted()),
        before: score,
        written,
        findings,
        lost: Vec::new(),
        orphaned: Vec::new(),
        metres,
    };

    let mut changes = Vec::new();
    for block in &blocks {
        changes.extend(editing.changes(block, &sung));
    }
    editing.drums(&changes);
    let touched: BTreeSet<(usize, StaffAt)> = changes
        .iter()
        .map(|change| (change.bar, change.staff))
        .collect();
    for (bar, staff) in touched {
        let here: Vec<&Change> = changes
            .iter()
            .filter(|change| (change.bar, change.staff) == (bar, staff))
            .collect();
        editing.merge(staff, bar, &here, sung.contains(&staff));
    }
    editing.joins(&changes);
    editing.carry_lyrics(&blocks);
    editing.lyrics(&blocks);
    editing.chords(&blocks);
    let count = original.measure_count();
    for block in &blocks {
        let here: Vec<&Change> = changes
            .iter()
            .filter(|change| change.bar == block.bar)
            .collect();
        let new = block.bar >= count;
        editing.measure(block, &here, new);
        if new && block.short {
            editing.pickup_rests(block);
        }
    }

    let Editing {
        before,
        next,
        written,
        mut findings,
        mut lost,
        ..
    } = editing;
    if !findings.is_empty() {
        findings.sort_by_key(|finding| finding.line);
        return Err(findings);
    }

    let voices = rewritten(&before, &next);
    let spanners: Vec<Vec<Spanner>> = next
        .parts
        .iter()
        .map(|part| part.spanners.clone())
        .collect();
    let curved = before
        .parts
        .iter()
        .map(|part| &part.spanners)
        .ne(spanners.iter());
    let attributes: Vec<Command> = before
        .parts
        .iter()
        .zip(&next.parts)
        .flat_map(|(was, is)| was.staves.iter().zip(&is.staves))
        .flat_map(|(was, is)| was.measures.iter().zip(&is.measures))
        .filter(|(was, is)| was.attributes != is.attributes)
        .map(|(_, is)| Command::SetAttributes {
            measure: is.id,
            attributes: is.attributes.clone(),
        })
        .collect();
    if added == 0 && voices.is_empty() && !curved && attributes.is_empty() {
        return Ok(Outcome {
            document,
            changed: Vec::new(),
            notes: lost,
        });
    }

    let mut session = match session {
        Some(session) => session,
        None => open(
            &document,
            before.clone(),
            font.take().expect("not yet taken"),
        ),
    };
    // `rewrite` replaces a run of bars in every staff at once.
    let short = voices
        .iter()
        .max_by_key(|voice| voice.measure)
        .filter(|voice| {
            let staves = before.parts.iter().flat_map(|part| &part.staves);
            staves
                .into_iter()
                .any(|staff| staff.measures.len() <= voice.measure)
        });
    if let Some(voice) = short {
        let message = "this bar cannot be written: not every staff has as many bars";
        return Err(vec![
            Finding::error("refused", message).at_bar(&before, voice.measure),
        ]);
    }
    let mut commands = session.rewrite(&voices, spanners);
    commands.extend(attributes);
    if !commands.is_empty() {
        session.apply(commands).map_err(refused)?;
    }
    document.score = session.score().clone();

    let changed = changed_bars(&original, &document.score);
    if !changed.is_empty() {
        // What `show` named in a bar and names no longer went with the edit.
        let after = read_shown(&document.score);
        let ids = place::part_ids(&document.score);
        for (bar, (was, is)) in written.bars.iter().zip(&after.bars).enumerate() {
            for held in &was.also {
                // The others are about where a mark or a curve stands, which
                // is seen to where the curve or the mark is moved or dropped,
                // and one no longer named may only have become writable.
                if is.also.contains(held) || !OF_EVENTS.contains(&held.1.as_str()) {
                    continue;
                }
                let mut finding =
                    Finding::hint("lost", held.1.clone()).at_bar(&document.score, bar);
                place_named(&mut finding, &document.score, &ids, &held.0);
                add_lost(&mut lost, finding);
            }
        }
    }
    lost.sort_by_key(|finding| finding.position);
    let mut notes = lost;
    notes.extend(check(&document.score).into_iter().filter(|finding| {
        finding
            .position
            .is_some_and(|at| changed.iter().any(|run| run.contains(&(at - 1))))
    }));
    Ok(Outcome {
        document,
        changed,
        notes,
    })
}

fn add_lost(lost: &mut Vec<Finding>, finding: Finding) {
    let said = |held: &Finding| {
        (
            held.position,
            held.part.clone(),
            held.staff,
            held.message.clone(),
        )
    };
    if !lost.iter().any(|held| said(held) == said(&finding)) {
        lost.push(finding);
    }
}

/// Puts on `finding` the staff and voice a comment of `show` names.
fn place_named(finding: &mut Finding, score: &Score, ids: &[String], named: &str) {
    for (part, id) in ids.iter().enumerate() {
        let staves = score.parts[part].staves.len();
        for staff in 0..staves {
            let name = match staves {
                1 => id.clone(),
                _ => format!("{id}.{}", staff + 1),
            };
            let voice = match named.strip_prefix(&name) {
                Some("") => Some(1),
                Some(rest) => rest.strip_prefix('v').and_then(|voice| voice.parse().ok()),
                None => None,
            };
            if let Some(voice) = voice {
                finding.part = Some(id.clone());
                finding.staff = Some(staff + 1);
                finding.voice = Some(voice);
                return;
            }
        }
    }
}
