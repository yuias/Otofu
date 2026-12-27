//! The tool palette and entering notes with it, driven through the window as a
//! user would.
#![cfg(feature = "musicxml")]

mod reference;
mod ui_font;

use std::{collections::HashMap, path::Path};

use eframe::{
    Storage,
    egui::{self, Event, Key, Modifiers, PointerButton, Pos2, Theme, accesskit::Role, vec2},
};
use egui_kittest::{Harness, SnapshotResults, kittest::Queryable};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    doc::Doc,
    editor::Editor,
    i18n::{Locale, Msg, tr, trf},
    prefs::{Dock, Prefs},
    style,
};
use otofu_drawlist::Point;
use otofu_engrave::layout::MarkRole;
use otofu_engrave::place::Spot;
use otofu_engrave::staffpos::MIDDLE_POSITION;
use otofu_model::{Beats, Chord, Duration, Event as Written, Grace, Id, NoteValue, Pitch, Step};
use otofu_session::{EntryMode, KeyEvent, NewDocument, Reading};
use reference::HarnessExt;

/// The size the web editor's reference screenshots were taken at.
const WINDOW: egui::Vec2 = vec2(1280.0, 800.0);

fn fonts() -> Option<Fonts> {
    match Fonts::load() {
        Ok(fonts) if ui_font::ui_font().is_some() => Some(fonts),
        _ => {
            eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
            None
        }
    }
}

fn harness(
    theme: Theme,
    _fonts: &Fonts,
    prefs: Prefs,
    open: impl FnOnce(&mut App),
) -> Harness<'static, App> {
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    let app_fonts = Fonts::load().expect("the fonts loaded above");
    Locale::En.set();
    let mut harness = Harness::builder()
        .with_size(WINDOW)
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let mut app = App::new(app_fonts, prefs);
            open(&mut app);
            app
        });
    harness.run();
    harness
}

/// A blank score, which is all rests, for entering notes into.
fn blank(theme: Theme, fonts: &Fonts) -> Harness<'static, App> {
    let doc = Doc::new_blank(&NewDocument::default(), &Fonts::load().unwrap());
    harness(theme, fonts, Prefs::default(), move |app| {
        app.editor = Editor::new(doc);
    })
}

/// The window's score of two staves, as the web's reference screenshot has it.
fn piano(theme: Theme, fonts: &Fonts, prefs: Prefs) -> Harness<'static, App> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/piano_two_staves.musicxml");
    harness(theme, fonts, prefs, |app| app.open_path(&path).unwrap())
}

/// Where a point of the page, in staff spaces, is on the screen.
fn screen(harness: &Harness<'_, App>, point: Point) -> Pos2 {
    let sheet = harness.state().page.sheet().expect("the page was drawn");
    sheet.min + vec2(point.x, point.y) * harness.state().editor.zoom()
}

/// A spot in the second measure of the first staff, `down` staff spaces below
/// its top line.
fn on_staff(harness: &Harness<'_, App>, down: f32) -> Point {
    let session = harness.state().editor.doc().session();
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[1];
    Point::new((bar.left + bar.right) / 2.0, staff.top + down)
}

fn press(harness: &Harness<'_, App>, at: Pos2, pressed: bool) {
    press_with(harness, at, pressed, Modifiers::NONE);
}

fn press_with(harness: &Harness<'_, App>, at: Pos2, pressed: bool, modifiers: Modifiers) {
    harness.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    });
}

fn click(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.event(Event::PointerMoved(at));
    harness.run();
    press(harness, at, true);
    harness.run();
    press(harness, at, false);
    harness.run();
}

fn key(harness: &mut Harness<'_, App>, key: Key) {
    harness.key_press(key);
    harness.run();
}

/// The control named `label`. A tooltip of the same name can be showing too,
/// so the role tells them apart.
fn control<'a>(harness: &'a Harness<'_, App>, label: &'a str) -> egui_kittest::Node<'a> {
    harness.get_by_role_and_label(Role::Button, label)
}

fn centre_of(harness: &Harness<'_, App>, label: &str) -> Pos2 {
    control(harness, label).rect().center()
}

/// The chord the first selected note belongs to, as the session reads it.
fn selected_chord(harness: &Harness<'_, App>) -> Option<Reading> {
    let editor = &harness.state().editor;
    let note = editor.picks().first()?.source.id;
    match editor.doc().session().read(note)? {
        Reading::Note {
            chord: Some(chord), ..
        } => editor.doc().session().read(chord),
        _ => None,
    }
}

#[test]
fn a_click_in_entry_mode_enters_the_chosen_value() {
    let Some(fonts) = fonts() else { return };
    let mut harness = blank(Theme::Light, &fonts);
    let before = harness.state().editor.doc().session().score().clone();

    key(&mut harness, Key::E);
    assert!(harness.state().editor.entering());
    // While entering, a digit chooses the value instead of editing the
    // selection.
    key(&mut harness, Key::Num8);
    assert_eq!(harness.state().editor.value(), NoteValue::Eighth);
    harness.get_by_label("Entering \u{b7} Eighth note \u{b7} voice Auto \u{b7} Insert");
    assert_eq!(harness.state().editor.doc().session().score(), &before);

    let at = screen(&harness, on_staff(&harness, 2.0));
    click(&mut harness, at);
    assert_ne!(harness.state().editor.doc().session().score(), &before);
    assert_eq!(
        selected_chord(&harness),
        Some(Reading::Chord {
            duration: Duration::new(NoteValue::Eighth),
            stem: otofu_model::StemDirection::Automatic,
        })
    );
    harness.get_by_label_contains("Eighth note at");

    // The palette's own value button chooses the value too.
    control(&harness, "Quarter note").click();
    harness.run();
    assert_eq!(harness.state().editor.value(), NoteValue::Quarter);

    // Escape leaves the mode, and a digit then revalues what is selected.
    key(&mut harness, Key::Escape);
    assert!(!harness.state().editor.entering());
    key(&mut harness, Key::Num2);
    assert_eq!(
        selected_chord(&harness),
        Some(Reading::Chord {
            duration: Duration::new(NoteValue::Half),
            stem: otofu_model::StemDirection::Automatic,
        })
    );
}

#[test]
fn the_rest_button_makes_clicks_enter_rests() {
    let Some(fonts) = fonts() else { return };
    let mut harness = four_quarters(&fonts);
    let name = tr(Msg::ToolRest);
    control(&harness, tr(Msg::PaletteCollapse)).click();
    harness.run();
    key(&mut harness, Key::E);
    assert!(
        harness.query_by_label(name).is_none(),
        "folded and off, it is not shown"
    );
    control(&harness, tr(Msg::PaletteExpand)).click();
    harness.run();
    let before = serde_json::to_string(harness.state().editor.doc().session().score()).unwrap();

    control(&harness, name).click();
    harness.run();
    assert!(harness.state().editor.rests());
    harness.get_by_label("Entering \u{b7} Quarter rest \u{b7} voice Auto \u{b7} Insert");

    let at = second_quarter(&harness);
    click(&mut harness, at);
    let editor = &harness.state().editor;
    let [pick] = editor.picks() else {
        panic!("one rest was entered and selected")
    };
    assert_eq!(pick.role, MarkRole::Rest);
    let Written::Rest(rest) = &events(editor, 0)[1] else {
        panic!("a rest went in where the second quarter was")
    };
    assert_eq!(rest.id, pick.source.id);
    assert_eq!(rest.duration, Duration::new(NoteValue::Quarter));
    assert!(editor.status().starts_with("Quarter rest at 1/4"));
    assert!(harness.state_mut().editor.take_heard().is_empty());
    harness.state_mut().editor.perform(Action::Undo);
    harness.run();
    let now = serde_json::to_string(harness.state().editor.doc().session().score()).unwrap();
    assert_eq!(now, before);

    // Shift-click still adds a note to the chord, a space above its note.
    let at = second_quarter(&harness) - vec2(0.0, harness.state().editor.zoom() * 2.0);
    harness.event(Event::ModifiersChanged(Modifiers::SHIFT));
    harness.event(Event::PointerMoved(at));
    harness.run();
    press_with(&harness, at, true, Modifiers::SHIFT);
    harness.run();
    press_with(&harness, at, false, Modifiers::SHIFT);
    harness.event(Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
    assert!(matches!(
        &events(&harness.state().editor, 0)[1],
        Written::Chord(chord) if chord.notes.len() == 2
    ));

    // Folded and on, it stays to be seen and switched off, after which a click
    // enters a note again.
    control(&harness, tr(Msg::PaletteCollapse)).click();
    harness.run();
    control(&harness, name).click();
    harness.run();
    assert!(!harness.state().editor.rests());
    assert!(harness.query_by_label(name).is_none());
    let at = screen(&harness, on_staff(&harness, 2.0));
    click(&mut harness, at);
    assert_eq!(harness.state().editor.picks()[0].role, MarkRole::Notehead);
}

#[test]
fn the_rest_button_goes_off_with_entry() {
    let Some(fonts) = fonts() else { return };
    let mut harness = blank(Theme::Light, &fonts);
    let name = tr(Msg::ToolRest);
    // Selecting has no click to enter with.
    control(&harness, name).click();
    harness.run();
    assert!(!harness.state().editor.rests());

    for leave in [None, Some(tr(Msg::ToolSelect))] {
        key(&mut harness, Key::E);
        assert!(!harness.state().editor.rests());
        control(&harness, name).click();
        harness.run();
        assert!(harness.state().editor.rests());
        // Asking for the mode that is on leaves it alone.
        key(&mut harness, Key::E);
        assert!(harness.state().editor.rests());
        match leave {
            None => key(&mut harness, Key::Escape),
            Some(tool) => {
                control(&harness, tool).click();
                harness.run();
            }
        }
        assert!(!harness.state().editor.entering());
        assert!(!harness.state().editor.rests());
    }
}

/// A blank score whose first bar holds four quarter notes and whose second is
/// a whole rest.
fn four_quarters(fonts: &Fonts) -> Harness<'static, App> {
    let mut doc = Doc::new_blank(&NewDocument::default(), fonts);
    for beat in 0..4 {
        let onset = Beats::new(beat, 4);
        let spot = Spot {
            part: 0,
            staff: 0,
            measure: 0,
            position: MIDDLE_POSITION,
            before: onset,
            after: onset + Beats::new(1, 4),
            across: 0.0,
        };
        let quarter = Written::Chord(Chord::single(
            Pitch::new(Step::C, 0, 4),
            Duration::new(NoteValue::Quarter),
        ));
        let entry = doc
            .session()
            .entry(spot, None, quarter, EntryMode::Overwrite)
            .expect("the bar takes the quarter");
        doc.session_mut()
            .apply(entry.commands)
            .expect("the bar takes the quarter");
    }
    harness(Theme::Light, fonts, Prefs::default(), move |app| {
        app.editor = Editor::new(doc);
    })
}

fn events(editor: &Editor, measure: usize) -> &[Written] {
    &editor.doc().session().score().parts[0].staves[0].measures[measure].voices[0].events
}

/// Where the notehead of the second quarter of the first bar is on the screen.
fn second_quarter(harness: &Harness<'_, App>) -> Pos2 {
    let editor = &harness.state().editor;
    let Written::Chord(chord) = &events(editor, 0)[1] else {
        panic!("the second event of the bar is a quarter")
    };
    let (_, rect) = editor
        .doc()
        .session()
        .drawn_at(chord.notes[0].id)
        .expect("the note is drawn");
    screen(
        harness,
        Point::new(
            (rect.left + rect.right) / 2.0,
            (rect.top + rect.bottom) / 2.0,
        ),
    )
}

/// The graces of each chord of the first bar, in order.
fn graces(editor: &Editor) -> Vec<&[Grace]> {
    events(editor, 0)
        .iter()
        .filter_map(|event| match event {
            Written::Chord(chord) => Some(chord.graces.as_slice()),
            Written::Rest(_) => None,
        })
        .collect()
}

/// The box of the head of a note or grace note, in staff spaces.
fn head_of(harness: &Harness<'_, App>, id: Id) -> otofu_drawlist::Rect {
    let session = harness.state().editor.doc().session();
    session
        .within(0, otofu_drawlist::Rect::new(0.0, 0.0, 200.0, 200.0))
        .into_iter()
        .find(|target| target.source.id == id && target.role == MarkRole::Notehead)
        .expect("the note is drawn")
        .rect
}

/// A point just left of the head of the `index`th quarter of the first bar,
/// `down` staff spaces below the top line of the first staff.
fn before_quarter(harness: &Harness<'_, App>, index: usize, down: f32) -> Pos2 {
    let editor = &harness.state().editor;
    let Written::Chord(chord) = &events(editor, 0)[index] else {
        panic!("the event is a chord")
    };
    let head = head_of(harness, chord.notes[0].id);
    let top = editor.doc().session().layout().pages[0].systems[0].staves[0].top;
    screen(harness, Point::new(head.left - 0.5, top + down))
}

fn click_with(harness: &mut Harness<'_, App>, at: Pos2, modifiers: Modifiers) {
    harness.event(Event::ModifiersChanged(modifiers));
    harness.event(Event::PointerMoved(at));
    harness.run();
    press_with(harness, at, true, modifiers);
    harness.run();
    press_with(harness, at, false, modifiers);
    harness.event(Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
}

fn switch_on(harness: &mut Harness<'_, App>, label: &str) {
    control(harness, label).click();
    harness.run();
}

fn written_score(harness: &Harness<'_, App>) -> String {
    serde_json::to_string(harness.state().editor.doc().session().score()).unwrap()
}

#[test]
fn grace_button_enters_before_a_written_note() {
    let Some(fonts) = fonts() else { return };
    let mut harness = four_quarters(&fonts);
    let name = tr(Msg::ToolGrace);
    key(&mut harness, Key::E);
    let before = written_score(&harness);
    switch_on(&mut harness, name);
    assert!(harness.state().editor.gracing());
    assert_eq!(harness.state().editor.value(), NoteValue::Eighth);

    let at = before_quarter(&harness, 1, 1.0);
    click(&mut harness, at);
    let editor = &harness.state().editor;
    assert_eq!(events(editor, 0).len(), 4, "a grace note takes no time");
    let [first, second, third, fourth] = graces(editor)[..] else {
        panic!("the four quarters stand")
    };
    assert!(first.is_empty() && third.is_empty() && fourth.is_empty());
    let [grace] = second else {
        panic!("one grace note went in before the second quarter")
    };
    assert_eq!((grace.value, grace.slash), (NoteValue::Eighth, true));
    let added = grace.notes[0].id;
    let [pick] = editor.picks() else {
        panic!("the grace note is selected")
    };
    assert_eq!((pick.source.id, pick.role), (added, MarkRole::Notehead));
    assert!(editor.status().starts_with(tr(Msg::RoleGraceNote)));

    // The caret stands after the note led to.
    let editor = &harness.state().editor;
    let heads: Vec<_> = events(editor, 0)[1..3]
        .iter()
        .map(|event| match event {
            Written::Chord(chord) => head_of(&harness, chord.notes[0].id),
            Written::Rest(_) => panic!("the bar holds quarters"),
        })
        .collect();
    let caret = editor.caret_line().expect("entering").x;
    assert!(
        heads[0].right <= caret && caret <= heads[1].left,
        "the caret is not after the second quarter"
    );

    // A grace note takes a sign, but no dot and no rest.
    assert!(editor.held().chords.is_empty(), "so the dot is disabled");
    let hints: Vec<_> = editor.hints(false).iter().map(|hint| hint.label).collect();
    assert!(hints.contains(&tr(Msg::HintDelete)));
    assert!(!hints.contains(&tr(Msg::HintRest)));
    assert!(!hints.contains(&tr(Msg::HintClickOverwrite)));
    let entered = written_score(&harness);
    key(&mut harness, Key::Period);
    key(&mut harness, Key::R);
    assert_eq!(written_score(&harness), entered);
    harness.state_mut().editor.perform(Action::Sharp);
    harness.run();
    assert_ne!(written_score(&harness), entered);
    for _ in 0..2 {
        harness.state_mut().editor.perform(Action::Undo);
        harness.run();
    }
    assert_eq!(written_score(&harness), before);

    // Off, the palette is back at the quarter.
    switch_on(&mut harness, name);
    assert!(!harness.state().editor.gracing());
    assert_eq!(harness.state().editor.value(), NoteValue::Quarter);
    harness.get_by_label("Entering \u{b7} Quarter note \u{b7} voice Auto \u{b7} Insert");
}

#[test]
fn grace_button_makes_a_run_click_by_click() {
    let Some(fonts) = fonts() else { return };
    let mut harness = four_quarters(&fonts);
    key(&mut harness, Key::E);
    switch_on(&mut harness, tr(Msg::ToolGrace));
    // Each click right of the graces before it, and left of the note.
    let mut added = Vec::new();
    for (step, down) in [2.0, 1.5, 1.0].into_iter().enumerate() {
        let at = before_quarter(&harness, 1, down);
        // Alt, for the other entry mode, means nothing to a grace note.
        let modifiers = if step == 1 {
            Modifiers::ALT
        } else {
            Modifiers::NONE
        };
        click_with(&mut harness, at, modifiers);
        added.push(harness.state().editor.picks()[0].source.id);
    }
    let run = graces(&harness.state().editor)[1];
    assert_eq!(
        run.iter()
            .map(|grace| grace.notes[0].id)
            .collect::<Vec<_>>(),
        added
    );
    assert!(run.iter().all(|grace| !grace.slash));
    assert_eq!(events(&harness.state().editor, 0).len(), 4);
}

#[test]
fn grace_click_without_a_note_says_why() {
    let Some(fonts) = fonts() else { return };
    let mut harness = blank(Theme::Light, &fonts);
    let before = written_score(&harness);
    key(&mut harness, Key::E);
    switch_on(&mut harness, tr(Msg::ToolGrace));

    let at = screen(&harness, on_staff(&harness, 2.0));
    click(&mut harness, at);
    harness.get_by_label(tr(Msg::StatusGraceNoNote));
    // Far below the last staff of the page.
    let at = screen(&harness, on_staff(&harness, 30.0));
    click(&mut harness, at);
    harness.get_by_label(tr(Msg::StatusNothing));
    assert_eq!(written_score(&harness), before);
    assert!(!harness.state().editor.doc().unsaved());
}

#[test]
fn grace_button_has_a_value_of_its_own() {
    let Some(fonts) = fonts() else { return };
    let mut harness = four_quarters(&fonts);
    let name = tr(Msg::ToolGrace);
    key(&mut harness, Key::E);
    key(&mut harness, Key::Num2);
    switch_on(&mut harness, name);
    assert_eq!(harness.state().editor.value(), NoteValue::Eighth);
    harness.get_by_label("Entering \u{b7} Eighth note (grace) \u{b7} voice Auto \u{b7} Insert");

    key(&mut harness, Key::Num6);
    assert_eq!(harness.state().editor.value(), NoteValue::Sixteenth);
    harness.get_by_label("Entering \u{b7} Sixteenth note (grace) \u{b7} voice Auto \u{b7} Insert");
    let at = before_quarter(&harness, 1, 1.0);
    click(&mut harness, at);
    assert_eq!(
        graces(&harness.state().editor)[1][0].value,
        NoteValue::Sixteenth
    );
    // With that grace note selected, a digit still only chooses what the next
    // click puts in.
    key(&mut harness, Key::Num3);
    assert_eq!(harness.state().editor.value(), NoteValue::ThirtySecond);
    assert_eq!(
        graces(&harness.state().editor)[1][0].value,
        NoteValue::Sixteenth
    );
    key(&mut harness, Key::Num6);

    switch_on(&mut harness, name);
    assert_eq!(harness.state().editor.value(), NoteValue::Half);
    // Kept for the next time, and the palette's own buttons choose it too.
    switch_on(&mut harness, name);
    assert_eq!(harness.state().editor.value(), NoteValue::Sixteenth);
    control(&harness, "Thirty-second note").click();
    harness.run();
    assert_eq!(harness.state().editor.value(), NoteValue::ThirtySecond);

    // Keys enter full-size notes and rests of the value shown.
    control(&harness, "Quarter note").click();
    harness.run();
    let editor = &mut harness.state_mut().editor;
    editor.key(KeyEvent::Down(60), true);
    editor.key(KeyEvent::Up(60), true);
    assert!(editor.status().starts_with("Quarter note at 1/2"));
    harness.run();
    assert!(graces(&harness.state().editor)[2].is_empty());
    key(&mut harness, Key::Num0);
    assert!(
        harness
            .state()
            .editor
            .status()
            .starts_with("Quarter rest at")
    );

    key(&mut harness, Key::Escape);
    assert_eq!(harness.state().editor.value(), NoteValue::Half);
}

#[test]
fn grace_button_and_rest_button_exclude_each_other() {
    let Some(fonts) = fonts() else { return };
    let mut harness = blank(Theme::Light, &fonts);
    let (grace, rest) = (tr(Msg::ToolGrace), tr(Msg::ToolRest));
    let state = |harness: &Harness<'_, App>| {
        let editor = &harness.state().editor;
        (editor.gracing(), editor.rests(), editor.value())
    };
    let alternate = |harness: &Harness<'_, App>| {
        let hints = harness.state().editor.hints(false);
        hints.iter().any(|h| h.label == tr(Msg::HintClickOverwrite))
    };
    key(&mut harness, Key::E);
    // Side by side in the row the rest button had.
    let (left, right) = (
        control(&harness, rest).rect(),
        control(&harness, grace).rect(),
    );
    assert_eq!(left.top(), right.top());
    assert!(left.right() < right.left());

    switch_on(&mut harness, rest);
    switch_on(&mut harness, grace);
    assert_eq!(state(&harness), (true, false, NoteValue::Eighth));
    assert!(!alternate(&harness));
    switch_on(&mut harness, rest);
    assert_eq!(state(&harness), (false, true, NoteValue::Quarter));
    assert!(alternate(&harness));
    harness.get_by_label("Entering \u{b7} Quarter rest \u{b7} voice Auto \u{b7} Insert");
    switch_on(&mut harness, rest);
    assert_eq!(state(&harness), (false, false, NoteValue::Quarter));
}

#[test]
fn grace_button_goes_off_with_entry() {
    let Some(fonts) = fonts() else { return };
    let mut harness = blank(Theme::Light, &fonts);
    let name = tr(Msg::ToolGrace);
    // Selecting has no click to enter with.
    control(&harness, name).click();
    harness.run();
    assert!(!harness.state().editor.gracing());

    for leave in [None, Some(tr(Msg::ToolSelect))] {
        key(&mut harness, Key::E);
        assert!(!harness.state().editor.gracing());
        switch_on(&mut harness, name);
        assert!(harness.state().editor.gracing());
        // Asking for the mode that is on leaves it alone.
        key(&mut harness, Key::E);
        assert!(harness.state().editor.gracing());
        match leave {
            None => key(&mut harness, Key::Escape),
            Some(tool) => switch_on(&mut harness, tool),
        }
        assert!(!harness.state().editor.entering());
        assert!(!harness.state().editor.gracing());
        assert_eq!(harness.state().editor.value(), NoteValue::Quarter);
    }
}

#[test]
fn grace_button_shows_folded_only_while_on() {
    let Some(fonts) = fonts() else { return };
    let mut harness = blank(Theme::Light, &fonts);
    let (grace, rest) = (tr(Msg::ToolGrace), tr(Msg::ToolRest));
    switch_on(&mut harness, tr(Msg::PaletteCollapse));
    key(&mut harness, Key::E);
    assert!(harness.query_by_label(grace).is_none());
    assert!(harness.query_by_label(rest).is_none());

    switch_on(&mut harness, tr(Msg::PaletteExpand));
    switch_on(&mut harness, grace);
    switch_on(&mut harness, tr(Msg::PaletteCollapse));
    assert!(harness.query_by_label(rest).is_none());
    // Alone it takes the whole row, and the value shown is its own.
    let row = control(&harness, "Eighth note").rect().width();
    assert_eq!(control(&harness, grace).rect().width(), row);

    switch_on(&mut harness, grace);
    assert!(!harness.state().editor.gracing());
    assert!(harness.query_by_label(grace).is_none());
    control(&harness, "Quarter note");
}

#[test]
fn grace_shift_click_makes_a_chord() {
    let Some(fonts) = fonts() else { return };
    let mut harness = four_quarters(&fonts);
    key(&mut harness, Key::E);
    switch_on(&mut harness, tr(Msg::ToolGrace));
    // No grace note in the bar to join yet.
    let at = before_quarter(&harness, 1, 1.0);
    click_with(&mut harness, at, Modifiers::SHIFT);
    harness.get_by_label(tr(Msg::StatusGraceNoNote));

    click(&mut harness, at);
    let first = graces(&harness.state().editor)[1][0].notes[0].id;
    let head = head_of(&harness, first);
    let across = (head.left + head.right) / 2.0;
    let line = (head.top + head.bottom) / 2.0;

    // The line the grace note is on already.
    let at = screen(&harness, Point::new(across, line));
    click_with(&mut harness, at, Modifiers::SHIFT);
    harness.get_by_label(tr(Msg::StatusRefused));

    // Given to the editor itself: the window takes what is to be heard with
    // each frame.
    let editor = &mut harness.state_mut().editor;
    editor.click(Point::new(across, line + 1.0), true, false);
    let added = editor.picks()[0].source.id;
    assert_eq!(editor.take_heard(), vec![added]);
    harness.run();
    let editor = &harness.state().editor;
    let [grace] = graces(editor)[1] else {
        panic!("still one grace note, now a chord")
    };
    assert_eq!(grace.notes.len(), 2);
    assert_ne!(added, first);
    assert!(grace.notes.iter().any(|note| note.id == added));
}

#[test]
fn grace_button_leaves_a_waiting_note_waiting() {
    let Some(fonts) = fonts() else { return };
    let mut harness = blank(Theme::Light, &fonts);
    key(&mut harness, Key::E);
    let at = screen(&harness, on_staff(&harness, 2.0));
    click(&mut harness, at);
    harness.state_mut().editor.perform(Action::Grace);
    harness.run();
    let caret = |harness: &Harness<'_, App>| harness.state().editor.caret_line().unwrap().x;
    let at_the_note = caret(&harness);
    switch_on(&mut harness, tr(Msg::ToolGrace));
    assert_eq!(caret(&harness), at_the_note);

    let editor = &mut harness.state_mut().editor;
    editor.key(KeyEvent::Down(62), true);
    editor.key(KeyEvent::Up(62), true);
    harness.run();
    let editor = &harness.state().editor;
    let main = events(editor, 1)
        .iter()
        .find_map(|event| match event {
            Written::Chord(chord) => Some(chord),
            Written::Rest(_) => None,
        })
        .expect("the key went in where the note waited");
    assert_eq!(main.duration, Duration::new(NoteValue::Eighth));
    assert_eq!(main.graces.len(), 1);
}

#[test]
fn grace_click_beside_a_waiting_note() {
    let Some(fonts) = fonts() else { return };
    let mut harness = blank(Theme::Light, &fonts);
    key(&mut harness, Key::E);
    let at = screen(&harness, on_staff(&harness, 2.0));
    click(&mut harness, at);
    harness.state_mut().editor.perform(Action::Grace);
    harness.run();
    let note = harness.state().editor.picks()[0].source.id;
    let caret = |harness: &Harness<'_, App>| harness.state().editor.caret_line().unwrap().x;
    let waiting = caret(&harness);
    switch_on(&mut harness, tr(Msg::ToolGrace));
    let head = head_of(&harness, note);

    // Nothing is right of it to lead to, and it goes on waiting.
    let before = written_score(&harness);
    let at = screen(&harness, Point::new(head.right + 2.0, head.top));
    click(&mut harness, at);
    harness.get_by_label(tr(Msg::StatusGraceNoNote));
    assert_eq!(written_score(&harness), before);
    assert_eq!(caret(&harness), waiting);

    // Left of it, it is a note as any other: it gets a grace note and waits
    // no more.
    let at = screen(&harness, Point::new(head.left - 0.5, head.top));
    click(&mut harness, at);
    let editor = &harness.state().editor;
    let main = events(editor, 1)
        .iter()
        .find_map(|event| match event {
            Written::Chord(chord) => Some(chord),
            Written::Rest(_) => None,
        })
        .expect("the waiting note stands");
    assert_eq!(main.notes[0].id, note);
    assert_eq!(main.duration, Duration::new(NoteValue::Quarter));
    assert_eq!(main.graces.len(), 1);
    let main = head_of(&harness, note);
    assert!(editor.caret_line().unwrap().x >= main.right);
}

#[test]
fn a_refused_click_says_so() {
    let Some(fonts) = fonts() else { return };
    let mut harness = four_quarters(&fonts);
    let before = harness.state().editor.doc().session().score().clone();
    key(&mut harness, Key::E);
    key(&mut harness, Key::I);
    key(&mut harness, Key::Num1);
    assert_eq!(harness.state().editor.mode(), EntryMode::Overwrite);

    // A whole note written over the second quarter would run past the bar.
    let at = second_quarter(&harness);
    click(&mut harness, at);
    assert_eq!(harness.state().editor.doc().session().score(), &before);
    harness.get_by_label(tr(Msg::StatusRefused));
}

#[test]
fn entry_inserts_by_default_and_i_switches_to_overwrite() {
    let Some(fonts) = fonts() else { return };
    let mut harness = blank(Theme::Light, &fonts);
    assert_eq!(harness.state().editor.mode(), EntryMode::Insert);

    // Selecting has no mode to switch.
    key(&mut harness, Key::I);
    assert_eq!(harness.state().editor.mode(), EntryMode::Insert);

    key(&mut harness, Key::E);
    assert!(harness.state().editor.status().ends_with("\u{b7} Insert"));
    key(&mut harness, Key::I);
    assert_eq!(harness.state().editor.mode(), EntryMode::Overwrite);
    assert!(
        harness
            .state()
            .editor
            .status()
            .ends_with("\u{b7} Overwrite")
    );
    key(&mut harness, Key::I);
    assert!(harness.state().editor.status().ends_with("\u{b7} Insert"));
}

#[test]
fn the_palette_switches_between_insert_and_overwrite() {
    let Some(fonts) = fonts() else { return };
    let mut harness = blank(Theme::Light, &fonts);

    // Selecting has no click to enter with, so the pair does nothing yet.
    control(&harness, tr(Msg::EntryOverwrite)).click();
    harness.run();
    assert_eq!(harness.state().editor.mode(), EntryMode::Insert);

    key(&mut harness, Key::E);
    control(&harness, tr(Msg::EntryOverwrite)).click();
    harness.run();
    assert_eq!(harness.state().editor.mode(), EntryMode::Overwrite);
    assert!(
        harness
            .state()
            .editor
            .status()
            .ends_with("\u{b7} Overwrite")
    );

    // The one that is on stays on when pressed again.
    control(&harness, tr(Msg::EntryOverwrite)).click();
    harness.run();
    assert_eq!(harness.state().editor.mode(), EntryMode::Overwrite);

    control(&harness, tr(Msg::EntryInsert)).click();
    harness.run();
    assert_eq!(harness.state().editor.mode(), EntryMode::Insert);
}

#[test]
fn an_option_click_uses_the_other_mode_once() {
    let Some(fonts) = fonts() else { return };
    let mut harness = four_quarters(&fonts);
    key(&mut harness, Key::E);
    let rest = events(&harness.state().editor, 1).to_vec();
    assert!(matches!(rest.as_slice(), [Written::Rest(_)]));

    // Overwriting the second quarter leaves the next bar alone.
    let at = second_quarter(&harness);
    harness.event(Event::ModifiersChanged(Modifiers::ALT));
    harness.event(Event::PointerMoved(at));
    harness.run();
    press_with(&harness, at, true, Modifiers::ALT);
    harness.run();
    press_with(&harness, at, false, Modifiers::ALT);
    harness.event(Event::ModifiersChanged(Modifiers::NONE));
    harness.run();
    let editor = &harness.state().editor;
    assert_eq!(editor.mode(), EntryMode::Insert, "the mode did not change");
    assert!(editor.status().ends_with("\u{b7} Overwrite"));
    assert_eq!(events(editor, 0).len(), 4);
    assert_eq!(events(editor, 1), rest.as_slice());

    // The next plain click inserts, which pushes the last quarter over.
    let at = second_quarter(&harness);
    click(&mut harness, at);
    let editor = &harness.state().editor;
    assert!(editor.status().ends_with("\u{b7} Insert"));
    assert_eq!(events(editor, 0).len(), 4);
    assert!(matches!(events(editor, 1).first(), Some(Written::Chord(_))));
}

#[test]
fn the_entered_note_comes_back_selected() {
    let Some(fonts) = fonts() else { return };
    let mut harness = blank(Theme::Light, &fonts);

    control(&harness, tr(Msg::ToolEnter)).click();
    harness.run();
    assert!(harness.state().editor.entering());

    let at = screen(&harness, on_staff(&harness, 2.0));
    click(&mut harness, at);
    let editor = &harness.state().editor;
    let [pick] = editor.picks() else {
        panic!("one note was entered and selected")
    };
    assert_eq!(pick.role, MarkRole::Notehead);
    assert!(matches!(pick.reading, Some(Reading::Note { .. })));
    assert_eq!(editor.selected().len(), 1);
    // The page was drawn again, and the note is on it.
    let page = editor.page().unwrap();
    let whole = otofu_drawlist::Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    assert!(
        editor
            .doc()
            .session()
            .within(0, whole)
            .iter()
            .any(|target| target.source.id == pick.source.id),
        "the page does not draw the new note"
    );

    // One gesture, one undo.
    harness.state_mut().editor.perform(Action::Undo);
    harness.run();
    assert!(harness.state().editor.picks().iter().all(|pick| {
        harness
            .state()
            .editor
            .doc()
            .session()
            .read(pick.source.id)
            .is_none()
    }));
}

#[test]
fn a_press_on_the_palette_reaches_neither_the_page_nor_the_keyboard_focus() {
    let Some(fonts) = fonts() else { return };
    let mut harness = blank(Theme::Light, &fonts);
    let before = harness.state().editor.doc().session().score().clone();
    control(&harness, tr(Msg::ToolEnter)).click();
    harness.run();

    // The padding below the voices is part of the palette, over the page.
    let name = trf(Msg::VoiceNumber, &[("number", "4")]);
    let rect = control(&harness, &name).rect();
    let below = rect.center() + vec2(0.0, rect.height() / 2.0 + 3.0);
    click(&mut harness, below);
    assert_eq!(harness.state().editor.doc().session().score(), &before);

    // A real press on a control, then a key: the key still reaches the score.
    let value = centre_of(&harness, "Half note");
    click(&mut harness, value);
    assert_eq!(harness.state().editor.value(), NoteValue::Half);
    assert!(
        !harness.ctx.egui_wants_keyboard_input(),
        "a control kept the keyboard focus"
    );
    key(&mut harness, Key::Num8);
    assert_eq!(harness.state().editor.value(), NoteValue::Eighth);

    // Voices are chosen while entering.
    let voice = centre_of(&harness, &trf(Msg::VoiceNumber, &[("number", "2")]));
    click(&mut harness, voice);
    assert_eq!(harness.state().editor.voice(), Some(2));
}

#[derive(Default)]
struct Memory(HashMap<String, String>);

impl Storage for Memory {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }

    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_owned(), value);
    }

    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }

    fn flush(&mut self) {}
}

#[test]
fn the_palette_remembers_where_it_was_docked() {
    let Some(fonts) = fonts() else { return };
    let mut harness = blank(Theme::Light, &fonts);
    assert_eq!(harness.state().prefs.palette.dock, None);

    // Dragged to the middle it stays where it was dropped.
    let grip = centre_of(&harness, tr(Msg::PaletteMove));
    harness.event(Event::PointerMoved(grip));
    harness.run();
    press(&harness, grip, true);
    harness.run();
    for step in 1..=10 {
        harness.event(Event::PointerMoved(grip + vec2(40.0 * step as f32, 20.0)));
        harness.run();
    }
    press(&harness, grip + vec2(400.0, 20.0), false);
    harness.run();
    let placed = harness.state().prefs.palette;
    assert_eq!(placed.dock, None);
    assert!(placed.x > 100.0, "the palette did not follow the pointer");

    // Dropped within the snap distance of the right side it docks there.
    let grip = centre_of(&harness, tr(Msg::PaletteMove));
    harness.event(Event::PointerMoved(grip));
    harness.run();
    press(&harness, grip, true);
    harness.run();
    for step in 1..=10 {
        harness.event(Event::PointerMoved(grip + vec2(110.0 * step as f32, 0.0)));
        harness.run();
    }
    press(&harness, grip + vec2(1100.0, 0.0), false);
    harness.run();
    assert_eq!(harness.state().prefs.palette.dock, Some(Dock::Right));

    // And back against the left side.
    let grip = centre_of(&harness, tr(Msg::PaletteMove));
    harness.event(Event::PointerMoved(grip));
    harness.run();
    press(&harness, grip, true);
    harness.run();
    for step in 1..=10 {
        harness.event(Event::PointerMoved(grip - vec2(123.0 * step as f32, 0.0)));
        harness.run();
    }
    press(&harness, grip - vec2(1230.0, 0.0), false);
    harness.run();
    assert_eq!(harness.state().prefs.palette.dock, Some(Dock::Left));
    let left = control(&harness, tr(Msg::PaletteMove)).rect().min.x;
    assert!(left < 12.0, "a docked palette stands against the side");

    // Folding is kept as well, and all of it survives a restart.
    control(&harness, tr(Msg::PaletteCollapse)).click();
    harness.run();
    assert!(harness.state().prefs.palette.collapsed);
    let mut storage = Memory::default();
    harness.state().prefs.save(&mut storage);
    let restored = Prefs::load(Some(&storage));
    assert_eq!(restored.palette.dock, Some(Dock::Left));
    assert!(restored.palette.collapsed);

    let harness = blank_with(Theme::Light, &fonts, restored);
    control(&harness, tr(Msg::PaletteExpand));
    assert!(harness.query_by_label(tr(Msg::VoiceAuto)).is_none());
}

fn blank_with(theme: Theme, fonts: &Fonts, prefs: Prefs) -> Harness<'static, App> {
    harness(theme, fonts, prefs, |_| {})
}

#[test]
fn the_palette_expanded_and_folded() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, light) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        // The web's reference screenshots have a note selected.
        let mut harness = piano(theme, &fonts, Prefs::default());
        let head = harness
            .state()
            .editor
            .doc()
            .session()
            .within(0, otofu_drawlist::Rect::new(0.0, 0.0, 200.0, 200.0))
            .into_iter()
            .find(|target| {
                target.role == MarkRole::Notehead
                    && matches!(
                        harness.state().editor.doc().session().read(target.source.id),
                        Some(Reading::Note {
                            placement: otofu_model::NotePlacement::Pitched(pitch),
                            ..
                        }) if pitch.step == otofu_model::Step::C && pitch.octave == 5
                    )
            })
            .expect("the score has a C5");
        let at = screen(
            &harness,
            Point::new(
                (head.rect.left + head.rect.right) / 2.0,
                (head.rect.top + head.rect.bottom) / 2.0,
            ),
        );
        click(&mut harness, at);
        harness.event(Event::PointerMoved(Pos2::new(900.0, 700.0)));
        harness.run();
        harness.snapshot_or_create(format!("palette_expanded_{light}"));
        results.extend(harness.take_snapshot_results());
        let height = harness.state().palette.size().y;

        // The lengths mode, which starts on the note selected.
        key(&mut harness, Key::M);
        assert!(harness.state().editor.setting_lengths());
        assert_eq!(harness.state().palette.size().y, height, "no taller");
        harness.snapshot_or_create(format!("palette_lengths_{light}"));
        results.extend(harness.take_snapshot_results());
        control(&harness, tr(Msg::PaletteCollapse)).click();
        harness.event(Event::PointerMoved(Pos2::new(900.0, 700.0)));
        harness.run();
        harness.snapshot_or_create(format!("palette_lengths_folded_{light}"));
        results.extend(harness.take_snapshot_results());
        control(&harness, tr(Msg::PaletteExpand)).click();
        harness.run();
        key(&mut harness, Key::Escape);

        control(&harness, tr(Msg::PaletteCollapse)).click();
        harness.event(Event::PointerMoved(Pos2::new(900.0, 700.0)));
        harness.run();
        harness.snapshot_or_create(format!("palette_folded_{light}"));
        results.extend(harness.take_snapshot_results());
    }
}

#[test]
fn a_smaller_window_keeps_the_palette_inside_it() {
    let Some(fonts) = fonts() else { return };
    let placed = Prefs {
        palette: otofu_app::prefs::Placement {
            x: 900.0,
            y: 500.0,
            ..Default::default()
        },
        ..Prefs::default()
    };
    let mut harness = harness(Theme::Light, &fonts, placed, |_| {});
    let inside = |harness: &Harness<'_, App>| {
        let window = egui::Rect::from_min_size(Pos2::ZERO, harness.ctx.content_rect().size());
        let grip = control(harness, tr(Msg::PaletteMove)).rect();
        let palette =
            egui::Rect::from_min_size(grip.min - vec2(9.0, 6.0), harness.state().palette.size());
        window.contains_rect(palette)
    };
    assert!(inside(&harness));

    harness.set_size(vec2(500.0, 760.0));
    harness.run();
    assert!(inside(&harness), "the palette was left outside the window");
    // What was stored is not rewritten by looking at a small window.
    assert_eq!(harness.state().prefs.palette.x, 900.0);

    harness.set_size(WINDOW);
    harness.run();
    let grip = control(&harness, tr(Msg::PaletteMove)).rect();
    assert!(grip.min.x > 800.0, "the palette did not come back");
}
