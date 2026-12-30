//! The keys that act on the selection, driven through the editor as the window
//! drives it: each is one batch, so one undo takes it back.

use eframe::egui::{Event, Key, Modifiers};
use otofu_app::{
    actions::{Action, pressed},
    assets::Fonts,
    doc::Doc,
    editor::{Editor, Effect},
    i18n::{Msg, tr},
    menu::{Entry, Kind, context},
};
use otofu_drawlist::{PathCommand, Point, Rect};
use otofu_engrave::{
    Target,
    layout::{Attached, Layout, MarkKind, MarkRole, Source},
};
use otofu_model::{
    Accidental, Arpeggio, Articulation, BeamAction, Beats, Chord, Command, DirectionKind, Duration,
    Enclosure, Event as Sounding, Fingering, GlissandoLine, Grace, Hairpin, Id, NotePlacement,
    NoteValue, OrnamentKind, Pitch, Placement, QuarterForm, RollDirection, SlideLength, Spanner,
    SpannerKind, StemDirection, Step, TimeSignature,
};
use otofu_session::{
    Caret, ChordMark, EntryMode, KeyEvent, LineKind, NewDocument, Reading, RehearsalStyle,
    RepeatSign,
};

/// A blank score with a quarter note entered into each of its first measures.
struct Setup {
    editor: Editor,
    /// The notes entered, in order, as the first note of each chord.
    notes: Vec<Id>,
}

/// Enters a quarter note into `measure`, `across` of the way along it and
/// `down` staff spaces below the top line.
fn enter(editor: &mut Editor, measure: usize, across: f32, down: f32) -> Id {
    let session = editor.doc().session();
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[measure];
    let point = Point::new(bar.left + (bar.right - bar.left) * across, staff.top + down);
    let entry = session
        .placing(
            0,
            point,
            NoteValue::Quarter,
            None,
            EntryMode::Overwrite,
            false,
        )
        .expect("the point is on the staff");
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(entry.commands)
        .expect("the measure takes the note");
    editor.settle(&changed);
    entry.entered[0]
}

fn setup(downs: &[f32]) -> Option<Setup> {
    let fonts = match Fonts::load() {
        Ok(fonts) => fonts,
        Err(_) => {
            eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
            return None;
        }
    };
    let mut editor = Editor::new(Doc::new_blank(&NewDocument::default(), &fonts));
    let notes = downs
        .iter()
        .enumerate()
        .map(|(measure, &down)| enter(&mut editor, measure, 0.3, down))
        .collect();
    Some(Setup { editor, notes })
}

/// What the page draws for `id` that a click can pick.
fn notehead(editor: &Editor, id: Id) -> Target {
    let page = editor.page().unwrap();
    let whole = Rect::new(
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
        .find(|target| target.source.id == id && target.role == MarkRole::Notehead)
        .expect("the note is drawn")
}

/// The fingering drawn on `id`.
fn fingering_of(editor: &Editor, id: Id) -> Target {
    let page = editor.page().unwrap();
    let whole = Rect::new(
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
        .find(|target| {
            target.source.id == id
                && matches!(target.source.attachment(), Some((Attached::Fingering, _)))
        })
        .expect("the fingering is drawn")
}

fn centre(rect: Rect) -> Point {
    Point::new(
        (rect.left + rect.right) / 2.0,
        (rect.top + rect.bottom) / 2.0,
    )
}

/// Gives `note` a fingering and redraws, as an edit from outside the editor.
fn finger(editor: &mut Editor, note: Id) {
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetFingering {
            note,
            fingering: Some(Fingering {
                text: "3".to_owned(),
                placement: None,
            }),
        }])
        .expect("a note takes a fingering");
    editor.settle(&changed);
}

fn select(editor: &mut Editor, id: Id, additive: bool) {
    let rect = notehead(editor, id).rect;
    let at = Point::new(
        (rect.left + rect.right) / 2.0,
        (rect.top + rect.bottom) / 2.0,
    );
    editor.click(at, additive, false);
}

fn placement(editor: &Editor, id: Id) -> otofu_model::Pitch {
    match editor.doc().session().read(id) {
        Some(Reading::Note {
            placement: NotePlacement::Pitched(pitch),
            ..
        }) => pitch,
        other => panic!("not a pitched note: {other:?}"),
    }
}

fn accidental(editor: &Editor, id: Id) -> Option<Accidental> {
    editor.doc().session().score().note(id).unwrap().accidental
}

fn chord_of(editor: &Editor, note: Id) -> Id {
    match editor.doc().session().read(note) {
        Some(Reading::Note {
            chord: Some(chord), ..
        }) => chord,
        other => panic!("not a note of a chord: {other:?}"),
    }
}

fn degree(pitch: otofu_model::Pitch) -> i32 {
    i32::from(pitch.octave) * 7 + pitch.step as i32
}

#[test]
fn arrow_up_moves_a_note_a_step() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    let note = notes[0];
    select(&mut editor, note, false);
    let before = placement(&editor, note);
    let score = editor.doc().session().score().clone();

    assert_eq!(editor.perform(Action::PitchUp), Effect::Redraw);
    assert_eq!(degree(placement(&editor, note)), degree(before) + 1);
    // Still the one picked, now reading as what it became.
    assert_eq!(editor.picks().len(), 1);
    assert!(matches!(
        editor.picks()[0].reading,
        Some(Reading::Note { placement: NotePlacement::Pitched(pitch), .. })
            if degree(pitch) == degree(before) + 1
    ));

    editor.perform(Action::OctaveDown);
    assert_eq!(degree(placement(&editor, note)), degree(before) - 6);

    // One undo for each gesture.
    editor.perform(Action::Undo);
    assert_eq!(degree(placement(&editor, note)), degree(before) + 1);
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &score);
}

#[test]
fn sharp_twice_takes_it_off() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    let note = notes[0];
    select(&mut editor, note, false);
    assert_eq!(accidental(&editor, note), None);

    editor.perform(Action::Sharp);
    assert_eq!(accidental(&editor, note), Some(Accidental::Sharp));
    // A different sign replaces it rather than taking it off.
    editor.perform(Action::Flat);
    assert_eq!(accidental(&editor, note), Some(Accidental::Flat));
    editor.perform(Action::Sharp);
    editor.perform(Action::Sharp);
    assert_eq!(accidental(&editor, note), None);

    editor.perform(Action::Undo);
    assert_eq!(accidental(&editor, note), Some(Accidental::Sharp));
}

#[test]
fn a_digit_sets_the_value_of_every_held_chord() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 3.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    select(&mut editor, notes[1], true);
    let score = editor.doc().session().score().clone();

    assert_eq!(
        editor.perform(Action::Value(NoteValue::Eighth)),
        Effect::Redraw
    );
    for &note in &notes {
        assert_eq!(
            editor.doc().session().read(chord_of(&editor, note)),
            Some(Reading::Chord {
                duration: Duration::new(NoteValue::Eighth),
                stem: StemDirection::Automatic
            })
        );
    }
    assert_eq!(editor.picks().len(), 2, "the selection stands");

    // A dot goes on both, and comes off both.
    editor.perform(Action::Dot);
    for &note in &notes {
        assert!(matches!(
            editor.doc().session().read(chord_of(&editor, note)),
            Some(Reading::Chord {
                duration: Duration::Written { dots: 1, .. },
                ..
            })
        ));
    }

    editor.perform(Action::Undo);
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &score);
}

#[test]
fn no_room_for_a_dot_says_so() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    let before = editor.doc().session().score().clone();
    editor.perform(Action::Value(NoteValue::Whole));
    let full = editor.doc().session().score().clone();

    for action in [Action::Dot, Action::Value(NoteValue::Breve)] {
        assert_eq!(editor.perform(action), Effect::None);
        assert_eq!(editor.status(), tr(Msg::StatusNoRoom));
        assert_eq!(editor.doc().session().score(), &full);
    }
    // The value it already has changes nothing and is no step to undo.
    assert_eq!(
        editor.perform(Action::Value(NoteValue::Whole)),
        Effect::None
    );

    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &before);
}

#[test]
fn double_dot_from_the_menu_is_ticked() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    let before = editor.doc().session().score().clone();
    let ticked = |editor: &Editor| {
        context(editor).into_iter().find_map(|entry| match entry {
            Entry::Item(item) if item.action == Action::DoubleDot => item.checked,
            _ => None,
        })
    };
    let dots = |editor: &Editor| match editor.doc().session().read(chord_of(editor, notes[0])) {
        Some(Reading::Chord {
            duration: Duration::Written { dots, .. },
            ..
        }) => dots,
        other => panic!("expected a written chord, not {other:?}"),
    };
    assert_eq!(ticked(&editor), Some(false));

    assert_eq!(editor.perform(Action::DoubleDot), Effect::Redraw);
    assert_eq!(dots(&editor), 2);
    assert_eq!(ticked(&editor), Some(true));
    assert_eq!(editor.perform(Action::DoubleDot), Effect::Redraw);
    assert_eq!(dots(&editor), 0);
    assert_eq!(ticked(&editor), Some(false));

    // The key takes both off.
    editor.perform(Action::DoubleDot);
    assert_eq!(editor.perform(Action::Dot), Effect::Redraw);
    assert_eq!(dots(&editor), 0);

    editor.perform(Action::Undo);
    assert_eq!(dots(&editor), 2);
    for _ in 0..3 {
        editor.perform(Action::Undo);
    }
    assert_eq!(editor.doc().session().score(), &before);
}

#[test]
fn delete_then_undo_restores_everything() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 3.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    select(&mut editor, notes[1], true);
    let score = editor.doc().session().score().clone();

    assert_eq!(editor.perform(Action::Delete), Effect::Redraw);
    assert!(editor.picks().is_empty());
    assert!(
        editor.doc().session().read(notes[0]).is_none()
            && editor.doc().session().read(notes[1]).is_none()
    );
    assert_ne!(editor.doc().session().score(), &score);

    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &score);
    assert!(editor.doc().session().read(notes[0]).is_some());
}

#[test]
fn delete_takes_a_mark_off_then_its_note() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    let note = notes[0];
    let bare = editor.doc().session().score().clone();
    finger(&mut editor, note);
    let fingered = editor.doc().session().score().clone();
    editor.click(centre(fingering_of(&editor, note).rect), false, false);
    let [pick] = editor.picks() else {
        panic!("the fingering is selected, got {:?}", editor.picks());
    };
    assert_eq!(
        pick.source.attachment().map(|(kind, _)| kind),
        Some(Attached::Fingering)
    );

    assert_eq!(editor.perform(Action::Delete), Effect::Redraw);
    assert_eq!(editor.doc().session().score(), &bare);
    let [owner] = editor.picks() else {
        panic!("the note is selected, got {:?}", editor.picks());
    };
    assert_eq!(
        (owner.source, owner.role),
        (Source::new(note), MarkRole::Notehead)
    );

    assert_eq!(editor.perform(Action::Delete), Effect::Redraw);
    assert!(editor.doc().session().read(note).is_none());
    assert!(editor.picks().is_empty());

    editor.perform(Action::Undo);
    assert!(editor.doc().session().read(note).is_some());
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &fingered);
}

#[test]
fn a_fingering_does_not_start_a_drag() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    let note = notes[0];
    finger(&mut editor, note);

    assert!(!editor.grab(centre(fingering_of(&editor, note).rect)));
    assert!(editor.grab(centre(notehead(&editor, note).rect)));
}

#[test]
fn dotted_rest_right_after_entry() {
    for overwrite in [false, true] {
        let Some(Setup { mut editor, .. }) = setup(&[]) else {
            return;
        };
        editor.perform(Action::Enter);
        if overwrite {
            editor.perform(Action::EntryMode);
        }
        editor.perform(Action::EnterRest);
        let rest = editor.picks()[0].source.id;
        let bar = |editor: &Editor| {
            editor.doc().session().score().parts[0].staves[0].measures[0].voices[0]
                .events
                .clone()
        };
        let written = bar(&editor);
        let quarter = NoteValue::Quarter;

        assert_eq!(editor.perform(Action::Dot), Effect::Redraw);
        let durations: Vec<Duration> = bar(&editor).iter().map(Sounding::duration).collect();
        assert_eq!(
            durations,
            [
                Duration::dotted(quarter, 1),
                Duration::new(NoteValue::Eighth),
                Duration::new(NoteValue::Half),
            ]
        );
        let [pick] = editor.picks() else {
            panic!("the rest stays selected, got {:?}", editor.picks());
        };
        assert_eq!((pick.source.id, pick.role), (rest, MarkRole::Rest));

        // The caret is after the dotted rest.
        editor.key(KeyEvent::Down(60), true);
        editor.key(KeyEvent::Up(60), true);
        let time = TimeSignature::new(4, 4);
        let onset: Beats = bar(&editor)
            .iter()
            .take_while(|event| matches!(event, Sounding::Rest(_)))
            .map(|event| event.whole_notes(&time))
            .sum();
        assert_eq!(onset, Beats::new(3, 8));
        editor.perform(Action::Undo);

        editor.perform(Action::Undo);
        assert_eq!(bar(&editor), written);

        // Outside entry a selected rest is offered the dots. The note struck
        // above took the selection, so the rest is entered once more.
        editor.perform(Action::Undo);
        editor.perform(Action::EnterRest);
        editor.perform(Action::Select);
        let offered = |editor: &Editor| -> Vec<(Action, Option<bool>)> {
            context(editor)
                .into_iter()
                .filter_map(|entry| match entry {
                    Entry::Item(item) => Some((item.action, item.checked)),
                    _ => None,
                })
                .collect()
        };
        let entries = offered(&editor);
        assert!(entries.iter().any(|&(action, _)| action == Action::Dot));
        assert!(entries.contains(&(Action::DoubleDot, Some(false))));
        assert!(!entries.iter().any(|&(action, _)| action == Action::Stem));
        assert!(
            editor
                .hints(false)
                .iter()
                .any(|hint| hint.keys == Action::Dot.keys(false))
        );
        assert_eq!(editor.perform(Action::DoubleDot), Effect::Redraw);
        assert!(offered(&editor).contains(&(Action::DoubleDot, Some(true))));
    }
}

#[test]
fn rest_toggle_selects_what_replaced_it() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    let score = editor.doc().session().score().clone();

    assert_eq!(editor.perform(Action::Rest), Effect::Redraw);
    let [rest] = editor.picks() else {
        panic!("the rest is selected, got {:?}", editor.picks());
    };
    assert_eq!(rest.role, MarkRole::Rest);
    assert_eq!(rest.reading, None);
    let held = editor.doc().session().held(&[rest.source.id]);
    assert_eq!(held.rests, vec![rest.source.id]);

    // The second press turns it back into a note, which is the one selected.
    editor.perform(Action::Rest);
    let [note] = editor.picks() else {
        panic!("the note is selected, got {:?}", editor.picks());
    };
    assert_eq!(note.role, MarkRole::Notehead);
    assert!(matches!(note.reading, Some(Reading::Note { .. })));

    editor.perform(Action::Undo);
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &score);
}

#[test]
fn stem_flips_away_from_the_drawn_direction() {
    // One note low on the staff, whose stem is drawn up, and one high, whose
    // stem is drawn down.
    let Some(Setup { mut editor, notes }) = setup(&[3.5, 0.5]) else {
        return;
    };
    let stem = |editor: &Editor, note: Id| match editor.doc().session().read(chord_of(editor, note))
    {
        Some(Reading::Chord { stem, .. }) => stem,
        other => panic!("not a chord: {other:?}"),
    };

    select(&mut editor, notes[0], false);
    assert_eq!(stem(&editor, notes[0]), StemDirection::Automatic);
    editor.perform(Action::Stem);
    assert_eq!(stem(&editor, notes[0]), StemDirection::Down);
    editor.perform(Action::Stem);
    assert_eq!(stem(&editor, notes[0]), StemDirection::Up);
    editor.perform(Action::StemAuto);
    assert_eq!(stem(&editor, notes[0]), StemDirection::Automatic);

    select(&mut editor, notes[1], false);
    editor.perform(Action::Stem);
    assert_eq!(stem(&editor, notes[1]), StemDirection::Up);

    // Each of the four is one gesture, so four undos leave the stems as entered.
    for _ in 0..4 {
        editor.perform(Action::Undo);
    }
    assert_eq!(stem(&editor, notes[0]), StemDirection::Automatic);
    assert_eq!(stem(&editor, notes[1]), StemDirection::Automatic);
}

#[test]
fn slash_parts_two_notes_and_shift_slash_gives_them_back() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    editor.perform(Action::Value(NoteValue::Eighth));
    let second = enter(&mut editor, 0, 0.45, 2.0);
    select(&mut editor, second, false);
    editor.perform(Action::Value(NoteValue::Eighth));

    let beamed = |editor: &Editor| {
        let score = editor.doc().session().score();
        let voice = &score.parts[0].staves[0].measures[0].voices[0];
        assert!(matches!(
            voice.events[..2],
            [Sounding::Chord(_), Sounding::Chord(_)]
        ));
        !otofu_engrave::beam::groups(voice, &TimeSignature::new(4, 4)).is_empty()
    };
    let press = |shift: bool| {
        let event = Event::Key {
            key: Key::Slash,
            physical_key: Some(Key::Slash),
            pressed: true,
            repeat: false,
            modifiers: Modifiers {
                shift,
                ..Modifiers::NONE
            },
        };
        pressed(&[event], false, false)
    };
    assert_eq!(press(false), [Action::Beam]);
    assert_eq!(press(true), [Action::BeamAuto]);

    let offered = |editor: &Editor| {
        let beams = beams_menu(editor).unwrap_or_default();
        [Action::Beam, Action::BeamAuto].map(|action| beams.iter().any(|item| item.0 == action))
    };
    // In the submenu the items still show their keys.
    let keys = context(&editor).into_iter().find_map(|entry| match entry {
        Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxBeams)) => Some(
            menu.entries
                .into_iter()
                .map(|entry| match entry {
                    Entry::Item(item) => item.accelerator.map(std::ptr::from_ref),
                    _ => None,
                })
                .collect::<Vec<_>>(),
        ),
        _ => None,
    });
    assert_eq!(
        keys,
        Some(
            [Action::Beam, Action::FlatBeam]
                .map(|action| action.binding().map(std::ptr::from_ref))
                .to_vec()
        )
    );
    assert!(Action::Beam.binding().is_some());
    assert!(beamed(&editor));
    assert_eq!(offered(&editor), [true, false]);
    assert_eq!(editor.perform(Action::Beam), Effect::Redraw);
    assert!(!beamed(&editor));
    assert_eq!(offered(&editor), [true, true]);
    assert_eq!(editor.perform(Action::BeamAuto), Effect::Redraw);
    assert!(beamed(&editor));
}

fn beams_menu(editor: &Editor) -> Option<Vec<(Action, bool)>> {
    submenu(editor, Msg::CtxBeams)
}

/// Enters `count` notes of `value` from the start of the first bar.
fn run_of(editor: &mut Editor, value: NoteValue, count: usize) -> Vec<Id> {
    let step = Duration::new(value).whole_notes(&TimeSignature::new(4, 4));
    (0..count)
        .map(|at| {
            let caret = Caret {
                part: 0,
                staff: 0,
                measure: 0,
                onset: step * Beats::from_integer(at as i64),
            };
            let note = Chord::single(Pitch::new(Step::B, 0, 4), Duration::new(value));
            let session = editor.doc_mut().session_mut();
            let entry = session
                .entry_at(caret, None, Sounding::Chord(note), EntryMode::Overwrite)
                .expect("the bar takes the note");
            let changed = session.apply(entry.commands).expect("applies");
            editor.settle(&changed);
            entry.entered[0]
        })
        .collect()
}

#[test]
fn beams_menu_holds_what_applies() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    // A quarter takes no beam, so there is no submenu.
    select(&mut editor, notes[0], false);
    assert_eq!(beams_menu(&editor), None);

    let notes = run_of(&mut editor, NoteValue::Sixteenth, 4);
    // Nothing stands before the first of a group, and no beam is written yet:
    // only its slope is there to choose.
    select(&mut editor, notes[0], false);
    assert_eq!(beams_menu(&editor), Some(vec![(Action::FlatBeam, false)]));

    select(&mut editor, notes[2], false);
    assert_eq!(
        beams_menu(&editor),
        Some(vec![
            (Action::Beam, false),
            (Action::SecondaryBeam, false),
            (Action::FlatBeam, false),
        ])
    );
    assert_eq!(editor.perform(Action::SecondaryBeam), Effect::Redraw);
    assert_eq!(
        beams_menu(&editor),
        Some(vec![
            (Action::Beam, false),
            (Action::SecondaryBeam, true),
            (Action::FlatBeam, false),
            (Action::BeamAuto, false),
        ])
    );
    // Written beams can be given back from a note no other item applies to.
    select(&mut editor, notes[0], false);
    assert_eq!(
        beams_menu(&editor),
        Some(vec![(Action::FlatBeam, false), (Action::BeamAuto, false)])
    );

    // Eighths have no secondary beam.
    let notes = run_of(&mut editor, NoteValue::Eighth, 2);
    select(&mut editor, notes[1], false);
    let items = beams_menu(&editor).expect("eighths can be parted");
    assert!(items.iter().all(|item| item.0 != Action::SecondaryBeam));
}

#[test]
fn beams_menu_breaks_the_secondary_beams() {
    let Some(Setup { mut editor, .. }) = setup(&[2.0]) else {
        return;
    };
    let notes = run_of(&mut editor, NoteValue::Sixteenth, 4);
    let written = |editor: &Editor| -> Vec<Vec<BeamAction>> {
        editor.doc().session().score().parts[0].staves[0].measures[0].voices[0].events[..4]
            .iter()
            .map(|event| match event {
                Sounding::Chord(chord) => chord.beams.clone(),
                Sounding::Rest(_) => panic!("four notes were entered"),
            })
            .collect()
    };
    use BeamAction::{Begin, Continue, End};
    let before = saved(&editor);

    select(&mut editor, notes[2], false);
    assert_eq!(editor.perform(Action::SecondaryBeam), Effect::Redraw);
    assert_eq!(
        written(&editor),
        [
            vec![Begin, Begin],
            vec![Continue, End],
            vec![Continue, Begin],
            vec![End, End],
        ]
    );
    let broken = saved(&editor);

    // One gesture, so one undo gives the document back.
    editor.perform(Action::Undo);
    assert_eq!(saved(&editor), before);
    editor.perform(Action::Redo);
    assert_eq!(saved(&editor), broken);

    select(&mut editor, notes[2], false);
    assert_eq!(editor.perform(Action::SecondaryBeam), Effect::Redraw);
    assert_eq!(written(&editor)[1], [Continue, Continue]);
    assert_eq!(written(&editor)[2], [Continue, Continue]);
}

#[test]
fn beams_menu_flattens_a_group() {
    let Some(Setup { mut editor, .. }) = setup(&[2.0]) else {
        return;
    };
    let notes = run_of(&mut editor, NoteValue::Eighth, 2);
    let flat = |editor: &Editor| -> Vec<bool> {
        editor.doc().session().score().parts[0].staves[0].measures[0].voices[0].events[..2]
            .iter()
            .map(|event| matches!(event, Sounding::Chord(chord) if chord.flat_beam))
            .collect()
    };
    // Two notes apart, so that the beam has a slope to lose.
    select(&mut editor, notes[1], false);
    assert_eq!(editor.perform(Action::PitchUp), Effect::Redraw);
    let before = saved(&editor);

    select(&mut editor, notes[1], false);
    assert_eq!(
        beams_menu(&editor),
        Some(vec![(Action::Beam, false), (Action::FlatBeam, false)])
    );
    assert_eq!(editor.perform(Action::FlatBeam), Effect::Redraw);
    assert_eq!(flat(&editor), [true, true]);
    assert_eq!(
        beams_menu(&editor),
        Some(vec![(Action::Beam, false), (Action::FlatBeam, true)])
    );
    let level = saved(&editor);

    // One gesture, so one undo gives the document back.
    editor.perform(Action::Undo);
    assert_eq!(saved(&editor), before);
    editor.perform(Action::Redo);
    assert_eq!(saved(&editor), level);

    select(&mut editor, notes[1], false);
    assert_eq!(editor.perform(Action::FlatBeam), Effect::Redraw);
    assert_eq!(flat(&editor), [false, false]);

    // The key of the shared table does the same.
    let key = Event::Key {
        key: Key::Backslash,
        physical_key: Some(Key::Backslash),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    assert_eq!(pressed(&[key], false, false), [Action::FlatBeam]);
    assert_eq!(Action::FlatBeam.keys(false), ["\\"]);
}

#[test]
fn a_key_with_nothing_to_act_on_does_nothing() {
    let Some(Setup { mut editor, .. }) = setup(&[2.0]) else {
        return;
    };
    let score = editor.doc().session().score().clone();
    for action in [
        Action::PitchUp,
        Action::Sharp,
        Action::Dot,
        Action::Stem,
        Action::Beam,
        Action::BeamAuto,
        Action::Delete,
        Action::Rest,
        Action::Value(NoteValue::Half),
    ] {
        assert_eq!(editor.perform(action), Effect::None);
    }
    assert_eq!(editor.doc().session().score(), &score);
}

#[test]
fn breath_and_cue_toggle_through_the_editor() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    let score = editor.doc().session().score().clone();
    assert!(!editor.marked().breath && !editor.marked().cue);

    assert_eq!(editor.perform(Action::Breath), Effect::Redraw);
    assert!(editor.marked().breath);
    assert_eq!(editor.perform(Action::Cue), Effect::Redraw);
    assert!(editor.marked().cue);
    assert_eq!(editor.picks().len(), 1, "the selection stands");

    // A second press takes each off again.
    editor.perform(Action::Breath);
    assert!(!editor.marked().breath);
    editor.perform(Action::Cue);
    assert!(!editor.marked().cue);

    // Each press is one undo step.
    editor.perform(Action::Undo);
    assert!(editor.marked().cue);
    editor.perform(Action::Undo);
    assert!(editor.marked().breath);
    editor.perform(Action::Undo);
    assert!(!editor.marked().cue && editor.marked().breath);
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &score);
}

#[test]
fn a_finger_choice_sets_every_held_note() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 3.0]) else {
        return;
    };
    let fingering = |editor: &Editor, note: Id| {
        editor
            .doc()
            .session()
            .score()
            .note(note)
            .unwrap()
            .fingering
            .as_ref()
            .map(|fingering| fingering.text.clone())
    };
    // One note starts with another finger than the choice.
    finger(&mut editor, notes[0]);
    select(&mut editor, notes[0], false);
    select(&mut editor, notes[1], true);
    let score = editor.doc().session().score().clone();
    assert_eq!(editor.marked().fingering.as_deref(), Some("3"));

    assert_eq!(editor.perform(Action::Fingering(Some(2))), Effect::Redraw);
    for &note in &notes {
        assert_eq!(fingering(&editor, note).as_deref(), Some("2"));
    }
    assert_eq!(editor.marked().fingering.as_deref(), Some("2"));

    assert_eq!(editor.perform(Action::Fingering(None)), Effect::Redraw);
    for &note in &notes {
        assert_eq!(fingering(&editor, note), None);
    }
    assert_eq!(editor.marked().fingering, None);

    // Each choice is one undo step.
    editor.perform(Action::Undo);
    assert_eq!(fingering(&editor, notes[1]).as_deref(), Some("2"));
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &score);
}

/// Two quarter notes side by side in the first bar, entered by clicking as a
/// user would, `first` and `second` staff spaces below the top line. The editor
/// is left entering, with the second note selected.
fn side_by_side(first: f32, second: f32) -> Option<(Editor, Id, Id)> {
    let Setup { mut editor, .. } = setup(&[])?;
    editor.perform(Action::Enter);
    let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
    let (bar, top) = (&staff.measures[0], staff.top);
    let at = Point::new(bar.left + (bar.right - bar.left) * 0.1, top + first);
    editor.click(at, false, false);
    let first = editor.picks()[0].source.id;

    // The second goes where the rest after the first is drawn.
    let after = notehead(&editor, first).rect.right;
    let page = editor.page().unwrap();
    let rest = editor
        .doc()
        .session()
        .within(
            0,
            Rect::new(
                after,
                0.0,
                page.size.width_mm / page.staff_space_mm,
                page.size.height_mm / page.staff_space_mm,
            ),
        )
        .into_iter()
        .filter(|target| target.role == MarkRole::Rest)
        .min_by(|a, b| {
            (a.rect.top, a.rect.left)
                .partial_cmp(&(b.rect.top, b.rect.left))
                .unwrap()
        })
        .expect("a rest follows the note");
    editor.click(Point::new(centre(rest.rect).x, top + second), false, false);
    let second = editor.picks()[0].source.id;
    assert_ne!(first, second);
    Some((editor, first, second))
}

#[test]
fn shift_click_adds_to_the_chord_while_entering() {
    let Some((mut editor, first, second)) = side_by_side(2.0, 2.0) else {
        return;
    };
    editor.take_heard();
    let before = editor.doc().session().score().clone();
    let drawn = notehead(&editor, first).rect;

    // One space up, a third above the note there.
    let above = Point::new(centre(drawn).x, centre(drawn).y - 1.0);
    editor.click(above, true, false);
    let added = editor.picks()[0].source.id;
    assert_eq!(editor.picks().len(), 1);
    assert!(added != first && added != second);
    let session = editor.doc().session();
    assert_eq!(
        session.held(&[added]).chords,
        session.held(&[first]).chords,
        "both notes are one chord"
    );
    let mut heard = editor.take_heard();
    heard.sort();
    let mut chord = vec![first, added];
    chord.sort();
    assert_eq!(heard, chord);

    // The line is taken now, and a rest has no chord to add to.
    let chorded = editor.doc().session().score().clone();
    let nothing_there = {
        let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
        let bar = &staff.measures[1];
        Point::new((bar.left + bar.right) / 2.0, staff.top + 2.0)
    };
    for refused in [above, nothing_there] {
        editor.click(refused, true, false);
        assert_eq!(editor.status(), tr(Msg::StatusRefused));
        assert_eq!(editor.doc().session().score(), &chorded);
        assert!(editor.take_heard().is_empty());
    }

    assert_eq!(editor.perform(Action::Undo), Effect::Redraw);
    assert_eq!(editor.doc().session().score(), &before);
}

/// The curves of `kind`, by what each joins.
fn curves(editor: &Editor, kind: SpannerKind) -> Vec<(Id, Id)> {
    editor
        .doc()
        .session()
        .score()
        .parts
        .iter()
        .flat_map(|part| &part.spanners)
        .filter(|spanner| spanner.kind == kind)
        .map(|spanner| (spanner.from, spanner.to))
        .collect()
}

#[test]
fn tie_and_slur_toggle_through_the_editor() {
    let Some((mut editor, first, second)) = side_by_side(2.0, 2.0) else {
        return;
    };
    // Bare keys: with the primary key, S stays Save.
    let primary = Modifiers {
        ctrl: true,
        command: true,
        ..Modifiers::NONE
    };
    for (key, modifiers, action) in [
        (Key::T, Modifiers::NONE, Action::Tie),
        (Key::S, Modifiers::NONE, Action::Slur),
        (Key::S, primary, Action::Save),
    ] {
        let event = Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        };
        assert_eq!(pressed(&[event], false, false), [action]);
    }

    // While entering, the note just entered has nothing after it, so the tie
    // reaches back.
    let bare = editor.doc().session().score().clone();
    assert_eq!(editor.perform(Action::Tie), Effect::Redraw);
    assert_eq!(curves(&editor, SpannerKind::Tie), [(first, second)]);
    assert_eq!(editor.picks()[0].source.id, second, "the selection stands");
    let tied = editor.doc().session().score().clone();

    editor.perform(Action::Select);
    select(&mut editor, first, false);
    select(&mut editor, second, true);
    assert_eq!(editor.perform(Action::Tie), Effect::Redraw);
    assert!(curves(&editor, SpannerKind::Tie).is_empty());

    assert_eq!(editor.perform(Action::Slur), Effect::Redraw);
    let chords = (chord_of(&editor, first), chord_of(&editor, second));
    assert_eq!(curves(&editor, SpannerKind::Slur), [chords]);
    assert_eq!(editor.picks().len(), 2, "the selection stands");
    assert_eq!(editor.perform(Action::Slur), Effect::Redraw);
    assert!(curves(&editor, SpannerKind::Slur).is_empty());

    // Each press is one undo step.
    editor.perform(Action::Undo);
    assert_eq!(curves(&editor, SpannerKind::Slur), [chords]);
    editor.perform(Action::Undo);
    assert!(curves(&editor, SpannerKind::Slur).is_empty());
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &tied);
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &bare);
}

#[test]
fn delete_takes_a_selected_slur_off() {
    // A tie goes the same way.
    for (action, kind, role, down) in [
        (Action::Slur, SpannerKind::Slur, MarkRole::Slur, 1.0),
        (Action::Tie, SpannerKind::Tie, MarkRole::Tie, 2.0),
    ] {
        let Some((mut editor, _, _)) = side_by_side(2.0, down) else {
            return;
        };
        let bare = editor.doc().session().score().clone();
        editor.perform(action);
        editor.perform(Action::Select);
        assert_eq!(curves(&editor, kind).len(), 1);
        let curved = editor.doc().session().score().clone();

        let page = editor.page().unwrap();
        let whole = Rect::new(
            0.0,
            0.0,
            page.size.width_mm / page.staff_space_mm,
            page.size.height_mm / page.staff_space_mm,
        );
        let drawn = editor
            .doc()
            .session()
            .within(0, whole)
            .into_iter()
            .find(|target| target.role == role)
            .expect("the curve is drawn");
        editor.click(centre(drawn.rect), false, false);
        let [pick] = editor.picks() else {
            panic!("the curve is selected, got {:?}", editor.picks());
        };
        assert_eq!(pick.role, role);
        assert_eq!(editor.held().curves, [drawn.source.id]);

        // Delete and the two sides apply to it, beside File Info.
        let offered: Vec<Action> = context(&editor)
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::Item(item) => Some(item.action),
                _ => None,
            })
            .collect();
        let expected = [
            Action::Delete,
            Action::Stem,
            Action::StemAuto,
            Action::FileInfo,
        ];
        assert_eq!(offered, expected);
        let hints: Vec<_> = editor.hints(false).into_iter().map(|h| h.keys).collect();
        assert_eq!(hints, [Action::Delete.keys(false)]);

        assert_eq!(editor.perform(Action::Delete), Effect::Redraw);
        assert_eq!(editor.doc().session().score(), &bare);
        assert!(editor.picks().is_empty());
        editor.perform(Action::Undo);
        assert_eq!(editor.doc().session().score(), &curved);
    }
}

/// The side each slur of the score is given.
fn slur_sides(editor: &Editor) -> Vec<Option<Placement>> {
    editor
        .doc()
        .session()
        .score()
        .parts
        .iter()
        .flat_map(|part| &part.spanners)
        .filter(|spanner| spanner.kind == SpannerKind::Slur)
        .map(|spanner| spanner.placement)
        .collect()
}

#[test]
fn curve_flip_by_the_stem_key_and_not_with_a_note_held() {
    let Some((mut editor, first, _)) = side_by_side(1.0, 1.0) else {
        return;
    };
    editor.perform(Action::Slur);
    editor.perform(Action::Select);
    let slurred = editor.doc().session().score().clone();
    let slur = editor
        .doc()
        .session()
        .score()
        .parts
        .iter()
        .flat_map(|part| &part.spanners)
        .find(|spanner| spanner.kind == SpannerKind::Slur)
        .expect("the slur is there")
        .id;
    let click_slur = |editor: &mut Editor, additive| {
        let page = editor.page().unwrap();
        let whole = Rect::new(
            0.0,
            0.0,
            page.size.width_mm / page.staff_space_mm,
            page.size.height_mm / page.staff_space_mm,
        );
        let drawn = editor
            .doc()
            .session()
            .within(0, whole)
            .into_iter()
            .find(|target| target.source.id == slur)
            .expect("the slur is drawn");
        editor.click(centre(drawn.rect), additive, false);
    };
    let key = |editor: &mut Editor, shift: bool| {
        let event = Event::Key {
            key: Key::L,
            physical_key: Some(Key::L),
            pressed: true,
            repeat: false,
            modifiers: Modifiers {
                shift,
                ..Modifiers::NONE
            },
        };
        let [action] = pressed(&[event], false, false)[..] else {
            panic!("L is one action");
        };
        editor.perform(action)
    };
    let labels = |editor: &Editor| -> Vec<Msg> {
        context(editor)
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::Item(item) if matches!(item.action, Action::Stem | Action::StemAuto) => {
                    Some(item.text)
                }
                _ => None,
            })
            .collect()
    };

    click_slur(&mut editor, false);
    assert_eq!(editor.held().curves, [slur]);
    assert_eq!(labels(&editor), [Msg::CtxCurveFlip, Msg::CtxCurveAuto]);
    // Both notes stem down, so the slur is drawn above.
    assert_eq!(key(&mut editor, false), Effect::Redraw);
    assert_eq!(slur_sides(&editor), [Some(Placement::Below)]);
    assert_eq!(editor.held().curves, [slur], "the slur stays selected");
    assert_eq!(key(&mut editor, false), Effect::Redraw);
    assert_eq!(slur_sides(&editor), [Some(Placement::Above)]);
    // Back to the engraver, which draws this one above as well: the page is
    // the same, so there is nothing to draw again.
    assert_eq!(key(&mut editor, true), Effect::None);
    assert_eq!(slur_sides(&editor), [None]);
    for _ in 0..3 {
        editor.perform(Action::Undo);
    }
    assert_eq!(editor.doc().session().score(), &slurred);

    // With a note held beside it, the keys turn stems.
    select(&mut editor, first, false);
    click_slur(&mut editor, true);
    assert_eq!(editor.held().curves, [slur]);
    assert_eq!(labels(&editor), [Msg::CtxStemFlip, Msg::CtxStemAuto]);
    assert_eq!(key(&mut editor, false), Effect::Redraw);
    assert_eq!(slur_sides(&editor), [None]);
    let session = editor.doc().session();
    assert!(matches!(
        session.read(chord_of(&editor, first)),
        Some(Reading::Chord {
            stem: StemDirection::Up,
            ..
        })
    ));
}

#[test]
fn hairpin_keys_are_apart_from_the_dot() {
    let primary = Modifiers {
        ctrl: true,
        command: true,
        ..Modifiers::NONE
    };
    // The logical key is what the layout prints there. egui has no `<` or `>`
    // and then repeats the physical key; another layout prints something else.
    for (key, physical_key, modifiers, wanted) in [
        (
            Key::Comma,
            Some(Key::Comma),
            Modifiers::SHIFT,
            Some(Action::Crescendo),
        ),
        (
            Key::Period,
            Some(Key::Period),
            Modifiers::SHIFT,
            Some(Action::Diminuendo),
        ),
        (
            Key::Period,
            Some(Key::Comma),
            Modifiers::SHIFT,
            Some(Action::Crescendo),
        ),
        (
            Key::Colon,
            Some(Key::Period),
            Modifiers::SHIFT,
            Some(Action::Diminuendo),
        ),
        (Key::Comma, None, Modifiers::SHIFT, Some(Action::Crescendo)),
        (
            Key::Period,
            Some(Key::Period),
            Modifiers::NONE,
            Some(Action::Dot),
        ),
        (Key::Comma, Some(Key::Comma), Modifiers::NONE, None),
        (
            Key::Comma,
            Some(Key::Comma),
            primary,
            Some(Action::Preferences),
        ),
    ] {
        let event = Event::Key {
            key,
            physical_key,
            pressed: true,
            repeat: false,
            modifiers,
        };
        assert_eq!(
            pressed(&[event], false, false),
            Vec::from_iter(wanted),
            "{key:?} on {physical_key:?}"
        );
    }
    assert_eq!(Action::Crescendo.keys(false), ["Shift", ","]);
    assert_eq!(Action::Diminuendo.keys(false), ["Shift", "."]);
}

/// Every direction of the score, by the event it is on.
fn directions(editor: &Editor) -> Vec<(Id, DirectionKind)> {
    editor
        .doc()
        .session()
        .score()
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .flat_map(|event: &Sounding| {
            event
                .directions()
                .iter()
                .map(|direction| (event.id(), direction.kind.clone()))
        })
        .collect()
}

/// Clicks what the page draws for the `index`th direction of `event`.
fn click_direction(editor: &mut Editor, event: Id, index: usize, additive: bool) {
    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    let drawn = editor
        .doc()
        .session()
        .within(0, whole)
        .into_iter()
        .find(|target| {
            target.source.id == event
                && target.source.attachment() == Some((Attached::Direction, index))
        })
        .expect("the direction is drawn");
    editor.click(centre(drawn.rect), additive, false);
}

#[test]
fn a_dynamic_choice_marks_the_first_held_chord() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 2.0]) else {
        return;
    };
    let (first, second) = (notes[0], notes[1]);
    // The first in the score, not the first picked.
    select(&mut editor, second, false);
    select(&mut editor, first, true);
    let chord = chord_of(&editor, first);
    let bare = editor.doc().session().score().clone();
    let dynamic = |text: &str| (chord, DirectionKind::Dynamic(text.to_owned()));

    assert_eq!(editor.perform(Action::Dynamic(Some("f"))), Effect::Redraw);
    assert_eq!(directions(&editor), [dynamic("f")]);
    assert_eq!(editor.picks().len(), 2, "the notes stay selected");
    let marked = editor.doc().session().score().clone();
    // Not a toggle: the None item is what removes.
    assert_eq!(editor.perform(Action::Dynamic(Some("f"))), Effect::None);
    assert_eq!(editor.doc().session().score(), &marked);
    assert_eq!(editor.perform(Action::Dynamic(None)), Effect::Redraw);
    assert!(directions(&editor).is_empty());
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &marked);
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &bare);
    editor.perform(Action::Redo);

    // A clicked mark is changed where it is and stays selected, then goes.
    click_direction(&mut editor, chord, 0, false);
    editor.perform(Action::Dynamic(Some("pp")));
    assert_eq!(directions(&editor), [dynamic("pp")]);
    assert_eq!(editor.picks().len(), 1);
    editor.perform(Action::Dynamic(None));
    assert!(directions(&editor).is_empty());
    assert!(editor.picks().is_empty());
}

#[test]
fn a_clicked_hairpin_turns_round_with_the_other_key() {
    let Some((mut editor, first, second)) = side_by_side(2.0, 2.0) else {
        return;
    };
    let (from, to) = (chord_of(&editor, first), chord_of(&editor, second));
    let start = |shape| DirectionKind::HairpinStart { number: 1, shape };
    let stop = DirectionKind::HairpinStop { number: 1 };

    // While entering, the note just entered takes one over its own length.
    assert_eq!(editor.perform(Action::Crescendo), Effect::Redraw);
    assert_eq!(
        directions(&editor),
        [(to, start(Hairpin::Crescendo)), (to, stop.clone())]
    );
    editor.perform(Action::Crescendo);
    assert!(directions(&editor).is_empty());

    editor.perform(Action::Select);
    select(&mut editor, first, false);
    select(&mut editor, second, true);
    editor.perform(Action::Crescendo);
    let drawn = [(from, start(Hairpin::Crescendo)), (to, stop.clone())];
    assert_eq!(directions(&editor), drawn);
    assert_eq!(editor.picks().len(), 2, "the notes stay selected");

    click_direction(&mut editor, from, 0, false);
    assert_eq!(editor.picks()[0].role, MarkRole::Hairpin);
    assert_eq!(editor.perform(Action::Diminuendo), Effect::Redraw);
    let turned = [(from, start(Hairpin::Diminuendo)), (to, stop)];
    assert_eq!(directions(&editor), turned);
    assert_eq!(editor.picks().len(), 1, "the hairpin stays selected");
    editor.perform(Action::Diminuendo);
    assert!(directions(&editor).is_empty());
    assert!(editor.picks().is_empty());
    editor.perform(Action::Undo);
    assert_eq!(directions(&editor), turned);
}

#[test]
fn a_hairpin_taken_off_leaves_no_mark_selected_that_it_moved() {
    let Some((mut editor, first, second)) = side_by_side(2.0, 2.0) else {
        return;
    };
    editor.perform(Action::Select);
    select(&mut editor, first, false);
    select(&mut editor, second, true);
    let chord = chord_of(&editor, first);
    editor.perform(Action::Crescendo);
    editor.perform(Action::Dynamic(Some("p")));

    // The dynamic is after the hairpin's start on the chord, so it moves up.
    click_direction(&mut editor, chord, 1, false);
    click_direction(&mut editor, chord, 0, true);
    assert_eq!(editor.picks().len(), 2);
    editor.perform(Action::Crescendo);
    assert_eq!(
        directions(&editor),
        [(chord, DirectionKind::Dynamic("p".to_owned()))]
    );
    assert!(editor.picks().is_empty(), "got {:?}", editor.picks());

    // One that stays in its place keeps its selection.
    click_direction(&mut editor, chord, 0, false);
    select(&mut editor, second, true);
    editor.perform(Action::Diminuendo);
    assert_eq!(editor.picks().len(), 2, "got {:?}", editor.picks());
}

#[test]
fn a_mark_the_menu_takes_off_does_not_stay_selected() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    let note = notes[0];
    select(&mut editor, note, false);
    let chord = chord_of(&editor, note);
    let staccato = Action::Articulation(Articulation::Staccato);
    let accent = Action::Articulation(Articulation::Accent);

    for (mark, attached) in [
        (staccato, Attached::Articulation),
        (Action::Breath, Attached::Articulation),
        (Action::Fermata, Attached::Fermata),
    ] {
        select(&mut editor, note, false);
        let bare = editor.doc().session().score().clone();
        assert_eq!(editor.perform(mark), Effect::Redraw);
        let page = editor.page().unwrap();
        let whole = Rect::new(
            0.0,
            0.0,
            page.size.width_mm / page.staff_space_mm,
            page.size.height_mm / page.staff_space_mm,
        );
        let drawn = editor
            .doc()
            .session()
            .within(0, whole)
            .into_iter()
            .find(|target| {
                target.source.id == chord && target.source.attachment() == Some((attached, 0))
            })
            .expect("the mark is drawn");
        // A box round the mark alone: a click on a dot so near its note can
        // land on the head.
        editor.sweep(drawn.rect, false);
        let [pick] = editor.picks() else {
            panic!("the mark alone, got {:?}", editor.picks());
        };
        assert_eq!(pick.source, drawn.source);

        // A mark that goes further out leaves this one where it was.
        if mark == staccato {
            editor.perform(accent);
            assert_eq!(editor.picks()[0].source, drawn.source);
            editor.perform(accent);
        }
        assert_eq!(editor.perform(mark), Effect::Redraw);
        assert_eq!(editor.doc().session().score(), &bare);
        assert!(editor.picks().is_empty(), "got {:?}", editor.picks());
    }
}

/// The written length of each event of the first bar, and whether it is a note.
fn first_bar(editor: &Editor) -> Vec<(bool, Beats)> {
    let time = TimeSignature::new(4, 4);
    editor.doc().session().score().parts[0].staves[0].measures[0].voices[0]
        .events
        .iter()
        .map(|event| {
            (
                matches!(event, Sounding::Chord(_)),
                event.whole_notes(&time),
            )
        })
        .collect()
}

/// The actions the page menu offers, with what each is named.
fn offered_items(editor: &Editor) -> Vec<(Action, Msg)> {
    context(editor)
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::Item(item) => Some((item.action, item.text)),
            _ => None,
        })
        .collect()
}

fn tuplet_item(editor: &Editor) -> Option<Msg> {
    offered_items(editor)
        .into_iter()
        .find_map(|(action, text)| (action == Action::Tuplet).then_some(text))
}

/// Three eighths at the start of the first bar, selected, entry mode left.
fn three_eighths() -> Option<(Editor, Vec<Id>)> {
    let Setup { mut editor, .. } = setup(&[])?;
    editor.choose_value(NoteValue::Eighth);
    editor.perform(Action::Enter);
    let notes: Vec<Id> = [60, 62, 64]
        .into_iter()
        .map(|key| {
            editor.key(KeyEvent::Down(key), true);
            editor.key(KeyEvent::Up(key), true);
            editor.picks()[0].source.id
        })
        .collect();
    editor.perform(Action::Select);
    for (index, &note) in notes.iter().enumerate() {
        select(&mut editor, note, index > 0);
    }
    Some((editor, notes))
}

#[test]
fn triplet_from_three_selected_notes() {
    let Some((mut editor, _)) = three_eighths() else {
        return;
    };
    let before = serde_json::to_string(editor.doc().session().score()).unwrap();
    let held: Vec<Source> = editor.picks().iter().map(|pick| pick.source).collect();
    assert_eq!(tuplet_item(&editor), Some(Msg::CtxTriplet));

    assert_eq!(editor.perform(Action::Tuplet), Effect::Redraw);
    let third = Beats::new(1, 12);
    assert_eq!(
        first_bar(&editor)[..3],
        [(true, third), (true, third), (true, third)]
    );
    let now: Vec<Source> = editor.picks().iter().map(|pick| pick.source).collect();
    assert_eq!(now, held, "the selection stays");

    editor.perform(Action::Undo);
    let undone = serde_json::to_string(editor.doc().session().score()).unwrap();
    assert_eq!(undone, before);
}

#[test]
fn triplet_taken_off_from_the_menu() {
    let Some((mut editor, _)) = three_eighths() else {
        return;
    };
    editor.perform(Action::Tuplet);
    let made = serde_json::to_string(editor.doc().session().score()).unwrap();
    assert_eq!(tuplet_item(&editor), Some(Msg::CtxTupletOff));

    assert_eq!(editor.perform(Action::Tuplet), Effect::Redraw);
    let eighth = Beats::new(1, 8);
    assert_eq!(
        first_bar(&editor)[..3],
        [(true, eighth), (true, eighth), (true, eighth)]
    );
    assert_eq!(tuplet_item(&editor), Some(Msg::CtxTriplet));

    editor.perform(Action::Undo);
    let undone = serde_json::to_string(editor.doc().session().score()).unwrap();
    assert_eq!(undone, made);
}

/// A rest that goes with its tuplet leaves no pick behind.
#[test]
fn triplet_taken_off_lets_go_of_the_rests_it_removes() {
    let Some((mut editor, notes)) = three_eighths() else {
        return;
    };
    select(&mut editor, notes[0], false);
    editor.perform(Action::Rest);
    let rest = editor.picks()[0].source.id;
    select(&mut editor, notes[1], false);
    editor.perform(Action::Delete);
    // A lone eighth made a triplet ends in a rest of its own.
    select(&mut editor, notes[2], false);
    assert_eq!(editor.perform(Action::Tuplet), Effect::Redraw);
    let last = {
        let score = editor.doc().session().score();
        let events = &score.parts[0].staves[0].measures[0].voices[0].events;
        let at = events
            .iter()
            .position(|event| event.id() == chord_of(&editor, notes[2]))
            .expect("the note is in the bar");
        events[at + 2].id()
    };
    let target = {
        let page = editor.page().unwrap();
        let whole = Rect::new(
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
            .find(|target| target.source.id == last && target.role == MarkRole::Rest)
            .expect("the rest is drawn")
    };
    editor.click(centre(target.rect), false, false);
    assert_eq!(editor.picks().len(), 1);
    assert_ne!(editor.picks()[0].source.id, rest);

    assert_eq!(editor.perform(Action::Tuplet), Effect::Redraw);
    assert!(editor.doc().session().score().locate(last).is_none());
    assert!(editor.picks().is_empty());
}

#[test]
fn triplet_refusal_says_why() {
    let Some((mut editor, notes)) = three_eighths() else {
        return;
    };
    select(&mut editor, notes[2], false);
    editor.perform(Action::Dot);
    let dotted = serde_json::to_string(editor.doc().session().score()).unwrap();
    // Also while entering, where the line otherwise says what a click does.
    for entering in [false, true] {
        if entering {
            editor.perform(Action::Enter);
            strike_dotted(&mut editor);
        }
        let before = serde_json::to_string(editor.doc().session().score()).unwrap();
        assert_eq!(editor.perform(Action::Tuplet), Effect::None);
        assert_eq!(editor.status(), tr(Msg::StatusNotATuplet));
        let now = serde_json::to_string(editor.doc().session().score()).unwrap();
        assert_eq!(now, before);
    }
    editor.perform(Action::Select);
    editor.perform(Action::Undo);
    editor.perform(Action::Undo);
    let undone = serde_json::to_string(editor.doc().session().score()).unwrap();
    assert_eq!(undone, dotted);
}

/// Enters a note and dots it, which no tuplet is made from.
fn strike_dotted(editor: &mut Editor) {
    editor.key(KeyEvent::Down(65), true);
    editor.key(KeyEvent::Up(65), true);
    editor.perform(Action::Dot);
}

#[test]
fn triplet_is_not_offered_for_bars() {
    let Some((mut editor, _)) = three_eighths() else {
        return;
    };
    editor.perform(Action::Tuplet);
    let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
    // The fourth line near the bar's end, clear of what it holds.
    let point = Point::new(staff.measures[0].right - 1.0, staff.top + 3.0);
    editor.click(point, false, false);
    assert!(editor.holds_bars());
    assert_eq!(tuplet_item(&editor), None);
    let before = serde_json::to_string(editor.doc().session().score()).unwrap();
    assert_eq!(editor.perform(Action::Tuplet), Effect::None);
    let now = serde_json::to_string(editor.doc().session().score()).unwrap();
    assert_eq!(now, before);
}

/// The page menu's Text and Signs, as what each item does and whether it is
/// ticked; `None` where it is not offered.
/// The items of one of the page menu's submenus with their ticks; `None` where
/// it is not offered.
fn submenu(editor: &Editor, title: Msg) -> Option<Vec<(Action, bool)>> {
    context(editor).into_iter().find_map(|entry| match entry {
        Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(text) if text == title) => Some(
            menu.entries
                .into_iter()
                .filter_map(|entry| match entry {
                    Entry::Item(item) => Some((item.action, item.checked == Some(true))),
                    _ => None,
                })
                .collect(),
        ),
        _ => None,
    })
}

fn signs_menu(editor: &Editor) -> Option<Vec<(Action, bool)>> {
    submenu(editor, Msg::CtxTextSigns)
}

fn ticked(editor: &Editor) -> Vec<Action> {
    signs_menu(editor)
        .expect("Text and Signs is offered")
        .into_iter()
        .filter_map(|(action, ticked)| ticked.then_some(action))
        .collect()
}

/// The directions of the top staff, bar by bar.
fn bar_directions(editor: &Editor) -> Vec<Vec<DirectionKind>> {
    editor.doc().session().score().parts[0].staves[0]
        .measures
        .iter()
        .map(|measure| {
            measure
                .voices
                .iter()
                .flat_map(|voice| &voice.events)
                .flat_map(Sounding::directions)
                .map(|direction| direction.kind.clone())
                .collect()
        })
        .collect()
}

fn letter(text: &str) -> DirectionKind {
    DirectionKind::Rehearsal {
        text: text.to_owned(),
        enclosure: Enclosure::Rectangle,
    }
}

fn saved(editor: &Editor) -> String {
    serde_json::to_string(editor.doc().session().score()).unwrap()
}

const LETTER: Action = Action::Rehearsal(RehearsalStyle::Letter);
const NUMBER: Action = Action::Rehearsal(RehearsalStyle::Number);
const SEGNO: Action = Action::Repeat(RepeatSign::Segno);
const DS_AL_CODA: Action = Action::Repeat(RepeatSign::DsAlCoda);

#[test]
fn signs_from_the_menu_are_ticked() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);

    let after = context(&editor)
        .into_iter()
        .skip_while(|entry| {
            !matches!(entry, Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxLines)))
        })
        .nth(1);
    assert!(matches!(
        after,
        Some(Entry::Submenu(menu)) if matches!(menu.kind, Kind::Plain(Msg::CtxTextSigns))
    ));
    let offered = signs_menu(&editor).unwrap();
    let actions: Vec<Action> = offered.iter().map(|&(action, _)| action).collect();
    assert_eq!(
        actions,
        [
            Action::Text,
            Action::Tempo,
            Action::Lyrics,
            Action::ChordNames,
            LETTER,
            NUMBER,
            Action::Rehearsal(RehearsalStyle::Measure),
            SEGNO,
            Action::Repeat(RepeatSign::Coda),
            Action::Repeat(RepeatSign::ToCoda),
            Action::Repeat(RepeatSign::Fine),
            Action::Repeat(RepeatSign::DcAlFine),
            Action::Repeat(RepeatSign::DcAlCoda),
            Action::Repeat(RepeatSign::DsAlFine),
            DS_AL_CODA,
        ]
    );
    assert!(ticked(&editor).is_empty());

    let held = editor.picks()[0].source;
    let mut before = Vec::new();
    for action in [LETTER, SEGNO, DS_AL_CODA] {
        before.push(saved(&editor));
        assert_eq!(editor.perform(action), Effect::Redraw, "{action:?}");
    }
    assert_eq!(ticked(&editor), [LETTER, SEGNO, DS_AL_CODA]);
    assert_eq!(editor.picks().len(), 1);
    assert_eq!(editor.picks()[0].source, held, "the note stays selected");

    // Another kind takes the letter's place.
    before.push(saved(&editor));
    editor.perform(NUMBER);
    assert_eq!(ticked(&editor), [NUMBER, SEGNO, DS_AL_CODA]);

    for earlier in before.iter().rev() {
        editor.perform(Action::Undo);
        assert_eq!(&saved(&editor), earlier);
    }
    assert!(ticked(&editor).is_empty());
}

#[test]
fn signs_are_offered_for_bars_and_rests() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    assert_eq!(signs_menu(&editor), None, "nothing is selected");

    let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
    // The fourth line near the end of the second bar, clear of its rest.
    let point = Point::new(staff.measures[1].right - 1.0, staff.top + 3.0);
    editor.click(point, false, false);
    assert!(editor.holds_bars());
    assert!(ticked(&editor).is_empty());
    assert_eq!(editor.perform(SEGNO), Effect::Redraw);
    assert_eq!(bar_directions(&editor)[1], [DirectionKind::Segno]);
    assert_eq!(ticked(&editor), [SEGNO]);
    assert!(editor.holds_bars(), "the bars stay selected");

    let rest =
        editor.doc().session().score().parts[0].staves[0].measures[2].voices[0].events[0].id();
    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    let target = editor
        .doc()
        .session()
        .within(0, whole)
        .into_iter()
        .find(|target| target.source.id == rest && target.role == MarkRole::Rest)
        .expect("the rest is drawn");
    editor.click(centre(target.rect), false, false);
    assert!(!editor.holds_bars());
    assert!(ticked(&editor).is_empty());
    assert_eq!(editor.perform(LETTER), Effect::Redraw);
    assert_eq!(bar_directions(&editor)[2], [letter("A")]);
    assert_eq!(ticked(&editor), [LETTER]);

    // A grace note alone takes no sign.
    let chord = chord_of(&editor, notes[0]);
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetGraces {
            chord,
            graces: vec![Grace::single(Pitch::new(Step::D, 0, 5), NoteValue::Eighth)],
        }])
        .expect("a chord takes graces");
    editor.settle(&changed);
    let grace = editor.doc().session().score().parts[0].staves[0].measures[0].voices[0]
        .events
        .iter()
        .find_map(|event| match event {
            Sounding::Chord(chord) => chord.graces.first(),
            _ => None,
        })
        .expect("the grace is read back")
        .notes[0]
        .id;
    let (_, drawn) = editor.doc().session().drawn_at(grace).expect("drawn");
    editor.sweep(drawn, false);
    assert_eq!(editor.held().graces.len(), 1);
    assert!(editor.held().chords.is_empty(), "got {:?}", editor.picks());
    assert_eq!(signs_menu(&editor), None);
}

#[test]
fn signs_right_after_entry() {
    let Some(Setup { mut editor, .. }) = setup(&[]) else {
        return;
    };
    editor.choose_value(NoteValue::Quarter);
    editor.perform(Action::Enter);
    editor.key(KeyEvent::Down(60), true);
    editor.key(KeyEvent::Up(60), true);
    let entered = editor.picks()[0].source;
    let before = saved(&editor);

    for action in [LETTER, SEGNO, DS_AL_CODA] {
        assert_eq!(editor.perform(action), Effect::Redraw, "{action:?}");
        assert_eq!(editor.picks()[0].source, entered, "still selected");
    }
    assert!(editor.entering());
    assert_eq!(ticked(&editor), [LETTER, SEGNO, DS_AL_CODA]);
    let first = &bar_directions(&editor)[0];
    assert_eq!(first.len(), 3, "got {first:?}");
    assert!(first.contains(&letter("A")) && first.contains(&DirectionKind::Segno));

    for _ in 0..3 {
        editor.perform(Action::Undo);
    }
    assert_eq!(saved(&editor), before);
}

#[test]
fn signs_taken_off_are_let_go() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 2.0, 2.0]) else {
        return;
    };
    for &note in &notes[1..] {
        select(&mut editor, note, false);
        editor.perform(LETTER);
    }
    let first_event = |editor: &Editor, bar: usize| {
        editor.doc().session().score().parts[0].staves[0].measures[bar].voices[0].events[0].id()
    };
    let second = first_event(&editor, 1);
    let third = first_event(&editor, 2);

    // A later letter that is only relettered stays selected.
    select(&mut editor, notes[0], false);
    click_direction(&mut editor, third, 0, true);
    let held: Vec<Source> = editor.picks().iter().map(|pick| pick.source).collect();
    assert_eq!(held.len(), 2);
    let now =
        |editor: &Editor| -> Vec<Source> { editor.picks().iter().map(|p| p.source).collect() };
    let before = saved(&editor);
    assert_eq!(editor.perform(LETTER), Effect::Redraw);
    assert_eq!(
        bar_directions(&editor)[..3],
        [[letter("A")], [letter("B")], [letter("C")]]
    );
    assert_eq!(now(&editor), held);
    editor.perform(Action::Undo);
    assert_eq!(saved(&editor), before);

    // A mark that goes is let go, and the one after it moves back.
    for (mark, action) in [(second, LETTER), (third, LETTER)] {
        click_direction(&mut editor, mark, 0, false);
        assert_eq!(ticked(&editor), [action]);
        assert_eq!(editor.perform(action), Effect::Redraw);
        assert!(editor.picks().is_empty(), "got {:?}", editor.picks());
    }
    assert!(bar_directions(&editor).iter().all(Vec::is_empty));

    for action in [SEGNO, DS_AL_CODA] {
        select(&mut editor, notes[0], false);
        editor.perform(action);
        // The words end the bar, so they are not on the event the sign is on.
        let host = directions(&editor)[0].0;
        click_direction(&mut editor, host, 0, false);
        assert_eq!(ticked(&editor), [action]);
        assert_eq!(editor.perform(action), Effect::Redraw);
        assert!(directions(&editor).is_empty());
        assert!(editor.picks().is_empty(), "got {:?}", editor.picks());
    }
}

/// Adds a note `down` staff spaces below the top line to the chord entered into
/// the first measure.
fn add_to_chord(editor: &mut Editor, down: f32) {
    let session = editor.doc().session();
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];
    let point = Point::new(bar.left + (bar.right - bar.left) * 0.3, staff.top + down);
    let entry = session
        .chording(0, point, None)
        .expect("a chord stands there");
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(entry.commands)
        .expect("the chord takes the note");
    editor.settle(&changed);
}

/// What the page menu ticks in its Articulation and Ornaments and Tremolos.
fn marks_ticked(editor: &Editor) -> Vec<Action> {
    [Msg::CtxArticulation, Msg::CtxOrnaments]
        .into_iter()
        .flat_map(|title| submenu(editor, title).expect("a chord is held"))
        .filter_map(|(action, ticked)| ticked.then_some(action))
        .collect()
}

const CAESURA: Action = Action::ChordMark(ChordMark::Caesura);
const TRILL: Action = Action::ChordMark(ChordMark::Ornament(OrnamentKind::Trill));
const TURN: Action = Action::ChordMark(ChordMark::Ornament(OrnamentKind::Turn));
const ROLL_UP: Action = Action::ChordMark(ChordMark::Arpeggio(Arpeggio::Rolled {
    direction: Some(RollDirection::Up),
}));
const TREMOLO: Action = Action::ChordMark(ChordMark::Tremolo(2));

#[test]
fn chord_marks_from_the_menu_are_ticked() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    add_to_chord(&mut editor, 1.0);
    select(&mut editor, notes[0], false);
    let bare = saved(&editor);
    assert!(marks_ticked(&editor).is_empty());
    let held = editor.picks()[0].source;

    for mark in [CAESURA, TURN, ROLL_UP, TREMOLO] {
        let before = saved(&editor);
        assert_eq!(editor.perform(mark), Effect::Redraw, "{mark:?}");
        assert!(marks_ticked(&editor).contains(&mark), "{mark:?}");
        // Chosen again it is taken off, and each choice is one undo step.
        assert_eq!(editor.perform(mark), Effect::Redraw, "{mark:?}");
        assert_eq!(saved(&editor), before, "{mark:?}");
        editor.perform(Action::Undo);
        assert!(marks_ticked(&editor).contains(&mark), "{mark:?}");
    }
    assert_eq!(marks_ticked(&editor), [CAESURA, TURN, ROLL_UP, TREMOLO]);
    assert_eq!(editor.picks().len(), 1);
    assert_eq!(editor.picks()[0].source, held, "the note stays selected");

    // Another ornament takes the turn's place, and a breath mark the caesura's.
    editor.perform(TRILL);
    editor.perform(Action::Breath);
    assert_eq!(
        marks_ticked(&editor),
        [Action::Breath, TRILL, ROLL_UP, TREMOLO]
    );

    // Two replacements and four marks.
    for _ in 0..6 {
        editor.perform(Action::Undo);
    }
    assert_eq!(saved(&editor), bare);
}

/// The marks of More Articulations, in the order of its rows, a rule between
/// the groups.
const MORE: [&[(Articulation, Msg)]; 5] = [
    &[
        (Articulation::Harmonic, Msg::ArticulationHarmonic),
        (Articulation::SnapPizzicato, Msg::ArticulationSnapPizzicato),
        (Articulation::Fingernails, Msg::ArticulationFingernails),
    ],
    &[
        (Articulation::Stopped, Msg::ArticulationStopped),
        (Articulation::HalfStopped, Msg::ArticulationHalfStopped),
        (Articulation::Open, Msg::ArticulationOpen),
    ],
    &[
        (Articulation::DoubleTongue, Msg::ArticulationDoubleTongue),
        (Articulation::TripleTongue, Msg::ArticulationTripleTongue),
    ],
    &[
        (Articulation::Stress, Msg::ArticulationStress),
        (Articulation::Unstress, Msg::ArticulationUnstress),
    ],
    &[
        (Articulation::Scoop, Msg::ArticulationScoop),
        (
            Articulation::Doit(SlideLength::Short),
            Msg::ArticulationDoit,
        ),
        (
            Articulation::Falloff(SlideLength::Short),
            Msg::ArticulationFalloff,
        ),
    ],
];

/// The marks ticked in More Articulations.
fn more_ticked(editor: &Editor) -> Vec<Articulation> {
    submenu(editor, Msg::CtxMoreArticulations)
        .expect("a chord is held")
        .into_iter()
        .filter_map(|(action, ticked)| match action {
            Action::Articulation(mark) => ticked.then_some(mark),
            other => panic!("{other:?} in More Articulations"),
        })
        .collect()
}

/// The marks of the chord of each note.
fn marks_of(editor: &Editor, notes: &[Id]) -> Vec<Vec<Articulation>> {
    let score = editor.doc().session().score();
    let events = score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events);
    notes
        .iter()
        .map(|&note| {
            let chord = chord_of(editor, note);
            events
                .clone()
                .find_map(|event| match event {
                    Sounding::Chord(found) if found.id == chord => {
                        Some(found.articulations.clone())
                    }
                    _ => None,
                })
                .expect("the chord is in the score")
        })
        .collect()
}

#[test]
fn playing_marks_from_the_menu_are_ticked() {
    use Articulation::{
        DoubleTongue, HalfStopped, Harmonic, Open, SnapPizzicato, Stopped, Stress, TripleTongue,
        Unstress,
    };
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 2.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    let bare = saved(&editor);
    assert!(more_ticked(&editor).is_empty());

    for &(mark, _) in MORE.into_iter().flatten() {
        let choose = Action::Articulation(mark);
        assert_eq!(editor.perform(choose), Effect::Redraw, "{mark:?}");
        assert_eq!(more_ticked(&editor), [mark]);
        assert_eq!(marks_of(&editor, &notes[..1]), [vec![mark]]);
        // Chosen again it is taken off.
        assert_eq!(editor.perform(choose), Effect::Redraw, "{mark:?}");
        assert!(more_ticked(&editor).is_empty(), "{mark:?}");
        assert_eq!(saved(&editor), bare, "{mark:?}");
    }

    // Within a set the newer mark takes the older one's place; one of no set
    // stands with them all.
    editor.perform(Action::Articulation(SnapPizzicato));
    for (first, then) in [
        (Stopped, HalfStopped),
        (HalfStopped, Open),
        (Open, Stopped),
        (DoubleTongue, TripleTongue),
        (Stress, Unstress),
    ] {
        editor.perform(Action::Articulation(first));
        editor.perform(Action::Articulation(then));
        let held = more_ticked(&editor);
        assert!(held.contains(&then) && !held.contains(&first), "{held:?}");
        assert!(held.contains(&SnapPizzicato), "{held:?}");
    }

    // One of two chords having it ticks nothing; choosing gives it to both,
    // and choosing again takes it from both.
    select(&mut editor, notes[0], false);
    editor.perform(Action::Articulation(Harmonic));
    select(&mut editor, notes[1], true);
    assert!(more_ticked(&editor).is_empty());
    editor.perform(Action::Articulation(Harmonic));
    assert_eq!(more_ticked(&editor), [Harmonic]);
    assert!(
        marks_of(&editor, &notes)
            .iter()
            .all(|marks| marks.contains(&Harmonic))
    );
    editor.perform(Action::Articulation(Harmonic));
    assert!(more_ticked(&editor).is_empty());
    assert!(
        marks_of(&editor, &notes)
            .iter()
            .all(|marks| !marks.contains(&Harmonic))
    );
}

#[test]
fn playing_marks_are_offered_for_chords_only() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 2.0]) else {
        return;
    };
    let offered = |editor: &Editor| {
        context(editor).into_iter().find_map(|entry| match entry {
            Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxMoreArticulations)) => {
                Some(
                    menu.entries
                        .into_iter()
                        .map(|entry| match entry {
                            Entry::Item(item) => Some((item.action, item.text)),
                            _ => None,
                        })
                        .collect::<Vec<_>>(),
                )
            }
            _ => None,
        })
    };

    select(&mut editor, notes[0], false);
    let rows: Vec<_> = MORE
        .iter()
        .map(|group| {
            group
                .iter()
                .map(|&(mark, text)| Some((Action::Articulation(mark), text)))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>()
        // `None` for a rule.
        .join(&None);
    assert_eq!(offered(&editor), Some(rows));

    // An ornament held alone still holds its chord, so both submenus are
    // offered and a mark chosen goes on that chord.
    let chord = chord_of(&editor, notes[0]);
    editor.perform(TRILL);
    let ornament = drawn_mark(&editor, chord, Attached::Ornament);
    editor.sweep(ornament.rect, false);
    assert_eq!(editor.picks().len(), 1);
    assert_eq!(editor.picks()[0].source, ornament.source);
    assert_eq!(
        offered(&editor).is_some(),
        submenu(&editor, Msg::CtxArticulation).is_some()
    );
    editor.perform(Action::Articulation(Articulation::Harmonic));
    assert_eq!(
        marks_of(&editor, &notes[..1]),
        [vec![Articulation::Harmonic]]
    );

    // A rest.
    select(&mut editor, notes[1], false);
    editor.perform(Action::Rest);
    assert!(!editor.held().rests.is_empty(), "the rest stays held");
    assert_eq!(offered(&editor), None);

    // A grace note, which needs a note after it in its bar.
    let Some((mut editor, first, _)) = side_by_side(2.0, 1.0) else {
        return;
    };
    editor.perform(Action::Select);
    select(&mut editor, first, false);
    assert_eq!(editor.perform(Action::Grace), Effect::Redraw);
    assert_eq!(editor.held().graces.len(), 1, "the grace stays held");
    assert_eq!(offered(&editor), None);
}

#[test]
fn playing_marks_are_one_undo_step_for_many_notes() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 2.0, 2.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    select(&mut editor, notes[1], true);
    select(&mut editor, notes[2], true);
    let bare = saved(&editor);

    let harmonic = Action::Articulation(Articulation::Harmonic);
    assert_eq!(editor.perform(harmonic), Effect::Redraw);
    assert_eq!(
        marks_of(&editor, &notes),
        vec![vec![Articulation::Harmonic]; 3]
    );
    let marked = saved(&editor);
    editor.perform(Action::Undo);
    assert_eq!(saved(&editor), bare);
    editor.perform(Action::Redo);
    assert_eq!(saved(&editor), marked);
}

/// The mark of the kind `attached` drawn first on `chord`.
fn drawn_mark(editor: &Editor, chord: Id, attached: Attached) -> Target {
    let page = editor.page().unwrap();
    let whole = Rect::new(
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
        .find(|target| {
            target.source.id == chord && target.source.attachment() == Some((attached, 0))
        })
        .expect("the mark is drawn")
}

#[test]
fn playing_marks_without_a_menu_row_are_selected_and_deleted() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    let chord = chord_of(&editor, notes[0]);
    let bare = saved(&editor);
    // The status line names a mark by its kind, as it does a staccato.
    let kind = format!("{} — ", tr(Msg::RoleArticulation));
    // What only a file or a script can give.
    for mark in [
        Articulation::Spiccato,
        Articulation::SoftAccent,
        Articulation::ThumbPosition,
        Articulation::OpenString,
    ] {
        let changed = editor
            .doc_mut()
            .session_mut()
            .apply(vec![Command::SetArticulations {
                chord,
                articulations: vec![mark],
            }])
            .expect("a chord takes marks");
        editor.settle(&changed);

        let drawn = drawn_mark(&editor, chord, Attached::Articulation);
        editor.click(centre(drawn.rect), false, false);
        let [pick] = editor.picks() else {
            panic!("the mark alone, got {:?}", editor.picks());
        };
        assert_eq!(pick.source, drawn.source, "{mark:?}");
        assert!(editor.status().starts_with(&kind), "{mark:?}");
        assert_eq!(editor.perform(Action::Delete), Effect::Redraw, "{mark:?}");
        assert_eq!(saved(&editor), bare, "{mark:?}");
    }
}

/// Gives the chord of `note` these marks, as a file or a script would.
fn set_marks(editor: &mut Editor, note: Id, articulations: &[Articulation]) {
    let chord = chord_of(editor, note);
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetArticulations {
            chord,
            articulations: articulations.to_vec(),
        }])
        .expect("a chord takes marks");
    editor.settle(&changed);
}

const DOIT: Action = Action::Articulation(Articulation::Doit(SlideLength::Short));
const FALL: Action = Action::Articulation(Articulation::Falloff(SlideLength::Short));
const SCOOP: Action = Action::Articulation(Articulation::Scoop);

#[test]
fn slides_from_the_menu_are_ticked_in_any_length() {
    use Articulation::{Doit, Falloff, Plop};
    use SlideLength::{Long, Medium, Short};
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 2.0]) else {
        return;
    };
    for (item, short, longer) in [
        (FALL, Falloff(Short), Falloff(Long)),
        (DOIT, Doit(Short), Doit(Medium)),
    ] {
        // One long curve and one short one: the item is ticked, and takes
        // both off in one step.
        set_marks(&mut editor, notes[0], &[longer]);
        set_marks(&mut editor, notes[1], &[short]);
        select(&mut editor, notes[0], false);
        select(&mut editor, notes[1], true);
        let Action::Articulation(mark) = item else {
            unreachable!()
        };
        assert_eq!(more_ticked(&editor), [mark]);
        let both = saved(&editor);
        assert_eq!(editor.perform(item), Effect::Redraw, "{item:?}");
        assert_eq!(marks_of(&editor, &notes), [vec![], vec![]]);
        assert!(more_ticked(&editor).is_empty());
        editor.perform(Action::Undo);
        assert_eq!(saved(&editor), both);

        // Where one chord lacks it, that one gets the short curve and the
        // other keeps its length.
        set_marks(&mut editor, notes[1], &[]);
        select(&mut editor, notes[0], false);
        select(&mut editor, notes[1], true);
        assert!(more_ticked(&editor).is_empty());
        assert_eq!(editor.perform(item), Effect::Redraw, "{item:?}");
        assert_eq!(marks_of(&editor, &notes), [vec![longer], vec![short]]);
        assert_eq!(more_ticked(&editor), [mark]);
        set_marks(&mut editor, notes[0], &[]);
        set_marks(&mut editor, notes[1], &[]);
    }

    // A plop has no row, so a file's plop ticks none, and Scoop takes its
    // place.
    set_marks(&mut editor, notes[0], &[Plop]);
    select(&mut editor, notes[0], false);
    assert!(more_ticked(&editor).is_empty());
    editor.perform(SCOOP);
    assert_eq!(marks_of(&editor, &notes[..1]), [vec![Articulation::Scoop]]);

    // A file's curve is named by its kind in the status line, and a click and
    // Delete take it alone.
    let chord = chord_of(&editor, notes[0]);
    let kind = format!("{} — ", tr(Msg::RoleSlide));
    let bare = {
        set_marks(&mut editor, notes[0], &[]);
        saved(&editor)
    };
    for mark in [Plop, Falloff(Long), Falloff(Medium), Doit(Long)] {
        set_marks(&mut editor, notes[0], &[mark]);
        let drawn = drawn_mark(&editor, chord, Attached::Articulation);
        editor.click(centre(drawn.rect), false, false);
        let [pick] = editor.picks() else {
            panic!("the mark alone, got {:?}", editor.picks());
        };
        assert_eq!(pick.source, drawn.source, "{mark:?}");
        assert!(editor.status().starts_with(&kind), "{}", editor.status());
        assert_eq!(editor.perform(Action::Delete), Effect::Redraw, "{mark:?}");
        assert_eq!(saved(&editor), bare, "{mark:?}");
    }
}

#[test]
fn slides_of_one_side_replace_each_other() {
    use Articulation::{Doit, Falloff, Plop, Scoop};
    use SlideLength::{Long, Short};
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 2.0, 2.0]) else {
        return;
    };
    set_marks(&mut editor, notes[0], &[Plop, Falloff(Long)]);
    select(&mut editor, notes[0], false);
    select(&mut editor, notes[1], true);
    select(&mut editor, notes[2], true);
    let before = saved(&editor);

    // One step for the three notes, the way in and the way out apart.
    editor.perform(SCOOP);
    assert_eq!(
        marks_of(&editor, &notes),
        [vec![Scoop, Falloff(Long)], vec![Scoop], vec![Scoop]]
    );
    editor.perform(Action::Undo);
    assert_eq!(saved(&editor), before);
    editor.perform(Action::Redo);

    editor.perform(DOIT);
    assert_eq!(marks_of(&editor, &notes), vec![vec![Scoop, Doit(Short)]; 3]);
    assert_eq!(more_ticked(&editor), [Scoop, Doit(Short)]);
    editor.perform(FALL);
    assert_eq!(
        marks_of(&editor, &notes),
        vec![vec![Scoop, Falloff(Short)]; 3]
    );
    assert_eq!(more_ticked(&editor), [Scoop, Falloff(Short)]);
    editor.perform(SCOOP);
    assert_eq!(marks_of(&editor, &notes), vec![vec![Falloff(Short)]; 3]);
}

#[test]
fn chord_marks_offer_arpeggios_for_chords_only() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    // Each item of a submenu, with `None` for a rule.
    let rows = |editor: &Editor, title: Msg| {
        context(editor).into_iter().find_map(|entry| match entry {
            Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(text) if text == title) => {
                Some(
                    menu.entries
                        .into_iter()
                        .map(|entry| match entry {
                            Entry::Item(item) => Some(item.text),
                            _ => None,
                        })
                        .collect::<Vec<_>>(),
                )
            }
            _ => None,
        })
    };
    let ornaments = [
        Msg::OrnamentTrill,
        Msg::OrnamentShortTrill,
        Msg::OrnamentMordent,
        Msg::OrnamentTurn,
        Msg::OrnamentInvertedTurn,
        Msg::OrnamentDelayedTurn,
    ]
    .map(Some);
    let arpeggios = [
        Msg::ArpeggioPlain,
        Msg::ArpeggioUp,
        Msg::ArpeggioDown,
        Msg::ArpeggioTogether,
    ]
    .map(Some);
    let tremolos = [Msg::Tremolo1, Msg::Tremolo2, Msg::Tremolo3].map(Some);
    let grace = [None, Some(Msg::CtxGrace)];

    select(&mut editor, notes[0], false);
    assert_eq!(
        rows(&editor, Msg::CtxOrnaments),
        Some([&ornaments[..], &[None], &tremolos, &grace].concat())
    );
    let articulation = rows(&editor, Msg::CtxArticulation).expect("a note is held");
    assert_eq!(
        articulation[articulation.len() - 3..],
        [None, Some(Msg::CtxBreath), Some(Msg::ArticulationCaesura)]
    );
    // Breath Mark has no row of its own, and the submenus of the marks stand
    // together before Fermata.
    let titles: Vec<Msg> = context(&editor)
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::Submenu(menu) => match menu.kind {
                Kind::Plain(text) => Some(text),
                _ => None,
            },
            Entry::Item(item) => Some(item.text),
            _ => None,
        })
        .skip_while(|&text| text != Msg::CtxArticulation)
        .take(4)
        .collect();
    assert_eq!(
        titles,
        [
            Msg::CtxArticulation,
            Msg::CtxMoreArticulations,
            Msg::CtxOrnaments,
            Msg::CtxFermata
        ]
    );

    add_to_chord(&mut editor, 1.0);
    select(&mut editor, notes[0], false);
    assert_eq!(
        rows(&editor, Msg::CtxOrnaments),
        Some(
            [
                &ornaments[..],
                &[None],
                &arpeggios,
                &[None],
                &tremolos,
                &grace
            ]
            .concat()
        )
    );

    editor.perform(Action::Rest);
    assert!(!editor.held().rests.is_empty(), "the rest stays held");
    assert_eq!(rows(&editor, Msg::CtxOrnaments), None);
}

#[test]
fn chord_marks_take_a_sign_from_its_key() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    let note = notes[0];
    select(&mut editor, note, false);
    let chord = chord_of(&editor, note);
    let pitch = placement(&editor, note);
    editor.perform(TRILL);
    let trilled = saved(&editor);

    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    let ornament = editor
        .doc()
        .session()
        .within(0, whole)
        .into_iter()
        .find(|target| {
            target.source.id == chord
                && matches!(target.source.attachment(), Some((Attached::Ornament, _)))
        })
        .expect("the trill is drawn");
    editor.sweep(ornament.rect, false);
    let [pick] = editor.picks() else {
        panic!("the trill alone, got {:?}", editor.picks());
    };
    let pick = pick.source;

    let offered: Vec<Action> = context(&editor)
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::Item(item) => Some(item.action),
            _ => None,
        })
        .collect();
    for action in [Action::Sharp, Action::Flat, Action::Natural] {
        assert!(offered.contains(&action), "{action:?} in {offered:?}");
    }

    let above = |editor: &Editor| {
        editor
            .doc()
            .session()
            .score()
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| &staff.measures)
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .find_map(|event| match event {
                Sounding::Chord(held) if held.id == chord => held.ornament,
                _ => None,
            })
            .expect("the chord keeps its trill")
            .accidental_above
    };
    let by_key = |editor: &mut Editor, key| {
        let event = Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let [action] = pressed(&[event], false, false)[..] else {
            panic!("{key:?} names one action");
        };
        assert_eq!(editor.perform(action), Effect::Redraw, "{key:?}");
    };
    for (key, sign) in [
        (Key::Minus, Some(Accidental::Flat)),
        (Key::Equals, Some(Accidental::Sharp)),
        (Key::N, Some(Accidental::Natural)),
        (Key::N, None),
    ] {
        by_key(&mut editor, key);
        assert_eq!(above(&editor), sign, "{key:?}");
        assert_eq!(editor.picks().len(), 1, "{key:?}");
        assert_eq!(editor.picks()[0].source, pick, "the trill stays selected");
        assert_eq!(placement(&editor, note), pitch);
        assert_eq!(accidental(&editor, note), None);
    }
    for _ in 0..4 {
        editor.perform(Action::Undo);
    }
    assert_eq!(saved(&editor), trilled);

    // With the note held too, the key is the note's.
    select(&mut editor, note, false);
    editor.sweep(ornament.rect, true);
    assert_eq!(editor.picks().len(), 2, "got {:?}", editor.picks());
    by_key(&mut editor, Key::Minus);
    assert_eq!(accidental(&editor, note), Some(Accidental::Flat));
    assert_eq!(above(&editor), None);
}

const OTTAVA: Action = Action::Line(LineKind::OctaveUp);
const OTTAVA_BASSA: Action = Action::Line(LineKind::OctaveDown);
const QUINDICESIMA: Action = Action::Line(LineKind::TwoOctavesUp);
const QUINDICESIMA_BASSA: Action = Action::Line(LineKind::TwoOctavesDown);
const TRILL_LINE: Action = Action::Line(LineKind::Trill);
const PEDAL: Action = Action::Line(LineKind::Pedal);
const PEDAL_LINE: Action = Action::Line(LineKind::PedalLine);
const STRAIGHT_LINES: [Action; 4] = [
    Action::Line(LineKind::Line),
    Action::Line(LineKind::DashedLine),
    Action::Line(LineKind::Bracket),
    Action::Line(LineKind::DashedBracket),
];

/// The items of the Lines submenu with their ticks, a rule as `None`.
fn lines_menu(editor: &Editor) -> Option<Vec<Option<(Action, bool)>>> {
    context(editor).into_iter().find_map(|entry| match entry {
        Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxLines)) => Some(
            menu.entries
                .into_iter()
                .map(|entry| match entry {
                    Entry::Item(item) => Some((item.action, item.checked == Some(true))),
                    _ => None,
                })
                .collect(),
        ),
        _ => None,
    })
}

fn lines_ticked(editor: &Editor) -> Vec<Action> {
    lines_menu(editor)
        .expect("Lines is offered")
        .into_iter()
        .flatten()
        .filter_map(|(action, ticked)| ticked.then_some(action))
        .collect()
}

/// The page menu's own rows, a submenu by its title.
fn rows(editor: &Editor) -> Vec<Msg> {
    context(editor)
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::Item(item) => Some(item.text),
            Entry::Submenu(menu) => match menu.kind {
                Kind::Plain(text) => Some(text),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn spanners(editor: &Editor) -> Vec<SpannerKind> {
    editor.doc().session().score().parts[0]
        .spanners
        .iter()
        .map(|spanner| spanner.kind)
        .collect()
}

/// Clicks ink of `role`, as a hand picks a line.
fn click_ink(editor: &mut Editor, role: MarkRole) {
    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    let drawn = editor.doc().session().within(0, whole);
    let at = drawn
        .iter()
        .filter(|target| target.role == role)
        .map(|target| centre(target.rect))
        .find(|&at| {
            editor.click(at, false, false);
            matches!(editor.picks(), [pick] if pick.role == role)
        });
    assert!(at.is_some(), "no {role:?} can be clicked: {drawn:?}");
}

#[test]
fn lines_from_the_menu_are_ticked() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 2.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    select(&mut editor, notes[1], true);
    let offered = |ticked: &[Action]| {
        let row = |action| Some((action, ticked.contains(&action)));
        let mut rows = vec![
            row(Action::Crescendo),
            row(Action::Diminuendo),
            None,
            row(OTTAVA),
            row(OTTAVA_BASSA),
            row(QUINDICESIMA),
            row(QUINDICESIMA_BASSA),
            None,
            row(TRILL_LINE),
            None,
            row(PEDAL),
            row(PEDAL_LINE),
            None,
            row(Action::Line(LineKind::DashedSlur)),
            None,
        ];
        rows.extend(STRAIGHT_LINES.map(row));
        rows
    };
    assert_eq!(lines_menu(&editor), Some(offered(&[])));
    // The hairpins have no rows of their own, and Lines stands where they did.
    let titles = rows(&editor);
    let at = titles
        .iter()
        .position(|&title| title == Msg::CtxDynamic)
        .expect("a note takes a dynamic");
    assert_eq!(
        titles[at..at + 3],
        [Msg::CtxDynamic, Msg::CtxLines, Msg::CtxTextSigns]
    );
    assert!(!titles.contains(&Msg::CtxCrescendo));

    let held = editor.picks().to_vec();
    let bare = saved(&editor);
    for line in [OTTAVA, TRILL_LINE, PEDAL] {
        let before = saved(&editor);
        assert_eq!(editor.perform(line), Effect::Redraw, "{line:?}");
        assert!(lines_ticked(&editor).contains(&line), "{line:?}");
        // Chosen again it is taken off, and each choice is one undo step.
        assert_eq!(editor.perform(line), Effect::Redraw, "{line:?}");
        assert_eq!(saved(&editor), before, "{line:?}");
        editor.perform(Action::Undo);
        assert!(lines_ticked(&editor).contains(&line), "{line:?}");
    }
    assert_eq!(
        lines_menu(&editor),
        Some(offered(&[OTTAVA, TRILL_LINE, PEDAL]))
    );
    let sources = |picks: &[otofu_app::editor::Pick]| -> Vec<Source> {
        picks.iter().map(|pick| pick.source).collect()
    };
    assert_eq!(sources(editor.picks()), sources(&held));

    // The other of a family takes the place of the one there.
    editor.perform(QUINDICESIMA);
    editor.perform(PEDAL_LINE);
    assert_eq!(
        lines_ticked(&editor),
        [QUINDICESIMA, TRILL_LINE, PEDAL_LINE]
    );
    for _ in 0..5 {
        editor.perform(Action::Undo);
    }
    assert_eq!(saved(&editor), bare);

    // A rest takes a hairpin, a pedal and the straight lines, but no line that
    // needs notes.
    select(&mut editor, notes[0], false);
    editor.perform(Action::Rest);
    assert!(!editor.held().rests.is_empty(), "the rest stays held");
    let actions: Vec<Action> = lines_menu(&editor)
        .expect("a rest takes a pedal")
        .into_iter()
        .flatten()
        .map(|(action, _)| action)
        .collect();
    let mut takes = vec![Action::Crescendo, Action::Diminuendo, PEDAL, PEDAL_LINE];
    takes.extend(STRAIGHT_LINES);
    assert_eq!(actions, takes);

    // A grace note alone takes none.
    let chord = chord_of(&editor, notes[1]);
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetGraces {
            chord,
            graces: vec![Grace::single(Pitch::new(Step::D, 0, 5), NoteValue::Eighth)],
        }])
        .expect("a chord takes graces");
    editor.settle(&changed);
    let grace = editor.doc().session().score().parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices[0].events)
        .find_map(|event| match event {
            Sounding::Chord(chord) => chord.graces.first(),
            _ => None,
        })
        .expect("the grace is read back")
        .notes[0]
        .id;
    let (_, drawn) = editor.doc().session().drawn_at(grace).expect("drawn");
    editor.sweep(drawn, false);
    assert_eq!(editor.held().graces.len(), 1);
    assert!(editor.held().chords.is_empty(), "got {:?}", editor.picks());
    assert_eq!(lines_menu(&editor), None);
}

#[test]
fn lines_held_alone_offer_the_other_kinds() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 2.0]) else {
        return;
    };
    let select_both = |editor: &mut Editor| {
        select(editor, notes[0], false);
        select(editor, notes[1], true);
    };

    select_both(&mut editor);
    editor.perform(OTTAVA);
    click_ink(&mut editor, MarkRole::OctaveLine);
    let octaves = |ticked: Action| {
        Some(
            [OTTAVA, OTTAVA_BASSA, QUINDICESIMA, QUINDICESIMA_BASSA]
                .map(|action| Some((action, action == ticked)))
                .to_vec(),
        )
    };
    assert_eq!(lines_menu(&editor), octaves(OTTAVA));
    assert_eq!(
        rows(&editor),
        [Msg::CtxDelete, Msg::CtxLines, Msg::MenuFileInfo]
    );
    let line = editor.picks()[0].source;
    assert_eq!(editor.perform(QUINDICESIMA), Effect::Redraw);
    assert_eq!(spanners(&editor), [SpannerKind::OctaveLine { octaves: 2 }]);
    assert_eq!(editor.picks()[0].source, line, "the turned line stays held");
    assert_eq!(lines_menu(&editor), octaves(QUINDICESIMA));
    assert_eq!(editor.perform(QUINDICESIMA), Effect::Redraw);
    assert!(spanners(&editor).is_empty());
    assert!(editor.picks().is_empty(), "got {:?}", editor.picks());

    select_both(&mut editor);
    editor.perform(TRILL_LINE);
    click_ink(&mut editor, MarkRole::TrillLine);
    assert_eq!(lines_menu(&editor), Some(vec![Some((TRILL_LINE, true))]));
    assert_eq!(editor.perform(TRILL_LINE), Effect::Redraw);
    assert!(spanners(&editor).is_empty());
    assert!(editor.picks().is_empty(), "got {:?}", editor.picks());

    // A pedal's ink hangs on a note, so the note's own rows stay, hairpins and
    // the straight lines among them; of the other lines only the pedals are
    // offered.
    select_both(&mut editor);
    editor.perform(PEDAL);
    click_ink(&mut editor, MarkRole::Pedal);
    let pedals = |ticked: Action| {
        let mut rows = vec![
            Some((Action::Crescendo, false)),
            Some((Action::Diminuendo, false)),
            None,
            Some((PEDAL, ticked == PEDAL)),
            Some((PEDAL_LINE, ticked == PEDAL_LINE)),
            None,
        ];
        rows.extend(STRAIGHT_LINES.map(|action| Some((action, false))));
        Some(rows)
    };
    assert_eq!(lines_menu(&editor), pedals(PEDAL));
    let down = editor.picks()[0].source;
    assert_eq!(editor.perform(PEDAL_LINE), Effect::Redraw);
    assert_eq!(
        editor.picks()[0].source,
        down,
        "the turned pedal stays held"
    );
    assert_eq!(lines_menu(&editor), pedals(PEDAL_LINE));
    assert_eq!(editor.perform(PEDAL_LINE), Effect::Redraw);
    assert!(editor.picks().is_empty(), "got {:?}", editor.picks());

    // A glissando turns wavy and stays held.
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::AddSpanner {
            spanner: Spanner::new(
                SpannerKind::Glissando {
                    line: GlissandoLine::Straight,
                },
                notes[0],
                notes[1],
            ),
        }])
        .expect("two notes take a glissando");
    editor.settle(&changed);
    click_ink(&mut editor, MarkRole::Glissando);
    let glissandi = |ticked: LineKind| {
        Some(
            [LineKind::Glissando, LineKind::GlissandoWavy]
                .map(|kind| Some((Action::Line(kind), kind == ticked)))
                .to_vec(),
        )
    };
    assert_eq!(lines_menu(&editor), glissandi(LineKind::Glissando));
    let line = editor.picks()[0].source;
    editor.perform(Action::Line(LineKind::GlissandoWavy));
    assert_eq!(editor.picks()[0].source, line);
    assert_eq!(lines_menu(&editor), glissandi(LineKind::GlissandoWavy));
}

#[test]
fn lines_clicked_are_deleted() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 2.0]) else {
        return;
    };
    let bare = saved(&editor);
    for (line, role) in [
        (OTTAVA, MarkRole::OctaveLine),
        (TRILL_LINE, MarkRole::TrillLine),
        (PEDAL, MarkRole::Pedal),
        (PEDAL_LINE, MarkRole::Pedal),
    ] {
        select(&mut editor, notes[0], false);
        select(&mut editor, notes[1], true);
        assert_eq!(editor.perform(line), Effect::Redraw, "{line:?}");
        let drawn = saved(&editor);
        click_ink(&mut editor, role);
        assert!(rows(&editor).contains(&Msg::CtxDelete), "{line:?}");
        assert_eq!(editor.perform(Action::Delete), Effect::Redraw, "{line:?}");
        assert!(spanners(&editor).is_empty(), "{line:?}");
        assert!(
            bar_directions(&editor).iter().all(Vec::is_empty),
            "{line:?}"
        );
        // Of a trill with its line, Delete on the line leaves the `tr`.
        if line != TRILL_LINE {
            assert_eq!(saved(&editor), bare, "{line:?}");
        }
        editor.perform(Action::Undo);
        assert_eq!(saved(&editor), drawn, "{line:?}");
        editor.perform(Action::Undo);
        assert_eq!(saved(&editor), bare, "{line:?}");
    }
}

/// An editor entering into a blank score, with `keys` of a keyboard struck one
/// after another.
fn struck(keys: &[u8]) -> Option<Editor> {
    let Ok(fonts) = Fonts::load() else {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
        return None;
    };
    let mut editor = Editor::new(Doc::new_blank(&NewDocument::default(), &fonts));
    editor.perform(Action::Enter);
    for &key in keys {
        editor.key(KeyEvent::Down(key), true);
        editor.key(KeyEvent::Up(key), true);
    }
    Some(editor)
}

/// The notes of the first bar: each one's step, and those of its grace notes
/// with whether they are slashed.
fn graced_bar(editor: &Editor) -> Vec<(Step, Vec<(Step, bool)>)> {
    let step = |notes: &[otofu_model::Note]| match notes[0].placement {
        NotePlacement::Pitched(pitch) => pitch.step,
        other => panic!("not a pitched note: {other:?}"),
    };
    editor.doc().session().score().parts[0].staves[0].measures[0].voices[0]
        .events
        .iter()
        .filter_map(|event| match event {
            Sounding::Chord(chord) => Some((
                step(&chord.notes),
                chord
                    .graces
                    .iter()
                    .map(|grace| (step(&grace.notes), grace.slash))
                    .collect(),
            )),
            Sounding::Rest(_) => None,
        })
        .collect()
}

/// Alt+G as the window gets it.
fn alt_g(editor: &mut Editor) -> Effect {
    let event = Event::Key {
        key: Key::G,
        physical_key: Some(Key::G),
        pressed: true,
        repeat: false,
        modifiers: Modifiers {
            alt: true,
            ..Modifiers::NONE
        },
    };
    let actions = pressed(&[event], false, false);
    assert_eq!(actions, [Action::Grace]);
    editor.perform(actions[0])
}

/// The tick of the page menu's item for `action`, at the top level.
fn top_tick(editor: &Editor, action: Action) -> Option<bool> {
    context(editor).into_iter().find_map(|entry| match entry {
        Entry::Item(item) if item.action == action => item.checked,
        _ => None,
    })
}

#[test]
fn grace_from_the_key_and_back() {
    // C and D.
    let Some(mut editor) = struck(&[60, 62]) else {
        return;
    };
    editor.perform(Action::Select);
    let before = editor.doc().session().score().clone();
    let c = match &before.parts[0].staves[0].measures[0].voices[0].events[0] {
        Sounding::Chord(chord) => chord.notes[0].id,
        other => panic!("not a chord: {other:?}"),
    };
    select(&mut editor, c, false);
    editor.take_heard();

    assert_eq!(alt_g(&mut editor), Effect::Redraw);
    assert_eq!(graced_bar(&editor), [(Step::D, vec![(Step::C, true)])]);
    assert_eq!(editor.picks().len(), 1);
    assert_eq!(editor.picks()[0].source.id, c, "the selection stays on it");
    assert!(
        editor.status().starts_with(tr(Msg::RoleGraceNote)),
        "{}",
        editor.status()
    );
    assert!(editor.take_heard().is_empty());
    let graced = editor.doc().session().score().clone();

    assert_eq!(alt_g(&mut editor), Effect::Redraw);
    assert_eq!(graced_bar(&editor), [(Step::C, vec![]), (Step::D, vec![])]);
    assert!(!editor.status().starts_with(tr(Msg::RoleGraceNote)));

    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &graced);
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &before);
}

#[test]
fn grace_waits_and_says_so() {
    let Some(mut editor) = struck(&[]) else {
        return;
    };
    let empty = editor.doc().session().score().clone();
    let (left, top) = {
        let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
        (staff.measures[0].left, staff.top)
    };
    // On the third space, which is C.
    editor.click(Point::new(left + 2.0, top + 1.5), false, false);
    let full_size = editor.doc().session().score().clone();
    let note = editor.picks()[0].source.id;
    let after = editor.caret_line().expect("entering shows a caret");

    assert_eq!(alt_g(&mut editor), Effect::None);
    assert_eq!(editor.status(), tr(Msg::StatusGraceWaiting));
    assert_eq!(editor.doc().session().score(), &full_size);
    let start = editor.caret_line().expect("entering shows a caret");
    assert!(start.x < after.x, "the caret goes to the start of the note");

    // Asked again it no longer waits, and the line says what a click does.
    alt_g(&mut editor);
    assert_ne!(editor.status(), tr(Msg::StatusGraceWaiting));
    assert_eq!(editor.caret_line().expect("still entering").x, after.x);

    // A change of pitch or of the value chosen leaves it waiting.
    alt_g(&mut editor);
    editor.perform(Action::PitchUp);
    editor.perform(Action::Value(NoteValue::Half));
    let caret = editor.caret_line().expect("still entering");
    assert!(caret.x < after.x);
    editor.perform(Action::Undo);
    editor.perform(Action::Value(NoteValue::Quarter));

    let head = notehead(&editor, note).rect;
    let beside = Point::new(head.right + 1.0, top + 1.0);
    editor.click(beside, false, false);
    assert_eq!(graced_bar(&editor), [(Step::D, vec![(Step::C, true)])]);
    assert!(editor.doc().unsaved());

    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &full_size);
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &empty);
}

/// An editor entering into a blank score, and the point on the third space, C,
/// near the start of its first bar.
fn entering_at_c() -> Option<(Editor, Point)> {
    let editor = struck(&[])?;
    let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
    let at = Point::new(staff.measures[0].left + 2.0, staff.top + 1.5);
    Some((editor, at))
}

/// Just right of the head of `id`, on the line or space `steps` above it.
fn beside(editor: &Editor, id: Id, steps: i8) -> Point {
    let head = notehead(editor, id).rect;
    Point::new(head.right + 1.0, centre(head).y - 0.5 * f32::from(steps))
}

fn picked_ids(editor: &Editor) -> Vec<Id> {
    editor.picks().iter().map(|pick| pick.source.id).collect()
}

fn caret_x(editor: &Editor) -> f32 {
    editor.caret_line().expect("entering shows a caret").x
}

#[test]
fn grace_waits_again_when_the_wrong_main_note_is_undone() {
    let Some((mut editor, at_c)) = entering_at_c() else {
        return;
    };
    editor.click(at_c, false, false);
    let full_size = editor.doc().session().score().clone();
    let c = picked_ids(&editor)[0];
    alt_g(&mut editor);
    let start = caret_x(&editor);

    editor.click(beside(&editor, c, 1), false, false);
    let wrong = editor.doc().session().score().clone();
    let d = picked_ids(&editor)[0];
    editor.perform(Action::Undo);

    assert_eq!(editor.doc().session().score(), &full_size);
    assert_eq!(picked_ids(&editor), [c]);
    assert_eq!(editor.status(), tr(Msg::StatusGraceWaiting));
    assert_eq!(caret_x(&editor), start);

    editor.perform(Action::Redo);
    assert_eq!(editor.doc().session().score(), &wrong);
    assert_eq!(picked_ids(&editor), [d], "the main note, not its grace");
    assert_ne!(editor.status(), tr(Msg::StatusGraceWaiting));
    editor.perform(Action::Undo);

    // Alt+G acts on the selected note again.
    alt_g(&mut editor);
    assert_ne!(editor.status(), tr(Msg::StatusGraceWaiting));
    assert!(caret_x(&editor) > start);
    alt_g(&mut editor);
    assert_eq!(editor.status(), tr(Msg::StatusGraceWaiting));
    assert_eq!(caret_x(&editor), start);

    editor.click(beside(&editor, c, -1), false, false);
    assert_eq!(graced_bar(&editor), [(Step::B, vec![(Step::C, true)])]);
}

#[test]
fn grace_waits_again_when_a_main_note_of_a_midi_key_is_undone() {
    let Some(mut editor) = struck(&[60]) else {
        return;
    };
    let c = picked_ids(&editor)[0];
    alt_g(&mut editor);
    let start = caret_x(&editor);
    editor.key(KeyEvent::Down(62), true);
    editor.key(KeyEvent::Up(62), true);

    editor.perform(Action::Undo);

    assert_eq!(picked_ids(&editor), [c]);
    assert_eq!(editor.status(), tr(Msg::StatusGraceWaiting));
    assert_eq!(caret_x(&editor), start);
    editor.key(KeyEvent::Down(64), true);
    assert_eq!(graced_bar(&editor), [(Step::E, vec![(Step::C, true)])]);
}

#[test]
fn grace_waits_again_one_note_of_a_run_at_a_time() {
    let Some(mut editor) = struck(&[60]) else {
        return;
    };
    let tap = |editor: &mut Editor, key| {
        editor.key(KeyEvent::Down(key), true);
        editor.key(KeyEvent::Up(key), true);
    };
    let c = picked_ids(&editor)[0];
    alt_g(&mut editor);
    tap(&mut editor, 62);
    let d = picked_ids(&editor)[0];
    alt_g(&mut editor);
    tap(&mut editor, 64);
    let e = picked_ids(&editor)[0];

    for note in [d, c] {
        editor.perform(Action::Undo);
        assert_eq!(picked_ids(&editor), [note]);
        assert_eq!(editor.status(), tr(Msg::StatusGraceWaiting));
    }
    editor.perform(Action::Undo);
    assert!(picked_ids(&editor).is_empty());
    assert_ne!(editor.status(), tr(Msg::StatusGraceWaiting));
    assert!(graced_bar(&editor).is_empty());

    for note in [c, d] {
        editor.perform(Action::Redo);
        assert_eq!(picked_ids(&editor), [note]);
        assert_eq!(editor.status(), tr(Msg::StatusGraceWaiting));
    }
    editor.perform(Action::Redo);
    assert_eq!(picked_ids(&editor), [e]);
    assert_eq!(
        graced_bar(&editor),
        [(Step::E, vec![(Step::C, false), (Step::D, false)])]
    );
}

#[test]
fn grace_instead_undone_leaves_the_full_note_selected_and_not_waiting() {
    // E, then D clicked in before it.
    let Some((mut editor, at_c)) = entering_at_c() else {
        return;
    };
    editor.click(Point::new(at_c.x, at_c.y - 1.0), false, false);
    let e = picked_ids(&editor)[0];
    let head = notehead(&editor, e).rect;
    editor.click(
        Point::new(centre(head).x, centre(head).y + 0.5),
        false,
        false,
    );
    let d = picked_ids(&editor)[0];
    let typed = editor.doc().session().score().clone();
    let after = caret_x(&editor);
    alt_g(&mut editor);
    assert_eq!(graced_bar(&editor), [(Step::E, vec![(Step::D, true)])]);

    editor.perform(Action::Undo);

    assert_eq!(editor.doc().session().score(), &typed);
    assert_eq!(picked_ids(&editor), [d]);
    assert_ne!(editor.status(), tr(Msg::StatusGraceWaiting));
    assert_eq!(caret_x(&editor), after);
}

#[test]
fn an_undo_while_entering_selects_the_entry_that_still_stands() {
    let Some(mut editor) = struck(&[60, 62]) else {
        return;
    };
    let c = {
        let bar = &editor.doc().session().score().parts[0].staves[0].measures[0];
        bar.voices[0].events[0].ids()[1]
    };
    let d = picked_ids(&editor)[0];

    editor.perform(Action::Undo);
    assert_eq!(picked_ids(&editor), [c]);
    assert!(
        editor.status().starts_with(tr(Msg::RoleNotehead)),
        "{}",
        editor.status()
    );
    editor.perform(Action::Redo);
    // Nothing removed, so the selection stays.
    assert_eq!(picked_ids(&editor), [c]);
    // The arrows move from it.
    editor.perform(Action::Next);
    assert_eq!(picked_ids(&editor), [d]);

    let Some(mut editor) = struck(&[60, 62]) else {
        return;
    };
    editor.perform(Action::Undo);
    editor.perform(Action::Delete);
    assert!(graced_bar(&editor).is_empty(), "Delete took C");
}

#[test]
fn an_undo_while_selecting_drops_what_it_removed() {
    let Some(mut editor) = struck(&[60, 62]) else {
        return;
    };
    let c = {
        let bar = &editor.doc().session().score().parts[0].staves[0].measures[0];
        bar.voices[0].events[0].ids()[1]
    };
    let d = picked_ids(&editor)[0];
    editor.perform(Action::Select);
    select(&mut editor, c, false);
    select(&mut editor, d, true);

    editor.perform(Action::Undo);
    assert_eq!(picked_ids(&editor), [c], "what is left stays");
    editor.perform(Action::Redo);
    assert_eq!(picked_ids(&editor), [c]);
    editor.perform(Action::Undo);
    editor.perform(Action::Undo);
    assert!(picked_ids(&editor).is_empty());
    assert_eq!(editor.status(), tr(Msg::StatusNothing));
}

#[test]
fn a_click_on_the_slur_of_a_grace_note_is_a_click_on_the_grace_note() {
    let Some(mut editor) = struck(&[60, 62]) else {
        return;
    };
    editor.perform(Action::Select);
    let c = {
        let bar = &editor.doc().session().score().parts[0].staves[0].measures[0];
        match &bar.voices[0].events[0] {
            Sounding::Chord(chord) => chord.notes[0].id,
            other => panic!("not a chord: {other:?}"),
        }
    };
    select(&mut editor, c, false);
    alt_g(&mut editor);
    editor.perform(Action::Deselect);

    // Halfway along the curve.
    let middle = Layout::page_marks(&editor.doc().session().layout().pages[0])
        .find_map(|mark| match &mark.kind {
            MarkKind::Path(shape) if shape.role == MarkRole::Slur => {
                match shape.path.commands[..] {
                    [
                        PathCommand::MoveTo(from),
                        PathCommand::CubicTo {
                            control1: c1,
                            control2: c2,
                            to,
                        },
                        ..,
                    ] => {
                        let at = |from: f32, c1: f32, c2: f32, to: f32| {
                            (from + 3.0 * (c1 + c2) + to) / 8.0
                        };
                        Some(Point::new(
                            at(from.x, c1.x, c2.x, to.x),
                            at(from.y, c1.y, c2.y, to.y),
                        ))
                    }
                    _ => panic!("a curve"),
                }
            }
            _ => None,
        })
        .expect("the grace note has a slur");
    // Just below it, clear of the grace note's head.
    let on_slur = Point::new(middle.x - 0.5, middle.y + 0.5);
    editor.click(on_slur, false, false);
    assert_eq!(picked_ids(&editor), [c]);
    assert!(
        editor.status().starts_with(tr(Msg::RoleGraceNote)),
        "{}",
        editor.status()
    );

    editor.perform(Action::Delete);
    assert_eq!(graced_bar(&editor), [(Step::D, vec![])]);
}

#[test]
fn choosing_what_to_enter_keeps_saying_that_a_grace_note_waits() {
    let Some((mut editor, at)) = entering_at_c() else {
        return;
    };
    editor.click(at, false, false);
    alt_g(&mut editor);
    let waiting = tr(Msg::StatusGraceWaiting);

    editor.perform(Action::Value(NoteValue::Half));
    assert_eq!(editor.status(), waiting);
    editor.perform(Action::EntryMode);
    assert_eq!(editor.status(), waiting);

    // A click would now enter something else, which the line says instead.
    for voice in [Some(2), None] {
        editor.choose_voice(voice);
        assert_eq!(editor.status() == waiting, voice.is_none(), "{voice:?}");
    }
    for rests in [true, false] {
        editor.choose_rests(rests);
        assert_eq!(editor.status() == waiting, !rests);
    }
    for gracing in [true, false] {
        editor.choose_gracing(gracing);
        assert_eq!(editor.status() == waiting, !gracing);
    }
}

#[test]
fn grace_without_a_note_says_why() {
    let Some(mut editor) = struck(&[60]) else {
        return;
    };
    // While selecting no note waits.
    editor.perform(Action::Select);
    assert_eq!(editor.picks().len(), 1);
    let before = editor.doc().session().score().clone();

    assert_eq!(alt_g(&mut editor), Effect::None);
    assert_eq!(editor.status(), tr(Msg::StatusGraceNoNote));
    assert_eq!(editor.doc().session().score(), &before);
}

#[test]
fn grace_refused_leaves_the_document_saved() {
    let Some(mut editor) = struck(&[60]) else {
        return;
    };
    let file = std::env::temp_dir().join(format!("otofu-grace-{}.otofu", std::process::id()));
    editor
        .doc_mut()
        .save_to(&file)
        .expect("the file is written");
    std::fs::remove_file(&file).expect("the file was written");
    assert!(!editor.doc().unsaved());

    // Waiting and no longer waiting edit nothing.
    alt_g(&mut editor);
    assert!(!editor.doc().unsaved());
    alt_g(&mut editor);
    assert!(!editor.doc().unsaved());

    // Nor does a click that enters nothing while a note waits.
    alt_g(&mut editor);
    editor.click(Point::new(1.0, 1.0), false, false);
    assert!(!editor.doc().unsaved());

    editor.perform(Action::Select);
    alt_g(&mut editor);
    assert_eq!(editor.status(), tr(Msg::StatusGraceNoNote));
    assert!(!editor.doc().unsaved());
}

#[test]
fn grace_offers_no_rest_and_no_dot() {
    let Some(mut editor) = struck(&[60, 62]) else {
        return;
    };
    editor.perform(Action::Select);
    // For a note the item is under Ornaments and Tremolos, unticked.
    let tick_among_ornaments = |editor: &Editor| {
        context(editor).into_iter().find_map(|entry| match entry {
            Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxOrnaments)) => {
                menu.entries.into_iter().find_map(|entry| match entry {
                    Entry::Item(item) if item.action == Action::Grace => item.checked,
                    _ => None,
                })
            }
            _ => None,
        })
    };
    assert_eq!(tick_among_ornaments(&editor), Some(false));
    assert_eq!(top_tick(&editor, Action::Grace), None);

    editor.perform(Action::Previous);
    alt_g(&mut editor);
    let offered: Vec<Action> = context(&editor)
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::Item(item) => Some(item.action),
            _ => None,
        })
        .collect();
    assert!(offered.contains(&Action::Delete));
    assert!(!offered.contains(&Action::Rest));
    assert!(!offered.contains(&Action::Dot));
    assert_eq!(top_tick(&editor, Action::Grace), Some(true));
    assert_eq!(tick_among_ornaments(&editor), None);

    let labels: Vec<&str> = editor.hints(false).iter().map(|hint| hint.label).collect();
    assert_eq!(
        labels,
        [
            Msg::HintPitch,
            Msg::HintAccidental,
            Msg::HintValue,
            Msg::HintNavigate,
            Msg::HintDelete
        ]
        .map(tr)
    );
}

#[test]
fn grace_slash_from_the_menu_is_ticked() {
    let Some(mut editor) = struck(&[60, 62]) else {
        return;
    };
    editor.perform(Action::Select);
    editor.perform(Action::Previous);
    alt_g(&mut editor);
    let before = editor.doc().session().score().clone();
    assert_eq!(top_tick(&editor, Action::GraceSlash), Some(true));

    assert_eq!(editor.perform(Action::GraceSlash), Effect::Redraw);
    assert_eq!(graced_bar(&editor), [(Step::D, vec![(Step::C, false)])]);
    assert_eq!(top_tick(&editor, Action::GraceSlash), Some(false));
    assert_eq!(editor.perform(Action::GraceSlash), Effect::Redraw);
    assert_eq!(top_tick(&editor, Action::GraceSlash), Some(true));

    editor.perform(Action::Undo);
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &before);
}

#[test]
fn a_gesture_with_nothing_to_change_leaves_the_document_saved() {
    let Some(mut editor) = struck(&[60]) else {
        return;
    };
    let file = std::env::temp_dir().join(format!("otofu-nothing-{}.otofu", std::process::id()));
    editor
        .doc_mut()
        .save_to(&file)
        .expect("the file is written");
    std::fs::remove_file(&file).expect("the file was written");

    // A stroke goes through a grace note, and the note held is none.
    editor.perform(Action::Select);
    editor.perform(Action::GraceSlash);
    assert!(!editor.doc().unsaved());

    editor.perform(Action::Deselect);
    editor.perform(Action::Cue);
    editor.perform(Action::PitchUp);
    editor.perform(Action::Delete);
    editor.perform(Action::Rest);
    assert!(!editor.doc().unsaved());
}

/// The quarter-tone keys, by the physical key and whether Shift is down, with
/// the quarter tones each gives.
const QUARTER_KEYS: [(Key, bool, i8); 4] = [
    (Key::Equals, false, 1),
    (Key::Minus, false, -1),
    (Key::Equals, true, 3),
    (Key::Minus, true, -3),
];

/// Alt with the key at `physical`, on a keyboard whose layout, or whose Option
/// key, makes something else of it.
fn alt(editor: &mut Editor, physical: Key, shift: bool) -> Effect {
    let event = Event::Key {
        key: Key::Num0,
        physical_key: Some(physical),
        pressed: true,
        repeat: false,
        modifiers: Modifiers {
            alt: true,
            shift,
            ..Modifiers::NONE
        },
    };
    let [action] = pressed(&[event], false, false)[..] else {
        panic!("Alt with {physical:?} names one action");
    };
    editor.perform(action)
}

/// The sign each of `notes` prints and the quarter tones it is altered by.
fn signed(editor: &Editor, notes: &[Id]) -> Vec<(Option<Accidental>, i8)> {
    notes
        .iter()
        .map(|&note| {
            let held = editor.doc().session().score().note(note).unwrap();
            (held.accidental, held.pitch().unwrap().alter_quarters)
        })
        .collect()
}

#[test]
fn quarter_keys_set_pitch_and_sign() {
    let signs = [
        Accidental::QuarterSharp,
        Accidental::QuarterFlat,
        Accidental::ThreeQuarterSharp,
        Accidental::ThreeQuarterFlat,
    ];
    for ((key, shift, quarters), sign) in QUARTER_KEYS.into_iter().zip(signs) {
        let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
            return;
        };
        select(&mut editor, notes[0], false);
        let before = saved(&editor);

        assert_eq!(alt(&mut editor, key, shift), Effect::Redraw, "{sign:?}");
        assert_eq!(signed(&editor, &notes), [(Some(sign), quarters)]);
        assert_eq!(editor.picks().len(), 1, "{sign:?}");

        editor.perform(Action::Undo);
        assert_eq!(saved(&editor), before, "{sign:?}");
    }
}

/// Every selection the sharp takes, once with a key and then again with it.
#[test]
fn quarter_key_again_takes_it_off() {
    let sharp = Some(Accidental::QuarterSharp);
    let twice = |editor: &mut Editor, notes: &[Id], on: &[(Option<Accidental>, i8)]| {
        let plain = signed(editor, notes);
        assert_eq!(alt(editor, Key::Equals, false), Effect::Redraw);
        assert_eq!(signed(editor, notes), on);
        assert_eq!(alt(editor, Key::Equals, false), Effect::Redraw);
        assert_eq!(signed(editor, notes), plain);
    };

    // Several notes.
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 3.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    select(&mut editor, notes[1], true);
    twice(&mut editor, &notes, &[(sharp, 1), (sharp, 1)]);

    // Where only one has it already, the other is given it.
    select(&mut editor, notes[0], false);
    alt(&mut editor, Key::Equals, false);
    select(&mut editor, notes[0], false);
    select(&mut editor, notes[1], true);
    alt(&mut editor, Key::Equals, false);
    assert_eq!(signed(&editor, &notes), [(sharp, 1), (sharp, 1)]);

    // The two notes of a chord.
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    add_to_chord(&mut editor, 3.0);
    let chord: Vec<Id> = editor
        .doc()
        .session()
        .score()
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Sounding::Chord(chord) => Some(chord),
            Sounding::Rest(_) => None,
        })
        .flat_map(|chord| chord.notes.iter().map(|note| note.id))
        .collect();
    assert_eq!(chord.len(), 2, "{notes:?}");
    select(&mut editor, chord[0], false);
    select(&mut editor, chord[1], true);
    twice(&mut editor, &chord, &[(sharp, 1), (sharp, 1)]);

    // A grace note.
    let Some((mut editor, first, _)) = side_by_side(2.0, 1.0) else {
        return;
    };
    editor.perform(Action::Select);
    select(&mut editor, first, false);
    assert_eq!(editor.perform(Action::Grace), Effect::Redraw);
    assert_eq!(editor.held().graces.len(), 1, "the grace stays held");
    let grace = editor.held().notes;
    twice(&mut editor, &grace, &[(sharp, 1)]);

    // A tie moves as one note, and only its start prints the sign.
    let Some((mut editor, first, second)) = side_by_side(2.0, 2.0) else {
        return;
    };
    editor.perform(Action::Select);
    select(&mut editor, first, false);
    assert_eq!(editor.perform(Action::Tie), Effect::Redraw);
    select(&mut editor, second, false);
    twice(&mut editor, &[first, second], &[(sharp, 1), (None, 1)]);
}

#[test]
fn quarter_key_while_entering_signs_the_note_just_entered() {
    // The sharp beside the quarter tone: what the one does the other does.
    let entered = |sign: fn(&mut Editor) -> Effect| {
        let Setup { mut editor, .. } = setup(&[])?;
        editor.perform(Action::Enter);
        let click = |editor: &mut Editor, across: f32| {
            let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
            let bar = &staff.measures[0];
            let at = Point::new(bar.left + (bar.right - bar.left) * across, staff.top + 2.0);
            editor.click(at, false, false);
            editor.picks()[0].source.id
        };
        let first = click(&mut editor, 0.1);
        assert_eq!(sign(&mut editor), Effect::Redraw);
        assert!(editor.entering(), "entry goes on");
        let second = click(&mut editor, 0.6);
        assert_ne!(first, second);
        Some(signed(&editor, &[first, second]))
    };

    let Some(sharp) = entered(|editor| editor.perform(Action::Sharp)) else {
        return;
    };
    let quarter = entered(|editor| alt(editor, Key::Equals, false)).unwrap();
    assert_eq!(sharp[0], (Some(Accidental::Sharp), 2));
    assert_eq!(quarter[0], (Some(Accidental::QuarterSharp), 1));
    // Neither sign waits for the next note: a click enters the pitch of the
    // key, which needs a natural after either.
    assert_eq!(sharp[1], (Some(Accidental::Natural), 0));
    assert_eq!(quarter[1], sharp[1]);
}

#[test]
fn quarter_key_in_a_score_of_arrows_gives_an_arrow() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 3.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    editor.perform(Action::QuarterSign(Accidental::NaturalUp));
    select(&mut editor, notes[1], false);

    let arrows = [
        Accidental::NaturalUp,
        Accidental::NaturalDown,
        Accidental::SharpUp,
        Accidental::FlatDown,
    ];
    for ((key, shift, quarters), sign) in QUARTER_KEYS.into_iter().zip(arrows) {
        alt(&mut editor, key, shift);
        assert_eq!(signed(&editor, &notes[1..]), [(Some(sign), quarters)]);
    }
    let (key, shift, _) = QUARTER_KEYS[3];
    alt(&mut editor, key, shift);
    assert_eq!(signed(&editor, &notes[1..]), [(None, 0)]);
}

#[test]
fn quarter_menu_on_a_trill_signs_the_trill() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    let note = notes[0];
    select(&mut editor, note, false);
    let chord = chord_of(&editor, note);
    editor.perform(TRILL);
    let ornament = editor
        .doc()
        .session()
        .within(0, Rect::new(0.0, 0.0, 1000.0, 1000.0))
        .into_iter()
        .find(|target| {
            target.source.id == chord
                && matches!(target.source.attachment(), Some((Attached::Ornament, _)))
        })
        .expect("the trill is drawn");
    editor.sweep(ornament.rect, false);
    assert!(editor.holds_ornaments_only());
    assert!(
        submenu(&editor, Msg::CtxQuarterTones).is_some(),
        "offered with the trill alone"
    );

    let above = |editor: &Editor| {
        editor
            .doc()
            .session()
            .score()
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| &staff.measures)
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .find_map(|event| match event {
                Sounding::Chord(held) if held.id == chord => held.ornament,
                _ => None,
            })
            .expect("the chord keeps its trill")
            .accidental_above
    };
    let trilled = saved(&editor);
    let flat = Action::QuarterSign(Accidental::FlatUp);
    assert_eq!(editor.perform(flat), Effect::Redraw);
    assert_eq!(above(&editor), Some(Accidental::FlatUp));
    assert_eq!(editor.perform(flat), Effect::Redraw);
    assert_eq!(above(&editor), None);
    alt(&mut editor, Key::Equals, false);
    assert_eq!(above(&editor), Some(Accidental::QuarterSharp));
    alt(&mut editor, Key::Equals, false);
    assert_eq!(above(&editor), None);
    assert_eq!(signed(&editor, &notes), [(None, 0)]);

    for _ in 0..4 {
        editor.perform(Action::Undo);
    }
    assert_eq!(saved(&editor), trilled);
}

#[test]
fn quarter_tone_is_named_in_the_status_line() {
    let names = ["B¼♯4", "B¼♭4", "B¾♯4", "B¾♭4"];
    for ((key, shift, _), name) in QUARTER_KEYS.into_iter().zip(names) {
        let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
            return;
        };
        select(&mut editor, notes[0], false);
        alt(&mut editor, key, shift);
        let status = editor.status();
        assert!(status.contains(name), "{name} in {status:?}");
    }
}

#[test]
fn quarter_form_preferred_is_used_in_a_score_without_any() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    let before = saved(&editor);
    let history = (editor.doc().session().can_undo(), editor.doc().unsaved());

    editor.doc_mut().set_quarter_form(QuarterForm::Arrows);
    assert_eq!(saved(&editor), before);
    assert_eq!(
        (editor.doc().session().can_undo(), editor.doc().unsaved()),
        history,
        "a preference is no edit"
    );

    alt(&mut editor, Key::Equals, false);
    assert_eq!(signed(&editor, &notes), [(Some(Accidental::NaturalUp), 1)]);
}

#[test]
fn quarter_form_of_the_score_goes_before_the_preferred() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0, 3.0]) else {
        return;
    };
    select(&mut editor, notes[0], false);
    alt(&mut editor, Key::Equals, false);
    editor.doc_mut().set_quarter_form(QuarterForm::Arrows);
    // What is written already stays as it is.
    assert_eq!(
        signed(&editor, &notes[..1]),
        [(Some(Accidental::QuarterSharp), 1)]
    );

    select(&mut editor, notes[1], false);
    alt(&mut editor, Key::Equals, false);
    assert_eq!(
        signed(&editor, &notes[1..]),
        [(Some(Accidental::QuarterSharp), 1)]
    );
}

#[test]
fn a_two_note_tremolo_is_made_from_the_menu() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    // Shortened first, so that the second entry lands beside it.
    select(&mut editor, notes[0], false);
    editor.perform(Action::Value(NoteValue::Eighth));
    let second = enter(&mut editor, 0, 0.45, 1.0);
    select(&mut editor, second, false);
    editor.perform(Action::Value(NoteValue::Eighth));
    let offered = |editor: &Editor| {
        submenu(editor, Msg::CtxOrnaments)
            .expect("a chord is held")
            .into_iter()
            .filter(|(action, _)| matches!(action, Action::TremoloPair(_)))
            .collect::<Vec<_>>()
    };
    let row = |strokes, ticked| (Action::TremoloPair(strokes), ticked);
    select(&mut editor, notes[0], false);
    assert_eq!(offered(&editor), [], "one note has no partner");
    select(&mut editor, second, true);
    assert_eq!(
        offered(&editor),
        [row(1, false), row(2, false), row(3, false)]
    );
    let before = saved(&editor);

    assert_eq!(editor.perform(Action::TremoloPair(2)), Effect::Redraw);

    assert_eq!(
        offered(&editor),
        [row(1, false), row(2, true), row(3, false)]
    );
    editor.perform(Action::Undo);
    assert_eq!(saved(&editor), before);
}

#[test]
fn h_hides_and_shows_the_selected_note() {
    let Some(Setup { mut editor, notes }) = setup(&[2.0]) else {
        return;
    };
    let note = notes[0];
    select(&mut editor, note, false);
    let score = editor.doc().session().score().clone();

    assert_eq!(editor.perform(Action::Hide), Effect::Redraw);
    assert!(editor.marked().hidden);
    assert_eq!(editor.picks().len(), 1, "the selection stands");
    // What is hidden can still be picked on the screen.
    editor.perform(Action::Deselect);
    select(&mut editor, note, false);

    editor.perform(Action::Hide);
    assert_eq!(editor.doc().session().score(), &score);
}

#[test]
fn a_selected_rest_moves_and_the_rests_of_selected_bars_do_not() {
    let Some(Setup { mut editor, .. }) = setup(&[2.0]) else {
        return;
    };
    let rest =
        editor.doc().session().score().parts[0].staves[0].measures[2].voices[0].events[0].id();
    let position = |editor: &Editor| match editor.doc().session().score().parts[0].staves[0]
        .measures[2]
        .voices[0]
        .events[0]
    {
        Sounding::Rest(ref rest) => rest.position,
        Sounding::Chord(_) => panic!("the bar holds a rest"),
    };
    let drawn = |editor: &Editor| {
        let whole = Rect::new(f32::MIN, f32::MIN, f32::MAX, f32::MAX);
        let inks = editor.doc().session().within(0, whole);
        let ink = inks
            .into_iter()
            .find(|target| target.source.id == rest && target.role == MarkRole::Rest);
        centre(ink.expect("the rest is drawn").rect)
    };

    // A click on the staff line selects the bar, rest and all.
    let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
    let line = Point::new(staff.measures[2].left + 1.0, staff.top + 3.0);
    editor.click(line, false, false);
    assert!(editor.holds_bars());
    assert_eq!(editor.perform(Action::PitchUp), Effect::None);

    editor.click(drawn(&editor), false, false);
    assert!(!editor.holds_bars());
    assert_eq!(editor.perform(Action::Up), Effect::Redraw);
    let up = position(&editor).expect("the rest states its place");

    let at = drawn(&editor);
    assert!(editor.grab(at));
    editor.drag(-2);
    editor.drop_at(-2);
    assert_ne!(position(&editor), Some(up));
    assert!(drawn(&editor).y > at.y);

    // The drag is one step back.
    editor.perform(Action::Undo);
    assert_eq!(position(&editor), Some(up));
    editor.perform(Action::RestAuto);
    assert_eq!(position(&editor), None);
}
