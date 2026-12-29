//! The Settings dialog: the theme, the language, that of the instruments'
//! names, the quarter-tone signs, the font and whether notes sound.

use eframe::egui::{
    ColorImage, Context, Id, Rect, Response, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};
use otofu_drawlist::Path;
use otofu_font::SmuflFont;
use otofu_model::Accidental;

use crate::{
    i18n::{Msg, tr},
    prefs::{FontChoice, InstrumentNames, Language, Prefs, QuarterSigns, Theme},
    scene::skia_path,
    style::{
        self, MenuItem, Sheet, SheetText, checkbox, keep_enter, menu_item, palette_of,
        picture_radio, radio, select, well,
    },
    ui_font::UiFont,
};

/// Points per staff space of the signs that stand for a choice.
const SIGN_SPACE: f32 = 7.0;

/// The signs one choice of quarter-tone signs writes, from the lowest up.
struct Signs {
    choice: QuarterSigns,
    name: Msg,
    /// Each outline with how far right of the first it stands, in staff spaces.
    outlines: Vec<(f32, Path)>,
    width: f32,
}

/// Both choices' signs on one baseline, so that they line up.
struct Pictures {
    signs: [Signs; 2],
    /// Staff spaces from the baseline to the top and to the bottom of the
    /// tallest signs.
    above: f32,
    below: f32,
}

impl Pictures {
    fn new(music: &SmuflFont) -> Self {
        let (mut above, mut below) = (0.0_f32, 0.0_f32);
        let signs = [
            (QuarterSigns::SteinZimmermann, Msg::PrefsQuarterFormStein),
            (QuarterSigns::Arrows, Msg::PrefsQuarterFormArrows),
        ]
        .map(|(choice, name)| {
            let mut outlines = Vec::new();
            let mut width = 0.0;
            for quarters in [-3, -1, 1, 3] {
                let sign = Accidental::of_quarters(quarters, choice.form())
                    .expect("every quarter tone has a sign in each form");
                let glyph = sign.glyph_name();
                let in_font = "Bravura has every quarter-tone sign";
                let outline = music.outline(glyph).expect(in_font);
                let ink = music.bbox(glyph).expect(in_font);
                if !outlines.is_empty() {
                    width += 0.9;
                }
                outlines.push((width - ink.sw[0], outline));
                width += ink.ne[0] - ink.sw[0];
                above = above.max(ink.ne[1]);
                below = below.max(-ink.sw[1]);
            }
            Signs {
                choice,
                name,
                outlines,
                width,
            }
        });
        Self {
            signs,
            above,
            below,
        }
    }

    fn size(&self, signs: &Signs) -> Vec2 {
        vec2(signs.width, self.above + self.below) * SIGN_SPACE
    }

    /// Draws `signs` in `rect`, rasterised once for each size of pixel.
    fn paint(&self, ui: &Ui, signs: &Signs, rect: Rect) {
        let ctx = ui.ctx();
        let ppp = ctx.pixels_per_point();
        let scale = SIGN_SPACE * ppp;
        let id = Id::unique((
            "otofu-quarter-signs",
            signs.choice.form() as u8,
            scale.to_bits(),
        ));
        let texture = match ctx.data(|data| data.get_temp::<TextureHandle>(id)) {
            Some(texture) => texture,
            None => {
                let size = self.size(signs) * ppp;
                let (width, height) = (size.x.ceil() as u32, size.y.ceil() as u32);
                let mut pixmap =
                    tiny_skia::Pixmap::new(width, height).expect("a picture of signs has a size");
                let mut white = tiny_skia::Paint::default();
                white.set_color_rgba8(255, 255, 255, 255);
                for (left, outline) in &signs.outlines {
                    let path = skia_path(outline, |p| {
                        ((left + p.x) * scale, (self.above + p.y) * scale)
                    });
                    if let Some(path) = path {
                        pixmap.fill_path(
                            &path,
                            &white,
                            tiny_skia::FillRule::Winding,
                            tiny_skia::Transform::identity(),
                            None,
                        );
                    }
                }
                let image = ColorImage::from_rgba_premultiplied(
                    [pixmap.width() as usize, pixmap.height() as usize],
                    pixmap.data(),
                );
                let texture = ctx.load_texture("quarter-signs", image, TextureOptions::LINEAR);
                ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
                texture
            }
        };
        // Aligned to device pixels so that it is as sharp as it was drawn.
        let min = (rect.min.to_vec2() * ppp).round() / ppp;
        ui.painter().image(
            texture.id(),
            Rect::from_min_size(min.to_pos2(), texture.size_vec2() / ppp),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            palette_of(ui).text,
        );
    }
}

/// What the choices were when the dialog opened, to go back to on Cancel.
pub struct Wanted {
    theme: Theme,
    language: Language,
    names: InstrumentNames,
    quarter_signs: QuarterSigns,
    font: FontChoice,
    sound_notes: bool,
    /// Taken from the music font once, as reading it parses its metadata.
    pictures: Pictures,
}

impl Wanted {
    pub fn new(prefs: &Prefs, music: &SmuflFont) -> Self {
        Self {
            theme: prefs.theme,
            language: prefs.language,
            names: prefs.names,
            quarter_signs: prefs.quarter_signs,
            font: prefs.font.clone(),
            sound_notes: prefs.sound_notes,
            pictures: Pictures::new(music),
        }
    }
}

/// The choice of the language of the instruments' names, here and in File > New.
pub(crate) fn names_select(
    ui: &mut Ui,
    id: &str,
    names: &mut InstrumentNames,
    width: f32,
) -> Response {
    let response = select(ui, id, tr(Msg::NamesLanguage), names.label(), width, |ui| {
        for choice in InstrumentNames::ALL {
            let row = MenuItem {
                label: choice.label(),
                checked: *names == choice,
                ..MenuItem::default()
            };
            if menu_item(ui, &row).clicked() {
                *names = choice;
                ui.close();
            }
        }
    });
    keep_enter(ui, &response);
    response
}

/// Shows the dialog over the window until it is answered, and says whether it
/// was. A choice takes effect as it is made, so that the dialog shows what it
/// will leave; Cancel puts back what the dialog opened with.
pub fn show(ctx: &Context, wanted: &Wanted, prefs: &mut Prefs) -> bool {
    let text = SheetText {
        heading: tr(Msg::AppPrefsTitle),
        description: None,
        cancel: tr(Msg::InfoCancel),
        submit: tr(Msg::InfoOk),
    };
    let applied = (prefs.theme, prefs.language, prefs.font.clone());
    let Sheet {
        cancelled,
        submitted,
        ..
    } = style::sheet(ctx, "otofu-preferences", &text, &mut false, |ui| {
        let across = ui.available_width();
        ui.spacing_mut().item_spacing.y = 8.0;
        well(ui, across, tr(Msg::AppPrefsTheme), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(12.0, 6.0);
                for (choice, name) in [
                    (Theme::System, Msg::AppPrefsThemeSystem),
                    (Theme::Light, Msg::AppPrefsThemeLight),
                    (Theme::Dark, Msg::AppPrefsThemeDark),
                ] {
                    if radio(ui, prefs.theme == choice, tr(name)).clicked() {
                        prefs.theme = choice;
                    }
                }
            });
        });
        well(ui, across, tr(Msg::AppPrefsLanguage), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(12.0, 6.0);
                // A language is named in itself, so that it can be found
                // when the one now shown is not understood.
                for (choice, name) in [
                    (Language::System, tr(Msg::AppPrefsLanguageSystem)),
                    (Language::English, "English"),
                    (Language::Japanese, "日本語"),
                ] {
                    if radio(ui, prefs.language == choice, name).clicked() {
                        prefs.language = choice;
                    }
                }
            });
        });
        well(ui, across, tr(Msg::NamesLanguage), |ui| {
            names_select(ui, "preferences-names", &mut prefs.names, across - 28.0);
        });
        well(ui, across, tr(Msg::PrefsQuarterForm), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(24.0, 6.0);
                let pictures = &wanted.pictures;
                for signs in &pictures.signs {
                    let chosen = prefs.quarter_signs == signs.choice;
                    let (response, picture) =
                        picture_radio(ui, chosen, tr(signs.name), pictures.size(signs));
                    pictures.paint(ui, signs, picture);
                    if response.clicked() {
                        prefs.quarter_signs = signs.choice;
                    }
                }
            });
        });
        well(ui, across, tr(Msg::AppPrefsFont), |ui| {
            let current = prefs
                .font
                .family()
                .unwrap_or(tr(Msg::AppPrefsFontSystem))
                .to_owned();
            let response = select(
                ui,
                "preferences-font",
                tr(Msg::AppPrefsFont),
                &current,
                across - 28.0,
                |ui| {
                    let system = MenuItem {
                        label: tr(Msg::AppPrefsFontSystem),
                        checked: prefs.font == FontChoice::System,
                        ..MenuItem::default()
                    };
                    if menu_item(ui, &system).clicked() {
                        prefs.font = FontChoice::System;
                        ui.close();
                    }
                    for name in UiFont::installed_families() {
                        let row = MenuItem {
                            label: name,
                            checked: prefs.font.family() == Some(name),
                            ..MenuItem::default()
                        };
                        if menu_item(ui, &row).clicked() {
                            prefs.font = FontChoice::Family(name.clone());
                            ui.close();
                        }
                    }
                },
            );
            keep_enter(ui, &response);
        });
        // The gap after the last well is the dialog's own.
        ui.spacing_mut().item_spacing.y = 16.0;
        well(ui, across, tr(Msg::AppPrefsPlayback), |ui| {
            checkbox(ui, &mut prefs.sound_notes, tr(Msg::AppPrefsSoundNotes));
        });
    });
    if cancelled {
        prefs.theme = wanted.theme;
        prefs.language = wanted.language;
        prefs.names = wanted.names;
        prefs.quarter_signs = wanted.quarter_signs;
        prefs.font = wanted.font.clone();
        prefs.sound_notes = wanted.sound_notes;
    }
    if prefs.theme != applied.0 {
        prefs.theme.apply(ctx);
    }
    if prefs.language != applied.1 {
        prefs.language.apply(ctx);
    }
    if prefs.font != applied.2 {
        prefs.font.apply(ctx);
    }
    cancelled || submitted
}
