//! Command line front end for the Otofu engraver.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use otofu_drawlist::PageSize;
use otofu_engrave::{
    EngraveOptions, PageStyle, StaffStyle, SystemStyle, SystemsPerPage, engrave, to_drawlist,
};
use otofu_font::{FontLibrary, SmuflFont};

#[derive(Debug, Parser)]
#[command(name = "otofu", version, about = "Engrave music notation")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Engrave a MusicXML file to PDF or SVG.
    Render(RenderArgs),
    /// Report what Otofu reads from a MusicXML file, without engraving it.
    Inspect(InspectArgs),
}

#[derive(Debug, Args)]
struct RenderArgs {
    /// MusicXML file to engrave.
    input: PathBuf,
    /// Output file. The format is taken from its extension unless
    /// `--format` says otherwise.
    #[arg(short, long)]
    output: PathBuf,
    #[arg(short, long, value_enum)]
    format: Option<Format>,
    #[command(flatten)]
    layout: LayoutArgs,
    /// Directory holding the music font assets; defaults to the usual
    /// locations relative to the working directory and the executable.
    #[arg(long)]
    assets: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct InspectArgs {
    input: PathBuf,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    Pdf,
    Svg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Paper {
    A4,
    Letter,
}

impl Paper {
    fn size(self) -> PageSize {
        match self {
            Self::A4 => PageSize::A4,
            Self::Letter => PageSize::LETTER,
        }
    }
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Render(args) => render(args),
        Command::Inspect(args) => inspect(args),
    }
}

fn render(args: RenderArgs) -> Result<()> {
    let format = match args.format {
        Some(format) => format,
        None => format_from_extension(&args.output)?,
    };

    let score = otofu_musicxml::read_file(&args.input)
        .with_context(|| format!("failed to read {}", args.input.display()))?;
    let font = load_font(args.assets.as_deref())?;

    let defaults = EngraveOptions::default();
    let options = EngraveOptions {
        page: PageStyle {
            size: args.layout.paper.size(),
            overflow: if args.layout.no_shrink {
                otofu_engrave::Overflow::Allow
            } else {
                defaults.page.overflow
            },
            margins: match args.layout.margin {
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
            space_mm: args.layout.staff_size.unwrap_or(defaults.staff.space_mm),
        },
        system: SystemStyle {
            per_page: match args.layout.systems_per_page {
                Some(limit) => SystemsPerPage::AtMost(limit),
                None => defaults.system.per_page,
            },
            justify_last: args.layout.justify_last,
            ..defaults.system
        },
        ..defaults
    };

    let layout = engrave(&score, &font, &options);
    let drawing = to_drawlist(&layout, &font);
    let mut fonts = FontLibrary::new();
    fonts.insert(font);

    match format {
        Format::Pdf => {
            let pdf = otofu_render_pdf::render(&drawing, &fonts)?;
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

fn inspect(args: InspectArgs) -> Result<()> {
    let score = otofu_musicxml::read_file(&args.input)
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
        println!("part     {} {name} ({} staves)", part.id, part.staves.len());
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

fn load_font(assets: Option<&Path>) -> Result<SmuflFont> {
    let dir = match assets {
        Some(dir) => dir.to_path_buf(),
        None => otofu_font::assets_dir()
            .context("no music font assets found; run scripts/fetch-assets.sh or pass --assets")?,
    };
    SmuflFont::load_bravura(&dir)
        .with_context(|| format!("failed to load Bravura from {}", dir.display()))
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
