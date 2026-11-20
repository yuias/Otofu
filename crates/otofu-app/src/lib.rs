//! Otofu's desktop score editor.

pub mod actions;
pub mod assets;
pub mod doc;
pub mod editor;
pub mod i18n;
pub mod prefs;
pub mod scene;

use actions::Action;
use assets::Fonts;
use doc::Doc;
use editor::{Editor, Effect};
use eframe::egui;
use otofu_session::NewDocument;
use prefs::Prefs;

/// Whether Command, not Ctrl, is the primary modifier.
const MAC: bool = cfg!(target_os = "macos");
/// Whether a native menu bar takes the accelerators of its items before egui
/// sees them.
const NATIVE_MENU: bool = cfg!(any(target_os = "macos", windows));

/// The workspace colour, `--work` in `web/src/tokens.css`, in light and dark.
const WORK_LIGHT: egui::Color32 = egui::Color32::from_rgb(229, 230, 234);
const WORK_DARK: egui::Color32 = egui::Color32::from_rgb(11, 12, 15);

/// The editor window.
pub struct App {
    /// What every document opens with.
    pub fonts: Fonts,
    pub prefs: Prefs,
    pub editor: Editor,
}

impl App {
    pub fn new(fonts: Fonts, prefs: Prefs) -> Self {
        let editor = Editor::new(Doc::new_blank(&NewDocument::default(), &fonts));
        Self {
            fonts,
            prefs,
            editor,
        }
    }

    /// The one path every action takes into the editor, whether it came from a
    /// key, a menu or a button.
    pub fn perform(&mut self, ctx: &egui::Context, action: Action) {
        match self.editor.perform(action) {
            Effect::None => {}
            Effect::Redraw => ctx.request_repaint(),
            Effect::Paper(paper) => self.prefs.paper = paper,
            Effect::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // A text field being typed in keeps its keys.
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let actions = ctx.input(|input| actions::pressed(&input.events, MAC, NATIVE_MENU));
        for action in actions {
            self.perform(ctx, action);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.prefs.save(storage);
    }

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
