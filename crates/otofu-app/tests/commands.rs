//! The keys that act on the selection, driven through the editor as the window
//! drives it: each is one batch, so one undo takes it back.

use eframe::egui::{Event, Key, Modifiers};
use otofu_app::{
    actions::{Action, pressed},
    assets::Fonts,
    doc::Doc,
    editor::{Editor, Effect},
    i18n::{Msg, tr},
    menu::{Entry, context},
};
use otofu_drawlist::{Point, Rect};
use otofu_engrave::{
    Target,
    layout::{Attached, MarkRole, Source},
};
use otofu_model::{
    Accidental, Articulation, Beats, Command, DirectionKind, Duration, Event as Sounding,
    Fingering, Hairpin, Id, NotePlacement, NoteValue, SpannerKind, StemDirection, TimeSignature,
};
use otofu_session::{EntryMode, KeyEvent, NewDocument, Reading};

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

        // Only Delete applies to it, beside File Info.
        let offered: Vec<Action> = context(&editor)
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::Item(item) => Some(item.action),
                _ => None,
            })
            .collect();
        assert_eq!(offered, [Action::Delete, Action::FileInfo]);
        let hints: Vec<_> = editor.hints(false).into_iter().map(|h| h.keys).collect();
        assert_eq!(hints, [Action::Delete.keys(false)]);

        assert_eq!(editor.perform(Action::Delete), Effect::Redraw);
        assert_eq!(editor.doc().session().score(), &bare);
        assert!(editor.picks().is_empty());
        editor.perform(Action::Undo);
        assert_eq!(editor.doc().session().score(), &curved);
    }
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
