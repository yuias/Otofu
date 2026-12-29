//! Keys reach the editor through one dispatch.

use std::collections::BTreeMap;

use eframe::egui::{Event, Key, Modifiers};
use otofu_app::{
    App,
    actions::{self, Action, pressed},
    assets::Fonts,
    doc::Doc,
    editor::{Editor, Effect},
    prefs::{Paper, Prefs},
};
use otofu_model::{Command, NoteValue};
use otofu_session::{BarChange, NewDocument};

fn fonts() -> Option<Fonts> {
    let fonts = Fonts::load().ok();
    if fonts.is_none() {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
    }
    fonts
}

fn press(key: Key, physical: Option<Key>, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: physical,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::NONE
};
const CTRL: Modifiers = Modifiers {
    ctrl: true,
    command: true,
    ..Modifiers::NONE
};
const CMD: Modifiers = Modifiers {
    mac_cmd: true,
    command: true,
    ..Modifiers::NONE
};

#[test]
fn every_binding_in_the_shared_table_is_an_action() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/shortcuts.json");
    let shared: BTreeMap<String, serde_json::Value> = serde_json::from_str(
        &otofu_document::Document::file_text(&std::fs::read(path).unwrap()).unwrap(),
    )
    .unwrap();
    assert!(!shared.is_empty());
    for name in shared.keys() {
        assert!(
            Action::from_name(name).is_some(),
            "{name} is in web/shortcuts.json but is not an Action"
        );
    }
    assert_eq!(
        actions::table().count(),
        shared.len(),
        "the app read every entry"
    );
    assert_eq!(
        Action::from_name("value:Eighth"),
        Some(Action::Value(NoteValue::Eighth))
    );
    assert_eq!(Action::from_name("value:Breve"), None);
    assert_eq!(Action::from_name("zoomIn"), None);
}

#[test]
fn keys_match_by_physical_key() {
    // The logical key is whatever the layout or the input method made of the
    // press; the physical one is where the finger was.
    assert_eq!(
        pressed(&[press(Key::Y, Some(Key::Z), CTRL)], false, false),
        [Action::Undo]
    );
    // Without a physical key the logical one stands in.
    assert_eq!(
        pressed(&[press(Key::Z, None, CTRL)], false, false),
        [Action::Undo]
    );
    assert_eq!(
        pressed(&[press(Key::Z, Some(Key::Y), CTRL)], false, false),
        [Action::Redo]
    );

    // Every binding of the table, pressed as written, is its own action alone.
    let mut dropped = 0;
    for (action, bindings) in actions::table() {
        for binding in bindings {
            if binding.code.starts_with("Numpad") {
                dropped += 1;
                continue;
            }
            // Keys of a Japanese keyboard that egui has no name for: only the
            // browser gets them by position.
            if ["IntlRo", "IntlYen"].contains(&binding.code.as_str()) {
                continue;
            }
            let key = Key::from_name(&binding.code).expect("the code names a key");
            let modifiers = Modifiers {
                shift: binding.shift,
                alt: binding.alt,
                ..if binding.primary {
                    CTRL
                } else {
                    Modifiers::NONE
                }
            };
            assert_eq!(
                pressed(&[press(key, Some(key), modifiers)], false, false),
                [action],
                "{} on {action:?}",
                binding.code
            );
        }
    }
    // egui reports a numpad digit as the digit above the letters, so those
    // bindings are dropped and the digit's own entry answers.
    assert!(dropped > 0);
    assert_eq!(
        pressed(
            &[press(Key::Num4, Some(Key::Num4), Modifiers::NONE)],
            false,
            false
        ),
        [Action::Value(NoteValue::Quarter)]
    );

    // Shift tells Backspace's two bindings apart, and Alt turns a key that
    // does not ask for it into none of them.
    assert_eq!(
        pressed(
            &[press(Key::Backspace, None, Modifiers::NONE)],
            false,
            false
        ),
        [Action::Deselect]
    );
    assert_eq!(
        pressed(&[press(Key::Backspace, None, SHIFT)], false, false),
        [Action::Delete]
    );
    // A bare I switches the entry mode.
    assert_eq!(
        pressed(
            &[press(Key::I, Some(Key::I), Modifiers::NONE)],
            false,
            false
        ),
        [Action::EntryMode]
    );
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    assert!(pressed(&[press(Key::L, None, alt)], false, false).is_empty());

    // A release, and a key with no binding, do nothing.
    let release = Event::Key {
        key: Key::L,
        physical_key: Some(Key::L),
        pressed: false,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    assert!(pressed(&[release], false, false).is_empty());
    assert!(pressed(&[press(Key::Q, None, Modifiers::NONE)], false, false).is_empty());
}

#[test]
fn x_opens_text_and_shift_x_tempo() {
    let x = |modifiers| [press(Key::X, Some(Key::X), modifiers)];
    for (mac, primary) in [(false, CTRL), (true, CMD)] {
        assert_eq!(pressed(&x(Modifiers::NONE), mac, true), [Action::Text]);
        assert_eq!(pressed(&x(SHIFT), mac, true), [Action::Tempo]);
        // primary+X stays Cut, as a key or as egui's own event for it.
        assert_eq!(pressed(&x(primary), mac, true), [Action::Cut]);
        assert_eq!(pressed(&[Event::Cut], mac, true), [Action::Cut]);
    }
    // With an input method on, the logical key can be anything.
    assert_eq!(
        pressed(
            &[press(Key::A, Some(Key::X), Modifiers::NONE)],
            false,
            false
        ),
        [Action::Text]
    );
    // Held, it would ask again once the dialog is dismissed.
    for shift in [false, true] {
        let held = Event::Key {
            key: Key::X,
            physical_key: Some(Key::X),
            pressed: true,
            repeat: true,
            modifiers: Modifiers {
                shift,
                ..Modifiers::NONE
            },
        };
        assert!(pressed(&[held], false, false).is_empty());
    }
    assert_eq!(Action::Text.keys(true), ["X"]);
    assert_eq!(Action::Tempo.keys(true), ["Shift", "X"]);
}

#[test]
fn v_opens_lyrics() {
    let v = |modifiers| [press(Key::V, Some(Key::V), modifiers)];
    for (mac, primary) in [(false, CTRL), (true, CMD)] {
        assert_eq!(pressed(&v(Modifiers::NONE), mac, true), [Action::Lyrics]);
        assert!(pressed(&v(SHIFT), mac, true).is_empty());
        // primary+V stays Paste, as a key or as egui's own event, whose text
        // the caller reads.
        assert_eq!(pressed(&v(primary), mac, true), [Action::Paste]);
        assert!(pressed(&[Event::Paste("bars".to_owned())], mac, true).is_empty());
    }
    // With an input method on, the logical key can be anything.
    assert_eq!(
        pressed(
            &[press(Key::A, Some(Key::V), Modifiers::NONE)],
            false,
            false
        ),
        [Action::Lyrics]
    );
    // Held, it would start the field over before it has the focus.
    let held = Event::Key {
        key: Key::V,
        physical_key: Some(Key::V),
        pressed: true,
        repeat: true,
        modifiers: Modifiers::NONE,
    };
    assert!(pressed(&[held], false, false).is_empty());
    assert_eq!(Action::Lyrics.keys(true), ["V"]);
}

#[test]
fn k_opens_chord_names() {
    let k = |modifiers| [press(Key::K, Some(Key::K), modifiers)];
    for (mac, primary) in [(false, CTRL), (true, CMD)] {
        assert_eq!(
            pressed(&k(Modifiers::NONE), mac, true),
            [Action::ChordNames]
        );
        assert!(pressed(&k(SHIFT), mac, true).is_empty());
        // primary+K stays File Info, which a native menu takes itself.
        assert_eq!(pressed(&k(primary), mac, false), [Action::FileInfo]);
        assert!(pressed(&k(primary), mac, true).is_empty());
    }
    // With an input method on, the logical key can be anything.
    assert_eq!(
        pressed(
            &[press(Key::A, Some(Key::K), Modifiers::NONE)],
            false,
            false
        ),
        [Action::ChordNames]
    );
    let held = Event::Key {
        key: Key::K,
        physical_key: Some(Key::K),
        pressed: true,
        repeat: true,
        modifiers: Modifiers::NONE,
    };
    assert!(pressed(&[held], false, false).is_empty());
    assert_eq!(Action::ChordNames.keys(true), ["K"]);
}

#[test]
fn alt_nine_is_not_nine() {
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    let nine = |modifiers| [press(Key::Num9, Some(Key::Num9), modifiers)];
    for mac in [false, true] {
        assert_eq!(pressed(&nine(Modifiers::NONE), mac, true), [Action::Tuplet]);
        assert_eq!(pressed(&nine(alt), mac, true), [Action::TupletOther]);
    }
    assert_eq!(Action::Tuplet.keys(true), ["9"]);
    assert_eq!(Action::TupletOther.keys(true), ["⌥", "9"]);
    assert_eq!(Action::TupletOther.keys(false), ["Alt", "9"]);

    // Held, it would ask again once the dialog is answered.
    let held = Event::Key {
        key: Key::Num9,
        physical_key: Some(Key::Num9),
        pressed: true,
        repeat: true,
        modifiers: alt,
    };
    assert!(pressed(&[held], false, false).is_empty());

    // Alt with any other bound key is still no action.
    for (action, bindings) in actions::table() {
        for binding in bindings {
            let Some(key) = Key::from_name(&binding.code) else {
                continue;
            };
            // The arrows have actions of their own with Alt.
            let bound_with_alt = actions::table().flat_map(|(_, all)| all).any(|other| {
                other.alt
                    && other.code == binding.code
                    && other.shift == binding.shift
                    && other.primary == binding.primary
            });
            if binding.code.starts_with("Numpad") || bound_with_alt || key == Key::Num9 {
                continue;
            }
            let modifiers = Modifiers {
                shift: binding.shift,
                ..if binding.primary { CTRL | alt } else { alt }
            };
            assert!(
                pressed(&[press(key, Some(key), modifiers)], false, false).is_empty(),
                "Alt with {} on {action:?}",
                binding.code
            );
        }
    }
}

#[test]
fn primary_is_command_on_macos_and_ctrl_elsewhere() {
    let z = |modifiers| [press(Key::Z, Some(Key::Z), modifiers)];
    assert_eq!(pressed(&z(CMD), true, false), [Action::Undo]);
    assert!(pressed(&z(CTRL), true, false).is_empty());
    assert_eq!(pressed(&z(CTRL), false, false), [Action::Undo]);
    assert!(pressed(&z(CMD), false, false).is_empty());

    assert_eq!(Action::Undo.keys(true), ["⌘", "Z"]);
    assert_eq!(Action::Undo.keys(false), ["Ctrl", "Z"]);
    assert_eq!(Action::Redo.keys(true), ["⌘", "Shift", "Z"]);
    assert_eq!(Action::Up.keys(true), ["↑"]);
    assert_eq!(Action::Delete.keys(true), ["⌦"]);
    assert_eq!(Action::Select.keys(true), ["Esc"]);
    assert_eq!(Action::Value(NoteValue::Whole).keys(true), ["1"]);
    assert_eq!(Action::Preferences.keys(true), ["⌘", ","]);
    assert!(Action::About.keys(true).is_empty());
}

#[test]
fn arrows_follow_finale_and_enter_breaks() {
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    let system = Action::Bars(BarChange::SystemBreak);
    let page = Action::Bars(BarChange::PageBreak);
    for (mac, primary) in [(false, CTRL), (true, CMD)] {
        let keyed = |key, modifiers| pressed(&[press(key, Some(key), modifiers)], mac, true);
        for (key, modifiers, action) in [
            (Key::ArrowUp, Modifiers::NONE, Action::Up),
            (Key::ArrowDown, Modifiers::NONE, Action::Down),
            (Key::ArrowUp, alt, Action::PitchUp),
            (Key::ArrowDown, alt, Action::PitchDown),
            (Key::ArrowUp, SHIFT, Action::OctaveUp),
            (Key::ArrowDown, SHIFT, Action::OctaveDown),
            (Key::ArrowUp, primary, Action::NavUp),
            (Key::ArrowDown, primary, Action::NavDown),
            (Key::Enter, Modifiers::NONE, system),
            (Key::Enter, primary, page),
            (Key::ArrowLeft, primary, Action::PreviousMeasure),
            (Key::ArrowRight, primary, Action::NextMeasure),
        ] {
            assert_eq!(
                keyed(key, modifiers),
                [action],
                "{key:?} with {modifiers:?}"
            );
        }
        for (key, modifiers) in [(Key::Enter, SHIFT), (Key::Enter, alt)] {
            assert!(
                keyed(key, modifiers).is_empty(),
                "{key:?} with {modifiers:?}"
            );
        }
        // Held, a break would go on and off in turn.
        for modifiers in [Modifiers::NONE, primary] {
            let mut held = press(Key::Enter, Some(Key::Enter), modifiers);
            if let Event::Key { repeat, .. } = &mut held {
                *repeat = true;
            }
            assert!(pressed(&[held], mac, true).is_empty());
        }
    }
    // The menu shows the main Enter, not the numpad's.
    assert_eq!(system.keys(true), ["Enter"]);
    assert_eq!(page.keys(true), ["⌘", "Enter"]);
    assert_eq!(page.keys(false), ["Ctrl", "Enter"]);
    assert_eq!(Action::PitchUp.keys(true), ["⌥", "↑"]);
    assert_eq!(Action::PitchDown.keys(false), ["Alt", "↓"]);
}

#[test]
fn a_native_menu_keeps_the_keys_it_takes_as_accelerators() {
    let on_menu = |key, modifiers, native| pressed(&[press(key, None, modifiers)], true, native);
    // The first binding of an action with a menu item is its accelerator.
    assert_eq!(on_menu(Key::Z, CMD, false), [Action::Undo]);
    assert!(on_menu(Key::Z, CMD, true).is_empty());
    let redo = Modifiers { shift: true, ..CMD };
    assert!(on_menu(Key::Z, redo, true).is_empty());
    // A second binding has no accelerator, and a key without a menu item
    // never has one.
    assert_eq!(on_menu(Key::Y, CMD, true), [Action::Redo]);
    assert_eq!(on_menu(Key::L, Modifiers::NONE, true), [Action::Stem]);
}

#[test]
fn undo_and_redo_go_through_perform() {
    let Some(fonts) = fonts() else { return };
    let mut editor = Editor::new(Doc::new_blank(&NewDocument::default(), &fonts));

    // Nothing to undo is not an edit.
    assert_eq!(editor.perform(Action::Undo), Effect::None);
    assert_eq!(editor.perform(Action::Redo), Effect::None);
    assert!(!editor.doc().unsaved());

    let info = editor.doc().session().score().info.clone();
    editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetInfo { info }])
        .unwrap();
    assert!(editor.doc().session().can_undo());

    editor.perform(Action::Undo);
    assert!(!editor.doc().session().can_undo());
    assert!(editor.doc().session().can_redo());
    editor.perform(Action::Redo);
    assert!(editor.doc().session().can_undo());
    assert!(!editor.doc().session().can_redo());

    assert_eq!(
        editor.perform(Action::Paper(Paper::Warm)),
        Effect::Paper(Paper::Warm)
    );
    assert_eq!(editor.perform(Action::Quit), Effect::Close);
}

#[test]
fn the_app_feeds_key_events_through_perform() {
    let Some(fonts) = fonts() else { return };
    let mut harness = egui_kittest::Harness::builder()
        .with_accessibility_check(false)
        // The window draws in the UI font families, which the style registers.
        .with_context_setup(|ctx| {
            otofu_app::style::install(ctx, &otofu_app::ui_font::UiFont::default())
        })
        .wgpu()
        .build_eframe(|_| App::new(fonts, Prefs::default()));

    let info = harness.state().editor.doc().session().score().info.clone();
    harness
        .state_mut()
        .editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetInfo { info }])
        .unwrap();
    harness.state_mut().editor.perform(Action::Undo);
    assert!(harness.state().editor.doc().session().can_redo());

    // Redo's second binding is no menu accelerator, so a native menu bar
    // leaves it to egui on every platform.
    let primary = if cfg!(target_os = "macos") { CMD } else { CTRL };
    harness.event(press(Key::Y, Some(Key::Y), primary));
    harness.run();
    assert!(!harness.state().editor.doc().session().can_redo());
    assert!(harness.state().editor.doc().session().can_undo());
}

#[test]
fn space_plays_and_shift_space_plays_from_the_start() {
    let space = |modifiers| press(Key::Space, Some(Key::Space), modifiers);
    // Neither is a menu accelerator, so a native menu bar leaves both to egui.
    for native_menu in [false, true] {
        assert_eq!(
            pressed(&[space(Modifiers::NONE)], true, native_menu),
            [Action::Play],
            "native menu: {native_menu}"
        );
        assert_eq!(
            pressed(&[space(SHIFT)], true, native_menu),
            [Action::PlayFromStart],
            "native menu: {native_menu}"
        );
    }
    // With an input method on, the physical key still says Space.
    assert_eq!(
        pressed(
            &[press(Key::Enter, Some(Key::Space), Modifiers::NONE)],
            true,
            true
        ),
        [Action::Play]
    );
    // The primary modifier makes it another chord, such as Command+Space.
    assert!(pressed(&[space(CMD)], true, false).is_empty());
    assert!(pressed(&[space(CTRL)], false, false).is_empty());
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    assert!(pressed(&[space(alt)], true, false).is_empty());

    assert_eq!(Action::from_name("play"), Some(Action::Play));
    assert_eq!(
        Action::from_name("playFromStart"),
        Some(Action::PlayFromStart)
    );
    assert_eq!(Action::Play.keys(true), ["Space"]);
    assert_eq!(Action::PlayFromStart.keys(false), ["Shift", "Space"]);
}

#[test]
fn a_held_space_does_not_play_again() {
    let held = |key, modifiers| Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: true,
        modifiers,
    };
    for native_menu in [false, true] {
        assert!(pressed(&[held(Key::Space, Modifiers::NONE)], true, native_menu).is_empty());
        assert!(pressed(&[held(Key::Space, SHIFT)], true, native_menu).is_empty());
    }
    // The press that started the hold still counts, with its repeats beside it.
    let first = press(Key::Space, Some(Key::Space), Modifiers::NONE);
    assert_eq!(
        pressed(&[first, held(Key::Space, Modifiers::NONE)], true, true),
        [Action::Play]
    );
    // Other keys go on repeating: an arrow key moves on with every repeat.
    assert_eq!(
        pressed(&[held(Key::ArrowUp, Modifiers::NONE)], true, true),
        [Action::Up]
    );
}

#[test]
fn a_held_zero_enters_one_rest() {
    let zero = |repeat| Event::Key {
        key: Key::Num0,
        physical_key: Some(Key::Num0),
        pressed: true,
        repeat,
        modifiers: Modifiers::NONE,
    };
    // The numpad's 0 arrives as this key too.
    for native_menu in [false, true] {
        assert_eq!(
            pressed(&[zero(false), zero(true), zero(true)], true, native_menu),
            [Action::EnterRest]
        );
        assert!(pressed(&[zero(true)], true, native_menu).is_empty());
    }
    assert_eq!(Action::from_name("enterRest"), Some(Action::EnterRest));
    assert_eq!(Action::EnterRest.keys(false), ["0"]);
}

#[test]
fn a_held_nine_makes_one_tuplet() {
    let nine = |repeat| Event::Key {
        key: Key::Num9,
        physical_key: Some(Key::Num9),
        pressed: true,
        repeat,
        modifiers: Modifiers::NONE,
    };
    for native_menu in [false, true] {
        assert_eq!(
            pressed(&[nine(false), nine(true), nine(true)], true, native_menu),
            [Action::Tuplet]
        );
        assert!(pressed(&[nine(true)], true, native_menu).is_empty());
    }
    assert_eq!(Action::from_name("tuplet"), Some(Action::Tuplet));
    assert_eq!(Action::Tuplet.keys(false), ["9"]);
}

#[test]
fn held_digits_dots_and_ties_act_once() {
    let key = |key, repeat| Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat,
        modifiers: Modifiers::NONE,
    };
    for (held, action) in [
        (Key::Num4, Action::Value(NoteValue::Quarter)),
        (Key::Period, Action::Dot),
        (Key::T, Action::Tie),
        (Key::M, Action::Lengths),
    ] {
        for native_menu in [false, true] {
            let events = [key(held, false), key(held, true), key(held, true)];
            assert_eq!(pressed(&events, true, native_menu), [action]);
            assert!(pressed(&[key(held, true)], true, native_menu).is_empty());
        }
    }
    // An arrow goes on from note to note.
    assert_eq!(
        pressed(&[key(Key::ArrowRight, true)], true, false),
        [Action::Next]
    );
    assert_eq!(Action::from_name("lengths"), Some(Action::Lengths));
    assert_eq!(Action::Lengths.keys(false), ["M"]);
}

#[test]
fn clipboard_events_and_play_arrive_together() {
    let space = press(Key::Space, Some(Key::Space), Modifiers::NONE);
    assert_eq!(
        pressed(&[Event::Copy, space], true, true),
        [Action::Copy, Action::Play]
    );
}

#[test]
fn grace_key_needs_alt_and_ignores_repeats() {
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    let key = |modifiers| press(Key::G, Some(Key::G), modifiers);
    for mac in [false, true] {
        assert_eq!(pressed(&[key(alt)], mac, false), [Action::Grace]);
        assert!(pressed(&[key(Modifiers::NONE)], mac, false).is_empty());
        assert!(pressed(&[key(Modifiers { shift: true, ..alt })], mac, false).is_empty());

        // A held key would make the grace note and take it back in turn.
        let mut held = key(alt);
        if let Event::Key { repeat, .. } = &mut held {
            *repeat = true;
        }
        assert!(pressed(&[held], mac, false).is_empty());
    }
    assert_eq!(Action::Grace.keys(true), ["⌥", "G"]);
    assert_eq!(Action::Grace.keys(false), ["Alt", "G"]);
}
