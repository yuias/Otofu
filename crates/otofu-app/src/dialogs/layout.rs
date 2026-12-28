//! The Page Layout dialog: paper, orientation, margins and staff size of the
//! view shown.

use eframe::egui::{self, RichText};
use otofu_drawlist::PageSize;
use otofu_engrave::{EngraveOptions, Margins};

use super::new_score::PAPERS;
use crate::{
    i18n::{Msg, tr, trf},
    style::{
        self, MenuItem, Sheet, SheetText, keep_enter, menu_item, options, palette_of, select, sm,
        text_field, well,
    },
};

/// How far a page's sides may be from a paper's and still read as that paper.
const PAPER_TOLERANCE_MM: f32 = 0.5;

/// Top, right, bottom and left margin, then the staff space.
const FIELDS: usize = 5;
const TOP: usize = 0;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;
const LEFT: usize = 3;
const STAFF: usize = 4;

/// What the dialog holds while it is open: the settings it was opened on,
/// read fresh each time so that an edit cancelled once never lingers, and the
/// choices and typed numbers laid over them.
pub struct Wanted {
    from: EngraveOptions,
    /// An index into [`PAPERS`], or `None` to keep a page size that is none of
    /// them.
    paper: Option<usize>,
    landscape: bool,
    /// What each number field holds as typed.
    typed: [String; FIELDS],
    /// What each held when the dialog opened, to tell a field left alone from
    /// one changed.
    shown: [String; FIELDS],
    /// The view the settings belong to.
    label: String,
    composing: bool,
}

/// How the dialog was answered. Settings left as they were apply nothing, so
/// that there is no step to undo.
// One answer is made per opening, so a box would only add a hop for callers.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Apply(EngraveOptions),
    Cancel,
}

/// The paper whose sides the page's are, either way round.
fn paper_of(size: PageSize) -> Option<usize> {
    let near = |a: f32, b: f32| (a - b).abs() <= PAPER_TOLERANCE_MM;
    PAPERS.iter().position(|&(_, width, height)| {
        (near(size.width_mm, width) && near(size.height_mm, height))
            || (near(size.width_mm, height) && near(size.height_mm, width))
    })
}

fn is_landscape(size: PageSize) -> bool {
    size.width_mm > size.height_mm
}

/// A number to two decimals with trailing zeros dropped.
fn shown(number: f32) -> String {
    ((f64::from(number) * 100.0).round() / 100.0).to_string()
}

impl Wanted {
    pub fn new(options: &EngraveOptions, label: String) -> Self {
        let Margins {
            top,
            right,
            bottom,
            left,
        } = options.page.margins;
        let texts = [top, right, bottom, left, options.staff.space_mm].map(shown);
        Self {
            from: options.clone(),
            paper: paper_of(options.page.size),
            landscape: is_landscape(options.page.size),
            typed: texts.clone(),
            shown: texts,
            label,
            composing: false,
        }
    }

    /// A field's number within `least..=most`. A field left alone keeps its
    /// exact previous value, and so does one that is not a number.
    fn number(&self, field: usize, previous: f32, least: f64, most: f64) -> f32 {
        let text = self.typed[field].trim();
        if self.typed[field] == self.shown[field] {
            return previous;
        }
        text.parse::<f64>()
            .ok()
            .filter(|number| number.is_finite())
            .map_or(previous, |number| number.clamp(least, most) as f32)
    }

    /// The settings OK sends.
    pub fn result(&self) -> EngraveOptions {
        let mut result = self.from.clone();
        let page = &mut result.page;
        let before = page.margins;
        page.margins = Margins {
            top: self.number(TOP, before.top, 0.0, 50.0),
            right: self.number(RIGHT, before.right, 0.0, 50.0),
            bottom: self.number(BOTTOM, before.bottom, 0.0, 50.0),
            left: self.number(LEFT, before.left, 0.0, 50.0),
        };
        // A mirrored left margin would no longer match the one just typed.
        if page.margins.left != before.left || page.margins.right != before.right {
            page.even_left = None;
        }
        // Left alone, the size goes back exactly, not as a paper's rounded one.
        if self.paper != paper_of(page.size) || self.landscape != is_landscape(page.size) {
            let (short, long) = match self.paper {
                Some(index) => (PAPERS[index].1, PAPERS[index].2),
                None => (
                    page.size.width_mm.min(page.size.height_mm),
                    page.size.width_mm.max(page.size.height_mm),
                ),
            };
            page.size = if self.landscape {
                PageSize::new(long, short)
            } else {
                PageSize::new(short, long)
            };
        }
        result.staff.space_mm = self.number(STAFF, self.from.staff.space_mm, 0.5, 4.0);
        result
    }
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &egui::Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::LayoutTitle),
        description: Some(&wanted.label),
        cancel: tr(Msg::LayoutCancel),
        submit: tr(Msg::LayoutOk),
    };
    // The page's own size is listed first when it is none of the papers.
    let custom = paper_of(wanted.from.page.size).is_none().then(|| {
        let size = wanted.from.page.size;
        trf(
            Msg::LayoutPaperCustom,
            &[
                ("width", &shown(size.width_mm)),
                ("height", &shown(size.height_mm)),
            ],
        )
    });
    let mut composing = wanted.composing;
    let Sheet {
        cancelled,
        submitted,
        ..
    } = style::sheet(ctx, "otofu-layout", &text, &mut composing, |ui| {
        let p = palette_of(ui);
        let across = ui.available_width();
        let inner = across - 28.0;
        ui.spacing_mut().item_spacing.y = 8.0;

        well(ui, across, tr(Msg::LayoutPaper), |ui| {
            let current = match wanted.paper {
                Some(index) => PAPERS[index].0,
                None => custom.as_deref().unwrap_or_default(),
            };
            let response = select(
                ui,
                "layout-paper",
                tr(Msg::LayoutPaper),
                current,
                inner,
                |ui| {
                    if let Some(name) = &custom {
                        let row = MenuItem {
                            label: name,
                            checked: wanted.paper.is_none(),
                            ..MenuItem::default()
                        };
                        if menu_item(ui, &row).clicked() {
                            wanted.paper = None;
                            ui.close();
                        }
                    }
                    for (index, (name, ..)) in PAPERS.iter().enumerate() {
                        let row = MenuItem {
                            label: name,
                            checked: wanted.paper == Some(index),
                            ..MenuItem::default()
                        };
                        if menu_item(ui, &row).clicked() {
                            wanted.paper = Some(index);
                            ui.close();
                        }
                    }
                },
            );
            keep_enter(ui, &response);
            options(
                ui,
                &mut wanted.landscape,
                &[
                    (false, tr(Msg::LayoutPortrait)),
                    (true, tr(Msg::LayoutLandscape)),
                ],
            );
        });

        well(ui, across, tr(Msg::LayoutMargins), |ui| {
            let sides = [
                (TOP, Msg::LayoutTop),
                (RIGHT, Msg::LayoutRight),
                (BOTTOM, Msg::LayoutBottom),
                (LEFT, Msg::LayoutLeft),
            ];
            let gap = 8.0;
            let field = (inner - gap * 3.0) / 4.0;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (index, name) in sides {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.label(RichText::new(tr(name)).text_style(sm()).color(p.muted));
                        text_field(ui, &mut wanted.typed[index], tr(name), field);
                    });
                }
            });
        });

        // The row's own gap to the buttons is the dialog's.
        ui.spacing_mut().item_spacing.y = 16.0;
        well(ui, across, tr(Msg::LayoutStaff), |ui| {
            text_field(ui, &mut wanted.typed[STAFF], tr(Msg::LayoutStaff), inner);
        });
    });
    wanted.composing = composing;
    if cancelled {
        Some(Outcome::Cancel)
    } else if submitted {
        Some(Outcome::Apply(wanted.result()))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options_on(width: f32, height: f32) -> EngraveOptions {
        let mut options = EngraveOptions::default();
        options.page.size = PageSize::new(width, height);
        options
    }

    fn letter() -> usize {
        PAPERS
            .iter()
            .position(|(name, ..)| *name == "Letter")
            .unwrap()
    }

    #[test]
    fn a_page_reads_as_its_paper_either_way_round() {
        let landscape = Wanted::new(&options_on(279.4, 215.9), String::new());
        assert_eq!(landscape.paper, Some(letter()));
        assert!(landscape.landscape);

        // Within the tolerance, and turned the other way.
        let near = Wanted::new(&options_on(210.4, 296.6), String::new());
        assert_eq!(near.paper, Some(0));
        assert!(!near.landscape);

        let custom = Wanted::new(&options_on(200.0, 300.0), String::new());
        assert_eq!(custom.paper, None);
        assert!(!custom.landscape);
    }

    #[test]
    fn typed_numbers_are_clamped_and_untouched_text_keeps_the_exact_value() {
        let mut options = EngraveOptions::default();
        options.page.margins = Margins {
            top: 12.3456,
            right: 15.0,
            bottom: 20.0,
            left: 25.0,
        };
        options.staff.space_mm = 1.7654;
        let mut wanted = Wanted::new(&options, String::new());
        // Shown to two decimals, but left alone it goes back exactly.
        assert_eq!(wanted.typed[TOP], "12.35");
        assert_eq!(wanted.result(), options);

        wanted.typed[TOP] = "99".to_owned();
        wanted.typed[RIGHT] = "-3".to_owned();
        wanted.typed[BOTTOM] = "abc".to_owned();
        wanted.typed[LEFT] = " ".to_owned();
        wanted.typed[STAFF] = "9".to_owned();
        let result = wanted.result();
        assert_eq!(result.page.margins.top, 50.0);
        assert_eq!(result.page.margins.right, 0.0);
        assert_eq!(result.page.margins.bottom, 20.0);
        assert_eq!(result.page.margins.left, 25.0);
        assert_eq!(result.staff.space_mm, 4.0);

        wanted.typed[STAFF] = "0.1".to_owned();
        assert_eq!(wanted.result().staff.space_mm, 0.5);
        wanted.typed[STAFF] = " 2.5 ".to_owned();
        assert_eq!(wanted.result().staff.space_mm, 2.5);
        wanted.typed[STAFF] = "inf".to_owned();
        assert_eq!(wanted.result().staff.space_mm, 1.7654);
    }

    #[test]
    fn changing_a_side_margin_drops_the_mirrored_one() {
        let mut options = EngraveOptions::default();
        options.page.even_left = Some(25.0);
        let mut wanted = Wanted::new(&options, String::new());

        // Top and bottom, paper and orientation do not touch the mirror.
        wanted.typed[TOP] = "10".to_owned();
        wanted.typed[BOTTOM] = "30".to_owned();
        wanted.paper = Some(letter());
        wanted.landscape = true;
        assert_eq!(wanted.result().page.even_left, Some(25.0));

        // A side typed as the value it already had is no change.
        wanted.typed[LEFT] = "15.0".to_owned();
        assert_eq!(wanted.result().page.even_left, Some(25.0));

        wanted.typed[LEFT] = "16".to_owned();
        assert_eq!(wanted.result().page.even_left, None);

        wanted.typed[LEFT] = wanted.shown[LEFT].clone();
        wanted.typed[RIGHT] = "16".to_owned();
        assert_eq!(wanted.result().page.even_left, None);
    }

    #[test]
    fn turning_the_page_swaps_its_sides() {
        let mut wanted = Wanted::new(&EngraveOptions::default(), String::new());
        assert_eq!(wanted.result().page.size, PageSize::A4);

        wanted.landscape = true;
        assert_eq!(wanted.result().page.size, PageSize::new(297.0, 210.0));

        wanted.paper = Some(letter());
        assert_eq!(wanted.result().page.size, PageSize::new(279.4, 215.9));

        let mut custom = Wanted::new(&options_on(200.0, 300.0), String::new());
        custom.landscape = true;
        assert_eq!(custom.result().page.size, PageSize::new(300.0, 200.0));
        custom.landscape = false;
        assert_eq!(custom.result().page.size, PageSize::new(200.0, 300.0));

        // A paper chosen over a custom size turns it to that paper.
        custom.paper = Some(0);
        assert_eq!(custom.result().page.size, PageSize::A4);
    }
}
