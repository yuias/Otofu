//! Typing over a title in the window: where the field stands, and which keys
//! and input-method events end the edit.

mod ui_font;

use eframe::egui::{
    self, Event, ImeEvent, Key, Modifiers, PointerButton, Pos2, Theme, accesskit::Role, vec2,
};
use egui_kittest::{Harness, kittest::Queryable};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    doc::Doc,
    editor::Editor,
    i18n::{Locale, Msg},
    prefs::Prefs,
    style, typing,
};
use otofu_drawlist::{Point, Rect};
use otofu_engrave::{Target, layout::MarkRole};
use otofu_model::{Command, ScoreInfo};
use otofu_session::NewDocument;

const WINDOW: egui::Vec2 = vec2(1280.0, 800.0);

/// A window over a blank score with the title "Before", or `None` where the
/// fonts have not been fetched.
fn titled() -> Option<Harness<'static, App>> {
    let fonts = match Fonts::load() {
        Ok(fonts) if ui_font::ui_font().is_some() => fonts,
        _ => {
            eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
            return None;
        }
    };
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    Locale::En.set();
    let mut harness = Harness::builder()
        .with_size(WINDOW)
        .with_pixels_per_point(2.0)
        .with_theme(Theme::Light)
        // Each event is a frame of its own, and a double-click is two clicks
        // within a third of a second.
        .with_step_dt(0.05)
        .with_max_steps(20)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let mut editor = Editor::new(Doc::new_blank(&NewDocument::default(), &fonts));
            let mut info = editor.doc().session().info().clone();
            info.title = Some("Before".to_owned());
            let changed = editor
                .doc_mut()
                .session_mut()
                .apply(vec![Command::SetInfo { info }])
                .expect("a title can be set");
            editor.settle(&changed);
            let mut app = App::new(Fonts::load().expect("loaded above"), Prefs::default());
            app.editor = editor;
            app
        });
    harness.run();
    Some(harness)
}

fn title(harness: &Harness<'_, App>) -> Target {
    let editor = &harness.state().editor;
    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    editor
        .doc()
        .session()
        .within(0, whole)
        .into_iter()
        .find(|target| target.role == MarkRole::Heading && target.source.nth == ScoreInfo::TITLE)
        .expect("the title is drawn")
}

/// Where a point of the page, in staff spaces, is on the screen.
fn screen(harness: &Harness<'_, App>, at: Point) -> Pos2 {
    let sheet = harness.state().page.sheet().expect("the page was drawn");
    sheet.min + vec2(at.x, at.y) * harness.state().editor.zoom()
}

fn middle(target: &Target) -> Point {
    Point::new(
        (target.rect.left + target.rect.right) / 2.0,
        (target.rect.top + target.rect.bottom) / 2.0,
    )
}

fn press(harness: &Harness<'_, App>, at: Pos2, pressed: bool) {
    harness.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
}

fn key(harness: &Harness<'_, App>, key: Key, pressed: bool) {
    harness.event(Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
}

fn ime(harness: &Harness<'_, App>, event: ImeEvent) {
    harness.event(Event::Ime(event));
}

fn preedit(text: &str) -> ImeEvent {
    ImeEvent::Preedit {
        text: text.to_owned(),
        active_range_chars: None,
    }
}

/// Double-clicks the title and lets the field open.
fn open(harness: &mut Harness<'_, App>) {
    let at = screen(harness, middle(&title(harness)));
    harness.event(Event::PointerMoved(at));
    harness.run();
    for pressed in [true, false, true, false] {
        press(harness, at, pressed);
    }
    harness.run();
    assert!(
        harness.state().editor.typing().is_some(),
        "the title opened"
    );
}

fn typed(harness: &Harness<'_, App>) -> String {
    harness
        .state()
        .editor
        .typing()
        .expect("typing")
        .text
        .clone()
}

fn title_text(harness: &Harness<'_, App>) -> Option<String> {
    harness.state().editor.doc().session().info().title.clone()
}

#[test]
fn enter_while_composing_does_not_commit() {
    let Some(mut harness) = titled() else { return };
    open(&mut harness);
    assert!(
        harness.get_by_role(Role::TextInput).is_focused(),
        "the field takes the keyboard"
    );

    for step in ["お", "おん", "おんぷ", "音符"] {
        ime(&harness, preedit(step));
        harness.run();
    }
    // An input method that passes the Enter that confirms a candidate on
    // would otherwise end the edit with the word unfinished.
    key(&harness, Key::Enter, true);
    key(&harness, Key::Enter, false);
    harness.run();
    assert!(harness.state().editor.typing().is_some());
    assert!(harness.get_by_role(Role::TextInput).is_focused());

    ime(&harness, ImeEvent::Commit("音符".to_owned()));
    harness.run();
    assert_eq!(typed(&harness), "音符");
    // macOS sends only the release of the Enter that confirmed.
    key(&harness, Key::Enter, false);
    harness.run();
    assert!(harness.state().editor.typing().is_some());
    assert_eq!(title_text(&harness).as_deref(), Some("Before"));

    // The Enter after the word is the one that commits.
    key(&harness, Key::Enter, true);
    key(&harness, Key::Enter, false);
    harness.run();
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(title_text(&harness).as_deref(), Some("音符"));
}

#[test]
fn the_field_stands_over_the_ink() {
    let Some(mut harness) = titled() else { return };
    let ink = title(&harness);
    let was = middle(&ink);
    open(&mut harness);

    let editor = &harness.state().editor;
    let typing = editor.typing().expect("typing");
    // The ink is not drawn under the field.
    assert_eq!(editor.muted(), Some(otofu_app::editor::drawn(ink.source)));
    let zoom = editor.zoom();
    let cap = editor
        .doc()
        .text_fonts()
        .cap_height_in(Some(&typing.font.family))
        .expect("the title is set in a text face");
    let size = typing::font_size(typing, editor.doc().text_fonts(), zoom);
    assert!((size * cap - typing.size * zoom).abs() < 1e-3);

    let field = harness.get_by_role(Role::TextInput).rect();
    let at = screen(&harness, was);
    // Centred on the ink's middle, with its baseline: the field is a line of
    // its font tall, so it holds the ink's whole height.
    assert!((field.center().x - at.x).abs() < 2.0, "{field:?} vs {at:?}");
    let top = screen(&harness, Point::new(was.x, typing.rect.top));
    let baseline = screen(&harness, Point::new(was.x, typing.rect.top + typing.size));
    assert!(field.top() <= top.y && baseline.y <= field.bottom());
    // The text is set as large as the ink, not as small as a control.
    assert!(field.height() >= typing.size * zoom);
    // It starts selected whole, so typing replaces the title.
    harness.event(Event::Text("After".to_owned()));
    harness.run();
    assert_eq!(typed(&harness), "After");
}

#[test]
fn losing_focus_commits() {
    let Some(mut harness) = titled() else { return };
    open(&mut harness);
    harness.event(Event::Text("After".to_owned()));
    harness.run();
    assert_eq!(title_text(&harness).as_deref(), Some("Before"));

    // A press on the empty paper takes the focus away.
    let away = screen(&harness, Point::new(4.0, 4.0));
    harness.event(Event::PointerMoved(away));
    press(&harness, away, true);
    press(&harness, away, false);
    harness.run();
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(title_text(&harness).as_deref(), Some("After"));
    assert_eq!(
        harness.state().editor.status(),
        otofu_app::i18n::trf(Msg::StatusRetyped, &[("text", "After")])
    );
}

#[test]
fn escape_abandons_and_enter_commits() {
    let Some(mut harness) = titled() else { return };
    open(&mut harness);
    harness.event(Event::Text("Never kept".to_owned()));
    harness.run();
    key(&harness, Key::Escape, true);
    key(&harness, Key::Escape, false);
    harness.run();
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(title_text(&harness).as_deref(), Some("Before"));
    assert_eq!(harness.state().editor.muted(), None);

    open(&mut harness);
    harness.event(Event::Text("After".to_owned()));
    harness.run();
    key(&harness, Key::Enter, true);
    key(&harness, Key::Enter, false);
    harness.run();
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(title_text(&harness).as_deref(), Some("After"));
}

#[test]
fn a_menu_action_commits_the_text_first() {
    let Some(mut harness) = titled() else { return };
    open(&mut harness);
    harness.event(Event::Text("After".to_owned()));
    harness.run();
    assert_eq!(title_text(&harness).as_deref(), Some("Before"));

    // Undo acts on the commit, so it brings back "Before" rather than
    // taking the title the score started with away.
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Undo);
    harness.run();
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(title_text(&harness).as_deref(), Some("Before"));
    assert!(harness.state().editor.doc().session().can_redo());

    // Save is asked for after the commit too.
    open(&mut harness);
    harness.event(Event::Text("Saved".to_owned()));
    harness.run();
    harness.state_mut().perform(&ctx, Action::Save);
    assert_eq!(title_text(&harness).as_deref(), Some("Saved"));
}
