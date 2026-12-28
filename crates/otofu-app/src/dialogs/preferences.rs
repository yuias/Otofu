//! The Settings dialog: the theme, the language, that of the instruments'
//! names, the font and whether notes sound.

use eframe::egui::{Context, Response, Ui, vec2};

use crate::{
    i18n::{Msg, tr},
    prefs::{FontChoice, InstrumentNames, Language, Prefs, Theme},
    style::{
        self, MenuItem, Sheet, SheetText, checkbox, keep_enter, menu_item, radio, select, well,
    },
    ui_font::UiFont,
};

/// What the choices were when the dialog opened, to go back to on Cancel.
pub struct Wanted {
    theme: Theme,
    language: Language,
    names: InstrumentNames,
    font: FontChoice,
    sound_notes: bool,
}

impl Wanted {
    pub fn new(prefs: &Prefs) -> Self {
        Self {
            theme: prefs.theme,
            language: prefs.language,
            names: prefs.names,
            font: prefs.font.clone(),
            sound_notes: prefs.sound_notes,
        }
    }
}

/// The choice of the language of the instruments' names, here and in File > New.
pub(crate) fn names_select(
    ui: &mut Ui,
    id: &str,
    names: &mut InstrumentNames,
    width: f32,
) -> Response {
    let response = select(ui, id, tr(Msg::NamesLanguage), names.label(), width, |ui| {
        for choice in InstrumentNames::ALL {
            let row = MenuItem {
                label: choice.label(),
                checked: *names == choice,
                ..MenuItem::default()
            };
            if menu_item(ui, &row).clicked() {
                *names = choice;
                ui.close();
            }
        }
    });
    keep_enter(ui, &response);
    response
}

/// Shows the dialog over the window until it is answered, and says whether it
/// was. A choice takes effect as it is made, so that the dialog shows what it
/// will leave; Cancel puts back what the dialog opened with.
pub fn show(ctx: &Context, wanted: &Wanted, prefs: &mut Prefs) -> bool {
    let text = SheetText {
        heading: tr(Msg::AppPrefsTitle),
        description: None,
        cancel: tr(Msg::InfoCancel),
        submit: tr(Msg::InfoOk),
    };
    let applied = (prefs.theme, prefs.language, prefs.font.clone());
    let Sheet {
        cancelled,
        submitted,
        ..
    } = style::sheet(ctx, "otofu-preferences", &text, &mut false, |ui| {
        let across = ui.available_width();
        ui.spacing_mut().item_spacing.y = 8.0;
        well(ui, across, tr(Msg::AppPrefsTheme), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(12.0, 6.0);
                for (choice, name) in [
                    (Theme::System, Msg::AppPrefsThemeSystem),
                    (Theme::Light, Msg::AppPrefsThemeLight),
                    (Theme::Dark, Msg::AppPrefsThemeDark),
                ] {
                    if radio(ui, prefs.theme == choice, tr(name)).clicked() {
                        prefs.theme = choice;
                    }
                }
            });
        });
        well(ui, across, tr(Msg::AppPrefsLanguage), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(12.0, 6.0);
                // A language is named in itself, so that it can be found
                // when the one now shown is not understood.
                for (choice, name) in [
                    (Language::System, tr(Msg::AppPrefsLanguageSystem)),
                    (Language::English, "English"),
                    (Language::Japanese, "日本語"),
                ] {
                    if radio(ui, prefs.language == choice, name).clicked() {
                        prefs.language = choice;
                    }
                }
            });
        });
        well(ui, across, tr(Msg::NamesLanguage), |ui| {
            names_select(ui, "preferences-names", &mut prefs.names, across - 28.0);
        });
        well(ui, across, tr(Msg::AppPrefsFont), |ui| {
            let current = prefs
                .font
                .family()
                .unwrap_or(tr(Msg::AppPrefsFontSystem))
                .to_owned();
            let response = select(
                ui,
                "preferences-font",
                tr(Msg::AppPrefsFont),
                &current,
                across - 28.0,
                |ui| {
                    let system = MenuItem {
                        label: tr(Msg::AppPrefsFontSystem),
                        checked: prefs.font == FontChoice::System,
                        ..MenuItem::default()
                    };
                    if menu_item(ui, &system).clicked() {
                        prefs.font = FontChoice::System;
                        ui.close();
                    }
                    for name in UiFont::installed_families() {
                        let row = MenuItem {
                            label: name,
                            checked: prefs.font.family() == Some(name),
                            ..MenuItem::default()
                        };
                        if menu_item(ui, &row).clicked() {
                            prefs.font = FontChoice::Family(name.clone());
                            ui.close();
                        }
                    }
                },
            );
            keep_enter(ui, &response);
        });
        // The gap after the last well is the dialog's own.
        ui.spacing_mut().item_spacing.y = 16.0;
        well(ui, across, tr(Msg::AppPrefsPlayback), |ui| {
            checkbox(ui, &mut prefs.sound_notes, tr(Msg::AppPrefsSoundNotes));
        });
    });
    if cancelled {
        prefs.theme = wanted.theme;
        prefs.language = wanted.language;
        prefs.names = wanted.names;
        prefs.font = wanted.font.clone();
        prefs.sound_notes = wanted.sound_notes;
    }
    if prefs.theme != applied.0 {
        prefs.theme.apply(ctx);
    }
    if prefs.language != applied.1 {
        prefs.language.apply(ctx);
    }
    if prefs.font != applied.2 {
        prefs.font.apply(ctx);
    }
    cancelled || submitted
}
