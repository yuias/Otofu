//! The house style: its values follow the tokens of the web editor, and a
//! gallery of every control kind is pinned as an image in each theme.

mod reference;

use eframe::egui::{
    self, Color32, FontFamily, Frame, Margin, RichText, TextStyle, Theme, Tooltip, vec2,
};
use egui_kittest::{Harness, kittest::Queryable};
use otofu_app::{
    assets::Fonts,
    icons::Icon,
    style::{
        self, KeycapOn, MenuItem, Palette, icon_button, keycap, menu_body, menu_heading, menu_item,
        menu_separator, palette, primary_button, select, text_button, text_field,
    },
};
use reference::HarnessExt;

fn tokens() -> String {
    std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../web/src/tokens.css"
    ))
    .expect("the web tokens are in the repository")
}

/// `--name: <value>;` in `css`, the value as written.
fn token<'a>(css: &'a str, name: &str) -> &'a str {
    let line = css
        .lines()
        .find_map(|line| line.trim().strip_prefix(&format!("{name}:")))
        .unwrap_or_else(|| panic!("no {name} in tokens.css"));
    line.trim().trim_end_matches(';')
}

fn pixels(css: &str, name: &str) -> f32 {
    token(css, name).trim_end_matches("px").parse().unwrap()
}

/// `oklch(l c h)` or `oklch(l c h / a)`, as the CSS writes the colour tokens.
fn colour(css: &str, name: &str) -> Color32 {
    let value = token(css, name);
    if value == "#fff" {
        return Color32::WHITE;
    }
    let inner = value
        .strip_prefix("oklch(")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or_else(|| panic!("{name} is not an oklch colour: {value}"));
    let (parts, alpha) = inner.split_once('/').unwrap_or((inner, "1"));
    let [l, c, h] = parts
        .split_whitespace()
        .map(|number| number.parse::<f32>().unwrap())
        .collect::<Vec<_>>()[..]
    else {
        panic!("{name} does not have three parts: {value}");
    };
    style::oklch(l, c, h, alpha.trim().parse().unwrap())
}

fn palette_entries(p: &Palette) -> [(&'static str, Color32); 18] {
    [
        ("--work", p.work),
        ("--dot", p.dot),
        ("--glass", p.glass),
        ("--surface", p.surface),
        ("--field", p.field),
        ("--well", p.well),
        ("--border", p.border),
        ("--text", p.text),
        ("--muted", p.muted),
        ("--faint", p.faint),
        ("--item-hover", p.item_hover),
        ("--accent", p.accent),
        ("--accent-strong", p.accent_strong),
        ("--accent-soft", p.accent_soft),
        ("--on-accent", p.on_accent),
        ("--selected", p.selected),
        ("--hovered", p.hovered),
        ("--scrim", p.scrim),
    ]
}

#[test]
fn spacing_and_sizes_follow_the_tokens() {
    let css = tokens();
    // The light tokens come first; the dark block restates only some.
    let (light_css, dark_css) = css.split_once("@media").unwrap();
    let dark_css = dark_css.split_once("data-theme='dark']").unwrap().1;

    for (dark, own) in [(false, light_css), (true, dark_css)] {
        let p = palette(dark);
        for (name, value) in palette_entries(p) {
            let written = if own.contains(&format!("{name}:")) {
                colour(own, name)
            } else {
                // Not restated for dark: the light value stands.
                colour(light_css, name)
            };
            assert_eq!(value, written, "{name}, dark = {dark}");
        }

        let style = style::style(dark);
        let size = |text_style: TextStyle| style.text_styles[&text_style].size;
        assert_eq!(size(TextStyle::Small), pixels(light_css, "--text-xs"));
        assert_eq!(size(style::sm()), pixels(light_css, "--text-sm"));
        assert_eq!(size(TextStyle::Body), pixels(light_css, "--text-md"));
        assert_eq!(size(TextStyle::Button), pixels(light_css, "--text-md"));
        assert_eq!(size(style::lg()), pixels(light_css, "--text-lg"));
        assert_eq!(size(TextStyle::Heading), pixels(light_css, "--text-xl"));
        assert_eq!(size(TextStyle::Monospace), 11.0);
        assert_eq!(size(style::menu_heading_style()), 11.0);
        assert_eq!(
            style.text_styles[&TextStyle::Monospace].family,
            FontFamily::Monospace
        );
        assert_eq!(
            style.text_styles[&TextStyle::Heading].family,
            FontFamily::Name("ui-semibold".into())
        );
        assert_eq!(
            style.text_styles[&TextStyle::Body].family,
            FontFamily::Name("ui".into())
        );

        // item_spacing is --space-4 by --space-3; the window padding --space-7.
        assert_eq!(
            style.spacing.item_spacing,
            vec2(
                pixels(light_css, "--space-4"),
                pixels(light_css, "--space-3")
            )
        );
        assert_eq!(
            style.spacing.window_margin,
            Margin::same(pixels(light_css, "--space-7") as i8)
        );
        assert_eq!(
            style.spacing.menu_margin,
            Margin::same(pixels(light_css, "--space-3") as i8)
        );
        assert_eq!(
            style.spacing.interact_size.y,
            pixels(light_css, "--control-height")
        );
        assert_eq!(style.spacing.button_padding, vec2(10.0, 0.0));
        assert_eq!(style::CONTROL_HEIGHT, pixels(light_css, "--control-height"));
        assert_eq!(style::BAR_HEIGHT, pixels(light_css, "--bar-height"));
        assert_eq!(style::STATUS_HEIGHT, pixels(light_css, "--status-height"));
        assert_eq!(style::TOOL_SIZE, pixels(light_css, "--tool-size"));
        assert_eq!(style.spacing.menu_width, 240.0);

        let radius = |token_name: &str| pixels(light_css, token_name) as u8;
        assert_eq!(
            style.visuals.widgets.inactive.corner_radius,
            egui::CornerRadius::same(radius("--radius-md"))
        );
        assert_eq!(
            style.visuals.menu_corner_radius,
            egui::CornerRadius::same(radius("--radius-xl"))
        );
        assert_eq!(
            style.visuals.window_corner_radius,
            egui::CornerRadius::same(radius("--radius-2xl"))
        );

        assert_eq!(style.visuals.dark_mode, dark);
        assert_eq!(style.visuals.panel_fill, p.surface);
        assert_eq!(style.visuals.window_fill, p.surface);
        assert_eq!(style.visuals.extreme_bg_color, p.field);
        assert_eq!(style.visuals.faint_bg_color, p.well);
        assert_eq!(style.visuals.window_stroke.color, p.border);
        assert_eq!(
            style.visuals.widgets.inactive.weak_bg_fill,
            Color32::TRANSPARENT
        );
        assert_eq!(style.visuals.widgets.hovered.weak_bg_fill, p.item_hover);
        assert_eq!(style.visuals.widgets.active.weak_bg_fill, p.item_hover);
        assert_eq!(style.visuals.selection.bg_fill, p.accent);
        assert_eq!(style.visuals.weak_text_color, Some(p.muted));
        assert_eq!(style.visuals.popup_shadow, style::pop_shadow(dark));
        assert_eq!(style.visuals.window_shadow, style::pop_shadow(dark));
        assert_eq!(style.animation_time, 0.12);
        assert_eq!(style.interaction.tooltip_delay, 0.5);

        // The page's shadow is two layers in light and one in dark.
        assert_eq!(style::page_shadows(dark).len(), if dark { 1 } else { 2 });
    }
}

/// Where the light shadows and the dark ones are written in `tokens.css`, the
/// style's numbers must be the ones there.
#[test]
fn shadows_follow_the_tokens() {
    let css = tokens();
    let (light_css, dark_css) = css.split_once("@media").unwrap();
    let dark_css = dark_css.split_once("data-theme='dark']").unwrap().1;
    assert_eq!(
        token(dark_css, "--pop-shadow"),
        "0 16px 44px oklch(0 0 0 / 0.55)"
    );
    assert_eq!(
        token(dark_css, "--page-shadow"),
        "0 20px 60px oklch(0 0 0 / 0.6)"
    );
    assert!(token(light_css, "--pop-shadow").starts_with("0 10px 30px oklch(0.3 0.02 275 / 0.16)"));
    assert_eq!(
        style::pop_shadow(true),
        egui::Shadow {
            offset: [0, 16],
            blur: 44,
            spread: 0,
            color: style::oklch(0.0, 0.0, 0.0, 0.55),
        }
    );
    assert_eq!(
        style::pop_shadow(false),
        egui::Shadow {
            offset: [0, 10],
            blur: 30,
            spread: 0,
            color: style::oklch(0.3, 0.02, 275.0, 0.16),
        }
    );
}

fn ui_fonts() -> Option<Vec<(u16, Vec<u8>)>> {
    match Fonts::load() {
        Ok(fonts) if fonts.ui.len() == 3 => Some(fonts.ui),
        _ => {
            eprintln!("skipping: no UI font found; run scripts/fetch-assets.sh");
            None
        }
    }
}

const SIDE: f32 = 24.0;

/// One of each control kind, laid out as the web lays them out.
fn gallery(ui: &mut egui::Ui) {
    let p = style::palette_of(ui);
    Frame::new().fill(p.work).inner_margin(SIDE).show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(240.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    icon_button(ui, Icon::Undo, "Undo");
                    ui.add_enabled_ui(false, |ui| icon_button(ui, Icon::Redo, "Redo"));
                    let _ = ui.button("File");
                    let _ = ui.button("Edit");
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for key in [
                        "\u{2318}", "\u{21e7}", "\u{21b5}", "\u{232b}", "\u{2190}", "\u{2192}", "N",
                    ] {
                        keycap(ui, key, KeycapOn::Surface);
                    }
                });
                let hovered = icon_button(ui, Icon::Select, "Select");
                style::tip(Tooltip::for_widget(&hovered), "Select", &["V"]);
                ui.add_space(30.0);
                Frame::menu(ui.style()).show(ui, |ui| {
                    menu_body(ui);
                    menu_heading(ui, "Paper colour");
                    menu_item(
                        ui,
                        &MenuItem {
                            label: "Neutral",
                            checked: true,
                            swatch: Some(Color32::from_rgb(0xf3, 0xf3, 0xf1)),
                            ..Default::default()
                        },
                    );
                    menu_item(
                        ui,
                        &MenuItem {
                            label: "Off-white",
                            swatch: Some(Color32::from_rgb(0xf7, 0xf4, 0xec)),
                            ..Default::default()
                        },
                    );
                    menu_separator(ui);
                    menu_item(
                        ui,
                        &MenuItem {
                            label: "Open\u{2026}",
                            shortcut: "\u{2318}O",
                            ..Default::default()
                        },
                    );
                    menu_item(
                        ui,
                        &MenuItem {
                            label: "Save",
                            shortcut: "\u{2318}S",
                            disabled: true,
                            ..Default::default()
                        },
                    );
                });
            });
            ui.add_space(SIDE);
            ui.vertical(|ui| {
                dialog(ui);
                ui.add_space(SIDE);
                ui.horizontal_wrapped(|ui| {
                    ui.set_max_width(520.0);
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for icon in Icon::ALL {
                        icon_button(ui, icon, icon.name());
                    }
                });
            });
        });
    });
}

fn dialog(ui: &mut egui::Ui) {
    let p = style::palette_of(ui);
    style::dialog_frame(ui.style()).show(ui, |ui| {
        ui.set_width(474.0);
        ui.spacing_mut().item_spacing.y = 16.0;
        ui.horizontal(|ui| {
            ui.heading("A new score");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Max), |ui| {
                ui.label(
                    RichText::new("Every bar rests until a note is entered.")
                        .text_style(style::sm())
                        .color(p.muted),
                );
            });
        });
        ui.horizontal(|ui| {
            for icon in [Icon::Quarter, Icon::Half, Icon::Whole] {
                Frame::new()
                    .fill(p.well)
                    .corner_radius(14)
                    .inner_margin(Margin::symmetric(40, 12))
                    .show(ui, |ui| ui.label(icon.name()));
            }
        });
        Frame::new()
            .fill(p.well)
            .corner_radius(14)
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("Key")
                        .text_style(style::menu_heading_style())
                        .color(p.muted),
                );
                ui.horizontal(|ui| {
                    select(ui, "key", "Key signature", "C major", 188.0, |ui| {
                        menu_item(
                            ui,
                            &MenuItem {
                                label: "C major",
                                checked: true,
                                ..Default::default()
                            },
                        );
                    });
                    let mut beats = "4".to_owned();
                    text_field(ui, &mut beats, "Beats", 80.0);
                });
            });
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                primary_button(ui, "Create", &["\u{21b5}"]);
                text_button(ui, "Cancel");
            });
        });
    });
}

fn harness(fonts: Vec<(u16, Vec<u8>)>, theme: Theme) -> Harness<'static> {
    Harness::builder()
        .with_size(vec2(900.0, 640.0))
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_context_setup(move |ctx| style::install(ctx, &fonts))
        .wgpu()
        .build_ui(gallery)
}

#[test]
fn light_gallery() {
    let Some(fonts) = ui_fonts() else { return };
    let mut harness = harness(fonts, Theme::Light);
    harness.run();
    harness.snapshot_or_create("light_gallery");
}

#[test]
fn dark_gallery() {
    let Some(fonts) = ui_fonts() else { return };
    let mut harness = harness(fonts, Theme::Dark);
    harness.run();
    harness.snapshot_or_create("dark_gallery");
}

/// What the tokens say of a control's size, measured on the drawn gallery.
#[test]
fn widgets_measure_to_the_tokens() {
    let Some(fonts) = ui_fonts() else { return };
    let mut harness = harness(fonts, Theme::Light);
    harness.run();
    let size = |label: &str| harness.get_by_label(label).rect().size();
    assert_eq!(size("Undo"), vec2(30.0, 30.0));
    assert_eq!(size("Neutral"), vec2(226.0, 30.0));
    assert_eq!(size("Create").y, 38.0);
    assert_eq!(size("Cancel").y, 38.0);
    assert_eq!(size("Beats").y, 32.0);
    assert_eq!(size("Key signature").y, 32.0);
    assert_eq!(size("N").y, 18.0);
}

/// A menu egui opens itself, with the style's menu helpers inside.
#[test]
fn a_popup_menu_has_the_menu_width() {
    let Some(fonts) = ui_fonts() else { return };
    let mut harness = Harness::builder()
        .with_size(vec2(600.0, 400.0))
        .with_theme(Theme::Light)
        .with_context_setup(move |ctx| style::install(ctx, &fonts))
        .wgpu()
        .build_ui(|ui| {
            let _ = ui.button("File");
            egui::containers::menu::MenuButton::new("Menu")
                .config(egui::containers::menu::MenuConfig::new().style(style::menu_style))
                .ui(ui, |ui| {
                    menu_body(ui);
                    menu_item(
                        ui,
                        &MenuItem {
                            label: "Open",
                            shortcut: "\u{2318}O",
                            ..Default::default()
                        },
                    );
                });
        });
    harness.run();
    harness.get_by_label("Menu").click();
    harness.run();
    assert_eq!(
        harness.get_by_label("Open").rect().size(),
        vec2(226.0, 30.0)
    );
}
