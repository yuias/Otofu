//! Unsaved edits leave a copy that a later start offers back, and no copy
//! outlives the edits it holds. Each test keeps its copies in a directory of
//! its own, never the app's.

mod ui_font;

use std::{
    fs,
    path::{Path, PathBuf},
};

use eframe::egui::{self, Key, Theme, ViewportCommand, ViewportId, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    i18n::{Locale, Msg, tr, trf},
    prefs::Prefs,
    recovery::Recovery,
    style,
};
use otofu_model::Command;
use otofu_session::NewDocument;

/// A directory of its own, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "otofu-app-recovery-app-{}-{test}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The copies in the directory, by file name.
    fn copies(&self) -> Vec<String> {
        let mut copies: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .filter_map(|entry| {
                let path = entry.unwrap().path();
                if path.extension()? != "otofu" {
                    return None;
                }
                Some(path.file_name()?.to_str()?.to_owned())
            })
            .collect();
        copies.sort();
        copies
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A harness whose app keeps its copies in `dir`, or `None` with a notice
/// where the assets have not been fetched.
fn harness(dir: &Path) -> Option<Harness<'static, App>> {
    let fonts = match Fonts::load() {
        Ok(fonts) if ui_font::ui_font().is_some() => fonts,
        _ => {
            eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
            return None;
        }
    };
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    Locale::En.set();
    let dir = dir.to_owned();
    let mut harness = Harness::builder()
        .with_size(vec2(900.0, 560.0))
        .with_pixels_per_point(2.0)
        .with_theme(Theme::Light)
        .with_step_dt(0.25)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let mut app = App::new(fonts, Prefs::default());
            app.attach_recovery(&dir);
            app
        });
    harness.run();
    Some(harness)
}

/// An edit the document counts, titling the score `title`.
fn edit(harness: &mut Harness<'_, App>, title: &str) {
    let doc = harness.state_mut().editor.doc_mut();
    let mut info = doc.session().score().info.clone();
    info.title = Some(title.to_owned());
    doc.session_mut()
        .apply(vec![Command::SetInfo { info }])
        .unwrap();
}

/// What `edit` leaves, as a copy on disk would hold it.
fn edited_document(title: &str) -> Vec<u8> {
    let mut document = NewDocument::default().document();
    document.score.info.title = Some(title.to_owned());
    document.to_file()
}

/// Leaves a copy of an edited document under `name`, as an Otofu that did not
/// close would.
fn leave_copy(dir: &Path, name: &str) {
    let mut slot = Recovery::claim(dir).unwrap();
    slot.write(&edited_document("Left behind"), name).unwrap();
}

fn asked_to_close(harness: &Harness<'_, App>) -> bool {
    harness.output().viewport_output[&ViewportId::ROOT]
        .commands
        .iter()
        .any(|command| matches!(command, ViewportCommand::Close))
}

#[test]
fn an_unsaved_edit_leaves_a_copy_after_a_pause() {
    let scratch = Scratch::new("pause");
    let Some(mut harness) = harness(&scratch.0) else {
        return;
    };
    assert!(scratch.copies().is_empty());

    edit(&mut harness, "Sonata");
    // Each frame is a quarter of a second of input time: 1 s is short of the
    // 2 s of quiet.
    harness.run_steps(4);
    assert!(scratch.copies().is_empty(), "written before the pause");
    harness.run_steps(6);
    assert_eq!(scratch.copies().len(), 1, "no copy after the pause");

    // The copy is what a save would write.
    let copy = fs::read(scratch.0.join(&scratch.copies()[0])).unwrap();
    let kept = otofu_document::Document::open(&otofu_document::Document::file_text(&copy).unwrap())
        .unwrap();
    assert_eq!(kept.document.score.info.title.as_deref(), Some("Sonata"));

    harness
        .state_mut()
        .editor
        .doc_mut()
        .save_to(&scratch.path("saved.otofu"))
        .unwrap();
    harness.step();
    // Only the saved file is left.
    assert_eq!(scratch.copies(), ["saved.otofu"]);
}

#[test]
fn a_copy_left_behind_is_offered_and_restored() {
    let scratch = Scratch::new("restore");
    leave_copy(&scratch.0, "Sonata.otofu");
    let left_behind = scratch.copies();
    assert_eq!(left_behind.len(), 1);
    let Some(mut harness) = harness(&scratch.0) else {
        return;
    };
    harness.run();
    assert!(harness.state().asking());
    harness.get_by_label(&trf(Msg::RecoverTitle, &[("name", "Sonata.otofu")]));
    harness.get_by_label(tr(Msg::RecoverBody));

    harness.get_by_label(tr(Msg::RecoverRestore)).click();
    harness.run();
    assert!(!harness.state().asking());
    let doc = harness.state().editor.doc();
    assert!(doc.unsaved());
    assert_eq!(doc.name(), "Sonata.otofu");
    assert!(doc.save_target().is_none());
    assert_eq!(
        doc.session().score().info.title.as_deref(),
        Some("Left behind")
    );

    // The restored document has a copy of this process's, and the one it came
    // from is gone: a failed write would leave the old one in place.
    let kept = scratch.copies();
    assert_eq!(kept.len(), 1);
    assert_ne!(kept, left_behind, "the old copy was not replaced");
}

#[test]
fn a_restored_copy_is_saved_over_its_original() {
    let scratch = Scratch::new("over-original");
    leave_copy(&scratch.0, "Sonata.otofu");
    let original = scratch.path("Sonata.otofu");
    fs::write(&original, edited_document("Changed since")).unwrap();
    let Some(mut harness) = harness(&scratch.0) else {
        return;
    };
    harness.run();
    harness.get_by_label(tr(Msg::RecoverRestore)).click();
    harness.run();

    // A restored document has no file, so the save asks where to write, and
    // the panel is what asks about replacing the file picked.
    let answer = original.clone();
    harness
        .state_mut()
        .set_save_panel(move |_| Some(answer.clone()));
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Save);
    harness.run();
    assert!(!harness.state().asking());
    assert!(!harness.state().editor.doc().unsaved());
    assert_eq!(fs::read(&original).unwrap(), edited_document("Left behind"));

    // From here on the file is the document's own.
    harness.state_mut().perform(&ctx, Action::Save);
    harness.run();
    assert!(!harness.state().asking());
}

#[test]
fn discard_removes_the_copy_and_escape_keeps_it() {
    let scratch = Scratch::new("discard");
    leave_copy(&scratch.0, "Sonata.otofu");
    {
        let Some(mut harness) = harness(&scratch.0) else {
            return;
        };
        harness.run();
        harness.get_by_label(tr(Msg::RecoverDiscard)).click();
        harness.run();
        assert!(!harness.state().asking());
        assert!(scratch.copies().is_empty());
    }

    leave_copy(&scratch.0, "Sonata.otofu");
    {
        let Some(mut harness) = harness(&scratch.0) else {
            return;
        };
        harness.run();
        assert!(harness.state().asking());
        harness.key_press(Key::Escape);
        harness.run();
        assert!(!harness.state().asking());
        assert!(!harness.state().editor.doc().unsaved());
    }
    // The harness is gone; the copy is left for the next start, with its name.
    assert_eq!(scratch.copies().len(), 1);
    let stem = scratch.copies()[0].trim_end_matches(".otofu").to_owned();
    assert_eq!(
        fs::read_to_string(scratch.path(&format!("{stem}.name"))).unwrap(),
        "Sonata.otofu"
    );
}

#[test]
fn closing_without_saving_removes_the_copy() {
    let scratch = Scratch::new("close");
    let Some(mut harness) = harness(&scratch.0) else {
        return;
    };
    edit(&mut harness, "Sonata");
    harness.run_steps(10);
    assert_eq!(scratch.copies().len(), 1);

    harness
        .input_mut()
        .viewports
        .get_mut(&ViewportId::ROOT)
        .expect("the harness has a root viewport")
        .events
        .push(egui::ViewportEvent::Close);
    harness.run();
    harness.get_by_label(tr(Msg::AppUnsavedDontSave)).click();
    harness.step();
    assert!(asked_to_close(&harness));
    harness.run_steps(12);
    assert!(scratch.copies().is_empty());
}

#[test]
fn a_changed_sound_leaves_a_copy_and_restoring_it_keeps_the_sound() {
    let scratch = Scratch::new("sound");
    let chosen = |part| otofu_document::Sound {
        program: Some(40),
        gain_db: -6.0,
        ..otofu_document::Sound::new(part)
    };
    let part = {
        let Some(mut harness) = harness(&scratch.0) else {
            return;
        };
        let doc = harness.state_mut().editor.doc_mut();
        let part = doc.session().score().parts[0].id;
        assert!(doc.set_sound(chosen(part)));
        // A sound is no edit, but the document is unsaved and the copy is
        // written for it.
        assert!(doc.unsaved());
        harness.run_steps(10);
        assert_eq!(scratch.copies().len(), 1);
        let copy = fs::read(scratch.0.join(&scratch.copies()[0])).unwrap();
        let kept =
            otofu_document::Document::open(&otofu_document::Document::file_text(&copy).unwrap())
                .unwrap();
        assert_eq!(kept.document.sounds, [chosen(part)]);
        part
    };

    // The harness is gone without saving; the next start offers the copy.
    let Some(mut harness) = harness(&scratch.0) else {
        return;
    };
    harness.run();
    harness.get_by_label(tr(Msg::RecoverRestore)).click();
    harness.run();
    let doc = harness.state().editor.doc();
    assert!(doc.unsaved());
    assert_eq!(doc.session().sound(part), chosen(part));
}
