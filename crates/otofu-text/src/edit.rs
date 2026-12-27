//! A script carried out on a score that exists.
//!
//! A line of the script is compared with the line `show` writes for the same
//! voice of the same bar, and only the difference is carried out. What the two
//! share stays as the score holds it, so a line sent back changes nothing, and
//! what the form cannot write lasts as long as the note that has it.

mod blocks;
mod chords;
mod directions;
mod items;
mod joins;
mod lengths;
mod lost;
mod lyrics;
mod marks;
mod score;
mod session;
mod shown;
mod tokens;
mod voices;

use crate::check::check;
use crate::finding::Finding;
use crate::form::{self, Script};
use crate::place;
use blocks::blocks;
use items::items;
use lost::{OF_EVENTS, add_lost, place_named};
use otofu_document::Document;
use otofu_font::SmuflFont;
use otofu_model::{Command, Event, Id, Score, Spanner, TimeSignature};
use score::metres;
use session::{add_bars, changed_bars, open, refused, rewritten};
use shown::{Written, read_shown};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use voices::{Change, Orphaned};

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

fn script_error(code: &'static str, line: usize, message: impl Into<String>) -> Finding {
    let mut finding = Finding::error(code, message);
    finding.line = (line > 0).then_some(line);
    finding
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
