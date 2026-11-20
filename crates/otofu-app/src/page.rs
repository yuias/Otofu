//! The workspace: the page on its paper, over the dotted background.

use std::collections::HashSet;

use eframe::egui::{
    self, Color32, CornerRadius, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, vec2,
};
use otofu_drawlist::{Point, Rect as PageRect};

use crate::{
    editor::Editor,
    prefs::Paper,
    scene::{Highlight, PageColours, PageFonts, Scene},
    style::{page_shadows, palette_of},
};

/// The room kept around the sheet, on the web's `main`.
const PAD_SIDE: f32 = 24.0;
const PAD_TOP: f32 = 28.0;
const PAD_BOTTOM: f32 = 48.0;
/// The background's dots: one in the middle of every tile.
const DOT_PITCH: f32 = 20.0;
const DOT_RADIUS: f32 = 1.0;
/// How far the pointer must travel before a click becomes a sweep, in logical
/// points. A hand holding a mouse still is never quite still.
const SLIP: f32 = 4.0;

/// The colour of the paper on screen, the same in either theme.
pub fn paper_colour(paper: Paper) -> Color32 {
    match paper {
        Paper::Neutral => Color32::from_rgb(0xf3, 0xf3, 0xf1),
        Paper::Warm => Color32::from_rgb(0xf7, 0xf4, 0xec),
        Paper::White => Color32::WHITE,
    }
}

/// A scene and what it was built for.
struct Built {
    scene: Scene,
    index: usize,
    zoom: f32,
    pixels_per_point: f32,
}

/// Draws the page the editor shows. The scene is built again only when it
/// would come out different: another page, another zoom or screen density, or
/// an edit that changed the page. Hover and selection are not part of it.
#[derive(Default)]
pub struct PageView {
    built: Option<Built>,
    /// Where the button went down on the paper, while it is down.
    press: Option<Pos2>,
    sheet: Option<Rect>,
}

impl PageView {
    /// Drops the scene, after the page shown was edited or the document
    /// replaced.
    pub fn invalidate(&mut self) {
        self.built = None;
    }

    /// Where the sheet was drawn, in screen points, for the tests that aim the
    /// pointer at the music.
    pub fn sheet(&self) -> Option<Rect> {
        self.sheet
    }

    /// Fills the `Ui` with the workspace, and tells the editor how large it
    /// is so that a fitted zoom follows the window.
    pub fn show(&mut self, ui: &mut Ui, editor: &mut Editor, paper: Paper) {
        let p = palette_of(ui);
        let room = ui.available_size();
        // The web measures the content box of `main`, inside its padding, and
        // the editor's gutter comes off that again. Fitting to the same box
        // gives the web's zoom for the same window.
        editor.resize(room.x - 2.0 * PAD_SIDE, room.y - PAD_TOP - PAD_BOTTOM);
        let Some(page) = editor.page() else { return };
        let zoom = editor.zoom();
        let index = editor.index();
        let ppp = ui.ctx().pixels_per_point();
        let stale = self.built.as_ref().is_none_or(|built| {
            built.index != index
                || built.zoom.to_bits() != zoom.to_bits()
                || built.pixels_per_point.to_bits() != ppp.to_bits()
        });
        if stale {
            let session = editor.doc().session();
            let fonts = PageFonts {
                music: session.music_font(),
                text: editor.doc().text_fonts(),
                specs: session.fonts(),
            };
            self.built = Some(Built {
                scene: Scene::build(ui.ctx(), page, &fonts, zoom * ppp),
                index,
                zoom,
                pixels_per_point: ppp,
            });
        }
        let built = self.built.as_ref().expect("the scene was built above");

        let size = vec2(
            page.size.width_mm / page.staff_space_mm * zoom,
            page.size.height_mm / page.staff_space_mm * zoom,
        );
        let colours = PageColours {
            paper: paper_colour(paper),
            selected: p.selected,
            hovered: p.hovered,
        };
        let dark = ui.visuals().dark_mode;
        // A page wider than the window is reached by scrolling to the right.
        ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            let content = vec2(
                room.x.max(PAD_SIDE * 2.0 + size.x),
                PAD_TOP + size.y + PAD_BOTTOM,
            );
            let (rect, _) = ui.allocate_exact_size(content, Sense::hover());
            let painter = ui.painter();
            let clip = painter.clip_rect();

            // The dots scroll with the page, as the web's `main` draws them.
            let first = |from: f32, origin: f32| {
                origin + DOT_PITCH / 2.0 + ((from - origin) / DOT_PITCH).floor() * DOT_PITCH
            };
            let mut x = first(clip.left(), rect.left());
            while x <= clip.right() + DOT_RADIUS {
                let mut y = first(clip.top(), rect.top());
                while y <= clip.bottom() + DOT_RADIUS {
                    painter.circle_filled(egui::pos2(x, y), DOT_RADIUS, p.dot);
                    y += DOT_PITCH;
                }
                x += DOT_PITCH;
            }

            // The sheet sits where the paint will round it to, so that the
            // shadow and the paper share their edges.
            let left =
                rect.left() + PAD_SIDE + ((rect.width() - 2.0 * PAD_SIDE - size.x) / 2.0).max(0.0);
            let top_left = Pos2::new(
                (left * ppp).round() / ppp,
                ((rect.top() + PAD_TOP) * ppp).round() / ppp,
            );
            for shadow in page_shadows(dark) {
                painter.add(shadow.as_shape(Rect::from_min_size(top_left, size), 0.0));
            }

            // Only the sheet answers to the pointer, so that a press in the
            // gutter scrolls instead.
            let sheet = Rect::from_min_size(top_left, size);
            self.sheet = Some(sheet);
            let response = ui.interact(
                sheet,
                ui.make_persistent_id("paper"),
                Sense::click_and_drag(),
            );
            let to_page = |at: Pos2| {
                let at = (at - top_left) / zoom;
                Point::new(at.x, at.y)
            };
            let (here, primary, shift) = ui.input(|input| {
                (
                    input.pointer.latest_pos(),
                    input.pointer.primary_down(),
                    input.modifiers.shift,
                )
            });
            if self.press.is_none() && primary && response.is_pointer_button_down_on() {
                self.press = here;
            }
            // egui tells a click from a drag at its own distance, so the
            // choice is made here, at the web's.
            let released =
                response.clicked() || response.drag_stopped_by(egui::PointerButton::Primary);
            if let (true, Some(here)) = (released, here) {
                let from = self.press.take().unwrap_or(here);
                if from.distance(here) >= SLIP {
                    let (a, b) = (to_page(from), to_page(here));
                    editor.sweep(
                        PageRect::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)),
                        shift,
                    );
                } else {
                    editor.click(to_page(here), shift);
                }
            } else if !primary {
                self.press = None;
            }
            if self.press.is_none() {
                editor.hover(response.hovered().then(|| here.map(to_page)).flatten());
            }
            let marquee = self
                .press
                .zip(here)
                .filter(|(from, here)| from.distance(*here) >= SLIP && !editor.entering())
                .map(|(from, here)| Rect::from_two_pos(from, here));
            if let Some(rect) = editor.take_reveal() {
                let min = top_left + vec2(rect.left, rect.top) * zoom;
                let max = top_left + vec2(rect.right, rect.bottom) * zoom;
                ui.scroll_to_rect(Rect::from_min_max(min, max), None);
            }

            let (selected, hovered) = (editor.selected(), editor.hovered());
            let lifted = HashSet::new();
            let painter = ui.painter();
            built.scene.paint(
                painter,
                top_left,
                &Highlight {
                    selected: &selected,
                    hovered,
                    muted: None,
                    lifted: &lifted,
                    lift: 0.0,
                },
                &colours,
            );
            if let Some(rect) = marquee {
                painter.rect(
                    rect,
                    CornerRadius::ZERO,
                    p.selected.gamma_multiply(0.08),
                    Stroke::new(1.0, p.selected),
                    StrokeKind::Inside,
                );
            }
        });
    }
}
