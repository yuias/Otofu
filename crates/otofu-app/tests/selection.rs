//! Selecting on the page with the pointer, and moving the selection with the
//! keys, driven through the window as a user would.
#![cfg(feature = "musicxml")]

mod reference;
mod ui_font;

use std::{collections::HashSet, path::Path};

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Theme, accesskit::Role, vec2};
use egui_kittest::{Harness, SnapshotResults, kittest::Queryable};
use otofu_app::{
    App,
    actions::Action,
    assets::Fonts,
    doc::Doc,
    editor::Editor,
    i18n::{Locale, Msg, tr},
    prefs::Prefs,
    style,
};
use otofu_drawlist::Rect;
use otofu_engrave::{Target, layout::MarkRole};
use otofu_model::{DirectionKind, NotePlacement, Step};
use otofu_session::{NewDocument, Reading};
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

fn harness(theme: Theme, _fonts: &Fonts, open: impl FnOnce(&mut App)) -> Harness<'static, App> {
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
            let mut app = App::new(app_fonts, Prefs::default());
            open(&mut app);
            app
        });
    harness.run();
    harness
}

fn piano(theme: Theme, fonts: &Fonts) -> Harness<'static, App> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/piano_two_staves.musicxml");
    harness(theme, fonts, |app| app.open_path(&path).unwrap())
}

/// Everything the first page draws that can be picked.
fn targets(editor: &Editor) -> Vec<Target> {
    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    editor.doc().session().within(0, whole)
}

fn noteheads(editor: &Editor) -> Vec<Target> {
    let mut found: Vec<Target> = targets(editor)
        .into_iter()
        .filter(|target| target.role == MarkRole::Notehead)
        .collect();
    found.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
    found
}

/// The notehead of the first C5, which is the note the web's reference
/// screenshot has selected.
fn c5(editor: &Editor) -> Target {
    noteheads(editor)
        .into_iter()
        .find(|target| {
            matches!(
                editor.doc().session().read(target.source.id),
                Some(Reading::Note { placement: NotePlacement::Pitched(pitch), .. })
                    if pitch.step == Step::C && pitch.octave == 5
            )
        })
        .expect("the score has a C5")
}

/// Where a point of the page, in staff spaces, is on the screen.
fn screen(harness: &Harness<'_, App>, x: f32, y: f32) -> Pos2 {
    let sheet = harness.state().page.sheet().expect("the page was drawn");
    sheet.min + vec2(x, y) * harness.state().editor.zoom()
}

fn centre(harness: &Harness<'_, App>, target: &Target) -> Pos2 {
    screen(
        harness,
        (target.rect.left + target.rect.right) / 2.0,
        (target.rect.top + target.rect.bottom) / 2.0,
    )
}

fn press(harness: &Harness<'_, App>, at: Pos2, shift: bool, pressed: bool) {
    let modifiers = if shift {
        Modifiers::SHIFT
    } else {
        Modifiers::NONE
    };
    harness.event(Event::ModifiersChanged(modifiers));
    harness.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    });
    harness.event(Event::ModifiersChanged(Modifiers::NONE));
}

fn click(harness: &mut Harness<'_, App>, at: Pos2, shift: bool) {
    harness.event(Event::PointerMoved(at));
    press(harness, at, shift, true);
    press(harness, at, shift, false);
    harness.run();
}

fn click_on(harness: &mut Harness<'_, App>, target: &Target, shift: bool) {
    let at = centre(harness, target);
    click(harness, at, shift);
}

fn sweep(harness: &mut Harness<'_, App>, from: Pos2, to: Pos2, shift: bool) {
    harness.event(Event::PointerMoved(from));
    press(harness, from, shift, true);
    harness.event(Event::PointerMoved(from.lerp(to, 0.5)));
    harness.event(Event::PointerMoved(to));
    press(harness, to, shift, false);
    harness.run();
}

fn sources(harness: &Harness<'_, App>) -> HashSet<otofu_drawlist::Source> {
    harness.state().editor.selected()
}

#[test]
fn a_click_on_a_notehead_selects_its_note() {
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    let note = c5(&harness.state().editor);

    // A click a little off the head still lands, at the slack the zoom allows.
    let aim = centre(&harness, &note);
    click(&mut harness, aim, false);
    let picks = harness.state().editor.picks();
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].source, note.source);
    assert_eq!(picks[0].role, MarkRole::Notehead);
    assert!(matches!(picks[0].reading, Some(Reading::Note { .. })));

    // A click on nothing leaves nothing selected.
    let nowhere = screen(&harness, 4.0, 4.0);
    click(&mut harness, nowhere, false);
    assert!(harness.state().editor.picks().is_empty());
    harness.get_by_label(tr(Msg::StatusNothing));

    // Backspace deselects too.
    click(&mut harness, aim, false);
    assert_eq!(harness.state().editor.picks().len(), 1);
    harness.key_press(egui::Key::Backspace);
    harness.run();
    assert!(harness.state().editor.picks().is_empty());
}

#[test]
fn a_clicked_segno_is_deleted() {
    let Some(fonts) = fonts() else { return };
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/segno_coda.musicxml");
    let mut harness = harness(Theme::Light, &fonts, |app| app.open_path(&path).unwrap());
    let segnos = |harness: &Harness<'_, App>| {
        let score = harness.state().editor.doc().session().score();
        score.parts[0].staves[0].measures[0].voices[0].events[0]
            .directions()
            .iter()
            .filter(|direction| direction.kind == DirectionKind::Segno)
            .count()
    };
    assert_eq!(segnos(&harness), 1);
    // The segno is the first mark written against the music.
    let segno = targets(&harness.state().editor)
        .into_iter()
        .filter(|target| target.role == MarkRole::Direction)
        .min_by(|a, b| a.rect.left.total_cmp(&b.rect.left))
        .expect("the segno is drawn");

    click_on(&mut harness, &segno, false);
    let picks = harness.state().editor.picks();
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].source, segno.source);

    harness.key_press(egui::Key::Delete);
    harness.run();
    assert_eq!(segnos(&harness), 0);
    // What it stood on is selected, as after any mark is taken off.
    let picks = harness.state().editor.picks();
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].role, MarkRole::Notehead);

    // A native menu takes the undo key itself, so the action is performed.
    let ctx = harness.ctx.clone();
    harness.state_mut().perform(&ctx, Action::Undo);
    harness.run();
    assert_eq!(segnos(&harness), 1);
}

#[test]
fn shift_click_adds_and_takes_away() {
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    let heads = noteheads(&harness.state().editor);
    let (first, last) = (heads[0], heads[heads.len() - 1]);
    assert_ne!(first.source, last.source);

    click_on(&mut harness, &first, false);
    click_on(&mut harness, &last, true);
    let held: Vec<_> = harness
        .state()
        .editor
        .picks()
        .iter()
        .map(|pick| pick.source)
        .collect();
    assert_eq!(held, [first.source, last.source]);
    harness.get_by_label("2 selected");

    // Shift on what is held takes it away.
    click_on(&mut harness, &first, true);
    let held: Vec<_> = harness
        .state()
        .editor
        .picks()
        .iter()
        .map(|pick| pick.source)
        .collect();
    assert_eq!(held, [last.source]);

    // A miss with shift down is a miss, not a reason to drop what is held.
    let nowhere = screen(&harness, 4.0, 4.0);
    click(&mut harness, nowhere, true);
    assert_eq!(harness.state().editor.picks().len(), 1);
    // Without shift it is.
    click(&mut harness, nowhere, false);
    assert!(harness.state().editor.picks().is_empty());
}

#[test]
fn a_sweep_takes_what_it_holds_whole() {
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    let note = c5(&harness.state().editor);

    // A box around the head only: the stem it hangs from is cut by the edge,
    // and the staff lines run on past both sides. It starts beyond the hit
    // slack of the head, since a press on a note grabs it for a drag.
    let from = screen(&harness, note.rect.left - 1.0, note.rect.top - 1.0);
    let to = screen(&harness, note.rect.right + 0.3, note.rect.bottom + 0.3);
    sweep(&mut harness, from, to, false);

    let picks = harness.state().editor.picks();
    assert!(picks.iter().any(|pick| pick.source == note.source));
    for pick in picks {
        assert!(
            !matches!(pick.role, MarkRole::Stem | MarkRole::StaffLine),
            "{:?} was not inside the box",
            pick.role
        );
    }
    // What the page's selection is drawn from is what the engine gathered.
    let area = Rect::new(
        note.rect.left - 1.0,
        note.rect.top - 1.0,
        note.rect.right + 0.3,
        note.rect.bottom + 0.3,
    );
    let wanted: HashSet<_> = harness
        .state()
        .editor
        .doc()
        .session()
        .within(0, area)
        .iter()
        .map(|target| otofu_app::editor::drawn(target.source))
        .collect();
    assert_eq!(sources(&harness), wanted);

    // A drag that stays under the slip is a click, which on nothing clears.
    let start = screen(&harness, 4.0, 4.0);
    sweep(&mut harness, start, start + vec2(3.0, 0.0), false);
    assert!(harness.state().editor.picks().is_empty());

    // With shift a sweep adds to what is held.
    let heads = noteheads(&harness.state().editor);
    let last = heads[heads.len() - 1];
    click_on(&mut harness, &last, false);
    sweep(&mut harness, from, to, true);
    let picks = harness.state().editor.picks();
    assert_eq!(picks[0].source, last.source);
    assert!(picks.iter().any(|pick| pick.source == note.source));
}

#[test]
fn next_goes_onto_the_next_page() {
    let Some(fonts) = fonts() else { return };
    let long = NewDocument {
        measures: 300,
        ..NewDocument::default()
    };
    let blank = Doc::new_blank(&long, &Fonts::load().unwrap());
    let mut harness = harness(Theme::Light, &fonts, move |app| {
        app.editor = Editor::new(blank);
    });
    let pages = harness.state().editor.doc().session().page_count();
    assert!(
        pages > 1,
        "the score stopped being long enough to prove this"
    );

    let rest = targets(&harness.state().editor)
        .into_iter()
        .filter(|target| target.role == MarkRole::Rest)
        .min_by(|a, b| a.rect.left.total_cmp(&b.rect.left))
        .expect("a blank score is rests");
    click_on(&mut harness, &rest, false);
    assert_eq!(harness.state().editor.picks().len(), 1);
    assert_eq!(harness.state().editor.index(), 0);

    for _ in 0..300 * 4 {
        harness.key_press(egui::Key::ArrowRight);
        harness.run();
        if harness.state().editor.index() == 1 {
            break;
        }
    }
    let editor = &harness.state().editor;
    assert_eq!(editor.index(), 1, "the selection never left the first page");
    let [pick] = editor.picks() else {
        panic!("navigation leaves one pick")
    };
    assert_eq!(pick.role, MarkRole::Rest);
    let (page, _) = editor.doc().session().drawn_at(pick.source.id).unwrap();
    assert_eq!(page, 1);

    // And back.
    harness.key_press(egui::Key::ArrowLeft);
    harness.run();
    assert_eq!(harness.state().editor.index(), 0);
}

#[test]
fn the_status_names_the_note_and_offers_its_keys() {
    let Some(fonts) = fonts() else { return };
    let mut harness = piano(Theme::Light, &fonts);
    let note = c5(&harness.state().editor);

    click_on(&mut harness, &note, false);
    harness.get_by_label("notehead \u{2014} C5");
    for hint in [
        Msg::HintPitch,
        Msg::HintAccidental,
        Msg::HintStem,
        Msg::HintValue,
        Msg::HintDot,
        Msg::HintNavigate,
        Msg::HintDelete,
        Msg::HintRest,
    ] {
        // The palette's Dot button has the hint's name, so the role says which.
        harness.get_by_role_and_label(Role::Label, tr(hint));
    }
    // The keys are keycaps of their own.
    harness.get_by_label("\u{2191}");
    harness.get_by_label("\u{2326}");

    // A stem is a chord, which takes no accidental or move.
    let stem = targets(&harness.state().editor)
        .into_iter()
        .find(|target| {
            target.role == MarkRole::Stem
                && matches!(
                    harness
                        .state()
                        .editor
                        .doc()
                        .session()
                        .read(target.source.id),
                    Some(Reading::Chord { .. })
                )
        })
        .expect("a chord has a stem");
    click_on(&mut harness, &stem, false);
    harness.get_by_label(tr(Msg::HintStem));
    assert!(harness.query_by_label(tr(Msg::HintPitch)).is_none());
    assert!(harness.query_by_label(tr(Msg::HintAccidental)).is_none());

    // Nothing selected offers no keys.
    let nowhere = screen(&harness, 4.0, 4.0);
    click(&mut harness, nowhere, false);
    assert!(harness.query_by_label(tr(Msg::HintStem)).is_none());
}

#[test]
fn one_note_selected_and_another_hovered() {
    let Some(fonts) = fonts() else { return };
    let mut results = SnapshotResults::new();
    for (theme, name) in [
        (Theme::Light, "selected_and_hovered_light"),
        (Theme::Dark, "selected_and_hovered_dark"),
    ] {
        let mut harness = piano(theme, &fonts);
        let note = c5(&harness.state().editor);
        let heads = noteheads(&harness.state().editor);
        let other = heads[heads.len() - 1];
        assert_ne!(other.source, note.source);

        click_on(&mut harness, &note, false);
        harness.event(Event::PointerMoved(centre(&harness, &other)));
        harness.run();
        let editor = &harness.state().editor;
        assert_eq!(editor.selected().len(), 1);
        assert_eq!(
            editor.hovered(),
            Some(otofu_app::editor::drawn(other.source))
        );

        harness.snapshot_or_create(name);
        results.extend(harness.take_snapshot_results());
    }
}
