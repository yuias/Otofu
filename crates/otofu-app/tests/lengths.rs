//! The lengths mode, through the editor and the window as a user drives them.

mod ui_font;

use eframe::egui::{self, accesskit::Role, vec2};
use egui_kittest::{Harness, kittest::Queryable};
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
use otofu_drawlist::{Point, Rect};
use otofu_model::{Articulation, Duration, Event, Id, Instrument, NoteValue, SpannerKind, Step};
use otofu_session::{BarChange, KeyEvent, NewDocument};

const ODE: &str = "E4:4 E4:4 F4:4 G4:4 | G4:4 F4:4 E4:4 D4:4 | C4:4 C4:4 D4:4 E4:4 \
     | E4:4. D4:8 D4:2 | E4:4 E4:4 F4:4 G4:4 | G4:4 F4:4 E4:4 D4:4 | C4:4 C4:4 D4:4 E4:4 \
     | D4:4. C4:8 C4:2";

/// Without its first bar, the pickup.
const GRACE: &str = "G4:2 B4:8 G4:8 | B4:2 A4:4 | G4:2 E4:4 | D4:2 D4:4 | G4:2 B4:8 G4:8 \
     | B4:2 A4:4 | D5:2.~ | D5:4 r:4 B4:4 | D5:4. B4:8 D5:8 B4:8 | G4:2 D4:4 \
     | E4:4. G4:8 G4:8 E4:8 | D4:2 D4:4 | G4:2 B4:8 G4:8 | B4:2 A4:4 | G4:2.~ | G4:2";

const ROW: &str = "C4:4. C4:4. | C4:4 D4:8 E4:4. | E4:4 D4:8 E4:4 F4:8 | G4:2. \
     | C5:8 C5:8 C5:8 G4:8 G4:8 G4:8 | E4:8 E4:8 E4:8 C4:8 C4:8 C4:8 \
     | G4:4 F4:8 E4:4 D4:8 | C4:2.";

fn fonts() -> Option<Fonts> {
    let fonts = Fonts::load().ok();
    if fonts.is_none() {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
    }
    fonts
}

fn blank(time: (u8, u8), measures: u32) -> Option<Editor> {
    let fonts = fonts()?;
    Locale::En.set();
    let settings = NewDocument {
        time,
        measures,
        instruments: vec![Instrument::TrebleStaff],
        ..NewDocument::default()
    };
    Some(Editor::new(Doc::new_blank(&settings, &fonts)))
}

/// The MIDI key of a pitch written as `C4`.
fn midi(pitch: &str) -> u8 {
    let (step, octave) = pitch.split_at(1);
    let semitone = match step {
        "C" => 0,
        "D" => 2,
        "E" => 4,
        "F" => 5,
        "G" => 7,
        "A" => 9,
        "B" => 11,
        _ => panic!("a step: {pitch}"),
    };
    (octave.parse::<u8>().expect("an octave") + 1) * 12 + semitone
}

fn strike(editor: &mut Editor, pitch: &str) {
    editor.key(KeyEvent::Down(midi(pitch)), true);
    editor.key(KeyEvent::Up(midi(pitch)), true);
}

/// Plays each pitch as an eighth, leaving entry on.
fn play(editor: &mut Editor, pitches: &str) {
    editor.choose_value(NoteValue::Eighth);
    editor.perform(Action::Enter);
    for pitch in pitches.split_whitespace() {
        strike(editor, pitch);
    }
}

fn digit(written: &str) -> Action {
    Action::Value(match written {
        "1" => NoteValue::Whole,
        "2" => NoteValue::Half,
        "4" => NoteValue::Quarter,
        "8" => NoteValue::Eighth,
        _ => panic!("a value: {written}"),
    })
}

/// The first voice as written in the melodies: a token an event, `|` between
/// bars, up to the last bar that holds more than a whole-bar rest.
fn read(editor: &Editor) -> String {
    let score = editor.doc().session().score();
    let tied: Vec<Id> = score.parts[0]
        .spanners
        .iter()
        .filter(|spanner| spanner.kind == SpannerKind::Tie)
        .map(|spanner| spanner.from)
        .collect();
    let value = |duration: Duration| match duration {
        Duration::Measure => "w".to_owned(),
        Duration::Written { value, dots, .. } => {
            let value = match value {
                NoteValue::Whole => "1",
                NoteValue::Half => "2",
                NoteValue::Quarter => "4",
                NoteValue::Eighth => "8",
                NoteValue::Sixteenth => "16",
                other => panic!("{other:?} is in no melody"),
            };
            format!("{value}{}", ".".repeat(dots.into()))
        }
        Duration::Exact(beats) => panic!("an unwritten length {beats}"),
    };
    let mut bars: Vec<String> = score.parts[0].staves[0]
        .measures
        .iter()
        .map(|measure| {
            let events = measure.voices.first().map_or(&[][..], |v| &v.events);
            let tokens: Vec<String> = events
                .iter()
                .map(|event| match event {
                    Event::Rest(rest) => format!("r:{}", value(rest.duration)),
                    Event::Chord(chord) => {
                        let notes: String = chord
                            .notes
                            .iter()
                            .map(|note| {
                                let pitch = note.pitch().expect("pitched");
                                let step = match pitch.step {
                                    Step::C => 'C',
                                    Step::D => 'D',
                                    Step::E => 'E',
                                    Step::F => 'F',
                                    Step::G => 'G',
                                    Step::A => 'A',
                                    Step::B => 'B',
                                };
                                format!("{step}{}", pitch.octave)
                            })
                            .collect();
                        let tie = if tied.contains(&chord.notes[0].id) {
                            "~"
                        } else {
                            ""
                        };
                        format!("{notes}:{}{tie}", value(chord.duration))
                    }
                })
                .collect();
            tokens.join(" ")
        })
        .collect();
    while bars
        .last()
        .is_some_and(|bar| bar == "r:w" || bar.is_empty())
    {
        bars.pop();
    }
    bars.join(" | ")
}

/// The id of the first note, or the rest, at `index` of a bar.
fn at(editor: &Editor, bar: usize, index: usize) -> Id {
    let measures = &editor.doc().session().score().parts[0].staves[0].measures;
    match &measures[bar].voices[0].events[index] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(rest) => rest.id,
    }
}

fn picked(editor: &Editor) -> Vec<Id> {
    editor.picks().iter().map(|pick| pick.source.id).collect()
}

/// The middle of what is drawn for `id` on the first page, a notehead or a
/// rest.
fn middle(editor: &Editor, id: Id) -> Point {
    let all = Rect::new(f32::MIN, f32::MIN, f32::MAX, f32::MAX);
    let target = editor
        .doc()
        .session()
        .within(0, all)
        .into_iter()
        .find(|target| {
            target.source.id == id
                && matches!(
                    target.role,
                    otofu_engrave::layout::MarkRole::Notehead
                        | otofu_engrave::layout::MarkRole::Rest
                )
        })
        .expect("the note is drawn");
    Point::new(
        (target.rect.left + target.rect.right) / 2.0,
        (target.rect.top + target.rect.bottom) / 2.0,
    )
}

fn click(editor: &mut Editor, id: Id) {
    let point = middle(editor, id);
    editor.click(point, false, false);
}

/// Plays `melody` at one value, then gives every note its length in the mode.
/// Answers the keys pressed, `M` and Escape not counted.
fn give_lengths(editor: &mut Editor, melody: &str) -> usize {
    let tokens: Vec<&str> = melody
        .split_whitespace()
        .filter(|&token| token != "|")
        .collect();
    let notes: Vec<&str> = tokens
        .iter()
        .filter(|token| !token.starts_with('r'))
        .map(|token| token.split(':').next().expect("a pitch"))
        .collect();
    play(editor, &notes.join(" "));
    editor.perform(Action::Lengths);
    let mut presses = 0;
    let mut press = |editor: &mut Editor, action| {
        editor.perform(action);
        presses += 1;
    };
    for token in tokens {
        let (pitch, written) = token.split_once(':').expect("a value");
        let (written, tied) = match written.strip_suffix('~') {
            Some(written) => (written, true),
            None => (written, false),
        };
        if pitch == "r" {
            press(editor, Action::EnterRest);
            press(editor, digit(written));
            continue;
        }
        press(editor, digit(written.trim_end_matches('.')));
        if written.ends_with('.') {
            press(editor, Action::Dot);
        }
        if tied {
            press(editor, Action::Tie);
        }
    }
    editor.perform(Action::Select);
    presses
}

#[test]
fn ode_takes_32_presses() {
    let Some(mut editor) = blank((4, 4), 8) else {
        return;
    };
    assert_eq!(give_lengths(&mut editor, ODE), 32);
    assert_eq!(read(&editor), ODE);
}

#[test]
fn grace_takes_44_presses() {
    let Some(mut editor) = blank((3, 4), 16) else {
        return;
    };
    assert_eq!(give_lengths(&mut editor, GRACE), 44);
    // The last note is a half, and a rest fills its bar.
    assert_eq!(read(&editor), format!("{GRACE} r:4"));
}

#[test]
fn row_takes_32_presses() {
    let Some(mut editor) = blank((6, 8), 8) else {
        return;
    };
    assert_eq!(give_lengths(&mut editor, ROW), 32);
    assert_eq!(read(&editor), ROW);
}

#[test]
fn grace_with_its_pickup_takes_45_presses() {
    let Some(mut editor) = blank((3, 4), 17) else {
        return;
    };
    // A click on a staff line selects the bar, whose page menu has Pickup.
    let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
    let line = Point::new(staff.measures[0].right - 2.5, staff.top + 3.0);
    editor.click(line, false, false);
    assert!(editor.holds_bars());
    editor.perform(Action::Bars(BarChange::Pickup(Some((
        NoteValue::Quarter,
        0,
    )))));
    let melody = format!("D4:4 | {GRACE}");

    assert_eq!(give_lengths(&mut editor, &melody), 45);

    // The last bar is not shortened.
    assert_eq!(read(&editor), format!("{melody} r:4"));
}

#[test]
fn lengths_starts_after_playing_and_ends_with_escape() {
    let Some(mut editor) = blank((4, 4), 4) else {
        return;
    };
    // Nothing to start on.
    editor.perform(Action::Lengths);
    assert!(!editor.setting_lengths());
    assert_eq!(editor.status(), "Lengths: select a note");

    play(&mut editor, "C4 D4 E4");
    editor.perform(Action::Lengths);

    assert!(editor.setting_lengths() && !editor.entering());
    let first = at(&editor, 0, 0);
    assert_eq!(picked(&editor), [first]);
    assert_eq!(editor.status(), "Lengths \u{b7} C4 \u{b7} Eighth note");
    assert_eq!(editor.shown_value(), Some(NoteValue::Eighth));
    let labels: Vec<&str> = editor.hints(false).iter().map(|hint| hint.label).collect();
    assert_eq!(
        labels,
        [
            Msg::HintValue,
            Msg::HintDot,
            Msg::HintRestBefore,
            Msg::HintNavigate,
            Msg::HintLeave
        ]
        .map(tr)
    );

    // Pressed again it does not go back to the first note played.
    editor.perform(Action::Next);
    editor.perform(Action::Lengths);
    assert_eq!(picked(&editor), [at(&editor, 0, 1)]);
    // With nothing selected it starts anew, and the other keys do nothing.
    editor.perform(Action::Deselect);
    assert_eq!(editor.status(), "Lengths: select a note");
    assert!(editor.caret_line().is_none());
    let before = read(&editor);
    for action in [
        digit("2"),
        Action::Dot,
        Action::EnterRest,
        Action::Delete,
        Action::Next,
        Action::Tuplet,
    ] {
        assert_eq!(editor.perform(action), Effect::None);
    }
    assert_eq!(read(&editor), before);
    editor.perform(Action::Lengths);
    assert_eq!(picked(&editor), [at(&editor, 0, 0)]);

    editor.perform(Action::Select);
    assert!(!editor.setting_lengths() && !editor.entering());
    assert_eq!(picked(&editor), [at(&editor, 0, 0)]);
    assert_eq!(editor.status(), "notehead \u{2014} C4");
    assert!(editor.caret_line().is_none());
}

#[test]
fn lengths_shows_the_caret_at_the_current_note() {
    let Some(mut editor) = blank((4, 4), 4) else {
        return;
    };
    play(&mut editor, "C4 D4 E4");
    editor.perform(Action::Lengths);
    let caret = |editor: &Editor| editor.caret_line().expect("a caret").x;
    let head = |editor: &Editor| middle(editor, picked(editor)[0]).x;

    let first = caret(&editor);
    assert!(first < head(&editor) && head(&editor) - first < 3.0);
    editor.perform(digit("4"));
    let second = caret(&editor);
    assert!(second > first);
    assert!(second < head(&editor) && head(&editor) - second < 3.0);
    editor.perform(Action::Previous);
    assert!((caret(&editor) - first).abs() < 0.5);
}

#[test]
fn lengths_sounds_the_note_it_comes_to() {
    let Some(mut editor) = blank((4, 4), 4) else {
        return;
    };
    play(&mut editor, "C4 D4 E4");
    editor.take_heard();
    editor.perform(Action::Lengths);
    assert!(editor.take_heard().is_empty(), "M itself is silent");

    editor.perform(digit("4"));
    assert_eq!(editor.take_heard(), picked(&editor));
    editor.perform(Action::Previous);
    assert_eq!(editor.take_heard(), [at(&editor, 0, 0)]);
    strike(&mut editor, "G4");
    assert_eq!(editor.take_heard(), [at(&editor, 0, 0)]);
    let third = at(&editor, 0, 2);
    click(&mut editor, third);
    assert_eq!(editor.take_heard(), [third]);
    // A rest is silent.
    editor.perform(Action::EnterRest);
    assert!(editor.take_heard().is_empty());
}

#[test]
fn lengths_follows_a_click() {
    let Some(mut editor) = blank((4, 4), 4) else {
        return;
    };
    play(&mut editor, "C4 D4 E4 F4 G4 A4 B4 C5");
    editor.perform(Action::Lengths);
    let first = editor.caret_line().expect("a caret").x;

    let third = at(&editor, 0, 2);
    click(&mut editor, third);
    assert_eq!(editor.status(), "Lengths \u{b7} E4 \u{b7} Eighth note");
    assert!(editor.caret_line().expect("a caret").x > first);
    editor.perform(digit("4"));
    assert!(read(&editor).starts_with("C4:8 D4:8 E4:4 F4:8"));
    // A dot after another click means the note clicked, not the one just left.
    let second = at(&editor, 0, 1);
    click(&mut editor, second);
    editor.perform(Action::Dot);
    assert!(read(&editor).starts_with("C4:8 D4:8. E4:4"));
}

#[test]
fn lengths_shows_every_piece_of_a_cut_note() {
    let Some(mut editor) = blank((4, 4), 4) else {
        return;
    };
    play(&mut editor, "C4 D4 E4 F4");
    editor.perform(Action::Lengths);
    editor.perform(digit("4"));
    editor.perform(digit("2"));
    editor.perform(digit("2"));
    assert_eq!(read(&editor), "C4:4 D4:2 E4:4~ | E4:4 F4:8 r:8 r:2");
    // The dot acts on the note just left, both its pieces one.
    editor.perform(Action::Previous);
    let pieces = [at(&editor, 0, 2), at(&editor, 1, 0)];
    assert_eq!(picked(&editor), pieces);
    assert_eq!(editor.status(), "Lengths \u{b7} E4 \u{b7} Half note");
    assert_eq!(editor.shown_value(), Some(NoteValue::Half));

    let first = at(&editor, 0, 0);
    click(&mut editor, first);
    for piece in pieces {
        click(&mut editor, piece);
        assert_eq!(picked(&editor), pieces);
        assert_eq!(editor.status(), "Lengths \u{b7} E4 \u{b7} Half note");
    }
    // A key on the keyboard changes both.
    strike(&mut editor, "A4");
    assert_eq!(read(&editor), "C4:4 D4:2 A4:4~ | A4:4 F4:8 r:8 r:2");
}

#[test]
fn lengths_dot_from_the_menu_acts_on_the_note_clicked() {
    let Some(mut editor) = blank((4, 4), 4) else {
        return;
    };
    play(&mut editor, "C4 D4 E4");
    editor.perform(Action::Lengths);
    editor.perform(digit("4"));
    // The second note is current. A dot by key would fall on the first.
    let second = at(&editor, 0, 1);
    let point = middle(&editor, second);
    editor.context(point);
    editor.perform(Action::Dot);
    assert!(read(&editor).starts_with("C4:4 D4:8. E4:8"));
}

#[test]
fn lengths_leaves_the_document_saved_until_an_edit() {
    let Some(mut editor) = blank((4, 4), 4) else {
        return;
    };
    play(&mut editor, "C4 D4 E4");
    editor.perform(Action::Select);
    let file = std::env::temp_dir().join(format!("otofu-lengths-{}.otofu", std::process::id()));
    editor.doc_mut().save_to(&file).expect("a writable file");
    std::fs::remove_file(&file).expect("the file was written");

    editor.perform(Action::Lengths);
    editor.perform(Action::Previous);
    editor.perform(Action::Next);
    let third = at(&editor, 0, 2);
    click(&mut editor, third);
    // The value it has already.
    editor.perform(digit("8"));
    editor.perform(Action::Tie);
    editor.key(KeyEvent::Up(60), true);
    editor.key(KeyEvent::Down(60), false);
    assert!(!editor.doc().unsaved(), "none of these edits");
    // An undo edits, so the document is saved again after it.
    assert_eq!(editor.perform(Action::Undo), Effect::Redraw, "the notes");
    editor.perform(Action::Redo);
    editor.doc_mut().save_to(&file).expect("a writable file");
    std::fs::remove_file(&file).expect("the file was written");
    let third = at(&editor, 0, 2);
    click(&mut editor, third);
    assert!(!editor.doc().unsaved());

    assert_eq!(editor.perform(digit("4")), Effect::Redraw);
    assert!(editor.doc().unsaved());
}

#[test]
fn lengths_undo_goes_back_one_key() {
    let Some(mut editor) = blank((4, 4), 4) else {
        return;
    };
    play(&mut editor, "C4 D4 E4");
    editor.perform(Action::Lengths);
    editor.perform(digit("4"));
    editor.perform(digit("4"));

    editor.perform(Action::Undo);

    assert!(read(&editor).starts_with("C4:4 D4:8 E4:8"));
    assert_eq!(picked(&editor), [at(&editor, 0, 1)]);
    assert_eq!(editor.status(), "Lengths \u{b7} D4 \u{b7} Eighth note");
    editor.perform(Action::Redo);
    assert!(read(&editor).starts_with("C4:4 D4:4 E4:8"));
    assert_eq!(picked(&editor), [at(&editor, 0, 2)]);
}

#[test]
fn lengths_says_why_it_refused() {
    let Some(mut editor) = blank((4, 4), 3) else {
        return;
    };
    // Music that stays, two bars on.
    let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
    let later = Point::new(staff.measures[2].left + 1.5, staff.top + 2.0);
    editor.choose_value(NoteValue::Whole);
    editor.perform(Action::Enter);
    editor.click(later, false, false);
    editor.perform(Action::Select);
    let first = at(&editor, 0, 0);
    click(&mut editor, first);
    play(&mut editor, "C4 D4 E4 F4 G4 A4 B4 C5");
    editor.perform(Action::Lengths);

    editor.perform(Action::Tie);
    assert_eq!(editor.status(), "A tie needs the same note after it");
    editor.perform(digit("2"));
    editor.perform(digit("2"));
    let before = read(&editor);
    editor.perform(digit("2"));
    let message = "No empty measures left before the music that follows. Insert measures first";
    assert_eq!(editor.status(), message);
    // A dot would fall on the note the digit did not set.
    editor.perform(Action::Dot);
    assert_eq!(editor.status(), message);
    assert_eq!(read(&editor), before);

    let last = at(&editor, 1, editor_events(&editor, 1) - 2);
    click(&mut editor, last);
    editor.perform(digit("8"));
    strike(&mut editor, "C4");
    assert_eq!(
        editor.status(),
        "That was the last note. Press E to enter more"
    );
}

fn editor_events(editor: &Editor, bar: usize) -> usize {
    editor.doc().session().score().parts[0].staves[0].measures[bar].voices[0]
        .events
        .len()
}

#[test]
fn lengths_pressed_again_goes_on_from_the_selection() {
    let Some(mut editor) = blank((4, 4), 4) else {
        return;
    };
    play(&mut editor, "C4 D4 E4 F4");
    editor.perform(Action::Lengths);
    for _ in 0..4 {
        editor.perform(digit("4"));
    }
    editor.perform(Action::Select);

    // The last note entered is selected, which is where the mode starts now.
    let last = at(&editor, 0, 3);
    assert_eq!(picked(&editor), [last]);
    editor.perform(Action::Lengths);
    assert_eq!(picked(&editor), [last]);
    editor.perform(digit("8"));
    assert_eq!(read(&editor), "C4:4 D4:4 E4:4 F4:8 r:8");

    // What is played afterwards is where it starts again.
    editor.perform(Action::Enter);
    for pitch in ["G4", "A4"] {
        strike(&mut editor, pitch);
    }
    editor.perform(Action::Lengths);
    assert_eq!(editor.status(), "Lengths \u{b7} G4 \u{b7} Eighth note");
}

#[test]
fn lengths_goes_on_in_entry_after_the_last_note() {
    let Some(mut editor) = blank((4, 4), 4) else {
        return;
    };
    play(&mut editor, "C4 D4 E4");
    editor.perform(Action::Lengths);
    for _ in 0..3 {
        editor.perform(digit("4"));
    }

    editor.perform(Action::Enter);
    assert!(editor.entering() && !editor.setting_lengths());
    strike(&mut editor, "F4");

    assert!(read(&editor).starts_with("C4:4 D4:4 E4:4 F4:8"));
}

#[test]
fn lengths_takes_a_mark_off_alone() {
    let Some(mut editor) = blank((4, 4), 4) else {
        return;
    };
    play(&mut editor, "C4 D4 E4");
    editor.perform(Action::Lengths);
    editor.perform(Action::Articulation(Articulation::Staccato));
    editor.perform(Action::Slur);
    let marked = |editor: &Editor, role| {
        let all = Rect::new(f32::MIN, f32::MIN, f32::MAX, f32::MAX);
        let session = editor.doc().session();
        let target = session
            .within(0, all)
            .into_iter()
            .find(|target| target.role == role);
        // A little more than its ink, for a sweep to hold it whole.
        target.map(|target| {
            Rect::new(
                target.rect.left - 0.1,
                target.rect.top - 0.1,
                target.rect.right + 0.1,
                target.rect.bottom + 0.1,
            )
        })
    };
    let before = read(&editor);
    use otofu_engrave::layout::MarkRole;

    for role in [MarkRole::Articulation, MarkRole::Slur] {
        editor.perform(Action::Deselect);
        let around = marked(&editor, role).expect("the mark is drawn");
        editor.sweep(around, false);
        assert!(
            editor.picks().iter().all(|pick| pick.role == role),
            "the mark alone: {:?}",
            editor.picks()
        );

        editor.perform(Action::Delete);

        assert!(marked(&editor, role).is_none());
        assert_eq!(read(&editor), before);
    }
    assert!(editor.setting_lengths());
}

#[test]
fn lengths_acts_on_bars_as_while_selecting() {
    let Some(mut editor) = blank((4, 4), 4) else {
        return;
    };
    play(&mut editor, "C4 D4 E4");
    editor.perform(Action::Lengths);
    let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
    let line = Point::new(staff.measures[0].right - 1.2, staff.top + 3.0);
    let empty = Point::new(staff.measures[1].right - 2.5, staff.top + 3.0);
    editor.click(line, false, false);
    assert!(editor.holds_bars());
    assert!(editor.caret_line().is_none());
    assert_eq!(editor.status(), "Measure 1");
    let copied = editor.copied().expect("bars are held");
    // A played key changes nothing.
    let before = read(&editor);
    strike(&mut editor, "A4");
    assert_eq!(read(&editor), before);
    editor.click(empty, false, false);
    editor.paste(&copied);
    assert_eq!(read(&editor), format!("{before} | {before}"));
    editor.perform(Action::Delete);
    assert_eq!(read(&editor), before);
    assert!(editor.holds_bars(), "the bars stay selected, as places");

    // M starts on the first note of the bars.
    editor.click(line, false, false);
    editor.perform(Action::Lengths);
    assert_eq!(picked(&editor), [at(&editor, 0, 0)]);
    assert!(editor.setting_lengths());
}

#[test]
fn lengths_leaves_several_notes_to_the_selection() {
    // The same keys on the same two notes, in the mode and while selecting.
    let (Some(mut editor), Some(mut plain)) = (blank((4, 4), 4), blank((4, 4), 4)) else {
        return;
    };
    play(&mut editor, "C4 D4 E4 F4");
    editor.perform(Action::Lengths);
    play(&mut plain, "C4 D4 E4 F4");
    plain.perform(Action::Select);
    for editor in [&mut editor, &mut plain] {
        let (second, third) = (at(editor, 0, 1), at(editor, 0, 2));
        click(editor, second);
        let point = middle(editor, third);
        editor.click(point, true, false);
    }
    let in_mode = |editor: &Editor| {
        let hints = editor.hints(false);
        hints
            .iter()
            .any(|hint| hint.label == tr(Msg::HintRestBefore))
    };

    assert_eq!(editor.status(), "2 selected");
    assert!(editor.caret_line().is_none());
    assert!(!in_mode(&editor) && !editor.values_are_keys());
    // A played key has no one note to change.
    let before = read(&editor);
    strike(&mut editor, "A4");
    assert_eq!(read(&editor), before);
    for action in [Action::Value(NoteValue::Sixteenth), Action::Delete] {
        editor.perform(action);
        plain.perform(action);
        assert_eq!(read(&editor), read(&plain), "{action:?}");
        assert!(editor.setting_lengths());
    }
    assert!(!read(&editor).contains("D4") && !read(&editor).contains("E4"));

    // Swept notes are no different, and the arrows stay with the mode.
    let (first, last) = (at(&editor, 0, 0), at(&editor, 0, 3));
    let (left, right) = (middle(&editor, first), middle(&editor, last));
    editor.perform(Action::Deselect);
    let around = Rect::new(left.x - 2.0, left.y - 6.0, right.x + 2.0, left.y + 6.0);
    editor.sweep(around, false);
    assert!(picked(&editor).contains(&first) && picked(&editor).contains(&last));
    assert!(editor.caret_line().is_none());
    editor.perform(Action::Next);
    assert_eq!(picked(&editor), [at(&editor, 0, 1)]);
    assert!(
        editor.status().starts_with("Lengths"),
        "{}",
        editor.status()
    );
    assert!(editor.caret_line().is_some() && in_mode(&editor));

    // One note again takes the keys as before.
    click(&mut editor, first);
    editor.perform(digit("4"));
    assert!(read(&editor).starts_with("C4:4 "), "{}", read(&editor));
    assert!(editor.status().starts_with("Lengths"));
}

/// A window on a blank score with three notes played and the mode on.
fn window() -> Option<Harness<'static, App>> {
    let (Some(fonts), Some(ui_fonts)) = (fonts(), ui_font::ui_font()) else {
        eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
        return None;
    };
    Locale::En.set();
    let mut harness = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| App::new(fonts, Prefs::default()));
    harness.run();
    let editor = &mut harness.state_mut().editor;
    play(editor, "C4 D4 E4");
    harness.run();
    harness.key_press(egui::Key::M);
    harness.run();
    Some(harness)
}

#[test]
fn lengths_palette_values_act_as_digits() {
    let Some(mut harness) = window() else { return };
    assert!(harness.state().editor.setting_lengths());
    let press = |harness: &mut Harness<'_, App>, label: &str| {
        harness.get_by_role_and_label(Role::Button, label).click();
        harness.run();
    };

    press(&mut harness, "Quarter note");

    let editor = &harness.state().editor;
    assert!(read(editor).starts_with("C4:4 D4:8 E4:8"));
    assert_eq!(picked(editor), [at(editor, 0, 1)]);
    assert_eq!(editor.shown_value(), Some(NoteValue::Eighth));
    // Not a choice of what entry puts in.
    assert_eq!(editor.value(), NoteValue::Eighth);

    // Folded, the mode's button alone shows, and it brings the mode back.
    press(&mut harness, tr(Msg::PaletteCollapse));
    let shown = |harness: &Harness<'_, App>, msg| {
        harness
            .query_by_role_and_label(Role::Button, tr(msg))
            .is_some()
    };
    assert!(shown(&harness, Msg::ToolLengths));
    assert!(!shown(&harness, Msg::ToolEnter) && !shown(&harness, Msg::ToolSelect));
    press(&mut harness, tr(Msg::PaletteExpand));

    press(&mut harness, tr(Msg::ToolSelect));
    assert!(!harness.state().editor.setting_lengths());
    press(&mut harness, tr(Msg::ToolLengths));
    assert!(harness.state().editor.setting_lengths());
    press(&mut harness, tr(Msg::ToolEnter));
    assert!(harness.state().editor.entering());
    assert!(!harness.state().editor.setting_lengths());
}
