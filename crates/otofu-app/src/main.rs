// A release build on Windows has no console window behind the app's own.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use otofu_app::{App, assets::Fonts, prefs::Prefs, recovery::Recovery, ui_font::UiFont};
use otofu_midi_input::Input;

fn main() -> eframe::Result {
    let fonts = match Fonts::load() {
        Ok(fonts) => fonts,
        Err(error) => {
            eprintln!("otofu-app: {error}; run scripts/fetch-assets.sh or set OTOFU_ASSETS_DIR");
            std::process::exit(1);
        }
    };
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Otofu")
            .with_app_id("Otofu")
            .with_inner_size([1200.0, 800.0]),
        // Without this hook the message loop never offers a key to the menu's
        // accelerators.
        #[cfg(windows)]
        event_loop_builder: Some(Box::new(otofu_app::menu_native::event_loop_builder)),
        ..Default::default()
    };
    eframe::run_native(
        "Otofu",
        options,
        Box::new(|cc| {
            let prefs = Prefs::load(cc.storage);
            otofu_app::style::install(&cc.egui_ctx, &UiFont::resolve(prefs.font.family()));
            prefs.theme.apply(&cc.egui_ctx);
            prefs.language.apply(&cc.egui_ctx);
            let mut app = App::new(fonts, prefs);
            if let Some(path) = std::env::args_os().nth(1)
                && let Err(error) = app.open_path(path.as_ref())
            {
                eprintln!("otofu-app: {}: {error}", path.to_string_lossy());
                std::process::exit(1);
            }
            if let Some(dir) = Recovery::app_dir() {
                app.attach_recovery(&dir);
            }
            app.attach_menu(cc);
            #[cfg(target_os = "macos")]
            app.attach_playback(otofu_audio::system());
            if let Some(backend) = otofu_midi_input::system() {
                let ctx = cc.egui_ctx.clone();
                let wake = Arc::new(move || ctx.request_repaint());
                app.attach_midi_input(Input::new(backend, wake));
            }
            Ok(Box::new(app))
        }),
    )
}
