//! Showing the score or one part of it.
#![cfg(feature = "musicxml")]

use std::path::Path;

use otofu_app::{
    actions::Action,
    assets::Fonts,
    doc::{Doc, Opening},
    editor::{Editor, Effect},
};
use otofu_drawlist::{Point, Rect};
use otofu_engrave::layout::MarkRole;
use otofu_session::View;

fn fonts() -> Option<Fonts> {
    let fonts = Fonts::load().ok();
    if fonts.is_none() {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
    }
    fonts
}

/// The two-part score and its second part, the cello.
fn clarinet_and_cello(fonts: &Fonts) -> (Doc, View) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/clarinet.musicxml");
    let Opening::Ready(doc) = Doc::open_path(&path, fonts).unwrap() else {
        panic!("expected a document, got a MIDI file waiting for options");
    };
    let cello = View::Part(doc.session().part_views()[1].id);
    (doc, cello)
}

#[test]
fn showing_a_part_is_not_an_edit() {
    let Some(fonts) = fonts() else { return };
    let (mut doc, cello) = clarinet_and_cello(&fonts);

    assert!(doc.show_view(cello).is_some());
    assert!(!doc.unsaved());
    assert_eq!(doc.session().view(), cello);
    assert_eq!(doc.view_label(cello), "Cello");
}

#[test]
fn the_editor_shows_a_part_from_its_first_page_with_nothing_held() {
    let Some(fonts) = fonts() else { return };
    let (doc, cello) = clarinet_and_cello(&fonts);
    let mut editor = Editor::new(doc);

    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    let note = editor
        .doc()
        .session()
        .within(0, whole)
        .into_iter()
        .find(|target| target.role == MarkRole::Notehead)
        .expect("the first page has a note");
    editor.click(
        Point {
            x: (note.rect.left + note.rect.right) / 2.0,
            y: (note.rect.top + note.rect.bottom) / 2.0,
        },
        false,
        false,
    );
    assert!(!editor.picks().is_empty());

    assert_eq!(editor.perform(Action::ShowView(cello)), Effect::Redraw);
    assert_eq!(editor.index(), 0);
    assert!(editor.picks().is_empty());
    assert_eq!(editor.doc().session().view(), cello);
}
