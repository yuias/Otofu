//! The keys that act on the selection, driven through the editor as the window
//! drives it: each is one batch, so one undo takes it back.

use otofu_app::{
    actions::Action,
    assets::Fonts,
    doc::Doc,
    editor::{Editor, Effect},
};
use otofu_drawlist::{Point, Rect};
use otofu_engrave::{
    Target,
    layout::{Attached, MarkRole, Source},
};
use otofu_model::{
    Accidental, Command, Duration, Fingering, Id, NotePlacement, NoteValue, StemDirection,
};
use otofu_session::{NewDocument, Reading};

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
        .placing(0, point, NoteValue::Quarter, None)
        .expect("the point is on the staff");
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(entry.commands)
        .expect("the measure takes the note");
    editor.settle(&changed);
    *changed
        .added
        .iter()
        .find(|&&id| matches!(editor.doc().session().read(id), Some(Reading::Note { .. })))
        .expect("a note was entered")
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
    editor.click(at, additive);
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

    assert_eq!(editor.perform(Action::Up), Effect::Redraw);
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
    editor.click(centre(fingering_of(&editor, note).rect), false);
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
fn a_key_with_nothing_to_act_on_does_nothing() {
    let Some(Setup { mut editor, .. }) = setup(&[2.0]) else {
        return;
    };
    let score = editor.doc().session().score().clone();
    for action in [
        Action::Up,
        Action::Sharp,
        Action::Dot,
        Action::Stem,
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
