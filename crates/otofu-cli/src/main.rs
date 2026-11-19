//! Command line front end for the Otofu engraver.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use otofu_document::{Document, Opened, Origin, VERSION, apply_source_layout};
use otofu_drawlist::PageSize;
use otofu_engrave::{
    Clearance, EngraveOptions, GapFloors, HideEmptyStaves, MeasureWidthMode, SystemBreaks,
    SystemStyle, SystemsPerPage, engrave, to_drawlist,
};
use otofu_font::{FontLibrary, SmuflFont, TextFont};
use otofu_format::SourceLayout;
use otofu_model::{Blank, Instrument, Key, Score, TimeSignature};

#[derive(Debug, Parser)]
#[command(name = "otofu", version, about = "Engrave music notation")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Engrave a MusicXML or MIDI file to PDF or SVG.
    Render(RenderArgs),
    /// Report what Otofu reads from a MusicXML or MIDI file, without
    /// engraving it.
    Inspect(InspectArgs),
    /// Write an empty Otofu document to start writing music in.
    ///
    /// Every bar of it rests. A note entered into one takes the rest's time,
    /// and what is left of the silence is written again around it.
    New(NewArgs),
    /// Read a MusicXML file and write it as an Otofu document.
    ///
    /// The document is what the engine opens: the score and the settings it is
    /// engraved with, in one file. `render` engraves a MusicXML file and
    /// forgets it; this is how one becomes something that can be edited.
    Save(SaveArgs),
    /// Report everything structurally wrong with a saved document.
    ///
    /// Exits with a failure when anything is wrong, so a script can lean on
    /// it. What it checks is structure — ids, and curves ending on something
    /// of the right sort — and never whether the music is what was meant.
    Lint(LintArgs),
    /// Put right what `lint` found, as far as it can be put right.
    ///
    /// First aid rather than repair: it gives ids to things that have none,
    /// stops two things sharing one, and drops a curve with nowhere to hang.
    /// Anything that would need music invented is left alone and still
    /// reported.
    Fix(FixArgs),
}

#[derive(Debug, Args)]
struct RenderArgs {
    /// A file in any format this build reads, to engrave.
    input: PathBuf,
    /// Output file. The format is taken from its extension unless
    /// `--format` says otherwise.
    #[arg(short, long)]
    output: PathBuf,
    #[arg(short, long, value_enum)]
    format: Option<Format>,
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
    /// A file in any format this build reads.
    input: PathBuf,
    /// Print how the engraver spent each system's and measure's width,
    /// for comparing a layout against another program's.
    #[arg(long)]
    widths: bool,
    #[command(flatten)]
    layout: LayoutArgs,
    /// Directory holding the font assets; defaults to the usual locations
    /// relative to the working directory and the executable. Only read with
    /// `--widths`, which has to engrave the score to measure it.
    #[arg(long)]
    assets: Option<PathBuf>,
    /// Family to set titles, part names and instructions in; see `render`.
    /// Only read with `--widths`.
    #[arg(long, value_name = "FAMILY")]
    text_font: Vec<String>,
}

#[derive(Debug, Args)]
struct NewArgs {
    /// Where to write the document.
    #[arg(short, long)]
    output: PathBuf,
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
            Staves::Treble => Self::Treble,
            Staves::Bass => Self::Bass,
        }
    }
}

#[derive(Debug, Args)]
struct SaveArgs {
    /// A file in any format this build reads.
    input: PathBuf,
    /// Where to write the document.
    #[arg(short, long)]
    output: PathBuf,
    #[command(flatten)]
    layout: LayoutArgs,
}

#[derive(Debug, Args)]
struct LintArgs {
    /// Saved document to check.
    input: PathBuf,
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

#[derive(Debug, Default, Args)]
struct LayoutArgs {
    /// Paper to engrave on. The default is the input file's own page size, if
    /// it states one, else A4.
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
    /// staff and system distances, line widths, grace-note size and system
    /// breaks the input file declares, and use Otofu's own defaults for
    /// whatever no flag sets.
    #[arg(long)]
    no_source_layout: bool,
    /// What ink one column has to clear: `per-staff` (the default) clears
    /// each staff, and each lyric line, only against its own earlier ink;
    /// `all-staves` pools every staff's and lyric line's ink into one floor
    /// per column.
    #[arg(long, value_enum)]
    clearance: Option<ClearanceArg>,
    /// Where systems break: `own` fills each system with as many measures as
    /// fit; `as-source` starts a system wherever the input file did,
    /// splitting a source system further if it does not fit the line. The
    /// default is `as-source` when the input file carries breaks of its own
    /// (unless `--no-source-layout` is given), otherwise `own`.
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
    AsSource,
}

impl From<SystemBreaksArg> for SystemBreaks {
    fn from(arg: SystemBreaksArg) -> Self {
        match arg {
            SystemBreaksArg::Own => Self::Own,
            SystemBreaksArg::AsSource => Self::AsSource,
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
        Command::Lint(args) => lint(args),
        Command::Fix(args) => fix(args),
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
    let json = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let opened = Document::read(&json)?;
    if let Origin::Newer { version } = opened.origin {
        eprintln!(
            "warning: {} is format version {version}, newer than this build's {VERSION}; what this build could not read was left out, so it may not be read correctly",
            path.display()
        );
    }
    Ok(opened)
}

fn lint(args: LintArgs) -> Result<()> {
    let document = read_document(&args.input)?.document;
    let problems = otofu_document::lint(&document.score);
    if problems.is_empty() {
        println!("{}: nothing wrong", args.input.display());
        return Ok(());
    }
    for problem in &problems {
        println!("{problem}");
    }
    bail!(
        "{}: {} problem(s); `otofu fix` puts right what it can",
        args.input.display(),
        problems.len()
    )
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

    let Opened {
        mut document,
        origin,
    } = read_document(&args.input)?;
    let done = otofu_document::repair(&mut document.score);
    if done.is_empty() {
        println!("{}: nothing to put right", args.input.display());
        return Ok(());
    }
    for repair in &done {
        println!("{repair}");
    }
    std::fs::write(&output, document.to_json())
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
        done.len(),
        output.display()
    );
    Ok(())
}

fn render(args: RenderArgs) -> Result<()> {
    let format = match args.format {
        Some(format) => format,
        None => format_from_extension(&args.output)?,
    };

    let (score, source) = read_score(&args.input)
        .with_context(|| format!("failed to read {}", args.input.display()))?;
    let assets = assets_dir(args.assets.as_deref())?;
    let font = load_font(&assets)?;

    let options = layout_options(&args.layout, &source);

    // The fonts are gathered before the score is engraved: how wide a part
    // name sets decides how far the first system is indented, so the engraver
    // has to be able to measure text before it places any.
    let mut fonts = FontLibrary::new();
    for text in text_fonts(&assets, &args.text_font, options.lyrics.family.as_deref()) {
        fonts.insert_text(text);
    }
    let layout = engrave(&score, &font, &fonts, &options);
    let drawing = to_drawlist(&layout, &font);
    fonts.insert(font);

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
    let defaults = EngraveOptions::default();
    let mut options = EngraveOptions::default();
    if !args.no_source_layout {
        apply_source_layout(&mut options, source);
    }

    if let Some(paper) = args.paper {
        options.page.size = paper.size();
    }
    if args.landscape {
        options.page.size = landscape(options.page.size);
    }
    options.page.overflow = if args.no_shrink {
        otofu_engrave::Overflow::Allow
    } else {
        defaults.page.overflow
    };
    if let Some(margin) = args.margin {
        options.page.margins = otofu_engrave::Margins {
            top: margin,
            right: margin,
            bottom: margin,
            left: margin,
        };
    }
    if let Some(staff_size) = args.staff_size {
        options.staff.space_mm = staff_size;
    }
    // Fields no flag sets keep what the source fold above put there.
    options.system = SystemStyle {
        per_page: match args.systems_per_page {
            Some(limit) => SystemsPerPage::AtMost(limit),
            None => defaults.system.per_page,
        },
        justify_last: args.justify_last,
        measure_widths: if args.equal_measures {
            MeasureWidthMode::Equal
        } else {
            MeasureWidthMode::Proportional
        },
        least_gaps: args.least_gaps.unwrap_or(defaults.system.least_gaps),
        least_stretch: args.least_stretch.unwrap_or(defaults.system.least_stretch),
        hide_empty: args
            .hide_empty_staves
            .map(HideEmptyStaves::from)
            .unwrap_or(defaults.system.hide_empty),
        breaks: args
            .system_breaks
            .map(SystemBreaks::from)
            .unwrap_or(options.system.breaks),
        ..options.system
    };
    options.spacing.clearance = args
        .clearance
        .map(Clearance::from)
        .unwrap_or(defaults.spacing.clearance);
    options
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
    let score = Score::blank(&Blank {
        key: Key::Fifths(args.fifths),
        time: parse_time(&args.time)?,
        measures: args.measures,
        ..Blank::of(args.instrument.into())
    });
    let mut options = layout_options(&args.layout, &SourceLayout::default());
    // Every bar of it rests, so consolidating would write one long bar with a
    // count over it and no measures to put a note into.
    options.rests.consolidate = false;
    let document = Document::new(score, options);
    std::fs::write(&args.output, document.to_json())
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

fn save(args: SaveArgs) -> Result<()> {
    let (score, source) = read_score(&args.input)
        .with_context(|| format!("failed to read {}", args.input.display()))?;
    let document = Document::new(score, layout_options(&args.layout, &source));
    std::fs::write(&args.output, document.to_json())
        .with_context(|| format!("failed to write {}", args.output.display()))?;
    println!(
        "{} ({} measures)",
        args.output.display(),
        document.score.measure_count()
    );
    Ok(())
}

fn inspect(args: InspectArgs) -> Result<()> {
    let (score, source) = read_score(&args.input)
        .with_context(|| format!("failed to read {}", args.input.display()))?;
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
        print_widths(&score, &source, &args)?;
    }
    Ok(())
}

/// One line per system and one per measure of `otofu_engrave::spacing_report`,
/// plus the per-duration totals its measures add up to across the score.
fn print_widths(score: &Score, source: &SourceLayout, args: &InspectArgs) -> Result<()> {
    let assets = assets_dir(args.assets.as_deref())?;
    let font = load_font(&assets)?;
    let options = layout_options(&args.layout, source);
    let mut fonts = FontLibrary::new();
    for text in text_fonts(&assets, &args.text_font, options.lyrics.family.as_deref()) {
        fonts.insert_text(text);
    }
    let report = otofu_engrave::spacing_report(score, &font, &fonts, &options);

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
        _ => bail!(
            "cannot tell the output format from {}; pass --format",
            path.display()
        ),
    }
}

/// The families a score is set in when the caller names none.
///
/// A serif, as a score conventionally is, and the Japanese face designed
/// alongside it, so that a line mixing the two scripts holds together. Both
/// are optional — a document whose text is plain ASCII needs neither.
const DEFAULT_TEXT_FONTS: [&str; 2] = ["Source Serif 4", "Source Han Serif JP"];

/// The weight a face has to be to stand for its family.
const REGULAR_WEIGHT: u16 = 400;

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

/// Picks the text fonts out of the asset directory, in the order asked for.
///
/// A family that is not there is passed over rather than reported: text fonts
/// are not shipped with Otofu, and a score whose text is plain ASCII sets
/// perfectly well without them.
///
/// `lyric_family` is the family the source sets its lyrics in. Its faces go
/// after the document's, so that titles and the like keep the document's own
/// fonts while the engraver can still put a lyric run in this family first.
/// A family that is not there is skipped without a word: it is the source's
/// choice, not the caller's.
fn text_fonts(assets: &Path, wanted: &[String], lyric_family: Option<&str>) -> Vec<TextFont> {
    let mut available = otofu_font::text_fonts_in(assets);
    let asked = !wanted.is_empty();
    let wanted: Vec<&str> = match asked {
        true => wanted.iter().map(String::as_str).collect(),
        false => DEFAULT_TEXT_FONTS.to_vec(),
    };
    let mut chosen = Vec::new();
    for family in wanted {
        // Every face of a family comes along, since which cut a run wants is
        // decided where it is drawn. They all report the same family name, so
        // the upright regular is put first: that is what a run gets when the
        // cut it asked for is not among them.
        let mut faces = take_family(&mut available, |font| {
            font.family().eq_ignore_ascii_case(family)
        });
        // Silence for the defaults, which are only a suggestion; but a family
        // the caller named and did not get is worth saying, or the score comes
        // out in a face they never asked for.
        if faces.is_empty() && asked {
            eprintln!("no font named {family} in {}", assets.display());
        }
        chosen.append(&mut faces);
    }
    // A lyric family the document stack already holds is found there, so it
    // is not loaded a second time.
    if let Some(family) = lyric_family
        && !chosen.iter().any(|font| font.answers_to(family))
    {
        chosen.extend(take_family(&mut available, |font| font.answers_to(family)));
    }
    chosen
}

/// Removes the faces `matches` accepts from `available`, upright regular first.
fn take_family(
    available: &mut Vec<TextFont>,
    matches: impl Fn(&TextFont) -> bool,
) -> Vec<TextFont> {
    let mut faces: Vec<TextFont> = Vec::new();
    let mut index = 0;
    while index < available.len() {
        if matches(&available[index]) {
            faces.push(available.remove(index));
        } else {
            index += 1;
        }
    }
    faces.sort_by_key(|font| (font.is_italic(), font.weight().abs_diff(REGULAR_WEIGHT)));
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
            },
            system_breaks: false,
            first_system_indent: None,
            lyric_baseline: None,
            lyric_verse_gap: None,
            lyric_family: Some("Times New Roman".into()),
            lines: Default::default(),
            grace_size: None,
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

    /// The Grotesk family's name, read from its upright face rather than
    /// written out here.
    fn grotesk_family(assets: &Path) -> Option<String> {
        TextFont::load(&assets.join("OverusedGrotesk-Roman.otf"))
            .ok()
            .map(|font| font.family().to_owned())
    }

    fn families(fonts: &[TextFont]) -> Vec<(String, bool, u16)> {
        fonts
            .iter()
            .map(|font| (font.family().to_owned(), font.is_italic(), font.weight()))
            .collect()
    }

    #[test]
    fn the_lyric_family_is_loaded_after_the_document_fonts() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no font assets; run scripts/fetch-assets.sh");
            return;
        };
        let Some(grotesk) = grotesk_family(&assets) else {
            eprintln!("skipping: no Overused Grotesk in the assets");
            return;
        };

        let stack = text_fonts(&assets, &[], None);
        let with_lyrics = text_fonts(&assets, &[], Some(&grotesk));
        assert!(
            with_lyrics.len() > stack.len(),
            "the lyric faces must come along"
        );
        assert_eq!(families(&with_lyrics[..stack.len()]), families(&stack));

        let added = &with_lyrics[stack.len()..];
        assert!(added.iter().all(|font| font.answers_to(&grotesk)));
        let first = &added[0];
        assert!(!first.is_italic());
        assert!(
            added.iter().all(
                |font| first.weight().abs_diff(400) <= font.weight().abs_diff(400)
                    || font.is_italic()
            ),
            "the regular face must come first"
        );
    }

    #[test]
    fn an_absent_lyric_family_loads_nothing_more() {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no font assets; run scripts/fetch-assets.sh");
            return;
        };
        assert_eq!(
            families(&text_fonts(&assets, &[], Some("No Such Family"))),
            families(&text_fonts(&assets, &[], None))
        );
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
    fn no_source_layout_flag_matches_an_empty_source() {
        let args = LayoutArgs {
            no_source_layout: true,
            ..Default::default()
        };
        let with_flag = layout_options(&args, &letter_source());
        let without_source = layout_options(&LayoutArgs::default(), &SourceLayout::default());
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
    fn system_breaks_defaults_to_own_without_source_breaks() {
        let options = layout_options(&LayoutArgs::default(), &letter_source());
        assert_eq!(options.system.breaks, SystemBreaks::Own);
    }

    #[test]
    fn system_breaks_defaults_to_as_source_with_source_breaks() {
        let source = SourceLayout {
            system_breaks: true,
            ..letter_source()
        };
        let options = layout_options(&LayoutArgs::default(), &source);
        assert_eq!(options.system.breaks, SystemBreaks::AsSource);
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
            system_breaks: Some(SystemBreaksArg::AsSource),
            ..Default::default()
        };
        let options = layout_options(&args, &letter_source());
        assert_eq!(options.system.breaks, SystemBreaks::AsSource);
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
