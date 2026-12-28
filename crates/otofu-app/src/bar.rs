//! The top bar: play, its speed and the sounds of the parts, undo and redo, the
//! view, the page, and the zoom.

use eframe::egui::{
    self, Align, CornerRadius, Frame, Layout, Margin, Panel, Popup, RectAlign, Response, Sense, Ui,
    WidgetInfo, accesskit::Role, text::LayoutJob, vec2,
};

use otofu_session::View;

use crate::{
    actions::Action,
    editor::{Editor, Fit},
    i18n::{Msg, tr, trf},
    icons::Icon,
    sounds,
    style::{
        self, BAR_HEIGHT, CONTROL_HEIGHT, MenuItem, icon_button, menu_body, menu_item,
        menu_separator, palette_of,
    },
};

/// The zoom menu's percentages of the printed size.
const PERCENTS: [u32; 5] = [50, 75, 100, 150, 200];
/// The speed menu's percentages of the written tempo.
const SPEEDS: [u32; 9] = [50, 60, 70, 80, 90, 100, 110, 125, 150];
/// The narrowest a number is, so that the controls do not move as it changes.
const NUMBER_WIDTH: f32 = 48.0;
/// The widest the view's label is, so that a long part name does not push the
/// controls off the bar. The label is cut short with an ellipsis beyond it, and
/// sooner where the window is narrow, down to `VIEW_LEAST`: it gives way first,
/// as the other controls cannot be cut.
const VIEW_WIDTH: f32 = 200.0;
const VIEW_LEAST: f32 = 24.0;
/// Space either side of a divider's rule, besides the bar's own gap.
const DIVIDER_MARGIN: f32 = 6.0;
/// `--radius-md`.
const RADIUS: u8 = 8;

/// Draws the bar and returns what the user asked for. `playing` is whether a
/// score plays, or `None` where nothing can play, which leaves out the button,
/// the menu of its `speed` and the button of the `sounds` panel, which is told
/// whether a part is muted or soloed.
pub fn show(
    ui: &mut Ui,
    editor: &Editor,
    playing: Option<bool>,
    speed: u32,
    sounds: &mut sounds::Panel,
    silenced: bool,
) -> Option<Action> {
    let p = palette_of(ui);
    let frame = Frame::NONE.fill(p.surface).inner_margin(Margin {
        left: 12,
        right: 10,
        top: 0,
        bottom: 0,
    });
    let mut asked = None;
    Panel::top("bar")
        .exact_size(BAR_HEIGHT)
        .frame(frame)
        .show(ui, |ui| {
            // The controls sit at the right, in the order the layout fills them
            // from the end.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let session = editor.doc().session();
                let pages = session.page_count();
                let index = editor.index();

                if button(ui, Icon::Plus, Msg::BarZoomIn, true) {
                    asked = Some(Action::ZoomIn);
                }
                if let Some(action) = zoom_menu(ui, editor) {
                    asked = Some(action);
                }
                if button(ui, Icon::Minus, Msg::BarZoomOut, true) {
                    asked = Some(Action::ZoomOut);
                }
                divider(ui);
                if button(ui, Icon::Right, Msg::BarNextPage, index + 1 < pages) {
                    asked = Some(Action::NextPage);
                }
                let position = format!("{} / {pages}", index + 1);
                let name = trf(
                    Msg::BarPage,
                    &[
                        ("index", &(index + 1).to_string()),
                        ("count", &pages.to_string()),
                    ],
                );
                number(ui, &position, &name, Sense::hover(), f32::INFINITY);
                if button(ui, Icon::Left, Msg::BarPreviousPage, index > 0) {
                    asked = Some(Action::PreviousPage);
                }
                divider(ui);
                if button(ui, Icon::Redo, Msg::BarRedo, session.can_redo()) {
                    asked = Some(Action::Redo);
                }
                if button(ui, Icon::Undo, Msg::BarUndo, session.can_undo()) {
                    asked = Some(Action::Undo);
                }
                if let Some(playing) = playing {
                    divider(ui);
                    sounds.button(ui, silenced);
                    if let Some(action) = speed_menu(ui, speed) {
                        asked = Some(action);
                    }
                    let (icon, name) = if playing {
                        (Icon::Stop, Msg::BarStop)
                    } else {
                        (Icon::Play, Msg::BarPlay)
                    };
                    if button(ui, icon, name, true) {
                        // egui also clicks a focused button on Space, which the
                        // key table binds as well: a repeat must not toggle
                        // again, and Shift starts over as it does elsewhere.
                        let (held, shifted) = ui.input(|input| {
                            let mut presses = input.events.iter().filter_map(|event| match event {
                                egui::Event::Key {
                                    key: key @ (egui::Key::Space | egui::Key::Enter),
                                    pressed: true,
                                    repeat,
                                    modifiers,
                                    ..
                                } => Some((*key, *repeat, modifiers.shift)),
                                _ => None,
                            });
                            let held = presses.clone().any(|(_, repeat, _)| repeat);
                            let shifted =
                                presses.any(|(key, _, shift)| key == egui::Key::Space && shift);
                            (held, shifted)
                        });
                        if !held {
                            asked = Some(if shifted {
                                Action::PlayFromStart
                            } else {
                                Action::Play
                            });
                        }
                    }
                }
                if let Some(action) = view_menu(ui, editor) {
                    asked = Some(action);
                }
            });
        });
    asked
}

/// An icon button, switched off when `enabled` is false. Returns whether it
/// was clicked.
fn button(ui: &mut Ui, icon: Icon, name: Msg, enabled: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| icon_button(ui, icon, tr(name)))
        .inner
        .clicked()
}

/// A rule between groups: 1 px wide and 20 high, with its margin.
fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0 + 2.0 * DIVIDER_MARGIN, 20.0), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        egui::Stroke::new(1.0, palette_of(ui).border),
    );
}

/// A number of the bar, in a box at least `NUMBER_WIDTH` and at most
/// `max_width` wide, with `name` as what a screen reader says. With
/// `Sense::click` it is a button that fills while it is hovered or its menu is
/// open. A `max_width` below `NUMBER_WIDTH` is the box's width too.
fn number(ui: &mut Ui, text: &str, name: &str, sense: Sense, max_width: f32) -> Response {
    let p = palette_of(ui);
    let mut job = LayoutJob::simple_singleline(text.to_owned(), style::regular(13.0), p.text);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width);
    let galley = ui.painter().layout_job(job);
    let (rect, response) = ui.allocate_exact_size(
        vec2(
            galley.size().x.max(NUMBER_WIDTH.min(max_width)),
            CONTROL_HEIGHT,
        ),
        sense,
    );
    let role = if sense == Sense::hover() {
        Role::Label
    } else {
        Role::Button
    };
    response.widget_info(|| WidgetInfo::labeled(role, true, name));
    if response.hovered() || Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response)) {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(RADIUS), p.item_hover);
    }
    let at = rect.center() - galley.size() / 2.0;
    ui.painter().galley(at, galley, p.text);
    response
}

/// The view shown, which opens the menu of the full score and the parts, and
/// has the panel of instruments at its foot. A score of one part has nothing to
/// choose between, so it gets no menu.
fn view_menu(ui: &mut Ui, editor: &Editor) -> Option<Action> {
    let doc = editor.doc();
    let session = doc.session();
    let parts = session.part_views();
    // Parts taken out while one is shown can leave that view of the only
    // part, to be left here.
    if parts.len() < 2 && session.view() == View::Score {
        return None;
    }
    divider(ui);
    let shown = session.view();
    // The label gives way in a narrow window, so that the controls laid out
    // before it stay in view.
    let width = ui.available_width().clamp(VIEW_LEAST, VIEW_WIDTH);
    let response = number(
        ui,
        &doc.view_label(shown),
        tr(Msg::BarView),
        Sense::click(),
        width,
    );

    let mut asked = None;
    Popup::menu(&response)
        .align(RectAlign::BOTTOM_END)
        .gap(6.0)
        .style(style::menu_style)
        .show(|ui| {
            menu_body(ui);
            let views =
                std::iter::once(View::Score).chain(parts.iter().map(|part| View::Part(part.id)));
            for view in views {
                let item = MenuItem {
                    label: &doc.view_label(view),
                    checked: view == shown,
                    ..MenuItem::default()
                };
                if menu_item(ui, &item).clicked() {
                    asked = Some(Action::ShowView(view));
                }
            }
            menu_separator(ui);
            let item = MenuItem {
                label: tr(Msg::MenuInstruments),
                ..MenuItem::default()
            };
            if menu_item(ui, &item).clicked() {
                asked = Some(Action::Instruments);
            }
        });
    asked
}

/// The speed as a percentage of the written tempo, which opens the menu of
/// percentages.
fn speed_menu(ui: &mut Ui, speed: u32) -> Option<Action> {
    let text = format!("{speed}%");
    let response = number(ui, &text, tr(Msg::BarSpeed), Sense::click(), f32::INFINITY);

    let mut asked = None;
    Popup::menu(&response)
        .align(RectAlign::BOTTOM_END)
        .gap(6.0)
        .style(style::menu_style)
        .show(|ui| {
            menu_body(ui);
            for percent in SPEEDS {
                let item = MenuItem {
                    label: &format!("{percent}%"),
                    checked: percent == speed,
                    ..MenuItem::default()
                };
                if menu_item(ui, &item).clicked() {
                    asked = Some(Action::Speed(percent));
                }
            }
        });
    asked
}

/// The zoom as a percentage, which opens the menu of fits and percentages.
fn zoom_menu(ui: &mut Ui, editor: &Editor) -> Option<Action> {
    let text = format!("{}%", editor.percent());
    let response = number(ui, &text, tr(Msg::BarZoom), Sense::click(), f32::INFINITY);

    let mut asked = None;
    Popup::menu(&response)
        .align(RectAlign::BOTTOM_END)
        .gap(6.0)
        .style(style::menu_style)
        .show(|ui| {
            menu_body(ui);
            let mut row = |ui: &mut Ui, label: &str, checked: bool, action: Action| {
                let item = MenuItem {
                    label,
                    checked,
                    ..MenuItem::default()
                };
                if menu_item(ui, &item).clicked() {
                    asked = Some(action);
                }
            };
            let fit = editor.fit();
            row(
                ui,
                tr(Msg::ZoomFitWidth),
                fit == Some(Fit::Width),
                Action::FitTo(Fit::Width),
            );
            row(
                ui,
                tr(Msg::ZoomFitPage),
                fit == Some(Fit::Page),
                Action::FitTo(Fit::Page),
            );
            menu_separator(ui);
            for percent in PERCENTS {
                let label = if percent == 100 {
                    trf(Msg::ZoomActual, &[("percent", "100")])
                } else {
                    format!("{percent}%")
                };
                let checked = fit.is_none() && editor.percent() == percent;
                row(ui, &label, checked, Action::ZoomTo(percent));
            }
        });
    asked
}
