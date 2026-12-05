//! The New Score, File Info and Export PDF dialogs, driven through the window.

mod reference;
mod ui_font;

use eframe::egui::{
    self, Event, ImeEvent, Key, Modifiers, Theme,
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
    dialogs::{
        new_score::{PAPERS, Wanted},
        pdf_export,
    },
    i18n::{Locale, Msg, tr},
    menu::{self, Entry},
    prefs::{PdfExport, Prefs},
    style,
};
use otofu_model::{Command, Instrument};
use otofu_session::NewDocument;
use reference::HarnessExt;

const WINDOW: egui::Vec2 = vec2(900.0, 640.0);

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

fn harness(theme: Theme, _fonts: &Fonts) -> Harness<'static, App> {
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

fn open(harness: &mut Harness<'_, App>, action: Action) {
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, action);
    harness.run();
}

/// The mouse and the dialog's own hover state out of the picture, for a snapshot.
fn settle(harness: &mut Harness<'_, App>) {
    harness.event(egui::Event::PointerGone);
    harness.run();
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
    if text.is_empty() {
        harness.key_press(Key::Backspace);
    } else {
        field(harness, name).type_text(text);
    }
    harness.run();
}

fn score_json(harness: &Harness<'_, App>) -> String {
    serde_json::to_string(harness.state().editor.doc().session().score()).unwrap()
}

/// Makes an edit that the document counts as unsaved.
fn edit(harness: &mut Harness<'_, App>) {
    let doc = harness.state_mut().editor.doc_mut();
    let info = doc.session().score().info.clone();
    doc.session_mut()
        .apply(vec![Command::SetInfo { info }])
        .unwrap();
}

#[test]
fn new_score_clamps_and_builds_the_document() {
    // What a typed number becomes, with no window.
    let mut wanted = Wanted::default();
    assert_eq!(wanted.settings(), NewDocument::default());
    for (beats, unit, measures, want) in [
        ("99", "0", "1000", (32, 1, 999)),
        ("-3", "100", "0", (1, 64, 1)),
        ("", "abc", "NaN", (1, 1, 1)),
        (" 6.6 ", "2.4", "12.5", (7, 2, 13)),
        ("3", "8", "16", (3, 8, 16)),
    ] {
        wanted.beats = beats.to_owned();
        wanted.unit = unit.to_owned();
        wanted.measures = measures.to_owned();
        let settings = wanted.settings();
        assert_eq!(
            (settings.time.0, settings.time.1, settings.measures),
            want,
            "{beats:?} / {unit:?}, {measures:?}"
        );
    }
    wanted.paper = PAPERS.iter().position(|paper| paper.0 == "Letter").unwrap();
    assert_eq!(wanted.settings().page.width_mm, 215.9);
    wanted.landscape = true;
    let page = wanted.settings().page;
    assert_eq!((page.width_mm, page.height_mm), (279.4, 215.9));

    // The same through the window: choices made in the dialog become the new
    // document.
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);
    assert!(harness.state().dialog_open());
    harness
        .get_by_role_and_label(Role::RadioButton, tr(Msg::InstrumentTreble))
        .click();
    harness.run();
    type_into(&mut harness, tr(Msg::NewBeats), "99");
    type_into(&mut harness, tr(Msg::NewUnit), "8");
    type_into(&mut harness, tr(Msg::NewMeasures), "12");
    harness
        .get_by_role_and_label(Role::ComboBox, tr(Msg::NewKey))
        .click();
    harness.run();
    // The list scrolls, and this is one of the rows in view when it opens.
    harness.get_by_label(tr(Msg::KeyFlats3)).click();
    harness.run();
    harness
        .get_by_role_and_label(Role::RadioButton, tr(Msg::NewLandscape))
        .click();
    harness.run();
    harness.get_by_label(tr(Msg::NewCreate)).click();
    harness.run();

    assert!(!harness.state().dialog_open());
    let wanted = NewDocument {
        instrument: Instrument::Treble,
        fifths: -3,
        time: (32, 8),
        measures: 12,
        page: NewDocument::default().page.landscape(),
    };
    assert!(
        score_json(&harness) == serde_json::to_string(&wanted.document().score).unwrap(),
        "the dialog's choices are not what the document was built from"
    );
    let options = harness.state().editor.doc().session().options();
    assert_eq!(options.page.size, wanted.page);
    assert!(!harness.state().editor.doc().unsaved());
}

#[test]
fn new_score_cancel_leaves_nothing() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    let before = score_json(&harness);

    open(&mut harness, Action::New);
    harness
        .get_by_role_and_label(Role::RadioButton, tr(Msg::InstrumentBass))
        .click();
    harness.run();
    type_into(&mut harness, tr(Msg::NewMeasures), "40");
    harness.get_by_label(tr(Msg::NewCancel)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(score_json(&harness), before);

    // The scrim's click and Escape cancel too.
    open(&mut harness, Action::New);
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(score_json(&harness), before);
    assert!(!harness.state().editor.doc().unsaved());
}

#[test]
fn new_score_asks_about_unsaved_changes_first() {
    let Some(fonts) = fonts() else { return };

    // Nothing to lose: the dialog opens at once.
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);
    assert!(harness.state().dialog_open() && !harness.state().asking());
    harness.get_by_label(tr(Msg::NewCancel)).click();
    harness.run();

    // Edits to lose: the prompt comes first, and Cancel ends it there.
    edit(&mut harness);
    open(&mut harness, Action::New);
    assert!(harness.state().asking() && !harness.state().dialog_open());
    harness.get_by_label(tr(Msg::AppUnsavedCancel)).click();
    harness.run();
    assert!(!harness.state().asking() && !harness.state().dialog_open());
    assert!(harness.state().editor.doc().unsaved());

    // Don't Save goes on to the dialog, and Create replaces the document.
    open(&mut harness, Action::New);
    harness.get_by_label(tr(Msg::AppUnsavedDontSave)).click();
    harness.run();
    assert!(harness.state().dialog_open() && !harness.state().asking());
    harness.get_by_label(tr(Msg::NewCreate)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert!(!harness.state().editor.doc().unsaved());
}

#[test]
fn new_score_list_closes_before_the_dialog_does() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);
    let paper = || tr(Msg::NewPaper);

    // Escape with a list open closes the list and keeps the dialog.
    harness
        .get_by_role_and_label(Role::ComboBox, paper())
        .click();
    harness.run();
    harness.get_by_label("JIS B5").click();
    harness.run();
    assert!(harness.state().dialog_open());
    assert_eq!(
        harness
            .get_by_role_and_label(Role::ComboBox, paper())
            .value()
            .as_deref(),
        Some("JIS B5")
    );
    harness
        .get_by_role_and_label(Role::ComboBox, paper())
        .click();
    harness.run();
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.state().dialog_open());
    assert!(harness.query_by_label("JIS B4").is_none());
}

#[test]
fn new_score_dialog_looks_right() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "new_score_light"),
        (Theme::Dark, "new_score_dark"),
    ] {
        let mut harness = harness(theme, &fonts);
        open(&mut harness, Action::New);
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

#[test]
fn page_layout_ok_is_one_undo() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    let before = harness
        .state()
        .editor
        .doc()
        .session()
        .view_options()
        .staff
        .space_mm;
    assert_eq!(before, 1.75);

    // OK with nothing changed is not an edit.
    open(&mut harness, Action::Layout);
    assert!(harness.state().dialog_open());
    harness.get_by_label(tr(Msg::LayoutOk)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    let doc = harness.state().editor.doc();
    assert!(!doc.session().can_undo());
    assert!(!doc.unsaved());

    open(&mut harness, Action::Layout);
    type_into(&mut harness, tr(Msg::LayoutStaff), "2.5");
    harness.get_by_label(tr(Msg::LayoutOk)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    let doc = harness.state().editor.doc();
    assert_eq!(doc.session().view_options().staff.space_mm, 2.5);
    assert!(doc.session().can_undo());
    assert!(doc.unsaved());

    harness.state_mut().editor.perform(Action::Undo);
    let doc = harness.state().editor.doc();
    assert_eq!(doc.session().view_options().staff.space_mm, 1.75);
    assert!(!doc.session().can_undo());
}

#[test]
fn file_info_ok_is_one_undo() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    assert!(!harness.state().editor.doc().session().can_undo());
    let before = harness.state().editor.doc().session().info().clone();
    assert!(before.title.is_none());

    open(&mut harness, Action::FileInfo);
    assert!(harness.state().dialog_open());
    // Typing starts in the title at once.
    assert!(field(&harness, tr(Msg::InfoTitle)).is_focused());
    type_into(&mut harness, tr(Msg::InfoTitle), "  Étude  ");
    type_into(&mut harness, tr(Msg::InfoComposer), "A. Writer");
    type_into(&mut harness, tr(Msg::InfoCopyright), "2026");
    harness.get_by_label(tr(Msg::InfoOk)).click();
    harness.run();
    assert!(!harness.state().dialog_open());

    // Trimmed, and all three at once.
    let info = harness.state().editor.doc().session().info().clone();
    assert_eq!(info.title.as_deref(), Some("Étude"));
    assert_eq!(info.composer.as_deref(), Some("A. Writer"));
    assert_eq!(info.copyright.as_deref(), Some("2026"));
    assert_eq!(info.id, before.id);
    assert!(harness.state().editor.doc().unsaved());

    // One undo takes every credit back.
    harness.state_mut().editor.perform(Action::Undo);
    let undone = harness.state().editor.doc().session().info().clone();
    assert!(undone.title.is_none() && undone.composer.is_none() && undone.copyright.is_none());
    assert!(!harness.state().editor.doc().session().can_undo());

    // The dialog reads the title block fresh: redo, then open it again.
    harness.state_mut().editor.perform(Action::Redo);
    open(&mut harness, Action::FileInfo);
    assert_eq!(
        field(&harness, tr(Msg::InfoTitle)).value().as_deref(),
        Some("Étude")
    );

    // OK with nothing changed, and Cancel, apply nothing.
    harness.get_by_label(tr(Msg::InfoOk)).click();
    harness.run();
    open(&mut harness, Action::FileInfo);
    type_into(&mut harness, tr(Msg::InfoTitle), "Another");
    harness.get_by_label(tr(Msg::InfoCancel)).click();
    harness.run();
    let held = harness.state().editor.doc().session().info().clone();
    assert_eq!(held.title.as_deref(), Some("Étude"));
    harness.state_mut().editor.perform(Action::Undo);
    assert!(!harness.state().editor.doc().session().can_undo());
    assert!(
        harness
            .state()
            .editor
            .doc()
            .session()
            .info()
            .title
            .is_none()
    );

    // Emptying a field clears the credit.
    harness.state_mut().editor.perform(Action::Redo);
    open(&mut harness, Action::FileInfo);
    type_into(&mut harness, tr(Msg::InfoTitle), "");
    harness.key_press(Key::Enter);
    harness.run();
    assert!(!harness.state().dialog_open());
    assert!(
        harness
            .state()
            .editor
            .doc()
            .session()
            .info()
            .title
            .is_none()
    );
}

#[test]
fn file_info_enter_while_composing_does_not_submit() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::FileInfo);
    type_into(&mut harness, tr(Msg::InfoTitle), "");
    harness.event(Event::Ime(ImeEvent::Preedit {
        text: "おんぷ".to_owned(),
        active_range_chars: None,
    }));
    harness.run();
    // An input method that passes on the Enter that picks a candidate.
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.state().dialog_open());

    harness.event(Event::Ime(ImeEvent::Commit("音符".to_owned())));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(
        harness
            .state()
            .editor
            .doc()
            .session()
            .info()
            .title
            .as_deref(),
        Some("音符")
    );
}

#[test]
fn file_info_is_the_last_item_of_the_context_menu() {
    let Some(fonts) = fonts() else { return };
    let harness = harness(Theme::Light, &fonts);
    let editor = &harness.state().editor;

    // Over nothing it is the whole menu, with no rule above it.
    let entries = menu::context(editor);
    assert!(matches!(
        entries.as_slice(),
        [Entry::Item(item)] if item.action == Action::FileInfo
    ));
    assert_eq!(Action::FileInfo.keys(true), ["⌘", "K"]);
}

#[test]
fn file_info_dialog_looks_right() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "file_info_light"),
        (Theme::Dark, "file_info_dark"),
    ] {
        let mut harness = harness(theme, &fonts);
        open(&mut harness, Action::FileInfo);
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

/// `pdf_export::show` alone in a window, with the answer it gave. Export in
/// the full window opens the native save panel, which a test cannot answer.
fn pdf_harness(
    theme: Theme,
    stored: PdfExport,
) -> Harness<'static, (pdf_export::Wanted, Option<pdf_export::Outcome>)> {
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    Locale::En.set();
    let mut harness = Harness::builder()
        .with_size(WINDOW)
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_ui_state(
            |ui, (wanted, answer)| {
                if let Some(outcome) = pdf_export::show(ui.ctx(), wanted) {
                    *answer = Some(outcome);
                }
            },
            (pdf_export::Wanted::new(&stored), None),
        );
    harness.run();
    harness
}

/// Whether the radio or checkbox called `name` is on.
fn is_on<S>(harness: &Harness<'_, S>, role: Role, name: &str) -> bool {
    harness
        .get_by_role_and_label(role, name)
        .accesskit_node()
        .toggled()
        == Some(Toggled::True)
}

#[test]
fn pdf_export_dialog() {
    let Some(_fonts) = fonts() else { return };

    let mut harness = pdf_harness(Theme::Light, PdfExport::default());
    assert!(is_on(&harness, Role::RadioButton, tr(Msg::PdfForPrint)));
    assert!(!is_on(&harness, Role::RadioButton, tr(Msg::PdfForScreen)));
    assert!(!is_on(&harness, Role::CheckBox, tr(Msg::PdfCropMarks)));
    harness
        .get_by_role_and_label(Role::RadioButton, tr(Msg::PdfForScreen))
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, tr(Msg::PdfBleed))
        .click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, tr(Msg::PdfBleed))
        .type_text("3");
    harness.run();
    harness
        .get_by_role_and_label(Role::CheckBox, tr(Msg::PdfCropMarks))
        .click();
    harness.run();
    harness.get_by_label(tr(Msg::PdfExport)).click();
    harness.run();
    assert_eq!(
        harness.state().1,
        Some(pdf_export::Outcome::Export(PdfExport {
            for_screen: true,
            bleed_mm: 3.0,
            crop_marks: true,
        }))
    );

    // A dialog opened on earlier choices shows them.
    let harness = pdf_harness(
        Theme::Light,
        PdfExport {
            for_screen: true,
            bleed_mm: 3.0,
            crop_marks: true,
        },
    );
    assert!(is_on(&harness, Role::RadioButton, tr(Msg::PdfForScreen)));
    assert!(is_on(&harness, Role::CheckBox, tr(Msg::PdfCropMarks)));

    let mut harness = pdf_harness(Theme::Light, PdfExport::default());
    harness
        .get_by_role_and_label(Role::CheckBox, tr(Msg::PdfCropMarks))
        .click();
    harness.run();
    harness.get_by_label(tr(Msg::PdfCancel)).click();
    harness.run();
    assert_eq!(harness.state().1, Some(pdf_export::Outcome::Cancel));
}

#[test]
fn pdf_export_opens_a_dialog_first() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    let before = harness.state().prefs.pdf;
    open(&mut harness, Action::ExportPdf);
    assert!(harness.state().dialog_open());
    harness
        .get_by_role_and_label(Role::CheckBox, tr(Msg::PdfCropMarks))
        .click();
    harness.run();
    harness.get_by_label(tr(Msg::PdfCancel)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(harness.state().prefs.pdf, before);
}

#[test]
fn pdf_export_dialog_looks_right() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "pdf_export_light"),
        (Theme::Dark, "pdf_export_dark"),
    ] {
        let mut harness = harness(theme, &fonts);
        open(&mut harness, Action::ExportPdf);
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}
