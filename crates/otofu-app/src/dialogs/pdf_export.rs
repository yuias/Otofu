//! The Export PDF dialog: the colours, bleed and crop marks of a print job.

use eframe::egui;

use crate::{
    i18n::{Msg, tr},
    prefs::PdfExport,
    style::{self, Sheet, SheetText, checkbox, options, text_field, well},
};

/// What the dialog holds while it is open. The bleed stays as typed, and
/// nothing reaches the app until Export.
pub struct Wanted {
    for_screen: bool,
    bleed: String,
    crop_marks: bool,
    composing: bool,
}

/// How the dialog was answered.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Export(PdfExport),
    Cancel,
}

/// A typed bleed in millimetres: a finite number kept within `0..=10`, so
/// that a typo cannot add a metre of paper, and 0 where it is not a number.
fn bleed(text: &str) -> f32 {
    text.trim()
        .parse::<f32>()
        .ok()
        .filter(|number| number.is_finite())
        .map_or(0.0, |number| number.clamp(0.0, 10.0))
}

impl Wanted {
    pub fn new(stored: &PdfExport) -> Self {
        Self {
            for_screen: stored.for_screen,
            bleed: stored.bleed_mm.to_string(),
            crop_marks: stored.crop_marks,
            composing: false,
        }
    }

    fn result(&self) -> PdfExport {
        PdfExport {
            for_screen: self.for_screen,
            bleed_mm: bleed(&self.bleed),
            crop_marks: self.crop_marks,
        }
    }
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &egui::Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::PdfTitle),
        description: None,
        cancel: tr(Msg::PdfCancel),
        submit: tr(Msg::PdfExport),
    };
    let mut composing = wanted.composing;
    let Sheet {
        cancelled,
        submitted,
        ..
    } = style::sheet(ctx, "otofu-pdf-export", &text, &mut composing, |ui| {
        let across = ui.available_width();
        options(
            ui,
            &mut wanted.for_screen,
            &[(false, tr(Msg::PdfForPrint)), (true, tr(Msg::PdfForScreen))],
        );
        well(ui, across, tr(Msg::PdfBleed), |ui| {
            text_field(ui, &mut wanted.bleed, tr(Msg::PdfBleed), across - 28.0);
        });
        well(ui, across, "", |ui| {
            checkbox(ui, &mut wanted.crop_marks, tr(Msg::PdfCropMarks));
        });
    });
    wanted.composing = composing;
    if cancelled {
        Some(Outcome::Cancel)
    } else if submitted {
        Some(Outcome::Export(wanted.result()))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bleed_is_read_once_and_clamped() {
        assert_eq!(bleed("3"), 3.0);
        assert_eq!(bleed(" 3.5 "), 3.5);
        assert_eq!(bleed("-1"), 0.0);
        assert_eq!(bleed("99"), 10.0);
        assert_eq!(bleed("x"), 0.0);
        assert_eq!(bleed(""), 0.0);
        assert_eq!(bleed("NaN"), 0.0);
        assert_eq!(bleed("inf"), 0.0);
    }
}
