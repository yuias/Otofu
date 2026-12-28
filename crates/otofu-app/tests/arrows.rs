//! The arrow and Enter keys, through the window's own input path: without a
//! modifier they move, the selection for notes and the bars for bars, and with
//! Alt they change the pitch.

use eframe::egui::{self, Event, Key, Modifiers, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    doc::Doc,
    editor::Editor,
    i18n::{Locale, Msg, tr, trf},
    prefs::Prefs,
    style,
    ui_font::UiFont,
};
use otofu_drawlist::Point;
use otofu_model::{Id, Instrument, NoteValue, Score, Step};
use otofu_session::{BarRange, NewDocument, Toward};

const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;
const ALT_SHIFT: Modifiers = Modifiers {
    alt: true,
    shift: true,
    ..Modifiers::NONE
};
/// Command on a Mac, Ctrl elsewhere, as egui reports it.
const PRIMARY: Modifiers = if cfg!(target_os = "macos") {
    Modifiers {
        mac_cmd: true,
        command: true,
        ..Modifiers::NONE
    }
} else {
    Modifiers {
        ctrl: true,
        command: true,
        ..Modifiers::NONE
    }
};
/// What moved the selection and the pitch before, and now does nothing.
const OLD: [(Key, Modifiers); 4] = [
    (Key::ArrowUp, PRIMARY),
    (Key::ArrowDown, PRIMARY),
    (Key::ArrowUp, SHIFT),
    (Key::ArrowDown, SHIFT),
];
const ENTERS: [(Key, Modifiers); 2] = [(Key::Enter, NONE), (Key::Enter, PRIMARY)];

/// A window over a new piano of `measures` bars.
fn window(measures: u32) -> Option<Harness<'static, App>> {
    let (Ok(fonts), Ok(for_app)) = (Fonts::load(), Fonts::load()) else {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
        return None;
    };
    Locale::En.set();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_accessibility_check(false)
        .with_context_setup(|ctx| style::install(ctx, &UiFont::default()))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| App::new(for_app, Prefs::default()));
    let settings = NewDocument {
        measures,
        instruments: vec![Instrument::Piano],
        ..NewDocument::default()
    };
    harness.state_mut().editor = Editor::new(Doc::new_blank(&settings, &fonts));
    harness.run();
    Some(harness)
}

fn editor<'a>(harness: &'a mut Harness<'_, App>) -> &'a mut Editor {
    &mut harness.state_mut().editor
}

fn event(key: Key, modifiers: Modifiers, repeat: bool) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat,
        modifiers,
    }
}

fn strike(harness: &mut Harness<'_, App>, key: Key, modifiers: Modifiers) {
    harness.event(event(key, modifiers, false));
    harness.run();
    harness.event(Event::Key {
        key,
        physical_key: Some(key),
        pressed: false,
        repeat: false,
        modifiers,
    });
    harness.run();
}

fn perform(harness: &mut Harness<'_, App>, action: Action) {
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, action);
    harness.run();
}

fn score(harness: &Harness<'_, App>) -> Score {
    harness.state().editor.doc().session().score().clone()
}

fn revision(harness: &Harness<'_, App>) -> u64 {
    harness.state().editor.doc().session().revision()
}

fn picked(harness: &Harness<'_, App>) -> Vec<Id> {
    let picks = harness.state().editor.picks();
    picks.iter().map(|pick| pick.source.id).collect()
}

/// The range of the selected bars.
fn held_bars(harness: &Harness<'_, App>) -> Option<BarRange> {
    let picks = harness.state().editor.picks();
    picks.first()?.bars.as_ref().map(|bars| bars.range)
}

/// The note each of `ids` is, as its step and octave.
fn pitches(harness: &Harness<'_, App>, ids: &[Id]) -> Vec<(Step, i8)> {
    let score = harness.state().editor.doc().session().score();
    let notes = score.parts.iter().flat_map(|part| &part.staves);
    let notes: Vec<_> = notes
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            otofu_model::Event::Chord(chord) => Some(&chord.notes),
            otofu_model::Event::Rest(_) => None,
        })
        .flatten()
        .collect();
    ids.iter()
        .map(|id| {
            let note = notes.iter().find(|note| note.id == *id).expect("a note");
            let pitch = note.pitch().expect("a pitched note");
            (pitch.step, pitch.octave)
        })
        .collect()
}

/// A point `across` of the way along bar `bar` of the first system's `staff`,
/// `down` staff spaces below its top line.
fn at(harness: &Harness<'_, App>, staff: usize, bar: usize, across: f32, down: f32) -> Point {
    let session = harness.state().editor.doc().session();
    let staff = &session.layout().pages[0].systems[0].staves[staff];
    let bar = &staff.measures[bar];
    Point::new(bar.left + (bar.right - bar.left) * across, staff.top + down)
}

/// The first bar of every system, and of every page after the first.
fn lines(harness: &Harness<'_, App>) -> (Vec<usize>, Vec<usize>) {
    let pages = &harness.state().editor.doc().session().layout().pages;
    let first = |system: &otofu_engrave::layout::SystemLayout| system.staves[0].measures[0].index;
    (
        pages
            .iter()
            .flat_map(|page| &page.systems)
            .map(first)
            .collect(),
        pages
            .iter()
            .skip(1)
            .map(|page| first(&page.systems[0]))
            .collect(),
    )
}

/// Clicks a staff line of `bar`, on the first page: one staff of it, or with
/// `every` a double-click, which takes them all.
fn select_bar(harness: &mut Harness<'_, App>, bar: usize, every: bool) {
    let session = harness.state().editor.doc().session();
    let point = session.layout().pages[0]
        .systems
        .iter()
        .find_map(|system| {
            let staff = &system.staves[0];
            let measure = staff.measures.iter().find(|measure| measure.index == bar)?;
            // Clear of what the bar holds and of its barline.
            Some(Point::new(measure.right - 2.5, staff.top + 3.0))
        })
        .expect("the bar is on the first page");
    let editor = editor(harness);
    // What was held would take the click into its own selection.
    editor.perform(Action::Deselect);
    editor.click(point, false, false);
    if every {
        editor.double_click(point);
    }
    assert!(editor.holds_bars(), "bar {bar}");
    harness.run();
}

/// Checks that `keys` change neither the score nor what is selected.
fn nothing(harness: &mut Harness<'_, App>, keys: &[(Key, Modifiers)]) {
    for &(key, modifiers) in keys {
        let before = (revision(harness), picked(harness), held_bars(harness));
        strike(harness, key, modifiers);
        let after = (revision(harness), picked(harness), held_bars(harness));
        assert_eq!(after, before, "{key:?} with {modifiers:?}");
    }
}

/// Enters a chord of G4 and D5 and, under it, a D3, and leaves entry.
fn notes(harness: &mut Harness<'_, App>) {
    let low = at(harness, 0, 0, 0.3, 3.0);
    let high = at(harness, 0, 0, 0.3, 1.0);
    let bass = at(harness, 1, 0, 0.3, 2.0);
    let editor = editor(harness);
    editor.choose_value(NoteValue::Quarter);
    editor.perform(Action::Enter);
    editor.click(low, false, false);
    editor.click(high, true, false);
    editor.click(bass, false, false);
    editor.perform(Action::Select);
    harness.run();
}

/// The ids of the upper staff's chord, from the bottom, and of the lower's
/// note.
fn entered(harness: &Harness<'_, App>) -> (Id, Id, Id) {
    let score = score(harness);
    let chord = |staff: usize| match &score.parts[0].staves[staff].measures[0].voices[0].events[0] {
        otofu_model::Event::Chord(chord) => chord.notes.iter().map(|note| note.id).collect(),
        otofu_model::Event::Rest(_) => Vec::new(),
    };
    let (upper, lower): (Vec<Id>, Vec<Id>) = (chord(0), chord(1));
    (upper[0], upper[1], lower[0])
}

/// Up and Down walk from the lower staff's note through the chord and back.
fn walks(harness: &mut Harness<'_, App>) {
    let (low, high, bass) = entered(harness);
    assert_eq!(picked(harness), [bass], "the last note entered");
    let before = revision(harness);
    for (key, reached) in [
        (Key::ArrowUp, low),
        (Key::ArrowUp, high),
        (Key::ArrowDown, low),
        (Key::ArrowDown, bass),
    ] {
        strike(harness, key, NONE);
        assert_eq!(picked(harness), [reached], "{key:?}");
    }
    assert_eq!(revision(harness), before, "moving edits nothing");
}

/// Alt changes the selected note by a step, and with Shift by an octave.
fn changes_pitch(harness: &mut Harness<'_, App>) {
    let ids = picked(harness);
    let was = pitches(harness, &ids);
    assert_eq!(was, [(Step::D, 3)]);
    for (key, modifiers, becomes) in [
        (Key::ArrowUp, ALT, (Step::E, 3)),
        (Key::ArrowDown, ALT, (Step::D, 3)),
        (Key::ArrowUp, ALT_SHIFT, (Step::D, 4)),
        (Key::ArrowDown, ALT_SHIFT, (Step::D, 3)),
    ] {
        strike(harness, key, modifiers);
        assert_eq!(
            pitches(harness, &ids),
            [becomes],
            "{key:?} with {modifiers:?}"
        );
        assert_eq!(picked(harness), ids);
    }
}

#[test]
fn selected_notes_walk_with_the_arrows_and_take_pitch_with_alt() {
    let Some(mut harness) = window(4) else { return };
    notes(&mut harness);
    walks(&mut harness);
    changes_pitch(&mut harness);
    nothing(&mut harness, &ENTERS);
    nothing(&mut harness, &OLD);
    assert!(!harness.state().editor.entering());

    // The status bar names the pitch keys.
    let alt = if cfg!(target_os = "macos") {
        "⌥"
    } else {
        "Alt"
    };
    let hints = harness.state().editor.hints(cfg!(target_os = "macos"));
    assert_eq!(hints[0].keys, [alt, "↑", alt, "↓"]);
}

#[test]
fn entry_keeps_the_arrows_and_takes_no_break() {
    let Some(mut harness) = window(4) else { return };
    notes(&mut harness);
    let point = at(&harness, 1, 0, 0.6, 2.0);
    perform(&mut harness, Action::Enter);
    assert!(harness.state().editor.entering());
    editor(&mut harness).click(point, false, false);
    harness.run();

    let ids = picked(&harness);
    let was = pitches(&harness, &ids);
    strike(&mut harness, Key::ArrowUp, ALT);
    assert_ne!(pitches(&harness, &ids), was);
    strike(&mut harness, Key::ArrowDown, ALT);
    assert_eq!(pitches(&harness, &ids), was);

    let session = harness.state().editor.doc().session();
    let above = session.adjacent(ids[0], Toward::Up).expect("a staff above");
    let before = revision(&harness);
    strike(&mut harness, Key::ArrowUp, NONE);
    assert_eq!(picked(&harness), [above]);
    assert_eq!(revision(&harness), before);
    nothing(&mut harness, &ENTERS);
    nothing(&mut harness, &OLD);
    assert!(harness.state().editor.entering());

    // A right-click selects bars while entering, which changes neither.
    let line = at(&harness, 0, 2, 0.8, 3.0);
    editor(&mut harness).context(line);
    harness.run();
    assert!(harness.state().editor.holds_bars());
    nothing(&mut harness, &ENTERS);
    strike(&mut harness, Key::ArrowDown, NONE);
    strike(&mut harness, Key::ArrowUp, NONE);
    assert_eq!(revision(&harness), before, "the arrows stay the caret's");
}

#[test]
fn a_rest_walks_the_staves_and_takes_no_pitch() {
    let Some(mut harness) = window(4) else { return };
    // The upper staff's whole rest of the second bar.
    let rest = |harness: &Harness<'_, App>, staff: usize| {
        score(harness).parts[0].staves[staff].measures[1].voices[0].events[0].id()
    };
    notes(&mut harness);
    let upper = rest(&harness, 0);
    let lower = rest(&harness, 1);
    for _ in 0..8 {
        if picked(&harness) == [lower] {
            break;
        }
        strike(&mut harness, Key::ArrowRight, NONE);
    }
    assert_eq!(picked(&harness), [lower]);
    let before = revision(&harness);
    strike(&mut harness, Key::ArrowUp, NONE);
    assert_eq!(picked(&harness), [upper]);
    strike(&mut harness, Key::ArrowDown, NONE);
    assert_eq!(picked(&harness), [lower]);
    assert_eq!(revision(&harness), before);
    nothing(
        &mut harness,
        &[
            (Key::ArrowUp, ALT),
            (Key::ArrowDown, ALT),
            (Key::ArrowUp, ALT_SHIFT),
            (Key::ArrowDown, ALT_SHIFT),
        ],
    );
    nothing(&mut harness, &ENTERS);
    nothing(&mut harness, &OLD);
}

#[test]
fn selected_bars_move_between_systems_take_breaks_and_pitch_with_alt() {
    for every in [false, true] {
        let Some(mut harness) = window(40) else {
            return;
        };
        let (systems, _) = lines(&harness);
        assert!(systems.len() > 2, "{systems:?}");
        let second = systems[1];
        let undo = |harness: &mut Harness<'_, App>| perform(harness, Action::Undo);

        // Up: the system's bars, to the one selected, join the system before.
        select_bar(&mut harness, second, every);
        let range = held_bars(&harness);
        strike(&mut harness, Key::ArrowUp, NONE);
        assert_eq!(lines(&harness).0[1], second + 1, "every staff: {every}");
        assert_eq!(held_bars(&harness), range);
        undo(&mut harness);
        assert_eq!(lines(&harness).0, systems);

        // Down: from the one selected, they join the system after.
        select_bar(&mut harness, second - 1, every);
        let range = held_bars(&harness);
        strike(&mut harness, Key::ArrowDown, NONE);
        assert_eq!(lines(&harness).0[1], second - 1, "every staff: {every}");
        assert_eq!(held_bars(&harness), range);
        undo(&mut harness);
        assert_eq!(lines(&harness).0, systems);

        // Primary with Left and Right still moves by a bar.
        select_bar(&mut harness, 2, every);
        strike(&mut harness, Key::ArrowRight, PRIMARY);
        assert!(harness.state().editor.picks()[0].bars.is_none());
        // From the last of the held notes and rests, so the lowest staff's.
        let staff = usize::from(every);
        let next = score(&harness).parts[0].staves[staff].measures[3].voices[0].events[0].id();
        assert_eq!(picked(&harness), [next]);

        select_bar(&mut harness, 2, every);
        nothing(&mut harness, &OLD);

        // Enter starts a system at the first selected bar, and again takes it
        // off; with the primary key, a page.
        let range = held_bars(&harness);
        strike(&mut harness, Key::Enter, NONE);
        assert!(lines(&harness).0.contains(&2), "{:?}", lines(&harness));
        assert_eq!(held_bars(&harness), range);
        strike(&mut harness, Key::Enter, NONE);
        assert_eq!(lines(&harness).0, systems);
        strike(&mut harness, Key::Enter, PRIMARY);
        assert_eq!(lines(&harness).1.first(), Some(&2));
        assert_eq!(held_bars(&harness), range);
        undo(&mut harness);
        assert_eq!(lines(&harness).0, systems);

        // Alt changes the pitch of the bars' notes.
        select_bar(&mut harness, 2, every);
        perform(&mut harness, Action::Rest);
        let ids = harness.state().editor.held().notes;
        assert_eq!(ids.len(), if every { 2 } else { 1 });
        let was = pitches(&harness, &ids);
        let range = held_bars(&harness);
        for (key, modifiers, steps) in [
            (Key::ArrowUp, ALT, 1),
            (Key::ArrowDown, ALT, -1),
            (Key::ArrowUp, ALT_SHIFT, 7),
            (Key::ArrowDown, ALT_SHIFT, -7),
        ] {
            let number = |(step, octave): (Step, i8)| 7 * i32::from(octave) + step as i32;
            let before = pitches(&harness, &ids);
            strike(&mut harness, key, modifiers);
            let moved: Vec<i32> = pitches(&harness, &ids)
                .into_iter()
                .zip(before)
                .map(|(after, before)| number(after) - number(before))
                .collect();
            assert_eq!(moved, vec![steps; ids.len()], "{key:?} with {modifiers:?}");
            assert_eq!(held_bars(&harness), range);
        }
        assert_eq!(pitches(&harness, &ids), was);
        assert_eq!(lines(&harness).0, systems);
    }
}

#[test]
fn nothing_selected_leaves_every_key_without_effect() {
    let Some(mut harness) = window(4) else { return };
    nothing(
        &mut harness,
        &[
            (Key::ArrowUp, NONE),
            (Key::ArrowDown, NONE),
            (Key::ArrowUp, ALT),
            (Key::ArrowDown, ALT),
            (Key::ArrowUp, ALT_SHIFT),
            (Key::ArrowDown, ALT_SHIFT),
        ],
    );
    nothing(&mut harness, &ENTERS);
    nothing(&mut harness, &OLD);
    assert!(picked(&harness).is_empty());
    assert!(!harness.state().editor.doc().session().can_undo());
}

#[test]
fn bars_that_do_not_fit_are_refused_with_a_message() {
    let Some(mut harness) = window(40) else {
        return;
    };
    let (systems, _) = lines(&harness);
    // The whole second system, which is too much for the first to take.
    select_bar(&mut harness, systems[2] - 1, false);
    let before = revision(&harness);
    strike(&mut harness, Key::ArrowUp, NONE);
    assert_eq!(
        harness.state().editor.status(),
        trf(Msg::StatusBarsNoRoom, &[("number", "1")])
    );
    assert_eq!(revision(&harness), before);
    assert_eq!(lines(&harness).0, systems);
    assert!(harness.state().editor.holds_bars());
}

#[test]
fn a_focused_text_field_keeps_up_alt_up_and_enter() {
    let Some(mut harness) = window(40) else {
        return;
    };
    notes(&mut harness);
    let keys = [
        (Key::ArrowUp, NONE),
        (Key::ArrowUp, ALT),
        (Key::Enter, NONE),
    ];

    // A syllable being typed under a note. Only Alt+Up would change the note:
    // the field moves the selection itself, and Enter does nothing to notes.
    let (low, _, _) = entered(&harness);
    strike(&mut harness, Key::ArrowUp, NONE);
    assert_eq!(picked(&harness), [low]);
    strike(&mut harness, Key::V, NONE);
    assert!(harness.ctx.text_edit_focused(), "the field is open");
    let was = pitches(&harness, &[low]);
    strike(&mut harness, Key::ArrowUp, ALT);
    assert_eq!(pitches(&harness, &[low]), was);
    strike(&mut harness, Key::Escape, NONE);

    // The name of a part in the panel of instruments, with the bar selected
    // that every one of the keys would change: it starts the second system and
    // holds notes.
    let (systems, _) = lines(&harness);
    select_bar(&mut harness, systems[1], false);
    perform(&mut harness, Action::Rest);
    let range = held_bars(&harness);
    let ids = harness.state().editor.held().notes;
    let was = (revision(&harness), lines(&harness), pitches(&harness, &ids));
    perform(&mut harness, Action::Instruments);
    let name = trf(Msg::PartsName, &[("part", "Piano")]);
    for (key, modifiers) in keys {
        harness
            .get_by_role_and_label(Role::TextInput, &name)
            .click();
        harness.run();
        assert!(harness.ctx.text_edit_focused());
        strike(&mut harness, key, modifiers);
        let is = (revision(&harness), lines(&harness), pitches(&harness, &ids));
        assert_eq!(is, was, "{key:?} with {modifiers:?}");
        assert_eq!(held_bars(&harness), range);
    }
}

#[test]
fn enter_on_a_focused_button_presses_it() {
    let Some(mut harness) = window(4) else { return };
    select_bar(&mut harness, 2, false);
    let before = (revision(&harness), harness.state().editor.percent());
    harness.get_by_label(tr(Msg::BarZoomIn)).focus();
    harness.run();
    strike(&mut harness, Key::Enter, NONE);
    assert!(harness.state().editor.percent() > before.1, "it zoomed");
    assert_eq!(revision(&harness), before.0);
}

#[test]
fn the_enter_that_answered_a_dialog_is_no_break() {
    let Some(mut harness) = window(4) else { return };
    select_bar(&mut harness, 2, false);
    perform(&mut harness, Action::TimeSignature);
    let before = revision(&harness);
    harness.event(event(Key::Enter, NONE, false));
    harness.run();
    // Held on after the dialog has gone: egui marks a press of a key that is
    // still down as a repeat.
    for _ in 0..3 {
        harness.event(event(Key::Enter, NONE, true));
        harness.run();
    }
    assert!(harness.state().editor.holds_bars());
    assert_eq!(revision(&harness), before);
    // Let go, a fresh press is one.
    strike(&mut harness, Key::Enter, NONE);
    strike(&mut harness, Key::Enter, NONE);
    assert!(lines(&harness).0.contains(&2));
}
