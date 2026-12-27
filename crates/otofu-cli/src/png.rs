//! PNG output of `render`: whole pages, or the systems that hold chosen bars,
//! for a reader that takes pictures and not PDF or SVG.

use std::num::NonZeroUsize;
use std::ops::Range;
use std::path::Path;

use anyhow::{Context, Result, bail};
use clap::Args;
use otofu_drawlist::DrawList;
use otofu_engrave::hit;
use otofu_engrave::layout::{Layout, SystemLayout};
use otofu_engrave::metrics::Metrics;
use otofu_font::FontLibrary;
use otofu_model::Score;
use resvg::{tiny_skia, usvg};

/// Chosen to be about the widest picture an LLM takes in without scaling it
/// down.
const DEFAULT_WIDTH: u32 = 1568;

#[derive(Debug, Args)]
pub struct PngArgs {
    /// PNG only: write this page alone, counted from 1.
    #[arg(long, value_name = "N", conflicts_with = "bars")]
    page: Option<NonZeroUsize>,
    /// PNG only: write only the systems that hold these bars, one image for
    /// each page they are on: 5, 5-8, 5-, #15 or all.
    #[arg(long, value_name = "BARS")]
    bars: Option<String>,
    /// PNG only: the width of each image in pixels [default: 1568].
    // The bound keeps a mistyped width from asking for gigabytes of memory.
    #[arg(long, value_name = "PIXELS", value_parser = clap::value_parser!(u32).range(1..=10_000))]
    width: Option<u32>,
}

/// The part of one page that goes into an image, in staff spaces from the top
/// of the page.
pub struct Cut {
    page: usize,
    band: Range<f32>,
    /// The bars on it, as indices.
    bars: Range<usize>,
}

impl PngArgs {
    /// An option given that means nothing for another format.
    pub fn given(&self) -> Option<&'static str> {
        [
            ("--page", self.page.is_some()),
            ("--bars", self.bars.is_some()),
            ("--width", self.width.is_some()),
        ]
        .into_iter()
        .find_map(|(flag, given)| given.then_some(flag))
    }

    /// The bars `--bars` names, as indices. A name that fits no bar ends the
    /// program with the finding as it stands, before anything is engraved.
    pub fn bars(&self, score: &Score) -> Option<Range<usize>> {
        let text = self.bars.as_deref()?;
        match otofu_text::place::bars(score, text) {
            Ok(bars) => Some(bars),
            Err(finding) => {
                eprintln!("{finding}");
                std::process::exit(1);
            }
        }
    }
}

/// The bars each system of each page holds, as indices, out of `count`.
///
/// A system holds the bars up to where the next one starts. Its own list of
/// measures would not tell: a gathered rest is one measure there.
fn system_bars(layout: &Layout, count: usize) -> Vec<Vec<Range<usize>>> {
    let mut end = count;
    let mut pages: Vec<Vec<Range<usize>>> = layout
        .pages
        .iter()
        .rev()
        .map(|page| {
            let mut systems: Vec<Range<usize>> = page
                .systems
                .iter()
                .rev()
                .map(|system| {
                    let start = system
                        .staves
                        .iter()
                        .flat_map(|staff| &staff.measures)
                        .map(|measure| measure.index)
                        .min()
                        .unwrap_or(end);
                    start..std::mem::replace(&mut end, start)
                })
                .collect();
            systems.reverse();
            systems
        })
        .collect();
    pages.reverse();
    pages
}

/// From the first bar of the first of `systems` to the last of the last.
fn spanned(systems: &[Range<usize>]) -> Range<usize> {
    match (systems.first(), systems.last()) {
        (Some(first), Some(last)) => first.start..last.end,
        _ => 0..0,
    }
}

/// Every page whole.
pub fn pages(layout: &Layout, count: usize) -> Vec<Cut> {
    layout
        .pages
        .iter()
        .zip(system_bars(layout, count))
        .enumerate()
        .map(|(index, (page, systems))| Cut {
            page: index,
            band: 0.0..page.size.height_mm / page.staff_space_mm,
            bars: spanned(&systems),
        })
        .collect()
}

/// Takes everything but the systems holding `bars` off the pages of `layout`,
/// and says which band of which page they fill.
pub fn cut(layout: &mut Layout, bars: Range<usize>, count: usize, metrics: &Metrics) -> Vec<Cut> {
    let held = system_bars(layout, count);
    let mut cuts = Vec::new();
    for (index, (page, mut held)) in layout.pages.iter_mut().zip(held).enumerate() {
        let wanted = |system: &Range<usize>| system.start < bars.end && bars.start < system.end;
        let mut systems = held.iter();
        page.systems.retain(|_| systems.next().is_some_and(wanted));
        held.retain(wanted);
        if page.systems.is_empty() {
            continue;
        }
        // Titles and page numbers belong to no system.
        page.marks.clear();
        let (top, bottom) = page
            .systems
            .iter()
            .flat_map(SystemLayout::marks)
            .map(|mark| hit::bounds(mark, metrics))
            .fold((f32::MAX, f32::MIN), |(top, bottom), ink| {
                (top.min(ink.top), bottom.max(ink.bottom))
            });
        let height = page.size.height_mm / page.staff_space_mm;
        cuts.push(Cut {
            page: index,
            band: (top - 1.0).max(0.0)..(bottom + 1.0).min(height),
            bars: spanned(&held),
        });
    }
    cuts
}

/// Writes one image for each of `cuts`, or for the page asked for among them.
/// Beside its path stand the bars it holds, since the page numbers few of them.
pub fn write(
    args: &PngArgs,
    score: &Score,
    list: &DrawList,
    fonts: &FontLibrary,
    mut cuts: Vec<Cut>,
    output: &Path,
) -> Result<()> {
    if let Some(page) = args.page.map(NonZeroUsize::get) {
        let total = cuts.len();
        if page > total {
            bail!("there is no page {page}; the score has {total} page(s)");
        }
        cuts = vec![cuts.swap_remove(page - 1)];
    }
    if cuts.is_empty() {
        bail!("there is no bar to draw");
    }
    // The rasteriser is built without text support, so that a picture does not
    // depend on the machine's fonts: words show only as outlines.
    if fonts.text().is_empty() {
        eprintln!("warning: no text font found; words and bar numbers are missing from the image");
    }

    let width = args.width.unwrap_or(DEFAULT_WIDTH);
    // `--format` allows a name without an extension, which `page_path` would
    // number as SVG.
    let output = match output.extension() {
        None if cuts.len() > 1 => output.with_extension("png"),
        _ => output.to_path_buf(),
    };
    // A page at a time, since the pictures of a long score are large together.
    for cut in &cuts {
        let page = &list.pages[cut.page];
        let svg = otofu_render_svg::render_page(list, page, fonts)?;
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default())?;
        let pixels_per_space = width as f32 / (page.size.width_mm / page.staff_space_mm);
        let top = (cut.band.start * pixels_per_space).floor();
        let height = ((cut.band.end * pixels_per_space).ceil() - top).max(1.0) as u32;
        let mut pixmap = tiny_skia::Pixmap::new(width, height)
            .with_context(|| format!("cannot make an image of {width} by {height} pixels"))?;
        // The page's own white may end partway through the last row.
        pixmap.fill(tiny_skia::Color::WHITE);
        let scale = width as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale).post_translate(0.0, -top),
            &mut pixmap.as_mut(),
        );

        // Numbered by the page, and only where there is more than one image.
        let path = crate::page_path(&output, cut.page, cuts.len());
        std::fs::write(&path, pixmap.encode_png()?)
            .with_context(|| format!("failed to write {}", path.display()))?;
        let number = |index| otofu_text::place::number(score, index);
        let bars = match (
            number(cut.bars.start),
            number(cut.bars.end.saturating_sub(1)),
        ) {
            (Some(first), Some(last)) if first == last => format!(": bar {first}"),
            (Some(first), Some(last)) => format!(": bars {first} to {last}"),
            _ => String::new(),
        };
        println!("{}{bars}", path.display());
    }
    Ok(())
}
