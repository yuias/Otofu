//! The menus are one model, and what they do goes through `perform`.

use eframe::egui::{Event, Key, Modifiers};
use otofu_app::{
    actions::{Action, pressed},
    assets::Fonts,
    doc::Doc,
    editor::{Editor, Effect},
    i18n::{Msg, tr},
    menu::{Entry, Kind, Menu, MenuModel, Standard, context},
    prefs::Paper,
};
use otofu_drawlist::{Point, Rect};
use otofu_engrave::layout::MarkRole;
use otofu_formats::{Format, FormatError, Imported};
use otofu_model::{
    Accidental, Articulation, Command, DirectionKind, Id, Instrument, Key as Signature, NoteValue,
    QuarterForm,
};
use otofu_session::{BarChange, EntryMode, LineKind, NewDocument, Reading};

fn editor() -> Option<Editor> {
    let Ok(fonts) = Fonts::load() else {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
        return None;
    };
    Some(Editor::new(Doc::new_blank(&NewDocument::default(), &fonts)))
}

struct Stub(&'static str);

impl Format for Stub {
    fn id(&self) -> &'static str {
        self.0
    }

    fn name(&self) -> &'static str {
        self.0
    }

    fn reads(&self) -> &'static [&'static str] {
        &[]
    }

    fn read(&self, _bytes: &[u8]) -> Result<Imported, FormatError> {
        Err("a stub reads nothing".into())
    }
}

fn actions_of(model: &MenuModel) -> Vec<Action> {
    model.items().iter().map(|item| item.action).collect()
}

fn titled(model: &MenuModel, title: Msg) -> Option<&Menu> {
    fn find(menu: &Menu, title: Msg) -> Option<&Menu> {
        if matches!(menu.kind, Kind::Plain(t) if t == title) {
            return Some(menu);
        }
        menu.entries.iter().find_map(|entry| match entry {
            Entry::Submenu(inner) => find(inner, title),
            _ => None,
        })
    }
    model.menus.iter().find_map(|menu| find(menu, title))
}

#[test]
fn the_menu_hides_formats_the_build_lacks() {
    let Some(editor) = editor() else { return };
    let model =
        |formats: &[&dyn Format], mac| MenuModel::new(&editor, Paper::Neutral, formats, mac);
    let formats = [
        Action::ImportMusicXml,
        Action::ImportMidi,
        Action::Quantisation,
    ];

    for mac in [true, false] {
        let none = actions_of(&model(&[], mac));
        assert!(formats.iter().all(|action| !none.contains(action)));
        assert!(titled(&model(&[], mac), Msg::MenuMidi).is_none());
        assert!(titled(&model(&[], mac), Msg::MenuImport).is_none());

        let xml = actions_of(&model(&[&Stub("musicxml")], mac));
        assert!(xml.contains(&Action::ImportMusicXml));
        assert!(!xml.contains(&Action::ImportMidi) && !xml.contains(&Action::Quantisation));

        let midi_model = model(&[&Stub("midi")], mac);
        let midi = actions_of(&midi_model);
        assert!(midi.contains(&Action::ImportMidi) && midi.contains(&Action::Quantisation));
        assert!(!midi.contains(&Action::ImportMusicXml));
        assert!(titled(&midi_model, Msg::MenuMidi).is_some());
    }

    // The build's own list gives the build's own menus.
    let built = actions_of(&model(otofu_formats::all(), true));
    assert_eq!(
        built.contains(&Action::ImportMusicXml),
        cfg!(feature = "musicxml")
    );
    assert_eq!(built.contains(&Action::ImportMidi), cfg!(feature = "midi"));
}

#[test]
fn file_menu_exports_pdf_whatever_the_formats() {
    let Some(editor) = editor() else { return };
    for mac in [true, false] {
        let model = MenuModel::new(&editor, Paper::Neutral, &[], mac);
        let export = titled(&model, Msg::MenuExport).expect("the Export submenu is always there");
        assert!(
            export.entries.iter().any(
                |entry| matches!(entry, Entry::Item(item) if item.action == Action::ExportPdf)
            )
        );
    }
}

#[test]
fn undo_is_disabled_with_nothing_to_undo() {
    let Some(mut editor) = editor() else { return };
    let state = |editor: &Editor| {
        let model = MenuModel::new(editor, Paper::Neutral, &[], true);
        let enabled = |action| {
            model
                .items()
                .iter()
                .find(|item| item.action == action)
                .unwrap()
                .enabled
        };
        (enabled(Action::Undo), enabled(Action::Redo))
    };
    assert_eq!(state(&editor), (false, false));

    let info = editor.doc().session().score().info.clone();
    editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetInfo { info }])
        .unwrap();
    assert_eq!(state(&editor), (true, false));

    editor.perform(Action::Undo);
    assert_eq!(state(&editor), (false, true));
}

#[test]
fn paper_colour_is_a_radio_group() {
    let Some(mut editor) = editor() else { return };
    let choices = [Paper::Neutral, Paper::Warm, Paper::White];
    for current in choices {
        let model = MenuModel::new(&editor, current, &[], true);
        let group = titled(&model, Msg::PaperColour).expect("View has a Paper colour menu");
        let ticked: Vec<Action> = group
            .entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item(item) if item.checked == Some(true) => Some(item.action),
                _ => None,
            })
            .collect();
        assert_eq!(ticked, [Action::Paper(current)]);
        let members = group
            .entries
            .iter()
            .filter(|entry| matches!(entry, Entry::Item(item) if item.checked.is_some()))
            .count();
        assert_eq!(members, choices.len());
    }

    // Choosing one goes through perform, and the model then ticks it alone.
    let Effect::Paper(chosen) = editor.perform(Action::Paper(Paper::White)) else {
        panic!("the paper colour is for the app to keep");
    };
    assert_eq!(chosen, Paper::White);
    let model = MenuModel::new(&editor, chosen, &[], true);
    let ticked: Vec<_> = model
        .items()
        .into_iter()
        .filter(|item| item.checked == Some(true))
        .map(|item| item.action)
        .collect();
    assert_eq!(ticked, [Action::Paper(Paper::White)]);
}

#[test]
fn accelerators_are_the_first_binding_and_leave_egui_alone() {
    let Some(editor) = editor() else { return };
    for mac in [true, false] {
        let model = MenuModel::new(&editor, Paper::Neutral, &[], mac);
        for item in model.items() {
            let Some(binding) = item.accelerator else {
                continue;
            };
            // A key the platform takes as an accelerator is left out of egui's
            // dispatch, so that it acts once.
            let key = Key::from_name(&binding.code).expect("the code names a key");
            let modifiers = Modifiers {
                shift: binding.shift,
                ctrl: binding.primary && !mac,
                mac_cmd: binding.primary && mac,
                command: binding.primary,
                ..Modifiers::NONE
            };
            let event = Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers,
            };
            assert!(
                pressed(&[event], mac, true).is_empty(),
                "{:?} has an accelerator that egui would act on too",
                item.action
            );
        }
        let keys = |action| {
            model
                .items()
                .into_iter()
                .find(|item| item.action == action)
                .and_then(|item| item.accelerator)
                .map(|binding| (binding.code.clone(), binding.primary, binding.shift))
        };
        assert_eq!(keys(Action::Undo), Some(("KeyZ".into(), true, false)));
        assert_eq!(keys(Action::Redo), Some(("KeyZ".into(), true, true)));
        assert_eq!(keys(Action::Quit), Some(("KeyQ".into(), true, false)));
        assert_eq!(keys(Action::Paper(Paper::Warm)), None);
    }
}

#[test]
fn file_menu_offers_page_layout() {
    let Some(editor) = editor() else { return };
    for mac in [true, false] {
        let model = MenuModel::new(&editor, Paper::Neutral, &[], mac);
        let file = titled(&model, Msg::MenuFile).expect("the menu bar has File");
        let actions: Vec<_> = file
            .entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item(item) => Some(item.action),
                _ => None,
            })
            .collect();
        let info = actions
            .iter()
            .position(|action| *action == Action::FileInfo)
            .expect("File holds File Info");
        assert_eq!(actions.get(info + 1), Some(&Action::Layout), "mac: {mac}");
    }
}

#[test]
fn file_menu_prints_after_page_layout() {
    let Some(editor) = editor() else { return };
    for mac in [true, false] {
        let model = MenuModel::new(&editor, Paper::Neutral, &[], mac);
        let file = titled(&model, Msg::MenuFile).expect("the menu bar has File");
        let items: Vec<_> = file
            .entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item(item) => Some(item),
                _ => None,
            })
            .collect();
        let layout = items
            .iter()
            .position(|item| item.action == Action::Layout)
            .expect("File holds Page Layout");
        let print = items.get(layout + 1).expect("an item follows Page Layout");
        assert_eq!(print.action, Action::Print, "mac: {mac}");
        let binding = print.accelerator.expect("Print has an accelerator");
        assert_eq!(
            (binding.code.as_str(), binding.primary, binding.shift),
            ("KeyP", true, false),
            "mac: {mac}"
        );
    }
}

#[test]
fn each_platform_has_its_own_layout() {
    let Some(editor) = editor() else { return };
    let title = |menu: &Menu| match menu.kind {
        Kind::App => "app".to_owned(),
        Kind::Window => "window".to_owned(),
        Kind::Plain(title) => format!("{title:?}"),
    };
    let model = |mac| MenuModel::new(&editor, Paper::Neutral, &[], mac);

    let mac = model(true);
    assert_eq!(
        mac.menus.iter().map(title).collect::<Vec<_>>(),
        ["app", "MenuFile", "MenuEdit", "MenuView", "window"]
    );
    // Quit is an item of ours, never the system's, so that it reaches the
    // close request.
    let app = &mac.menus[0];
    assert!(
        app.entries
            .iter()
            .any(|entry| matches!(entry, Entry::Item(item) if item.action == Action::Quit))
    );
    assert!(
        app.entries
            .iter()
            .any(|entry| matches!(entry, Entry::Standard(Standard::Hide, _)))
    );

    let windows = model(false);
    assert_eq!(
        windows.menus.iter().map(title).collect::<Vec<_>>(),
        ["MenuFile", "MenuEdit", "MenuView"]
    );
    let actions = actions_of(&windows);
    assert!(actions.contains(&Action::Quit));
    assert!(!actions.contains(&Action::About));
}

#[test]
fn the_page_menu_offers_marks_for_what_is_held() {
    let Some(mut editor) = editor() else { return };
    let session = editor.doc().session();
    let staff = &session.layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];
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
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(entry.commands)
        .expect("the measure takes the note");
    editor.settle(&changed);
    let note = *changed
        .added
        .iter()
        .find(|&&id| matches!(editor.doc().session().read(id), Some(Reading::Note { .. })))
        .expect("a note was entered");
    let page = editor.page().unwrap();
    let whole = Rect::new(
        0.0,
        0.0,
        page.size.width_mm / page.staff_space_mm,
        page.size.height_mm / page.staff_space_mm,
    );
    let head = editor
        .doc()
        .session()
        .within(0, whole)
        .into_iter()
        .find(|target| target.source.id == note && target.role == MarkRole::Notehead)
        .expect("the note is drawn");
    let at = Point::new(
        (head.rect.left + head.rect.right) / 2.0,
        (head.rect.top + head.rect.bottom) / 2.0,
    );
    editor.click(at, false, false);
    assert!(!editor.held().notes.is_empty(), "a click holds the note");

    let fingering = |editor: &Editor| {
        let entries = context(editor);
        let submenu = entries.iter().find_map(|entry| match entry {
            Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxFingering)) => {
                Some(menu)
            }
            _ => None,
        });
        submenu.map(|menu| {
            menu.entries
                .iter()
                .map(|entry| match entry {
                    Entry::Item(item) => (item.action, item.checked),
                    _ => panic!("the fingering submenu holds items only"),
                })
                .collect::<Vec<_>>()
        })
    };
    // Breath Mark stands in Articulation, Cue Note beside it.
    let toggles = |editor: &Editor| {
        context(editor)
            .into_iter()
            .flat_map(|entry| match entry {
                Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxArticulation)) => {
                    menu.entries
                }
                entry => vec![entry],
            })
            .filter_map(|entry| match entry {
                Entry::Item(item) if matches!(item.action, Action::Breath | Action::Cue) => {
                    Some((item.action, item.checked))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    // What follows Automatic Stem, for as long as it is offered.
    let after_stem = |editor: &Editor| {
        context(editor)
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::Item(item) => Some(item.action),
                _ => None,
            })
            .skip_while(|action| *action != Action::StemAuto)
            .skip(1)
            // There is a staff below to go to.
            .skip_while(|action| *action == Action::StaffDown)
            .take(2)
            .collect::<Vec<_>>()
    };
    let choices = |ticked: Option<u8>| {
        [None, Some(1), Some(2), Some(3), Some(4), Some(5)]
            .map(|finger| (Action::Fingering(finger), Some(finger == ticked)))
            .to_vec()
    };

    // What the Dynamic group ticks, where it is offered with the hairpins.
    let dynamics = |editor: &Editor| {
        let entries = context(editor);
        let lines = entries.iter().find_map(|entry| match entry {
            Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxLines)) => Some(menu),
            _ => None,
        });
        let hairpins = lines
            .into_iter()
            .flat_map(|menu| &menu.entries)
            .filter(|entry| {
                matches!(
                    entry,
                    Entry::Item(item)
                        if matches!(item.action, Action::Crescendo | Action::Diminuendo)
                )
            })
            .count();
        let menu = entries.iter().find_map(|entry| match entry {
            Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxDynamic)) => Some(menu),
            _ => None,
        })?;
        assert_eq!(hairpins, 2);
        // None, the eleven dynamics and Other….
        assert_eq!(menu.entries.len(), 13);
        assert!(matches!(
            menu.entries.last(),
            Some(Entry::Item(item)) if item.action == Action::DynamicOther
        ));
        Some(
            menu.entries
                .iter()
                .filter_map(|entry| match entry {
                    Entry::Item(item) if item.checked == Some(true) => Some(item.action),
                    _ => None,
                })
                .collect::<Vec<_>>(),
        )
    };

    // The articulations ticked, where the submenu is offered.
    let articulations = |editor: &Editor| {
        let entries = context(editor);
        let menu = entries.iter().find_map(|entry| match entry {
            Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxArticulation)) => {
                Some(menu)
            }
            _ => None,
        })?;
        // Seven articulations, a rule, Breath Mark and Caesura.
        assert_eq!(menu.entries.len(), 10);
        Some(
            menu.entries
                .iter()
                .filter_map(|entry| match entry {
                    Entry::Item(item) if item.checked == Some(true) => Some(item.action),
                    _ => None,
                })
                .collect::<Vec<_>>(),
        )
    };
    let fermata = |editor: &Editor| {
        context(editor).into_iter().find_map(|entry| match entry {
            Entry::Item(item) if item.action == Action::Fermata => item.checked,
            _ => None,
        })
    };

    // A note: both toggles, unticked, and the fingering group with None ticked.
    assert_eq!(
        toggles(&editor),
        [(Action::Breath, Some(false)), (Action::Cue, Some(false))]
    );
    assert_eq!(fingering(&editor), Some(choices(None)));
    assert_eq!(after_stem(&editor), [Action::Tie, Action::Slur]);
    assert_eq!(dynamics(&editor), Some(vec![Action::Dynamic(None)]));
    editor.perform(Action::Dynamic(Some("mf")));
    assert_eq!(dynamics(&editor), Some(vec![Action::Dynamic(Some("mf"))]));
    // One the menu does not list ticks nothing.
    let (event, mut directions) = {
        let score = editor.doc().session().score();
        let event = score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| &staff.measures)
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .find(|event| !event.directions().is_empty())
            .expect("the dynamic is on an event");
        (event.id(), event.directions().to_vec())
    };
    directions[0].kind = DirectionKind::Dynamic("rfz".to_owned());
    let changed = editor
        .doc_mut()
        .session_mut()
        .apply(vec![Command::SetDirections { event, directions }])
        .expect("an event takes directions");
    editor.settle(&changed);
    assert_eq!(dynamics(&editor), Some(Vec::new()));
    editor.perform(Action::Dynamic(None));

    assert_eq!(articulations(&editor), Some(Vec::new()));
    assert_eq!(fermata(&editor), Some(false));
    let staccato = Action::Articulation(Articulation::Staccato);
    let tenuto = Action::Articulation(Articulation::Tenuto);
    editor.perform(tenuto);
    editor.perform(staccato);
    editor.perform(Action::Fermata);
    assert_eq!(articulations(&editor), Some(vec![staccato, tenuto]));
    assert_eq!(fermata(&editor), Some(true));
    editor.perform(staccato);
    editor.perform(Action::Fermata);
    assert_eq!(articulations(&editor), Some(vec![tenuto]));
    assert_eq!(fermata(&editor), Some(false));
    editor.perform(tenuto);
    assert_eq!(articulations(&editor), Some(Vec::new()));

    // The ticks follow what is marked.
    editor.perform(Action::Breath);
    editor.perform(Action::Cue);
    editor.perform(Action::Fingering(Some(3)));
    assert_eq!(
        toggles(&editor),
        [(Action::Breath, Some(true)), (Action::Cue, Some(true))]
    );
    assert_eq!(fingering(&editor), Some(choices(Some(3))));
    editor.perform(Action::Fingering(None));
    assert_eq!(fingering(&editor), Some(choices(None)));

    // A rest takes Cue alone.
    editor.perform(Action::Rest);
    assert!(!editor.held().rests.is_empty(), "the rest stays held");
    assert_eq!(toggles(&editor), [(Action::Cue, Some(false))]);
    assert_eq!(fingering(&editor), None);
    assert!(
        !context(&editor).iter().any(|entry| matches!(
            entry,
            Entry::Item(item) if matches!(item.action, Action::Tie | Action::Slur)
        )),
        "a rest takes neither"
    );
    assert_eq!(dynamics(&editor), Some(vec![Action::Dynamic(None)]));
    assert_eq!(articulations(&editor), None);
    assert_eq!(fermata(&editor), Some(false));
    editor.perform(Action::Fermata);
    assert_eq!(fermata(&editor), Some(true));
    editor.perform(Action::Cue);
    assert_eq!(toggles(&editor), [(Action::Cue, Some(true))]);
}

#[test]
fn pickup_is_ticked_and_refused_with_notes() {
    let Ok(fonts) = Fonts::load() else {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
        return;
    };
    let settings = NewDocument {
        time: (3, 4),
        ..NewDocument::default()
    };
    let mut editor = Editor::new(Doc::new_blank(&settings, &fonts));
    // A click on a staff line selects that bar.
    let select = |editor: &mut Editor, measure: usize| {
        let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
        let at = Point::new(staff.measures[measure].right - 2.5, staff.top + 3.0);
        editor.click(at, false, false);
        assert!(editor.holds_bars());
    };
    let pickups = |editor: &Editor| {
        let menu = context(editor).into_iter().find_map(|entry| match entry {
            Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxPickup)) => Some(menu),
            _ => None,
        })?;
        Some(
            menu.entries
                .iter()
                .map(|entry| match entry {
                    Entry::Item(item) => (item.text, item.checked == Some(true)),
                    _ => panic!("the pickup submenu holds items only"),
                })
                .collect::<Vec<_>>(),
        )
    };
    // A half and no dotted half: that is as long as the bar.
    let ticking = |ticked: Msg| {
        [
            Msg::PickupNone,
            Msg::PickupEighth,
            Msg::PickupQuarter,
            Msg::PickupDottedQuarter,
            Msg::PickupHalf,
        ]
        .map(|text| (text, text == ticked))
        .to_vec()
    };
    let number =
        |editor: &Editor| editor.doc().session().score().parts[0].staves[0].measures[0].number;
    let choose = |value| Action::Bars(BarChange::Pickup(value));

    select(&mut editor, 1);
    assert_eq!(pickups(&editor), None, "only the first bar takes a pickup");

    select(&mut editor, 0);
    assert_eq!(pickups(&editor), Some(ticking(Msg::PickupNone)));
    editor.perform(choose(Some((NoteValue::Quarter, 0))));
    assert_eq!(pickups(&editor), Some(ticking(Msg::PickupQuarter)));
    assert_eq!(number(&editor), 0);

    // With bars selected, Rest turns their rests into notes.
    editor.perform(Action::Rest);
    let revision = editor.doc().session().revision();
    editor.perform(choose(Some((NoteValue::Eighth, 0))));
    assert_eq!(editor.status(), tr(Msg::StatusHasNotes));
    assert_eq!(editor.doc().session().revision(), revision);
    assert_eq!(pickups(&editor), Some(ticking(Msg::PickupQuarter)));
}

#[test]
fn slash_styles_are_ticked_and_taken_off_by_choosing_again() {
    let Some(mut editor) = editor() else { return };
    // A click on a staff line selects that bar.
    let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
    let at = Point::new(staff.measures[1].right - 2.5, staff.top + 3.0);
    editor.click(at, false, false);
    assert!(editor.holds_bars());

    let styles = |editor: &Editor| {
        let menu = context(editor)
            .into_iter()
            .find_map(|entry| match entry {
                Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxSlashes)) => {
                    Some(menu)
                }
                _ => None,
            })
            .expect("bars are selected");
        menu.entries
            .iter()
            .map(|entry| match entry {
                Entry::Item(item) => (item.action, item.text, item.checked == Some(true)),
                _ => panic!("the slashes submenu holds items only"),
            })
            .collect::<Vec<_>>()
    };
    let ticked = |editor: &Editor| {
        styles(editor)
            .into_iter()
            .map(|(_, text, ticked)| (text, ticked))
            .collect::<Vec<_>>()
    };
    let ticking = |chosen: Option<Msg>| {
        [Msg::CtxSlashBeats, Msg::CtxSlashRhythm]
            .map(|text| (text, Some(text) == chosen))
            .to_vec()
    };

    assert_eq!(ticked(&editor), ticking(None));
    for (action, text, _) in styles(&editor) {
        editor.perform(action);
        assert_eq!(ticked(&editor), ticking(Some(text)));
        editor.perform(action);
        assert_eq!(ticked(&editor), ticking(None));
    }
}

#[test]
fn custom_key_is_ticked_under_the_usual_keys() {
    let Some(mut editor) = editor() else { return };
    // A click on a staff line selects that bar.
    let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
    let at = Point::new(staff.measures[1].right - 2.5, staff.top + 3.0);
    editor.click(at, false, false);

    let ticked = |editor: &Editor| {
        let menu = context(editor)
            .into_iter()
            .find_map(|entry| match entry {
                Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxKey)) => Some(menu),
                _ => None,
            })
            .expect("bars are selected");
        let items: Vec<_> = menu
            .entries
            .iter()
            .map(|entry| match entry {
                Entry::Item(item) => (item.text, item.checked == Some(true)),
                _ => panic!("the key submenu holds items only"),
            })
            .collect();
        assert_eq!(items.last().map(|item| item.0), Some(Msg::CtxCustomKey));
        let ticked = items.into_iter().filter(|item| item.1);
        ticked.map(|item| item.0).collect::<Vec<_>>()
    };

    assert_eq!(ticked(&editor), [Msg::KeyNone]);
    assert_eq!(
        editor.perform(Action::CustomKey),
        Effect::CustomKey,
        "the dialog is asked for"
    );
    let (range, _) = editor.key_asked().expect("bars are selected");
    editor.change_key(&range, &Signature::read("Bb F#").expect("typed signs"));
    assert_eq!(ticked(&editor), [Msg::CtxCustomKey]);
    editor.perform(Action::Bars(BarChange::Key(0)));
    assert_eq!(ticked(&editor), [Msg::KeyNone]);
}

/// Enters a quarter note on the middle line, `across` of the way along the
/// first bar, and leaves it held.
fn held_note(editor: &mut Editor, across: f32) -> Id {
    editor.perform(Action::Enter);
    let staff = &editor.doc().session().layout().pages[0].systems[0].staves[0];
    let bar = &staff.measures[0];
    let at = Point::new(bar.left + (bar.right - bar.left) * across, staff.top + 2.0);
    editor.click(at, false, false);
    editor.perform(Action::Select);
    assert_eq!(editor.held().notes.len(), 1);
    editor.held().notes[0]
}

fn quarter_tones(editor: &Editor) -> Menu {
    context(editor)
        .into_iter()
        .find_map(|entry| match entry {
            Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxQuarterTones)) => {
                Some(menu)
            }
            _ => None,
        })
        .expect("a note's menu has the quarter tones")
}

#[test]
fn quarter_menu_gives_the_sign_it_names() {
    let Some(mut editor) = editor() else { return };
    let offered = |editor: &Editor| {
        context(editor).iter().any(|entry| {
            matches!(entry, Entry::Submenu(menu)
                if matches!(menu.kind, Kind::Plain(Msg::CtxQuarterTones)))
        })
    };
    assert!(!offered(&editor), "nothing is held");
    let note = held_note(&mut editor, 0.1);

    // It follows Natural.
    let entries = context(&editor);
    let at = entries
        .iter()
        .position(|entry| matches!(entry, Entry::Item(item) if item.action == Action::Natural))
        .expect("a note takes a natural");
    assert!(matches!(&entries[at + 1], Entry::Submenu(menu)
        if matches!(menu.kind, Kind::Plain(Msg::CtxQuarterTones))));

    let rows: Vec<Option<(Accidental, Msg)>> = quarter_tones(&editor)
        .entries
        .iter()
        .map(|entry| match entry {
            Entry::Item(item) => match item.action {
                Action::QuarterSign(sign) => Some((sign, item.text)),
                other => panic!("not a sign: {other:?}"),
            },
            Entry::Separator => None,
            other => panic!("not a row of the submenu: {other:?}"),
        })
        .collect();
    assert_eq!(
        rows,
        [
            Some((Accidental::QuarterSharp, Msg::CtxQuarterSharp)),
            Some((Accidental::ThreeQuarterSharp, Msg::CtxThreeQuarterSharp)),
            Some((Accidental::QuarterFlat, Msg::CtxQuarterFlat)),
            Some((Accidental::ThreeQuarterFlat, Msg::CtxThreeQuarterFlat)),
            None,
            Some((Accidental::NaturalUp, Msg::CtxNaturalUp)),
            Some((Accidental::NaturalDown, Msg::CtxNaturalDown)),
            Some((Accidental::SharpUp, Msg::CtxSharpUp)),
            Some((Accidental::SharpDown, Msg::CtxSharpDown)),
            Some((Accidental::FlatUp, Msg::CtxFlatUp)),
            Some((Accidental::FlatDown, Msg::CtxFlatDown)),
        ]
    );

    let printed = |editor: &Editor| {
        let held = editor.doc().session().score().note(note).unwrap();
        (held.accidental, held.pitch().unwrap().alter_quarters)
    };
    for (sign, _) in rows.into_iter().flatten() {
        let item = Action::QuarterSign(sign);
        assert_eq!(editor.perform(item), Effect::Redraw, "{sign:?}");
        assert_eq!(printed(&editor), (Some(sign), sign.quarters()));
        assert_eq!(editor.perform(item), Effect::Redraw, "{sign:?}");
        assert_eq!(printed(&editor), (None, 0), "{sign:?}");
    }
}

#[test]
fn quarter_menu_shows_the_key_beside_what_it_gives() {
    let Some(mut editor) = editor() else { return };
    held_note(&mut editor, 0.1);
    let capped = |editor: &Editor| -> Vec<(Accidental, String)> {
        quarter_tones(editor)
            .entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item(item) => {
                    let Action::QuarterSign(sign) = item.action else {
                        panic!("not a sign: {:?}", item.action);
                    };
                    let keys = item.accelerator?.keys(false).join(" ");
                    Some((sign, keys))
                }
                _ => None,
            })
            .collect()
    };
    let beside = |signs: [Accidental; 4], keys: [&str; 4]| -> Vec<(Accidental, String)> {
        signs.into_iter().zip(keys.map(str::to_owned)).collect()
    };
    let stein = beside(
        [
            Accidental::QuarterSharp,
            Accidental::ThreeQuarterSharp,
            Accidental::QuarterFlat,
            Accidental::ThreeQuarterFlat,
        ],
        ["Alt =", "Shift Alt =", "Alt -", "Shift Alt -"],
    );
    let arrows = beside(
        [
            Accidental::NaturalUp,
            Accidental::NaturalDown,
            Accidental::SharpUp,
            Accidental::FlatDown,
        ],
        ["Alt =", "Alt -", "Shift Alt =", "Shift Alt -"],
    );

    // A score without quarter tones follows the preference, also one changed
    // since the menu was last asked for.
    assert_eq!(capped(&editor), stein);
    editor.doc_mut().set_quarter_form(QuarterForm::Arrows);
    assert_eq!(capped(&editor), arrows);
    editor.doc_mut().set_quarter_form(QuarterForm::Stein);
    assert_eq!(capped(&editor), stein);

    // What the score prints goes before it, and goes with the edit.
    editor.perform(Action::QuarterSign(Accidental::SharpDown));
    assert_eq!(capped(&editor), arrows);
    editor.perform(Action::Undo);
    held_note(&mut editor, 0.1);
    assert_eq!(capped(&editor), stein);
}

#[test]
fn lines_are_ticked_turned_and_taken_off() {
    let Some(mut editor) = editor() else { return };
    held_note(&mut editor, 0.3);
    // The straight lines the Lines submenu offers, each with its tick.
    let rows = |editor: &Editor| {
        let entries = context(editor);
        let lines = entries.iter().find_map(|entry| match entry {
            Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxLines)) => Some(menu),
            _ => None,
        });
        (lines.expect("a note's menu has Lines").entries.iter())
            .filter_map(|entry| match entry {
                Entry::Item(item) => match item.action {
                    Action::Line(
                        LineKind::Line
                        | LineKind::DashedLine
                        | LineKind::Bracket
                        | LineKind::DashedBracket,
                    ) => Some((item.text, item.checked == Some(true))),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let ticked = |kind: Option<Msg>| {
        [
            Msg::LineSolid,
            Msg::LineDashed,
            Msg::LineBracket,
            Msg::LineDashedBracket,
        ]
        .map(|text| (text, Some(text) == kind))
        .to_vec()
    };

    assert_eq!(rows(&editor), ticked(None));
    editor.perform(Action::Line(LineKind::Bracket));
    assert_eq!(rows(&editor), ticked(Some(Msg::LineBracket)));
    editor.perform(Action::Line(LineKind::DashedBracket));
    assert_eq!(rows(&editor), ticked(Some(Msg::LineDashedBracket)));
    editor.perform(Action::Line(LineKind::DashedBracket));
    assert_eq!(rows(&editor), ticked(None));
}

#[test]
fn staff_bracket_is_offered_for_two_parts_and_ticked() {
    let Ok(fonts) = Fonts::load() else {
        eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
        return;
    };
    let editor = |instruments: Vec<Instrument>| {
        let document = NewDocument {
            instruments,
            ..NewDocument::default()
        };
        let mut editor = Editor::new(Doc::new_blank(&document, &fonts));
        editor.perform(Action::SelectAll);
        assert!(editor.holds_bars());
        editor
    };
    let submenu = |editor: &Editor| {
        context(editor).into_iter().find_map(|entry| match entry {
            Entry::Submenu(menu) if matches!(menu.kind, Kind::Plain(Msg::CtxStaffBracket)) => Some(
                menu.entries
                    .into_iter()
                    .filter_map(|entry| match entry {
                        Entry::Item(item) => Some((item.text, item.action, item.checked)),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
    };
    let brace = |editor: &Editor| {
        submenu(editor)
            .expect("two parts are selected")
            .into_iter()
            .find(|&(text, ..)| text == Msg::StaffBracketBrace)
            .expect("Brace is offered")
    };

    // The two staves of a piano are one part.
    assert_eq!(submenu(&editor(vec![Instrument::Piano])), None);
    let mut violins = editor(vec![Instrument::Violin; 2]);
    let (_, action, ticked) = brace(&violins);
    assert_eq!(ticked, Some(false));
    violins.perform(action);
    assert_eq!(brace(&violins).2, Some(true));
}
