//! The Import MIDI File Options dialog, driven through the window.
#![cfg(feature = "midi")]

mod support;

use eframe::egui::{self, Key, Modifiers, Theme, accesskit::Role, vec2};
use egui_kittest::{
    Harness, SnapshotResults,
    kittest::{NodeT, Queryable},
};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    i18n::{Locale, Msg, tr},
    midi::to_options,
    prefs::{KeyFrom, Layout, MidiImport, Prefs, TimeFrom},
    style,
};
use otofu_model::Command;
use support::{SONG, Scratch};

const WINDOW: egui::Vec2 = vec2(900.0, 760.0);

/// The fonts, or `None` with a notice where the assets have not been fetched.
fn fonts() -> Option<Fonts> {
    match Fonts::load() {
        Ok(fonts) if fonts.ui.len() == 3 => Some(fonts),
        _ => {
            eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
            None
        }
    }
}

/// A window whose document is a blank score and whose MIDI file `path` waits
/// in the options dialog.
fn harness(theme: Theme, fonts: &Fonts, path: &std::path::Path) -> Harness<'static, App> {
    let ui_fonts = fonts.ui.clone();
    let app_fonts = Fonts::load().expect("the fonts loaded above");
    let path = path.to_owned();
    Locale::En.set();
    let mut harness = Harness::builder()
        .with_size(WINDOW)
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .wgpu()
        .build_eframe(move |_| {
            let mut app = App::new(app_fonts, Prefs::default());
            app.import_midi_path(&path).unwrap();
            app
        });
    harness.run();
    harness
}

fn field<'a>(harness: &'a Harness<'_, App>, name: &'a str) -> egui_kittest::Node<'a> {
    harness.get_by_role_and_label(Role::TextInput, name)
}

/// Replaces what a text field holds.
fn type_into(harness: &mut Harness<'_, App>, name: &str, text: &str) {
    field(harness, name).click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    field(harness, name).type_text(text);
    harness.run();
}

fn click(harness: &mut Harness<'_, App>, role: Role, name: &str) {
    harness.get_by_role_and_label(role, name).click();
    harness.run();
}

fn score_json(harness: &Harness<'_, App>) -> String {
    serde_json::to_string(harness.state().editor.doc().session().score()).unwrap()
}

#[test]
fn import_options_ok_imports_with_what_was_chosen() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("ok");
    let path = dir.song("song.mid");
    let mut harness = harness(Theme::Light, &fonts, &path);
    assert!(harness.state().dialog_open());

    // Until a radio is chosen, the key, the time and the channels are off.
    for name in [Msg::NewBeats, Msg::NewUnit, Msg::MidiPercussionChannels] {
        assert!(field(&harness, tr(name)).accesskit_node().is_disabled());
    }
    assert!(
        harness
            .get_by_role_and_label(Role::ComboBox, tr(Msg::MidiKeySet))
            .accesskit_node()
            .is_disabled()
    );
    // The two dialogs these open are not built yet.
    for name in [Msg::MidiQuantButton, Msg::MidiLayoutSelect] {
        assert!(
            harness
                .get_by_role_and_label(Role::Button, tr(name))
                .accesskit_node()
                .is_disabled()
        );
    }

    click(&mut harness, Role::RadioButton, tr(Msg::MidiLayoutChannels));
    click(&mut harness, Role::RadioButton, tr(Msg::MidiKeySet));
    click(&mut harness, Role::ComboBox, tr(Msg::MidiKeySet));
    // The list scrolls, and this is one of the rows in view when it opens.
    harness.get_by_label(tr(Msg::KeyFlats3)).click();
    harness.run();
    click(&mut harness, Role::RadioButton, tr(Msg::MidiTimeSet));
    type_into(&mut harness, tr(Msg::NewBeats), "99");
    type_into(&mut harness, tr(Msg::NewUnit), "8");
    click(&mut harness, Role::CheckBox, tr(Msg::MidiPercussion));
    type_into(&mut harness, tr(Msg::MidiPercussionChannels), "10, 11");
    click(&mut harness, Role::CheckBox, tr(Msg::MidiSkipDialog));
    harness.get_by_label(tr(Msg::InfoOk)).click();
    harness.run();

    assert!(!harness.state().dialog_open() && !harness.state().asking());
    let chosen = MidiImport {
        layout: Layout::Channels,
        key: KeyFrom::Set,
        fifths: -3,
        time: TimeFrom::Set,
        // The typed 99 is held to the most a bar can have.
        beats: 32,
        unit: 8,
        percussion: true,
        percussion_channels: "10, 11".to_owned(),
        skip_dialog: true,
    };
    assert_eq!(harness.state().prefs.midi_import, chosen);
    let score = otofu_midi::import(&SONG, &to_options(&chosen, &[], None)).unwrap();
    assert!(
        score_json(&harness) == serde_json::to_string(&score).unwrap(),
        "the document is not the file imported with the dialog's choices"
    );
    assert_eq!(harness.state().editor.doc().name(), "song.mid");
    assert!(!harness.state().editor.doc().unsaved());
}

#[test]
fn import_options_cancel_keeps_the_document_and_the_choices() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("cancel");
    let path = dir.song("song.mid");
    let mut harness = harness(Theme::Light, &fonts, &path);
    let before = score_json(&harness);

    click(&mut harness, Role::RadioButton, tr(Msg::MidiLayoutChannels));
    click(&mut harness, Role::CheckBox, tr(Msg::MidiSkipDialog));
    harness.get_by_label(tr(Msg::InfoCancel)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(score_json(&harness), before);
    assert_eq!(harness.state().prefs.midi_import, MidiImport::default());

    // Escape cancels as well, and the dialog opens on the stored choices
    // again rather than on what was left in it.
    harness.state_mut().import_midi_path(&path).unwrap();
    harness.run();
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(score_json(&harness), before);
    assert_eq!(harness.state().editor.doc().name(), "untitled.otofu");
}

#[test]
fn import_midi_asks_about_unsaved_changes_first() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("unsaved");
    let path = dir.song("song.mid");
    let mut harness = harness(Theme::Light, &fonts, &path);
    harness.get_by_label(tr(Msg::InfoCancel)).click();
    harness.run();

    let doc = harness.state_mut().editor.doc_mut();
    let info = doc.session().score().info.clone();
    doc.session_mut()
        .apply(vec![Command::SetInfo { info }])
        .unwrap();
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::ImportMidi);
    harness.run();
    assert!(harness.state().asking() && !harness.state().dialog_open());
}

#[test]
fn import_options_dialog_looks_right() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("look");
    let path = dir.song("song.mid");
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "midi_import_light"),
        (Theme::Dark, "midi_import_dark"),
    ] {
        let mut harness = harness(theme, &fonts, &path);
        harness.event(egui::Event::PointerGone);
        harness.run();
        harness.snapshot(name);
        results.extend(harness.take_snapshot_results());
    }
}
