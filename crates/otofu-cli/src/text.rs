//! The commands that work in the text form.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use clap::Args;
use otofu_model::Score;
use otofu_text::place;

use crate::{LayoutArgs, read_input};

/// How many errors of a script are printed, so that one mistake made on every
/// line does not bury the rest of the output.
const ERRORS_AT_ONCE: usize = 20;

/// Printed by `guide`; built in, so that it cannot differ from the program.
const GUIDE: &str = include_str!("../../../docs/text-form.md");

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

pub fn guide() -> Result<()> {
    print_whole(GUIDE)
}

/// The score the script at `path` describes, `-` for standard input. Its
/// errors go to standard error, each with the line it is about.
pub fn score_from(path: &Path) -> Result<Score> {
    let text = if path == Path::new("-") {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .context("failed to read the script from standard input")?;
        text
    } else {
        std::fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()))?
    };
    let findings = match otofu_text::from_text(&text) {
        Ok(score) => return Ok(score),
        Err(findings) => findings,
    };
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
    bail!("{} error(s), nothing written", findings.len())
}

fn print_whole(text: &str) -> Result<()> {
    // A reader that stops early, such as `head`, is no failure.
    match std::io::stdout().write_all(text.as_bytes()) {
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => Err(error.into()),
        _ => Ok(()),
    }
}
