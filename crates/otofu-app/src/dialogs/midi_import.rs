//! The Import MIDI File Options dialog: how a MIDI file becomes a score.

use eframe::egui::{self, RichText, vec2};
use otofu_midi::{FileSummary, StaffMapping, default_mapping};
use otofu_quantise::Settings;

use crate::{
    dialogs::{
        new_score::{KEYS, clamp, key_name},
        quantisation, track_mapping,
    },
    i18n::{Msg, tr},
    prefs::{KeyFrom, Layout, MidiImport, TimeFrom},
    style::{
        self, MenuItem, Sheet, SheetText, checkbox, keep_enter, menu_heading_style, menu_item,
        options, palette_of, radio, select, text_button, text_field, well,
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
    /// What the file holds, if it could be read, which the mapping dialog
    /// shows and goes back to.
    summary: Option<FileSummary>,
    /// The rows of the Track/Channel Mapping dialog for this file. They start
    /// as one per track and belong to the file, so they are not stored.
    pub mapping: Vec<StaffMapping>,
    /// The dialog standing over this one, which has the keyboard until it is
    /// answered.
    nested: Option<Nested>,
    composing: bool,
}

/// A dialog opened from this one.
enum Nested {
    Quantisation(quantisation::Wanted),
    Mapping(track_mapping::Wanted),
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
        // A file that cannot be summarised fails to import too, with its own
        // message, so here it only leaves the mapping without rows.
        let summary = otofu_midi::summary(&bytes).ok();
        Self {
            mapping: summary.as_ref().map(default_mapping).unwrap_or_default(),
            summary,
            beats: stored.beats.to_string(),
            unit: stored.unit.to_string(),
            stored: stored.clone(),
            bytes,
            name,
            nested: None,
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

/// Shows the dialog over the window until it is answered. Quantization
/// Settings, opened from here, keeps what it is answered with in
/// `quantisation` at once, whether or not the import goes ahead.
pub fn show(
    ctx: &egui::Context,
    wanted: &mut Wanted,
    quantisation: &mut Option<Settings>,
) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::MidiTitle),
        description: None,
        cancel: tr(Msg::InfoCancel),
        submit: tr(Msg::InfoOk),
    };
    let mut composing = wanted.composing;
    let mut select_clicked = false;
    let Sheet {
        cancelled,
        submitted,
        leading,
        ..
    } = style::sheet_with(
        ctx,
        "otofu-midi-import",
        &text,
        &mut composing,
        |ui| text_button(ui, tr(Msg::MidiQuantButton)).clicked(),
        |ui| {
            let p = palette_of(ui);
            let across = ui.available_width();
            let inner = across - 28.0;
            let stored = &mut wanted.stored;

            options(
                ui,
                &mut stored.layout,
                &[
                    (Layout::Tracks, tr(Msg::MidiLayoutTracks)),
                    (Layout::Channels, tr(Msg::MidiLayoutChannels)),
                    (Layout::List, tr(Msg::MidiLayoutList)),
                ],
            );
            ui.add_enabled_ui(stored.layout == Layout::List, |ui| {
                select_clicked = text_button(ui, tr(Msg::MidiLayoutSelect)).clicked();
            });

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
                    let response = select(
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
                    keep_enter(ui, &response);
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
    // The dialog over this one is drawn after it, and what this frame's input
    // answered here was meant for that one.
    if let Some(nested) = &mut wanted.nested {
        let closed = match nested {
            Nested::Quantisation(inner) => match quantisation::show(ctx, inner) {
                None => false,
                Some(quantisation::Outcome::Apply(settings)) => {
                    *quantisation = Some(settings);
                    true
                }
                Some(quantisation::Outcome::Cancel) => true,
            },
            Nested::Mapping(inner) => match track_mapping::show(ctx, inner) {
                None => false,
                Some(track_mapping::Outcome::Apply(rows)) => {
                    wanted.mapping = rows;
                    true
                }
                Some(track_mapping::Outcome::Cancel) => true,
            },
        };
        if closed {
            wanted.nested = None;
            ctx.request_repaint();
        }
        return None;
    }
    if select_clicked {
        wanted.nested = Some(Nested::Mapping(track_mapping::Wanted::new(
            wanted.summary.as_ref(),
            &wanted.mapping,
        )));
        ctx.request_repaint();
    }
    if leading {
        wanted.nested = Some(Nested::Quantisation(quantisation::Wanted::new(
            quantisation.as_ref(),
        )));
        ctx.request_repaint();
    }
    if cancelled {
        Some(Outcome::Cancel)
    } else if submitted {
        Some(Outcome::Import(wanted.result()))
    } else {
        None
    }
}
