//! Insert, delete, cut, copy and paste on selected bars, driven through the
//! window's key and clipboard events and the page menu as a user would.

mod reference;
mod ui_font;

use std::sync::{Mutex, MutexGuard, PoisonError};

use eframe::egui::{
    self, Event, ImeEvent, Key, Modifiers, OutputCommand, PointerButton, Pos2, Theme,
    accesskit::Role, vec2,
};
use egui_kittest::{
    Harness, SnapshotResults,
    kittest::{NodeT, Queryable},
};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    doc::Doc,
    editor::Editor,
    i18n::{Locale, Msg, tr, trf},
    menu::{Entry, Kind, context},
    prefs::Prefs,
    style,
};
use otofu_drawlist::{Point, Rect};
use otofu_engrave::layout::MarkRole;
use otofu_model::{
    Barline, Clef, Command, Event as Music, Id, Instrument, Key as Signature, Measure,
    MeasureAttributes, NoteValue,
};
use otofu_session::{BarChange, EntryMode, NewDocument, Reading, View};
use reference::HarnessExt;

const WINDOW: egui::Vec2 = vec2(1280.0, 800.0);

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

/// The language is one setting of the process, which a test that reads the
/// status in Japanese must not share with the others while they run.
static LANGUAGE: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    LANGUAGE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A window over a piano score of four bars, or `None` where the fonts have
/// not been fetched.
fn window() -> Option<Harness<'static, App>> {
    window_in(Theme::Light)
}

fn window_in(theme: Theme) -> Option<Harness<'static, App>> {
    let fonts = match Fonts::load() {
        Ok(fonts) if ui_font::ui_font().is_some() => fonts,
        _ => {
            eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
            return None;
        }
    };
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    Locale::En.set();
    let mut harness = Harness::builder()
        .with_size(WINDOW)
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let settings = NewDocument {
                measures: 4,
                instruments: vec![Instrument::Piano],
                ..NewDocument::default()
            };
            let mut app = App::new(Fonts::load().expect("loaded above"), Prefs::default());
            app.editor = Editor::new(Doc::new_blank(&settings, &fonts));
            app
        });
    harness.run();
    Some(harness)
}

/// Undo is a menu accelerator on macOS, so the platform takes its key; the
/// action is what the menu would send.
fn undo(harness: &mut Harness<'_, App>) {
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Undo);
    harness.run();
}

fn press(harness: &mut Harness<'_, App>, key: Key, modifiers: Modifiers) {
    for pressed in [true, false] {
        harness.event(Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        });
    }
    harness.run();
}

/// A point on the staff line of a bar, clear of its rest and of what a test
/// enters.
fn on_bar(harness: &Harness<'_, App>, staff: usize, measure: usize) -> Point {
    let bar = &harness.state().editor.doc().session().layout().pages[0].systems[0].staves[staff]
        .measures[measure];
    let top = harness.state().editor.doc().session().layout().pages[0].systems[0].staves[staff].top;
    Point::new(bar.right - 2.5, top + 3.0)
}

/// Where a point of the page, in staff spaces, is on the screen.
fn screen(harness: &Harness<'_, App>, at: Point) -> Pos2 {
    let sheet = harness.state().page.sheet().expect("the page was drawn");
    sheet.min + vec2(at.x, at.y) * harness.state().editor.zoom()
}

/// Right-clicks a bar, which opens the page menu.
fn open_menu(harness: &mut Harness<'_, App>, staff: usize, measure: usize) {
    open_menu_at(harness, on_bar(harness, staff, measure));
}

/// Right-clicks a point of the page, which opens the page menu.
fn open_menu_at(harness: &mut Harness<'_, App>, at: Point) {
    let at = screen(harness, at);
    harness.event(Event::PointerMoved(at));
    for pressed in [true, false] {
        harness.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    harness.run();
}

/// Right-clicks a bar and chooses `item` from the page menu that opens.
fn choose(harness: &mut Harness<'_, App>, staff: usize, measure: usize, item: Msg) {
    open_menu(harness, staff, measure);
    harness
        .get_by_role_and_label(Role::MenuItem, tr(item))
        .click();
    harness.run();
}

/// Selects the bars `first..=last` of the top staff.
fn select(harness: &mut Harness<'_, App>, first: usize, last: usize) {
    let (from, to) = (on_bar(harness, 0, first), on_bar(harness, 0, last));
    let editor = &mut harness.state_mut().editor;
    editor.click(from, false, false);
    if last != first {
        editor.click(to, true, false);
    }
    harness.run();
}

fn lengths(harness: &Harness<'_, App>) -> Vec<usize> {
    let score = harness.state().editor.doc().session().score();
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .map(|staff| staff.measures.len())
        .collect()
}

fn revision(harness: &Harness<'_, App>) -> u64 {
    harness.state().editor.doc().session().revision()
}

fn picked(harness: &Harness<'_, App>) -> Vec<(usize, usize)> {
    let mut bars: Vec<_> = harness
        .state()
        .editor
        .picked_bars()
        .iter()
        .map(|bar| (bar.staff, bar.measure))
        .collect();
    bars.sort_unstable();
    bars
}

fn held_rests(harness: &Harness<'_, App>) -> Vec<Id> {
    harness.state().editor.held().rests
}

fn chords(harness: &Harness<'_, App>) -> usize {
    let score = harness.state().editor.doc().session().score();
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter(|event| matches!(event, Music::Chord(_)))
        .count()
}

/// Enters a quarter note in bar `measure` of the top staff and returns its id.
fn enter_note(harness: &mut Harness<'_, App>, measure: usize) -> Id {
    let session = harness.state().editor.doc().session();
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[measure];
    let point = Point::new(bar.left + (bar.right - bar.left) * 0.3, staff.top + 2.0);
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
    let changed = harness
        .state_mut()
        .editor
        .doc_mut()
        .session_mut()
        .apply(entry.commands)
        .expect("the bar takes the note");
    harness.state_mut().editor.settle(&changed);
    harness.run();
    *changed
        .added
        .iter()
        .find(|&&id| {
            matches!(
                harness.state().editor.doc().session().read(id),
                Some(Reading::Note { .. })
            )
        })
        .expect("a note was entered")
}

/// Clicks the head of `note`, which then is what is held.
fn click_note(harness: &mut Harness<'_, App>, note: Id) {
    let head = {
        let page = harness.state().editor.page().unwrap();
        let whole = Rect::new(
            0.0,
            0.0,
            page.size.width_mm / page.staff_space_mm,
            page.size.height_mm / page.staff_space_mm,
        );
        harness
            .state()
            .editor
            .doc()
            .session()
            .within(0, whole)
            .into_iter()
            .find(|target| target.source.id == note && target.role == MarkRole::Notehead)
            .expect("the note is drawn")
    };
    let at = Point::new(
        (head.rect.left + head.rect.right) / 2.0,
        (head.rect.top + head.rect.bottom) / 2.0,
    );
    harness.state_mut().editor.click(at, false, false);
    harness.run();
}

/// What the page menu offers an item for, as the page would draw it.
fn menu_item(harness: &Harness<'_, App>, action: Action) -> Option<Msg> {
    context(&harness.state().editor)
        .into_iter()
        .find_map(|entry| match entry {
            Entry::Item(item) if item.action == action => Some(item.text),
            _ => None,
        })
}

/// Gives the score a title and opens it for typing, which leaves the field
/// with the keyboard.
fn open_title(harness: &mut Harness<'_, App>) {
    let mut info = harness.state().editor.doc().session().info().clone();
    info.title = Some("Title".to_owned());
    let changed = harness
        .state_mut()
        .editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetInfo { info }])
        .expect("a title can be set");
    harness.state_mut().editor.settle(&changed);
    harness.run();
    let title = {
        let editor = &harness.state().editor;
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
            .find(|target| target.role == MarkRole::Heading)
            .map(|target| {
                Point::new(
                    (target.rect.left + target.rect.right) / 2.0,
                    (target.rect.top + target.rect.bottom) / 2.0,
                )
            })
    };
    let title = title.expect("premise: the score draws its title");
    harness.state_mut().editor.double_click(title);
    harness.run();
    assert!(
        harness.state().editor.typing().is_some(),
        "the title opened"
    );
}

#[test]
fn inserting_selects_the_new_bars() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    select(&mut harness, 1, 2);
    let before = held_rests(&harness);
    assert_eq!(before.len(), 2, "premise: a rest in each of two bars");
    // Only the top staff is selected.
    assert_eq!(picked(&harness), [(0, 1), (0, 2)]);

    // The key inserts after, as many bars as are selected, on every staff.
    press(&mut harness, Key::B, PRIMARY);
    assert_eq!(lengths(&harness), [6, 6]);
    assert_eq!(picked(&harness), [(0, 3), (0, 4)]);
    let after = held_rests(&harness);
    assert!(
        after.iter().all(|id| !before.contains(id)),
        "the new bars are held, not the old ones"
    );

    // The menu's Insert Before puts them in front of the ones now selected: a
    // right-click on a selected bar keeps the selection the menu acts on.
    choose(&mut harness, 0, 4, Msg::CtxInsertBefore);
    assert_eq!(lengths(&harness), [8, 8]);
    assert_eq!(picked(&harness), [(0, 3), (0, 4)]);
    assert!(
        held_rests(&harness)
            .iter()
            .all(|id| !before.contains(id) && !after.contains(id)),
        "the newest bars are held"
    );

    // One undo for each.
    undo(&mut harness);
    assert_eq!(lengths(&harness), [6, 6]);
    undo(&mut harness);
    assert_eq!(lengths(&harness), [4, 4]);
}

#[test]
fn removing_clears_the_selection_and_undo_restores() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    select(&mut harness, 1, 2);
    let drawn = held_rests(&harness);

    // Both of the key's bindings take the bars out.
    for key in [Key::Delete, Key::Backspace] {
        press(&mut harness, key, PRIMARY);
        assert_eq!(lengths(&harness), [2, 2], "{key:?}");
        assert!(!harness.state().editor.holds_bars(), "{key:?}");
        assert_eq!(picked(&harness), [], "{key:?}");
        assert!(held_rests(&harness).is_empty(), "{key:?}");

        // Nothing is selected, so a second press does not take bars nobody chose.
        press(&mut harness, key, PRIMARY);
        assert_eq!(lengths(&harness), [2, 2], "{key:?} again");

        undo(&mut harness);
        assert_eq!(lengths(&harness), [4, 4], "{key:?} undone");
        select(&mut harness, 1, 2);
        assert_eq!(held_rests(&harness), drawn, "{key:?} undone");
    }

    // The menu's Delete Measures is the same command.
    choose(&mut harness, 0, 2, Msg::CtxRemoveBars);
    assert_eq!(lengths(&harness), [2, 2]);
    assert_eq!(picked(&harness), []);
}

#[test]
fn removing_every_bar_says_why() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    select(&mut harness, 0, 3);
    assert_eq!(
        held_rests(&harness).len(),
        4,
        "premise: the top staff's bars"
    );
    let last = on_bar(&harness, 0, 3);
    harness.state_mut().editor.double_click(last);
    harness.run();
    assert_eq!(
        picked(&harness).len(),
        8,
        "premise: every bar of both staves"
    );

    press(&mut harness, Key::Delete, PRIMARY);
    assert_eq!(lengths(&harness), [4, 4]);
    assert!(!harness.state().editor.doc().session().can_undo());
    assert!(harness.state().editor.holds_bars(), "the selection stands");
    assert_eq!(
        harness.state().editor.status(),
        "A score keeps at least one measure"
    );

    // The refusal is worded when it is read, so the language can change.
    Locale::Ja.set();
    let japanese = harness.state().editor.status();
    Locale::En.set();
    assert_eq!(japanese, "すべての小節は削除できません");
}

#[test]
fn delete_still_only_empties_the_bars() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    enter_note(&mut harness, 1);
    assert_eq!(chords(&harness), 1, "premise: a note in the second bar");

    select(&mut harness, 1, 2);
    assert!(!held_rests(&harness).is_empty());

    for modifiers in [Modifiers::NONE, Modifiers::SHIFT] {
        let key = if modifiers.shift {
            Key::Backspace
        } else {
            Key::Delete
        };
        press(&mut harness, key, modifiers);
        assert_eq!(lengths(&harness), [4, 4], "{key:?}");
        assert_eq!(chords(&harness), 0, "{key:?} emptied the bar");
        assert!(
            harness.state().editor.holds_bars(),
            "{key:?} keeps the bars"
        );
        assert_eq!(picked(&harness), [(0, 1), (0, 2)], "{key:?}");
        undo(&mut harness);
        assert_eq!(chords(&harness), 1, "{key:?} undone");
        select(&mut harness, 1, 2);
    }
}

#[test]
fn the_menu_offers_bar_commands_for_bars_only() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    let bar_actions = [
        Action::Cut,
        Action::Copy,
        Action::Paste,
        Action::InsertBarsBefore,
        Action::InsertBarsAfter,
        Action::RemoveBars,
    ];
    let offered = |harness: &Harness<'_, App>| {
        context(&harness.state().editor)
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::Item(item) if bar_actions.contains(&item.action) => Some(item.action),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    assert!(offered(&harness).is_empty(), "nothing is selected");

    // A note picked by itself is not a bar.
    let note = enter_note(&mut harness, 0);
    click_note(&mut harness, note);
    assert!(!harness.state().editor.held().notes.is_empty());
    assert!(offered(&harness).is_empty(), "a note is not a bar");
    assert_eq!(menu_item(&harness, Action::Delete), Some(Msg::CtxDelete));

    select(&mut harness, 1, 2);
    assert_eq!(offered(&harness), bar_actions);
    // The clipboard group comes first, then this one, and Delete says what it
    // does to bars.
    let entries = context(&harness.state().editor);
    assert!(matches!(
        &entries[0],
        Entry::Item(item) if item.action == Action::Cut
    ));
    assert!(matches!(&entries[3], Entry::Separator));
    assert!(matches!(
        &entries[4],
        Entry::Item(item) if item.action == Action::InsertBarsBefore
    ));
    assert_eq!(menu_item(&harness, Action::Delete), Some(Msg::CtxClearBars));
    // Before has no key; the others show theirs.
    let keys = |action: Action| action.keys(cfg!(target_os = "macos"));
    for action in [Action::Cut, Action::Copy, Action::Paste] {
        assert!(!keys(action).is_empty(), "{action:?}");
    }
    assert!(keys(Action::InsertBarsBefore).is_empty());
    assert!(!keys(Action::InsertBarsAfter).is_empty());
    assert!(!keys(Action::RemoveBars).is_empty());

    // Entering drops the selection, and the commands with it.
    harness.state_mut().editor.perform(Action::Enter);
    harness.run();
    assert!(offered(&harness).is_empty(), "entering holds no bars");
    press(&mut harness, Key::B, PRIMARY);
    press(&mut harness, Key::Delete, PRIMARY);
    assert_eq!(
        lengths(&harness),
        [4, 4],
        "the keys do nothing while entering"
    );
}

#[test]
fn the_keys_leave_a_title_being_typed() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    open_title(&mut harness);
    // Bars selected under the open field, which has the keyboard.
    select(&mut harness, 1, 2);
    assert!(harness.state().editor.holds_bars());
    assert!(harness.state().editor.typing().is_some());

    let was = revision(&harness);
    for key in [Key::B, Key::Delete, Key::Backspace] {
        press(&mut harness, key, PRIMARY);
        assert_eq!(lengths(&harness), [4, 4], "{key:?}");
        assert!(harness.state().editor.holds_bars(), "{key:?}");
        assert_eq!(revision(&harness), was, "{key:?}");
    }
}

/// What the frame last run put on the clipboard.
fn clipboard(harness: &Harness<'_, App>) -> Vec<String> {
    harness
        .output()
        .platform_output
        .commands
        .iter()
        .filter_map(|command| match command {
            OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// Whether the frame last run asked the window for the clipboard's text.
fn asked_for_paste(harness: &Harness<'_, App>) -> bool {
    harness
        .output()
        .viewport_output
        .values()
        .flat_map(|viewport| &viewport.commands)
        .any(|command| matches!(command, egui::ViewportCommand::RequestPaste))
}

/// Sends `events` together in one frame, as the window does for a key press
/// that egui turns into an event, and returns what that frame put on the
/// clipboard and whether it asked the window for the clipboard's text.
fn send_asking(
    harness: &mut Harness<'_, App>,
    events: impl IntoIterator<Item = Event>,
) -> (Vec<String>, bool) {
    harness.input_mut().events.extend(events);
    harness.step();
    let sent = (clipboard(harness), asked_for_paste(harness));
    harness.run();
    sent
}

fn send(harness: &mut Harness<'_, App>, events: impl IntoIterator<Item = Event>) -> Vec<String> {
    send_asking(harness, events).0
}

fn press_event(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: PRIMARY,
    }
}

#[test]
fn copy_puts_bars_on_the_clipboard() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    enter_note(&mut harness, 1);
    select(&mut harness, 1, 2);
    let was = revision(&harness);
    let text = harness
        .state()
        .editor
        .copied()
        .expect("premise: two bars are held");

    assert_eq!(
        send(&mut harness, [Event::Copy]),
        std::slice::from_ref(&text)
    );
    assert_eq!(revision(&harness), was, "copying changes nothing");
    assert_eq!(picked(&harness), [(0, 1), (0, 2)], "the bars stay selected");

    // Were the key delivered besides the event, the copy would still be one.
    let both = [press_event(Key::C), Event::Copy];
    assert_eq!(send(&mut harness, both), std::slice::from_ref(&text));

    // With nothing held there is nothing to copy, and what is on the
    // clipboard is left alone.
    press(&mut harness, Key::Backspace, Modifiers::NONE);
    assert!(!harness.state().editor.holds_bars());
    assert!(send(&mut harness, [Event::Copy]).is_empty());
}

#[test]
fn paste_event_replaces_the_selected_bars() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    enter_note(&mut harness, 0);
    select(&mut harness, 0, 1);
    let text = harness.state().editor.copied().expect("two bars are held");
    // The copy is two bars long, so it runs one past the end from the last bar.
    select(&mut harness, 3, 3);
    assert_eq!(chords(&harness), 1, "premise: one note, in the first bar");
    let was = revision(&harness);

    // A key delivered besides the event must not paste again, nor ask the
    // window for a second one.
    let pasted = [press_event(Key::V), Event::Paste(text.clone())];
    let (_, asked) = send_asking(&mut harness, pasted);
    assert!(!asked);
    assert_eq!(chords(&harness), 2, "the note came over bar 4");
    assert_eq!(revision(&harness), was + 1);
    // The bars the paste ran past the end of were added, and are selected.
    assert_eq!(lengths(&harness), [5, 5]);
    assert_eq!(picked(&harness), [(0, 3), (0, 4)]);

    undo(&mut harness);
    assert_eq!(chords(&harness), 1, "one undo takes the paste back");
    assert_eq!(lengths(&harness), [4, 4]);
}

#[test]
fn cut_empties_the_bars() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    enter_note(&mut harness, 1);
    select(&mut harness, 1, 2);
    let text = harness.state().editor.copied().expect("two bars are held");
    let was = revision(&harness);

    assert_eq!(send(&mut harness, [Event::Cut]), [text]);
    assert_eq!(chords(&harness), 0);
    assert_eq!(lengths(&harness), [4, 4], "Cut empties, as Delete does");
    assert_eq!(picked(&harness), [(0, 1), (0, 2)], "the bars stay selected");
    assert_eq!(revision(&harness), was + 1);

    undo(&mut harness);
    assert_eq!(chords(&harness), 1, "one undo brings the note back");
}

#[test]
fn paste_while_typing_a_title_leaves_the_score() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    enter_note(&mut harness, 0);
    open_title(&mut harness);
    select(&mut harness, 0, 0);
    let text = harness.state().editor.copied().expect("a bar is held");
    select(&mut harness, 2, 2);
    assert!(harness.state().editor.holds_bars());
    assert!(harness.state().editor.typing().is_some());

    let was = revision(&harness);
    send(&mut harness, [Event::Paste(text.clone())]);
    assert_eq!(chords(&harness), 1);
    assert_eq!(revision(&harness), was);
    assert_eq!(lengths(&harness), [4, 4]);
    assert_eq!(picked(&harness), [(0, 2)]);

    // Copy and Cut belong to the field too: whatever it copies is its own text.
    for event in [Event::Copy, Event::Cut] {
        let copied = send(&mut harness, [event]);
        assert!(!copied.contains(&text), "{copied:?}");
    }
    assert_eq!(chords(&harness), 1);
    assert_eq!(revision(&harness), was);
    assert_eq!(picked(&harness), [(0, 2)]);
}

#[test]
fn paste_of_other_text_says_so() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    select(&mut harness, 1, 2);
    let was = revision(&harness);

    send(
        &mut harness,
        [Event::Paste("not a copy of bars".to_owned())],
    );
    assert_eq!(revision(&harness), was);
    assert_eq!(picked(&harness), [(0, 1), (0, 2)], "the selection stands");
    assert_eq!(
        harness.state().editor.status(),
        "No copied measures to paste"
    );

    Locale::Ja.set();
    let japanese = harness.state().editor.status();
    Locale::En.set();
    assert_eq!(japanese, "貼り付ける小節がコピーされていません");
}

#[test]
fn cut_with_a_note_held_changes_nothing() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    enter_note(&mut harness, 0);
    select(&mut harness, 0, 0);
    let text = harness.state().editor.copied().expect("a bar is held");
    press(&mut harness, Key::Backspace, Modifiers::NONE);
    let note = enter_note(&mut harness, 1);
    click_note(&mut harness, note);
    assert!(!harness.state().editor.held().notes.is_empty());
    assert!(!harness.state().editor.holds_bars(), "premise: a note");
    assert_eq!(chords(&harness), 2);
    let was = revision(&harness);

    // Windows sends a cut for Shift+Delete as well; a note is no bar.
    for event in [Event::Cut, Event::Copy, Event::Paste(text.clone())] {
        assert!(send(&mut harness, [event]).is_empty());
        assert_eq!(chords(&harness), 2);
        assert_eq!(revision(&harness), was);
        assert!(!harness.state().editor.held().notes.is_empty());
    }

    // Nor does anything happen with nothing held.
    press(&mut harness, Key::Backspace, Modifiers::NONE);
    assert!(harness.state().editor.held().notes.is_empty());
    for event in [Event::Cut, Event::Copy, Event::Paste(text)] {
        assert!(send(&mut harness, [event]).is_empty());
        assert_eq!(chords(&harness), 2);
        assert_eq!(revision(&harness), was);
    }
}

#[test]
fn the_menu_pastes_what_the_window_returns() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    enter_note(&mut harness, 0);
    select(&mut harness, 0, 0);
    let text = harness.state().editor.copied().expect("a bar is held");
    select(&mut harness, 2, 3);
    let was = revision(&harness);

    // The menu cannot read the clipboard; it asks the window, which answers
    // with a paste event in a later frame.
    open_menu(&mut harness, 0, 2);
    let paste = harness.get_by_role_and_label(Role::MenuItem, tr(Msg::CtxPaste));
    paste.click();
    harness.step();
    assert!(asked_for_paste(&harness), "the menu asked the window");
    assert_eq!(
        revision(&harness),
        was,
        "nothing is pasted before it answers"
    );
    send(&mut harness, [Event::Paste(text.clone())]);
    assert_eq!(chords(&harness), 2);
    assert_eq!(revision(&harness), was + 1);
    assert_eq!(picked(&harness), [(0, 2)], "the bar that came is selected");
    undo(&mut harness);
    assert_eq!(chords(&harness), 1);

    // The answer can come while the menu still counts as open, which keeps
    // the keys; one that nobody asked for does not get through then.
    select(&mut harness, 2, 3);
    open_menu(&mut harness, 0, 2);
    harness.get_by_role_and_label(Role::MenuItem, tr(Msg::CtxPaste));
    send(&mut harness, [Event::Paste(text.clone())]);
    assert_eq!(
        chords(&harness),
        1,
        "a paste with a menu open is not asked for"
    );
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Paste);
    send(&mut harness, [Event::Paste(text)]);
    assert_eq!(chords(&harness), 2, "the answer to the menu is taken");
}

/// Right-clicks a bar, opens `submenu` of the page menu and chooses `item`.
fn choose_within(harness: &mut Harness<'_, App>, measure: usize, submenu: Msg, item: Msg) {
    open_menu(harness, 0, measure);
    choose_in(harness, submenu, item);
}

/// Opens `submenu` of the open page menu and chooses `item`.
fn choose_in(harness: &mut Harness<'_, App>, submenu: Msg, item: Msg) {
    harness
        .get_by_role_and_label(Role::MenuItem, tr(submenu))
        .hover();
    harness.run();
    harness
        .get_by_role_and_label(Role::MenuItem, tr(item))
        .click();
    harness.run();
}

/// Whether the page menu ticks `change`, or `None` where it does not offer it.
fn tick(harness: &Harness<'_, App>, change: BarChange) -> Option<bool> {
    ticked(harness, Action::Bars(change))
}

/// Whether the page menu ticks the item of `action`, or `None` where it does
/// not offer it.
fn ticked(harness: &Harness<'_, App>, action: Action) -> Option<bool> {
    fn find(entries: &[Entry], action: Action) -> Option<bool> {
        entries.iter().find_map(|entry| match entry {
            Entry::Item(item) if item.action == action => item.checked,
            Entry::Submenu(menu) => find(&menu.entries, action),
            _ => None,
        })
    }
    find(&context(&harness.state().editor), action)
}

/// Bar `measure` of every staff.
fn across<'a>(harness: &'a Harness<'_, App>, measure: usize) -> Vec<&'a Measure> {
    let score = harness.state().editor.doc().session().score();
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .map(|staff| &staff.measures[measure])
        .collect()
}

#[test]
fn the_menu_repeats_the_selected_bars() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    select(&mut harness, 1, 2);
    let repeated = |harness: &Harness<'_, App>| {
        let starts: Vec<_> = across(harness, 1)
            .iter()
            .map(|bar| bar.left_barline)
            .collect();
        let ends: Vec<_> = across(harness, 2)
            .iter()
            .map(|bar| bar.right_barline)
            .collect();
        (starts, ends)
    };
    let on = (
        vec![Some(Barline::RepeatStart); 2],
        vec![Barline::RepeatEnd; 2],
    );
    let off = (vec![None; 2], vec![Barline::Regular; 2]);

    choose(&mut harness, 0, 1, Msg::CtxRepeat);
    assert_eq!(repeated(&harness), on);
    assert_eq!(picked(&harness), [(0, 1), (0, 2)], "the bars stay held");

    // The ticked item takes it off again.
    choose(&mut harness, 0, 1, Msg::CtxRepeat);
    assert_eq!(repeated(&harness), off);

    undo(&mut harness);
    assert_eq!(repeated(&harness), on);
    undo(&mut harness);
    assert_eq!(repeated(&harness), off);
    assert!(!harness.state().editor.doc().session().can_undo());
}

#[test]
fn the_menu_ticks_what_applies() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    let barlines = [Barline::Regular, Barline::Double, Barline::Final].map(BarChange::Barline);
    let others = [
        BarChange::Repeat,
        BarChange::FirstEnding,
        BarChange::NextEnding,
    ];
    let ticks = |harness: &Harness<'_, App>, changes: [BarChange; 3]| {
        changes.map(|change| tick(harness, change))
    };
    let (yes, no) = (Some(true), Some(false));
    assert_eq!(ticks(&harness, others), [None; 3], "nothing is selected");

    select(&mut harness, 1, 1);
    assert_eq!(ticks(&harness, barlines), [yes, no, no]);
    assert_eq!(ticks(&harness, others), [no, no, no]);

    choose_within(&mut harness, 1, Msg::CtxBarline, Msg::BarlineDouble);
    assert_eq!(ticks(&harness, barlines), [no, yes, no]);

    choose(&mut harness, 0, 1, Msg::CtxFirstEnding);
    // A first ending closes a repeat, which starts with the score here, so no
    // barline style applies and the bar alone is not what repeats.
    assert_eq!(ticks(&harness, barlines), [no, no, no]);
    assert_eq!(ticks(&harness, others), [no, yes, no]);

    select(&mut harness, 2, 2);
    choose(&mut harness, 0, 2, Msg::CtxSecondEnding);
    assert_eq!(ticks(&harness, others), [no, no, yes]);
    select(&mut harness, 3, 3);
    choose(&mut harness, 0, 3, Msg::CtxThirdEnding);
    assert_eq!(ticks(&harness, others), [no, no, yes]);

    select(&mut harness, 0, 1);
    assert_eq!(ticks(&harness, others), [yes, no, no]);
}

#[test]
fn times_played_needs_a_repeat_end() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    let counts =
        |harness: &Harness<'_, App>| [2, 3, 4].map(|count| tick(harness, BarChange::Times(count)));
    let offered = |harness: &mut Harness<'_, App>| {
        open_menu(harness, 0, 1);
        let shown = harness
            .query_by_role_and_label(Role::MenuItem, tr(Msg::CtxTimes))
            .is_some();
        harness.key_press(Key::Escape);
        harness.run();
        shown
    };

    select(&mut harness, 1, 2);
    assert!(!offered(&mut harness));
    assert_eq!(counts(&harness), [None; 3]);

    choose(&mut harness, 0, 1, Msg::CtxRepeat);
    assert!(offered(&mut harness));
    assert_eq!(counts(&harness), [Some(true), Some(false), Some(false)]);

    choose_within(&mut harness, 1, Msg::CtxTimes, Msg::Times3);
    assert_eq!(counts(&harness), [Some(false), Some(true), Some(false)]);
    assert!(
        across(&harness, 2)
            .iter()
            .all(|bar| bar.repeat_times == Some(3))
    );

    choose_within(&mut harness, 1, Msg::CtxBarline, Msg::BarlineDouble);
    assert!(!offered(&mut harness));
}

#[test]
fn a_second_ending_alone_says_why() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    select(&mut harness, 1, 1);
    let was = revision(&harness);

    choose(&mut harness, 0, 1, Msg::CtxSecondEnding);
    assert_eq!(revision(&harness), was);
    assert!(harness.state().editor.holds_bars(), "the selection stands");
    assert_eq!(
        harness.state().editor.status(),
        "A second ending goes right after a first ending with a repeat"
    );
    Locale::Ja.set();
    let japanese = harness.state().editor.status();
    Locale::En.set();
    assert_eq!(japanese, "2番括弧は、反復で終わる1番括弧の直後に付けます");
}

#[test]
fn an_unchanged_choice_adds_no_undo() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    select(&mut harness, 1, 2);
    let was = revision(&harness);

    // The ticked style acts all the same, and finds nothing to change.
    choose_within(&mut harness, 1, Msg::CtxBarline, Msg::BarlineSingle);
    assert_eq!(revision(&harness), was);
    assert!(!harness.state().editor.doc().session().can_undo());

    choose(&mut harness, 0, 1, Msg::CtxRepeat);
    let repeated = revision(&harness);
    choose_within(&mut harness, 1, Msg::CtxTimes, Msg::Times2);
    assert_eq!(revision(&harness), repeated);
    undo(&mut harness);
    assert!(!harness.state().editor.doc().session().can_undo());
}

#[test]
fn the_menu_sets_a_clef_on_the_selected_staff() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    let clefs = |harness: &Harness<'_, App>, measure| -> Vec<Option<Clef>> {
        across(harness, measure)
            .iter()
            .map(|bar| bar.attributes.clef)
            .collect()
    };
    select(&mut harness, 1, 2);
    assert_eq!(tick(&harness, BarChange::Clef(Clef::TREBLE)), Some(true));

    choose_within(&mut harness, 1, Msg::CtxClef, Msg::MapClefAlto);
    assert_eq!(clefs(&harness, 1), [Some(Clef::ALTO), None]);
    assert_eq!(clefs(&harness, 3), [Some(Clef::TREBLE), None]);
    assert_eq!(tick(&harness, BarChange::Clef(Clef::TREBLE)), Some(false));
    assert_eq!(tick(&harness, BarChange::Clef(Clef::ALTO)), Some(true));

    undo(&mut harness);
    assert_eq!(clefs(&harness, 1), [None; 2]);
    assert_eq!(clefs(&harness, 3), [None; 2]);
}

#[test]
fn the_menu_sets_a_key_on_every_staff() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    let keys = |harness: &Harness<'_, App>, measure| -> Vec<Option<Signature>> {
        across(harness, measure)
            .iter()
            .map(|bar| bar.attributes.key.clone())
            .collect()
    };
    select(&mut harness, 1, 1);
    assert_eq!(tick(&harness, BarChange::Key(0)), Some(true));

    choose_within(&mut harness, 1, Msg::CtxKey, Msg::KeyFlats3);
    assert_eq!(keys(&harness, 1), vec![Some(Signature::Fifths(-3)); 2]);
    assert_eq!(keys(&harness, 2), [None, None]);
    assert_eq!(tick(&harness, BarChange::Key(0)), Some(false));
    assert_eq!(tick(&harness, BarChange::Key(-3)), Some(true));

    // The key from before takes the change off.
    choose_within(&mut harness, 1, Msg::CtxKey, Msg::KeyNone);
    assert_eq!(keys(&harness, 1), [None, None]);
}

#[test]
fn a_percussion_staff_offers_no_clef() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    let first = across(&harness, 0)[0];
    let command = Command::SetAttributes {
        measure: first.id,
        attributes: MeasureAttributes {
            clef: Some(Clef::PERCUSSION),
            ..first.attributes.clone()
        },
    };
    harness
        .state_mut()
        .editor
        .doc_mut()
        .session_mut()
        .apply(vec![command])
        .expect("the bar takes a clef");
    harness.run();

    select(&mut harness, 1, 1);
    assert_eq!(tick(&harness, BarChange::Clef(Clef::TREBLE)), None);
    // The other staff still has a key to choose.
    assert_eq!(tick(&harness, BarChange::Key(0)), Some(true));
}

#[test]
fn the_menu_sets_a_clef_at_a_note() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    // The rest after the note, which starts in the middle of the bar.
    let note = enter_note(&mut harness, 1);
    click_note(&mut harness, note);
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Next);
    harness.run();
    let rest = held_rests(&harness)[0];
    let changes = |harness: &Harness<'_, App>| -> Vec<Option<Clef>> {
        across(harness, 1)[0].voices[0]
            .events
            .iter()
            .map(Music::clef_change)
            .collect()
    };
    let unchanged = changes(&harness);
    let treble = Action::ClefHere(Clef::TREBLE);
    let bass = Action::ClefHere(Clef::BASS);
    assert_eq!(ticked(&harness, treble), Some(true));
    assert_eq!(tick(&harness, BarChange::Clef(Clef::TREBLE)), None);

    let right_click = |harness: &mut Harness<'_, App>| {
        let session = harness.state().editor.doc().session();
        let (_, drawn) = session.drawn_at(rest).expect("the rest is drawn");
        let at = Point::new(
            (drawn.left + drawn.right) / 2.0,
            (drawn.top + drawn.bottom) / 2.0,
        );
        open_menu_at(harness, at);
    };
    right_click(&mut harness);
    choose_in(&mut harness, Msg::CtxClef, Msg::MapClefBass);
    let at = across(&harness, 1)[0].voices[0]
        .events
        .iter()
        .position(|event| event.id() == rest)
        .expect("in the bar");
    assert!(at > 0, "premise: in the middle of the bar");
    let mut changed = unchanged.clone();
    changed[at] = Some(Clef::BASS);
    assert_eq!(changes(&harness), changed);
    assert_eq!(across(&harness, 1)[0].attributes.clef, None);
    assert_eq!(held_rests(&harness), [rest], "the rest stays held");
    assert_eq!(ticked(&harness, bass), Some(true));

    // The clef from before takes the change off.
    right_click(&mut harness);
    choose_in(&mut harness, Msg::CtxClef, Msg::MapClefTreble);
    assert_eq!(changes(&harness), unchanged);
    undo(&mut harness);
    assert_eq!(changes(&harness), changed);
    undo(&mut harness);
    assert_eq!(changes(&harness), unchanged);

    // Selected bars have their own, even where they hold one rest.
    select(&mut harness, 2, 2);
    assert_eq!(held_rests(&harness).len(), 1, "premise: one rest");
    assert_eq!(ticked(&harness, treble), None);
    assert_eq!(tick(&harness, BarChange::Clef(Clef::TREBLE)), Some(true));
}

#[test]
fn a_gathered_rest_made_notes_keeps_all_its_bars_selected() {
    let _language = turn();
    let Some(mut harness) = window() else {
        return;
    };
    let part = harness.state().editor.doc().session().part_views()[0].id;
    let ctx = harness.ctx.clone();
    harness
        .state_mut()
        .perform(&ctx, Action::ShowView(View::Part(part)));
    harness.run();
    // The four empty bars are drawn as one.
    select(&mut harness, 0, 0);
    let rests = held_rests(&harness);
    assert_eq!(rests.len(), 4);

    press(&mut harness, Key::R, Modifiers::NONE);
    assert_eq!(chords(&harness), 4);
    assert_eq!(picked(&harness), [(0, 0), (0, 1), (0, 2), (0, 3)]);
    assert_eq!(harness.state().editor.held().notes.len(), 4);

    // All four go back together.
    press(&mut harness, Key::R, Modifiers::NONE);
    assert_eq!(chords(&harness), 0);
    assert_eq!(picked(&harness), [(0, 0)]);
    assert_eq!(held_rests(&harness).len(), 4);
}

/// Puts two parts of `instruments`, of four bars, in the place of the piano.
fn two_parts(harness: &mut Harness<'_, App>, instruments: [Instrument; 2]) {
    let settings = NewDocument {
        measures: 4,
        instruments: instruments.to_vec(),
        ..NewDocument::default()
    };
    let fonts = Fonts::load().expect("loaded for the window");
    harness.state_mut().editor = Editor::new(Doc::new_blank(&settings, &fonts));
    harness.run();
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

/// Whether the page menu has Change Instrument….
fn offers_instrument(harness: &Harness<'_, App>) -> bool {
    context(&harness.state().editor)
        .iter()
        .any(|entry| matches!(entry, Entry::Item(item) if item.action == Action::ChangeInstrument))
}

/// Chooses the first match of `search` in the Change Instrument dialog.
fn answer(harness: &mut Harness<'_, App>, search: &str) {
    assert!(harness.state().dialog_open());
    harness.event(Event::Text(search.to_owned()));
    harness.run();
    press(harness, Key::Enter, Modifiers::NONE);
    assert!(!harness.state().dialog_open());
}

#[test]
fn switch_from_the_page_menu() {
    use Instrument::{Cello, Flute, Piccolo};
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    two_parts(&mut harness, [Flute, Cello]);
    let start = json(&harness);
    select(&mut harness, 1, 2);

    // In the group of the signs, after Key and Slashes and before Time Signature.
    let entries = context(&harness.state().editor);
    let key = entries
        .iter()
        .position(|entry| {
            matches!(entry, Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxKey)))
        })
        .expect("bars offer a key");
    assert!(matches!(
        &entries[key + 1],
        Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxSlashes))
    ));
    assert!(matches!(
        &entries[key + 2],
        Entry::Item(item) if item.action == Action::ChangeInstrument
    ));
    assert!(matches!(
        &entries[key + 3],
        Entry::Item(item) if item.action == Action::TimeSignature
    ));

    choose(&mut harness, 0, 1, Msg::CtxInstrument);
    answer(&mut harness, "piccolo");
    assert_eq!(
        playing(&harness, 0),
        [Some(Flute), Some(Piccolo), Some(Piccolo), Some(Flute)]
    );
    assert_eq!(playing(&harness, 1), [Some(Cello); 4]);
    assert!(harness.state().editor.doc().unsaved());

    // And back from the panel, by the change the menu made.
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Instruments);
    harness.run();
    let change = |msg, number: usize| {
        let from = trf(Msg::PartsFrom, &[("number", &number.to_string())]);
        trf(msg, &[("part", &format!("Flute, {from}"))])
    };
    for number in [2, 4] {
        harness.get_by_role_and_label(Role::ComboBox, &change(Msg::PartsInstrument, number));
    }
    harness
        .get_by_role_and_label(Role::Button, &change(Msg::PartsRemove, 2))
        .click();
    harness.run();
    assert_eq!(playing(&harness, 0), [Some(Flute); 4]);
    for number in [2, 4] {
        let gone = change(Msg::PartsRemove, number);
        assert!(
            harness
                .query_by_role_and_label(Role::Button, &gone)
                .is_none(),
            "{gone}"
        );
    }
    undo(&mut harness);
    undo(&mut harness);
    assert_eq!(json(&harness), start);
}

#[test]
fn switch_menu_is_offered_for_bars_only() {
    use Instrument::{DrumSet, Flute};
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    let asked = |harness: &mut Harness<'_, App>| {
        let ctx = harness.ctx.clone();
        harness.state_mut().perform(&ctx, Action::ChangeInstrument);
        harness.run();
        harness.state().dialog_open()
    };
    assert!(!offers_instrument(&harness), "nothing is selected");
    assert!(!asked(&mut harness));

    let note = enter_note(&mut harness, 0);
    click_note(&mut harness, note);
    assert!(!offers_instrument(&harness), "a note is not a bar");
    assert!(!asked(&mut harness));

    // The part of the top staff counts, a drum part's bars too.
    two_parts(&mut harness, [Flute, DrumSet]);
    let below = on_bar(&harness, 1, 1);
    harness.state_mut().editor.click(below, false, false);
    harness.run();
    assert!(harness.state().editor.holds_bars(), "premise");
    assert!(offers_instrument(&harness), "a drum part");
    assert!(asked(&mut harness));
}

#[test]
fn switch_drums_says_why() {
    use Instrument::{Cello, DrumSet, Flute};
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    two_parts(&mut harness, [Flute, Cello]);
    let note = enter_note(&mut harness, 1);
    select(&mut harness, 1, 2);
    let (start, revision_before) = (json(&harness), revision(&harness));

    choose(&mut harness, 0, 1, Msg::CtxInstrument);
    answer(&mut harness, "drum set");
    assert_eq!(harness.state().editor.status(), tr(Msg::StatusSwitchDrums));
    assert_eq!(json(&harness), start);
    assert_eq!(revision(&harness), revision_before);

    // Without the note they go.
    undo(&mut harness);
    let score = harness.state().editor.doc().session().score();
    assert!(score.note(note).is_none(), "premise");
    select(&mut harness, 1, 2);
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::ChangeInstrument);
    harness.run();
    answer(&mut harness, "drum set");
    assert_eq!(
        playing(&harness, 0),
        [Some(Flute), Some(DrumSet), Some(DrumSet), Some(Flute)]
    );
}

#[test]
fn switch_dialog_opened_again_takes_the_keyboard() {
    use Instrument::{Cello, Flute, Piccolo};
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    two_parts(&mut harness, [Flute, Cello]);
    select(&mut harness, 1, 2);
    choose(&mut harness, 0, 1, Msg::CtxInstrument);
    harness.key_press(Key::Escape);
    harness.run();

    choose(&mut harness, 0, 1, Msg::CtxInstrument);
    answer(&mut harness, "piccolo");
    assert_eq!(
        playing(&harness, 0),
        [Some(Flute), Some(Piccolo), Some(Piccolo), Some(Flute)]
    );
}

#[test]
fn switch_keeps_the_bars_selected() {
    use Instrument::{Cello, Flute, Piccolo};
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    two_parts(&mut harness, [Flute, Cello]);
    select(&mut harness, 1, 2);
    let (before, bars) = (json(&harness), picked(&harness));
    assert_eq!(bars, [(0, 1), (0, 2)]);

    choose(&mut harness, 0, 1, Msg::CtxInstrument);
    answer(&mut harness, "piccolo");
    let after = json(&harness);
    assert_eq!(picked(&harness), bars);

    // One step each way.
    undo(&mut harness);
    assert_eq!(json(&harness), before);
    assert_eq!(picked(&harness), bars);
    assert!(!harness.state().editor.doc().session().can_undo());
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Redo);
    harness.run();
    assert_eq!(json(&harness), after);
    assert_eq!(picked(&harness), bars);
    assert_eq!(playing(&harness, 0)[1], Some(Piccolo));
}

/// The second and third bars under a first and a second ending.
fn add_endings(harness: &mut Harness<'_, App>) {
    select(harness, 1, 1);
    choose(harness, 0, 1, Msg::CtxFirstEnding);
    select(harness, 2, 2);
    choose(harness, 0, 2, Msg::CtxSecondEnding);
}

/// The numbers each bar of the top staff starts an ending with.
fn ending_starts(harness: &Harness<'_, App>) -> Vec<Option<Vec<u8>>> {
    let score = harness.state().editor.doc().session().score();
    let bars = &score.parts[0].staves[0].measures;
    bars.iter().map(|bar| bar.ending_start.clone()).collect()
}

fn ask_for_numbers(harness: &mut Harness<'_, App>, bar: usize) {
    select(harness, bar, bar);
    choose(harness, 0, bar, Msg::CtxEndingNumbers);
}

fn numbers_field<'a>(harness: &'a Harness<'_, App>) -> egui_kittest::Node<'a> {
    harness.get_by_role_and_label(Role::TextInput, tr(Msg::EndingTitle))
}

/// Replaces what the field of the dialog holds, as a keyboard does.
fn type_numbers(harness: &mut Harness<'_, App>, text: &str) {
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    match text {
        "" => harness.key_press(Key::Backspace),
        text => harness.event(Event::Text(text.to_owned())),
    }
    harness.run();
}

#[test]
fn ending_numbers_are_asked_for_and_written() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    add_endings(&mut harness);
    let json = |harness: &Harness<'_, App>| {
        serde_json::to_string(harness.state().editor.doc().session().score()).unwrap()
    };
    let before = json(&harness);

    ask_for_numbers(&mut harness, 1);
    assert!(harness.state().dialog_open());
    assert!(numbers_field(&harness).is_focused());
    assert_eq!(numbers_field(&harness).value().as_deref(), Some("1"));
    // Selected on opening, so typing replaces it.
    harness.event(Event::Text("1, 2".to_owned()));
    harness.run();
    assert_eq!(numbers_field(&harness).value().as_deref(), Some("1, 2"));
    press(&mut harness, Key::Enter, Modifiers::NONE);
    assert!(!harness.state().dialog_open());
    assert!(harness.state().editor.holds_bars(), "the selection stands");
    let written = [None, Some(vec![1, 2]), Some(vec![3]), None];
    assert_eq!(ending_starts(&harness), written);
    for bar in across(&harness, 1) {
        assert_eq!(bar.right_barline, Barline::RepeatEnd);
    }

    let was = revision(&harness);
    ask_for_numbers(&mut harness, 1);
    assert_eq!(numbers_field(&harness).value().as_deref(), Some("1, 2"));
    press(&mut harness, Key::Escape, Modifiers::NONE);
    assert!(!harness.state().dialog_open());
    assert_eq!(revision(&harness), was);
    undo(&mut harness);
    assert_eq!(json(&harness), before, "one step gives back bars and signs");

    // A number the first ending has is refused, with the reason.
    let was = revision(&harness);
    ask_for_numbers(&mut harness, 2);
    type_numbers(&mut harness, "1");
    press(&mut harness, Key::Enter, Modifiers::NONE);
    assert!(!harness.state().dialog_open());
    assert_eq!(revision(&harness), was);
    assert_eq!(
        harness.state().editor.status(),
        "The first ending needs number 1, and each number can be used once"
    );

    // The Enter that ends a composition is not the answer.
    Locale::Ja.set();
    ask_for_numbers(&mut harness, 1);
    harness.event(Event::Ime(ImeEvent::Preedit {
        text: "１、２".to_owned(),
        active_range_chars: None,
    }));
    harness.run();
    press(&mut harness, Key::Enter, Modifiers::NONE);
    assert!(harness.state().dialog_open());
    harness.event(Event::Ime(ImeEvent::Commit("１、２".to_owned())));
    harness.run();
    press(&mut harness, Key::Enter, Modifiers::NONE);
    assert!(!harness.state().dialog_open());
    assert_eq!(ending_starts(&harness), written);
    Locale::En.set();
}

#[test]
fn ending_numbers_are_offered_under_an_ending_only() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    let offered = |harness: &mut Harness<'_, App>, first: usize, last: usize| {
        select(harness, first, last);
        open_menu(harness, 0, last);
        let shown = harness
            .query_by_role_and_label(Role::MenuItem, tr(Msg::CtxEndingNumbers))
            .is_some();
        harness.key_press(Key::Escape);
        harness.run();
        shown
    };
    assert!(!offered(&mut harness, 1, 1));
    add_endings(&mut harness);
    assert!(!offered(&mut harness, 0, 0));
    assert!(offered(&mut harness, 1, 1));
    assert!(offered(&mut harness, 2, 2));
    assert!(!offered(&mut harness, 3, 3));
    // Bars under two endings.
    assert!(!offered(&mut harness, 1, 2));
}

#[test]
fn ending_numbers_cannot_be_confirmed_unread() {
    let _turn = turn();
    let Some(mut harness) = window() else { return };
    add_endings(&mut harness);
    ask_for_numbers(&mut harness, 1);
    let was = revision(&harness);
    let off = |harness: &Harness<'_, App>| {
        harness
            .get_by_role_and_label(Role::Button, tr(Msg::TimeOk))
            .accesskit_node()
            .is_disabled()
    };

    for text in ["", "0", "100", "last", "1-", "3-1"] {
        type_numbers(&mut harness, text);
        assert!(off(&harness), "{text:?}");
        press(&mut harness, Key::Enter, Modifiers::NONE);
        assert!(harness.state().dialog_open(), "{text:?}");
        assert!(numbers_field(&harness).is_focused(), "{text:?}");
    }
    assert_eq!(revision(&harness), was);

    type_numbers(&mut harness, "1-2");
    assert!(!off(&harness));
    harness
        .get_by_role_and_label(Role::Button, tr(Msg::TimeOk))
        .click();
    harness.run();
    assert!(!harness.state().dialog_open());
    assert_eq!(ending_starts(&harness)[1], Some(vec![1, 2]));
}

#[test]
fn ending_numbers_dialog_looks_right() {
    let _turn = turn();
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "ending_numbers_light"),
        (Theme::Dark, "ending_numbers_dark"),
    ] {
        let Some(mut harness) = window_in(theme) else {
            return;
        };
        add_endings(&mut harness);
        ask_for_numbers(&mut harness, 1);
        type_numbers(&mut harness, "1, 2");
        harness.event(Event::PointerGone);
        harness.run();
        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}
