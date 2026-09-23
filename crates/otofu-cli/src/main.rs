//! Command line front end for the Otofu engraver.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use otofu_document::{Document, DocumentError};
use otofu_drawlist::PageSize;
use otofu_engrave::{
    EngraveOptions, MeasureWidthMode, PageStyle, StaffStyle, SystemStyle, SystemsPerPage, engrave,
    to_drawlist,
};
use otofu_font::{FontLibrary, SmuflFont, TextFont};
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

#[derive(Debug, Args)]
struct LayoutArgs {
    #[arg(long, value_enum, default_value_t = Paper::A4)]
    paper: Paper,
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
    /// Turn the paper on its side.
    #[arg(long)]
    landscape: bool,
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

    let score = read_score(&args.input)
        .with_context(|| format!("failed to read {}", args.input.display()))?;
    let assets = assets_dir(args.assets.as_deref())?;
    let font = load_font(&assets)?;

    let options = layout_options(&args.layout);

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

/// The settings the layout flags ask for, which a render and a save both need.
fn layout_options(args: &LayoutArgs) -> EngraveOptions {
    let defaults = EngraveOptions::default();
    EngraveOptions {
        page: PageStyle {
            size: match args.landscape {
                true => args.paper.size().landscape(),
                false => args.paper.size(),
            },
            overflow: if args.no_shrink {
                otofu_engrave::Overflow::Allow
            } else {
                defaults.page.overflow
            },
            margins: match args.margin {
                Some(margin) => otofu_engrave::Margins {
                    top: margin,
                    right: margin,
                    bottom: margin,
                    left: margin,
                },
                None => defaults.page.margins,
            },
        },
        staff: StaffStyle {
            space_mm: args.staff_size.unwrap_or(defaults.staff.space_mm),
        },
        system: SystemStyle {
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
            ..defaults.system
        },
        ..defaults
    }
}

fn new(args: NewArgs) -> Result<()> {
    let score = Score::blank(&Blank {
        key: Key::Fifths(args.fifths),
        time: parse_time(&args.time)?,
        measures: args.measures,
        ..Blank::of(args.instrument.into())
    });
    let mut options = layout_options(&args.layout);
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

/// Reads a score from a MusicXML or a MIDI file, told apart by extension.
///
/// `otofu-musicxml` reads MusicXML only, so a `.mid`/`.midi` file is read
/// through `otofu-midi` instead, with the importer's own defaults — there is
/// no way yet for the command line to choose Tracks/Channels Become Staves or
/// override the file's key or time signature.
fn read_score(path: &Path) -> Result<Score> {
    let is_midi = path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("mid") || extension.eq_ignore_ascii_case("midi")
    });
    if is_midi {
        let bytes = std::fs::read(path)?;
        return Ok(otofu_midi::import(
            &bytes,
            &otofu_midi::ImportOptions::default(),
        )?);
    }
    Ok(otofu_musicxml::read_file(path)?)
}

fn save(args: SaveArgs) -> Result<()> {
    let score = read_score(&args.input)
        .with_context(|| format!("failed to read {}", args.input.display()))?;
    let document = Document::new(score, layout_options(&args.layout));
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
    let score = read_score(&args.input)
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
    Ok(())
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
