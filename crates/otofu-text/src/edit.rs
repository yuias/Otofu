//! A script carried out on a score that exists.
//!
//! A line of the script is compared with the line `show` writes for the same
//! voice of the same bar, and only the difference is carried out. What the two
//! share stays as the score holds it, so a line sent back changes nothing, and
//! what the form cannot write lasts as long as the note that has it.
//!
//! The script is carried out from the top. A verb changes the bars themselves
//! and a header, `part` or `group` line the score around them, and what stands
//! between two of these is done together: see `segment`.

mod barlines;
mod blocks;
mod chords;
mod directions;
mod items;
mod joins;
mod lengths;
mod lost;
mod lyrics;
mod marks;
mod metre;
mod parts;
mod score;
mod session;
mod short_bars;
mod shown;
mod tokens;
mod transpose;
mod verbs;
mod voices;
mod words;

use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

use otofu_document::Document;
use otofu_font::SmuflFont;
use otofu_model::{Command, Event, Id, QuarterForm, Score, Spanner, TimeSignature};

use crate::check::check;
use crate::finding::{Finding, Severity};
use crate::form::{self, Line, Script, Statement, Token};
use crate::place;
use blocks::blocks;
use items::items;
use lost::{Lost, OF_EVENTS, add_lost, bar_of, measure_at, place_named};
use metre::Metred;
use score::metres;
use session::{Work, changed_bars, rewritten, runs};
use shown::{Written, read_shown};
use voices::{Change, Orphaned};
use words::words;

/// What an edit came to.
#[derive(Debug)]
pub struct Outcome {
    pub document: Document,
    /// The runs of bars that changed, as indices into the new score.
    pub changed: Vec<Range<usize>>,
    /// The runs of bars that the script sent and that are as they were.
    pub unchanged: Vec<Range<usize>>,
    /// What was lost, then what the checks find in the bars that changed and
    /// the errors they find in those sent that did not.
    pub notes: Vec<Finding>,
}

/// Carries `script` out on `document`. All of it goes in, or nothing does and
/// every error is given.
pub fn edit(document: Document, script: &Script, font: SmuflFont) -> Result<Outcome, Vec<Finding>> {
    carry_out(document, script, &HashSet::new(), true, font)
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
        return carry_out(document, &read.script, &HashSet::new(), true, font);
    }
    // What a verb that cannot be read would have done to the numbers of the
    // bars is not known, so nothing after it is looked at.
    let stop = read
        .faults
        .iter()
        .filter(|fault| fault.finding.code == "bad-verb")
        .filter_map(|fault| fault.finding.line)
        .min();
    if let Some(stop) = stop {
        read.script.lines.retain(|line| line.number < stop);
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
    if let Err(more) = carry_out(document, &read.script, &broken, false, font) {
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
    /// The voices a line was sent for that hold a tuplet without its stop, by
    /// bar, staff and the number the score gives the voice.
    unclosed: Vec<(usize, StaffAt, u8)>,
    /// Notes carrying the sign their token names, which asks for none.
    named: HashSet<Id>,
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

/// What carrying a script out has come to so far.
#[derive(Default)]
struct Run {
    findings: Vec<Finding>,
    lost: Lost,
    metred: Metred,
    /// The measures of the bars that were sent, on every staff, by which a
    /// bar is found again after the verbs that follow.
    sent: HashSet<Id>,
    /// The parts that `instrument=` gave something else to play.
    replaced: HashSet<Id>,
}

/// Carries out the bar lines of `lines` and what stands under them, which
/// nothing parts. The bar items come first, since the lines are laid out under the
/// metre and into the bars they leave. The lines go in together, so that a slur
/// or a tie reaches over a barline whatever stands on it. What is written over
/// the staff comes last, among the notes that are there then.
fn segment(
    work: &mut Work,
    lines: &[Line],
    broken: &HashSet<usize>,
    run: &mut Run,
) -> Result<(), Vec<Finding>> {
    if lines.is_empty() {
        return Ok(());
    }
    let count = work.score().measure_count();
    let (blocks, added) = blocks(work.score(), lines, broken, &mut run.findings);

    // Bars are added as far as an item needs them, so that an item of an
    // earlier bar is read before the final barline moves.
    let mut have = count;
    let append = |work: &mut Work, added: usize, line: usize| {
        work.add_bars(added)
            .map_err(|why| vec![script_error("refused", line, why)])
    };
    let mut queued = Vec::new();
    for block in blocks.iter().filter(|block| !block.items.is_empty()) {
        if block.bar >= have {
            append(work, block.bar + 1 - have, block.line)?;
            have = block.bar + 1;
        }
        items(work, block, &mut queued, &mut run.metred, &mut run.findings);
    }
    if have < count + added {
        let line = blocks
            .iter()
            .find(|block| block.bar >= have)
            .map_or(0, |block| block.line);
        append(work, count + added - have, line)?;
    }
    // A change of instrument writes the music under it anew, so it goes in
    // before the lines are held against that; and from the first bar on, since
    // one holds until the next.
    let mut switches: Vec<_> = blocks
        .iter()
        .flat_map(|block| {
            let held = block.switches.iter();
            held.map(move |&(part, spec, line)| (block.bar, part, spec, line))
        })
        .collect();
    switches.sort_by_key(|&(bar, part, ..)| (bar, part));
    // Whether a line of the script writes a clef on the staff before the bar.
    let earlier = |part, staff, bar| {
        let mut lines = blocks
            .iter()
            .filter(|block| block.bar < bar)
            .flat_map(|block| &block.voices);
        lines.any(|&(at, tokens, _)| {
            (at.part, at.staff) == (part, staff)
                && tokens.iter().any(|token| matches!(token, Token::Clef(_)))
        })
    };
    let mut stated = Vec::new();
    for (nth, &(bar, part, spec, line)) in switches.iter().enumerate() {
        // Where the script itself ends what this line starts.
        let next = switches[nth + 1..]
            .iter()
            .find(|&&(later, held, ..)| held == part && later > bar)
            .map(|&(later, ..)| later);
        match parts::switch(work, bar, part, spec, line, next, &mut run.lost) {
            // At once, so that a later line finds the clef its bar follows.
            Ok(Some(clefs)) => stated.extend(parts::state_clefs(work, &clefs, earlier)?),
            Ok(None) => {}
            Err(finding) => run.findings.push(finding),
        }
    }
    // What the lines are held against, read once the bar items are in.
    let written = read_shown(work.score());

    let score = work.score().clone();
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
        findings: Vec::new(),
        lost: Vec::new(),
        orphaned: Vec::new(),
        unclosed: Vec::new(),
        named: HashSet::new(),
        metres,
    };

    let mut changes = Vec::new();
    for block in &blocks {
        changes.extend(editing.changes(block, &sung));
    }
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
    editing.drums(&blocks, &changes);
    editing.joins(&changes);
    editing.close_tuplets();
    editing.carry_lyrics(&blocks);
    editing.lyrics(&blocks);
    editing.chords(&blocks);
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
        mut next,
        written,
        findings,
        lost,
        named,
        ..
    } = editing;
    if !findings.is_empty() {
        run.findings.extend(findings);
        return Ok(());
    }
    for finding in lost {
        let at = finding
            .position
            .and_then(|position| measure_at(&before, position - 1));
        run.lost.push((finding, at));
    }

    // `rewrite` would keep a sign that is not needed as a courtesy, so those
    // only the tokens put on come off first.
    if !named.is_empty() {
        next.read_signs(QuarterForm::default(), |note, needed| {
            if needed.is_none() && named.contains(&note.id) {
                note.accidental = None;
            }
        });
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
    if !voices.is_empty() || curved || !attributes.is_empty() {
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
        let mut commands = work.session().rewrite(&voices, spanners);
        commands.extend(attributes);
        work.apply(commands)?;

        // What `show` named in a bar and names no longer went with the edit.
        let after = read_shown(work.score());
        let ids = place::part_ids(work.score());
        for (bar, (was, is)) in written.bars.iter().zip(&after.bars).enumerate() {
            for held in &was.also {
                // The others are about where a mark or a curve stands, which
                // is seen to where the curve or the mark is moved or dropped,
                // and one no longer named may only have become writable.
                if is.also.contains(held) || !OF_EVENTS.contains(&held.1.as_str()) {
                    continue;
                }
                let mut finding = Finding::hint("lost", held.1.clone()).at_bar(work.score(), bar);
                place_named(&mut finding, work.score(), &ids, &held.0);
                run.lost.push((finding, measure_at(work.score(), bar)));
            }
        }
    }

    parts::tidy_clefs(work, &stated)?;

    // A bar the script calls short may be so under a new metre too.
    for block in blocks.iter().filter(|block| block.short) {
        let staves = work.score().parts.iter().flat_map(|part| &part.staves);
        run.metred.short.extend(
            staves
                .filter_map(|staff| staff.measures.get(block.bar))
                .map(|measure| measure.id),
        );
    }
    words(work, &queued, &mut run.findings);
    for block in &blocks {
        let staves = work.score().parts.iter().flat_map(|part| &part.staves);
        run.sent.extend(
            staves
                .filter_map(|staff| staff.measures.get(block.bar))
                .map(|measure| measure.id),
        );
    }
    Ok(())
}

/// `whole` is whether these are all the lines of the script, so that what it
/// leaves can be measured.
fn carry_out(
    mut document: Document,
    script: &Script,
    broken: &HashSet<usize>,
    whole: bool,
    font: SmuflFont,
) -> Result<Outcome, Vec<Finding>> {
    let mut work = Work::new(&document, font);
    let original = work.score().clone();
    let mut run = Run::default();
    let mut groups = HashSet::new();
    let mut rest = &script.lines[..];
    loop {
        let step = rest.iter().position(|line| {
            matches!(
                line.statement,
                Statement::Verb(_)
                    | Statement::Header { .. }
                    | Statement::Part { .. }
                    | Statement::Group { .. }
            )
        });
        let (here, from_step) = rest.split_at(step.unwrap_or(rest.len()));
        if let Err(refused) = segment(&mut work, here, broken, &mut run) {
            run.findings.extend(refused);
            break;
        }
        let Some((Line { number, statement }, after)) = from_step.split_first() else {
            break;
        };
        let done = match statement {
            Statement::Verb(verb) => {
                verbs::carry(&mut work, verb, *number, &mut run.metred, &mut run.lost)
            }
            _ => parts::carry(
                &mut work,
                statement,
                *number,
                &mut groups,
                &mut run.metred,
                &mut run.lost,
                &mut run.replaced,
            ),
        };
        // What follows a line that did nothing would speak of other bars or
        // parts. One that was not all read has had its error said.
        if let Err(finding) = done
            && !broken.contains(number)
        {
            run.findings.push(finding);
            break;
        }
        rest = after;
    }
    if whole && run.findings.is_empty() {
        run.metred.settle(&mut work, &original, &mut run.findings);
    }
    if whole && run.findings.is_empty() && work.touched {
        // A refusal of a length names the line that brought it about where one
        // line alone changes more than the notes of its bar.
        let mut structural = script.lines.iter().filter(|line| match &line.statement {
            Statement::Verb(_) | Statement::Part { .. } => true,
            Statement::Bar { items, .. } => !items.is_empty(),
            _ => false,
        });
        let line = match (structural.next(), structural.next()) {
            (Some(line), None) => Some(line.number).filter(|&number| number > 0),
            _ => None,
        };
        let refused =
            short_bars::settle(&mut work, &original, &run.metred.short, line, &mut run.lost);
        run.findings.extend(refused);
    }
    if !run.findings.is_empty() {
        run.findings.sort_by_key(|finding| finding.line);
        return Err(run.findings);
    }

    let touched = work.touched;
    let score = work.score().clone();
    let mut lost = Vec::new();
    for (mut finding, measure) in run.lost {
        // Bars may have come or gone since it was lost.
        if let Some(bar) = measure.and_then(|measure| bar_of(&score, measure)) {
            finding = finding.at_bar(&score, bar);
        }
        add_lost(&mut lost, finding);
    }
    lost.sort_by_key(|finding| finding.position);
    let changed = changed_bars(&original, &score);
    let unchanged = runs(
        (0..score.measure_count())
            .filter(|&bar| {
                score
                    .parts
                    .iter()
                    .flat_map(|part| &part.staves)
                    .filter_map(|staff| staff.measures.get(bar))
                    .any(|measure| run.sent.contains(&measure.id))
            })
            .filter(|bar| !changed.iter().any(|run| run.contains(bar))),
    );
    let mut notes = lost;
    let same = !touched || changed.is_empty() && score == original;
    if !same {
        notes.extend(parts::follow(&document, &original, &score, &run.replaced));
        document.score = score;
        // A sound chosen for a part was for what it played. The volume stays.
        for sound in &mut document.sounds {
            if run.replaced.contains(&sound.part) {
                sound.program = None;
            }
        }
        otofu_session::follow_parts(&mut document, &original);
    }
    let within = |runs: &[Range<usize>], at: usize| runs.iter().any(|run| run.contains(&(at - 1)));
    let found: Vec<Finding> = check(&document.score)
        .into_iter()
        .filter(|finding| {
            finding.position.is_some_and(|at| {
                within(&changed, at)
                    || finding.severity == Severity::Error && within(&unchanged, at)
            })
        })
        .collect();
    // A bar told of beside the changed ones is not said twice.
    notes.retain(|note| {
        note.code != "bar-short"
            || !found.iter().any(|finding| {
                (note.code, note.position, &note.part, note.staff)
                    == (finding.code, finding.position, &finding.part, finding.staff)
            })
    });
    notes.extend(found);
    Ok(Outcome {
        document,
        changed: if same { Vec::new() } else { changed },
        unchanged,
        notes,
    })
}
