//! The panel of instruments, through the window's own input path.

mod reference;
mod ui_font;

use std::{
    cell::RefCell,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use eframe::egui::{
    self, Event, ImeEvent, Key, Modifiers, PointerButton, Pos2, Theme, ViewportEvent, ViewportId,
    accesskit::Role, pos2, vec2,
};
use egui_kittest::{
    Harness, SnapshotResults,
    kittest::{NodeT, Queryable},
};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    i18n::{Locale, Msg, tr, trf},
    menu::{Entry, Kind, context},
    prefs::{InstrumentNames, Prefs},
    style,
};
use otofu_document::Document;
use otofu_drawlist::{DrawItem, Point};
use otofu_engrave::EngraveOptions;
use otofu_model::{
    Chord, Duration, Event as Note, Instrument, InstrumentSwitch, Measure, NameLanguage, NoteValue,
    Part, Pitch, Rest, Score, Staff, Step, Voice,
};
use otofu_session::{NewDocument, View};
use reference::HarnessExt;

const WINDOW: egui::Vec2 = vec2(1280.0, 800.0);
const THEMES: [(Theme, &str); 2] = [(Theme::Light, "light"), (Theme::Dark, "dark")];

/// A part of one staff of four bars; the first holds four quarter notes.
fn part(instrument: Instrument) -> Part {
    let mut notes = Voice::new(1);
    notes.events = (0..4)
        .map(|_| {
            Note::Chord(Chord::single(
                Pitch::new(Step::C, 0, 5),
                Duration::new(NoteValue::Quarter),
            ))
        })
        .collect();
    let bar = |voice: Voice| {
        let mut measure = Measure::default();
        measure.voices.push(voice);
        measure
    };
    let rest = || {
        let mut voice = Voice::new(1);
        voice.events = vec![Note::Rest(Rest::new(Duration::new(NoteValue::Whole)))];
        bar(voice)
    };
    let mut measures = vec![bar(notes)];
    measures.extend((0..3).map(|_| rest()));
    Part {
        name: Some(instrument.row().names[0].to_owned()),
        instrument: Some(instrument),
        staves: instrument
            .clefs()
            .iter()
            .map(|_| Staff::new(measures.clone()))
            .collect(),
        ..Part::default()
    }
}

fn score(instruments: &[Instrument]) -> Score {
    let mut score = Score {
        parts: instruments.iter().copied().map(part).collect(),
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// A directory, removed when the test's thread ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

thread_local! {
    /// Where the files the windows were opened from stand, for a Save to reach.
    static FILES: RefCell<Vec<Scratch>> = const { RefCell::new(Vec::new()) };
}

/// A window over `document`, or over the new piano the app starts with.
/// `None` where the assets have not been fetched.
fn window(
    document: Option<Score>,
    theme: Theme,
    size: egui::Vec2,
) -> Option<Harness<'static, App>> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let fonts = match Fonts::load() {
        Ok(fonts) if ui_font::ui_font().is_some() => fonts,
        _ => {
            eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
            return None;
        }
    };
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    Locale::En.set();
    let file = document.map(|score| {
        let dir: PathBuf = std::env::temp_dir().join(format!(
            "otofu-app-instruments-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        // The same name each run, which the status line shows.
        let path = dir.join("score.otofu");
        FILES.with_borrow_mut(|files| files.push(Scratch(dir)));
        let document = Document::new(score, EngraveOptions::default());
        fs::write(&path, document.to_file()).unwrap();
        path
    });
    let mut harness = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_step_dt(0.05)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let mut app = App::new(fonts, Prefs::default());
            if let Some(path) = file {
                app.open_path(&path).unwrap();
            }
            app
        });
    harness.run();
    Some(harness)
}

/// A light window of the usual size with the panel open.
fn panel(instruments: &[Instrument]) -> Option<Harness<'static, App>> {
    let mut harness = window(Some(score(instruments)), Theme::Light, WINDOW)?;
    perform(&mut harness, Action::Instruments);
    Some(harness)
}

fn perform(harness: &mut Harness<'_, App>, action: Action) {
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, action);
    harness.run();
}

/// The names of the parts, from the top.
fn names(harness: &Harness<'_, App>) -> Vec<String> {
    let score = harness.state().editor.doc().session().score();
    (0..score.parts.len())
        .map(|at| score.part_name(at))
        .collect()
}

fn status(harness: &Harness<'_, App>) -> String {
    harness.state().editor.status()
}

fn press(harness: &mut Harness<'_, App>, key: Key) {
    harness.key_press(key);
    harness.run();
}

fn type_text(harness: &mut Harness<'_, App>, text: &str) {
    harness.event(Event::Text(text.to_owned()));
    harness.run();
}

fn click(harness: &mut Harness<'_, App>, role: Role, label: &str) {
    harness.get_by_role_and_label(role, label).click();
    harness.run();
}

fn centre(harness: &Harness<'_, App>, role: Role, label: &str) -> Pos2 {
    harness.get_by_role_and_label(role, label).rect().center()
}

fn click_at(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.drag_at(at);
    harness.run();
    harness.drop_at(at);
    harness.run();
}

fn pointer(harness: &mut Harness<'_, App>, at: Pos2, pressed: bool) {
    harness.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
    harness.step();
}

/// Presses the grip of the part `label` and takes it to `to`, without letting
/// it go.
fn take(harness: &mut Harness<'_, App>, label: &str, to: Pos2) {
    let from = centre(harness, Role::Button, label);
    harness.event(Event::PointerMoved(from));
    harness.step();
    pointer(harness, from, true);
    for at in [from + vec2(0.0, 12.0), to] {
        harness.event(Event::PointerMoved(at));
        harness.step();
    }
}

fn let_go(harness: &mut Harness<'_, App>, at: Pos2) {
    pointer(harness, at, false);
    harness.run();
}

/// Text of the field `label`.
fn value(harness: &Harness<'_, App>, label: &str) -> String {
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .accesskit_node()
        .value()
        .unwrap_or_default()
}

/// A point of the page, in screen coordinates.
fn on_page(harness: &Harness<'_, App>, at: Point) -> Pos2 {
    let sheet = harness.state().page.sheet().expect("the page is drawn");
    sheet.min + vec2(at.x, at.y) * harness.state().editor.zoom()
}

/// The first notehead of the page, in screen coordinates.
fn first_note(harness: &Harness<'_, App>) -> Pos2 {
    let session = harness.state().editor.doc().session();
    let layout = session.layout();
    let staff = &layout.pages[0].systems[0].staves[0];
    let measure = &staff.measures[0];
    // C5 stands in the third space of a treble staff.
    let width = measure.right - measure.left;
    let at = (0..200)
        .map(|step| Point::new(measure.left + width * step as f32 / 200.0, staff.top + 1.5))
        .find(|&at| {
            session
                .hit(0, at, 0.0)
                .is_some_and(|target| target.role == otofu_engrave::layout::MarkRole::Notehead)
        })
        .expect("a note in the first bar");
    on_page(harness, at)
}

fn search_field(harness: &Harness<'_, App>) -> bool {
    harness
        .query_by_role_and_label(Role::TextInput, tr(Msg::PartsSearch))
        .is_some()
}

fn open_list(harness: &mut Harness<'_, App>) {
    click(harness, Role::Button, tr(Msg::PartsAdd));
    assert!(search_field(harness));
}

fn row_of(msg: Msg, part: &str) -> String {
    trf(msg, &[("part", part)])
}

/// Adds a flute from the panel with the setting for names at `setting`, to a
/// score as File > New makes it, and says what the parts are then called.
fn names_after_adding(
    instrument: Instrument,
    names: NameLanguage,
    setting: InstrumentNames,
) -> Option<Vec<String>> {
    let held = NewDocument {
        instruments: vec![instrument],
        names,
        ..NewDocument::default()
    };
    let mut harness = window(Some(held.document().score), Theme::Light, WINDOW)?;
    harness.state_mut().prefs.names = setting;
    perform(&mut harness, Action::Instruments);
    open_list(&mut harness);
    type_text(&mut harness, "flute");
    press(&mut harness, Key::Enter);
    Some(self::names(&harness))
}

#[test]
fn panel_names_by_the_setting_where_a_score_has_no_names() {
    let staff = Instrument::TrebleStaff;
    for (setting, expected) in [
        (InstrumentNames::Italian, "Flauto"),
        (InstrumentNames::Japanese, "フルート"),
        (InstrumentNames::Interface, "Flute"),
    ] {
        let Some(names) = names_after_adding(staff, NameLanguage::English, setting) else {
            return;
        };
        assert_eq!(names[1], expected, "{setting:?}: {names:?}");
    }
}

#[test]
fn panel_follows_the_names_a_score_has_over_the_setting() {
    let Some(names) = names_after_adding(
        Instrument::Violin,
        NameLanguage::Japanese,
        InstrumentNames::Italian,
    ) else {
        return;
    };
    assert_eq!(names, ["フルート", "ヴァイオリン"]);
}

#[test]
fn panel_opens_from_the_file_menu_with_one_part() {
    let Some(mut harness) = window(None, Theme::Light, WINDOW) else {
        return;
    };
    let model = harness.state().menu_model();
    let file = model
        .menus
        .iter()
        .find(|menu| matches!(menu.kind, Kind::Plain(Msg::MenuFile)))
        .expect("the File menu");
    assert!(file.entries.iter().any(|entry| matches!(
        entry,
        Entry::Item(item) if item.action == Action::Instruments && item.enabled
    )));
    // One part, so no view picker to open it from.
    assert!(
        harness
            .query_by_role_and_label(Role::Button, tr(Msg::BarView))
            .is_none()
    );

    let page = harness.state().page.sheet().unwrap();
    perform(&mut harness, Action::Instruments);
    assert!(harness.state().instruments_open());
    // The only row's remove is off.
    let label = row_of(Msg::PartsRemove, "Piano");
    let remove = harness.get_by_role_and_label(Role::Button, &label);
    assert!(remove.accesskit_node().is_disabled());
    // The page takes the room that is left, so a fit follows.
    let fitted = harness.state().page.sheet().unwrap();
    assert!(fitted.width() <= page.width() && fitted.center().x < page.center().x);
    assert!(!harness.state().editor.doc().unsaved());

    perform(&mut harness, Action::Instruments);
    assert!(!harness.state().instruments_open());
}

#[test]
fn panel_makes_a_quartet_from_a_piano() {
    let Some(mut harness) = window(None, Theme::Light, WINDOW) else {
        return;
    };
    perform(&mut harness, Action::Instruments);
    open_list(&mut harness);
    for text in ["violin", "violin", "viola", "cello"] {
        type_text(&mut harness, text);
        press(&mut harness, Key::Enter);
    }
    click(
        &mut harness,
        Role::Button,
        &row_of(Msg::PartsRemove, "Piano"),
    );
    assert_eq!(names(&harness), ["Violin I", "Violin II", "Viola", "Cello"]);
    let score = harness.state().editor.doc().session().score();
    assert_eq!(score.groups.len(), 2, "the strings and the two violins");

    // Each was one step, which Undo takes back from the focus of the list.
    let mut counts = Vec::new();
    for _ in 0..5 {
        perform(&mut harness, Action::Undo);
        counts.push(names(&harness).len());
    }
    assert_eq!(counts, [5, 4, 3, 2, 1]);
    assert_eq!(names(&harness), ["Piano"]);
    assert!(!harness.state().editor.doc().session().can_undo());
}

#[test]
fn panel_entering_a_name_prints_one_the_file_hides() {
    let mut held = score(&[Instrument::Soprano, Instrument::Piano]);
    held.parts[0].abbreviation = Some("S.".to_owned());
    held.parts[0].print_name = false;
    held.parts[0].print_abbreviation = false;
    let soprano = held.parts[0].id;
    let Some(mut harness) = window(Some(held), Theme::Light, WINDOW) else {
        return;
    };
    perform(&mut harness, Action::Instruments);
    let printed = |harness: &Harness<'_, App>| {
        let part = &harness.state().editor.doc().session().score().parts[0];
        (part.print_name, part.print_abbreviation)
    };
    let name = row_of(Msg::PartsName, "Soprano");
    let short = row_of(Msg::PartsShort, "Soprano");

    // A field that was only visited enters nothing.
    click(&mut harness, Role::TextInput, &name);
    click(&mut harness, Role::TextInput, &short);
    click(
        &mut harness,
        Role::TextInput,
        &row_of(Msg::PartsName, "Piano"),
    );
    assert_eq!(printed(&harness), (false, false));
    assert!(!harness.state().editor.doc().unsaved());

    // The same name typed again, and left.
    click(&mut harness, Role::TextInput, &name);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    type_text(&mut harness, "Soprano");
    click(
        &mut harness,
        Role::TextInput,
        &row_of(Msg::PartsName, "Piano"),
    );
    assert_eq!(printed(&harness), (true, false), "each name by itself");

    // Enter enters what the field reads.
    click(&mut harness, Role::TextInput, &short);
    press(&mut harness, Key::Enter);
    assert_eq!(printed(&harness), (true, true));

    // On the page, a hidden name is drawn where it heads its own part.
    perform(&mut harness, Action::Undo);
    perform(&mut harness, Action::Undo);
    assert_eq!(printed(&harness), (false, false));
    perform(&mut harness, Action::Instruments);
    perform(&mut harness, Action::ShowView(View::Part(soprano)));
    let at = harness
        .state()
        .editor
        .page()
        .unwrap()
        .items
        .iter()
        .find_map(|item| match &item.draw {
            DrawItem::Text(run) if run.content == "Soprano" => Some(run.origin),
            _ => None,
        })
        .expect("the heading");
    let at = on_page(&harness, Point::new(at.x + 0.6, at.y - 0.4));
    harness.run_steps(10);
    harness.event(Event::PointerMoved(at));
    harness.run();
    for pressed in [true, false, true, false] {
        pointer(&mut harness, at, pressed);
    }
    harness.run();
    assert!(harness.state().editor.typing().is_some());
    press(&mut harness, Key::Enter);
    assert_eq!(printed(&harness), (true, false));
}

#[test]
fn panel_closes_by_its_button_after_the_rows_for_tab() {
    let Some(mut harness) = panel(&[Instrument::Flute, Instrument::Cello]) else {
        return;
    };
    // A half-typed name is put in first.
    click(
        &mut harness,
        Role::TextInput,
        &row_of(Msg::PartsName, "Flute"),
    );
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    type_text(&mut harness, "Solo");
    click(&mut harness, Role::Button, "Close instruments");
    assert!(!harness.state().instruments_open());
    assert_eq!(names(&harness), ["Solo", "Cello"]);

    // It is reached by Tab after the foot, not before the rows.
    perform(&mut harness, Action::Instruments);
    let focused = |harness: &Harness<'_, App>, label: &str| {
        let node = harness.get_by_role_and_label(Role::Button, label);
        node.accesskit_node().is_focused()
    };
    click(&mut harness, Role::Button, tr(Msg::PartsAdd));
    click(&mut harness, Role::Button, tr(Msg::PartsAdd));
    harness
        .get_by_role_and_label(Role::Button, tr(Msg::PartsAdd))
        .focus();
    harness.run();
    let mut tabs = 0;
    while !focused(&harness, "Close instruments") {
        press(&mut harness, Key::Tab);
        tabs += 1;
        assert!(tabs < 4, "it stands after Add, Up and Down");
    }
    press(&mut harness, Key::Enter);
    assert!(!harness.state().instruments_open());
}

#[test]
fn panel_search_adds_with_enter_and_stays() {
    let Some(mut harness) = panel(&[Instrument::Flute]) else {
        return;
    };
    open_list(&mut harness);
    // Nothing typed, nothing marked.
    press(&mut harness, Key::Enter);
    assert_eq!(names(&harness).len(), 1);
    assert!(search_field(&harness));

    type_text(&mut harness, "bass");
    press(&mut harness, Key::Enter);
    // Voices stand over the woodwinds in a small score.
    assert_eq!(
        harness.state().editor.doc().session().part_rows()[0].instrument,
        Some(Instrument::Bass),
        "no bass clarinet"
    );
    assert!(search_field(&harness), "the list stays for the next");

    // What is typed next takes the place of the text.
    type_text(&mut harness, "oboe");
    assert_eq!(value(&harness, tr(Msg::PartsSearch)), "oboe");
    press(&mut harness, Key::Enter);
    assert!(names(&harness).contains(&"Oboe".to_owned()));

    // Up and Down move the mark, which Enter adds.
    type_text(&mut harness, "horn");
    press(&mut harness, Key::ArrowUp);
    press(&mut harness, Key::Enter);
    assert!(
        names(&harness).contains(&"English Horn".to_owned()),
        "{:?}",
        names(&harness)
    );

    // One click marks, a double click adds.
    type_text(&mut harness, "tuba");
    let count = names(&harness).len();
    let tuba = centre(&harness, Role::MenuItem, "Tuba");
    click_at(&mut harness, tuba);
    assert_eq!(names(&harness).len(), count);
    for _ in 0..2 {
        pointer(&mut harness, tuba, true);
        pointer(&mut harness, tuba, false);
    }
    harness.run();
    assert_eq!(names(&harness).len(), count + 1);
    assert!(names(&harness).contains(&"Tuba".to_owned()));

    // Escape closes the list, then the panel.
    press(&mut harness, Key::Escape);
    assert!(!search_field(&harness));
    assert!(harness.state().instruments_open());
    press(&mut harness, Key::Escape);
    assert!(!harness.state().instruments_open());
}

#[test]
fn panel_finds_a_cello_in_japanese() {
    let Some(mut harness) = panel(&[Instrument::Flute]) else {
        return;
    };
    open_list(&mut harness);
    // Through an input method: the Enter that accepts the word adds nothing.
    harness.event(Event::Ime(ImeEvent::Preedit {
        text: "ちぇろ".to_owned(),
        active_range_chars: None,
    }));
    harness.run();
    press(&mut harness, Key::Enter);
    press(&mut harness, Key::ArrowDown);
    assert_eq!(names(&harness).len(), 1);
    harness.event(Event::Ime(ImeEvent::Commit("チェロ".to_owned())));
    harness.run();
    assert_eq!(names(&harness).len(), 1);
    assert_eq!(value(&harness, tr(Msg::PartsSearch)), "チェロ");

    press(&mut harness, Key::Enter);
    assert_eq!(
        harness.state().editor.doc().session().part_rows()[1].instrument,
        Some(Instrument::Cello)
    );
    // The names put in are in the language of the interface, not of the search.
    assert_eq!(names(&harness), ["Flute", "Cello"]);
}

#[test]
fn panel_moves_by_grip_buttons_and_keys() {
    let trio = [Instrument::Flute, Instrument::Oboe, Instrument::Cello];
    let Some(mut harness) = panel(&trio) else {
        return;
    };

    // A drag: nothing changes until the drop.
    let below_last = centre(&harness, Role::Button, "Cello") + vec2(0.0, 14.0);
    take(&mut harness, "Flute", below_last);
    assert_eq!(names(&harness), ["Flute", "Oboe", "Cello"]);
    let_go(&mut harness, below_last);
    assert_eq!(names(&harness), ["Oboe", "Cello", "Flute"]);
    // And up again.
    let above_first = centre(&harness, Role::Button, "Oboe") - vec2(0.0, 14.0);
    take(&mut harness, "Flute", above_first);
    let_go(&mut harness, above_first);
    assert_eq!(names(&harness), ["Flute", "Oboe", "Cello"]);

    // Escape gives a drag up, and only that.
    let below_last = centre(&harness, Role::Button, "Cello") + vec2(0.0, 14.0);
    take(&mut harness, "Flute", below_last);
    harness.key_press(Key::Escape);
    harness.step();
    let_go(&mut harness, below_last);
    assert_eq!(names(&harness), ["Flute", "Oboe", "Cello"]);
    assert!(harness.state().instruments_open());
    // So does letting go beside the panel.
    let aside = pos2(400.0, below_last.y);
    take(&mut harness, "Flute", aside);
    let_go(&mut harness, aside);
    assert_eq!(names(&harness), ["Flute", "Oboe", "Cello"]);

    // The buttons act on the row last touched.
    let oboe = centre(&harness, Role::Button, "Oboe");
    click_at(&mut harness, oboe);
    click(&mut harness, Role::Button, tr(Msg::PartsUp));
    assert_eq!(names(&harness), ["Oboe", "Flute", "Cello"]);
    let up = harness.get_by_role_and_label(Role::Button, tr(Msg::PartsUp));
    assert!(up.accesskit_node().is_disabled(), "it is at the top");
    click(&mut harness, Role::Button, tr(Msg::PartsDown));
    click(&mut harness, Role::Button, tr(Msg::PartsDown));
    assert_eq!(names(&harness), ["Flute", "Cello", "Oboe"]);

    // Up and Down with the grip focused, which keeps the focus as it moves.
    let oboe = centre(&harness, Role::Button, "Oboe");
    click_at(&mut harness, oboe);
    press(&mut harness, Key::ArrowUp);
    assert_eq!(names(&harness), ["Flute", "Oboe", "Cello"]);
    press(&mut harness, Key::ArrowUp);
    assert_eq!(names(&harness), ["Oboe", "Flute", "Cello"]);
    press(&mut harness, Key::ArrowUp);
    assert_eq!(names(&harness), ["Oboe", "Flute", "Cello"]);
    press(&mut harness, Key::ArrowDown);
    assert_eq!(names(&harness), ["Flute", "Oboe", "Cello"]);
}

#[test]
fn panel_drag_scrolls_a_long_list() {
    let strings = [Instrument::Violin; 23];
    let instruments: Vec<Instrument> = std::iter::once(Instrument::Flute).chain(strings).collect();
    let Some(mut harness) = window(Some(score(&instruments)), Theme::Light, vec2(900.0, 420.0))
    else {
        return;
    };
    perform(&mut harness, Action::Instruments);
    // The foot stays in the window.
    let add = harness.get_by_role_and_label(Role::Button, tr(Msg::PartsAdd));
    assert!(add.rect().bottom() <= 420.0);

    let foot = add.rect().top();
    let edge = pos2(centre(&harness, Role::Button, "Flute").x, foot - 14.0);
    take(&mut harness, "Flute", edge);
    // Held at the end of the rows, they go by.
    for _ in 0..80 {
        harness.step();
    }
    let_go(&mut harness, edge);
    let parts = names(&harness);
    assert_eq!(parts.iter().position(|name| name == "Flute"), Some(23));
}

#[test]
fn panel_changes_the_instrument() {
    let Some(mut harness) = panel(&[Instrument::Flute, Instrument::Cello]) else {
        return;
    };
    let field = row_of(Msg::PartsInstrument, "Flute");
    click(&mut harness, Role::ComboBox, &field);
    assert!(search_field(&harness), "the menu has a search field");
    // Escape closes the menu alone.
    press(&mut harness, Key::Escape);
    assert!(!search_field(&harness));
    assert!(harness.state().instruments_open());

    // One click chooses.
    click(&mut harness, Role::ComboBox, &field);
    type_text(&mut harness, "clarinet");
    click(&mut harness, Role::MenuItem, "Clarinet in B♭");
    assert!(!search_field(&harness), "the menu closes");
    let row = &harness.state().editor.doc().session().part_rows()[0];
    assert_eq!(row.instrument, Some(Instrument::ClarinetBFlat));
    assert_eq!(row.name.as_deref(), Some("Clarinet in B♭"));

    perform(&mut harness, Action::Undo);
    assert_eq!(names(&harness), ["Flute", "Cello"]);

    // And by the keys.
    click(&mut harness, Role::ComboBox, &field);
    type_text(&mut harness, "oboe");
    press(&mut harness, Key::Enter);
    assert_eq!(names(&harness), ["Oboe", "Cello"]);
}

#[test]
fn panel_says_why_drums_are_refused() {
    let Some(mut harness) = panel(&[Instrument::Flute]) else {
        return;
    };
    let field = row_of(Msg::PartsInstrument, "Flute");
    click(&mut harness, Role::ComboBox, &field);
    type_text(&mut harness, "drum set");
    press(&mut harness, Key::Enter);
    assert_eq!(status(&harness), tr(Msg::StatusPartsDrums));
    assert!(harness.query_by_label(tr(Msg::StatusPartsDrums)).is_some());
    assert_eq!(names(&harness), ["Flute"]);
    assert!(!harness.state().editor.doc().unsaved());
}

#[test]
fn panel_stays_open_while_a_note_is_entered() {
    let Some(mut harness) = panel(&[Instrument::Flute]) else {
        return;
    };
    perform(&mut harness, Action::Enter);
    let notes = |harness: &Harness<'_, App>| {
        let score = harness.state().editor.doc().session().score();
        format!("{:?}", score.parts[0].staves[0].measures)
    };
    let before = notes(&harness);
    let note = first_note(&harness);
    click_at(&mut harness, note - vec2(0.0, 20.0));
    assert_ne!(notes(&harness), before, "a note went in");
    assert!(harness.state().instruments_open());
    assert!(harness.state().editor.entering());

    // The page has the keys again after a press in the panel.
    let grip = centre(&harness, Role::Button, "Flute");
    click_at(&mut harness, grip);
    let note = first_note(&harness);
    click_at(&mut harness, note);
    press(&mut harness, Key::Escape);
    assert!(!harness.state().editor.entering());
    assert!(harness.state().instruments_open());
}

#[test]
fn panel_keys_do_not_reach_the_page() {
    let Some(mut harness) = panel(&[Instrument::Flute, Instrument::Cello]) else {
        return;
    };
    let note = first_note(&harness);
    click_at(&mut harness, note);
    let before = harness.state().editor.doc().session().score().clone();
    assert!(!harness.state().editor.picks().is_empty(), "premise");
    let score = |harness: &Harness<'_, App>| harness.state().editor.doc().session().score().clone();

    // The heading of the panel, a row's grip, and the foot's Add.
    let heading = harness.get_by_label(tr(Msg::PartsPanel)).rect().center();
    let grip = centre(&harness, Role::Button, "Flute");
    for at in [heading, grip] {
        click_at(&mut harness, at);
        for key in [Key::Delete, Key::Backspace, Key::R, Key::Period, Key::Enter] {
            press(&mut harness, key);
        }
        assert_eq!(score(&harness), before);
        assert!(!harness.state().editor.entering());
        assert!(!harness.state().editor.picks().is_empty());
    }
    click_at(&mut harness, heading);
    press(&mut harness, Key::ArrowUp);
    harness.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    harness.run();
    assert_eq!(score(&harness), before);

    // Escape is the panel's, and the selection stays.
    press(&mut harness, Key::Escape);
    assert!(!harness.state().instruments_open());
    assert!(!harness.state().editor.picks().is_empty());

    // With the focus on the page the keys are the page's, the panel open.
    perform(&mut harness, Action::Instruments);
    click_at(&mut harness, grip);
    let note = first_note(&harness);
    click_at(&mut harness, note);
    harness.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    harness.run();
    assert_ne!(score(&harness), before);
    assert!(harness.state().instruments_open());
}

#[test]
fn panel_names_apply_on_enter_and_when_left() {
    let Some(mut harness) = panel(&[Instrument::Flute, Instrument::Cello]) else {
        return;
    };
    let field = row_of(Msg::PartsName, "Flute");
    let retype = |harness: &mut Harness<'_, App>, field: &str, text: &str| {
        click(harness, Role::TextInput, field);
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        harness.run();
        type_text(harness, text);
    };

    retype(&mut harness, &field, "Solo");
    assert_eq!(names(&harness), ["Flute", "Cello"], "not while typing");
    press(&mut harness, Key::Enter);
    assert_eq!(names(&harness), ["Solo", "Cello"]);

    // Left for the page, which also takes the keys back.
    let short = row_of(Msg::PartsShort, "Solo");
    retype(&mut harness, &short, "So.");
    let note = first_note(&harness);
    click_at(&mut harness, note);
    let row = &harness.state().editor.doc().session().part_rows()[0];
    assert_eq!(row.short.as_deref(), Some("So."));
    assert!(!harness.ctx.egui_wants_keyboard_input());

    // Escape leaves what was typed and closes.
    retype(&mut harness, &row_of(Msg::PartsName, "Cello"), "Bass");
    press(&mut harness, Key::Escape);
    assert_eq!(names(&harness), ["Solo", "Cello"]);
    assert!(!harness.state().instruments_open());
}

#[test]
fn panel_field_left_open_is_not_lost_nor_written_back() {
    let Some(mut harness) = panel(&[Instrument::Flute]) else {
        return;
    };
    let field = row_of(Msg::PartsName, "Flute");
    click(&mut harness, Role::TextInput, &field);
    type_text(&mut harness, " solo");

    // Undo from a menu or the bar: the name is put in first, and taken back.
    perform(&mut harness, Action::Undo);
    assert_eq!(names(&harness), ["Flute"]);
    assert_eq!(value(&harness, &field), "Flute");
    // Leaving the field writes nothing over that, so Redo is still there.
    let note = first_note(&harness);
    click_at(&mut harness, note);
    assert_eq!(names(&harness), ["Flute"]);
    assert!(harness.state().editor.doc().session().can_redo());
    perform(&mut harness, Action::Redo);
    assert_eq!(names(&harness), ["Flute solo"]);

    // Save writes the name still in its field.
    let field = row_of(Msg::PartsName, "Flute solo");
    click(&mut harness, Role::TextInput, &field);
    press(&mut harness, Key::End);
    type_text(&mut harness, " 2");
    harness.state_mut().set_save_panel(|_| None);
    perform(&mut harness, Action::Save);
    assert_eq!(names(&harness), ["Flute solo 2"]);
    assert!(!harness.state().asking() && !harness.state().editor.doc().unsaved());

    // And closing the panel does.
    let field = row_of(Msg::PartsName, "Flute solo 2");
    click(&mut harness, Role::TextInput, &field);
    press(&mut harness, Key::End);
    type_text(&mut harness, "!");
    perform(&mut harness, Action::Instruments);
    assert_eq!(names(&harness), ["Flute solo 2!"]);
}

#[test]
fn panel_name_waits_for_the_input_method() {
    let Some(mut harness) = panel(&[Instrument::Flute]) else {
        return;
    };
    click(
        &mut harness,
        Role::TextInput,
        &row_of(Msg::PartsName, "Flute"),
    );
    press(&mut harness, Key::End);
    harness.event(Event::Ime(ImeEvent::Preedit {
        text: "ふえ".to_owned(),
        active_range_chars: None,
    }));
    harness.run();
    // The Enter that accepts the word neither applies the name nor leaves.
    press(&mut harness, Key::Enter);
    assert_eq!(names(&harness), ["Flute"]);
    harness.event(Event::Ime(ImeEvent::Commit("笛".to_owned())));
    harness.run();
    press(&mut harness, Key::Enter);
    assert_eq!(names(&harness), ["Flute笛"]);
}

#[test]
fn panel_closed_from_its_grip_gives_the_keys_back() {
    let Some(mut harness) = panel(&[Instrument::Flute, Instrument::Cello]) else {
        return;
    };
    let note = first_note(&harness);
    click_at(&mut harness, note);
    let grip = centre(&harness, Role::Button, "Flute");
    click_at(&mut harness, grip);
    assert!(harness.ctx.egui_wants_keyboard_input(), "premise");
    perform(&mut harness, Action::Instruments);
    let before = harness.state().editor.doc().session().score().clone();
    harness.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    harness.run();
    assert_ne!(*harness.state().editor.doc().session().score(), before);
}

#[test]
fn panel_name_being_typed_is_asked_about_at_close() {
    let Some(mut harness) = panel(&[Instrument::Flute]) else {
        return;
    };
    click(
        &mut harness,
        Role::TextInput,
        &row_of(Msg::PartsName, "Flute"),
    );
    press(&mut harness, Key::End);
    type_text(&mut harness, " solo");
    harness
        .input_mut()
        .viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .events
        .push(ViewportEvent::Close);
    harness.step();
    assert!(harness.state().asking(), "an unsaved edit");
    assert_eq!(names(&harness), ["Flute solo"]);
}

#[test]
fn panel_stays_open_for_another_document() {
    let Some(mut harness) = panel(&[Instrument::Flute, Instrument::Cello]) else {
        return;
    };
    open_list(&mut harness);
    let dir = std::env::temp_dir().join(format!(
        "otofu-app-instruments-{}-other",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    let other = dir.join("other.otofu");
    let held = Document::new(score(&[Instrument::Oboe]), EngraveOptions::default());
    fs::write(&other, held.to_file()).unwrap();
    harness.state_mut().open_path(&other).unwrap();
    let _removed = Scratch(dir);
    harness.run();
    assert!(harness.state().instruments_open());
    assert!(!search_field(&harness), "nothing held of the one before");
    harness.get_by_role_and_label(Role::Button, "Oboe");
}

#[test]
fn panel_opens_from_the_view_picker_and_a_part_name() {
    let Some(mut harness) = window(
        Some(score(&[Instrument::Flute, Instrument::Cello])),
        Theme::Light,
        WINDOW,
    ) else {
        return;
    };
    click(&mut harness, Role::Button, tr(Msg::BarView));
    click(&mut harness, Role::MenuItem, tr(Msg::MenuInstruments));
    assert!(harness.state().instruments_open());
    perform(&mut harness, Action::Instruments);

    // The page menu of the cello's name.
    let at = harness
        .state()
        .editor
        .page()
        .unwrap()
        .items
        .iter()
        .find_map(|item| match &item.draw {
            DrawItem::Text(run) if run.content == "Cello" => Some(run.origin),
            _ => None,
        })
        .expect("the name is drawn");
    let editor = &mut harness.state_mut().editor;
    editor.context(Point::new(at.x - 0.6, at.y - 0.4));
    let entries = context(editor);
    assert!(entries.iter().any(|entry| matches!(
        entry,
        Entry::Item(item) if item.action == Action::Instruments
    )));
    perform(&mut harness, Action::Instruments);
    // The row of that part is the selected one.
    click(&mut harness, Role::Button, tr(Msg::PartsUp));
    assert_eq!(names(&harness), ["Cello", "Flute"]);
}

#[test]
fn panel_leaves_a_part_view_of_the_only_part() {
    let Some(mut harness) = panel(&[Instrument::Flute, Instrument::Cello]) else {
        return;
    };
    let flute = View::Part(harness.state().editor.doc().session().part_views()[0].id);
    perform(&mut harness, Action::ShowView(flute));
    click(
        &mut harness,
        Role::Button,
        &row_of(Msg::PartsRemove, "Cello"),
    );
    assert_eq!(harness.state().editor.doc().session().view(), flute);
    // The picker stays, to go back by.
    click(&mut harness, Role::Button, tr(Msg::BarView));
    click(&mut harness, Role::MenuItem, tr(Msg::ViewScore));
    assert_eq!(harness.state().editor.doc().session().view(), View::Score);
}

#[test]
fn panel_lies_over_the_page_in_a_narrow_window() {
    let Some(mut harness) = window(
        Some(score(&[Instrument::Flute, Instrument::Cello])),
        Theme::Light,
        vec2(640.0, 480.0),
    ) else {
        return;
    };
    let sheet = harness.state().page.sheet().unwrap();
    perform(&mut harness, Action::Instruments);
    assert_eq!(
        harness.state().page.sheet().unwrap(),
        sheet,
        "no room taken"
    );
    let heading = harness.get_by_label(tr(Msg::PartsPanel)).rect();
    assert!(heading.left() >= 640.0 - 400.0);

    // Presses in it do not reach the page under it.
    click_at(&mut harness, pos2(500.0, 300.0));
    assert!(harness.state().editor.picks().is_empty());
    assert!(!harness.state().editor.holds_bars());
    open_list(&mut harness);
    type_text(&mut harness, "oboe");
    press(&mut harness, Key::Enter);
    assert_eq!(names(&harness), ["Flute", "Oboe", "Cello"]);
    let add = harness.get_by_role_and_label(Role::Button, tr(Msg::PartsAdd));
    assert!(add.rect().bottom() <= 480.0, "{:?}", add.rect());
}

/// A score as File > New makes it, of four bars unless `measures` says more.
fn written(instruments: &[Instrument], measures: u32) -> Score {
    let settings = NewDocument {
        instruments: instruments.to_vec(),
        measures,
        ..NewDocument::default()
    };
    settings.document().score
}

/// Gives the part from the bar `number` on to `instrument`, as a file that
/// changes instrument states it.
fn change_at(score: &mut Score, part: usize, number: usize, instrument: Instrument) {
    let own = score.parts[part].instrument == Some(instrument);
    for staff in &mut score.parts[part].staves {
        staff.measures[number - 1].attributes.switch = Some(InstrumentSwitch {
            instrument: Some(instrument),
            transpose: instrument.row().transpose.filter(|_| !own),
            short: None,
        });
    }
}

/// A flute that takes the piccolo for bars 2 and 3, and a cello.
fn piccolo_passage() -> Score {
    let mut score = written(&[Instrument::Flute, Instrument::Cello], 4);
    change_at(&mut score, 0, 2, Instrument::Piccolo);
    change_at(&mut score, 0, 4, Instrument::Flute);
    score
}

/// What plays each bar of the part at `part`.
fn playing(harness: &Harness<'_, App>, part: usize) -> Vec<Option<Instrument>> {
    let score = harness.state().editor.doc().session().score();
    (0..score.parts[part].measure_count())
        .map(|bar| score.instrument_at(part, bar))
        .collect()
}

fn json(harness: &Harness<'_, App>) -> String {
    serde_json::to_string(harness.state().editor.doc().session().score()).unwrap()
}

fn rect_of(harness: &Harness<'_, App>, label: &str) -> egui::Rect {
    harness.get_by_label(label).rect()
}

/// The label of a row under the part `label`, which names what it is for.
fn change_of(msg: Msg, label: &str, number: usize) -> String {
    let from = trf(Msg::PartsFrom, &[("number", &number.to_string())]);
    row_of(msg, &format!("{label}, {from}"))
}

#[test]
fn switch_rows_stand_under_their_part() {
    let Some(mut harness) = window(Some(piccolo_passage()), Theme::Light, WINDOW) else {
        return;
    };
    perform(&mut harness, Action::Instruments);
    let from = |number: usize| trf(Msg::PartsFrom, &[("number", &number.to_string())]);
    let order = |harness: &Harness<'_, App>, labels: [&str; 4]| {
        let tops: Vec<f32> = labels
            .iter()
            .map(|label| {
                harness
                    .query_by_role_and_label(Role::Button, label)
                    .map_or_else(|| rect_of(harness, label), |grip| grip.rect())
                    .top()
            })
            .collect();
        assert!(tops.is_sorted(), "{labels:?} at {tops:?}");
    };
    let (second, fourth) = (from(2), from(4));
    order(&harness, ["Flute", &second, &fourth, "Cello"]);
    // A change has no grip and no names of its own.
    assert_eq!(
        harness.query_all_by_role(Role::TextInput).count(),
        4,
        "two names for each part"
    );

    // A press on a change touches its part, which Down then moves: by one part,
    // the changes not being counted.
    let cello = centre(&harness, Role::Button, "Cello");
    click_at(&mut harness, cello);
    let change = rect_of(&harness, &second).center();
    click_at(&mut harness, change);
    click(&mut harness, Role::Button, tr(Msg::PartsDown));
    assert_eq!(names(&harness), ["Cello", "Flute"]);
    order(&harness, ["Cello", "Flute", &second, &fourth]);

    // Dragged, the part goes with its changes, and lands beyond those of another.
    let above = centre(&harness, Role::Button, "Cello") - vec2(0.0, 14.0);
    take(&mut harness, "Flute", above);
    let_go(&mut harness, above);
    assert_eq!(names(&harness), ["Flute", "Cello"]);
    let below = centre(&harness, Role::Button, "Cello") + vec2(0.0, 14.0);
    take(&mut harness, "Flute", below);
    let_go(&mut harness, below);
    assert_eq!(names(&harness), ["Cello", "Flute"]);
    order(&harness, ["Cello", "Flute", &second, &fourth]);
}

#[test]
fn switch_rows_keep_their_place_when_pressed() {
    use Instrument::{BaritoneSax, Cello, Flute};
    // More changes than the panel can show under one part, with long names.
    let mut score = written(&[Flute, Cello], 40);
    for number in (2..=40).step_by(2) {
        let instrument = if number % 4 == 2 { BaritoneSax } else { Flute };
        change_at(&mut score, 0, number, instrument);
    }
    let Some(mut harness) = window(Some(score), Theme::Light, vec2(640.0, 420.0)) else {
        return;
    };
    perform(&mut harness, Action::Instruments);
    let remove = change_of(Msg::PartsRemove, "Flute", 30);
    harness
        .get_by_role_and_label(Role::Button, &remove)
        .scroll_to_me();
    harness.run();
    let cross = harness.get_by_role_and_label(Role::Button, &remove).rect();
    assert!(cross.right() <= 640.0 && cross.left() >= 240.0, "{cross:?}");
    assert!(cross.top() >= 0.0 && cross.bottom() <= 420.0, "{cross:?}");

    // A name too long for its field is cut, and pushes nothing along.
    let short = change_of(Msg::PartsRemove, "Flute", 32);
    let short = harness.get_by_role_and_label(Role::Button, &short).rect();
    assert_eq!(cross.left(), short.left());
    let part = harness.get_by_role_and_label(Role::Button, "Flute").rect();
    let heading = harness.get_by_label(tr(Msg::PartsPanel)).rect();
    assert!(part.top() < heading.bottom(), "premise: out of sight");
    // Pressing a change must not scroll to its part, which would move what was
    // pressed from under the pointer.
    harness.drag_at(cross.center());
    harness.run();
    let pressed = harness.get_by_role_and_label(Role::Button, &remove).rect();
    assert_eq!(pressed, cross);
    harness.drop_at(cross.center());
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::Button, &remove)
            .is_none(),
        "the change is gone"
    );
}

#[test]
fn switch_row_changes_and_goes() {
    use Instrument::{BassStaff, DrumSet, Flute, Oboe, Percussion, Piccolo, TrebleStaff};
    let Some(mut harness) = window(Some(piccolo_passage()), Theme::Light, WINDOW) else {
        return;
    };
    perform(&mut harness, Action::Instruments);
    let start = json(&harness);
    let field = change_of(Msg::PartsInstrument, "Flute", 2);
    let item = |harness: &Harness<'_, App>, instrument: Instrument| {
        harness
            .query_by_role_and_label(Role::MenuItem, instrument.row().names[0])
            .map(|row| row.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True))
    };

    // The list of a change opens on what plays there, without what bars cannot
    // be given to, which the part's own list keeps.
    click(&mut harness, Role::ComboBox, &field);
    assert_eq!(item(&harness, Piccolo), Some(true));
    for refused in [TrebleStaff, BassStaff] {
        assert_eq!(item(&harness, refused), None, "{refused:?}");
    }
    for offered in [Percussion, DrumSet] {
        assert_eq!(item(&harness, offered), Some(false), "{offered:?}");
    }
    press(&mut harness, Key::Escape);
    assert!(!search_field(&harness));
    assert!(
        harness.state().instruments_open(),
        "Escape closes the menu alone"
    );
    click(
        &mut harness,
        Role::ComboBox,
        &row_of(Msg::PartsInstrument, "Flute"),
    );
    type_text(&mut harness, "drum set");
    assert!(item(&harness, DrumSet).is_some());
    press(&mut harness, Key::Escape);

    click(&mut harness, Role::ComboBox, &field);
    type_text(&mut harness, "oboe");
    press(&mut harness, Key::Enter);
    assert!(!search_field(&harness), "the menu closes");
    assert_eq!(
        playing(&harness, 0),
        [Some(Flute), Some(Oboe), Some(Oboe), Some(Flute)]
    );
    perform(&mut harness, Action::Undo);
    assert_eq!(json(&harness), start);

    click(
        &mut harness,
        Role::Button,
        &change_of(Msg::PartsRemove, "Flute", 2),
    );
    assert_eq!(playing(&harness, 0), [Some(Flute); 4]);
    perform(&mut harness, Action::Undo);
    assert_eq!(json(&harness), start);

    // A change that goes while its list is open takes the list with it: the
    // next Escape is the panel's.
    click(&mut harness, Role::ComboBox, &field);
    perform(&mut harness, Action::Redo);
    assert!(!search_field(&harness));
    press(&mut harness, Key::Escape);
    assert!(!harness.state().instruments_open());
    perform(&mut harness, Action::Instruments);
    perform(&mut harness, Action::Undo);
    assert_eq!(json(&harness), start);

    // A part view shows the rows of every part, as it does the parts.
    let cello = View::Part(harness.state().editor.doc().session().part_views()[1].id);
    perform(&mut harness, Action::ShowView(cello));
    click(
        &mut harness,
        Role::Button,
        &change_of(Msg::PartsRemove, "Flute", 2),
    );
    assert_eq!(playing(&harness, 0), [Some(Flute); 4]);
    assert_eq!(harness.state().editor.doc().session().view(), cello);
}

#[test]
fn switch_says_the_octaves_by_its_name() {
    let mut score = piccolo_passage();
    // Its own name, so that the message cannot be taken for the part's.
    score.parts[0].name = Some("Solo".to_owned());
    // Low enough that the flute's range is left when the tuba has had it.
    for measure in &mut score.parts[0].staves[0].measures {
        let mut voice = Voice::new(1);
        voice.events = vec![Note::Chord(Chord::single(
            Pitch::new(Step::G, 0, 4),
            Duration::new(NoteValue::Whole),
        ))];
        measure.voices = vec![voice];
    }
    score.assign_ids();
    let Some(mut harness) = window(Some(score), Theme::Light, WINDOW) else {
        return;
    };
    perform(&mut harness, Action::Instruments);
    let says = |harness: &Harness<'_, App>, instrument: &str, way: &str| {
        let status = status(harness);
        assert!(
            status.starts_with(&format!("{instrument}: moved ")) && status.contains(way),
            "{status:?}"
        );
    };

    click(
        &mut harness,
        Role::ComboBox,
        &change_of(Msg::PartsInstrument, "Solo", 2),
    );
    type_text(&mut harness, "tuba");
    press(&mut harness, Key::Enter);
    says(&harness, "Tuba", "down");

    // Taking it off names what goes on.
    click(
        &mut harness,
        Role::Button,
        &change_of(Msg::PartsRemove, "Solo", 2),
    );
    says(&harness, "Flute", "up");

    // And from the dialog of the page menu.
    perform(&mut harness, Action::SelectAll);
    perform(&mut harness, Action::ChangeInstrument);
    type_text(&mut harness, "tuba");
    press(&mut harness, Key::Enter);
    says(&harness, "Tuba", "down");
}

#[test]
fn switch_rows_are_in_the_snapshot() {
    let mut results = SnapshotResults::new();
    for (theme, shade) in THEMES {
        let mut score = piccolo_passage();
        change_at(&mut score, 1, 3, Instrument::BassClarinet);
        let Some(mut harness) = window(Some(score), theme, vec2(1000.0, 640.0)) else {
            return;
        };
        perform(&mut harness, Action::Instruments);
        harness.snapshot_or_create(format!("instruments_switches_{shade}"));
        results.extend_harness(&mut harness);
    }
}

/// The scenes of the pictures, each made from a window that has its score.
fn scenes(harness: &mut Harness<'_, App>, name: &str) {
    match name {
        "search" => {
            open_list(harness);
            type_text(harness, "cl");
        }
        "drag" => {
            let to = centre(harness, Role::Button, "Viola") + vec2(0.0, 14.0);
            take(harness, "Violin I", to);
        }
        _ => {}
    }
}

#[test]
fn panel_is_in_the_snapshot() {
    use Instrument::*;
    let quartet = [Violin, Violin, Viola, Cello];
    let orchestra = [
        Flute,
        Oboe,
        ClarinetBFlat,
        Bassoon,
        Horn,
        TrumpetBFlat,
        Trombone,
        Tuba,
        Timpani,
        Harp,
        Violin,
        Violin,
        Viola,
        Cello,
        DoubleBass,
    ];
    let cases: [(&str, &[Instrument]); 5] = [
        ("piano", &[Piano]),
        ("quartet", &quartet),
        ("orchestra", &orchestra),
        ("search", &[Piano]),
        ("drag", &quartet),
    ];
    let mut results = SnapshotResults::new();
    for (theme, shade) in THEMES {
        for (name, instruments) in cases {
            // As File > New makes them: clefs, brackets and numbers.
            let settings = NewDocument {
                instruments: instruments.to_vec(),
                measures: 4,
                ..NewDocument::default()
            };
            let held = settings.document().score;
            let Some(mut harness) = window(Some(held), theme, vec2(1000.0, 640.0)) else {
                return;
            };
            perform(&mut harness, Action::Instruments);
            scenes(&mut harness, name);
            harness.snapshot_or_create(format!("instruments_{name}_{shade}"));
            results.extend_harness(&mut harness);
        }
    }
}
