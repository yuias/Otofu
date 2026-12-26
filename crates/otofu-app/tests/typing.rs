//! The rules of typing over a piece of text, driven through the editor with no
//! window: what opens it, what a commit sends and what leaves the score alone.

use otofu_app::{
    actions::Action,
    assets::Fonts,
    doc::Doc,
    editor::{Editor, drawn},
    i18n::{Locale, Msg, tr},
    menu::{self, Entry},
};
use otofu_drawlist::{Point, Rect, TextAlign};
use otofu_engrave::{Target, layout::MarkRole};
use otofu_model::{Beats, Command, Direction, DirectionKind, Enclosure, Event, ScoreInfo};
use otofu_session::NewDocument;

/// A blank score with the title "Before" over its first system.
fn titled() -> Option<Editor> {
    let Ok(fonts) = Fonts::load() else {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
        return None;
    };
    Locale::En.set();
    let mut editor = Editor::new(Doc::new_blank(&NewDocument::default(), &fonts));
    let mut info = editor.doc().session().info().clone();
    info.title = Some("Before".to_owned());
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetInfo { info }])
        .expect("a title can be set");
    editor.settle(&changed);
    Some(editor)
}

fn everything(editor: &Editor) -> Vec<Target> {
    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    editor.doc().session().within(0, whole)
}

fn centre(target: &Target) -> Point {
    Point::new(
        (target.rect.left + target.rect.right) / 2.0,
        (target.rect.top + target.rect.bottom) / 2.0,
    )
}

/// Where the title is drawn.
fn title(editor: &Editor) -> Target {
    everything(editor)
        .into_iter()
        .find(|target| target.role == MarkRole::Heading && target.source.nth == ScoreInfo::TITLE)
        .expect("the title is drawn")
}

fn title_text(editor: &Editor) -> Option<String> {
    let info = editor.doc().session().info();
    info.title.clone()
}

/// Whether a single undo takes the title away and leaves nothing to undo after
/// it, which is what an edit that put nothing in the history looks like.
fn history_holds_only_the_title(editor: &mut Editor) -> bool {
    let session = editor.doc_mut().session_mut();
    session.undo().expect("the title can be undone");
    session.info().title.is_none() && !session.can_undo()
}

#[test]
fn double_click_on_a_title_opens_it() {
    let Some(mut editor) = titled() else { return };
    let target = title(&editor);
    let at = centre(&target);

    // Nothing is typed over where there is no text.
    editor.open_text(Point::new(4.0, 4.0));
    assert!(editor.typing().is_none());
    let staff = everything(&editor)
        .into_iter()
        .find(|target| target.role == MarkRole::StaffLine)
        .expect("the staff is drawn");
    editor.open_text(centre(&staff));
    assert!(editor.typing().is_none());

    editor.open_text(at);
    let typing = editor.typing().expect("the title opened");
    assert_eq!(typing.source, target.source);
    assert_eq!(typing.source.id, editor.doc().session().info().id);
    assert_eq!(typing.role, MarkRole::Heading);
    assert_eq!(typing.text, "Before");
    // A title is centred on its own middle, and what it stands over is the
    // box the engraver cleared for it.
    assert_eq!(typing.align, TextAlign::Center);
    assert!(typing.size > 0.0);
    assert!(!typing.font.family.is_empty());
    let (width, height) = (
        typing.rect.right - typing.rect.left,
        typing.rect.bottom - typing.rect.top,
    );
    assert!(width > 0.0 && height > 0.0);
    assert!((typing.rect.left + width / 2.0 - at.x).abs() < 0.5);
    assert!(typing.rect.top <= at.y && at.y <= typing.rect.bottom);
    // The ink under the field is not drawn, and the selection gives way.
    assert_eq!(editor.muted(), Some(drawn(target.source)));
    assert!(editor.picks().is_empty());
    assert_eq!(
        editor.status(),
        tr(Msg::StatusTyping).replace("{role}", "heading")
    );

    // Entering notes is not a mode in which a click opens text.
    editor.abandon_text();
    editor.perform(Action::Enter);
    editor.open_text(at);
    assert!(editor.typing().is_none());
}

#[test]
fn edit_text_is_offered_over_text_only() {
    let Some(mut editor) = titled() else { return };
    let offers = |editor: &Editor| {
        menu::context(editor)
            .iter()
            .any(|entry| matches!(entry, Entry::Item(item) if item.action == Action::EditText))
    };

    editor.context(Point::new(4.0, 4.0));
    assert!(!editor.can_edit_text());
    assert!(!offers(&editor));

    let staff = everything(&editor)
        .into_iter()
        .find(|target| target.role == MarkRole::StaffLine)
        .expect("the staff is drawn");
    editor.context(centre(&staff));
    assert!(!offers(&editor));

    let at = centre(&title(&editor));
    editor.context(at);
    assert!(offers(&editor));
    // The menu is worked out again every frame it is open, and a held pick
    // does not take the gate away.
    editor.context(at);
    assert!(offers(&editor));

    // Choosing it opens what a double-click there would.
    editor.perform(Action::EditText);
    let typing = editor.typing().expect("Edit Text opened the title");
    assert_eq!(typing.text, "Before");
    assert_eq!(typing.role, MarkRole::Heading);

    // While entering notes a click places one rather than opening text.
    editor.abandon_text();
    editor.perform(Action::Enter);
    editor.context(at);
    assert!(!offers(&editor));
}

#[test]
fn an_unchanged_text_applies_nothing() {
    let Some(mut editor) = titled() else { return };
    editor.take_redraw();
    editor.open_text(centre(&title(&editor)));
    assert!(editor.typing().is_some());

    editor.commit_text();
    assert!(editor.typing().is_none());
    assert_eq!(editor.muted(), None);
    assert_eq!(title_text(&editor).as_deref(), Some("Before"));
    assert!(!editor.take_redraw(), "nothing changed on the page");
    assert!(history_holds_only_the_title(&mut editor));
}

#[test]
fn retyping_a_title_replaces_it_in_one_step() {
    let Some(mut editor) = titled() else { return };
    editor.take_redraw();
    editor.open_text(centre(&title(&editor)));
    editor.typing_mut().unwrap().text = "After".to_owned();

    editor.commit_text();
    assert!(editor.typing().is_none());
    assert_eq!(title_text(&editor).as_deref(), Some("After"));
    assert!(editor.take_redraw());
    assert!(editor.picks().is_empty());
    assert_eq!(
        editor.status(),
        tr(Msg::StatusRetyped).replace("{text}", "After")
    );
    // One undo puts it back.
    editor.doc_mut().session_mut().undo().expect("undoable");
    assert_eq!(title_text(&editor).as_deref(), Some("Before"));
}

#[test]
fn emptying_a_title_clears_it() {
    let Some(mut editor) = titled() else { return };
    editor.take_redraw();
    let drawn_before = everything(&editor)
        .iter()
        .filter(|target| target.role == MarkRole::Heading)
        .count();
    editor.open_text(centre(&title(&editor)));
    editor.typing_mut().unwrap().text.clear();

    editor.commit_text();
    assert!(editor.typing().is_none());
    assert_eq!(title_text(&editor), None);
    assert!(editor.take_redraw());
    assert_eq!(editor.status(), tr(Msg::StatusCleared));
    // An empty credit is no credit: nothing is left on the page for it.
    let drawn_after = everything(&editor)
        .iter()
        .filter(|target| target.role == MarkRole::Heading)
        .count();
    assert!(drawn_after < drawn_before);
    editor.doc_mut().session_mut().undo().expect("undoable");
    assert_eq!(title_text(&editor).as_deref(), Some("Before"));
}

#[test]
fn abandoning_leaves_the_text_as_it_was() {
    let Some(mut editor) = titled() else { return };
    editor.take_redraw();
    editor.open_text(centre(&title(&editor)));
    editor.typing_mut().unwrap().text = "Never kept".to_owned();

    editor.abandon_text();
    assert!(editor.typing().is_none());
    // The ink is drawn again, and nothing reached the score or its history.
    assert_eq!(editor.muted(), None);
    assert_eq!(title_text(&editor).as_deref(), Some("Before"));
    assert!(!editor.take_redraw());
    assert!(history_holds_only_the_title(&mut editor));
}

#[test]
fn a_rehearsal_mark_is_retyped_in_place() {
    let Some(mut editor) = titled() else { return };
    let mark = |text: &str| DirectionKind::Rehearsal {
        text: text.to_owned(),
        enclosure: Enclosure::Rectangle,
    };
    let first = |editor: &Editor| {
        let score = editor.doc().session().score();
        score.parts[0].staves[0].measures[0].voices[0].events[0].clone()
    };
    let event = match first(&editor) {
        Event::Chord(chord) => chord.id,
        Event::Rest(rest) => rest.id,
    };
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetDirections {
            event,
            directions: vec![Direction {
                kind: mark("A"),
                placement: None,
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            }],
        }])
        .expect("a mark can be added");
    editor.settle(&changed);
    let target = everything(&editor)
        .into_iter()
        .find(|target| target.role == MarkRole::Direction)
        .expect("the mark is drawn");

    editor.open_text(centre(&target));
    let typing = editor.typing().expect("the mark opened");
    assert_eq!(typing.text, "A");
    assert_eq!(editor.muted(), Some(drawn(target.source)));
    editor.typing_mut().unwrap().text = "B".to_owned();
    editor.commit_text();

    assert_eq!(first(&editor).directions()[0].kind, mark("B"));
    // One undo puts the old letter back.
    editor.doc_mut().session_mut().undo().expect("undoable");
    assert_eq!(first(&editor).directions()[0].kind, mark("A"));
}
