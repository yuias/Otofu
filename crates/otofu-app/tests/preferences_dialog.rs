//! The Settings dialog, driven through the window: what is chosen applies as it
//! is chosen.

mod reference;
mod ui_font;

use std::{
    fs,
    sync::{Mutex, MutexGuard, PoisonError},
};

use eframe::egui::{self, Theme, accesskit::Role, vec2};
use egui_kittest::{
    Harness, SnapshotResults,
    kittest::{NodeT, Queryable},
};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    doc::Doc,
    i18n::{Locale, Msg, tr, trf},
    prefs::{FontChoice, InstrumentNames, Language, Prefs, QuarterSigns, Theme as ThemeChoice},
    style,
};
use otofu_model::{Accidental, Command};
use otofu_session::{NewDocument, View};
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

fn perform(harness: &mut Harness<'_, App>, action: Action) {
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, action);
    harness.run();
}

fn click(harness: &mut Harness<'_, App>, role: Role, name: &str) {
    harness.get_by_role_and_label(role, name).click();
    harness.run();
}

fn part_names(harness: &Harness<'_, App>) -> Vec<String> {
    let score = harness.state().editor.doc().session().score();
    (0..score.parts.len())
        .map(|at| score.part_name(at))
        .collect()
}

/// Whether nothing has made the document one to keep.
fn untouched(harness: &Harness<'_, App>) -> bool {
    let doc = harness.state().editor.doc();
    !doc.unsaved() && !doc.session().can_undo() && !doc.session().can_redo()
}

#[test]
fn the_untouched_first_score_is_made_again_in_the_language_chosen() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = window(Theme::Light, Language::English, &fonts);
    click(&mut harness, Role::Button, tr(Msg::InfoCancel));

    // A view someone has set up, which is no edit.
    perform(&mut harness, Action::ZoomIn);
    perform(&mut harness, Action::Enter);
    let editor = &mut harness.state_mut().editor;
    let part = editor.doc().session().part_views()[0].id;
    editor.doc_mut().show_view(View::Part(part));
    perform(&mut harness, Action::Instruments);
    let field = trf(Msg::PartsName, &[("part", "Piano")]);
    click(&mut harness, Role::TextInput, &field);
    let percent = harness.state().editor.percent();

    perform(&mut harness, Action::Preferences);
    choose_names(&mut harness, "Italiano");
    assert_eq!(part_names(&harness), ["Pianoforte"]);
    assert!(untouched(&harness));

    // Cancel puts the setting back, and the score with it.
    click(&mut harness, Role::Button, tr(Msg::InfoCancel));
    assert_eq!(part_names(&harness), ["Piano"]);
    assert!(untouched(&harness));

    perform(&mut harness, Action::Preferences);
    choose_names(&mut harness, "Italiano");
    click(&mut harness, Role::Button, tr(Msg::InfoOk));
    assert_eq!(part_names(&harness), ["Pianoforte"]);
    assert!(untouched(&harness));
    let editor = &harness.state().editor;
    assert_eq!(editor.percent(), percent);
    assert!(editor.entering());
    assert_eq!(editor.doc().session().view(), View::Part(part));
    assert!(harness.state().instruments_open());
    let field = trf(Msg::PartsName, &[("part", "Pianoforte")]);
    let shown = harness.get_by_role_and_label(Role::TextInput, &field);
    assert_eq!(shown.value().unwrap(), "Pianoforte");

    // What is added now follows a score named in Italian.
    click(&mut harness, Role::Button, tr(Msg::PartsAdd));
    harness.event(egui::Event::Text("flute".to_owned()));
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(part_names(&harness), ["Flauto", "Pianoforte"]);
}

/// "Same as the interface" is followed when the interface's own changes.
#[test]
fn the_untouched_first_score_follows_the_interface_language() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = window(Theme::Light, Language::English, &fonts);
    assert_eq!(part_names(&harness), ["Piano"]);

    choose(&mut harness, "日本語");
    assert_eq!(part_names(&harness), ["ピアノ"]);
    assert!(untouched(&harness));

    choose(&mut harness, "English");
    assert_eq!(part_names(&harness), ["Piano"]);
    assert!(untouched(&harness));
}

/// Sets the language of names to Italian, as someone does in Preferences.
fn choose_italian(harness: &mut Harness<'_, App>) {
    perform(harness, Action::Preferences);
    choose_names(harness, "Italiano");
    click(harness, Role::Button, tr(Msg::InfoOk));
    assert_eq!(harness.state().prefs.names, InstrumentNames::Italian);
}

fn edit(harness: &mut Harness<'_, App>) {
    let doc = harness.state_mut().editor.doc_mut();
    let info = doc.session().score().info.clone();
    doc.apply(vec![Command::SetInfo { info }]).unwrap();
}

#[test]
fn a_score_that_was_worked_on_keeps_its_names() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let started = || {
        let mut harness = window(Theme::Light, Language::English, &fonts);
        click(&mut harness, Role::Button, tr(Msg::InfoCancel));
        harness
    };

    let mut edited = started();
    edit(&mut edited);
    choose_italian(&mut edited);
    assert_eq!(part_names(&edited), ["Piano"]);
    assert!(edited.state().editor.doc().session().can_undo());

    let mut undone = started();
    edit(&mut undone);
    perform(&mut undone, Action::Undo);
    assert!(undone.state().editor.doc().session().can_redo());
    choose_italian(&mut undone);
    assert_eq!(part_names(&undone), ["Piano"]);
    assert!(undone.state().editor.doc().session().can_redo());

    let mut made = started();
    perform(&mut made, Action::New);
    click(&mut made, Role::Button, tr(Msg::NewCreate));
    assert!(!made.state().dialog_open());
    assert!(untouched(&made));
    choose_italian(&mut made);
    assert_eq!(part_names(&made), ["Piano"]);

    // An imported file has no file to save to and nothing to undo, as the
    // score the app starts with.
    let path = std::env::temp_dir().join(format!(
        "otofu-app-preferences-{}.musicxml",
        std::process::id()
    ));
    Doc::new_blank(&NewDocument::default(), &fonts)
        .write_export(&path)
        .unwrap();
    let mut opened = started();
    opened.state_mut().open_path(&path).unwrap();
    fs::remove_file(&path).unwrap();
    opened.run();
    assert!(untouched(&opened));
    choose_italian(&mut opened);
    assert_eq!(part_names(&opened), ["Piano"]);
}

#[test]
fn enter_on_the_choice_of_font_opens_it_and_answers_nothing() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = window(Theme::Light, Language::English, &fonts);
    harness
        .get_by_role_and_label(Role::ComboBox, tr(Msg::AppPrefsFont))
        .focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.state().dialog_open());
    harness.get_by_role_and_label(Role::MenuItem, tr(Msg::AppPrefsFontSystem));
}

/// The sign the document held gives a quarter sharp. Where its score prints
/// none, this is what its session was told to prefer.
fn quarter_sharp(app: &App) -> Option<Accidental> {
    app.editor.doc().session().quarter_sign(1)
}

#[test]
fn quarter_form_chosen_in_the_dialog_reaches_the_score_without_an_edit() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = window(Theme::Light, Language::English, &fonts);
    let revision = harness.state().editor.doc().session().revision();
    assert_eq!(
        harness.state().prefs.quarter_signs,
        QuarterSigns::SteinZimmermann
    );
    assert_eq!(
        quarter_sharp(harness.state()),
        Some(Accidental::QuarterSharp)
    );

    choose(&mut harness, tr(Msg::PrefsQuarterFormArrows));
    assert_eq!(harness.state().prefs.quarter_signs, QuarterSigns::Arrows);
    assert_eq!(quarter_sharp(harness.state()), Some(Accidental::NaturalUp));
    assert!(untouched(&harness));
    assert_eq!(harness.state().editor.doc().session().revision(), revision);

    // Cancel puts the choice back, in the score held too.
    click(&mut harness, Role::Button, tr(Msg::InfoCancel));
    assert_eq!(
        harness.state().prefs.quarter_signs,
        QuarterSigns::SteinZimmermann
    );
    assert_eq!(
        quarter_sharp(harness.state()),
        Some(Accidental::QuarterSharp)
    );

    perform(&mut harness, Action::Preferences);
    choose(&mut harness, tr(Msg::PrefsQuarterFormArrows));
    click(&mut harness, Role::Button, tr(Msg::InfoOk));
    assert_eq!(quarter_sharp(harness.state()), Some(Accidental::NaturalUp));
    assert!(untouched(&harness));
    assert_eq!(harness.state().editor.doc().session().revision(), revision);
}

#[test]
fn quarter_form_preferred_reaches_every_document_opened_or_made() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    Locale::En.set();
    let arrows = Some(Accidental::NaturalUp);
    let prefs = || Prefs {
        quarter_signs: QuarterSigns::Arrows,
        language: Language::English,
        ..Prefs::default()
    };
    // The score a window starts with, before any frame.
    let mut app = App::new(Fonts::load().expect("loaded above"), prefs());
    assert_eq!(quarter_sharp(&app), arrows);

    // One opened from a file, before any frame as well.
    let path = std::env::temp_dir().join(format!(
        "otofu-app-preferences-quarter-{}.musicxml",
        std::process::id()
    ));
    Doc::new_blank(&NewDocument::default(), &fonts)
        .write_export(&path)
        .unwrap();
    app.open_path(&path).unwrap();
    fs::remove_file(&path).unwrap();
    assert_eq!(quarter_sharp(&app), arrows);

    // One made with File > New.
    let mut harness = window(Theme::Light, Language::English, &fonts);
    choose(&mut harness, tr(Msg::PrefsQuarterFormArrows));
    click(&mut harness, Role::Button, tr(Msg::InfoOk));
    perform(&mut harness, Action::New);
    click(&mut harness, Role::Button, tr(Msg::NewCreate));
    assert!(!harness.state().dialog_open());
    assert_eq!(quarter_sharp(harness.state()), arrows);

    // The first score made again for the language of its names.
    let mut harness = window(Theme::Light, Language::English, &fonts);
    choose(&mut harness, tr(Msg::PrefsQuarterFormArrows));
    choose_names(&mut harness, "Italiano");
    assert_eq!(part_names(&harness), ["Pianoforte"]);
    assert_eq!(quarter_sharp(harness.state()), arrows);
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

#[test]
fn a_low_window_keeps_the_buttons_in_reach() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    for button in [Msg::InfoCancel, Msg::InfoOk] {
        let mut harness = window(Theme::Light, Language::English, &fonts);
        harness.set_size(vec2(900.0, 400.0));
        harness.run();
        let heading = harness.get_by_label(tr(Msg::AppPrefsTitle)).rect();
        assert!(heading.top() >= 0.0, "{heading:?}");
        let found = harness.get_by_role_and_label(Role::Button, tr(button));
        let bounds = found.rect();
        assert!(bounds.bottom() <= 400.0, "{button:?}: {bounds:?}");
        found.click();
        harness.run();
        assert!(!harness.state().dialog_open());
    }
}
