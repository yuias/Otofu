//! What the user chose: the language and the theme, and that they are
//! remembered.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use eframe::{Storage, egui};
use otofu_app::{
    actions::Action,
    assets::Fonts,
    doc::Doc,
    editor::Editor,
    i18n::{Locale, Msg, tr},
    menu::{Entry, Kind, Menu, MenuModel},
    prefs::{Language, Paper, Prefs, Theme},
};
use otofu_session::NewDocument;

/// The language is one setting for the whole process, so these tests take
/// turns.
static LANGUAGE: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    LANGUAGE.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Memory(HashMap<String, String>);

impl Storage for Memory {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }

    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_owned(), value);
    }

    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }

    fn flush(&mut self) {}
}

#[test]
fn a_stored_language_wins_over_the_system() {
    let resolved = |language: Language, system| Locale::resolve(language.stored(), system);
    assert_eq!(resolved(Language::Japanese, Some("en-US")), Locale::Ja);
    assert_eq!(resolved(Language::English, Some("ja-JP")), Locale::En);
    // Left to the system, its language is used where the app has it.
    assert_eq!(resolved(Language::System, Some("ja_JP.UTF-8")), Locale::Ja);
    assert_eq!(resolved(Language::System, Some("fr-FR")), Locale::En);
    assert_eq!(resolved(Language::System, None), Locale::En);
    assert_eq!(Prefs::default().language, Language::System);
}

/// Every title and label of the menus, in the language now current.
fn labels(model: &MenuModel) -> Vec<&'static str> {
    fn collect(menu: &Menu, labels: &mut Vec<&'static str>) {
        if let Kind::Plain(title) = menu.kind {
            labels.push(tr(title));
        }
        for entry in &menu.entries {
            match entry {
                Entry::Item(item) => labels.push(tr(item.text)),
                Entry::Standard(_, text) => labels.push(tr(*text)),
                Entry::Submenu(inner) => collect(inner, labels),
                Entry::Separator => {}
            }
        }
    }
    let mut labels = Vec::new();
    for menu in &model.menus {
        collect(menu, &mut labels);
    }
    labels
}

#[test]
fn switching_language_relabels_the_menu_model() {
    let _turn = turn();
    let Ok(fonts) = Fonts::load() else {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
        return;
    };
    let editor = Editor::new(Doc::new_blank(&NewDocument::default(), &fonts));
    let ctx = egui::Context::default();

    for mac in [true, false] {
        // One model, built once: what it shows depends on the language at the
        // time it is read.
        let model = MenuModel::new(&editor, Paper::Neutral, otofu_formats::all(), mac);

        Language::English.apply(&ctx);
        let english = labels(&model);
        Language::Japanese.apply(&ctx);
        let japanese = labels(&model);

        assert_eq!(english.len(), japanese.len());
        assert!(
            english
                .iter()
                .chain(&japanese)
                .all(|label| !label.is_empty())
        );
        // Names such as MusicXML and PDF are the same in both languages.
        let changed = english.iter().zip(&japanese).filter(|(en, ja)| en != ja);
        assert!(changed.count() > english.len() - 4);
        assert!(english.contains(&"File") && japanese.contains(&"ファイル"));

        Language::English.apply(&ctx);
        assert_eq!(labels(&model), english);
    }
}

#[test]
fn prefs_survive_a_restart() {
    let mut storage = Memory::default();
    assert_eq!(Prefs::load(Some(&storage)), Prefs::default());

    let chosen = Prefs {
        theme: Theme::Dark,
        language: Language::Japanese,
        paper: Paper::Warm,
        ..Prefs::default()
    };
    chosen.save(&mut storage);

    let restarted = Prefs::load(Some(&storage));
    assert_eq!(restarted, chosen);
    assert_eq!(restarted.theme, Theme::Dark);
    assert_eq!(restarted.language, Language::Japanese);

    // Storage written before the theme and language existed keeps what it held.
    storage.set_string("otofu.prefs", "(paper: Warm)".to_owned());
    let older = Prefs::load(Some(&storage));
    assert_eq!(older.paper, Paper::Warm);
    assert_eq!(
        (older.theme, older.language),
        (Theme::System, Language::System)
    );
}

#[test]
fn preferences_sit_where_each_platform_has_them() {
    let Ok(fonts) = Fonts::load() else {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
        return;
    };
    let editor = Editor::new(Doc::new_blank(&NewDocument::default(), &fonts));
    let holds = |menu: &Menu| {
        menu.entries
            .iter()
            .any(|entry| matches!(entry, Entry::Item(item) if item.action == Action::Preferences))
    };

    let mac = MenuModel::new(&editor, Paper::Neutral, &[], true);
    assert!(matches!(mac.menus[0].kind, Kind::App) && holds(&mac.menus[0]));
    assert_eq!(
        mac.items()
            .iter()
            .filter(|i| i.action == Action::Preferences)
            .count(),
        1
    );

    let windows = MenuModel::new(&editor, Paper::Neutral, &[], false);
    let edit = windows
        .menus
        .iter()
        .find(|menu| matches!(menu.kind, Kind::Plain(Msg::MenuEdit)))
        .unwrap();
    assert!(holds(edit));
    assert_eq!(
        windows
            .items()
            .iter()
            .filter(|i| i.action == Action::Preferences)
            .count(),
        1
    );
}
