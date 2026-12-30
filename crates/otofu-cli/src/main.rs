//! Command line front end for the Otofu engraver.

mod png;
mod text;

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use otofu_document::{
    Document, Opened, Origin, Problem, VERSION, apply_source_layout, part_options, source_layout_of,
};
use otofu_drawlist::PageSize;
use otofu_engrave::metrics::Metrics;
use otofu_engrave::overlap::{FindingKind, overlaps};
use otofu_engrave::{
    Clearance, EngraveOptions, GapFloors, HideEmptyStaves, MeasureWidthMode, SystemBreaks,
    SystemsPerPage, engrave, source_pages, to_drawlist,
};
use otofu_font::{FontLibrary, SmuflFont, TextFont};
use otofu_format::SourceLayout;
use otofu_model::{Blank, DirectionKind, Id, Instrument, Key, Located, Score, TimeSignature};
use otofu_text::{Finding, Severity};

#[derive(Debug, Parser)]
#[command(name = "otofu", version, about = "Engrave music notation")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Engrave a saved document or a MusicXML or MIDI file to PDF, SVG or PNG.
    Render(RenderArgs),
    /// Report what Otofu reads from a saved document or a MusicXML or MIDI
    /// file, without engraving it.
    Inspect(InspectArgs),
    /// Write a new Otofu document, empty or from a script in the text form.
    ///
    /// Without `--from` every bar of it rests. A note entered into one takes
    /// the rest's time, and what is left of the silence is written again
    /// around it.
    New(NewArgs),
    /// Read a MusicXML or MIDI file, or a saved document, and write it as an
    /// Otofu document.
    ///
    /// The document is what the engine opens: the score and the settings it is
    /// engraved with, in one file. `render` engraves a MusicXML file and
    /// forgets it; this is how one becomes something that can be edited.
    Save(SaveArgs),
    /// Write a score as a file another program can open.
    ///
    /// The input is a saved document or a file in any format this build reads.
    /// The output's extension chooses the format, and the page settings the
    /// document holds are written with the music.
    Export(ExportArgs),
    /// Report what is wrong with a score: in a saved document its structure,
    /// and in any file this build reads its music.
    ///
    /// Structure is ids, and curves ending on something of the right sort.
    /// Music is what can be told without knowing what was meant: bars of the
    /// wrong length, ties and tuplets that do not work out, a note printed
    /// without the sign it needs. Errors make it exit with a failure, so a
    /// script can lean on it; hints do not.
    Lint(LintArgs),
    /// Put right what `lint` found, as far as it can be put right.
    ///
    /// First aid rather than repair: it gives ids to things that have none,
    /// stops two things sharing one, drops a curve with nowhere to hang, and
    /// stops a tuplet where its notes leave no doubt that it ends. Anything that would need music invented is left alone and still
    /// reported.
    Fix(FixArgs),
    /// Print a score of any readable file as text, a line for each voice of
    /// each bar.
    Show(text::ShowArgs),
    /// Change a saved document by a script in the text form.
    ///
    /// A line of the script takes the place of that voice in that bar, and
    /// what it does not mention stays. All of it goes in, or the file is left
    /// as it was.
    Edit(text::EditArgs),
    /// Print how to write a score as text, check it, change it and look at it.
    Guide,
    /// Print the instruments that a part line of the text form can name, with
    /// their clefs and transpositions.
    Instruments,
}

#[derive(Debug, Args)]
struct RenderArgs {
    /// A saved document, or a file in any format this build reads, to engrave.
    input: PathBuf,
    /// Output file. The format is taken from its extension unless
    /// `--format` says otherwise.
    #[arg(short, long)]
    output: PathBuf,
    #[arg(short, long, value_enum)]
    format: Option<Format>,
    #[command(flatten)]
    png: png::PngArgs,
    /// Engrave one part on its own: the source id `otofu inspect` lists, such
    /// as P2.
    #[arg(long, value_name = "ID")]
    part: Option<String>,
    #[command(flatten)]
    layout: LayoutArgs,
    #[command(flatten)]
    print: PrintArgs,
    /// Directory holding the font assets; defaults to the usual locations
    /// relative to the working directory and the executable.
    #[arg(long)]
    assets: Option<PathBuf>,
    /// Family to set titles, part names and instructions in. Repeat it to give
    /// a fallback order, which is what a score mixing scripts needs. Each name
    /// is matched against the families in the asset directory. Lyrics are set
    /// in the input file's own lyric font ahead of these, where the asset
    /// directory has it; `--no-source-layout` turns that off.
    #[arg(long, value_name = "FAMILY")]
    text_font: Vec<String>,
}

#[derive(Debug, Args)]
struct InspectArgs {
    /// A saved document, or a file in any format this build reads.
    input: PathBuf,
    /// Print how the engraver spent each system's and measure's width,
    /// for comparing a layout against another program's.
    #[arg(long)]
    widths: bool,
    /// Engrave the score and print, tab-separated, every pair of marks on a
    /// direction row that overlap, every flag on another note's head and every
    /// mark past a system's right edge, then a summary line. Replaces the lines
    /// describing the score.
    #[arg(long)]
    overlaps: bool,
    /// Engrave one part on its own: the source id `otofu inspect` lists, such
    /// as P2.
    #[arg(long, value_name = "ID")]
    part: Option<String>,
    #[command(flatten)]
    layout: LayoutArgs,
    /// Directory holding the font assets; defaults to the usual locations
    /// relative to the working directory and the executable. Only read with
    /// `--widths` and `--overlaps`, which have to engrave the score.
    #[arg(long)]
    assets: Option<PathBuf>,
    /// Family to set titles, part names and instructions in; see `render`.
    /// Only read with `--widths` and `--overlaps`.
    #[arg(long, value_name = "FAMILY")]
    text_font: Vec<String>,
}

#[derive(Debug, Args)]
struct NewArgs {
    /// Where to write the document.
    #[arg(short, long)]
    output: PathBuf,
    /// Build the score from a script in the text form, a file or `-` for
    /// standard input; `otofu guide` says how one is written.
    #[arg(
        long,
        value_name = "TEXT",
        conflicts_with_all = ["instrument", "fifths", "time", "measures"]
    )]
    from: Option<PathBuf>,
    /// Which staves the one part has.
    #[arg(long, value_enum, default_value_t = Staves::Piano)]
    instrument: Staves,
    /// Key signature, as the number of sharps, or a negative number of flats.
    #[arg(long, default_value_t = 0, allow_negative_numbers = true)]
    fifths: i8,
    /// Time signature, written as it is printed.
    #[arg(long, default_value = "4/4")]
    time: String,
    #[arg(long, default_value_t = 8)]
    measures: u32,
    #[command(flatten)]
    layout: LayoutArgs,
}

/// The model's own [`Instrument`], as a type clap can derive a value parser
/// for. Nothing but the mirror; the orphan rule is why it exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Staves {
    /// Two staves under one brace.
    Piano,
    Treble,
    Bass,
}

impl From<Staves> for Instrument {
    fn from(staves: Staves) -> Self {
        match staves {
            Staves::Piano => Self::Piano,
            Staves::Treble => Self::TrebleStaff,
            Staves::Bass => Self::BassStaff,
        }
    }
}

#[derive(Debug, Args)]
struct SaveArgs {
    /// A saved document, or a file in any format this build reads.
    input: PathBuf,
    /// Where to write the document.
    #[arg(short, long)]
    output: PathBuf,
    #[command(flatten)]
    layout: LayoutArgs,
}

#[derive(Debug, Args)]
struct ExportArgs {
    /// A saved document, or a file in any format this build reads.
    input: PathBuf,
    /// Where to write the file; its extension names the format.
    #[arg(short, long)]
    output: PathBuf,
    /// Write one part on its own: the source id `otofu inspect` lists, such
    /// as P2.
    #[arg(long, value_name = "ID")]
    part: Option<String>,
    #[command(flatten)]
    layout: LayoutArgs,
}

#[derive(Debug, Args)]
struct LintArgs {
    /// A saved document, or a file in any format this build reads.
    input: PathBuf,
    /// Print one JSON object a line for each finding, and nothing else.
    #[arg(long)]
    json: bool,
    /// Also engrave the score and report the marks that `inspect --overlaps`
    /// finds standing on one another.
    #[arg(long)]
    overlaps: bool,
    /// Directory holding the font assets; defaults to the usual locations
    /// relative to the working directory and the executable. Only read with
    /// `--overlaps`.
    #[arg(long)]
    assets: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct FixArgs {
    /// Saved document to put right.
    input: PathBuf,
    /// Where to write the repaired document.
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Write the repaired document back over the input.
    #[arg(long)]
    in_place: bool,
}

/// For a saved document, a flag changes only the setting it names and
/// `--no-source-layout` does nothing: the document holds its own settings.
#[derive(Debug, Default, Args)]
struct LayoutArgs {
    /// Paper to engrave on. The default is the input file's own page size, if
    /// it states one, else A4; for a saved document, the page it holds.
    #[arg(long, value_enum)]
    paper: Option<Paper>,
    /// Distance between two staff lines, in millimetres.
    #[arg(long)]
    staff_size: Option<f32>,
    /// Page margin, in millimetres.
    #[arg(long)]
    margin: Option<f32>,
    /// Keep the staff at its full size even where the music will not fit
    /// between the margins.
    #[arg(long)]
    no_shrink: bool,
    /// Never put more than this many systems on a page.
    #[arg(long)]
    systems_per_page: Option<usize>,
    /// Stretch the final system to the full page width like the others.
    #[arg(long)]
    justify_last: bool,
    /// Share a justified system's width equally among its measures, rather
    /// than stretching each in proportion to how much music it holds.
    #[arg(long)]
    equal_measures: bool,
    /// How far each kind of gap may close up, in staff spaces, staff line to
    /// staff line: `STAFF,PART,GROUP,SYSTEM`, four numbers of 0 or more. A
    /// system too tall for the page, or a page that closes up to take another
    /// system, narrows its gaps no further than these before making the
    /// score smaller instead. A gap set below its floor is left as it is.
    /// Defaults to 4.5,6.5,7.7,7.7.
    #[arg(long, value_name = "STAFF,PART,GROUP,SYSTEM", value_parser = parse_least_gaps)]
    least_gaps: Option<GapFloors>,
    /// How far a system's spacing curve may compress below its natural
    /// width to fit more measures on a line, before it gives up and breaks.
    /// Greater than 0 and at most 1; 1 never compresses at all. Defaults to
    /// 0.65.
    #[arg(long, value_parser = parse_least_stretch)]
    least_stretch: Option<f32>,
    /// Which of a system's staves are left out because they have nothing to
    /// play in it: `never` shows every staff, `source` (the default) honours
    /// what the input file marked hidden, `always` also hides an empty staff
    /// Otofu's own line breaking left that way, except in the first system.
    #[arg(long, value_enum)]
    hide_empty_staves: Option<HideEmptyStavesArg>,
    /// Turn the page on its side. A source page that is already wider than
    /// tall is left as it is, rather than turned portrait: the flag is about
    /// which way round the page comes out, not about always swapping it.
    #[arg(long)]
    landscape: bool,
    /// Ignore the page size, margins, staff size, lyric size, lyric font,
    /// words size, page staff sizes, staff and system distances, line widths,
    /// grace-note size and system breaks the input file declares, and use
    /// Otofu's own defaults for whatever no flag sets. `save` also takes the
    /// break marks off the score it writes, unless `--system-breaks written`
    /// keeps them. On a saved document, which holds its own settings, this
    /// does nothing and every flag changes only the setting it names.
    #[arg(long)]
    no_source_layout: bool,
    /// What ink one column has to clear: `per-staff` (the default) clears
    /// each staff, and each lyric line, only against its own earlier ink;
    /// `all-staves` pools every staff's and lyric line's ink into one floor
    /// per column.
    #[arg(long, value_enum)]
    clearance: Option<ClearanceArg>,
    /// Where systems break: `own` fills each system with as many measures as
    /// fit, ignoring the score's break marks and page staff sizes, which
    /// `save` also takes off the score it writes; `written` starts a system
    /// (and a page, for a page break) wherever the score marks one, splitting
    /// a marked system further if it does not fit the line. The default is
    /// what a saved document holds, else `written`, or `own` with
    /// `--no-source-layout`.
    #[arg(long, value_enum)]
    system_breaks: Option<SystemBreaksArg>,
}

/// The model's own [`Clearance`], as a type clap can derive a value parser
/// for. Nothing but the mirror; the orphan rule is why it exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ClearanceArg {
    AllStaves,
    PerStaff,
}

impl From<ClearanceArg> for Clearance {
    fn from(arg: ClearanceArg) -> Self {
        match arg {
            ClearanceArg::AllStaves => Self::AllStaves,
            ClearanceArg::PerStaff => Self::PerStaff,
        }
    }
}

/// The model's own [`SystemBreaks`], as a type clap can derive a value
/// parser for. Nothing but the mirror; the orphan rule is why it exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum SystemBreaksArg {
    Own,
    Written,
}

impl From<SystemBreaksArg> for SystemBreaks {
    fn from(arg: SystemBreaksArg) -> Self {
        match arg {
            SystemBreaksArg::Own => Self::Own,
            SystemBreaksArg::Written => Self::Written,
        }
    }
}

/// The model's own [`HideEmptyStaves`], as a type clap can derive a value
/// parser for. Nothing but the mirror; the orphan rule is why it exists.
/// Named after the flag's own words rather than the model's (`AsSource`
/// becomes `Source`), which is what a reader of `--help` expects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum HideEmptyStavesArg {
    Never,
    Source,
    Always,
}

impl From<HideEmptyStavesArg> for HideEmptyStaves {
    fn from(arg: HideEmptyStavesArg) -> Self {
        match arg {
            HideEmptyStavesArg::Never => Self::Never,
            HideEmptyStavesArg::Source => Self::AsSource,
            HideEmptyStavesArg::Always => Self::Always,
        }
    }
}

/// A `--least-gaps` argument: four comma-separated floors in staff spaces, for
/// the gaps between staves, parts, groups and systems. A floor above its gap
/// closes nothing, so it needs no upper bound; a negative or non-finite one
/// is a typo (`inf` and `NaN` parse as numbers), so it is refused rather than
/// silently clamped.
fn parse_least_gaps(text: &str) -> std::result::Result<GapFloors, String> {
    let values = text
        .split(',')
        .map(|part| {
            let part = part.trim();
            let value: f32 = part
                .parse()
                .map_err(|_| format!("{part:?} is not a number"))?;
            if value.is_finite() && value >= 0.0 {
                Ok(value)
            } else {
                Err(format!(
                    "{value} is out of range: each floor must be a finite number of 0 or more"
                ))
            }
        })
        .collect::<std::result::Result<Vec<f32>, String>>()?;
    match values[..] {
        [staff, part, group, system] => Ok(GapFloors {
            staff,
            part,
            group,
            system,
        }),
        _ => Err(format!(
            "--least-gaps takes four values, STAFF,PART,GROUP,SYSTEM, but {} were given",
            values.len()
        )),
    }
}

/// A `--least-stretch` argument. The compression search runs the system's
/// spacing curve down to this factor before giving up on fitting a line; a
/// floor of 0 or below would let it collapse to nothing, and one above 1 is
/// no floor at all, so a typo is refused rather than silently clamped.
fn parse_least_stretch(text: &str) -> std::result::Result<f32, String> {
    let value: f32 = text
        .parse()
        .map_err(|_| format!("{text} is not a number"))?;
    if value > 0.0 && value <= 1.0 {
        Ok(value)
    } else {
        Err(format!(
            "{value} is out of range: --least-stretch must be greater than 0 and at most 1"
        ))
    }
}

/// What a PDF is written for, which is nothing to do with how the music is
/// laid out on the page.
#[derive(Debug, Args)]
struct PrintArgs {
    /// Write the file in DeviceGray and DeviceRGB rather than the CMYK a
    /// printer expects.
    #[arg(long)]
    for_screen: bool,
    /// How far the sheet runs past the trimmed page, in millimetres.
    #[arg(long)]
    bleed: Option<f32>,
    /// Draw the lines a printer cuts along, outside the bleed.
    #[arg(long)]
    crop_marks: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    Pdf,
    Svg,
    Png,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Paper {
    A3,
    A4,
    A5,
    /// The Japanese B series, which sheet music is printed on there and which
    /// is a different size from the ISO paper of the same name.
    JisB4,
    JisB5,
    Letter,
    Legal,
    Tabloid,
}

impl Paper {
    fn size(self) -> PageSize {
        match self {
            Self::A3 => PageSize::A3,
            Self::A4 => PageSize::A4,
            Self::A5 => PageSize::A5,
            Self::JisB4 => PageSize::JIS_B4,
            Self::JisB5 => PageSize::JIS_B5,
            Self::Letter => PageSize::LETTER,
            Self::Legal => PageSize::LEGAL,
            Self::Tabloid => PageSize::TABLOID,
        }
    }
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Render(args) => render(args),
        Command::Inspect(args) => inspect(args),
        Command::New(args) => new(args),
        Command::Save(args) => save(args),
        Command::Export(args) => export(args),
        Command::Lint(args) => lint(args),
        Command::Fix(args) => fix(args),
        Command::Show(args) => text::show(args),
        Command::Edit(args) => text::edit(args),
        Command::Guide => text::guide(),
        Command::Instruments => text::instruments(),
    }
}

/// Reads a saved document without refusing a broken one, and warns on stderr
/// when it was written by a newer format version than this build's.
///
/// `Document::open` refuses a score it cannot trust, which is right for a
/// program about to engrave it and wrong for the two commands whose whole
/// purpose is to look at what is wrong. `Document::read` migrates the file to
/// the current version without that check.
fn read_document(path: &Path) -> Result<Opened> {
    let bytes =
        std::fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
    let opened = Document::read(&Document::file_text(&bytes)?)?;
    warn_if_newer(path, opened.origin);
    Ok(opened)
}

/// Says on stderr that a document came from a newer format version, which
/// was read only as far as this build could.
fn warn_if_newer(path: &Path, origin: Origin) {
    if let Origin::Newer { version } = origin {
        eprintln!(
            "warning: {} is format version {version}, newer than this build's {VERSION}; what this build could not read was left out, so it may not be read correctly",
            path.display()
        );
    }
}

fn lint(args: LintArgs) -> Result<()> {
    use std::io::Write as _;

    // A saved document is read without the checks `open` makes, which are
    // what is to be reported. Another format is read into a sound score.
    let (document, problems) = if is_document(&args.input) {
        let document = read_document(&args.input)?.document;
        let problems = otofu_document::lint(&document.score);
        (document, problems)
    } else {
        (
            read_input(&args.input, &LayoutArgs::default())?.0,
            Vec::new(),
        )
    };
    let score = &document.score;

    let mut findings: Vec<Finding> = problems
        .iter()
        .map(|problem| structure_finding(score, problem))
        .collect();
    findings.extend(otofu_text::check(score));
    if args.overlaps {
        // The engraver is only given a score that would open.
        if problems.is_empty() {
            findings.extend(overlap_findings(&document, args.assets.as_deref())?);
        } else {
            eprintln!(
                "{}: overlaps are not looked for until the structure is sound",
                args.input.display()
            );
        }
    }

    let lines = match args.json {
        true => findings
            .iter()
            .map(serde_json::to_string)
            .collect::<Result<Vec<_>, _>>()?,
        false => otofu_text::check::report(score, &findings),
    };
    let mut text: String = lines.into_iter().map(|line| line + "\n").collect();
    let errors = findings
        .iter()
        .filter(|finding| finding.severity == Severity::Error)
        .count();
    let counted = |count: usize, what: &str| match count {
        1 => format!("1 {what}"),
        _ => format!("{count} {what}s"),
    };
    let hints = findings.len() - errors;
    if errors == 0 && !args.json {
        let summary = match hints {
            0 => "nothing wrong".to_string(),
            _ => counted(hints, "hint"),
        };
        text.push_str(&format!("{}: {summary}\n", args.input.display()));
    }
    // A reader that stops early, such as `head`, is no failure.
    if let Err(error) = std::io::stdout().write_all(text.as_bytes())
        && error.kind() != std::io::ErrorKind::BrokenPipe
    {
        return Err(error.into());
    }
    if errors == 0 {
        return Ok(());
    }
    let remedy = match problems.is_empty() {
        true => "",
        false => "; `otofu fix` puts right what it can of the structure",
    };
    // Not returned as an error, which would read as if `lint` had failed. Nor
    // is a closed stderr, as after `2>&1 | head`, a reason to panic.
    let _ = writeln!(
        std::io::stderr(),
        "{}: {}, {}{remedy}",
        args.input.display(),
        counted(errors, "error"),
        counted(hints, "hint"),
    );
    std::process::exit(1)
}

/// A structural problem in the shape of every other finding, placed in its bar
/// where it is inside one.
fn structure_finding(score: &Score, problem: &Problem) -> Finding {
    let message = problem.to_string().replace("\n  at ", " at ");
    let finding = Finding::error("structure", message);
    let (part, staff, measure) = match problem.at {
        Located::Measure {
            part,
            staff,
            measure,
        } => (part, staff, measure),
        Located::Chord(at)
        | Located::Rest(at)
        | Located::Note { event: at, .. }
        | Located::Grace { event: at, .. }
        | Located::GraceNote { event: at, .. } => (at.part, at.staff, at.measure),
        _ => return finding,
    };
    finding.at_bar(score, measure).on_staff(score, part, staff)
}

/// What `inspect --overlaps` finds, as hints that name bars.
fn overlap_findings(document: &Document, assets: Option<&Path>) -> Result<Vec<Finding>> {
    let score = &document.score;
    let options = &document.options;
    let assets = assets_dir(assets)?;
    let font = load_font(&assets)?;
    let mut fonts = FontLibrary::new();
    for text in text_fonts(&assets, &[], options.lyrics.family.as_deref()) {
        fonts.insert_text(text);
    }
    fonts.insert(load_font(&assets)?);
    let layout = engrave(score, &font, &fonts, options);
    let metrics = Metrics::with_lines(&font, &fonts, &options.lines);

    Ok(overlaps(&layout, &metrics)
        .into_iter()
        .map(|found| {
            let (class, label) = (found.a.0.name(), &found.a.1);
            let what = match &found.b {
                Some((other, other_label)) => format!(
                    "{class} \"{label}\" overlaps {} \"{other_label}\" by {:.2} spaces",
                    other.name(),
                    found.amount
                ),
                None => format!(
                    "{class} \"{label}\" stands {:.2} spaces past the right edge of its system",
                    found.amount
                ),
            };
            let finding = Finding::hint("overlap", format!("{what} on page {}", found.page));
            // The report counts staves and names bars as the page shows them,
            // and the layout says which those are in the score.
            let staff =
                &layout.pages[found.page - 1].systems[found.system - 1].staves[found.staff - 1];
            let finding = match staff
                .measures
                .iter()
                .find(|measure| measure.number == found.measure)
            {
                Some(measure) => finding.at_bar(score, measure.index),
                None => finding,
            };
            finding.on_staff(score, staff.part, staff.staff)
        })
        .collect())
}

fn fix(args: FixArgs) -> Result<()> {
    let output = match (&args.output, args.in_place) {
        (Some(_), true) => bail!("pass either --output or --in-place, not both"),
        (Some(output), false) => output.clone(),
        // First aid should not be able to destroy the only copy by accident.
        (None, false) => bail!(
            "pass --output to say where the repaired document goes, or --in-place to overwrite {}",
            args.input.display()
        ),
        (None, true) => args.input.clone(),
    };
    if let Some(output) = &args.output {
        require_document_name(output)?;
    }

    let Opened {
        mut document,
        origin,
    } = read_document(&args.input)?;
    let done = otofu_document::repair(&mut document.score);
    let closed = otofu_text::check::close_tuplets(&mut document.score);
    if done.is_empty() && closed.is_empty() {
        let errors = otofu_text::check(&document.score)
            .iter()
            .any(|finding| finding.severity == Severity::Error);
        let left = match errors {
            true => "; the errors `otofu lint` finds are not for `fix` to put right",
            false => "",
        };
        // With `--in-place` the file asked for is there all the same.
        let unwritten = match args.output {
            Some(_) => "; no file written",
            None => "",
        };
        println!(
            "{}: nothing to put right{left}{unwritten}",
            args.input.display()
        );
        return Ok(());
    }
    for repair in &done {
        println!("{repair}");
    }
    for line in &closed {
        println!("{line}");
    }
    std::fs::write(&output, document.to_file())
        .with_context(|| format!("failed to write {}", output.display()))?;
    if matches!(origin, Origin::Older { .. }) {
        eprintln!(
            "warning: {} is now format version {VERSION}; older versions of Otofu may not open it correctly",
            output.display()
        );
    }
    println!(
        "{}: {} repair(s) written to {}",
        args.input.display(),
        done.len() + closed.len(),
        output.display()
    );
    Ok(())
}

fn render(args: RenderArgs) -> Result<()> {
    let format = match args.format {
        Some(format) => format,
        None => format_from_extension(&args.output)?,
    };
    if format != Format::Png
        && let Some(flag) = args.png.given()
    {
        bail!("{flag} is for PNG output only");
    }

    let (document, _) = read_input(&args.input, &args.layout)?;
    let part = resolve_part(&document.score, args.part.as_deref(), &args.input)?;
    let options = engraved_options(&document, part, &args.layout);
    let score = &engraved_score(&document.score, part);
    let bars = args.png.bars(score);
    let assets = assets_dir(args.assets.as_deref())?;
    let font = load_font(&assets)?;

    // The fonts are gathered before the score is engraved: how wide a part
    // name sets decides how far the first system is indented, so the engraver
    // has to be able to measure text before it places any. The music font is
    // among them for the signs typed into text.
    let mut fonts = FontLibrary::new();
    for text in text_fonts(&assets, &args.text_font, options.lyrics.family.as_deref()) {
        fonts.insert_text(text);
    }
    fonts.insert(load_font(&assets)?);
    let mut layout = engrave(score, &font, &fonts, &options);
    let count = score.measure_count();
    let cuts = match bars {
        Some(bars) => {
            let metrics = Metrics::with_lines(&font, &fonts, &options.lines);
            png::cut(&mut layout, bars, count, &metrics)
        }
        None => png::pages(&layout, count),
    };
    let drawing = to_drawlist(&layout, &font);

    match format {
        Format::Pdf => {
            let pdf = otofu_render_pdf::render_with(
                &drawing,
                &fonts,
                otofu_render_pdf::PdfOptions {
                    colours: match args.print.for_screen {
                        true => otofu_render_pdf::Colours::ForScreen,
                        false => otofu_render_pdf::Colours::ForPrint,
                    },
                    bleed_mm: args.print.bleed.unwrap_or(0.0),
                    crop_marks: args.print.crop_marks,
                },
            )?;
            std::fs::write(&args.output, pdf)
                .with_context(|| format!("failed to write {}", args.output.display()))?;
            println!("{} ({} pages)", args.output.display(), drawing.pages.len());
        }
        Format::Svg => {
            // SVG has no multi-page container, so each page becomes its own
            // file once there is more than one.
            let pages = otofu_render_svg::render(&drawing, &fonts)?;
            for (index, svg) in pages.iter().enumerate() {
                let path = page_path(&args.output, index, pages.len());
                std::fs::write(&path, svg)
                    .with_context(|| format!("failed to write {}", path.display()))?;
                println!("{}", path.display());
            }
        }
        Format::Png => png::write(&args.png, score, &drawing, &fonts, cuts, &args.output)?,
    }
    Ok(())
}

/// The settings the layout flags ask for, which a render and a save both
/// need, folded on top of `source` — the page, margins, staff size, staff and
/// system distances and system breaks the input file itself declared, or
/// [`SourceLayout::default()`] where there is none (MIDI, or `otofu new`).
///
/// Precedence, field by field: an explicit flag first, then `source`, then
/// Otofu's own default.
fn layout_options(args: &LayoutArgs, source: &SourceLayout) -> EngraveOptions {
    let mut options = EngraveOptions::default();
    if args.no_source_layout {
        // The marks are in the score, so skipping the source layout does not
        // reach them.
        options.system.breaks = SystemBreaks::Own;
    } else {
        apply_source_layout(&mut options, source);
    }
    apply_layout_flags(&mut options, args);
    options
}

/// Sets the fields a flag names and leaves every other field as `options`
/// holds it, so that a saved document keeps the settings it was saved with.
fn apply_layout_flags(options: &mut EngraveOptions, args: &LayoutArgs) {
    if let Some(paper) = args.paper {
        options.page.size = paper.size();
    }
    if args.landscape {
        options.page.size = landscape(options.page.size);
    }
    if args.no_shrink {
        options.page.overflow = otofu_engrave::Overflow::Allow;
    }
    if let Some(margin) = args.margin {
        options.page.margins = otofu_engrave::Margins {
            top: margin,
            right: margin,
            bottom: margin,
            left: margin,
        };
        // One margin for every side leaves no mirrored pair to keep.
        options.page.even_left = None;
    }
    if let Some(staff_size) = args.staff_size {
        options.staff.space_mm = staff_size;
    }
    if let Some(limit) = args.systems_per_page {
        options.system.per_page = SystemsPerPage::AtMost(limit);
    }
    if args.justify_last {
        options.system.justify_last = true;
    }
    if args.equal_measures {
        options.system.measure_widths = MeasureWidthMode::Equal;
    }
    if let Some(least_gaps) = args.least_gaps {
        options.system.least_gaps = least_gaps;
    }
    if let Some(least_stretch) = args.least_stretch {
        options.system.least_stretch = least_stretch;
    }
    if let Some(hide_empty) = args.hide_empty_staves {
        options.system.hide_empty = hide_empty.into();
    }
    if let Some(breaks) = args.system_breaks {
        options.system.breaks = breaks.into();
    }
    if let Some(clearance) = args.clearance {
        options.spacing.clearance = clearance.into();
    }
}

/// The id of the part whose source id is `source_id`, which is how the command
/// line names a part. Fails naming every source id the score has.
fn part_id(score: &Score, source_id: &str, path: &Path) -> Result<Id> {
    match score.parts.iter().find(|part| part.source_id == source_id) {
        Some(part) => Ok(part.id),
        None => {
            let known: Vec<&str> = score
                .parts
                .iter()
                .map(|part| part.source_id.as_str())
                .collect();
            bail!(
                "no part {source_id} in {}; its parts are: {}",
                path.display(),
                known.join(", ")
            )
        }
    }
}

/// What `--part` names, if it was given.
fn resolve_part(score: &Score, source_id: Option<&str>, path: &Path) -> Result<Option<Id>> {
    source_id
        .map(|source_id| part_id(score, source_id, path))
        .transpose()
}

/// What a command engraves `document` with: the document's own settings, which
/// already carry the layout flags, or for one part the settings it is engraved
/// with on its own. The flags are applied again on top of those, so an explicit
/// flag beats a derived or a saved part setting alike.
fn engraved_options(document: &Document, part: Option<Id>, layout: &LayoutArgs) -> EngraveOptions {
    let Some(part) = part else {
        return document.options.clone();
    };
    let mut options = part_options(&document.options, &document.part_layouts, part);
    apply_layout_flags(&mut options, layout);
    options
}

/// What a command engraves of `score`: all of it, or for one part the score
/// with the marks for every player repeated on it.
fn engraved_score(score: &Score, part: Option<Id>) -> Cow<'_, Score> {
    match part {
        Some(part) => Cow::Owned(score.with_shared_marks(part)),
        None => Cow::Borrowed(score),
    }
}

/// Turns a page on its side, unless it already is one.
///
/// `PageSize::landscape` always swaps width and height, so calling it on a
/// page that is already wider than tall — a source file that was already
/// landscape — would turn it portrait. `--landscape` asks for the page to
/// come out wider than tall, not for it to always be swapped, so the swap
/// only happens when the page is still portrait.
fn landscape(size: PageSize) -> PageSize {
    if size.height_mm > size.width_mm {
        size.landscape()
    } else {
        size
    }
}

fn new(args: NewArgs) -> Result<()> {
    require_document_name(&args.output)?;
    let score = match &args.from {
        Some(script) => text::score_from(script)?,
        None => Score::blank(&Blank {
            key: Key::Fifths(args.fifths),
            time: parse_time(&args.time)?,
            measures: args.measures,
            ..Blank::of(args.instrument.into())
        }),
    };
    let mut options = layout_options(&args.layout, &SourceLayout::default());
    // Gathered rests are for a part on its own. In an empty score they would
    // also leave no bars to put a note into.
    options.rests.consolidate = false;
    let mut document = Document::new(score, options);
    drop_ignored_breaks(&mut document);
    std::fs::write(&args.output, document.to_file())
        .with_context(|| format!("failed to write {}", args.output.display()))?;
    println!(
        "{} ({} measures)",
        args.output.display(),
        document.score.measure_count()
    );
    Ok(())
}

/// A time signature written the way it is printed, `6/8`.
fn parse_time(written: &str) -> Result<TimeSignature> {
    let (beats, unit) = written
        .split_once('/')
        .with_context(|| format!("{written} is not a time signature; write it as 4/4"))?;
    let beats = beats.trim().parse()?;
    let unit = unit.trim().parse()?;
    if beats == 0 || unit == 0 {
        bail!("{written} is not a time signature; neither half of one can be zero");
    }
    Ok(TimeSignature::new(beats, unit))
}

/// Reads a score from a file in any format this build reads, found by the
/// file's extension, along with the page, margins and staff size the file
/// itself declares.
///
/// A format that states no layout (MIDI) comes back with
/// [`SourceLayout::default()`]. MIDI is read with the importer's own defaults:
/// there is no way yet for the command line to choose Tracks/Channels Become
/// Staves or override the file's key or time signature.
fn read_score(path: &Path) -> Result<(Score, SourceLayout)> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    let Some(format) = otofu_formats::reader(extension) else {
        let readable = otofu_formats::all()
            .iter()
            .flat_map(|format| format.reads())
            .map(|extension| format!(".{extension}"))
            .collect::<Vec<_>>()
            .join(", ");
        bail!("no format in this build reads .{extension} files; it reads: {readable}");
    };
    let imported = format
        .read(&std::fs::read(path)?)
        .map_err(anyhow::Error::from_boxed)?;
    Ok((imported.score, imported.layout))
}

fn is_document(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("otofu"))
}

/// Refuses to write a document under a name that says it is something else,
/// which nothing would then open.
fn require_document_name(output: &Path) -> Result<()> {
    if !is_document(output) {
        bail!(
            "{}: this writes a .otofu document, so name it {}; `otofu render` makes a PDF, SVG \
             or PNG of one, `otofu export` the other formats",
            output.display(),
            output.with_extension("otofu").display()
        );
    }
    Ok(())
}

/// Reads what a command works on: a saved document with its own settings, or
/// a file in any other format with the settings the layout flags make of what
/// the file declares. The layout flags change a document only where they name
/// a field; `--no-source-layout` has nothing to ignore in one.
///
/// The [`SourceLayout`] is what the file declared, or what the document's
/// settings would write as one.
fn read_input(path: &Path, layout: &LayoutArgs) -> Result<(Document, SourceLayout)> {
    if is_document(path) {
        let bytes =
            std::fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
        let opened = Document::file_text(&bytes)
            .and_then(|json| Document::open(&json))
            .with_context(|| format!("failed to open {}", path.display()))?;
        warn_if_newer(path, opened.origin);
        let mut document = opened.document;
        // Taken before the flags, as a file's declared layout is, so that
        // `inspect` reports what the input holds rather than what it would be
        // engraved with.
        let source = source_layout_of(&document.options);
        apply_layout_flags(&mut document.options, layout);
        Ok((document, source))
    } else {
        let (mut score, source) =
            read_score(path).with_context(|| format!("failed to read {}", path.display()))?;
        let mut options = layout_options(layout, &source);
        if layout.no_source_layout {
            // Unlike the lyric size, a words size and a page's staff size live
            // in the score, so skipping the source layout does not reach them.
            for measure in score
                .parts
                .iter_mut()
                .flat_map(|part| &mut part.staves)
                .flat_map(|staff| &mut staff.measures)
            {
                measure.staff_size = None;
                for direction in measure
                    .voices
                    .iter_mut()
                    .flat_map(|voice| &mut voice.events)
                    .flat_map(|event| event.directions_mut())
                {
                    if let DirectionKind::Words { size, .. } = &mut direction.kind {
                        *size = None;
                    }
                }
            }
        }
        if source.states_pages && options.system.breaks != SystemBreaks::Own {
            options.page.source_pages = source_pages(&score);
        }
        Ok((Document::new(score, options), source))
    }
}

/// Makes `document` one that may be saved. Only a render has a use for `Own`,
/// so the marks it would ignore are taken off the score instead.
fn drop_ignored_breaks(document: &mut Document) {
    if document.options.system.breaks != SystemBreaks::Own {
        return;
    }
    for measure in document
        .score
        .parts
        .iter_mut()
        .flat_map(|part| &mut part.staves)
        .flat_map(|staff| &mut staff.measures)
    {
        measure.system_break = None;
        measure.staff_size = None;
    }
    document.options.system.breaks = SystemBreaks::Written;
    document.options.page.source_pages = None;
}

fn save(args: SaveArgs) -> Result<()> {
    require_document_name(&args.output)?;
    let (mut document, _) = read_input(&args.input, &args.layout)?;
    drop_ignored_breaks(&mut document);
    std::fs::write(&args.output, document.to_file())
        .with_context(|| format!("failed to write {}", args.output.display()))?;
    println!(
        "{} ({} measures)",
        args.output.display(),
        document.score.measure_count()
    );
    Ok(())
}

fn export(args: ExportArgs) -> Result<()> {
    let extension = args
        .output
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    if extension.eq_ignore_ascii_case("otofu") {
        bail!("write .otofu with `otofu save`");
    }
    let Some(format) = otofu_formats::writer(extension) else {
        let writable = otofu_formats::all()
            .iter()
            .flat_map(|format| format.writes())
            .map(|extension| format!(".{extension}"))
            .collect::<Vec<_>>()
            .join(", ");
        bail!("no format in this build writes .{extension} files; it writes: {writable}");
    };

    let (document, _) = read_input(&args.input, &args.layout)?;
    let part = resolve_part(&document.score, args.part.as_deref(), &args.input)?;
    let score = match part {
        Some(part) => document
            .score
            .part_alone(part)
            .expect("the id was resolved from this score"),
        None => document.score.clone(),
    };
    let options = engraved_options(&document, part, &args.layout);
    let bytes = format
        .write(&score, &source_layout_of(&options), extension)
        .map_err(anyhow::Error::from_boxed)?;
    std::fs::write(&args.output, bytes)
        .with_context(|| format!("failed to write {}", args.output.display()))?;
    println!(
        "{} ({} measures)",
        args.output.display(),
        score.measure_count()
    );
    Ok(())
}

fn inspect(args: InspectArgs) -> Result<()> {
    let (document, source) = read_input(&args.input, &args.layout)?;
    let score = &document.score;
    let part = resolve_part(score, args.part.as_deref(), &args.input)?;
    // The overlap report is read by tools, so nothing else goes before it.
    if args.overlaps {
        let options = engraved_options(&document, part, &args.layout);
        return print_overlaps(&engraved_score(score, part), &options, &args);
    }
    if let Some(title) = &score.info.title {
        println!("title    {title}");
    }
    if let Some(composer) = &score.info.composer {
        println!("composer {composer}");
    }
    println!("measures {}", score.measure_count());
    for part in &score.parts {
        let name = part.name.as_deref().unwrap_or("(unnamed)");
        println!(
            "part     {} {name} ({} staves)",
            part.source_id,
            part.staves.len()
        );
    }
    if let Some(page) = source.page {
        println!("page     {:.1} x {:.1} mm", page.width_mm, page.height_mm);
    }
    if let Some(margins) = source.margins {
        println!(
            "margins  {:.1} {:.1} {:.1} {:.1} mm (top right bottom left)",
            margins.top, margins.right, margins.bottom, margins.left
        );
    }
    if let Some(space_mm) = source.staff_space_mm {
        println!("staff    {space_mm:.4} mm space");
    }
    if args.widths {
        let options = engraved_options(&document, part, &args.layout);
        print_widths(&engraved_score(score, part), &options, &args)?;
    }
    Ok(())
}

/// The music font and the text fonts `--widths` and `--overlaps` engrave
/// with, gathered as `render` does.
fn inspect_fonts(options: &EngraveOptions, args: &InspectArgs) -> Result<(SmuflFont, FontLibrary)> {
    let assets = assets_dir(args.assets.as_deref())?;
    let font = load_font(&assets)?;
    let mut fonts = FontLibrary::new();
    for text in text_fonts(&assets, &args.text_font, options.lyrics.family.as_deref()) {
        fonts.insert_text(text);
    }
    fonts.insert(load_font(&assets)?);
    Ok((font, fonts))
}

/// One line per overlap or mark past the edge that
/// `otofu_engrave::overlap::overlaps` finds, then a line counting them.
fn print_overlaps(score: &Score, options: &EngraveOptions, args: &InspectArgs) -> Result<()> {
    let (font, fonts) = inspect_fonts(options, args)?;
    let layout = engrave(score, &font, &fonts, options);
    let metrics = Metrics::with_lines(&font, &fonts, &options.lines);
    let findings = overlaps(&layout, &metrics);
    let count = |kind| {
        findings
            .iter()
            .filter(|finding| finding.kind == kind)
            .count()
    };
    for finding in &findings {
        let (b_class, b_label) = match &finding.b {
            Some((class, label)) => (class.name(), label.as_str()),
            None => ("-", "-"),
        };
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.2}",
            finding.kind.name(),
            finding.page,
            finding.system,
            finding.staff,
            finding.measure,
            finding.a.0.name(),
            finding.a.1,
            b_class,
            b_label,
            finding.amount
        );
    }
    println!(
        "summary\trow {}\tbeyond {}\tother {}",
        count(FindingKind::Row),
        count(FindingKind::Beyond),
        count(FindingKind::Other)
    );
    Ok(())
}

/// One line per system and one per measure of `otofu_engrave::spacing_report`,
/// plus the per-duration totals its measures add up to across the score.
fn print_widths(score: &Score, options: &EngraveOptions, args: &InspectArgs) -> Result<()> {
    let (font, fonts) = inspect_fonts(options, args)?;
    let report = otofu_engrave::spacing_report(score, &font, &fonts, options);

    let mut totals: std::collections::BTreeMap<(i64, i64), (f32, f32)> =
        std::collections::BTreeMap::new();
    for system in &report.systems {
        println!(
            "system   bars {}-{} available {:.2} indent {:.2} factor {:.4}",
            system.measures.start + 1,
            system.measures.end,
            system.available,
            system.indent,
            system.stretch
        );
        for measure in &system.measures_detail {
            let ideal: f32 = measure.steps.iter().map(|step| step.ideal).sum();
            let grace_room: f32 = measure.steps.iter().map(|step| step.grace_room).sum();
            let floor_excess: f32 = measure.steps.iter().map(|step| step.floor_excess).sum();
            let top = measure
                .steps
                .iter()
                .max_by(|a, b| a.floor_excess.total_cmp(&b.floor_excess))
                .filter(|step| step.floor_excess > 0.0)
                .and_then(|step| step.floor_source);
            println!(
                "measure  {:<5} prefix {:.2} suffix {:.2} content {:.2} ideal {:.2} grace {:.2} floor {:.2} top {}",
                measure.number,
                measure.prefix,
                measure.suffix,
                measure.content,
                ideal,
                grace_room,
                floor_excess,
                floor_source_label(top)
            );
            for step in &measure.steps {
                let key = (*step.duration.numer(), *step.duration.denom());
                let entry = totals.entry(key).or_insert((0.0, 0.0));
                entry.0 += step.ideal;
                entry.1 += step.floor_excess;
            }
        }
    }
    println!("duration totals (ideal / floor excess, summed over the score):");
    for ((numer, denom), (ideal, floor_excess)) in totals {
        println!("  {numer}/{denom}: ideal {ideal:.2} floor {floor_excess:.2}");
    }
    Ok(())
}

/// What set an ink floor, in the form `inspect --widths` prints it.
fn floor_source_label(source: Option<otofu_engrave::FloorSource>) -> String {
    match source {
        None => "-".to_string(),
        Some(otofu_engrave::FloorSource::Staff { part, staff }) => {
            format!("staff part {part} staff {staff}")
        }
        Some(otofu_engrave::FloorSource::Lyric { part, staff }) => {
            format!("lyric part {part} staff {staff}")
        }
    }
}

fn format_from_extension(path: &Path) -> Result<Format> {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some(extension) if extension.eq_ignore_ascii_case("pdf") => Ok(Format::Pdf),
        Some(extension) if extension.eq_ignore_ascii_case("svg") => Ok(Format::Svg),
        Some(extension) if extension.eq_ignore_ascii_case("png") => Ok(Format::Png),
        _ => bail!(
            "cannot tell the output format from {}; pass --format",
            path.display()
        ),
    }
}

fn assets_dir(assets: Option<&Path>) -> Result<PathBuf> {
    match assets {
        Some(dir) => Ok(dir.to_path_buf()),
        None => otofu_font::assets_dir()
            .context("no font assets found; run scripts/fetch-assets.sh or pass --assets"),
    }
}

fn load_font(assets: &Path) -> Result<SmuflFont> {
    SmuflFont::load_bravura(assets)
        .with_context(|| format!("failed to load Bravura from {}", assets.display()))
}

/// Loads the text fonts from the asset directory, in the order asked for.
///
/// The defaults are only a suggestion, so a missing one is not mentioned; but
/// a family the caller named and did not get is worth saying, or the score
/// comes out in a face they never asked for.
fn text_fonts(assets: &Path, wanted: &[String], lyric_family: Option<&str>) -> Vec<TextFont> {
    let asked = !wanted.is_empty();
    let wanted: Vec<&str> = match asked {
        true => wanted.iter().map(String::as_str).collect(),
        false => otofu_font::DEFAULT_TEXT_FAMILIES.to_vec(),
    };
    let (faces, missing) =
        otofu_font::choose_text_faces(otofu_font::text_fonts_in(assets), &wanted, lyric_family);
    if asked {
        for family in missing {
            eprintln!("no font named {family} in {}", assets.display());
        }
    }
    faces
}

/// Numbers the output file when a score needs more than one page.
fn page_path(output: &Path, index: usize, total: usize) -> PathBuf {
    if total <= 1 {
        return output.to_path_buf();
    }
    let stem = output
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("page");
    let extension = output
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("svg");
    output.with_file_name(format!("{stem}-{}.{extension}", index + 1))
}

#[cfg(test)]
mod tests {
    use otofu_format::{SourceDistances, SourceMargins, SourcePage};

    use super::*;

    fn letter_source() -> SourceLayout {
        SourceLayout {
            page: Some(SourcePage {
                width_mm: 215.9,
                height_mm: 279.4,
            }),
            margins: Some(SourceMargins {
                top: 12.7,
                right: 12.7,
                bottom: 12.7,
                left: 12.7,
            }),
            staff_space_mm: Some(1.5875),
            lyric_size_pt: None,
            distances: SourceDistances {
                system: Some(10.0),
                staff: Some(7.0),
                part: Some(8.0),
                top_system: None,
            },
            system_breaks: false,
            states_pages: false,
            first_system_indent: None,
            lyric_baselines: Vec::new(),
            lyric_verse_gap: None,
            lyric_family: Some("Times New Roman".into()),
            lines: Default::default(),
            grace_size: None,
            staff_scale: None,
            measure_numbers: None,
            even_margins: None,
        }
    }

    #[test]
    fn source_only_gives_the_source_values() {
        let options = layout_options(&LayoutArgs::default(), &letter_source());
        assert_eq!(options.page.size, PageSize::LETTER);
        assert_eq!(options.page.margins.top, 12.7);
        assert_eq!(options.page.margins.right, 12.7);
        assert_eq!(options.page.margins.bottom, 12.7);
        assert_eq!(options.page.margins.left, 12.7);
        assert_eq!(options.staff.space_mm, 1.5875);
        assert_eq!(options.system.gap, 10.0);
        assert_eq!(options.system.staff_gap, 7.0);
        assert_eq!(options.system.part_gap, 8.0);
        assert_eq!(options.lyrics.family.as_deref(), Some("Times New Roman"));
    }

    #[test]
    fn staff_size_flag_beats_the_source() {
        let args = LayoutArgs {
            staff_size: Some(2.0),
            ..Default::default()
        };
        let options = layout_options(&args, &letter_source());
        assert_eq!(options.staff.space_mm, 2.0);
    }

    #[test]
    fn paper_flag_beats_the_source_page_but_not_its_margins() {
        let args = LayoutArgs {
            paper: Some(Paper::A4),
            ..Default::default()
        };
        let options = layout_options(&args, &letter_source());
        assert_eq!(options.page.size, PageSize::A4);
        assert_eq!(options.page.margins.top, 12.7);
    }

    #[test]
    fn a_margin_flag_clears_mirrored_margins() {
        let source = SourceLayout {
            even_margins: Some(SourceMargins {
                top: 12.7,
                right: 20.0,
                bottom: 12.7,
                left: 5.4,
            }),
            ..letter_source()
        };
        let options = layout_options(&LayoutArgs::default(), &source);
        assert_eq!(options.page.even_left, Some(5.4));

        let args = LayoutArgs {
            margin: Some(10.0),
            ..Default::default()
        };
        let options = layout_options(&args, &source);
        assert_eq!(options.page.even_left, None);
    }

    #[test]
    fn no_source_layout_flag_matches_an_empty_source() {
        let args = LayoutArgs {
            no_source_layout: true,
            ..Default::default()
        };
        let with_flag = layout_options(&args, &letter_source());
        let mut without_source = layout_options(&LayoutArgs::default(), &SourceLayout::default());
        // An empty source states no marks, but the flag must ignore the score's.
        without_source.system.breaks = SystemBreaks::Own;
        assert_eq!(with_flag, without_source);
    }

    #[test]
    fn landscape_flag_orients_a_portrait_source_page() {
        let args = LayoutArgs {
            landscape: true,
            ..Default::default()
        };
        let options = layout_options(&args, &letter_source());
        assert!(options.page.size.width_mm > options.page.size.height_mm);
    }

    #[test]
    fn hide_empty_staves_defaults_to_as_source() {
        let options = layout_options(&LayoutArgs::default(), &letter_source());
        assert_eq!(options.system.hide_empty, HideEmptyStaves::AsSource);
    }

    #[test]
    fn hide_empty_staves_flag_beats_the_default() {
        let args = LayoutArgs {
            hide_empty_staves: Some(HideEmptyStavesArg::Always),
            ..Default::default()
        };
        let options = layout_options(&args, &letter_source());
        assert_eq!(options.system.hide_empty, HideEmptyStaves::Always);
    }

    #[test]
    fn clearance_defaults_to_per_staff() {
        let options = layout_options(&LayoutArgs::default(), &letter_source());
        assert_eq!(options.spacing.clearance, Clearance::PerStaff);
    }

    #[test]
    fn clearance_flag_beats_the_default() {
        let args = LayoutArgs {
            clearance: Some(ClearanceArg::AllStaves),
            ..Default::default()
        };
        let options = layout_options(&args, &letter_source());
        assert_eq!(options.spacing.clearance, Clearance::AllStaves);
    }

    #[test]
    fn system_breaks_defaults_to_written_without_source_breaks() {
        let options = layout_options(&LayoutArgs::default(), &letter_source());
        assert_eq!(options.system.breaks, SystemBreaks::Written);
    }

    #[test]
    fn no_source_layout_flag_keeps_own_breaks_even_with_source_breaks() {
        let source = SourceLayout {
            system_breaks: true,
            ..letter_source()
        };
        let args = LayoutArgs {
            no_source_layout: true,
            ..Default::default()
        };
        let options = layout_options(&args, &source);
        assert_eq!(options.system.breaks, SystemBreaks::Own);
    }

    #[test]
    fn system_breaks_flag_beats_the_default() {
        let args = LayoutArgs {
            no_source_layout: true,
            system_breaks: Some(SystemBreaksArg::Written),
            ..Default::default()
        };
        let options = layout_options(&args, &letter_source());
        assert_eq!(options.system.breaks, SystemBreaks::Written);
    }

    #[test]
    fn system_breaks_flag_beats_a_source_with_breaks_of_its_own() {
        let source = SourceLayout {
            system_breaks: true,
            ..letter_source()
        };
        let args = LayoutArgs {
            system_breaks: Some(SystemBreaksArg::Own),
            ..Default::default()
        };
        let options = layout_options(&args, &source);
        assert_eq!(options.system.breaks, SystemBreaks::Own);
    }

    #[test]
    fn least_gaps_parses_four_values() {
        assert_eq!(
            parse_least_gaps("4,6,7,8"),
            Ok(GapFloors {
                staff: 4.0,
                part: 6.0,
                group: 7.0,
                system: 8.0,
            })
        );
    }

    #[test]
    fn least_gaps_refuses_three_values_or_a_negative_one() {
        assert!(parse_least_gaps("4,6,7").is_err());
        assert!(parse_least_gaps("4,6,7,8,9").is_err());
        assert!(parse_least_gaps("-1,6,7,8").is_err());
        assert!(parse_least_gaps("a,b,c,d").is_err());
        assert!(parse_least_gaps("4,6,inf,8").is_err());
        assert!(parse_least_gaps("4,6,NaN,8").is_err());
    }

    #[test]
    fn least_gaps_flag_beats_the_default() {
        let floors = GapFloors {
            staff: 3.0,
            part: 4.0,
            group: 5.0,
            system: 6.0,
        };
        let args = LayoutArgs {
            least_gaps: Some(floors),
            ..Default::default()
        };
        let options = layout_options(&args, &letter_source());
        assert_eq!(options.system.least_gaps, floors);
    }
}
