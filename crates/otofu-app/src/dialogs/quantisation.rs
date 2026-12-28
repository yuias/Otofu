//! The Quantization Settings dialog: how a performance is written down.

use eframe::egui::{Context, Ui};
use otofu_model::{Beats, NoteValue};
use otofu_quantise::{GraceNotes, Rhythm, Settings};

use crate::{
    i18n::{Msg, tr},
    status::value_name,
    style::{
        self, MenuItem, Sheet, SheetText, checkbox, keep_enter, menu_item, options, select, well,
    },
};

/// The values the smallest note and the sensitivity can be set to.
const SMALLEST: [NoteValue; 4] = [
    NoteValue::Quarter,
    NoteValue::Eighth,
    NoteValue::Sixteenth,
    NoteValue::ThirtySecond,
];

/// What Remove Notes Smaller Than offers, in whole notes: the lengths the first
/// stage of quantisation can already snap notes onto. Off is zero, which
/// drops nothing, since the engine only compares with `>=`.
const REMOVE: [(Option<NoteValue>, i64, i64); 4] = [
    (Some(NoteValue::HundredTwentyEighth), 1, 128),
    (Some(NoteValue::SixtyFourth), 1, 64),
    (Some(NoteValue::ThirtySecond), 1, 32),
    (None, 0, 1),
];

/// What the dialog holds while it is open: the settings it opened on, and
/// which of [`REMOVE`] they stand at.
pub struct Wanted {
    settings: Settings,
    remove: usize,
}

/// How the dialog was answered.
#[derive(Debug)]
pub enum Outcome {
    Apply(Settings),
    Cancel,
}

impl Wanted {
    /// Opens on `stored`, or on the engine's defaults where nothing was kept.
    /// A length no row of [`REMOVE`] has, as a settings file written by hand
    /// could hold, shows as Off and is kept as Off when answered.
    pub fn new(stored: Option<&Settings>) -> Self {
        let settings = stored.cloned().unwrap_or_default();
        let remove = REMOVE
            .iter()
            .position(|&(_, n, d)| Beats::new(n, d) == settings.remove_notes_smaller_than)
            .unwrap_or(REMOVE.len() - 1);
        Self { settings, remove }
    }

    /// The settings these choices make.
    pub fn result(&self) -> Settings {
        let (_, n, d) = REMOVE[self.remove];
        Settings {
            remove_notes_smaller_than: Beats::new(n, d),
            ..self.settings.clone()
        }
    }
}

/// A select over [`SMALLEST`].
fn value_select(ui: &mut Ui, id: &'static str, name: Msg, current: &mut NoteValue, width: f32) {
    let response = select(ui, id, tr(name), &value_name(*current), width, |ui| {
        for value in SMALLEST {
            let row = MenuItem {
                label: &value_name(value),
                checked: *current == value,
                ..MenuItem::default()
            };
            if menu_item(ui, &row).clicked() {
                *current = value;
                ui.close();
            }
        }
    });
    keep_enter(ui, &response);
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::QuantTitle),
        description: None,
        cancel: tr(Msg::InfoCancel),
        submit: tr(Msg::InfoOk),
    };
    let Sheet {
        cancelled,
        submitted,
        ..
    } = style::sheet(ctx, "otofu-quantisation", &text, &mut false, |ui| {
        let across = ui.available_width();
        let column = (across - 8.0) / 2.0;
        let inner = column - 28.0;
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            well(ui, column, tr(Msg::QuantSmallest), |ui| {
                let current = &mut wanted.settings.smallest_note_value;
                value_select(ui, "quant-smallest", Msg::QuantSmallest, current, inner);
            });
            well(ui, column, tr(Msg::QuantRemove), |ui| {
                let name = REMOVE[wanted.remove]
                    .0
                    .map_or_else(|| tr(Msg::QuantRemoveOff).to_owned(), value_name);
                let response = select(
                    ui,
                    "quant-remove",
                    tr(Msg::QuantRemove),
                    &name,
                    inner,
                    |ui| {
                        for (index, (value, ..)) in REMOVE.iter().enumerate() {
                            let label = value
                                .map_or_else(|| tr(Msg::QuantRemoveOff).to_owned(), value_name);
                            let row = MenuItem {
                                label: &label,
                                checked: wanted.remove == index,
                                ..MenuItem::default()
                            };
                            if menu_item(ui, &row).clicked() {
                                wanted.remove = index;
                                ui.close();
                            }
                        }
                    },
                );
                keep_enter(ui, &response);
            });
        });
        well(ui, column, tr(Msg::QuantSensitivity), |ui| {
            let current = &mut wanted.settings.sensitivity_level;
            value_select(
                ui,
                "quant-sensitivity",
                Msg::QuantSensitivity,
                current,
                inner,
            );
        });

        options(
            ui,
            &mut wanted.settings.rhythm,
            &[
                (Rhythm::NoTuplets, tr(Msg::QuantNoTuplets)),
                (Rhythm::MixRhythms, tr(Msg::QuantMixRhythms)),
                (Rhythm::SpaceNotesEvenlyInBeat, tr(Msg::QuantSpaceEvenly)),
            ],
        );
        options(
            ui,
            &mut wanted.settings.grace_notes,
            &[
                (GraceNotes::Allow, tr(Msg::QuantGraceAllow)),
                (GraceNotes::Remove, tr(Msg::QuantGraceRemove)),
                (GraceNotes::ConvertToRealNotes, tr(Msg::QuantGraceConvert)),
            ],
        );
        // The gap after the last well is the dialog's own.
        ui.spacing_mut().item_spacing.y = 16.0;
        well(ui, across, "", |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let settings = &mut wanted.settings;
            checkbox(
                ui,
                &mut settings.minimize_number_of_rests,
                tr(Msg::QuantMinimizeRests),
            );
            checkbox(ui, &mut settings.include_voice_two, tr(Msg::QuantVoiceTwo));
            checkbox(ui, &mut settings.soften_syncopations, tr(Msg::QuantSoften));
            checkbox(
                ui,
                &mut settings.allow_dotted_rests_in_simple_meters,
                tr(Msg::QuantDottedSimple),
            );
            checkbox(
                ui,
                &mut settings.allow_dotted_rests_in_compound_meters,
                tr(Msg::QuantDottedCompound),
            );
        });
    });
    if cancelled {
        Some(Outcome::Cancel)
    } else if submitted {
        Some(Outcome::Apply(wanted.result()))
    } else {
        None
    }
}
