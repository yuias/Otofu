//! The New Score, File Info, Page Layout, Time Signature, Tuplet, Text, Tempo
//! Mark and Export PDF dialogs, driven through the window.

mod reference;
mod ui_font;

use eframe::egui::{
    self, Event, ImeEvent, Key, Modifiers, PointerButton, Theme,
    accesskit::{Role, Toggled},
    vec2,
};
use egui_kittest::{
    Harness, SnapshotResults,
    kittest::{NodeT, Queryable},
};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    dialogs::{
        new_score::{PAPERS, Wanted},
        pdf_export,
    },
    doc::Doc,
    editor::Editor,
    i18n::{Locale, Msg, tr, trf},
    menu::{self, Entry},
    prefs::{InstrumentNames, PdfExport, Prefs},
    style,
};
use otofu_drawlist::{Point, Rect};
use otofu_engrave::layout::MarkRole;
use otofu_model::{
    Beats, Chord, Command, Direction, DirectionAlign, DirectionKind, Duration, Ensemble,
    Event as Music, Instrument, Key as Signature, MeasureAttributes, NameLanguage, NoteValue,
    Pitch, Placement, Step, TimeSignature, TimeSymbol, TupletRatio,
};
use otofu_session::{KeyEvent, NewDocument};
use reference::HarnessExt;

const WINDOW: egui::Vec2 = vec2(900.0, 640.0);

/// The fonts, or `None` with a notice where the assets have not been fetched.
fn fonts() -> Option<Fonts> {
    match Fonts::load() {
        Ok(fonts) if ui_font::ui_font().is_some() => Some(fonts),
        _ => {
            eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
            None
        }
    }
}

fn harness(theme: Theme, fonts: &Fonts) -> Harness<'static, App> {
    sized(theme, WINDOW, fonts)
}

fn sized(theme: Theme, size: egui::Vec2, _fonts: &Fonts) -> Harness<'static, App> {
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    let app_fonts = Fonts::load().expect("the fonts loaded above");
    Locale::En.set();
    let mut harness = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| App::new(app_fonts, Prefs::default()));
    harness.run();
    harness
}

fn open(harness: &mut Harness<'_, App>, action: Action) {
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, action);
    harness.run();
}

/// The mouse and the dialog's own hover state out of the picture, for a snapshot.
fn settle(harness: &mut Harness<'_, App>) {
    harness.event(egui::Event::PointerGone);
    harness.run();
}

fn field<'a>(harness: &'a Harness<'_, App>, name: &'a str) -> egui_kittest::Node<'a> {
    harness.get_by_role_and_label(Role::TextInput, name)
}

/// Replaces what a text field holds.
fn type_into(harness: &mut Harness<'_, App>, name: &str, text: &str) {
    field(harness, name).click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    if text.is_empty() {
        harness.key_press(Key::Backspace);
    } else {
        field(harness, name).type_text(text);
    }
    harness.run();
}

/// Picks a row of the list of what to write for, scrolled into view first.
fn choose(harness: &mut Harness<'_, App>, name: &str) {
    harness
        .get_by_role_and_label(Role::RadioButton, name)
        .scroll_to_me();
    harness.run();
    click(harness, Role::RadioButton, name);
}

fn click(harness: &mut Harness<'_, App>, role: Role, name: &str) {
    harness.get_by_role_and_label(role, name).click();
    harness.run();
}

fn press(harness: &mut Harness<'_, App>, key: Key) {
    harness.key_press(key);
    harness.run();
}

fn type_text(harness: &mut Harness<'_, App>, text: &str) {
    harness.event(Event::Text(text.to_owned()));
    harness.run();
}

/// The instruments the dialog lists for the score, from the top.
fn listed(harness: &Harness<'_, App>) -> Vec<String> {
    harness
        .query_all_by_role(Role::ListItem)
        .map(|row| row.accesskit_node().label().unwrap().to_owned())
        .collect()
}

fn chosen(harness: &Harness<'_, App>, name: &str) -> bool {
    harness
        .get_by_role_and_label(Role::RadioButton, name)
        .accesskit_node()
        .toggled()
        == Some(Toggled::True)
}

/// What the dialog's choice of the language of names reads.
fn names_choice(harness: &Harness<'_, App>) -> String {
    harness
        .get_by_role_and_label(Role::ComboBox, tr(Msg::NamesLanguage))
        .value()
        .unwrap()
}

fn choose_names(harness: &mut Harness<'_, App>, choice: &str) {
    click(harness, Role::ComboBox, tr(Msg::NamesLanguage));
    click(harness, Role::MenuItem, choice);
}

fn part_names(harness: &Harness<'_, App>) -> Vec<String> {
    let score = harness.state().editor.doc().session().score();
    (0..score.parts.len())
        .map(|at| score.part_name(at))
        .collect()
}

fn score_json(harness: &Harness<'_, App>) -> String {
    serde_json::to_string(harness.state().editor.doc().session().score()).unwrap()
}

/// Makes an edit that the document counts as unsaved.
fn edit(harness: &mut Harness<'_, App>) {
    let doc = harness.state_mut().editor.doc_mut();
    let info = doc.session().score().info.clone();
    doc.session_mut()
        .apply(vec![Command::SetInfo { info }])
        .unwrap();
}

#[test]
fn new_score_clamps_and_builds_the_document() {
    // What a typed number becomes, with no window.
    let mut wanted = Wanted::default();
    assert_eq!(wanted.settings(), NewDocument::default());
    for (beats, unit, measures, want) in [
        ("99", "0", "1000", (32, 1, 999)),
        ("-3", "100", "0", (1, 64, 1)),
        ("", "abc", "NaN", (1, 1, 1)),
        (" 6.6 ", "2.4", "12.5", (7, 2, 13)),
        ("3", "8", "16", (3, 8, 16)),
    ] {
        wanted.beats = beats.to_owned();
        wanted.unit = unit.to_owned();
        wanted.measures = measures.to_owned();
        let settings = wanted.settings();
        assert_eq!(
            (settings.time.0, settings.time.1, settings.measures),
            want,
            "{beats:?} / {unit:?}, {measures:?}"
        );
    }
    wanted.paper = PAPERS.iter().position(|paper| paper.0 == "Letter").unwrap();
    assert_eq!(wanted.settings().page.width_mm, 215.9);
    wanted.landscape = true;
    let page = wanted.settings().page;
    assert_eq!((page.width_mm, page.height_mm), (279.4, 215.9));

    // The same through the window: choices made in the dialog become the new
    // document.
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);
    assert!(harness.state().dialog_open());
    choose(&mut harness, tr(Msg::InstrumentTreble));
    type_into(&mut harness, tr(Msg::NewBeats), "99");
    type_into(&mut harness, tr(Msg::NewUnit), "8");
    type_into(&mut harness, tr(Msg::NewMeasures), "12");
    harness
        .get_by_role_and_label(Role::ComboBox, tr(Msg::NewKey))
        .click();
    harness.run();
    // The list scrolls, and this is one of the rows in view when it opens.
    harness.get_by_label(tr(Msg::KeyFlats3)).click();
    harness.run();
    harness
        .get_by_role_and_label(Role::RadioButton, tr(Msg::NewLandscape))
        .click();
    harness.run();
    harness.get_by_label(tr(Msg::NewCreate)).click();
    harness.run();

    assert!(!harness.state().dialog_open());
    let wanted = NewDocument {
        instruments: vec![Instrument::TrebleStaff],
        names: NameLanguage::English,
        fifths: -3,
        time: (32, 8),
        symbol: TimeSymbol::Numeric,
        measures: 12,
        page: NewDocument::default().page.landscape(),
    };
    assert!(
        score_json(&harness) == serde_json::to_string(&wanted.document().score).unwrap(),
        "the dialog's choices are not what the document was built from"
    );
    let options = harness.state().editor.doc().session().options();
    assert_eq!(options.page.size, wanted.page);
    assert!(!harness.state().editor.doc().unsaved());
}

#[test]
fn new_score_cancel_leaves_nothing() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    let before = score_json(&harness);

    open(&mut harness, Action::New);
    choose(&mut harness, tr(Msg::InstrumentBass));
    type_into(&mut harness, tr(Msg::NewMeasures), "40");
    harness.get_by_label(tr(Msg::NewCancel)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(score_json(&harness), before);

    // The scrim's click and Escape cancel too.
    open(&mut harness, Action::New);
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(score_json(&harness), before);
    assert!(!harness.state().editor.doc().unsaved());
}

#[test]
fn new_score_asks_about_unsaved_changes_first() {
    let Some(fonts) = fonts() else { return };

    // Nothing to lose: the dialog opens at once.
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);
    assert!(harness.state().dialog_open() && !harness.state().asking());
    harness.get_by_label(tr(Msg::NewCancel)).click();
    harness.run();

    // Edits to lose: the prompt comes first, and Cancel ends it there.
    edit(&mut harness);
    open(&mut harness, Action::New);
    assert!(harness.state().asking() && !harness.state().dialog_open());
    harness.get_by_label(tr(Msg::AppUnsavedCancel)).click();
    harness.run();
    assert!(!harness.state().asking() && !harness.state().dialog_open());
    assert!(harness.state().editor.doc().unsaved());

    // Don't Save goes on to the dialog, and Create replaces the document.
    open(&mut harness, Action::New);
    harness.get_by_label(tr(Msg::AppUnsavedDontSave)).click();
    harness.run();
    assert!(harness.state().dialog_open() && !harness.state().asking());
    harness.get_by_label(tr(Msg::NewCreate)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert!(!harness.state().editor.doc().unsaved());
}

#[test]
fn new_score_list_closes_before_the_dialog_does() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);
    let paper = || tr(Msg::NewPaper);

    // Escape with a list open closes the list and keeps the dialog.
    harness
        .get_by_role_and_label(Role::ComboBox, paper())
        .click();
    harness.run();
    harness.get_by_label("JIS B5").click();
    harness.run();
    assert!(harness.state().dialog_open());
    assert_eq!(
        harness
            .get_by_role_and_label(Role::ComboBox, paper())
            .value()
            .as_deref(),
        Some("JIS B5")
    );
    harness
        .get_by_role_and_label(Role::ComboBox, paper())
        .click();
    harness.run();
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.state().dialog_open());
    assert!(harness.query_by_label("JIS B4").is_none());
}

#[test]
fn new_score_offers_the_ensembles() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);

    let mut names: Vec<&str> = Ensemble::all()
        .iter()
        .map(|ensemble| ensemble.names[0])
        .collect();
    assert_eq!(names.len(), 13);
    names.extend([
        tr(Msg::InstrumentTreble),
        tr(Msg::InstrumentBass),
        tr(Msg::NewChoose),
    ]);
    // Piano first and chosen, and the rest from the top as listed. Picking is
    // below the scrolled rows, in sight without scrolling.
    let tops: Vec<f32> = names
        .iter()
        .map(|name| {
            harness
                .get_by_role_and_label(Role::RadioButton, name)
                .rect()
                .top()
        })
        .collect();
    assert!(tops[..15].is_sorted_by(|a, b| a < b), "{tops:?}");
    assert!(tops[15] < WINDOW.y);
    assert!(chosen(&harness, "Piano"));
    assert_eq!(
        names.iter().filter(|name| chosen(&harness, name)).count(),
        1
    );
    assert_eq!(listed(&harness), ["Piano"]);

    // What the chosen row stands for is listed beside it.
    choose(&mut harness, "Piano Trio");
    assert_eq!(listed(&harness), ["Violin", "Cello", "Piano"]);
    choose(&mut harness, "Orchestra");
    assert_eq!(listed(&harness).len(), 24);
}

#[test]
fn new_score_creates_a_quartet() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);
    choose(&mut harness, "String Quartet");
    click(&mut harness, Role::Button, tr(Msg::NewCreate));
    assert!(!harness.state().dialog_open());
    assert_eq!(
        part_names(&harness),
        ["Violin I", "Violin II", "Viola", "Cello"]
    );
    let score = harness.state().editor.doc().session().score();
    // A bracket over the four, and one over the violins inside it.
    let mut spans: Vec<(usize, usize)> = score
        .groups
        .iter()
        .map(|group| (group.first, group.end))
        .collect();
    spans.sort_unstable();
    assert_eq!(spans, [(0, 2), (0, 4)]);
}

#[test]
fn new_score_takes_chosen_instruments() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);
    choose(&mut harness, "Flute and Piano");
    // Picking starts from the ensemble, with the search ready.
    click(&mut harness, Role::RadioButton, tr(Msg::NewChoose));
    assert_eq!(listed(&harness), ["Flute", "Piano"]);
    assert!(field(&harness, tr(Msg::PartsSearch)).is_focused());

    // Enter adds and stays; each goes to its place in the score.
    for text in ["cello", "violin"] {
        type_text(&mut harness, text);
        press(&mut harness, Key::Enter);
    }
    assert!(harness.state().dialog_open());
    assert_eq!(listed(&harness), ["Flute", "Violin", "Cello", "Piano"]);

    // One click adds none, a double click one: two of an instrument.
    click(&mut harness, Role::MenuItem, "Violin");
    assert_eq!(listed(&harness).len(), 4);
    let row = harness
        .get_by_role_and_label(Role::MenuItem, "Violin")
        .rect()
        .center();
    // Past the time of a double click since the click above.
    harness.step();
    harness.step();
    // Both clicks in one frame: the harness gives each queued event a frame of
    // its own, which takes longer than a double click may.
    for pressed in [true, false, true, false] {
        harness.input_mut().events.push(Event::PointerButton {
            pos: row,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    harness.run();
    assert_eq!(
        listed(&harness),
        ["Flute", "Violin", "Violin", "Cello", "Piano"]
    );

    // Move and remove.
    click(&mut harness, Role::ListItem, "Piano");
    click(&mut harness, Role::Button, tr(Msg::PartsUp));
    assert_eq!(
        listed(&harness),
        ["Flute", "Violin", "Violin", "Piano", "Cello"]
    );
    click(&mut harness, Role::Button, tr(Msg::PartsDown));
    click(&mut harness, Role::Button, tr(Msg::PartsDown));
    click(
        &mut harness,
        Role::Button,
        &trf(Msg::PartsRemove, &[("part", "Cello")]),
    );
    assert_eq!(listed(&harness), ["Flute", "Violin", "Violin", "Piano"]);

    // A plain staff has no place in the order, and goes last.
    type_into(&mut harness, tr(Msg::PartsSearch), "treble");
    press(&mut harness, Key::Enter);
    assert_eq!(
        listed(&harness).last().map(String::as_str),
        Some("Treble staff")
    );

    click(&mut harness, Role::Button, tr(Msg::NewCreate));
    assert!(!harness.state().dialog_open());
    assert_eq!(
        part_names(&harness),
        ["Flute", "Violin I", "Violin II", "Piano", ""]
    );
}

#[test]
fn new_score_without_an_instrument_cannot_be_created() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    let before = score_json(&harness);
    open(&mut harness, Action::New);
    click(&mut harness, Role::RadioButton, tr(Msg::NewChoose));
    click(
        &mut harness,
        Role::Button,
        &trf(Msg::PartsRemove, &[("part", "Piano")]),
    );
    assert!(listed(&harness).is_empty());
    let create = harness.get_by_role_and_label(Role::Button, tr(Msg::NewCreate));
    assert!(create.accesskit_node().is_disabled());
    create.click();
    harness.run();
    // Nor by Enter: from the list, from the search and from a field.
    press(&mut harness, Key::Enter);
    click(&mut harness, Role::TextInput, tr(Msg::PartsSearch));
    press(&mut harness, Key::Enter);
    click(&mut harness, Role::TextInput, tr(Msg::NewMeasures));
    press(&mut harness, Key::Enter);
    assert!(harness.state().dialog_open());
    assert_eq!(score_json(&harness), before);

    // One added, it can be.
    type_into(&mut harness, tr(Msg::PartsSearch), "tuba");
    press(&mut harness, Key::Enter);
    click(&mut harness, Role::Button, tr(Msg::NewCreate));
    assert!(!harness.state().dialog_open());
    assert_eq!(part_names(&harness), ["Tuba"]);
}

#[test]
fn new_score_opens_as_it_was_left() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);
    choose(&mut harness, "Wind Quintet");
    type_into(&mut harness, tr(Msg::NewMeasures), "24");
    click(&mut harness, Role::Button, tr(Msg::NewCancel));

    open(&mut harness, Action::New);
    assert!(chosen(&harness, "Wind Quintet"));
    assert_eq!(listed(&harness).len(), 5);
    assert_eq!(
        field(&harness, tr(Msg::NewMeasures)).value().as_deref(),
        Some("24")
    );

    // So are the instruments picked, after Create too.
    click(&mut harness, Role::RadioButton, tr(Msg::NewChoose));
    click(
        &mut harness,
        Role::Button,
        &trf(Msg::PartsRemove, &[("part", "Oboe")]),
    );
    let picked = listed(&harness);
    assert_eq!(picked.len(), 4);
    click(&mut harness, Role::Button, tr(Msg::NewCreate));
    assert!(!harness.state().dialog_open());
    open(&mut harness, Action::New);
    assert!(chosen(&harness, tr(Msg::NewChoose)));
    assert_eq!(listed(&harness), picked);
    // The search does not take the keys from the list the dialog opens on.
    assert!(!field(&harness, tr(Msg::PartsSearch)).is_focused());
}

#[test]
fn new_score_is_made_by_keyboard_alone() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);
    // The list has the keys as the dialog opens.
    for _ in 0..3 {
        press(&mut harness, Key::ArrowDown);
    }
    assert!(chosen(&harness, "String Quartet"));
    press(&mut harness, Key::Enter);
    assert!(!harness.state().dialog_open());
    assert_eq!(part_names(&harness).len(), 4);

    open(&mut harness, Action::New);
    // The arrows stop before picking.
    for _ in 0..20 {
        press(&mut harness, Key::ArrowDown);
    }
    assert!(chosen(&harness, tr(Msg::InstrumentBass)));
    for _ in 0..20 {
        press(&mut harness, Key::ArrowUp);
    }
    for _ in 0..3 {
        press(&mut harness, Key::ArrowDown);
    }
    // Tab goes to picking, which Enter starts from the ensemble.
    press(&mut harness, Key::Tab);
    assert!(
        harness
            .get_by_role_and_label(Role::RadioButton, tr(Msg::NewChoose))
            .is_focused()
    );
    press(&mut harness, Key::Enter);
    assert!(harness.state().dialog_open());
    assert_eq!(listed(&harness), ["Violin", "Violin", "Viola", "Cello"]);
    assert!(field(&harness, tr(Msg::PartsSearch)).is_focused());
    // With nothing typed Enter neither adds nor creates.
    press(&mut harness, Key::Enter);
    assert!(harness.state().dialog_open());
    assert_eq!(listed(&harness).len(), 4);
    type_text(&mut harness, "flute");
    press(&mut harness, Key::Enter);
    assert!(harness.state().dialog_open());
    assert_eq!(
        listed(&harness),
        ["Flute", "Violin", "Violin", "Viola", "Cello"]
    );

    // Tab goes on to what is picked, past the instruments.
    press(&mut harness, Key::Tab);
    assert!(
        harness
            .get_by_role_and_label(Role::ListBox, tr(Msg::PartsPanel))
            .is_focused()
    );
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::Delete);
    assert_eq!(listed(&harness), ["Flute", "Violin", "Viola", "Cello"]);
    // On Up, Enter moves and creates nothing, also at the end.
    press(&mut harness, Key::Tab);
    press(&mut harness, Key::Enter);
    assert!(harness.state().dialog_open());
    assert_eq!(listed(&harness), ["Violin", "Flute", "Viola", "Cello"]);
    press(&mut harness, Key::Enter);
    assert!(harness.state().dialog_open());

    // On a select Enter opens the list and creates nothing.
    harness
        .get_by_role_and_label(Role::ComboBox, tr(Msg::NamesLanguage))
        .focus();
    harness.run();
    press(&mut harness, Key::Enter);
    assert!(harness.state().dialog_open());
    harness.get_by_role_and_label(Role::MenuItem, "Italiano");
    press(&mut harness, Key::Escape);
    assert!(harness.state().dialog_open());

    // Anywhere else in the dialog it creates.
    click(&mut harness, Role::ListItem, "Cello");
    press(&mut harness, Key::Enter);
    assert!(!harness.state().dialog_open());
    assert_eq!(part_names(&harness).len(), 4);

    // It opens on what was picked, which the arrows do not replace.
    open(&mut harness, Action::New);
    assert!(
        harness
            .get_by_role_and_label(Role::ListBox, tr(Msg::PartsPanel))
            .is_focused()
    );
    let picked = listed(&harness);
    press(&mut harness, Key::ArrowUp);
    assert!(chosen(&harness, tr(Msg::NewChoose)));
    assert_eq!(listed(&harness), picked);
    // Escape leaves from the search field too.
    click(&mut harness, Role::TextInput, tr(Msg::PartsSearch));
    type_text(&mut harness, "tu");
    press(&mut harness, Key::Escape);
    assert!(!harness.state().dialog_open());
}

#[test]
fn new_score_offers_c_for_the_metres_it_stands_for() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);
    // Whether the button takes a click, and whether it is on.
    let button = |harness: &Harness<'_, App>| {
        let node = harness.get_by_role_and_label(Role::Button, tr(Msg::TimeAbbreviate));
        let node = node.accesskit_node();
        (!node.is_disabled(), node.toggled() == Some(Toggled::True))
    };
    let focused = |harness: &Harness<'_, App>| {
        harness
            .get_by_role_and_label(Role::Button, tr(Msg::TimeAbbreviate))
            .is_focused()
    };
    let time = |harness: &Harness<'_, App>| {
        let score = harness.state().editor.doc().session().score();
        score.parts[0].staves[0].measures[0].attributes.time.clone()
    };
    let numbers = |harness: &mut Harness<'_, App>, beats: &str, unit: &str| {
        type_into(harness, tr(Msg::NewBeats), beats);
        type_into(harness, tr(Msg::NewUnit), unit);
    };

    assert_eq!(button(&harness), (true, false));
    // Tab goes from the unit to the button and on to the measures.
    field(&harness, tr(Msg::NewUnit)).click();
    harness.run();
    press(&mut harness, Key::Tab);
    assert!(focused(&harness));
    // Enter turns it on and creates nothing.
    press(&mut harness, Key::Enter);
    assert!(harness.state().dialog_open());
    assert_eq!(button(&harness), (true, true));
    press(&mut harness, Key::Tab);
    assert!(field(&harness, tr(Msg::NewMeasures)).is_focused());

    // For another metre it is off and no stop for Tab, and the choice is kept.
    numbers(&mut harness, "3", "4");
    assert_eq!(button(&harness), (false, false));
    press(&mut harness, Key::Tab);
    assert!(!focused(&harness));
    field(&harness, tr(Msg::NewUnit)).click();
    harness.run();
    press(&mut harness, Key::Tab);
    assert!(field(&harness, tr(Msg::NewMeasures)).is_focused());
    numbers(&mut harness, "2", "2");
    assert_eq!(button(&harness), (true, true));
    click(&mut harness, Role::Button, tr(Msg::NewCreate));
    assert_eq!(
        time(&harness),
        Some(TimeSignature::new(2, 2).with_symbol(TimeSymbol::Cut))
    );

    // It opens as it was left, and another metre keeps its numbers.
    open(&mut harness, Action::New);
    assert_eq!(button(&harness), (true, true));
    numbers(&mut harness, "3", "4");
    click(&mut harness, Role::Button, tr(Msg::NewCreate));
    assert_eq!(time(&harness), Some(TimeSignature::new(3, 4)));

    open(&mut harness, Action::New);
    numbers(&mut harness, "4", "4");
    assert_eq!(button(&harness), (true, true));
    click(&mut harness, Role::Button, tr(Msg::NewCreate));
    assert_eq!(
        time(&harness),
        Some(TimeSignature::new(4, 4).with_symbol(TimeSymbol::Common))
    );

    // Turned off by a click, and Escape leaves from it.
    open(&mut harness, Action::New);
    click(&mut harness, Role::Button, tr(Msg::TimeAbbreviate));
    assert_eq!(button(&harness), (true, false));
    harness
        .get_by_role_and_label(Role::Button, tr(Msg::TimeAbbreviate))
        .focus();
    harness.run();
    press(&mut harness, Key::Escape);
    assert!(!harness.state().dialog_open());
}

#[test]
fn new_score_search_leaves_an_input_method_its_keys() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);
    click(&mut harness, Role::RadioButton, tr(Msg::NewChoose));
    harness.event(Event::Ime(ImeEvent::Preedit {
        text: "ちぇろ".to_owned(),
        active_range_chars: None,
    }));
    harness.run();
    // The Enter that accepts a candidate neither adds nor creates.
    press(&mut harness, Key::Enter);
    assert!(harness.state().dialog_open());
    assert_eq!(listed(&harness), ["Piano"]);
    harness.event(Event::Ime(ImeEvent::Commit("チェロ".to_owned())));
    harness.run();
    press(&mut harness, Key::Enter);
    assert!(harness.state().dialog_open());
    assert_eq!(listed(&harness), ["Cello", "Piano"]);
}

#[test]
fn new_score_keys_do_not_reach_the_panel_behind_it() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    // The panel's own list stands open.
    open(&mut harness, Action::Instruments);
    click(&mut harness, Role::Button, tr(Msg::PartsAdd));
    let before = score_json(&harness);
    open(&mut harness, Action::New);
    click(&mut harness, Role::RadioButton, tr(Msg::NewChoose));
    type_text(&mut harness, "cello");
    press(&mut harness, Key::Enter);
    assert_eq!(listed(&harness), ["Cello", "Piano"]);
    assert_eq!(score_json(&harness), before);
}

#[test]
fn new_score_keeps_the_language_of_names_only_once_created() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::New);
    assert_eq!(names_choice(&harness), tr(Msg::NamesInterface));
    choose_names(&mut harness, "Italiano");
    // The lists stay in the language of the interface.
    harness.get_by_role_and_label(Role::RadioButton, "Piano");
    assert_eq!(listed(&harness), ["Piano"]);
    click(&mut harness, Role::Button, tr(Msg::NewCancel));
    assert_eq!(harness.state().prefs.names, InstrumentNames::Interface);

    open(&mut harness, Action::New);
    assert_eq!(names_choice(&harness), tr(Msg::NamesInterface));
    choose_names(&mut harness, "Italiano");
    press(&mut harness, Key::Escape);
    assert!(!harness.state().dialog_open());
    assert_eq!(harness.state().prefs.names, InstrumentNames::Interface);

    open(&mut harness, Action::New);
    choose_names(&mut harness, "Italiano");
    choose(&mut harness, "String Quartet");
    click(&mut harness, Role::Button, tr(Msg::NewCreate));
    assert_eq!(harness.state().prefs.names, InstrumentNames::Italian);
    assert_eq!(
        part_names(&harness),
        ["Violino I", "Violino II", "Viola", "Violoncello"]
    );

    // It opens with the setting, also one made elsewhere.
    open(&mut harness, Action::New);
    assert_eq!(names_choice(&harness), "Italiano");
    click(&mut harness, Role::Button, tr(Msg::NewCancel));
    harness.state_mut().prefs.names = InstrumentNames::Japanese;
    open(&mut harness, Action::New);
    assert_eq!(names_choice(&harness), "日本語");
    click(&mut harness, Role::Button, tr(Msg::NewCreate));
    assert_eq!(part_names(&harness)[0], "ヴァイオリン I");
}

#[test]
fn new_score_shows_every_choice_in_a_tall_window() {
    let Some(fonts) = fonts() else { return };
    let tall = vec2(1280.0, 900.0);
    let mut harness = sized(Theme::Light, tall, &fonts);
    open(&mut harness, Action::New);
    let row = |name| {
        let node = harness.get_by_role_and_label(Role::RadioButton, name);
        node.rect()
    };
    // The last of the scrolled rows stands above picking, which is below them.
    assert!(row(tr(Msg::InstrumentBass)).bottom() <= row(tr(Msg::NewChoose)).top());
    let create = harness.get_by_role_and_label(Role::Button, tr(Msg::NewCreate));
    assert!(create.rect().bottom() <= tall.y);
}

#[test]
fn new_score_fits_a_small_window() {
    let Some(fonts) = fonts() else { return };
    let small = vec2(800.0, 600.0);
    let mut harness = sized(Theme::Light, small, &fonts);
    open(&mut harness, Action::New);
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, small);
    let fits = |harness: &Harness<'_, App>| {
        for node in [
            harness.get_by_label(tr(Msg::NewTitle)),
            harness.get_by_role_and_label(Role::Button, tr(Msg::NewCreate)),
            harness.get_by_role_and_label(Role::Button, tr(Msg::NewCancel)),
            harness.get_by_role_and_label(Role::ComboBox, tr(Msg::NamesLanguage)),
            harness.get_by_role_and_label(Role::RadioButton, tr(Msg::NewChoose)),
        ] {
            assert!(window.contains_rect(node.rect()), "{:?}", node.rect());
        }
    };
    fits(&harness);
    // The orchestra's 24, then picking with them.
    choose(&mut harness, "Orchestra");
    fits(&harness);
    click(&mut harness, Role::RadioButton, tr(Msg::NewChoose));
    assert_eq!(listed(&harness).len(), 24);
    fits(&harness);
    for name in [tr(Msg::PartsUp), tr(Msg::PartsDown)] {
        let button = harness.get_by_role_and_label(Role::Button, name);
        assert!(window.contains_rect(button.rect()), "{:?}", button.rect());
    }
}

#[test]
fn new_score_dialog_looks_right() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        let mut harness = harness(theme, &fonts);
        open(&mut harness, Action::New);
        settle(&mut harness);
        harness.snapshot_or_create(format!("new_score_{name}"));
        results.extend(harness.take_snapshot_results());

        // Picking, in the smallest window thought of.
        let mut harness = sized(theme, vec2(800.0, 600.0), &fonts);
        open(&mut harness, Action::New);
        choose(&mut harness, "String Quartet");
        click(&mut harness, Role::RadioButton, tr(Msg::NewChoose));
        type_text(&mut harness, "fl");
        settle(&mut harness);
        harness.snapshot_or_create(format!("new_score_choose_{name}"));
        results.extend(harness.take_snapshot_results());
    }
}

#[test]
fn page_layout_ok_is_one_undo() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    let before = harness
        .state()
        .editor
        .doc()
        .session()
        .view_options()
        .staff
        .space_mm;
    assert_eq!(before, 1.75);

    // OK with nothing changed is not an edit.
    open(&mut harness, Action::Layout);
    assert!(harness.state().dialog_open());
    harness.get_by_label(tr(Msg::LayoutOk)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    let doc = harness.state().editor.doc();
    assert!(!doc.session().can_undo());
    assert!(!doc.unsaved());

    open(&mut harness, Action::Layout);
    type_into(&mut harness, tr(Msg::LayoutStaff), "2.5");
    harness.get_by_label(tr(Msg::LayoutOk)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    let doc = harness.state().editor.doc();
    assert_eq!(doc.session().view_options().staff.space_mm, 2.5);
    assert!(doc.session().can_undo());
    assert!(doc.unsaved());

    harness.state_mut().editor.perform(Action::Undo);
    let doc = harness.state().editor.doc();
    assert_eq!(doc.session().view_options().staff.space_mm, 1.75);
    assert!(!doc.session().can_undo());
}

#[test]
fn file_info_ok_is_one_undo() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    assert!(!harness.state().editor.doc().session().can_undo());
    let before = harness.state().editor.doc().session().info().clone();
    assert!(before.title.is_none());

    open(&mut harness, Action::FileInfo);
    assert!(harness.state().dialog_open());
    // Typing starts in the title at once.
    assert!(field(&harness, tr(Msg::InfoTitle)).is_focused());
    type_into(&mut harness, tr(Msg::InfoTitle), "  Étude  ");
    type_into(&mut harness, tr(Msg::InfoComposer), "A. Writer");
    type_into(&mut harness, tr(Msg::InfoCopyright), "2026");
    harness.get_by_label(tr(Msg::InfoOk)).click();
    harness.run();
    assert!(!harness.state().dialog_open());

    // Trimmed, and all three at once.
    let info = harness.state().editor.doc().session().info().clone();
    assert_eq!(info.title.as_deref(), Some("Étude"));
    assert_eq!(info.composer.as_deref(), Some("A. Writer"));
    assert_eq!(info.copyright.as_deref(), Some("2026"));
    assert_eq!(info.id, before.id);
    assert!(harness.state().editor.doc().unsaved());

    // One undo takes every credit back.
    harness.state_mut().editor.perform(Action::Undo);
    let undone = harness.state().editor.doc().session().info().clone();
    assert!(undone.title.is_none() && undone.composer.is_none() && undone.copyright.is_none());
    assert!(!harness.state().editor.doc().session().can_undo());

    // The dialog reads the title block fresh: redo, then open it again.
    harness.state_mut().editor.perform(Action::Redo);
    open(&mut harness, Action::FileInfo);
    assert_eq!(
        field(&harness, tr(Msg::InfoTitle)).value().as_deref(),
        Some("Étude")
    );

    // OK with nothing changed, and Cancel, apply nothing.
    harness.get_by_label(tr(Msg::InfoOk)).click();
    harness.run();
    open(&mut harness, Action::FileInfo);
    type_into(&mut harness, tr(Msg::InfoTitle), "Another");
    harness.get_by_label(tr(Msg::InfoCancel)).click();
    harness.run();
    let held = harness.state().editor.doc().session().info().clone();
    assert_eq!(held.title.as_deref(), Some("Étude"));
    harness.state_mut().editor.perform(Action::Undo);
    assert!(!harness.state().editor.doc().session().can_undo());
    assert!(
        harness
            .state()
            .editor
            .doc()
            .session()
            .info()
            .title
            .is_none()
    );

    // Emptying a field clears the credit.
    harness.state_mut().editor.perform(Action::Redo);
    open(&mut harness, Action::FileInfo);
    type_into(&mut harness, tr(Msg::InfoTitle), "");
    harness.key_press(Key::Enter);
    harness.run();
    assert!(!harness.state().dialog_open());
    assert!(
        harness
            .state()
            .editor
            .doc()
            .session()
            .info()
            .title
            .is_none()
    );
}

#[test]
fn file_info_enter_while_composing_does_not_submit() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::FileInfo);
    type_into(&mut harness, tr(Msg::InfoTitle), "");
    harness.event(Event::Ime(ImeEvent::Preedit {
        text: "おんぷ".to_owned(),
        active_range_chars: None,
    }));
    harness.run();
    // An input method that passes on the Enter that picks a candidate.
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.state().dialog_open());

    harness.event(Event::Ime(ImeEvent::Commit("音符".to_owned())));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(
        harness
            .state()
            .editor
            .doc()
            .session()
            .info()
            .title
            .as_deref(),
        Some("音符")
    );
}

#[test]
fn file_info_is_the_last_item_of_the_context_menu() {
    let Some(fonts) = fonts() else { return };
    let harness = harness(Theme::Light, &fonts);
    let editor = &harness.state().editor;

    // Over nothing it is the whole menu, with no rule above it.
    let entries = menu::context(editor);
    assert!(matches!(
        entries.as_slice(),
        [Entry::Item(item)] if item.action == Action::FileInfo
    ));
    assert_eq!(Action::FileInfo.keys(true), ["⌘", "K"]);
}

#[test]
fn file_info_dialog_looks_right() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "file_info_light"),
        (Theme::Dark, "file_info_dark"),
    ] {
        let mut harness = harness(theme, &fonts);
        open(&mut harness, Action::FileInfo);
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

/// `pdf_export::show` alone in a window, with the answer it gave. Export in
/// the full window opens the native save panel, which a test cannot answer.
fn pdf_harness(
    theme: Theme,
    stored: PdfExport,
) -> Harness<'static, (pdf_export::Wanted, Option<pdf_export::Outcome>)> {
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    Locale::En.set();
    let mut harness = Harness::builder()
        .with_size(WINDOW)
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_ui_state(
            |ui, (wanted, answer)| {
                if let Some(outcome) = pdf_export::show(ui.ctx(), wanted) {
                    *answer = Some(outcome);
                }
            },
            (pdf_export::Wanted::new(&stored), None),
        );
    harness.run();
    harness
}

/// Whether the radio or checkbox called `name` is on.
fn is_on<S>(harness: &Harness<'_, S>, role: Role, name: &str) -> bool {
    harness
        .get_by_role_and_label(role, name)
        .accesskit_node()
        .toggled()
        == Some(Toggled::True)
}

#[test]
fn pdf_export_dialog() {
    let Some(_fonts) = fonts() else { return };

    let mut harness = pdf_harness(Theme::Light, PdfExport::default());
    assert!(is_on(&harness, Role::RadioButton, tr(Msg::PdfForPrint)));
    assert!(!is_on(&harness, Role::RadioButton, tr(Msg::PdfForScreen)));
    assert!(!is_on(&harness, Role::CheckBox, tr(Msg::PdfCropMarks)));
    harness
        .get_by_role_and_label(Role::RadioButton, tr(Msg::PdfForScreen))
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, tr(Msg::PdfBleed))
        .click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, tr(Msg::PdfBleed))
        .type_text("3");
    harness.run();
    harness
        .get_by_role_and_label(Role::CheckBox, tr(Msg::PdfCropMarks))
        .click();
    harness.run();
    harness.get_by_label(tr(Msg::PdfExport)).click();
    harness.run();
    assert_eq!(
        harness.state().1,
        Some(pdf_export::Outcome::Export(PdfExport {
            for_screen: true,
            bleed_mm: 3.0,
            crop_marks: true,
        }))
    );

    // A dialog opened on earlier choices shows them.
    let harness = pdf_harness(
        Theme::Light,
        PdfExport {
            for_screen: true,
            bleed_mm: 3.0,
            crop_marks: true,
        },
    );
    assert!(is_on(&harness, Role::RadioButton, tr(Msg::PdfForScreen)));
    assert!(is_on(&harness, Role::CheckBox, tr(Msg::PdfCropMarks)));

    let mut harness = pdf_harness(Theme::Light, PdfExport::default());
    harness
        .get_by_role_and_label(Role::CheckBox, tr(Msg::PdfCropMarks))
        .click();
    harness.run();
    harness.get_by_label(tr(Msg::PdfCancel)).click();
    harness.run();
    assert_eq!(harness.state().1, Some(pdf_export::Outcome::Cancel));
}

#[test]
fn pdf_export_opens_a_dialog_first() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    let before = harness.state().prefs.pdf;
    open(&mut harness, Action::ExportPdf);
    assert!(harness.state().dialog_open());
    harness
        .get_by_role_and_label(Role::CheckBox, tr(Msg::PdfCropMarks))
        .click();
    harness.run();
    harness.get_by_label(tr(Msg::PdfCancel)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(harness.state().prefs.pdf, before);
}

#[test]
fn pdf_export_dialog_looks_right() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "pdf_export_light"),
        (Theme::Dark, "pdf_export_dark"),
    ] {
        let mut harness = harness(theme, &fonts);
        open(&mut harness, Action::ExportPdf);
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

/// Holds the bars `first..=last` of the top staff, as clicks on its lines do.
fn hold_bars(harness: &mut Harness<'_, App>, first: usize, last: usize) {
    let on_bar = |harness: &Harness<'_, App>, measure: usize| {
        let staff = &harness.state().editor.doc().session().layout().pages[0].systems[0].staves[0];
        Point::new(staff.measures[measure].right - 2.5, staff.top + 3.0)
    };
    let (from, to) = (on_bar(harness, first), on_bar(harness, last));
    let editor = &mut harness.state_mut().editor;
    editor.click(from, false, false);
    if last != first {
        editor.click(to, true, false);
    }
    harness.run();
}

/// What the dialog's two fields show.
fn metre_shown(harness: &Harness<'_, App>) -> (String, String) {
    let unit = harness.get_by_role_and_label(Role::ComboBox, tr(Msg::NewUnit));
    (
        field(harness, tr(Msg::NewBeats)).value().unwrap(),
        unit.value().unwrap(),
    )
}

fn choose_unit(harness: &mut Harness<'_, App>, unit: &str) {
    harness
        .get_by_role_and_label(Role::ComboBox, tr(Msg::NewUnit))
        .click();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, unit).click();
    harness.run();
}

/// The metre each bar of the top staff states.
fn stated(harness: &Harness<'_, App>) -> Vec<Option<TimeSignature>> {
    let score = harness.state().editor.doc().session().score();
    score.parts[0].staves[0]
        .measures
        .iter()
        .map(|bar| bar.attributes.time.clone())
        .collect()
}

/// Puts `time` on the first bar of every staff, outside the undo history a test
/// goes on to count.
fn open_with_metre(harness: &mut Harness<'_, App>, time: TimeSignature) {
    let settings = NewDocument::default();
    let mut document = settings.document();
    for staff in &mut document.score.parts[0].staves {
        staff.measures[0].attributes = MeasureAttributes {
            time: Some(time.clone()),
            ..staff.measures[0].attributes.clone()
        };
    }
    let fonts = Fonts::load().expect("the fonts loaded above");
    let doc = Doc::recovered(&document.to_file(), "metre.otofu", &fonts).unwrap();
    harness.state_mut().editor = Editor::new(doc);
    harness.run();
}

/// Writes `events` as the first voice of bar `measure` of the top staff, then
/// opens the document afresh so that no undo step is left behind.
fn write_bar(harness: &mut Harness<'_, App>, measure: usize, events: Vec<Music>) {
    let mut document = harness.state().editor.doc().session().document().clone();
    document.score.parts[0].staves[0].measures[measure].voices[0].events = events;
    document.score.assign_ids();
    let fonts = Fonts::load().expect("the fonts loaded above");
    let doc = Doc::recovered(&document.to_file(), "bars.otofu", &fonts).unwrap();
    harness.state_mut().editor = Editor::new(doc);
    harness.run();
}

/// What plays each bar of the first part.
fn playing(harness: &Harness<'_, App>) -> Vec<Option<Instrument>> {
    let score = harness.state().editor.doc().session().score();
    (0..score.parts[0].measure_count())
        .map(|bar| score.instrument_at(0, bar))
        .collect()
}

/// The row of `instrument` in the list of the dialog.
fn offer<'a>(
    harness: &'a Harness<'_, App>,
    instrument: Instrument,
) -> Option<egui_kittest::Node<'a>> {
    harness.query_by_role_and_label(Role::MenuItem, instrument.row().names[0])
}

fn marked(harness: &Harness<'_, App>, instrument: Instrument) -> bool {
    let row = offer(harness, instrument).expect("the instrument is listed");
    row.accesskit_node().toggled() == Some(Toggled::True)
}

#[test]
fn switch_dialog_marks_what_plays() {
    use Instrument::*;
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    hold_bars(&mut harness, 1, 2);
    open(&mut harness, Action::ChangeInstrument);

    // The piano stands far down the list, which is scrolled to it.
    assert!(marked(&harness, Piano));
    let search = field(&harness, tr(Msg::PartsSearch)).rect();
    let piano = offer(&harness, Piano).unwrap().rect();
    assert!(
        piano.top() >= search.bottom() && piano.bottom() <= WINDOW.y,
        "{piano:?} under {search:?}"
    );

    // The plain staves cannot take bars, which drums can.
    for refused in [TrebleStaff, BassStaff] {
        assert!(offer(&harness, refused).is_none(), "{refused:?}");
    }
    for offered in [Percussion, DrumSet, Timpani] {
        assert!(offer(&harness, offered).is_some(), "{offered:?}");
    }
    type_text(&mut harness, "drum");
    assert!(offer(&harness, DrumSet).is_some());
    press(&mut harness, Key::Escape);

    // What plays already changes nothing, and the dialog closes.
    let before = score_json(&harness);
    open(&mut harness, Action::ChangeInstrument);
    offer(&harness, Piano).unwrap().click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(score_json(&harness), before);
    assert!(!harness.state().editor.doc().session().can_undo());

    // In a stretch of another instrument that one is marked.
    open(&mut harness, Action::ChangeInstrument);
    type_text(&mut harness, "marimba");
    press(&mut harness, Key::Enter);
    open(&mut harness, Action::ChangeInstrument);
    assert!(marked(&harness, Marimba));
    assert!(!marked(&harness, Vibraphone));
}

#[test]
fn switch_dialog_takes_enter_and_escape() {
    use Instrument::*;
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    hold_bars(&mut harness, 1, 2);
    let before = score_json(&harness);
    let unchanged = |harness: &Harness<'_, App>| {
        assert_eq!(score_json(harness), before);
        assert!(!harness.state().editor.doc().session().can_undo());
    };

    open(&mut harness, Action::ChangeInstrument);
    let search = field(&harness, tr(Msg::PartsSearch));
    assert!(search.accesskit_node().is_focused());
    // The keys of the page are not the page's while the dialog is open.
    for key in [Key::Delete, Key::Backspace, Key::ArrowUp, Key::R] {
        press(&mut harness, key);
    }
    unchanged(&harness);
    type_text(&mut harness, "oboe");
    press(&mut harness, Key::Escape);
    assert!(!harness.state().dialog_open());
    unchanged(&harness);

    // Enter on opening takes the mark, which is what plays: no system break
    // either, which the key would set on the page.
    open(&mut harness, Action::ChangeInstrument);
    press(&mut harness, Key::Enter);
    assert!(!harness.state().dialog_open());
    unchanged(&harness);

    // The Enter that accepts a word of an input method chooses nothing.
    open(&mut harness, Action::ChangeInstrument);
    harness.event(Event::Ime(ImeEvent::Preedit {
        text: "おーぼえ".to_owned(),
        active_range_chars: None,
    }));
    harness.run();
    press(&mut harness, Key::Enter);
    assert!(harness.state().dialog_open());
    unchanged(&harness);
    harness.event(Event::Ime(ImeEvent::Commit("オーボエ".to_owned())));
    harness.run();
    press(&mut harness, Key::Enter);
    assert!(!harness.state().dialog_open());
    assert_eq!(playing(&harness)[1..3], [Some(Oboe); 2]);

    // Nothing found, so nothing to take.
    open(&mut harness, Action::ChangeInstrument);
    type_text(&mut harness, "zzz");
    press(&mut harness, Key::Enter);
    assert!(harness.state().dialog_open());
    press(&mut harness, Key::Escape);

    // The best of all for this text is the treble staff, which the list leaves
    // out: the first match left is taken, a recorder known by that name.
    open(&mut harness, Action::ChangeInstrument);
    type_text(&mut harness, "treble");
    press(&mut harness, Key::Enter);
    assert!(!harness.state().dialog_open());
    assert_eq!(playing(&harness)[1..3], [Some(AltoRecorder); 2]);

    // One click chooses.
    open(&mut harness, Action::ChangeInstrument);
    type_text(&mut harness, "flute");
    offer(&harness, Flute).unwrap().click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(playing(&harness)[1..3], [Some(Flute); 2]);
    assert_eq!(playing(&harness)[3], Some(Piano));
}

#[test]
fn switch_dialog_is_in_the_snapshot() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "instrument_change_light"),
        (Theme::Dark, "instrument_change_dark"),
    ] {
        let mut harness = harness(theme, &fonts);
        hold_bars(&mut harness, 1, 2);
        open(&mut harness, Action::ChangeInstrument);
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

#[test]
fn time_signature_starts_from_the_metre_in_force() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    let offered = |harness: &Harness<'_, App>| {
        menu::context(&harness.state().editor)
            .iter()
            .any(|entry| matches!(entry, Entry::Item(item) if item.action == Action::TimeSignature))
    };
    assert!(!offered(&harness));
    // With no bars held there is nothing to ask about.
    open(&mut harness, Action::TimeSignature);
    assert!(!harness.state().dialog_open());

    hold_bars(&mut harness, 2, 2);
    assert!(offered(&harness));
    open(&mut harness, Action::TimeSignature);
    assert_eq!(metre_shown(&harness), ("4".to_owned(), "4".to_owned()));
    assert!(field(&harness, tr(Msg::NewBeats)).is_focused());
    type_into(&mut harness, tr(Msg::NewBeats), "6");
    choose_unit(&mut harness, "8");
    harness.get_by_label(tr(Msg::TimeOk)).click();
    harness.run();

    // From there on the new one is in force, and before it the old one.
    for (bar, want) in [(0, ("4", "4")), (3, ("6", "8"))] {
        hold_bars(&mut harness, bar, bar);
        open(&mut harness, Action::TimeSignature);
        assert_eq!(
            metre_shown(&harness),
            (want.0.to_owned(), want.1.to_owned())
        );
        harness.get_by_label(tr(Msg::TimeCancel)).click();
        harness.run();
    }

    // An additive metre is shown in its groups and common time as numbers, and
    // OK on either leaves it as it is written.
    let common = TimeSignature::new(4, 4).with_symbol(TimeSymbol::Common);
    for (time, want) in [
        (TimeSignature::grouped(vec![3, 2], 8), ("3+2", "8")),
        (common, ("4", "4")),
    ] {
        open_with_metre(&mut harness, time.clone());
        hold_bars(&mut harness, 0, 0);
        open(&mut harness, Action::TimeSignature);
        assert_eq!(
            metre_shown(&harness),
            (want.0.to_owned(), want.1.to_owned())
        );
        harness.key_press(Key::Enter);
        harness.run();
        assert!(!harness.state().dialog_open());
        assert!(!harness.state().editor.doc().session().can_undo());
        assert_eq!(stated(&harness)[0], Some(time));
    }

    // Common time opens ticked, and unticked it is written as numbers. A metre
    // no sign stands for shows none, and the tick is back with cut time.
    let ticked =
        |harness: &Harness<'_, App>| is_on(harness, Role::CheckBox, tr(Msg::TimeAbbreviate));
    open_with_metre(
        &mut harness,
        TimeSignature::new(4, 4).with_symbol(TimeSymbol::Common),
    );
    hold_bars(&mut harness, 0, 0);
    open(&mut harness, Action::TimeSignature);
    assert!(ticked(&harness));
    choose_unit(&mut harness, "2");
    assert!(!ticked(&harness));
    type_into(&mut harness, tr(Msg::NewBeats), "2");
    assert!(ticked(&harness));
    harness.get_by_label(tr(Msg::TimeOk)).click();
    harness.run();
    assert_eq!(
        stated(&harness)[0],
        Some(TimeSignature::new(2, 2).with_symbol(TimeSymbol::Cut))
    );
    open(&mut harness, Action::TimeSignature);
    harness.get_by_label(tr(Msg::TimeAbbreviate)).click();
    harness.run();
    harness.get_by_label(tr(Msg::TimeOk)).click();
    harness.run();
    assert_eq!(stated(&harness)[0], Some(TimeSignature::new(2, 2)));

    // Free time has no numbers, so the dialog starts from four-four.
    open_with_metre(&mut harness, TimeSignature::Free);
    hold_bars(&mut harness, 0, 0);
    open(&mut harness, Action::TimeSignature);
    assert_eq!(metre_shown(&harness), ("4".to_owned(), "4".to_owned()));
}

#[test]
fn custom_key_dialog_sets_the_signs_typed() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    hold_bars(&mut harness, 0, 0);
    let name = tr(Msg::CustomKeyTitle);
    open(&mut harness, Action::CustomKey);
    assert_eq!(field(&harness, name).value().unwrap(), "");

    // Enter does not submit what cannot be read.
    type_into(&mut harness, name, "H#");
    press(&mut harness, Key::Enter);
    assert!(harness.state().dialog_open());
    type_into(&mut harness, name, "Bb F#");
    press(&mut harness, Key::Enter);
    assert!(!harness.state().dialog_open());
    let score = harness.state().editor.doc().session().score();
    let key = score.parts[0].staves[0].measures[0].attributes.key.clone();
    assert_eq!(key, Signature::read("Bb F#"));

    // It opens with the signs, and OK then changes nothing.
    let before = score_json(&harness);
    open(&mut harness, Action::CustomKey);
    assert_eq!(field(&harness, name).value().unwrap(), "Bb F#");
    press(&mut harness, Key::Enter);
    assert!(!harness.state().dialog_open());
    assert_eq!(score_json(&harness), before);
}

#[test]
fn time_signature_sets_free_time() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    hold_bars(&mut harness, 0, 0);
    open(&mut harness, Action::TimeSignature);
    harness.get_by_label(tr(Msg::TimeFree)).click();
    harness.run();
    harness.get_by_label(tr(Msg::TimeOk)).click();
    harness.run();
    assert_eq!(stated(&harness)[0], Some(TimeSignature::Free));

    // It opens ticked, and OK then changes nothing.
    let before = score_json(&harness);
    open(&mut harness, Action::TimeSignature);
    assert!(is_on(&harness, Role::CheckBox, tr(Msg::TimeFree)));
    harness.key_press(Key::Enter);
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(score_json(&harness), before);
}

#[test]
fn time_signature_takes_beats_in_groups() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open_with_metre(&mut harness, TimeSignature::grouped(vec![3, 2], 8));
    hold_bars(&mut harness, 0, 0);
    open(&mut harness, Action::TimeSignature);
    assert_eq!(metre_shown(&harness).0, "3+2");
    type_into(&mut harness, tr(Msg::NewBeats), "2+3");
    harness.get_by_label(tr(Msg::TimeOk)).click();
    harness.run();
    assert_eq!(
        stated(&harness)[0],
        Some(TimeSignature::grouped(vec![2, 3], 8))
    );

    // While the beats cannot be read, neither OK nor Enter closes the dialog.
    open(&mut harness, Action::TimeSignature);
    type_into(&mut harness, tr(Msg::NewBeats), "3+");
    let ok = harness.get_by_label(tr(Msg::TimeOk));
    assert!(ok.accesskit_node().is_disabled());
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.state().dialog_open());
}

#[test]
fn time_signature_takes_a_number_typed_on_opening() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    hold_bars(&mut harness, 0, 0);
    open(&mut harness, Action::TimeSignature);
    field(&harness, tr(Msg::NewBeats)).type_text("3");
    harness.run();
    assert_eq!(metre_shown(&harness).0, "3", "not 43");
}

#[test]
fn time_signature_ok_is_one_undo() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    // Empty bars would stay one for one and only change their signature.
    for measure in [1, 2] {
        let value = otofu_model::Duration::new(NoteValue::Whole);
        let note = Chord::single(Pitch::new(Step::C, 0, 5), value);
        write_bar(&mut harness, measure, vec![Music::Chord(note)]);
    }
    let before = score_json(&harness);
    hold_bars(&mut harness, 1, 2);

    // OK with nothing changed, Escape and Cancel are no edits.
    open(&mut harness, Action::TimeSignature);
    harness.get_by_label(tr(Msg::TimeOk)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert!(!harness.state().editor.doc().session().can_undo());
    for cancel in [true, false] {
        open(&mut harness, Action::TimeSignature);
        type_into(&mut harness, tr(Msg::NewBeats), "3");
        if cancel {
            harness.get_by_label(tr(Msg::TimeCancel)).click();
        } else {
            harness.key_press(Key::Escape);
        }
        harness.run();
        assert!(!harness.state().dialog_open());
        assert!(!harness.state().editor.doc().session().can_undo());
    }
    assert_eq!(score_json(&harness), before);

    open(&mut harness, Action::TimeSignature);
    type_into(&mut harness, tr(Msg::NewBeats), "3");
    harness.key_press(Key::Enter);
    harness.run();
    assert!(!harness.state().dialog_open());
    // Two bars of four quarters make two of three and one of the two left over,
    // and the old metre comes back after them.
    let times = stated(&harness);
    assert_eq!(times[1], Some(TimeSignature::new(3, 4)));
    assert_eq!(times[4], Some(TimeSignature::new(4, 4)));
    let held: Vec<usize> = harness
        .state()
        .editor
        .picked_bars()
        .iter()
        .filter(|bar| bar.staff == 0)
        .map(|bar| bar.measure)
        .collect();
    assert_eq!(held, [1, 2, 3]);

    harness.state_mut().editor.perform(Action::Undo);
    assert_eq!(score_json(&harness), before);
    assert!(!harness.state().editor.doc().session().can_undo());
}

#[test]
fn time_signature_refusal_names_the_measure() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    // A quarter-note triplet on the second to fourth beats of the second bar,
    // which a barline of two-four would cut.
    let quarter = |tuplet: Option<(bool, bool)>| {
        let mut value = Duration::new(NoteValue::Quarter);
        if tuplet.is_some() {
            value = value.with_tuplet(TupletRatio::new(3, 2));
        }
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 5), value);
        (chord.tuplet_start, chord.tuplet_stop) = tuplet.unwrap_or_default();
        Music::Chord(chord)
    };
    let events = vec![
        quarter(None),
        quarter(Some((true, false))),
        quarter(Some((false, false))),
        quarter(Some((false, true))),
        quarter(None),
    ];
    write_bar(&mut harness, 1, events);
    let before = score_json(&harness);
    let revision = harness.state().editor.doc().session().revision();

    hold_bars(&mut harness, 0, 0);
    open(&mut harness, Action::TimeSignature);
    type_into(&mut harness, tr(Msg::NewBeats), "2");
    harness.get_by_label(tr(Msg::TimeOk)).click();
    harness.run();

    assert!(!harness.state().dialog_open());
    assert_eq!(
        harness.state().editor.status(),
        trf(Msg::StatusBarsCrossing, &[("number", "2")])
    );
    assert_eq!(score_json(&harness), before);
    assert_eq!(harness.state().editor.doc().session().revision(), revision);
}

#[test]
fn time_signature_dialog_looks_right() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "time_signature_light"),
        (Theme::Dark, "time_signature_dark"),
    ] {
        let mut harness = harness(theme, &fonts);
        hold_bars(&mut harness, 1, 1);
        open(&mut harness, Action::TimeSignature);
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

/// Enters an eighth at the start of the first bar with a key, which leaves it
/// selected and the editor entering.
fn strike_eighth(harness: &mut Harness<'_, App>) {
    strike_eighth_on(harness, 60);
}

fn strike_eighth_on(harness: &mut Harness<'_, App>, key: u8) {
    let editor = &mut harness.state_mut().editor;
    editor.choose_value(NoteValue::Eighth);
    editor.perform(Action::Enter);
    editor.key(KeyEvent::Down(key), true);
    editor.key(KeyEvent::Up(key), true);
    harness.run();
}

/// The ratio of each event of the first bar's first voice that is in a tuplet.
fn ratios(harness: &Harness<'_, App>) -> Vec<(u16, u16)> {
    let score = harness.state().editor.doc().session().score();
    score.parts[0].staves[0].measures[0].voices[0]
        .events
        .iter()
        .filter_map(|event| match event.duration() {
            Duration::Written { tuplet, .. } => tuplet,
            _ => None,
        })
        .map(|ratio| (ratio.actual, ratio.normal))
        .collect()
}

fn offers_tuplet(harness: &Harness<'_, App>) -> bool {
    menu::context(&harness.state().editor)
        .iter()
        .any(|entry| matches!(entry, Entry::Item(item) if item.action == Action::TupletOther))
}

fn numbers_shown(harness: &Harness<'_, App>) -> (String, String) {
    let shown = |name| field(harness, tr(name)).value().unwrap();
    (shown(Msg::TupletActual), shown(Msg::TupletNormal))
}

#[test]
fn tuplet_dialog_starts_at_three_in_two() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    // Nothing selected, then bars: there is nothing to make a tuplet of.
    for bars in [false, true] {
        if bars {
            hold_bars(&mut harness, 1, 1);
        }
        assert!(!offers_tuplet(&harness));
        open(&mut harness, Action::TupletOther);
        assert!(!harness.state().dialog_open());
    }

    strike_eighth(&mut harness);
    assert!(offers_tuplet(&harness));
    let before = score_json(&harness);
    for _ in 0..2 {
        open(&mut harness, Action::TupletOther);
        assert_eq!(numbers_shown(&harness), ("3".to_owned(), "2".to_owned()));
        assert!(field(&harness, tr(Msg::TupletActual)).is_focused());
        type_into(&mut harness, tr(Msg::TupletActual), "7");
        harness.get_by_label(tr(Msg::TimeCancel)).click();
        harness.run();
        assert!(!harness.state().dialog_open());
        assert_eq!(score_json(&harness), before);
    }
}

#[test]
fn tuplet_dialog_changes_the_ratio() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    strike_eighth(&mut harness);
    open(&mut harness, Action::TupletOther);
    type_into(&mut harness, tr(Msg::TupletActual), "5");
    type_into(&mut harness, tr(Msg::TupletNormal), "4");
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(ratios(&harness), [(5, 4); 5]);
    let five = score_json(&harness);

    assert!(offers_tuplet(&harness));
    open(&mut harness, Action::TupletOther);
    assert_eq!(numbers_shown(&harness), ("5".to_owned(), "4".to_owned()));
    type_into(&mut harness, tr(Msg::TupletActual), "3");
    type_into(&mut harness, tr(Msg::TupletNormal), "2");
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(ratios(&harness), [(3, 2); 3]);

    harness.state_mut().editor.perform(Action::Undo);
    assert_eq!(score_json(&harness), five);
}

#[test]
fn tuplet_dialog_ok_is_one_undo() {
    let Some(fonts) = fonts() else { return };
    // Numbers out of range are brought into it.
    for (entering, typed, want) in [
        (true, ("5", "4"), (5, 4)),
        (false, ("5", "4"), (5, 4)),
        (false, ("1", "3"), (2, 3)),
        (false, ("40", "8"), (16, 8)),
    ] {
        let mut harness = harness(Theme::Light, &fonts);
        // The stem goes down: the flag of an upward one keeps the next place as
        // far off within the tuplet as without it, and the caret would not move.
        strike_eighth_on(&mut harness, 72);
        if !entering {
            harness.state_mut().editor.perform(Action::Select);
        }
        let before = score_json(&harness);
        let caret = harness.state().editor.caret_line();

        open(&mut harness, Action::TupletOther);
        type_into(&mut harness, tr(Msg::TupletActual), typed.0);
        type_into(&mut harness, tr(Msg::TupletNormal), typed.1);
        harness.key_press(Key::Enter);
        harness.run();

        assert!(!harness.state().dialog_open());
        assert_eq!(ratios(&harness), vec![want; usize::from(want.0)]);
        // Entry goes on at the tuplet's next place.
        assert_eq!(entering, harness.state().editor.caret_line() != caret);
        harness.state_mut().editor.perform(Action::Undo);
        assert_eq!(score_json(&harness), before, "{typed:?}");
    }
}

#[test]
fn tuplet_dialog_takes_a_number_typed_on_opening() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    strike_eighth(&mut harness);
    open(&mut harness, Action::TupletOther);
    field(&harness, tr(Msg::TupletActual)).type_text("5");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(ratios(&harness), [(5, 2); 5], "not 35");
}

#[test]
fn tuplet_dialog_equal_numbers_change_nothing() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    strike_eighth(&mut harness);
    let before = score_json(&harness);
    let revision = harness.state().editor.doc().session().revision();

    open(&mut harness, Action::TupletOther);
    type_into(&mut harness, tr(Msg::TupletActual), "4");
    type_into(&mut harness, tr(Msg::TupletNormal), "4");
    harness.get_by_label(tr(Msg::TimeOk)).click();
    harness.run();

    assert!(!harness.state().dialog_open());
    assert_eq!(score_json(&harness), before);
    assert_eq!(harness.state().editor.doc().session().revision(), revision);
}

#[test]
fn tuplet_dialog_takes_no_character_from_option_nine() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    strike_eighth(&mut harness);
    // The press that opens the dialog, then the key still held. What the key
    // types differs by system and layout, and may be the digit itself.
    for (repeat, typed) in [(false, "9"), (true, "ª"), (true, "9")] {
        let key = Event::Key {
            key: Key::Num9,
            physical_key: Some(Key::Num9),
            pressed: true,
            repeat,
            modifiers: Modifiers {
                alt: true,
                ..Modifiers::NONE
            },
        };
        // Both in one frame, as the window delivers them; `Harness::event`
        // would give each a frame of its own.
        harness
            .input_mut()
            .events
            .extend([key, Event::Text(typed.to_owned())]);
        harness.run();
        assert_eq!(numbers_shown(&harness), ("3".to_owned(), "2".to_owned()));
    }
}

#[test]
fn tuplet_dialog_looks_right() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [(Theme::Light, "tuplet_light"), (Theme::Dark, "tuplet_dark")] {
        let mut harness = harness(theme, &fonts);
        strike_eighth(&mut harness);
        open(&mut harness, Action::TupletOther);
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

const KINDS: [Msg; 4] = [
    Msg::TextExpressive,
    Msg::TextTechnique,
    Msg::TextAlteration,
    Msg::TextDynamic,
];

/// The words of the first bar's first voice: text, italic and side.
fn words(harness: &Harness<'_, App>) -> Vec<(String, bool, Option<Placement>)> {
    let score = harness.state().editor.doc().session().score();
    score.parts[0].staves[0].measures[0].voices[0]
        .events
        .iter()
        .flat_map(Music::directions)
        .filter_map(|direction| match &direction.kind {
            DirectionKind::Words { text, italic, .. } => {
                Some((text.clone(), *italic, direction.placement))
            }
            _ => None,
        })
        .collect()
}

fn written(
    text: &str,
    italic: bool,
    placement: Option<Placement>,
) -> (String, bool, Option<Placement>) {
    (text.to_owned(), italic, placement)
}

/// The text field's value and the one kind chosen.
fn text_shown(harness: &Harness<'_, App>) -> (String, Msg) {
    let chosen: Vec<Msg> = KINDS
        .into_iter()
        .filter(|&kind| is_on(harness, Role::RadioButton, tr(kind)))
        .collect();
    assert_eq!(chosen.len(), 1);
    (
        field(harness, tr(Msg::TextTitle)).value().unwrap(),
        chosen[0],
    )
}

/// Clicks the one thing drawn in `role`, which picks it alone.
fn click_one(harness: &mut Harness<'_, App>, role: MarkRole) {
    let editor = &harness.state().editor;
    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    let marks: Vec<_> = editor
        .doc()
        .session()
        .within(0, whole)
        .into_iter()
        .filter(|target| target.role == role)
        .collect();
    assert_eq!(marks.len(), 1);
    let (mark, zoom) = (marks[0].rect, editor.zoom());
    let sheet = harness.state().page.sheet().expect("the page was drawn");
    let at = sheet.min
        + vec2(
            (mark.left + mark.right) / 2.0,
            (mark.top + mark.bottom) / 2.0,
        ) * zoom;
    harness.event(Event::PointerMoved(at));
    for pressed in [true, false] {
        harness.event(Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    harness.run();
    let picks = harness.state().editor.picks();
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].role, role);
}

#[test]
fn text_dialog_ok_is_one_undo() {
    let Some(fonts) = fonts() else { return };
    for (kind, italic, placement) in [
        (Msg::TextExpressive, true, Some(Placement::Below)),
        (Msg::TextTechnique, false, None),
        (Msg::TextAlteration, true, Some(Placement::Above)),
    ] {
        let mut harness = harness(Theme::Light, &fonts);
        // Right after entry: the note entered is still selected.
        strike_eighth(&mut harness);
        let before = score_json(&harness);
        let held = harness.state().editor.picks()[0].source;

        open(&mut harness, Action::Text);
        assert!(field(&harness, tr(Msg::TextTitle)).is_focused());
        assert_eq!(text_shown(&harness), (String::new(), Msg::TextExpressive));
        field(&harness, tr(Msg::TextTitle)).type_text("  dolce  ");
        harness.run();
        harness
            .get_by_role_and_label(Role::RadioButton, tr(kind))
            .click();
        harness.run();
        harness.get_by_label(tr(Msg::TimeOk)).click();
        harness.run();

        assert!(!harness.state().dialog_open());
        assert_eq!(words(&harness), [written("dolce", italic, placement)]);
        assert_eq!(harness.state().editor.picks()[0].source, held);
        harness.state_mut().editor.perform(Action::Undo);
        assert_eq!(score_json(&harness), before, "{kind:?}");
    }
}

#[test]
fn text_dialog_cancel_and_blank_change_nothing() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    // Nothing is selected, so there is nowhere for words to go.
    open(&mut harness, Action::Text);
    assert!(!harness.state().dialog_open());

    strike_eighth(&mut harness);
    let before = score_json(&harness);
    let revision = harness.state().editor.doc().session().revision();
    for answer in ["cancel", "escape", "enter", "spaces"] {
        open(&mut harness, Action::Text);
        // What was typed and cancelled does not come back.
        assert_eq!(text_shown(&harness), (String::new(), Msg::TextExpressive));
        match answer {
            "cancel" => {
                type_into(&mut harness, tr(Msg::TextTitle), "dolce");
                harness.get_by_label(tr(Msg::TimeCancel)).click();
            }
            "escape" => {
                type_into(&mut harness, tr(Msg::TextTitle), "dolce");
                harness.key_press(Key::Escape);
            }
            "enter" => harness.key_press(Key::Enter),
            _ => {
                type_into(&mut harness, tr(Msg::TextTitle), "   ");
                harness.get_by_label(tr(Msg::TimeOk)).click();
            }
        }
        harness.run();
        assert!(!harness.state().dialog_open(), "{answer}");
        assert_eq!(score_json(&harness), before, "{answer}");
        let now = harness.state().editor.doc().session().revision();
        assert_eq!(now, revision, "{answer}");
    }
}

#[test]
fn text_dialog_opens_on_the_words_held() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    strike_eighth(&mut harness);
    open(&mut harness, Action::Text);
    field(&harness, tr(Msg::TextTitle)).type_text("pizz.");
    harness.run();
    harness
        .get_by_role_and_label(Role::RadioButton, tr(Msg::TextTechnique))
        .click();
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    harness.state_mut().editor.perform(Action::Select);
    harness.run();
    let pizz = score_json(&harness);

    click_one(&mut harness, MarkRole::Direction);
    open(&mut harness, Action::Text);
    assert_eq!(
        text_shown(&harness),
        ("pizz.".to_owned(), Msg::TextTechnique)
    );
    // Selected whole, so that typing replaces it.
    field(&harness, tr(Msg::TextTitle)).type_text("arco");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(words(&harness), [written("arco", false, None)]);
    harness.state_mut().editor.perform(Action::Undo);
    assert_eq!(score_json(&harness), pizz);
    harness.run();

    // Emptied words are removed, and the mark let go.
    click_one(&mut harness, MarkRole::Direction);
    open(&mut harness, Action::Text);
    harness.key_press(Key::Backspace);
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(words(&harness).is_empty());
    assert!(harness.state().editor.picks().is_empty());
    harness.state_mut().editor.perform(Action::Undo);
    assert_eq!(score_json(&harness), pizz);
    harness.run();

    // With the note held rather than its words, more are added.
    click_one(&mut harness, MarkRole::Notehead);
    open(&mut harness, Action::Text);
    assert_eq!(text_shown(&harness), (String::new(), Msg::TextExpressive));
    field(&harness, tr(Msg::TextTitle)).type_text("dolce");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(
        words(&harness),
        [
            written("pizz.", false, None),
            written("dolce", true, Some(Placement::Below)),
        ]
    );
}

#[test]
fn text_dialog_enter_while_composing_does_not_submit() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    strike_eighth(&mut harness);
    open(&mut harness, Action::Text);
    harness.event(Event::Ime(ImeEvent::Preedit {
        text: "よわく".to_owned(),
        active_range_chars: None,
    }));
    harness.run();
    // An input method that passes on the Enter that picks a candidate.
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.state().dialog_open());

    harness.event(Event::Ime(ImeEvent::Commit("弱く".to_owned())));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(
        words(&harness),
        [written("弱く", true, Some(Placement::Below))]
    );
}

#[test]
fn text_dialog_looks_right() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [(Theme::Light, "text_light"), (Theme::Dark, "text_dark")] {
        let mut harness = harness(theme, &fonts);
        strike_eighth(&mut harness);
        open(&mut harness, Action::Text);
        field(&harness, tr(Msg::TextTitle)).type_text("dolce");
        harness.run();
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

/// What stands on the events of the first bar's first voice.
fn marks(harness: &Harness<'_, App>) -> Vec<Direction> {
    let score = harness.state().editor.doc().session().score();
    score.parts[0].staves[0].measures[0].voices[0]
        .events
        .iter()
        .flat_map(Music::directions)
        .cloned()
        .collect()
}

fn kinds(harness: &Harness<'_, App>) -> Vec<DirectionKind> {
    marks(harness).into_iter().map(|mark| mark.kind).collect()
}

fn allegro() -> DirectionKind {
    DirectionKind::Words {
        text: "Allegro".to_owned(),
        italic: false,
        bold: true,
        size: None,
    }
}

fn metronome(beat: NoteValue, dots: u8, per_minute: &str) -> DirectionKind {
    DirectionKind::Metronome {
        beat,
        dots,
        per_minute: per_minute.to_owned(),
        parentheses: false,
    }
}

/// The dialog's words, note value, rate and checkbox.
fn tempo_shown(harness: &Harness<'_, App>) -> (String, String, String, bool) {
    let beat = harness.get_by_role_and_label(Role::ComboBox, tr(Msg::TempoBeat));
    (
        field(harness, tr(Msg::TextTitle)).value().unwrap(),
        beat.value().unwrap(),
        field(harness, tr(Msg::TempoRate)).value().unwrap(),
        is_on(harness, Role::CheckBox, tr(Msg::TempoParentheses)),
    )
}

fn shown(text: &str, beat: &str, rate: &str) -> (String, String, String, bool) {
    (text.to_owned(), beat.to_owned(), rate.to_owned(), false)
}

fn ok(harness: &mut Harness<'_, App>) {
    harness.get_by_label(tr(Msg::TimeOk)).click();
    harness.run();
    assert!(!harness.state().dialog_open());
}

/// Puts "Allegro", a quarter and 120 on the note just entered, leaves entry
/// and lets everything go.
fn set_allegro(harness: &mut Harness<'_, App>) {
    strike_eighth(harness);
    open(harness, Action::Tempo);
    type_into(harness, tr(Msg::TextTitle), "Allegro");
    type_into(harness, tr(Msg::TempoRate), "120");
    ok(harness);
    harness.state_mut().editor.perform(Action::Select);
    harness.run();
}

#[test]
fn tempo_ok_is_one_undo() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    // Nothing is selected, so there is nowhere for a tempo to go.
    open(&mut harness, Action::Tempo);
    assert!(!harness.state().dialog_open());

    // Right after entry: the note entered is still selected.
    strike_eighth(&mut harness);
    let before = score_json(&harness);
    let held = harness.state().editor.picks()[0].source;
    for answer in ["cancel", "escape", "enter"] {
        open(&mut harness, Action::Tempo);
        assert!(field(&harness, tr(Msg::TextTitle)).is_focused());
        // What was typed and cancelled does not come back.
        assert_eq!(tempo_shown(&harness), shown("", "Quarter note", ""));
        match answer {
            "cancel" => {
                type_into(&mut harness, tr(Msg::TempoRate), "120");
                harness.get_by_label(tr(Msg::TimeCancel)).click();
            }
            "escape" => {
                type_into(&mut harness, tr(Msg::TextTitle), "Allegro");
                harness.key_press(Key::Escape);
            }
            _ => harness.key_press(Key::Enter),
        }
        harness.run();
        assert!(!harness.state().dialog_open(), "{answer}");
        assert_eq!(score_json(&harness), before, "{answer}");
    }

    open(&mut harness, Action::Tempo);
    field(&harness, tr(Msg::TextTitle)).type_text("Allegro");
    harness.run();
    type_into(&mut harness, tr(Msg::TempoRate), "120");
    // Enter submits from the rate field too.
    harness.key_press(Key::Enter);
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(
        kinds(&harness),
        [allegro(), metronome(NoteValue::Quarter, 0, "120")]
    );
    // Neither is aligned, so the engraver sets them side by side.
    assert!(marks(&harness).iter().all(|mark| mark.align.is_none()));
    assert_eq!(harness.state().editor.picks()[0].source, held);
    harness.state_mut().editor.perform(Action::Undo);
    assert_eq!(score_json(&harness), before);

    // The rate is free text, and the parentheses are a box to tick.
    open(&mut harness, Action::Tempo);
    type_into(&mut harness, tr(Msg::TempoRate), "c. 120");
    harness
        .get_by_role_and_label(Role::CheckBox, tr(Msg::TempoParentheses))
        .click();
    harness.run();
    ok(&mut harness);
    assert_eq!(
        kinds(&harness),
        [DirectionKind::Metronome {
            beat: NoteValue::Quarter,
            dots: 0,
            per_minute: "c. 120".to_owned(),
            parentheses: true,
        }]
    );
    harness.state_mut().editor.perform(Action::Undo);
    assert_eq!(score_json(&harness), before);
}

#[test]
fn tempo_enter_while_composing_does_not_submit() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    strike_eighth(&mut harness);
    open(&mut harness, Action::Tempo);
    harness.event(Event::Ime(ImeEvent::Preedit {
        text: "はやく".to_owned(),
        active_range_chars: None,
    }));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.state().dialog_open());

    harness.event(Event::Ime(ImeEvent::Commit("速く".to_owned())));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(!harness.state().dialog_open());
    let [DirectionKind::Words { text, .. }] = &kinds(&harness)[..] else {
        panic!("words alone: {:?}", kinds(&harness));
    };
    assert_eq!(text, "速く");
}

#[test]
fn tempo_starts_from_the_metre() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    for (time, beat) in [
        ((4, 4), "Quarter note"),
        ((2, 2), "Half note"),
        ((6, 8), "dotted Quarter note"),
    ] {
        open_with_metre(&mut harness, TimeSignature::new(time.0, time.1));
        hold_bars(&mut harness, 0, 0);
        open(&mut harness, Action::Tempo);
        assert_eq!(tempo_shown(&harness), shown("", beat, ""), "{time:?}");
        harness.get_by_label(tr(Msg::TimeCancel)).click();
        harness.run();
    }

    open(&mut harness, Action::Tempo);
    type_into(&mut harness, tr(Msg::TempoRate), "120");
    ok(&mut harness);
    assert_eq!(kinds(&harness), [metronome(NoteValue::Quarter, 1, "120")]);
    // Alone, so that it is not set after words put on the same note.
    assert_eq!(marks(&harness)[0].align, Some(DirectionAlign::Left));
}

/// The metronome mark's ink, or the words to its left: the one of the marks
/// drawn that is furthest right or left.
fn drawn_mark(harness: &Harness<'_, App>, rightmost: bool) -> egui::Pos2 {
    let editor = &harness.state().editor;
    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    let mut marks: Vec<_> = editor
        .doc()
        .session()
        .within(0, whole)
        .into_iter()
        .filter(|target| target.role == MarkRole::Direction)
        .map(|target| target.rect)
        .collect();
    marks.sort_by(|a, b| a.left.total_cmp(&b.left));
    let mark = if rightmost {
        marks.last()
    } else {
        marks.first()
    };
    let mark = mark.expect("a mark is drawn");
    let sheet = harness.state().page.sheet().expect("the page was drawn");
    sheet.min
        + vec2(
            (mark.left + mark.right) / 2.0,
            (mark.top + mark.bottom) / 2.0,
        ) * editor.zoom()
}

fn double_click(harness: &mut Harness<'_, App>, at: egui::Pos2) {
    harness.event(Event::PointerMoved(at));
    harness.run();
    for pressed in [true, false, true, false] {
        harness.event(Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    harness.run();
}

#[test]
fn tempo_opens_from_a_double_click_on_the_mark() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    // Each queued event is a frame of a quarter second, so two releases are
    // further apart than a double-click allows. Not by so much that one
    // double-click runs into the next.
    harness
        .ctx
        .options_mut(|options| options.input_options.max_double_click_delay = 0.6);
    set_allegro(&mut harness);
    let before = score_json(&harness);

    let at = drawn_mark(&harness, true);
    double_click(&mut harness, at);
    assert!(harness.state().dialog_open());
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(
        tempo_shown(&harness),
        shown("Allegro", "Quarter note", "120")
    );
    // Untouched, OK is no step: one undo takes back what was set before.
    ok(&mut harness);
    assert_eq!(score_json(&harness), before);

    double_click(&mut harness, at);
    type_into(&mut harness, tr(Msg::TempoRate), "132");
    ok(&mut harness);
    assert_eq!(
        kinds(&harness),
        [allegro(), metronome(NoteValue::Quarter, 0, "132")]
    );
    harness.state_mut().editor.perform(Action::Undo);
    assert_eq!(score_json(&harness), before);
    harness.run();

    // Edit Text is for words typed on the page, which a metronome mark is not.
    let page = harness.state().page.sheet().unwrap().min;
    let on_page = ((drawn_mark(&harness, true) - page) / harness.state().editor.zoom()).to_pos2();
    harness
        .state_mut()
        .editor
        .context(Point::new(on_page.x, on_page.y));
    assert!(!harness.state().editor.can_edit_text());

    // The words beside it are retyped where they stand.
    let words = drawn_mark(&harness, false);
    double_click(&mut harness, words);
    assert!(!harness.state().dialog_open());
    assert_eq!(harness.state().editor.typing().unwrap().text, "Allegro");
    harness.key_press(Key::Escape);
    harness.run();

    // While entering, a double-click enters notes.
    harness.state_mut().editor.perform(Action::Enter);
    harness.run();
    let at = drawn_mark(&harness, true);
    double_click(&mut harness, at);
    assert!(!harness.state().dialog_open());
}

#[test]
fn tempo_emptied_takes_it_off() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    set_allegro(&mut harness);
    let both = score_json(&harness);

    for (words, rate, left) in [
        ("", "120", vec![metronome(NoteValue::Quarter, 0, "120")]),
        ("Allegro", "", vec![allegro()]),
        ("  ", "", vec![]),
    ] {
        click_one(&mut harness, MarkRole::Notehead);
        open(&mut harness, Action::Tempo);
        assert_eq!(
            tempo_shown(&harness),
            shown("Allegro", "Quarter note", "120")
        );
        type_into(&mut harness, tr(Msg::TextTitle), words);
        type_into(&mut harness, tr(Msg::TempoRate), rate);
        ok(&mut harness);
        assert_eq!(kinds(&harness), left);
        harness.state_mut().editor.perform(Action::Undo);
        assert_eq!(score_json(&harness), both);
        harness.run();
    }
}

#[test]
fn tempo_keeps_a_value_not_listed() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    strike_eighth(&mut harness);
    let score = harness.state().editor.doc().session().score();
    let Music::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        panic!("a note was entered");
    };
    let command = Command::SetDirections {
        event: chord.id,
        directions: vec![Direction {
            kind: metronome(NoteValue::ThirtySecond, 2, "400"),
            placement: None,
            source_height: None,
            offset: Beats::default(),
            shift: 0,
            align: Some(DirectionAlign::Left),
        }],
    };
    let doc = harness.state_mut().editor.doc_mut();
    doc.session_mut().apply(vec![command]).unwrap();
    let before = score_json(&harness);
    let revision = harness.state().editor.doc().session().revision();

    let value = "double-dotted Thirty-second note";
    open(&mut harness, Action::Tempo);
    assert_eq!(tempo_shown(&harness), shown("", value, "400"));
    // Another value can be chosen, and the first one again.
    for choice in ["Half note", value] {
        harness
            .get_by_role_and_label(Role::ComboBox, tr(Msg::TempoBeat))
            .click();
        harness.run();
        let listed: Vec<String> = harness
            .get_all_by_role(Role::MenuItem)
            .map(|row| row.accesskit_node().label().unwrap_or_default())
            .collect();
        assert_eq!(listed.len(), 9);
        assert_eq!(listed[0], value);
        harness
            .get_by_role_and_label(Role::MenuItem, choice)
            .click();
        harness.run();
        assert_eq!(tempo_shown(&harness).1, choice);
    }
    ok(&mut harness);
    // The value it came with is kept, so there is no step.
    assert_eq!(harness.state().editor.doc().session().revision(), revision);
    assert_eq!(score_json(&harness), before);

    open(&mut harness, Action::Tempo);
    type_into(&mut harness, tr(Msg::TempoRate), "410");
    ok(&mut harness);
    assert_eq!(
        kinds(&harness),
        [metronome(NoteValue::ThirtySecond, 2, "410")]
    );
}

#[test]
fn tempo_looks_right() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [(Theme::Light, "tempo_light"), (Theme::Dark, "tempo_dark")] {
        let mut harness = harness(theme, &fonts);
        strike_eighth(&mut harness);
        open(&mut harness, Action::Tempo);
        field(&harness, tr(Msg::TextTitle)).type_text("Allegro");
        type_into(&mut harness, tr(Msg::TempoRate), "120");
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

/// A key going down with what it types, both in one frame as the window
/// delivers them. A key still down from before arrives as a repeat.
fn strike(
    harness: &mut Harness<'_, App>,
    (key, physical): (Key, Key),
    modifiers: Modifiers,
    typed: &str,
) {
    let press = Event::Key {
        key,
        physical_key: Some(physical),
        pressed: true,
        repeat: false,
        modifiers,
    };
    harness
        .input_mut()
        .events
        .extend([press, Event::Text(typed.to_owned())]);
    harness.run();
}

fn let_go(harness: &mut Harness<'_, App>, key: Key) {
    harness.input_mut().events.push(Event::Key {
        key,
        physical_key: Some(key),
        pressed: false,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    harness.run();
}

fn words_typed(harness: &Harness<'_, App>) -> String {
    field(harness, tr(Msg::TextTitle)).value().unwrap()
}

#[test]
fn opening_key_types_nothing_and_capitals_still_do() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };
    let x = (Key::X, Key::X);
    // Nothing is selected, so there is nowhere for either to go.
    strike(&mut harness, x, Modifiers::NONE, "x");
    assert!(!harness.state().dialog_open());
    let_go(&mut harness, Key::X);

    strike_eighth(&mut harness);
    for (modifiers, typed, tempo) in [(Modifiers::NONE, "x", false), (shift, "X", true)] {
        strike(&mut harness, x, modifiers, typed);
        // Only the Tempo Mark dialog has a rate.
        let rate = harness.query_by_label(tr(Msg::TempoRate));
        assert_eq!(rate.is_some(), tempo);
        assert!(field(&harness, tr(Msg::TextTitle)).is_focused());
        // Held down.
        for _ in 0..2 {
            strike(&mut harness, x, modifiers, typed);
        }
        assert_eq!(words_typed(&harness), "");
        // No composition can begin while it is.
        assert!(harness.output().platform_output.ime.is_none());
        // Another key is not affected, nor is Shift with it.
        strike(&mut harness, (Key::A, Key::A), shift, "A");
        strike(&mut harness, x, shift, "X");
        assert_eq!(words_typed(&harness), "A");
        let_go(&mut harness, Key::A);
        let_go(&mut harness, Key::X);
        assert!(harness.output().platform_output.ime.is_some());
        strike(&mut harness, x, Modifiers::NONE, "x");
        assert_eq!(words_typed(&harness), "Ax");
        let_go(&mut harness, Key::X);
        harness.key_press(Key::Escape);
        harness.run();
        assert!(!harness.state().dialog_open());

        // The release can be lost to another window.
        strike(&mut harness, x, modifiers, typed);
        harness.input_mut().events.push(Event::WindowFocused(false));
        harness.run();
        assert!(harness.output().platform_output.ime.is_some());
        strike(&mut harness, x, Modifiers::NONE, "x");
        assert_eq!(words_typed(&harness), "x");
        let_go(&mut harness, Key::X);
        harness.key_press(Key::Escape);
        harness.run();
    }

    // An input method can make anything of the logical key.
    strike(&mut harness, (Key::Y, Key::X), Modifiers::NONE, "ｘ");
    assert_eq!(words_typed(&harness), "");
    let_go(&mut harness, Key::X);
    harness.key_press(Key::Escape);
    harness.run();

    // Opened from the menu, no key is held back.
    open(&mut harness, Action::Text);
    strike(&mut harness, x, Modifiers::NONE, "x");
    assert_eq!(words_typed(&harness), "x");
    let_go(&mut harness, Key::X);
    harness.key_press(Key::Enter);
    harness.run();

    // Nor do the repeats replace the words the dialog opens with, selected.
    harness.state_mut().editor.perform(Action::Select);
    harness.run();
    click_one(&mut harness, MarkRole::Direction);
    strike(&mut harness, x, Modifiers::NONE, "x");
    strike(&mut harness, x, Modifiers::NONE, "x");
    assert_eq!(words_typed(&harness), "x");
    assert_eq!(text_shown(&harness).0, "x");
}

#[test]
fn opening_key_works_while_entering() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    strike_eighth(&mut harness);
    assert!(harness.state().editor.entering());
    let x = (Key::X, Key::X);
    strike(&mut harness, x, Modifiers::NONE, "x");
    assert_eq!(words_typed(&harness), "");
}

/// The dynamics of the first bar's first voice, as written.
fn dynamics(harness: &Harness<'_, App>) -> Vec<String> {
    kinds(harness)
        .into_iter()
        .filter_map(|kind| match kind {
            DirectionKind::Dynamic(text) => Some(text),
            _ => None,
        })
        .collect()
}

#[test]
fn dynamic_other_opens_with_its_kind() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::DynamicOther);
    assert!(!harness.state().dialog_open(), "nothing is selected");

    // Right after entry: the note entered is still selected.
    strike_eighth(&mut harness);
    harness
        .state_mut()
        .editor
        .perform(Action::Dynamic(Some("mf")));
    let marked = score_json(&harness);
    let held = harness.state().editor.picks()[0].source;
    let offered: Vec<Action> = menu::context(&harness.state().editor)
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::Submenu(menu) if matches!(menu.kind, menu::Kind::Plain(Msg::CtxDynamic)) => {
                Some(menu)
            }
            _ => None,
        })
        .flat_map(|menu| menu.entries)
        .filter_map(|entry| match entry {
            Entry::Item(item) => Some(item.action),
            _ => None,
        })
        .collect();
    assert_eq!(offered.last(), Some(&Action::DynamicOther));

    // Other… asks for the kind; Text… opens on the usual one, which the
    // dialog can change.
    for other in [true, false] {
        let (action, kind) = if other {
            (Action::DynamicOther, Msg::TextDynamic)
        } else {
            (Action::Text, Msg::TextExpressive)
        };
        open(&mut harness, action);
        assert!(field(&harness, tr(Msg::TextTitle)).is_focused());
        assert_eq!(text_shown(&harness), (String::new(), kind));
        field(&harness, tr(Msg::TextTitle)).type_text("più f");
        harness.run();
        harness
            .get_by_role_and_label(Role::RadioButton, tr(Msg::TextDynamic))
            .click();
        harness.run();
        harness.get_by_label(tr(Msg::TimeOk)).click();
        harness.run();

        assert!(!harness.state().dialog_open());
        assert_eq!(dynamics(&harness), ["più f"]);
        assert!(words(&harness).is_empty());
        assert_eq!(harness.state().editor.picks()[0].source, held);
        harness.state_mut().editor.perform(Action::Undo);
        assert_eq!(score_json(&harness), marked);
        harness.run();
    }
}

#[test]
fn dynamic_opens_from_a_double_click() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    harness
        .ctx
        .options_mut(|options| options.input_options.max_double_click_delay = 0.6);
    strike_eighth(&mut harness);
    open(&mut harness, Action::DynamicOther);
    field(&harness, tr(Msg::TextTitle)).type_text("più f");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    harness.state_mut().editor.perform(Action::Select);
    harness.run();
    let written = score_json(&harness);
    let revision = harness.state().editor.doc().session().revision();

    // On the word and on the letter, which are drawn apart.
    for rightmost in [false, true] {
        let at = drawn_mark(&harness, rightmost);
        double_click(&mut harness, at);
        assert!(harness.state().dialog_open(), "{rightmost}");
        assert!(harness.state().editor.typing().is_none());
        assert_eq!(text_shown(&harness), ("più f".to_owned(), Msg::TextDynamic));
        // Untouched, OK is no step.
        harness.key_press(Key::Enter);
        harness.run();
        assert_eq!(harness.state().editor.doc().session().revision(), revision);
    }

    let at = drawn_mark(&harness, true);
    double_click(&mut harness, at);
    field(&harness, tr(Msg::TextTitle)).type_text("sffz");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(dynamics(&harness), ["sffz"]);
    harness.state_mut().editor.perform(Action::Undo);
    assert_eq!(score_json(&harness), written);
    harness.run();

    // Emptied, it is removed and let go.
    let at = drawn_mark(&harness, true);
    double_click(&mut harness, at);
    harness.key_press(Key::Backspace);
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert!(dynamics(&harness).is_empty());
    assert!(harness.state().editor.picks().is_empty());
    harness.state_mut().editor.perform(Action::Undo);
    assert_eq!(score_json(&harness), written);
}

#[test]
fn dynamic_dialog_looks_right() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "dynamic_light"),
        (Theme::Dark, "dynamic_dark"),
    ] {
        let mut harness = harness(theme, &fonts);
        strike_eighth(&mut harness);
        open(&mut harness, Action::DynamicOther);
        field(&harness, tr(Msg::TextTitle)).type_text("più f");
        harness.run();
        settle(&mut harness);
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}

/// Enter on the focused select `name` opens its list and is no answer to the
/// dialog, which Escape then leaves open.
fn enter_opens(harness: &mut Harness<'_, App>, name: &str) {
    let select = harness.get_by_role_and_label(Role::ComboBox, name);
    let current = select.value().unwrap();
    select.focus();
    harness.run();
    press(harness, Key::Enter);
    assert!(harness.state().dialog_open(), "{name}");
    harness.get_by_role_and_label(Role::MenuItem, &current);
    press(harness, Key::Escape);
    assert!(harness.state().dialog_open(), "{name}");
}

#[test]
fn enter_on_the_tempo_beat_opens_it_and_answers_nothing() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    strike_eighth(&mut harness);
    open(&mut harness, Action::Tempo);
    enter_opens(&mut harness, tr(Msg::TempoBeat));
}

#[test]
fn enter_on_the_time_unit_opens_it_and_answers_nothing() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    hold_bars(&mut harness, 0, 0);
    open(&mut harness, Action::TimeSignature);
    enter_opens(&mut harness, tr(Msg::NewUnit));
}

#[test]
fn enter_on_the_layout_paper_opens_it_and_answers_nothing() {
    let Some(fonts) = fonts() else { return };
    let mut harness = harness(Theme::Light, &fonts);
    open(&mut harness, Action::Layout);
    enter_opens(&mut harness, tr(Msg::LayoutPaper));
}
