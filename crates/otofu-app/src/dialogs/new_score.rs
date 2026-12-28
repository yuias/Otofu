//! The New Score dialog: what to write for, in which key and time, how many
//! bars, and on which paper.

use eframe::egui::{
    self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
    accesskit::Role, epaint::CubicBezierShape, pos2, vec2,
};
use otofu_drawlist::PageSize;
use otofu_model::{Instrument, NameLanguage};
use otofu_session::NewDocument;

use crate::{
    i18n::{Locale, Msg, tr},
    style::{
        self, MenuItem, Sheet, SheetText, menu_item, on_hover_tip, palette_of, select, text_field,
        well,
    },
};

/// The papers worth offering, in millimetres upright.
pub const PAPERS: [(&str, f32, f32); 5] = [
    ("A4", 210.0, 297.0),
    ("A5", 148.0, 210.0),
    ("JIS B4", 257.0, 364.0),
    ("JIS B5", 182.0, 257.0),
    ("Letter", 215.9, 279.4),
];

/// The instruments, with how many staves each draws.
const INSTRUMENTS: [(Instrument, Msg, usize); 3] = [
    (Instrument::Piano, Msg::InstrumentPiano, 2),
    (Instrument::TrebleStaff, Msg::InstrumentTreble, 1),
    (Instrument::BassStaff, Msg::InstrumentBass, 1),
];

/// The key signatures by how many sharps they carry, flats counting negative.
pub const KEYS: [(i8, Msg); 15] = [
    (-7, Msg::KeyFlats7),
    (-6, Msg::KeyFlats6),
    (-5, Msg::KeyFlats5),
    (-4, Msg::KeyFlats4),
    (-3, Msg::KeyFlats3),
    (-2, Msg::KeyFlats2),
    (-1, Msg::KeyFlats1),
    (0, Msg::KeyNone),
    (1, Msg::KeySharps1),
    (2, Msg::KeySharps2),
    (3, Msg::KeySharps3),
    (4, Msg::KeySharps4),
    (5, Msg::KeySharps5),
    (6, Msg::KeySharps6),
    (7, Msg::KeySharps7),
];

/// What the dialog holds while it is open. The numbers stay as typed so that
/// the two halves of a time signature can be edited one at a time, and
/// nothing reaches the app until Create.
pub struct Wanted {
    pub instrument: Instrument,
    pub fifths: i8,
    pub beats: String,
    pub unit: String,
    pub measures: String,
    /// An index into [`PAPERS`].
    pub paper: usize,
    pub landscape: bool,
    composing: bool,
}

impl Default for Wanted {
    fn default() -> Self {
        Self {
            instrument: Instrument::Piano,
            fifths: 0,
            beats: "4".to_owned(),
            unit: "4".to_owned(),
            measures: "8".to_owned(),
            paper: 0,
            landscape: false,
            composing: false,
        }
    }
}

/// A typed number kept within `least..=most`: rounded, and the least where it
/// is not a number.
pub(crate) fn clamp(text: &str, least: f64, most: f64) -> f64 {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
        .map_or(least, |number| number.round().clamp(least, most))
}

/// The language names are put into a new score in: that of the interface.
pub(crate) fn interface_names() -> NameLanguage {
    match Locale::current() {
        Locale::En => NameLanguage::English,
        Locale::Ja => NameLanguage::Japanese,
    }
}

impl Wanted {
    /// The score these choices ask for.
    pub fn settings(&self) -> NewDocument {
        let (_, width, height) = PAPERS[self.paper];
        let page = PageSize::new(width, height);
        NewDocument {
            instruments: vec![self.instrument],
            names: interface_names(),
            fifths: self.fifths,
            time: (
                clamp(&self.beats, 1.0, 32.0) as u8,
                clamp(&self.unit, 1.0, 64.0) as u8,
            ),
            measures: clamp(&self.measures, 1.0, 999.0) as u32,
            page: if self.landscape {
                page.landscape()
            } else {
                page
            },
        }
    }
}

/// How the dialog was answered.
#[derive(Debug)]
pub enum Outcome {
    Create(NewDocument),
    Cancel,
}

pub fn key_name(fifths: i8) -> &'static str {
    KEYS.iter()
        .find(|(candidate, _)| *candidate == fifths)
        .map_or("", |(_, name)| tr(*name))
}

/// A small staff drawing on the 56 x 34 grid of the web's, with its brace.
fn paint_staves(ui: &Ui, origin: Pos2, staves: usize, ink: Color32) {
    let painter = ui.painter();
    let at = |x: f32, y: f32| origin + vec2(x, y);
    for staff in 0..staves {
        let top = if staves == 2 { 3.0 } else { 10.0 } + staff as f32 * 18.0;
        for line in 0..5 {
            let y = top + line as f32 * 3.0;
            painter.line_segment([at(6.0, y), at(54.0, y)], Stroke::new(0.8, ink));
        }
    }
    if staves == 2 {
        for points in [
            [(4.0, 3.0), (1.0, 9.0), (5.0, 12.0), (2.0, 17.0)],
            [(2.0, 17.0), (5.0, 22.0), (1.0, 25.0), (4.0, 31.0)],
        ] {
            painter.add(CubicBezierShape::from_points_stroke(
                points.map(|(x, y)| at(x, y)),
                false,
                Color32::TRANSPARENT,
                Stroke::new(1.2, ink),
            ));
        }
    }
}

/// One orientation button: the paper drawn upright or on its side.
fn turn(ui: &mut Ui, wanted: &mut Wanted, landscape: bool) {
    let p = palette_of(ui);
    let name = tr(if landscape {
        Msg::NewLandscape
    } else {
        Msg::NewPortrait
    });
    let chosen = wanted.landscape == landscape;
    let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, name));
    if chosen {
        ui.painter().rect_filled(rect, 10, p.accent_soft);
    }
    // The web's icon, 8 x 13 or 13 x 8 on a 20-unit grid drawn 16 points wide.
    let size = if landscape {
        vec2(13.0, 8.0)
    } else {
        vec2(8.0, 13.0)
    } * 0.8;
    ui.painter().rect_stroke(
        Rect::from_center_size(rect.center(), size),
        CornerRadius::same(1),
        Stroke::new(1.2, if chosen { p.accent_strong } else { p.muted }),
        StrokeKind::Middle,
    );
    if on_hover_tip(response, name, &[]).clicked() {
        wanted.landscape = landscape;
    }
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &egui::Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::NewTitle),
        description: Some(tr(Msg::NewDescription)),
        cancel: tr(Msg::NewCancel),
        submit: tr(Msg::NewCreate),
    };
    let mut composing = wanted.composing;
    let Sheet {
        cancelled,
        submitted,
        ..
    } = style::sheet(ctx, "otofu-new-score", &text, &mut composing, |ui| {
        let p = palette_of(ui);
        let across = ui.available_width();

        let card = (across - 16.0) / 3.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (instrument, name, staves) in INSTRUMENTS {
                let name = tr(name);
                let chosen = wanted.instrument == instrument;
                let (rect, response) = ui.allocate_exact_size(vec2(card, 79.0), Sense::click());
                response
                    .widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, name));
                let painter = ui.painter();
                let ink = if chosen { p.text } else { p.muted };
                painter.rect_filled(rect, 14, if chosen { p.accent_soft } else { p.well });
                if chosen {
                    painter.rect_stroke(rect, 14, Stroke::new(1.5, p.accent), StrokeKind::Inside);
                }
                paint_staves(
                    ui,
                    pos2(rect.center().x - 28.0, rect.top() + 12.0),
                    staves,
                    ink,
                );
                painter.text(
                    pos2(rect.center().x, rect.bottom() - 10.0),
                    egui::Align2::CENTER_BOTTOM,
                    name,
                    if chosen {
                        style::medium(12.0)
                    } else {
                        style::regular(12.0)
                    },
                    ink,
                );
                if response.clicked() {
                    wanted.instrument = instrument;
                }
            }
        });

        let column = (across - 8.0) / 2.0;
        let inner = column - 28.0;
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            well(ui, column, tr(Msg::NewKey), |ui| {
                select(
                    ui,
                    "new-key",
                    tr(Msg::NewKey),
                    key_name(wanted.fifths),
                    inner,
                    |ui| {
                        for (fifths, name) in KEYS {
                            let row = MenuItem {
                                label: tr(name),
                                checked: wanted.fifths == fifths,
                                ..MenuItem::default()
                            };
                            if menu_item(ui, &row).clicked() {
                                wanted.fifths = fifths;
                                ui.close();
                            }
                        }
                    },
                );
            });
            well(ui, column, tr(Msg::NewTime), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let field = (inner - 12.0 - 7.0) / 2.0;
                    text_field(ui, &mut wanted.beats, tr(Msg::NewBeats), field);
                    ui.label(RichText::new("/").color(p.muted));
                    text_field(ui, &mut wanted.unit, tr(Msg::NewUnit), field);
                });
            });
        });
        // The row's own gap to the buttons is the dialog's.
        ui.spacing_mut().item_spacing.y = 16.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            well(ui, column, tr(Msg::NewMeasures), |ui| {
                text_field(ui, &mut wanted.measures, tr(Msg::NewMeasures), inner);
            });
            well(ui, column, tr(Msg::NewPaper), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    select(
                        ui,
                        "new-paper",
                        tr(Msg::NewPaper),
                        PAPERS[wanted.paper].0,
                        inner - 6.0 - 66.0 - 6.0,
                        |ui| {
                            for (index, (name, ..)) in PAPERS.iter().enumerate() {
                                let row = MenuItem {
                                    label: name,
                                    checked: wanted.paper == index,
                                    ..MenuItem::default()
                                };
                                if menu_item(ui, &row).clicked() {
                                    wanted.paper = index;
                                    ui.close();
                                }
                            }
                        },
                    );
                    ui.spacing_mut().item_spacing.x = 2.0;
                    turn(ui, wanted, false);
                    turn(ui, wanted, true);
                });
            });
        });
    });
    wanted.composing = composing;
    if cancelled {
        Some(Outcome::Cancel)
    } else if submitted {
        Some(Outcome::Create(wanted.settings()))
    } else {
        None
    }
}
