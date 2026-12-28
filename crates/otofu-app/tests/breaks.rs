//! System and page breaks: the page menu's Layout submenu, Select All, the
//! signs over the page and the view that follows moved bars.

mod reference;
mod ui_font;

use std::sync::{Mutex, MutexGuard, PoisonError};

use eframe::egui::{
    self, Event, Key, Modifiers, PointerButton, Pos2, Theme, accesskit::Role, vec2,
};
use egui_kittest::{Harness, SnapshotResults, kittest::Queryable};
use otofu_app::{
    App,
    actions::{Action, pressed},
    assets::Fonts,
    doc::{Doc, Opening},
    editor::Editor,
    i18n::{Locale, Msg, tr, trf},
    menu::{Entry, Item, Kind, Menu, MenuModel, context},
    prefs::{Paper, Prefs},
    style,
};
use otofu_drawlist::Point;
use otofu_model::{Break, Id, Instrument};
use otofu_session::{BarChange, BreakKind, NewDocument, View};
use reference::HarnessExt;

const WINDOW: egui::Vec2 = vec2(1280.0, 800.0);

/// The language is one setting of the process, which the tests that find rows
/// by their words must not have changed under them.
static LANGUAGE: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    LANGUAGE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn fonts() -> Option<Fonts> {
    match Fonts::load() {
        Ok(fonts) if ui_font::ui_font().is_some() => Some(fonts),
        _ => {
            eprintln!("skipping: no fonts found; run scripts/fetch-assets.sh");
            None
        }
    }
}

/// Empty bars, of which a new score sets about twelve to a system.
fn score(instruments: Vec<Instrument>, measures: u32) -> Option<Doc> {
    let fonts = fonts()?;
    let settings = NewDocument {
        measures,
        instruments,
        ..NewDocument::default()
    };
    Some(Doc::new_blank(&settings, &fonts))
}

/// 32 bars of piano, in systems that start at bars 1, 13 and 26.
fn editor() -> Option<Editor> {
    score(vec![Instrument::Piano], 32).map(Editor::new)
}

/// The first measure of every system, over every page.
fn starts(editor: &Editor) -> Vec<usize> {
    editor
        .doc()
        .session()
        .layout()
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .map(|system| system.staves[0].measures[0].index)
        .collect()
}

/// The first measure of every page.
fn page_starts(editor: &Editor) -> Vec<usize> {
    editor
        .doc()
        .session()
        .layout()
        .pages
        .iter()
        .map(|page| page.systems[0].staves[0].measures[0].index)
        .collect()
}

/// The page holding a bar of the top staff, and a point on its staff line clear
/// of the rest.
fn on_bar(editor: &Editor, measure: usize) -> (usize, Point) {
    let pages = &editor.doc().session().layout().pages;
    pages
        .iter()
        .enumerate()
        .find_map(|(page, held)| {
            held.systems.iter().find_map(|system| {
                let staff = &system.staves[0];
                let bar = staff.measures.iter().find(|bar| bar.index == measure)?;
                Some((page, Point::new(bar.right - 2.5, staff.top + 3.0)))
            })
        })
        .expect("the bar is drawn")
}

/// Selects the bars `first..=last` of the top staff by clicks on its lines.
fn select(editor: &mut Editor, first: usize, last: usize) {
    for (measure, extend) in [(first, false), (last, true)] {
        if extend && last == first {
            break;
        }
        let (page, at) = on_bar(editor, measure);
        editor.show(page);
        editor.click(at, extend, false);
    }
    assert!(editor.holds_bars());
}

fn label(item: &Item) -> String {
    match item.checked {
        Some(true) => format!("✓ {}", item.label()),
        _ => item.label().into_owned(),
    }
}

fn layout_menu(editor: &Editor) -> Menu {
    context(editor)
        .into_iter()
        .find_map(|entry| match entry {
            Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxLayout)) => Some(menu),
            _ => None,
        })
        .expect("selected bars offer Layout")
}

/// The rows of the Layout submenu: `-` for a rule and `>` before a submenu.
fn rows(editor: &Editor) -> Vec<String> {
    layout_menu(editor)
        .entries
        .iter()
        .map(|entry| match entry {
            Entry::Item(item) => label(item),
            Entry::Submenu(menu) => {
                let counts: Vec<_> = menu
                    .entries
                    .iter()
                    .map(|entry| match entry {
                        Entry::Item(item) => label(item),
                        _ => panic!("only counts"),
                    })
                    .collect();
                assert_eq!(counts, ["1", "2", "3", "4", "5", "6", "7", "8"]);
                let Kind::Plain(title) = menu.kind else {
                    panic!("a titled submenu");
                };
                format!("> {}", tr(title))
            }
            Entry::Separator => "-".to_owned(),
            Entry::Standard(..) => panic!("no system item"),
        })
        .collect()
}

const COUNTS: &str = "> Measures per System";
const KEEP: &str = "Keep on One System";
const PREVIOUS: &str = "Move to Previous System";
const NEXT: &str = "Move to Next System";
const REMOVE: &str = "Remove Breaks";

/// What the submenu offers for the places in a view of three systems or more.
fn offered_everywhere(mut editor: Editor) {
    let systems = starts(&editor);
    assert!(systems.len() >= 3, "{systems:?}");
    let (second, third) = (systems[1], systems[2]);
    let last = systems[systems.len() - 1];
    let middle = [
        "System Break",
        "Page Break",
        "-",
        PREVIOUS,
        NEXT,
        "-",
        KEEP,
        COUNTS,
    ];

    select(&mut editor, second + 3, second + 3);
    assert_eq!(rows(&editor), middle, "a middle bar");

    // Bar 1 takes no break, is in the first system and starts it.
    select(&mut editor, 0, 0);
    assert_eq!(rows(&editor), [KEEP, COUNTS], "bar 1");

    select(&mut editor, last + 2, last + 2);
    assert_eq!(
        rows(&editor),
        [
            "System Break",
            "Page Break",
            "-",
            PREVIOUS,
            "-",
            KEEP,
            COUNTS
        ],
        "the last system"
    );

    select(&mut editor, second + 8, second + 8);
    editor.perform(Action::Bars(BarChange::SystemBreak));
    assert_eq!(
        rows(&editor),
        [
            "✓ System Break",
            "Page Break",
            "-",
            PREVIOUS,
            "-",
            KEEP,
            COUNTS,
            "-",
            REMOVE
        ],
        "a marked bar, which starts its system and so cannot move on"
    );
    editor.perform(Action::Undo);

    select(&mut editor, second, third - 1);
    editor.perform(Action::Bars(BarChange::OneSystem));
    assert_eq!(
        rows(&editor),
        [
            "✓ System Break",
            "Page Break",
            "-",
            PREVIOUS,
            "-",
            "✓ Keep on One System",
            COUNTS,
            "-",
            REMOVE
        ],
        "a kept system"
    );
}

#[test]
fn the_layout_submenu_offers_what_applies() {
    let _turn = turn();
    let Some(mut editor) = editor() else { return };
    Locale::En.set();
    assert_eq!(starts(&editor), [0, 12, 25]);

    // It follows the barline and repeat items.
    select(&mut editor, 15, 15);
    let entries = context(&editor);
    let titles: Vec<_> = entries
        .iter()
        .map(|entry| match entry {
            Entry::Item(item) => Some(item.text),
            Entry::Submenu(menu) => match menu.kind {
                Kind::Plain(title) => Some(title),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let at = titles
        .iter()
        .position(|title| *title == Some(Msg::CtxLayout))
        .expect("Layout is there");
    assert_eq!(titles[at - 1], Some(Msg::CtxSecondEnding));
    assert_eq!(titles[at + 1], None, "a rule ends the group");

    // The keycaps are those of the table of keys.
    let keys: Vec<_> = layout_menu(&editor)
        .entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Item(item) => Some(item.action.keys(false).join("+")),
            _ => None,
        })
        .collect();
    assert_eq!(keys, ["Enter", "Ctrl+Enter", "↑", "↓", ""]);

    offered_everywhere(editor);
}

#[test]
fn a_part_view_offers_the_same() {
    let _turn = turn();
    let Some(doc) = score(vec![Instrument::Flute, Instrument::Cello], 64) else {
        return;
    };
    let mut editor = Editor::new(doc);
    Locale::En.set();
    let part = editor.doc().session().score().parts[1].id;
    editor.perform(Action::ShowView(View::Part(part)));
    // Bars of rests would be gathered into one.
    let mut options = editor.doc().session().view_options().clone();
    options.rests.consolidate = false;
    editor.set_options(options);
    offered_everywhere(editor);
}

/// Each item of the submenu, from the menu, changes what it says in one step.
#[test]
fn each_item_is_one_undo_step() {
    let Some(mut editor) = editor() else { return };
    let unbroken = editor.doc().session().score().clone();
    let cases: [(BarChange, usize, &[usize]); 6] = [
        (BarChange::SystemBreak, 20, &[0, 12, 20]),
        (BarChange::PageBreak, 20, &[0, 12, 20]),
        (BarChange::Previous, 13, &[0, 14]),
        (BarChange::Next, 20, &[0, 12, 20]),
        (BarChange::OneSystem, 20, &[0, 12, 20, 21]),
        (BarChange::PerSystem(2), 20, &[0, 12, 20, 22, 24]),
    ];
    for (change, bar, expected) in cases {
        select(&mut editor, bar, bar);
        assert!(
            layout_items(&editor).contains(&Action::Bars(change)),
            "{change:?} is offered"
        );
        editor.perform(Action::Bars(change));
        assert_eq!(&starts(&editor)[..expected.len()], expected, "{change:?}");
        assert_eq!(
            page_starts(&editor).contains(&20),
            change == BarChange::PageBreak,
            "{change:?}"
        );
        editor.perform(Action::Undo);
        assert_eq!(editor.doc().session().score(), &unbroken, "{change:?}");
        assert!(!editor.doc().session().can_undo(), "{change:?}");
    }

    select(&mut editor, 15, 15);
    editor.perform(Action::Bars(BarChange::SystemBreak));
    let broken = editor.doc().session().score().clone();
    editor.perform(Action::Bars(BarChange::ClearBreaks));
    assert_eq!(starts(&editor), [0, 12, 25]);
    editor.perform(Action::Undo);
    assert_eq!(editor.doc().session().score(), &broken);
    editor.perform(Action::Undo);
    assert!(!editor.doc().session().can_undo());
}

fn layout_items(editor: &Editor) -> Vec<Action> {
    fn gather(menu: &Menu, actions: &mut Vec<Action>) {
        for entry in &menu.entries {
            match entry {
                Entry::Item(item) => actions.push(item.action),
                Entry::Submenu(menu) => gather(menu, actions),
                _ => {}
            }
        }
    }
    let mut actions = Vec::new();
    gather(&layout_menu(editor), &mut actions);
    actions
}

/// The menu offers the same while entering, and every item of it works there,
/// though the keys for the breaks and the moves do something else.
#[test]
fn every_item_works_while_entering() {
    let Some(mut editor) = editor() else { return };
    select(&mut editor, 24, 24);
    // A break to take off, for Remove Breaks to be offered.
    editor.perform(Action::Bars(BarChange::SystemBreak));
    editor.perform(Action::Enter);
    for (bar, change) in [
        (15, BarChange::SystemBreak),
        (15, BarChange::PageBreak),
        (13, BarChange::Previous),
        (20, BarChange::Next),
        (15, BarChange::OneSystem),
        (20, BarChange::PerSystem(2)),
        (24, BarChange::ClearBreaks),
    ] {
        let (page, at) = on_bar(&editor, bar);
        editor.show(page);
        editor.context(at);
        assert!(editor.entering() && editor.holds_bars());
        assert!(layout_items(&editor).contains(&Action::Bars(change)));
        let revision = editor.doc().session().revision();
        editor.perform(Action::Bars(change));
        assert_ne!(editor.doc().session().revision(), revision, "{change:?}");
        editor.perform(Action::Undo);
    }
}

#[test]
fn select_all_takes_every_bar_of_the_view() {
    let Some(mut editor) = score(vec![Instrument::Flute, Instrument::Cello], 32).map(Editor::new)
    else {
        return;
    };
    let held = |editor: &Editor| editor.held().rests.len();

    // Picked as a click on the top staff's line would be.
    select(&mut editor, 0, 0);
    let clicked = (editor.picks()[0].source, editor.picks()[0].role);
    editor.perform(Action::SelectAll);
    assert!(editor.holds_bars());
    assert_eq!((editor.picks()[0].source, editor.picks()[0].role), clicked);
    assert_eq!(held(&editor), 64);
    // A right-click on one of them keeps the selection, which is how the
    // menu is opened on it.
    let (_, at) = on_bar(&editor, 5);
    editor.context(at);
    assert_eq!(held(&editor), 64);

    let part = editor.doc().session().score().parts[1].id;
    editor.perform(Action::ShowView(View::Part(part)));
    editor.perform(Action::SelectAll);
    assert_eq!(held(&editor), 32);

    // As a sweep does nothing while entering.
    editor.perform(Action::Enter);
    editor.perform(Action::SelectAll);
    assert!(editor.picks().is_empty());
}

/// Twelve bars with a system break at the third and a page break at the ninth.
#[cfg(feature = "musicxml")]
fn imported(fonts: &Fonts) -> Doc {
    let bars: String = (1..=12)
        .map(|number| {
            let attributes = match number {
                1 => "<attributes><divisions>1</divisions></attributes>",
                3 => r#"<print new-system="yes"/>"#,
                9 => r#"<print new-page="yes"/>"#,
                _ => "",
            };
            format!(
                r#"<measure number="{number}">{attributes}<note><rest measure="yes"/><duration>4</duration></note></measure>"#
            )
        })
        .collect();
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><score-partwise version="4.0"><part-list><score-part id="P1"><part-name>Flute</part-name></score-part></part-list><part id="P1">{bars}</part></score-partwise>"#
    );
    let path =
        std::env::temp_dir().join(format!("otofu-app-breaks-{}.musicxml", std::process::id()));
    std::fs::write(&path, xml).unwrap();
    let opened = Doc::open_path(&path, fonts);
    std::fs::remove_file(&path).unwrap();
    let Opening::Ready(doc) = opened.unwrap() else {
        panic!("the file is MusicXML");
    };
    doc
}

#[cfg(feature = "musicxml")]
#[test]
fn select_all_and_remove_breaks_lays_an_import_out_anew() {
    let Some(fonts) = fonts() else { return };
    let mut editor = Editor::new(imported(&fonts));
    let marks = |editor: &Editor| -> Vec<(usize, Break)> {
        editor.doc().session().score().parts[0].staves[0]
            .measures
            .iter()
            .enumerate()
            .filter_map(|(at, bar)| Some((at, bar.system_break?)))
            .collect()
    };
    assert_eq!(marks(&editor), [(2, Break::System), (8, Break::Page)]);
    assert_eq!(editor.doc().session().page_count(), 2);

    editor.perform(Action::SelectAll);
    assert!(layout_items(&editor).contains(&Action::Bars(BarChange::ClearBreaks)));
    editor.perform(Action::Bars(BarChange::ClearBreaks));
    assert_eq!(marks(&editor), []);
    assert_eq!(editor.doc().session().page_count(), 1);

    editor.perform(Action::Undo);
    assert_eq!(marks(&editor), [(2, Break::System), (8, Break::Page)]);
    assert!(!editor.doc().session().can_undo());
}

/// The page turns to where the moved bars went, and stays while it still shows
/// some of the selection.
#[test]
fn the_view_follows_moved_bars() {
    let Some(mut editor) = editor() else { return };
    select(&mut editor, 15, 15);
    assert_eq!(editor.index(), 0);
    editor.perform(Action::Bars(BarChange::PageBreak));
    assert_eq!(editor.index(), 1);
    assert_eq!(editor.picked_bars().len(), 1);
    assert_eq!(editor.take_reveal_bars().len(), 1);

    // Up moves them back.
    editor.perform(Action::Up);
    assert_eq!(editor.index(), 0);

    // A barline is no move: the page stays where it was turned to.
    editor.perform(Action::NextPage);
    editor.take_reveal_bars();
    editor.perform(Action::Bars(BarChange::Barline(
        otofu_model::Barline::Double,
    )));
    assert_eq!(editor.index(), 1);
    assert!(editor.take_reveal_bars().is_empty());

    // A long selection that the page still shows a part of does not jump.
    editor.perform(Action::Bars(BarChange::PageBreak));
    editor.perform(Action::SelectAll);
    editor.show(1);
    editor.perform(Action::Bars(BarChange::PerSystem(4)));
    assert_eq!(editor.index(), 1);
}

#[test]
fn signs_show_only_with_bars_and_never_print() {
    let Some(mut editor) = editor() else { return };
    select(&mut editor, 2, 2);
    editor.perform(Action::Bars(BarChange::SystemBreak));
    assert!(!editor.break_signs().is_empty());
    let pdf = |editor: &Editor| editor.doc().pdf(Default::default()).unwrap();
    let page = |editor: &Editor| editor.page().unwrap().clone();
    let held = (pdf(&editor), page(&editor));

    editor.perform(Action::Deselect);
    assert!(editor.break_signs().is_empty());
    assert!(pdf(&editor) == held.0, "the exported and printed PDF");
    assert_eq!(page(&editor), held.1, "what it is drawn from");
}

/// The primary modifier as a key event carries it.
const PRIMARY: Modifiers = Modifiers {
    ctrl: !cfg!(target_os = "macos"),
    mac_cmd: cfg!(target_os = "macos"),
    command: true,
    ..Modifiers::NONE
};

/// A window over 32 bars of piano, at `zoom` per cent or fitted.
fn window(theme: Theme, zoom: Option<u32>) -> Option<Harness<'static, App>> {
    let doc = score(vec![Instrument::Piano], 32)?;
    let ui_fonts = ui_font::ui_font().expect("checked where the fonts were loaded");
    let app_fonts = fonts()?;
    Locale::En.set();
    let mut harness = Harness::builder()
        .with_size(WINDOW)
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_context_setup(move |ctx| style::install(ctx, &ui_fonts))
        .allow_missing_glyphs()
        .wgpu()
        .build_eframe(move |_| {
            let mut app = App::new(app_fonts, Prefs::default());
            app.editor = Editor::new(doc);
            if let Some(percent) = zoom {
                app.editor.zoom_to_percent(percent);
            }
            app
        });
    harness.run();
    Some(harness)
}

fn perform(harness: &mut Harness<'_, App>, action: Action) {
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, action);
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

/// Where a point of the page, in staff spaces, is on the screen.
fn screen(harness: &Harness<'_, App>, x: f32, y: f32) -> Pos2 {
    let sheet = harness.state().page.sheet().expect("the page was drawn");
    sheet.min + vec2(x, y) * harness.state().editor.zoom()
}

fn right_click(harness: &mut Harness<'_, App>, at: Pos2) {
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

/// A kept system, which breaks bound, and a page break further on, so that the
/// first page has a sign of each kind; the kept bars are selected.
fn marked(harness: &mut Harness<'_, App>) {
    let editor = &mut harness.state_mut().editor;
    select(editor, 2, 4);
    editor.perform(Action::Bars(BarChange::OneSystem));
    select(editor, 16, 16);
    editor.perform(Action::Bars(BarChange::PageBreak));
    editor.perform(Action::PreviousPage);
    select(editor, 2, 4);
    editor.take_reveal_bars();
    // The edits were made behind the window's back.
    harness.state_mut().page.invalidate();
    harness.run();
}

#[test]
fn signs_stand_right_of_their_systems_on_the_paper() {
    let _turn = turn();
    // Fitted, printed size and half of it.
    for zoom in [None, Some(100), Some(50)] {
        let Some(mut harness) = window(Theme::Light, zoom) else {
            return;
        };
        assert!(harness.state().page.painted_signs().is_empty());
        marked(&mut harness);
        let signs = harness.state().page.painted_signs().to_vec();
        let kinds: Vec<_> = signs.iter().map(|(kind, _)| *kind).collect();
        for kind in [BreakKind::System, BreakKind::Page, BreakKind::Kept] {
            assert!(kinds.contains(&kind), "{kind:?} at {zoom:?}");
        }
        let sheet = harness.state().page.sheet().unwrap();
        let held = harness.state().editor.break_signs();
        for ((_, rect), sign) in signs.iter().zip(&held) {
            let end = screen(&harness, sign.at.x, sign.at.y);
            assert!(rect.left() > end.x, "off the music at {zoom:?}");
            assert!(rect.right() <= sheet.right(), "on the paper at {zoom:?}");
            assert!((11.0..=14.0).contains(&rect.width()));
        }
        for (nth, (_, rect)) in signs.iter().enumerate() {
            for (_, other) in &signs[nth + 1..] {
                assert!(!rect.shrink(0.5).intersects(*other), "side by side");
            }
        }

        perform(&mut harness, Action::Deselect);
        assert!(harness.state().page.painted_signs().is_empty());
    }
}

#[test]
fn the_window_scrolls_to_bars_moved_out_of_it() {
    let _turn = turn();
    let Some(mut harness) = window(Theme::Light, Some(250)) else {
        return;
    };
    // A break at the fourth bar takes it down a system, to where the window
    // does not reach.
    select(&mut harness.state_mut().editor, 3, 3);
    harness.run();
    let shown = |harness: &Harness<'_, App>| {
        let bar = harness.state().editor.picked_bars()[0];
        let rect = egui::Rect::from_min_max(
            screen(harness, bar.left, bar.top),
            screen(harness, bar.right, bar.bottom),
        );
        egui::Rect::from_min_size(Pos2::ZERO, WINDOW).contains_rect(rect)
    };
    let top = |harness: &Harness<'_, App>| screen(harness, 0.0, 0.0).y;
    let was = top(&harness);
    press(&mut harness, Key::Enter, Modifiers::NONE);
    assert!(shown(&harness), "after the key");
    let scrolled = top(&harness);
    assert!(
        scrolled < was,
        "the bar had left the window: {was} {scrolled}"
    );
    press(&mut harness, Key::ArrowUp, Modifiers::NONE);
    assert!(shown(&harness), "after a move");
}

#[test]
fn enter_sets_no_break_while_entering() {
    let _turn = turn();
    let Some(mut harness) = window(Theme::Light, None) else {
        return;
    };
    perform(&mut harness, Action::Enter);
    let (_, at) = on_bar(&harness.state().editor, 2);
    harness.state_mut().editor.context(at);
    assert!(harness.state().editor.holds_bars());
    let was = starts(&harness.state().editor);
    press(&mut harness, Key::Enter, Modifiers::NONE);
    press(&mut harness, Key::Enter, PRIMARY);
    assert_eq!(starts(&harness.state().editor), was);
    assert!(!harness.state().editor.doc().session().can_undo());

    perform(&mut harness, Action::Bars(BarChange::SystemBreak));
    assert!(
        starts(&harness.state().editor).contains(&2),
        "from the menu"
    );
}

/// The key reaches the score where no menu bar takes it, and the menu's action
/// does where one does. A field being typed in keeps it either way.
#[test]
fn select_all_leaves_a_text_field_its_key() {
    let _turn = turn();
    let Some(mut harness) = window(Theme::Light, None) else {
        return;
    };
    let key = Event::Key {
        key: Key::A,
        physical_key: Some(Key::A),
        pressed: true,
        repeat: false,
        modifiers: PRIMARY,
    };
    assert_eq!(
        pressed(&[key], cfg!(target_os = "macos"), false),
        [Action::SelectAll]
    );
    perform(&mut harness, Action::SelectAll);
    assert_eq!(harness.state().editor.held().rests.len(), 64);
    perform(&mut harness, Action::Deselect);

    // A name in the panel of instruments, and a title in a dialog, each typed
    // over once the whole of it is selected.
    let part = trf(Msg::PartsName, &[("part", "Piano")]);
    for (open, field) in [
        (Action::Instruments, part.as_str()),
        (Action::FileInfo, tr(Msg::InfoTitle)),
    ] {
        perform(&mut harness, open);
        let value = |harness: &Harness<'_, App>| {
            harness
                .get_by_role_and_label(Role::TextInput, field)
                .value()
                .unwrap_or_default()
        };
        harness
            .get_by_role_and_label(Role::TextInput, field)
            .click();
        harness.run();
        harness.event(Event::Text("Old".to_owned()));
        harness.run();
        assert!(harness.ctx.text_edit_focused());
        for (nth, text) in ["Menu", "Key"].into_iter().enumerate() {
            let revision = harness.state().editor.doc().session().revision();
            if nth == 0 {
                perform(&mut harness, Action::SelectAll);
            } else {
                press(&mut harness, Key::A, PRIMARY);
            }
            assert_eq!(
                harness.state().editor.doc().session().revision(),
                revision,
                "what is typed is not committed"
            );
            harness.event(Event::Text(text.to_owned()));
            harness.run();
            assert_eq!(value(&harness), text, "{open:?}");
            assert!(harness.state().editor.picks().is_empty());
        }
        if open == Action::Instruments {
            // Closes the panel again, keeping what was typed.
            press(&mut harness, Key::Enter, Modifiers::NONE);
            perform(&mut harness, open);
        }
    }
}

#[test]
fn the_edit_menu_has_select_all() {
    let Some(editor) = editor() else { return };
    for mac in [true, false] {
        let model = MenuModel::new(&editor, Paper::Neutral, &[], mac);
        let edit = model
            .menus
            .iter()
            .find(|menu| matches!(menu.kind, Kind::Plain(Msg::MenuEdit)))
            .expect("the menu bar has Edit");
        let item = edit
            .entries
            .iter()
            .find_map(|entry| match entry {
                Entry::Item(item) if item.action == Action::SelectAll => Some(item),
                _ => None,
            })
            .expect("Edit holds Select All");
        assert!(item.enabled);
        let binding = item.accelerator.expect("it has an accelerator");
        assert_eq!((binding.code.as_str(), binding.primary), ("KeyA", true));
    }
}

#[test]
fn the_layout_submenu_and_the_signs_are_in_the_snapshots() {
    let _turn = turn();
    let mut results = SnapshotResults::new();
    for (theme, name) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        // The whole page in the window, for all three signs.
        let Some(mut harness) = window(theme, Some(60)) else {
            return;
        };
        marked(&mut harness);
        harness.event(Event::PointerGone);
        harness.run();
        harness.snapshot_or_create(format!("breaks_signs_{name}"));
        results.extend(harness.take_snapshot_results());

        let (_, at) = on_bar(&harness.state().editor, 3);
        let at = screen(&harness, at.x, at.y);
        right_click(&mut harness, at);
        harness
            .get_by_role_and_label(Role::MenuItem, tr(Msg::CtxLayout))
            .hover();
        harness.run();
        harness.get_by_role_and_label(Role::MenuItem, tr(Msg::CtxPerSystem));
        harness.snapshot_or_create(format!("breaks_menu_{name}"));
        results.extend(harness.take_snapshot_results());
    }
}

/// The parts of a score keep breaks of their own, so the signs are those of
/// the view shown.
#[test]
fn a_part_shows_its_own_signs() {
    let Some(mut editor) = score(vec![Instrument::Flute, Instrument::Cello], 32).map(Editor::new)
    else {
        return;
    };
    let part: Id = editor.doc().session().score().parts[0].id;
    select(&mut editor, 2, 2);
    editor.perform(Action::Bars(BarChange::SystemBreak));
    assert_eq!(editor.break_signs().len(), 1);
    editor.perform(Action::ShowView(View::Part(part)));
    editor.perform(Action::SelectAll);
    assert!(editor.break_signs().is_empty());
}
