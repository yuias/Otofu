//! What the editor holds after an edit of the parts: modes, the selection,
//! the view shown, the status line and the recovery copy.

mod ui_font;

use std::{
    fs,
    path::{Path, PathBuf},
};

use eframe::egui::{Theme, vec2};
use egui_kittest::Harness;
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    doc::{Doc, Opening},
    editor::Editor,
    i18n::{Locale, Msg, tr},
    prefs::Prefs,
    style,
};
use otofu_document::Document;
use otofu_drawlist::{DrawItem, Point};
use otofu_model::{
    Chord, Direction, DirectionKind, Duration, Enclosure, Event, Id, Instrument, Measure,
    NameLanguage, NoteValue, Part, Pitch, Rest, Score, Spanner, SpannerKind, Staff, Step, Voice,
};
use otofu_session::{NewDocument, PartEdit, View};

const EN: NameLanguage = NameLanguage::English;

fn fonts() -> Option<Fonts> {
    let Ok(fonts) = Fonts::load() else {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
        return None;
    };
    Locale::En.set();
    Some(fonts)
}

/// A new score of four bars for `instruments`.
fn blank(instruments: &[Instrument]) -> Option<Editor> {
    let settings = NewDocument {
        instruments: instruments.to_vec(),
        measures: 4,
        ..NewDocument::default()
    };
    Some(Editor::new(Doc::new_blank(&settings, &fonts()?)))
}

fn part_id(editor: &Editor, at: usize) -> Id {
    editor.doc().session().score().parts[at].id
}

fn names(editor: &Editor) -> Vec<String> {
    let score = editor.doc().session().score();
    (0..score.parts.len())
        .map(|at| score.part_name(at))
        .collect()
}

fn remove(editor: &mut Editor, at: usize) {
    let part = part_id(editor, at);
    editor.edit_parts(&PartEdit::Remove { part }, EN);
}

fn move_part(editor: &mut Editor, at: usize, to: usize) {
    let part = part_id(editor, at);
    editor.edit_parts(&PartEdit::Move { part, to }, EN);
}

/// Somewhere on a staff line of the measure at `measure` of staff `staff` of
/// the first system, clear of its centred rest.
fn on_staff(editor: &Editor, staff: usize, measure: usize) -> Point {
    let staff = &editor.doc().session().layout().pages[0].systems[0].staves[staff];
    Point::new(staff.measures[measure].right - 1.0, staff.top + 3.0)
}

/// The selected bars on the first page, as part and measure.
fn picked(editor: &Editor) -> Vec<(usize, usize)> {
    editor
        .picked_bars()
        .iter()
        .map(|bar| (bar.part, bar.measure))
        .collect()
}

/// Parts for `instruments` that hold four quarter notes each, written to a
/// file and opened, so that the document starts saved.
fn opened(fonts: &Fonts, test: &str, instruments: &[Instrument]) -> (Scratch, Editor) {
    let part = |instrument: Instrument| {
        let mut voice = Voice::new(1);
        voice.events = (0..4)
            .map(|_| {
                Event::Chord(Chord::single(
                    Pitch::new(Step::C, 0, 6),
                    Duration::new(NoteValue::Quarter),
                ))
            })
            .collect();
        let mut measure = Measure::default();
        measure.voices.push(voice);
        Part {
            name: Some(instrument.row().name(EN).to_owned()),
            instrument: Some(instrument),
            staves: vec![Staff::new(vec![measure])],
            ..Part::default()
        }
    };
    let score = Score {
        parts: instruments.iter().copied().map(part).collect(),
        ..Score::default()
    };
    saved(fonts, test, score)
}

/// `score` written to a file and opened.
fn saved(fonts: &Fonts, test: &str, mut score: Score) -> (Scratch, Editor) {
    score.assign_ids();
    let scratch = Scratch::new(test);
    let path = scratch.0.join("parts.otofu");
    let document = Document::new(score, Default::default());
    fs::write(&path, document.to_file()).unwrap();
    let Ok(Opening::Ready(doc)) = Doc::open_path(&path, fonts) else {
        panic!("the file opens");
    };
    (scratch, Editor::new(doc))
}

/// A directory of its own, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("otofu-app-parts-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn parts_edit_ends_entry_and_lengths() {
    let Some(fonts) = fonts() else { return };
    let (_scratch, mut editor) = opened(&fonts, "modes", &[Instrument::Flute, Instrument::Cello]);

    // Entering, with the caret on the part that goes.
    editor.perform(Action::Enter);
    assert!(editor.entering() && editor.caret_line().is_some());
    remove(&mut editor, 0);
    assert!(!editor.entering(), "the part removed had the caret");
    assert!(editor.caret_line().is_none() && editor.picks().is_empty());
    assert_eq!(names(&editor), ["Cello"]);

    editor.perform(Action::Lengths);
    assert!(editor.setting_lengths(), "premise: the mode starts");
    editor.edit_parts(
        &PartEdit::Add {
            instrument: Instrument::Flute,
            below: None,
        },
        EN,
    );
    assert!(!editor.setting_lengths());
    assert!(editor.caret_line().is_none());

    // A rename changes no list of parts, so it leaves a mode be.
    editor.perform(Action::Enter);
    let part = part_id(&editor, 0);
    editor.rename_part(part, false, "Solo", EN);
    assert!(editor.entering(), "a rename is no edit of the list");
    assert!(
        editor.status().starts_with("Entering"),
        "{}",
        editor.status()
    );
}

#[test]
fn parts_undo_ends_them_too() {
    let Some(fonts) = fonts() else { return };
    let (_scratch, mut editor) = opened(&fonts, "undo", &[Instrument::Flute]);
    editor.edit_parts(
        &PartEdit::Add {
            instrument: Instrument::Cello,
            below: None,
        },
        EN,
    );

    editor.perform(Action::Enter);
    editor.perform(Action::Undo);
    assert_eq!(names(&editor).len(), 1);
    assert!(!editor.entering(), "Undo changed the parts");

    editor.perform(Action::Lengths);
    assert!(editor.setting_lengths(), "premise: the mode starts");
    editor.perform(Action::Redo);
    assert_eq!(names(&editor).len(), 2);
    assert!(!editor.setting_lengths(), "Redo changed the parts");

    // The Undo of anything else keeps the mode.
    let part = part_id(&editor, 0);
    editor.rename_part(part, false, "Solo", EN);
    editor.perform(Action::Enter);
    editor.perform(Action::Undo);
    assert!(editor.entering());
}

#[test]
fn parts_edit_commits_an_open_name() {
    let Some(mut editor) = blank(&[Instrument::Flute, Instrument::Cello]) else {
        return;
    };
    // Opens the field over the cello's name on the page and types another.
    let type_name = |editor: &mut Editor, old: &str, new: &str| {
        let at = editor
            .page()
            .unwrap()
            .items
            .iter()
            .find_map(|item| match &item.draw {
                DrawItem::Text(run) if run.content == old => Some(run.origin),
                _ => None,
            })
            .expect("the name is drawn");
        // The name ends at its origin.
        editor.open_text(Point::new(at.x - 0.6, at.y - 0.4));
        editor.typing_mut().expect("a name can be typed over").text = new.to_owned();
    };

    type_name(&mut editor, "Cello", "Basso");
    move_part(&mut editor, 1, 0);
    assert!(editor.typing().is_none());
    assert_eq!(names(&editor), ["Basso", "Flute"]);

    // The field of the panel that was not edited is read after the commit, so
    // that the rename does not put the old name back.
    type_name(&mut editor, "Basso", "Continuo");
    let part = part_id(&editor, 0);
    editor.rename_part(part, true, "Cont.", EN);
    let row = &editor.doc().session().part_rows()[0];
    assert_eq!(row.name.as_deref(), Some("Continuo"));
    assert_eq!(row.short.as_deref(), Some("Cont."));

    // Each was a step of its own.
    editor.perform(Action::Undo);
    let row = &editor.doc().session().part_rows()[0];
    assert_eq!(row.name.as_deref(), Some("Continuo"));
    assert_ne!(row.short.as_deref(), Some("Cont."));
}

#[test]
fn parts_selected_bars_stay_on_their_staff() {
    let Some(mut editor) = blank(&[Instrument::Flute, Instrument::Cello]) else {
        return;
    };
    editor.click(on_staff(&editor, 1, 1), false, false);
    assert_eq!(picked(&editor), [(1, 1)], "premise: a bar of the cello");

    move_part(&mut editor, 1, 0);
    assert_eq!(picked(&editor), [(0, 1)]);
    editor.perform(Action::Undo);
    assert_eq!(picked(&editor), [(1, 1)]);
    editor.perform(Action::Redo);
    assert_eq!(picked(&editor), [(0, 1)]);

    remove(&mut editor, 1);
    assert_eq!(picked(&editor), [(0, 1)], "another part went");
    editor.perform(Action::Undo);
    remove(&mut editor, 0);
    assert!(!editor.holds_bars(), "their staff is gone");
    assert!(editor.picks().is_empty());
}

#[test]
fn parts_removing_the_shown_part_shows_the_score() {
    let Some(mut editor) = blank(&[Instrument::Flute, Instrument::Cello]) else {
        return;
    };
    let cello = View::Part(part_id(&editor, 1));
    editor.perform(Action::ShowView(cello));
    assert_eq!(editor.doc().session().view(), cello, "premise");

    remove(&mut editor, 1);
    assert_eq!(editor.doc().session().view(), View::Score);
    assert!(editor.page().is_some());
    assert!(editor.take_redraw());
    assert_eq!(
        editor.doc().view_label(View::Score),
        tr(Msg::ViewScore),
        "the picker has a name for what is shown"
    );
}

#[test]
fn parts_edit_says_the_octaves() {
    let Some(fonts) = fonts() else { return };
    let (_scratch, mut editor) = opened(&fonts, "octaves", &[Instrument::Flute]);
    let part = part_id(&editor, 0);
    let mut change = |instrument| {
        editor.edit_parts(&PartEdit::Change { part, instrument }, EN);
        editor.status()
    };
    assert_eq!(
        change(Instrument::Tuba),
        "Tuba: moved 2 octaves down to fit its range"
    );
    assert_eq!(
        change(Instrument::Piccolo),
        "Piccolo: moved 2 octaves up to fit its range"
    );
    assert_eq!(
        change(Instrument::Horn),
        "Horn in F: moved 1 octave down to fit its range"
    );
    assert_eq!(
        change(Instrument::Glockenspiel),
        "Glockenspiel: moved 1 octave up to fit its range"
    );
    assert!(editor.doc().unsaved());

    // An edit that moves nothing says nothing of octaves.
    editor.rename_part(part, false, "Low", EN);
    assert!(!editor.status().contains("octave"), "{}", editor.status());
}

#[test]
fn parts_edit_says_what_was_done() {
    let Some(fonts) = fonts() else { return };
    let (_scratch, mut editor) = opened(&fonts, "done", &[Instrument::Flute, Instrument::Cello]);
    let add = PartEdit::Add {
        instrument: Instrument::Oboe,
        below: None,
    };
    editor.edit_parts(&add, EN);
    assert_eq!(editor.status(), "Oboe added");
    move_part(&mut editor, 1, 2);
    assert_eq!(editor.status(), "Oboe moved");
    remove(&mut editor, 2);
    assert_eq!(editor.status(), "Oboe removed");
    // What has nothing to say of itself leaves no line either.
    let part = part_id(&editor, 0);
    let change = PartEdit::Change {
        part,
        instrument: Instrument::Oboe,
    };
    editor.edit_parts(&change, EN);
    assert_eq!(editor.status(), "");
    editor.rename_part(part, false, "Solo", EN);
    assert_eq!(editor.status(), "");
}

#[test]
fn parts_edit_says_which_marks_found_no_place() {
    let Some(fonts) = fonts() else { return };
    let part = |name: &str| {
        let measures = (1..=3)
            .map(|number| {
                let mut measure = Measure::new(number);
                let mut voice = Voice::new(1);
                voice.events = vec![Event::Rest(Rest::new(Duration::Measure))];
                measure.voices.push(voice);
                measure
            })
            .collect();
        Part {
            name: Some(name.to_owned()),
            staves: vec![Staff::new(measures)],
            ..Part::default()
        }
    };
    let mut score = Score {
        parts: vec![part("Flute"), part("Oboe")],
        ..Score::default()
    };
    // Bars of the oboe that have nothing for a mark to stand on.
    for bar in [1, 2] {
        score.parts[1].staves[0].measures[bar].voices.clear();
        let mark = Direction {
            kind: DirectionKind::Rehearsal {
                text: "A".to_owned(),
                enclosure: Enclosure::Rectangle,
            },
            placement: None,
            source_height: None,
            offset: Default::default(),
            shift: 0,
            align: None,
        };
        let event = &mut score.parts[0].staves[0].measures[bar].voices[0].events[0];
        // Twice, for a bar said once.
        event.directions_mut().extend([mark.clone(), mark]);
    }
    let (_scratch, mut editor) = saved(&fonts, "marks", score);

    move_part(&mut editor, 0, 1);
    assert_eq!(
        editor.status(),
        "Flute moved \u{b7} No place for the tempo, rehearsal mark or sign of measures 2, 3"
    );
    editor.perform(Action::Undo);
    remove(&mut editor, 0);
    assert_eq!(
        editor.status(),
        "Flute removed \u{b7} No place for the tempo, rehearsal mark or sign of measures 2, 3"
    );
}

#[test]
fn parts_edit_says_that_lines_between_staves_went() {
    let Some(fonts) = fonts() else { return };
    let staff = || {
        let mut voice = Voice::new(1);
        voice.events = vec![Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            Duration::new(NoteValue::Whole),
        ))];
        let mut measure = Measure::new(1);
        measure.voices.push(voice);
        Staff::new(vec![measure])
    };
    let mut score = Score {
        parts: vec![Part {
            name: Some("Piano".to_owned()),
            instrument: Some(Instrument::Piano),
            staves: vec![staff(), staff()],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    let held = &mut score.parts[0];
    let note = |staff: &Staff| staff.measures[0].voices[0].events[0].id();
    let (from, to) = (note(&held.staves[0]), note(&held.staves[1]));
    held.spanners.push(Spanner::new(
        SpannerKind::OctaveLine { octaves: 1 },
        from,
        to,
    ));
    let (_scratch, mut editor) = saved(&fonts, "lines", score);

    let part = part_id(&editor, 0);
    let change = PartEdit::Change {
        part,
        instrument: Instrument::Flute,
    };
    editor.edit_parts(&change, EN);
    assert_eq!(editor.status(), "Lines between the staves were removed");
}

#[test]
fn parts_refused_edit_leaves_the_document_saved() {
    let Some(fonts) = fonts() else { return };
    let (_scratch, mut editor) = opened(&fonts, "refused", &[Instrument::Flute]);
    let part = part_id(&editor, 0);
    assert!(!editor.doc().unsaved());

    let drums = PartEdit::Change {
        part,
        instrument: Instrument::DrumSet,
    };
    assert_eq!(editor.edit_parts(&drums, EN), None);
    assert_eq!(editor.status(), tr(Msg::StatusPartsDrums));
    // The only part.
    assert_eq!(editor.edit_parts(&PartEdit::Remove { part }, EN), None);
    // And edits that would change nothing.
    assert_eq!(editor.edit_parts(&PartEdit::Move { part, to: 0 }, EN), None);
    assert_eq!(editor.rename_part(part, false, "Flute", EN), None);

    assert!(!editor.doc().unsaved());
    assert!(!editor.doc().session().can_undo());
}

#[test]
fn parts_edit_is_in_the_recovery_copy() {
    let Some(fonts) = fonts() else { return };
    let Some(ui_fonts) = ui_font::ui_font() else {
        eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
        return;
    };
    let scratch = Scratch::new("recovery");
    let dir = scratch.0.clone();
    let mut harness = Harness::builder()
        .with_size(vec2(900.0, 560.0))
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

    harness.state_mut().editor.edit_parts(
        &PartEdit::Add {
            instrument: Instrument::Cello,
            below: None,
        },
        EN,
    );
    // A copy is written after a pause.
    harness.run_steps(40);

    let copies: Vec<PathBuf> = fs::read_dir(&scratch.0)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path: &PathBuf| path.extension() == Some("otofu".as_ref()))
        .collect();
    let [copy] = copies.as_slice() else {
        panic!("one copy, not {copies:?}");
    };
    let held = read_copy(copy);
    assert_eq!(held.parts.len(), 2);
    assert_eq!(held.instrument_of(0), Some(Instrument::Cello));
}

fn read_copy(path: &Path) -> Score {
    let bytes = fs::read(path).unwrap();
    let text = Document::file_text(&bytes).unwrap();
    Document::open(&text).unwrap().document.score
}
