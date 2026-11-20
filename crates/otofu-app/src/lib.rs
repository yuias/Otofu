//! Otofu's desktop score editor.

pub mod assets;
pub mod doc;
pub mod editor;
pub mod i18n;
pub mod prefs;
pub mod scene;

use assets::Fonts;
use eframe::egui;

/// The workspace colour, `--work` in `web/src/tokens.css`, in light and dark.
const WORK_LIGHT: egui::Color32 = egui::Color32::from_rgb(229, 230, 234);
const WORK_DARK: egui::Color32 = egui::Color32::from_rgb(11, 12, 15);

/// The editor window.
pub struct App {
    /// What every document opens with.
    pub fonts: Fonts,
}

impl App {
    pub fn new(fonts: Fonts) -> Self {
        Self { fonts }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let work = match ui.visuals().dark_mode {
            true => WORK_DARK,
            false => WORK_LIGHT,
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(work))
            .show(ui, |_| {});
    }
}
