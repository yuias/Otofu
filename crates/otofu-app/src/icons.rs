//! The icons of `web/src/components/Icon.svelte`, drawn from the same path
//! data on the same 20-unit grid. Play, Stop and Sounds have no web counterpart,
//! since the web editor does not play; the three signs of breaks are drawn over
//! the page.
//!
//! Each icon is rasterised by tiny-skia at device pixel size into a white
//! coverage texture and tinted with the ink, so one texture serves every
//! colour and both themes.

use std::f32::consts::{FRAC_PI_2, PI};

use eframe::egui::{self, Color32, ColorImage, Id, Pos2, Rect, TextureHandle, TextureOptions};
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

/// Side of the grid the path data is written on.
const GRID: f32 = 20.0;
/// Stroke width of every icon unless a part says otherwise.
const STROKE: f32 = 1.5;
/// Slant of a notehead, in degrees.
const SLANT: f32 = -20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Undo,
    Redo,
    Left,
    Right,
    Minus,
    Plus,
    Down,
    Select,
    Enter,
    Lengths,
    Fold,
    Unfold,
    Grip,
    Check,
    Sharp,
    Flat,
    Natural,
    Dot,
    Insert,
    Overwrite,
    Whole,
    Half,
    Quarter,
    Eighth,
    Sixteenth,
    ThirtySecond,
    Rest,
    Grace,
    Play,
    Stop,
    Sounds,
    Up,
    Close,
    /// A system ends here at a break.
    SystemBreak,
    /// The same for a page.
    PageBreak,
    /// A system's bars are held on it.
    Kept,
}

/// One part of an icon.
enum Part {
    /// An SVG path, stroked with this width.
    Stroke(&'static str, f32),
    /// A filled circle.
    Disc(f32, f32, f32),
    /// A slanted notehead: centre, radii, stroke width, and whether it is
    /// filled instead of stroked.
    Head(f32, f32, f32, f32, f32, bool),
}

use Part::{Disc, Head, Stroke as Line};

impl Icon {
    pub const ALL: [Icon; 36] = [
        Icon::Undo,
        Icon::Redo,
        Icon::Left,
        Icon::Right,
        Icon::Minus,
        Icon::Plus,
        Icon::Down,
        Icon::Select,
        Icon::Enter,
        Icon::Lengths,
        Icon::Fold,
        Icon::Unfold,
        Icon::Grip,
        Icon::Check,
        Icon::Sharp,
        Icon::Flat,
        Icon::Natural,
        Icon::Dot,
        Icon::Insert,
        Icon::Overwrite,
        Icon::Whole,
        Icon::Half,
        Icon::Quarter,
        Icon::Eighth,
        Icon::Sixteenth,
        Icon::ThirtySecond,
        Icon::Rest,
        Icon::Grace,
        Icon::Play,
        Icon::Stop,
        Icon::Sounds,
        Icon::Up,
        Icon::Close,
        Icon::SystemBreak,
        Icon::PageBreak,
        Icon::Kept,
    ];

    /// The name the web editor gives the icon.
    pub fn name(self) -> &'static str {
        match self {
            Icon::Undo => "undo",
            Icon::Redo => "redo",
            Icon::Left => "left",
            Icon::Right => "right",
            Icon::Minus => "minus",
            Icon::Plus => "plus",
            Icon::Down => "down",
            Icon::Select => "select",
            Icon::Enter => "enter",
            Icon::Lengths => "lengths",
            Icon::Fold => "fold",
            Icon::Unfold => "unfold",
            Icon::Grip => "grip",
            Icon::Check => "check",
            Icon::Sharp => "sharp",
            Icon::Flat => "flat",
            Icon::Natural => "natural",
            Icon::Dot => "dot",
            Icon::Insert => "insert",
            Icon::Overwrite => "overwrite",
            Icon::Whole => "Whole",
            Icon::Half => "Half",
            Icon::Quarter => "Quarter",
            Icon::Eighth => "Eighth",
            Icon::Sixteenth => "Sixteenth",
            Icon::ThirtySecond => "ThirtySecond",
            Icon::Rest => "rest",
            Icon::Grace => "grace",
            Icon::Play => "play",
            Icon::Stop => "stop",
            Icon::Sounds => "sounds",
            Icon::Up => "up",
            Icon::Close => "close",
            Icon::SystemBreak => "system-break",
            Icon::PageBreak => "page-break",
            Icon::Kept => "kept",
        }
    }

    fn parts(self) -> &'static [Part] {
        match self {
            Icon::Undo => &[
                Line("M7 4.5 3.5 8 7 11.5", STROKE),
                Line("M4 8h8.5a4 4 0 0 1 0 8H10", STROKE),
            ],
            Icon::Redo => &[
                Line("M13 4.5 16.5 8 13 11.5", STROKE),
                Line("M16 8H7.5a4 4 0 0 0 0 8H10", STROKE),
            ],
            Icon::Left => &[Line("M12 5l-5 5 5 5", STROKE)],
            Icon::Right => &[Line("M8 5l5 5-5 5", STROKE)],
            Icon::Minus => &[Line("M5 10h10", STROKE)],
            Icon::Plus => &[Line("M5 10h10M10 5v10", STROKE)],
            Icon::Down => &[Line("M6 8l4 4 4-4", STROKE)],
            Icon::Up => &[Line("M6 12l4-4 4 4", STROKE)],
            Icon::Close => &[Line("M6 6l8 8M14 6l-8 8", STROKE)],
            // A return arrow.
            Icon::SystemBreak => &[Line(
                "M16 4v5a3 3 0 0 1-3 3H4.5M8 8.5 4.5 12 8 15.5",
                STROKE,
            )],
            // A return arrow in a page.
            Icon::PageBreak => &[
                Line("M3.5 2.5h9l4 4v11h-13z", STROKE),
                Line("M13 8v4H7.5M9.5 10l-2 2 2 2", STROKE),
            ],
            // A padlock.
            Icon::Kept => &[Line("M4.5 9h11v8h-11zM7 9V6.5a3 3 0 0 1 6 0V9", STROKE)],
            Icon::Select => &[Line("M5.5 3.5 15 9.2l-4.3 1.1-2.2 4.2z", STROKE)],
            Icon::Enter => &[
                Line("M4 16l.9-3.6 8.3-8.3 2.7 2.7-8.3 8.3z", STROKE),
                Line("M11.6 5.7l2.7 2.7", STROKE),
            ],
            // A quarter note with an arrow to its right.
            Icon::Lengths => &[
                Head(5.0, 14.2, 3.4, 2.4, 0.0, true),
                Line("M8.1 13.3V2.8M11 9.5h6.5M14.8 6.8l2.7 2.7-2.7 2.7", STROKE),
            ],
            Icon::Fold => &[Line("M11 5 6 10l5 5M15 5l-5 5 5 5", STROKE)],
            Icon::Unfold => &[Line("M5 5l5 5-5 5M9 5l5 5-5 5", STROKE)],
            Icon::Check => &[Line("M5 10.5l3 3 7-7", STROKE)],
            Icon::Grip => &[
                Disc(5.0, 7.0, 1.3),
                Disc(10.0, 7.0, 1.3),
                Disc(15.0, 7.0, 1.3),
                Disc(5.0, 13.0, 1.3),
                Disc(10.0, 13.0, 1.3),
                Disc(15.0, 13.0, 1.3),
            ],
            Icon::Sharp => &[
                Line("M8.2 3v14M11.8 3v14", STROKE),
                Line("M5.5 8.7l9-2.2M5.5 13.5l9-2.2", 2.1),
            ],
            Icon::Flat => &[Line(
                "M7 2.5v14.5c3.8-1.6 6.6-3.7 6.1-5.9-.5-2-3.3-1.9-6.1.2",
                STROKE,
            )],
            Icon::Natural => &[
                Line("M7 2.5v11M13 6.5v11", STROKE),
                Line("M7 8.5l6-1.8M7 13.3l6-1.8", 2.1),
            ],
            Icon::Dot => &[Disc(10.0, 10.0, 2.3)],
            Icon::Insert => &[Line("M5 4v12M8.5 10H16M13 7l3 3-3 3", STROKE)],
            Icon::Overwrite => &[Line("M4 6.5h12v7H4z M7 15l6-10", STROKE)],
            Icon::Play => &[Line("M6.5 4.5v11l9-5.5z", STROKE)],
            Icon::Stop => &[Line("M5.5 5.5h9v9h-9z", STROKE)],
            Icon::Sounds => &[
                Line("M5 3v14M10 3v14M15 3v14", 1.2),
                Disc(5.0, 7.5, 2.4),
                Disc(10.0, 12.5, 2.4),
                Disc(15.0, 9.0, 2.4),
            ],
            Icon::Whole => &[Head(10.0, 10.0, 4.6, 3.1, 1.7, false)],
            Icon::Half => &[
                Head(7.6, 14.2, 3.4, 2.4, STROKE, false),
                Line("M10.7 13.3V2.8", STROKE),
            ],
            Icon::Quarter => &[
                Head(7.6, 14.2, 3.4, 2.4, 0.0, true),
                Line("M10.7 13.3V2.8", STROKE),
            ],
            Icon::Eighth => &[
                Head(7.6, 14.2, 3.4, 2.4, 0.0, true),
                Line("M10.7 13.3V2.8", STROKE),
                Line("M10.7 2.8c.3 2.6 4.3 3.2 4 6.6", STROKE),
            ],
            Icon::Sixteenth => &[
                Head(7.6, 14.2, 3.4, 2.4, 0.0, true),
                Line("M10.7 13.3V2.8", STROKE),
                Line("M10.7 2.8c.3 2.6 4.3 3.2 4 6.6", STROKE),
                Line("M10.7 6c.3 2.6 4.3 3.2 4 6.6", STROKE),
            ],
            Icon::ThirtySecond => &[
                Head(7.6, 14.2, 3.4, 2.4, 0.0, true),
                Line("M10.7 13.3V2.8", STROKE),
                Line("M10.7 2.8c.3 2.6 4.3 3.2 4 6.6", STROKE),
                Line("M10.7 6c.3 2.6 4.3 3.2 4 6.6", STROKE),
                Line("M10.7 9.2c.3 2.6 4.3 3.2 4 6.6", STROKE),
            ],
            // An eighth rest.
            Icon::Rest => &[
                Disc(7.2, 6.6, 1.9),
                Line("M7.2 8.3c1.9.8 4.1.3 6.1-2.3L9.2 17", STROKE),
            ],
            // A small eighth note with a stroke through its stem.
            Icon::Grace => &[
                Head(8.0, 13.6, 2.7, 2.0, 0.0, true),
                Line("M10.5 13V4.5", STROKE),
                Line("M10.5 4.5c.2 2.2 3.4 2.8 3.2 5.6", STROKE),
                Line("M7.2 10.8l7.4-5", 1.2),
            ],
        }
    }

    /// White coverage of the icon on a `px` x `px` image.
    fn coverage(self, px: u32) -> ColorImage {
        let mut pixmap = Pixmap::new(px, px).expect("an icon is at least one pixel");
        let mut paint = Paint::default();
        paint.set_color_rgba8(255, 255, 255, 255);
        paint.anti_alias = true;
        let scale = Transform::from_scale(px as f32 / GRID, px as f32 / GRID);
        for part in self.parts() {
            match *part {
                Part::Stroke(d, width) => {
                    pixmap.stroke_path(&parse(d), &paint, &round_stroke(width), scale, None);
                }
                Part::Disc(cx, cy, r) => {
                    let disc = PathBuilder::from_circle(cx, cy, r).expect("a disc has a radius");
                    pixmap.fill_path(&disc, &paint, FillRule::Winding, scale, None);
                }
                Part::Head(cx, cy, rx, ry, width, filled) => {
                    let oval = tiny_skia::Rect::from_xywh(cx - rx, cy - ry, 2.0 * rx, 2.0 * ry)
                        .and_then(PathBuilder::from_oval)
                        .and_then(|oval| oval.transform(Transform::from_rotate_at(SLANT, cx, cy)))
                        .expect("a notehead has a size");
                    if filled {
                        pixmap.fill_path(&oval, &paint, FillRule::Winding, scale, None);
                    } else {
                        pixmap.stroke_path(&oval, &paint, &round_stroke(width), scale, None);
                    }
                }
            }
        }
        // tiny-skia stores premultiplied RGBA, which is what egui wants.
        ColorImage::from_rgba_premultiplied([px as usize; 2], pixmap.data())
    }
}

fn round_stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}

/// Draws `icon` `size` points square, centred on `centre`, in `ink`.
pub fn paint(ui: &egui::Ui, icon: Icon, centre: Pos2, size: f32, ink: Color32) {
    let ctx = ui.ctx();
    let ppp = ctx.pixels_per_point();
    let px = (size * ppp).round().max(1.0) as u32;
    let id = Id::unique(("otofu-icon", icon, px));
    let texture = match ctx.data(|data| data.get_temp::<TextureHandle>(id)) {
        Some(texture) => texture,
        None => {
            let texture = ctx.load_texture(
                format!("icon-{}-{px}", icon.name()),
                icon.coverage(px),
                TextureOptions::LINEAR,
            );
            ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
            texture
        }
    };
    // Aligned to device pixels so the stroke is as sharp as it was drawn.
    let side = px as f32 / ppp;
    let min = ((centre - egui::Vec2::splat(side / 2.0)) * ppp).round() / ppp;
    ui.painter().image(
        texture.id(),
        Rect::from_min_size(min, egui::Vec2::splat(side)),
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        ink,
    );
}

/// Reads the subset of SVG path data the icons use: absolute and relative
/// `M L H V C A Z`, with implicit repeats. Arcs are circular, as in the icons.
fn parse(d: &str) -> Path {
    let bytes = d.as_bytes();
    let mut at = 0;
    let mut builder = PathBuilder::new();
    let (mut x, mut y) = (0.0_f32, 0.0_f32);
    let (mut start_x, mut start_y) = (0.0_f32, 0.0_f32);
    let mut command = b' ';

    // A number ends where the next begins: `-6.1.2` is -6.1 then .2.
    let number = |at: &mut usize| -> f32 {
        while bytes[*at] == b' ' || bytes[*at] == b',' {
            *at += 1;
        }
        let from = *at;
        if bytes[*at] == b'-' {
            *at += 1;
        }
        let mut dot = false;
        while *at < bytes.len() {
            match bytes[*at] {
                b'0'..=b'9' => {}
                b'.' if !dot => dot = true,
                _ => break,
            }
            *at += 1;
        }
        d[from..*at].parse().expect("path data holds numbers")
    };

    loop {
        while at < bytes.len() && (bytes[at] == b' ' || bytes[at] == b',') {
            at += 1;
        }
        if at >= bytes.len() {
            break;
        }
        if bytes[at].is_ascii_alphabetic() {
            command = bytes[at];
            at += 1;
            if command == b'z' || command == b'Z' {
                builder.close();
                (x, y) = (start_x, start_y);
                continue;
            }
        }
        let relative = command.is_ascii_lowercase();
        let (ox, oy) = if relative { (x, y) } else { (0.0, 0.0) };
        match command.to_ascii_uppercase() {
            b'M' => {
                (x, y) = (ox + number(&mut at), oy + number(&mut at));
                (start_x, start_y) = (x, y);
                builder.move_to(x, y);
                // Further pairs after a move are lines.
                command = if relative { b'l' } else { b'L' };
            }
            b'L' => {
                (x, y) = (ox + number(&mut at), oy + number(&mut at));
                builder.line_to(x, y);
            }
            b'H' => {
                x = ox + number(&mut at);
                builder.line_to(x, y);
            }
            b'V' => {
                y = oy + number(&mut at);
                builder.line_to(x, y);
            }
            b'C' => {
                let c1 = (ox + number(&mut at), oy + number(&mut at));
                let c2 = (ox + number(&mut at), oy + number(&mut at));
                (x, y) = (ox + number(&mut at), oy + number(&mut at));
                builder.cubic_to(c1.0, c1.1, c2.0, c2.1, x, y);
            }
            b'A' => {
                let radius = number(&mut at);
                let _ry = number(&mut at);
                let _rotation = number(&mut at);
                let large = number(&mut at) != 0.0;
                let sweep = number(&mut at) != 0.0;
                let end = (ox + number(&mut at), oy + number(&mut at));
                arc(&mut builder, (x, y), end, radius, large, sweep);
                (x, y) = end;
            }
            other => panic!("path command {} is not one the icons use", other as char),
        }
    }
    builder.finish().expect("an icon path has points")
}

/// Appends a circular arc as cubics of at most a quarter turn each.
fn arc(
    builder: &mut PathBuilder,
    from: (f32, f32),
    to: (f32, f32),
    radius: f32,
    large: bool,
    sweep: bool,
) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let chord = dx.hypot(dy);
    let rise = (radius * radius - chord * chord / 4.0).max(0.0).sqrt();
    let (mid_x, mid_y) = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    // The two centres lie either side of the chord; the one that gives a
    // sweep over or under half a turn, as asked, is the arc's.
    let (centre, delta) = [1.0_f32, -1.0]
        .into_iter()
        .map(|side| {
            let centre = (
                mid_x - side * rise * dy / chord,
                mid_y + side * rise * dx / chord,
            );
            let start = (from.1 - centre.1).atan2(from.0 - centre.0);
            let end = (to.1 - centre.1).atan2(to.0 - centre.0);
            let mut delta = end - start;
            if sweep && delta < 0.0 {
                delta += 2.0 * PI;
            } else if !sweep && delta > 0.0 {
                delta -= 2.0 * PI;
            }
            (centre, delta)
        })
        .find(|(_, delta)| (delta.abs() > PI + 1e-4) == large)
        .expect("the radius reaches both ends");
    let start = (from.1 - centre.1).atan2(from.0 - centre.0);
    let steps = (delta.abs() / FRAC_PI_2).ceil().max(1.0) as usize;
    let step = delta / steps as f32;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    for i in 0..steps {
        let (a0, a1) = (start + step * i as f32, start + step * (i + 1) as f32);
        let point = |a: f32| (centre.0 + radius * a.cos(), centre.1 + radius * a.sin());
        let (p0, p3) = (point(a0), point(a1));
        builder.cubic_to(
            p0.0 - k * radius * a0.sin(),
            p0.1 + k * radius * a0.cos(),
            p3.0 + k * radius * a1.sin(),
            p3.1 - k * radius * a1.cos(),
            p3.0,
            p3.1,
        );
    }
}
