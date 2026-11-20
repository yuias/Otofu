//! The menu bar as data.
//!
//! One model feeds the platform's menu bar, so what the menus offer, which
//! items are off and which are ticked is decided here and tested without a
//! window. The structure depends only on the platform and the formats in the
//! build; editor state changes an item's `enabled` and `checked` alone, which
//! is what lets the native side update items in place.

use otofu_formats::Format;

use crate::{
    actions::{self, Action, Binding},
    editor::Editor,
    i18n::Msg,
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
    /// The first binding of the action in the shared key table.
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
        accelerator: actions::table()
            .find(|(candidate, _)| *candidate == action)
            .and_then(|(_, bindings)| bindings.first()),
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

        let mut file = vec![Entry::Item(item(Action::Open, Msg::MenuOpen))];
        if has("musicxml") {
            file.push(Entry::Submenu(Menu {
                kind: Kind::Plain(Msg::MenuImport),
                entries: vec![Entry::Item(item(
                    Action::ImportMusicXml,
                    Msg::MenuImportMusicxml,
                ))],
            }));
        }
        file.push(Entry::Separator);
        file.push(Entry::Item(item(Action::Save, Msg::AppMenuSave)));
        file.push(Entry::Item(item(Action::SaveAs, Msg::AppMenuSaveAs)));
        if !mac {
            file.push(Entry::Separator);
            file.push(Entry::Item(item(Action::Quit, Msg::AppMenuExit)));
        }
        menus.push(Menu {
            kind: Kind::Plain(Msg::MenuFile),
            entries: file,
        });

        menus.push(Menu {
            kind: Kind::Plain(Msg::MenuEdit),
            entries: vec![
                Entry::Item(Item {
                    enabled: session.can_undo(),
                    ..item(Action::Undo, Msg::MenuUndo)
                }),
                Entry::Item(Item {
                    enabled: session.can_redo(),
                    ..item(Action::Redo, Msg::MenuRedo)
                }),
            ],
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
