//! The UI font the window tests draw in. The app finds the operating
//! system's font at run time, which differs between machines, so a test hands
//! `style::install` this one instead. Source Han Sans JP has Latin and
//! Japanese, and is fetched with the other assets. It lacks the key symbols
//! of the shortcuts (`⌘ ⌫ ⌦`), which the app takes from the system's symbol
//! font, so the harnesses allow missing glyphs and the snapshots show boxes
//! for them.

use otofu_app::ui_font::UiFont;

pub fn ui_font() -> Option<UiFont> {
    let path = otofu_font::assets_dir()?.join("SourceHanSansJP-Regular.otf");
    std::fs::read(path).ok().map(UiFont::fixed)
}
