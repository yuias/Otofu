//! What the stored MIDI import choices become, and how a MIDI file is routed
//! on open.
#![cfg(feature = "midi")]

mod support;

use otofu_app::{
    App,
    assets::Fonts,
    midi::to_options,
    prefs::{KeyFrom, Layout, MidiImport, Prefs, TimeFrom},
};
use otofu_midi::{
    ImportOptions, KeyChoice, PercussionOptions, StaffLayout, StaffMapping, TimeChoice,
};
use otofu_model::{Key, NoteValue, TimeSignature};
use otofu_quantise::Settings;
use support::{SONG, Scratch};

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

fn score_json(app: &App) -> String {
    serde_json::to_string(app.editor.doc().session().score()).unwrap()
}

fn imported_json(stored: &MidiImport, quantisation: Option<&Settings>) -> String {
    let score = otofu_midi::import(&SONG, &to_options(stored, &[], quantisation)).unwrap();
    serde_json::to_string(&score).unwrap()
}

#[test]
fn the_stored_choice_becomes_import_options() {
    // What the dialog opens on is what the importer does without options.
    assert_eq!(
        to_options(&MidiImport::default(), &[], None),
        ImportOptions::default()
    );

    let stored = MidiImport {
        layout: Layout::Channels,
        key: KeyFrom::Set,
        fifths: -2,
        time: TimeFrom::Set,
        beats: 6,
        unit: 8,
        percussion: true,
        // Channels outside 1..=16 and what is not a number are dropped.
        percussion_channels: "10, 11,0,17, x ,3".to_owned(),
        skip_dialog: false,
    };
    let quantisation = Settings {
        smallest_note_value: NoteValue::Eighth,
        ..Settings::default()
    };
    let options = to_options(&stored, &[], Some(&quantisation));
    assert_eq!(options.layout, StaffLayout::ChannelsBecomeStaves);
    assert_eq!(options.key, KeyChoice::Set(Key::Fifths(-2)));
    assert_eq!(options.time, TimeChoice::Set(TimeSignature::new(6, 8)));
    assert_eq!(
        options.percussion,
        PercussionOptions {
            create: true,
            channels: vec![9, 10, 2],
        }
    );
    assert_eq!(options.quantisation, quantisation);

    // The key and time typed in are kept, and not used, while their radio is
    // on the file's own.
    let options = to_options(
        &MidiImport {
            key: KeyFrom::Infer,
            ..stored.clone()
        },
        &[],
        None,
    );
    assert_eq!(options.key, KeyChoice::InferFromTheFile);
    let options = to_options(
        &MidiImport {
            time: TimeFrom::File,
            key: KeyFrom::File,
            ..stored.clone()
        },
        &[],
        None,
    );
    assert_eq!(options.key, KeyChoice::UseTheFiles);
    assert_eq!(options.time, TimeChoice::UseTheFiles);

    // The list layout needs rows, and falls back to one staff per track
    // without any.
    let list = MidiImport {
        layout: Layout::List,
        ..MidiImport::default()
    };
    assert_eq!(
        to_options(&list, &[], None).layout,
        StaffLayout::TracksBecomeStaves
    );
    let rows = vec![StaffMapping::default()];
    assert_eq!(
        to_options(&list, &rows, None).layout,
        StaffLayout::SetTrackToStaffList(rows)
    );
}

#[test]
fn skip_dialog_imports_at_once_from_file_open() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("skip");
    let path = dir.song("song.mid");
    let stored = MidiImport {
        key: KeyFrom::Set,
        fifths: 2,
        skip_dialog: true,
        ..MidiImport::default()
    };
    let mut app = App::new(
        fonts,
        Prefs {
            midi_import: stored.clone(),
            ..Prefs::default()
        },
    );
    app.open_path(&path).unwrap();
    assert!(!app.dialog_open());
    assert_eq!(app.editor.doc().name(), "song.mid");
    assert_eq!(score_json(&app), imported_json(&stored, None));
    assert_ne!(
        score_json(&app),
        imported_json(&MidiImport::default(), None),
        "the stored key was not used"
    );

    // Not skipped: the file waits for the dialog and the document is as it was.
    let fonts = Fonts::load().unwrap();
    let mut app = App::new(fonts, Prefs::default());
    let before = score_json(&app);
    app.open_path(&path).unwrap();
    assert!(app.dialog_open());
    assert_eq!(score_json(&app), before);
}

#[test]
fn the_midi_menu_always_asks() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("menu");
    let path = dir.song("song.mid");
    let mut app = App::new(
        fonts,
        Prefs {
            midi_import: MidiImport {
                skip_dialog: true,
                ..MidiImport::default()
            },
            ..Prefs::default()
        },
    );
    let before = score_json(&app);
    app.import_midi_path(&path).unwrap();
    assert!(app.dialog_open());
    assert_eq!(score_json(&app), before);
    assert_eq!(app.editor.doc().name(), "untitled.otofu");
}
