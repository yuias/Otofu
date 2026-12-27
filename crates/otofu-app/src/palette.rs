//! The tool palette: the mode, how a click enters, the note value, whether a
//! click enters rests or grace notes, the signs and the voice, in a small panel
//! that floats over the workspace and can be held against a side.
//!
//! Every control is non-focusable, so that a press on one leaves the keyboard
//! with the score, as in the web editor.

use eframe::egui::{
    self, Align2, Area, Color32, CornerRadius, CursorIcon, Frame, Id, Margin, Rect, Response,
    Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, accesskit::Role, pos2, vec2,
};
use otofu_model::NoteValue;
use otofu_session::EntryMode;

use crate::{
    actions::Action,
    editor::Editor,
    i18n::{Msg, tr, trf},
    icons::{self, Icon},
    prefs::{Dock, Placement},
    status::value_name,
    style::{
        FOLD_SIZE, SIGN_SIZE, TOOL_SIZE, VALUE_HEIGHT, VOICE_HEIGHT, medium, on_hover_tip, opaque,
        palette_of, pop_shadow, regular,
    },
};

/// How near a side a dropped palette has to be to dock against it, in logical
/// points.
const SNAP: f32 = 24.0;
/// The palette's width, border included.
const WIDTH: f32 = 50.0;
const PADDING: i8 = 5;
/// What the controls share: the width inside the padding and border.
const INNER: f32 = WIDTH - 2.0 * PADDING as f32 - 2.0;
const HEAD_HEIGHT: f32 = 16.0;
const GAP: f32 = 2.0;
/// `--radius-sm`, `--radius-md`, `--radius-lg` and `--radius-xl`.
const RADIUS_SM: u8 = 5;
const RADIUS_MD: u8 = 8;
const RADIUS_LG: u8 = 10;
const RADIUS_XL: u8 = 14;
/// What a disabled control and a dimmed label are drawn at.
const DIM: f32 = 0.45;

const VALUES: [NoteValue; 6] = [
    NoteValue::Whole,
    NoteValue::Half,
    NoteValue::Quarter,
    NoteValue::Eighth,
    NoteValue::Sixteenth,
    NoteValue::ThirtySecond,
];

fn value_icon(value: NoteValue) -> Icon {
    match value {
        NoteValue::Whole => Icon::Whole,
        NoteValue::Half => Icon::Half,
        NoteValue::Quarter => Icon::Quarter,
        NoteValue::Eighth => Icon::Eighth,
        NoteValue::Sixteenth => Icon::Sixteenth,
        NoteValue::ThirtySecond => Icon::ThirtySecond,
        other => unreachable!("{other:?} cannot be entered from the palette"),
    }
}

/// Where a press on the grip took hold, from the palette's own corner.
struct Grip {
    dx: f32,
    dy: f32,
}

/// The palette's state between frames. Where it stands is the preferences'.
#[derive(Default)]
pub struct ToolPalette {
    grip: Option<Grip>,
    /// Its size as last drawn, which keeps a dragged palette inside the
    /// workspace.
    size: Vec2,
}

impl ToolPalette {
    /// Its size as last drawn.
    pub fn size(&self) -> Vec2 {
        self.size
    }

    /// Draws the palette over `workspace`. The modes and the signs are returned
    /// as actions, so that they take the keys' path; the value and the voice
    /// are set on `editor` directly, since the keys that name them mean
    /// something else, and so are the rest and grace buttons, which have no
    /// key.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        workspace: Rect,
        editor: &mut Editor,
        placement: &mut Placement,
        mac: bool,
    ) -> Option<Action> {
        let p = palette_of_ctx(ctx);
        let (left, top) = self.stands(workspace, placement);
        // A docked side loses its border and its corners: the border is put
        // beyond the window edge and the corners are square.
        let at = pos2(
            workspace.min.x
                + left
                + placement
                    .dock
                    .map_or(0.0, |dock| if dock == Dock::Left { -1.0 } else { 1.0 }),
            workspace.min.y + top,
        );
        let radius = RADIUS_XL;
        let corners = match placement.dock {
            Some(Dock::Left) => CornerRadius {
                nw: 0,
                sw: 0,
                ne: radius,
                se: radius,
            },
            Some(Dock::Right) => CornerRadius {
                nw: radius,
                sw: radius,
                ne: 0,
                se: 0,
            },
            None => CornerRadius::same(radius),
        };
        let frame = Frame::NONE
            .fill(p.glass)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(corners)
            .shadow(pop_shadow(ctx.global_style().visuals.dark_mode))
            .inner_margin(Margin::same(PADDING));

        let mut asked = None;
        let shown = Area::new(Id::unique("palette"))
            // The area itself answers to the pointer, so that a press on its
            // padding does not reach the page under it.
            .sense(Sense::CLICK)
            .fixed_pos(at)
            .constrain(false)
            .show(ctx, |ui| {
                // As the web's workspace does, so a palette taller than a small
                // window does not run over the status bar.
                ui.set_clip_rect(workspace);
                frame.show(ui, |ui| {
                    ui.set_width(INNER);
                    ui.spacing_mut().item_spacing = vec2(0.0, GAP);
                    ui.spacing_mut().interact_size = Vec2::ZERO;
                    asked = self.contents(ui, workspace, editor, placement, mac);
                });
            });
        self.size = shown.response.rect.size();
        asked
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        workspace: Rect,
        editor: &mut Editor,
        placement: &mut Placement,
        mac: bool,
    ) -> Option<Action> {
        let p = palette_of(ui);
        let mut asked = None;
        let entering = editor.entering();
        let keys = |action: Action| action.keys(mac);

        // The head: the grip to move it by and the fold.
        let (head, _) = ui.allocate_exact_size(vec2(INNER, HEAD_HEIGHT), Sense::hover());
        let grip_rect = Rect::from_min_size(head.min + vec2(3.0, 0.0), vec2(14.0, HEAD_HEIGHT));
        let grip = ui.interact(grip_rect, ui.make_persistent_id("grip"), Sense::DRAG);
        let name = tr(Msg::PaletteMove);
        grip.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        icons::paint(ui, Icon::Grip, grip_rect.center(), 14.0, p.faint);
        if grip.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if grip.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        on_hover_tip(grip.clone(), name, &[]);
        self.drag(&grip, ui, workspace, placement);

        let fold_rect = Rect::from_min_size(
            pos2(head.right() - 2.0 - FOLD_SIZE, head.top()),
            Vec2::splat(FOLD_SIZE),
        );
        let fold = ui.interact(fold_rect, ui.make_persistent_id("fold"), Sense::CLICK);
        let name = tr(if placement.collapsed {
            Msg::PaletteExpand
        } else {
            Msg::PaletteCollapse
        });
        fold.widget_info(|| WidgetInfo::selected(Role::Button, true, !placement.collapsed, name));
        if fold.hovered() {
            opaque(ui).rect_filled(fold_rect, RADIUS_SM, p.item_hover);
        }
        icons::paint(
            ui,
            if placement.collapsed {
                Icon::Unfold
            } else {
                Icon::Fold
            },
            fold_rect.center(),
            12.0,
            p.muted,
        );
        on_hover_tip(fold.clone(), name, &[]);
        if fold.clicked() {
            placement.collapsed = !placement.collapsed;
        }

        let lengths = editor.setting_lengths();
        // Selecting alone, then entering and the lengths mode, which share a
        // row as the rest and grace buttons do. Folded, only the one that is on
        // shows, across the whole row.
        let selecting = (!entering && !lengths, Icon::Select, Msg::ToolSelect);
        let others = [
            (entering, Icon::Enter, Msg::ToolEnter, Action::Enter),
            (lengths, Icon::Lengths, Msg::ToolLengths, Action::Lengths),
        ];
        for row in [
            &[(selecting.0, selecting.1, selecting.2, Action::Select)][..],
            &others[..],
        ] {
            let shown: Vec<_> = row
                .iter()
                .filter(|&&(on, ..)| !placement.collapsed || on)
                .collect();
            if shown.is_empty() {
                continue;
            }
            let (width, area) = shared_row(ui, shown.len(), TOOL_SIZE);
            for (at, &&(on, icon, msg, action)) in shown.iter().enumerate() {
                let rect = cell_of(area, at, width);
                let id = ui.make_persistent_id(msg.key());
                let response = ui.interact(rect, id, Sense::CLICK);
                let name = tr(msg);
                response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
                let (fill, ink) = match (on, response.hovered()) {
                    (true, _) => (p.accent, p.on_accent),
                    (false, true) => (p.item_hover, p.text),
                    (false, false) => (Color32::TRANSPARENT, p.text),
                };
                // Half a row as tall as this would make a pill of a larger
                // radius.
                let radius = if shown.len() > 1 {
                    RADIUS_SM
                } else {
                    RADIUS_LG
                };
                opaque(ui).rect_filled(rect, radius, fill);
                icons::paint(ui, icon, rect.center(), 18.0, ink);
                let keys = keys(action);
                let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
                on_hover_tip(response.clone(), name, &keys);
                // A mode cannot be nothing, so pressing the one that is on does
                // nothing.
                if response.clicked() && !on {
                    asked = Some(action);
                }
            }
        }

        if !placement.collapsed {
            // What a click enters, chosen from like the tools above. Only
            // entering has a click to enter with. Held off the tool above,
            // whose fill would otherwise run into it.
            ui.add_space(2.0);
            for (icon, msg, mode) in [
                (Icon::Insert, Msg::EntryInsert, EntryMode::Insert),
                (Icon::Overwrite, Msg::EntryOverwrite, EntryMode::Overwrite),
            ] {
                let on = editor.mode() == mode;
                let (rect, response) = ui.allocate_exact_size(vec2(INNER, TOOL_SIZE), Sense::CLICK);
                response.widget_info(|| WidgetInfo::selected(Role::Button, entering, on, tr(msg)));
                let dim = |color: Color32| {
                    if entering {
                        color
                    } else {
                        color.gamma_multiply(DIM)
                    }
                };
                let (fill, ink) = match (on, response.hovered() && entering) {
                    (true, _) => (p.accent, p.on_accent),
                    (false, true) => (p.item_hover, p.text),
                    (false, false) => (Color32::TRANSPARENT, p.text),
                };
                opaque(ui).rect_filled(rect, RADIUS_LG, dim(fill));
                icons::paint(ui, icon, rect.center(), 18.0, dim(ink));
                if entering {
                    let keys = keys(Action::EntryMode);
                    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
                    on_hover_tip(response.clone(), tr(msg), &keys);
                    // There are only two modes, so choosing the one that is
                    // off is the toggle; the one that is on does nothing.
                    if response.clicked() && !on {
                        asked = Some(Action::EntryMode);
                    }
                }
            }
            separator(ui);
        }

        // In the lengths mode these mark the current note's value, and folded
        // the one that goes in next stands for a note no one value writes.
        let marked = editor.shown_value();
        let folded = marked
            .filter(|value| VALUES.contains(value))
            .unwrap_or_else(|| editor.value());
        for value in VALUES {
            if placement.collapsed && value != folded {
                continue;
            }
            let on = marked == Some(value);
            let name = value_name(value);
            let (rect, response) = control(ui, vec2(INNER, VALUE_HEIGHT), &name, on);
            let painter = opaque(ui);
            let ink = if on {
                painter.rect(
                    rect,
                    RADIUS_LG,
                    p.accent_soft,
                    Stroke::new(1.5, p.accent),
                    StrokeKind::Inside,
                );
                p.accent_strong
            } else {
                if response.hovered() {
                    painter.rect_filled(rect, RADIUS_LG, p.item_hover);
                }
                p.text
            };
            icons::paint(ui, value_icon(value), rect.center(), 20.0, ink);
            let keys = keys(Action::Value(value));
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            on_hover_tip(response.clone(), &name, &keys);
            if response.clicked() {
                if editor.values_are_keys() {
                    asked = Some(Action::Value(value));
                } else {
                    editor.choose_value(value);
                }
            }
        }

        // Rest and grace share a row. Folded, only the one that is on shows,
        // across the whole row, so that what a click enters is not hidden.
        // The key named for each enters a rest, or makes a grace note, without
        // the button; nothing else on screen says so.
        let switches: Vec<_> = [
            (editor.rests(), Icon::Rest, Msg::ToolRest, Action::EnterRest),
            (editor.gracing(), Icon::Grace, Msg::ToolGrace, Action::Grace),
        ]
        .into_iter()
        .filter(|&(on, ..)| !placement.collapsed || on)
        .collect();
        if !switches.is_empty() {
            let (width, area) = shared_row(ui, switches.len(), VALUE_HEIGHT);
            for (at, (on, icon, msg, action)) in switches.into_iter().enumerate() {
                let rect = cell_of(area, at, width);
                let id = ui.make_persistent_id(msg.key());
                let response = ui.interact(rect, id, Sense::CLICK);
                let name = tr(msg);
                response.widget_info(|| WidgetInfo::selected(Role::Button, entering, on, name));
                let painter = opaque(ui);
                let mut ink = p.text;
                if on {
                    painter.rect(
                        rect,
                        RADIUS_MD,
                        p.accent_soft,
                        Stroke::new(1.5, p.accent),
                        StrokeKind::Inside,
                    );
                    ink = p.accent_strong;
                } else if !entering {
                    ink = ink.gamma_multiply(DIM);
                } else if response.hovered() {
                    painter.rect_filled(rect, RADIUS_MD, p.item_hover);
                }
                icons::paint(ui, icon, rect.center(), 18.0, ink);
                if entering {
                    let keys = keys(action);
                    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
                    on_hover_tip(response.clone(), name, &keys);
                    if response.clicked() {
                        match action {
                            Action::EnterRest => editor.choose_rests(!on),
                            _ => editor.choose_gracing(!on),
                        }
                    }
                }
            }
        }

        if placement.collapsed {
            return asked;
        }
        separator(ui);

        // Actions on what is selected, as their keys are, rather than a state
        // the next entered note takes: while entering, the note just put in is
        // what is selected, so a press still reaches it.
        let held = editor.held();
        let can_accidental = !held.notes.is_empty();
        let can_dot = !held.chords.is_empty() || !held.rests.is_empty();
        let signs = [
            (Icon::Sharp, Msg::ToolSharp, Action::Sharp, can_accidental),
            (Icon::Flat, Msg::ToolFlat, Action::Flat, can_accidental),
            (
                Icon::Natural,
                Msg::ToolNatural,
                Action::Natural,
                can_accidental,
            ),
            (Icon::Dot, Msg::ToolDot, Action::Dot, can_dot),
        ];
        let cell = SIGN_SIZE.x;
        let (area, _) =
            ui.allocate_exact_size(vec2(INNER, 2.0 * SIGN_SIZE.y + GAP), Sense::hover());
        for (at, (icon, msg, action, enabled)) in signs.into_iter().enumerate() {
            let (column, row) = ((at % 2) as f32, (at / 2) as f32);
            let rect = Rect::from_min_size(
                area.min + vec2(column * (cell + GAP), row * (SIGN_SIZE.y + GAP)),
                SIGN_SIZE,
            );
            let response = ui.interact(rect, ui.make_persistent_id(("sign", at)), Sense::CLICK);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, tr(msg)));
            let painter = opaque(ui);
            let mut ink = p.text;
            if !enabled {
                ink = ink.gamma_multiply(DIM);
            } else if response.is_pointer_button_down_on() {
                painter.rect_filled(rect, RADIUS_MD, p.accent_soft);
                ink = p.accent_strong;
            } else if response.hovered() {
                painter.rect_filled(rect, RADIUS_MD, p.item_hover);
            }
            icons::paint(ui, icon, rect.center(), 16.0, ink);
            if enabled {
                let keys = keys(action);
                let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
                on_hover_tip(response.clone(), tr(msg), &keys);
                if response.clicked() {
                    asked = Some(action);
                }
            }
        }

        separator(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(INNER, 19.0), Sense::hover());
        let label_ink = if entering {
            p.muted
        } else {
            p.muted.gamma_multiply(DIM)
        };
        opaque(ui).text(
            rect.center(),
            Align2::CENTER_CENTER,
            tr(Msg::Voice),
            regular(10.0),
            label_ink,
        );
        ui.spacing_mut().item_spacing.y = 1.0;
        for voice in [None, Some(1), Some(2), Some(3), Some(4)] {
            let text = voice.map_or_else(|| tr(Msg::VoiceAuto).to_owned(), |n| n.to_string());
            let name = voice.map_or_else(
                || tr(Msg::VoiceAuto).to_owned(),
                |number| trf(Msg::VoiceNumber, &[("number", &number.to_string())]),
            );
            let on = editor.voice() == voice;
            let (rect, response) = ui
                .add_enabled_ui(entering, |ui| {
                    control(ui, vec2(INNER, VOICE_HEIGHT), &name, on)
                })
                .inner;
            let painter = opaque(ui);
            let font = if on {
                painter.rect_filled(rect, RADIUS_MD, p.item_hover);
                medium(12.0)
            } else {
                if response.hovered() && entering {
                    painter.rect_filled(rect, RADIUS_MD, p.item_hover);
                }
                regular(12.0)
            };
            let ink = if on { p.text } else { p.muted };
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                font,
                if entering {
                    ink
                } else {
                    ink.gamma_multiply(DIM)
                },
            );
            if voice.is_none() {
                on_hover_tip(response.clone(), tr(Msg::VoiceAutoHint), &[]);
            }
            if response.clicked() {
                editor.choose_voice(voice);
            }
        }
        asked
    }

    /// Where the palette stands in the workspace, from its top left. A stored
    /// position is kept inside the workspace as drawn, so that a window made
    /// smaller does not leave the palette out of reach; the stored one stays,
    /// and it comes back if the window grows again.
    fn stands(&self, workspace: Rect, placement: &Placement) -> (f32, f32) {
        let reach = (workspace.width() - WIDTH).max(0.0);
        let x = match placement.dock {
            Some(Dock::Left) => 0.0,
            Some(Dock::Right) => reach,
            None => placement.x.clamp(0.0, reach),
        };
        let y = placement
            .y
            .clamp(0.0, (workspace.height() - self.size.y).max(0.0));
        (x, y)
    }

    /// Moves the palette by its grip, and docks it where it is dropped.
    fn drag(&mut self, grip: &Response, ui: &Ui, workspace: Rect, placement: &mut Placement) {
        let pointer = ui.input(|input| (input.pointer.press_origin(), input.pointer.latest_pos()));
        let (reach, top) = (workspace.width() - WIDTH, workspace.height() - self.size.y);
        if grip.drag_started()
            && let (Some(origin), _) = pointer
        {
            // Measured rather than read off `x`, which a palette docked to the
            // right has not kept up to date.
            (placement.x, placement.y) = self.stands(workspace, placement);
            placement.dock = None;
            self.grip = Some(Grip {
                dx: origin.x - workspace.min.x - placement.x,
                dy: origin.y - workspace.min.y - placement.y,
            });
        }
        if let (Some(held), (_, Some(here))) = (&self.grip, pointer)
            && grip.dragged()
        {
            // Kept inside the workspace, so that a palette dragged too far is
            // never lost.
            placement.x = (here.x - workspace.min.x - held.dx).clamp(0.0, reach.max(0.0));
            placement.y = (here.y - workspace.min.y - held.dy).clamp(0.0, top.max(0.0));
        }
        if grip.drag_stopped() {
            self.grip = None;
            if placement.x <= SNAP {
                placement.dock = Some(Dock::Left);
            } else if placement.x >= reach - SNAP {
                placement.dock = Some(Dock::Right);
            }
        }
    }
}

fn palette_of_ctx(ctx: &egui::Context) -> &'static crate::style::Palette {
    crate::style::palette(ctx.global_style().visuals.dark_mode)
}

/// A control of the palette: a press on it does not take the keyboard focus,
/// and `on` marks the one of its group that is chosen.
fn control(ui: &mut Ui, size: Vec2, name: &str, on: bool) -> (Rect, Response) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::CLICK);
    response.widget_info(|| WidgetInfo::selected(Role::Button, response.enabled(), on, name));
    (rect, response)
}

/// A row of `height` shared equally by `count` controls, and the width of
/// each.
fn shared_row(ui: &mut Ui, count: usize, height: f32) -> (f32, Rect) {
    let count = count as f32;
    let (area, _) = ui.allocate_exact_size(vec2(INNER, height), Sense::hover());
    ((INNER - (count - 1.0) * GAP) / count, area)
}

/// The control at `at` of a row [`shared_row`] made.
fn cell_of(row: Rect, at: usize, width: f32) -> Rect {
    Rect::from_min_size(
        row.min + vec2(at as f32 * (width + GAP), 0.0),
        vec2(width, row.height()),
    )
}

/// A rule between groups: 1 px `--border`, 4 above and below, inset 3.
fn separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(INNER, 9.0), Sense::hover());
    opaque(ui).hline(
        rect.left() + 3.0..=rect.right() - 3.0,
        rect.center().y,
        Stroke::new(1.0, palette_of(ui).border),
    );
}
