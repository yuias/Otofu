//! The Import MIDI File Options dialog, driven through the window.
#![cfg(feature = "midi")]

mod reference;
mod support;
mod ui_font;

use eframe::egui::{
    self, Key, Modifiers, Theme,
    accesskit::{Role, Toggled},
    vec2,
};
use egui_kittest::{
    Harness, SnapshotResults,
    kittest::{NodeT, Queryable},
};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    i18n::{Locale, Msg, tr},
    midi::{Row, SplitKind, to_options},
    prefs::{KeyFrom, Layout, MidiImport, Prefs, TimeFrom},
    style,
};
use otofu_midi::{KeyRange, Split, StaffMapping};
use otofu_model::{Beats, Command, NoteValue};
use otofu_quantise::{GraceNotes, Rhythm, Settings};
use reference::HarnessExt;
use support::{SONG, Scratch};

/// A format 1 file of two tracks: "Lead" with a middle C on channel 1, and a
/// drum on channel 10 with no name.
const TWO_TRACKS: [u8; 64] = [
    b'M', b'T', b'h', b'd', 0, 0, 0, 6, 0, 1, 0, 2, 0x01, 0xE0, //
    b'M', b'T', b'r', b'k', 0, 0, 0, 21, //
    0x00, 0xFF, 0x03, 0x04, b'L', b'e', b'a', b'd', //
    0x00, 0x90, 0x3C, 0x40, //
    0x83, 0x60, 0x80, 0x3C, 0x00, //
    0x00, 0xFF, 0x2F, 0x00, //
    b'M', b'T', b'r', b'k', 0, 0, 0, 13, //
    0x00, 0x99, 0x24, 0x40, //
    0x83, 0x60, 0x89, 0x24, 0x00, //
    0x00, 0xFF, 0x2F, 0x00,
];

const WINDOW: egui::Vec2 = vec2(900.0, 760.0);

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

/// A window whose document is a blank score and whose MIDI file `path` waits
/// in the options dialog.
fn harness(theme: Theme, _fonts: &Fonts, path: &std::path::Path) -> Harness<'static, App> {
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    let app_fonts = Fonts::load().expect("the fonts loaded above");
    let path = path.to_owned();
    Locale::En.set();
    let mut harness = Harness::builder()
        .with_size(WINDOW)
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let mut app = App::new(app_fonts, Prefs::default());
            app.import_midi_path(&path).unwrap();
            app
        });
    harness.run();
    harness
}

/// A window over a blank score, with no file waiting.
fn plain(theme: Theme, _fonts: &Fonts) -> Harness<'static, App> {
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    let app_fonts = Fonts::load().expect("the fonts loaded above");
    Locale::En.set();
    let mut harness = Harness::builder()
        .with_size(WINDOW)
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| App::new(app_fonts, Prefs::default()));
    harness.run();
    harness
}

/// Whether the radio or checkbox called `name` is on.
fn is_on(harness: &Harness<'_, App>, role: Role, name: &str) -> bool {
    harness
        .get_by_role_and_label(role, name)
        .accesskit_node()
        .toggled()
        == Some(Toggled::True)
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
    // Quant Settings is always open to the user, and the mapping list only
    // once the layout asks for one.
    assert!(
        !harness
            .get_by_role_and_label(Role::Button, tr(Msg::MidiQuantButton))
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        harness
            .get_by_role_and_label(Role::Button, tr(Msg::MidiLayoutSelect))
            .accesskit_node()
            .is_disabled()
    );
    click(&mut harness, Role::RadioButton, tr(Msg::MidiLayoutList));
    assert!(
        !harness
            .get_by_role_and_label(Role::Button, tr(Msg::MidiLayoutSelect))
            .accesskit_node()
            .is_disabled()
    );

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
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

#[test]
fn quantisation_opens_on_defaults_then_on_what_was_kept() {
    let Some(fonts) = fonts() else { return };
    let mut harness = plain(Theme::Light, &fonts);
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Quantisation);
    harness.run();
    assert!(harness.state().dialog_open());

    // Nothing was kept, so it opens on the engine's own defaults, and OK
    // without a change keeps exactly those.
    let defaults = Settings::default();
    assert!(is_on(&harness, Role::RadioButton, tr(Msg::QuantMixRhythms)));
    assert!(is_on(
        &harness,
        Role::RadioButton,
        tr(Msg::QuantGraceConvert)
    ));
    assert!(is_on(&harness, Role::CheckBox, tr(Msg::QuantMinimizeRests)));
    assert!(is_on(
        &harness,
        Role::CheckBox,
        tr(Msg::QuantDottedCompound)
    ));
    assert!(!is_on(&harness, Role::CheckBox, tr(Msg::QuantSoften)));
    harness.get_by_label(tr(Msg::InfoOk)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(harness.state().prefs.quantisation, Some(defaults.clone()));

    harness.state_mut().perform(&ctx, Action::Quantisation);
    harness.run();
    click(&mut harness, Role::RadioButton, tr(Msg::QuantNoTuplets));
    click(&mut harness, Role::RadioButton, tr(Msg::QuantGraceAllow));
    click(&mut harness, Role::CheckBox, tr(Msg::QuantSoften));
    click(&mut harness, Role::CheckBox, tr(Msg::QuantMinimizeRests));
    click(&mut harness, Role::ComboBox, tr(Msg::QuantSmallest));
    // The palette behind the dialog has an Eighth note button too.
    harness
        .get_by_role_and_label(Role::MenuItem, "Eighth note")
        .click();
    harness.run();
    click(&mut harness, Role::ComboBox, tr(Msg::QuantRemove));
    harness
        .get_by_role_and_label(Role::MenuItem, tr(Msg::QuantRemoveOff))
        .click();
    harness.run();
    harness.get_by_label(tr(Msg::InfoOk)).click();
    harness.run();
    let kept = Settings {
        smallest_note_value: NoteValue::Eighth,
        rhythm: Rhythm::NoTuplets,
        remove_notes_smaller_than: Beats::new(0, 1),
        minimize_number_of_rests: false,
        soften_syncopations: true,
        grace_notes: GraceNotes::Allow,
        ..defaults
    };
    assert_eq!(harness.state().prefs.quantisation, Some(kept.clone()));

    // It opens on what was kept, and Cancel leaves that as it was.
    harness.state_mut().perform(&ctx, Action::Quantisation);
    harness.run();
    assert!(is_on(&harness, Role::RadioButton, tr(Msg::QuantNoTuplets)));
    assert!(is_on(&harness, Role::RadioButton, tr(Msg::QuantGraceAllow)));
    assert!(is_on(&harness, Role::CheckBox, tr(Msg::QuantSoften)));
    assert!(!is_on(
        &harness,
        Role::CheckBox,
        tr(Msg::QuantMinimizeRests)
    ));
    click(&mut harness, Role::RadioButton, tr(Msg::QuantMixRhythms));
    harness.get_by_label(tr(Msg::InfoCancel)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(harness.state().prefs.quantisation, Some(kept));
}

#[test]
fn quantisation_from_the_import_dialog_is_kept_under_it() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("quant-nested");
    let path = dir.song("song.mid");
    let mut harness = harness(Theme::Light, &fonts, &path);

    click(&mut harness, Role::Button, tr(Msg::MidiQuantButton));
    click(&mut harness, Role::RadioButton, tr(Msg::QuantNoTuplets));
    // Enter answers the dialog on top only, and Escape closes only that one.
    harness.key_press(Key::Enter);
    harness.run();
    let kept = Settings {
        rhythm: Rhythm::NoTuplets,
        ..Settings::default()
    };
    assert_eq!(harness.state().prefs.quantisation, Some(kept.clone()));
    assert!(harness.state().dialog_open());
    assert!(
        harness
            .query_by_role_and_label(Role::RadioButton, tr(Msg::QuantNoTuplets))
            .is_none()
    );

    click(&mut harness, Role::Button, tr(Msg::MidiQuantButton));
    click(&mut harness, Role::RadioButton, tr(Msg::QuantMixRhythms));
    harness.key_press(Key::Escape);
    harness.run();
    assert_eq!(harness.state().prefs.quantisation, Some(kept.clone()));
    assert!(harness.state().dialog_open());

    // The import itself is done with what was kept.
    harness.key_press(Key::Enter);
    harness.run();
    assert!(!harness.state().dialog_open());
    let score = otofu_midi::import(&SONG, &to_options(&MidiImport::default(), &[], Some(&kept)));
    assert_eq!(
        score_json(&harness),
        serde_json::to_string(&score.unwrap()).unwrap()
    );
}

#[test]
fn quantisation_dialog_looks_right() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "quantisation_light"),
        (Theme::Dark, "quantisation_dark"),
    ] {
        let mut harness = plain(theme, &fonts);
        let ctx = harness.ctx.clone();
        harness.state_mut().perform(&ctx, Action::Quantisation);
        harness.run();
        harness.event(egui::Event::PointerGone);
        harness.run();
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

/// What the nodes called `name` hold, top to bottom.
fn values(harness: &Harness<'_, App>, role: Role, name: &str) -> Vec<String> {
    harness
        .query_all_by_role_and_label(role, name)
        .map(|node| node.accesskit_node().value().unwrap_or_default().to_owned())
        .collect()
}

fn toggles(harness: &Harness<'_, App>, role: Role, name: &str) -> Vec<bool> {
    harness
        .query_all_by_role_and_label(role, name)
        .map(|node| node.accesskit_node().toggled() == Some(Toggled::True))
        .collect()
}

/// The mapping dialog over the import dialog, for the file at `path`.
fn mapping_harness(theme: Theme, fonts: &Fonts, path: &std::path::Path) -> Harness<'static, App> {
    let mut harness = harness(theme, fonts, path);
    click(&mut harness, Role::RadioButton, tr(Msg::MidiLayoutList));
    click(&mut harness, Role::Button, tr(Msg::MidiLayoutSelect));
    harness
}

#[test]
fn mapping_opens_on_the_default_rows() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("mapping-open");
    let path = dir.write("two.mid", &TWO_TRACKS);
    let mut harness = mapping_harness(Theme::Light, &fonts, &path);

    harness.get_by_label(tr(Msg::MapTitle));
    harness.get_by_label("Track 1: Lead (1 notes, 60\u{2013}60)");
    harness.get_by_label("Track 2: (no name) (1 notes, 36\u{2013}36)");
    assert_eq!(
        values(&harness, Role::TextInput, tr(Msg::MapTracks)),
        ["1", "2"]
    );
    assert_eq!(
        values(&harness, Role::TextInput, tr(Msg::MapName)),
        ["Lead", ""]
    );
    assert_eq!(
        toggles(&harness, Role::CheckBox, tr(Msg::MapPercussion)),
        [false, true]
    );
    // The drum row has neither a transposition nor a clef to choose.
    let disabled: Vec<bool> = harness
        .query_all_by_role_and_label(Role::ComboBox, tr(Msg::MapClef))
        .map(|node| node.accesskit_node().is_disabled())
        .collect();
    assert_eq!(disabled, [false, true]);

    // Enter answers the mapping only, and the import then uses the rows as
    // they stand: one staff per track, as without the list.
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.state().dialog_open());
    harness.key_press(Key::Enter);
    harness.run();
    assert!(!harness.state().dialog_open());
    let stored = MidiImport {
        layout: Layout::List,
        ..MidiImport::default()
    };
    let summary = otofu_midi::summary(&TWO_TRACKS).unwrap();
    let rows = otofu_midi::default_mapping(&summary);
    let score = otofu_midi::import(&TWO_TRACKS, &to_options(&stored, &rows, None)).unwrap();
    assert_eq!(score_json(&harness), serde_json::to_string(&score).unwrap());
}

#[test]
fn mapping_rows_round_trip_through_their_fields() {
    let summary = otofu_midi::summary(&TWO_TRACKS).unwrap();
    let rows = otofu_midi::default_mapping(&summary);
    let back: Vec<_> = rows.iter().map(|row| Row::new(row).mapping()).collect();
    assert_eq!(back, rows);

    // What the fields cannot hold is brought inside what the engine can.
    let row = Row {
        tracks: "2, x, 0, 3".to_owned(),
        channels: "1,17".to_owned(),
        low: "90".to_owned(),
        high: "10".to_owned(),
        split: SplitKind::Fixed,
        fixed: vec![("200".to_owned(), String::new())],
        ..Row::new(&StaffMapping::default())
    };
    let mapping = row.mapping();
    assert_eq!(mapping.tracks, [1, 2]);
    assert_eq!(mapping.channels, [0]);
    assert_eq!(mapping.filter, Some(KeyRange { low: 10, high: 90 }));
    assert_eq!(
        mapping.split,
        Split::Fixed(vec![KeyRange {
            low: 127,
            high: 127
        }])
    );
}

#[test]
fn mapping_reset_returns_to_the_default_rows() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("mapping-reset");
    let path = dir.write("two.mid", &TWO_TRACKS);
    let mut harness = mapping_harness(Theme::Light, &fonts, &path);

    click(&mut harness, Role::Button, tr(Msg::MapPiano));
    assert_eq!(values(&harness, Role::TextInput, tr(Msg::MapTracks)), [""]);
    assert_eq!(
        values(&harness, Role::TextInput, tr(Msg::MapName)),
        ["Piano"]
    );
    // The hand span appears with the split that reads it.
    assert_eq!(values(&harness, Role::TextInput, tr(Msg::MapSpan)), ["14"]);

    click(&mut harness, Role::Button, tr(Msg::MapAddRow));
    assert_eq!(
        values(&harness, Role::TextInput, tr(Msg::MapName)),
        ["Piano", ""]
    );
    click(&mut harness, Role::Button, tr(Msg::MapReset));
    assert_eq!(
        values(&harness, Role::TextInput, tr(Msg::MapTracks)),
        ["1", "2"]
    );
    assert_eq!(
        values(&harness, Role::TextInput, tr(Msg::MapName)),
        ["Lead", ""]
    );
    assert!(
        harness
            .query_all_by_role_and_label(Role::TextInput, tr(Msg::MapSpan))
            .next()
            .is_none()
    );

    // OK keeps what the rows hold, and the import is made from them: the
    // piano's grand staff in place of the two tracks.
    click(&mut harness, Role::Button, tr(Msg::MapPiano));
    harness.key_press(Key::Enter);
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(!harness.state().dialog_open());
    let piano = StaffMapping {
        split: Split::HandWidth { span: 14 },
        name: Some("Piano".to_owned()),
        ..StaffMapping::default()
    };
    let stored = MidiImport {
        layout: Layout::List,
        ..MidiImport::default()
    };
    let score = otofu_midi::import(&TWO_TRACKS, &to_options(&stored, &[piano], None)).unwrap();
    let tracks =
        otofu_midi::import(&TWO_TRACKS, &to_options(&MidiImport::default(), &[], None)).unwrap();
    let json = score_json(&harness);
    assert_eq!(json, serde_json::to_string(&score).unwrap());
    assert_ne!(json, serde_json::to_string(&tracks).unwrap());
}

#[test]
fn mapping_dialog_looks_right() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("mapping-look");
    let path = dir.song("song.mid");
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "track_mapping_light"),
        (Theme::Dark, "track_mapping_dark"),
    ] {
        let mut harness = mapping_harness(theme, &fonts, &path);
        harness.event(egui::Event::PointerGone);
        harness.run();
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

/// Enter on the first select called `name` opens its list and is no answer to
/// the dialog, which Escape then leaves open.
fn enter_opens(harness: &mut Harness<'_, App>, name: &str) {
    let select = harness
        .query_all_by_role_and_label(Role::ComboBox, name)
        .next()
        .unwrap();
    let current = select.value().unwrap();
    select.focus();
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.state().dialog_open(), "{name}");
    harness.get_by_role_and_label(Role::MenuItem, &current);
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.state().dialog_open(), "{name}");
}

#[test]
fn enter_on_a_quantisation_select_opens_it_and_answers_nothing() {
    let Some(fonts) = fonts() else { return };
    let mut harness = plain(Theme::Light, &fonts);
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Quantisation);
    harness.run();
    for name in [Msg::QuantSmallest, Msg::QuantRemove, Msg::QuantSensitivity] {
        enter_opens(&mut harness, tr(name));
    }
}

#[test]
fn enter_on_a_mapping_select_opens_it_and_answers_nothing() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("mapping-enter");
    let path = dir.write("two.mid", &TWO_TRACKS);
    let mut harness = mapping_harness(Theme::Light, &fonts, &path);
    for name in [Msg::MapSplit, Msg::MapTrans, Msg::MapClef] {
        enter_opens(&mut harness, tr(name));
        harness.get_by_label(tr(Msg::MapTitle));
    }
}

#[test]
fn enter_on_the_import_key_opens_it_and_answers_nothing() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("key-enter");
    let path = dir.song("song.mid");
    let mut harness = harness(Theme::Light, &fonts, &path);
    click(&mut harness, Role::RadioButton, tr(Msg::MidiKeySet));
    enter_opens(&mut harness, tr(Msg::MidiKeySet));
}
