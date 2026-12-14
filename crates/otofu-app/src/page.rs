//! The workspace: the page on its paper, over the dotted background.

use eframe::egui::{
    self, Color32, CornerRadius, Popup, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    containers::menu::SubMenu, vec2,
};
use otofu_drawlist::{Point, Rect as PageRect};

use crate::{
    MAC,
    actions::Action,
    editor::Editor,
    i18n::tr,
    menu::{self, Entry, Kind},
    prefs::Paper,
    scene::{Highlight, PageColours, PageFonts, Scene},
    style::{self, MenuItem, menu_body, menu_item, menu_separator, page_shadows, palette_of},
    typing::Field,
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
/// One line or space of pitch is this much of a staff space, which is what a
/// drag moves a note by.
const STEP: f32 = 0.5;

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
    /// Whether that press landed on a note, which makes it a drag, not a marquee.
    grabbed: bool,
    /// Whether a grabbed press has gone past `SLIP`.
    slipped: bool,
    /// Whether that press only dismissed the page menu, so that the click it
    /// ends in is not one.
    dismissing: bool,
    /// The text field over the ink being typed over.
    field: Field,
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
    ///
    /// Returns what the page menu was asked for, if anything.
    pub fn show(&mut self, ui: &mut Ui, editor: &mut Editor, paper: Paper) -> Option<Action> {
        let p = palette_of(ui);
        let room = ui.available_size();
        // The web measures the content box of `main`, inside its padding, and
        // the editor's gutter comes off that again. Fitting to the same box
        // gives the web's zoom for the same window.
        editor.resize(room.x - 2.0 * PAD_SIDE, room.y - PAD_TOP - PAD_BOTTOM);
        let page = editor.page()?;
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
        let mut asked = None;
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
            let (here, primary, shift, alt) = ui.input(|input| {
                (
                    input.pointer.latest_pos(),
                    input.pointer.primary_down(),
                    input.modifiers.shift,
                    input.modifiers.alt,
                )
            });
            let menu_id = Popup::default_response_id(&response);
            let menu_open = Popup::is_id_open(ui.ctx(), menu_id);
            if self.press.is_none() && primary && response.is_pointer_button_down_on() {
                self.press = here;
                self.dismissing = menu_open;
                self.slipped = false;
                self.grabbed =
                    !menu_open && !shift && here.is_some_and(|here| editor.grab(to_page(here)));
            }
            // Down is positive on the page and negative in pitch.
            let steps = |from: Pos2, to: Pos2| (-(to.y - from.y) / zoom / STEP).round() as i32;
            if let (true, Some(from), Some(here)) = (self.grabbed, self.press, here) {
                self.slipped |= from.distance(here) >= SLIP;
                if self.slipped {
                    editor.drag(steps(from, here));
                }
            }
            // egui tells a click from a drag at its own distance, so the
            // choice is made here, at the web's.
            let released =
                response.clicked() || response.drag_stopped_by(egui::PointerButton::Primary);
            if let (true, Some(here)) = (released, here) {
                let from = self.press.take().unwrap_or(here);
                let (grabbed, slipped) = (self.grabbed, self.slipped);
                (self.grabbed, self.slipped) = (false, false);
                if std::mem::take(&mut self.dismissing) {
                    // The press only closed the page menu.
                } else if grabbed && slipped {
                    editor.drop_at(steps(from, here));
                } else if !grabbed && from.distance(here) >= SLIP {
                    let (a, b) = (to_page(from), to_page(here));
                    editor.sweep(
                        PageRect::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)),
                        shift,
                    );
                } else {
                    editor.click(to_page(here), shift, alt);
                    if response.double_clicked() {
                        editor.open_text(to_page(here));
                    }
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
                .filter(|(from, here)| {
                    from.distance(*here) >= SLIP && !editor.entering() && !self.grabbed
                })
                .map(|(from, here)| Rect::from_two_pos(from, here));
            if let Some(rect) = editor.take_reveal() {
                let min = top_left + vec2(rect.left, rect.top) * zoom;
                let max = top_left + vec2(rect.right, rect.bottom) * zoom;
                ui.scroll_to_rect(Rect::from_min_max(min, max), None);
            }

            // The menu is worked out from what the right-click settled.
            if let (true, Some(here)) = (response.secondary_clicked(), here) {
                editor.context(to_page(here));
            }
            if response.secondary_clicked() || menu_open {
                let entries = menu::context(editor);
                Popup::context_menu(&response)
                    .style(style::menu_style)
                    .show(|ui| {
                        menu_body(ui);
                        asked = menu_rows(ui, &entries);
                    });
            }

            let (selected, hovered) = (editor.selected(), editor.hovered());
            let lifted = editor.lifted();
            let painter = ui.painter();
            built.scene.paint(
                painter,
                top_left,
                &Highlight {
                    selected: &selected,
                    hovered,
                    muted: editor.muted().filter(|_| self.field.started()),
                    lifted: &lifted,
                    // Up is negative on the screen.
                    lift: -(editor.drag_steps() as f32) * STEP * zoom,
                },
                &colours,
            );
            // A bar's own segment of the staff lines, over the black ones the
            // scene drew across the whole system: hovered, then selected on top.
            let bar_lines = |bar: otofu_session::Bar, colour: Color32| {
                let x = |x: f32| top_left.x + x * zoom;
                let stroke = Stroke::new((bar.line * zoom).max(1.0), colour);
                for line in 0..5 {
                    let y = top_left.y + (bar.top + line as f32) * zoom;
                    painter.line_segment(
                        [Pos2::new(x(bar.left), y), Pos2::new(x(bar.right), y)],
                        stroke,
                    );
                }
            };
            if let Some(bar) = editor.hovered_bar() {
                bar_lines(bar, p.hovered);
            }
            if let Some(bar) = editor.picked_bar() {
                let min = top_left + vec2(bar.left, bar.top) * zoom;
                let max = top_left + vec2(bar.right, bar.bottom) * zoom;
                painter.rect_filled(
                    Rect::from_min_max(min, max),
                    CornerRadius::ZERO,
                    p.selected.gamma_multiply(0.12),
                );
                bar_lines(bar, p.selected);
            }
            if let Some(rect) = marquee {
                painter.rect(
                    rect,
                    CornerRadius::ZERO,
                    p.selected.gamma_multiply(0.08),
                    Stroke::new(1.0, p.selected),
                    StrokeKind::Inside,
                );
            }
            self.field.show(ui, editor, top_left, zoom, colours.paper);
        });
        asked
    }
}

/// The rows of a menu model, and what was clicked among them.
fn menu_rows(ui: &mut Ui, entries: &[Entry]) -> Option<Action> {
    let mut asked = None;
    for entry in entries {
        match entry {
            Entry::Item(item) => {
                let keys = item.action.keys(MAC).join(" ");
                let row = MenuItem {
                    label: tr(item.text),
                    shortcut: &keys,
                    checked: item.checked == Some(true),
                    ..MenuItem::default()
                };
                if menu_item(ui, &row).clicked() {
                    asked = Some(item.action);
                }
            }
            Entry::Submenu(menu) => {
                let Kind::Plain(text) = menu.kind else {
                    continue;
                };
                let row = MenuItem {
                    label: tr(text),
                    submenu: true,
                    ..MenuItem::default()
                };
                let button = menu_item(ui, &row);
                let chosen = SubMenu::new().show(ui, &button, |ui| {
                    menu_body(ui);
                    menu_rows(ui, &menu.entries)
                });
                asked = chosen.and_then(|shown| shown.inner).or(asked);
            }
            Entry::Separator => menu_separator(ui),
            Entry::Standard(..) => {}
        }
    }
    asked
}
