//! What a key press, a menu item or a button asks the editor to do.
//!
//! The keys come from `web/shortcuts.json`, the table the web editor reads
//! too, and are matched on the physical key so that they work with a Japanese
//! input method switched on.

use std::{collections::BTreeMap, sync::LazyLock};

use eframe::egui;
use otofu_model::{Accidental, Articulation, Clef, NoteValue, NoteheadShape};
use otofu_session::{BarChange, ChordMark, LineKind, RehearsalStyle, RepeatSign, View};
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
    /// Raises the held notes by a step, or moves the selected bars to the
    /// system before.
    Up,
    /// The same downwards, the bars going to the system after.
    Down,
    /// Raises the held notes by a step, those of selected bars too.
    PitchUp,
    PitchDown,
    OctaveUp,
    OctaveDown,
    Next,
    Previous,
    NextMeasure,
    PreviousMeasure,
    /// Walks up the chord and to the staff above.
    NavUp,
    NavDown,
    Sharp,
    Flat,
    Natural,
    /// Alters the held notes by this many quarter tones, under the sign the
    /// score has for the amount.
    Quarter(i8),
    /// Ties the held notes, or takes their ties off.
    Tie,
    /// Slurs the held notes, or takes the slur off.
    Slur,
    /// Turns the held notes into grace notes of the note after them, or grace
    /// notes back into notes.
    Grace,
    /// Draws a crescendo over what is held, or takes it off.
    Crescendo,
    /// The same for a diminuendo.
    Diminuendo,
    Deselect,
    Delete,
    /// Adds as many empty bars after the selected ones as are selected.
    InsertBarsAfter,
    /// Takes the selected bars out of the score, which Delete does not.
    RemoveBars,
    /// Copies the selected bars to the clipboard and empties them.
    Cut,
    /// Copies the selected bars to the clipboard.
    Copy,
    /// Replaces bars from the first selected one with the copy on the clipboard.
    Paste,
    /// Selects every bar on every staff.
    SelectAll,
    Rest,
    /// Hides the held notes and rests from print, or shows them again.
    Hide,
    /// Puts the held rests back where the engraver has them.
    RestAuto,
    Head,
    Stem,
    StemAuto,
    /// Draws the held notes on the staff above or below.
    StaffUp,
    StaffDown,
    /// Breaks the beam before the held notes, or joins them under one.
    Beam,
    BeamAuto,
    /// Breaks the secondary beams before the held notes, or joins them again.
    SecondaryBeam,
    /// Makes the beams of the held notes level, or gives them their slopes
    /// again.
    FlatBeam,
    Dot,
    /// Enters a rest at the caret; only while entering.
    EnterRest,
    /// Makes a triplet of what is selected, or takes its tuplet off.
    Tuplet,
    /// Asks for the ratio of a new tuplet, or of the one selected: the page
    /// menu's Tuplet….
    TupletOther,
    Select,
    Enter,
    /// The mode that gives notes their lengths one after another.
    Lengths,
    /// Switches between inserting and overwriting while entering.
    EntryMode,
    Value(NoteValue),
    /// Plays from where playback last stopped, or stops what plays.
    Play,
    /// Plays from the beginning.
    PlayFromStart,
    New,
    Open,
    SaveAs,
    Print,
    Preferences,
    Quit,
    /// A choice from the page menu for the selected bars' barlines, repeats,
    /// endings and layout. The table's keys reach the system and page breaks.
    Bars(BarChange),

    // Only menus and buttons reach these.
    /// Insert Measures Before, which has no key.
    InsertBarsBefore,
    /// The page menu's Time Signature…, which asks for the metre of the
    /// selected bars.
    TimeSignature,
    /// Asks for the numbers of the ending over the bars held: the page menu's
    /// Ending Numbers….
    EndingNumbers,
    /// The Key submenu's Custom….
    CustomKey,
    /// The page menu's Change Instrument…, which asks what is to play the
    /// selected bars.
    ChangeInstrument,
    /// A choice from the page menu's Clef submenu for one note or rest.
    ClefHere(Clef),
    ImportMusicXml,
    ImportMidi,
    ExportPdf,
    ExportMusicXml,
    Quantisation,
    Paper(Paper),
    /// A choice from the page menu's Quarter Tones submenu, which names the
    /// sign where a key names the amount.
    QuarterSign(Accidental),
    /// A choice from the page menu's Notehead submenu, where the key only cycles.
    Notehead(NoteheadShape),
    /// The page menu's Edit Text, which acts on the point the menu was opened at.
    EditText,
    /// The page menu's Breath Mark, a toggle.
    Breath,
    /// The page menu's Cue Note, a toggle.
    Cue,
    /// The page menu's Double Dot, a toggle.
    DoubleDot,
    /// A choice from the page menu's Fingering submenu: a finger, or `None` for none.
    Fingering(Option<u8>),
    /// A choice from the page menu's Dynamic submenu, or `None` for none.
    Dynamic(Option<&'static str>),
    /// The Dynamic submenu's Other…, which asks for one typed out.
    DynamicOther,
    /// A choice from the page menu's Articulation or More Articulations
    /// submenu, a toggle.
    Articulation(Articulation),
    /// A caesura, ornament, arpeggio or tremolo from the page menu, a toggle.
    ChordMark(ChordMark),
    /// A two-note tremolo of so many strokes from the page menu, a toggle.
    TremoloPair(u8),
    /// An octave line, trill line or pedal from the page menu, a toggle.
    Line(LineKind),
    /// The page menu's Fermata, a toggle.
    Fermata,
    /// The page menu's Slash, the stroke through the stem of a grace note.
    GraceSlash,
    /// Asks for words on a staff: the page menu's Text….
    Text,
    /// Asks for tempo words and a metronome mark: the page menu's Tempo Mark….
    Tempo,
    /// The page menu's Lyrics, which opens the field that goes along the notes.
    Lyrics,
    /// The page menu's Chord Names, which opens that field over the staff.
    ChordNames,
    /// A rehearsal mark from the page menu's Text and Signs submenu, a toggle.
    Rehearsal(RehearsalStyle),
    /// A repeat sign from the same submenu, a toggle.
    Repeat(RepeatSign),
    /// A choice from the bar's view menu: the full score or one part.
    ShowView(View),
    /// A choice from the bar's speed menu: a percentage of the written tempo.
    Speed(u32),
    /// File › Page Layout…, which acts on the view shown.
    Layout,
    /// Opens or closes the panel of instruments.
    Instruments,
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
            "pitchUp" => Action::PitchUp,
            "pitchDown" => Action::PitchDown,
            "octaveUp" => Action::OctaveUp,
            "octaveDown" => Action::OctaveDown,
            "next" => Action::Next,
            "previous" => Action::Previous,
            "nextMeasure" => Action::NextMeasure,
            "previousMeasure" => Action::PreviousMeasure,
            "navUp" => Action::NavUp,
            "navDown" => Action::NavDown,
            "systemBreak" => Action::Bars(BarChange::SystemBreak),
            "pageBreak" => Action::Bars(BarChange::PageBreak),
            "sharp" => Action::Sharp,
            "flat" => Action::Flat,
            "natural" => Action::Natural,
            "quarterSharp" => Action::Quarter(1),
            "quarterFlat" => Action::Quarter(-1),
            "threeQuarterSharp" => Action::Quarter(3),
            "threeQuarterFlat" => Action::Quarter(-3),
            "tie" => Action::Tie,
            "slur" => Action::Slur,
            "grace" => Action::Grace,
            "crescendo" => Action::Crescendo,
            "diminuendo" => Action::Diminuendo,
            "text" => Action::Text,
            "tempo" => Action::Tempo,
            "lyrics" => Action::Lyrics,
            "chordNames" => Action::ChordNames,
            "deselect" => Action::Deselect,
            "delete" => Action::Delete,
            "insertBars" => Action::InsertBarsAfter,
            "removeBars" => Action::RemoveBars,
            "cut" => Action::Cut,
            "copy" => Action::Copy,
            "paste" => Action::Paste,
            "selectAll" => Action::SelectAll,
            "rest" => Action::Rest,
            "hide" => Action::Hide,
            "restAuto" => Action::RestAuto,
            "head" => Action::Head,
            "stem" => Action::Stem,
            "stemAuto" => Action::StemAuto,
            "staffUp" => Action::StaffUp,
            "staffDown" => Action::StaffDown,
            "beam" => Action::Beam,
            "beamAuto" => Action::BeamAuto,
            "flatBeam" => Action::FlatBeam,
            "dot" => Action::Dot,
            "enterRest" => Action::EnterRest,
            "tuplet" => Action::Tuplet,
            "tupletOther" => Action::TupletOther,
            "select" => Action::Select,
            "enter" => Action::Enter,
            "lengths" => Action::Lengths,
            "entryMode" => Action::EntryMode,
            "play" => Action::Play,
            "playFromStart" => Action::PlayFromStart,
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
                | Action::SelectAll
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

    /// The binding that menus and hints show for the action: its first one.
    /// Up and Down move selected bars, so the two moves show theirs.
    pub fn binding(self) -> Option<&'static Binding> {
        let keyed = match self {
            Action::Bars(BarChange::Previous) => Action::Up,
            Action::Bars(BarChange::Next) => Action::Down,
            action => action,
        };
        table()
            .find(|(action, _)| *action == keyed)
            .and_then(|(_, bindings)| bindings.first())
    }

    /// The keycap labels of the action's binding, empty for an action without
    /// a key.
    pub fn keys(self, mac: bool) -> Vec<String> {
        self.binding()
            .map_or_else(Vec::new, |binding| binding.keys(mac))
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
    /// Option on a Mac, Alt elsewhere.
    pub alt: bool,
    /// The egui key for `code`. `None` for a numpad key: egui-winit reports
    /// numpad digits and Enter as the main keys, so a numpad binding cannot be
    /// told from the main key's own and is dropped. `None` too for `IntlRo` and
    /// `IntlYen`, which egui has no key for: such a press arrives, if at all,
    /// as the character it types.
    key: Option<egui::Key>,
}

impl Binding {
    /// The keycap labels, one per key, as `shortcuts.ts` draws them.
    pub fn keys(&self, mac: bool) -> Vec<String> {
        let mut keys = Vec::new();
        if self.primary {
            keys.push(if mac { "⌘" } else { "Ctrl" }.to_owned());
        }
        if self.shift {
            keys.push("Shift".to_owned());
        }
        if self.alt {
            keys.push(if mac { "⌥" } else { "Alt" }.to_owned());
        }
        keys.push(label(&self.code));
        keys
    }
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
    #[serde(default)]
    alt: bool,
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
                    alt: raw.alt,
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

/// The actions that the key presses among `events` ask for, and Cut and Copy
/// from egui's own events for them.
///
/// Holding Space sends repeats, which would toggle playback every few
/// milliseconds, so a repeated key gives neither play action. Nor does it give:
/// a value, which would run down the melody in the lengths mode; a rest, which a
/// key held a moment too long would enter several of; a dot, a tie, a beam, a
/// tuplet or a grace note, which it would make and take off in turn, as it would
/// hide and show; the default rest position, which it would ask for again to no
/// end; a system or page
/// break, for the same reason and because the Enter that answered a dialog is
/// still down once the dialog has gone; the lengths mode; the
/// Tuplet, Text or Tempo Mark dialog, which would open again once dismissed; or
/// the field for lyrics or chord names, which would start over before it has the
/// focus.
///
/// egui-winit turns primary+X, C and V into `Event::Cut`, `Event::Copy` and
/// `Event::Paste` and sends no key, so the events are what arrives. A key for
/// one of the three is left out when its event is in the same frame, so that
/// the two together do not run it twice. Paste carries the text it puts in
/// and is read by the caller.
///
/// `mac` makes Command the primary modifier, otherwise Ctrl is. With
/// `native_menu`, the keys the menu bar takes as accelerators are left out, so
/// that a press does not act twice, or, for a disabled item, not at all.
pub fn pressed(events: &[egui::Event], mac: bool, native_menu: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    let has = |wanted: Action| {
        events.iter().any(|event| match event {
            egui::Event::Cut => wanted == Action::Cut,
            egui::Event::Copy => wanted == Action::Copy,
            egui::Event::Paste(_) => wanted == Action::Paste,
            _ => false,
        })
    };
    for event in events {
        match event {
            egui::Event::Cut => actions.push(Action::Cut),
            egui::Event::Copy => actions.push(Action::Copy),
            _ => {}
        }
        let egui::Event::Key {
            key,
            physical_key,
            pressed: true,
            repeat,
            modifiers,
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
                    && binding.alt == modifiers.alt
            })?;
            Some((*action, at))
        });
        if let Some((action, at)) = found
            && !(matches!(action, Action::Cut | Action::Copy | Action::Paste) && has(action))
            && !(native_menu && at == 0 && action.in_menu())
            && !(*repeat
                && matches!(
                    action,
                    Action::Play
                        | Action::PlayFromStart
                        | Action::Value(_)
                        | Action::Dot
                        | Action::Tie
                        | Action::Beam
                        | Action::FlatBeam
                        | Action::Lengths
                        | Action::EnterRest
                        | Action::Tuplet
                        | Action::Grace
                        | Action::Hide
                        | Action::RestAuto
                        | Action::TupletOther
                        | Action::Text
                        | Action::Tempo
                        | Action::Lyrics
                        | Action::ChordNames
                        | Action::Bars(_)
                ))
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
        "Comma" => ",".to_owned(),
        "Period" => ".".to_owned(),
        "Slash" => "/".to_owned(),
        "Backslash" => "\\".to_owned(),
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

    #[test]
    fn copy_and_cut_events_are_actions() {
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
        assert_eq!(
            pressed(&[egui::Event::Copy, egui::Event::Cut], false, false),
            [Action::Copy, Action::Cut]
        );
        // A menu bar item never takes these.
        assert_eq!(pressed(&[egui::Event::Copy], true, true), [Action::Copy]);
        // egui sends no key for them; one that came besides the event must not
        // run the action a second time.
        let text = || egui::Event::Paste("text".to_owned());
        for (mac, primary) in [(false, ctrl), (true, cmd)] {
            // Paste's event gives no action here: the caller reads its text.
            for (key, event, action, together) in [
                (
                    egui::Key::C,
                    egui::Event::Copy,
                    Action::Copy,
                    vec![Action::Copy],
                ),
                (
                    egui::Key::X,
                    egui::Event::Cut,
                    Action::Cut,
                    vec![Action::Cut],
                ),
                (egui::Key::V, text(), Action::Paste, vec![]),
            ] {
                let key = press(key, primary);
                assert_eq!(
                    pressed(std::slice::from_ref(&key), mac, false),
                    [action],
                    "{action:?}"
                );
                assert_eq!(pressed(&[key, event], mac, false), together, "{action:?}");
            }
        }
        // The text of a paste is for the caller to read.
        assert!(pressed(&[egui::Event::Paste("text".to_owned())], false, false).is_empty());
        // The table still gives the menu its labels.
        assert_eq!(Action::Cut.keys(false), ["Ctrl", "X"]);
        assert_eq!(Action::Copy.keys(true), ["⌘", "C"]);
        assert_eq!(Action::Paste.keys(false), ["Ctrl", "V"]);
    }
}
