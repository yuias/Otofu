//! The faint note where a click would enter one: when it shows and when it
//! goes, driven through the window as a user would.

mod ui_font;

use eframe::egui::{
    self, Event, Key, Modifiers, PointerButton, Pos2, Theme, TouchDeviceId, TouchId, TouchPhase,
};
use egui_kittest::Harness;
use otofu_app::{
    App, actions::Action, assets::Fonts, doc::Doc, editor::Editor, i18n::Locale, prefs::Prefs,
    style,
};
use otofu_drawlist::{DrawItem, Point};
use otofu_model::NoteValue;
use otofu_session::NewDocument;

fn harness() -> Option<Harness<'static, App>> {
    let (Ok(fonts), Some(ui_fonts)) = (Fonts::load(), ui_font::ui_font()) else {
        eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
        return None;
    };
    Locale::En.set();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_theme(Theme::Light)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let blank = Doc::new_blank(&NewDocument::default(), &Fonts::load().unwrap());
            let mut app = App::new(fonts, Prefs::default());
            app.editor = Editor::new(blank);
            app
        });
    harness.run();
    Some(harness)
}

/// Where the first bar's staff position `position` is on the screen, at
/// `across` of the bar's width.
fn at(harness: &Harness<'_, App>, across: f32, position: f32) -> Pos2 {
    let app = harness.state();
    let staff = &app.editor.doc().session().layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];
    let point = Point::new(
        bar.content_start + (bar.music_right - bar.content_start) * across,
        staff.top + 4.0 - position * 0.5,
    );
    let sheet = app.page.sheet().expect("the page was drawn");
    sheet.min + egui::vec2(point.x, point.y) * app.editor.zoom()
}

fn rest_on(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.event(Event::PointerMoved(at));
    harness.run();
}

fn painted(harness: &Harness<'_, App>) -> Option<Vec<DrawItem>> {
    harness.state().page.painted_preview().map(<[_]>::to_vec)
}

/// The characters of the music font among `items`.
fn glyphs(items: &[DrawItem]) -> Vec<u32> {
    items
        .iter()
        .filter_map(|item| match item {
            DrawItem::Glyph(glyph) => Some(u32::from(glyph.codepoint)),
            _ => None,
        })
        .collect()
}

fn perform(harness: &mut Harness<'_, App>, action: Action) {
    harness.state_mut().editor.perform(action);
    harness.run();
}

fn button(harness: &mut Harness<'_, App>, at: Pos2, button: PointerButton, pressed: bool) {
    harness.event(Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    });
    harness.run();
}

const BLACK_HEAD: u32 = 0xE0A4;
const HALF_HEAD: u32 = 0xE0A3;

#[test]
fn it_shows_only_while_a_click_would_enter() {
    let Some(mut harness) = harness() else { return };
    let low = at(&harness, 0.3, 2.0);
    rest_on(&mut harness, low);
    assert_eq!(painted(&harness), None, "not while selecting");

    perform(&mut harness, Action::Enter);
    let first = painted(&harness).expect("entry mode, over the staff");
    assert_eq!(glyphs(&first), [BLACK_HEAD]);

    // It follows the pointer, and the document is as it was.
    let higher = at(&harness, 0.3, 5.0);
    rest_on(&mut harness, higher);
    assert_ne!(painted(&harness), Some(first));
    assert_eq!(harness.state().editor.doc().session().revision(), 0);
    assert!(!harness.state().editor.doc().unsaved());

    // The value is changed by a key while the pointer rests.
    perform(&mut harness, Action::Value(NoteValue::Half));
    assert_eq!(
        glyphs(&painted(&harness).expect("still there")),
        [HALF_HEAD]
    );
    perform(&mut harness, Action::Value(NoteValue::Quarter));

    // Off the sheet, and off the window.
    let beside = harness.state().page.sheet().unwrap().min - egui::vec2(10.0, -200.0);
    rest_on(&mut harness, beside);
    assert_eq!(painted(&harness), None, "beside the page");
    rest_on(&mut harness, low);
    assert!(painted(&harness).is_some());
    harness.event(Event::PointerGone);
    harness.run();
    assert_eq!(painted(&harness), None, "the pointer has left");

    perform(&mut harness, Action::Select);
    rest_on(&mut harness, low);
    assert_eq!(painted(&harness), None, "back to selecting");
}

#[test]
fn shift_turns_it_into_a_head_beside_the_chord() {
    let Some(mut harness) = harness() else { return };
    perform(&mut harness, Action::Enter);
    let low = at(&harness, 0.05, 2.0);
    rest_on(&mut harness, low);
    button(&mut harness, low, PointerButton::Primary, true);
    assert_eq!(painted(&harness), None, "not while the button is down");
    button(&mut harness, low, PointerButton::Primary, false);
    assert!(painted(&harness).is_some(), "back once it is up");

    let note = harness.state().editor.doc().session().layout().pages[0].systems[0].staves[0]
        .measures[0]
        .columns[0]
        .x;
    let sheet = harness.state().page.sheet().unwrap();
    let high = at(&harness, 0.0, 7.0);
    let high = Pos2::new(sheet.min.x + note * harness.state().editor.zoom(), high.y);
    rest_on(&mut harness, high);
    let alone = painted(&harness).expect("a note to write over it");
    assert!(
        alone.iter().any(|item| matches!(item, DrawItem::Line(_))),
        "with a stem"
    );

    harness.event(Event::ModifiersChanged(Modifiers::SHIFT));
    harness.run();
    let joined = painted(&harness).expect("a head for the chord");
    assert_eq!(glyphs(&joined), [BLACK_HEAD]);
    assert!(
        !joined.iter().any(|item| matches!(item, DrawItem::Line(_))),
        "the head alone: {joined:?}"
    );

    // Shift-click refuses a second note on one line.
    rest_on(&mut harness, Pos2::new(high.x, low.y));
    assert_eq!(painted(&harness), None);
}

#[test]
fn typing_along_the_notes_takes_it_away() {
    let Some(mut harness) = harness() else { return };
    perform(&mut harness, Action::Enter);
    let low = at(&harness, 0.05, 2.0);
    rest_on(&mut harness, low);
    button(&mut harness, low, PointerButton::Primary, true);
    button(&mut harness, low, PointerButton::Primary, false);
    let other = at(&harness, 0.7, 5.0);
    rest_on(&mut harness, other);
    assert!(painted(&harness).is_some());
    perform(&mut harness, Action::Lyrics);
    assert!(
        harness.state().editor.typing().is_some(),
        "the field did not open"
    );
    rest_on(&mut harness, other);
    assert_eq!(painted(&harness), None);
}

#[test]
fn a_menu_a_dialog_and_a_finger_take_it_away() {
    let Some(mut harness) = harness() else { return };
    perform(&mut harness, Action::Enter);
    let low = at(&harness, 0.3, 2.0);
    rest_on(&mut harness, low);
    assert!(painted(&harness).is_some());

    button(&mut harness, low, PointerButton::Secondary, true);
    button(&mut harness, low, PointerButton::Secondary, false);
    assert_eq!(painted(&harness), None, "under the page menu");
    harness.key_press(Key::Escape);
    harness.run();
    rest_on(&mut harness, low + egui::vec2(0.0, 1.0));
    assert!(painted(&harness).is_some(), "the menu is closed");

    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::FileInfo);
    harness.run();
    rest_on(&mut harness, low);
    assert!(harness.state().dialog_open(), "the dialog did not open");
    assert_eq!(painted(&harness), None, "behind a dialog");
    harness.key_press(Key::Escape);
    harness.run();
    rest_on(&mut harness, low + egui::vec2(0.0, 1.0));
    assert!(painted(&harness).is_some(), "the dialog is closed");

    let touch = |phase| Event::Touch {
        device_id: TouchDeviceId(1),
        id: TouchId(1),
        phase,
        pos: low,
        force: None,
    };
    harness.event(touch(TouchPhase::Start));
    harness.event(Event::PointerMoved(low));
    harness.run();
    assert_eq!(painted(&harness), None, "under a finger");
    harness.event(touch(TouchPhase::End));
    harness.event(Event::PointerGone);
    harness.run();
    assert_eq!(painted(&harness), None, "after the finger lifted");
}
