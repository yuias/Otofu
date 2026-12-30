//! Every surface of the window in Japanese, as snapshots, and the parts of
//! the window that hold words stored when something happened.
#![cfg(all(feature = "midi", feature = "musicxml"))]

mod reference;
mod support;
mod ui_font;

use std::{
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Theme, accesskit::Role, vec2};
use egui_kittest::{
    Harness, SnapshotResults,
    kittest::{NodeT, Queryable},
};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    doc::Doc,
    editor::Editor,
    i18n::{Locale, Msg, tr, trf},
    prefs::Prefs,
    recovery::Recovery,
    style,
};
use otofu_document::VERSION;
use otofu_drawlist::Rect;
use otofu_engrave::{Target, layout::MarkRole};
use otofu_model::{
    Chord, Command, Duration, Event as Note, Instrument, InstrumentSwitch, NameLanguage,
    NotePlacement, NoteValue, Pitch, Step, Voice,
};
use otofu_session::{BarChange, NewDocument, PartEdit, Reading};
use reference::HarnessExt;
use support::Scratch;

/// The size the web editor's reference screenshots were taken at.
const PAGE: egui::Vec2 = vec2(1280.0, 800.0);
const DIALOG: egui::Vec2 = vec2(900.0, 640.0);
const MIDI_DIALOG: egui::Vec2 = vec2(900.0, 760.0);
const NOTICE: egui::Vec2 = vec2(900.0, 560.0);

const THEMES: [(Theme, &str); 2] = [(Theme::Light, "light"), (Theme::Dark, "dark")];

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

/// A window in Japanese, after `open` has been run on its `App`.
fn window(
    theme: Theme,
    size: egui::Vec2,
    _fonts: &Fonts,
    open: impl FnOnce(&mut App),
) -> Harness<'static, App> {
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    let app_fonts = Fonts::load().expect("the fonts loaded above");
    Locale::Ja.set();
    let mut harness = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let mut app = App::new(app_fonts, Prefs::default());
            open(&mut app);
            app
        });
    harness.run();
    harness
}

fn piano(theme: Theme, fonts: &Fonts) -> Harness<'static, App> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/piano_two_staves.musicxml");
    window(theme, PAGE, fonts, |app| app.open_path(&path).unwrap())
}

fn screen(harness: &Harness<'_, App>, x: f32, y: f32) -> Pos2 {
    let sheet = harness.state().page.sheet().expect("the page was drawn");
    sheet.min + vec2(x, y) * harness.state().editor.zoom()
}

/// The first C5, which the web's reference screenshots have selected.
fn c5(harness: &Harness<'_, App>) -> Pos2 {
    let editor = &harness.state().editor;
    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    let mut heads: Vec<Target> = editor
        .doc()
        .session()
        .within(0, whole)
        .into_iter()
        .filter(|target| target.role == MarkRole::Notehead)
        .collect();
    heads.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
    let head = heads
        .into_iter()
        .find(|target| {
            matches!(
                editor.doc().session().read(target.source.id),
                Some(Reading::Note { placement: NotePlacement::Pitched(pitch), .. })
                    if pitch.step == Step::C && pitch.octave == 5
            )
        })
        .expect("the score has a C5");
    screen(
        harness,
        (head.rect.left + head.rect.right) / 2.0,
        (head.rect.top + head.rect.bottom) / 2.0,
    )
}

fn press(harness: &Harness<'_, App>, at: Pos2, button: PointerButton, pressed: bool) {
    harness.event(Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    });
}

fn click(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.event(Event::PointerMoved(at));
    press(harness, at, PointerButton::Primary, true);
    press(harness, at, PointerButton::Primary, false);
    harness.run();
}

fn right_click(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.event(Event::PointerMoved(at));
    press(harness, at, PointerButton::Secondary, true);
    press(harness, at, PointerButton::Secondary, false);
    harness.run();
}

/// A piano score with its first C5 selected, the pointer put away.
fn selected(theme: Theme, fonts: &Fonts) -> Harness<'static, App> {
    let mut harness = piano(theme, fonts);
    let at = c5(&harness);
    click(&mut harness, at);
    harness.event(Event::PointerMoved(Pos2::new(900.0, 700.0)));
    harness.run();
    harness
}

fn perform(harness: &mut Harness<'_, App>, action: Action) {
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, action);
    harness.run();
}

/// The mouse and any hover state out of the picture, for a snapshot.
fn settle(harness: &mut Harness<'_, App>) {
    harness.event(Event::PointerGone);
    harness.run();
}

fn snapshot(harness: &mut Harness<'_, App>, results: &mut SnapshotResults, name: &str) {
    harness.snapshot_or_create(name);
    results.extend(harness.take_snapshot_results());
}

fn click_button(harness: &mut Harness<'_, App>, role: Role, name: &str) {
    harness.get_by_role_and_label(role, name).click();
    harness.run();
}

#[test]
fn japanese_bar() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in THEMES {
        let mut harness = selected(theme, &fonts);
        harness.get_by_role_and_label(Role::Button, tr(Msg::BarZoomIn));
        harness.get_by_role_and_label(Role::Button, tr(Msg::BarUndo));
        harness.get_by_label(&trf(Msg::BarPage, &[("index", "1"), ("count", "1")]));
        // The zoom menu with its percentages and the fit choices.
        let zoom = harness
            .get_all_by_role(Role::Button)
            .find(|node| {
                node.accesskit_node()
                    .label()
                    .is_some_and(|l| l == tr(Msg::BarZoom))
            })
            .expect("the bar has a zoom menu")
            .rect()
            .center();
        click(&mut harness, zoom);
        snapshot(&mut harness, &mut results, &format!("japanese_bar_{name}"));
    }
}

#[test]
fn japanese_bar_keeps_its_controls_in_a_narrow_window() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/clarinet.musicxml");
    let width = 500.0;
    let harness = window(Theme::Light, vec2(width, 800.0), &fonts, |app| {
        app.open_path(&path).unwrap();
        app.attach_playback(otofu_audio::manual::output().0);
    });
    for msg in [
        Msg::BarUndo,
        Msg::BarPlay,
        Msg::BarSpeed,
        Msg::BarView,
        Msg::BarZoom,
        Msg::BarZoomIn,
    ] {
        let rect = harness.get_by_label(tr(msg)).rect();
        assert!(
            rect.min.x >= 0.0 && rect.max.x <= width,
            "{} at {rect:?}",
            tr(msg)
        );
    }
}

#[test]
fn japanese_palette() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in THEMES {
        let mut harness = selected(theme, &fonts);
        harness.get_by_role_and_label(Role::Button, tr(Msg::ToolSelect));
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_palette_{name}"),
        );

        // The tooltip, which names the tool and its key.
        let at = harness
            .get_by_role_and_label(Role::Button, tr(Msg::ToolEnter))
            .rect()
            .center();
        harness.event(Event::PointerMoved(at));
        for _ in 0..30 {
            harness.step();
        }
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_palette_tooltip_{name}"),
        );

        harness.event(Event::PointerMoved(Pos2::new(900.0, 700.0)));
        harness.run();
        harness
            .get_by_role_and_label(Role::Button, tr(Msg::PaletteCollapse))
            .click();
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_palette_folded_{name}"),
        );
    }
}

#[test]
fn japanese_status_bar() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in THEMES {
        let mut harness = selected(theme, &fonts);
        // The words of the status line are in Japanese, and the keys it offers
        // are named in Japanese beside their caps.
        let status = harness.state().editor.status();
        assert!(status.starts_with(tr(Msg::RoleNotehead)), "{status}");
        harness.get_by_label(&status);
        harness.get_by_label(tr(Msg::HintStem));
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_status_bar_{name}"),
        );

        // Entering notes says what a click puts in.
        perform(&mut harness, Action::Enter);
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_status_bar_entering_{name}"),
        );
    }
}

/// The Layout submenu on bars held four to a system, with the counts open.
#[test]
fn japanese_layout_menu() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    let settings = NewDocument {
        measures: 32,
        instruments: vec![Instrument::Piano],
        ..NewDocument::default()
    };
    let blank = Doc::new_blank(&settings, &fonts);
    let mut harness = window(Theme::Light, PAGE, &fonts, |app| {
        app.editor = Editor::new(blank);
    });
    perform(&mut harness, Action::SelectAll);
    perform(&mut harness, Action::Bars(BarChange::PerSystem(4)));
    perform(&mut harness, Action::Deselect);
    // The second bar, on its staff line, which is neither end of its system.
    let staff = &harness.state().editor.doc().session().layout().pages[0].systems[0].staves[0];
    let at = screen(&harness, staff.measures[1].right - 2.5, staff.top + 3.0);
    right_click(&mut harness, at);
    harness
        .get_by_role_and_label(Role::MenuItem, tr(Msg::CtxLayout))
        .hover();
    harness.run();
    harness
        .get_by_role_and_label(Role::MenuItem, tr(Msg::CtxPerSystem))
        .hover();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, "8");
    snapshot(&mut harness, &mut results, "japanese_breaks_menu_light");
}

#[test]
fn japanese_context_menu() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in THEMES {
        let mut harness = piano(theme, &fonts);
        let at = c5(&harness);
        right_click(&mut harness, at);
        harness.get_by_role_and_label(Role::MenuItem, tr(Msg::CtxNotehead));
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_context_menu_{name}"),
        );

        harness
            .get_by_role_and_label(Role::MenuItem, tr(Msg::CtxNotehead))
            .hover();
        harness.run();
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_context_menu_notehead_{name}"),
        );
    }
}

#[test]
fn japanese_quarter_menu() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in THEMES {
        let mut harness = piano(theme, &fonts);
        let at = c5(&harness);
        right_click(&mut harness, at);
        harness
            .get_by_role_and_label(Role::MenuItem, tr(Msg::CtxQuarterTones))
            .hover();
        harness.run();
        harness.get_by_role_and_label(Role::MenuItem, tr(Msg::CtxFlatDown));
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_context_menu_quarter_{name}"),
        );
    }
}

#[test]
fn japanese_quarter_tone_in_the_status_line() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    let at = c5(&harness);
    click(&mut harness, at);
    perform(&mut harness, Action::Quarter(1));
    let status = harness.state().editor.status();
    assert!(status.contains("C¼♯5"), "{status:?}");
}

#[test]
fn playing_marks_are_named_in_the_japanese_status_line() {
    use otofu_model::Articulation::{
        DoubleTongue, Fingernails, HalfStopped, Harmonic, Open, OpenString, SnapPizzicato,
        SoftAccent, Spiccato, Stopped, Stress, ThumbPosition, TripleTongue, Unstress,
    };
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    let at = c5(&harness);
    click(&mut harness, at);
    let note = harness.state().editor.picks()[0].source.id;
    let chord = match harness.state().editor.doc().session().read(note) {
        Some(Reading::Note {
            chord: Some(chord), ..
        }) => chord,
        other => panic!("not a note of a chord: {other:?}"),
    };

    for mark in [
        Spiccato,
        SoftAccent,
        Stress,
        Unstress,
        Harmonic,
        OpenString,
        ThumbPosition,
        SnapPizzicato,
        Fingernails,
        Stopped,
        HalfStopped,
        Open,
        DoubleTongue,
        TripleTongue,
    ] {
        let editor = &mut harness.state_mut().editor;
        let changed = editor
            .doc_mut()
            .session_mut()
            .apply(vec![Command::SetArticulations {
                chord,
                articulations: vec![mark],
            }])
            .expect("a chord takes marks");
        editor.settle(&changed);
        harness.run();

        let editor = &harness.state().editor;
        let page = editor.page().unwrap();
        let whole = Rect::new(
            0.0,
            0.0,
            page.size.width_mm / page.staff_space_mm,
            page.size.height_mm / page.staff_space_mm,
        );
        let drawn = editor
            .doc()
            .session()
            .within(0, whole)
            .into_iter()
            .find(|target| target.source.id == chord && target.role == MarkRole::Articulation)
            .expect("the mark is drawn");
        let at = screen(
            &harness,
            (drawn.rect.left + drawn.rect.right) / 2.0,
            (drawn.rect.top + drawn.rect.bottom) / 2.0,
        );
        click(&mut harness, at);
        let editor = &harness.state().editor;
        assert_eq!(editor.picks()[0].source, drawn.source, "{mark:?}");
        let status = editor.status();
        assert!(
            status.starts_with("アーティキュレーション — "),
            "{mark:?}: {status:?}"
        );
    }
}

#[test]
fn playing_marks_widen_the_submenu_for_a_row_too_long_for_it() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    let at = c5(&harness);
    right_click(&mut harness, at);
    harness
        .get_by_role_and_label(Role::MenuItem, tr(Msg::CtxMoreArticulations))
        .hover();
    harness.run();
    let row = harness
        .get_by_role_and_label(Role::MenuItem, tr(Msg::ArticulationStopped))
        .rect();
    // "ゲシュトップ、左手のピチカート (+)" and its tick do not fit the rows of a
    // menu of the usual width.
    assert!(row.width() > style::MENU_WIDTH - 14.0, "{row:?}");
}

#[test]
fn japanese_new_score() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in THEMES {
        let mut harness = window(theme, DIALOG, &fonts, |_| {});
        perform(&mut harness, Action::New);
        harness.get_by_role_and_label(Role::Button, tr(Msg::NewCreate));
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_new_score_{name}"),
        );

        // The orchestra's 24 picked, in the smallest window thought of.
        let small = vec2(800.0, 600.0);
        let mut harness = window(theme, small, &fonts, |_| {});
        perform(&mut harness, Action::New);
        harness
            .get_by_role_and_label(Role::RadioButton, "オーケストラ")
            .scroll_to_me();
        harness.run();
        click_button(&mut harness, Role::RadioButton, "オーケストラ");
        click_button(&mut harness, Role::RadioButton, tr(Msg::NewChoose));
        harness.event(Event::Text("ふる".to_owned()));
        harness.run();
        assert_eq!(harness.query_all_by_role(Role::ListItem).count(), 24);
        for node in [
            harness.get_by_label(tr(Msg::NewTitle)),
            harness.get_by_role_and_label(Role::Button, tr(Msg::NewCreate)),
            harness.get_by_role_and_label(Role::ComboBox, tr(Msg::NamesLanguage)),
        ] {
            let window = egui::Rect::from_min_size(Pos2::ZERO, small);
            assert!(window.contains_rect(node.rect()), "{:?}", node.rect());
        }
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_new_score_choose_{name}"),
        );
    }
}

#[test]
fn japanese_file_info() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in THEMES {
        let mut harness = window(theme, DIALOG, &fonts, |_| {});
        perform(&mut harness, Action::FileInfo);
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_file_info_{name}"),
        );
    }
}

/// A window whose MIDI file waits in the import options dialog.
fn midi_import(theme: Theme, fonts: &Fonts, path: &Path) -> Harness<'static, App> {
    window(theme, MIDI_DIALOG, fonts, |app| {
        app.import_midi_path(path).unwrap();
    })
}

#[test]
fn japanese_midi_import() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("japanese-import");
    let path = dir.song("song.mid");
    let mut results = SnapshotResults::new();
    for (theme, name) in THEMES {
        let mut harness = midi_import(theme, &fonts, &path);
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_midi_import_{name}"),
        );
    }
}

#[test]
fn japanese_quantisation() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in THEMES {
        let mut harness = window(theme, MIDI_DIALOG, &fonts, |_| {});
        perform(&mut harness, Action::Quantisation);
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_quantisation_{name}"),
        );
    }
}

#[test]
fn japanese_track_mapping() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("japanese-mapping");
    let path = dir.song("song.mid");
    let mut results = SnapshotResults::new();
    for (theme, name) in THEMES {
        let mut harness = midi_import(theme, &fonts, &path);
        click_button(&mut harness, Role::RadioButton, tr(Msg::MidiLayoutList));
        click_button(&mut harness, Role::Button, tr(Msg::MidiLayoutSelect));
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_track_mapping_{name}"),
        );
    }
}

/// Four parts with Japanese names: one with an instrument chosen whose name is
/// long, one for drums and one with a name longer than its row.
fn ensemble() -> otofu_document::Document {
    use otofu_model::{
        Chord, Duration, Event, Measure, NoteValue, Part, Pitch, Score, Staff, Voice,
    };
    let bar = |drums: bool| {
        let mut voice = Voice::new(1);
        voice.events = (0..4)
            .map(|_| {
                let mut chord =
                    Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
                if drums {
                    chord.notes[0].placement = NotePlacement::Unpitched {
                        display: None,
                        sound: None,
                    };
                }
                Event::Chord(chord)
            })
            .collect();
        let mut measure = Measure::default();
        measure.voices.push(voice);
        if drums {
            measure.attributes.clef = Some(otofu_model::Clef::PERCUSSION);
        }
        measure
    };
    let part = |name: &str, drums: bool| Part {
        name: Some(name.to_owned()),
        staves: vec![Staff::new(vec![bar(drums)])],
        ..Part::default()
    };
    let mut score = Score {
        parts: vec![
            part("フルート", false),
            part("ギター", false),
            part("ドラムセット", true),
            part(
                "コントラバスクラリネット（変ロ調）とその他の長い名前",
                false,
            ),
        ],
        ..Score::default()
    };
    score.assign_ids();
    let ids: Vec<_> = score.parts.iter().map(|part| part.id).collect();
    let mut document =
        otofu_document::Document::new(score, otofu_engrave::EngraveOptions::default());
    document.sounds = vec![
        otofu_document::Sound {
            program: Some(40),
            gain_db: -6.0,
            ..otofu_document::Sound::new(ids[0])
        },
        otofu_document::Sound {
            program: Some(25),
            gain_db: 3.0,
            ..otofu_document::Sound::new(ids[1])
        },
    ];
    document
}

/// The window of the sounds panel in Japanese, opened.
fn sounds_window(theme: Theme, fonts: &Fonts, scratch: &Scratch) -> Harness<'static, App> {
    let path = scratch.write("ensemble.otofu", ensemble().to_file().as_slice());
    let mut harness = window(theme, PAGE, fonts, |app| {
        app.open_path(&path).unwrap();
        app.attach_playback(otofu_audio::manual::output().0);
    });
    harness.get_by_label(tr(Msg::SoundsButton)).click();
    harness.run();
    harness.get_by_label(tr(Msg::SoundsPanel));
    // One part muted and another soloed.
    for label in [
        trf(Msg::SoundsMuteOf, &[("part", "ドラムセット")]),
        trf(Msg::SoundsSoloOf, &[("part", "ギター")]),
    ] {
        harness.get_by_label(&label).click();
        harness.run();
    }
    harness
}

#[test]
fn japanese_sounds_panel() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let scratch = Scratch::new("japanese-sounds");
    let mut results = SnapshotResults::new();
    for (theme, name) in THEMES {
        let mut harness = sounds_window(theme, &fonts, &scratch);
        // Names of parts and instruments are in Japanese, and the long ones
        // are cut to their rows.
        harness.get_by_label(&trf(Msg::SoundsInstrumentOf, &[("part", "フルート")]));
        harness.get_by_label(&trf(Msg::SoundsMuteOf, &[("part", "ドラムセット")]));
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_sounds_panel_{name}"),
        );
    }
}

#[test]
fn japanese_sounds_list() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let scratch = Scratch::new("japanese-sounds-list");
    let mut results = SnapshotResults::new();
    let mut harness = sounds_window(Theme::Light, &fonts, &scratch);
    click_button(
        &mut harness,
        Role::ComboBox,
        &trf(Msg::SoundsInstrumentOf, &[("part", "ギター")]),
    );
    harness.get_by_label(tr(Msg::GmProgram025));
    settle(&mut harness);
    snapshot(&mut harness, &mut results, "japanese_sounds_list_light");
}

#[test]
fn japanese_instruments_panel() {
    use otofu_model::Instrument::*;
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let scratch = Scratch::new("japanese-instruments");
    let quartet = [Violin, Violin, Viola, Cello];
    let orchestra = [
        Flute,
        Oboe,
        ClarinetBFlat,
        Bassoon,
        Horn,
        TrumpetBFlat,
        Trombone,
        Tuba,
        Timpani,
        Harp,
        Violin,
        Violin,
        Viola,
        Cello,
        DoubleBass,
    ];
    let cases: [(&str, &[Instrument]); 5] = [
        ("piano", &[Piano]),
        ("quartet", &quartet),
        ("orchestra", &orchestra),
        ("search", &[Piano]),
        ("drag", &quartet),
    ];
    let mut results = SnapshotResults::new();
    for (theme, shade) in THEMES {
        for (case, instruments) in cases {
            let settings = NewDocument {
                instruments: instruments.to_vec(),
                names: NameLanguage::Japanese,
                measures: 4,
                ..NewDocument::default()
            };
            let path = scratch.write("score.otofu", &settings.document().to_file());
            let mut harness = window(theme, vec2(1000.0, 640.0), &fonts, |app| {
                app.open_path(&path).unwrap();
            });
            perform(&mut harness, Action::Instruments);
            match case {
                "search" => {
                    click_button(&mut harness, Role::Button, tr(Msg::PartsAdd));
                    harness.event(Event::Text("くらり".to_owned()));
                    harness.run();
                }
                "drag" => {
                    let grip = |harness: &Harness<'_, App>, label: &str| {
                        harness
                            .get_by_role_and_label(Role::Button, label)
                            .rect()
                            .center()
                    };
                    let from = grip(&harness, "ヴァイオリン I");
                    let to = grip(&harness, "ヴィオラ") + vec2(0.0, 14.0);
                    harness.event(Event::PointerMoved(from));
                    harness.step();
                    press(&harness, from, PointerButton::Primary, true);
                    harness.step();
                    for at in [from + vec2(0.0, 12.0), to] {
                        harness.event(Event::PointerMoved(at));
                        harness.step();
                    }
                }
                _ => {}
            }
            snapshot(
                &mut harness,
                &mut results,
                &format!("japanese_instruments_{case}_{shade}"),
            );
        }
    }
}

#[test]
fn japanese_instrument_change() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let scratch = Scratch::new("japanese-instrument-change");
    let settings = NewDocument {
        instruments: vec![Instrument::Flute, Instrument::Cello],
        names: NameLanguage::Japanese,
        measures: 4,
        ..NewDocument::default()
    };
    let mut score = settings.document();
    let flute = &mut score.score.parts[0].staves[0];
    for (measure, instrument) in [(1, Instrument::Piccolo), (3, Instrument::Flute)] {
        flute.measures[measure].attributes.switch = Some(InstrumentSwitch {
            instrument: Some(instrument),
            transpose: instrument.row().transpose,
            short: None,
        });
    }
    let mut results = SnapshotResults::new();
    for (theme, shade) in THEMES {
        let path = scratch.write("score.otofu", &score.to_file());
        let mut harness = window(theme, vec2(1000.0, 640.0), &fonts, |app| {
            app.open_path(&path).unwrap();
        });
        perform(&mut harness, Action::Instruments);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_instruments_switches_{shade}"),
        );

        perform(&mut harness, Action::Instruments);
        perform(&mut harness, Action::SelectAll);
        // The menu first, on the bars just selected.
        let staff = &harness.state().editor.doc().session().layout().pages[0].systems[0].staves[0];
        let at = screen(&harness, staff.measures[1].right - 2.5, staff.top + 3.0);
        right_click(&mut harness, at);
        harness
            .get_by_role_and_label(Role::MenuItem, tr(Msg::CtxInstrument))
            .click();
        harness.run();
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_instrument_change_{shade}"),
        );
    }
}

#[test]
fn japanese_octaves_of_a_change() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let settings = NewDocument {
        instruments: vec![Instrument::Flute],
        ..NewDocument::default()
    };
    let mut editor = Editor::new(Doc::new_blank(&settings, &fonts));
    let score = editor.doc().session().score();
    let (part, measure) = (score.parts[0].id, score.parts[0].staves[0].measures[0].id);
    // A note high above the tuba, two octaves of which it has to lose.
    let mut high = Voice::new(1);
    high.events = vec![Note::Chord(Chord::single(
        Pitch::new(Step::C, 0, 6),
        Duration::new(NoteValue::Whole),
    ))];
    editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetVoices {
            measure,
            voices: vec![high],
        }])
        .unwrap();
    let change = PartEdit::Change {
        part,
        instrument: Instrument::Tuba,
    };

    // Worded when read, so a change of language reaches it.
    Locale::En.set();
    editor.edit_parts(&change, NameLanguage::English);
    let english = editor.status();
    Locale::Ja.set();
    assert_eq!(
        editor.status(),
        trf(
            Msg::StatusPartsOctavesDown,
            &[("part", "Tuba"), ("count", "2")]
        )
    );
    assert_ne!(editor.status(), english);

    // Bars given to another instrument are named by it, in the language of the
    // interface, whatever the part is called.
    editor.perform(Action::SelectAll);
    let (bars, _) = editor.instrument_asked().expect("bars are held");
    let play = PartEdit::PlayBars {
        bars,
        instrument: Instrument::Piccolo,
    };
    editor.edit_parts(&play, NameLanguage::English);
    assert!(editor.status().contains("ピッコロ"), "{}", editor.status());
}

/// A document file saved as `version`.
fn saved_as_version(version: u32) -> String {
    let mut value: serde_json::Value =
        serde_json::from_str(&NewDocument::default().document().to_json()).unwrap();
    value["version"] = version.into();
    value.to_string()
}

#[test]
fn japanese_notices() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("japanese-notices");
    let newer = dir.write("future.otofu", saved_as_version(VERSION + 1).as_bytes());
    // A copy left by an Otofu that did not close. Each harness below holds its
    // lock only while it lives, so every theme is offered it.
    let copies = newer.parent().unwrap().join("recovery");
    let mut slot = Recovery::claim(&copies).unwrap();
    slot.write(&NewDocument::default().document().to_file(), "Sonata.otofu")
        .unwrap();
    drop(slot);
    let mut results = SnapshotResults::new();
    for (theme, name) in THEMES {
        // A file from a newer Otofu.
        let mut harness = window(theme, NOTICE, &fonts, |app| app.open_path(&newer).unwrap());
        harness.get_by_label(tr(Msg::VersionNewerTitle));
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_notice_newer_{name}"),
        );

        // Closing with edits that have not been saved.
        let mut harness = window(theme, NOTICE, &fonts, |_| {});
        let doc = harness.state_mut().editor.doc_mut();
        let info = doc.session().score().info.clone();
        doc.session_mut()
            .apply(vec![Command::SetInfo { info }])
            .unwrap();
        harness.run();
        harness
            .input_mut()
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .expect("the harness has a root viewport")
            .events
            .push(egui::ViewportEvent::Close);
        harness.run();
        let doc_name = harness.state().editor.doc().name().to_owned();
        harness.get_by_label(&trf(Msg::AppUnsavedTitle, &[("name", &doc_name)]));
        harness.get_by_label(tr(Msg::AppUnsavedBody));
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_prompt_unsaved_{name}"),
        );

        // Saving over a file that another program changed.
        let changed = dir.write("song.otofu", saved_as_version(VERSION).as_bytes());
        let mut harness = window(theme, NOTICE, &fonts, |app| {
            app.open_path(&changed).unwrap()
        });
        dir.write("song.otofu", b"changed");
        perform(&mut harness, Action::Save);
        harness.get_by_label(&trf(Msg::AppChangedTitle, &[("name", "song.otofu")]));
        harness.get_by_label(tr(Msg::AppChangedBody));
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_prompt_changed_{name}"),
        );

        // A copy of unsaved edits left by an Otofu that did not close.
        let mut harness = window(theme, NOTICE, &fonts, |app| app.attach_recovery(&copies));
        harness.get_by_label(&trf(Msg::RecoverTitle, &[("name", "Sonata.otofu")]));
        harness.get_by_label(tr(Msg::RecoverBody));
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_prompt_recover_{name}"),
        );
    }
}

#[test]
#[ignore = "no format version comes before 1; remove this when VERSION is raised to 2"]
fn japanese_notice_older() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("japanese-notice-older");
    let older = dir.write("past.otofu", saved_as_version(VERSION - 1).as_bytes());
    let mut results = SnapshotResults::new();
    for (theme, name) in THEMES {
        let mut harness = window(theme, NOTICE, &fonts, |app| app.open_path(&older).unwrap());
        perform(&mut harness, Action::Save);
        harness.get_by_label(tr(Msg::VersionOlderTitle));
        settle(&mut harness);
        snapshot(
            &mut harness,
            &mut results,
            &format!("japanese_notice_older_{name}"),
        );
    }
}

/// Things that were said in English before the language changed are said in
/// Japanese after it, with no gesture in between.
#[test]
fn the_status_line_follows_a_change_of_language() {
    let _turn = turn();
    let Some(fonts) = fonts() else { return };
    let mut harness = selected(Theme::Light, &fonts);
    let japanese = harness.state().editor.status();
    harness.get_by_label(&japanese);

    Locale::En.set();
    harness.run();
    let english = harness.state().editor.status();
    assert_ne!(english, japanese);
    assert!(english.starts_with(tr(Msg::RoleNotehead)));
    harness.get_by_label(&english);

    // Entering notes carries the note value and the voice in its words.
    perform(&mut harness, Action::Enter);
    let entering = harness.state().editor.status();
    Locale::Ja.set();
    harness.run();
    assert_ne!(harness.state().editor.status(), entering);
    harness.get_by_label(&harness.state().editor.status());

    // The line a freshly opened file starts with.
    let mut blank = window(Theme::Light, DIALOG, &fonts, |_| {});
    let opened = |name: &str| trf(Msg::StatusOpened, &[("name", name), ("count", "1")]);
    let name = blank.state().editor.doc().name().to_owned();
    assert_eq!(blank.state().editor.status(), opened(&name));
    Locale::En.set();
    blank.run();
    assert_eq!(blank.state().editor.status(), opened(&name));
    assert!(!blank.state().editor.status().contains("ページ"));
}
