//! Otofu's desktop score editor.

pub mod actions;
pub mod assets;
pub mod doc;
pub mod editor;
pub mod i18n;
pub mod menu;
#[cfg(any(target_os = "macos", windows))]
pub mod menu_native;
pub mod prefs;
pub mod scene;

use actions::Action;
use assets::Fonts;
use doc::Doc;
use editor::{Editor, Effect};
use eframe::egui;
use menu::MenuModel;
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
    /// Attached once the window exists, so a test's `App` has none.
    #[cfg(any(target_os = "macos", windows))]
    menu: Option<menu_native::NativeMenu>,
}

impl App {
    pub fn new(fonts: Fonts, prefs: Prefs) -> Self {
        let editor = Editor::new(Doc::new_blank(&NewDocument::default(), &fonts));
        Self {
            fonts,
            prefs,
            editor,
            #[cfg(any(target_os = "macos", windows))]
            menu: None,
        }
    }

    pub fn menu_model(&self) -> MenuModel {
        MenuModel::new(&self.editor, self.prefs.paper, otofu_formats::all(), MAC)
    }

    /// Puts the menu bar on the window. Menus belong to the main thread, so
    /// this is called from the creation closure.
    pub fn attach_menu(&mut self, cc: &eframe::CreationContext<'_>) {
        #[cfg(any(target_os = "macos", windows))]
        {
            self.menu = Some(menu_native::NativeMenu::new(
                &cc.egui_ctx,
                cc,
                &self.menu_model(),
            ));
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = cc;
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
        #[cfg(any(target_os = "macos", windows))]
        if let Some(menu) = &mut self.menu {
            for action in menu.events() {
                self.perform(ctx, action);
            }
        }
        // A text field being typed in keeps its keys.
        if !ctx.egui_wants_keyboard_input() {
            let actions = ctx.input(|input| actions::pressed(&input.events, MAC, NATIVE_MENU));
            for action in actions {
                self.perform(ctx, action);
            }
        }
        // After every way an action can arrive, so that an item turned off by
        // this frame's edit does not swallow its key in the next one.
        #[cfg(any(target_os = "macos", windows))]
        {
            let model = self.menu_model();
            if let Some(menu) = &mut self.menu {
                menu.sync(&model);
            }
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
