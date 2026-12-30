//! The workspace: the page on its paper, over the dotted background.

use eframe::egui::{
    self, Color32, CornerRadius, Popup, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    containers::menu::SubMenu, vec2,
};
use otofu_drawlist::{DrawItem, Item, Page, Point, Rect as PageRect};
use otofu_session::{BreakKind, CaretLine};
use std::collections::HashSet;

use crate::{
    MAC,
    actions::Action,
    editor::Editor,
    i18n::tr,
    icons::{self, Icon},
    menu::{self, Entry, Kind},
    playback::Line,
    prefs::Paper,
    scene::{Highlight, PageColours, PageFonts, Scene},
    style::{
        self, MenuItem, menu_body, menu_fit, menu_item, menu_separator, page_shadows, palette_of,
    },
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
/// The playhead's width in points, the same at any zoom.
const PLAYHEAD_WIDTH: f32 = 2.0;
/// The same for the caret of keyboard entry.
const CARET_WIDTH: f32 = 2.0;
/// How much of the accent the playhead keeps while it stands still.
const PLAYHEAD_STOPPED: f32 = 0.4;
/// The side of a break's sign, and how far the first stands off the end of its
/// staff, in points: the same at any zoom.
const SIGN_SIZE: f32 = 12.0;
const SIGN_GAP: f32 = 2.0;
/// From a staff's top line to its middle one, in staff spaces.
const STAFF_MIDDLE: f32 = 2.0;
/// What is kept in view above and below a followed system, in staff spaces:
/// the notes, dynamics and lyrics that stand outside its staves.
const SYSTEM_MARGIN: f32 = 4.0;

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
/// How much of the ink's own colour the preview of an entry keeps.
const PREVIEW_OPACITY: f32 = 0.4;

/// an edit that changed the page. Hover and selection are not part of it.
#[derive(Default)]
pub struct PageView {
    built: Option<Built>,
    /// Where the button went down on the paper, while it is down.
    press: Option<Pos2>,
    /// Whether that press landed on a note or an end of a line, which makes it
    /// a drag, not a marquee.
    grabbed: bool,
    /// Whether a grabbed press has gone past `SLIP`.
    slipped: bool,
    /// Whether that press only dismissed the page menu, so that the click it
    /// ends in is not one.
    dismissing: bool,
    /// The text field over the ink being typed over.
    field: Field,
    sheet: Option<Rect>,
    /// How many times a scene was built, for the tests that look for a page
    /// rebuilt on every frame.
    builds: usize,
    /// Whether the user scrolled in the last frame, by wheel, trackpad or
    /// scroll bar, or asked for a scroll by moving the selection.
    scrolled: bool,
    /// What was last scrolled to for the playhead; none while not following.
    followed: Option<Followed>,
    /// The playhead as last painted, in screen points.
    painted: Option<([Pos2; 2], Stroke)>,
    /// The caret as last painted, likewise.
    painted_caret: Option<([Pos2; 2], Stroke)>,
    /// Where a dragged end of a line would stop, as last painted.
    painted_stop: Option<([Pos2; 2], Stroke)>,
    /// The signs of breaks as last painted.
    painted_signs: Vec<(BreakKind, Rect)>,
    /// The last preview of an entry, ready to draw.
    preview: Option<Preview>,
    /// Whether the last frame painted it.
    painted_preview: bool,
}

/// What a click would enter, rasterised once for as long as it stays the same.
struct Preview {
    items: Vec<DrawItem>,
    zoom: f32,
    pixels_per_point: f32,
    scene: Scene,
}

/// A system shown for the playhead, and what it was shown in. The page scrolls
/// once for each: egui adds spacing to what it scrolls to, so asking again on
/// every frame for a system as tall as the window moves it back and forth.
#[derive(Clone, Copy, PartialEq)]
struct Followed {
    page: usize,
    top: f32,
    zoom: f32,
    window: egui::Vec2,
}

/// Draws `items`, ink of the page shown, faint over it. It is no part of
/// the page's scene, which is what a click or a highlight answers to.
fn paint_preview(
    kept: &mut Option<Preview>,
    painter: &egui::Painter,
    items: Vec<DrawItem>,
    editor: &Editor,
    top_left: Pos2,
    (zoom, pixels_per_point): (f32, f32),
) -> bool {
    if items.is_empty() {
        return false;
    }
    let held = kept.as_ref().is_some_and(|held| {
        held.items == items
            && held.zoom.to_bits() == zoom.to_bits()
            && held.pixels_per_point.to_bits() == pixels_per_point.to_bits()
    });
    if !held {
        let Some(shown) = editor.page() else {
            return false;
        };
        let session = editor.doc().session();
        let fonts = PageFonts {
            music: session.music_font(),
            text: editor.doc().text_fonts(),
            specs: session.fonts(),
        };
        let page = Page {
            size: shown.size,
            staff_space_mm: shown.staff_space_mm,
            items: items
                .iter()
                .map(|draw| Item {
                    source: None,
                    draw: draw.clone(),
                })
                .collect(),
        };
        *kept = Some(Preview {
            scene: Scene::build(painter.ctx(), &page, &fonts, zoom * pixels_per_point),
            items,
            zoom,
            pixels_per_point,
        });
    }
    let Some(preview) = kept else {
        return false;
    };
    let mut faint = painter.clone();
    faint.multiply_opacity(PREVIEW_OPACITY);
    preview.scene.paint(
        &faint,
        top_left,
        &Highlight {
            selected: &HashSet::new(),
            hovered: None,
            muted: None,
            lifted: &HashSet::new(),
            lift: 0.0,
        },
        &PageColours {
            paper: Color32::TRANSPARENT,
            selected: Color32::TRANSPARENT,
            hovered: Color32::TRANSPARENT,
        },
    );
    true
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

    pub fn builds(&self) -> usize {
        self.builds
    }

    /// Whether the user scrolled in the last frame. The scrolling that the
    /// page does to follow the playhead is not the user's.
    pub fn scrolled(&self) -> bool {
        self.scrolled
    }

    /// Where the playhead was painted: its two ends and its stroke.
    pub fn painted_playhead(&self) -> Option<([Pos2; 2], Stroke)> {
        self.painted
    }

    /// Where the caret was painted: its two ends and its stroke.
    pub fn painted_caret(&self) -> Option<([Pos2; 2], Stroke)> {
        self.painted_caret
    }

    /// Where the line showing a dragged end's stop was painted.
    pub fn painted_stop(&self) -> Option<([Pos2; 2], Stroke)> {
        self.painted_stop
    }

    /// What the last frame drew faint where a click would enter it.
    pub fn painted_preview(&self) -> Option<&[DrawItem]> {
        self.painted_preview
            .then(|| self.preview.as_ref().map(|held| held.items.as_slice()))
            .flatten()
    }

    /// Where the signs of breaks were painted, in screen points.
    pub fn painted_signs(&self) -> &[(BreakKind, Rect)] {
        &self.painted_signs
    }

    /// Fills the `Ui` with the workspace, and tells the editor how large it
    /// is so that a fitted zoom follows the window.
    ///
    /// `line` is the playhead to draw over the page, and `caret` where a
    /// keyboard's next note goes. Neither is part of the scene, so a moving
    /// line rebuilds nothing.
    ///
    /// Returns what the page menu was asked for, if anything.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        paper: Paper,
        line: Option<&Line>,
        caret: Option<&CaretLine>,
    ) -> Option<Action> {
        let p = palette_of(ui);
        self.painted = None;
        self.painted_caret = None;
        self.painted_stop = None;
        self.painted_preview = false;
        self.painted_signs.clear();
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
            self.builds += 1;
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
        // Read before the scroll area takes it. With a modifier held the wheel
        // zooms in egui and leaves this zero.
        let wheel = ui.input(|input| input.smooth_scroll_delta != egui::Vec2::ZERO)
            && ui.rect_contains_pointer(ui.max_rect());
        let mut moved_selection = false;
        // A page wider than the window is reached by scrolling to the right.
        let area = ScrollArea::both().auto_shrink(false).show(ui, |ui| {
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
                    if editor.holds_end() {
                        editor.drag_end(to_page(here));
                    } else {
                        editor.drag(steps(from, here));
                    }
                }
            }
            // egui tells a click from a drag at its own distance, so the
            // choice is made here, at the web's.
            // egui reports no release for a drag during which a second button
            // was pressed, so what a grabbed press took up is dropped when the
            // button is seen to be up.
            let released = response.clicked()
                || response.drag_stopped_by(egui::PointerButton::Primary)
                || self.grabbed && self.press.is_some() && !primary;
            if let (true, Some(here)) = (released, here) {
                let from = self.press.take().unwrap_or(here);
                let (grabbed, slipped) = (self.grabbed, self.slipped);
                (self.grabbed, self.slipped) = (false, false);
                if std::mem::take(&mut self.dismissing) {
                    // The press only closed the page menu.
                } else if grabbed && slipped {
                    if editor.holds_end() {
                        editor.drop_end(to_page(here));
                    } else {
                        editor.drop_at(steps(from, here));
                    }
                } else if !grabbed && from.distance(here) >= SLIP {
                    let (a, b) = (to_page(from), to_page(here));
                    editor.sweep(
                        PageRect::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)),
                        shift,
                    );
                } else {
                    editor.click(to_page(here), shift, alt);
                    if response.double_clicked() {
                        editor.double_click(to_page(here));
                    }
                }
            } else if !primary {
                self.press = None;
            }
            if self.press.is_none() {
                editor.hover(response.hovered().then(|| here.map(to_page)).flatten());
            }
            // Where a click would enter something: not under a menu or while a
            // button or a finger is down, nor under the line that plays.
            let resting = response.hover_pos().filter(|_| {
                self.press.is_none()
                    && !primary
                    && !menu_open
                    && !line.is_some_and(|line| line.playing)
                    && !ui.ctx().any_popup_open()
                    && !ui.ctx().text_edit_focused()
                    && !ui.input(|input| input.any_touches())
            });
            let faint = resting.map_or_else(Vec::new, |at| editor.preview(to_page(at), shift, alt));
            let resizing = match self.press {
                Some(_) => self.grabbed && editor.holds_end(),
                None => response.hovered() && !shift && editor.over_end(),
            };
            if resizing {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            let marquee = self
                .press
                .zip(here)
                .filter(|(from, here)| {
                    from.distance(*here) >= SLIP && !editor.entering() && !self.grabbed
                })
                .map(|(from, here)| Rect::from_two_pos(from, here));
            // A rect taller than the window is cut to its top: egui would
            // otherwise show its bottom, or nothing of it. The spacing is what
            // egui keeps free on either side.
            let reveal = |ui: &Ui, rect: Rect| {
                let tall = ui.clip_rect().height() - 2.0 * ui.spacing().item_spacing.y;
                ui.scroll_to_rect(
                    Rect::from_min_size(rect.min, vec2(rect.width(), rect.height().min(tall))),
                    None,
                );
            };
            if let Some(rect) = editor.take_reveal() {
                let min = top_left + vec2(rect.left, rect.top) * zoom;
                let max = top_left + vec2(rect.right, rect.bottom) * zoom;
                reveal(ui, Rect::from_min_max(min, max));
                moved_selection = true;
            }
            // After a command moved systems: nothing scrolls while the window
            // shows one of the selected bars whole, so that a long selection
            // does not jump to its start.
            let bars: Vec<Rect> = editor
                .take_reveal_bars()
                .iter()
                .map(|bar| {
                    let min = top_left + vec2(bar.left, bar.top) * zoom;
                    let max = top_left + vec2(bar.right, bar.bottom) * zoom;
                    Rect::from_min_max(min, max)
                })
                .collect();
            if let Some(&first) = bars.first()
                && !bars.iter().any(|&bar| clip.contains_rect(bar))
            {
                reveal(ui, first);
                moved_selection = true;
            }
            // Nothing moves while the system is in view.
            let following = line.filter(|line| line.follow && line.playhead.page == index);
            let follow = following.map(|line| Followed {
                page: index,
                top: line.playhead.system.top,
                zoom,
                window: clip.size(),
            });
            if let Some(line) = following {
                let system = line.playhead.system;
                let x = top_left.x + line.playhead.x * zoom;
                if self.followed != follow {
                    reveal(
                        ui,
                        Rect::from_x_y_ranges(
                            x..=x,
                            top_left.y + (system.top - SYSTEM_MARGIN) * zoom
                                ..=top_left.y + (system.bottom + SYSTEM_MARGIN) * zoom,
                        ),
                    );
                } else if !clip.x_range().contains(x) {
                    // A page wider than the window follows the line sideways,
                    // at the height it has.
                    let y = clip.center().y;
                    ui.scroll_to_rect(Rect::from_x_y_ranges(x..=x, y..=y), None);
                }
            }
            self.followed = follow;

            // The menu is worked out from what the right-click settled.
            if let (true, Some(here)) = (response.secondary_clicked(), here) {
                editor.context(to_page(here));
            }
            if response.secondary_clicked() || menu_open {
                let entries = menu::context(editor);
                Popup::context_menu(&response)
                    .style(style::menu_style)
                    .show(|ui| {
                        let mut rows = menu_scroll(ui);
                        // Each opening starts at the top.
                        if response.secondary_clicked() {
                            rows = rows.vertical_scroll_offset(0.0);
                        }
                        rows.show(ui, |ui| {
                            menu_body(ui);
                            asked = menu_rows(ui, &entries);
                        });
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
            self.painted_preview = paint_preview(
                &mut self.preview,
                painter,
                faint,
                editor,
                top_left,
                (zoom, ppp),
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
            for bar in editor.picked_bars() {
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
            // An upright line across the page. On a pixel edge, so that the
            // width is the same at any zoom.
            let upright = |x: f32, top: f32, bottom: f32| {
                let x = ((top_left.x + x * zoom) * ppp).round() / ppp;
                [
                    Pos2::new(x, top_left.y + top * zoom),
                    Pos2::new(x, top_left.y + bottom * zoom),
                ]
            };
            // Painted only, so the notes under them keep their clicks and hover.
            if let Some(caret) = caret.filter(|caret| caret.page == index) {
                let ends = upright(caret.x, caret.top, caret.bottom);
                let stroke = Stroke::new(CARET_WIDTH, p.selected);
                painter.line_segment(ends, stroke);
                self.painted_caret = Some((ends, stroke));
            }
            if let Some(stop) = editor.end_stop().filter(|stop| stop.page == index) {
                let ends = upright(stop.x, stop.top, stop.bottom);
                let stroke = Stroke::new(CARET_WIDTH, p.selected);
                painter.line_segment(ends, stroke);
                self.painted_stop = Some((ends, stroke));
            }
            if let Some(line) = line.filter(|line| line.playhead.page == index) {
                let head = line.playhead;
                let ends = upright(head.x, head.top, head.bottom);
                let colour = if line.playing {
                    p.accent
                } else {
                    p.accent.gamma_multiply(PLAYHEAD_STOPPED)
                };
                let stroke = Stroke::new(PLAYHEAD_WIDTH, colour);
                painter.line_segment(ends, stroke);
                self.painted = Some((ends, stroke));
            }
            // Over the page and out of its scene, which is what is printed;
            // no hit area, so a click goes to what is under them.
            let mut last = None;
            for sign in editor.break_signs() {
                let icon = match sign.kind {
                    BreakKind::System => Icon::SystemBreak,
                    BreakKind::Page => Icon::PageBreak,
                    BreakKind::Kept => Icon::Kept,
                };
                // A second sign of the same system stands beside the first.
                let beside = match last {
                    Some((at, right)) if at == sign.at => right,
                    _ => top_left.x + sign.at.x * zoom + SIGN_GAP,
                };
                // Level with the middle of the staff.
                let centre = Pos2::new(
                    beside + SIGN_SIZE / 2.0,
                    top_left.y + (sign.at.y + STAFF_MIDDLE) * zoom,
                );
                // The paper is light in either theme, so the accent is the light
                // theme's: the dark one's is too faint on it for a thin line.
                let ink = style::palette(false).accent;
                icons::paint(ui, icon, centre, SIGN_SIZE, ink);
                last = Some((sign.at, beside + SIGN_SIZE));
                let rect = Rect::from_center_size(centre, egui::Vec2::splat(SIGN_SIZE));
                self.painted_signs.push((sign.kind, rect));
            }
            self.field.show(ui, editor, top_left, zoom, colours.paper);
        });
        // The scroll bars are known only to the area.
        let dragging = ui
            .ctx()
            .dragged_id()
            .is_some_and(|id| [area.id.with(0_usize), area.id.with(1_usize)].contains(&id));
        self.scrolled = wheel || moved_selection || dragging;
        asked
    }
}

/// What holds a menu's rows, which can be taller than a low window.
fn menu_scroll(ui: &Ui) -> ScrollArea {
    // The margin is for the frame around the rows.
    let room = ui.ctx().content_rect().height() - 16.0;
    // The minimum too, or the popup's default height caps the rows well short
    // of the window.
    ScrollArea::vertical()
        .max_height(room)
        .min_scrolled_height(room)
}

/// The rows of a menu model, and what was clicked among them.
fn menu_rows(ui: &mut Ui, entries: &[Entry]) -> Option<Action> {
    let mut asked = None;
    for entry in entries {
        match entry {
            Entry::Item(item) => {
                let keys = item
                    .accelerator
                    .map(|binding| binding.keys(MAC).join(" "))
                    .unwrap_or_default();
                let row = MenuItem {
                    label: &item.label(),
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
                    let rows = menu_scroll(ui).show(ui, |ui| {
                        menu_body(ui);
                        let ticked: Vec<_> = (menu.entries.iter())
                            .filter_map(|entry| match entry {
                                Entry::Item(item) if item.checked.is_some() => Some(item.label()),
                                _ => None,
                            })
                            .collect();
                        menu_fit(ui, ticked.iter().map(AsRef::as_ref));
                        menu_rows(ui, &menu.entries)
                    });
                    rows.inner
                });
                asked = chosen.and_then(|shown| shown.inner).or(asked);
            }
            Entry::Separator => menu_separator(ui),
            Entry::Standard(..) => {}
        }
    }
    asked
}
