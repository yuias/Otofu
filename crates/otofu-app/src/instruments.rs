//! The panel of instruments at the right of the page: one row per part, to add,
//! remove, move, change and rename them, and under it one for each change of
//! instrument inside the piece.
//!
//! It stays open while the page is worked on, so the keys are its own only
//! after a press in it or while one of its widgets has the focus. egui gives no
//! focus to a button that is clicked, so which of the two was pressed last is
//! kept here.

use eframe::egui::{
    self, Align, Align2, Area, Context, CursorIcon, EventFilter, Frame, Id, Key, Label, LayerId,
    Layout, Margin, Modifiers, Order, Popup, Pos2, Rect, RectAlign, Response, RichText, ScrollArea,
    Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, WidgetInfo, accesskit::Role,
    containers::PopupCloseBehavior, pos2, vec2,
};
use otofu_model::{Id as PartId, Instrument, NameLanguage};
use otofu_session::{PartEdit, PartRow, SwitchRow};

use crate::{
    dialogs::new_score::interface_names,
    doc::Doc,
    editor::Editor,
    i18n::{Msg, tr, trf},
    icons::{self, Icon},
    instrument_list::{InstrumentList, compose},
    sounds::{cell, fitted},
    style::{self, CONTROL_HEIGHT, FIELD_HEIGHT, icon_button, on_hover_tip, opaque, palette_of},
};

pub const WIDTH: f32 = 400.0;
/// Below this width of the window the panel lies over the page, which would
/// otherwise have no room beside it.
const NARROW: f32 = 720.0;
const PADDING: i8 = 10;
const GAP: f32 = 6.0;
const GRIP_WIDTH: f32 = 18.0;
/// The height of a row, which is that of `cell`.
const ROW_HEIGHT: f32 = 34.0;
/// What the row of Add, Up and Down takes.
const FOOT_HEIGHT: f32 = 32.0;
/// How near an end of the rows a drag scrolls them, and how fast, in points
/// per second.
const EDGE: f32 = 28.0;
const SCROLL_SPEED: f32 = 480.0;
/// The width of the menu of a row's instrument.
const MENU_WIDTH: f32 = 260.0;

/// The name field being typed in, which is not part of the score until it is
/// left.
struct Draft {
    part: PartId,
    short: bool,
    text: String,
    /// Whether anything was typed: a field that was only visited enters
    /// nothing.
    typed: bool,
    /// The session's revision the text started from: an Undo while the field
    /// is open must not be written over by what it held before.
    revision: u64,
}

/// What a frame of the panel asks of the editor, applied once it is drawn.
enum Asked {
    Rename(PartId, bool, String),
    Edit(PartEdit),
    Close,
}

#[derive(Default)]
pub struct Panel {
    open: bool,
    /// The part of the row last touched.
    touched: Option<PartId>,
    /// Whether the last press was in the panel, which makes the keys its own.
    focused: bool,
    draft: Option<Draft>,
    /// The list that Add opened.
    adding: Option<InstrumentList>,
    /// The row whose menu of instruments is open: a part, or the measure of
    /// one of its changes.
    choosing: Option<(PartId, InstrumentList)>,
    /// The part held by its grip.
    drag: Option<PartId>,
    /// Whether an input method is part-way through a word.
    composing: bool,
    /// The row that was selected when last drawn and its place, so that it is
    /// scrolled to only when one of them changes.
    shown: Option<(PartId, usize)>,
}

impl Panel {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether the keys are the panel's and not the page's.
    pub fn focused(&self) -> bool {
        self.open && self.focused
    }

    /// Opens or closes the panel, with nothing held in it.
    pub fn toggle(&mut self) {
        *self = Self {
            open: !self.open,
            ..Self::default()
        };
    }

    /// Lets go of what was held of a document that is replaced: the next one
    /// may use the same ids. The panel stays open.
    pub fn forget(&mut self) {
        *self = Self {
            open: self.open,
            ..Self::default()
        };
    }

    /// Whether a name field holds what is not in the score yet, which then has
    /// an Undo of its own.
    pub fn holds_typed_name(&self, editor: &Editor) -> bool {
        let Some(draft) = &self.draft else {
            return false;
        };
        let rows = editor.doc().session().part_rows();
        rows.iter()
            .find(|row| row.id == draft.part)
            .is_some_and(|row| draft.text != held(row, draft.short))
    }

    /// Puts what is typed in a name field into the score, before anything
    /// else is done with it. `names` is the setting for the language of names.
    pub fn commit(&mut self, editor: &mut Editor, names: NameLanguage) {
        let Some(draft) = self.draft.take() else {
            return;
        };
        if draft.typed && draft.revision == editor.doc().session().revision() {
            editor.rename_part(draft.part, draft.short, &draft.text, names);
        }
    }

    /// Draws the panel if it is open, and applies what was asked in it. Call it
    /// after the bars and before the page, which takes the room it leaves.
    /// `takes_escape` is false while something over the window has that key.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        takes_escape: bool,
        names: NameLanguage,
    ) {
        if !self.open {
            return;
        }
        let ctx = ui.ctx().clone();
        if self.focused {
            compose(&ctx, &mut self.composing);
        } else {
            self.composing = false;
        }
        if takes_escape
            && self.focused
            && self.choosing.is_none()
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            ctx.request_repaint();
            // A drag is given up alone. Else nothing typed into a name is
            // applied by leaving it this way.
            if self.drag.take().is_none() {
                self.draft = None;
                if self.adding.take().is_none() {
                    self.toggle();
                    return;
                }
            }
        }

        let press = ctx.input(|input| {
            input
                .pointer
                .any_pressed()
                .then(|| input.pointer.interact_pos())
                .flatten()
        });
        let p = palette_of(ui);
        let frame = Frame::NONE
            .fill(p.surface)
            .inner_margin(Margin::same(PADDING));
        let mut asked = Vec::new();
        let (rect, layer) = if ctx.content_rect().width() >= NARROW {
            let shown = egui::Panel::right("instruments")
                .exact_size(WIDTH)
                .resizable(false)
                .frame(frame)
                .show(ui, |ui| {
                    self.contents(ui, editor, press, &mut asked);
                    ui.layer_id()
                });
            (shown.response.rect, shown.inner)
        } else {
            let room = ui.available_rect_before_wrap();
            let width = WIDTH.min(room.width());
            let rect =
                Rect::from_min_max(pos2(room.right() - width, room.top()), room.right_bottom());
            let shown = Area::new(Id::unique("instruments_over"))
                .fixed_pos(rect.min)
                .constrain(false)
                // The area answers to the pointer, so that no press reaches
                // the page under it.
                .sense(Sense::click_and_drag())
                .show(&ctx, |ui| {
                    frame.stroke(Stroke::new(1.0, p.border)).show(ui, |ui| {
                        let inner = rect.size() - egui::Vec2::splat(2.0 * f32::from(PADDING) + 2.0);
                        ui.set_min_size(inner);
                        ui.set_max_size(inner);
                        self.contents(ui, editor, press, &mut asked);
                    });
                    ui.layer_id()
                });
            (rect, shown.inner)
        };

        if let Some(at) = press {
            let over = ctx.layer_id_at(at);
            // The menu of a row is drawn outside the panel but is part of it.
            let menu =
                self.choosing.is_some() && over.is_some_and(|over| over.order == Order::Foreground);
            self.focused = menu || rect.contains(at) && over.is_none_or(|over| over == layer);
            if !self.focused {
                release_focus(&ctx, rect, layer);
            }
        }

        if asked.is_empty() {
            return;
        }
        // A name being left is put in before what was pressed to leave it.
        asked.sort_by_key(|asked| matches!(asked, Asked::Edit(_)));
        let mut close = false;
        for asked in asked {
            let done = match asked {
                Asked::Rename(part, short, text) => editor.rename_part(part, short, &text, names),
                Asked::Edit(edit) => editor.edit_parts(&edit, names),
                Asked::Close => {
                    close = true;
                    continue;
                }
            };
            if let Some(part) = done.and_then(|done| done.part) {
                self.touched = Some(part);
            }
        }
        if close {
            // A name still in its field, as where the press that left it and
            // this one came in one frame.
            self.commit(editor, names);
            self.toggle();
        }
        ctx.request_repaint();
    }

    /// The heading, the rows, the list where it is open, and the foot.
    fn contents(
        &mut self,
        ui: &mut Ui,
        editor: &Editor,
        press: Option<Pos2>,
        asked: &mut Vec<Asked>,
    ) {
        let p = palette_of(ui);
        let session = editor.doc().session();
        let rows = session.part_rows();
        let revision = session.revision();
        let selected = self
            .touched
            .filter(|id| rows.iter().any(|row| row.id == *id))
            .or_else(|| editor.selected_part());
        let at = selected.and_then(|id| rows.iter().position(|row| row.id == id));
        // A row can go while its menu is open, as by Undo from the menu bar.
        if let Some((key, _)) = &self.choosing
            && !rows.iter().any(|row| {
                row.id == *key || row.switches.iter().any(|switch| switch.measure == *key)
            })
        {
            self.choosing = None;
        }

        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        let heading = ui
            .label(
                RichText::new(tr(Msg::PartsPanel))
                    .font(style::semibold(15.0))
                    .color(p.text),
            )
            .rect;
        let corner = Rect::from_center_size(
            pos2(
                ui.max_rect().right() - CONTROL_HEIGHT / 2.0,
                heading.center().y,
            ),
            egui::Vec2::splat(CONTROL_HEIGHT),
        );

        let rest = (ui.available_height() - FOOT_HEIGHT - GAP).max(0.0);
        let adding = self.adding.is_some();
        // With the list open the rows keep what they need up to half.
        let room = if adding {
            (rest * 0.45).max(ROW_HEIGHT)
        } else {
            rest
        };
        ScrollArea::vertical()
            .id_salt("instrument_rows")
            .max_height(room)
            .min_scrolled_height(room)
            .auto_shrink([false, adding])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(GAP, 2.0);
                let drawn: Vec<Drawn> = rows
                    .iter()
                    .enumerate()
                    .map(|(index, row)| {
                        self.row(
                            ui,
                            row,
                            index,
                            rows.len(),
                            selected,
                            revision,
                            press.is_some(),
                            asked,
                        )
                    })
                    .collect();
                let groups: Vec<Rect> = drawn.iter().map(|drawn| drawn.group).collect();
                self.drop_line(ui, &rows, &groups, asked);
                let now = selected.zip(at);
                if now != self.shown && self.drag.is_none() {
                    self.shown = now;
                    if let Some(at) = at {
                        ui.scroll_to_rect(drawn[at].row, None);
                    }
                }
                // A press on a change must not then scroll its part into view,
                // which would move what was pressed from under the pointer.
                if let Some(at) = drawn.iter().position(|drawn| drawn.on_change) {
                    self.shown = Some((rows[at].id, at));
                }
            });

        if let Some(list) = &mut self.adding {
            let height =
                (ui.available_height() - FOOT_HEIGHT - FIELD_HEIGHT - 2.0 * GAP).max(ROW_HEIGHT);
            if let Some(instrument) = list.show(ui, height, self.composing) {
                asked.push(Asked::Edit(PartEdit::Add {
                    instrument,
                    below: selected,
                }));
            }
        }

        ui.horizontal(|ui| {
            if add_button(ui, self.adding.is_some()).clicked() {
                self.adding = match self.adding {
                    Some(_) => None,
                    None => Some(InstrumentList::adding()),
                };
                ui.ctx().request_repaint();
            }
            for (icon, name, to) in [
                (Icon::Up, Msg::PartsUp, at.and_then(|at| at.checked_sub(1))),
                (
                    Icon::Down,
                    Msg::PartsDown,
                    at.map(|at| at + 1).filter(|&to| to < rows.len()),
                ),
            ] {
                let pressed = ui
                    .add_enabled_ui(to.is_some(), |ui| icon_button(ui, icon, tr(name)))
                    .inner
                    .clicked();
                if let (true, Some(part), Some(to)) = (pressed, selected, to) {
                    asked.push(Asked::Edit(PartEdit::Move { part, to }));
                }
            }
        });

        // At the head, but drawn last so that Tab comes to the rows first.
        let mut corner = ui.new_child(UiBuilder::new().max_rect(corner));
        let close = icon_button(&mut corner, Icon::Close, tr(Msg::PartsClose));
        self.focused |= close.has_focus();
        if close.clicked() {
            asked.push(Asked::Close);
        }
    }

    /// One part: the grip, its two names, its instrument and its removal, and
    /// under them its changes of instrument.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        ui: &mut Ui,
        row: &PartRow,
        at: usize,
        count: usize,
        selected: Option<PartId>,
        revision: u64,
        press: bool,
        asked: &mut Vec<Asked>,
    ) -> Drawn {
        let p = palette_of(ui);
        let label = Doc::part_label(row, at);
        let rest = ui.available_width() - GRIP_WIDTH - CONTROL_HEIGHT - 4.0 * GAP;
        // The instrument gets the most, whose keys stand at the end.
        let (name, short) = ((rest * 0.38).floor(), (rest * 0.18).floor());
        let instrument = rest - name - short;
        let background = ui.painter().add(Shape::Noop);
        let mut focused = false;
        let rect = ui
            .push_id(row.id, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    focused |= self.grip(ui, row.id, &label, at, count, asked);
                    for (short_name, width) in [(false, name), (true, short)] {
                        cell(ui, width, Layout::left_to_right(Align::Center), |ui| {
                            focused |=
                                self.name_field(ui, row, short_name, &label, revision, asked);
                        });
                    }
                    cell(ui, instrument, Layout::left_to_right(Align::Center), |ui| {
                        let list = InstrumentList::choosing;
                        let (held, chosen) =
                            self.instrument(ui, row.id, row.instrument, list, &label);
                        focused |= held;
                        if let Some(instrument) = chosen {
                            asked.push(Asked::Edit(PartEdit::Change {
                                part: row.id,
                                instrument,
                            }));
                        }
                    });
                    cell(
                        ui,
                        CONTROL_HEIGHT,
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            let name = trf(Msg::PartsRemove, &[("part", &label)]);
                            let response = ui
                                .add_enabled_ui(count > 1, |ui| icon_button(ui, Icon::Close, &name))
                                .inner;
                            focused |= response.has_focus();
                            if response.clicked() {
                                asked.push(Asked::Edit(PartEdit::Remove { part: row.id }));
                            }
                        },
                    );
                })
                .response
                .rect
            })
            .inner;

        let mut group = rect;
        let mut on_change = false;
        for switch in &row.switches {
            let widths = [name + GAP + short, instrument];
            let (below, held) = self.change_row(ui, row.id, switch, &label, widths, asked);
            group = group.union(below);
            on_change |= held || press && ui.rect_contains_pointer(below);
            focused |= held;
        }
        // Not while a menu lies over the rows.
        on_change &= self.choosing.is_none();

        // A press anywhere in the row touches it, but not one on what lies
        // over it, such as the sounds panel.
        let pressed = self.choosing.is_none() && press && ui.rect_contains_pointer(group);
        // Not while a button is down: a press on the page leaves a field its
        // focus until it is released, which must not take the keys back.
        let focused = focused && !ui.input(|input| input.pointer.any_down());
        if focused || pressed {
            self.touched = Some(row.id);
            self.focused = true;
        }
        let fill = if self.drag == Some(row.id) {
            Some(p.item_hover)
        } else {
            (selected == Some(row.id)).then_some(p.accent_soft)
        };
        if let Some(fill) = fill {
            ui.painter().set(
                background,
                Shape::rect_filled(rect.expand2(vec2(2.0, 0.0)), 10, fill),
            );
        }
        Drawn {
            row: rect,
            group,
            on_change,
        }
    }

    /// A change of instrument under its part's row: the bar it starts at, what
    /// plays from there and its removal, `widths` being those of the first two.
    /// Returns where it stands and whether it has the focus.
    fn change_row(
        &mut self,
        ui: &mut Ui,
        part: PartId,
        switch: &SwitchRow,
        label: &str,
        widths: [f32; 2],
        asked: &mut Vec<Asked>,
    ) -> (Rect, bool) {
        let p = palette_of(ui);
        let from = trf(Msg::PartsFrom, &[("number", &switch.number.to_string())]);
        let label = format!("{label}, {from}");
        let measure = switch.measure;
        let mut focused = false;
        let rect = ui
            .push_id(measure, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    // No grip: a change goes where its part goes.
                    ui.allocate_space(vec2(GRIP_WIDTH, ROW_HEIGHT));
                    cell(ui, widths[0], Layout::left_to_right(Align::Center), |ui| {
                        // In line with the text of the name field above.
                        ui.add_space(8.0);
                        let text = RichText::new(&from)
                            .font(style::regular(13.0))
                            .color(p.muted);
                        ui.add(Label::new(text).truncate());
                    });
                    cell(ui, widths[1], Layout::left_to_right(Align::Center), |ui| {
                        let list = InstrumentList::for_bars;
                        let (held, chosen) =
                            self.instrument(ui, measure, switch.instrument, list, &label);
                        focused |= held;
                        if let Some(instrument) = chosen {
                            asked.push(Asked::Edit(PartEdit::PlaySwitch {
                                part,
                                measure,
                                instrument,
                            }));
                        }
                    });
                    cell(
                        ui,
                        CONTROL_HEIGHT,
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            let name = trf(Msg::PartsRemove, &[("part", &label)]);
                            let response = icon_button(ui, Icon::Close, &name);
                            focused |= response.has_focus();
                            if response.clicked() {
                                asked.push(Asked::Edit(PartEdit::DropSwitch { part, measure }));
                            }
                        },
                    );
                })
                .response
                .rect
            })
            .inner;
        (rect, focused)
    }

    /// The handle a row is dragged by, which Up and Down move when it has the
    /// focus. Returns whether it has.
    fn grip(
        &mut self,
        ui: &mut Ui,
        part: PartId,
        label: &str,
        at: usize,
        count: usize,
        asked: &mut Vec<Asked>,
    ) -> bool {
        let p = palette_of(ui);
        let (_, rect) = ui.allocate_space(vec2(GRIP_WIDTH, ROW_HEIGHT));
        let id = Id::unique(("instrument_grip", part));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        if response.clicked() || response.drag_started() {
            response.request_focus();
            // The keys can be held to the grip only from its second frame on.
            ui.ctx().request_repaint();
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.drag = Some(part);
        }
        let focused = response.has_focus();
        if focused {
            let (up, down) = ui.ctx().input_mut(|input| {
                (
                    input.count_and_consume_key(Modifiers::NONE, Key::ArrowUp),
                    input.count_and_consume_key(Modifiers::NONE, Key::ArrowDown),
                )
            });
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    id,
                    EventFilter {
                        vertical_arrows: true,
                        ..EventFilter::default()
                    },
                );
            });
            let to = (at + down).saturating_sub(up).min(count - 1);
            if to != at {
                asked.push(Asked::Edit(PartEdit::Move { part, to }));
            }
        }
        let held = self.drag == Some(part);
        if held {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        let ink = if focused { p.accent_strong } else { p.muted };
        icons::paint(ui, Icon::Grip, rect.center(), 16.0, ink);
        focused
    }

    /// A field of one of the part's names, applied on Enter or when left.
    /// Returns whether it has the focus.
    fn name_field(
        &mut self,
        ui: &mut Ui,
        row: &PartRow,
        short: bool,
        label: &str,
        revision: u64,
        asked: &mut Vec<Asked>,
    ) -> bool {
        let id = Id::unique(("instrument_field", row.id, short));
        let value = held(row, short);
        let mine = self
            .draft
            .as_mut()
            .filter(|draft| draft.part == row.id && draft.short == short);
        let typing = mine.is_some();
        let (mut text, mut typed) = match mine {
            Some(draft) => {
                if draft.revision != revision {
                    draft.text = value.to_owned();
                    draft.typed = false;
                    draft.revision = revision;
                }
                (draft.text.clone(), draft.typed)
            }
            None => (value.to_owned(), false),
        };
        let name = if short {
            Msg::PartsShort
        } else {
            Msg::PartsName
        };
        let width = ui.available_width();
        let response = style::field(
            ui,
            TextEdit::singleline(&mut text)
                .id(id)
                .font(style::regular(13.0))
                .margin(Margin::symmetric(8, 0))
                .desired_width(width),
            &trf(name, &[("part", label)]),
            width,
        );
        let focused = response.has_focus();
        typed |= response.changed();
        if focused {
            let next = Draft {
                part: row.id,
                short,
                text,
                typed,
                revision,
            };
            if let Some(left) = self.draft.replace(next)
                && (left.part, left.short) != (row.id, short)
                && left.typed
            {
                asked.push(Asked::Rename(left.part, left.short, left.text));
            }
        } else if typing {
            self.draft = None;
            // Enter enters what the field reads, typed or not.
            if typed || ui.input(|input| input.key_pressed(Key::Enter)) {
                asked.push(Asked::Rename(row.id, short, text));
            }
        }
        focused
    }

    /// The instrument of the row `key`, which opens `list` of it as a menu.
    /// Returns whether it has the focus, and what was chosen.
    fn instrument(
        &mut self,
        ui: &mut Ui,
        key: PartId,
        held: Option<Instrument>,
        list: fn(Option<Instrument>) -> InstrumentList,
        label: &str,
    ) -> (bool, Option<Instrument>) {
        let current = held.map_or(tr(Msg::PartsNone), |instrument| {
            instrument.row().name(interface_names())
        });
        let width = ui.available_width();
        let name = trf(Msg::PartsInstrument, &[("part", label)]);
        let response = select_button(ui, current, &name, width);
        if response.clicked() {
            self.choosing = Some((key, list(held)));
        }
        let mut chosen = None;
        let height = (ui.ctx().content_rect().height() - 120.0).clamp(ROW_HEIGHT * 2.0, 320.0);
        let shown = Popup::menu(&response)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .align(RectAlign::BOTTOM_END)
            .gap(6.0)
            .style(style::menu_style)
            .show(|ui| {
                ui.set_width(MENU_WIDTH);
                ui.spacing_mut().item_spacing.y = 4.0;
                let Some((_, list)) = self.choosing.as_mut().filter(|(row, _)| *row == key) else {
                    return;
                };
                chosen = list.show(ui, height, self.composing);
                if chosen.is_some() {
                    Popup::close_all(ui.ctx());
                }
            });
        if shown.is_none() && self.choosing.as_ref().is_some_and(|(row, _)| *row == key) {
            self.choosing = None;
        }
        (response.has_focus(), chosen)
    }

    /// Shows where the part being dragged will stand, scrolls to the rows out
    /// of sight, and moves it when it is dropped.
    fn drop_line(&mut self, ui: &mut Ui, rows: &[PartRow], rects: &[Rect], asked: &mut Vec<Asked>) {
        let Some(part) = self.drag else {
            return;
        };
        let (pointer, down, dt) = ui.input(|input| {
            (
                input.pointer.latest_pos(),
                input.pointer.primary_down(),
                input.stable_dt.min(0.1),
            )
        });
        let from = rows.iter().position(|row| row.id == part);
        let (Some(from), Some(pointer)) = (from, pointer) else {
            self.drag = None;
            return;
        };
        let p = palette_of(ui);
        let clip = ui.clip_rect();
        // Beside the panel there is nowhere to drop it.
        let over = clip.x_range().contains(pointer.x);
        // The part would stand between the rows `gap - 1` and `gap`.
        let gap = rects
            .iter()
            .filter(|rect| rect.center().y < pointer.y)
            .count();
        if !down {
            self.drag = None;
            let to = if gap > from { gap - 1 } else { gap };
            if over && to != from {
                asked.push(Asked::Edit(PartEdit::Move { part, to }));
            }
            ui.ctx().request_repaint();
            return;
        }
        ui.ctx().request_repaint();
        if !over {
            return;
        }
        if pointer.y < clip.top() + EDGE {
            ui.scroll_with_delta(vec2(0.0, SCROLL_SPEED * dt));
        } else if pointer.y > clip.bottom() - EDGE {
            ui.scroll_with_delta(vec2(0.0, -SCROLL_SPEED * dt));
        }
        let Some(last) = rects.last() else {
            return;
        };
        let y = rects
            .get(gap)
            .map_or(last.bottom() + 1.0, |rect| rect.top() - 1.0);
        ui.painter()
            .hline(last.x_range(), y, Stroke::new(2.0, p.accent));
    }
}

/// Where a part's row was drawn.
struct Drawn {
    row: Rect,
    /// With the changes of instrument under it, which move with the part.
    group: Rect,
    /// Whether one of those was pressed or has the focus.
    on_change: bool,
}

/// Takes the focus from a widget of the panel after a press elsewhere. egui
/// leaves it on a grip or a button, which would hold the page's keys back.
fn release_focus(ctx: &Context, panel: Rect, layer: LayerId) {
    let Some(id) = ctx.memory(|memory| memory.focused()) else {
        return;
    };
    // Rows scrolled out of sight stand above or below the panel.
    let ours = ctx.read_response(id).is_some_and(|response| {
        response.layer_id == layer && panel.x_range().contains(response.rect.center().x)
    });
    if ours {
        ctx.memory_mut(|memory| memory.surrender_focus(id));
    }
}

/// What the field of one of the names of `row` reads.
fn held(row: &PartRow, short: bool) -> &str {
    let name = if short { &row.short } else { &row.name };
    name.as_deref().unwrap_or_default()
}

/// The closed look of a select, as a button: its list has a search field, which
/// a combo box of egui's cannot hold still over its rows.
fn select_button(ui: &mut Ui, current: &str, name: &str, width: f32) -> Response {
    let p = palette_of(ui);
    let font = style::regular(13.0);
    // What the padding and the arrow leave.
    let text = fitted(ui, current, font.clone(), width - 34.0);
    let cut = text != current;
    let (rect, response) = ui.allocate_exact_size(vec2(width, FIELD_HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, name));
    let painter = opaque(ui);
    painter.rect(
        rect,
        10,
        p.field,
        Stroke::new(1.0, p.border),
        StrokeKind::Inside,
    );
    painter.text(
        pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        font,
        p.text,
    );
    icons::paint(
        ui,
        Icon::Down,
        pos2(rect.right() - 14.0, rect.center().y),
        16.0,
        p.text,
    );
    if cut {
        on_hover_tip(response, current, &[])
    } else {
        response
    }
}

/// The button of the foot that opens and closes the list to add from.
fn add_button(ui: &mut Ui, open: bool) -> Response {
    let p = palette_of(ui);
    let text = tr(Msg::PartsAdd);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), style::medium(13.0), p.text);
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 46.0, FOOT_HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, open, text));
    let painter = opaque(ui);
    let fill = if open {
        p.accent_soft
    } else if response.hovered() {
        p.item_hover
    } else {
        p.well
    };
    painter.rect_filled(rect, 10, fill);
    icons::paint(
        ui,
        Icon::Plus,
        pos2(rect.left() + 18.0, rect.center().y),
        16.0,
        p.text,
    );
    let at = pos2(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0);
    painter.galley(at, galley, p.text);
    response
}
