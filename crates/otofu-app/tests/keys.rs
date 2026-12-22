//! Entering notes from a MIDI keyboard, given to the editor without a device.

use otofu_app::{actions::Action, assets::Fonts, doc::Doc, editor::Editor, i18n::Locale};
use otofu_drawlist::Point;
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
        instrument: Instrument::Treble,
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
    assert_eq!(editor.status(), "A note cannot go there");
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
