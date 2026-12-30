//! A document shows on its page, fitted to the window, under the top bar.
#![cfg(feature = "musicxml")]

mod reference;
mod ui_font;

use std::path::Path;

use eframe::egui::{self, Theme, vec2};
use egui_kittest::{
    Harness, SnapshotResults,
    kittest::{NodeT, Queryable},
};
use otofu_app::{
    App,
    assets::Fonts,
    doc::Doc,
    editor::{Editor, Fit, printed_size},
    i18n::{Locale, Msg, tr, trf},
    prefs::Prefs,
    style,
};
use otofu_drawlist::{DrawItem, Point};
use otofu_session::NewDocument;
use reference::HarnessExt;

/// The size the web editor's reference screenshots were taken at.
const WINDOW: egui::Vec2 = vec2(1280.0, 800.0);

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

fn harness(theme: Theme, _fonts: &Fonts, open: impl FnOnce(&mut App)) -> Harness<'static, App> {
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    let app_fonts = Fonts::load().expect("the fonts loaded above");
    Locale::En.set();
    Harness::builder()
        .with_size(WINDOW)
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let mut app = App::new(app_fonts, Prefs::default());
            open(&mut app);
            app
        })
}

/// What the window shows once the pointer has left it, so that no hover fill
/// or tooltip is in the image.
fn settle(harness: &mut Harness<'_, App>) {
    harness.event(egui::Event::PointerGone);
    harness.run();
}

#[test]
fn a_document_opens_fitted_to_width() {
    let Some(fonts) = fonts() else { return };
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/piano_two_staves.musicxml");
    let mut results = SnapshotResults::new();
    for (theme, name) in [(Theme::Light, "fitted_light"), (Theme::Dark, "fitted_dark")] {
        let mut harness = harness(theme, &fonts, |app| app.open_path(&path).unwrap());
        harness.run();

        let editor = &harness.state().editor;
        assert_eq!(editor.fit(), Some(Fit::Width));
        let page = editor.page().unwrap();
        let wanted = (WINDOW.x - 48.0 - 160.0) / (page.size.width_mm / page.staff_space_mm);
        assert_eq!(editor.zoom(), wanted.min(printed_size(page) * 2.0));
        harness.get_by_label(tr(Msg::BarZoom));

        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

#[test]
fn the_bar_pages_forward_and_back() {
    let Some(fonts) = fonts() else { return };
    let long = NewDocument {
        measures: 300,
        ..NewDocument::default()
    };
    let mut results = SnapshotResults::new();
    for (theme, name) in [(Theme::Light, "paged_light"), (Theme::Dark, "paged_dark")] {
        let blank = Doc::new_blank(&long, &Fonts::load().unwrap());
        let mut harness = harness(theme, &fonts, move |app| app.editor = Editor::new(blank));
        harness.run();
        let pages = harness.state().editor.doc().session().page_count();
        assert!(
            pages > 2,
            "the score stopped being long enough to prove this"
        );
        let at = |index: usize| {
            trf(
                Msg::BarPage,
                &[
                    ("index", &(index + 1).to_string()),
                    ("count", &pages.to_string()),
                ],
            )
        };

        harness.get_by_value(&at(0));
        assert!(
            harness
                .get_by_label(tr(Msg::BarPreviousPage))
                .accesskit_node()
                .is_disabled(),
            "there is no page before the first"
        );

        harness.get_by_label(tr(Msg::BarNextPage)).click();
        harness.run();
        assert_eq!(harness.state().editor.index(), 1);
        harness.get_by_value(&at(1));

        harness.get_by_label(tr(Msg::BarNextPage)).click();
        harness.run();
        harness.get_by_label(tr(Msg::BarPreviousPage)).click();
        harness.run();
        assert_eq!(harness.state().editor.index(), 1);

        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());

        harness.get_by_label(tr(Msg::BarPreviousPage)).click();
        harness.run();
        assert_eq!(harness.state().editor.index(), 0);

        // The last page has no next.
        for _ in 1..pages {
            harness.get_by_label(tr(Msg::BarNextPage)).click();
            harness.run();
        }
        assert_eq!(harness.state().editor.index(), pages - 1);
        assert!(
            harness
                .get_by_label(tr(Msg::BarNextPage))
                .accesskit_node()
                .is_disabled()
        );
    }
}

/// A SMuFL character in words is set from a face past the text fonts, which
/// the page and the field typed in both have to reach.
#[test]
fn words_with_music_characters_show_and_open_for_typing() {
    let Some(fonts) = fonts() else { return };
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/words_music_characters.musicxml");
    let mut harness = harness(Theme::Light, &fonts, |app| app.open_path(&path).unwrap());
    harness.run();

    let page = harness.state().editor.page().unwrap();
    let words = page
        .items
        .iter()
        .find_map(|item| match &item.draw {
            DrawItem::Text(run) if run.content.starts_with('\u{E1D5}') => {
                Some(Point::new(run.origin.x + 2.0, run.origin.y - 0.5))
            }
            _ => None,
        })
        .expect("the tempo typed with a note symbol");
    harness.state_mut().editor.double_click(words);
    harness.run_steps(3);
    assert!(harness.state().editor.typing().is_some());
}
