//! Dragging a note and the page's context menu, driven through the window as a
//! user would.
#![cfg(feature = "musicxml")]

mod reference;
mod ui_font;

use std::path::Path;

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Theme, accesskit::Role, vec2};
use egui_kittest::{Harness, SnapshotResults, kittest::Queryable};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    editor::Editor,
    i18n::{Locale, Msg, tr},
    menu::{self, Entry, Kind},
    prefs::Prefs,
    style,
};
use otofu_drawlist::Rect;
use otofu_engrave::{Target, layout::MarkRole};
use otofu_model::{NotePlacement, NoteheadShape};
use otofu_session::Reading;
use reference::HarnessExt;

/// The size the web editor's reference screenshots were taken at.
const WINDOW: egui::Vec2 = vec2(1280.0, 800.0);

fn fonts() -> Option<Fonts> {
    match Fonts::load() {
        Ok(fonts) if ui_font::ui_font().is_some() => Some(fonts),
        _ => {
            eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
            None
        }
    }
}

fn piano(theme: Theme, _fonts: &Fonts) -> Harness<'static, App> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/piano_two_staves.musicxml");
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
        .build_eframe(move |_| {
            let mut app = App::new(app_fonts, Prefs::default());
            app.open_path(&path).unwrap();
            app
        });
    harness.run();
    harness
}

/// Everything the first page draws that can be picked.
fn targets(editor: &Editor) -> Vec<Target> {
    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    editor.doc().session().within(0, whole)
}

fn noteheads(editor: &Editor) -> Vec<Target> {
    let mut found: Vec<Target> = targets(editor)
        .into_iter()
        .filter(|target| target.role == MarkRole::Notehead)
        .collect();
    found.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
    found
}

/// Where a point of the page, in staff spaces, is on the screen.
fn screen(harness: &Harness<'_, App>, x: f32, y: f32) -> Pos2 {
    let sheet = harness.state().page.sheet().expect("the page was drawn");
    sheet.min + vec2(x, y) * harness.state().editor.zoom()
}

fn centre(harness: &Harness<'_, App>, target: &Target) -> Pos2 {
    screen(
        harness,
        (target.rect.left + target.rect.right) / 2.0,
        (target.rect.top + target.rect.bottom) / 2.0,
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

/// Presses the button on `at`, which stays down.
fn grab(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.event(Event::PointerMoved(at));
    press(harness, at, PointerButton::Primary, true);
    harness.run();
}

fn move_to(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.event(Event::PointerMoved(at));
    harness.run();
}

fn release(harness: &mut Harness<'_, App>, at: Pos2) {
    press(harness, at, PointerButton::Primary, false);
    harness.run();
}

fn right_click(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.event(Event::PointerMoved(at));
    press(harness, at, PointerButton::Secondary, true);
    press(harness, at, PointerButton::Secondary, false);
    harness.run();
}

fn right_click_on(harness: &mut Harness<'_, App>, target: &Target) {
    let at = centre(harness, target);
    right_click(harness, at);
}

fn click_on(harness: &mut Harness<'_, App>, target: &Target) {
    let at = centre(harness, target);
    click(harness, at);
}

fn degree(editor: &Editor, target: &Target) -> i32 {
    match editor.doc().session().read(target.source.id) {
        Some(Reading::Note {
            placement: NotePlacement::Pitched(pitch),
            ..
        }) => i32::from(pitch.octave) * 7 + pitch.step as i32,
        other => panic!("not a pitched note: {other:?}"),
    }
}

/// Selects the first and the last note of the page, and returns them.
fn hold_two(harness: &mut Harness<'_, App>) -> (Target, Target) {
    let heads = noteheads(&harness.state().editor);
    let (first, last) = (heads[0], heads[heads.len() - 1]);
    assert_ne!(first.source.id, last.source.id);
    click_on(harness, &first);
    harness.event(Event::ModifiersChanged(Modifiers::SHIFT));
    harness.event(Event::PointerMoved(centre(harness, &last)));
    harness.event(Event::PointerButton {
        pos: centre(harness, &last),
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::SHIFT,
    });
    harness.event(Event::PointerButton {
        pos: centre(harness, &last),
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::SHIFT,
    });
    harness.event(Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
    assert_eq!(harness.state().editor.picks().len(), 2);
    (first, last)
}

fn menu_item<'a>(harness: &'a Harness<'_, App>, text: &'a str) -> egui_kittest::Node<'a> {
    harness.get_by_role_and_label(Role::MenuItem, text)
}

fn has_menu_item(harness: &Harness<'_, App>, text: &str) -> bool {
    harness
        .query_by_role_and_label(Role::MenuItem, text)
        .is_some()
}

#[test]
fn dragging_a_held_note_moves_the_whole_selection() {
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    let (first, last) = hold_two(&mut harness);
    let before = harness.state().editor.doc().session().score().clone();
    let (a, b) = (
        degree(&harness.state().editor, &first),
        degree(&harness.state().editor, &last),
    );
    let zoom = harness.state().editor.zoom();

    // Under the slip it is a click on the note, which selects it alone.
    let from = centre(&harness, &first);
    grab(&mut harness, from);
    move_to(&mut harness, from + vec2(0.0, -2.0));
    assert!(!harness.state().editor.dragging());
    release(&mut harness, from + vec2(0.0, -2.0));
    assert_eq!(harness.state().editor.picks().len(), 1);
    assert!(!harness.state().editor.doc().session().can_undo());

    // Past it, a note that is held takes the whole selection with it.
    let (first, last) = hold_two(&mut harness);
    grab(&mut harness, from);
    // A staff space up is two lines and spaces.
    move_to(&mut harness, from + vec2(0.0, -zoom));
    let editor = &harness.state().editor;
    assert!(editor.dragging());
    assert_eq!(editor.drag_steps(), 2);
    let lifted = editor.lifted();
    assert!(lifted.contains(&first.source.id.number()));
    assert!(lifted.contains(&last.source.id.number()));
    // Nothing is edited until the drop, and no marquee is drawn.
    assert!(editor.doc().session().score() == &before);

    release(&mut harness, from + vec2(0.0, -zoom));
    let editor = &harness.state().editor;
    assert!(!editor.dragging());
    assert_eq!(degree(editor, &first), a + 2);
    assert_eq!(degree(editor, &last), b + 2);
    assert_eq!(editor.picks().len(), 2);

    // One undo for the whole gesture.
    harness.state_mut().editor.perform(Action::Undo);
    harness.run();
    let editor = &harness.state().editor;
    assert!(editor.doc().session().score() == &before);
    assert!(!editor.doc().session().can_undo());

    // A note that is not held is moved alone, and becomes the selection.
    let heads = noteheads(&harness.state().editor);
    let (held, other) = (heads[0], heads[1]);
    click_on(&mut harness, &held);
    let at = centre(&harness, &other);
    grab(&mut harness, at);
    move_to(&mut harness, at + vec2(0.0, zoom * 0.5));
    release(&mut harness, at + vec2(0.0, zoom * 0.5));
    let editor = &harness.state().editor;
    assert_eq!(
        degree(editor, &other),
        degree_of_before(&before, &other) - 1
    );
    assert_eq!(degree(editor, &held), degree_of_before(&before, &held));
    let [pick] = editor.picks() else {
        panic!("the dragged note is the selection")
    };
    assert_eq!(pick.source.id, other.source.id);
}

/// What `target` read as in `score`, which an edit has since changed.
fn degree_of_before(score: &otofu_model::Score, target: &Target) -> i32 {
    match score.note(target.source.id).unwrap().placement {
        NotePlacement::Pitched(pitch) => i32::from(pitch.octave) * 7 + pitch.step as i32,
        other => panic!("not a pitched note: {other:?}"),
    }
}

#[test]
fn escape_abandons_a_drag() {
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    let note = noteheads(&harness.state().editor)[0];
    let before = harness.state().editor.doc().session().score().clone();
    let zoom = harness.state().editor.zoom();
    let from = centre(&harness, &note);

    grab(&mut harness, from);
    move_to(&mut harness, from + vec2(0.0, -zoom));
    assert!(harness.state().editor.dragging());

    harness.key_press(egui::Key::Escape);
    harness.run();
    let editor = &harness.state().editor;
    assert!(!editor.dragging());
    assert_eq!(editor.drag_steps(), 0);
    assert!(editor.lifted().is_empty());

    // Moving on does not start it again, and the release neither drops nor
    // clicks.
    move_to(&mut harness, from + vec2(0.0, -2.0 * zoom));
    assert!(!harness.state().editor.dragging());
    release(&mut harness, from + vec2(0.0, -2.0 * zoom));
    let editor = &harness.state().editor;
    assert!(editor.doc().session().score() == &before);
    assert!(!editor.doc().session().can_undo());
    assert_eq!(editor.picks().len(), 1, "the grab selected the note");

    // The key that gives up a drag does not also leave entry mode.
    harness.state_mut().editor.perform(Action::Enter);
    grab(&mut harness, from);
    move_to(&mut harness, from + vec2(0.0, -zoom));
    assert!(harness.state().editor.dragging());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().editor.dragging());
    assert!(harness.state().editor.entering());
    release(&mut harness, from + vec2(0.0, -zoom));
    // The next one is for the mode.
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().editor.entering());
}

#[test]
fn the_context_menu_offers_only_what_applies() {
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    let note = noteheads(&harness.state().editor)[0];
    let all = [
        Msg::CtxDelete,
        Msg::CtxRest,
        Msg::CtxSharp,
        Msg::CtxFlat,
        Msg::CtxNatural,
        Msg::CtxQuarterTones,
        Msg::CtxDot,
        Msg::CtxStemFlip,
        Msg::CtxStemAuto,
        Msg::CtxNotehead,
    ];

    // Nothing applies to nothing: the menu holds File Info alone.
    let nowhere = screen(&harness, 4.0, 4.0);
    right_click(&mut harness, nowhere);
    for msg in all {
        assert!(!has_menu_item(&harness, tr(msg)));
    }
    menu_item(&harness, tr(Msg::MenuFileInfo));
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!has_menu_item(&harness, tr(Msg::MenuFileInfo)));

    // A right-click settles the selection on what is under it, and the menu
    // offers what a note takes.
    right_click_on(&mut harness, &note);
    assert_eq!(harness.state().editor.picks().len(), 1);
    for msg in all {
        menu_item(&harness, tr(msg));
    }
    menu_item(&harness, tr(Msg::MenuFileInfo));
    // A click elsewhere only closes it.
    let elsewhere = screen(&harness, 4.0, 4.0);
    click(&mut harness, elsewhere);
    assert!(!has_menu_item(&harness, tr(Msg::CtxDelete)));
    assert_eq!(harness.state().editor.picks().len(), 1);

    // A stem is a chord: no sign, no head.
    let stem = targets(&harness.state().editor)
        .into_iter()
        .find(|target| {
            target.role == MarkRole::Stem
                && matches!(
                    harness
                        .state()
                        .editor
                        .doc()
                        .session()
                        .read(target.source.id),
                    Some(Reading::Chord { .. })
                )
        })
        .expect("a chord has a stem");
    right_click_on(&mut harness, &stem);
    for msg in [
        Msg::CtxDelete,
        Msg::CtxRest,
        Msg::CtxDot,
        Msg::CtxStemFlip,
        Msg::CtxStemAuto,
    ] {
        menu_item(&harness, tr(msg));
    }
    for msg in [
        Msg::CtxSharp,
        Msg::CtxFlat,
        Msg::CtxNatural,
        Msg::CtxQuarterTones,
        Msg::CtxNotehead,
    ] {
        assert!(!has_menu_item(&harness, tr(msg)));
    }
    harness.key_press(egui::Key::Escape);
    harness.run();

    // A rest takes the two at the top and the dots, but nothing of a chord's.
    let rest = targets(&harness.state().editor)
        .into_iter()
        .find(|target| target.role == MarkRole::Rest)
        .expect("the score has a rest");
    right_click_on(&mut harness, &rest);
    menu_item(&harness, tr(Msg::CtxDelete));
    menu_item(&harness, tr(Msg::CtxRest));
    menu_item(&harness, tr(Msg::CtxDot));
    menu_item(&harness, tr(Msg::CtxDoubleDot));
    assert!(!has_menu_item(&harness, tr(Msg::CtxStemFlip)));
    harness.key_press(egui::Key::Escape);
    harness.run();

    // Over what is held, the menu keeps all of it: two notes stay two.
    let (first, last) = hold_two(&mut harness);
    right_click_on(&mut harness, &last);
    assert_eq!(harness.state().editor.picks().len(), 2);
    // And over a note that is not held, it replaces it.
    harness.key_press(egui::Key::Escape);
    harness.run();
    let third = noteheads(&harness.state().editor)[1];
    assert!(![first.source, last.source].contains(&third.source));
    right_click_on(&mut harness, &third);
    assert_eq!(harness.state().editor.picks().len(), 1);
    assert_eq!(harness.state().editor.picks()[0].source, third.source);
    harness.key_press(egui::Key::Escape);
    harness.run();
}

#[test]
fn playing_marks_menu_is_reached_in_a_low_window() {
    let Some(fonts) = fonts() else { return };
    for height in [800.0, 480.0] {
        let mut harness = piano(Theme::Light, &fonts);
        harness.set_size(vec2(WINDOW.x, height));
        harness.run();
        let note = noteheads(&harness.state().editor)[0];
        right_click_on(&mut harness, &note);
        let row =
            |harness: &Harness<'_, App>| menu_item(harness, tr(Msg::CtxMoreArticulations)).rect();
        // Where the menu is taller than the window, the wheel brings the row
        // into it.
        let below = row(&harness).bottom() - height;
        if below > 0.0 {
            let over = menu_item(&harness, tr(Msg::CtxDelete)).rect().center();
            harness.event(Event::PointerMoved(Pos2::new(over.x, height / 2.0)));
            harness.event(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -below - 40.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            });
            harness.run();
        }
        assert!(row(&harness).bottom() <= height, "{height}");
        menu_item(&harness, tr(Msg::CtxMoreArticulations)).hover();
        harness.run();
        // The first and the last row of the submenu.
        for msg in [Msg::ArticulationHarmonic, Msg::ArticulationUnstress] {
            let found = menu_item(&harness, tr(msg)).rect();
            assert!(
                found.top() >= 0.0 && found.bottom() <= height,
                "{height}: {msg:?} at {found:?}"
            );
        }
        menu_item(&harness, tr(Msg::ArticulationUnstress)).click();
        harness.run();
        let marked = harness.state().editor.marked().articulations;
        assert_eq!(marked, [otofu_model::Articulation::Unstress], "{height}");
    }
}

#[test]
fn quarter_menu_picture() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        let mut harness = piano(theme, &fonts);
        let note = noteheads(&harness.state().editor)[0];
        right_click_on(&mut harness, &note);
        menu_item(&harness, tr(Msg::CtxQuarterTones)).hover();
        harness.run();
        menu_item(&harness, tr(Msg::CtxFlatDown));
        harness.snapshot_or_create(format!("context_menu_quarter_{name}"));
        results.extend(harness.take_snapshot_results());
    }
}

#[test]
fn the_notehead_submenu_sets_every_held_head() {
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    let (first, last) = hold_two(&mut harness);
    let head = |harness: &Harness<'_, App>, target: &Target| match harness
        .state()
        .editor
        .doc()
        .session()
        .read(target.source.id)
    {
        Some(Reading::Note { head, .. }) => head,
        other => panic!("not a note: {other:?}"),
    };
    assert_eq!(head(&harness, &first), NoteheadShape::Normal);

    right_click_on(&mut harness, &last);
    menu_item(&harness, tr(Msg::CtxNotehead)).hover();
    harness.run();
    // The one the held notes have is the one that is ticked.
    let checked: Vec<_> = menu::context(&harness.state().editor)
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::Submenu(submenu) if matches!(submenu.kind, Kind::Plain(Msg::CtxNotehead)) => {
                Some(submenu)
            }
            _ => None,
        })
        .flat_map(|submenu| submenu.entries)
        .filter_map(|entry| match entry {
            Entry::Item(item) if item.checked == Some(true) => Some(item.action),
            _ => None,
        })
        .collect();
    assert_eq!(checked, [Action::Notehead(NoteheadShape::Normal)]);

    menu_item(&harness, tr(Msg::HeadDiamond)).click();
    harness.run();
    assert_eq!(head(&harness, &first), NoteheadShape::Diamond);
    assert_eq!(head(&harness, &last), NoteheadShape::Diamond);
    assert!(!has_menu_item(&harness, tr(Msg::CtxNotehead)));
    harness.state_mut().editor.perform(Action::Undo);
    harness.run();
    assert_eq!(head(&harness, &first), NoteheadShape::Normal);
    assert_eq!(head(&harness, &last), NoteheadShape::Normal);

    // The cycling action goes round the same list, a head at a time.
    harness.state_mut().editor.perform(Action::Head);
    assert_eq!(head(&harness, &first), NoteheadShape::X);
    harness.state_mut().editor.perform(Action::Head);
    assert_eq!(head(&harness, &last), NoteheadShape::CircleX);
}

#[test]
fn a_click_high_above_a_staff_enters_a_note_there() {
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    harness.state_mut().editor.perform(Action::Enter);
    harness.run();
    let staff = &harness.state().editor.doc().session().layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];
    // E6 over a treble staff, on the third ledger line.
    let at = screen(&harness, (bar.left + bar.right) / 2.0, staff.top - 3.0);
    click(&mut harness, at);

    let editor = &harness.state().editor;
    let entered = editor
        .picks()
        .first()
        .expect("a note was entered")
        .source
        .id;
    let pitch = editor
        .doc()
        .session()
        .score()
        .note(entered)
        .and_then(|note| note.pitch())
        .expect("a pitched note");
    assert_eq!((pitch.step, pitch.octave), (otofu_model::Step::E, 6));
}

#[test]
fn a_menu_that_is_open_takes_the_keys() {
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    let note = noteheads(&harness.state().editor)[0];
    harness.state_mut().editor.perform(Action::Enter);
    right_click_on(&mut harness, &note);
    menu_item(&harness, tr(Msg::CtxDelete));

    // Escape closes the menu and is spent on that.
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!has_menu_item(&harness, tr(Msg::CtxDelete)));
    assert!(harness.state().editor.entering());
}

#[test]
fn the_context_menu() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        let mut harness = piano(theme, &fonts);
        let heads = noteheads(&harness.state().editor);
        // The first C5, which the web's reference screenshot has selected.
        let note = heads
            .into_iter()
            .find(|target| {
                matches!(
                    harness.state().editor.doc().session().read(target.source.id),
                    Some(Reading::Note { placement: NotePlacement::Pitched(pitch), .. })
                        if pitch.step == otofu_model::Step::C && pitch.octave == 5
                )
            })
            .expect("the score has a C5");
        // A little off the head, as a hand would be.
        right_click_on(&mut harness, &note);
        harness.snapshot_or_create(format!("context_menu_{name}"));
        results.extend(harness.take_snapshot_results());

        menu_item(&harness, tr(Msg::CtxNotehead)).hover();
        harness.run();
        harness.snapshot_or_create(format!("context_menu_notehead_{name}"));
        results.extend(harness.take_snapshot_results());
    }
}

#[test]
fn a_menu_taller_than_the_window_scrolls() {
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    // The bottom line of the top staff, well clear of the notes. It selects the
    // bar, which has the longest menu there is.
    let at = {
        let editor = &harness.state().editor;
        let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
        let bar = &staff.measures[0];
        screen(
            &harness,
            bar.left + (bar.right - bar.left) * 0.75,
            staff.top + 4.0,
        )
    };
    right_click(&mut harness, at);
    assert!(harness.state().editor.holds_bars());
    let top = |harness: &Harness<'_, App>, msg| menu_item(harness, tr(msg)).rect().top();
    let bottom = |harness: &Harness<'_, App>, msg| menu_item(harness, tr(msg)).rect().bottom();
    assert!(top(&harness, Msg::CtxCut) >= 0.0);
    assert!(bottom(&harness, Msg::MenuFileInfo) > WINDOW.y);

    harness.event(Event::PointerMoved(Pos2::new(
        menu_item(&harness, tr(Msg::CtxPaste)).rect().center().x,
        WINDOW.y / 2.0,
    )));
    harness.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -WINDOW.y),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    harness.run();
    assert!(bottom(&harness, Msg::MenuFileInfo) <= WINDOW.y);

    // Closed and opened again, it starts at the top.
    harness.key_press(egui::Key::Escape);
    harness.run();
    right_click(&mut harness, at);
    assert!(top(&harness, Msg::CtxCut) >= 0.0);
}

/// Two bars of quarters on one staff, with a crescendo under the first two
/// notes and nothing held.
fn hairpinned(_fonts: &Fonts) -> Harness<'static, App> {
    let note = |step: &str, octave: u8| {
        format!(
            "<note><pitch><step>{step}</step><octave>{octave}</octave></pitch>\
             <duration>1</duration><type>quarter</type></note>"
        )
    };
    let first: String = ["C", "D", "E", "F"].map(|step| note(step, 5)).concat();
    let second: String = ["G", "A", "B", "G"].map(|step| note(step, 4)).concat();
    let score = format!(
        "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\">\
         <part-name>Flute</part-name></score-part></part-list><part id=\"P1\">\
         <measure number=\"1\"><attributes><divisions>1</divisions>\
         <time><beats>4</beats><beat-type>4</beat-type></time>\
         <clef><sign>G</sign><line>2</line></clef></attributes>{first}</measure>\
         <measure number=\"2\">{second}</measure></part></score-partwise>"
    );
    // Tests run side by side, so each opens a file of its own.
    let path = std::env::temp_dir().join(format!(
        "otofu-app-line-end-{}-{:?}.musicxml",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::write(&path, score).unwrap();
    let mut harness = piano(Theme::Light, _fonts);
    harness.state_mut().open_path(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    harness.run();

    let heads = noteheads(&harness.state().editor);
    let state = harness.state_mut();
    let first = heads[0].rect;
    state.editor.click(
        otofu_drawlist::Point::new(
            (first.left + first.right) / 2.0,
            (first.top + first.bottom) / 2.0,
        ),
        false,
        false,
    );
    let next = heads[1].rect;
    state.editor.click(
        otofu_drawlist::Point::new(
            (next.left + next.right) / 2.0,
            (next.top + next.bottom) / 2.0,
        ),
        true,
        false,
    );
    state.editor.perform(Action::Crescendo);
    state.editor.perform(Action::Deselect);
    state.page.invalidate();
    harness.run();
    harness
}

/// The box around the page's hairpin, or `None` where it has none.
fn hairpin(editor: &Editor) -> Option<Rect> {
    targets(editor)
        .into_iter()
        .filter(|target| target.role == MarkRole::Hairpin)
        .map(|target| target.rect)
        .reduce(|a, b| {
            Rect::new(
                a.left.min(b.left),
                a.top.min(b.top),
                a.right.max(b.right),
                a.bottom.max(b.bottom),
            )
        })
}

/// Where the hairpin's right end is on the screen, and the point level with it
/// over the note `nth` of the page.
fn hairpin_end_and_over(harness: &Harness<'_, App>, nth: usize) -> (Pos2, Pos2) {
    let editor = &harness.state().editor;
    let line = hairpin(editor).expect("the hairpin is drawn");
    let y = (line.top + line.bottom) / 2.0;
    let note = noteheads(editor)[nth].rect;
    (
        screen(harness, line.right - 0.1, y),
        screen(harness, (note.left + note.right) / 2.0, y),
    )
}

#[test]
fn line_end_drag_is_one_undo_and_selects_the_line() {
    let Some(fonts) = fonts() else { return };
    let mut harness = hairpinned(&fonts);
    let before = harness.state().editor.doc().session().score().clone();
    let was = hairpin(&harness.state().editor).unwrap();
    let (end, to) = hairpin_end_and_over(&harness, 5);

    move_to(&mut harness, end);
    assert_eq!(
        harness.output().platform_output.cursor_icon,
        egui::CursorIcon::ResizeHorizontal
    );
    grab(&mut harness, end);
    move_to(&mut harness, to);
    let state = harness.state();
    assert!(state.editor.dragging(), "the end was taken hold of");
    assert!(state.editor.end_stop().is_some());
    assert!(state.page.painted_stop().is_some());
    assert!(state.editor.lifted().is_empty());
    assert!(state.editor.doc().session().score() == &before);

    release(&mut harness, to);
    let state = harness.state();
    assert!(!state.editor.dragging());
    assert!(state.page.painted_stop().is_none());
    let [pick] = state.editor.picks() else {
        panic!("the line is the selection: {:?}", state.editor.picks())
    };
    assert_eq!(pick.role, MarkRole::Hairpin);
    let moved = hairpin(&state.editor).unwrap();
    assert!(moved.right > noteheads(&state.editor)[4].rect.left);
    assert!(moved.right > was.right);

    harness.state_mut().editor.perform(Action::Undo);
    assert!(harness.state().editor.doc().session().score() == &before);
    harness.state_mut().editor.perform(Action::Redo);
    // What is selected is the line, as Delete shows.
    harness.state_mut().editor.perform(Action::Delete);
    assert!(hairpin(&harness.state().editor).is_none());
}

#[test]
fn line_end_drag_is_given_up_by_escape() {
    let Some(fonts) = fonts() else { return };
    let mut harness = hairpinned(&fonts);
    let before = harness.state().editor.doc().session().score().clone();
    let (end, to) = hairpin_end_and_over(&harness, 5);
    harness.state_mut().editor.perform(Action::Enter);

    grab(&mut harness, end);
    move_to(&mut harness, to);
    assert!(harness.state().editor.dragging());
    harness.key_press(egui::Key::Escape);
    harness.run();
    let state = harness.state();
    assert!(!state.editor.dragging());
    assert!(state.editor.entering(), "the key was the drag's");
    assert!(state.editor.end_stop().is_none());
    assert!(state.page.painted_stop().is_none());

    // Moving on does not start it again, and the release neither drops nor
    // enters a note.
    let on = to + vec2(20.0, 0.0);
    move_to(&mut harness, on);
    assert!(!harness.state().editor.dragging());
    release(&mut harness, on);
    let editor = &harness.state().editor;
    assert!(editor.doc().session().score() == &before);

    // Dropped where it was taken up, it is no step either: the one to undo is
    // still the crescendo.
    grab(&mut harness, end);
    move_to(&mut harness, to);
    move_to(&mut harness, end);
    release(&mut harness, end);
    let editor = &harness.state().editor;
    assert!(editor.doc().session().score() == &before);
    harness.state_mut().editor.perform(Action::Undo);
    assert!(hairpin(&harness.state().editor).is_none());
}

#[test]
fn line_end_press_in_the_middle_still_sweeps() {
    let Some(fonts) = fonts() else { return };
    let mut harness = hairpinned(&fonts);
    let before = harness.state().editor.doc().session().score().clone();
    let line = hairpin(&harness.state().editor).unwrap();
    let middle = otofu_drawlist::Point::new(
        (line.left + line.right) / 2.0,
        (line.top + line.bottom) / 2.0,
    );
    // The press is on the line's ink, away from its ends.
    harness.state_mut().editor.click(middle, false, false);
    assert_eq!(harness.state().editor.picks()[0].role, MarkRole::Hairpin);
    harness.state_mut().editor.perform(Action::Deselect);
    let from = screen(&harness, middle.x, middle.y);
    let last = noteheads(&harness.state().editor)[3].rect;
    let to = screen(&harness, last.right + 1.0, last.top - 5.0);

    grab(&mut harness, from);
    move_to(&mut harness, to);
    assert!(!harness.state().editor.dragging());
    assert!(harness.state().page.painted_stop().is_none());
    release(&mut harness, to);
    let editor = &harness.state().editor;
    assert!(editor.doc().session().score() == &before);
    assert!(
        editor
            .picks()
            .iter()
            .any(|pick| pick.role == MarkRole::Notehead),
        "the box gathered notes"
    );
}

#[test]
fn line_end_drag_survives_a_second_button() {
    let Some(fonts) = fonts() else { return };
    let mut harness = hairpinned(&fonts);
    let was = hairpin(&harness.state().editor).unwrap();
    let (end, to) = hairpin_end_and_over(&harness, 5);

    grab(&mut harness, end);
    move_to(&mut harness, to);
    right_click(&mut harness, to);
    release(&mut harness, to);
    let state = harness.state();
    assert!(!state.editor.dragging());
    assert!(state.page.painted_stop().is_none());
    assert!(hairpin(&state.editor).unwrap().right > was.right + 1.0);

    // A note's drag is dropped the same way, once the menu is out of the way.
    harness.key_press(egui::Key::Escape);
    harness.run();
    let state = harness.state();
    let before = state.editor.doc().session().score().clone();
    let zoom = state.editor.zoom();
    let note = centre(&harness, &noteheads(&harness.state().editor)[6]);
    let up = note + vec2(0.0, -zoom);
    grab(&mut harness, note);
    move_to(&mut harness, up);
    assert!(harness.state().editor.dragging());
    right_click(&mut harness, up);
    release(&mut harness, up);
    let editor = &harness.state().editor;
    assert!(!editor.dragging());
    assert!(editor.lifted().is_empty());
    assert!(editor.doc().session().score() != &before);
}
