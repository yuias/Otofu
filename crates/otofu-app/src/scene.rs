//! The page renderer.
//!
//! Glyphs, text and filled paths are rasterised once by tiny-skia into
//! coverage atlases at device pixel size, and drawn as quads tinted with the
//! ink. Axis-aligned lines are rects snapped to the device pixel grid. Other
//! lines and stroked paths are epaint strokes. Hover, selection, the muted
//! text and a drag's lift only change what `paint` emits, so none of them
//! rebuilds the scene.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

use eframe::egui::{
    self, Color32, ColorImage, Mesh, Pos2, Rect, Shape, TextureHandle, TextureId, TextureOptions,
    epaint,
};
use otofu_drawlist::{
    DrawItem, FontSpec, Ink, Line, LineCap, Page, Paint, Path, PathCommand, Point, Source,
    rotate_quarter_turns,
};
use otofu_font::{FontLibrary, SmuflFont};

/// Pixels along one side of an atlas page, and of one raster job. Smaller
/// pages than the 4096 px a GPU allows use less memory at no cost in time.
const ATLAS_SIDE: usize = 1024;

/// Sub-pixel positions per axis a glyph is rasterised at, so that two glyphs
/// within a quarter pixel of each other share a raster.
const BINS: f32 = 4.0;

pub struct PageFonts<'a> {
    pub music: &'a SmuflFont,
    pub text: &'a FontLibrary,
    pub specs: &'a [FontSpec],
}

pub struct PageColours {
    pub paper: Color32,
    pub selected: Color32,
    pub hovered: Color32,
}

pub struct Highlight<'a> {
    pub selected: &'a HashSet<Source>,
    pub hovered: Option<Source>,
    /// Not drawn: the text being typed over.
    pub muted: Option<Source>,
    /// Items whose source id is here are drawn `lift` points lower (negative = up).
    pub lifted: &'a HashSet<u64>,
    pub lift: f32,
}

impl Highlight<'_> {
    /// The colour an item is drawn in, or `None` for an item that is not drawn.
    fn colour(&self, source: Option<Source>, ink: Ink, colours: &PageColours) -> Option<Color32> {
        if let Some(source) = source {
            if Some(source) == self.muted {
                return None;
            }
            if self.selected.contains(&source) {
                return Some(colours.selected);
            }
            if Some(source) == self.hovered {
                return Some(colours.hovered);
            }
        }
        let (r, g, b) = ink.channels();
        Some(Color32::from_rgb(r, g, b))
    }
}

/// A rectangle of an atlas page, drawn at `px` (device pixels from the page's
/// top-left corner).
struct Quad {
    tex: usize,
    px: [i32; 4],
    uv: Rect,
    item: u32,
}

/// A snapped axis-aligned line.
struct Solid {
    px: [i32; 4],
    item: u32,
}

/// A slanted line or a flattened stroked path, in device pixels.
struct Stroke {
    points: Vec<Pos2>,
    width: f32,
    item: u32,
}

pub struct Scene {
    textures: Vec<TextureHandle>,
    quads: Vec<Quad>,
    solids: Vec<Solid>,
    strokes: Vec<Stroke>,
    /// Source and ink of every item that drew something, indexed by `item`.
    items: Vec<(Option<Source>, Ink)>,
    size_px: (f32, f32),
}

/// One tiny-skia fill: `path` clipped to the `w` × `h` pixels at (`x0`, `y0`).
struct Job {
    path: Arc<tiny_skia::Path>,
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
}

/// Shelf-packed coverage pages, as premultiplied white.
struct Atlas {
    side: usize,
    pages: Vec<Vec<Color32>>,
    x: usize,
    y: usize,
    shelf: usize,
}

impl Atlas {
    fn put(&mut self, pixmap: &tiny_skia::Pixmap) -> (usize, Rect) {
        let (w, h) = (pixmap.width() as usize, pixmap.height() as usize);
        if self.pages.is_empty() {
            self.pages
                .push(vec![Color32::TRANSPARENT; self.side * self.side]);
        }
        if self.x + w > self.side {
            self.x = 0;
            self.y += self.shelf + 1;
            self.shelf = 0;
        }
        if self.y + h > self.side {
            self.pages
                .push(vec![Color32::TRANSPARENT; self.side * self.side]);
            (self.x, self.y, self.shelf) = (0, 0, 0);
        }
        let (x, y) = (self.x, self.y);
        // One empty pixel between rasters keeps linear filtering from ever
        // reading a neighbour, should a texture be sampled that way.
        self.x += w + 1;
        self.shelf = self.shelf.max(h);
        let page = self.pages.last_mut().expect("a page was pushed above");
        for (row, pixels) in pixmap.pixels().chunks_exact(w).enumerate() {
            for (col, pixel) in pixels.iter().enumerate() {
                page[(y + row) * self.side + x + col] = Color32::from_white_alpha(pixel.alpha());
            }
        }
        let rect = Rect::from_min_max(
            egui::pos2(x as f32, y as f32),
            egui::pos2((x + w) as f32, (y + h) as f32),
        );
        (self.pages.len() - 1, rect)
    }
}

/// The device-pixel rect an axis-aligned line is drawn as, `[x0, y0, x1, y1]`:
/// at least one pixel thick, so that a staff line never fades out at a small
/// zoom, and on whole pixels. `None` for a slanted line.
pub fn snapped_rect(line: &Line, scale: f32) -> Option<[i32; 4]> {
    // Round and square caps reach half the thickness past the end points.
    let reach = match line.cap {
        LineCap::Butt => 0.0,
        _ => line.thickness / 2.0,
    };
    let thickness = (line.thickness * scale).round().max(1.0);
    // The span between two rounded ends, kept at one pixel at least.
    let span = |a: f32, b: f32| {
        let (from, to) = ((a * scale).round(), (b * scale).round());
        (from as i32, to.max(from + 1.0) as i32)
    };
    if (line.from.y - line.to.y).abs() < 1e-4 {
        let (x0, x1) = span(
            line.from.x.min(line.to.x) - reach,
            line.from.x.max(line.to.x) + reach,
        );
        let y0 = (line.from.y * scale - thickness / 2.0).round();
        Some([x0, y0 as i32, x1, (y0 + thickness) as i32])
    } else if (line.from.x - line.to.x).abs() < 1e-4 {
        let (y0, y1) = span(
            line.from.y.min(line.to.y) - reach,
            line.from.y.max(line.to.y) + reach,
        );
        let x0 = (line.from.x * scale - thickness / 2.0).round();
        Some([x0 as i32, y0, (x0 + thickness) as i32, y1])
    } else {
        None
    }
}

/// `path` with every point sent through `map`, or `None` for an empty path.
pub(crate) fn skia_path(
    path: &Path,
    mut map: impl FnMut(Point) -> (f32, f32),
) -> Option<tiny_skia::Path> {
    let mut builder = tiny_skia::PathBuilder::new();
    for command in &path.commands {
        match *command {
            PathCommand::MoveTo(p) => {
                let (x, y) = map(p);
                builder.move_to(x, y);
            }
            PathCommand::LineTo(p) => {
                let (x, y) = map(p);
                builder.line_to(x, y);
            }
            PathCommand::QuadTo { control, to } => {
                let ((cx, cy), (x, y)) = (map(control), map(to));
                builder.quad_to(cx, cy, x, y);
            }
            PathCommand::CubicTo {
                control1,
                control2,
                to,
            } => {
                let ((ax, ay), (bx, by), (x, y)) = (map(control1), map(control2), map(to));
                builder.cubic_to(ax, ay, bx, by, x, y);
            }
            PathCommand::Close => builder.close(),
        }
    }
    builder.finish()
}

/// One polyline per subpath of `path`, in device pixels, with curves cut into
/// segments of about 4 px.
fn flatten(path: &Path, scale: f32) -> Vec<Vec<Pos2>> {
    let at = |p: Point| egui::pos2(p.x * scale, p.y * scale);
    let segments =
        |from: Pos2, to: Pos2| (from.distance(to) / 4.0).ceil().clamp(2.0, 64.0) as usize;
    let mut out: Vec<Vec<Pos2>> = Vec::new();
    let (mut current, mut start) = (Pos2::ZERO, Pos2::ZERO);
    for command in &path.commands {
        match *command {
            PathCommand::MoveTo(p) => {
                current = at(p);
                start = current;
                out.push(vec![current]);
            }
            PathCommand::LineTo(p) => {
                current = at(p);
                out.last_mut()
                    .expect("a path starts with MoveTo")
                    .push(current);
            }
            PathCommand::QuadTo { control, to } => {
                let (c, e) = (at(control), at(to));
                let n = segments(current, e);
                let line = out.last_mut().expect("a path starts with MoveTo");
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    line.push(egui::pos2(
                        u * u * current.x + 2.0 * u * t * c.x + t * t * e.x,
                        u * u * current.y + 2.0 * u * t * c.y + t * t * e.y,
                    ));
                }
                current = e;
            }
            PathCommand::CubicTo {
                control1,
                control2,
                to,
            } => {
                let (c1, c2, e) = (at(control1), at(control2), at(to));
                let n = segments(current, e);
                let line = out.last_mut().expect("a path starts with MoveTo");
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    line.push(egui::pos2(
                        a * current.x + b * c1.x + c * c2.x + d * e.x,
                        a * current.y + b * c1.y + c * c2.y + d * e.y,
                    ));
                }
                current = e;
            }
            PathCommand::Close => {
                out.last_mut()
                    .expect("a path starts with MoveTo")
                    .push(start);
                current = start;
            }
        }
    }
    out
}

/// The coverage of `job`'s pixels, or `None` where nothing is covered.
fn rasterise(job: &Job) -> Option<tiny_skia::Pixmap> {
    let mut pixmap = tiny_skia::Pixmap::new(job.w as u32, job.h as u32)?;
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(0, 0, 0, 255);
    paint.anti_alias = true;
    pixmap.fill_path(
        &job.path,
        &paint,
        tiny_skia::FillRule::Winding,
        tiny_skia::Transform::from_translate(-job.x0 as f32, -job.y0 as f32),
        None,
    );
    pixmap
        .pixels()
        .iter()
        .any(|pixel| pixel.alpha() > 0)
        .then_some(pixmap)
}

/// Queues the fills that cover `path`'s pixel bounds in squares of at most
/// `side` px, and returns their indices in `jobs`.
fn push_jobs(jobs: &mut Vec<Job>, path: tiny_skia::Path, side: i32) -> Range<usize> {
    let bounds = path.bounds();
    let (x0, y0) = (bounds.left().floor() as i32, bounds.top().floor() as i32);
    let x1 = (bounds.right().ceil() as i32).max(x0 + 1);
    let y1 = (bounds.bottom().ceil() as i32).max(y0 + 1);
    let path = Arc::new(path);
    let first = jobs.len();
    for y in (y0..y1).step_by(side as usize) {
        for x in (x0..x1).step_by(side as usize) {
            jobs.push(Job {
                path: path.clone(),
                x0: x,
                y0: y,
                w: (x1 - x).min(side),
                h: (y1 - y).min(side),
            });
        }
    }
    first..jobs.len()
}

/// The pixel and sub-pixel bin a coordinate falls in; a coordinate that
/// rounds up to the next pixel's edge goes to that pixel's bin 0.
fn bin(coordinate: f32) -> (i32, u8) {
    let pixel = coordinate.floor();
    match ((coordinate - pixel) * BINS).round() as u8 {
        4 => (pixel as i32 + 1, 0),
        bin => (pixel as i32, bin),
    }
}

/// A glyph or text character as the scene draws it.
type GlyphKey = (Option<usize>, u16, u32, u8);

impl Scene {
    /// `scale` is device pixels per staff space (zoom × pixels_per_point).
    pub fn build(ctx: &egui::Context, page: &Page, fonts: &PageFonts, scale: f32) -> Scene {
        let side = ATLAS_SIDE.min(ctx.input(|i| i.max_texture_side));

        // First, collect every raster to make and every quad that uses one.
        let mut jobs: Vec<Job> = Vec::new();
        // A glyph's raster is shared by every occurrence in the same sub-pixel bin.
        let mut glyph_jobs: HashMap<(GlyphKey, u8, u8), Range<usize>> = HashMap::new();
        // The outline of a glyph by (face, id), where the face is `None` for music.
        let mut outlines: HashMap<(Option<usize>, u16), Arc<Path>> = HashMap::new();
        // (job, page px of the job's origin, item)
        let mut pending: Vec<(usize, i32, i32, u32)> = Vec::new();
        let mut items = Vec::new();
        let (mut solids, mut strokes) = (Vec::new(), Vec::new());

        for item in &page.items {
            let index = items.len() as u32;
            match &item.draw {
                DrawItem::Glyph(glyph) => {
                    items.push((item.source, glyph.ink));
                    let Some(id) = fonts.music.glyph_id_for_codepoint(glyph.codepoint) else {
                        continue;
                    };
                    let outline = outlines
                        .entry((None, id.0))
                        .or_insert_with(|| Arc::new(fonts.music.outline_of(id)))
                        .clone();
                    let key = (None, id.0, glyph.scale.to_bits(), glyph.rotation % 4);
                    place_glyph(
                        &mut jobs,
                        &mut glyph_jobs,
                        &mut pending,
                        (key, glyph.origin, glyph.scale, &outline),
                        (scale, side as i32, index),
                    );
                }
                DrawItem::Text(text) => {
                    items.push((item.source, text.ink));
                    for placed in fonts.text.place_text(text, &fonts.specs[text.font.0]) {
                        let outline = outlines
                            .entry((Some(placed.font), placed.id.0))
                            .or_insert_with(|| {
                                Arc::new(fonts.text.text()[placed.font].outline_of(placed.id))
                            })
                            .clone();
                        let key = (Some(placed.font), placed.id.0, placed.size.to_bits(), 0);
                        place_glyph(
                            &mut jobs,
                            &mut glyph_jobs,
                            &mut pending,
                            (key, placed.origin, placed.size, &outline),
                            (scale, side as i32, index),
                        );
                    }
                }
                DrawItem::Line(line) => {
                    items.push((item.source, line.ink));
                    match snapped_rect(line, scale) {
                        Some(px) => solids.push(Solid { px, item: index }),
                        None => strokes.push(Stroke {
                            points: vec![
                                egui::pos2(line.from.x * scale, line.from.y * scale),
                                egui::pos2(line.to.x * scale, line.to.y * scale),
                            ],
                            width: line.thickness * scale,
                            item: index,
                        }),
                    }
                }
                DrawItem::Path { ink, path, paint } => {
                    items.push((item.source, *ink));
                    match paint {
                        Paint::Fill => {
                            let Some(path) = skia_path(path, |p| (p.x * scale, p.y * scale)) else {
                                continue;
                            };
                            for job in push_jobs(&mut jobs, path, side as i32) {
                                pending.push((job, 0, 0, index));
                            }
                        }
                        Paint::Stroke { width, .. } => {
                            for points in flatten(path, scale) {
                                strokes.push(Stroke {
                                    points,
                                    width: width * scale,
                                    item: index,
                                });
                            }
                        }
                    }
                }
            }
        }

        // Rasterise on every core. A thread takes the next job when it is
        // free, so one long slur does not leave the others idle.
        let results: Vec<OnceLock<Option<tiny_skia::Pixmap>>> =
            jobs.iter().map(|_| OnceLock::new()).collect();
        let next = AtomicUsize::new(0);
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(job) = jobs.get(i) else { break };
                        let _ = results[i].set(rasterise(job));
                    }
                });
            }
        });

        // Pack the coverage into atlas pages and emit the quads.
        let mut atlas = Atlas {
            side,
            pages: Vec::new(),
            x: 0,
            y: 0,
            shelf: 0,
        };
        let placed: Vec<Option<(usize, Rect)>> = results
            .into_iter()
            .map(|result| Some(atlas.put(&result.into_inner().flatten()?)))
            .collect();
        let mut quads: Vec<Quad> = pending
            .into_iter()
            .filter_map(|(job, dx, dy, item)| {
                let (tex, uv) = placed[job]?;
                let job = &jobs[job];
                let (x, y) = (dx + job.x0, dy + job.y0);
                Some(Quad {
                    tex,
                    px: [x, y, x + job.w, y + job.h],
                    uv,
                    item,
                })
            })
            .collect();

        // The last page is uploaded only as far down as it is used.
        let used = (atlas.y + atlas.shelf).clamp(1, side);
        let last = atlas.pages.len().saturating_sub(1);
        let height = |page: usize| if page == last { used } else { side };
        for quad in &mut quads {
            let (w, h) = (side as f32, height(quad.tex) as f32);
            quad.uv = Rect::from_min_max(
                egui::pos2(quad.uv.min.x / w, quad.uv.min.y / h),
                egui::pos2(quad.uv.max.x / w, quad.uv.max.y / h),
            );
        }
        let textures = atlas
            .pages
            .into_iter()
            .enumerate()
            .map(|(i, mut pixels)| {
                pixels.truncate(height(i) * side);
                ctx.load_texture(
                    format!("page-atlas-{i}"),
                    ColorImage::new([side, height(i)], pixels),
                    TextureOptions::NEAREST,
                )
            })
            .collect();

        Scene {
            textures,
            quads,
            solids,
            strokes,
            items,
            size_px: (
                page.size.width_mm / page.staff_space_mm * scale,
                page.size.height_mm / page.staff_space_mm * scale,
            ),
        }
    }

    /// Draws the page with its top-left corner at `top_left`, rounded to a
    /// device pixel so that the atlas quads and the snapped rects stay on the
    /// pixel grid. The scene must be built again when `pixels_per_point`
    /// changes, or the quads would be resampled.
    pub fn paint(
        &self,
        painter: &egui::Painter,
        top_left: Pos2,
        highlight: &Highlight,
        colours: &PageColours,
    ) {
        let ppp = painter.ctx().pixels_per_point();
        let (ox, oy) = ((top_left.x * ppp).round(), (top_left.y * ppp).round());
        let clip = painter.clip_rect();
        // The clip rectangle in device pixels from the page's corner.
        let clip_px = [
            clip.min.x * ppp - ox,
            clip.min.y * ppp - oy,
            clip.max.x * ppp - ox,
            clip.max.y * ppp - oy,
        ];
        let lift_px = (highlight.lift * ppp).round() as i32;
        let lift_of = |item: u32| match self.items[item as usize].0 {
            Some(source) if highlight.lifted.contains(&source.id) => lift_px,
            _ => 0,
        };
        let colour_of = |item: u32| {
            let (source, ink) = self.items[item as usize];
            highlight.colour(source, ink, colours)
        };
        let visible = |px: &[i32; 4], lift: i32| {
            px[2] as f32 > clip_px[0]
                && (px[0] as f32) < clip_px[2]
                && (px[3] + lift) as f32 > clip_px[1]
                && ((px[1] + lift) as f32) < clip_px[3]
        };
        let to_points = |x: i32, y: i32| egui::pos2((x as f32 + ox) / ppp, (y as f32 + oy) / ppp);
        let rect_of = |px: &[i32; 4], lift: i32| {
            Rect::from_min_max(
                to_points(px[0], px[1] + lift),
                to_points(px[2], px[3] + lift),
            )
        };

        painter.rect_filled(
            Rect::from_min_max(
                to_points(0, 0),
                egui::pos2((self.size_px.0 + ox) / ppp, (self.size_px.1 + oy) / ppp),
            ),
            0.0,
            colours.paper,
        );

        let mut meshes: Vec<Mesh> = self
            .textures
            .iter()
            .map(|texture| Mesh::with_texture(texture.id()))
            .collect();
        for quad in &self.quads {
            let lift = lift_of(quad.item);
            if !visible(&quad.px, lift) {
                continue;
            }
            if let Some(colour) = colour_of(quad.item) {
                meshes[quad.tex].add_rect_with_uv(rect_of(&quad.px, lift), quad.uv, colour);
            }
        }
        // The white texel, not `rect_filled`, which would feather the edges
        // that the snapping put on whole pixels.
        let mut solid = Mesh::with_texture(TextureId::default());
        let white = Rect::from_min_max(epaint::WHITE_UV, epaint::WHITE_UV);
        for rect in &self.solids {
            let lift = lift_of(rect.item);
            if !visible(&rect.px, lift) {
                continue;
            }
            if let Some(colour) = colour_of(rect.item) {
                solid.add_rect_with_uv(rect_of(&rect.px, lift), white, colour);
            }
        }
        for mesh in meshes {
            if !mesh.is_empty() {
                painter.add(Shape::mesh(mesh));
            }
        }
        if !solid.is_empty() {
            painter.add(Shape::mesh(solid));
        }

        for stroke in &self.strokes {
            let lift = lift_of(stroke.item) as f32;
            let Some(colour) = colour_of(stroke.item) else {
                continue;
            };
            let points: Vec<Pos2> = stroke
                .points
                .iter()
                .map(|p| egui::pos2((p.x + ox) / ppp, (p.y + lift + oy) / ppp))
                .collect();
            let width = stroke.width / ppp;
            if Rect::from_points(&points).expand(width).intersects(clip) {
                painter.add(Shape::line(points, egui::Stroke::new(width, colour)));
            }
        }
    }
}

/// Queues the raster of one glyph in its sub-pixel bin, once per bin, and the
/// quads that draw it.
fn place_glyph(
    jobs: &mut Vec<Job>,
    glyph_jobs: &mut HashMap<(GlyphKey, u8, u8), Range<usize>>,
    pending: &mut Vec<(usize, i32, i32, u32)>,
    (key, origin, size, outline): (GlyphKey, Point, f32, &Path),
    (scale, side, item): (f32, i32, u32),
) {
    let ((ix, bx), (iy, by)) = (bin(origin.x * scale), bin(origin.y * scale));
    let rotation = key.3;
    let range = glyph_jobs
        .entry((key, bx, by))
        .or_insert_with(|| {
            let (shift_x, shift_y) = (bx as f32 / BINS, by as f32 / BINS);
            let path = skia_path(outline, |p| {
                let (x, y) = rotate_quarter_turns(p.x * size, p.y * size, rotation);
                (x * scale + shift_x, y * scale + shift_y)
            });
            path.map_or(0..0, |path| push_jobs(jobs, path, side))
        })
        .clone();
    pending.extend(range.map(|job| (job, ix, iy, item)));
}
