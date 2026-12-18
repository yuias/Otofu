//! Playing the score shown, through the window's own input path and a stream
//! that the test runs by hand. No test opens a sound device.

mod ui_font;

use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use eframe::egui::{
    self, Event, Key, Modifiers, PointerButton, Theme, ViewportEvent, ViewportId, vec2,
};
use egui_kittest::{Harness, kittest::Queryable};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    i18n::{Locale, Msg, tr},
    prefs::Prefs,
    style,
};
use otofu_audio::manual::{Manual, output};
use otofu_document::Document;
use otofu_drawlist::Point;
use otofu_engrave::{EngraveOptions, layout::MarkRole};
use otofu_model::{
    Chord, Command, Duration as Length, Event as Note, Measure, NoteValue, Part, Pitch, Rest,
    Score, Staff, Step, Voice,
};
use otofu_session::View;

const WINDOW: egui::Vec2 = vec2(1280.0, 800.0);
const RATE: usize = 48_000;
/// A frame of the window is a quarter of a second of input time, and the
/// stream is run for as many samples between two of them.
const SLICE_FRAMES: usize = RATE / 4;

fn bar(events: Vec<Note>) -> Measure {
    let mut measure = Measure::default();
    let mut voice = Voice::new(1);
    voice.events = events;
    measure.voices.push(voice);
    measure
}

/// A bar of quarter notes, so that a start anywhere in it is heard.
fn notes() -> Vec<Note> {
    (0..4)
        .map(|_| {
            Note::Chord(Chord::single(
                Pitch::new(Step::C, 0, 5),
                Length::new(NoteValue::Quarter),
            ))
        })
        .collect()
}

fn rest() -> Note {
    Note::Rest(Rest::new(Length::new(NoteValue::Whole)))
}

/// Two bars of 4/4, which last 2 s each at the default tempo. The flute
/// sounds in the first and the cello in the second.
fn duet() -> Score {
    let part = |name: &str, bars: Vec<Measure>| Part {
        name: Some(name.to_owned()),
        staves: vec![Staff::new(bars)],
        ..Part::default()
    };
    let mut score = Score {
        parts: vec![
            part("Flute", vec![bar(notes()), bar(vec![rest()])]),
            part("Cello", vec![bar(vec![rest()]), bar(notes())]),
        ],
        ..Score::default()
    };
    score.info.title = Some("Duet".to_owned());
    score.assign_ids();
    score
}

/// Enough bars for the score to take more than one page.
fn long() -> Score {
    let mut score = Score {
        parts: vec![Part {
            name: Some("Flute".to_owned()),
            staves: vec![Staff::new((0..400).map(|_| bar(notes())).collect())],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

struct Rig {
    harness: Harness<'static, App>,
    manual: Manual,
}

/// A window over `score`, with an output of the manual stream where `attach`.
/// `None` where the assets have not been fetched.
fn rig(score: Score, attach: bool) -> Option<Rig> {
    rig_stepping(score, attach, 0.25)
}

/// Like `rig`, with `dt` seconds of input time to a frame.
fn rig_stepping(score: Score, attach: bool, dt: f32) -> Option<Rig> {
    let fonts = match Fonts::load() {
        Ok(fonts) if ui_font::ui_font().is_some() => fonts,
        _ => {
            eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
            return None;
        }
    };
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    Locale::En.set();
    let (output, manual, _) = output();
    let mut harness = Harness::builder()
        .with_size(WINDOW)
        .with_pixels_per_point(2.0)
        .with_theme(Theme::Light)
        .with_step_dt(dt)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let mut app = App::new(fonts, Prefs::default());
            // Opened from a file, so that it is not an unsaved document, which
            // would ask before it is replaced or closed.
            let scratch = Scratch::new("rig");
            let path = scratch.0.join("score.otofu");
            std::fs::write(
                &path,
                Document::new(score, EngraveOptions::default()).to_file(),
            )
            .unwrap();
            app.open_path(&path).unwrap();
            if attach {
                app.attach_playback(output);
            }
            app
        });
    harness.run();
    Some(Rig { harness, manual })
}

impl Rig {
    fn app(&self) -> &App {
        self.harness.state()
    }

    fn playing(&self) -> Option<bool> {
        self.app().playing()
    }

    fn key(&self, key: Key, modifiers: Modifiers, repeat: bool) {
        for pressed in [true, false] {
            self.harness.event(Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: repeat && pressed,
                modifiers,
            });
        }
    }

    /// Presses Space and lets the window see it.
    fn space(&mut self) {
        self.key(Key::Space, Modifiers::NONE, false);
        self.harness.step();
    }

    fn shift_space(&mut self) {
        let shift = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        self.key(Key::Space, shift, false);
        self.harness.step();
    }

    /// Runs the stream and the window for `slices` quarters of a second, and
    /// returns the peak of each.
    fn listen(&mut self, slices: usize) -> Vec<f32> {
        (0..slices)
            .map(|_| {
                let mut peak = 0.0_f32;
                let mut buffer = vec![0.0_f32; 256 * 2];
                let mut left = SLICE_FRAMES;
                while left > 0 {
                    let frames = left.min(256);
                    if !self.manual.run_into(&mut buffer, frames, 2) {
                        break;
                    }
                    peak = buffer[..frames * 2]
                        .iter()
                        .fold(peak, |peak, sample| peak.max(sample.abs()));
                    left -= frames;
                }
                self.harness.step();
                peak
            })
            .collect()
    }

    /// Frames of the window with the stream silent, as when a device stalls.
    fn wait(&mut self, slices: usize) {
        for _ in 0..slices {
            self.harness.step();
        }
    }

    fn ctx(&self) -> egui::Context {
        self.harness.ctx.clone()
    }

    fn perform(&mut self, action: Action) {
        let ctx = self.ctx();
        self.harness.state_mut().perform(&ctx, action);
        self.harness.step();
    }

    fn edit(&mut self) {
        let doc = self.harness.state_mut().editor.doc_mut();
        let mut info = doc.session().score().info.clone();
        info.title = Some("Edited".to_owned());
        doc.session_mut()
            .apply(vec![Command::SetInfo { info }])
            .unwrap();
        self.harness.step();
    }

    fn part(&self, index: usize) -> View {
        View::Part(self.app().editor.doc().session().part_views()[index].id)
    }

    fn repaint_delay(&self) -> Duration {
        self.harness.output().viewport_output[&ViewportId::ROOT].repaint_delay
    }

    fn noticed(&self) -> bool {
        self.app().asking()
            && self
                .harness
                .query_by_label_contains("Could not play")
                .is_some()
    }
}

fn loud(peaks: &[f32]) -> bool {
    peaks.iter().all(|peak| *peak > 0.001)
}

fn quiet(peaks: &[f32]) -> bool {
    peaks.iter().all(|peak| *peak < 0.0001)
}

/// A directory of its own, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "otofu-app-playback-{}-{test}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn space_plays_and_stops() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    assert_eq!(rig.playing(), Some(false));
    assert_eq!(rig.manual.opened(), 0, "nothing opens before Play");

    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert_eq!(rig.manual.opened(), 1);
    // Both parts are heard in the full score.
    let peaks = rig.listen(3);
    assert!(loud(&peaks[1..]), "{peaks:?}");

    rig.space();
    assert_eq!(rig.playing(), Some(false));
    // The notes fade in the next callback and the stream stays open.
    rig.listen(2);
    assert!(rig.manual.running());
    let peaks = rig.listen(1);
    assert!(quiet(&peaks), "{peaks:?}");
}

#[test]
fn the_button_does_the_same_and_is_missing_without_an_output() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.harness.get_by_label(tr(Msg::BarPlay)).click();
    rig.harness.step();
    rig.harness.step();
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.harness.query_by_label(tr(Msg::BarPlay)).is_none());
    assert!(rig.harness.query_by_label(tr(Msg::BarStop)).is_some());
    rig.listen(2);

    rig.harness.get_by_label(tr(Msg::BarStop)).click();
    rig.harness.step();
    rig.harness.step();
    assert_eq!(rig.playing(), Some(false));
    assert!(rig.harness.query_by_label(tr(Msg::BarPlay)).is_some());

    let Some(mut bare) = rig_without_output() else {
        return;
    };
    assert_eq!(bare.playing(), None);
    assert!(bare.harness.query_by_label(tr(Msg::BarPlay)).is_none());
    assert!(bare.harness.query_by_label(tr(Msg::BarStop)).is_none());
    bare.space();
    bare.shift_space();
    assert_eq!(bare.playing(), None);
    assert!(!bare.app().asking());
    assert_eq!(bare.manual.opened(), 0);
}

fn rig_without_output() -> Option<Rig> {
    rig(duet(), false)
}

#[test]
fn space_after_a_click_on_the_button_toggles_once() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.harness.get_by_label(tr(Msg::BarPlay)).click();
    rig.harness.step();
    assert_eq!(rig.playing(), Some(true));
    rig.listen(1);

    // Whether or not the click left the button focused, the key acts once.
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    rig.space();
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn space_on_a_focused_button_toggles_once() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // The keyboard can focus the button, and egui then clicks it on Space.
    rig.harness.get_by_label(tr(Msg::BarPlay)).focus();
    rig.harness.step();
    assert!(
        rig.ctx().egui_wants_keyboard_input(),
        "the button has focus"
    );
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    rig.listen(1);
    rig.space();
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn a_held_space_toggles_once() {
    let Some(mut rig) = rig_stepping(duet(), true, 0.05) else {
        return;
    };
    // egui marks a press repeated when the key is still down, so the key is
    // released only at the end. An even number of toggles would cancel out,
    // so the hold has three repeats.
    for _ in 0..4 {
        rig.harness.event(Event::Key {
            key: Key::Space,
            physical_key: Some(Key::Space),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
    }
    rig.harness.step();
    assert_eq!(rig.playing(), Some(true));
    rig.harness.event(Event::Key {
        key: Key::Space,
        physical_key: Some(Key::Space),
        pressed: false,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    rig.harness.step();
    assert_eq!(rig.playing(), Some(true));
}

#[test]
fn a_held_space_on_a_focused_button_toggles_once() {
    let Some(mut rig) = rig_stepping(duet(), true, 0.05) else {
        return;
    };
    rig.harness.get_by_label(tr(Msg::BarPlay)).focus();
    rig.harness.step();
    assert!(
        rig.ctx().egui_wants_keyboard_input(),
        "the button has focus"
    );
    for _ in 0..4 {
        rig.harness.event(Event::Key {
            key: Key::Space,
            physical_key: Some(Key::Space),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
    }
    rig.harness.step();
    assert_eq!(rig.playing(), Some(true));
}

#[test]
fn shift_space_on_a_focused_button_starts_over() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let flute = rig.part(0);
    rig.perform(Action::ShowView(flute));
    rig.harness.get_by_label(tr(Msg::BarPlay)).focus();
    rig.harness.step();
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    // The flute rests in the second bar.
    assert!(quiet(&rig.listen(11)[9..]));
    rig.shift_space();
    assert_eq!(rig.playing(), Some(true));
    assert!(loud(&rig.listen(3)[1..]));
}

#[test]
fn space_typed_in_a_title_stays_text() {
    let Some(mut rig) = rig_stepping(duet(), true, 0.05) else {
        return;
    };
    let at = {
        let editor = &rig.app().editor;
        let page = editor.page().unwrap();
        let whole = otofu_drawlist::Rect::new(
            0.0,
            0.0,
            page.size.width_mm / page.staff_space_mm,
            page.size.height_mm / page.staff_space_mm,
        );
        let title = editor
            .doc()
            .session()
            .within(0, whole)
            .into_iter()
            .find(|target| {
                target.role == MarkRole::Heading
                    && target.source.nth == otofu_model::ScoreInfo::TITLE
            })
            .expect("the title is drawn");
        let middle = Point::new(
            (title.rect.left + title.rect.right) / 2.0,
            (title.rect.top + title.rect.bottom) / 2.0,
        );
        let sheet = rig.app().page.sheet().expect("the page was drawn");
        sheet.min + vec2(middle.x, middle.y) * editor.zoom()
    };
    rig.harness.event(Event::PointerMoved(at));
    rig.harness.run();
    for pressed in [true, false, true, false] {
        rig.harness.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    rig.harness.run();
    assert!(rig.app().editor.typing().is_some(), "the title opened");

    rig.harness.event(Event::Text(" ".to_owned()));
    rig.key(Key::Space, Modifiers::NONE, false);
    rig.harness.step();
    assert_eq!(rig.playing(), Some(false));
    assert_eq!(rig.manual.opened(), 0);
    assert!(rig.app().editor.typing().unwrap().text.ends_with(' '));
}

#[test]
fn an_open_menu_or_dialog_or_notice_keeps_space() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // The zoom menu.
    rig.harness.get_by_label(tr(Msg::BarZoom)).click();
    rig.harness.step();
    rig.harness.step();
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    rig.key(Key::Escape, Modifiers::NONE, false);
    rig.harness.step();
    rig.harness.step();

    // A dialog of the window's own.
    rig.perform(Action::Preferences);
    assert!(rig.app().dialog_open());
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    assert_eq!(rig.manual.opened(), 0);
}

#[test]
fn a_tooltip_does_not_swallow_space() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let button = rig.harness.get_by_label(tr(Msg::BarPlay)).rect();
    rig.harness.event(Event::PointerMoved(button.center()));
    rig.harness.step();
    rig.wait(6);
    // The button and its tooltip.
    assert_eq!(
        rig.harness.query_all_by_label(tr(Msg::BarPlay)).count(),
        2,
        "the tooltip is shown"
    );
    rig.space();
    assert_eq!(rig.playing(), Some(true));
}

#[test]
fn a_part_view_plays_that_part_alone() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // Each bar is 8 slices; the first and last of each hold the change.
    let in_bars = |peaks: &[f32]| (peaks[1..7].to_vec(), peaks[9..15].to_vec());

    rig.space();
    let (first, second) = in_bars(&rig.listen(16));
    assert!(loud(&first) && loud(&second), "{first:?} {second:?}");
    rig.space();

    for (part, in_first, in_second) in [(0, true, false), (1, false, true)] {
        let view = rig.part(part);
        rig.perform(Action::ShowView(view));
        // Played from the beginning: the end of the score left nothing to resume.
        rig.shift_space();
        let (first, second) = in_bars(&rig.listen(16));
        assert_eq!(loud(&first), in_first, "part {part}: {first:?}");
        assert_eq!(quiet(&first), !in_first, "part {part}: {first:?}");
        assert_eq!(loud(&second), in_second, "part {part}: {second:?}");
        assert_eq!(quiet(&second), !in_second, "part {part}: {second:?}");
    }
}

#[test]
fn the_second_play_resumes_and_shift_space_starts_over() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let flute = rig.part(0);
    rig.perform(Action::ShowView(flute));
    // The flute is heard in the first bar only.
    rig.space();
    assert!(loud(&rig.listen(2)[1..]));
    rig.listen(8);
    rig.space();
    assert_eq!(rig.playing(), Some(false));

    // Stopped in the second bar, which is where it goes on.
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    let resumed = rig.listen(3);
    assert!(quiet(&resumed), "{resumed:?}");
    rig.shift_space();
    assert_eq!(rig.playing(), Some(true));
    let again = rig.listen(3);
    assert!(loud(&again[1..]), "{again:?}");
}

#[test]
fn the_stopped_position_survives_another_view() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(10);
    assert_eq!(rig.playing(), Some(true));

    // Switching the view ends the run, in the second bar.
    let flute = rig.part(0);
    rig.perform(Action::ShowView(flute));
    assert_eq!(rig.playing(), Some(false));
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    let resumed = rig.listen(3);
    // The first slice still holds the fade of the cello note.
    assert!(quiet(&resumed[1..]), "the flute rests there: {resumed:?}");

    // The cello plays in the second bar.
    rig.space();
    let cello = rig.part(1);
    rig.perform(Action::ShowView(cello));
    rig.space();
    let resumed = rig.listen(3);
    assert!(loud(&resumed[1..]), "{resumed:?}");
}

#[test]
fn an_edit_undo_or_redo_stops_it() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    assert_eq!(rig.playing(), Some(true));
    rig.edit();
    assert_eq!(rig.playing(), Some(false));

    rig.space();
    assert_eq!(rig.playing(), Some(true));
    rig.listen(2);
    rig.perform(Action::Undo);
    assert_eq!(rig.playing(), Some(false));

    rig.space();
    rig.listen(2);
    assert_eq!(rig.playing(), Some(true));
    rig.perform(Action::Redo);
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn saving_zooming_selecting_and_turning_pages_do_not_stop_it() {
    let Some(mut rig) = rig(long(), true) else {
        return;
    };
    assert!(rig.app().editor.doc().session().page_count() > 1);
    rig.space();
    rig.listen(2);

    let scratch = Scratch::new("save");
    let path = scratch.0.join("saved.otofu");
    let editor = &mut rig.harness.state_mut().editor;
    editor.doc_mut().save_to(&path).unwrap();
    editor.saved();
    rig.listen(1);
    assert_eq!(rig.playing(), Some(true), "saving");

    for (what, action) in [
        ("zooming in", Action::ZoomIn),
        ("zooming out", Action::ZoomOut),
        ("fitting", Action::FitTo(otofu_app::editor::Fit::Width)),
        ("turning the page", Action::NextPage),
        ("turning it back", Action::PreviousPage),
    ] {
        rig.perform(action);
        rig.listen(1);
        assert_eq!(rig.playing(), Some(true), "{what}");
    }

    // A click on a notehead selects it.
    let at = {
        let editor = &rig.app().editor;
        let page = editor.page().unwrap();
        let whole = otofu_drawlist::Rect::new(
            0.0,
            0.0,
            page.size.width_mm / page.staff_space_mm,
            page.size.height_mm / page.staff_space_mm,
        );
        let head = editor
            .doc()
            .session()
            .within(editor.index(), whole)
            .into_iter()
            .find(|target| target.role == MarkRole::Notehead)
            .expect("a note is drawn");
        let sheet = rig.app().page.sheet().expect("the page was drawn");
        let middle = Point::new(
            (head.rect.left + head.rect.right) / 2.0,
            (head.rect.top + head.rect.bottom) / 2.0,
        );
        sheet.min + vec2(middle.x, middle.y) * editor.zoom()
    };
    rig.harness.event(Event::PointerMoved(at));
    rig.harness.step();
    for pressed in [true, false] {
        rig.harness.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    rig.listen(2);
    assert!(!rig.app().editor.picks().is_empty(), "the note is selected");
    assert_eq!(rig.playing(), Some(true), "selecting");
}

#[test]
fn a_new_document_closes_the_device() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let scratch = Scratch::new("open");
    let path = scratch.0.join("other.otofu");
    std::fs::write(
        &path,
        Document::new(duet(), EngraveOptions::default()).to_file(),
    )
    .unwrap();

    rig.space();
    rig.listen(2);
    assert_eq!(rig.manual.streams(), 1);
    rig.harness.state_mut().open_path(&path).unwrap();
    rig.harness.step();
    assert_eq!(rig.playing(), Some(false));
    assert_eq!(rig.manual.streams(), 0, "opening closes the device");

    // A document with the same revision and view as the one before.
    rig.space();
    rig.listen(2);
    assert_eq!(rig.manual.streams(), 1);
    rig.perform(Action::New);
    // The stream goes on being called while the dialog opens and closes.
    rig.listen(2);
    rig.harness.get_by_label(tr(Msg::NewCreate)).click();
    rig.listen(2);
    assert_eq!(rig.playing(), Some(false));
    assert_eq!(rig.manual.streams(), 0, "creating closes the device");

    // Nothing is resumed from the old score.
    rig.space();
    assert_eq!(rig.playing(), Some(true));
}

#[test]
fn closing_the_window_closes_the_device() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    assert_eq!(rig.manual.streams(), 1);
    rig.harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    rig.harness.step();
    assert_eq!(rig.manual.streams(), 0);
}

#[test]
fn closing_with_unsaved_edits_asks_before_it_stops_the_sound() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.edit();
    rig.space();
    rig.listen(2);
    let close = |rig: &mut Rig| {
        rig.harness
            .input_mut()
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .events
            .push(ViewportEvent::Close);
        rig.listen(2);
    };
    close(&mut rig);
    assert!(rig.app().asking());
    assert_eq!(rig.playing(), Some(true), "Cancel would leave it playing");
    assert_eq!(rig.manual.streams(), 1);

    rig.harness
        .get_by_label(tr(Msg::AppUnsavedDontSave))
        .click();
    rig.listen(2);
    close(&mut rig);
    assert_eq!(rig.manual.streams(), 0);
}

#[test]
fn a_failed_open_shows_the_notice_and_the_editor_goes_on() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.manual.set_default_device(None);
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    assert!(rig.noticed());

    // The notice takes the keys.
    rig.manual.set_default_device(Some("manual"));
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    rig.harness.get_by_label(tr(Msg::VersionOk)).click();
    rig.harness.step();
    rig.harness.step();
    assert!(!rig.app().asking());

    rig.space();
    assert_eq!(rig.playing(), Some(true));
}

#[test]
fn a_lost_device_shows_the_notice_and_play_opens_it_again() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(1);
    // The device stops calling for sound.
    rig.wait(10);
    assert_eq!(rig.playing(), Some(false));
    assert!(rig.noticed());
    rig.harness.get_by_label(tr(Msg::VersionOk)).click();
    rig.harness.step();
    rig.harness.step();

    // The device that was lost is closed, and Play opens another.
    assert_eq!(rig.manual.streams(), 0);
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert_eq!(rig.manual.streams(), 1);
    assert!(loud(&rig.listen(3)[1..]));
}

#[test]
fn the_end_returns_the_button_to_play_and_starts_over() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let flute = rig.part(0);
    rig.perform(Action::ShowView(flute));
    rig.space();
    rig.listen(17);
    assert_eq!(rig.playing(), Some(false));
    assert!(rig.harness.query_by_label(tr(Msg::BarPlay)).is_some());
    assert!(!rig.app().asking());

    // Not resumed at the end.
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert!(loud(&rig.listen(3)[1..]));
}

#[test]
fn frames_keep_coming_while_it_plays_and_stop_when_it_does_not() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    assert!(rig.repaint_delay() <= Duration::from_millis(100));
    rig.listen(2);
    assert!(rig.repaint_delay() <= Duration::from_millis(100));

    rig.space();
    // The stream stays open for ten seconds, and the window wakes up to close it.
    rig.listen(2);
    assert!(rig.manual.running());
    assert!(rig.repaint_delay() <= Duration::from_secs(10));
    rig.wait(42);
    assert!(!rig.manual.running(), "the idle stream stopped");
    assert_eq!(
        rig.repaint_delay(),
        Duration::MAX,
        "nothing asks for a frame once idle"
    );

    // The end of the music also lets the window rest.
    let flute = rig.part(0);
    rig.perform(Action::ShowView(flute));
    rig.shift_space();
    rig.listen(17);
    assert_eq!(rig.playing(), Some(false));
    rig.wait(42);
    assert_eq!(rig.repaint_delay(), Duration::MAX);
}

#[test]
fn no_stream_is_opened_by_the_window_alone() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.wait(8);
    assert_eq!(rig.manual.opened(), 0);
}
