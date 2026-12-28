//! The commands that work in the text form.

use std::io::{Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use clap::{ArgGroup, Args};
use otofu_document::{Document, Origin, VERSION};
use otofu_model::Score;
use otofu_text::form::{self, Interval, PartItem, Statement};
use otofu_text::{Finding, place};

use crate::{
    LayoutArgs, assets_dir, is_document, load_font, read_input, require_document_name,
    warn_if_newer,
};

/// How many errors of a script are printed, so that one mistake made on every
/// line does not bury the rest of the output.
const ERRORS_AT_ONCE: usize = 20;

/// Printed by `guide`; built in, so that it cannot differ from the program.
const GUIDE: &str = include_str!("../../../docs/skills/otofu-score/text-form.md");

/// How many bars `show` prints when none are asked for, so that a long score
/// is not read in one go by accident.
const BARS_AT_ONCE: usize = 32;

#[derive(Debug, Args)]
pub struct ShowArgs {
    /// A saved document, or a file in any format this build reads.
    input: PathBuf,
    /// The bars to print: `5`, `5-8`, `5-`, `#15` (by position) or `all`.
    /// Without it, the first 32.
    #[arg(long, value_name = "BARS")]
    bars: Option<String>,
    /// Print this part alone; may be repeated.
    #[arg(long, value_name = "ID")]
    part: Vec<String>,
}

pub fn show(args: ShowArgs) -> Result<()> {
    let (document, _) = read_input(&args.input, &LayoutArgs::default())?;
    let score = &document.score;
    let count = score.measure_count();

    let bars = match &args.bars {
        Some(bars) => place::bars(score, bars).map_err(|finding| anyhow!("{finding}"))?,
        None => 0..count.min(BARS_AT_ONCE),
    };
    let parts = args
        .part
        .iter()
        .map(|id| {
            let index = place::part(score, id).map_err(|finding| anyhow!("{finding}"))?;
            Ok(score.parts[index].id)
        })
        .collect::<Result<Vec<_>>>()?;

    let mut text = otofu_text::show(score, bars.clone(), &parts);
    if args.bars.is_none() && bars.end < count {
        let names = place::bar_refs(score);
        text.push_str(&format!(
            "% bars {}-{} of {}; go on with --bars {}-\n",
            names[0],
            names[bars.end - 1],
            names[count - 1],
            names[bars.end],
        ));
    }
    print_whole(&text)
}

#[derive(Debug, Args)]
#[command(
    group(ArgGroup::new("source").required(true).args(["script", "lines"])),
    // The one clap makes would put the script before the file.
    override_usage = "otofu edit [OPTIONS] <FILE> <SCRIPT|-e <LINE>>"
)]
pub struct EditArgs {
    /// The `.otofu` document to change.
    file: PathBuf,
    /// The script, a file or `-` for standard input.
    script: Option<PathBuf>,
    /// A line of the script, instead of SCRIPT; repeat it for each line.
    #[arg(short = 'e', value_name = "LINE")]
    lines: Vec<String>,
    /// Write the changed document here and leave FILE as it is.
    #[arg(short, long, value_name = "OUT")]
    output: Option<PathBuf>,
    /// Do all but write, and print the bars that would change.
    #[arg(long)]
    dry_run: bool,
    /// Print findings as JSON objects, one a line; all else goes to stderr.
    #[arg(long)]
    json: bool,
    /// Directory holding the font assets; defaults to the usual locations
    /// relative to the working directory and the executable.
    #[arg(long)]
    assets: Option<PathBuf>,
}

pub fn edit(args: EditArgs) -> Result<()> {
    let file = args.file.display();
    if !is_document(&args.file) {
        bail!(
            "{file}: only .otofu documents can be edited; run `otofu save {file} -o {}` and edit \
             that",
            args.file.with_extension("otofu").display()
        );
    }
    if let Some(output) = &args.output {
        require_document_name(output)?;
    }
    // Before the script is read, so that the check before writing covers all
    // of the time this takes.
    let read = std::fs::read(&args.file).with_context(|| format!("failed to read {file}"))?;
    let opened = Document::file_text(&read)
        .and_then(|json| Document::open(&json))
        .with_context(|| format!("failed to open {file}"))?;
    warn_if_newer(&args.file, opened.origin);
    let script = match &args.script {
        Some(path) => read_script(path)?,
        None => args.lines.join("\n"),
    };
    let font = load_font(&assets_dir(args.assets.as_deref())?)?;

    let before = opened.document;
    let outcome = match otofu_text::edit_text(before.clone(), &script, font) {
        Ok(outcome) => outcome,
        Err(mut findings) => {
            causes_first(&mut findings);
            if args.json {
                print_whole(&json_lines(findings.iter().take(ERRORS_AT_ONCE))?)?;
            } else {
                print_errors(&script, &findings);
            }
            bail!("{} error(s), nothing written", findings.len())
        }
    };
    let score = &outcome.document.score;
    let changed = !outcome.changed.is_empty() || outcome.document != before;

    let target = args.output.as_ref().unwrap_or(&args.file);
    if changed && !args.dry_run {
        replace(
            target,
            &outcome.document.to_file(),
            || match std::fs::read(&args.file) {
                Ok(now) if now == read => Ok(()),
                _ => bail!(
                    "{file}: changed by another program while this ran; nothing written. Run \
                     `otofu show` again, as the bars may have moved"
                ),
            },
        )?;
        if matches!(opened.origin, Origin::Older { .. }) {
            eprintln!(
                "warning: {} is now format version {VERSION}; older versions of Otofu may not \
                 open it correctly",
                target.display()
            );
        }
    }

    let names = place::bar_refs(score);
    // As `bar 4` or `bars 1-3, 5`; nothing for no bar.
    let named = |runs: &[Range<usize>]| {
        let said: Vec<String> = runs
            .iter()
            .map(|run| match run.len() {
                1 => names[run.start].to_string(),
                _ => format!("{}-{}", names[run.start], names[run.end - 1]),
            })
            .collect();
        match runs.iter().map(Range::len).sum::<usize>() {
            0 => None,
            1 => Some(format!("bar {}", said[0])),
            _ => Some(format!("bars {}", said.join(", "))),
        }
    };
    let mut summary = if changed {
        let bars = named(&outcome.changed).map_or(String::new(), |bars| format!("{bars} "));
        match args.dry_run {
            true => format!(
                "{}: {bars}would change; dry run, nothing written",
                target.display()
            ),
            false => format!("{}: {bars}changed", target.display()),
        }
    } else {
        format!("{file}: nothing changed, nothing written")
    };
    if let Some(bars) = named(&outcome.unchanged) {
        summary.push_str(&format!("\n{bars}: as it was"));
    }
    let bars = match args.dry_run {
        true => shown(score, &outcome.changed),
        false => String::new(),
    };

    if args.json {
        // A closed stderr is no reason to fail an edit that is written.
        let _ = write!(std::io::stderr(), "{summary}\n{bars}");
        print_whole(&json_lines(&outcome.notes)?)
    } else {
        let notes: String = otofu_text::check::report(score, &outcome.notes)
            .into_iter()
            .map(|line| line + "\n")
            .collect();
        print_whole(&format!("{summary}\n{notes}{bars}"))
    }
}

fn json_lines<'a>(findings: impl IntoIterator<Item = &'a Finding>) -> Result<String> {
    let mut text = String::new();
    for finding in findings {
        text.push_str(&serde_json::to_string(finding)?);
        text.push('\n');
    }
    Ok(text)
}

/// The bars of the runs as `show` writes them, without the header, which the
/// reader of an edit has seen.
fn shown(score: &Score, runs: &[Range<usize>]) -> String {
    let mut text = String::new();
    let mut left = BARS_AT_ONCE;
    for run in runs {
        let end = run.end.min(run.start + left);
        if end == run.start {
            break;
        }
        left -= end - run.start;
        let lines = otofu_text::show::script(score, run.start..end, &[]).lines;
        let mut first = lines
            .iter()
            .position(|line| matches!(line.statement, Statement::Bar { .. }))
            .unwrap_or(lines.len());
        // The key and metre the run starts in.
        if first > 0
            && matches!(&lines[first - 1].statement, Statement::Comment(said) if said.starts_with("in force:"))
        {
            first -= 1;
        }
        for line in &lines[first..] {
            text.push_str(&format!("{}\n", line.statement));
        }
    }
    let count: usize = runs.iter().map(Range::len).sum();
    if count > BARS_AT_ONCE {
        text.push_str(&format!(
            "% the first {BARS_AT_ONCE} of {count} changed bars; for the rest write with -o to \
             another file and `otofu show` it\n"
        ));
    }
    text
}

/// Puts `bytes` at `target` through a file beside it that is renamed over it,
/// so that a failure leaves what was there and no reader sees half a document.
/// A link stays, and what it points at is replaced. `check` has the last word
/// before the rename.
fn replace(target: &Path, bytes: &[u8], check: impl FnOnce() -> Result<()>) -> Result<()> {
    let failed = || format!("failed to write {}", target.display());
    let mut file = target.to_path_buf();
    // Bounded, since links can lead round to one another.
    for _ in 0..40 {
        let Ok(link) = std::fs::read_link(&file) else {
            break;
        };
        file = file.parent().unwrap_or(Path::new("")).join(link);
    }
    let held = match std::fs::metadata(&file) {
        Ok(held) => Some(held),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).with_context(failed),
    };
    // A rename would pass over the protection that writing in place respects.
    if held
        .as_ref()
        .is_some_and(|held| held.permissions().readonly())
    {
        bail!("{} is read-only, nothing written", target.display());
    }

    let temporary = file.with_file_name(format!(".otofu-{}.tmp", std::process::id()));
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .with_context(failed)?;
    let written = (|| {
        // Before the music is in it, so that it is never more open than the
        // file it replaces.
        if let Some(held) = held {
            out.set_permissions(held.permissions())
                .with_context(failed)?;
        }
        out.write_all(bytes).with_context(failed)?;
        out.sync_all().with_context(failed)?;
        drop(out);
        check()?;
        std::fs::rename(&temporary, &file).with_context(failed)
    })();
    if written.is_err() {
        // The first error is the one to report.
        std::fs::remove_file(&temporary).ok();
    }
    written
}

pub fn guide() -> Result<()> {
    print_whole(GUIDE)
}

/// Every name `instrument=` takes, under its family, with what it gives a new
/// part beside the names printed.
pub fn instruments() -> Result<()> {
    let mut list = String::new();
    let mut family = None;
    for instrument in form::instruments() {
        let row = instrument.row();
        if family != Some(row.family) {
            family = Some(row.family);
            list.push_str(&format!("{:?}\n", row.family));
        }
        let name = PartItem::Instrument(instrument).to_string();
        let clefs = PartItem::Clefs(row.clefs.to_vec());
        list.push_str(&format!("  {name:32} {clefs}"));
        if let Some(interval) = row.transpose.and_then(Interval::of) {
            list.push_str(&format!(" {}", PartItem::Sounds(interval)));
        }
        list.push('\n');
    }
    print_whole(&list)
}

/// The score the script at `path` describes, `-` for standard input. Its
/// errors go to standard error, each with the line it is about.
pub fn score_from(path: &Path) -> Result<Score> {
    let text = read_script(path)?;
    let mut findings = match otofu_text::from_text(&text) {
        Ok(score) => return Ok(score),
        Err(findings) => findings,
    };
    causes_first(&mut findings);
    print_errors(&text, &findings);
    bail!("{} error(s), nothing written", findings.len())
}

/// Puts first the mistakes that others follow from, and last what often
/// follows from another, so that the one read first is the one to put right.
fn causes_first(findings: &mut [Finding]) {
    findings.sort_by_key(|finding| match finding.code {
        "string-open" => 0,
        "bar-order" | "voice-repeated" => 1,
        // A line that was not read leaves curves without their other end, and
        // a part line that was not read leaves no part.
        "tie-open" | "tie-pitch" | "slur-open" | "line-open" | "no-part" => 3,
        _ => 2,
    });
}

/// The text of the script at `path`, `-` for standard input.
fn read_script(path: &Path) -> Result<String> {
    if path != Path::new("-") {
        return std::fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()));
    }
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .context("failed to read the script from standard input")?;
    Ok(text)
}

/// Says on standard error what is wrong with a script, each error with the
/// line it is about.
fn print_errors(text: &str, findings: &[Finding]) {
    // Lines end as the reader takes them to.
    let lines: Vec<String> = text
        .replace("\r\n", "\n")
        .split(['\n', '\r'])
        .map(str::to_string)
        .collect();
    for finding in findings.iter().take(ERRORS_AT_ONCE) {
        eprintln!("{finding}");
        if let Some(line) = finding.line.and_then(|line| lines.get(line - 1)) {
            eprintln!("  {}", line.trim());
        }
    }
    if findings.len() > ERRORS_AT_ONCE {
        eprintln!("... and {} more", findings.len() - ERRORS_AT_ONCE);
    }
}

fn print_whole(text: &str) -> Result<()> {
    // A reader that stops early, such as `head`, is no failure.
    match std::io::stdout().write_all(text.as_bytes()) {
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => Err(error.into()),
        _ => Ok(()),
    }
}
