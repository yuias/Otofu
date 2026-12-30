//! The menu bar as data.
//!
//! One model feeds the platform's menu bar, so what the menus offer, which
//! items are off and which are ticked is decided here and tested without a
//! window. The structure depends only on the platform and the formats in the
//! build; editor state changes an item's `enabled` and `checked` alone, which
//! is what lets the native side update items in place.

use std::borrow::Cow;

use otofu_engrave::layout::MarkRole;
use otofu_formats::Format;
use otofu_model::{
    Accidental, Arpeggio, Articulation, BarStyle, Barline, Clef, Duration, GroupSymbol, Key,
    NoteValue, NoteheadShape, OrnamentKind, RollDirection, SlideLength,
};
use otofu_session::{
    BarChange, BarMarks, ChordMark, LineKind, RehearsalStyle, RepeatSign, StaffBracket, TypeLine,
};

use crate::{
    actions::{Action, Binding},
    dialogs::new_score::KEYS,
    editor::{CLEFS, DYNAMICS, Editor, HEADS},
    i18n::{Msg, tr},
    prefs::Paper,
};

/// An item the platform provides. It acts on the window or the process, not on
/// the editor, so it has no [`Action`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standard {
    Hide,
    HideOthers,
    ShowAll,
    Minimize,
    Zoom,
}

/// An item that performs an action.
#[derive(Debug, Clone)]
pub struct Item {
    pub action: Action,
    pub text: Msg,
    pub enabled: bool,
    /// `Some` for an item that is ticked or not: the choices of a group.
    pub checked: Option<bool>,
    /// The binding the menus show: the action's first in the shared key table,
    /// or for a quarter-tone sign that of the key which gives it in this score.
    pub accelerator: Option<&'static Binding>,
}

#[derive(Debug, Clone)]
pub enum Entry {
    Item(Item),
    Standard(Standard, Msg),
    Submenu(Menu),
    Separator,
}

#[derive(Debug, Clone, Copy)]
pub enum Kind {
    /// The macOS application menu, which the system titles with the app's name.
    App,
    /// The macOS Window menu, to which the system adds the open windows.
    Window,
    Plain(Msg),
}

#[derive(Debug, Clone)]
pub struct Menu {
    pub kind: Kind,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone)]
pub struct MenuModel {
    pub menus: Vec<Menu>,
}

fn item(action: Action, text: Msg) -> Item {
    Item {
        action,
        text,
        enabled: true,
        checked: None,
        accelerator: action.binding(),
    }
}

impl Item {
    /// The words of the row: its message, or for a count of bars the number,
    /// which is the same in every language.
    pub fn label(&self) -> Cow<'static, str> {
        match self.action {
            Action::Bars(BarChange::PerSystem(count)) => count.to_string().into(),
            _ => tr(self.text).into(),
        }
    }
}

impl MenuModel {
    /// The menus for `editor`, with `paper` as the paper colour in use and
    /// `formats` as the formats of this build. `mac` picks the macOS layout,
    /// otherwise the Windows one.
    pub fn new(editor: &Editor, paper: Paper, formats: &[&dyn Format], mac: bool) -> Self {
        let has = |id: &str| formats.iter().any(|format| format.id() == id);
        let session = editor.doc().session();
        let mut menus = Vec::new();

        if mac {
            menus.push(Menu {
                kind: Kind::App,
                entries: vec![
                    Entry::Item(item(Action::About, Msg::AppMenuAbout)),
                    Entry::Separator,
                    Entry::Item(item(Action::Preferences, Msg::AppMenuSettings)),
                    Entry::Separator,
                    Entry::Standard(Standard::Hide, Msg::AppMenuHide),
                    Entry::Standard(Standard::HideOthers, Msg::AppMenuHideOthers),
                    Entry::Standard(Standard::ShowAll, Msg::AppMenuShowAll),
                    Entry::Separator,
                    // Not the system's Quit, which ends the process without a
                    // close request and so skips the unsaved-changes prompt.
                    Entry::Item(item(Action::Quit, Msg::AppMenuQuit)),
                ],
            });
        }

        let mut file = vec![
            Entry::Item(item(Action::New, Msg::MenuNew)),
            Entry::Item(item(Action::Open, Msg::MenuOpen)),
        ];
        if has("musicxml") {
            file.push(Entry::Submenu(Menu {
                kind: Kind::Plain(Msg::MenuImport),
                entries: vec![Entry::Item(item(
                    Action::ImportMusicXml,
                    Msg::MenuImportMusicxml,
                ))],
            }));
        }
        file.push(Entry::Submenu(Menu {
            kind: Kind::Plain(Msg::MenuExport),
            entries: [
                has("musicxml")
                    .then(|| Entry::Item(item(Action::ExportMusicXml, Msg::MenuExportMusicxml))),
                Some(Entry::Item(item(Action::ExportPdf, Msg::MenuExportPdf))),
            ]
            .into_iter()
            .flatten()
            .collect(),
        }));
        file.push(Entry::Separator);
        file.push(Entry::Item(item(Action::Save, Msg::AppMenuSave)));
        file.push(Entry::Item(item(Action::SaveAs, Msg::AppMenuSaveAs)));
        file.push(Entry::Item(item(Action::Instruments, Msg::MenuInstruments)));
        file.push(Entry::Item(item(Action::FileInfo, Msg::MenuFileInfo)));
        file.push(Entry::Item(item(Action::Layout, Msg::MenuLayout)));
        file.push(Entry::Item(item(Action::Print, Msg::MenuPrint)));
        if !mac {
            file.push(Entry::Separator);
            file.push(Entry::Item(item(Action::Quit, Msg::AppMenuExit)));
        }
        menus.push(Menu {
            kind: Kind::Plain(Msg::MenuFile),
            entries: file,
        });

        let mut edit = vec![
            Entry::Item(Item {
                enabled: session.can_undo(),
                ..item(Action::Undo, Msg::MenuUndo)
            }),
            Entry::Item(Item {
                enabled: session.can_redo(),
                ..item(Action::Redo, Msg::MenuRedo)
            }),
        ];
        // Never turned off: a disabled item still takes its key, which a
        // text field being typed in is owed.
        edit.push(Entry::Separator);
        edit.push(Entry::Item(item(Action::SelectAll, Msg::MenuSelectAll)));
        // On macOS the system puts Settings in the application menu.
        if !mac {
            edit.push(Entry::Separator);
            edit.push(Entry::Item(item(
                Action::Preferences,
                Msg::AppMenuPreferences,
            )));
        }
        menus.push(Menu {
            kind: Kind::Plain(Msg::MenuEdit),
            entries: edit,
        });

        if has("midi") {
            menus.push(Menu {
                kind: Kind::Plain(Msg::MenuMidi),
                entries: vec![
                    Entry::Item(item(Action::ImportMidi, Msg::MenuImportMidi)),
                    Entry::Item(item(Action::Quantisation, Msg::MenuQuantisation)),
                ],
            });
        }

        // muda has no radio item, so the group is check items, one of them set.
        let papers = [
            (Paper::Neutral, Msg::PaperNeutral),
            (Paper::Warm, Msg::PaperWarm),
            (Paper::White, Msg::PaperWhite),
        ];
        menus.push(Menu {
            kind: Kind::Plain(Msg::MenuView),
            entries: vec![Entry::Submenu(Menu {
                kind: Kind::Plain(Msg::PaperColour),
                entries: papers
                    .into_iter()
                    .map(|(choice, text)| {
                        Entry::Item(Item {
                            checked: Some(choice == paper),
                            ..item(Action::Paper(choice), text)
                        })
                    })
                    .collect(),
            })],
        });

        if mac {
            menus.push(Menu {
                kind: Kind::Window,
                entries: vec![
                    Entry::Standard(Standard::Minimize, Msg::AppMenuMinimize),
                    Entry::Standard(Standard::Zoom, Msg::AppMenuZoom),
                ],
            });
        }

        menus.retain(|menu| !menu.entries.is_empty());
        MenuModel { menus }
    }

    /// Every action item, in the order the menus show them.
    pub fn items(&self) -> Vec<&Item> {
        fn collect<'a>(menu: &'a Menu, items: &mut Vec<&'a Item>) {
            for entry in &menu.entries {
                match entry {
                    Entry::Item(item) => items.push(item),
                    Entry::Submenu(submenu) => collect(submenu, items),
                    Entry::Standard(..) | Entry::Separator => {}
                }
            }
        }
        let mut items = Vec::new();
        for menu in &self.menus {
            collect(menu, &mut items);
        }
        items
    }
}

/// The name of the ending numbered `number`, past the first.
fn next_ending(number: u8) -> Msg {
    match number {
        2 => Msg::CtxSecondEnding,
        3 => Msg::CtxThirdEnding,
        4 => Msg::CtxFourthEnding,
        _ => Msg::CtxLaterEnding,
    }
}

fn head_name(head: NoteheadShape) -> Msg {
    match head {
        NoteheadShape::Normal => Msg::HeadNormal,
        NoteheadShape::X => Msg::HeadX,
        NoteheadShape::CircleX => Msg::HeadCircleX,
        NoteheadShape::Diamond => Msg::HeadDiamond,
        NoteheadShape::Triangle => Msg::HeadTriangle,
        NoteheadShape::Cross => Msg::HeadCross,
        NoteheadShape::Slash => Msg::HeadSlash,
        NoteheadShape::Square => Msg::HeadSquare,
    }
}

/// The Clef submenu, ticking `current`, for selected bars or for one note.
fn clefs(current: Option<Clef>, action: fn(Clef) -> Action) -> Entry {
    Entry::Submenu(Menu {
        kind: Kind::Plain(Msg::CtxClef),
        entries: CLEFS
            .into_iter()
            .map(|(clef, text)| {
                Entry::Item(Item {
                    checked: Some(current == Some(clef)),
                    ..item(action(clef), text)
                })
            })
            .collect(),
    })
}

/// The Layout submenu: what sets where the systems and pages of the selected
/// bars start.
fn layout_menu(marks: &BarMarks) -> Entry {
    let plain = |change, text| Entry::Item(item(Action::Bars(change), text));
    let tick = |change, text, checked| {
        Entry::Item(Item {
            checked: Some(checked),
            ..item(Action::Bars(change), text)
        })
    };
    let breaks = [
        marks.takes_break.then(|| {
            tick(
                BarChange::SystemBreak,
                Msg::CtxSystemBreak,
                marks.system_break,
            )
        }),
        marks
            .takes_break
            .then(|| tick(BarChange::PageBreak, Msg::CtxPageBreak, marks.page_break)),
    ];
    let moves = [
        marks
            .takes_previous
            .then(|| plain(BarChange::Previous, Msg::CtxMovePrevious)),
        marks
            .takes_next
            .then(|| plain(BarChange::Next, Msg::CtxMoveNext)),
    ];
    let counts = Entry::Submenu(Menu {
        kind: Kind::Plain(Msg::CtxPerSystem),
        entries: (1..=8)
            .map(|count| plain(BarChange::PerSystem(count), Msg::CtxPerSystem))
            .collect(),
    });
    let kept = [
        Some(tick(
            BarChange::OneSystem,
            Msg::CtxOneSystem,
            marks.one_system,
        )),
        Some(counts),
    ];
    let cleared = [
        marks
            .clears_breaks
            .then(|| plain(BarChange::ClearBreaks, Msg::CtxClearBreaks)),
        None,
    ];

    let mut entries = Vec::new();
    for group in [breaks, moves, kept, cleared] {
        let mut group = group.into_iter().flatten().peekable();
        if group.peek().is_none() {
            continue;
        }
        if !entries.is_empty() {
            entries.push(Entry::Separator);
        }
        entries.extend(group);
    }
    Entry::Submenu(Menu {
        kind: Kind::Plain(Msg::CtxLayout),
        entries,
    })
}

/// The Staff Bracket submenu: the sign and the barlines of the group over the
/// selected parts, and the way back to the automatic brackets.
fn staff_bracket_menu(offered: StaffBracket) -> Entry {
    let tick = |change, text, checked| {
        Entry::Item(Item {
            checked: Some(checked),
            ..item(Action::Bars(change), text)
        })
    };
    let signs = [
        (GroupSymbol::Bracket, Msg::StaffBracketBracket),
        (GroupSymbol::Brace, Msg::StaffBracketBrace),
        (GroupSymbol::Line, Msg::StaffBracketLine),
    ];
    let mut entries: Vec<Entry> = signs
        .into_iter()
        .map(|(symbol, text)| {
            let ticked = offered.symbol == Some(symbol);
            tick(BarChange::StaffBracket(symbol), text, ticked)
        })
        .collect();
    if let Some(through) = offered.through {
        entries.push(Entry::Separator);
        entries.push(tick(
            BarChange::BarlinesThrough,
            Msg::StaffBracketBarlines,
            through,
        ));
    }
    if !offered.automatic {
        entries.push(Entry::Separator);
        entries.push(Entry::Item(item(
            Action::Bars(BarChange::AutoBrackets),
            Msg::StaffBracketAuto,
        )));
    }
    Entry::Submenu(Menu {
        kind: Kind::Plain(Msg::CtxStaffBracket),
        entries,
    })
}

/// The Lines submenu: hairpins where notes or rests are held, and each other
/// line that choosing would do something about. `None` where there is none.
fn lines(editor: &Editor, hairpins: bool) -> Option<Entry> {
    let offered = editor.line_rows();
    let rows = |choices: &[(LineKind, Msg)]| -> Vec<Entry> {
        choices
            .iter()
            .filter_map(|&(kind, text)| {
                let &(_, ticked) = offered.iter().find(|(offered, _)| *offered == kind)?;
                Some(Entry::Item(Item {
                    checked: Some(ticked),
                    ..item(Action::Line(kind), text)
                }))
            })
            .collect()
    };
    let hairpins = if hairpins {
        vec![
            Entry::Item(item(Action::Crescendo, Msg::CtxCrescendo)),
            Entry::Item(item(Action::Diminuendo, Msg::CtxDiminuendo)),
        ]
    } else {
        Vec::new()
    };
    let octaves = rows(&[
        (LineKind::OctaveUp, Msg::Line8va),
        (LineKind::OctaveDown, Msg::Line8vb),
        (LineKind::TwoOctavesUp, Msg::Line15ma),
        (LineKind::TwoOctavesDown, Msg::Line15mb),
    ]);
    let trill = rows(&[(LineKind::Trill, Msg::LineTrill)]);
    let pedals = rows(&[
        (LineKind::Pedal, Msg::LinePedal),
        (LineKind::PedalLine, Msg::LinePedalLine),
    ]);

    let glissandi = rows(&[
        (LineKind::Glissando, Msg::LineGlissando),
        (LineKind::GlissandoWavy, Msg::LineGlissandoWavy),
    ]);
    let slur = rows(&[(LineKind::DashedSlur, Msg::LineDashedSlur)]);
    let straight = rows(&[
        (LineKind::Line, Msg::LineSolid),
        (LineKind::DashedLine, Msg::LineDashed),
        (LineKind::Bracket, Msg::LineBracket),
        (LineKind::DashedBracket, Msg::LineDashedBracket),
    ]);

    let mut entries = Vec::new();
    for group in [hairpins, octaves, trill, pedals, glissandi, slur, straight] {
        if group.is_empty() {
            continue;
        }
        if !entries.is_empty() {
            entries.push(Entry::Separator);
        }
        entries.extend(group);
    }
    (!entries.is_empty()).then_some(Entry::Submenu(Menu {
        kind: Kind::Plain(Msg::CtxLines),
        entries,
    }))
}

/// What the page's context menu offers for the selection: only what applies
/// to what is held, in groups with a rule between them, and File Info last
/// wherever the menu is opened.
pub fn context(editor: &Editor) -> Vec<Entry> {
    let held = editor.held();
    let (notes, chords) = (!held.notes.is_empty(), !held.chords.is_empty());
    let (graces, rests) = (!held.graces.is_empty(), !held.rests.is_empty());
    let curves = !held.curves.is_empty();
    // Octave lines, trill lines and glissandi; the ink of a pedal holds the
    // note or rest it hangs on instead.
    let held_lines = !held.lines.is_empty();
    let plain = |action, text| Entry::Item(item(action, text));

    // Delete only empties selected bars, so it is told apart from taking them
    // out of the score.
    let bars = editor.holds_bars();
    let mut clipboard = Vec::new();
    let mut measures = Vec::new();
    if bars {
        clipboard.push(plain(Action::Cut, Msg::CtxCut));
        clipboard.push(plain(Action::Copy, Msg::CtxCopy));
        clipboard.push(plain(Action::Paste, Msg::CtxPaste));
        measures.push(plain(Action::InsertBarsBefore, Msg::CtxInsertBefore));
        measures.push(plain(Action::InsertBarsAfter, Msg::CtxInsertAfter));
        measures.push(plain(Action::RemoveBars, Msg::CtxRemoveBars));
    }

    let mut signs = Vec::new();
    if let Some(marks) = editor.bar_marks() {
        let choice = |change, text, checked| {
            Entry::Item(Item {
                checked: Some(checked),
                ..item(Action::Bars(change), text)
            })
        };
        if marks.takes_clef {
            signs.push(clefs(marks.clef, |clef| {
                Action::Bars(BarChange::Clef(clef))
            }));
        }
        if let Some(key) = &marks.key {
            let custom = Entry::Item(Item {
                checked: Some(matches!(key, Key::Custom(_))),
                ..item(Action::CustomKey, Msg::CtxCustomKey)
            });
            signs.push(Entry::Submenu(Menu {
                kind: Kind::Plain(Msg::CtxKey),
                entries: KEYS
                    .into_iter()
                    .map(|(fifths, text)| {
                        choice(BarChange::Key(fifths), text, *key == Key::Fifths(fifths))
                    })
                    .chain([custom])
                    .collect(),
            }));
        }
        let styles = [
            (BarStyle::Slashes, Msg::CtxSlashBeats),
            (BarStyle::Rhythm, Msg::CtxSlashRhythm),
        ];
        signs.push(Entry::Submenu(Menu {
            kind: Kind::Plain(Msg::CtxSlashes),
            entries: styles
                .into_iter()
                .map(|(style, text)| {
                    choice(BarChange::Slashes(style), text, marks.style == Some(style))
                })
                .collect(),
        }));
        if marks.takes_instrument {
            signs.push(plain(Action::ChangeInstrument, Msg::CtxInstrument));
        }
        if let Some(offered) = marks.staff_bracket {
            signs.push(staff_bracket_menu(offered));
        }
        signs.push(plain(Action::TimeSignature, Msg::CtxTime));
        if marks.takes_pickup {
            let lengths = [
                (NoteValue::Eighth, 0, Msg::PickupEighth),
                (NoteValue::Quarter, 0, Msg::PickupQuarter),
                (NoteValue::Quarter, 1, Msg::PickupDottedQuarter),
                (NoteValue::Half, 0, Msg::PickupHalf),
                (NoteValue::Half, 1, Msg::PickupDottedHalf),
            ];
            let bar = marks.time.measure_length();
            let pickup =
                |value, text| choice(BarChange::Pickup(value), text, marks.pickup == value);
            let shorter = lengths
                .into_iter()
                .filter(|&(value, dots, _)| {
                    Duration::dotted(value, dots).whole_notes(&marks.time) < bar
                })
                .map(|(value, dots, text)| pickup(Some((value, dots)), text));
            signs.push(Entry::Submenu(Menu {
                kind: Kind::Plain(Msg::CtxPickup),
                entries: std::iter::once(pickup(None, Msg::PickupNone))
                    .chain(shorter)
                    .collect(),
            }));
        }
        let barlines = [
            (Barline::Regular, Msg::BarlineSingle),
            (Barline::Double, Msg::BarlineDouble),
            (Barline::Final, Msg::BarlineFinal),
        ];
        signs.push(Entry::Submenu(Menu {
            kind: Kind::Plain(Msg::CtxBarline),
            entries: barlines
                .into_iter()
                .map(|(style, text)| {
                    choice(BarChange::Barline(style), text, marks.barline == style)
                })
                .collect(),
        }));
        signs.push(choice(BarChange::Repeat, Msg::CtxRepeat, marks.repeat));
        signs.push(choice(
            BarChange::FirstEnding,
            Msg::CtxFirstEnding,
            marks.first_ending,
        ));
        signs.push(choice(
            BarChange::NextEnding,
            next_ending(marks.next_number),
            marks.next_ending,
        ));
        if marks.ending.is_some() {
            signs.push(plain(Action::EndingNumbers, Msg::CtxEndingNumbers));
        }
        if let Some(times) = marks.times {
            let counts = [(2, Msg::Times2), (3, Msg::Times3), (4, Msg::Times4)];
            signs.push(Entry::Submenu(Menu {
                kind: Kind::Plain(Msg::CtxTimes),
                entries: counts
                    .into_iter()
                    .map(|(count, text)| choice(BarChange::Times(count), text, times == count))
                    .collect(),
            }));
        }
        signs.push(layout_menu(&marks));
    }

    let mut top = Vec::new();
    if notes || chords || graces || rests || curves || held_lines {
        let text = if bars {
            Msg::CtxClearBars
        } else {
            Msg::CtxDelete
        };
        top.push(plain(Action::Delete, text));
    }
    let flips_lines = editor.line_flip().is_some();
    if flips_lines {
        top.push(plain(Action::Stem, Msg::CtxCurveFlip));
    }
    if curves && !(notes || chords || graces || rests) {
        top.push(plain(Action::Stem, Msg::CtxCurveFlip));
        top.push(plain(Action::StemAuto, Msg::CtxCurveAuto));
    }
    let marked = editor.marked();
    // A grace takes no rest.
    if chords || rests {
        top.push(plain(Action::Rest, Msg::CtxRest));
    }
    // With graces alone held the menu is short, so their two items stand at the
    // top level; a note's is under Ornaments and Tremolos.
    if graces && !chords && !bars {
        top.push(Entry::Item(Item {
            checked: Some(true),
            ..item(Action::Grace, Msg::CtxGrace)
        }));
        top.push(Entry::Item(Item {
            checked: Some(marked.grace_slash),
            ..item(Action::GraceSlash, Msg::CtxGraceSlash)
        }));
    }

    let mut kinds = Vec::new();
    if notes || editor.holds_ornaments_only() {
        kinds.push(plain(Action::Sharp, Msg::CtxSharp));
        kinds.push(plain(Action::Flat, Msg::CtxFlat));
        kinds.push(plain(Action::Natural, Msg::CtxNatural));
        let form = editor.key_form();
        let choice = |(sign, text): (Accidental, Msg)| {
            // The key names an amount, so its cap stands by the sign it gives.
            let key = (Accidental::of_quarters(sign.quarters(), form) == Some(sign))
                .then(|| Action::Quarter(sign.quarters()).binding())
                .flatten();
            Entry::Item(Item {
                accelerator: key,
                ..item(Action::QuarterSign(sign), text)
            })
        };
        let stein = [
            (Accidental::QuarterSharp, Msg::CtxQuarterSharp),
            (Accidental::ThreeQuarterSharp, Msg::CtxThreeQuarterSharp),
            (Accidental::QuarterFlat, Msg::CtxQuarterFlat),
            (Accidental::ThreeQuarterFlat, Msg::CtxThreeQuarterFlat),
        ];
        let arrows = [
            (Accidental::NaturalUp, Msg::CtxNaturalUp),
            (Accidental::NaturalDown, Msg::CtxNaturalDown),
            (Accidental::SharpUp, Msg::CtxSharpUp),
            (Accidental::SharpDown, Msg::CtxSharpDown),
            (Accidental::FlatUp, Msg::CtxFlatUp),
            (Accidental::FlatDown, Msg::CtxFlatDown),
        ];
        kinds.push(Entry::Submenu(Menu {
            kind: Kind::Plain(Msg::CtxQuarterTones),
            entries: (stein.into_iter().map(choice))
                .chain([Entry::Separator])
                .chain(arrows.into_iter().map(choice))
                .collect(),
        }));
    }
    // Dots go on rests where no chord is held.
    if chords || rests {
        kinds.push(plain(Action::Dot, Msg::CtxDot));
        kinds.push(Entry::Item(Item {
            checked: Some(marked.double_dot),
            ..item(Action::DoubleDot, Msg::CtxDoubleDot)
        }));
        if !bars {
            let text = if marked.tuplet {
                Msg::CtxTupletOff
            } else {
                Msg::CtxTriplet
            };
            kinds.push(plain(Action::Tuplet, text));
            // A tuplet keeps its ratio until it is taken off.
            if !marked.tuplet {
                kinds.push(plain(Action::TupletOther, Msg::CtxTuplet));
            }
        }
    }
    if chords {
        // A held line stands on its chord, and Flip is the line's then.
        if !flips_lines {
            kinds.push(plain(Action::Stem, Msg::CtxStemFlip));
            kinds.push(plain(Action::StemAuto, Msg::CtxStemAuto));
        }
        // The menu is long already, so the beam items share a submenu, and they
        // and the staff items stand only where they do something.
        let (session, ids) = (editor.doc().session(), editor.ids());
        let mut beams = Vec::new();
        if session.beam_toggle(&ids).is_some() {
            beams.push(plain(Action::Beam, Msg::CtxBeam));
        }
        let marks = session.beam_marks(&ids);
        if let Some(broken) = marks.secondary {
            beams.push(Entry::Item(Item {
                checked: Some(broken),
                ..item(Action::SecondaryBeam, Msg::CtxBeamSecondary)
            }));
        }
        if let Some(flat) = marks.flat {
            beams.push(Entry::Item(Item {
                checked: Some(flat),
                ..item(Action::FlatBeam, Msg::CtxBeamFlat)
            }));
        }
        if session.beam_auto(&ids).is_some() {
            beams.push(plain(Action::BeamAuto, Msg::CtxBeamAuto));
        }
        if !beams.is_empty() {
            kinds.push(Entry::Submenu(Menu {
                kind: Kind::Plain(Msg::CtxBeams),
                entries: beams,
            }));
        }
        if session.crosses_staff(&ids, false) {
            kinds.push(plain(Action::StaffUp, Msg::CtxStaffUp));
        }
        if session.crosses_staff(&ids, true) {
            kinds.push(plain(Action::StaffDown, Msg::CtxStaffDown));
        }
        kinds.push(plain(Action::Tie, Msg::CtxTie));
        kinds.push(plain(Action::Slur, Msg::CtxSlur));
    }
    if notes {
        let current = editor.head();
        kinds.push(Entry::Submenu(Menu {
            kind: Kind::Plain(Msg::CtxNotehead),
            entries: HEADS
                .into_iter()
                .map(|head| {
                    Entry::Item(Item {
                        checked: Some(current == Some(head)),
                        ..item(Action::Notehead(head), head_name(head))
                    })
                })
                .collect(),
        }));
    }

    let mut lines = lines(editor, chords || rests);
    if notes || chords || rests {
        if chords || rests {
            let none = (None, Msg::DynamicNone);
            let dynamics = DYNAMICS.map(|(dynamic, text)| (Some(dynamic), text));
            kinds.push(Entry::Submenu(Menu {
                kind: Kind::Plain(Msg::CtxDynamic),
                entries: std::iter::once(none)
                    .chain(dynamics)
                    .map(|(dynamic, text)| {
                        Entry::Item(Item {
                            // An unlisted dynamic ticks nothing.
                            checked: Some(marked.dynamic.as_deref() == dynamic),
                            ..item(Action::Dynamic(dynamic), text)
                        })
                    })
                    .chain([plain(Action::DynamicOther, Msg::DynamicOther)])
                    .collect(),
            }));
        }
        kinds.extend(lines.take());
        if let Some(there) = editor.place_marks() {
            let choice = |action, text, checked| {
                Entry::Item(Item {
                    checked: Some(checked),
                    ..item(action, text)
                })
            };
            let styles = [
                (RehearsalStyle::Letter, Msg::CtxRehearsalLetter),
                (RehearsalStyle::Number, Msg::CtxRehearsalNumber),
                (RehearsalStyle::Measure, Msg::CtxRehearsalMeasure),
            ];
            let repeats = [
                (RepeatSign::Segno, Msg::CtxSegno),
                (RepeatSign::Coda, Msg::CtxCoda),
                (RepeatSign::ToCoda, Msg::RepeatToCoda),
                (RepeatSign::Fine, Msg::RepeatFine),
                (RepeatSign::DcAlFine, Msg::RepeatDcAlFine),
                (RepeatSign::DcAlCoda, Msg::RepeatDcAlCoda),
                (RepeatSign::DsAlFine, Msg::RepeatDsAlFine),
                (RepeatSign::DsAlCoda, Msg::RepeatDsAlCoda),
            ];
            let [lyrics, chord_names] = [
                (TypeLine::Lyrics, Action::Lyrics, Msg::CtxLyrics),
                (TypeLine::ChordNames, Action::ChordNames, Msg::CtxChordNames),
            ]
            .map(|(line, action, text)| editor.type_start(line).map(|_| plain(action, text)));
            let words = [
                Some(plain(Action::Text, Msg::CtxText)),
                Some(plain(Action::Tempo, Msg::CtxTempo)),
                lyrics,
                chord_names,
                Some(Entry::Separator),
            ];
            let entries = words
                .into_iter()
                .flatten()
                .chain(styles.into_iter().map(|(style, text)| {
                    let ticked = there.rehearsal == Some(style);
                    choice(Action::Rehearsal(style), text, ticked)
                }))
                .chain([Entry::Separator])
                .chain(repeats.into_iter().map(|(sign, text)| {
                    choice(Action::Repeat(sign), text, there.repeats.contains(&sign))
                }))
                .collect();
            kinds.push(Entry::Submenu(Menu {
                kind: Kind::Plain(Msg::CtxTextSigns),
                entries,
            }));
        }
        if chords {
            let articulations = [
                (Articulation::Staccato, Msg::ArticulationStaccato),
                (Articulation::Staccatissimo, Msg::ArticulationStaccatissimo),
                (Articulation::Tenuto, Msg::ArticulationTenuto),
                (Articulation::Accent, Msg::ArticulationAccent),
                (Articulation::Marcato, Msg::ArticulationMarcato),
                (Articulation::UpBow, Msg::ArticulationUpBow),
                (Articulation::DownBow, Msg::ArticulationDownBow),
            ];
            let toggle = |action, text, checked| {
                Entry::Item(Item {
                    checked: Some(checked),
                    ..item(action, text)
                })
            };
            let chord_mark = |(mark, text)| {
                let ticked = marked.chord_marks.contains(&mark);
                toggle(Action::ChordMark(mark), text, ticked)
            };
            let caesura = (ChordMark::Caesura, Msg::ArticulationCaesura);
            kinds.push(Entry::Submenu(Menu {
                kind: Kind::Plain(Msg::CtxArticulation),
                entries: articulations
                    .into_iter()
                    .map(|(mark, text)| {
                        let ticked = marked.articulations.contains(&mark);
                        toggle(Action::Articulation(mark), text, ticked)
                    })
                    .chain([
                        Entry::Separator,
                        toggle(Action::Breath, Msg::CtxBreath, marked.breath),
                        chord_mark(caesura),
                    ])
                    .collect(),
            }));
            // The rest of the marks of Finale's library, grouped by who reads
            // them. Apart from Articulation, which everyone uses, so that it
            // stays short. A mark only a file or a script gives has no row.
            let more: [&[(Articulation, Msg)]; 5] = [
                &[
                    (Articulation::Harmonic, Msg::ArticulationHarmonic),
                    (Articulation::SnapPizzicato, Msg::ArticulationSnapPizzicato),
                    (Articulation::Fingernails, Msg::ArticulationFingernails),
                ],
                &[
                    (Articulation::Stopped, Msg::ArticulationStopped),
                    (Articulation::HalfStopped, Msg::ArticulationHalfStopped),
                    (Articulation::Open, Msg::ArticulationOpen),
                ],
                &[
                    (Articulation::DoubleTongue, Msg::ArticulationDoubleTongue),
                    (Articulation::TripleTongue, Msg::ArticulationTripleTongue),
                ],
                &[
                    (Articulation::Stress, Msg::ArticulationStress),
                    (Articulation::Unstress, Msg::ArticulationUnstress),
                ],
                // The curves beside the head, put on short. Finale's library
                // has no plop.
                &[
                    (Articulation::Scoop, Msg::ArticulationScoop),
                    (
                        Articulation::Doit(SlideLength::Short),
                        Msg::ArticulationDoit,
                    ),
                    (
                        Articulation::Falloff(SlideLength::Short),
                        Msg::ArticulationFalloff,
                    ),
                ],
            ];
            let mut entries = Vec::new();
            for group in more {
                if !entries.is_empty() {
                    entries.push(Entry::Separator);
                }
                entries.extend(group.iter().map(|&(mark, text)| {
                    // A curve is ticked in whatever length it is held.
                    let ticked =
                        marked.articulations.contains(&mark) || marked.curves.contains(&mark);
                    toggle(Action::Articulation(mark), text, ticked)
                }));
            }
            kinds.push(Entry::Submenu(Menu {
                kind: Kind::Plain(Msg::CtxMoreArticulations),
                entries,
            }));

            let ornaments = [
                (OrnamentKind::Trill, Msg::OrnamentTrill),
                (OrnamentKind::InvertedMordent, Msg::OrnamentShortTrill),
                (OrnamentKind::Mordent, Msg::OrnamentMordent),
                (OrnamentKind::Turn, Msg::OrnamentTurn),
                (OrnamentKind::InvertedTurn, Msg::OrnamentInvertedTurn),
                (OrnamentKind::DelayedTurn, Msg::OrnamentDelayedTurn),
            ]
            .map(|(kind, text)| (ChordMark::Ornament(kind), text));
            let rolled = |direction| Arpeggio::Rolled { direction };
            let arpeggios = [
                (rolled(None), Msg::ArpeggioPlain),
                (rolled(Some(RollDirection::Up)), Msg::ArpeggioUp),
                (rolled(Some(RollDirection::Down)), Msg::ArpeggioDown),
                (Arpeggio::Together, Msg::ArpeggioTogether),
            ]
            .map(|(arpeggio, text)| (ChordMark::Arpeggio(arpeggio), text));
            let tremolos = [(1, Msg::Tremolo1), (2, Msg::Tremolo2), (3, Msg::Tremolo3)]
                .map(|(strokes, text)| (ChordMark::Tremolo(strokes), text));

            let mut entries: Vec<Entry> = ornaments.into_iter().map(chord_mark).collect();
            if marked.arpeggio {
                entries.push(Entry::Separator);
                entries.extend(arpeggios.into_iter().map(chord_mark));
            }
            entries.push(Entry::Separator);
            entries.extend(tremolos.into_iter().map(chord_mark));
            if marked.tremolo_pair {
                entries.push(Entry::Separator);
                let pairs = [
                    (1, Msg::TremoloPair1),
                    (2, Msg::TremoloPair2),
                    (3, Msg::TremoloPair3),
                ];
                entries.extend(pairs.into_iter().map(|(strokes, text)| {
                    let ticked = marked.tremolo_pair_strokes == Some(strokes);
                    toggle(Action::TremoloPair(strokes), text, ticked)
                }));
            }
            if !bars {
                entries.push(Entry::Separator);
                entries.push(Entry::Item(Item {
                    checked: Some(false),
                    ..item(Action::Grace, Msg::CtxGrace)
                }));
            }
            kinds.push(Entry::Submenu(Menu {
                kind: Kind::Plain(Msg::CtxOrnaments),
                entries,
            }));
        }
        // A rest can be a cue too, and hold a fermata.
        if chords || rests {
            kinds.push(Entry::Item(Item {
                checked: Some(marked.fermata),
                ..item(Action::Fermata, Msg::CtxFermata)
            }));
            kinds.push(Entry::Item(Item {
                checked: Some(marked.cue),
                ..item(Action::Cue, Msg::CtxCue)
            }));
            kinds.push(Entry::Item(Item {
                checked: Some(marked.hidden),
                ..item(Action::Hide, Msg::CtxHide)
            }));
            if editor.doc().session().rest_auto(&editor.ids()).is_some() {
                kinds.push(plain(Action::RestAuto, Msg::CtxRestAuto));
            }
        }
        // A fingering belongs to a chord, not to a grace.
        if notes && chords {
            let fingers = [
                (None, Msg::FingeringNone),
                (Some(1), Msg::Fingering1),
                (Some(2), Msg::Fingering2),
                (Some(3), Msg::Fingering3),
                (Some(4), Msg::Fingering4),
                (Some(5), Msg::Fingering5),
            ];
            kinds.push(Entry::Submenu(Menu {
                kind: Kind::Plain(Msg::CtxFingering),
                entries: fingers
                    .into_iter()
                    .map(|(finger, text)| {
                        Entry::Item(Item {
                            // "12" ticks nothing: it matches no choice.
                            checked: Some(
                                marked.fingering.as_deref()
                                    == finger.map(|n| n.to_string()).as_deref(),
                            ),
                            ..item(Action::Fingering(finger), text)
                        })
                    })
                    .collect(),
            }));
        }
    }

    // A line held alone has no note to stand among.
    kinds.extend(lines);

    if editor
        .picks()
        .iter()
        .any(|pick| pick.role == MarkRole::PartName)
    {
        kinds.push(plain(Action::Instruments, Msg::MenuInstruments));
    }

    if let Some((_, there)) = editor.clef_here() {
        kinds.push(clefs(Some(there), Action::ClefHere));
    }

    // Beside the signs, as in the web: it too edits what the click found.
    if editor.can_edit_text() {
        kinds.push(plain(Action::EditText, Msg::CtxEditText));
    }

    let mut entries = Vec::new();
    let info = vec![plain(Action::FileInfo, Msg::MenuFileInfo)];
    for group in [clipboard, measures, signs, top, kinds, info] {
        if group.is_empty() {
            continue;
        }
        if !entries.is_empty() {
            entries.push(Entry::Separator);
        }
        entries.extend(group);
    }
    entries
}
