//! Otofu's desktop score editor.

pub mod actions;
pub mod assets;
pub mod bar;
pub mod doc;
pub mod editor;
pub mod i18n;
pub mod icons;
pub mod menu;
#[cfg(any(target_os = "macos", windows))]
pub mod menu_native;
pub mod page;
pub mod prefs;
pub mod scene;
pub mod style;

use actions::Action;
use assets::Fonts;
use doc::{Doc, Opening};
use editor::{Editor, Effect};
use eframe::egui;
use menu::MenuModel;
use otofu_session::NewDocument;
use page::PageView;
use prefs::Prefs;

/// Whether Command, not Ctrl, is the primary modifier.
const MAC: bool = cfg!(target_os = "macos");
/// Whether a native menu bar takes the accelerators of its items before egui
/// sees them.
const NATIVE_MENU: bool = cfg!(any(target_os = "macos", windows));

/// The editor window.
pub struct App {
    /// What every document opens with.
    pub fonts: Fonts,
    pub prefs: Prefs,
    pub editor: Editor,
    pub page: PageView,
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
            page: PageView::default(),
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

    /// Opens the file at `path` in place of the document held.
    pub fn open_path(&mut self, path: &std::path::Path) -> Result<(), String> {
        match Doc::open_path(path, &self.fonts).map_err(|error| error.to_string())? {
            Opening::Ready(doc) => {
                self.editor = Editor::new(doc);
                self.page.invalidate();
                Ok(())
            }
            // The import options that a MIDI file waits for have no dialog yet.
            Opening::Midi { .. } => Err("MIDI files cannot be opened yet".to_owned()),
        }
    }

    /// The one path every action takes into the editor, whether it came from a
    /// key, a menu or a button.
    pub fn perform(&mut self, ctx: &egui::Context, action: Action) {
        match self.editor.perform(action) {
            Effect::None => {}
            Effect::Redraw => {
                self.page.invalidate();
                ctx.request_repaint();
            }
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
        if let Some(action) = bar::show(ui, &self.editor) {
            let ctx = ui.ctx().clone();
            self.perform(&ctx, action);
        }
        let work = style::palette_of(ui).work;
        let paper = self.prefs.paper;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(work))
            .show(ui, |ui| self.page.show(ui, &mut self.editor, paper));
    }
}
