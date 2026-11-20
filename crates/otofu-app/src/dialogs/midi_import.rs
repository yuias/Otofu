//! The Import MIDI File Options dialog: how a MIDI file becomes a score.

use eframe::egui::{
    self, Color32, RichText, Sense, Stroke, StrokeKind, Ui, WidgetInfo, accesskit::Role, pos2,
    text::LayoutJob, vec2,
};

use crate::{
    dialogs::new_score::{KEYS, clamp, key_name},
    i18n::{Msg, tr},
    icons::{self, Icon},
    prefs::{KeyFrom, Layout, MidiImport, TimeFrom},
    style::{
        self, MenuItem, Sheet, SheetText, menu_heading_style, menu_item, opaque, palette_of,
        regular, select, text_button, text_field, well,
    },
};

/// What the dialog holds while it is open: the stored choices it opened on,
/// the file waiting for them, and the time signature as typed so that its two
/// halves can be edited one at a time.
pub struct Wanted {
    pub stored: MidiImport,
    pub beats: String,
    pub unit: String,
    /// The MIDI file being imported and its name.
    pub bytes: Vec<u8>,
    pub name: String,
    composing: bool,
}

/// How the dialog was answered.
#[derive(Debug)]
pub enum Outcome {
    /// The choices, with the time signature held within what a score can have.
    Import(MidiImport),
    Cancel,
}

impl Wanted {
    pub fn new(stored: &MidiImport, bytes: Vec<u8>, name: String) -> Self {
        Self {
            beats: stored.beats.to_string(),
            unit: stored.unit.to_string(),
            stored: stored.clone(),
            bytes,
            name,
            composing: false,
        }
    }

    /// The choices these fields make.
    pub fn result(&self) -> MidiImport {
        MidiImport {
            beats: clamp(&self.beats, 1.0, 32.0) as u8,
            unit: clamp(&self.unit, 1.0, 64.0) as u8,
            ..self.stored.clone()
        }
    }
}

/// A round choice with its label, 16 points across. Setting `chosen` is the
/// caller's.
fn radio(ui: &mut Ui, chosen: bool, label: &str) -> egui::Response {
    let p = palette_of(ui);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), regular(13.0), p.text);
    let (rect, response) =
        ui.allocate_exact_size(vec2(22.0 + galley.size().x, 20.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, label));
    let painter = opaque(ui);
    let centre = pos2(rect.left() + 8.0, rect.center().y);
    painter.circle(
        centre,
        7.25,
        p.field,
        Stroke::new(1.5, if chosen { p.accent } else { p.border }),
    );
    if chosen {
        painter.circle_filled(centre, 3.2, p.accent);
    }
    painter.galley(
        pos2(rect.left() + 22.0, rect.center().y - galley.size().y / 2.0),
        galley,
        p.text,
    );
    response
}

/// A square choice with its label, 16 points across.
fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str) {
    let p = palette_of(ui);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), regular(13.0), p.text);
    let (rect, response) =
        ui.allocate_exact_size(vec2(22.0 + galley.size().x, 20.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *checked, label));
    let painter = opaque(ui);
    let square =
        egui::Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), vec2(16.0, 16.0));
    painter.rect(
        square.shrink(0.75),
        4,
        if *checked { p.accent } else { p.field },
        Stroke::new(1.5, if *checked { p.accent } else { p.border }),
        StrokeKind::Middle,
    );
    if *checked {
        icons::paint(ui, Icon::Check, square.center(), 12.0, p.on_accent);
    }
    painter.galley(
        pos2(rect.left() + 22.0, rect.center().y - galley.size().y / 2.0),
        galley,
        p.text,
    );
    if response.clicked() {
        *checked = !*checked;
    }
}

/// The three layouts side by side, as large buttons of equal height.
fn layouts(ui: &mut Ui, layout: &mut Layout) {
    let p = palette_of(ui);
    let choices = [
        (Layout::Tracks, Msg::MidiLayoutTracks),
        (Layout::Channels, Msg::MidiLayoutChannels),
        (Layout::List, Msg::MidiLayoutList),
    ];
    let gap = 4.0;
    let width = (ui.available_width() - 2.0 * gap) / 3.0;
    // The text wraps inside the button's padding, and short of the check
    // that only the chosen one shows.
    let wrap_for = |chosen: bool| width - 28.0 - if chosen { 18.0 } else { 0.0 };
    let galleys: Vec<_> = choices
        .iter()
        .map(|(choice, name)| {
            let wrap = wrap_for(*layout == *choice);
            let font = if *layout == *choice {
                style::medium(13.0)
            } else {
                regular(13.0)
            };
            let mut job = LayoutJob::simple(tr(*name).to_owned(), font, Color32::WHITE, wrap);
            job.halign = egui::Align::Center;
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        })
        .collect();
    let height = galleys
        .iter()
        .map(|galley| galley.size().y + 12.0)
        .fold(style::DIALOG_BUTTON_HEIGHT, f32::max);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for ((choice, name), galley) in choices.into_iter().zip(galleys) {
            let chosen = *layout == choice;
            let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
            response
                .widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, tr(name)));
            let painter = opaque(ui);
            painter.rect_filled(rect, 10, if chosen { p.accent_soft } else { p.well });
            let ink = if chosen { p.accent_strong } else { p.muted };
            let centre = pos2(rect.left() + 14.0 + wrap_for(chosen) / 2.0, rect.center().y);
            painter.galley_with_override_text_color(
                centre - galley.rect.center().to_vec2(),
                galley,
                ink,
            );
            if chosen {
                icons::paint(
                    ui,
                    Icon::Check,
                    pos2(rect.right() - 21.0, rect.center().y),
                    14.0,
                    ink,
                );
            }
            if response.clicked() {
                *layout = choice;
            }
        }
    });
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &egui::Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::MidiTitle),
        description: None,
        cancel: tr(Msg::InfoCancel),
        submit: tr(Msg::InfoOk),
    };
    let mut composing = wanted.composing;
    let Sheet {
        cancelled,
        submitted,
        ..
    } = style::sheet_with(
        ctx,
        "otofu-midi-import",
        &text,
        &mut composing,
        |ui| {
            // The Quantization Settings dialog is not built yet.
            ui.add_enabled_ui(false, |ui| text_button(ui, tr(Msg::MidiQuantButton)))
                .inner
                .clicked()
        },
        |ui| {
            let p = palette_of(ui);
            let across = ui.available_width();
            let inner = across - 28.0;
            let stored = &mut wanted.stored;

            layouts(ui, &mut stored.layout);
            // Opens the Track/Channel Mapping dialog, which is not built yet.
            ui.add_enabled_ui(false, |ui| text_button(ui, tr(Msg::MidiLayoutSelect)));

            well(ui, across, tr(Msg::MidiKey), |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(12.0, 6.0);
                    for (choice, name) in [
                        (KeyFrom::File, Msg::MidiUseFile),
                        (KeyFrom::Infer, Msg::MidiKeyInfer),
                        (KeyFrom::Set, Msg::MidiKeySet),
                    ] {
                        if radio(ui, stored.key == choice, tr(name)).clicked() {
                            stored.key = choice;
                        }
                    }
                });
                ui.add_enabled_ui(stored.key == KeyFrom::Set, |ui| {
                    select(
                        ui,
                        "midi-key",
                        tr(Msg::MidiKeySet),
                        key_name(stored.fifths),
                        inner,
                        |ui| {
                            for (fifths, name) in KEYS {
                                let row = MenuItem {
                                    label: tr(name),
                                    checked: stored.fifths == fifths,
                                    ..MenuItem::default()
                                };
                                if menu_item(ui, &row).clicked() {
                                    stored.fifths = fifths;
                                    ui.close();
                                }
                            }
                        },
                    );
                });
            });

            well(ui, across, tr(Msg::MidiTime), |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(12.0, 6.0);
                    for (choice, name) in [
                        (TimeFrom::File, Msg::MidiUseFile),
                        (TimeFrom::Set, Msg::MidiTimeSet),
                    ] {
                        if radio(ui, stored.time == choice, tr(name)).clicked() {
                            stored.time = choice;
                        }
                    }
                });
                ui.add_enabled_ui(stored.time == TimeFrom::Set, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let field = (inner - 12.0 - 7.0) / 2.0;
                        text_field(ui, &mut wanted.beats, tr(Msg::NewBeats), field);
                        ui.label(RichText::new("/").color(p.muted));
                        text_field(ui, &mut wanted.unit, tr(Msg::NewUnit), field);
                    });
                });
            });

            well(ui, across, "", |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                checkbox(ui, &mut stored.percussion, tr(Msg::MidiPercussion));
                ui.add_enabled_ui(stored.percussion, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(
                            RichText::new(tr(Msg::MidiPercussionChannels))
                                .text_style(menu_heading_style())
                                .color(p.muted),
                        );
                        let width = ui.available_width();
                        text_field(
                            ui,
                            &mut stored.percussion_channels,
                            tr(Msg::MidiPercussionChannels),
                            width,
                        );
                    });
                });
            });

            well(ui, across, "", |ui| {
                checkbox(ui, &mut stored.skip_dialog, tr(Msg::MidiSkipDialog));
            });
        },
    );
    wanted.composing = composing;
    if cancelled {
        Some(Outcome::Cancel)
    } else if submitted {
        Some(Outcome::Import(wanted.result()))
    } else {
        None
    }
}
