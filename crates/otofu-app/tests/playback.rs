//! Playing the score shown, through the window's own input path and a stream
//! that the test runs by hand. No test opens a sound device.

mod reference;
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
    Beats, Chord, Command, Direction, DirectionKind, Duration as Length, Event as Note, Measure,
    NoteValue, Part, Pitch, Rest, Score, Staff, Step, Voice,
};
use otofu_session::View;
use reference::HarnessExt;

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

/// A bar of quarter notes that sets quarter = 1000, so that a bar lasts
/// about a slice.
fn fast_bar() -> Measure {
    let mark = Direction {
        kind: DirectionKind::Metronome {
            beat: NoteValue::Quarter,
            dots: 0,
            per_minute: "1000".into(),
            parentheses: false,
        },
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    };
    let mut first = bar(notes());
    first.voices[0].events[0].directions_mut().push(mark);
    first
}

/// Many fast bars, so that the score runs through its pages in the time of a
/// test.
fn quick() -> Score {
    let mut score = Score {
        parts: vec![Part {
            name: Some("Flute".to_owned()),
            staves: vec![Staff::new(
                std::iter::once(fast_bar())
                    .chain((1..400).map(|_| bar(notes())))
                    .collect(),
            )],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// Ten parts, each a staff, so that a system is taller than the window when
/// zoomed in.
fn tall() -> Score {
    let part = |name: &str| Part {
        name: Some(name.to_owned()),
        staves: vec![Staff::new(
            std::iter::once(fast_bar())
                .chain((1..40).map(|_| bar(notes())))
                .collect(),
        )],
        ..Part::default()
    };
    let mut score = Score {
        parts: (0..10).map(|n| part(&format!("Part {n}"))).collect(),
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
    rig_in(score, attach, dt, Theme::Light)
}

fn rig_with(score: Score, theme: Theme) -> Option<Rig> {
    rig_in(score, true, 0.25, theme)
}

fn rig_in(score: Score, attach: bool, dt: f32, theme: Theme) -> Option<Rig> {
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
        .with_theme(theme)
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

    fn app_mut(&mut self) -> &mut App {
        self.harness.state_mut()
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

    /// The page the line stands on.
    fn line_page(&self) -> Option<usize> {
        self.app().line().map(|line| line.playhead.page)
    }

    /// Runs the stream until the line is on `page`.
    fn listen_until_on(&mut self, page: usize) {
        for _ in 0..300 {
            if self.line_page() == Some(page) {
                return;
            }
            self.listen(1);
        }
        panic!("the line never reached page {page}");
    }

    fn wheel(&mut self, at: egui::Pos2) {
        self.harness.event(Event::PointerMoved(at));
        self.harness.step();
        self.harness.event(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -40.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        });
        self.harness.step();
    }

    /// Somewhere over the sheet that is not a note.
    fn over_the_page(&self) -> egui::Pos2 {
        let sheet = self.app().page.sheet().expect("the page was drawn");
        egui::pos2(sheet.center().x, sheet.min.y + 5.0)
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

fn accent(theme: Theme) -> egui::Color32 {
    style::palette(theme == Theme::Dark).accent
}

#[test]
fn the_line_moves_with_the_music() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    assert!(rig.app().line().is_none(), "nothing plays yet");
    rig.space();
    // Rebuilding the page for a moving line would show here.
    let builds = rig.app().page.builds();

    let mut xs = Vec::new();
    for _ in 0..14 {
        rig.listen(1);
        let line = rig.app().line().expect("the line is on the first page");
        assert!(line.playing && line.follow);
        xs.push(line.playhead.x);
        let (ends, stroke) = rig.app().page.painted_playhead().expect("it is painted");
        assert_eq!(stroke.width, 2.0);
        assert_eq!(stroke.color, accent(Theme::Light));
        assert_eq!(ends[0].x, ends[1].x);
        assert!(ends[0].y < ends[1].y);
    }
    assert!(xs.windows(2).all(|pair| pair[0] <= pair[1]), "{xs:?}");
    assert!(xs.last() > xs.first(), "{xs:?}");
    // The second bar has its own notes, so the line is further than the first
    // bar's end only if it crossed the barline.
    let second = rig
        .app()
        .editor
        .doc()
        .session()
        .playhead(1, Beats::default())
        .unwrap();
    assert!(*xs.last().unwrap() > second.x, "{xs:?}");
    assert_eq!(rig.app().page.builds(), builds, "the page was not rebuilt");
}

#[test]
fn the_line_is_two_points_wide_at_any_zoom_and_in_the_accent_of_each_theme() {
    for theme in [Theme::Light, Theme::Dark] {
        let Some(mut rig) = rig_with(duet(), theme) else {
            return;
        };
        rig.space();
        rig.listen(2);
        for action in [Action::ZoomIn, Action::ZoomIn, Action::ZoomOut] {
            rig.perform(action);
            rig.listen(1);
            let (ends, stroke) = rig.app().page.painted_playhead().unwrap();
            assert_eq!(
                stroke.width,
                2.0,
                "{theme:?} at {}",
                rig.app().editor.zoom()
            );
            assert_eq!(stroke.color, accent(theme), "{theme:?}");
            // Whole device pixels, at the window's density of two.
            assert_eq!(ends[0].x * 2.0, (ends[0].x * 2.0).round());
        }
        rig.space();
        let (_, stroke) = rig.app().page.painted_playhead().unwrap();
        assert_eq!(stroke.color, accent(theme).gamma_multiply(0.4), "{theme:?}");
    }
}

#[test]
fn the_page_follows_the_playhead() {
    let Some(mut rig) = rig(quick(), true) else {
        return;
    };
    assert!(rig.app().editor.doc().session().page_count() > 2);
    assert_eq!(rig.app().editor.index(), 0);
    let top = rig.app().page.sheet().unwrap().min.y;

    // Down the first page, system by system: the line stays in the window
    // although the page is longer than it.
    rig.space();
    let visible = |rig: &Rig| {
        let (ends, _) = rig
            .app()
            .page
            .painted_playhead()
            .expect("on the page shown");
        ends[0].y > 40.0 && ends[1].y < WINDOW.y - 20.0
    };
    let mut scrolled = false;
    while rig.line_page() == Some(0) {
        rig.listen(1);
        rig.wait(3);
        if rig.line_page() != Some(0) {
            break;
        }
        assert!(visible(&rig), "{:?}", rig.app().page.painted_playhead());
        assert!(
            rig.app().line().unwrap().follow,
            "its own reveal is not the user's"
        );
        scrolled |= rig.app().page.sheet().unwrap().min.y < top - 100.0;
    }
    assert!(scrolled, "the page had to scroll to keep up");

    // Then the next page, which is turned to and scrolled to its top.
    rig.listen(3);
    assert_eq!(rig.app().editor.index(), 1, "the page turned");
    assert!(
        rig.app().line().unwrap().follow,
        "its own turn is not the user's"
    );
    rig.wait(3);
    assert!(visible(&rig));
    rig.listen_until_on(2);
    rig.listen(2);
    assert_eq!(rig.app().editor.index(), 2);
    assert!(rig.app().line().unwrap().follow);
}

#[test]
fn a_play_brings_the_page_back_to_the_playhead() {
    let Some(mut rig) = rig(quick(), true) else {
        return;
    };
    rig.perform(Action::NextPage);
    assert_eq!(rig.app().editor.index(), 1);
    rig.space();
    rig.listen(2);
    // The music starts on the first page, and Play shows it.
    assert_eq!(rig.app().editor.index(), 0);
    assert!(rig.app().line().unwrap().follow);
}

#[test]
fn turning_the_page_stops_the_following() {
    let Some(mut rig) = rig(quick(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    assert_eq!(rig.line_page(), Some(0));

    // The bar's buttons and the page keys are one action, which turns the page
    // the same way.
    rig.perform(Action::NextPage);
    assert_eq!(rig.app().editor.index(), 1);
    assert!(!rig.app().line().unwrap().follow, "it stopped");
    assert!(
        rig.app().page.painted_playhead().is_none(),
        "the line is on the other page"
    );
    rig.listen(3);
    assert_eq!(
        rig.app().editor.index(),
        1,
        "the page stays where it was put"
    );

    // It resumes when the playhead gets to the page shown.
    rig.listen_until_on(1);
    assert_eq!(rig.app().editor.index(), 1);
    assert!(rig.app().line().unwrap().follow);
    // And follows on from there.
    rig.listen_until_on(2);
    rig.listen(1);
    assert_eq!(rig.app().editor.index(), 2);

    // Turning to the page the music is on is not leaving it.
    rig.perform(Action::PreviousPage);
    assert!(!rig.app().line().unwrap().follow);
    rig.perform(Action::NextPage);
    assert!(rig.app().line().unwrap().follow);
    rig.listen_until_on(3);
    rig.listen(1);
    assert_eq!(rig.app().editor.index(), 3);

    // A turn while the page is not the playhead's, then the playhead on it.
    rig.perform(Action::PreviousPage);
    rig.listen(1);
    rig.perform(Action::NextPage);
    assert!(rig.app().line().unwrap().follow);
}

#[test]
fn scrolling_stops_the_following_until_the_next_play() {
    let Some(mut rig) = rig(quick(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    assert!(rig.app().line().unwrap().follow);
    let at = rig.over_the_page();
    rig.wheel(at);
    assert!(rig.app().page.scrolled());
    rig.harness.step();
    assert!(!rig.app().line().unwrap().follow, "the wheel stopped it");

    // The playhead goes on to the next page, and the page shown stays. It was
    // on the page shown when the user scrolled, so that is not an arrival.
    rig.listen_until_on(1);
    rig.listen(3);
    assert_eq!(rig.app().editor.index(), 0);
    assert!(!rig.app().line().unwrap().follow);

    // The next Play follows again.
    rig.space();
    rig.space();
    rig.listen(2);
    assert!(rig.app().line().unwrap().follow);
    assert_eq!(
        rig.app().editor.index(),
        1,
        "Play shows the page the music is on, where it stopped"
    );
}

#[test]
fn a_zoom_and_a_resting_pointer_do_not_stop_the_following() {
    let Some(mut rig) = rig(quick(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    let at = rig.over_the_page();
    rig.harness.event(Event::PointerMoved(at));
    for action in [
        Action::ZoomIn,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ZoomTo(50),
    ] {
        rig.perform(action);
        rig.listen(2);
        assert!(!rig.app().page.scrolled(), "{action:?}");
        assert!(rig.app().line().unwrap().follow, "{action:?}");
    }
    // The wheel with a modifier zooms in egui and does not scroll.
    rig.harness.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -40.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::COMMAND,
    });
    rig.listen(2);
    assert!(rig.app().line().unwrap().follow);
}

#[test]
fn dragging_the_scroll_bar_stops_the_following() {
    let Some(mut rig) = rig(quick(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    assert!(rig.app().line().unwrap().follow);
    // The vertical bar is at the right edge of the workspace, and floats.
    let x = WINDOW.x - 4.0;
    let handle = egui::pos2(x, 300.0);
    rig.harness.event(Event::PointerMoved(handle));
    rig.harness.step();
    rig.harness.step();
    rig.harness.event(Event::PointerButton {
        pos: handle,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    rig.harness.step();
    rig.harness.event(Event::PointerMoved(egui::pos2(x, 500.0)));
    rig.harness.step();
    rig.harness.step();
    assert!(rig.app().page.scrolled(), "the bar was dragged");
    rig.harness.step();
    assert!(!rig.app().line().unwrap().follow);
}

#[test]
fn moving_the_selection_over_a_page_is_the_users_turn() {
    let Some(mut rig) = rig(quick(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    // Select the first note and step to the next one: the page scrolls to it.
    rig.app_mut().editor.perform(Action::Select);
    let first = {
        let editor = &rig.app().editor;
        let page = editor.page().unwrap();
        let whole = otofu_drawlist::Rect::new(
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
            .find(|target| target.role == MarkRole::Notehead)
            .unwrap()
    };
    let middle = Point::new(
        (first.rect.left + first.rect.right) / 2.0,
        (first.rect.top + first.rect.bottom) / 2.0,
    );
    rig.app_mut().editor.click(middle, false, false);
    rig.perform(Action::Next);
    rig.listen(1);
    assert!(!rig.app().line().unwrap().follow);
}

#[test]
fn the_stopped_line_stays() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(10);
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    rig.harness.step();

    let stopped = rig.app().line().expect("the line stays");
    assert!(!stopped.playing && !stopped.follow);
    let second = rig
        .app()
        .editor
        .doc()
        .session()
        .playhead(1, Beats::default())
        .unwrap();
    assert!(
        stopped.playhead.x > second.x,
        "it stopped in the second bar"
    );
    let (_, stroke) = rig.app().page.painted_playhead().unwrap();
    assert_eq!(stroke.color, accent(Theme::Light).gamma_multiply(0.4));
    assert_eq!(stroke.width, 2.0);
    // Idle frames leave it where it is, and do not ask for more.
    rig.wait(6);
    assert_eq!(rig.app().line(), Some(stopped));

    // Another view: the same moment, where that view draws it.
    let flute = rig.part(0);
    rig.perform(Action::ShowView(flute));
    let again = rig
        .app()
        .line()
        .expect("the moment is in the part view too");
    assert!(!again.playing);
    let session = rig.app().editor.doc().session();
    let (before, after) = (
        session.playhead(1, Beats::default()).unwrap(),
        session.playhead(1, Beats::from_integer(1)).unwrap(),
    );
    assert!(before.x <= again.playhead.x && again.playhead.x <= after.x);
    rig.perform(Action::ShowView(View::Score));
    assert_eq!(rig.app().line(), Some(stopped));

    // An edit that moves the measure keeps the line at its index, drawn where
    // the measure now stands.
    rig.harness
        .state_mut()
        .editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::InsertMeasure {
            at: 0,
            measures: Vec::new(),
        }])
        .unwrap();
    rig.harness.step();
    let moved = rig.app().line().expect("the measure is still there");
    assert!(!moved.playing);
    assert_eq!(
        Some(moved.playhead),
        rig.app()
            .editor
            .doc()
            .session()
            .playhead(1, stopped_onset(&rig, moved.playhead.x))
    );

    // An edit that removes it takes the line away, and the next Play starts
    // at the beginning.
    rig.harness
        .state_mut()
        .editor
        .doc_mut()
        .session_mut()
        .apply(vec![
            Command::RemoveMeasure { at: 2 },
            Command::RemoveMeasure { at: 1 },
        ])
        .unwrap();
    rig.harness.step();
    assert!(rig.app().line().is_none());
    assert!(rig.app().page.painted_playhead().is_none());
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.app().line().is_some());
}

/// The onset in measure 1 that stands at `x`, found by search: the stopped
/// moment is private to the app.
fn stopped_onset(rig: &Rig, x: f32) -> Beats {
    let session = rig.app().editor.doc().session();
    (0..=4 * 3840)
        .map(|tick| Beats::new(tick, 4 * 3840))
        .find(|onset| session.playhead(1, *onset).is_some_and(|head| head.x == x))
        .expect("the line stands at some onset of the measure")
}

#[test]
fn the_line_is_gone_after_the_end_and_with_a_new_document() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let flute = rig.part(0);
    rig.perform(Action::ShowView(flute));
    rig.space();
    rig.listen(17);
    assert_eq!(rig.playing(), Some(false));
    assert!(
        rig.app().line().is_none(),
        "the end leaves nothing to resume"
    );
    assert!(rig.app().page.painted_playhead().is_none());

    rig.shift_space();
    rig.listen(4);
    rig.space();
    assert!(rig.app().line().is_some());
    let scratch = Scratch::new("line");
    let path = scratch.0.join("other.otofu");
    std::fs::write(
        &path,
        Document::new(duet(), EngraveOptions::default()).to_file(),
    )
    .unwrap();
    rig.harness.state_mut().open_path(&path).unwrap();
    rig.harness.step();
    assert!(rig.app().line().is_none());
    assert!(rig.app().page.painted_playhead().is_none());
}

#[test]
fn the_line_leaves_the_notes_under_it_their_clicks_and_hover() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // Stopped at the start of the first bar, where a note stands.
    rig.space();
    rig.space();
    rig.harness.step();
    let line = rig.app().line().unwrap();
    let (ends, _) = rig.app().page.painted_playhead().unwrap();
    let zoom = rig.app().editor.zoom();
    let sheet = rig.app().page.sheet().unwrap();
    let head = {
        let editor = &rig.app().editor;
        let page = editor.page().unwrap();
        let whole = otofu_drawlist::Rect::new(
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
            .filter(|target| target.role == MarkRole::Notehead)
            .find(|target| {
                target.rect.left <= line.playhead.x && line.playhead.x <= target.rect.right
            })
            .expect("a notehead stands under the line")
    };
    let at = egui::pos2(
        ends[0].x,
        sheet.min.y + (head.rect.top + head.rect.bottom) / 2.0 * zoom,
    );
    rig.harness.event(Event::PointerMoved(at));
    rig.harness.step();
    rig.harness.step();
    assert!(rig.app().editor.hovered().is_some(), "the note is hovered");
    for pressed in [true, false] {
        rig.harness.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    rig.harness.step();
    assert!(!rig.app().editor.picks().is_empty(), "the note is selected");
}

#[test]
fn the_page_is_not_asked_for_again_while_the_line_moves_and_idle_frames_sleep() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    assert_eq!(
        rig.repaint_delay(),
        Duration::ZERO,
        "a frame for every move"
    );
    rig.space();
    rig.listen(2);
    rig.wait(42);
    assert!(rig.app().line().is_some());
    assert_eq!(
        rig.repaint_delay(),
        Duration::MAX,
        "a stopped line lets it sleep"
    );
}

#[test]
fn the_line_is_in_the_snapshot() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(4);
    rig.harness.event(Event::PointerGone);
    rig.harness.step();
    rig.harness.step();
    assert!(rig.app().page.painted_playhead().is_some());
    rig.harness.snapshot_or_create("playhead_light");
}

#[test]
fn a_system_in_view_does_not_move_the_page() {
    let Some(mut rig) = rig(quick(), true) else {
        return;
    };
    let top = rig.app().page.sheet().unwrap().min.y;
    rig.space();
    // The first bars are in the first system, which is in view from the start.
    for _ in 0..3 {
        rig.listen(1);
        rig.wait(3);
        assert_eq!(rig.line_page(), Some(0));
        assert_eq!(rig.app().page.sheet().unwrap().min.y, top);
    }
}

#[test]
fn a_system_taller_than_the_window_shows_its_top() {
    let Some(mut rig) = rig(tall(), true) else {
        return;
    };
    rig.perform(Action::ZoomTo(400));
    rig.space();
    rig.listen(1);
    let first = rig.app().line().unwrap().playhead.system;
    let height = (first.bottom - first.top) * rig.app().editor.zoom();
    assert!(height > WINDOW.y, "the system is {height} points high");

    // Each system is a page here, so the next one comes with a page turn over
    // whatever scroll the last one left.
    assert!(rig.app().editor.doc().session().page_count() > 1);
    for _ in 0..3 {
        rig.listen(1);
    }
    let (ends, _) = rig.app().page.painted_playhead().unwrap();
    assert!(ends[0].y > 40.0 && ends[0].y < 200.0, "{ends:?}");
    rig.listen_until_on(1);
    rig.listen(2);
    rig.wait(6);
    assert_eq!(rig.app().editor.index(), 1);
    let (ends, _) = rig.app().page.painted_playhead().unwrap();
    assert!(
        ends[0].y > 40.0 && ends[0].y < 200.0,
        "the top of the system is at the top of the window: {ends:?}"
    );
    assert!(ends[1].y > WINDOW.y, "{ends:?}");
}
