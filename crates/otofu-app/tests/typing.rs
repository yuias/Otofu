//! The rules of typing over a piece of text, driven through the editor with no
//! window: what opens it, what a commit sends and what leaves the score alone.
//! Lyrics typed along the notes are driven through the window, since what
//! matters there is the field, its keys and the input method.

mod ui_font;

use eframe::egui::{
    self, ImeEvent, Key, Modifiers, PointerButton, Pos2, Rect as Rect2, Theme, accesskit::Role,
    vec2,
};
use egui_kittest::{Harness, kittest::Queryable};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    doc::Doc,
    editor::{Editor, drawn},
    i18n::{Locale, Msg, tr, trf},
    menu::{self, Entry},
    prefs::Prefs,
    style,
};
use otofu_drawlist::{Point, Rect, TextAlign};
use otofu_engrave::{Target, layout::MarkRole};
use otofu_model::{
    Accidental, Beats, Chord, Command, Direction, DirectionKind, Enclosure, Event, Id, ScoreInfo,
    Syllabic, TimeSignature,
};
use otofu_session::{NewDocument, TypePlace, View};

/// A blank score with the title "Before" over its first system.
fn titled() -> Option<Editor> {
    let Ok(fonts) = Fonts::load() else {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
        return None;
    };
    Locale::En.set();
    let mut editor = Editor::new(Doc::new_blank(&NewDocument::default(), &fonts));
    let mut info = editor.doc().session().info().clone();
    info.title = Some("Before".to_owned());
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetInfo { info }])
        .expect("a title can be set");
    editor.settle(&changed);
    Some(editor)
}

fn everything(editor: &Editor) -> Vec<Target> {
    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    editor.doc().session().within(0, whole)
}

fn centre(target: &Target) -> Point {
    Point::new(
        (target.rect.left + target.rect.right) / 2.0,
        (target.rect.top + target.rect.bottom) / 2.0,
    )
}

/// Where the title is drawn.
fn title(editor: &Editor) -> Target {
    everything(editor)
        .into_iter()
        .find(|target| target.role == MarkRole::Heading && target.source.nth == ScoreInfo::TITLE)
        .expect("the title is drawn")
}

fn title_text(editor: &Editor) -> Option<String> {
    let info = editor.doc().session().info();
    info.title.clone()
}

/// Whether a single undo takes the title away and leaves nothing to undo after
/// it, which is what an edit that put nothing in the history looks like.
fn history_holds_only_the_title(editor: &mut Editor) -> bool {
    let session = editor.doc_mut().session_mut();
    session.undo().expect("the title can be undone");
    session.info().title.is_none() && !session.can_undo()
}

#[test]
fn double_click_on_a_title_opens_it() {
    let Some(mut editor) = titled() else { return };
    let target = title(&editor);
    let at = centre(&target);

    // Nothing is typed over where there is no text.
    editor.open_text(Point::new(4.0, 4.0));
    assert!(editor.typing().is_none());
    let staff = everything(&editor)
        .into_iter()
        .find(|target| target.role == MarkRole::StaffLine)
        .expect("the staff is drawn");
    editor.open_text(centre(&staff));
    assert!(editor.typing().is_none());

    editor.open_text(at);
    let typing = editor.typing().expect("the title opened");
    assert_eq!(typing.source, target.source);
    assert_eq!(typing.source.id, editor.doc().session().info().id);
    assert_eq!(typing.role, MarkRole::Heading);
    assert_eq!(typing.text, "Before");
    // A title is centred on its own middle, and what it stands over is the
    // box the engraver cleared for it.
    assert_eq!(typing.align, TextAlign::Center);
    assert!(typing.size > 0.0);
    assert!(!typing.font.family.is_empty());
    let (width, height) = (
        typing.rect.right - typing.rect.left,
        typing.rect.bottom - typing.rect.top,
    );
    assert!(width > 0.0 && height > 0.0);
    assert!((typing.rect.left + width / 2.0 - at.x).abs() < 0.5);
    assert!(typing.rect.top <= at.y && at.y <= typing.rect.bottom);
    // The ink under the field is not drawn, and the selection gives way.
    assert_eq!(editor.muted(), Some(drawn(target.source)));
    assert!(editor.picks().is_empty());
    assert_eq!(
        editor.status(),
        tr(Msg::StatusTyping).replace("{role}", "heading")
    );

    // Entering notes is not a mode in which a click opens text.
    editor.abandon_text();
    editor.perform(Action::Enter);
    editor.open_text(at);
    assert!(editor.typing().is_none());
}

#[test]
fn edit_text_is_offered_over_text_only() {
    let Some(mut editor) = titled() else { return };
    let offers = |editor: &Editor| {
        menu::context(editor)
            .iter()
            .any(|entry| matches!(entry, Entry::Item(item) if item.action == Action::EditText))
    };

    editor.context(Point::new(4.0, 4.0));
    assert!(!editor.can_edit_text());
    assert!(!offers(&editor));

    let staff = everything(&editor)
        .into_iter()
        .find(|target| target.role == MarkRole::StaffLine)
        .expect("the staff is drawn");
    editor.context(centre(&staff));
    assert!(!offers(&editor));

    let at = centre(&title(&editor));
    editor.context(at);
    assert!(offers(&editor));
    // The menu is worked out again every frame it is open, and a held pick
    // does not take the gate away.
    editor.context(at);
    assert!(offers(&editor));

    // Choosing it opens what a double-click there would.
    editor.perform(Action::EditText);
    let typing = editor.typing().expect("Edit Text opened the title");
    assert_eq!(typing.text, "Before");
    assert_eq!(typing.role, MarkRole::Heading);

    // While entering notes a click places one rather than opening text.
    editor.abandon_text();
    editor.perform(Action::Enter);
    editor.context(at);
    assert!(!offers(&editor));
}

#[test]
fn an_unchanged_text_applies_nothing() {
    let Some(mut editor) = titled() else { return };
    editor.take_redraw();
    editor.open_text(centre(&title(&editor)));
    assert!(editor.typing().is_some());

    editor.commit_text();
    assert!(editor.typing().is_none());
    assert_eq!(editor.muted(), None);
    assert_eq!(title_text(&editor).as_deref(), Some("Before"));
    assert!(!editor.take_redraw(), "nothing changed on the page");
    assert!(history_holds_only_the_title(&mut editor));
}

#[test]
fn retyping_a_title_replaces_it_in_one_step() {
    let Some(mut editor) = titled() else { return };
    editor.take_redraw();
    editor.open_text(centre(&title(&editor)));
    editor.typing_mut().unwrap().text = "After".to_owned();

    editor.commit_text();
    assert!(editor.typing().is_none());
    assert_eq!(title_text(&editor).as_deref(), Some("After"));
    assert!(editor.take_redraw());
    assert!(editor.picks().is_empty());
    assert_eq!(
        editor.status(),
        tr(Msg::StatusRetyped).replace("{text}", "After")
    );
    // One undo puts it back.
    editor.doc_mut().session_mut().undo().expect("undoable");
    assert_eq!(title_text(&editor).as_deref(), Some("Before"));
}

#[test]
fn emptying_a_title_clears_it() {
    let Some(mut editor) = titled() else { return };
    editor.take_redraw();
    let drawn_before = everything(&editor)
        .iter()
        .filter(|target| target.role == MarkRole::Heading)
        .count();
    editor.open_text(centre(&title(&editor)));
    editor.typing_mut().unwrap().text.clear();

    editor.commit_text();
    assert!(editor.typing().is_none());
    assert_eq!(title_text(&editor), None);
    assert!(editor.take_redraw());
    assert_eq!(editor.status(), tr(Msg::StatusCleared));
    // An empty credit is no credit: nothing is left on the page for it.
    let drawn_after = everything(&editor)
        .iter()
        .filter(|target| target.role == MarkRole::Heading)
        .count();
    assert!(drawn_after < drawn_before);
    editor.doc_mut().session_mut().undo().expect("undoable");
    assert_eq!(title_text(&editor).as_deref(), Some("Before"));
}

#[test]
fn abandoning_leaves_the_text_as_it_was() {
    let Some(mut editor) = titled() else { return };
    editor.take_redraw();
    editor.open_text(centre(&title(&editor)));
    editor.typing_mut().unwrap().text = "Never kept".to_owned();

    editor.abandon_text();
    assert!(editor.typing().is_none());
    // The ink is drawn again, and nothing reached the score or its history.
    assert_eq!(editor.muted(), None);
    assert_eq!(title_text(&editor).as_deref(), Some("Before"));
    assert!(!editor.take_redraw());
    assert!(history_holds_only_the_title(&mut editor));
}

#[test]
fn a_rehearsal_mark_is_retyped_in_place() {
    let Some(mut editor) = titled() else { return };
    let mark = |text: &str| DirectionKind::Rehearsal {
        text: text.to_owned(),
        enclosure: Enclosure::Rectangle,
    };
    let first = |editor: &Editor| {
        let score = editor.doc().session().score();
        score.parts[0].staves[0].measures[0].voices[0].events[0].clone()
    };
    let event = match first(&editor) {
        Event::Chord(chord) => chord.id,
        Event::Rest(rest) => rest.id,
    };
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetDirections {
            event,
            directions: vec![Direction {
                kind: mark("A"),
                placement: None,
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            }],
        }])
        .expect("a mark can be added");
    editor.settle(&changed);
    let target = everything(&editor)
        .into_iter()
        .find(|target| target.role == MarkRole::Direction)
        .expect("the mark is drawn");

    editor.open_text(centre(&target));
    let typing = editor.typing().expect("the mark opened");
    assert_eq!(typing.text, "A");
    assert_eq!(editor.muted(), Some(drawn(target.source)));
    editor.typing_mut().unwrap().text = "B".to_owned();
    editor.commit_text();

    assert_eq!(first(&editor).directions()[0].kind, mark("B"));
    // One undo puts the old letter back.
    editor.doc_mut().session_mut().undo().expect("undoable");
    assert_eq!(first(&editor).directions()[0].kind, mark("A"));
}

// Lyrics, in the window.

const WINDOW: egui::Vec2 = vec2(1280.0, 800.0);

/// Bars of four quarters each, with a page break before the bar `second_page`.
fn quarters(bars: usize, second_page: Option<usize>) -> String {
    let note = "<note><pitch><step>C</step><octave>5</octave></pitch>\
                <duration>1</duration><type>quarter</type></note>";
    let measures: String = (0..bars)
        .map(|bar| {
            let attributes = if bar == 0 {
                "<attributes><divisions>1</divisions>\
                 <time><beats>4</beats><beat-type>4</beat-type></time>\
                 <clef><sign>G</sign><line>2</line></clef></attributes>"
            } else {
                ""
            };
            let print = if second_page == Some(bar) {
                "<print new-page=\"yes\"/>"
            } else {
                ""
            };
            format!(
                "<measure number=\"{}\">{print}{attributes}{}</measure>",
                bar + 1,
                note.repeat(4)
            )
        })
        .collect();
    format!(
        "<?xml version=\"1.0\"?><score-partwise version=\"3.1\"><part-list>\
         <score-part id=\"P1\"><part-name>Voice</part-name></score-part></part-list>\
         <part id=\"P1\">{measures}</part></score-partwise>"
    )
}

/// A window over the MusicXML `xml`, or `None` where the fonts have not been
/// fetched.
fn window(name: &str, xml: &str) -> Option<Harness<'static, App>> {
    let fonts = match Fonts::load() {
        Ok(fonts) if ui_font::ui_font().is_some() => fonts,
        _ => {
            eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
            return None;
        }
    };
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    Locale::En.set();
    let path = std::env::temp_dir().join(format!(
        "otofu-app-lyrics-{}-{name}.musicxml",
        std::process::id()
    ));
    std::fs::write(&path, xml).unwrap();
    let opened = path.clone();
    let mut harness = Harness::builder()
        .with_size(WINDOW)
        .with_pixels_per_point(2.0)
        .with_theme(Theme::Light)
        // Each event is a frame of its own, and a double-click is two clicks
        // within a third of a second.
        .with_step_dt(0.05)
        .with_max_steps(20)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let mut app = App::new(fonts, Prefs::default());
            app.open_path(&opened).unwrap();
            app
        });
    harness.run();
    std::fs::remove_file(path).unwrap();
    Some(harness)
}

/// The first staff's chords, in order.
fn chords(harness: &Harness<'_, App>) -> Vec<Chord> {
    harness.state().editor.doc().session().score().parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices[0].events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord.clone()),
            Event::Rest(_) => None,
        })
        .collect()
}

/// Every syllable of a verse: which note has it, its text and its place in the
/// word.
fn verse(harness: &Harness<'_, App>, number: u8) -> Vec<(usize, String, Syllabic)> {
    chords(harness)
        .iter()
        .enumerate()
        .flat_map(|(note, chord)| {
            chord
                .lyrics
                .iter()
                .filter(|lyric| lyric.number == number)
                .map(move |lyric| (note, lyric.text.clone(), lyric.syllabic))
        })
        .collect()
}

fn syllables(of: &[(usize, &str, Syllabic)]) -> Vec<(usize, String, Syllabic)> {
    of.iter()
        .map(|&(note, text, syllabic)| (note, text.to_owned(), syllabic))
        .collect()
}

/// Which note the field stands at, of which verse, and what it holds.
fn stands(harness: &Harness<'_, App>) -> (usize, u8, String) {
    let typing = harness.state().editor.typing().expect("typing");
    let Some(TypePlace::Syllable { chord, verse }) = typing.along.as_ref().map(|along| along.at)
    else {
        panic!("not typing lyrics: {typing:?}");
    };
    let note = chords(harness)
        .iter()
        .position(|each| each.id == chord)
        .expect("the field stands at a note");
    (note, verse, typing.text.clone())
}

fn head(harness: &Harness<'_, App>, note: usize) -> Id {
    chords(harness)[note].notes[0].id
}

fn picked(harness: &Harness<'_, App>) -> Vec<Id> {
    let picks = harness.state().editor.picks();
    picks.iter().map(|pick| pick.source.id).collect()
}

fn score_json(harness: &Harness<'_, App>) -> String {
    serde_json::to_string(harness.state().editor.doc().session().score()).unwrap()
}

/// How many undo steps lead back to the score `before`.
fn steps_since(harness: &mut Harness<'_, App>, before: &str) -> usize {
    let mut steps = 0;
    while score_json(harness) != before {
        let session = harness.state_mut().editor.doc_mut().session_mut();
        session.undo().expect("a step leads back");
        steps += 1;
    }
    steps
}

/// Where a note's head is drawn, on the screen.
fn on_note(harness: &Harness<'_, App>, note: usize) -> Pos2 {
    let id = head(harness, note);
    let target = everything(&harness.state().editor)
        .into_iter()
        .find(|target| target.role == MarkRole::Notehead && target.source.id == id)
        .expect("the note is drawn on the page shown");
    screen(harness, centre(&target))
}

fn screen(harness: &Harness<'_, App>, at: Point) -> Pos2 {
    let sheet = harness.state().page.sheet().expect("the page was drawn");
    sheet.min + vec2(at.x, at.y) * harness.state().editor.zoom()
}

fn button(harness: &Harness<'_, App>, at: Pos2, button: PointerButton, pressed: bool) {
    harness.event(egui::Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    });
}

fn click(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.event(egui::Event::PointerMoved(at));
    button(harness, at, PointerButton::Primary, true);
    button(harness, at, PointerButton::Primary, false);
    harness.run();
}

/// A press and release of a key.
fn key_events(key: Key, modifiers: Modifiers) -> [egui::Event; 2] {
    [true, false].map(|pressed| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers,
    })
}

/// What one press gives: the key, then the text the system makes of it.
fn press_events(key: Key, modifiers: Modifiers, text: &str) -> Vec<egui::Event> {
    let [down, up] = key_events(key, modifiers);
    vec![down, egui::Event::Text(text.to_owned()), up]
}

fn press(harness: &mut Harness<'_, App>, key: Key) {
    press_with(harness, key, Modifiers::NONE);
}

fn press_with(harness: &mut Harness<'_, App>, key: Key, modifiers: Modifiers) {
    for event in key_events(key, modifiers) {
        harness.event(event);
    }
    harness.run();
}

/// Types letter by letter, as a keyboard with no input method does.
fn type_keys(harness: &mut Harness<'_, App>, text: &str) {
    for c in text.chars() {
        harness.event(egui::Event::Text(c.to_string()));
        harness.run();
    }
}

/// All the events in one frame.
fn at_once(harness: &mut Harness<'_, App>, events: impl IntoIterator<Item = egui::Event>) {
    harness.input_mut().events.extend(events);
    harness.step();
    harness.run();
}

fn text(of: &str) -> egui::Event {
    egui::Event::Text(of.to_owned())
}

fn preedit(of: &str) -> egui::Event {
    egui::Event::Ime(ImeEvent::Preedit {
        text: of.to_owned(),
        active_range_chars: None,
    })
}

/// What winit sends when a composition is confirmed, in one frame.
fn commit(of: &str) -> [egui::Event; 2] {
    [
        preedit(""),
        egui::Event::Ime(ImeEvent::Commit(of.to_owned())),
    ]
}

fn perform(harness: &mut Harness<'_, App>, action: Action) {
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, action);
    harness.run();
}

/// Selects a note by a click and opens its lyrics.
fn lyrics_at(harness: &mut Harness<'_, App>, note: usize) {
    let at = on_note(harness, note);
    click(harness, at);
    perform(harness, Action::Lyrics);
    focused(harness);
}

#[track_caller]
fn focused(harness: &Harness<'_, App>) {
    assert!(harness.state().editor.typing().is_some(), "typing");
    assert!(
        harness.get_by_role(Role::TextInput).is_focused(),
        "the field takes the keyboard"
    );
}

#[test]
fn lyrics_are_typed_along_the_notes() {
    let Some(mut harness) = window("along", &quarters(2, None)) else {
        return;
    };
    let before = score_json(&harness);

    let at = on_note(&harness, 0);
    harness.event(egui::Event::PointerMoved(at));
    button(&harness, at, PointerButton::Secondary, true);
    button(&harness, at, PointerButton::Secondary, false);
    harness.run();
    harness
        .get_by_role_and_label(Role::MenuItem, tr(Msg::CtxTextSigns))
        .hover();
    harness.run();
    harness
        .get_by_role_and_label(Role::MenuItem, tr(Msg::CtxLyrics))
        .click();
    harness.run();
    focused(&harness);
    assert_eq!(stands(&harness), (0, 1, String::new()));
    assert!(picked(&harness).is_empty());
    assert_eq!(
        harness.state().editor.status(),
        trf(Msg::StatusVerse, &[("number", "1")])
    );

    type_keys(&mut harness, "Twin-kle star");
    assert_eq!(stands(&harness), (2, 1, "star".to_owned()));
    // The syllables left behind are in already.
    assert_eq!(verse(&harness, 1).len(), 2);
    press(&mut harness, Key::Enter);
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(
        verse(&harness, 1),
        syllables(&[
            (0, "Twin", Syllabic::Begin),
            (1, "kle", Syllabic::End),
            (2, "star", Syllabic::Single),
        ])
    );
    assert_eq!(picked(&harness), [head(&harness, 2)]);

    lyrics_at(&mut harness, 3);
    for event in [preedit("さ"), preedit("さくら")] {
        harness.event(event);
        harness.run();
    }
    assert_eq!(verse(&harness, 1).len(), 3, "nothing while composing");
    at_once(&mut harness, commit("さくら"));
    press(&mut harness, Key::Enter);
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(
        verse(&harness, 1)[3..],
        syllables(&[
            (3, "さ", Syllabic::Single),
            (4, "く", Syllabic::Single),
            (5, "ら", Syllabic::Single),
        ])
    );
    // Three words typed, then さ and く in one batch and ら on leaving.
    assert_eq!(steps_since(&mut harness, &before), 5);
}

#[test]
fn lyrics_typed_in_one_frame_keep_their_order() {
    let Some(mut harness) = window("order", &quarters(3, None)) else {
        return;
    };
    lyrics_at(&mut harness, 0);

    let tab = key_events(Key::Tab, Modifiers::NONE);
    at_once(
        &mut harness,
        [text("a")].into_iter().chain(tab).chain([text("b")]),
    );
    focused(&harness);
    assert_eq!(stands(&harness), (4, 1, "b".to_owned()));
    assert_eq!(verse(&harness, 1), syllables(&[(0, "a", Syllabic::Single)]));

    // Shift+Space goes back, and its space is not typed.
    let mut events = press_events(Key::Space, Modifiers::SHIFT, " ");
    events.push(text("c"));
    at_once(&mut harness, events);
    assert_eq!(stands(&harness), (3, 1, "c".to_owned()));

    // The arrows look at the cursor left by what came before them.
    let right = key_events(Key::ArrowRight, Modifiers::NONE);
    at_once(&mut harness, right.into_iter().chain([text("d")]));
    assert_eq!(stands(&harness), (4, 1, "d".to_owned()));
    let left = key_events(Key::ArrowLeft, Modifiers::NONE);
    at_once(&mut harness, [text("e")].into_iter().chain(left));
    // The cursor was after the "e", so it only moves in the field.
    assert_eq!(stands(&harness).0, 4);

    let shift_tab = key_events(Key::Tab, Modifiers::SHIFT);
    at_once(&mut harness, shift_tab);
    assert_eq!(stands(&harness), (0, 1, "a".to_owned()));
    focused(&harness);
}

#[test]
fn lyrics_keys_put_spaces_and_dashes_inside_and_paste_spreads() {
    let Some(mut harness) = window("keys", &quarters(2, None)) else {
        return;
    };
    let before = score_json(&harness);
    lyrics_at(&mut harness, 0);

    type_keys(&mut harness, "1.");
    // Option+Space and Option+- on a Mac make text of their own.
    at_once(
        &mut harness,
        press_events(Key::Space, Modifiers::ALT, "\u{a0}"),
    );
    type_keys(&mut harness, "a");
    at_once(
        &mut harness,
        press_events(Key::Minus, Modifiers::ALT, "\u{2013}"),
    );
    // Where the layout has "-" on another key, its text tells.
    at_once(&mut harness, press_events(Key::Slash, Modifiers::ALT, "-"));
    // Ctrl+Space makes none.
    press_with(&mut harness, Key::Space, Modifiers::CTRL);
    assert_eq!(
        stands(&harness),
        (0, 1, "1.\u{a0}a\u{2013}\u{2013}\u{a0}".to_owned())
    );
    press(&mut harness, Key::Enter);
    assert_eq!(steps_since(&mut harness, &before), 1);

    lyrics_at(&mut harness, 0);
    harness.event(egui::Event::Paste("Twin-\nkle\r\nlit-tle".to_owned()));
    harness.run();
    assert_eq!(stands(&harness), (3, 1, "tle".to_owned()));
    press(&mut harness, Key::Enter);
    let texts: Vec<String> = verse(&harness, 1).into_iter().map(|s| s.1).collect();
    assert_eq!(texts, ["Twin", "kle", "lit", "tle"]);
    // The pasted words in one step, and the last one on leaving.
    assert_eq!(steps_since(&mut harness, &before), 2);

    // A text that runs out of notes leaves the field on the last one.
    lyrics_at(&mut harness, 6);
    harness.event(egui::Event::Paste("a b c d".to_owned()));
    harness.run();
    assert_eq!(stands(&harness), (7, 1, "b".to_owned()));
    assert_eq!(
        harness.state().editor.status(),
        trf(Msg::StatusLeftOver, &[("count", "2")])
    );
    press(&mut harness, Key::Enter);
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(picked(&harness), [head(&harness, 7)]);
}

/// The quarter-tone keys count by where they are, and the character Option or
/// Alt types with them goes nowhere from a selection.
#[test]
fn quarter_key_that_types_a_character_signs_the_note_and_types_nothing() {
    let Some(mut harness) = window("quarter", &quarters(1, None)) else {
        return;
    };
    let at = on_note(&harness, 0);
    click(&mut harness, at);
    let before = score_json(&harness);
    let [down, up] = key_events(Key::Equals, Modifiers::ALT).map(|event| match event {
        egui::Event::Key {
            physical_key,
            pressed,
            repeat,
            modifiers,
            ..
        } => egui::Event::Key {
            // What egui answers for a key that types something it has no name
            // for is the physical key, and a layout may name another.
            key: Key::Backslash,
            physical_key,
            pressed,
            repeat,
            modifiers,
        },
        other => other,
    });
    at_once(&mut harness, [down, text("\u{2260}"), up]);
    let note = &chords(&harness)[0].notes[0];
    assert_eq!(note.accidental, Some(Accidental::QuarterSharp));
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(steps_since(&mut harness, &before), 1);
}

#[test]
fn lyrics_typed_past_the_last_note_press_no_shortcut() {
    let Some(mut harness) = window("past", &quarters(1, None)) else {
        return;
    };
    lyrics_at(&mut harness, 2);
    let before = score_json(&harness);
    // R makes a rest, E enters notes and L turns stems.
    type_keys(&mut harness, "so long rest");
    assert_eq!(stands(&harness), (3, 1, "longrest".to_owned()));
    press(&mut harness, Key::Escape);
    let expected = [(2, "so", Syllabic::Single), (3, "long", Syllabic::Single)];
    assert_eq!(verse(&harness, 1), syllables(&expected));
    assert_eq!(steps_since(&mut harness, &before), 2);
}

#[test]
fn lyrics_composition_is_left_alone() {
    let Some(mut harness) = window("composing", &quarters(2, None)) else {
        return;
    };
    let before = score_json(&harness);
    lyrics_at(&mut harness, 1);
    for step in ["に", "にほ", "にほん"] {
        harness.event(preedit(step));
        harness.run();
    }

    // An input method that passes on the keys it used.
    at_once(&mut harness, press_events(Key::Space, Modifiers::NONE, " "));
    for key in [
        Key::Enter,
        Key::Backspace,
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::ArrowUp,
        Key::ArrowDown,
        Key::Tab,
        Key::Escape,
    ] {
        press(&mut harness, key);
        focused(&harness);
        assert_eq!(stands(&harness), (1, 1, "にほん".to_owned()), "{key:?}");
    }
    assert_eq!(score_json(&harness), before);

    // The cursor was not moved inside the composition, so the next step
    // replaces it whole.
    harness.event(preedit("日本"));
    harness.run();
    assert_eq!(stands(&harness), (1, 1, "日本".to_owned()));
    assert_eq!(score_json(&harness), before);
    at_once(&mut harness, commit("日本"));
    assert_eq!(stands(&harness), (2, 1, "本".to_owned()));
    assert_eq!(
        verse(&harness, 1),
        syllables(&[(1, "日", Syllabic::Single)])
    );
}

#[test]
fn lyrics_kana_commit_goes_on_without_losing_focus() {
    let Some(mut harness) = window("kana", &quarters(2, None)) else {
        return;
    };
    lyrics_at(&mut harness, 0);
    harness.event(preedit("さくら"));
    harness.run();

    harness.input_mut().events.extend(commit("さくら"));
    // The frame that cuts the text, and those in which the field has moved.
    for frame in 0..4 {
        harness.step();
        focused(&harness);
        let ime = harness.output().platform_output.ime;
        assert!(
            ime.is_some_and(|ime| !ime.should_interrupt_composition),
            "the input method stays on in frame {frame}: {ime:?}"
        );
    }
    assert_eq!(stands(&harness), (2, 1, "ら".to_owned()));

    // More without a click: the next kana goes to the next note.
    at_once(&mut harness, commit("さく"));
    focused(&harness);
    assert_eq!(stands(&harness), (4, 1, "く".to_owned()));

    // Backspace at the start pulls the kana back, and it stays whole.
    press(&mut harness, Key::ArrowLeft);
    assert_eq!(stands(&harness).0, 4);
    press(&mut harness, Key::Backspace);
    assert_eq!(stands(&harness), (3, 1, "さく".to_owned()));
    press(&mut harness, Key::Enter);
    let texts: Vec<String> = verse(&harness, 1).into_iter().map(|s| s.1).collect();
    assert_eq!(texts, ["さ", "く", "ら", "さく"]);
}

#[test]
fn lyrics_backspace_takes_along_what_was_opened_and_then_edited() {
    let Some(mut harness) = window("join", &quarters(2, None)) else {
        return;
    };
    lyrics_at(&mut harness, 0);
    type_keys(&mut harness, "Twin-kle");
    press(&mut harness, Key::Enter);
    let before = score_json(&harness);

    // Emptied: the first Backspace takes the selected text.
    lyrics_at(&mut harness, 1);
    press(&mut harness, Key::Backspace);
    assert_eq!(stands(&harness), (1, 1, String::new()));
    press(&mut harness, Key::Backspace);
    assert_eq!(stands(&harness), (0, 1, "Twin".to_owned()));
    press(&mut harness, Key::Enter);
    assert_eq!(
        verse(&harness, 1),
        syllables(&[(0, "Twin", Syllabic::Single)])
    );
    assert_eq!(steps_since(&mut harness, &before), 1);

    // Retyped with what was there as its end.
    lyrics_at(&mut harness, 1);
    type_keys(&mut harness, "ckle");
    press(&mut harness, Key::Home);
    press(&mut harness, Key::Backspace);
    assert_eq!(stands(&harness), (0, 1, "Twinckle".to_owned()));
    press(&mut harness, Key::Enter);
    assert_eq!(
        verse(&harness, 1),
        syllables(&[(0, "Twinckle", Syllabic::Single)])
    );
}

#[test]
fn lyrics_backspace_keeps_a_syllable_the_field_only_came_to() {
    let Some(mut harness) = window("join-cut", &quarters(2, None)) else {
        return;
    };
    lyrics_at(&mut harness, 0);
    type_keys(&mut harness, "a i");
    press(&mut harness, Key::Enter);

    // Composed over the first note, the rest goes on to the second, where it
    // begins as the syllable written there does.
    lyrics_at(&mut harness, 0);
    at_once(&mut harness, commit("ない"));
    assert_eq!(stands(&harness), (1, 1, "い".to_owned()));
    press(&mut harness, Key::Enter);
    lyrics_at(&mut harness, 0);
    at_once(&mut harness, commit("ない"));
    press(&mut harness, Key::Home);
    press(&mut harness, Key::Backspace);
    assert_eq!(stands(&harness), (0, 1, "ない".to_owned()));
    press(&mut harness, Key::Enter);
    let expected = [(0, "ない", Syllabic::Single), (1, "い", Syllabic::Single)];
    assert_eq!(verse(&harness, 1), syllables(&expected));
}

#[test]
fn lyrics_paste_over_the_whole_field_skips_no_note() {
    let Some(mut harness) = window("paste-front", &quarters(2, None)) else {
        return;
    };
    lyrics_at(&mut harness, 0);
    harness.event(egui::Event::Paste("\r\nTwin".to_owned()));
    harness.run();
    assert_eq!(stands(&harness), (0, 1, "Twin".to_owned()));
    // After what is there, the space counts, also in the frame it was typed in.
    at_once(
        &mut harness,
        [text("s"), egui::Event::Paste(" kle".to_owned())],
    );
    assert_eq!(stands(&harness), (1, 1, "kle".to_owned()));
    press(&mut harness, Key::Enter);
    let texts: Vec<String> = verse(&harness, 1).into_iter().map(|s| s.1).collect();
    assert_eq!(texts, ["Twins", "kle"]);
}

#[test]
fn lyrics_escape_drops_only_the_last() {
    let Some(mut harness) = window("escape", &quarters(2, None)) else {
        return;
    };
    let before = score_json(&harness);
    lyrics_at(&mut harness, 0);
    type_keys(&mut harness, "ab cd");
    press(&mut harness, Key::Escape);
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(
        verse(&harness, 1),
        syllables(&[(0, "ab", Syllabic::Single)])
    );
    assert_eq!(picked(&harness), [head(&harness, 1)]);
    assert_eq!(steps_since(&mut harness, &before), 1);
}

#[test]
fn lyrics_click_elsewhere_commits() {
    let Some(mut harness) = window("elsewhere", &quarters(2, None)) else {
        return;
    };
    lyrics_at(&mut harness, 0);
    type_keys(&mut harness, "la");
    let away = screen(&harness, Point::new(4.0, 4.0));
    click(&mut harness, away);
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(
        verse(&harness, 1),
        syllables(&[(0, "la", Syllabic::Single)])
    );
    assert_eq!(picked(&harness), [head(&harness, 0)]);

    // A click on another note selects it and does not take the field there.
    lyrics_at(&mut harness, 1);
    type_keys(&mut harness, "lo");
    let other = on_note(&harness, 6);
    click(&mut harness, other);
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(verse(&harness, 1).len(), 2);
    assert_eq!(picked(&harness), [head(&harness, 6)]);
}

#[test]
fn lyrics_end_before_a_menu_command() {
    let Some(mut harness) = window("command", &quarters(2, None)) else {
        return;
    };
    let before = score_json(&harness);
    lyrics_at(&mut harness, 0);
    type_keys(&mut harness, "one two");
    // Ends typing, then takes the last step back.
    perform(&mut harness, Action::Undo);
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(
        verse(&harness, 1),
        syllables(&[(0, "one", Syllabic::Single)])
    );
    assert_eq!(steps_since(&mut harness, &before), 1);

    // The palette leaves entry mode by a click, which ends typing too.
    let at = on_note(&harness, 0);
    click(&mut harness, at);
    perform(&mut harness, Action::Enter);
    let at = on_note(&harness, 0);
    harness.event(egui::Event::PointerMoved(at));
    button(&harness, at, PointerButton::Secondary, true);
    button(&harness, at, PointerButton::Secondary, false);
    harness.run();
    press(&mut harness, Key::Escape);
    perform(&mut harness, Action::Lyrics);
    type_keys(&mut harness, "in");
    harness
        .get_by_role_and_label(Role::Button, tr(Msg::ToolSelect))
        .click();
    harness.run();
    assert!(harness.state().editor.typing().is_none());
    assert!(!harness.state().editor.entering());
    assert_eq!(
        verse(&harness, 1),
        syllables(&[(0, "in", Syllabic::Single)])
    );

    // With a bar held, typing starts at its first note, and a change of view
    // ends it.
    let bar = {
        let session = harness.state().editor.doc().session();
        let staff = &session.layout().pages[0].systems[0].staves[0];
        Point::new(staff.measures[1].right - 1.0, staff.top + 4.0)
    };
    let at = screen(&harness, bar);
    harness.run_steps(10);
    click(&mut harness, at);
    assert!(harness.state().editor.holds_bars());
    perform(&mut harness, Action::Lyrics);
    assert_eq!(stands(&harness), (4, 1, String::new()));
    type_keys(&mut harness, "bar");
    let part = harness.state().editor.doc().session().score().parts[0].id;
    perform(&mut harness, Action::ShowView(View::Part(part)));
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(verse(&harness, 1).len(), 2);
    perform(&mut harness, Action::ShowView(View::Score));

    // Another file is asked for after the syllable is in, so it counts as
    // unsaved.
    lyrics_at(&mut harness, 1);
    type_keys(&mut harness, "new");
    perform(&mut harness, Action::Open);
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(verse(&harness, 1).len(), 3);
    assert!(harness.state().asking());
}

#[test]
fn lyrics_verse_by_arrow() {
    let Some(mut harness) = window("verse", &quarters(2, None)) else {
        return;
    };
    lyrics_at(&mut harness, 0);
    type_keys(&mut harness, "one");
    press(&mut harness, Key::ArrowDown);
    focused(&harness);
    assert_eq!(stands(&harness), (0, 2, String::new()));
    assert_eq!(
        harness.state().editor.status(),
        trf(Msg::StatusVerse, &[("number", "2")])
    );
    type_keys(&mut harness, "two");
    press(&mut harness, Key::ArrowUp);
    assert_eq!(stands(&harness), (0, 1, "one".to_owned()));
    assert_eq!(
        verse(&harness, 2),
        syllables(&[(0, "two", Syllabic::Single)])
    );
    // Selected whole, so typing replaces it.
    type_keys(&mut harness, "uno");
    press(&mut harness, Key::Enter);
    assert_eq!(
        verse(&harness, 1),
        syllables(&[(0, "uno", Syllabic::Single)])
    );
}

#[test]
fn lyrics_undo_in_the_field_stays_on_its_note() {
    let Some(mut harness) = window("undo", &quarters(2, None)) else {
        return;
    };
    lyrics_at(&mut harness, 0);
    type_keys(&mut harness, "ab c");
    assert_eq!(stands(&harness), (1, 1, "c".to_owned()));
    for _ in 0..3 {
        press_with(&mut harness, Key::Z, Modifiers::COMMAND);
        focused(&harness);
        let (note, _, held) = stands(&harness);
        assert_eq!(note, 1);
        assert!(held.is_empty() || held == "c", "{held:?}");
    }
    assert_eq!(stands(&harness).2, "", "the field's own typing is undone");
    assert_eq!(
        verse(&harness, 1),
        syllables(&[(0, "ab", Syllabic::Single)])
    );
}

#[test]
fn lyrics_double_click_opens_and_goes_on() {
    let Some(mut harness) = window("double", &quarters(2, None)) else {
        return;
    };
    lyrics_at(&mut harness, 0);
    type_keys(&mut harness, "Twin-kle star");
    press(&mut harness, Key::Enter);
    let before = score_json(&harness);
    let away = screen(&harness, Point::new(4.0, 4.0));
    click(&mut harness, away);

    let id = chords(&harness)[1].id;
    let syllable = everything(&harness.state().editor)
        .into_iter()
        .find(|target| target.role == MarkRole::Lyric && target.source.id == id)
        .expect("the syllable is drawn");
    let at = screen(&harness, centre(&syllable));
    // Past the time in which the click before would count towards it.
    harness.run_steps(10);
    harness.event(egui::Event::PointerMoved(at));
    harness.run();
    for pressed in [true, false, true, false] {
        button(&harness, at, PointerButton::Primary, pressed);
    }
    harness.run();
    focused(&harness);
    assert_eq!(stands(&harness), (1, 1, "kle".to_owned()));
    let editor = &harness.state().editor;
    assert_eq!(editor.muted(), Some(drawn(syllable.source)));

    // A space over an unchanged syllable only moves on.
    type_keys(&mut harness, " ");
    assert_eq!(stands(&harness), (2, 1, "star".to_owned()));
    assert_eq!(score_json(&harness), before);
    press(&mut harness, Key::Escape);

    // Edit Text in the page menu opens the same field.
    harness.run_steps(10);
    harness.event(egui::Event::PointerMoved(at));
    button(&harness, at, PointerButton::Secondary, true);
    button(&harness, at, PointerButton::Secondary, false);
    harness.run();
    harness
        .get_by_role_and_label(Role::MenuItem, tr(Msg::CtxEditText))
        .click();
    harness.run();
    focused(&harness);
    assert_eq!(stands(&harness), (1, 1, "kle".to_owned()));

    // Spaces that arrive together, as after a slow frame, each move on: the
    // first does not take the selected syllable out.
    let spaces: Vec<egui::Event> = (0..2)
        .flat_map(|_| press_events(Key::Space, Modifiers::NONE, " "))
        .collect();
    at_once(&mut harness, spaces);
    assert_eq!(score_json(&harness), before);
    assert_eq!(stands(&harness), (3, 1, String::new()));
}

#[test]
fn lyrics_field_follows_to_the_next_page() {
    let Some(mut harness) = window("pages", &quarters(2, Some(1))) else {
        return;
    };
    assert_eq!(harness.state().editor.doc().session().page_count(), 2);
    lyrics_at(&mut harness, 3);
    type_keys(&mut harness, "a ");
    assert_eq!(harness.state().editor.index(), 1);
    focused(&harness);
    let field = harness.get_by_role(Role::TextInput).rect();
    assert!(
        Rect2::from_min_size(Pos2::ZERO, WINDOW).contains_rect(field),
        "the field is in view: {field:?}"
    );
    type_keys(&mut harness, "b");
    assert_eq!(stands(&harness), (4, 1, "b".to_owned()));

    press_with(&mut harness, Key::Space, Modifiers::SHIFT);
    assert_eq!(harness.state().editor.index(), 0);
    focused(&harness);
    assert_eq!(stands(&harness), (3, 1, "a".to_owned()));
}

#[test]
fn lyrics_while_entering_keep_the_selection() {
    let Some(mut harness) = window("entering", &quarters(2, None)) else {
        return;
    };
    let at = on_note(&harness, 2);
    click(&mut harness, at);
    let held = head(&harness, 2);
    perform(&mut harness, Action::Enter);
    // Entering starts with nothing held; a right-click takes what it is on.
    let at = on_note(&harness, 2);
    harness.event(egui::Event::PointerMoved(at));
    button(&harness, at, PointerButton::Secondary, true);
    button(&harness, at, PointerButton::Secondary, false);
    harness.run();
    press(&mut harness, Key::Escape);
    assert_eq!(picked(&harness), [held]);
    assert!(harness.state().editor.entering());

    perform(&mut harness, Action::Lyrics);
    focused(&harness);
    assert_eq!(picked(&harness), [held]);
    type_keys(&mut harness, "a b");
    press(&mut harness, Key::Enter);
    assert_eq!(picked(&harness), [held]);
    assert!(harness.state().editor.entering());

    // Escape drops the field's text and does not leave entry mode.
    perform(&mut harness, Action::Lyrics);
    press(&mut harness, Key::Escape);
    assert!(harness.state().editor.typing().is_none());
    assert!(harness.state().editor.entering());

    // A click that enters a note puts the syllable in first.
    perform(&mut harness, Action::Lyrics);
    type_keys(&mut harness, "z");
    let at = on_note(&harness, 6);
    click(&mut harness, at);
    assert!(harness.state().editor.typing().is_none());
    assert!(verse(&harness, 1).iter().any(|s| s.1 == "z"));
}

/// What a key struck or held gives in one frame: the key and its text.
fn strike(harness: &mut Harness<'_, App>, logical: Key, physical: Key, repeat: bool, typed: &str) {
    at_once(
        harness,
        [
            egui::Event::Key {
                key: logical,
                physical_key: Some(physical),
                pressed: true,
                repeat,
                modifiers: Modifiers::NONE,
            },
            text(typed),
        ],
    );
}

fn let_go(harness: &mut Harness<'_, App>, key: Key) {
    let [_, up] = key_events(key, Modifiers::NONE);
    at_once(harness, [up]);
}

#[test]
fn opening_key_types_nothing_into_the_lyrics() {
    let Some(mut harness) = window("opening", &quarters(2, None)) else {
        return;
    };
    let at = on_note(&harness, 0);
    click(&mut harness, at);
    let before = score_json(&harness);

    // Held down.
    strike(&mut harness, Key::V, Key::V, false, "v");
    focused(&harness);
    for _ in 0..3 {
        strike(&mut harness, Key::V, Key::V, true, "v");
    }
    assert_eq!(stands(&harness), (0, 1, String::new()));
    // No composition can begin while it is.
    assert!(harness.output().platform_output.ime.is_none());
    let_go(&mut harness, Key::V);
    assert!(harness.output().platform_output.ime.is_some());
    // Struck again, it is a letter like any other.
    strike(&mut harness, Key::V, Key::V, false, "v");
    let_go(&mut harness, Key::V);
    assert_eq!(stands(&harness), (0, 1, "v".to_owned()));
    press(&mut harness, Key::Escape);
    assert_eq!(score_json(&harness), before);

    // Tapped, with an input method making something else of the logical key.
    let [down, up] = key_events(Key::V, Modifiers::NONE);
    at_once(&mut harness, [down, text("v"), up]);
    focused(&harness);
    assert_eq!(stands(&harness).2, "");
    press(&mut harness, Key::Escape);
    strike(&mut harness, Key::A, Key::V, false, "ｖ");
    assert_eq!(stands(&harness).2, "");
    // The release can be lost to another window.
    harness
        .input_mut()
        .events
        .push(egui::Event::WindowFocused(false));
    harness.run();
    assert!(harness.output().platform_output.ime.is_some());
    press(&mut harness, Key::Escape);

    // Opened from the menu, no key is held back.
    perform(&mut harness, Action::Lyrics);
    strike(&mut harness, Key::V, Key::V, false, "v");
    let_go(&mut harness, Key::V);
    assert_eq!(stands(&harness).2, "v");
    press(&mut harness, Key::Escape);

    // And while entering, on the note a right-click takes.
    perform(&mut harness, Action::Enter);
    let at = on_note(&harness, 2);
    harness.event(egui::Event::PointerMoved(at));
    button(&harness, at, PointerButton::Secondary, true);
    button(&harness, at, PointerButton::Secondary, false);
    harness.run();
    press(&mut harness, Key::Escape);
    strike(&mut harness, Key::V, Key::V, false, "v");
    strike(&mut harness, Key::V, Key::V, true, "v");
    assert_eq!(stands(&harness), (2, 1, String::new()));
    assert!(harness.state().editor.entering());
}

// Chord names, in the same field.

/// The first staff's chord names: the bar, the moment in it and what to type
/// for the name.
fn names(harness: &Harness<'_, App>) -> Vec<(usize, Beats, String)> {
    let staff = &harness.state().editor.doc().session().score().parts[0].staves[0];
    let mut names = Vec::new();
    for (bar, measure) in staff.measures.iter().enumerate() {
        let mut onset = Beats::default();
        for event in &measure.voices[0].events {
            for direction in event.directions() {
                if let DirectionKind::Harmony(name) = &direction.kind {
                    names.push((bar, onset + direction.offset, name.typed()));
                }
            }
            onset += event.whole_notes(&TimeSignature::new(4, 4));
        }
    }
    names
}

fn named(list: &[(usize, i64, &str)]) -> Vec<(usize, Beats, String)> {
    list.iter()
        .map(|&(bar, quarter, name)| (bar, Beats::new(quarter, 4), name.to_owned()))
        .collect()
}

/// The bar and quarter the field stands at, and what it holds.
fn chord_stands(harness: &Harness<'_, App>) -> (usize, i64, String) {
    let typing = harness.state().editor.typing().expect("typing");
    let Some(TypePlace::ChordName { measure, onset }) = typing.along.as_ref().map(|along| along.at)
    else {
        panic!("not typing chord names: {typing:?}");
    };
    let staff = &harness.state().editor.doc().session().score().parts[0].staves[0];
    let bar = staff
        .measures
        .iter()
        .position(|each| each.id == measure)
        .expect("the field stands at a bar");
    (bar, (onset * 4).to_integer(), typing.text.clone())
}

fn chords_at(harness: &mut Harness<'_, App>, note: usize) {
    let at = on_note(harness, note);
    click(harness, at);
    perform(harness, Action::ChordNames);
    focused(harness);
}

/// Where the ink of the chord name at `note` is, and where it is on the screen.
fn on_name(harness: &Harness<'_, App>, note: usize) -> (Target, Pos2) {
    let id = chords(harness)[note].id;
    let name = everything(&harness.state().editor)
        .into_iter()
        .find(|target| target.role == MarkRole::ChordSymbol && target.source.id == id)
        .expect("the chord name is drawn");
    let at = screen(harness, centre(&name));
    (name, at)
}

fn double_click(harness: &mut Harness<'_, App>, at: Pos2) {
    // Past the time in which a click before would count towards it.
    harness.run_steps(10);
    harness.event(egui::Event::PointerMoved(at));
    harness.run();
    for pressed in [true, false, true, false] {
        button(harness, at, PointerButton::Primary, pressed);
    }
    harness.run();
}

#[test]
fn chords_are_typed_along_the_beats() {
    let Some(mut harness) = window("chords", &quarters(2, None)) else {
        return;
    };
    let before = score_json(&harness);
    let at = on_note(&harness, 0);
    click(&mut harness, at);
    strike(&mut harness, Key::K, Key::K, false, "k");
    let_go(&mut harness, Key::K);
    focused(&harness);
    assert_eq!(chord_stands(&harness), (0, 0, String::new()));
    harness.get_by_role_and_label(Role::TextInput, tr(Msg::CtxChordNames));
    assert_eq!(
        harness.state().editor.status(),
        trf(Msg::StatusTyping, &[("role", "chord name")])
    );

    type_keys(&mut harness, "Cm7 F7");
    assert_eq!(chord_stands(&harness), (0, 1, "F7".to_owned()));
    press(&mut harness, Key::Enter);
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(names(&harness), named(&[(0, 0, "Cm7"), (0, 1, "F7")]));
    assert_eq!(picked(&harness), [head(&harness, 1)]);
    assert_eq!(steps_since(&mut harness, &before), 2);

    // Counting the steps left the staff bare. Tab and Shift+Tab go by the bar, the arrows by the beat; the keys of
    // verses and of pulling a syllable back do nothing.
    chords_at(&mut harness, 2);
    press(&mut harness, Key::Tab);
    assert_eq!(chord_stands(&harness), (1, 0, String::new()));
    press_with(&mut harness, Key::Tab, Modifiers::SHIFT);
    assert_eq!(chord_stands(&harness), (0, 0, String::new()));
    type_keys(&mut harness, "G");
    for key in [Key::ArrowDown, Key::ArrowUp] {
        press(&mut harness, key);
        assert_eq!(chord_stands(&harness), (0, 0, "G".to_owned()), "{key:?}");
    }
    press(&mut harness, Key::ArrowRight);
    assert_eq!(chord_stands(&harness), (0, 1, String::new()));
    press(&mut harness, Key::Backspace);
    assert_eq!(chord_stands(&harness), (0, 1, String::new()));
    press(&mut harness, Key::ArrowLeft);
    assert_eq!(chord_stands(&harness), (0, 0, "G".to_owned()));
    press(&mut harness, Key::Escape);

    // A hyphen is part of a name, and a pasted text is spread over the beats.
    chords_at(&mut harness, 4);
    harness.event(egui::Event::Paste("Cm7-5\r\nBbmaj7/D  N.C.".to_owned()));
    harness.run();
    press(&mut harness, Key::Enter);
    assert_eq!(
        names(&harness)[1..],
        named(&[(1, 0, "Cm7(b5)"), (1, 1, "Bbmaj7/D"), (1, 2, "N.C.")])
    );

    // A pasted text with no beat left leaves the field on the last one.
    chords_at(&mut harness, 6);
    harness.event(egui::Event::Paste("Dm Em F".to_owned()));
    harness.run();
    assert_eq!(chord_stands(&harness), (1, 3, "Em".to_owned()));
    press(&mut harness, Key::Enter);
    assert_eq!(picked(&harness), [head(&harness, 7)]);

    // While entering, the field leaves the selection alone.
    let at = on_note(&harness, 2);
    click(&mut harness, at);
    let held = picked(&harness);
    perform(&mut harness, Action::Enter);
    harness.event(egui::Event::PointerMoved(at));
    button(&harness, at, PointerButton::Secondary, true);
    button(&harness, at, PointerButton::Secondary, false);
    harness.run();
    press(&mut harness, Key::Escape);
    strike(&mut harness, Key::K, Key::K, false, "k");
    let_go(&mut harness, Key::K);
    type_keys(&mut harness, "A");
    press(&mut harness, Key::Enter);
    assert_eq!(picked(&harness), held);
    assert!(harness.state().editor.entering());
    assert!(names(&harness).contains(&named(&[(0, 2, "A")])[0]));
}

#[test]
fn chords_refused_text_stays_and_says_why() {
    let Some(mut harness) = window("refused", &quarters(2, None)) else {
        return;
    };
    let before = score_json(&harness);
    let refused = tr(Msg::StatusNotChord);
    let typing = trf(Msg::StatusTyping, &[("role", "chord name")]);

    // With a key the text stays in the field.
    chords_at(&mut harness, 0);
    type_keys(&mut harness, "Hm");
    assert_eq!(harness.state().editor.status(), typing);
    for (key, modifiers) in [
        (Key::Enter, Modifiers::NONE),
        (Key::Tab, Modifiers::NONE),
        (Key::Space, Modifiers::SHIFT),
    ] {
        press_with(&mut harness, key, modifiers);
        assert_eq!(chord_stands(&harness), (0, 0, "Hm".to_owned()), "{key:?}");
        assert_eq!(harness.state().editor.status(), refused, "{key:?}");
    }
    // A space says so at once, and a change takes the message back.
    press(&mut harness, Key::Backspace);
    assert_eq!(harness.state().editor.status(), typing);
    type_keys(&mut harness, "m ");
    assert_eq!(chord_stands(&harness), (0, 0, "Hm ".to_owned()));
    assert_eq!(harness.state().editor.status(), refused);
    assert_eq!(score_json(&harness), before);
    press(&mut harness, Key::Escape);
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(score_json(&harness), before);

    // In the middle of a text, what went before is in and the field stays.
    chords_at(&mut harness, 0);
    harness.event(egui::Event::Paste("C G7 | Am".to_owned()));
    harness.run();
    assert_eq!(names(&harness), named(&[(0, 0, "C"), (0, 1, "G7")]));
    assert_eq!(chord_stands(&harness), (0, 2, "| Am".to_owned()));
    assert_eq!(harness.state().editor.status(), refused);
    // A click elsewhere drops it.
    let at = on_note(&harness, 5);
    click(&mut harness, at);
    assert!(harness.state().editor.typing().is_none());
    assert_eq!(names(&harness).len(), 2);
    assert_eq!(picked(&harness), [head(&harness, 5)]);
    assert_eq!(harness.state().editor.status(), refused);

    // So does a menu command.
    chords_at(&mut harness, 6);
    type_keys(&mut harness, "x");
    perform(&mut harness, Action::Undo);
    assert!(harness.state().editor.typing().is_none());
    // The undo took back the paste, one step; the refused text was never one.
    assert!(names(&harness).is_empty());
}

#[test]
fn chords_double_click_opens() {
    let Some(mut harness) = window("chord-double", &quarters(2, None)) else {
        return;
    };
    chords_at(&mut harness, 0);
    type_keys(&mut harness, "C G7");
    press(&mut harness, Key::Enter);
    let before = score_json(&harness);
    let away = screen(&harness, Point::new(4.0, 4.0));
    click(&mut harness, away);

    let (name, at) = on_name(&harness, 1);
    double_click(&mut harness, at);
    focused(&harness);
    assert_eq!(chord_stands(&harness), (0, 1, "G7".to_owned()));
    assert_eq!(harness.state().editor.muted(), Some(drawn(name.source)));
    // The field stands over the name, set from its left edge.
    let field = harness.get_by_role(Role::TextInput).rect();
    let left = screen(&harness, Point::new(name.rect.left, name.rect.top)).x;
    assert!((field.left() - left).abs() < 3.0, "{field:?} at {left}");
    assert!(field.contains(at), "{field:?} over {at:?}");

    // A space over an unchanged name only moves on.
    type_keys(&mut harness, " ");
    assert_eq!(chord_stands(&harness), (0, 2, String::new()));
    assert_eq!(score_json(&harness), before);
    press(&mut harness, Key::Escape);

    // Edit Text in the page menu opens the same field.
    harness.run_steps(10);
    harness.event(egui::Event::PointerMoved(at));
    button(&harness, at, PointerButton::Secondary, true);
    button(&harness, at, PointerButton::Secondary, false);
    harness.run();
    harness
        .get_by_role_and_label(Role::MenuItem, tr(Msg::CtxEditText))
        .click();
    harness.run();
    focused(&harness);
    assert_eq!(chord_stands(&harness), (0, 1, "G7".to_owned()));
    // Typing over it changes it, and emptying takes it off.
    type_keys(&mut harness, "F#7(b9)");
    press(&mut harness, Key::Enter);
    assert_eq!(names(&harness), named(&[(0, 0, "C"), (0, 1, "F#7(b9)")]));
    let (_, at) = on_name(&harness, 1);
    double_click(&mut harness, at);
    press(&mut harness, Key::Backspace);
    press(&mut harness, Key::Enter);
    assert_eq!(names(&harness), named(&[(0, 0, "C")]));
}

#[test]
fn chords_full_width_from_an_input_method() {
    let Some(mut harness) = window("full-width", &quarters(2, None)) else {
        return;
    };
    chords_at(&mut harness, 0);
    for event in [preedit("Ｃｍ"), preedit("Ｃｍ７")] {
        harness.event(event);
        harness.run();
    }
    assert!(names(&harness).is_empty(), "nothing while composing");
    at_once(&mut harness, commit("Ｃｍ７"));
    // The Space key of a Japanese input method.
    at_once(&mut harness, commit("\u{3000}"));
    assert_eq!(names(&harness), named(&[(0, 0, "Cm7")]));
    assert_eq!(chord_stands(&harness), (0, 1, String::new()));
}

#[test]
fn chords_opening_key_types_nothing() {
    let Some(mut harness) = window("chord-opening", &quarters(2, None)) else {
        return;
    };
    let at = on_note(&harness, 0);
    click(&mut harness, at);
    strike(&mut harness, Key::K, Key::K, false, "k");
    focused(&harness);
    for _ in 0..3 {
        strike(&mut harness, Key::K, Key::K, true, "k");
    }
    assert_eq!(chord_stands(&harness), (0, 0, String::new()));
    assert!(harness.output().platform_output.ime.is_none());
    let_go(&mut harness, Key::K);
    assert!(harness.output().platform_output.ime.is_some());
    strike(&mut harness, Key::K, Key::K, false, "k");
    let_go(&mut harness, Key::K);
    assert_eq!(chord_stands(&harness).2, "k");
    press(&mut harness, Key::Escape);

    // Tapped, with an input method making something else of the logical key.
    strike(&mut harness, Key::A, Key::K, false, "ｋ");
    let_go(&mut harness, Key::K);
    assert_eq!(chord_stands(&harness).2, "");
}
