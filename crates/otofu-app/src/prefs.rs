//! What the user chose and the app remembers between runs.

use eframe::{Storage, egui};
use otofu_model::{NameLanguage, QuarterForm};
use serde::{Deserialize, Serialize};

use crate::{
    dialogs::new_score::interface_names,
    i18n::{Locale, Msg, tr},
    style,
    ui_font::UiFont,
};

const KEY: &str = "otofu.prefs";

/// The colour the page is shown on. Only the screen changes: a PDF is written
/// on white paper whatever is chosen here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Paper {
    #[default]
    Neutral,
    Warm,
    White,
}

/// Which theme the window is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Theme {
    /// Whatever the operating system is set to, followed as it changes.
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub fn apply(self, ctx: &egui::Context) {
        ctx.set_theme(match self {
            Theme::System => egui::ThemePreference::System,
            Theme::Light => egui::ThemePreference::Light,
            Theme::Dark => egui::ThemePreference::Dark,
        });
        ctx.request_repaint();
    }
}

/// The language of the window's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    /// The operating system's language, English where the app has not got it.
    #[default]
    System,
    English,
    Japanese,
}

impl Language {
    /// The language chosen, or `None` to leave it to the system.
    pub fn stored(self) -> Option<Locale> {
        match self {
            Language::System => None,
            Language::English => Some(Locale::En),
            Language::Japanese => Some(Locale::Ja),
        }
    }

    /// Makes this the language of the process. The window shows the words of
    /// the frame after, so a frame is asked for here.
    pub fn apply(self, ctx: &egui::Context) {
        Locale::initial(self.stored()).set();
        ctx.request_repaint();
    }
}

/// The language the names of instruments are put into a score in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum InstrumentNames {
    /// That of the window's words, followed as it changes.
    #[default]
    Interface,
    English,
    Japanese,
    Italian,
}

impl InstrumentNames {
    pub const ALL: [Self; 4] = [
        Self::Interface,
        Self::English,
        Self::Japanese,
        Self::Italian,
    ];

    pub fn language(self) -> NameLanguage {
        match self {
            Self::Interface => interface_names(),
            Self::English => NameLanguage::English,
            Self::Japanese => NameLanguage::Japanese,
            Self::Italian => NameLanguage::Italian,
        }
    }

    /// What the choice is called: a language by its own name, as in the
    /// choice of the window's.
    pub fn label(self) -> &'static str {
        match self {
            Self::Interface => tr(Msg::NamesInterface),
            Self::English => "English",
            Self::Japanese => "日本語",
            Self::Italian => "Italiano",
        }
    }
}

/// The signs quarter tones are given in a score that prints neither form, or
/// both. A mirror of `otofu_model::QuarterForm`, which has no serde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum QuarterSigns {
    #[default]
    SteinZimmermann,
    Arrows,
}

impl QuarterSigns {
    pub fn form(self) -> QuarterForm {
        match self {
            Self::SteinZimmermann => QuarterForm::Stein,
            Self::Arrows => QuarterForm::Arrows,
        }
    }
}

/// The font the window's text is set in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FontChoice {
    /// The operating system's UI font.
    #[default]
    System,
    /// An installed family, by name. The system's font stands in where it is
    /// no longer installed.
    Family(String),
}

impl FontChoice {
    pub fn family(&self) -> Option<&str> {
        match self {
            FontChoice::System => None,
            FontChoice::Family(name) => Some(name),
        }
    }

    /// Sets the window's text in this font from the next frame.
    pub fn apply(&self, ctx: &egui::Context) {
        style::set_ui_font(ctx, &UiFont::resolve(self.family()));
        ctx.request_repaint();
    }
}

/// The side of the workspace the tool palette is held against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dock {
    Left,
    Right,
}

/// Where the tool palette stands and whether it is folded. `x` and `y` are in
/// logical points from the workspace's top left; `dock` holds the palette
/// against a side as the window is resized, and `x` means nothing while it is
/// set.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub collapsed: bool,
    pub dock: Option<Dock>,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            x: 14.0,
            y: 14.0,
            collapsed: false,
            dock: None,
        }
    }
}

/// How the tracks or channels of a MIDI file become staves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Layout {
    #[default]
    Tracks,
    Channels,
    /// One part per row of the Track/Channel Mapping dialog.
    List,
}

/// Where an imported MIDI file's key signature comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum KeyFrom {
    #[default]
    File,
    Infer,
    Set,
}

/// Where an imported MIDI file's time signature comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TimeFrom {
    #[default]
    File,
    Set,
}

/// What the Import MIDI File Options dialog was last answered with. The key
/// and time stay while their radio is off, so that switching back to the
/// file's own and then to "set" again keeps what was typed. The mapping rows
/// depend on the file and are not stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MidiImport {
    pub layout: Layout,
    pub key: KeyFrom,
    /// Sharps, flats counting negative.
    pub fifths: i8,
    pub time: TimeFrom,
    pub beats: u8,
    pub unit: u8,
    /// Create Percussion Staves.
    pub percussion: bool,
    /// 1-based and comma-separated as typed, which `midi::to_options` parses.
    pub percussion_channels: String,
    /// Don't show the dialog during File Open. The MIDI menu asks regardless,
    /// so that the dialog can be turned back on.
    pub skip_dialog: bool,
}

impl Default for MidiImport {
    fn default() -> Self {
        Self {
            layout: Layout::default(),
            key: KeyFrom::default(),
            fifths: 0,
            time: TimeFrom::default(),
            beats: 4,
            unit: 4,
            percussion: false,
            percussion_channels: "10".to_owned(),
            skip_dialog: false,
        }
    }
}

/// What the PDF export dialog was last answered with. A mirror of
/// `otofu_render_pdf::PdfOptions`, which has no serde of its own.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PdfExport {
    pub for_screen: bool,
    pub bleed_mm: f32,
    pub crop_marks: bool,
}

impl PdfExport {
    pub fn options(self) -> otofu_render_pdf::PdfOptions {
        otofu_render_pdf::PdfOptions {
            colours: if self.for_screen {
                otofu_render_pdf::Colours::ForScreen
            } else {
                otofu_render_pdf::Colours::ForPrint
            },
            bleed_mm: self.bleed_mm,
            crop_marks: self.crop_marks,
        }
    }
}

/// A field missing from what was stored takes its default, so that a field
/// added in a later version does not discard the choices already made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub theme: Theme,
    pub language: Language,
    pub names: InstrumentNames,
    pub quarter_signs: QuarterSigns,
    pub font: FontChoice,
    pub paper: Paper,
    pub palette: Placement,
    pub midi_import: MidiImport,
    pub pdf: PdfExport,
    /// The Quantization Settings last kept; none until then, so that the
    /// engine's own defaults apply.
    pub quantisation: Option<otofu_quantise::Settings>,
    /// Whether a note sounds when it is entered, clicked or moved.
    pub sound_notes: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            language: Language::default(),
            names: InstrumentNames::default(),
            quarter_signs: QuarterSigns::default(),
            font: FontChoice::default(),
            paper: Paper::default(),
            palette: Placement::default(),
            midi_import: MidiImport::default(),
            pdf: PdfExport::default(),
            quantisation: None,
            sound_notes: true,
        }
    }
}

impl Prefs {
    /// The stored choices, or the defaults where there are none or they cannot
    /// be read.
    pub fn load(storage: Option<&dyn Storage>) -> Self {
        storage
            .and_then(|storage| eframe::get_value(storage, KEY))
            .unwrap_or_default()
    }

    pub fn save(&self, storage: &mut dyn Storage) {
        eframe::set_value(storage, KEY, self);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[derive(Default)]
    struct Memory(HashMap<String, String>);

    impl Storage for Memory {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }

        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.to_owned(), value);
        }

        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }

        fn flush(&mut self) {}
    }

    #[test]
    fn prefs_round_trip() {
        let mut storage = Memory::default();
        assert_eq!(Prefs::load(Some(&storage)), Prefs::default());

        let chosen = Prefs {
            theme: Theme::Dark,
            language: Language::Japanese,
            names: InstrumentNames::Italian,
            quarter_signs: QuarterSigns::Arrows,
            font: FontChoice::Family("Example Sans".to_owned()),
            paper: Paper::Warm,
            palette: Placement {
                dock: Some(Dock::Right),
                collapsed: true,
                ..Placement::default()
            },
            midi_import: MidiImport {
                layout: Layout::Channels,
                key: KeyFrom::Set,
                fifths: -3,
                skip_dialog: true,
                ..MidiImport::default()
            },
            pdf: PdfExport {
                for_screen: true,
                bleed_mm: 3.0,
                crop_marks: true,
            },
            quantisation: Some(otofu_quantise::Settings::default()),
            sound_notes: false,
        };
        chosen.save(&mut storage);
        assert_eq!(Prefs::load(Some(&storage)), chosen);

        // Storage written before a field existed still loads.
        storage.set_string(KEY, "()".to_owned());
        assert_eq!(Prefs::load(Some(&storage)), Prefs::default());
    }

    #[test]
    fn quarter_signs_are_stein_zimmermann_where_the_stored_choices_say_nothing() {
        let mut storage = Memory::default();
        // Written by a version that had no such setting.
        storage.set_string(KEY, "(theme: Dark)".to_owned());
        let older = Prefs::load(Some(&storage));
        assert_eq!(older.theme, Theme::Dark);
        assert_eq!(older.quarter_signs, QuarterSigns::SteinZimmermann);
        assert_eq!(older.quarter_signs.form(), QuarterForm::Stein);

        storage.set_string(KEY, "(quarter_signs: Arrows)".to_owned());
        assert_eq!(
            Prefs::load(Some(&storage)).quarter_signs.form(),
            QuarterForm::Arrows
        );
    }

    #[test]
    fn notes_sound_unless_the_stored_choice_says_otherwise() {
        assert!(Prefs::default().sound_notes);
        let mut storage = Memory::default();
        // Written by a version that had no such setting.
        storage.set_string(KEY, "(theme: Dark)".to_owned());
        let older = Prefs::load(Some(&storage));
        assert_eq!(older.theme, Theme::Dark);
        assert!(older.sound_notes);

        storage.set_string(KEY, "(sound_notes: false)".to_owned());
        assert!(!Prefs::load(Some(&storage)).sound_notes);
    }
}
