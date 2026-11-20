//! The File Info dialog: the score's title block, every credit at once.

use eframe::egui;
use otofu_model::ScoreInfo;

use crate::{
    i18n::{Msg, tr},
    style::{self, Sheet, SheetText, text_field, well},
};

/// What the dialog holds while it is open: the title block it was opened on,
/// read fresh each time so that an edit cancelled once never lingers, and the
/// text of each credit.
pub struct Wanted {
    from: ScoreInfo,
    /// Title, subtitle, composer, arranger, lyricist, copyright.
    pub fields: [String; 6],
    composing: bool,
    /// Whether the title has been given the focus, which it takes on opening.
    focused: bool,
}

/// How the dialog was answered. A title block left as it was applies nothing,
/// so that there is no step to undo.
#[derive(Debug)]
pub enum Outcome {
    Apply(ScoreInfo),
    Close,
}

fn credits(info: &ScoreInfo) -> [&Option<String>; 6] {
    [
        &info.title,
        &info.subtitle,
        &info.composer,
        &info.arranger,
        &info.lyricist,
        &info.copyright,
    ]
}

impl Wanted {
    pub fn new(info: &ScoreInfo) -> Self {
        Self {
            from: info.clone(),
            fields: credits(info).map(|credit| credit.clone().unwrap_or_default()),
            composing: false,
            focused: false,
        }
    }

    /// The title block these fields make, a blank credit being none.
    pub fn result(&self) -> ScoreInfo {
        let [title, subtitle, composer, arranger, lyricist, copyright] =
            self.fields.each_ref().map(|text| {
                let trimmed = text.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            });
        ScoreInfo {
            id: self.from.id,
            title,
            subtitle,
            composer,
            arranger,
            lyricist,
            copyright,
        }
    }
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &egui::Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::InfoTitleHeading),
        description: None,
        cancel: tr(Msg::InfoCancel),
        submit: tr(Msg::InfoOk),
    };
    let names = [
        Msg::InfoTitle,
        Msg::InfoSubtitle,
        Msg::InfoComposer,
        Msg::InfoArranger,
        Msg::InfoLyricist,
        Msg::InfoCopyright,
    ];
    let mut composing = wanted.composing;
    let Sheet {
        cancelled,
        submitted,
        ..
    } = style::sheet(ctx, "otofu-file-info", &text, &mut composing, |ui| {
        let column = (ui.available_width() - 8.0) / 2.0;
        ui.spacing_mut().item_spacing.y = 8.0;
        let mut fields = wanted.fields.iter_mut().zip(names);
        let mut focus = !wanted.focused;
        for row in 0..3 {
            // The last row's gap to the buttons is the dialog's.
            if row == 2 {
                ui.spacing_mut().item_spacing.y = 16.0;
            }
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (field, name) in fields.by_ref().take(2) {
                    well(ui, column, tr(name), |ui| {
                        let response = text_field(ui, field, tr(name), column - 28.0);
                        if std::mem::take(&mut focus) {
                            response.request_focus();
                        }
                    });
                }
            });
        }
    });
    wanted.composing = composing;
    wanted.focused = true;
    if cancelled {
        Some(Outcome::Close)
    } else if submitted {
        let next = wanted.result();
        Some(if credits(&next) == credits(&wanted.from) {
            Outcome::Close
        } else {
            Outcome::Apply(next)
        })
    } else {
        None
    }
}
