use otofu_app::{App, assets::Fonts, prefs::Prefs};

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
        ..Default::default()
    };
    eframe::run_native(
        "Otofu",
        options,
        Box::new(|cc| Ok(Box::new(App::new(fonts, Prefs::load(cc.storage))))),
    )
}
