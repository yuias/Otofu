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
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    i18n::{Locale, Msg, tr, trf},
    prefs::Prefs,
    style,
};
use otofu_audio::manual::{Manual, Notes, noting_output};
use otofu_document::{Document, Sound};
use otofu_drawlist::Point;
use otofu_engrave::{EngraveOptions, layout::MarkRole};
use otofu_model::{
    Barline, Beats, Chord, Command, Direction, DirectionKind, Duration as Length, Event as Note,
    Grace, Id, Instrument, InstrumentSwitch, Lyric, LyricAlign, Measure, NameLanguage,
    NotePlacement, NoteValue, Part, PartLabel, Pitch, Rest, Score, Spanner, SpannerKind, Staff,
    Step, Syllabic, Voice,
};
use otofu_session::{BarAt, BarRange, PartEdit, Reading, View};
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
    quarters(4)
}

fn quarters(count: usize) -> Vec<Note> {
    (0..count)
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
    let mut first = bar(notes());
    first.voices[0].events[0]
        .directions_mut()
        .push(tempo_mark("1000"));
    first
}

/// A metronome mark for the quarter note.
fn tempo_mark(per_minute: &str) -> Direction {
    Direction {
        kind: DirectionKind::Metronome {
            beat: NoteValue::Quarter,
            dots: 0,
            per_minute: per_minute.into(),
            parentheses: false,
        },
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    }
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
    /// The note events that reached the instrument.
    notes: Notes,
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
    rig_sized(score, attach, dt, theme, WINDOW)
}

fn rig_sized(score: Score, attach: bool, dt: f32, theme: Theme, size: egui::Vec2) -> Option<Rig> {
    rig_document(
        Document::new(score, EngraveOptions::default()),
        attach,
        dt,
        theme,
        size,
    )
}

/// A window over a document as it was saved, sounds included.
fn rig_document(
    document: Document,
    attach: bool,
    dt: f32,
    theme: Theme,
    size: egui::Vec2,
) -> Option<Rig> {
    let fonts = match Fonts::load() {
        Ok(fonts) if ui_font::ui_font().is_some() => fonts,
        _ => {
            eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
            return None;
        }
    };
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    Locale::En.set();
    let (output, manual, notes) = noting_output();
    let mut harness = Harness::builder()
        .with_size(size)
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
            std::fs::write(&path, document.to_file()).unwrap();
            app.open_path(&path).unwrap();
            if attach {
                app.attach_playback(output);
            }
            app
        });
    harness.run();
    Some(Rig {
        harness,
        manual,
        notes,
    })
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

    /// One edit of the score, as a user's would be, seen by the next frame.
    fn apply(&mut self, commands: Vec<Command>) {
        self.harness
            .state_mut()
            .editor
            .doc_mut()
            .session_mut()
            .apply(commands)
            .unwrap();
        self.harness.step();
    }

    /// The measure at `index` of the first staff of part `part`.
    fn measure(&self, part: usize, index: usize) -> Id {
        self.app().editor.doc().session().score().parts[part].staves[0].measures[index].id
    }

    /// The chord at `event` of the first voice of that measure.
    fn chord(&self, part: usize, index: usize, event: usize) -> Id {
        let score = self.app().editor.doc().session().score();
        match &score.parts[part].staves[0].measures[index].voices[0].events[event] {
            Note::Chord(chord) => chord.id,
            other => panic!("not a chord: {other:?}"),
        }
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
    rig.space();
    assert_eq!(rig.playing(), Some(false));

    // Stopped in the second bar, where the flute rests.
    let flute = rig.part(0);
    rig.perform(Action::ShowView(flute));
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
fn a_view_change_keeps_playing() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(3);

    // The flute note that sounds goes on to its end, a slice from here. After
    // it only the cello is heard: nothing in the first bar, and the second.
    let cello = rig.part(1);
    rig.perform(Action::ShowView(cello));
    assert_eq!(rig.playing(), Some(true));
    let peaks = rig.listen(13);
    assert!(loud(&peaks[..1]), "{peaks:?}");
    // The slice after it holds the note's release.
    assert!(quiet(&peaks[2..5]), "{peaks:?}");
    assert!(loud(&peaks[7..]), "{peaks:?}");
    assert_eq!(rig.manual.opened(), 1, "nothing was opened again");

    // The other way, in the middle of the first bar: the flute plays on, and
    // the full score plays both again.
    let flute = rig.part(0);
    rig.perform(Action::ShowView(flute));
    rig.shift_space();
    rig.listen(3);
    rig.perform(Action::ShowView(View::Score));
    assert_eq!(rig.playing(), Some(true));
    let peaks = rig.listen(13);
    assert!(loud(&peaks[1..5]), "{peaks:?}");
    assert!(loud(&peaks[7..]), "{peaks:?}");
    assert_eq!(rig.manual.opened(), 1);
}

#[test]
fn an_edit_ahead_is_heard() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    assert_eq!(rig.playing(), Some(true));

    // The cello's notes in the second bar are made rests.
    let second = rig.measure(1, 1);
    rig.apply(vec![Command::SetVoices {
        measure: second,
        voices: bar(vec![rest()]).voices,
    }]);
    assert_eq!(rig.playing(), Some(true), "the edit does not stop it");
    let peaks = rig.listen(14);
    assert!(loud(&peaks[..5]), "the first bar goes on: {peaks:?}");
    assert!(quiet(&peaks[7..13]), "the second is silent: {peaks:?}");
    assert_eq!(rig.playing(), Some(false), "and the piece still ends");
    assert_eq!(rig.manual.opened(), 1);

    // And the other way: notes put where there were none are heard.
    rig.perform(Action::Undo);
    rig.shift_space();
    rig.listen(2);
    let first = rig.measure(0, 1);
    rig.apply(vec![Command::SetVoices {
        measure: first,
        voices: bar(quarters(4)).voices,
    }]);
    let cello = rig.measure(1, 1);
    rig.apply(vec![Command::SetVoices {
        measure: cello,
        voices: bar(vec![rest()]).voices,
    }]);
    let peaks = rig.listen(14);
    assert!(loud(&peaks[7..13]), "the flute plays it now: {peaks:?}");
}

#[test]
fn undo_while_playing_keeps_the_beat() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(3);
    let at = |rig: &Rig| rig.app().line().expect("playing").playhead.x;
    let start = at(&rig);

    // Each step leaves the line where it was, and the next slice moves it on.
    let mut last = start;
    for (what, action) in [
        ("an edit", None),
        ("undo", Some(Action::Undo)),
        ("redo", Some(Action::Redo)),
    ] {
        match action {
            None => rig.edit(),
            Some(action) => rig.perform(action),
        }
        assert_eq!(rig.playing(), Some(true), "{what}");
        assert!(at(&rig) >= last, "{what} did not move the line back");
        let peaks = rig.listen(1);
        assert!(loud(&peaks), "{what}: {peaks:?}");
        assert!(at(&rig) > last, "{what}: the line goes on");
        last = at(&rig);
    }
    assert_eq!(rig.manual.opened(), 1);
}

#[test]
fn losing_the_bar_stops() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(10);
    assert_eq!(rig.playing(), Some(true));

    // The second bar, where the music is, is deleted.
    rig.apply(vec![Command::RemoveMeasure { at: 1 }]);
    assert_eq!(rig.playing(), Some(false));
    assert!(rig.app().line().is_none(), "nothing is left to resume");
    let peaks = rig.listen(3);
    assert!(quiet(&peaks[1..]), "{peaks:?}");

    // Play starts at the beginning, of what is left.
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_at(0, Beats::default()));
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
fn after_a_scroll_the_page_stays_until_the_music_reaches_the_next() {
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

    // The page stays where the user put it while the music is on it.
    rig.listen(2);
    let put = rig.app().page.sheet().unwrap().min.y;
    rig.listen(2);
    assert_eq!(rig.line_page(), Some(0), "premise: still the first page");
    assert!(!rig.app().line().unwrap().follow);
    assert_eq!(rig.app().page.sheet().unwrap().min.y, put);

    // The next page comes with the music, and is followed.
    rig.listen_until_on(1);
    rig.listen(1);
    assert_eq!(rig.app().editor.index(), 1);
    assert!(rig.app().line().unwrap().follow);
}

/// A system about as tall as the window, or taller, is scrolled to once and
/// then stands still.
#[test]
fn a_tall_system_stands_still_while_it_plays() {
    let sizes = [
        vec2(1280.0, 800.0),
        vec2(1512.0, 945.0),
        vec2(1100.0, 640.0),
    ];
    for size in sizes {
        let Some(mut rig) = rig_sized(tall(), true, 1.0 / 60.0, Theme::Light, size) else {
            return;
        };
        for action in [None, Some(Action::ZoomIn), Some(Action::ZoomTo(200))] {
            if let Some(action) = action {
                rig.perform(action);
            }
            rig.shift_space();
            let mut buffer = vec![0.0; 256 * 2];
            let mut places = Vec::new();
            for _ in 0..90 {
                rig.manual.run_into(&mut buffer, 256, 2);
                rig.harness.step();
                places.push(rig.app().page.sheet().unwrap().min.y);
            }
            assert!(rig.app().line().unwrap().follow);
            let settled = &places[45..];
            assert!(
                settled.iter().all(|y| *y == settled[0]),
                "{size:?} {action:?}: {settled:?}"
            );
        }
    }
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

    // An edit that moves the measure takes the line along, drawn where the
    // measure now stands.
    let onset = onset_on(&rig, 1, stopped.playhead.x);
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
        rig.app().editor.doc().session().playhead(2, onset)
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

/// The onset in `measure` that stands at `x`, found by search: the moment of
/// the line is private to the app.
fn onset_on(rig: &Rig, measure: usize, x: f32) -> Beats {
    let session = rig.app().editor.doc().session();
    (0..=4 * 3840)
        .map(|tick| Beats::new(tick, 4 * 3840))
        .find(|onset| {
            session
                .playhead(measure, *onset)
                .is_some_and(|head| head.x == x)
        })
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
fn no_note_is_previewed_while_the_music_plays() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.harness.state_mut().editor.perform(Action::Enter);
    rig.harness.step();
    // The empty bar of the cello, under the flute's notes.
    let at = {
        let app = rig.app();
        let system = &app.editor.doc().session().layout().pages[0].systems[0];
        let staff = &system.staves[1];
        let x = staff.measures[0].content_start + 1.0;
        app.page.sheet().unwrap().min + vec2(x, staff.top + 2.0) * app.editor.zoom()
    };
    rig.harness.event(Event::PointerMoved(at));
    rig.harness.step();
    rig.harness.step();
    assert!(rig.app().page.painted_preview().is_some());
    rig.space();
    rig.harness.step();
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.app().page.painted_preview().is_none());
    rig.space();
    rig.harness.step();
    assert_eq!(rig.playing(), Some(false));
    assert!(rig.app().page.painted_preview().is_some());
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

/// A flute with a repeat over its first three bars, which are played twice:
/// the bars are 0 1 2 0 1 2 3 in the order they sound.
fn looped() -> Score {
    let mut measures: Vec<Measure> = (0..4).map(|_| bar(notes())).collect();
    measures[2].right_barline = Barline::RepeatEnd;
    let mut score = Score {
        parts: vec![Part {
            name: Some("Flute".to_owned()),
            staves: vec![Staff::new(measures)],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// A flute in which each kind of thing that can be selected stands at a
/// different moment: in the first bar a chord, a rest, a note after a grace
/// note with a lyric, and a note with a dynamic; in the second a slur.
fn marked() -> Score {
    let chord = |step: Step| Chord::single(Pitch::new(step, 0, 5), Length::new(NoteValue::Quarter));
    let mut graced = chord(Step::E);
    graced
        .graces
        .push(Grace::single(Pitch::new(Step::D, 0, 5), NoteValue::Eighth));
    graced.lyrics = vec![Lyric {
        number: 1,
        text: "la".into(),
        syllabic: Syllabic::Single,
        extend: false,
        align: LyricAlign::Center,
    }];
    let mut loud = chord(Step::F);
    loud.directions = vec![Direction {
        kind: DirectionKind::Dynamic("f".into()),
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    }];
    let first = bar(vec![
        Note::Chord(chord(Step::C)),
        Note::Rest(Rest::new(Length::new(NoteValue::Quarter))),
        Note::Chord(graced),
        Note::Chord(loud),
    ]);
    let mut score = Score {
        parts: vec![Part {
            name: Some("Flute".to_owned()),
            staves: vec![Staff::new(vec![first, bar(notes()), bar(notes())])],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.info.title = Some("Marked".to_owned());
    score.assign_ids();
    let Note::Chord(from) = &score.parts[0].staves[0].measures[1].voices[0].events[1] else {
        unreachable!()
    };
    let Note::Chord(to) = &score.parts[0].staves[0].measures[1].voices[0].events[3] else {
        unreachable!()
    };
    let slur = Spanner::new(SpannerKind::Slur, from.id, to.id);
    score.parts[0].spanners.push(slur);
    score.assign_ids();
    score
}

/// A cello that rests for four bars, which a part view draws as one, and then
/// plays two. The flute plays throughout.
fn gathered() -> Score {
    let numbered = |n: usize, events: Vec<Note>| {
        let mut measure = Measure::new(n as u32 + 1);
        let mut voice = Voice::new(1);
        voice.events = events;
        measure.voices.push(voice);
        measure
    };
    let resting = || vec![Note::Rest(Rest::new(Length::Measure))];
    let part = |name: &str, bars: Vec<Measure>| Part {
        name: Some(name.to_owned()),
        staves: vec![Staff::new(bars)],
        ..Part::default()
    };
    let mut score = Score {
        parts: vec![
            part("Flute", (0..6).map(|n| numbered(n, notes())).collect()),
            part(
                "Cello",
                (0..6)
                    .map(|n| numbered(n, if n < 4 { resting() } else { notes() }))
                    .collect(),
            ),
        ],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// The centre of the `nth` mark of `role` on the page shown, in staff spaces,
/// counted from the left, which suits a score of one system.
fn mark(rig: &Rig, role: MarkRole, nth: usize) -> Point {
    let editor = &rig.app().editor;
    let page = editor.page().unwrap();
    let whole = otofu_drawlist::Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    let mut found: Vec<_> = editor
        .doc()
        .session()
        .within(editor.index(), whole)
        .into_iter()
        .filter(|target| target.role == role)
        .collect();
    found.sort_by(|a, b| {
        (a.rect.left, a.rect.top)
            .partial_cmp(&(b.rect.left, b.rect.top))
            .unwrap()
    });
    let target = found
        .get(nth)
        .unwrap_or_else(|| panic!("premise: {role:?} number {nth} is drawn"));
    Point::new(
        (target.rect.left + target.rect.right) / 2.0,
        (target.rect.top + target.rect.bottom) / 2.0,
    )
}

/// A point on the staff line of a bar of the first system, clear of what
/// the bar holds.
fn on_bar(rig: &Rig, staff: usize, measure: usize) -> Point {
    let layout = rig.app().editor.doc().session().layout();
    let system = &layout.pages[0].systems[0];
    let bar = &system.staves[staff].measures[measure];
    Point::new(bar.right - 2.5, system.staves[staff].top + 3.0)
}

impl Rig {
    fn click(&mut self, at: Point, additive: bool) {
        self.app_mut().editor.click(at, additive, false);
        self.harness.step();
    }

    /// Selects the bars from `(staff, measure)` to `to` of the first system,
    /// and every staff of them with `stacked`, as a double-click does.
    fn select_bars(&mut self, from: (usize, usize), to: (usize, usize), stacked: bool) {
        let (first, last) = (on_bar(self, from.0, from.1), on_bar(self, to.0, to.1));
        self.click(first, false);
        if from != to {
            self.click(last, true);
        }
        if stacked {
            self.app_mut().editor.double_click(last);
            self.harness.step();
        }
        assert!(self.app().editor.holds_bars(), "premise: bars are selected");
    }

    /// The moment the line stands at, as the page's column of it.
    fn line_at(&self, measure: usize, onset: Beats) -> bool {
        let session = self.app().editor.doc().session();
        self.app().line().map(|line| line.playhead) == session.playhead(measure, onset)
    }
}

/// Plays and listens for `slices`, returning the peaks.
fn played(rig: &mut Rig, slices: usize) -> Vec<f32> {
    rig.space();
    rig.listen(slices)
}

#[test]
fn play_starts_at_the_selected_note() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let half = Beats::new(1, 2);
    let third = mark(&rig, MarkRole::Notehead, 2);
    rig.click(third, false);
    assert!(!rig.app().editor.picks().is_empty());

    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_at(0, half), "starts at the third note");
    // Two quarters of the bar are left, and the cello's bar after them.
    assert!(loud(&rig.listen(3)[1..]));
    rig.space();
    assert_eq!(rig.playing(), Some(false));

    // The note is still selected, so Play goes back to it, as for bars.
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_at(0, half), "the selection is played from again");
    rig.listen(5);
    // Shift+Space starts at the beginning with the note selected.
    rig.shift_space();
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_at(0, Beats::default()));
    rig.listen(9);
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    let stopped = rig.app().line().expect("it stopped in the second bar");

    // Nothing selected: it goes on from where it stopped.
    rig.perform(Action::Deselect);
    rig.space();
    assert_eq!(
        rig.app().line().map(|line| line.playhead),
        Some(stopped.playhead)
    );
    rig.space();

    // The title, a clef and a barline are selected but stand nowhere in the
    // music: the same.
    for role in [MarkRole::Heading, MarkRole::Clef, MarkRole::Barline] {
        let at = mark(&rig, role, 0);
        rig.click(at, false);
        assert_eq!(rig.app().editor.picks()[0].role, role);
        rig.space();
        assert_eq!(
            rig.app().line().map(|line| line.playhead),
            Some(stopped.playhead),
            "{role:?}"
        );
        rig.space();
    }
}

#[test]
fn what_is_selected_decides_where_it_starts() {
    let Some(mut rig) = rig(marked(), true) else {
        return;
    };
    let quarter = |n: i64| Beats::new(n, 4);
    // Heads in order: C, the grace note, E, F, then the second bar's four.
    let cases: [(&str, MarkRole, usize, usize, Beats); 6] = [
        ("a note", MarkRole::Notehead, 3, 0, quarter(3)),
        ("a rest", MarkRole::Rest, 0, 0, quarter(1)),
        ("a grace note", MarkRole::Notehead, 1, 0, quarter(2)),
        ("a stem", MarkRole::Stem, 2, 0, quarter(2)),
        ("a lyric", MarkRole::Lyric, 0, 0, quarter(2)),
        ("a dynamic", MarkRole::Direction, 0, 0, quarter(3)),
    ];
    for (what, role, nth, measure, onset) in cases {
        let at = mark(&rig, role, nth);
        rig.click(at, false);
        let picks = rig.app().editor.picks();
        assert_eq!(picks.len(), 1, "{what}");
        assert_eq!(picks[0].role, role, "{what}");
        rig.space();
        assert_eq!(rig.playing(), Some(true), "{what}");
        assert!(rig.line_at(measure, onset), "{what}");
        rig.space();
    }

    // A slur plays from its first chord, which is in the second bar. The first
    // one drawn is the grace note's own.
    let at = mark(&rig, MarkRole::Slur, 1);
    rig.click(at, false);
    assert_eq!(rig.app().editor.picks()[0].role, MarkRole::Slur);
    rig.space();
    assert!(rig.line_at(1, quarter(1)), "a slur");
    rig.space();

    // Of several, the earliest in the score, whichever was picked first.
    let second_bar = mark(&rig, MarkRole::Notehead, 6);
    let first_bar = mark(&rig, MarkRole::Notehead, 2);
    rig.click(second_bar, false);
    rig.click(first_bar, true);
    assert_eq!(rig.app().editor.picks().len(), 2);
    rig.space();
    assert!(rig.line_at(0, quarter(2)), "several notes");
}

/// Slices of a bar of the duet, which is two seconds long.
const BAR: usize = 8;

#[test]
fn selected_bars_play_once_and_stop() {
    let Some(mut rig) = rig(looped(), true) else {
        return;
    };
    // The second and third bars end the repeat: left to itself the score
    // would play them again after the first.
    rig.select_bars((0, 1), (0, 2), false);
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_at(1, Beats::default()));
    let peaks = rig.listen(2 * BAR - 1);
    assert!(loud(&peaks[1..]), "{peaks:?}");
    rig.listen(3);
    assert_eq!(rig.playing(), Some(false), "it stopped at the end of bar 3");
    assert!(rig.app().line().is_none(), "nothing is left to resume");
    assert!(quiet(&rig.listen(BAR)), "and nothing comes after");

    // The bars are still selected, so the next Play plays them again.
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_at(1, Beats::default()));
    assert!(loud(&rig.listen(2 * BAR - 1)[1..]));
    rig.listen(3);
    assert_eq!(rig.playing(), Some(false));

    // Shift+Space is the whole score from the beginning, selection or not.
    rig.shift_space();
    assert!(rig.line_at(0, Beats::default()));
    rig.listen(3 * BAR);
    assert_eq!(rig.playing(), Some(true), "the repeat sounds");
}

#[test]
fn a_stopped_run_of_bars_resumes_in_the_score() {
    let Some(mut rig) = rig(looped(), true) else {
        return;
    };
    rig.select_bars((0, 1), (0, 2), false);
    rig.space();
    rig.listen(BAR + 4);
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    let stopped = rig.app().line().expect("it stopped in the third bar");
    assert!(!stopped.playing);

    // Without the bars selected the score goes on from there, in the first
    // pass of that bar, so that the repeat is still ahead.
    rig.perform(Action::Deselect);
    rig.space();
    assert_eq!(
        rig.app().line().map(|line| line.playhead),
        Some(stopped.playhead)
    );
    // Half a bar and then four bars are left; the last pass would leave one
    // and a half.
    rig.listen(3 * BAR);
    assert_eq!(rig.playing(), Some(true), "the repeat comes after it");
    rig.listen(2 * BAR);
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn a_note_in_a_repeat_plays_from_its_first_pass() {
    let Some(mut rig) = rig(looped(), true) else {
        return;
    };
    // The first note of the second bar, which sounds twice.
    let at = mark(&rig, MarkRole::Notehead, 4);
    rig.click(at, false);
    rig.space();
    assert!(rig.line_at(1, Beats::default()));
    // Bars 2 3 1 2 3 4 are six bars: from the last pass it would be over
    // after three.
    rig.listen(4 * BAR);
    assert_eq!(rig.playing(), Some(true));
    rig.listen(3 * BAR);
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn bars_of_one_staff_play_alone() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // The cello rests in the first bar, where the flute plays: the flute is
    // not part of what was selected.
    rig.select_bars((1, 0), (1, 0), false);
    let peaks = played(&mut rig, BAR - 1);
    assert!(quiet(&peaks), "{peaks:?}");
    rig.listen(3);
    assert_eq!(rig.playing(), Some(false));

    rig.select_bars((0, 0), (0, 0), false);
    let peaks = played(&mut rig, BAR - 1);
    assert!(loud(&peaks[1..]), "{peaks:?}");
    rig.listen(3);
    assert_eq!(rig.playing(), Some(false));

    // The second bar of the flute is rests, and the cello plays there.
    rig.select_bars((0, 1), (0, 1), false);
    let peaks = played(&mut rig, BAR - 1);
    assert!(quiet(&peaks), "{peaks:?}");
}

#[test]
fn a_range_over_several_staves_plays_each_of_them() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.select_bars((0, 0), (1, 1), false);
    let peaks = played(&mut rig, 2 * BAR - 1);
    let (flute, cello) = (&peaks[1..BAR - 1], &peaks[BAR + 1..]);
    assert!(loud(flute) && loud(cello), "{peaks:?}");
    rig.listen(3);
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn bars_of_every_staff_play_together() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // One bar of the top staff, which a double-click makes every staff's.
    rig.select_bars((0, 0), (0, 1), false);
    let peaks = played(&mut rig, 2 * BAR - 1);
    assert!(
        loud(&peaks[1..BAR - 1]) && quiet(&peaks[BAR + 1..]),
        "{peaks:?}"
    );
    rig.space();
    rig.select_bars((0, 0), (0, 1), true);
    let stacked = rig.app().editor.picked_bars().len();
    assert_eq!(stacked, 4, "premise: both staves of both bars");
    let peaks = played(&mut rig, 2 * BAR - 1);
    assert!(
        loud(&peaks[1..BAR - 1]) && loud(&peaks[BAR + 1..]),
        "{peaks:?}"
    );
    rig.listen(3);
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn a_part_view_plays_the_bars_of_that_part_alone() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let cello = rig.part(1);
    rig.perform(Action::ShowView(cello));
    rig.select_bars((0, 0), (0, 1), true);
    let peaks = played(&mut rig, 2 * BAR - 1);
    // The flute plays the first bar, and is not in this view.
    assert!(
        quiet(&peaks[1..BAR - 1]) && loud(&peaks[BAR + 1..]),
        "{peaks:?}"
    );
}

#[test]
fn a_gathered_rest_plays_for_every_bar_it_stands_for() {
    let Some(mut rig) = rig(gathered(), true) else {
        return;
    };
    let cello = rig.part(1);
    rig.perform(Action::ShowView(cello));
    rig.select_bars((0, 0), (0, 0), false);
    let held = rig.app().editor.picked_bars();
    assert_eq!(held.len(), 1, "premise: one drawn bar");
    rig.space();
    // Four bars of rest, in which nothing sounds, and then it stops before
    // the two bars the cello plays.
    let peaks = rig.listen(4 * BAR - 4);
    assert!(quiet(&peaks), "{peaks:?}");
    assert_eq!(rig.playing(), Some(true));
    rig.listen(8);
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn selecting_while_it_plays_does_not_disturb_it() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    let before = rig.app().line().expect("playing").playhead;

    // A note, then bars: the sound and the line go on.
    let note = mark(&rig, MarkRole::Notehead, 0);
    rig.click(note, false);
    let peaks = rig.listen(1);
    assert!(loud(&peaks), "{peaks:?}");
    rig.select_bars((1, 1), (1, 1), false);
    let peaks = rig.listen(1);
    assert!(loud(&peaks), "{peaks:?}");
    assert_eq!(rig.playing(), Some(true));
    let after = rig.app().line().expect("playing");
    assert!(after.playing && after.playhead.x > before.x);

    // Space stops, and the next Space plays what is selected.
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_at(1, Beats::default()));
}

#[test]
fn a_start_in_the_middle_is_followed() {
    let Some(mut rig) = rig(long(), true) else {
        return;
    };
    let pages = rig.app().editor.doc().session().page_count();
    assert!(pages > 1, "premise");
    rig.perform(Action::NextPage);
    let at = mark(&rig, MarkRole::Notehead, 0);
    rig.click(at, false);
    let start = rig.app().editor.index();
    assert_eq!(start, 1);
    rig.perform(Action::PreviousPage);
    assert_eq!(rig.app().editor.index(), 0);

    // Play brings the page where the music is, from the first frame.
    rig.space();
    assert_eq!(rig.line_page(), Some(1));
    assert_eq!(rig.app().editor.index(), 1);
    let first = rig.app().line().expect("playing");
    assert!(first.follow);
    rig.listen(8);
    let later = rig.app().line().expect("playing");
    assert!(later.playhead.x != first.playhead.x || later.playhead.top != first.playhead.top);
    assert_eq!(rig.playing(), Some(true));

    // Turning the page by hand ends the following, as it does from the start.
    rig.perform(Action::PreviousPage);
    rig.listen(1);
    assert_eq!(rig.app().editor.index(), 0);
    assert!(!rig.app().line().expect("playing").follow);
}

/// Plays the cello's part to a quarter and a half into its second bar, which
/// is silent anywhere else, so that only the right place is heard. Returns
/// the onset in that bar.
fn in_the_cellos_second_bar(rig: &mut Rig) -> Beats {
    let cello = rig.part(1);
    rig.perform(Action::ShowView(cello));
    rig.space();
    rig.listen(11);
    assert_eq!(rig.playing(), Some(true));
    let line = rig.app().line().expect("playing");
    onset_on(rig, 1, line.playhead.x)
}

/// What is heard after an edit that moved the moment: the note that sounded
/// is cut, the next one starts, and the piece ends after the five slices it
/// has left.
fn goes_on_for_the_rest_of_the_bar(rig: &mut Rig) {
    let peaks = rig.listen(5);
    assert!(loud(&peaks[1..]), "{peaks:?}");
    assert_eq!(rig.playing(), Some(false), "it ends where the bar does");
}

#[test]
fn bars_put_in_before_the_moment_move_it_along() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let onset = in_the_cellos_second_bar(&mut rig);
    rig.apply(vec![Command::InsertMeasure {
        at: 0,
        measures: Vec::new(),
    }]);
    assert_eq!(rig.playing(), Some(true));
    // By index it would be the flute's bar, which the cello view does not
    // play, and the line would be there.
    assert!(rig.line_at(2, onset));
    goes_on_for_the_rest_of_the_bar(&mut rig);
}

#[test]
fn bars_taken_out_before_the_moment_move_it_along() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let onset = in_the_cellos_second_bar(&mut rig);
    rig.apply(vec![Command::RemoveMeasure { at: 0 }]);
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_at(0, onset));
    goes_on_for_the_rest_of_the_bar(&mut rig);
}

#[test]
fn bars_made_longer_or_shorter_before_the_moment_move_it_along() {
    for (what, quarters_in_the_bar) in [("longer", 6), ("shorter", 2)] {
        let Some(mut rig) = rig(duet(), true) else {
            return;
        };
        let onset = in_the_cellos_second_bar(&mut rig);
        // The flute's first bar, which sets how long that bar is.
        let first = rig.measure(0, 0);
        rig.apply(vec![Command::SetVoices {
            measure: first,
            voices: bar(quarters(quarters_in_the_bar)).voices,
        }]);
        assert_eq!(rig.playing(), Some(true), "{what}");
        assert!(rig.line_at(1, onset), "{what}");

        // Undone, the bar is as it was and so is the moment.
        rig.perform(Action::Undo);
        assert_eq!(rig.playing(), Some(true), "undone {what}");
        assert!(rig.line_at(1, onset), "undone {what}");
        goes_on_for_the_rest_of_the_bar(&mut rig);
    }
}

#[test]
fn a_tempo_mark_before_or_at_the_moment_changes_the_pace() {
    // The first chord of the flute's first bar, and the second chord of the
    // cello's second bar, where the note that sounds began.
    for (what, part, bar, chord) in [("before", 0, 0, 0), ("at", 1, 1, 1)] {
        let Some(mut rig) = rig(duet(), true) else {
            return;
        };
        rig.space();
        rig.listen(11);
        let event = rig.chord(part, bar, chord);
        rig.apply(vec![Command::SetDirections {
            event,
            directions: vec![tempo_mark("240")],
        }]);
        assert_eq!(rig.playing(), Some(true), "{what}");
        // Twice as fast: the five slices that are left take two and a half.
        rig.listen(2);
        assert_eq!(rig.playing(), Some(true), "{what}");
        rig.listen(1);
        assert_eq!(rig.playing(), Some(false), "{what}");
    }

    // Undone before a callback, it is the old pace.
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(11);
    let event = rig.chord(0, 0, 0);
    rig.apply(vec![Command::SetDirections {
        event,
        directions: vec![tempo_mark("240")],
    }]);
    rig.perform(Action::Undo);
    rig.listen(4);
    assert_eq!(rig.playing(), Some(true));
    rig.listen(2);
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn a_repeat_added_or_taken_out_keeps_the_moment() {
    let Some(mut rig) = rig(looped(), true) else {
        return;
    };
    // Without the repeat the four bars are heard once. In the fourth, a
    // repeat over the first three is put in: the bar is still the one heard.
    let end = rig.measure(0, 2);
    rig.apply(vec![Command::SetRightBarline {
        measure: end,
        barline: Barline::Regular,
    }]);
    rig.space();
    rig.listen(3 * BAR + 2);
    let line = rig.app().line().expect("playing");
    let onset = onset_on(&rig, 3, line.playhead.x);
    rig.apply(vec![Command::SetRightBarline {
        measure: end,
        barline: Barline::RepeatEnd,
    }]);
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_at(3, onset), "the fourth bar, in its only time");
    // The repeat is behind it, so it still has the rest of the bar to play.
    rig.listen(5);
    assert_eq!(rig.playing(), Some(true));
    rig.perform(Action::Undo);
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.app().line().is_some_and(|line| line.playing));
    rig.listen(2);
    assert_eq!(rig.playing(), Some(false));

    // With it, the first bar's second time is the first bar: the repeat is
    // taken out while in it, and the music goes on there.
    rig.perform(Action::Redo);
    rig.shift_space();
    rig.listen(3 * BAR + 2);
    let line = rig.app().line().expect("playing");
    let onset = onset_on(&rig, 0, line.playhead.x);
    rig.apply(vec![Command::SetRightBarline {
        measure: end,
        barline: Barline::Regular,
    }]);
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_at(0, onset));
    rig.listen(4 * BAR - 4);
    assert_eq!(rig.playing(), Some(true));
    rig.listen(4);
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn a_run_of_bars_goes_on_through_edits_and_ends_with_its_bars() {
    // The second and third bars, from the beginning of the second.
    let play = || -> Option<Rig> {
        let mut rig = rig(looped(), true)?;
        rig.select_bars((0, 1), (0, 2), false);
        rig.space();
        rig.listen(4);
        assert_eq!(rig.playing(), Some(true));
        Some(rig)
    };

    // A bar put in before them moves them, and they are all that is heard.
    let Some(mut rig) = play() else { return };
    let line = rig.app().line().expect("playing");
    let onset = onset_on(&rig, 1, line.playhead.x);
    rig.apply(vec![Command::InsertMeasure {
        at: 0,
        measures: Vec::new(),
    }]);
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_at(2, onset));
    rig.listen(2 * BAR - 4 - 2);
    assert_eq!(rig.playing(), Some(true));
    rig.listen(3);
    assert_eq!(rig.playing(), Some(false), "it ends with the third bar");

    // The last of them taken out: it ends with the first.
    let Some(mut rig) = play() else { return };
    rig.apply(vec![Command::RemoveMeasure { at: 2 }]);
    assert_eq!(rig.playing(), Some(true));
    rig.listen(2);
    assert_eq!(rig.playing(), Some(true));
    rig.listen(3);
    assert_eq!(rig.playing(), Some(false));

    // The one that is heard taken out: it stops, and nothing is left to
    // resume.
    let Some(mut rig) = play() else { return };
    rig.apply(vec![Command::RemoveMeasure { at: 1 }]);
    assert_eq!(rig.playing(), Some(false));
    assert!(rig.app().line().is_none());

    // Every bar of the run taken out: nothing plays.
    let Some(mut rig) = play() else { return };
    rig.apply(vec![
        Command::RemoveMeasure { at: 2 },
        Command::RemoveMeasure { at: 1 },
    ]);
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn a_renamed_part_goes_on_with_its_instrument_until_the_next_play() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    let part = &rig.app().editor.doc().session().score().parts[0];
    let (part, label) = (part.id, PartLabel::of(part));
    rig.apply(vec![Command::SetPartLabel {
        part,
        label: PartLabel {
            name: Some("Violin".to_owned()),
            abbreviation: None,
            ..label
        },
    }]);
    assert_eq!(rig.playing(), Some(true));
    assert!(loud(&rig.listen(3)));
    assert_eq!(
        rig.manual.opened(),
        1,
        "the instruments are not loaded again"
    );

    // The next Play sets them up for the new names, which opens them again
    // only because the sounds differ.
    rig.space();
    rig.shift_space();
    assert_eq!(rig.playing(), Some(true));
    assert_eq!(rig.manual.opened(), 2);
    assert!(loud(&rig.listen(3)[1..]));
}

#[test]
fn the_notice_the_following_and_the_idle_stop_survive_an_edit() {
    // The page keeps following the line through an edit.
    let Some(mut rig) = rig(quick(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    rig.edit();
    assert!(rig.app().line().expect("playing").follow);
    rig.listen_until_on(1);
    assert_eq!(rig.app().editor.index(), 1);
    assert!(rig.app().line().expect("playing").follow);

    // A device that stops calling is noticed after it.
    rig.wait(10);
    assert_eq!(rig.playing(), Some(false));
    assert!(rig.noticed());
    rig.harness.get_by_label(tr(Msg::VersionOk)).click();
    rig.harness.step();
    rig.harness.step();
    assert_eq!(rig.manual.streams(), 0);

    // And an idle stream is closed after the music has been edited.
    let Some(mut second) = self::rig(duet(), true) else {
        return;
    };
    let rig = &mut second;
    rig.space();
    rig.listen(2);
    rig.edit();
    rig.listen(1);
    rig.space();
    rig.listen(2);
    assert!(rig.manual.running());
    rig.wait(42);
    assert!(!rig.manual.running(), "the idle stream stopped");
    assert_eq!(rig.repaint_delay(), Duration::MAX);
}

/// Part, key and whether it began, for each note event the instrument was
/// given, whichever unit.
fn events(rig: &mut Rig) -> Vec<(bool, u8, u8)> {
    rig.notes
        .take()
        .into_iter()
        .map(|(_, on, channel, key)| (on, channel, key))
        .collect()
}

/// The note-ons among `events`, as (channel, key).
fn begun(events: &[(bool, u8, u8)]) -> Vec<(u8, u8)> {
    events
        .iter()
        .filter(|event| event.0)
        .map(|event| (event.1, event.2))
        .collect()
}

/// Runs the stream for `slices` quarters of a second and returns the note
/// events that came. A note ends half a second after it began.
fn sounded(rig: &mut Rig, slices: usize) -> Vec<(bool, u8, u8)> {
    rig.listen(slices);
    events(rig)
}

/// Whole-measure rests in two bars: somewhere to enter a note.
fn silent() -> Score {
    let mut score = Score {
        parts: vec![Part {
            name: Some("Flute".to_owned()),
            staves: vec![Staff::new(vec![bar(vec![rest()]), bar(vec![rest()])])],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// A piano with a chord of three notes, one of ten and one of eleven, and a
/// rest.
fn stacked() -> Score {
    let chord_of = |steps: &[(Step, i8)]| {
        let mut chord = Chord::single(
            Pitch::new(steps[0].0, 0, steps[0].1),
            Length::new(NoteValue::Quarter),
        );
        for &(step, octave) in &steps[1..] {
            chord
                .notes
                .push(otofu_model::Note::new(Pitch::new(step, 0, octave)));
        }
        Note::Chord(chord)
    };
    let tower = |count: usize| -> Vec<(Step, i8)> {
        let steps = [
            Step::C,
            Step::D,
            Step::E,
            Step::F,
            Step::G,
            Step::A,
            Step::B,
        ];
        (0..count)
            .map(|n| (steps[n % 7], 3 + (n / 7) as i8))
            .collect()
    };
    let mut score = Score {
        parts: vec![Part {
            name: Some("Piano".to_owned()),
            staves: vec![Staff::new(vec![bar(vec![
                chord_of(&[(Step::C, 4), (Step::E, 4), (Step::G, 4)]),
                chord_of(&tower(10)),
                chord_of(&tower(11)),
                rest(),
            ])])],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// A point on the `nth` stem that is not over a notehead: its end that a
/// chord's heads do not reach.
fn stem_tip(rig: &Rig, nth: usize) -> Point {
    let editor = &rig.app().editor;
    let page = editor.page().unwrap();
    let whole = otofu_drawlist::Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    let targets = editor.doc().session().within(editor.index(), whole);
    let mut stems: Vec<_> = targets
        .iter()
        .filter(|target| target.role == MarkRole::Stem)
        .collect();
    stems.sort_by(|a, b| a.rect.left.partial_cmp(&b.rect.left).unwrap());
    let stem = stems[nth].rect;
    let x = (stem.left + stem.right) / 2.0;
    let free = |y: f32| {
        !targets.iter().any(|target| {
            target.role == MarkRole::Notehead
                && target.rect.left <= x
                && x <= target.rect.right
                && target.rect.top <= y
                && y <= target.rect.bottom
        })
    };
    [stem.top + 0.3, stem.bottom - 0.3]
        .into_iter()
        .find(|&y| free(y))
        .map(|y| Point::new(x, y))
        .expect("an end of the stem is clear of the heads")
}

#[test]
fn clicking_a_note_sounds_it() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // Nothing opens until there is a sound to make.
    assert_eq!(rig.manual.opened(), 0);

    // The cello's first note, C5 on the second channel of the first unit.
    let cello = mark(&rig, MarkRole::Notehead, 4);
    rig.click(cello, false);
    assert_eq!((rig.manual.opened(), rig.manual.streams()), (1, 1));
    assert_eq!(
        sounded(&mut rig, 1),
        [(true, 1, 72)],
        "the click's note, once"
    );
    // It ends by itself, half a second after it began.
    assert_eq!(sounded(&mut rig, 3), [(false, 1, 72)]);

    // Another note ends the one before when it is clicked in time.
    let flute = mark(&rig, MarkRole::Notehead, 0);
    rig.click(flute, false);
    rig.listen(1);
    rig.click(cello, false);
    let second = sounded(&mut rig, 1);
    assert_eq!(
        second,
        [(true, 0, 72), (false, 0, 72), (true, 1, 72)],
        "{second:?}"
    );
    assert_eq!(rig.manual.opened(), 1);
}

#[test]
fn clicking_a_stem_sounds_its_chord_and_a_notehead_alone() {
    let Some(mut rig) = rig(stacked(), true) else {
        return;
    };
    let stem = stem_tip(&rig, 0);
    rig.click(stem, false);
    let mut chord = begun(&sounded(&mut rig, 1));
    chord.sort();
    assert_eq!(chord, [(0, 60), (0, 64), (0, 67)]);

    // One of its heads sounds alone. The top one is the third.
    let heads: Vec<_> = (0..3)
        .map(|nth| mark(&rig, MarkRole::Notehead, nth))
        .collect();
    let top = heads
        .iter()
        .min_by(|a, b| a.y.partial_cmp(&b.y).unwrap())
        .unwrap();
    rig.click(*top, false);
    assert_eq!(begun(&sounded(&mut rig, 1)), [(0, 67)]);
}

#[test]
fn a_chord_of_more_than_ten_notes_is_noise_and_stays_silent() {
    let Some(mut rig) = rig(stacked(), true) else {
        return;
    };
    let ten = stem_tip(&rig, 1);
    rig.click(ten, false);
    assert_eq!(begun(&sounded(&mut rig, 1)).len(), 10);

    let eleven = stem_tip(&rig, 2);
    rig.click(eleven, false);
    assert_eq!(begun(&sounded(&mut rig, 1)).len(), 0);
    // Silent, but the click selected the chord all the same.
    assert_eq!(rig.app().editor.picks().len(), 1);
}

#[test]
fn entering_a_note_sounds_it() {
    let Some(mut rig) = rig(silent(), true) else {
        return;
    };
    rig.app_mut().editor.perform(Action::Enter);
    let at = on_bar(&rig, 0, 0);
    rig.click(at, false);

    let picks = rig.app().editor.picks();
    let Some(Reading::Note {
        placement: NotePlacement::Pitched(pitch),
        ..
    }) = picks.first().and_then(|pick| pick.reading)
    else {
        panic!("premise: the entered note is selected");
    };
    let key = u8::try_from(pitch.midi_number()).unwrap();
    assert_eq!(begun(&sounded(&mut rig, 1)), [(0, key)], "once");

    // A second entry sounds its own note, and the first ends.
    let at = on_bar(&rig, 0, 1);
    rig.click(at, false);
    let events = sounded(&mut rig, 1);
    assert_eq!(
        events.iter().filter(|event| event.0).count(),
        1,
        "{events:?}"
    );
}

#[test]
fn moving_a_note_sounds_it() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let note = mark(&rig, MarkRole::Notehead, 0);
    rig.click(note, false);
    assert_eq!(begun(&sounded(&mut rig, 3)), [(0, 72)]);

    // The arrow keys, a step and then an octave.
    rig.perform(Action::PitchUp);
    assert_eq!(begun(&sounded(&mut rig, 3)), [(0, 74)]);
    rig.perform(Action::OctaveDown);
    assert_eq!(begun(&sounded(&mut rig, 3)), [(0, 62)]);

    // A drag sounds the note when it is dropped, not while it is carried.
    let note = mark(&rig, MarkRole::Notehead, 0);
    assert!(rig.app_mut().editor.grab(note));
    rig.app_mut().editor.drag(2);
    rig.harness.step();
    assert!(sounded(&mut rig, 1).is_empty());
    rig.app_mut().editor.drop_at(2);
    rig.harness.step();
    assert_eq!(begun(&sounded(&mut rig, 1)), [(0, 65)]);

    // A drag that comes back where it began changes nothing and is silent.
    let note = mark(&rig, MarkRole::Notehead, 0);
    assert!(rig.app_mut().editor.grab(note));
    rig.app_mut().editor.drag(1);
    rig.app_mut().editor.drop_at(0);
    rig.harness.step();
    assert!(begun(&sounded(&mut rig, 3)).is_empty());
}

/// Selects the heads from the `first`th to the one before `last` in a marquee,
/// which is how several notes are held; a click on a stem holds the chord only.
fn sweep_heads(rig: &mut Rig, first: usize, last: usize) {
    let heads: Vec<_> = (first..last)
        .map(|nth| mark(rig, MarkRole::Notehead, nth))
        .collect();
    let (left, right) = heads
        .iter()
        .fold((f32::MAX, f32::MIN), |(left, right), head| {
            (left.min(head.x), right.max(head.x))
        });
    let (top, bottom) = heads
        .iter()
        .fold((f32::MAX, f32::MIN), |(top, bottom), head| {
            (top.min(head.y), bottom.max(head.y))
        });
    let area = otofu_drawlist::Rect::new(left - 0.9, top - 0.9, right + 0.9, bottom + 0.9);
    rig.app_mut().editor.sweep(area, false);
    rig.harness.step();
    let picked = rig.app().editor.picks().len();
    assert!(picked >= last - first, "premise: {picked} of the heads");
}

#[test]
fn several_notes_moved_at_once_sound_together() {
    let Some(mut rig) = rig(stacked(), true) else {
        return;
    };
    // Selecting is silent, and so is a click on a stem that selects the chord.
    sweep_heads(&mut rig, 0, 3);
    assert!(sounded(&mut rig, 1).is_empty());

    rig.perform(Action::PitchUp);
    let mut chord = begun(&sounded(&mut rig, 1));
    chord.sort();
    assert_eq!(chord, [(0, 62), (0, 65), (0, 69)]);

    // Ten notes are the most one gesture sounds; eleven stay silent.
    rig.listen(3);
    events(&mut rig);
    sweep_heads(&mut rig, 3, 13);
    rig.perform(Action::PitchUp);
    assert_eq!(begun(&sounded(&mut rig, 1)).len(), 10);
    rig.listen(3);
    events(&mut rig);
    sweep_heads(&mut rig, 13, 24);
    rig.perform(Action::PitchUp);
    assert!(sounded(&mut rig, 3).is_empty());
}

#[test]
fn clicking_a_slur_is_silent() {
    let Some(mut rig) = rig(marked(), true) else {
        return;
    };
    let slur = mark(&rig, MarkRole::Slur, 0);
    rig.click(slur, false);
    assert!(
        !rig.app().editor.picks().is_empty(),
        "premise: it is picked"
    );
    assert!(sounded(&mut rig, 3).is_empty());
    assert_eq!(rig.manual.opened(), 0, "nothing was opened for it");

    // Nor is a rest, a dynamic, a lyric, an accidental-free grace flag, or
    // anything but a note's head and a chord's stem.
    for role in [MarkRole::Rest, MarkRole::Lyric, MarkRole::Direction] {
        let at = mark(&rig, role, 0);
        rig.click(at, false);
        assert!(sounded(&mut rig, 3).is_empty(), "{role:?}");
    }
    assert_eq!(rig.manual.opened(), 0);
}

#[test]
fn a_grace_note_sounds_as_it_would_play() {
    let Some(mut rig) = rig(marked(), true) else {
        return;
    };
    // D5 is the grace note before the third chord, E5, which is the third
    // head from the left once the grace note's own is counted.
    let grace = mark(&rig, MarkRole::Notehead, 1);
    rig.click(grace, false);
    assert_eq!(begun(&sounded(&mut rig, 1)), [(0, 74)]);
}

#[test]
fn selecting_and_editing_without_a_note_in_hand_is_silent() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // A block of bars, with Shift to extend it, and a marquee.
    rig.select_bars((0, 0), (0, 1), false);
    let sheet = rig.app().editor.picks().len();
    assert_eq!(sheet, 1);
    rig.perform(Action::PitchUp);
    rig.perform(Action::OctaveDown);
    // The same keys on bars change the notes in them, and nobody hears it.
    assert!(rig.app().editor.doc().session().can_undo(), "premise");
    assert!(sounded(&mut rig, 3).is_empty());

    // Copy and paste over the bars, undo and redo.
    let copied = rig.app().editor.copied().unwrap();
    rig.app_mut().editor.paste(&copied);
    rig.harness.step();
    rig.perform(Action::Undo);
    rig.perform(Action::Redo);
    rig.perform(Action::Undo);
    assert!(sounded(&mut rig, 3).is_empty());

    // A marquee and a Shift click select, and neither sounds.
    let from = mark(&rig, MarkRole::Notehead, 0);
    let to = mark(&rig, MarkRole::Notehead, 3);
    let area = otofu_drawlist::Rect::new(from.x - 2.0, from.y - 5.0, to.x + 2.0, to.y + 5.0);
    rig.app_mut().editor.sweep(area, false);
    rig.harness.step();
    assert!(
        !rig.app().editor.picks().is_empty(),
        "premise: it picked notes"
    );
    let other = mark(&rig, MarkRole::Notehead, 5);
    rig.click(other, true);
    assert!(sounded(&mut rig, 3).is_empty());

    // Deleting and resting are no notes either.
    rig.perform(Action::Rest);
    assert!(sounded(&mut rig, 3).is_empty());
    assert_eq!(rig.manual.opened(), 0, "nothing was ever opened");
}

#[test]
fn notes_are_silent_when_turned_off() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.app_mut().prefs.sound_notes = false;
    let note = mark(&rig, MarkRole::Notehead, 0);
    rig.click(note, false);
    rig.perform(Action::PitchUp);
    rig.app_mut().editor.perform(Action::Enter);
    let at = on_bar(&rig, 0, 1);
    rig.click(at, false);
    assert!(sounded(&mut rig, 3).is_empty());
    assert_eq!(rig.manual.opened(), 0);

    // Turned on again, the next gesture is heard, and the earlier ones are
    // not remembered.
    rig.app_mut().prefs.sound_notes = true;
    rig.app_mut().editor.perform(Action::Select);
    let note = mark(&rig, MarkRole::Notehead, 1);
    rig.click(note, false);
    assert_eq!(begun(&sounded(&mut rig, 1)), [(0, 72)]);
}

#[test]
fn nothing_changes_without_an_output() {
    let Some(mut rig) = rig(duet(), false) else {
        return;
    };
    let note = mark(&rig, MarkRole::Notehead, 0);
    rig.click(note, false);
    rig.perform(Action::PitchUp);
    assert_eq!(rig.manual.opened(), 0);
    assert!(rig.app().editor.picks().len() == 1);
    // What was heard is not kept for later.
    assert!(rig.app_mut().editor.take_heard().is_empty());
    assert_eq!(rig.playing(), None);
}

#[test]
fn nothing_sounds_while_it_plays_and_the_line_stays_where_it_was() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(2);
    events(&mut rig);
    let before = rig.app().line();

    // A note clicked while the music plays does not join it.
    let note = mark(&rig, MarkRole::Notehead, 3);
    rig.click(note, false);
    rig.perform(Action::PitchUp);
    rig.listen(1);
    assert_eq!(rig.playing(), Some(true));
    // Only the music's own next note began in that quarter of a second.
    assert!(begun(&events(&mut rig)).len() <= 1);
    assert!(rig.app().line().is_some() && before.is_some());

    // Stopped, the line stays where it stopped when a note is clicked.
    rig.space();
    let stopped = rig.app().line();
    assert!(stopped.is_some());
    events(&mut rig);
    let note = mark(&rig, MarkRole::Notehead, 2);
    rig.click(note, false);
    assert_eq!(begun(&sounded(&mut rig, 1)), [(0, 72)]);
    assert_eq!(rig.app().line(), stopped);
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn a_play_right_after_a_click_does_not_cut_the_note_it_starts_on() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // The first note, selected by the click, is where Play starts.
    let note = mark(&rig, MarkRole::Notehead, 0);
    rig.click(note, false);
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    let events = sounded(&mut rig, 3);
    // The click's note, its end, the music's first note, and then nothing
    // until that note ends by itself.
    assert_eq!(
        events[..3],
        [(true, 0, 72), (false, 0, 72), (true, 0, 72)],
        "{events:?}"
    );
    assert!(
        events[3..]
            .iter()
            .all(|event| event.1 == 0 && event.2 == 72)
    );
    assert!(loud(&rig.listen(1)));
}

#[test]
fn a_device_that_cannot_be_opened_is_no_notice_and_not_asked_at_every_click() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.manual.fail_open(true);
    let note = mark(&rig, MarkRole::Notehead, 0);
    rig.click(note, false);
    assert!(!rig.app().asking(), "the click is no occasion for a notice");
    assert_eq!(rig.manual.opened(), 0);

    // The device is back, but the next clicks within five seconds do not look.
    rig.manual.fail_open(false);
    rig.click(note, false);
    rig.wait(4);
    rig.click(note, false);
    assert_eq!(rig.manual.opened(), 0);
    rig.wait(24);
    rig.click(note, false);
    assert_eq!(rig.manual.opened(), 1);
    assert_eq!(begun(&sounded(&mut rig, 1)), [(0, 72)]);
    // Play does not wait for it either.
    assert!(!rig.app().asking());
}

#[test]
fn a_note_after_the_idle_stop_opens_nothing_again_and_the_window_rests() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let note = mark(&rig, MarkRole::Notehead, 0);
    rig.click(note, false);
    // The frame that ends the note is asked for.
    assert!(rig.repaint_delay() <= Duration::from_millis(500));
    rig.listen(3);
    assert!(rig.manual.running());
    assert!(rig.repaint_delay() <= Duration::from_secs(10));
    rig.wait(42);
    assert!(!rig.manual.running(), "the idle stream stopped");
    assert_eq!(rig.repaint_delay(), Duration::MAX, "and the window sleeps");
    events(&mut rig);

    rig.click(note, false);
    assert!(rig.manual.running());
    assert_eq!(begun(&sounded(&mut rig, 1)), [(0, 72)]);
    assert_eq!((rig.manual.opened(), rig.manual.streams()), (1, 1));
}

/// Where `at`, in staff spaces on the page shown, is on the screen.
fn on_screen(rig: &Rig, at: Point) -> egui::Pos2 {
    let sheet = rig.app().page.sheet().expect("the page was drawn");
    sheet.min + vec2(at.x, at.y) * rig.app().editor.zoom()
}

impl Rig {
    fn press(&self, at: egui::Pos2, pressed: bool) {
        self.harness.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
}

#[test]
fn a_click_and_a_drag_of_the_pointer_sound_the_note_and_ask_for_the_frame_that_ends_it() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let head = mark(&rig, MarkRole::Notehead, 0);
    let at = on_screen(&rig, head);
    rig.harness.event(Event::PointerMoved(at));
    rig.harness.step();

    // A click, as the pointer makes one.
    rig.press(at, true);
    rig.harness.step();
    rig.press(at, false);
    rig.harness.step();
    // In the frame of the release, not one later.
    assert_eq!(rig.manual.opened(), 1);
    // The window is asked for a frame, so that the note can end, whatever
    // else is going on: nothing else needs one here.
    assert!(rig.repaint_delay() <= Duration::from_millis(500));
    assert_eq!(events(&mut rig), []);
    assert_eq!(sounded(&mut rig, 1), [(true, 0, 72)]);
    assert_eq!(sounded(&mut rig, 3), [(false, 0, 72)]);

    // A drag up by a whole space, to E5, which sounds where it is dropped.
    rig.press(at, true);
    rig.harness.step();
    let up = at - vec2(0.0, rig.app().editor.zoom());
    rig.harness.event(Event::PointerMoved(up));
    rig.harness.step();
    assert!(rig.app().editor.dragging());
    assert!(
        sounded(&mut rig, 1).is_empty(),
        "nothing while it is carried"
    );
    rig.press(up, false);
    rig.harness.step();
    assert!(rig.repaint_delay() <= Duration::from_millis(500));
    assert_eq!(sounded(&mut rig, 1), [(true, 0, 76)]);
    assert_eq!(sounded(&mut rig, 3), [(false, 0, 76)]);
}

/// A moment of a bar, in whole notes.
fn at(num: i64, den: i64) -> Beats {
    Beats::new(num, den)
}

impl Rig {
    /// Whether the line stands at `onset` of `measure`, give or take the
    /// buffer that the ear trails the engine by: 0.1 of the 5 that a slice
    /// moves it.
    fn line_near(&self, measure: usize, onset: Beats) -> bool {
        let session = self.app().editor.doc().session();
        let (Some(line), Some(wanted)) = (self.app().line(), session.playhead(measure, onset))
        else {
            return false;
        };
        line.playhead.page == wanted.page && (line.playhead.x - wanted.x).abs() < 0.5
    }

    /// Chooses a speed, as the menu does, and shows the frame.
    fn speed(&mut self, percent: u32) {
        self.perform(Action::Speed(percent));
    }

    /// A speed and edits that reach the window in one frame.
    fn speed_with(&mut self, percent: u32, commands: Vec<Command>) {
        let ctx = self.ctx();
        self.app_mut().perform(&ctx, Action::Speed(percent));
        self.app_mut()
            .editor
            .doc_mut()
            .session_mut()
            .apply(commands)
            .unwrap();
        self.harness.step();
    }

    /// Runs the stream a slice at a time and counts the notes that began in
    /// each.
    fn begun_per_slice(&mut self, slices: usize) -> Vec<usize> {
        (0..slices)
            .map(|_| begun(&sounded(self, 1)).len())
            .collect()
    }
}

#[test]
fn half_speed_hears_half_the_ticks() {
    let Some(mut whole) = rig(duet(), true) else {
        return;
    };
    let Some(mut half) = rig(duet(), true) else {
        return;
    };
    half.speed(50);
    whole.space();
    half.space();
    whole.listen(4);
    half.listen(4);
    assert!(whole.line_near(0, at(1, 2)));
    assert!(half.line_near(0, at(1, 4)));
    half.listen(4);
    assert!(half.line_near(0, at(1, 2)));
}

#[test]
fn speed_changes_while_playing() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    assert_eq!(rig.begun_per_slice(1), [1]);
    assert!(rig.line_near(0, at(1, 8)));

    rig.speed(50);
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_near(0, at(1, 8)), "the moment heard stays");
    // The note that sounds goes on, and the second begins where the first
    // ends: half a second of the stream away, not a quarter.
    assert_eq!(rig.begun_per_slice(3), [0, 0, 1]);
    assert!(rig.line_near(0, at(5, 16)));
    assert_eq!(rig.manual.opened(), 1, "nothing was opened again");

    // And faster again, from the moment that is heard.
    rig.speed(150);
    assert!(rig.line_near(0, at(5, 16)));
    let peaks = rig.listen(2);
    assert!(loud(&peaks), "{peaks:?}");
    assert!(rig.line_near(0, at(11, 16)));
}

/// Bar 0 of the flute made longer, which moves every bar after it.
fn longer_first_bar(rig: &Rig) -> Vec<Command> {
    vec![Command::SetVoices {
        measure: rig.measure(0, 0),
        voices: bar(quarters(6)).voices,
    }]
}

#[test]
fn speed_and_an_edit_in_one_frame_go_on_at_the_moment_heard() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // An edit that leaves every tick where it was.
    rig.space();
    rig.listen(3);
    assert!(rig.line_near(0, at(3, 8)));
    let mut info = rig.app().editor.doc().session().score().info.clone();
    info.title = Some("Edited".to_owned());
    rig.speed_with(50, vec![Command::SetInfo { info }]);
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_near(0, at(3, 8)));
    rig.listen(4);
    assert!(rig.line_near(0, at(5, 8)));

    // An edit before the moment, which puts the moment on another tick: the
    // same place in the second bar, at the new speed.
    rig.speed(100);
    rig.shift_space();
    rig.listen(9);
    assert!(rig.line_near(1, at(1, 8)));
    let longer = longer_first_bar(&rig);
    rig.speed_with(50, longer);
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.line_near(1, at(1, 8)));
    // The note that began before the moment is not played again, and the next
    // one is half a second away at this speed.
    let peaks = rig.listen(4);
    assert!(quiet(&peaks[1..2]) && loud(&peaks[2..]), "{peaks:?}");
    assert!(rig.line_near(1, at(3, 8)));
    assert_eq!(rig.manual.opened(), 1);
}

#[test]
fn speed_with_a_play_held_back_by_a_note_still_plays() {
    for edit in [false, true] {
        let Some(mut rig) = rig(duet(), true) else {
            return;
        };
        let head = mark(&rig, MarkRole::Notehead, 0);
        rig.click(head, false);
        rig.app_mut().editor.perform(Action::Deselect);
        rig.space();
        assert_eq!(rig.playing(), Some(true));
        // No callback has run since the click, so the song waits for the
        // note's end to be taken in.
        if edit {
            let longer = longer_first_bar(&rig);
            rig.speed_with(50, longer);
        } else {
            rig.speed(50);
        }
        assert_eq!(rig.playing(), Some(true), "{edit}");
        let peaks = rig.listen(6);
        assert!(loud(&peaks[1..]), "{edit}: {peaks:?}");
        // The song began a slice after the click's, and a second of the
        // stream is a quarter note at this speed.
        assert!(rig.line_near(0, at(5, 16)), "{edit} {:?}", rig.app().line());
        assert_eq!(rig.manual.opened(), 1);
    }
}

#[test]
fn speed_set_while_stopped_or_after_the_end_applies_to_the_next_play() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // Before the first Play: nothing opens, and nothing plays.
    rig.speed(50);
    assert_eq!(rig.playing(), Some(false));
    assert_eq!(rig.manual.opened(), 0);
    assert!(rig.app().line().is_none());
    rig.space();
    rig.listen(4);
    assert!(rig.line_near(0, at(1, 4)));

    // Stopped: the line stays, and the next Play goes on from it at the new
    // speed.
    rig.space();
    rig.speed(100);
    assert_eq!(rig.playing(), Some(false));
    assert!(rig.app().line().is_some_and(|line| !line.playing));
    rig.space();
    rig.listen(2);
    assert!(rig.line_near(0, at(1, 4) + at(1, 4)));

    // After the end it starts over, and a choice there starts nothing.
    rig.speed(150);
    rig.listen(20);
    assert_eq!(rig.playing(), Some(false));
    rig.speed(50);
    rig.listen(1);
    assert_eq!(rig.playing(), Some(false));
    assert!(rig.app().line().is_none());
    rig.space();
    rig.listen(4);
    assert!(rig.line_near(0, at(1, 4)));
}

#[test]
fn speed_keeps_selected_bars_to_their_staff_and_their_end() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // The flute's first bar alone, which lasts 2 s at 120.
    rig.select_bars((0, 0), (0, 0), false);
    rig.space();
    rig.listen(2);
    rig.speed(50);
    assert_eq!(rig.playing(), Some(true));
    // Three quarters of the bar are left, which take 3 s at half speed, and
    // nothing of the cello's bar after it is heard.
    let peaks = rig.listen(20);
    assert!(loud(&peaks[..12]), "{peaks:?}");
    assert_eq!(rig.playing(), Some(false));
    assert!(quiet(&peaks[13..]), "{peaks:?}");
    assert_eq!(rig.manual.opened(), 1);

    // The next Play plays the same bars at the speed it has.
    rig.space();
    rig.listen(4);
    assert!(rig.line_near(0, at(1, 4)));
}

#[test]
fn speed_stays_for_the_next_document_and_a_sounded_note_ignores_it() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.speed(50);
    let scratch = Scratch::new("speed");
    let path = scratch.0.join("other.otofu");
    std::fs::write(
        &path,
        Document::new(duet(), EngraveOptions::default()).to_file(),
    )
    .unwrap();
    rig.harness.state_mut().open_path(&path).unwrap();
    rig.harness.step();
    assert_eq!(rig.app().speed(), Some(50));
    rig.space();
    rig.listen(4);
    assert!(rig.line_near(0, at(1, 4)));
    rig.space();
    rig.listen(3);
    events(&mut rig);

    // A single note lasts half a second at whatever speed.
    for percent in [50, 150] {
        rig.speed(percent);
        let head = mark(&rig, MarkRole::Notehead, 0);
        rig.click(head, false);
        assert_eq!(sounded(&mut rig, 1), [(true, 0, 72)], "{percent}");
        assert!(sounded(&mut rig, 1).is_empty(), "{percent}");
        assert_eq!(sounded(&mut rig, 1), [(false, 0, 72)], "{percent}");
        rig.app_mut().editor.perform(Action::Deselect);
        rig.harness.step();
    }
}

impl Rig {
    /// The speed menu's rows are open.
    fn speed_menu_open(&self) -> bool {
        self.harness
            .query_by_role_and_label(egui::accesskit::Role::MenuItem, "60%")
            .is_some()
    }

    /// A click of the pointer on the node labelled `label`.
    fn tap(&mut self, label: &str) {
        let at = self.harness.get_by_label(label).rect().center();
        self.harness.event(Event::PointerMoved(at));
        self.harness.step();
        self.press(at, true);
        self.harness.step();
        self.press(at, false);
        self.harness.step();
        self.harness.step();
    }
}

#[test]
fn speed_menu_sits_beside_play_and_only_with_an_output() {
    let Some(rig) = rig(duet(), true) else {
        return;
    };
    let speed = rig.harness.get_by_label(tr(Msg::BarSpeed)).rect();
    let play = rig.harness.get_by_label(tr(Msg::BarPlay)).rect();
    let undo = rig.harness.get_by_label(tr(Msg::BarUndo)).rect();
    assert!(play.max.x <= speed.min.x && speed.min.x - play.max.x < 8.0);
    assert!(speed.max.x < undo.min.x);
    assert_eq!(speed.center().y, play.center().y);

    let Some(bare) = rig_without_output() else {
        return;
    };
    assert!(bare.harness.query_by_label(tr(Msg::BarSpeed)).is_none());
    assert_eq!(bare.app().speed(), None);
}

#[test]
fn speed_menu_applies_the_choice_and_closes_like_the_others() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    assert_eq!(rig.app().speed(), Some(100));
    rig.tap(tr(Msg::BarSpeed));
    assert!(rig.speed_menu_open());
    let rows = rig
        .harness
        .get_all_by_role(egui::accesskit::Role::MenuItem)
        .filter_map(|row| row.accesskit_node().label())
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        [
            "50%", "60%", "70%", "80%", "90%", "100%", "110%", "125%", "150%"
        ]
    );

    // Space with the menu open belongs to the menu.
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    assert!(rig.speed_menu_open());

    rig.tap("80%");
    assert_eq!(rig.app().speed(), Some(80));
    assert!(!rig.speed_menu_open(), "choosing closes it");
    // Then Space plays once and does not open the menu again.
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert!(!rig.speed_menu_open());
    rig.listen(1);
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    assert!(!rig.speed_menu_open());

    // Escape closes it, and so does a click elsewhere.
    rig.tap(tr(Msg::BarSpeed));
    assert!(rig.speed_menu_open());
    rig.key(Key::Escape, Modifiers::NONE, false);
    rig.harness.step();
    rig.harness.step();
    assert!(!rig.speed_menu_open());
    assert_eq!(rig.app().speed(), Some(80));
    rig.tap(tr(Msg::BarSpeed));
    let away = rig.over_the_page();
    rig.harness.event(Event::PointerMoved(away));
    rig.harness.step();
    rig.press(away, true);
    rig.harness.step();
    rig.press(away, false);
    rig.harness.step();
    rig.harness.step();
    assert!(!rig.speed_menu_open());
    assert_eq!(rig.app().speed(), Some(80));
}

#[test]
fn speed_menu_with_the_keyboard_neither_toggles_twice_nor_reopens() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // Space on the focused menu button opens its menu, as on any button, and
    // does not also play.
    rig.harness.get_by_label(tr(Msg::BarSpeed)).focus();
    rig.harness.step();
    assert!(rig.ctx().egui_wants_keyboard_input());
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    assert!(rig.speed_menu_open());

    // The choice gives the key back: one Space plays, one stops.
    rig.harness.get_by_label("70%").click();
    rig.harness.step();
    rig.harness.step();
    assert_eq!(rig.app().speed(), Some(70));
    assert!(!rig.speed_menu_open());
    assert!(!rig.ctx().egui_wants_keyboard_input());
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert!(!rig.speed_menu_open());
    rig.listen(1);
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    assert!(!rig.speed_menu_open());
}

#[test]
fn speed_leaves_every_control_of_a_narrow_bar_in_the_window() {
    // The narrowest window that holds the bar with the view label at its
    // shortest, with and without an output. The window has no minimum size.
    for long in [true, false] {
        for attach in [false, true] {
            let mut score = duet();
            score.parts[1].name = Some("Contrabassoon in B flat and a very long name".to_owned());
            let width = if attach { 520.0 } else { 420.0 };
            let Some(mut rig) = rig_sized(score, attach, 0.25, Theme::Light, vec2(width, 800.0))
            else {
                return;
            };
            if long {
                let cello = rig.part(1);
                rig.perform(Action::ShowView(cello));
            }
            rig.harness.run();
            let mut names = vec![
                tr(Msg::BarUndo),
                tr(Msg::BarZoomIn),
                tr(Msg::BarView),
                tr(Msg::BarZoom),
            ];
            if attach {
                names.extend([tr(Msg::BarPlay), tr(Msg::BarSpeed)]);
            }
            for name in names {
                let rect = rig.harness.get_by_label(name).rect();
                assert!(
                    rect.min.x >= 0.0 && rect.max.x <= width,
                    "{long} attach={attach}: {name} at {rect:?}"
                );
            }
        }
    }
}

#[test]
fn speed_menu_is_in_the_snapshot() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.speed(80);
    rig.tap(tr(Msg::BarSpeed));
    assert!(rig.speed_menu_open());
    rig.harness.snapshot_or_create("speed_menu_light");
}

/// Parts for the sounds panel: two named, one for drums and one with no name.
fn band() -> Score {
    let part = |name: Option<&str>, bars: Vec<Measure>| Part {
        name: name.map(str::to_owned),
        staves: vec![Staff::new(bars)],
        ..Part::default()
    };
    let mut kit = bar(notes());
    kit.attributes.clef = Some(otofu_model::Clef::PERCUSSION);
    for event in &mut kit.voices[0].events {
        if let Note::Chord(chord) = event {
            chord.notes[0].placement = NotePlacement::Unpitched {
                display: None,
                sound: None,
            };
        }
    }
    let mut score = Score {
        parts: vec![
            part(Some("Flute"), vec![bar(notes()), bar(vec![rest()])]),
            part(Some("Cello"), vec![bar(vec![rest()]), bar(notes())]),
            part(Some("Drum Set"), vec![kit, bar(vec![rest()])]),
            part(None, vec![bar(notes()), bar(notes())]),
        ],
        ..Score::default()
    };
    score.info.title = Some("Band".to_owned());
    score.assign_ids();
    score
}

impl Rig {
    fn sounds_open(&self) -> bool {
        self.harness.query_by_label(tr(Msg::SoundsPanel)).is_some()
    }
}

#[test]
fn sounds_panel_is_in_the_snapshot() {
    let mut results = egui_kittest::SnapshotResults::new();
    for (theme, name) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        let Some(mut rig) = rig_with(band(), theme) else {
            return;
        };
        let flute = rig.app().editor.doc().session().part_views()[0].id;
        rig.app_mut()
            .editor
            .doc_mut()
            .set_sound(otofu_document::Sound {
                program: Some(40),
                gain_db: -6.0,
                ..otofu_document::Sound::new(flute)
            });
        // One part muted and another soloed, as the toggles and the button show.
        rig.tap(tr(Msg::SoundsButton));
        rig.tap("Mute Cello");
        rig.tap("Solo Flute");
        assert!(rig.sounds_open());
        rig.harness
            .snapshot_or_create(format!("sounds_panel_{name}"));
        results.extend(rig.harness.take_snapshot_results());
    }
}

impl Rig {
    fn sounds_of(&self, part: usize) -> otofu_document::Sound {
        let session = self.app().editor.doc().session();
        session.sound(session.part_views()[part].id)
    }

    /// A click, with the stream run for each frame so that the device is not
    /// taken for lost while the music plays.
    fn tap_live(&mut self, label: &str) {
        let at = self.harness.get_by_label(label).rect().center();
        self.harness.event(Event::PointerMoved(at));
        self.listen(1);
        self.press(at, true);
        self.listen(1);
        self.press(at, false);
        self.listen(2);
    }

    fn unsaved(&self) -> bool {
        self.app().editor.doc().unsaved()
    }

    fn open_sounds(&mut self) {
        if !self.sounds_open() {
            let silenced = self.silenced_button();
            let label = tr(if silenced {
                Msg::SoundsButtonSilenced
            } else {
                Msg::SoundsButton
            });
            if self.playing() == Some(true) {
                self.tap_live(label);
            } else {
                self.tap(label);
            }
        }
        assert!(self.sounds_open());
    }

    /// Chooses `program` for the part named `part` the way a user does: the
    /// field, its family, the instrument.
    fn choose(&mut self, part: &str, family: Msg, program: Msg) {
        self.tap_live(&format!("Instrument of {part}"));
        self.tap_live(tr(family));
        self.tap_live(tr(program));
    }

    /// The programs of the parts the last device was opened with.
    fn programs(&self) -> Vec<u8> {
        self.notes.programs().last().cloned().unwrap_or_default()
    }
}

#[test]
fn sounds_offer_the_program_of_the_part_s_instrument() {
    let mut score = duet();
    score.parts[0].instrument = Some(Instrument::Tuba);
    let Some(mut rig) = rig(score, true) else {
        return;
    };
    rig.open_sounds();
    rig.tap("Instrument of Flute");
    rig.harness.get_by_label(&trf(
        Msg::SoundsFromInstrument,
        &[("instrument", tr(Msg::GmProgram058))],
    ));
}

#[test]
fn sounds_choose_an_instrument() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    assert!(!rig.unsaved());
    rig.open_sounds();
    // The panel lists the parts by name with the instrument their name gives.
    rig.harness.get_by_label("Instrument of Flute");
    rig.harness.get_by_label("Instrument of Cello");

    // The list is "from the instrument" and the families, and the choice closes it
    // and not the panel.
    rig.tap("Instrument of Flute");
    rig.harness.get_by_label(&trf(
        Msg::SoundsFromInstrument,
        &[("instrument", tr(Msg::GmProgram073))],
    ));
    for family in 0..16 {
        let name = i18n_family(family);
        rig.harness.get_by_label(name);
    }
    rig.tap(tr(Msg::GmFamily05));
    rig.tap(tr(Msg::GmProgram040));
    assert_eq!(rig.sounds_of(0).program, Some(40));
    assert_eq!(rig.sounds_of(1).program, None);
    assert!(rig.unsaved(), "the choice is saved with the document");
    assert!(rig.sounds_open(), "the panel stays open");
    assert!(rig.harness.query_by_label(tr(Msg::GmFamily05)).is_none());
    assert_eq!(rig.playing(), Some(false), "choosing does not play");

    // The next Play uses it, with the other part as its name says. Slowly, so
    // that the music is still there after the clicks.
    rig.speed(50);
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert_eq!(rig.programs(), [40, 42]);
    assert!(rig.sounds_open(), "Space plays while the panel is open");
    assert!(loud(&rig.listen(2)));

    // While it plays a new instrument waits for the next Play, which is the
    // one choice that does not cut the notes that sound.
    rig.choose("Cello", Msg::GmFamily07, Msg::GmProgram056);
    assert_eq!(rig.sounds_of(1).program, Some(56));
    assert_eq!(rig.playing(), Some(true));
    assert!(loud(&rig.listen(2)));
    assert_eq!(
        rig.notes.programs().len(),
        1,
        "the device is not opened again"
    );
    rig.space();
    assert_eq!(rig.playing(), Some(false));
    rig.space();
    assert_eq!(rig.programs(), [40, 56]);
    assert_eq!(rig.notes.programs().len(), 2);

    // Back to the part's own choice. The list opens at the family chosen.
    rig.space();
    rig.tap("Instrument of Flute");
    rig.harness.get_by_label(tr(Msg::GmProgram041));
    rig.tap(&trf(
        Msg::SoundsFromInstrument,
        &[("instrument", tr(Msg::GmProgram073))],
    ));
    assert_eq!(rig.sounds_of(0).program, None);
}

fn i18n_family(family: usize) -> &'static str {
    Msg::ALL
        .iter()
        .find(|msg| msg.key() == format!("gm_family_{family:02}"))
        .map(|msg| tr(*msg))
        .unwrap()
}

/// One part for drums, which sounds in both bars.
fn kit() -> Score {
    let mut bars = vec![bar(notes()), bar(notes())];
    bars[0].attributes.clef = Some(otofu_model::Clef::PERCUSSION);
    for measure in &mut bars {
        for event in &mut measure.voices[0].events {
            if let Note::Chord(chord) = event {
                chord.notes[0].placement = NotePlacement::Unpitched {
                    display: None,
                    sound: None,
                };
            }
        }
    }
    let mut score = Score {
        parts: vec![Part {
            name: Some("Drum Set".to_owned()),
            staves: vec![Staff::new(bars)],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

impl Rig {
    /// Drags the control called `label` to a place along it, from 0 at its
    /// left end to 1 at its right, with the stream running.
    fn drag_to(&mut self, label: &str, along: f32) {
        let rect = self.harness.get_by_label(label).rect();
        let from = rect.center();
        let to = egui::pos2(rect.min.x + rect.width() * along, from.y);
        self.harness.event(Event::PointerMoved(from));
        self.listen(1);
        self.press(from, true);
        self.listen(1);
        self.harness.event(Event::PointerMoved(to));
        self.listen(1);
        self.press(to, false);
        self.listen(1);
    }

    fn gain_of(&self, part: usize) -> f32 {
        self.sounds_of(part).gain_db
    }
}

#[test]
fn sounds_levels_act_at_once() {
    // The volume of a pitched part is sent to its channel while it plays: no
    // new performance, no new device, and no word for the other parts.
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.speed(50);
    rig.open_sounds();
    rig.space();
    rig.listen(1);
    rig.notes.take_volumes();
    let revision = rig.app().editor.doc().session().music_revision();

    rig.drag_to("Volume of Flute", 0.0);
    rig.listen(2);
    assert_eq!(rig.gain_of(0), Sound::MIN_GAIN_DB);
    assert!(rig.unsaved(), "the volume is saved with the document");
    assert_eq!(
        rig.app().editor.doc().session().music_revision(),
        revision,
        "no new performance"
    );
    assert_eq!(rig.playing(), Some(true));
    let volumes = rig.notes.take_volumes();
    assert_eq!(volumes.last(), Some(&(0, 0, 3)), "{volumes:?}");
    assert!(
        volumes.iter().all(|(_, channel, _)| *channel == 0),
        "the cello is left alone: {volumes:?}"
    );
    assert_eq!(rig.manual.opened(), 1);
    assert_eq!(rig.notes.programs().len(), 1);
    assert_eq!(rig.gain_of(1), 0.0);

    // Raised again, to the most there is.
    rig.drag_to("Volume of Flute", 1.0);
    rig.listen(2);
    assert_eq!(rig.gain_of(0), Sound::MAX_GAIN_DB);
    assert_eq!(rig.notes.take_volumes().last(), Some(&(0, 0, 126)));
    rig.harness.get_by_label("+4 dB");
    assert_eq!(rig.playing(), Some(true));
}

#[test]
fn sounds_levels_of_drums_act_at_once() {
    // A drum part shares its channel with the others, so its volume is in the
    // velocity of its notes: the music is set up again at the moment heard.
    let Some(mut rig) = rig(kit(), true) else {
        return;
    };
    rig.speed(50);
    rig.open_sounds();
    rig.space();
    rig.listen(5);
    let before = rig.notes.take_starts();
    assert!(!before.is_empty());
    let at = rig.app().line().unwrap().playhead.x;

    rig.drag_to("Volume of Drum Set", 0.0);
    rig.listen(12);
    assert_eq!(rig.playing(), Some(true));
    assert_eq!(rig.manual.opened(), 1);
    let after = rig.notes.take_starts();
    let (last_before, last_after) = (before.last().unwrap().3, after.last().unwrap().3);
    assert!(
        last_after * 10 < last_before,
        "{last_before} then {last_after}"
    );
    // It went on from where it was and did not start over.
    assert!(rig.app().line().unwrap().playhead.x > at);
}

#[test]
fn sounds_volume_has_steps_a_reset_and_a_name() {
    let Some(mut rig) = rig_stepping(duet(), true, 0.1) else {
        return;
    };
    rig.open_sounds();
    let name = "Volume of Flute";
    let slider = rig
        .harness
        .get_by_role_and_label(egui::accesskit::Role::Slider, name);
    assert_eq!(slider.accesskit_node().numeric_value(), Some(0.0));
    assert!(rig.harness.get_all_by_label("0 dB").count() > 0);

    // The arrow keys move it by a decibel. A focused slider keeps them from
    // moving the focus once it has had it for a frame.
    slider.focus();
    rig.harness.step();
    rig.harness.step();
    assert!(
        rig.ctx().egui_wants_keyboard_input(),
        "the slider takes the keys"
    );
    for _ in 0..3 {
        rig.key(Key::ArrowLeft, Modifiers::NONE, false);
        rig.harness.step();
    }
    assert_eq!(rig.gain_of(0), -3.0);
    rig.harness.get_by_label("-3 dB");
    rig.key(Key::ArrowRight, Modifiers::NONE, false);
    rig.harness.step();
    assert_eq!(rig.gain_of(0), -2.0);

    // A double click puts it back.
    let at = rig.harness.get_by_label(name).rect().center();
    rig.harness.event(Event::PointerMoved(at));
    rig.harness.step();
    // Each event has a frame of its own, which is 0.1 s here.
    for pressed in [true, false, true, false] {
        rig.press(at, pressed);
    }
    rig.harness.step();
    assert_eq!(rig.gain_of(0), 0.0);
    // A gain of 0 dB is no entry at all.
    assert!(rig.app().editor.doc().session().sounds().is_empty());
}

impl Rig {
    /// The channels (of the one unit) that began notes since the last call.
    fn channels_begun(&mut self) -> Vec<u8> {
        let mut channels: Vec<u8> = self
            .notes
            .take_starts()
            .into_iter()
            .map(|(_, channel, ..)| channel)
            .collect();
        channels.sort_unstable();
        channels.dedup();
        channels
    }

    fn volumes_sent(&mut self) -> Vec<(u8, u8)> {
        self.listen(2);
        self.notes
            .take_volumes()
            .into_iter()
            .map(|(_, channel, value)| (channel, value))
            .collect()
    }

    /// Whether the bar's button says that a part is muted or soloed.
    fn silenced_button(&self) -> bool {
        let silenced = self.harness.query_by_label(tr(Msg::SoundsButtonSilenced));
        let plain = self.harness.query_by_label(tr(Msg::SoundsButton));
        assert!(silenced.is_some() != plain.is_some());
        silenced.is_some()
    }

    fn open_file(&mut self, score: Score) {
        let scratch = Scratch::new("another");
        let path = scratch.0.join("another.otofu");
        std::fs::write(
            &path,
            Document::new(score, EngraveOptions::default()).to_file(),
        )
        .unwrap();
        self.harness.state_mut().open_path(&path).unwrap();
        self.harness.step();
    }
}

#[test]
fn sounds_mute_and_solo_end_with_the_document() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.speed(50);
    rig.open_sounds();
    assert!(!rig.silenced_button());
    rig.space();
    rig.listen(1);
    rig.notes.take_volumes();

    // Mute is silence at once, with nothing written to the document.
    rig.tap_live("Mute Flute");
    assert_eq!(rig.volumes_sent(), [(0, 0)]);
    assert!(!rig.unsaved(), "mute is not saved");
    rig.harness.get_by_label("Mute Flute");
    assert_eq!(
        rig.harness
            .get_by_label("Mute Flute")
            .accesskit_node()
            .toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    // The state is in the button while the panel is closed.
    rig.key(Key::Escape, Modifiers::NONE, false);
    rig.listen(2);
    assert!(!rig.sounds_open());
    assert!(rig.silenced_button());
    // Escape closed the panel and did not stop the music.
    assert_eq!(rig.playing(), Some(true));
    // The flute's notes are out of what plays.
    rig.channels_begun();
    rig.listen(8);
    assert!(!rig.channels_begun().contains(&0));

    // Mute wins over solo, also for one part.
    rig.open_sounds();
    rig.tap_live("Solo Flute");
    assert_eq!(
        rig.volumes_sent(),
        [(1, 0)],
        "the cello goes silent, the flute stays"
    );
    rig.tap_live("Mute Flute");
    // Unmuted and soloed it is heard, and the cello still is not.
    assert_eq!(rig.volumes_sent(), [(0, 100)]);
    rig.tap_live("Mute Flute");
    assert_eq!(rig.volumes_sent(), [(0, 0)]);
    assert!(!rig.unsaved());

    // Another document, with parts that have the same ids, starts with
    // everything heard.
    rig.open_file(duet());
    assert_eq!(rig.playing(), Some(false));
    assert!(!rig.sounds_open());
    assert!(!rig.silenced_button());
    rig.notes.take_volumes();
    rig.space();
    rig.listen(8);
    assert!(rig.channels_begun().contains(&0));
    assert!(
        rig.notes
            .take_volumes()
            .iter()
            .all(|(_, _, value)| *value != 0),
        "no part is left out"
    );
}

#[test]
fn sounds_mute_and_solo_with_a_view_and_a_selection() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // What plays is what the view, the selection and the levels all allow.
    rig.speed(50);
    let cello = rig.part(1);
    rig.perform(Action::ShowView(cello));
    rig.open_sounds();
    rig.tap("Solo Flute");
    rig.space();
    rig.listen(8);
    assert_eq!(
        rig.channels_begun(),
        Vec::<u8>::new(),
        "the cello's view with the flute soloed"
    );
    rig.space();

    rig.tap("Mute Cello");
    rig.space();
    rig.listen(8);
    assert_eq!(
        rig.channels_begun(),
        Vec::<u8>::new(),
        "the cello's view, muted"
    );
    rig.space();

    rig.tap("Mute Cello");
    rig.tap("Solo Flute");
    rig.space();
    rig.listen(8);
    assert_eq!(rig.channels_begun(), [1], "only the cello's view");
    rig.space();

    // The score again, with the bars of the flute selected and the cello
    // soloed: the staves selected and the parts soloed share nothing.
    rig.perform(Action::ShowView(View::Score));
    rig.tap("Solo Cello");
    let bar = on_bar(&rig, 0, 0);
    rig.click(bar, false);
    rig.space();
    rig.listen(8);
    assert_eq!(
        rig.channels_begun(),
        Vec::<u8>::new(),
        "{:?}",
        rig.channels_begun()
    );
}

/// `count` parts of one bar each, named `name(n)`. A score with no parts is
/// not tried: the editor panics on it before the window shows ("a score has a
/// first page"), which is no part of the panel.
fn parts_named(count: usize, name: impl Fn(usize) -> Option<String>) -> Score {
    let mut score = Score {
        parts: (0..count)
            .map(|n| Part {
                name: name(n),
                staves: vec![Staff::new(vec![bar(notes())])],
                ..Part::default()
            })
            .collect(),
        ..Score::default()
    };
    score.assign_ids();
    score
}

impl Rig {
    /// A click on the `nth` of the nodes labelled `label`.
    fn tap_nth(&mut self, label: &str, nth: usize) {
        let at = self
            .harness
            .get_all_by_label(label)
            .nth(nth)
            .unwrap_or_else(|| panic!("no {nth}th {label}"))
            .rect()
            .center();
        self.harness.event(Event::PointerMoved(at));
        self.harness.step();
        self.press(at, true);
        self.harness.step();
        self.press(at, false);
        self.harness.step();
        self.harness.step();
    }

    fn panel_rect(&self) -> egui::Rect {
        self.ctx()
            .memory(|memory| memory.area_rect(egui::Id::unique("sounds_panel")))
            .expect("the panel is shown")
    }

    fn click_away(&mut self) {
        // The page, below the panel.
        let sheet = self.app().page.sheet().expect("the page was drawn");
        let away = egui::pos2(sheet.min.x + 20.0, sheet.center().y);
        self.harness.event(Event::PointerMoved(away));
        self.harness.step();
        self.press(away, true);
        self.harness.step();
        self.press(away, false);
        self.harness.step();
        self.harness.step();
    }
}

#[test]
fn sounds_of_parts_with_the_same_name_or_none_are_each_their_own() {
    let score = parts_named(4, |n| (n < 2).then(|| "Violin".to_owned()));
    let Some(mut rig) = rig(score, true) else {
        return;
    };
    rig.open_sounds();
    // Rows are told apart by their place, and a part with no name by its
    // number, as the view menu does.
    assert_eq!(
        rig.harness.get_all_by_label("Instrument of Violin").count(),
        2
    );
    rig.harness.get_by_label("Instrument of Part 3");
    rig.harness.get_by_label("Instrument of Part 4");

    rig.tap_nth("Instrument of Violin", 1);
    rig.tap(tr(Msg::GmFamily07));
    rig.tap(tr(Msg::GmProgram056));
    assert_eq!(rig.sounds_of(0).program, None);
    assert_eq!(rig.sounds_of(1).program, Some(56));

    rig.tap("Solo Part 4");
    rig.tap_nth("Mute Violin", 0);
    rig.space();
    rig.listen(4);
    // Only the fourth part is heard: the one soloed.
    assert_eq!(rig.channels_begun(), [3]);
    rig.harness.get_by_label(tr(Msg::SoundsButtonSilenced));
}

#[test]
fn sounds_panel_of_forty_parts_scrolls_and_fits_a_small_window() {
    let score = parts_named(40, |n| Some(format!("Violin {}", n + 1)));
    let Some(mut rig) = rig(score, true) else {
        return;
    };
    rig.open_sounds();
    let panel = rig.panel_rect();
    assert!(
        panel.min.y > 0.0 && panel.max.y <= WINDOW.y,
        "the panel is in the window: {panel:?}"
    );
    let last = rig.harness.get_by_label("Mute Violin 40").rect();
    assert!(last.min.y > panel.max.y, "the last row is below the fold");
    let first = rig.harness.get_by_label("Mute Violin 1").rect();
    assert!(first.min.y >= panel.min.y && first.max.y <= panel.max.y);

    // The wheel brings it into view.
    let over = panel.center();
    rig.harness.event(Event::PointerMoved(over));
    rig.harness.step();
    for _ in 0..30 {
        rig.harness.event(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -200.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        });
    }
    rig.harness.step();
    rig.harness.step();
    let last = rig.harness.get_by_label("Mute Violin 40").rect();
    assert!(last.max.y <= rig.panel_rect().max.y, "{last:?}");
    rig.tap("Mute Violin 40");
    assert!(rig.silenced_button());

    // A window as small as the bar allows.
    let score = parts_named(40, |n| Some(format!("Violin {}", n + 1)));
    let size = vec2(420.0, 260.0);
    let Some(mut small) = rig_sized(score, true, 0.25, Theme::Light, size) else {
        return;
    };
    small.open_sounds();
    let panel = small.panel_rect();
    assert!(
        panel.min.x >= 0.0 && panel.max.x <= size.x && panel.max.y <= size.y,
        "{panel:?}"
    );
    let row = small.harness.get_by_label("Solo Violin 1").rect();
    assert!(row.max.x <= panel.max.x && row.min.x >= panel.min.x);
}

#[test]
fn sounds_names_that_are_too_long_stay_in_their_rows() {
    let long = "Contrabassoon in B flat with a name that goes on and on and on".to_owned();
    let score = parts_named(2, |n| {
        Some(if n == 0 { long.clone() } else { "Flute".into() })
    });
    let Some(mut rig) = rig(score, true) else {
        return;
    };
    rig.open_sounds();
    let panel = rig.panel_rect();
    for label in [
        format!("Instrument of {long}"),
        format!("Volume of {long}"),
        format!("Mute {long}"),
        format!("Solo {long}"),
    ] {
        let node = rig.harness.get_by_label(&label);
        let rect = node.rect();
        assert!(
            rect.min.x >= panel.min.x && rect.max.x <= panel.max.x,
            "{label}: {rect:?} in {panel:?}"
        );
    }
    // The same columns in the row of the short name.
    let long_mute = rig.harness.get_by_label(&format!("Mute {long}")).rect();
    let short_mute = rig.harness.get_by_label("Mute Flute").rect();
    assert_eq!(long_mute.min.x, short_mute.min.x);
}

#[test]
fn sounds_panel_closes_on_escape_and_a_click_outside_and_leaves_space_alone() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // A click on the button opens it and another closes it.
    rig.tap(tr(Msg::SoundsButton));
    assert!(rig.sounds_open());
    rig.tap(tr(Msg::SoundsButton));
    assert!(!rig.sounds_open());

    // Work in the panel does not close it, and Space plays.
    rig.open_sounds();
    rig.tap("Mute Cello");
    rig.tap("Mute Cello");
    assert!(rig.sounds_open());
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert!(rig.sounds_open());
    rig.space();
    assert_eq!(rig.playing(), Some(false));

    // Escape with the list open closes the list, and the panel the next time.
    rig.tap("Instrument of Flute");
    assert!(rig.harness.query_by_label(tr(Msg::GmFamily00)).is_some());
    rig.key(Key::Escape, Modifiers::NONE, false);
    rig.harness.step();
    rig.harness.step();
    assert!(rig.harness.query_by_label(tr(Msg::GmFamily00)).is_none());
    assert!(rig.sounds_open());
    rig.key(Key::Escape, Modifiers::NONE, false);
    rig.harness.step();
    rig.harness.step();
    assert!(!rig.sounds_open());

    // A click on the page closes it too, and a click on the list does not.
    rig.open_sounds();
    rig.tap("Instrument of Flute");
    rig.tap(tr(Msg::GmFamily02));
    assert!(rig.sounds_open());
    rig.click_away();
    assert!(rig.sounds_open(), "the click only closed the list");
    assert!(rig.harness.query_by_label(tr(Msg::GmFamily02)).is_none());
    rig.click_away();
    assert!(!rig.sounds_open());
}

#[test]
fn sounds_panel_keeps_the_keys_of_the_score_while_it_is_open() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let note = mark(&rig, MarkRole::Notehead, 0);
    rig.click(note, false);
    rig.open_sounds();
    assert!(!rig.unsaved());
    // Delete is for the score, not for the panel in front of it.
    rig.key(Key::Delete, Modifiers::NONE, false);
    rig.harness.step();
    assert!(!rig.unsaved(), "the note was deleted behind the panel");
    rig.key(Key::Escape, Modifiers::NONE, false);
    rig.harness.step();
    rig.harness.step();
    assert!(!rig.sounds_open());
    rig.key(Key::Delete, Modifiers::NONE, false);
    rig.harness.step();
    assert!(rig.unsaved(), "Delete works again once the panel is closed");
}

#[test]
fn sounds_saved_with_a_document_play_from_the_first_play_and_in_a_sounded_note() {
    let score = duet();
    let (flute, cello) = (score.parts[0].id, score.parts[1].id);
    let mut document = Document::new(score, EngraveOptions::default());
    document.sounds = vec![
        Sound {
            program: Some(40),
            gain_db: -6.0,
            ..Sound::new(flute)
        },
        Sound {
            gain_db: 3.0,
            ..Sound::new(cello)
        },
    ];
    let Some(mut rig) = rig_document(document, true, 0.25, Theme::Light, WINDOW) else {
        return;
    };
    assert!(!rig.unsaved());
    rig.space();
    rig.listen(2);
    assert_eq!(
        rig.programs(),
        [40, 42],
        "the flute's own, the cello by name"
    );
    // Controller 7 is 71 at -6 dB and 119 at +3 dB.
    let volumes = rig.notes.take_volumes();
    assert!(volumes.contains(&(0, 0, 71)) && volumes.contains(&(0, 1, 119)));
    rig.space();

    // A note sounded for editing has them too, from a device of its own.
    let Some(mut another) = rig_document(
        {
            let score = duet();
            let flute = score.parts[0].id;
            let mut document = Document::new(score, EngraveOptions::default());
            document.sounds = vec![Sound {
                program: Some(40),
                ..Sound::new(flute)
            }];
            document
        },
        true,
        0.25,
        Theme::Light,
        WINDOW,
    ) else {
        return;
    };
    let note = mark(&another, MarkRole::Notehead, 0);
    another.click(note, false);
    assert_eq!(another.programs(), [40, 42]);

    // A new instrument is in the next note sounded, which opens it again.
    another.listen(3);
    another.perform(Action::Select);
    another.open_sounds();
    another.choose("Cello", Msg::GmFamily07, Msg::GmProgram056);
    assert_eq!(another.notes.programs().len(), 1);
    let note = mark(&another, MarkRole::Notehead, 4);
    another.click(note, false);
    assert_eq!(another.programs(), [40, 56]);
    assert_eq!(another.notes.programs().len(), 2);
}

#[test]
fn sounds_stay_through_undo_and_redo() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.open_sounds();
    rig.choose("Flute", Msg::GmFamily05, Msg::GmProgram040);
    rig.drag_to("Volume of Flute", 0.0);
    let kept = rig.app().editor.doc().session().sounds();
    assert_eq!(kept.len(), 1);
    assert!(
        !rig.app().editor.doc().session().can_undo(),
        "a sound is not an edit"
    );

    rig.edit();
    assert!(rig.app().editor.doc().session().can_undo());
    rig.perform(Action::Undo);
    assert_eq!(rig.app().editor.doc().session().sounds(), kept);
    assert!(!rig.app().editor.doc().session().can_undo());
    rig.perform(Action::Redo);
    assert_eq!(rig.app().editor.doc().session().sounds(), kept);
    assert_eq!(rig.sounds_of(0).program, Some(40));
    assert_eq!(rig.sounds_of(0).gain_db, Sound::MIN_GAIN_DB);
}

/// The names of the parts, from the top.
fn part_names(rig: &Rig) -> Vec<String> {
    let score = rig.app().editor.doc().session().score();
    (0..score.parts.len())
        .map(|at| score.part_name(at))
        .collect()
}

#[test]
fn a_moved_part_stops_the_music() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.space();
    rig.listen(9);
    let cello = rig.app().editor.doc().session().score().parts[1].id;
    rig.app_mut().editor.edit_parts(
        &PartEdit::Move { part: cello, to: 0 },
        NameLanguage::English,
    );
    rig.harness.step();
    assert_eq!(part_names(&rig), ["Cello", "Flute"]);
    assert_eq!(rig.playing(), Some(false));
    // The line stays at the bar it was in, and the next Play goes on there,
    // where the cello sounds.
    let line = rig.app().line().expect("the place is kept");
    assert!(!line.playing);
    rig.space();
    assert_eq!(rig.playing(), Some(true));
    assert!(loud(&rig.listen(3)[1..]));

    // Undo moves it back under the music, which stops it too.
    rig.perform(Action::Undo);
    assert_eq!(part_names(&rig), ["Flute", "Cello"]);
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn a_changed_instrument_stops_the_music() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    let flute = rig.app().editor.doc().session().score().parts[0].id;
    rig.space();
    rig.listen(2);
    // The rename states the flute the name said, which changes nothing that
    // plays.
    rig.app_mut()
        .editor
        .rename_part(flute, false, "Melody", NameLanguage::English);
    rig.harness.step();
    assert_eq!(rig.playing(), Some(true));

    rig.app_mut().editor.edit_parts(
        &PartEdit::Change {
            part: flute,
            instrument: Instrument::Tuba,
        },
        NameLanguage::English,
    );
    rig.harness.step();
    assert_eq!(rig.playing(), Some(false));
    assert!(rig.app().line().is_some(), "the place is kept");
}

/// A flute and a cello that both play through two bars.
fn flute_and_cello() -> Score {
    let mut score = duet();
    score.parts[0].instrument = Some(Instrument::Flute);
    for part in &mut score.parts {
        part.staves[0].measures = vec![bar(notes()), bar(notes())];
    }
    score.assign_ids();
    score
}

/// The same, with the flute's second bar on the piccolo.
fn doubling() -> Score {
    let mut score = flute_and_cello();
    score.parts[0].staves[0].measures[1].attributes.switch = Some(InstrumentSwitch {
        instrument: Some(Instrument::Piccolo),
        ..InstrumentSwitch::default()
    });
    score
}

#[test]
fn switch_plays_its_program() {
    // A sound chosen by hand is for the flute, not for what takes the part over.
    for (program, programs) in [(None, [73, 42, 72]), (Some(40), [40, 42, 72])] {
        let score = doubling();
        let flute = score.parts[0].id;
        let mut document = Document::new(score, EngraveOptions::default());
        document.sounds = vec![Sound {
            program,
            ..Sound::new(flute)
        }];
        let Some(mut rig) = rig_document(document, true, 0.25, Theme::Light, WINDOW) else {
            return;
        };
        rig.space();
        rig.listen(7);
        assert_eq!(rig.programs(), programs);
        assert_eq!(rig.channels_begun(), [0, 1], "the first bar");
        rig.listen(10);
        assert_eq!(rig.channels_begun(), [1, 2], "the second");

        // Bars selected in the changed stretch, on the flute's staff alone.
        rig.select_bars((0, 1), (0, 1), false);
        rig.space();
        rig.listen(9);
        assert_eq!(rig.channels_begun(), [2]);

        // The view of the part has both of its sounds.
        let view = rig.part(0);
        rig.perform(Action::ShowView(view));
        rig.shift_space();
        rig.listen(17);
        assert_eq!(rig.channels_begun(), [0, 2]);
    }
}

#[test]
fn switch_sounds_a_clicked_note_by_its_bar() {
    let Some(mut rig) = rig(doubling(), true) else {
        return;
    };
    // The flute's first note of each bar: heads are counted from the left, the
    // flute's above the cello's.
    for (nth, channel) in [(0, 0), (8, 2)] {
        let head = mark(&rig, MarkRole::Notehead, nth);
        rig.click(head, false);
        assert_eq!(begun(&sounded(&mut rig, 3)), [(channel, 72)]);
    }
    assert_eq!(rig.programs(), [73, 42, 72]);
}

#[test]
fn switch_follows_volume_mute_and_solo() {
    let score = doubling();
    let flute = score.parts[0].id;
    let mut document = Document::new(score, EngraveOptions::default());
    document.sounds = vec![Sound {
        gain_db: -6.0,
        ..Sound::new(flute)
    }];
    let Some(mut rig) = rig_document(document, true, 0.25, Theme::Light, WINDOW) else {
        return;
    };
    let sorted = |rig: &mut Rig| {
        let mut sent = rig.volumes_sent();
        sent.sort_unstable();
        sent
    };
    rig.speed(50);
    rig.space();
    rig.listen(1);
    // Controller 7 is 71 at -6 dB, on both of the flute's channels.
    let mut volumes = rig.notes.take_volumes();
    volumes.sort_unstable();
    volumes.dedup();
    assert_eq!(volumes, [(0, 0, 71), (0, 2, 71)]);

    rig.open_sounds();
    rig.tap_live("Mute Flute");
    assert_eq!(sorted(&mut rig), [(0, 0), (2, 0)]);
    rig.tap_live("Mute Flute");
    assert_eq!(sorted(&mut rig), [(0, 71), (2, 71)]);
    rig.tap_live("Solo Flute");
    assert_eq!(sorted(&mut rig), [(1, 0)]);
    rig.tap_live("Solo Flute");
    assert_eq!(sorted(&mut rig), [(1, 100)]);
    rig.tap_live("Solo Cello");
    assert_eq!(sorted(&mut rig), [(0, 0), (2, 0)]);

    // Neither of the flute's channels has notes while the cello is soloed.
    rig.channels_begun();
    rig.shift_space();
    rig.listen(34);
    assert_eq!(rig.channels_begun(), [1]);
}

#[test]
fn switch_added_stops_the_music_in_its_place() {
    let Some(mut rig) = rig(flute_and_cello(), true) else {
        return;
    };
    let flute = rig.app().editor.doc().session().score().parts[0].id;
    let second = rig.measure(0, 1);
    let bars = BarRange::one(BarAt {
        part: 0,
        staff: 0,
        measure: 1,
    });
    let edit = |rig: &mut Rig, edit: PartEdit| {
        rig.app_mut()
            .editor
            .edit_parts(&edit, NameLanguage::English);
        rig.harness.step();
    };
    let play_switch = |instrument| PartEdit::PlaySwitch {
        part: flute,
        measure: second,
        instrument,
    };
    let stopped = |rig: &Rig| {
        assert_eq!(rig.playing(), Some(false));
        let line = rig.app().line().expect("the place is kept");
        assert!(!line.playing);
    };

    rig.space();
    rig.listen(9);
    let piccolo = PartEdit::PlayBars {
        bars,
        instrument: Instrument::Piccolo,
    };
    edit(&mut rig, piccolo);
    stopped(&rig);
    // The next Play goes on in the changed bar, on the channel of its sound,
    // and ends where the piece does.
    rig.channels_begun();
    rig.space();
    assert_eq!(rig.programs(), [73, 42, 72]);
    rig.listen(9);
    assert_eq!(rig.channels_begun(), [1, 2]);
    assert_eq!(rig.playing(), Some(false));

    // Another sound for the stretch, with as many sounds as before.
    rig.space();
    rig.listen(2);
    edit(&mut rig, play_switch(Instrument::Oboe));
    stopped(&rig);
    rig.space();
    assert_eq!(rig.programs(), [73, 42, 68]);

    // Undone, and then taken off.
    rig.perform(Action::Undo);
    stopped(&rig);
    rig.space();
    assert_eq!(rig.programs(), [73, 42, 72]);
    edit(
        &mut rig,
        PartEdit::DropSwitch {
            part: flute,
            measure: second,
        },
    );
    stopped(&rig);
    rig.space();
    assert_eq!(rig.programs(), [73, 42]);

    // A change to what has the flute's sound needs no other, and neither does
    // a rename of a part with a change: the music goes on.
    let alto = PartEdit::PlayBars {
        bars,
        instrument: Instrument::AltoFlute,
    };
    edit(&mut rig, alto);
    assert_eq!(rig.playing(), Some(true));
    rig.space();
    edit(&mut rig, play_switch(Instrument::Piccolo));
    rig.shift_space();
    rig.listen(2);
    rig.app_mut()
        .editor
        .rename_part(flute, false, "Melody", NameLanguage::English);
    rig.harness.step();
    assert_eq!(rig.playing(), Some(true));
}

#[test]
fn space_with_the_focus_in_the_instruments_plays_and_presses_nothing() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.perform(Action::Instruments);
    rig.harness.step();
    // A button the keyboard focused, which egui would click on Space.
    let remove = trf(Msg::PartsRemove, &[("part", "Cello")]);
    rig.harness.get_by_label(&remove).focus();
    rig.harness.step();
    rig.harness.step();
    assert!(rig.ctx().egui_wants_keyboard_input(), "premise");
    rig.space();
    rig.harness.step();
    assert_eq!(part_names(&rig), ["Flute", "Cello"]);
    assert_eq!(rig.playing(), Some(true));
    rig.space();
    assert_eq!(rig.playing(), Some(false));

    // In a name field Space is a space.
    let name = trf(Msg::PartsName, &[("part", "Flute")]);
    rig.harness.get_by_label(&name).focus();
    rig.harness.step();
    rig.harness.step();
    rig.space();
    assert_eq!(rig.playing(), Some(false));
}

#[test]
fn the_sounds_panel_takes_escape_before_the_instruments() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    rig.perform(Action::Instruments);
    rig.harness.get_by_label(tr(Msg::SoundsButton)).click();
    rig.harness.step();
    rig.harness.step();
    assert!(rig.harness.query_by_label(tr(Msg::SoundsPanel)).is_some());
    rig.key(Key::Escape, Modifiers::NONE, false);
    rig.harness.step();
    rig.harness.step();
    assert!(rig.harness.query_by_label(tr(Msg::SoundsPanel)).is_none());
    assert!(rig.app().instruments_open());

    // And a press in the instruments closes the sounds, as any press beside
    // them does.
    rig.harness.get_by_label(tr(Msg::SoundsButton)).click();
    rig.harness.step();
    rig.harness.step();
    let heading = rig.harness.get_by_label(tr(Msg::PartsAdd)).rect().center();
    for pressed in [true, false] {
        rig.harness.event(Event::PointerButton {
            pos: heading,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        rig.harness.step();
    }
    rig.harness.step();
    assert!(rig.harness.query_by_label(tr(Msg::SoundsPanel)).is_none());
    assert!(rig.app().instruments_open());
}

/// Raises the written note at `event` of the flute's measure by a quarter tone.
fn raise(score: &mut Score, measure: usize, event: usize) {
    match &mut score.parts[0].staves[0].measures[measure].voices[0].events[event] {
        Note::Chord(chord) => chord.notes[0].placement = NotePlacement::Pitched(a_quarter_up()),
        other => panic!("not a chord: {other:?}"),
    }
}

/// C a quarter sharp, at the octave of the other notes.
fn a_quarter_up() -> Pitch {
    Pitch {
        alter_quarters: 1,
        ..Pitch::new(Step::C, 0, 5)
    }
}

impl Rig {
    /// Selects the notehead `nth` from the left and toggles a quarter sharp on
    /// it, as the key does.
    fn quarter_on(&mut self, nth: usize) {
        let head = mark(self, MarkRole::Notehead, nth);
        self.click(head, false);
        self.perform(Action::Quarter(1));
    }

    fn raised(&self) -> Vec<bool> {
        self.notes.raised().last().cloned().unwrap_or_default()
    }
}

#[test]
fn quarter_tone_takes_the_sound_chosen_for_its_part() {
    let mut score = doubling();
    // One in the flute's bar and one in the piccolo's.
    raise(&mut score, 0, 1);
    raise(&mut score, 1, 1);
    let flute = score.parts[0].id;
    let mut document = Document::new(score, EngraveOptions::default());
    document.sounds = vec![Sound {
        program: Some(40),
        ..Sound::new(flute)
    }];
    let Some(mut rig) = rig_document(document, true, 0.25, Theme::Light, WINDOW) else {
        return;
    };
    rig.space();
    rig.listen(7);
    assert_eq!(rig.programs(), [40, 42, 72, 40, 72]);
    assert_eq!(rig.raised(), [false, false, false, true, true]);
    // The flute, its quarter tone and the cello.
    assert_eq!(rig.channels_begun(), [0, 1, 3], "the first bar");
    rig.listen(10);
    assert_eq!(rig.channels_begun(), [1, 2, 4], "the second");
}

#[test]
fn quarter_tone_follows_mute_and_volume() {
    let mut score = flute_and_cello();
    raise(&mut score, 0, 1);
    raise(&mut score, 1, 1);
    let flute = score.parts[0].id;
    let mut document = Document::new(score, EngraveOptions::default());
    document.sounds = vec![Sound {
        gain_db: -6.0,
        ..Sound::new(flute)
    }];
    let Some(mut rig) = rig_document(document, true, 0.25, Theme::Light, WINDOW) else {
        return;
    };
    let sorted = |rig: &mut Rig| {
        let mut sent = rig.volumes_sent();
        sent.sort_unstable();
        sent
    };
    rig.speed(50);
    rig.space();
    rig.listen(1);
    // Controller 7 is 71 at -6 dB, on the raised channel too.
    let mut volumes = rig.notes.take_volumes();
    volumes.sort_unstable();
    volumes.dedup();
    assert_eq!(volumes, [(0, 0, 71), (0, 2, 71)]);

    rig.open_sounds();
    rig.tap_live("Mute Flute");
    assert_eq!(sorted(&mut rig), [(0, 0), (2, 0)]);
    rig.tap_live("Mute Flute");
    assert_eq!(sorted(&mut rig), [(0, 71), (2, 71)]);
    rig.tap_live("Solo Cello");
    assert_eq!(sorted(&mut rig), [(0, 0), (2, 0)]);
    // Neither of the flute's channels has notes while the cello is soloed.
    rig.channels_begun();
    rig.shift_space();
    rig.listen(34);
    assert_eq!(rig.channels_begun(), [1]);
}

#[test]
fn first_quarter_tone_stops_the_music_in_its_place() {
    let Some(mut rig) = rig(flute_and_cello(), true) else {
        return;
    };
    let stopped = |rig: &Rig| {
        assert_eq!(rig.playing(), Some(false));
        let line = rig.app().line().expect("the place is kept");
        assert!(!line.playing);
    };
    rig.space();
    rig.listen(9);
    assert_eq!(rig.raised(), [false, false]);
    // The flute's second note of the second bar.
    rig.quarter_on(10);
    stopped(&rig);
    // The next Play goes on in that bar, with the seat.
    rig.channels_begun();
    rig.space();
    assert_eq!(rig.raised(), [false, false, true]);
    rig.listen(9);
    assert_eq!(rig.channels_begun(), [0, 1, 2]);
    assert_eq!(rig.playing(), Some(false));

    // Taking the last one off stops it too.
    rig.space();
    rig.listen(2);
    rig.quarter_on(10);
    stopped(&rig);
    rig.space();
    assert_eq!(rig.raised(), [false, false]);
}

#[test]
fn second_quarter_tone_does_not() {
    let mut score = flute_and_cello();
    raise(&mut score, 1, 1);
    // Nothing but the name tells what plays the flute.
    score.parts[0].instrument = None;
    let flute = score.parts[0].id;
    let Some(mut rig) = rig(score, true) else {
        return;
    };
    rig.speed(50);
    rig.space();
    rig.listen(2);
    assert_eq!(rig.raised(), [false, false, true]);

    rig.quarter_on(2);
    assert_eq!(rig.playing(), Some(true), "a second one");
    rig.edit();
    assert_eq!(rig.playing(), Some(true), "an edit elsewhere");
    // A name that reads as another program: the part keeps what it plays.
    let label = PartLabel::of(&rig.app().editor.doc().session().score().parts[0]);
    rig.apply(vec![Command::SetPartLabel {
        part: flute,
        label: PartLabel {
            name: Some("Violin".to_owned()),
            ..label
        },
    }]);
    assert_eq!(rig.playing(), Some(true), "a rename");
    // The one that was entered is heard on that seat: the flute's second
    // quarter, a second in at this speed.
    rig.channels_begun();
    rig.shift_space();
    rig.listen(6);
    assert_eq!(rig.channels_begun(), [0, 1, 2]);
}

#[test]
fn quarter_tone_entered_is_heard_tuned_and_loaded_once() {
    let Some(mut rig) = rig(duet(), true) else {
        return;
    };
    // A score without one: the click loads it as it is.
    let head = mark(&rig, MarkRole::Notehead, 0);
    rig.click(head, false);
    assert_eq!(rig.notes.raised(), [[false, false]]);
    sounded(&mut rig, 3);

    // The first quarter tone needs a seat, so the instruments load again, and
    // it sounds on the channel that is tuned: nothing has played.
    rig.perform(Action::Quarter(-1));
    assert_eq!(rig.notes.raised().len(), 2);
    assert_eq!(rig.raised(), [false, false, true]);
    assert_eq!(begun(&sounded(&mut rig, 3)), [(2, 71)]);
    let opened = rig.manual.opened();

    // A second one, and a click on the first, load nothing.
    rig.quarter_on(1);
    assert_eq!(begun(&sounded(&mut rig, 3)), [(0, 72), (2, 72)]);
    let head = mark(&rig, MarkRole::Notehead, 0);
    rig.click(head, false);
    assert_eq!(begun(&sounded(&mut rig, 3)), [(2, 71)]);
    assert_eq!(rig.notes.raised().len(), 2);
    assert_eq!(rig.manual.opened(), opened);

    // The first sound of a document that has one already.
    let mut score = duet();
    raise(&mut score, 0, 0);
    let Some(mut rig) = self::rig(score, true) else {
        return;
    };
    let head = mark(&rig, MarkRole::Notehead, 0);
    rig.click(head, false);
    assert_eq!(rig.notes.raised(), [[false, false, true]]);
    assert_eq!(begun(&sounded(&mut rig, 3)), [(2, 72)]);
}
