//! The Settings dialog, driven through the window: what is chosen applies as it
//! is chosen.

mod reference;
mod ui_font;

use std::sync::{Mutex, MutexGuard, PoisonError};

use eframe::egui::{self, Theme, accesskit::Role, vec2};
use egui_kittest::{
    Harness, SnapshotResults,
    kittest::{NodeT, Queryable},
};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    i18n::{Locale, Msg, tr},
    prefs::{FontChoice, InstrumentNames, Language, Prefs, Theme as ThemeChoice},
    style,
};
use reference::HarnessExt;

const WINDOW: egui::Vec2 = vec2(900.0, 640.0);

/// The language is one setting for the whole process, so these tests take
/// turns.
static LANGUAGE: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    LANGUAGE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The fonts, or `None` with a notice where the assets have not been fetched.
fn fonts() -> Option<Fonts> {
    match Fonts::load() {
        Ok(fonts) if ui_font::ui_font().is_some() => Some(fonts),
        _ => {
            eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
            None
        }
    }
}

/// A window in `language`, drawn in `theme`, with the dialog open.
fn window(theme: Theme, language: Language, _fonts: &Fonts) -> Harness<'static, App> {
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    let app_fonts = Fonts::load().expect("the fonts loaded above");
    language.apply(&egui::Context::default());
    let mut harness = Harness::builder()
        .with_size(WINDOW)
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let prefs = Prefs {
                theme: if theme == Theme::Dark {
                    ThemeChoice::Dark
                } else {
                    ThemeChoice::Light
                },
                language,
                ..Prefs::default()
            };
            App::new(app_fonts, prefs)
        });
    harness.run();
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Preferences);
    harness.run();
    harness
}

fn choose(harness: &mut Harness<'_, App>, name: &str) {
    harness
        .get_by_role_and_label(Role::RadioButton, name)
        .click();
    harness.run();
}

/// The mouse and the dialog's own hover state out of the picture, for a snapshot.
fn settle(harness: &mut Harness<'_, App>) {
    harness.event(egui::Event::PointerGone);
    harness.run();
}

#[test]
fn dark_theme_applies_without_restart() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = window(Theme::Light, Language::English, &fonts);
    assert!(harness.state().dialog_open());
    assert_eq!(harness.ctx.theme(), Theme::Light);
    assert!(!harness.ctx.global_style().visuals.dark_mode);

    choose(&mut harness, tr(Msg::AppPrefsThemeDark));
    assert_eq!(harness.ctx.theme(), Theme::Dark);
    assert!(harness.ctx.global_style().visuals.dark_mode);
    assert_eq!(harness.state().prefs.theme, ThemeChoice::Dark);
    // Still open: the choice did not need an answer.
    assert!(harness.state().dialog_open());

    choose(&mut harness, tr(Msg::AppPrefsThemeLight));
    assert_eq!(harness.ctx.theme(), Theme::Light);

    // OK keeps the choice and closes the dialog.
    choose(&mut harness, tr(Msg::AppPrefsThemeDark));
    harness.get_by_label(tr(Msg::InfoOk)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(harness.ctx.theme(), Theme::Dark);
    assert_eq!(harness.state().prefs.theme, ThemeChoice::Dark);
}

#[test]
fn language_change_applies_without_restart() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = window(Theme::Light, Language::English, &fonts);
    harness.get_by_label(tr(Msg::AppPrefsTitle));
    assert_eq!(Locale::current(), Locale::En);

    choose(&mut harness, "日本語");
    assert_eq!(Locale::current(), Locale::Ja);
    assert_eq!(harness.state().prefs.language, Language::Japanese);
    assert_eq!(tr(Msg::AppPrefsTitle), "設定");
    harness.get_by_label("設定");
    harness.get_by_label(tr(Msg::AppPrefsLanguage));
    assert!(harness.state().dialog_open());

    choose(&mut harness, "English");
    assert_eq!(Locale::current(), Locale::En);
    harness.get_by_label("Settings");

    // Cancel puts back what the dialog opened with, theme and language alike.
    choose(&mut harness, tr(Msg::AppPrefsThemeDark));
    choose(&mut harness, "日本語");
    harness.get_by_label(tr(Msg::InfoCancel)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(Locale::current(), Locale::En);
    assert_eq!(harness.state().prefs.language, Language::English);
    assert_eq!(harness.state().prefs.theme, ThemeChoice::Light);
    assert_eq!(harness.ctx.theme(), Theme::Light);
}

/// Which families are installed depends on the machine, so this takes the
/// first one the list offers.
#[test]
fn font_change_applies_and_cancel_restores() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = window(Theme::Light, Language::English, &fonts);
    assert_eq!(harness.state().prefs.font, FontChoice::System);

    harness
        .get_by_role_and_label(Role::ComboBox, tr(Msg::AppPrefsFont))
        .click();
    harness.run();
    let rows: Vec<_> = harness.get_all_by_role(Role::MenuItem).collect();
    assert_eq!(
        rows[0].accesskit_node().label().unwrap(),
        tr(Msg::AppPrefsFontSystem)
    );
    let Some(row) = rows.get(1) else {
        eprintln!("skipping: no installed fonts to choose from");
        return;
    };
    let family = row.accesskit_node().label().unwrap().to_owned();
    row.click();
    harness.run();
    assert_eq!(
        harness.state().prefs.font,
        FontChoice::Family(family.clone())
    );
    // Still open: the choice did not need an answer.
    assert!(harness.state().dialog_open());

    harness.get_by_label(tr(Msg::InfoCancel)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(harness.state().prefs.font, FontChoice::System);
}

/// What the choice of the language of names reads.
fn names_choice(harness: &Harness<'_, App>) -> String {
    harness
        .get_by_role_and_label(Role::ComboBox, tr(Msg::NamesLanguage))
        .value()
        .unwrap()
}

fn choose_names(harness: &mut Harness<'_, App>, choice: &str) {
    harness
        .get_by_role_and_label(Role::ComboBox, tr(Msg::NamesLanguage))
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::MenuItem, choice)
        .click();
    harness.run();
}

#[test]
fn the_language_of_instrument_names_is_kept_and_cancel_restores_it() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = window(Theme::Light, Language::English, &fonts);
    assert_eq!(harness.state().prefs.names, InstrumentNames::Interface);
    assert_eq!(names_choice(&harness), tr(Msg::NamesInterface));

    choose_names(&mut harness, "Italiano");
    assert_eq!(harness.state().prefs.names, InstrumentNames::Italian);
    harness.get_by_label(tr(Msg::InfoOk)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(harness.state().prefs.names, InstrumentNames::Italian);

    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Preferences);
    harness.run();
    assert_eq!(names_choice(&harness), "Italiano");
    choose_names(&mut harness, "日本語");
    harness.get_by_label(tr(Msg::InfoCancel)).click();
    harness.run();
    assert_eq!(harness.state().prefs.names, InstrumentNames::Italian);
    // The window's language is a choice of its own.
    assert_eq!(harness.state().prefs.language, Language::English);
}

#[test]
fn enter_on_the_choice_of_names_opens_it_and_answers_nothing() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = window(Theme::Light, Language::English, &fonts);
    harness
        .get_by_role_and_label(Role::ComboBox, tr(Msg::NamesLanguage))
        .focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.state().dialog_open());
    harness.get_by_role_and_label(Role::MenuItem, "Italiano");
}

/// The part of the score the window starts with is what later ones follow.
#[test]
fn the_score_the_app_starts_with_is_named_by_the_setting() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    Locale::En.set();
    let app = App::new(
        fonts,
        Prefs {
            names: InstrumentNames::Italian,
            ..Prefs::default()
        },
    );
    let score = app.editor.doc().session().score();
    assert_eq!(score.part_name(0), "Pianoforte");
}

#[test]
fn english_preferences() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "preferences_light"),
        (Theme::Dark, "preferences_dark"),
    ] {
        let mut harness = window(theme, Language::English, &fonts);
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

#[test]
fn japanese_preferences() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "japanese_preferences_light"),
        (Theme::Dark, "japanese_preferences_dark"),
    ] {
        let mut harness = window(theme, Language::Japanese, &fonts);
        harness.get_by_role_and_label(Role::Button, tr(Msg::InfoOk));
        harness.get_by_label("設定");
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

#[test]
fn the_sound_checkbox_is_kept() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = window(Theme::Light, Language::English, &fonts);
    // Notes sound unless it is turned off.
    assert!(harness.state().prefs.sound_notes);
    harness
        .get_by_role_and_label(Role::CheckBox, tr(Msg::AppPrefsSoundNotes))
        .click();
    harness.run();
    assert!(!harness.state().prefs.sound_notes);
    // Still open: the choice did not need an answer.
    assert!(harness.state().dialog_open());

    harness.get_by_label(tr(Msg::InfoOk)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert!(!harness.state().prefs.sound_notes);

    // Opened again, it shows the choice and turns back on.
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Preferences);
    harness.run();
    harness
        .get_by_role_and_label(Role::CheckBox, tr(Msg::AppPrefsSoundNotes))
        .click();
    harness.run();
    harness.get_by_label(tr(Msg::InfoOk)).click();
    harness.run();
    assert!(harness.state().prefs.sound_notes);
}

#[test]
fn cancel_puts_the_sound_checkbox_back() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = window(Theme::Light, Language::English, &fonts);
    harness
        .get_by_role_and_label(Role::CheckBox, tr(Msg::AppPrefsSoundNotes))
        .click();
    harness.run();
    assert!(!harness.state().prefs.sound_notes);

    harness.get_by_label(tr(Msg::InfoCancel)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert!(harness.state().prefs.sound_notes);
}
