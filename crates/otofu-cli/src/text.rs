//! The commands that work in the text form.

use std::io::Write;
use std::path::PathBuf;

use anyhow::{Result, anyhow};
use clap::Args;
use otofu_text::place;

use crate::{LayoutArgs, read_input};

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
    // A reader that stops early, such as `head`, is no failure.
    match std::io::stdout().write_all(text.as_bytes()) {
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => Err(error.into()),
        _ => Ok(()),
    }
}
