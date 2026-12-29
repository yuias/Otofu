//! The house style: the web editor's tokens (`web/src/tokens.css`,
//! `web/src/app.css`) written out for egui, in light and dark, and the few
//! widgets that egui's own cannot be styled into. `docs/app-style.md` lists
//! every value and where it deviates from the web.

use std::sync::{Arc, LazyLock};

use eframe::egui::{
    self, Align, Color32, CornerRadius, Event, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Galley, ImeEvent, Key, Layout, Margin, Modal, Modifiers, Painter, Pos2, Rect, Response,
    RichText, Sense, Shadow, Stroke, StrokeKind, Style, TextStyle, Theme, Tooltip, Ui, Vec2,
    WidgetInfo,
    accesskit::Role,
    containers::{
        PopupCloseBehavior,
        menu::{MenuState, SubMenu},
    },
    pos2,
    text::LayoutJob,
    vec2,
};

use crate::{
    icons::{self, Icon},
    ui_font::{UiFont, WEIGHTS},
};

/// `oklch()` as the CSS writes it: lightness 0..1, chroma, hue in degrees.
/// Out-of-gamut colours are clipped, which no token here needs more than a
/// rounding step of.
pub fn oklch(l: f32, c: f32, h: f32, alpha: f32) -> Color32 {
    let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_35 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let linear = [
        4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_93 * s_,
        -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_4 * s_,
        -0.004_196_086 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_,
    ];
    let [r, g, b] = linear.map(|v| {
        let v = v.clamp(0.0, 1.0);
        let encoded = if v <= 0.003_130_8 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (encoded * 255.0).round() as u8
    });
    Color32::from_rgba_unmultiplied(r, g, b, (alpha * 255.0).round() as u8)
}

/// The colour tokens of one theme, named as in `tokens.css`.
pub struct Palette {
    pub work: Color32,
    pub dot: Color32,
    pub glass: Color32,
    pub surface: Color32,
    pub field: Color32,
    pub well: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub item_hover: Color32,
    pub accent: Color32,
    pub accent_strong: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub selected: Color32,
    pub hovered: Color32,
    pub scrim: Color32,
}

static LIGHT: LazyLock<Palette> = LazyLock::new(|| Palette {
    work: oklch(0.925, 0.005, 275.0, 1.0),
    dot: oklch(0.8, 0.008, 275.0, 1.0),
    glass: oklch(0.99, 0.003, 275.0, 0.82),
    surface: oklch(0.995, 0.002, 275.0, 1.0),
    field: oklch(0.97, 0.004, 275.0, 1.0),
    well: oklch(0.955, 0.005, 275.0, 1.0),
    border: oklch(0.87, 0.008, 275.0, 0.9),
    text: oklch(0.22, 0.015, 275.0, 1.0),
    muted: oklch(0.52, 0.015, 275.0, 1.0),
    faint: oklch(0.75, 0.01, 275.0, 1.0),
    item_hover: oklch(0.93, 0.012, 275.0, 1.0),
    accent: oklch(0.56, 0.12, 190.0, 1.0),
    accent_strong: oklch(0.48, 0.12, 190.0, 1.0),
    accent_soft: oklch(0.95, 0.03, 190.0, 1.0),
    on_accent: Color32::WHITE,
    selected: oklch(0.52, 0.14, 255.0, 1.0),
    hovered: oklch(0.7, 0.09, 255.0, 1.0),
    scrim: oklch(0.3, 0.01, 275.0, 0.25),
});

/// `--selected` and `--hovered` keep their light values in dark, as in the CSS.
static DARK: LazyLock<Palette> = LazyLock::new(|| Palette {
    work: oklch(0.155, 0.006, 275.0, 1.0),
    dot: oklch(0.27, 0.008, 275.0, 1.0),
    glass: oklch(0.24, 0.008, 275.0, 0.8),
    surface: oklch(0.23, 0.008, 275.0, 1.0),
    field: oklch(0.2, 0.006, 275.0, 1.0),
    well: oklch(0.27, 0.008, 275.0, 1.0),
    border: oklch(0.36, 0.01, 275.0, 0.8),
    text: oklch(0.94, 0.004, 275.0, 1.0),
    muted: oklch(0.7, 0.01, 275.0, 1.0),
    faint: oklch(0.46, 0.008, 275.0, 1.0),
    item_hover: oklch(0.33, 0.012, 275.0, 1.0),
    accent: oklch(0.72, 0.11, 190.0, 1.0),
    accent_strong: oklch(0.8, 0.1, 190.0, 1.0),
    accent_soft: oklch(0.3, 0.04, 190.0, 1.0),
    on_accent: oklch(0.17, 0.03, 190.0, 1.0),
    selected: oklch(0.52, 0.14, 255.0, 1.0),
    hovered: oklch(0.7, 0.09, 255.0, 1.0),
    scrim: oklch(0.0, 0.0, 0.0, 0.45),
});

pub fn palette(dark: bool) -> &'static Palette {
    if dark { &DARK } else { &LIGHT }
}

/// The palette of the theme `ui` is drawn in.
pub fn palette_of(ui: &Ui) -> &'static Palette {
    palette(ui.visuals().dark_mode)
}

/// `--pop-shadow`, one layer in both themes: egui draws one shadow per
/// surface, so the light theme keeps the larger of its two.
pub fn pop_shadow(dark: bool) -> Shadow {
    if dark {
        shadow(16, 44, oklch(0.0, 0.0, 0.0, 0.55))
    } else {
        shadow(10, 30, oklch(0.3, 0.02, 275.0, 0.16))
    }
}

/// `--page-shadow`: the layers the page draws, bottom to top. Dark has one.
pub fn page_shadows(dark: bool) -> Vec<Shadow> {
    if dark {
        vec![shadow(20, 60, oklch(0.0, 0.0, 0.0, 0.6))]
    } else {
        vec![
            shadow(20, 50, oklch(0.3, 0.02, 275.0, 0.16)),
            shadow(2, 6, oklch(0.0, 0.0, 0.0, 0.06)),
        ]
    }
}

fn shadow(offset_y: i8, blur: u8, color: Color32) -> Shadow {
    Shadow {
        offset: [0, offset_y],
        blur,
        spread: 0,
        color,
    }
}

// Sizes the widgets below and the dialogs and bars of later screens share.
pub const CONTROL_HEIGHT: f32 = 30.0;
pub const BAR_HEIGHT: f32 = 46.0;
pub const STATUS_HEIGHT: f32 = 32.0;
pub const TOOL_SIZE: f32 = 38.0;
pub const VALUE_HEIGHT: f32 = 31.0;
pub const SIGN_SIZE: Vec2 = vec2(18.0, 28.0);
pub const VOICE_HEIGHT: f32 = 26.0;
pub const FOLD_SIZE: f32 = 16.0;
pub const FIELD_HEIGHT: f32 = 32.0;
pub const DIALOG_BUTTON_HEIGHT: f32 = 38.0;
pub const MENU_WIDTH: f32 = 240.0;
pub const MENU_HEADING_HEIGHT: f32 = 24.0;
pub const SWATCH: f32 = 14.0;
pub const TOOLTIP_HEIGHT: f32 = 28.0;
pub const KEYCAP_HEIGHT: f32 = 18.0;
const MENU_ITEM_HEIGHT: f32 = 30.0;
const MENU_ITEM_RADIUS: u8 = 9;
const MENU_PADDING: f32 = 6.0;

/// Radii `--radius-sm` .. `--radius-2xl`.
const RADIUS_SM: u8 = 5;
const RADIUS_MD: u8 = 8;
const RADIUS_LG: u8 = 10;
const RADIUS_XL: u8 = 14;
const RADIUS_2XL: u8 = 20;

fn family(name: &str) -> FontFamily {
    FontFamily::Name(name.into())
}

/// The UI font at weight 400, 500 and 600.
pub fn regular(size: f32) -> FontId {
    FontId::new(size, family("ui"))
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, family("ui-medium"))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, family("ui-semibold"))
}

/// `--text-sm`, 12 px.
pub fn sm() -> TextStyle {
    TextStyle::Name("sm".into())
}

/// `--text-lg`, 15 px.
pub fn lg() -> TextStyle {
    TextStyle::Name("lg".into())
}

/// The small heading above a group of menu items, 11 px.
pub fn menu_heading_style() -> TextStyle {
    TextStyle::Name("menu-heading".into())
}

/// Registers the UI font and both themes' styles.
pub fn install(ctx: &egui::Context, ui_font: &UiFont) {
    set_ui_font(ctx, ui_font);
    ctx.set_style_of(Theme::Light, style(false));
    ctx.set_style_of(Theme::Dark, style(true));
}

/// Replaces the UI font. The families `score_family` added are dropped, and it
/// adds them again on the next frame that asks for them.
pub fn set_ui_font(ctx: &egui::Context, ui_font: &UiFont) {
    ctx.set_fonts(font_definitions(ui_font));
}

fn font_definitions(ui_font: &UiFont) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    // egui's own fonts stand behind the UI font, and in front of the symbols.
    let defaults = fonts.families[&FontFamily::Proportional].clone();
    let mut add = |key: String, face: &FontData| {
        fonts.font_data.insert(key.clone(), Arc::new(face.clone()));
        key
    };
    let symbols: Vec<String> = ui_font
        .symbols
        .iter()
        .enumerate()
        .map(|(n, face)| add(format!("ui-symbols-{n}"), face))
        .collect();
    let mut chains = Vec::new();
    for (weight, faces) in WEIGHTS.into_iter().zip(&ui_font.weights) {
        let mut chain: Vec<String> = faces
            .iter()
            .enumerate()
            .map(|(n, face)| add(format!("ui-{weight}-{n}"), face))
            .collect();
        chain.extend(defaults.iter().cloned());
        chain.extend(symbols.iter().cloned());
        chains.push(chain);
    }
    // Weight 400 is the default text.
    fonts
        .families
        .insert(FontFamily::Proportional, chains[0].clone());
    // The glyphs the bundled monospace font lacks (arrows, key symbols) come
    // from the UI font.
    fonts
        .families
        .get_mut(&FontFamily::Monospace)
        .expect("egui defines a monospace family")
        .extend(chains[0].iter().cloned());
    for (name, chain) in ["ui", "ui-medium", "ui-semibold"].into_iter().zip(chains) {
        fonts.families.insert(family(name), chain);
    }
    fonts
}

/// The egui family that sets text the way the page sets `spec`: the face of
/// that cut, then the other families of the document's text faces for the
/// scripts it lacks, as `FontLibrary::place_text` falls back.
///
/// The faces are added the first time a family is asked for, which egui
/// applies at the start of the next pass; until then this is `None`. A
/// document with no text faces gets the UI font.
pub fn score_family(
    ctx: &egui::Context,
    library: &otofu_font::FontLibrary,
    spec: &otofu_drawlist::FontSpec,
) -> Option<FontFamily> {
    let (italic, bold) = (spec.style.italic, spec.style.bold);
    let family = family(&format!("score-{}-{italic}-{bold}", spec.family));
    if ctx.fonts(|fonts| fonts.definitions().families.contains_key(&family)) {
        return Some(family);
    }

    // The named family leads, then the rest in the library's order, one face
    // of each family: the requested cut where it has one, else upright.
    let named = |face: &&otofu_font::TextFont| face.answers_to(&spec.family);
    let order: Vec<&otofu_font::TextFont> = library
        .text()
        .iter()
        .filter(named)
        .chain(library.text().iter().filter(|face| !named(face)))
        .collect();
    let mut chain: Vec<&otofu_font::TextFont> = Vec::new();
    for face in &order {
        if chain.iter().any(|chosen| chosen.family() == face.family()) {
            continue;
        }
        let mut cuts = order.iter().filter(|cut| cut.family() == face.family());
        chain.push(
            cuts.clone()
                .find(|cut| cut.is_italic() == italic && cut.is_bold() == bold)
                .or_else(|| cuts.find(|cut| !cut.is_italic() && !cut.is_bold()))
                .unwrap_or(face),
        );
    }
    if chain.is_empty() {
        return Some(FontFamily::Proportional);
    }

    let mut definitions = ctx.fonts(|fonts| fonts.definitions().clone());
    let mut keys = Vec::new();
    for face in chain {
        let key = format!(
            "score-{}-{}-{}",
            face.family(),
            face.weight(),
            face.is_italic()
        );
        definitions
            .font_data
            .entry(key.clone())
            .or_insert_with(|| Arc::new(FontData::from_owned(face.data().to_vec())));
        keys.push(key);
    }
    definitions.families.insert(family, keys);
    ctx.set_fonts(definitions);
    ctx.request_repaint();
    None
}

/// The whole `Style` of one theme.
pub fn style(dark: bool) -> Style {
    let p = palette(dark);
    let mut style = Style {
        animation_time: 0.12,
        ..Style::default()
    };
    style.text_styles = [
        (TextStyle::Small, regular(10.0)),
        (TextStyle::Body, regular(13.0)),
        (TextStyle::Button, regular(13.0)),
        (TextStyle::Heading, semibold(19.0)),
        (TextStyle::Monospace, FontId::monospace(11.0)),
        (sm(), regular(12.0)),
        (lg(), regular(15.0)),
        (menu_heading_style(), regular(11.0)),
    ]
    .into();

    let spacing = &mut style.spacing;
    spacing.item_spacing = vec2(8.0, 6.0);
    spacing.window_margin = Margin::same(22);
    spacing.menu_margin = Margin::same(MENU_PADDING as i8);
    spacing.button_padding = vec2(10.0, 0.0);
    spacing.interact_size = vec2(CONTROL_HEIGHT, CONTROL_HEIGHT);
    spacing.menu_width = MENU_WIDTH;
    spacing.icon_width = SWATCH;
    spacing.icon_width_inner = 8.0;
    spacing.icon_spacing = 8.0;

    style.interaction.tooltip_delay = 0.5;

    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let radius = CornerRadius::same(RADIUS_MD);
    let widget = |fill: Color32| egui::style::WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::NONE,
        corner_radius: radius,
        fg_stroke: Stroke::new(1.0, p.text),
        expansion: 0.0,
    };
    visuals.widgets.noninteractive = egui::style::WidgetVisuals {
        // `Ui::separator` draws with this stroke.
        bg_stroke: Stroke::new(1.0, p.border),
        ..widget(p.surface)
    };
    visuals.widgets.inactive = widget(Color32::TRANSPARENT);
    visuals.widgets.hovered = widget(p.item_hover);
    visuals.widgets.active = widget(p.item_hover);
    visuals.widgets.open = widget(p.item_hover);
    visuals.weak_text_color = Some(p.muted);
    visuals.selection = egui::style::Selection {
        bg_fill: p.accent,
        stroke: Stroke::new(1.0, p.on_accent),
    };
    visuals.hyperlink_color = p.accent_strong;
    visuals.faint_bg_color = p.well;
    visuals.extreme_bg_color = p.field;
    visuals.code_bg_color = p.well;
    visuals.window_fill = p.surface;
    visuals.panel_fill = p.surface;
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.window_corner_radius = CornerRadius::same(RADIUS_2XL);
    visuals.menu_corner_radius = CornerRadius::same(RADIUS_XL);
    visuals.window_shadow = pop_shadow(dark);
    visuals.popup_shadow = pop_shadow(dark);
    style.visuals = visuals;
    style
}

/// A frame for a modal dialog: `--surface`, radius 20, padding 22, 1 px
/// `--border`. Its width is `dialog_width`.
pub fn dialog_frame(style: &Style) -> Frame {
    Frame::window(style)
}

/// `min(520, window - 32)`.
pub fn dialog_width(ctx: &egui::Context) -> f32 {
    sheet_width(ctx, 520.0)
}

/// `min(most, window - 32)`.
pub fn sheet_width(ctx: &egui::Context, most: f32) -> f32 {
    most.min(ctx.content_rect().width() - 32.0)
}

/// A painter that ignores the dimming egui applies to a disabled `Ui`, since
/// the widgets here draw their disabled state in `--faint` themselves.
pub fn opaque(ui: &Ui) -> Painter {
    let mut painter = ui.painter().clone();
    painter.set_opacity(1.0);
    painter
}

fn ink(ui: &Ui, enabled_ink: Color32) -> Color32 {
    if ui.is_enabled() {
        enabled_ink
    } else {
        palette_of(ui).faint
    }
}

fn named(response: &Response, role: Role, name: &str) {
    response.widget_info(|| WidgetInfo::labeled(role, response.enabled(), name));
}

/// A 30 x 30 button that shows only an icon. `name` is its accessible name
/// and its tooltip.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str) -> Response {
    let p = palette_of(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(CONTROL_HEIGHT), Sense::click());
    named(&response, Role::Button, name);
    let painter = opaque(ui);
    if response.hovered() && ui.is_enabled() {
        painter.rect_filled(rect, RADIUS_MD, p.item_hover);
    }
    icons::paint(ui, icon, rect.center(), 18.0, ink(ui, p.text));
    on_hover_tip(response, name, &[])
}

/// What a keycap sits on, which sets its colours. A tooltip is a surface too:
/// its keycaps are light on the dark bubble, as on the web.
#[derive(Clone, Copy)]
pub enum KeycapOn {
    Surface,
    PrimaryButton,
}

fn keycap_galley(ui: &Ui, text: &str, ink: Color32) -> Arc<Galley> {
    ui.painter()
        .layout_no_wrap(text.into(), FontId::monospace(11.0), ink)
}

fn keycap_width(galley: &Galley) -> f32 {
    (galley.size().x + 10.0).max(KEYCAP_HEIGHT)
}

/// Draws a keycap in `rect`, which is `KEYCAP_HEIGHT` high. The bottom edge
/// is one pixel thicker, as on the web.
/// The galley carries its own ink.
fn paint_keycap(painter: &Painter, rect: Rect, galley: Arc<Galley>, fill: Color32, edge: Color32) {
    let radius = CornerRadius::same(RADIUS_SM);
    painter.rect(
        rect,
        radius,
        fill,
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    painter.rect_filled(
        Rect::from_min_max(
            pos2(rect.left() + 4.0, rect.bottom() - 2.0),
            pos2(rect.right() - 4.0, rect.bottom() - 1.0),
        ),
        0.0,
        edge,
    );
    let at = rect.center() - galley.size() / 2.0 - vec2(0.0, 0.5);
    painter.galley(at, galley, Color32::PLACEHOLDER);
}

fn keycap_colours(p: &Palette, on: KeycapOn) -> (Color32, Color32, Color32) {
    // Fill, edge, ink.
    match on {
        KeycapOn::Surface => (p.surface, p.border, p.text),
        KeycapOn::PrimaryButton => (
            Color32::TRANSPARENT,
            p.on_accent.gamma_multiply(0.35),
            p.on_accent,
        ),
    }
}

/// One key of a shortcut, in a small raised cap.
pub fn keycap(ui: &mut Ui, text: &str, on: KeycapOn) -> Response {
    let p = palette_of(ui);
    let (fill, edge, text_ink) = keycap_colours(p, on);
    let galley = keycap_galley(ui, text, text_ink);
    let (rect, response) =
        ui.allocate_exact_size(vec2(keycap_width(&galley), KEYCAP_HEIGHT), Sense::hover());
    // The cap's text is its name, so a screen reader reads it as one.
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    paint_keycap(&opaque(ui), rect, galley, fill, edge);
    response
}

/// Shows `label`, and the keys of its shortcut, in a tooltip after the delay
/// the style sets. Returns `response` so calls chain.
pub fn on_hover_tip(response: Response, label: &str, keys: &[&str]) -> Response {
    tip(Tooltip::for_enabled(&response), label, keys);
    response
}

/// Fills a tooltip: `--text` background, `--surface` ink, 28 high, no shadow.
pub fn tip(tooltip: Tooltip<'_>, label: &str, keys: &[&str]) {
    let mut tooltip = tooltip.gap(8.0);
    tooltip.popup = tooltip.popup.frame(Frame::NONE);
    tooltip.show(|ui| {
        let p = palette_of(ui);
        Frame::new()
            .fill(p.text)
            .corner_radius(RADIUS_MD)
            .inner_margin(Margin {
                left: 10,
                right: 6,
                top: 0,
                bottom: 0,
            })
            .show(ui, |ui| {
                ui.set_height(TOOLTIP_HEIGHT);
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new(label).text_style(sm()).color(p.surface));
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for key in keys {
                        keycap(ui, key, KeycapOn::Surface);
                    }
                });
            });
    });
}

fn dialog_button(ui: &mut Ui, text: &str, keys: &[&str], primary: bool) -> Response {
    let p = palette_of(ui);
    let (font, text_ink) = if primary {
        (
            semibold(13.0),
            if ui.is_enabled() {
                p.on_accent
            } else {
                p.faint
            },
        )
    } else {
        (regular(13.0), ink(ui, p.muted))
    };
    let galley = ui.painter().layout_no_wrap(text.into(), font, text_ink);
    let caps: Vec<_> = keys
        .iter()
        .map(|key| keycap_galley(ui, key, text_ink))
        .collect();
    let (_, mut edge, _) = keycap_colours(p, KeycapOn::PrimaryButton);
    if !ui.is_enabled() {
        edge = p.border;
    }
    let keys_width = match caps.len() {
        0 => 0.0,
        n => 8.0 + 2.0 * (n - 1) as f32 + caps.iter().map(|cap| keycap_width(cap)).sum::<f32>(),
    };
    let width = 36.0 + galley.size().x + keys_width;
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, DIALOG_BUTTON_HEIGHT), Sense::click());
    named(&response, Role::Button, text);
    let enabled = ui.is_enabled();
    let painter = opaque(ui);
    let fill = match (primary, response.hovered() && enabled) {
        (true, _) if enabled => p.accent,
        (true, _) => p.well,
        (false, true) => p.item_hover,
        (false, false) => Color32::TRANSPARENT,
    };
    painter.rect_filled(rect, RADIUS_XL, fill);
    let mut x = rect.left() + 18.0;
    let at = pos2(x, rect.center().y - galley.size().y / 2.0);
    let galley_width = galley.size().x;
    painter.galley(at, galley, text_ink);
    x += galley_width + 8.0;
    for cap in caps {
        let cap_width = keycap_width(&cap);
        let cap_rect = Rect::from_min_size(
            pos2(x, rect.center().y - KEYCAP_HEIGHT / 2.0),
            vec2(cap_width, KEYCAP_HEIGHT),
        );
        paint_keycap(&painter, cap_rect, cap, Color32::TRANSPARENT, edge);
        x += cap_width + 2.0;
    }
    response
}

/// A dialog's quiet button: 38 high, no fill, `--muted` ink.
pub fn text_button(ui: &mut Ui, text: &str) -> Response {
    dialog_button(ui, text, &[], false)
}

/// A dialog's main button, in `--accent`. `keys` are the keycaps it shows.
pub fn primary_button(ui: &mut Ui, text: &str, keys: &[&str]) -> Response {
    dialog_button(ui, text, keys, true)
}

/// Enter on a focused control of a sheet opens or presses it, and is no answer
/// to the dialog.
pub fn keep_enter(ui: &Ui, response: &Response) {
    if response.has_focus() {
        ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
    }
}

/// What a sheet takes of the window's height beside its content: the space
/// around it, its padding and border, the heading, the buttons and the gaps.
const SHEET_FRAME: f32 = 156.0;

/// What a sheet dialog was answered with. The scrim and Escape cancel it;
/// Enter, outside an open list and outside a composition, submits it.
pub struct Sheet<T> {
    pub inner: T,
    pub cancelled: bool,
    pub submitted: bool,
    /// Whether the leading control of [`sheet_with`] was clicked.
    pub leading: bool,
}

/// The words of a sheet dialog's own parts.
pub struct SheetText<'a> {
    pub heading: &'a str,
    pub description: Option<&'a str>,
    pub cancel: &'a str,
    pub submit: &'a str,
}

/// A sheet dialog over the window: the heading with its description, what
/// `content` draws, and Cancel and the main button on the right. `composing`
/// is the dialog's own flag for an input method that is part-way through a
/// word, whose Enter is not an answer.
pub fn sheet<T>(
    ctx: &egui::Context,
    id: &'static str,
    text: &SheetText<'_>,
    composing: &mut bool,
    content: impl FnOnce(&mut Ui) -> T,
) -> Sheet<T> {
    sheet_with(ctx, id, text, composing, |_| false, content)
}

/// [`sheet`] with a control of its own at the left of the button row, which
/// `leading` draws and says whether it was clicked.
pub fn sheet_with<T>(
    ctx: &egui::Context,
    id: &'static str,
    text: &SheetText<'_>,
    composing: &mut bool,
    leading: impl FnOnce(&mut Ui) -> bool,
    content: impl FnOnce(&mut Ui) -> T,
) -> Sheet<T> {
    sheet_sized(ctx, id, 520.0, text, composing, leading, |_| true, content)
}

/// [`sheet_with`] at most `most` points wide. While `ready` is false for what
/// `content` answered, the main button is off and Enter does not submit.
#[allow(clippy::too_many_arguments)]
pub fn sheet_sized<T>(
    ctx: &egui::Context,
    id: &'static str,
    most: f32,
    text: &SheetText<'_>,
    composing: &mut bool,
    leading: impl FnOnce(&mut Ui) -> bool,
    ready: impl FnOnce(&T) -> bool,
    content: impl FnOnce(&mut Ui) -> T,
) -> Sheet<T> {
    let p = palette(ctx.theme() == egui::Theme::Dark);
    ctx.input_mut(|input| {
        input.events.retain(|event| match event {
            Event::Ime(ImeEvent::Preedit { text, .. }) => {
                *composing = !text.is_empty();
                true
            }
            Event::Ime(ImeEvent::Commit(_)) => {
                *composing = false;
                true
            }
            Event::Key {
                key: Key::Enter, ..
            } => !*composing,
            _ => true,
        });
    });
    let mut clicked = (false, false, false);
    let mut off = false;
    let modal = Modal::new(egui::Id::unique(id))
        .backdrop_color(p.scrim)
        .frame(dialog_frame(&ctx.global_style()))
        .show(ctx, |ui| {
            // The frame's padding and its 1 px border come off the width.
            ui.set_width(sheet_width(ctx, most) - 46.0);
            ui.spacing_mut().item_spacing.y = 16.0;
            ui.horizontal(|ui| {
                // The row is as tall as the heading, not as a control.
                ui.spacing_mut().interact_size.y = 0.0;
                ui.heading(text.heading);
                if let Some(description) = text.description {
                    ui.with_layout(Layout::right_to_left(Align::Max), |ui| {
                        ui.label(RichText::new(description).text_style(sm()).color(p.muted));
                    });
                }
            });
            // In a low window the content scrolls between the heading and the
            // buttons, which stay in reach. Its room is measured from the
            // window: the sheet offers what it took on the frame before.
            let room = (ctx.content_rect().height() - SHEET_FRAME).max(FIELD_HEIGHT);
            let place =
                egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), room));
            let inner = ui
                .scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, true])
                        .show(ui, content)
                        .inner
                })
                .inner;
            off = !ready(&inner);
            // As tall as its buttons: a row that took the height left over
            // would keep the sheet as tall as it was in a higher window.
            let row = egui::vec2(ui.available_width(), DIALOG_BUTTON_HEIGHT);
            ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                clicked.1 = ui
                    .add_enabled_ui(!off, |ui| {
                        primary_button(ui, text.submit, &["\u{21b5}"]).clicked()
                    })
                    .inner;
                clicked.0 = text_button(ui, text.cancel).clicked();
                // What is left of the row, from its left edge.
                clicked.2 = ui
                    .with_layout(Layout::left_to_right(Align::Center), leading)
                    .inner;
            });
            inner
        });
    // The dialog's choices change after the widgets that show them were drawn,
    // so input is followed by one more frame.
    if ctx.input(|input| !input.events.is_empty()) {
        ctx.request_repaint();
    }
    let enter = !modal.any_popup_open && ctx.input(|input| input.key_pressed(Key::Enter));
    let cancelled = clicked.0 || modal.should_close();
    Sheet {
        inner: modal.inner,
        cancelled,
        submitted: clicked.1 || (enter && !cancelled && !off),
        leading: clicked.2,
    }
}

/// A well of a dialog: `label` over what `content` draws, in a rounded
/// panel `width` wide. An empty `label` draws none.
pub fn well<T>(ui: &mut Ui, width: f32, label: &str, content: impl FnOnce(&mut Ui) -> T) -> T {
    let p = palette_of(ui);
    Frame::new()
        .fill(p.well)
        .corner_radius(RADIUS_XL)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(width - 28.0);
            // The row a well stands in lays out sideways.
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                if !label.is_empty() {
                    ui.label(
                        RichText::new(label)
                            .text_style(menu_heading_style())
                            .color(p.muted),
                    );
                }
                content(ui)
            })
            .inner
        })
        .inner
}

/// A round choice with its label, 16 points across. Setting `chosen` is the
/// caller's.
pub fn radio(ui: &mut Ui, chosen: bool, label: &str) -> egui::Response {
    let p = palette_of(ui);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), regular(13.0), p.text);
    let (rect, response) =
        ui.allocate_exact_size(vec2(22.0 + galley.size().x, 20.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, label));
    let painter = opaque(ui);
    radio_dot(
        &painter,
        p,
        pos2(rect.left() + 8.0, rect.center().y),
        chosen,
    );
    painter.galley(
        pos2(rect.left() + 22.0, rect.center().y - galley.size().y / 2.0),
        galley,
        p.text,
    );
    response
}

/// A [`radio`] with a picture `size` points large in the label's place. `name`
/// is what assistive technology reads; the caller draws into the rectangle
/// answered.
pub fn picture_radio(ui: &mut Ui, chosen: bool, name: &str, size: Vec2) -> (egui::Response, Rect) {
    let p = palette_of(ui);
    let (rect, response) =
        ui.allocate_exact_size(vec2(22.0 + size.x, size.y.max(20.0)), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, name));
    let centre = pos2(rect.left() + 8.0, rect.center().y);
    radio_dot(&opaque(ui), p, centre, chosen);
    let picture = Rect::from_min_size(
        pos2(rect.left() + 22.0, rect.center().y - size.y / 2.0),
        size,
    );
    (response, picture)
}

fn radio_dot(painter: &Painter, p: &Palette, centre: Pos2, chosen: bool) {
    painter.circle(
        centre,
        7.25,
        p.field,
        Stroke::new(1.5, if chosen { p.accent } else { p.border }),
    );
    if chosen {
        painter.circle_filled(centre, 3.2, p.accent);
    }
}

/// A square choice with its label, 16 points across.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str) {
    let p = palette_of(ui);
    let text = ink(ui, p.text);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), regular(13.0), text);
    let (rect, response) =
        ui.allocate_exact_size(vec2(22.0 + galley.size().x, 20.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *checked, label));
    let painter = opaque(ui);
    let square =
        egui::Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), vec2(16.0, 16.0));
    painter.rect(
        square.shrink(0.75),
        4,
        if *checked { p.accent } else { p.field },
        Stroke::new(1.5, if *checked { p.accent } else { p.border }),
        StrokeKind::Middle,
    );
    if *checked {
        icons::paint(ui, Icon::Check, square.center(), 12.0, p.on_accent);
    }
    painter.galley(
        pos2(rect.left() + 22.0, rect.center().y - galley.size().y / 2.0),
        galley,
        text,
    );
    if response.clicked() {
        *checked = !*checked;
    }
}

/// A row of choices as buttons of equal width and height, the one chosen
/// filled and checked. Long names wrap inside the button.
pub fn options<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, choices: &[(T, &str)]) {
    let p = palette_of(ui);
    let gap = 4.0;
    let width = (ui.available_width() - (choices.len() - 1) as f32 * gap) / choices.len() as f32;
    // The text wraps inside the button's padding, and short of the check
    // that only the chosen one shows.
    let wrap_for = |chosen: bool| width - 28.0 - if chosen { 18.0 } else { 0.0 };
    let galleys: Vec<_> = choices
        .iter()
        .map(|(choice, name)| {
            let chosen = *value == *choice;
            let font = if chosen { medium(13.0) } else { regular(13.0) };
            let mut job =
                LayoutJob::simple((*name).to_owned(), font, Color32::WHITE, wrap_for(chosen));
            job.halign = Align::Center;
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        })
        .collect();
    let height = galleys
        .iter()
        .map(|galley| galley.size().y + 12.0)
        .fold(DIALOG_BUTTON_HEIGHT, f32::max);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (&(choice, name), galley) in choices.iter().zip(galleys) {
            let chosen = *value == choice;
            let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
            response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, name));
            let painter = opaque(ui);
            painter.rect_filled(rect, 10, if chosen { p.accent_soft } else { p.well });
            let ink = if chosen { p.accent_strong } else { p.muted };
            // One line stands at the left and the check at the right, as the
            // web's space-between row does; wrapped lines centre in the width.
            let at = if galley.rows.len() == 1 {
                pos2(rect.left() + 14.0, rect.center().y) - galley.rect.left_center().to_vec2()
            } else {
                pos2(rect.left() + 14.0 + wrap_for(chosen) / 2.0, rect.center().y)
                    - galley.rect.center().to_vec2()
            };
            painter.galley_with_override_text_color(at, galley, ink);
            if chosen {
                icons::paint(
                    ui,
                    Icon::Check,
                    pos2(rect.right() - 21.0, rect.center().y),
                    14.0,
                    ink,
                );
            }
            if response.clicked() {
                *value = choice;
            }
        }
    });
}

/// Sets up the `Ui` of a menu: the web's width and the 1 px between items.
/// Call it first in the content of every menu, popup or drawn in place.
pub fn menu_body(ui: &mut Ui) {
    // The frame adds its padding and 1 px border to this. A popup would
    // otherwise offer its items the whole window.
    ui.set_width(MENU_WIDTH - 2.0 * MENU_PADDING - 2.0);
    ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
}

/// Widens a menu set up by [`menu_body`] where one of `labels`, rows that can
/// be ticked, would otherwise run under its tick.
pub fn menu_fit<'a>(ui: &mut Ui, labels: impl Iterator<Item = &'a str>) {
    // The label's inset, a space, the tick and its inset, as `menu_item` draws.
    const BESIDE: f32 = 10.0 + 4.0 + 14.0 + 8.0;
    let colour = ui.visuals().text_color();
    let widest = labels
        .map(|label| {
            let galley = ui
                .painter()
                .layout_no_wrap(label.to_owned(), regular(13.0), colour);
            galley.size().x + BESIDE
        })
        .fold(0.0, f32::max);
    if widest > ui.available_width() {
        ui.set_width(widest.ceil());
    }
}

/// The look of a popup menu egui opens itself, such as a combo box's list.
pub fn menu_style(style: &mut Style) {
    egui::containers::menu::menu_style(style);
    style.spacing.item_spacing = vec2(0.0, 1.0);
}

/// One row of a menu. A row with `checked` set shows a check on the right,
/// which is how the web marks both check and radio items.
#[derive(Default)]
pub struct MenuItem<'a> {
    pub label: &'a str,
    pub shortcut: &'a str,
    pub checked: bool,
    /// A paper swatch before the label.
    pub swatch: Option<Color32>,
    pub disabled: bool,
    /// The row opens a submenu, which a chevron on the right says.
    pub submenu: bool,
    /// The row the arrow keys stand on, which Enter chooses.
    pub highlighted: bool,
    /// Tab passes the row by, in a list that is moved through by the arrows.
    pub pointer_only: bool,
}

pub fn menu_item(ui: &mut Ui, item: &MenuItem) -> Response {
    let p = palette_of(ui);
    let enabled = ui.is_enabled() && !item.disabled;
    let sense = if item.pointer_only {
        Sense::CLICK
    } else {
        Sense::click()
    };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), MENU_ITEM_HEIGHT), sense);
    if item.highlighted {
        response.widget_info(|| WidgetInfo::selected(Role::MenuItem, enabled, true, item.label));
    } else {
        named(&response, Role::MenuItem, item.label);
    }
    let painter = opaque(ui);
    // A row stays filled while its submenu is open, though the pointer is in it.
    let open = item.submenu
        && MenuState::from_ui(ui, |state, _| {
            state.open_item == Some(SubMenu::id_from_widget_id(response.id))
        });
    if (response.hovered() || open) && enabled {
        painter.rect_filled(rect, MENU_ITEM_RADIUS, p.item_hover);
    }
    if item.highlighted {
        painter.rect_filled(rect, MENU_ITEM_RADIUS, p.accent_soft);
    }
    let text_ink = if enabled { p.text } else { p.faint };
    let mut x = rect.left() + 10.0;
    if let Some(paper) = item.swatch {
        let swatch =
            Rect::from_min_size(pos2(x, rect.center().y - SWATCH / 2.0), Vec2::splat(SWATCH));
        painter.rect_filled(swatch, 4.0, paper);
        painter.rect_stroke(swatch, 4.0, Stroke::new(1.0, p.border), StrokeKind::Inside);
        x += SWATCH + 8.0;
    }
    painter.text(
        pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        item.label,
        regular(13.0),
        text_ink,
    );
    let right = rect.right() - 8.0;
    if item.checked || item.submenu {
        icons::paint(
            ui,
            if item.submenu {
                Icon::Right
            } else {
                Icon::Check
            },
            pos2(right - 7.0, rect.center().y),
            14.0,
            text_ink,
        );
    } else if !item.shortcut.is_empty() {
        painter.text(
            pos2(right, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            item.shortcut,
            FontId::monospace(11.0),
            if enabled { p.muted } else { p.faint },
        );
    }
    response
}

/// The small muted heading above a group of items.
pub fn menu_heading(ui: &mut Ui, text: &str) {
    let p = palette_of(ui);
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), MENU_HEADING_HEIGHT),
        Sense::hover(),
    );
    opaque(ui).text(
        pos2(rect.left() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        ui.style().text_styles[&menu_heading_style()].clone(),
        p.muted,
    );
}

/// A rule between groups: 1 px `--border`, 4 above and below, inset 6.
pub fn menu_separator(ui: &mut Ui) {
    let p = palette_of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    opaque(ui).hline(
        rect.left() + 6.0..=rect.right() - 6.0,
        rect.center().y,
        Stroke::new(1.0, p.border),
    );
}

/// The closed look of a field: 32 high, `--field`, 1 px `--border`, radius 10.
fn field_look(ui: &mut Ui) {
    let p = palette_of(ui);
    let style = ui.style_mut();
    style.spacing.interact_size.y = FIELD_HEIGHT;
    for widget in [
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        widget.weak_bg_fill = p.field;
        widget.bg_fill = p.field;
        widget.bg_stroke = Stroke::new(1.0, p.border);
        widget.corner_radius = CornerRadius::same(RADIUS_LG);
    }
    style.visuals.extreme_bg_color = p.field;
    // egui frames a focused field and colours its selected text with one
    // stroke, so the fill has to be another colour for the text to be seen.
    style.visuals.selection.stroke = Stroke::new(1.0, p.accent);
    style.visuals.selection.bg_fill = p.accent_soft;
}

/// A single-line text field, `name` being its accessible name.
pub fn text_field(ui: &mut Ui, text: &mut String, name: &str, width: f32) -> Response {
    let edit = egui::TextEdit::singleline(text)
        .font(medium(15.0))
        .margin(Margin::symmetric(10, 0))
        .desired_width(width);
    field(ui, edit, name, width)
}

/// [`text_field`] with what the caller set of the editor itself, such as a
/// smaller font for a field of a row.
pub fn field(ui: &mut Ui, edit: egui::TextEdit<'_>, name: &str, width: f32) -> Response {
    ui.scope(|ui| {
        field_look(ui);
        let response = ui.add(
            edit.min_size(vec2(width, FIELD_HEIGHT))
                .align(egui::Align2::LEFT_CENTER),
        );
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, name));
        response
    })
    .inner
}

/// A select: the closed field with a chevron, and a menu of `items` under it.
/// `name` is its accessible name.
pub fn select(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    name: &str,
    current: &str,
    width: f32,
    items: impl FnOnce(&mut Ui),
) -> Response {
    select_closing(
        ui,
        id_salt,
        name,
        current,
        width,
        PopupCloseBehavior::CloseOnClick,
        items,
    )
}

/// Like [`select`], with the menu closing as `close` says. A list that holds
/// rows which open and fold other rows closes itself, with `Popup::close_all`.
pub fn select_closing(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    name: &str,
    current: &str,
    width: f32,
    close: PopupCloseBehavior,
    items: impl FnOnce(&mut Ui),
) -> Response {
    ui.scope(|ui| {
        field_look(ui);
        let text_ink = palette_of(ui).text;
        let response = egui::ComboBox::from_id_salt(id_salt)
            .width(width)
            .close_behavior(close)
            .selected_text(RichText::new(current).font(medium(15.0)))
            .icon(move |ui, rect, _, _| {
                icons::paint(ui, Icon::Down, rect.center(), 16.0, text_ink);
            })
            .show_ui(ui, |ui| {
                menu_body(ui);
                items(ui);
            })
            .response;
        response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, name));
        response
    })
    .inner
}
