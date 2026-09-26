//! Command line front end for the Otofu engraver.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use otofu_document::{Document, DocumentError, apply_source_layout};
use otofu_drawlist::PageSize;
use otofu_engrave::{
    Clearance, EngraveOptions, HideEmptyStaves, MeasureWidthMode, SpacingRule, SystemBreaks,
    SystemStyle, SystemsPerPage, engrave, to_drawlist,
};
use otofu_font::{FontLibrary, SmuflFont, TextFont};
use otofu_model::{Blank, Instrument, Key, Score, TimeSignature};
use otofu_musicxml::SourceLayout;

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
    /// MusicXML or MIDI file to engrave.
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
    /// is matched against the families in the asset directory.
    #[arg(long, value_name = "FAMILY")]
    text_font: Vec<String>,
}

#[derive(Debug, Args)]
struct InspectArgs {
    /// MusicXML or MIDI file to read.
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
    /// MusicXML file to read.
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
    /// How far the distances between staves may close up, as a fraction of
    /// their set values, before a system too tall for the page makes the
    /// whole score smaller instead. Greater than 0 and at most 1.
    #[arg(long, value_parser = parse_least_gap_scale)]
    least_gap_scale: Option<f32>,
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
    /// Ignore the page size, margins, staff size and system breaks the input
    /// file declares, and use Otofu's own defaults for whatever no flag sets.
    #[arg(long)]
    no_source_layout: bool,
    /// How the space between two neighbouring onsets is decided:
    /// `inter-onset` (the default) by the distance between them alone,
    /// `shortest-sounding` by the shortest note or rest sounding across the
    /// gap, pro-rated, so a note cut into pieces by another voice's onsets
    /// still takes the space it would take alone.
    #[arg(long, value_enum)]
    spacing_rule: Option<SpacingRuleArg>,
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

/// The model's own [`SpacingRule`], as a type clap can derive a value parser
/// for. Nothing but the mirror; the orphan rule is why it exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum SpacingRuleArg {
    InterOnset,
    ShortestSounding,
}

impl From<SpacingRuleArg> for SpacingRule {
    fn from(arg: SpacingRuleArg) -> Self {
        match arg {
            SpacingRuleArg::InterOnset => Self::InterOnset,
            SpacingRuleArg::ShortestSounding => Self::ShortestSounding,
        }
    }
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

/// A `--least-gap-scale` argument. The fit clamps its factor to
/// `[least_gap_scale, 1]`, so a floor of 0 lets staves touch and a floor
/// above 1 is no floor at all; neither is a setting anyone means, so a typo
/// is refused rather than silently clamped.
fn parse_least_gap_scale(text: &str) -> std::result::Result<f32, String> {
    let value: f32 = text
        .parse()
        .map_err(|_| format!("{text} is not a number"))?;
    if value > 0.0 && value <= 1.0 {
        Ok(value)
    } else {
        Err(format!(
            "{value} is out of range: --least-gap-scale must be greater than 0 and at most 1"
        ))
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

/// Reads a saved document without refusing a broken one.
///
/// `Document::from_json` refuses a score it cannot trust, which is right for a
/// program about to engrave it and wrong for the two commands whose whole
/// purpose is to look at what is wrong. The version is still checked, since
/// nothing here can say anything useful about a file it cannot parse.
fn read_document(path: &Path) -> Result<Document> {
    let json = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    match Document::from_json(&json) {
        Ok(document) => Ok(document),
        // Every other refusal is about the score, which is what is being
        // examined, so the document itself is read again and handed over.
        Err(DocumentError::Invalid(_)) => Ok(serde_json::from_str(&json)?),
        Err(error) => Err(error.into()),
    }
}

fn lint(args: LintArgs) -> Result<()> {
    let document = read_document(&args.input)?;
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

    let mut document = read_document(&args.input)?;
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
    for text in text_fonts(&assets, &args.text_font) {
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
/// need, folded on top of `source` — the page, margins, staff size and
/// system breaks the input file itself declared, or [`SourceLayout::default()`]
/// where there is none (MIDI, or `otofu new`).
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
    // Read before the struct literal below replaces `options.system`
    // wholesale, so a value the source fold above set is not lost when
    // `options.system` is rebuilt from `defaults.system`.
    let folded_breaks = options.system.breaks;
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
        least_gap_scale: args
            .least_gap_scale
            .unwrap_or(defaults.system.least_gap_scale),
        least_stretch: args.least_stretch.unwrap_or(defaults.system.least_stretch),
        hide_empty: args
            .hide_empty_staves
            .map(HideEmptyStaves::from)
            .unwrap_or(defaults.system.hide_empty),
        breaks: args
            .system_breaks
            .map(SystemBreaks::from)
            .unwrap_or(folded_breaks),
        ..defaults.system
    };
    options.spacing.rule = args
        .spacing_rule
        .map(SpacingRule::from)
        .unwrap_or(defaults.spacing.rule);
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

/// Reads a score from a MusicXML or a MIDI file, told apart by extension,
/// along with the page, margins and staff size the file itself declares.
///
/// `otofu-musicxml` reads MusicXML only, so a `.mid`/`.midi` file is read
/// through `otofu-midi` instead, with the importer's own defaults — there is
/// no way yet for the command line to choose Tracks/Channels Become Staves or
/// override the file's key or time signature. MIDI has nothing to say about
/// page layout, so it always comes back with [`SourceLayout::default()`].
fn read_score(path: &Path) -> Result<(Score, SourceLayout)> {
    let is_midi = path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("mid") || extension.eq_ignore_ascii_case("midi")
    });
    if is_midi {
        let bytes = std::fs::read(path)?;
        let score = otofu_midi::import(&bytes, &otofu_midi::ImportOptions::default())?;
        return Ok((score, SourceLayout::default()));
    }
    let imported = otofu_musicxml::read_file_with_layout(path)?;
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
    let mut fonts = FontLibrary::new();
    for text in text_fonts(&assets, &args.text_font) {
        fonts.insert_text(text);
    }
    let options = layout_options(&args.layout, source);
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
            let floor_excess: f32 = measure.steps.iter().map(|step| step.floor_excess).sum();
            let top = measure
                .steps
                .iter()
                .max_by(|a, b| a.floor_excess.total_cmp(&b.floor_excess))
                .filter(|step| step.floor_excess > 0.0)
                .and_then(|step| step.floor_source);
            // How many of the measure's steps `SpacingRule::ShortestSounding`
            // pro-rated against a shorter note sounding across them; 0 under
            // `InterOnset`, where a step is never priced against anything but
            // its own duration.
            let prorated = measure
                .steps
                .iter()
                .filter(|step| step.sounding.is_some())
                .count();
            println!(
                "measure  {:<5} prefix {:.2} suffix {:.2} content {:.2} ideal {:.2} floor {:.2} prorated {} top {}",
                measure.number,
                measure.prefix,
                measure.suffix,
                measure.content,
                ideal,
                floor_excess,
                prorated,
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
fn text_fonts(assets: &Path, wanted: &[String]) -> Vec<TextFont> {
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
        let mut faces: Vec<TextFont> = Vec::new();
        let mut index = 0;
        while index < available.len() {
            if available[index].family().eq_ignore_ascii_case(family) {
                faces.push(available.remove(index));
            } else {
                index += 1;
            }
        }
        faces.sort_by_key(|font| (font.is_italic(), font.weight().abs_diff(REGULAR_WEIGHT)));
        // Silence for the defaults, which are only a suggestion; but a family
        // the caller named and did not get is worth saying, or the score comes
        // out in a face they never asked for.
        if faces.is_empty() && asked {
            eprintln!("no font named {family} in {}", assets.display());
        }
        chosen.extend(faces);
    }
    chosen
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
    use otofu_musicxml::{SourceMargins, SourcePage};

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
            system_breaks: false,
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
    fn spacing_rule_defaults_to_inter_onset() {
        let options = layout_options(&LayoutArgs::default(), &letter_source());
        assert_eq!(options.spacing.rule, SpacingRule::InterOnset);
    }

    #[test]
    fn spacing_rule_flag_beats_the_default() {
        let args = LayoutArgs {
            spacing_rule: Some(SpacingRuleArg::ShortestSounding),
            ..Default::default()
        };
        let options = layout_options(&args, &letter_source());
        assert_eq!(options.spacing.rule, SpacingRule::ShortestSounding);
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
}
