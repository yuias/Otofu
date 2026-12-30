//! No edit is lost without a question, and a file from another version is
//! never replaced or read without saying so. The file dialogs themselves are
//! not driven: these tests go through what takes a path.

mod reference;
mod ui_font;

use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, SystemTime},
};

use eframe::egui::{self, Key, Theme, ViewportCommand, ViewportId, vec2};
use egui_kittest::{Harness, SnapshotResults, kittest::Queryable};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    i18n::{Locale, Msg, tr, trf},
    prefs::Prefs,
    recovery::Recovery,
    style,
};
use otofu_document::{Document, Origin, VERSION};
use otofu_model::Command;
use otofu_session::NewDocument;
use reference::HarnessExt;

const WINDOW: egui::Vec2 = vec2(900.0, 560.0);

/// A directory of its own, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("otofu-app-files-{}-{test}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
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

/// A blank score saved as `version`.
fn saved_as_version(version: u32) -> String {
    let mut value: serde_json::Value =
        serde_json::from_str(&NewDocument::default().document().to_json()).unwrap();
    value["version"] = version.into();
    value.to_string()
}

fn version_on_disk(path: &Path) -> u64 {
    let value: serde_json::Value =
        serde_json::from_str(&Document::file_text(&fs::read(path).unwrap()).unwrap()).unwrap();
    value["version"].as_u64().unwrap()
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

fn settle(harness: &mut Harness<'_, App>) {
    harness.event(egui::Event::PointerGone);
    harness.run();
}

/// Makes an edit that the document counts as unsaved.
fn edit(harness: &mut Harness<'_, App>) {
    let doc = harness.state_mut().editor.doc_mut();
    let info = doc.session().score().info.clone();
    doc.session_mut()
        .apply(vec![Command::SetInfo { info }])
        .unwrap();
}

/// Asks the window to close, as its close button does, and returns what the
/// app sent back for that one frame.
fn request_close(harness: &mut Harness<'_, App>) -> Vec<ViewportCommand> {
    harness
        .input_mut()
        .viewports
        .get_mut(&ViewportId::ROOT)
        .expect("the harness has a root viewport")
        .events
        .push(egui::ViewportEvent::Close);
    harness.step();
    let commands = commands(harness);
    harness.run();
    commands
}

fn commands(harness: &Harness<'_, App>) -> Vec<ViewportCommand> {
    harness.output().viewport_output[&ViewportId::ROOT]
        .commands
        .clone()
}

/// Clicks `label` and returns what the app sent in the frame of the click.
fn press(harness: &mut Harness<'_, App>, label: &str) -> Vec<ViewportCommand> {
    harness.get_by_label(label).click();
    harness.step();
    let sent = commands(harness);
    harness.run();
    sent
}

fn asked_to_close(commands: &[ViewportCommand]) -> bool {
    commands
        .iter()
        .any(|command| matches!(command, ViewportCommand::Close))
}

fn cancelled_close(commands: &[ViewportCommand]) -> bool {
    commands
        .iter()
        .any(|command| matches!(command, ViewportCommand::CancelClose))
}

#[test]
fn opening_a_newer_document_shows_the_notice() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("newer");
    let newer = dir.path("future.otofu");
    fs::write(&newer, saved_as_version(VERSION + 1)).unwrap();
    let current = dir.path("now.otofu");
    fs::write(&current, saved_as_version(VERSION)).unwrap();

    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "notice_newer_light"),
        (Theme::Dark, "notice_newer_dark"),
    ] {
        let mut harness = harness(theme, &fonts, |app| app.open_path(&newer).unwrap());
        harness.run();
        assert!(harness.state().asking());
        harness.get_by_label(tr(Msg::VersionNewerTitle));
        harness.get_by_label(tr(Msg::VersionNewerBody));
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());

        // The document is open as far as it could be read, and OK is all there
        // is to answer.
        assert_eq!(
            harness.state().editor.doc().origin(),
            Origin::Newer {
                version: VERSION + 1
            }
        );
        harness.get_by_label(tr(Msg::VersionOk)).click();
        harness.run();
        assert!(!harness.state().asking());
        assert!(harness.query_by_label(tr(Msg::VersionNewerTitle)).is_none());
    }

    // Escape is the way out too.
    let mut harness = harness(Theme::Light, &fonts, |app| app.open_path(&newer).unwrap());
    harness.run();
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!harness.state().asking());

    // A file of this version opens without a word.
    let mut harness = harness_for(&fonts, |app| app.open_path(&current).unwrap());
    harness.run();
    assert!(!harness.state().asking());
}

fn harness_for(fonts: &Fonts, open: impl FnOnce(&mut App)) -> Harness<'static, App> {
    harness(Theme::Light, fonts, open)
}

#[test]
#[ignore = "no format version comes before 1; remove this when VERSION is raised to 2"]
fn saving_an_older_document_asks_first() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("older");
    let path = dir.path("past.otofu");
    fs::write(&path, saved_as_version(VERSION - 1)).unwrap();

    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "notice_older_light"),
        (Theme::Dark, "notice_older_dark"),
    ] {
        fs::write(&path, saved_as_version(VERSION - 1)).unwrap();
        let mut harness = harness(theme, &fonts, |app| app.open_path(&path).unwrap());
        harness.run();
        // An older file is migrated without a word; the question comes with
        // the save.
        assert!(!harness.state().asking());

        let ctx = harness.ctx.clone();
        harness.state_mut().perform(&ctx, Action::Save);
        harness.run();
        harness.get_by_label(tr(Msg::VersionOlderTitle));
        harness.get_by_label(tr(Msg::VersionOlderBody));
        assert_eq!(version_on_disk(&path), u64::from(VERSION - 1));
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());

        // Cancel leaves the file as it was.
        harness.get_by_label(tr(Msg::VersionCancel)).click();
        harness.run();
        assert!(!harness.state().asking());
        assert_eq!(version_on_disk(&path), u64::from(VERSION - 1));
        assert!(harness.state().editor.doc().needs_older_confirmation());

        // Save writes this build's version, once: the next save does not ask.
        harness.state_mut().perform(&ctx, Action::Save);
        harness.run();
        harness.get_by_label(tr(Msg::VersionSave)).click();
        harness.run();
        assert!(!harness.state().asking());
        assert_eq!(version_on_disk(&path), u64::from(VERSION));
        let written =
            Document::open(&Document::file_text(&fs::read(&path).unwrap()).unwrap()).unwrap();
        assert_eq!(written.origin, Origin::Current);

        harness.state_mut().perform(&ctx, Action::Save);
        harness.run();
        assert!(!harness.state().asking());
        harness.get_by_label(&trf(Msg::StatusSaved, &[("name", "past.otofu")]));
    }
}

#[test]
fn closing_with_unsaved_changes_asks() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();

    // Nothing to lose: the window closes.
    let mut clean = harness_for(&fonts, |_| {});
    clean.run();
    let sent = request_close(&mut clean);
    assert!(!cancelled_close(&sent));
    assert!(!clean.state().asking());

    for (theme, name) in [
        (Theme::Light, "prompt_unsaved_light"),
        (Theme::Dark, "prompt_unsaved_dark"),
    ] {
        let mut harness = harness(theme, &fonts, |_| {});
        harness.run();
        edit(&mut harness);
        harness.run();
        assert!(harness.state().editor.doc().unsaved());

        let sent = request_close(&mut harness);
        assert!(cancelled_close(&sent), "the close must be held back");
        assert!(harness.state().asking());
        let doc_name = harness.state().editor.doc().name().to_owned();
        harness.get_by_label(&trf(Msg::AppUnsavedTitle, &[("name", &doc_name)]));
        harness.get_by_label(tr(Msg::AppUnsavedBody));
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());

        // A second request while the prompt is up leaves it as it is.
        let sent = request_close(&mut harness);
        assert!(cancelled_close(&sent) && !asked_to_close(&sent));
        harness.get_by_label(tr(Msg::AppUnsavedSave));
    }

    // Open and Import wait for the same answer. They have no file dialog to
    // reach while the document has edits.
    let mut harness = harness_for(&fonts, |_| {});
    harness.run();
    edit(&mut harness);
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Open);
    harness.run();
    assert!(harness.state().asking());
    harness.get_by_label(tr(Msg::AppUnsavedDontSave));
    harness.get_by_label(tr(Msg::AppUnsavedCancel)).click();
    harness.run();
    assert!(!harness.state().asking());
    harness.state_mut().perform(&ctx, Action::ImportMusicXml);
    harness.run();
    assert!(harness.state().asking());
}

#[test]
fn restore_prompt_looks_right() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("restore-prompt");
    let copies = dir.path("recovery");
    // A copy left by an Otofu that did not close; the harnesses below only
    // hold its lock while the prompt is up, so each theme sees it.
    let mut slot = Recovery::claim(&copies).unwrap();
    slot.write(&NewDocument::default().document().to_file(), "Sonata.otofu")
        .unwrap();
    drop(slot);

    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "prompt_recover_light"),
        (Theme::Dark, "prompt_recover_dark"),
    ] {
        let mut harness = harness(theme, &fonts, |app| app.attach_recovery(&copies));
        harness.run();
        assert!(harness.state().asking());
        harness.get_by_label(&trf(Msg::RecoverTitle, &[("name", "Sonata.otofu")]));
        harness.get_by_label(tr(Msg::RecoverBody));
        harness.get_by_label(tr(Msg::RecoverDiscard));
        harness.get_by_label(tr(Msg::RecoverRestore));
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

#[test]
fn dont_save_closes_and_cancel_stays() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("prompt");
    let path = dir.path("song.otofu");
    fs::write(&path, saved_as_version(VERSION)).unwrap();
    let before = fs::read_to_string(&path).unwrap();

    let mut harness = harness_for(&fonts, |app| app.open_path(&path).unwrap());
    harness.run();
    edit(&mut harness);
    request_close(&mut harness);

    // Cancel: the window stays, the edits stay, nothing is written.
    let sent = press(&mut harness, tr(Msg::AppUnsavedCancel));
    assert!(!asked_to_close(&sent));
    assert!(!harness.state().asking());
    assert!(harness.state().editor.doc().unsaved());
    assert_eq!(fs::read_to_string(&path).unwrap(), before);

    // Escape cancels as well.
    request_close(&mut harness);
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!harness.state().asking());

    // Don't Save: the window closes and the file is as it was. The close
    // request that follows is let through.
    request_close(&mut harness);
    let sent = press(&mut harness, tr(Msg::AppUnsavedDontSave));
    assert!(asked_to_close(&sent));
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    let sent = request_close(&mut harness);
    assert!(!cancelled_close(&sent));

    // Save: the file is written, then the window closes.
    let mut harness = harness_for(&fonts, |app| app.open_path(&path).unwrap());
    harness.run();
    edit(&mut harness);
    request_close(&mut harness);
    let sent = press(&mut harness, tr(Msg::AppUnsavedSave));
    assert!(asked_to_close(&sent));
    assert!(!harness.state().editor.doc().unsaved());
    assert_eq!(version_on_disk(&path), u64::from(VERSION));
}

#[test]
fn the_title_marks_unsaved_edits() {
    let Some(fonts) = fonts() else { return };
    let titled = |harness: &Harness<'_, App>| {
        commands(harness)
            .into_iter()
            .find_map(|command| match command {
                ViewportCommand::Title(title) => Some(title),
                _ => None,
            })
    };
    let mut harness = harness_for(&fonts, |_| {});
    harness.run();
    // The title is sent when it changes, not every frame.
    harness.step();
    assert_eq!(titled(&harness), None);

    edit(&mut harness);
    harness.step();
    assert_eq!(titled(&harness).as_deref(), Some("\u{2022} untitled.otofu"));

    let dir = Scratch::new("title");
    harness
        .state_mut()
        .editor
        .doc_mut()
        .save_to(&dir.path("a.otofu"))
        .unwrap();
    harness.step();
    assert_eq!(titled(&harness).as_deref(), Some("a.otofu"));
}

/// A score titled `title`, as another program would write it over a file.
fn titled(title: &str) -> Vec<u8> {
    let mut document = NewDocument::default().document();
    document.score.info.title = Some(title.to_owned());
    document.to_file()
}

fn title_on_disk(path: &Path) -> Option<String> {
    Document::open(&Document::file_text(&fs::read(path).unwrap()).unwrap())
        .unwrap()
        .document
        .score
        .info
        .title
}

/// An edit that titles the score `title`, so that a save can be told apart.
fn retitle(harness: &mut Harness<'_, App>, title: &str) {
    let doc = harness.state_mut().editor.doc_mut();
    let mut info = doc.session().score().info.clone();
    info.title = Some(title.to_owned());
    doc.session_mut()
        .apply(vec![Command::SetInfo { info }])
        .unwrap();
}

fn save(harness: &mut Harness<'_, App>, action: Action) {
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, action);
    harness.run();
}

/// A window on a fresh file at `path` titled "Opened", edited to "Mine".
fn edited_file(fonts: &Fonts, path: &Path) -> Harness<'static, App> {
    fs::write(path, titled("Opened")).unwrap();
    let mut harness = harness_for(fonts, |app| app.open_path(path).unwrap());
    harness.run();
    retitle(&mut harness, "Mine");
    harness.run();
    harness
}

/// What the save panel was asked to suggest, once for each time it was shown.
type Asked = Rc<RefCell<Vec<String>>>;

/// Answers the save panel with `answer`.
fn panel(harness: &mut Harness<'_, App>, answer: Option<PathBuf>) -> Asked {
    let asked = Asked::default();
    let record = asked.clone();
    harness.state_mut().set_save_panel(move |suggested| {
        record.borrow_mut().push(suggested.to_owned());
        answer.clone()
    });
    asked
}

/// The question about a file that changed under the app.
fn asks_about(harness: &Harness<'_, App>, name: &str) {
    assert!(harness.state().asking());
    harness.get_by_label(&trf(Msg::AppChangedTitle, &[("name", name)]));
    harness.get_by_label(tr(Msg::AppChangedBody));
}

#[test]
fn saving_over_a_changed_file_asks() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("changed");
    let path = dir.path("song.otofu");
    let mut results = SnapshotResults::new();

    for (theme, name) in [
        (Theme::Light, "prompt_changed_light"),
        (Theme::Dark, "prompt_changed_dark"),
    ] {
        fs::write(&path, titled("Opened")).unwrap();
        let mut harness = harness(theme, &fonts, |app| app.open_path(&path).unwrap());
        harness.run();
        retitle(&mut harness, "Mine");
        fs::write(&path, titled("Theirs")).unwrap();
        harness.run();
        // Nothing watches the file: the question waits for a save.
        assert!(!harness.state().asking());

        save(&mut harness, Action::Save);
        asks_about(&harness, "song.otofu");
        assert_eq!(title_on_disk(&path).as_deref(), Some("Theirs"));
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }

    // Cancel and Escape write nothing, and the next save asks again.
    let mut harness = edited_file(&fonts, &path);
    fs::write(&path, titled("Theirs")).unwrap();
    for cancel in [true, false] {
        save(&mut harness, Action::Save);
        asks_about(&harness, "song.otofu");
        if cancel {
            harness.get_by_label(tr(Msg::AppChangedCancel)).click();
        } else {
            harness.key_press(Key::Escape);
        }
        harness.run();
        assert!(!harness.state().asking());
        assert!(harness.state().editor.doc().unsaved());
        assert_eq!(title_on_disk(&path).as_deref(), Some("Theirs"));
    }

    // Replace writes over it, after which a save asks nothing.
    save(&mut harness, Action::Save);
    harness.get_by_label(tr(Msg::AppChangedReplace)).click();
    harness.run();
    assert!(!harness.state().asking());
    assert!(!harness.state().editor.doc().unsaved());
    assert_eq!(title_on_disk(&path).as_deref(), Some("Mine"));
    harness.get_by_label(&trf(Msg::StatusSaved, &[("name", "song.otofu")]));
    save(&mut harness, Action::Save);
    assert!(!harness.state().asking());

    // Save As leaves the changed file and moves the document to the other.
    let mut harness = edited_file(&fonts, &path);
    fs::write(&path, titled("Theirs")).unwrap();
    let other = dir.path("other.otofu");
    let asked = panel(&mut harness, Some(other.clone()));
    save(&mut harness, Action::Save);
    harness.get_by_label(tr(Msg::AppChangedSaveAs)).click();
    harness.run();
    assert!(!harness.state().asking());
    assert_eq!(*asked.borrow(), ["song.otofu"]);
    assert_eq!(title_on_disk(&path).as_deref(), Some("Theirs"));
    assert_eq!(title_on_disk(&other).as_deref(), Some("Mine"));
    assert_eq!(
        harness.state().editor.doc().save_target(),
        Some(other.as_path())
    );
    save(&mut harness, Action::Save);
    assert!(!harness.state().asking());

    // A document without edits asks too: a save would still replace the file.
    fs::write(&other, titled("Theirs")).unwrap();
    assert!(!harness.state().editor.doc().unsaved());
    save(&mut harness, Action::Save);
    asks_about(&harness, "other.otofu");
    assert_eq!(title_on_disk(&other).as_deref(), Some("Theirs"));
}

#[test]
fn the_contents_decide_not_the_time_or_size() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("contents");
    let path = dir.path("song.otofu");
    let touch = |time: SystemTime| {
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(time)
            .unwrap();
    };

    // Touched, or written again with the same contents: nothing to ask.
    let mut harness = edited_file(&fonts, &path);
    fs::write(&path, fs::read(&path).unwrap()).unwrap();
    touch(SystemTime::now() + Duration::from_secs(3600));
    save(&mut harness, Action::Save);
    assert!(!harness.state().asking());
    assert_eq!(title_on_disk(&path).as_deref(), Some("Mine"));

    // Changed with the size and time it had.
    let mut bytes = fs::read(&path).unwrap();
    let time = fs::metadata(&path).unwrap().modified().unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&path, &bytes).unwrap();
    touch(time);
    save(&mut harness, Action::Save);
    asks_about(&harness, "song.otofu");
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn saving_what_nothing_else_touched_asks_nothing() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("unchanged");
    let path = dir.path("song.otofu");

    let mut harness = edited_file(&fonts, &path);
    for title in ["Mine", "Again"] {
        retitle(&mut harness, title);
        save(&mut harness, Action::Save);
        assert!(!harness.state().asking());
        assert!(!harness.state().editor.doc().unsaved());
        assert_eq!(title_on_disk(&path).as_deref(), Some(title));
    }

    // A file that is gone is written.
    fs::remove_file(&path).unwrap();
    retitle(&mut harness, "Back");
    save(&mut harness, Action::Save);
    assert!(!harness.state().asking());
    assert_eq!(title_on_disk(&path).as_deref(), Some("Back"));
}

#[test]
fn save_as_leaves_the_question_to_the_panel() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("save-as");
    let path = dir.path("song.otofu");
    let other = dir.path("other.otofu");
    fs::write(&other, titled("Theirs")).unwrap();

    let mut harness = edited_file(&fonts, &path);
    panel(&mut harness, Some(other.clone()));
    save(&mut harness, Action::SaveAs);
    assert!(!harness.state().asking());
    assert_eq!(title_on_disk(&other).as_deref(), Some("Mine"));

    // The document's own file, picked in the panel, is one more file the panel
    // has asked about.
    fs::write(&other, titled("Theirs")).unwrap();
    retitle(&mut harness, "Again");
    save(&mut harness, Action::SaveAs);
    assert!(!harness.state().asking());
    assert_eq!(title_on_disk(&other).as_deref(), Some("Again"));
}

#[test]
fn closing_on_a_changed_file_asks_both_questions() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("closing-changed");
    let path = dir.path("song.otofu");
    let other = dir.path("other.otofu");

    let mut harness = edited_file(&fonts, &path);
    fs::write(&path, titled("Theirs")).unwrap();
    let save_on_close = |harness: &mut Harness<'_, App>| {
        let sent = request_close(harness);
        assert!(cancelled_close(&sent));
        let sent = press(harness, tr(Msg::AppUnsavedSave));
        assert!(!asked_to_close(&sent), "closed without the question");
        asks_about(harness, "song.otofu");
    };

    // Cancel stays, with the edits and the other program's file.
    save_on_close(&mut harness);
    let sent = press(&mut harness, tr(Msg::AppChangedCancel));
    assert!(!asked_to_close(&sent));
    assert!(!harness.state().asking());
    assert!(harness.state().editor.doc().unsaved());
    assert_eq!(title_on_disk(&path).as_deref(), Some("Theirs"));

    // So does declining the save panel.
    let asked = panel(&mut harness, None);
    save_on_close(&mut harness);
    let sent = press(&mut harness, tr(Msg::AppChangedSaveAs));
    assert!(!asked_to_close(&sent));
    assert_eq!(asked.borrow().len(), 1);
    assert!(harness.state().editor.doc().unsaved());

    // Replace writes, then closes.
    save_on_close(&mut harness);
    let sent = press(&mut harness, tr(Msg::AppChangedReplace));
    assert!(asked_to_close(&sent));
    assert_eq!(title_on_disk(&path).as_deref(), Some("Mine"));

    // Save As writes the other file, then closes.
    let mut harness = edited_file(&fonts, &path);
    fs::write(&path, titled("Theirs")).unwrap();
    panel(&mut harness, Some(other.clone()));
    save_on_close(&mut harness);
    let sent = press(&mut harness, tr(Msg::AppChangedSaveAs));
    assert!(asked_to_close(&sent));
    assert_eq!(title_on_disk(&path).as_deref(), Some("Theirs"));
    assert_eq!(title_on_disk(&other).as_deref(), Some("Mine"));

    // Opening another file waits the same way.
    let mut harness = edited_file(&fonts, &path);
    fs::write(&path, titled("Theirs")).unwrap();
    save(&mut harness, Action::Open);
    harness.get_by_label(tr(Msg::AppUnsavedSave)).click();
    harness.run();
    asks_about(&harness, "song.otofu");
    harness.get_by_label(tr(Msg::AppChangedCancel)).click();
    harness.run();
    assert!(!harness.state().asking());
    assert!(harness.state().editor.doc().unsaved());
}

#[test]
#[ignore = "no format version comes before 1; remove this when VERSION is raised to 2"]
fn an_older_file_that_changed_asks_about_both() {
    let Some(fonts) = fonts() else { return };
    let dir = Scratch::new("older-changed");
    let path = dir.path("past.otofu");
    fs::write(&path, saved_as_version(VERSION - 1)).unwrap();
    let mut harness = harness_for(&fonts, |app| app.open_path(&path).unwrap());
    harness.run();
    fs::write(&path, titled("Theirs")).unwrap();
    let other = dir.path("other.otofu");
    panel(&mut harness, Some(other.clone()));

    save(&mut harness, Action::Save);
    harness.get_by_label(tr(Msg::VersionSave)).click();
    harness.run();
    asks_about(&harness, "past.otofu");
    // The format was agreed to already.
    harness.get_by_label(tr(Msg::AppChangedSaveAs)).click();
    harness.run();
    assert!(!harness.state().asking());
    assert_eq!(version_on_disk(&other), u64::from(VERSION));
    assert_eq!(title_on_disk(&path).as_deref(), Some("Theirs"));
}
