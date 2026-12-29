//! The panel of instruments and volumes: one row per part, opened from the bar.
//!
//! The panel is drawn in an `Area` of its own with its open state held here,
//! not as a popup of egui's. egui keeps one open popup per window, so the
//! instrument list of a row would close the panel it stands in, and any open
//! popup also takes every key from the window.

use std::sync::LazyLock;

use eframe::egui::{
    self, Align, Align2, Area, Context, Frame, Id, Label, Layout, Margin, Order, Popup, Rect,
    RichText, ScrollArea, Sense, SliderClamping, Ui, WidgetInfo, accesskit::Role,
    containers::PopupCloseBehavior, style::HandleShape, vec2,
};
use otofu_document::Sound;
use otofu_model::{Event, Id as PartId, NotePlacement, Part};
use otofu_playback::part_sound;
use otofu_session::View;

use crate::{
    doc::Doc,
    i18n::{Msg, tr, trf},
    icons::{self, Icon},
    playback::Playback,
    style::{
        self, BAR_HEIGHT, CONTROL_HEIGHT, MenuItem, menu_item, menu_separator, on_hover_tip,
        opaque, palette_of, select_closing,
    },
};

/// The width of the panel, before a narrow window takes some of it.
const PANEL_WIDTH: f32 = 470.0;
const ROW_HEIGHT: f32 = 34.0;
/// A toggle of mute or solo.
const TOGGLE_SIZE: f32 = 26.0;
/// The number beside a volume: "-60 dB".
const READOUT_WIDTH: f32 = 50.0;
/// What a closed instrument field takes besides its text: padding and the
/// arrow.
const FIELD_ROOM: f32 = 44.0;
/// The width of the instrument list: the first entry, which names the
/// instrument sounded where none is chosen, is the longest line.
const LIST_WIDTH: f32 = 360.0;
/// The first message of the instruments and of the families, as the catalogue
/// sorts them, which puts the 128 programs and the 16 families in order.
static FIRST_PROGRAM: LazyLock<usize> = LazyLock::new(|| first_of("gm_program_000"));
static FIRST_FAMILY: LazyLock<usize> = LazyLock::new(|| first_of("gm_family_00"));

fn first_of(key: &str) -> usize {
    Msg::ALL
        .iter()
        .position(|msg| msg.key() == key)
        .unwrap_or_else(|| panic!("the catalogue has {key}"))
}

/// The name of a General Midi program, 0 to 127.
pub fn program_name(program: u8) -> &'static str {
    tr(Msg::ALL[*FIRST_PROGRAM + usize::from(program.min(Sound::MAX_PROGRAM))])
}

/// The name of one of the 16 families of eight programs.
fn family_name(family: usize) -> &'static str {
    tr(Msg::ALL[*FIRST_FAMILY + family])
}

/// What the user asked of a part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    /// `None` leaves the instrument to the part.
    Program(PartId, Option<u8>),
    Gain(PartId, f32),
    Mute(PartId, bool),
    Solo(PartId, bool),
}

/// One part as the panel shows it.
struct Row {
    id: PartId,
    label: String,
    /// The program the part's instrument or name gives.
    own: u8,
    drums: bool,
    program: Option<u8>,
    gain_db: f32,
    mute: bool,
    solo: bool,
}

#[derive(Default)]
pub struct Panel {
    open: bool,
    /// The bar's button as drawn last, which the panel hangs from.
    button: Option<Rect>,
    /// Which parts play drums, for the music revision they were found at.
    drums: Option<(u64, Vec<bool>)>,
}

impl Panel {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The button of the bar. `silenced` is whether a part is muted or
    /// soloed, which it shows while the panel is closed too.
    pub fn button(&mut self, ui: &mut Ui, silenced: bool) {
        let p = palette_of(ui);
        let name = tr(if silenced {
            Msg::SoundsButtonSilenced
        } else {
            Msg::SoundsButton
        });
        let (rect, response) =
            ui.allocate_exact_size(egui::Vec2::splat(CONTROL_HEIGHT), Sense::click());
        self.button = Some(rect);
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, self.open, name));
        let painter = opaque(ui);
        if response.hovered() || self.open {
            painter.rect_filled(rect, 8, p.item_hover);
        }
        let ink = if silenced { p.accent_strong } else { p.text };
        icons::paint(ui, Icon::Sounds, rect.center(), 18.0, ink);
        if silenced {
            painter.circle_filled(rect.right_top() + vec2(-6.0, 6.0), 3.0, p.accent);
        }
        if response.clicked() {
            self.open = !self.open;
        }
        on_hover_tip(response, name, &[]);
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// Draws the panel if it is open, and returns what the user changed in it.
    pub fn show(&mut self, ctx: &Context, doc: &Doc, playback: &Playback) -> Vec<Change> {
        let Some(anchor) = self.button.filter(|_| self.open) else {
            return Vec::new();
        };
        let session = doc.session();
        let score = session.score();
        let revision = session.music_revision();
        if self.drums.as_ref().is_none_or(|(at, _)| *at != revision) {
            let found = score.parts.iter().map(plays_drums).collect();
            self.drums = Some((revision, found));
        }
        let drums = &self.drums.as_ref().expect("found above").1;
        let rows: Vec<Row> = score
            .parts
            .iter()
            .enumerate()
            .map(|(index, part)| {
                let sound = session.sound(part.id);
                Row {
                    id: part.id,
                    label: doc.view_label(View::Part(part.id)),
                    own: part_sound(score, index).program,
                    drums: drums[index],
                    program: sound.program,
                    gain_db: sound.gain_db,
                    mute: playback.muted(part.id),
                    solo: playback.soloed(part.id),
                }
            })
            .collect();

        // A list that is open takes the first Escape and the first click
        // outside, as the menus do, so it is asked before the frame draws.
        let list_open = Popup::is_any_open(ctx);
        let width = style::sheet_width(ctx, PANEL_WIDTH);
        let room = ctx.content_rect().height() - BAR_HEIGHT - 24.0;
        let mut changes = Vec::new();
        let shown = Area::new(Id::unique("sounds_panel"))
            // Under the lists that open from it, whatever was clicked last.
            .order(Order::Middle)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(anchor.right_bottom() + vec2(0.0, 6.0))
            .sense(Sense::click_and_drag())
            .accessible_name(tr(Msg::SoundsPanel))
            .show(ctx, |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(width - 2.0 * 8.0 - 2.0);
                    ScrollArea::vertical()
                        .max_height(room.max(ROW_HEIGHT * 2.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
                            for row in &rows {
                                ui.push_id(row.id, |ui| row_ui(ui, row, &mut changes));
                            }
                        });
                });
            });

        let area = shown.response.rect;
        let (escaped, pressed) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::Escape),
                input
                    .pointer
                    .any_pressed()
                    .then(|| input.pointer.interact_pos())
                    .flatten(),
            )
        });
        let outside = pressed.is_some_and(|at| !area.contains(at) && !anchor.contains(at));
        if !list_open && (escaped || outside) {
            self.open = false;
        }
        changes
    }
}

/// One row: the name, the instrument, the volume, and mute and solo.
fn row_ui(ui: &mut Ui, row: &Row, changes: &mut Vec<Change>) {
    let p = palette_of(ui);
    let total = ui.available_width();
    let instrument = (total * 0.3).clamp(110.0, 150.0);
    let slider = (total * 0.2).clamp(56.0, 96.0);
    let gap = ui.spacing().item_spacing.x;
    let name =
        (total - instrument - slider - READOUT_WIDTH - 2.0 * TOGGLE_SIZE - 5.0 * gap).max(40.0);
    ui.horizontal(|ui| {
        cell(ui, name, Layout::left_to_right(Align::Center), |ui| {
            ui.add(Label::new(RichText::new(&row.label).color(p.text)).truncate());
        });
        cell(ui, instrument, Layout::left_to_right(Align::Center), |ui| {
            if row.drums {
                ui.add(Label::new(
                    RichText::new(tr(Msg::SoundsDrums)).color(p.muted),
                ));
            } else {
                instrument_select(ui, row, instrument, changes);
            }
        });
        cell(ui, slider, Layout::left_to_right(Align::Center), |ui| {
            volume(ui, row, slider, changes);
        });
        cell(
            ui,
            READOUT_WIDTH,
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.label(RichText::new(readout(row.gain_db)).color(p.muted));
            },
        );

        let (mute, solo) = (
            toggle(
                ui,
                "M",
                row.mute,
                &trf(Msg::SoundsMuteOf, &[("part", &row.label)]),
            ),
            toggle(
                ui,
                "S",
                row.solo,
                &trf(Msg::SoundsSoloOf, &[("part", &row.label)]),
            ),
        );
        if mute {
            changes.push(Change::Mute(row.id, !row.mute));
        }
        if solo {
            changes.push(Change::Solo(row.id, !row.solo));
        }
    });
}

/// A column of a row: `width` wide whatever it holds, so that the rows line up.
pub(crate) fn cell(ui: &mut Ui, width: f32, layout: Layout, content: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(width, ROW_HEIGHT), layout, |ui| {
        ui.set_min_size(vec2(width, ROW_HEIGHT));
        content(ui);
    });
}

/// `text`, cut short with an ellipsis to the `room` a closed field has for it
/// in `font`: a field grows with its text, which would push the columns after
/// it away from those of the other rows.
pub(crate) fn fitted(ui: &Ui, text: &str, font: egui::FontId, room: f32) -> String {
    let fits = |text: &str| {
        let galley =
            ui.painter()
                .layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE);
        galley.size().x <= room
    };
    let mut text = text.to_owned();
    if !fits(&text) {
        while !text.is_empty() && !fits(&format!("{text}…")) {
            text.pop();
        }
        text.push('…');
    }
    text
}

/// The instrument of a part: the part's own, then the families.
fn instrument_select(ui: &mut Ui, row: &Row, width: f32, changes: &mut Vec<Change>) {
    let current = program_name(row.program.unwrap_or(row.own));
    let current = fitted(ui, current, style::medium(15.0), width - FIELD_ROOM);
    let name = trf(Msg::SoundsInstrumentOf, &[("part", &row.label)]);
    // The list is "from the instrument" and the 16 families, one of them open at a
    // time. The families open in place, not as submenus: one list, no second
    // popup to place and close, and a family opens by a click as well as by
    // hovering. Its rows only fold and open, so the list stays until a choice
    // or a click outside closes it.
    ui.spacing_mut().combo_height = 380.0;
    select_closing(
        ui,
        "instrument",
        &name,
        &current,
        width,
        PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_width(LIST_WIDTH);
            let unchosen = trf(
                Msg::SoundsFromInstrument,
                &[("instrument", program_name(row.own))],
            );
            let item = MenuItem {
                label: &unchosen,
                checked: row.program.is_none(),
                ..MenuItem::default()
            };
            let open = ui.scope_id().with("family");
            let mut chosen = None;
            if menu_item(ui, &item).clicked() {
                chosen = Some(None);
            }
            menu_separator(ui);
            // Opens at the family of the instrument chosen, until another is
            // opened.
            let shown: Option<usize> = ui
                .data(|data| data.get_temp(open))
                .unwrap_or(row.program.map(|program| usize::from(program) / 8));
            for family in 0..16 {
                let item = MenuItem {
                    label: family_name(family),
                    submenu: shown != Some(family),
                    ..MenuItem::default()
                };
                if menu_item(ui, &item).clicked() {
                    let now = (shown != Some(family)).then_some(family);
                    ui.data_mut(|data| data.insert_temp(open, now));
                }
                if shown != Some(family) {
                    continue;
                }
                Frame::NONE
                    .inner_margin(Margin {
                        left: 14,
                        ..Margin::ZERO
                    })
                    .show(ui, |ui| {
                        for program in (family * 8..family * 8 + 8).map(|number| number as u8) {
                            let item = MenuItem {
                                label: program_name(program),
                                checked: row.program == Some(program),
                                ..MenuItem::default()
                            };
                            if menu_item(ui, &item).clicked() {
                                chosen = Some(Some(program));
                            }
                        }
                    });
            }
            if let Some(program) = chosen {
                changes.push(Change::Program(row.id, program));
                ui.data_mut(|data| data.remove_temp::<Option<usize>>(open));
                Popup::close_all(ui.ctx());
            }
        },
    );
}

/// The volume, in whole decibels so that 0 dB is reached by dragging, by the
/// arrow keys or by a double click, which resets it.
fn volume(ui: &mut Ui, row: &Row, width: f32, changes: &mut Vec<Change>) {
    let p = palette_of(ui);
    ui.scope(|ui| {
        let style = ui.style_mut();
        style.spacing.slider_width = width;
        style.spacing.slider_rail_height = 4.0;
        // The handle is as wide as the slider is high.
        style.spacing.interact_size.y = 18.0;
        style.visuals.slider_trailing_fill = true;
        // The rail and the handle's fill share a colour in egui's slider, so the
        // handle gets a ring in the accent.
        for widget in [
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
        ] {
            widget.bg_fill = p.border;
            widget.fg_stroke = egui::Stroke::new(2.0, p.accent);
        }
        let mut gain = row.gain_db;
        let response = ui.add(
            egui::Slider::new(&mut gain, Sound::MIN_GAIN_DB..=Sound::MAX_GAIN_DB)
                .step_by(1.0)
                .show_value(false)
                .clamping(SliderClamping::Always)
                .handle_shape(HandleShape::Circle),
        );
        let name = trf(Msg::SoundsVolumeOf, &[("part", &row.label)]);
        let reset = response.contains_pointer()
            && ui.input(|input| {
                input
                    .pointer
                    .button_double_clicked(egui::PointerButton::Primary)
            });
        if reset {
            gain = 0.0;
        }
        response.widget_info(|| WidgetInfo::slider(true, f64::from(gain), &name));
        if (reset || response.changed()) && gain != row.gain_db {
            changes.push(Change::Gain(row.id, gain));
        }
    });
}

/// "-6 dB", "0 dB", "+3 dB".
fn readout(gain_db: f32) -> String {
    let whole = gain_db.round() as i32;
    match whole {
        0 => "0 dB".to_owned(),
        _ => format!("{whole:+} dB"),
    }
}

/// A square toggle with a letter, `name` being what a screen reader says.
/// Returns whether it was clicked.
fn toggle(ui: &mut Ui, letter: &str, on: bool, name: &str) -> bool {
    let p = palette_of(ui);
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(TOGGLE_SIZE), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
    let painter = opaque(ui);
    let (fill, ink) = if on {
        (p.accent, p.on_accent)
    } else if response.hovered() {
        (p.item_hover, p.muted)
    } else {
        (p.well, p.muted)
    };
    painter.rect_filled(rect, 6, fill);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        style::medium(12.0),
        ink,
    );
    on_hover_tip(response, name, &[]).clicked()
}

/// Whether a part is written for drums where it plays its own instrument: a
/// bar there is of drums, or has a note with no pitch. That instrument is then
/// not a choice, since drums sound from the drum channel whatever the program
/// is. Bars given to drums for a while leave the choice for the rest.
fn plays_drums(part: &Part) -> bool {
    let own = |measure: usize| {
        part.switch_at(measure)
            .is_none_or(|switch| switch.instrument == part.instrument)
    };
    part.staves.iter().any(|staff| {
        let bars = staff.measures.iter().zip(staff.drum_bars());
        bars.enumerate().filter(|&(at, _)| own(at)).any(|(_, (measure, drum))| {
            drum || measure.voices.iter().flat_map(|voice| &voice.events).any(|event| {
                matches!(event, Event::Chord(chord)
                    if chord.notes.iter().any(|note| matches!(note.placement, NotePlacement::Unpitched { .. })))
            })
        })
    })
}
