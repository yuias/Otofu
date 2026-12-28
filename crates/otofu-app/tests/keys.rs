//! Entering notes from a MIDI keyboard, given to the editor or to a window
//! whose keyboard is a fake.

mod ui_font;

use std::{
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use eframe::egui::{self, ViewportEvent, ViewportId};
use egui_kittest::{Harness, kittest::Queryable};
use nod_midi_io::{
    Error, MidiBackend, MidiInput, MidiInputCallback, MidiSourceId, MidiSourceInfo, OpenInputError,
    midi1_to_ump,
};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    doc::Doc,
    editor::{Editor, Effect},
    i18n::{Locale, Msg, tr},
    prefs::Prefs,
    style,
};
use otofu_audio::manual::{Manual, Notes, noting_output};
use otofu_drawlist::Point;
use otofu_engrave::layout::MarkRole;
use otofu_midi_input::Input;
use otofu_model::{Beats, Event, Instrument, Located, NoteValue, Step, TimeSignature};
use otofu_session::{KeyEvent, NewDocument};

/// A new score of one treble staff in 4/4.
fn blank(measures: u32) -> Option<Editor> {
    let Ok(fonts) = Fonts::load() else {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
        return None;
    };
    Locale::En.set();
    let settings = NewDocument {
        measures,
        instruments: vec![Instrument::TrebleStaff],
        ..NewDocument::default()
    };
    Some(Editor::new(Doc::new_blank(&settings, &fonts)))
}

/// A key struck and let go.
fn strike(editor: &mut Editor, key: u8) {
    editor.key(KeyEvent::Down(key), true);
    editor.key(KeyEvent::Up(key), true);
}

/// What the events of a bar are, in order: the step and octave of each note,
/// none for a rest, and the length in whole notes.
fn bar(editor: &Editor, measure: usize) -> Vec<(Vec<(Step, i8)>, Beats)> {
    let measures = &editor.doc().session().score().parts[0].staves[0].measures;
    let time = TimeSignature::new(4, 4);
    measures[measure].voices[0]
        .events
        .iter()
        .map(|event| {
            let notes = match event {
                Event::Chord(chord) => chord
                    .notes
                    .iter()
                    .map(|note| {
                        let pitch = note.pitch().expect("a pitched staff");
                        (pitch.step, pitch.octave)
                    })
                    .collect(),
                Event::Rest(_) => Vec::new(),
            };
            (notes, event.whole_notes(&time))
        })
        .collect()
}

/// The pitches alone of a bar's events.
fn pitches(editor: &Editor, measure: usize) -> Vec<Vec<(Step, i8)>> {
    bar(editor, measure)
        .into_iter()
        .map(|(notes, _)| notes)
        .collect()
}

#[test]
fn editor_plays_then_fixes_lengths() {
    let Some(mut editor) = blank(2) else { return };
    editor.choose_value(NoteValue::Eighth);
    editor.perform(Action::Enter);
    for key in [60, 62, 64, 65, 67, 69] {
        strike(&mut editor, key);
    }
    editor.perform(Action::Select);
    assert!(!editor.entering());

    for _ in 0..3 {
        editor.perform(Action::Previous);
    }
    editor.perform(Action::Value(NoteValue::Quarter));
    let eighth = Beats::new(1, 8);
    let lengths: Vec<Beats> = bar(&editor, 0).iter().map(|(_, length)| *length).collect();
    assert_eq!(
        lengths,
        [
            eighth,
            eighth,
            Beats::new(1, 4),
            eighth,
            eighth,
            eighth,
            eighth
        ],
        "six notes filling seven eighths, and the rest of the bar"
    );

    for _ in 0..3 {
        editor.perform(Action::Next);
    }
    editor.perform(Action::Enter);
    strike(&mut editor, 71);
    assert_eq!(editor.status(), "Eighth note at 7/8 · Insert");
    let events = bar(&editor, 0);
    assert_eq!(events.len(), 7);
    assert_eq!(events[6], (vec![(Step::B, 4)], eighth));
    let before: Beats = events[..6].iter().map(|(_, length)| *length).sum();
    assert_eq!(before, Beats::new(7, 8));
}

#[test]
fn editor_ignores_keys_outside_the_mode() {
    let Some(mut editor) = blank(2) else { return };
    let before = editor.doc().session().score().clone();
    let status = editor.status();
    assert!(!editor.key(KeyEvent::Down(60), true));
    assert!(!editor.key(KeyEvent::Up(60), true));
    assert_eq!(*editor.doc().session().score(), before);
    assert_eq!(editor.status(), status);
    assert!(editor.take_heard().is_empty());
    assert!(!editor.doc().unsaved());

    // Nor does a press that is not to be acted on, while entering.
    editor.perform(Action::Enter);
    assert!(!editor.key(KeyEvent::Down(60), false));
    assert_eq!(*editor.doc().session().score(), before);
    assert!(!editor.doc().unsaved());
}

#[test]
fn editor_says_a_key_was_refused_and_stays_saved() {
    let Some(mut editor) = blank(2) else { return };
    editor.choose_value(NoteValue::Breve);
    editor.perform(Action::Enter);
    editor.perform(Action::EntryMode);
    let before = editor.doc().session().score().clone();
    assert!(!editor.key(KeyEvent::Down(60), true));
    assert_eq!(editor.status(), "That cannot go there");
    assert_eq!(*editor.doc().session().score(), before);
    assert!(!editor.doc().unsaved());
}

#[test]
fn editor_sounds_every_key_of_one_frame() {
    let Some(mut editor) = blank(2) else { return };
    editor.perform(Action::Enter);
    assert!(editor.key(KeyEvent::Down(60), true), "the page changed");
    editor.key(KeyEvent::Down(64), true);
    assert!(editor.doc().unsaved());
    let heard = editor.take_heard();
    assert_eq!(heard.len(), 2);
    assert_eq!(
        editor.picks().len(),
        2,
        "the chord the keys made is selected"
    );
    assert_eq!(pitches(&editor, 0)[0], [(Step::C, 4), (Step::E, 4)]);
}

#[test]
fn editor_shows_the_page_an_entry_runs_onto() {
    let Some(mut editor) = blank(300) else { return };
    let point = {
        let systems = &editor.doc().session().layout().pages[0].systems;
        let staff = &systems.last().expect("a page has systems").staves[0];
        // The last bar but one of the page.
        let measure = &staff.measures[staff.measures.len() - 2];
        Point::new(measure.right - 2.5, staff.top + 2.0)
    };
    editor.choose_value(NoteValue::Whole);
    editor.perform(Action::Enter);
    editor.click(point, false, false);
    assert_eq!(editor.index(), 0);
    assert!(editor.take_reveal().is_none());

    // Fills the page's last bar, which leaves the caret on the next page.
    strike(&mut editor, 60);
    assert_eq!(editor.index(), 1);
    assert!(editor.take_reveal().is_some());
}

#[test]
fn zero_enters_a_rest_and_selects_it() {
    let Some(mut editor) = blank(2) else { return };
    editor.perform(Action::Enter);
    let before = serde_json::to_string(editor.doc().session().score()).unwrap();
    assert_eq!(editor.perform(Action::EnterRest), Effect::Redraw);
    let once = serde_json::to_string(editor.doc().session().score()).unwrap();
    assert_eq!(editor.perform(Action::EnterRest), Effect::Redraw);
    assert!(editor.doc().unsaved());
    assert!(editor.take_heard().is_empty(), "a rest sounds nothing");
    assert_eq!(editor.status(), "Quarter rest at 1/4 · Insert");

    let events = &editor.doc().session().score().parts[0].staves[0].measures[0].voices[0].events;
    let second = events[1].id();
    let picks: Vec<_> = editor
        .picks()
        .iter()
        .map(|pick| (pick.source.id, pick.role))
        .collect();
    assert_eq!(picks, [(second, MarkRole::Rest)]);

    // The caret is after the second rest, so a key lands there.
    strike(&mut editor, 60);
    let quarter = Beats::new(1, 4);
    assert_eq!(
        bar(&editor, 0)[..3],
        [
            (vec![], quarter),
            (vec![], quarter),
            (vec![(Step::C, 4)], quarter)
        ]
    );

    for expected in [None, Some(&once), Some(&before)] {
        editor.perform(Action::Undo);
        if let Some(expected) = expected {
            let now = serde_json::to_string(editor.doc().session().score()).unwrap();
            assert_eq!(&now, expected);
        }
    }
}

#[test]
fn zero_follows_the_caret_to_the_next_page() {
    let Some(mut editor) = blank(300) else { return };
    let point = {
        let systems = &editor.doc().session().layout().pages[0].systems;
        let staff = &systems.last().expect("a page has systems").staves[0];
        // The last bar but one of the page.
        let measure = &staff.measures[staff.measures.len() - 2];
        Point::new(measure.right - 2.5, staff.top + 2.0)
    };
    editor.choose_value(NoteValue::Whole);
    editor.perform(Action::Enter);
    editor.click(point, false, false);
    assert_eq!(editor.index(), 0);
    assert!(editor.take_reveal().is_none());

    // Fills the page's last bar, which leaves the caret on the next page.
    editor.perform(Action::EnterRest);
    assert_eq!(editor.index(), 1);
    assert!(editor.take_reveal().is_some());
}

#[test]
fn zero_does_nothing_outside_entry() {
    let Some(mut editor) = blank(2) else { return };
    editor.perform(Action::Enter);
    editor.perform(Action::EnterRest);
    // The rest stays selected, and there is no caret any more.
    editor.perform(Action::Select);
    let before = serde_json::to_string(editor.doc().session().score()).unwrap();
    let status = editor.status();
    let picks = editor.picks().len();
    assert_eq!(editor.perform(Action::EnterRest), Effect::None);
    let now = serde_json::to_string(editor.doc().session().score()).unwrap();
    assert_eq!(now, before);
    assert_eq!(editor.status(), status);
    assert_eq!(editor.picks().len(), picks);
}

#[test]
fn nine_after_a_note_then_two_more() {
    let Some(mut editor) = blank(2) else { return };
    editor.choose_value(NoteValue::Eighth);
    editor.perform(Action::Enter);
    strike(&mut editor, 60);
    let first = editor.picks()[0].source.id;
    let entered = serde_json::to_string(editor.doc().session().score()).unwrap();

    assert_eq!(editor.perform(Action::Tuplet), Effect::Redraw);
    let picks: Vec<_> = editor.picks().iter().map(|pick| pick.source.id).collect();
    assert_eq!(picks, [first], "the note stays selected");
    let third = Beats::new(1, 12);
    assert_eq!(
        bar(&editor, 0)[..3],
        [
            (vec![(Step::C, 4)], third),
            (vec![], third),
            (vec![], third)
        ]
    );
    let made = serde_json::to_string(editor.doc().session().score()).unwrap();

    for key in [62, 64, 65] {
        strike(&mut editor, key);
    }
    assert_eq!(
        bar(&editor, 0)[..4],
        [
            (vec![(Step::C, 4)], third),
            (vec![(Step::D, 4)], third),
            (vec![(Step::E, 4)], third),
            (vec![(Step::F, 4)], Beats::new(1, 8))
        ]
    );

    for _ in 0..3 {
        editor.perform(Action::Undo);
    }
    let now = serde_json::to_string(editor.doc().session().score()).unwrap();
    assert_eq!(now, made);
    editor.perform(Action::Undo);
    let now = serde_json::to_string(editor.doc().session().score()).unwrap();
    assert_eq!(now, entered);
}

#[test]
fn nine_with_a_key_still_held_starts_no_chord() {
    let Some(mut editor) = blank(2) else { return };
    editor.choose_value(NoteValue::Eighth);
    editor.perform(Action::Enter);
    editor.key(KeyEvent::Down(60), true);
    editor.perform(Action::Tuplet);
    editor.key(KeyEvent::Down(64), true);
    assert_eq!(
        pitches(&editor, 0)[..3],
        [vec![(Step::C, 4)], vec![(Step::E, 4)], vec![]]
    );
}

#[test]
fn nine_twice_keeps_the_caret_after_the_note() {
    let Some(mut editor) = blank(2) else { return };
    editor.choose_value(NoteValue::Eighth);
    editor.perform(Action::Enter);
    strike(&mut editor, 60);
    editor.perform(Action::Tuplet);
    // The rest at the end of the tuplet is taken off again and with it goes
    // its pick.
    editor.perform(Action::Tuplet);
    let eighth = Beats::new(1, 8);
    assert_eq!(bar(&editor, 0)[0], (vec![(Step::C, 4)], eighth));
    strike(&mut editor, 62);
    assert_eq!(bar(&editor, 0)[1], (vec![(Step::D, 4)], eighth));
}

/// The rest selected last goes with its tuplet, so the caret falls back to
/// what was entered before it.
#[test]
fn nine_after_two_rests_takes_the_tuplet_off() {
    for overwrite in [false, true] {
        let Some(mut editor) = blank(2) else { return };
        editor.choose_value(NoteValue::Eighth);
        editor.perform(Action::Enter);
        if overwrite {
            editor.perform(Action::EntryMode);
        }
        strike(&mut editor, 60);
        for action in [
            Action::Tuplet,
            Action::EnterRest,
            Action::EnterRest,
            Action::Tuplet,
        ] {
            assert_eq!(editor.perform(action), Effect::Redraw);
        }
        assert!(editor.picks().is_empty());
        assert_eq!(editor.perform(Action::EnterRest), Effect::Redraw);
        let eighth = Beats::new(1, 8);
        assert_eq!(
            bar(&editor, 0)[..2],
            [(vec![(Step::C, 4)], eighth), (vec![], eighth)]
        );
        assert_eq!(editor.status(), {
            let mode = if overwrite { "Overwrite" } else { "Insert" };
            format!("Eighth rest at 1/8 · {mode}")
        });
    }
}

#[test]
fn nine_follows_the_caret_to_the_next_page() {
    let Some(mut editor) = blank(300) else { return };
    let point = {
        let systems = &editor.doc().session().layout().pages[0].systems;
        let staff = &systems.last().expect("a page has systems").staves[0];
        let measure = staff.measures.last().expect("a system has bars");
        Point::new(measure.left + 1.5, staff.top + 2.0)
    };
    editor.choose_value(NoteValue::Half);
    editor.perform(Action::Enter);
    editor.perform(Action::EntryMode);
    editor.click(point, false, false);
    // The triplet of halves fills the page's last bar.
    assert_eq!(editor.perform(Action::Tuplet), Effect::Redraw);
    strike(&mut editor, 62);
    assert_eq!(editor.index(), 0);
    editor.take_reveal();

    // Off again, the two halves fill the bar, so the caret is past it.
    assert_eq!(editor.perform(Action::Tuplet), Effect::Redraw);
    assert_eq!(editor.index(), 1);
    assert!(editor.take_reveal().is_some());
}

#[test]
fn editor_keys_follow_a_click_a_rest_and_the_arrows() {
    let Some(mut editor) = blank(4) else { return };
    let point = {
        let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
        Point::new(staff.measures[1].right - 2.5, staff.top + 2.0)
    };
    editor.choose_value(NoteValue::Whole);
    editor.perform(Action::Enter);
    editor.click(point, false, false);
    editor.choose_value(NoteValue::Quarter);
    strike(&mut editor, 60);
    assert_eq!(
        pitches(&editor, 2)[..2],
        [vec![(Step::C, 4)], vec![]],
        "after the note that was clicked in"
    );

    editor.perform(Action::Rest);
    strike(&mut editor, 62);
    assert_eq!(pitches(&editor, 2)[..2], [vec![], vec![(Step::D, 4)]]);

    editor.perform(Action::Previous);
    strike(&mut editor, 64);
    assert_eq!(
        pitches(&editor, 2)[..2],
        [[(Step::E, 4)], [(Step::D, 4)]],
        "where the selected rest was, which takes up the push"
    );

    // With nothing held, an arrow starts from the caret.
    editor.perform(Action::Deselect);
    editor.perform(Action::Previous);
    assert_eq!(editor.picks().len(), 1);
    assert_eq!(editor.status(), "notehead — E4");
}

#[test]
fn editor_keeps_the_caret_when_asked_to_enter_again() {
    let Some(mut editor) = blank(2) else { return };
    editor.perform(Action::Enter);
    strike(&mut editor, 60);
    editor.perform(Action::Deselect);
    editor.perform(Action::Enter);
    strike(&mut editor, 62);
    assert_eq!(pitches(&editor, 0)[..2], [[(Step::C, 4)], [(Step::D, 4)]]);
}

#[test]
fn editor_forgets_held_keys_on_leaving_the_mode() {
    let Some(mut editor) = blank(2) else { return };
    editor.perform(Action::Enter);
    editor.key(KeyEvent::Down(60), true);
    editor.perform(Action::Select);
    editor.perform(Action::Enter);
    editor.key(KeyEvent::Down(64), true);
    assert_eq!(pitches(&editor, 0)[..2], [[(Step::C, 4)], [(Step::E, 4)]]);
}

#[test]
fn editor_takes_the_caret_back_with_undo() {
    let Some(mut editor) = blank(2) else { return };
    editor.perform(Action::Enter);
    strike(&mut editor, 60);
    strike(&mut editor, 62);
    editor.perform(Action::Undo);
    strike(&mut editor, 64);
    assert_eq!(pitches(&editor, 0)[..2], [[(Step::C, 4)], [(Step::E, 4)]]);
}

#[cfg(feature = "musicxml")]
#[test]
fn editor_moves_the_caret_to_the_part_shown() {
    use otofu_app::doc::Opening;
    use otofu_session::View;

    let Ok(fonts) = Fonts::load() else {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
        return;
    };
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/clarinet.musicxml");
    let Ok(Opening::Ready(doc)) = Doc::open_path(&path, &fonts) else {
        panic!("expected a document");
    };
    let cello = View::Part(doc.session().part_views()[1].id);
    let mut editor = Editor::new(doc);
    // The caret starts in the clarinet's part, which the view then hides.
    editor.perform(Action::Enter);
    editor.perform(Action::EntryMode);
    editor.perform(Action::ShowView(cello));
    strike(&mut editor, 48);

    let pick = editor.picks().first().expect("the key entered a note");
    let score = editor.doc().session().score();
    let Some(Located::Note { event, .. }) = score.locate(pick.source.id) else {
        panic!("a note is picked");
    };
    assert_eq!(event.part, 1);
}

#[derive(Default)]
struct Plugged {
    sources: Vec<&'static str>,
    callback: Option<Box<dyn MidiInputCallback>>,
}

/// A MIDI backend whose sources and keys the test decides.
#[derive(Clone, Default)]
struct Keyboard(Arc<Mutex<Plugged>>);

impl Keyboard {
    fn plug(&self, sources: &[&'static str]) {
        self.0.lock().unwrap().sources = sources.to_vec();
    }

    /// Sends one message from a thread of its own, as a driver does, if the
    /// keyboard is open.
    fn send(&self, bytes: [u8; 3]) {
        let held = Arc::clone(&self.0);
        thread::spawn(move || {
            let word = midi1_to_ump(0, &bytes).expect("a channel message");
            if let Some(callback) = &mut held.lock().unwrap().callback {
                callback.receive(0, &[word]);
            }
        })
        .join()
        .unwrap();
    }

    fn down(&self, key: u8) {
        self.send([0x90, key, 64]);
    }

    fn up(&self, key: u8) {
        self.send([0x80, key, 0]);
    }

    fn open(&self) -> bool {
        self.0.lock().unwrap().callback.is_some()
    }
}

impl MidiBackend for Keyboard {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn sources(&self) -> Result<Vec<MidiSourceInfo>, Error> {
        let sources = &self.0.lock().unwrap().sources;
        Ok(sources
            .iter()
            .map(|&name| MidiSourceInfo {
                id: MidiSourceId(name.into()),
                name: name.into(),
            })
            .collect())
    }

    fn open_input(
        &self,
        _: &[MidiSourceId],
        callback: Box<dyn MidiInputCallback>,
    ) -> Result<Box<dyn MidiInput>, OpenInputError> {
        self.0.lock().unwrap().callback = Some(callback);
        Ok(Box::new(Opened(self.clone())))
    }
}

struct Opened(Keyboard);

impl MidiInput for Opened {
    fn set_sources(&mut self, _: &[MidiSourceId]) -> Result<(), Error> {
        unreachable!("inputs are reopened instead")
    }

    fn close(&mut self) -> Result<(), Error> {
        self.0.0.lock().unwrap().callback = None;
        Ok(())
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

/// A window with one fake keyboard plugged in, and an output to sound on.
struct Window {
    harness: Harness<'static, App>,
    keyboard: Keyboard,
    manual: Manual,
    notes: Notes,
}

/// `None` where the assets have not been fetched.
fn window() -> Option<Window> {
    let (Ok(fonts), Some(ui_fonts)) = (Fonts::load(), ui_font::ui_font()) else {
        eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
        return None;
    };
    Locale::En.set();
    let (output, manual, notes) = noting_output();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let mut app = App::new(fonts, Prefs::default());
            app.attach_playback(output);
            app
        });
    let keyboard = Keyboard::default();
    keyboard.plug(&["a"]);
    let ctx = harness.ctx.clone();
    let wake = Arc::new(move || ctx.request_repaint());
    harness
        .state_mut()
        .attach_midi_input(Input::new(Box::new(keyboard.clone()), wake));
    harness.run();
    Some(Window {
        harness,
        keyboard,
        manual,
        notes,
    })
}

impl Window {
    fn painted_caret(&self) -> Option<[egui::Pos2; 2]> {
        let painted = self.harness.state().page.painted_caret();
        painted.map(|(ends, _)| ends)
    }

    /// The height on the screen of the top line of a staff of the first
    /// system of the page shown.
    fn staff_top(&self, staff: usize) -> f32 {
        let app = self.harness.state();
        let layout = app.editor.doc().session().layout();
        let top = layout.pages[app.editor.index()].systems[0].staves[staff].top;
        app.page.sheet().expect("the page was drawn").min.y + top * app.editor.zoom()
    }

    /// Puts a score long enough for several pages in the window.
    fn open_long(&mut self) {
        let settings = NewDocument {
            measures: 300,
            ..NewDocument::default()
        };
        let long = Editor::new(Doc::new_blank(&settings, &self.harness.state().fonts));
        self.harness.state_mut().editor = long;
        self.harness.run();
    }

    fn perform(&mut self, action: Action) {
        let ctx = self.harness.ctx.clone();
        self.harness.state_mut().perform(&ctx, action);
        self.harness.run();
    }

    /// Switches entry mode on, which opens the keyboard.
    fn enter(&mut self) {
        self.perform(Action::Enter);
        assert!(self.keyboard.open());
    }

    /// A key struck and let go, and the frame that hears it.
    fn strike(&mut self, key: u8) {
        self.keyboard.down(key);
        self.keyboard.up(key);
        self.harness.step();
    }

    fn close(&mut self) {
        self.harness
            .input_mut()
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .events
            .push(ViewportEvent::Close);
        self.harness.step();
    }

    fn click(&mut self, label: &str) {
        self.harness.get_by_label(label).click();
        self.harness.run();
    }

    /// The pitches of each event of the first bar of the top staff.
    fn entered(&self) -> Vec<Vec<(Step, i8)>> {
        pitches(&self.harness.state().editor, 0)
            .into_iter()
            .filter(|notes| !notes.is_empty())
            .collect()
    }

    fn repaint_delay(&self) -> Duration {
        self.harness.output().viewport_output[&ViewportId::ROOT].repaint_delay
    }
}

#[test]
fn window_enters_and_sounds_a_key_from_another_thread() {
    let Some(mut window) = window() else { return };
    window.enter();
    let builds = window.harness.state().page.builds();

    window.keyboard.down(60);
    window.harness.step();

    assert_eq!(window.entered(), [[(Step::C, 4)]]);
    assert!(
        window.harness.state().page.builds() > builds,
        "the page is drawn again"
    );
    let mut buffer = vec![0.0_f32; 256 * 2];
    window.manual.run_into(&mut buffer, 256, 2);
    let begun: Vec<u8> = window
        .notes
        .take()
        .into_iter()
        .filter(|&(_, on, _, _)| on)
        .map(|(_, _, _, key)| key)
        .collect();
    assert_eq!(begun, [60]);
}

#[test]
fn window_opens_the_keyboard_in_the_lengths_mode() {
    let Some(mut window) = window() else { return };
    window.enter();
    window.strike(60);
    window.strike(62);
    // The entry is left for selecting, which closes the keyboard.
    window.perform(Action::Select);
    assert!(!window.keyboard.open());

    window.harness.key_press(egui::Key::M);
    window.harness.run();
    assert!(window.harness.state().editor.setting_lengths());
    assert!(window.keyboard.open());

    // The current note is the second, the last entered, or the first played.
    window.strike(64);
    assert_eq!(window.entered(), [[(Step::E, 4)], [(Step::D, 4)]]);
    // Entry from the mode and back keeps it open.
    window.enter();
    window.perform(Action::Lengths);
    assert!(window.keyboard.open());

    window.perform(Action::Select);
    assert!(!window.keyboard.open());
}

#[test]
fn window_ignores_keys_behind_a_dialog_a_notice_and_a_text_field() {
    let Some(mut window) = window() else { return };
    window.enter();

    window.perform(Action::Preferences);
    assert!(window.harness.state().dialog_open());
    window.strike(60);
    window.harness.key_press(egui::Key::Escape);
    window.harness.run();
    assert!(!window.harness.state().dialog_open());
    assert!(window.entered().is_empty(), "nor once the dialog is gone");

    // A field with the keyboard's focus, which is what typing in one is.
    let field = egui::Id::unique("a field");
    window
        .harness
        .ctx
        .memory_mut(|memory| memory.request_focus(field));
    assert!(window.harness.ctx.egui_wants_keyboard_input());
    window.strike(60);
    assert!(window.entered().is_empty());
    window
        .harness
        .ctx
        .memory_mut(|memory| memory.surrender_focus(field));
    window.harness.run();

    // An unsaved document asks before it closes.
    window.strike(62);
    window.close();
    window.harness.run();
    assert!(window.harness.state().asking());
    window.strike(64);
    assert_eq!(window.entered(), [[(Step::D, 4)]]);
}

#[test]
fn window_drops_keys_queued_behind_an_answered_prompt() {
    let Some(mut window) = window() else { return };
    window.enter();
    window.strike(60);
    window.close();
    window.harness.run();

    // As with keys played at a file panel that the answer opened, which are
    // still waiting when the frames go on.
    window
        .harness
        .get_by_label(tr(Msg::AppUnsavedCancel))
        .click();
    window.harness.step();
    assert!(!window.harness.state().asking());
    window.strike(62);
    assert_eq!(window.entered(), [[(Step::C, 4)]]);

    window.strike(64);
    assert_eq!(window.entered(), [[(Step::C, 4)], [(Step::E, 4)]]);
}

#[test]
fn window_ignores_keys_without_the_focus_and_as_it_returns() {
    let Some(mut window) = window() else { return };
    window.enter();

    window.harness.input_mut().focused = false;
    window.harness.step();
    window.strike(60);
    assert!(window.entered().is_empty());

    // Played while another program was in front, with no frame before the
    // focus came back.
    window.keyboard.down(62);
    window.keyboard.up(62);
    window.harness.input_mut().focused = true;
    window.harness.step();
    assert!(window.entered().is_empty());

    window.strike(64);
    assert_eq!(window.entered(), [[(Step::E, 4)]]);
}

#[test]
fn window_does_not_hold_a_key_lifted_during_a_dialog() {
    let Some(mut window) = window() else { return };
    window.enter();
    window.keyboard.down(60);
    window.harness.step();

    window.perform(Action::Preferences);
    window.keyboard.up(60);
    window.harness.step();
    window.harness.key_press(egui::Key::Escape);
    window.harness.run();
    window.strike(64);

    assert_eq!(window.entered(), [[(Step::C, 4)], [(Step::E, 4)]]);
}

#[test]
fn window_does_not_hold_a_key_over_a_change_of_keyboards() {
    let Some(mut window) = window() else { return };
    window.enter();
    window.keyboard.down(60);
    window.harness.step();

    // More than a second of frames, for the next look.
    window.keyboard.plug(&["b"]);
    window.harness.run_steps(6);
    assert!(window.keyboard.open());
    window.strike(64);

    assert_eq!(window.entered(), [[(Step::C, 4)], [(Step::E, 4)]]);
}

#[test]
fn window_opens_the_keyboard_only_while_entering() {
    let Some(mut window) = window() else { return };
    assert!(!window.keyboard.open());
    window.enter();
    window.perform(Action::Select);
    assert!(!window.keyboard.open());

    window.enter();
    window.perform(Action::New);
    window.click(tr(Msg::NewCreate));
    assert!(!window.harness.state().editor.entering());
    assert!(!window.keyboard.open());

    window.enter();
    window.close();
    assert!(!window.keyboard.open());
    window.harness.run_steps(6);
    assert!(!window.keyboard.open(), "and stays closed");
}

#[test]
fn window_wakes_within_a_second_only_while_entering() {
    let Some(mut window) = window() else { return };
    let idle = window.repaint_delay();
    assert!(idle > Duration::from_secs(1));

    window.enter();
    assert!(window.repaint_delay() <= Duration::from_secs(1));
    // With nothing plugged in too, or a keyboard would never be found.
    window.keyboard.plug(&[]);
    window.harness.run_steps(6);
    assert!(!window.keyboard.open());
    window.harness.run();
    assert!(window.repaint_delay() <= Duration::from_secs(1));

    window.perform(Action::Select);
    assert_eq!(window.repaint_delay(), idle);
}

#[test]
fn caret_is_painted_on_its_staff_while_entering_with_a_keyboard() {
    let Some(mut window) = window() else { return };
    assert_eq!(window.painted_caret(), None, "not outside the mode");

    window.enter();
    let [top, bottom] = window.painted_caret().expect("entering");
    assert_eq!(top.x, bottom.x);
    assert!((top.y - window.staff_top(0)).abs() < 0.5);
    let zoom = window.harness.state().editor.zoom();
    assert!(
        (bottom.y - top.y - 4.0 * zoom).abs() < 0.5,
        "one staff high"
    );
    let (_, stroke) = window.harness.state().page.painted_caret().unwrap();
    let visuals = window.harness.ctx.global_style().visuals.clone();
    assert_eq!(stroke.color, style::palette(visuals.dark_mode).selected);

    window.strike(60);
    window.harness.run();
    let [after, _] = window.painted_caret().unwrap();
    assert!(after.x > top.x, "it moves past what was entered");

    // A click on the lower staff takes it there.
    let at = {
        let app = window.harness.state();
        let staff = &app.editor.doc().session().layout().pages[0].systems[0].staves[1];
        Point::new(staff.measures[0].right - 2.5, staff.top + 2.0)
    };
    window.harness.state_mut().editor.click(at, false, false);
    window.harness.run();
    let [lower, _] = window.painted_caret().unwrap();
    assert!((lower.y - window.staff_top(1)).abs() < 0.5);

    window.perform(Action::Select);
    assert_eq!(window.painted_caret(), None);
}

#[test]
fn caret_is_painted_without_a_keyboard() {
    let Some(mut window) = window() else { return };
    window.keyboard.plug(&[]);
    assert_eq!(window.painted_caret(), None, "not outside the mode");
    window.perform(Action::Enter);
    assert!(!window.keyboard.open(), "premise: nothing is plugged in");
    assert!(window.painted_caret().is_some());
    window.perform(Action::Select);
    assert_eq!(window.painted_caret(), None);
}

#[test]
fn caret_is_not_painted_on_another_page() {
    let Some(mut window) = window() else { return };
    window.open_long();
    window.enter();
    assert!(window.painted_caret().is_some());
    window.perform(Action::NextPage);
    assert_eq!(window.harness.state().editor.index(), 1);
    assert_eq!(window.painted_caret(), None);
}

#[test]
fn caret_is_scrolled_into_view_after_an_entry() {
    let Some(mut window) = window() else { return };
    // Large enough that the first page does not fit the window.
    window.open_long();
    window.perform(Action::ZoomTo(250));
    window
        .harness
        .state_mut()
        .editor
        .choose_value(NoteValue::Whole);
    window.enter();
    let sheet = window.harness.state().page.sheet().unwrap().min.y;

    // A click on the last system of the page leaves the caret there, below
    // the window: only a key makes the page follow it.
    let at = {
        let app = window.harness.state();
        let systems = &app.editor.doc().session().layout().pages[0].systems;
        let staff = &systems.last().expect("a page has systems").staves[0];
        Point::new(staff.measures[0].right - 2.5, staff.top + 2.0)
    };
    window.harness.state_mut().editor.click(at, false, false);
    window.harness.run();
    let [top, _] = window.painted_caret().expect("on the page shown");
    assert!(top.y > 800.0, "premise: out of sight at {top:?}");

    window.strike(72);
    window.harness.run_steps(3);

    assert_eq!(
        window.harness.state().editor.index(),
        0,
        "premise: one page"
    );
    assert!(
        window.harness.state().page.sheet().unwrap().min.y < sheet,
        "the page was scrolled"
    );
    let [top, bottom] = window.painted_caret().expect("on the page shown");
    assert!(top.y > 0.0 && bottom.y < 800.0, "{top:?} {bottom:?}");
}

#[test]
fn dot_follows_the_entry_mode() {
    let (eighth, quarter) = (Beats::new(1, 8), Beats::new(1, 4));
    let dotted = Beats::new(3, 8);
    for insert in [true, false] {
        let Some(mut editor) = blank(2) else { return };
        editor.choose_value(NoteValue::Quarter);
        editor.perform(Action::Enter);
        for key in [60, 62, 64, 65] {
            strike(&mut editor, key);
        }
        // Back to the start of the bar, so that the next key meets a full one.
        for _ in 0..3 {
            editor.perform(Action::Previous);
        }
        editor.perform(Action::Value(NoteValue::Quarter));
        if !insert {
            editor.perform(Action::EntryMode);
        }
        strike(&mut editor, 69);
        let entered = bar(&editor, 0);

        editor.perform(Action::Dot);

        let lengths: Vec<Beats> = bar(&editor, 0).iter().map(|(_, length)| *length).collect();
        assert_eq!(lengths[0], dotted, "{insert}");
        if insert {
            assert_eq!(lengths, [dotted, quarter, quarter, eighth]);
            assert_eq!(bar(&editor, 1)[0].1, eighth, "tied over the barline");
        } else {
            assert_eq!(lengths, [dotted, eighth, quarter, quarter]);
        }
        editor.perform(Action::Undo);
        assert_eq!(bar(&editor, 0), entered, "{insert}");
    }
}

#[test]
fn a_dot_with_no_room_says_so() {
    let Some(mut editor) = blank(2) else { return };
    editor.choose_value(NoteValue::Quarter);
    editor.perform(Action::Enter);
    editor.perform(Action::EntryMode);
    for key in [60, 62, 64, 65] {
        strike(&mut editor, key);
    }
    let entered = bar(&editor, 0);

    // Overwrite carries nothing over the barline.
    editor.perform(Action::Dot);

    assert_eq!(bar(&editor, 0), entered);
    assert_eq!(editor.status(), "There is no room for that in the measure");
}
