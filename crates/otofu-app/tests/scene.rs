//! The page renderer, drawn through egui's own wgpu pipeline and compared with
//! the SVG backend.
#![cfg(feature = "musicxml")]

use std::{
    collections::HashSet,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui::{self, Color32};
use otofu_app::{
    assets::Fonts,
    scene::{Highlight, PageColours, PageFonts, Scene, snapped_rect},
};
use otofu_document::Document;
use otofu_drawlist::{
    DrawItem, DrawList, FontId, FontKind, FontSpec, FontStyle, Glyph, Ink, Line, LineCap, Page,
    PageSize, Paint, Source,
    geom::{self, Point},
};
use otofu_font::FontLibrary;
use otofu_session::Session;

const COLOURS: PageColours = PageColours {
    paper: Color32::WHITE,
    selected: Color32::from_rgb(200, 40, 40),
    hovered: Color32::from_rgb(40, 40, 200),
};

/// Score fixtures with lyrics, beams, slurs, two staves and ornaments.
const FIXTURES: [&str; 4] = [
    "single_voice.musicxml",
    "piano_two_staves.musicxml",
    "slurs.musicxml",
    "ornaments.musicxml",
];

fn fonts() -> Option<Fonts> {
    let fonts = Fonts::load().ok();
    if fonts.is_none() {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
    }
    fonts
}

/// The faces a page draws with: the document's text faces and Bravura, which
/// the SVG backend also looks up in the library.
fn library(fonts: &Fonts) -> Arc<FontLibrary> {
    let mut library = Arc::into_inner(fonts.text_for(None)).expect("a new library has one owner");
    library.insert(fonts.music());
    Arc::new(library)
}

fn open(fonts: &Fonts, library: &Arc<FontLibrary>, path: &Path) -> Session {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap();
    let format = otofu_formats::reader(extension).expect("the format is in the build");
    let imported = format.read(&std::fs::read(path).unwrap()).unwrap();
    Session::open(
        Document::imported(imported),
        fonts.music(),
        Box::new(library.clone()),
    )
}

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures")
        .join(name)
}

/// Device pixels per staff space at `zoom` times printed size.
fn scale_for(page: &Page, zoom: f32, ppp: f32) -> f32 {
    page.staff_space_mm * 96.0 / 25.4 * zoom * ppp
}

/// The page's size in whole device pixels.
fn size_px(page: &Page, scale: f32) -> (u32, u32) {
    let sp = |mm: f32| (mm / page.staff_space_mm * scale).ceil() as u32;
    (sp(page.size.width_mm), sp(page.size.height_mm))
}

/// What egui drew, as RGBA bytes.
struct Shot {
    width: u32,
    rgba: Vec<u8>,
}

impl Shot {
    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let at = (y * self.width + x) as usize * 4;
        self.rgba[at..at + 4].try_into().unwrap()
    }
}

/// Draws the page at the top-left of a `size` device-pixel viewport.
fn render(
    page: &Page,
    fonts: &PageFonts,
    scale: f32,
    ppp: f32,
    size: (u32, u32),
    highlight: &Highlight,
) -> Shot {
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(size.0 as f32 / ppp, size.1 as f32 / ppp))
        .with_pixels_per_point(ppp)
        .with_accessibility_check(false)
        .wgpu()
        .build_ui_state(
            |ui, scene: &mut Option<Scene>| {
                let scene = scene.get_or_insert_with(|| Scene::build(ui.ctx(), page, fonts, scale));
                scene.paint(ui.painter(), egui::Pos2::ZERO, highlight, &COLOURS);
            },
            None,
        );
    harness.run();
    let image = harness.render().unwrap();
    assert_eq!(
        image.dimensions(),
        size,
        "the viewport has the size asked for"
    );
    Shot {
        width: size.0,
        rgba: image.into_raw(),
    }
}

#[test]
fn a_page_matches_the_svg_backend() {
    let Some(fonts) = fonts() else { return };
    let library = library(&fonts);
    for name in FIXTURES {
        let session = open(&fonts, &library, &fixture(name));
        let page = session.draw(0).unwrap();
        let list = DrawList {
            fonts: session.fonts().to_vec(),
            pages: Vec::new(),
        };
        for (zoom, ppp) in [(1.0, 1.0), (1.0, 2.0)] {
            let scale = scale_for(page, zoom, ppp);
            let size = size_px(page, scale);

            // The scene snaps axis-aligned lines to whole pixels and makes them
            // at least one pixel thick, which resvg's anti-aliased lines are
            // not. The reference draws the snapped rects, so that what is
            // compared is the rest of the page.
            let mut snapped = page.clone();
            for item in &mut snapped.items {
                let DrawItem::Line(line) = &item.draw else {
                    continue;
                };
                let Some([x0, y0, x1, y1]) = snapped_rect(line, scale) else {
                    continue;
                };
                let corner = |x: i32, y: i32| Point::new(x as f32 / scale, y as f32 / scale);
                let mut path = geom::Path::new();
                path.move_to(corner(x0, y0).x, corner(x0, y0).y);
                path.line_to(corner(x1, y0).x, corner(x1, y0).y);
                path.line_to(corner(x1, y1).x, corner(x1, y1).y);
                path.line_to(corner(x0, y1).x, corner(x0, y1).y);
                path.close();
                item.draw = DrawItem::Path {
                    ink: line.ink,
                    path,
                    paint: Paint::Fill,
                };
            }
            let svg = otofu_render_svg::render_page(&list, &snapped, &library).unwrap();
            assert!(!svg.contains("<text"), "{name}: text fell back to <text>");
            let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).unwrap();
            let mut reference = tiny_skia::Pixmap::new(size.0, size.1).unwrap();
            reference.fill(tiny_skia::Color::WHITE);
            let k = scale / (page.staff_space_mm * 96.0 / 25.4);
            resvg::render(
                &tree,
                tiny_skia::Transform::from_scale(k, k),
                &mut reference.as_mut(),
            );

            let (selected, lifted) = (HashSet::new(), HashSet::new());
            let highlight = Highlight {
                selected: &selected,
                hovered: None,
                muted: None,
                lifted: &lifted,
                lift: 0.0,
            };
            let shot = render(
                page,
                &PageFonts {
                    music: session.music_font(),
                    text: &library,
                    specs: session.fonts(),
                },
                scale,
                ppp,
                size,
                &highlight,
            );
            // A page is mostly paper, which both renderings agree on. The
            // mean is taken over the box that holds the reference's ink, so
            // that it says something about the ink.
            let width = size.0 as usize;
            let ink: Vec<usize> = reference
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .filter(|(_, p)| p[..3] != [255, 255, 255])
                .map(|(i, _)| i)
                .collect();
            let (x0, x1) = ink.iter().fold((width, 0), |(lo, hi), i| {
                (lo.min(i % width), hi.max(i % width + 1))
            });
            let (y0, y1) = (ink[0] / width, ink[ink.len() - 1] / width + 1);
            let (mut sum, mut blank) = (0u64, 0u64);
            for y in y0..y1 {
                for x in x0..x1 {
                    let at = (y * width + x) * 4;
                    for c in 0..3 {
                        sum += shot.rgba[at + c].abs_diff(reference.data()[at + c]) as u64;
                        blank += 255 - reference.data()[at + c] as u64;
                    }
                }
            }
            let area = ((x1 - x0) * (y1 - y0) * 3) as f64;
            let (mad, blank) = (sum as f64 / area, blank as f64 / area);
            println!("MAD {name} {zoom} {ppp}: {mad:.3} (an empty page: {blank:.1})");
            assert!(
                blank > 5.0 * 3.0,
                "{name}: the page has too little ink for the comparison to mean anything"
            );
            assert!(
                mad <= 3.0,
                "{name} at zoom {zoom}, {ppp}x: mean absolute difference {mad:.2}/255"
            );
        }
    }
}

/// A 40 × 20 staff-space page of one notehead, one square and one line, with
/// a source each, drawn at 10 device pixels per staff space.
fn three_items(fonts: &Fonts) -> (Page, FontSpec) {
    let mut page = Page::new(PageSize::new(70.0, 35.0), 1.75);
    let music = fonts.music();
    let source = |id| Some(Source { id, nth: 0 });
    page.push_from(
        source(1),
        DrawItem::Glyph(Glyph {
            ink: Ink::Black,
            font: FontId(0),
            codepoint: music.codepoint("noteheadBlack").unwrap(),
            origin: Point::new(5.0, 10.0),
            scale: 1.0,
            rotation: 0,
        }),
    );
    let mut square = geom::Path::new();
    square.move_to(15.0, 5.0);
    square.line_to(20.0, 5.0);
    square.line_to(20.0, 10.0);
    square.line_to(15.0, 10.0);
    square.close();
    page.push_from(
        source(2),
        DrawItem::Path {
            ink: Ink::Black,
            path: square,
            paint: Paint::Fill,
        },
    );
    page.push_from(
        source(3),
        DrawItem::Line(Line {
            ink: Ink::Black,
            from: Point::new(25.0, 5.0),
            to: Point::new(35.0, 5.0),
            thickness: 1.0,
            cap: LineCap::Butt,
        }),
    );
    let spec = FontSpec {
        kind: FontKind::Smufl,
        family: "Bravura".into(),
        style: FontStyle::REGULAR,
    };
    (page, spec)
}

/// One pixel in the middle of each of `three_items`' glyph, square and line.
const MIDDLES: [(u32, u32); 3] = [(56, 100), (175, 75), (300, 50)];

fn three_items_shot(fonts: &Fonts, highlight: &Highlight) -> Shot {
    let (page, spec) = three_items(fonts);
    render(
        &page,
        &PageFonts {
            music: &fonts.music(),
            text: &library(fonts),
            specs: &[spec],
        },
        10.0,
        1.0,
        (400, 200),
        highlight,
    )
}

fn plain<'a>(selected: &'a HashSet<Source>, lifted: &'a HashSet<u64>) -> Highlight<'a> {
    Highlight {
        selected,
        hovered: None,
        muted: None,
        lifted,
        lift: 0.0,
    }
}

#[test]
fn a_selected_item_takes_the_selection_colour() {
    let Some(fonts) = fonts() else { return };
    let source = |id| Source { id, nth: 0 };
    let lifted = HashSet::new();

    let none = HashSet::new();
    let shot = three_items_shot(&fonts, &plain(&none, &lifted));
    for (x, y) in MIDDLES {
        assert_eq!(
            shot.pixel(x, y),
            [0, 0, 0, 255],
            "ink is black at ({x}, {y})"
        );
    }

    let selected = HashSet::from([source(1), source(3)]);
    let hovered = Some(source(2));
    let shot = three_items_shot(
        &fonts,
        &Highlight {
            hovered,
            ..plain(&selected, &lifted)
        },
    );
    let rgba = |c: Color32| [c.r(), c.g(), c.b(), 255];
    assert_eq!(
        shot.pixel(MIDDLES[0].0, MIDDLES[0].1),
        rgba(COLOURS.selected),
        "glyph"
    );
    assert_eq!(
        shot.pixel(MIDDLES[1].0, MIDDLES[1].1),
        rgba(COLOURS.hovered),
        "path"
    );
    assert_eq!(
        shot.pixel(MIDDLES[2].0, MIDDLES[2].1),
        rgba(COLOURS.selected),
        "line"
    );
}

#[test]
fn a_muted_item_is_not_drawn() {
    let Some(fonts) = fonts() else { return };
    let (selected, lifted) = (HashSet::new(), HashSet::new());
    let muted = Some(Source { id: 2, nth: 0 });
    let shot = three_items_shot(
        &fonts,
        &Highlight {
            muted,
            ..plain(&selected, &lifted)
        },
    );
    assert_eq!(
        shot.pixel(MIDDLES[1].0, MIDDLES[1].1),
        [255; 4],
        "the muted square"
    );
    assert_eq!(
        shot.pixel(MIDDLES[0].0, MIDDLES[0].1),
        [0, 0, 0, 255],
        "the glyph"
    );
}

#[test]
fn a_lifted_item_is_drawn_lower() {
    let Some(fonts) = fonts() else { return };
    let (selected, lifted) = (HashSet::new(), HashSet::from([2]));
    let shot = three_items_shot(
        &fonts,
        &Highlight {
            lifted: &lifted,
            lift: 30.0,
            ..plain(&selected, &HashSet::new())
        },
    );
    // The square spans rows 50 to 100 and now 80 to 130.
    let (x, _) = MIDDLES[1];
    assert_eq!(shot.pixel(x, 60), [255; 4], "vacated");
    assert_eq!(shot.pixel(x, 90), [0, 0, 0, 255], "still covered");
    assert_eq!(shot.pixel(x, 120), [0, 0, 0, 255], "newly covered");
    assert_eq!(
        shot.pixel(MIDDLES[0].0, MIDDLES[0].1),
        [0, 0, 0, 255],
        "the glyph stays"
    );
}

#[test]
fn lines_are_at_least_one_device_pixel() {
    let Some(fonts) = fonts() else { return };
    let library = library(&fonts);
    let (selected, lifted) = (HashSet::new(), HashSet::new());
    let highlight = plain(&selected, &lifted);
    let mut checked = 0;
    for name in FIXTURES {
        let session = open(&fonts, &library, &fixture(name));
        let page = session.draw(0).unwrap();
        // Zooms where a staff line is much thinner than a pixel, and where
        // the pixel grid does not line up with a point.
        for (zoom, ppp) in [(0.5, 1.0), (1.0, 1.5)] {
            let scale = scale_for(page, zoom, ppp);
            let size = size_px(page, scale);
            let shot = render(
                page,
                &PageFonts {
                    music: session.music_font(),
                    text: &library,
                    specs: session.fonts(),
                },
                scale,
                ppp,
                size,
                &highlight,
            );
            for item in &page.items {
                let DrawItem::Line(line) = &item.draw else {
                    continue;
                };
                let horizontal = (line.from.y - line.to.y).abs() < 1e-4;
                if !horizontal && (line.from.x - line.to.x).abs() > 1e-4 {
                    continue;
                }
                let mid_x = (line.from.x + line.to.x) / 2.0 * scale;
                let mid_y = (line.from.y + line.to.y) / 2.0 * scale;
                let reach = (line.thickness * scale / 2.0).ceil() as i32 + 2;
                if mid_x < reach as f32
                    || mid_y < reach as f32
                    || mid_x >= (size.0 as i32 - reach) as f32
                    || mid_y >= (size.1 as i32 - reach) as f32
                {
                    continue;
                }
                // Across the line, one pixel must be nearly all ink.
                let darkest = (-reach..=reach)
                    .map(|d| match horizontal {
                        true => shot.pixel(mid_x as u32, (mid_y as i32 + d) as u32)[1],
                        false => shot.pixel((mid_x as i32 + d) as u32, mid_y as u32)[1],
                    })
                    .min()
                    .unwrap();
                assert!(
                    darkest <= 25,
                    "{name} at zoom {zoom}, {ppp}x: a line at ({mid_x}, {mid_y}) has no solid pixel"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 100, "only {checked} lines were checked");
}

/// Times a score's densest page: `OTOFU_SAMPLE=<file> cargo test -p otofu-app
/// --release --test scene -- --ignored measure --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn measure() {
    let fonts = fonts().expect("measuring needs the fonts");
    let sample = std::env::var("OTOFU_SAMPLE").expect("set OTOFU_SAMPLE to a score file");
    let library = library(&fonts);
    let session = open(&fonts, &library, Path::new(&sample));
    let (index, page) = (0..)
        .map_while(|i| session.draw(i).map(|page| (i, page)))
        .max_by_key(|(_, page)| page.items.len())
        .expect("the score has a page");
    let sources: Vec<Source> = page.items.iter().filter_map(|item| item.source).collect();
    println!(
        "page {index}: {} items, {} threads",
        page.items.len(),
        std::thread::available_parallelism().map_or(1, usize::from)
    );

    struct Frames {
        scene: Option<Scene>,
        hovered: Option<Source>,
        offset: egui::Vec2,
        build: Duration,
        paints: Vec<Duration>,
    }
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let summary = |mut times: Vec<f64>| {
        times.sort_by(f64::total_cmp);
        let at = |q: f64| times[((times.len() - 1) as f64 * q).round() as usize];
        format!(
            "median {:.3} / p95 {:.3} / max {:.3} ms",
            at(0.5),
            at(0.95),
            at(1.0)
        )
    };

    // A 1440 x 900 point viewport at the zoom where a page is largest.
    for (zoom, ppp) in [(1.0, 1.0), (1.0, 2.0), (4.0, 1.0), (4.0, 2.0)] {
        let scale = scale_for(page, zoom, ppp);
        let (specs, music, text) = (session.fonts(), session.music_font(), &*library);
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1440.0, 900.0))
            .with_pixels_per_point(ppp)
            .with_accessibility_check(false)
            .wgpu()
            .build_ui_state(
                |ui, frames: &mut Frames| {
                    let page_fonts = PageFonts { music, text, specs };
                    if frames.scene.is_none() {
                        let started = Instant::now();
                        frames.scene = Some(Scene::build(ui.ctx(), page, &page_fonts, scale));
                        frames.build = started.elapsed();
                    }
                    let (selected, lifted) = (HashSet::new(), HashSet::new());
                    let highlight = Highlight {
                        hovered: frames.hovered,
                        ..plain(&selected, &lifted)
                    };
                    let started = Instant::now();
                    let origin = egui::pos2(-700.0, -500.0) + frames.offset;
                    frames.scene.as_ref().unwrap().paint(
                        ui.painter(),
                        origin,
                        &highlight,
                        &COLOURS,
                    );
                    frames.paints.push(started.elapsed());
                },
                Frames {
                    scene: None,
                    hovered: None,
                    offset: egui::Vec2::ZERO,
                    build: Duration::ZERO,
                    paints: Vec::new(),
                },
            );

        // Frame 0: build, first paint, and the upload of the new textures.
        let started = Instant::now();
        harness.step();
        harness.render().unwrap();
        let frame0 = started.elapsed();
        // A frame with nothing new to build or upload costs what the harness's
        // own render and read-back do, which a window does not pay.
        let started = Instant::now();
        harness.step();
        harness.render().unwrap();
        let harness_only = started.elapsed();
        let frames = harness.state_mut();
        let (build, first_paint) = (frames.build, frames.paints[0]);
        frames.paints.clear();

        for i in 0..100 {
            let frames = harness.state_mut();
            frames.hovered = Some(sources[i * 7 % sources.len()]);
            harness.step();
        }
        let hover: Vec<f64> = std::mem::take(&mut harness.state_mut().paints)
            .into_iter()
            .map(ms)
            .collect();
        for i in 0..100 {
            harness.state_mut().offset = egui::vec2(-3.0, -2.0) * i as f32;
            harness.step();
        }
        let pan: Vec<f64> = std::mem::take(&mut harness.state_mut().paints)
            .into_iter()
            .map(ms)
            .collect();
        println!(
            "zoom {zoom} at {ppp}x: frame 0 {:.1} ms (build {:.1}, first paint {:.3}; a frame with nothing new {:.1}); paint hovering {}; paint panning {}",
            ms(frame0),
            ms(build),
            ms(first_paint),
            ms(harness_only),
            summary(hover),
            summary(pan),
        );
    }
}
