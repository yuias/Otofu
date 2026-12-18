//! What a key press, a menu item or a button asks the editor to do.
//!
//! The keys come from `web/shortcuts.json`, the table the web editor reads
//! too, and are matched on the physical key so that they work with a Japanese
//! input method switched on.

use std::{collections::BTreeMap, sync::LazyLock};

use eframe::egui;
use otofu_model::{NoteValue, NoteheadShape};
use otofu_session::View;
use serde::Deserialize;

use crate::{editor::Fit, prefs::Paper};

/// One thing the editor can be asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    // The keys of the shared table.
    Undo,
    Redo,
    Save,
    FileInfo,
    Up,
    Down,
    OctaveUp,
    OctaveDown,
    Next,
    Previous,
    NextMeasure,
    PreviousMeasure,
    NavUp,
    NavDown,
    Sharp,
    Flat,
    Natural,
    Deselect,
    Delete,
    /// Adds as many empty bars after the selected ones as are selected.
    InsertBarsAfter,
    /// Takes the selected bars out of the score, which Delete does not.
    RemoveBars,
    Rest,
    Head,
    Stem,
    StemAuto,
    Dot,
    Select,
    Enter,
    /// Switches between inserting and overwriting while entering.
    EntryMode,
    Value(NoteValue),
    New,
    Open,
    SaveAs,
    Print,
    Preferences,
    Quit,

    // Only menus and buttons reach these.
    /// Insert Measures Before, which has no key.
    InsertBarsBefore,
    ImportMusicXml,
    ImportMidi,
    ExportPdf,
    ExportMusicXml,
    Quantisation,
    Paper(Paper),
    /// A choice from the page menu's Notehead submenu, where the key only cycles.
    Notehead(NoteheadShape),
    /// The page menu's Edit Text, which acts on the point the menu was opened at.
    EditText,
    /// The page menu's Breath Mark, a toggle.
    Breath,
    /// The page menu's Cue Note, a toggle.
    Cue,
    /// A choice from the page menu's Fingering submenu: a finger, or `None` for none.
    Fingering(Option<u8>),
    /// A choice from the bar's view menu: the full score or one part.
    ShowView(View),
    /// File › Page Layout…, which acts on the view shown.
    Layout,
    ZoomIn,
    ZoomOut,
    ZoomTo(u32),
    FitTo(Fit),
    PreviousPage,
    NextPage,
    About,
}

impl Action {
    /// The action a key of the shared table names: its camel-case name, or
    /// `value:` and a note value.
    pub fn from_name(name: &str) -> Option<Action> {
        Some(match name {
            "undo" => Action::Undo,
            "redo" => Action::Redo,
            "save" => Action::Save,
            "fileInfo" => Action::FileInfo,
            "up" => Action::Up,
            "down" => Action::Down,
            "octaveUp" => Action::OctaveUp,
            "octaveDown" => Action::OctaveDown,
            "next" => Action::Next,
            "previous" => Action::Previous,
            "nextMeasure" => Action::NextMeasure,
            "previousMeasure" => Action::PreviousMeasure,
            "navUp" => Action::NavUp,
            "navDown" => Action::NavDown,
            "sharp" => Action::Sharp,
            "flat" => Action::Flat,
            "natural" => Action::Natural,
            "deselect" => Action::Deselect,
            "delete" => Action::Delete,
            "insertBars" => Action::InsertBarsAfter,
            "removeBars" => Action::RemoveBars,
            "rest" => Action::Rest,
            "head" => Action::Head,
            "stem" => Action::Stem,
            "stemAuto" => Action::StemAuto,
            "dot" => Action::Dot,
            "select" => Action::Select,
            "enter" => Action::Enter,
            "entryMode" => Action::EntryMode,
            "new" => Action::New,
            "open" => Action::Open,
            "saveAs" => Action::SaveAs,
            "print" => Action::Print,
            "preferences" => Action::Preferences,
            "quit" => Action::Quit,
            _ => Action::Value(match name.strip_prefix("value:")? {
                "Whole" => NoteValue::Whole,
                "Half" => NoteValue::Half,
                "Quarter" => NoteValue::Quarter,
                "Eighth" => NoteValue::Eighth,
                "Sixteenth" => NoteValue::Sixteenth,
                "ThirtySecond" => NoteValue::ThirtySecond,
                _ => return None,
            }),
        })
    }

    /// Whether the native menu bar carries the action, with the first binding
    /// of the table as its accelerator. The platform takes that key before
    /// egui sees it, so the dispatch must leave it alone there.
    fn in_menu(self) -> bool {
        matches!(
            self,
            Action::Undo
                | Action::Redo
                | Action::Save
                | Action::FileInfo
                | Action::New
                | Action::Open
                | Action::SaveAs
                | Action::Print
                | Action::Preferences
                | Action::Quit
        )
    }

    /// The keycap labels of the action's first binding, one per key, as
    /// `shortcuts.ts` draws them. Empty for an action without a key.
    pub fn keys(self, mac: bool) -> Vec<String> {
        let Some(binding) = TABLE
            .iter()
            .find(|(action, _)| *action == self)
            .and_then(|(_, bindings)| bindings.first())
        else {
            return Vec::new();
        };
        let mut keys = Vec::new();
        if binding.primary {
            keys.push(if mac { "⌘" } else { "Ctrl" }.to_owned());
        }
        if binding.shift {
            keys.push("Shift".to_owned());
        }
        keys.push(label(&binding.code));
        keys
    }
}

/// One way of pressing an action.
#[derive(Debug)]
pub struct Binding {
    /// The DOM `KeyboardEvent.code`, the physical key.
    pub code: String,
    /// Command on a Mac, Ctrl elsewhere.
    pub primary: bool,
    pub shift: bool,
    /// The egui key for `code`. `None` for a numpad key: egui-winit reports
    /// numpad digits as the main-row digits, so a numpad binding cannot be told
    /// from the digit's own and is dropped.
    key: Option<egui::Key>,
}

#[derive(Deserialize)]
struct Entry {
    bindings: Vec<RawBinding>,
}

#[derive(Deserialize)]
struct RawBinding {
    code: String,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    shift: bool,
}

/// The shared table, in the order of its actions' names.
static TABLE: LazyLock<Vec<(Action, Vec<Binding>)>> = LazyLock::new(|| {
    let table: BTreeMap<String, Entry> =
        serde_json::from_str(include_str!("../../../web/shortcuts.json"))
            .expect("web/shortcuts.json is a key-binding table");
    table
        .into_iter()
        .map(|(name, entry)| {
            let action = Action::from_name(&name)
                .unwrap_or_else(|| panic!("web/shortcuts.json names no action {name:?}"));
            let bindings = entry
                .bindings
                .into_iter()
                .map(|raw| Binding {
                    key: match raw.code.starts_with("Numpad") {
                        true => None,
                        false => egui::Key::from_name(&raw.code),
                    },
                    code: raw.code,
                    primary: raw.primary,
                    shift: raw.shift,
                })
                .collect();
            (action, bindings)
        })
        .collect()
});

/// Every binding of the shared table, by action.
pub fn table() -> impl Iterator<Item = (Action, &'static [Binding])> {
    TABLE
        .iter()
        .map(|(action, bindings)| (*action, bindings.as_slice()))
}

/// The actions that the key presses among `events` ask for.
///
/// `mac` makes Command the primary modifier, otherwise Ctrl is. With
/// `native_menu`, the keys the menu bar takes as accelerators are left out, so
/// that a press does not act twice, or, for a disabled item, not at all.
pub fn pressed(events: &[egui::Event], mac: bool, native_menu: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    for event in events {
        let egui::Event::Key {
            key,
            physical_key,
            pressed: true,
            modifiers,
            ..
        } = event
        else {
            continue;
        };
        // With an input method on, the logical key can be anything.
        let key = physical_key.unwrap_or(*key);
        let primary = if mac {
            modifiers.mac_cmd
        } else {
            modifiers.ctrl
        };
        let found = TABLE.iter().find_map(|(action, bindings)| {
            let at = bindings.iter().position(|binding| {
                binding.key == Some(key)
                    && binding.primary == primary
                    && binding.shift == modifiers.shift
                    && !modifiers.alt
            })?;
            Some((*action, at))
        });
        if let Some((action, at)) = found
            && !(native_menu && at == 0 && action.in_menu())
        {
            actions.push(action);
        }
    }
    actions
}

fn label(code: &str) -> String {
    match code {
        "ArrowUp" => "↑".to_owned(),
        "ArrowDown" => "↓".to_owned(),
        "ArrowRight" => "→".to_owned(),
        "ArrowLeft" => "←".to_owned(),
        "Period" => ".".to_owned(),
        "Backspace" => "⌫".to_owned(),
        "Delete" => "⌦".to_owned(),
        "Escape" => "Esc".to_owned(),
        "Equal" => "=".to_owned(),
        "Minus" => "-".to_owned(),
        _ => {
            let letter = code
                .strip_prefix("Key")
                .or_else(|| code.strip_prefix("Digit"));
            match letter {
                Some(letter) if letter.chars().count() == 1 => letter.to_owned(),
                _ => code.to_owned(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn bar_commands_have_keys() {
        let ctrl = egui::Modifiers {
            ctrl: true,
            command: true,
            ..egui::Modifiers::NONE
        };
        let cmd = egui::Modifiers {
            mac_cmd: true,
            command: true,
            ..egui::Modifiers::NONE
        };
        let none = egui::Modifiers::NONE;
        for (mac, primary) in [(false, ctrl), (true, cmd)] {
            let keyed = |key, modifiers| pressed(&[press(key, modifiers)], mac, false);
            assert_eq!(
                keyed(egui::Key::B, primary),
                [Action::InsertBarsAfter],
                "primary+B"
            );
            assert_eq!(
                keyed(egui::Key::Delete, primary),
                [Action::RemoveBars],
                "primary+Delete"
            );
            assert_eq!(
                keyed(egui::Key::Backspace, primary),
                [Action::RemoveBars],
                "primary+Backspace"
            );
        }
        // Without the primary key Delete still only empties the bars.
        assert_eq!(
            pressed(&[press(egui::Key::Delete, none)], false, false),
            [Action::Delete]
        );
        assert!(pressed(&[press(egui::Key::B, none)], false, false).is_empty());
        assert_eq!(Action::InsertBarsAfter.keys(false), ["Ctrl", "B"]);
        assert_eq!(Action::RemoveBars.keys(true), ["⌘", "⌦"]);
        assert!(Action::InsertBarsBefore.keys(true).is_empty());
        assert_eq!(
            Action::from_name("insertBars"),
            Some(Action::InsertBarsAfter)
        );
        assert_eq!(Action::from_name("removeBars"), Some(Action::RemoveBars));
    }
}
