//! The Text dialog: words for a staff, and which of Finale's kinds they are.

use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};
use otofu_engrave::layout::Source;
use otofu_session::{StaffText, TextKind};

use crate::{
    i18n::{Msg, tr},
    style::{self, Sheet, SheetText, options, text_field, well},
};

/// What the dialog holds while it is open. Nothing reaches the app until OK.
pub struct Wanted {
    /// The selection when the dialog opened.
    pub sources: Vec<Source>,
    text: String,
    kind: TextKind,
    focused: bool,
    composing: bool,
}

/// How the dialog was answered. Blank words are sent too: they remove words
/// held alone.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Apply(StaffText),
    Cancel,
}

impl Wanted {
    pub fn new(sources: Vec<Source>, held: StaffText) -> Self {
        Self {
            sources,
            text: held.text,
            kind: held.kind,
            focused: false,
            composing: false,
        }
    }

    fn result(&self) -> StaffText {
        StaffText {
            text: self.text.clone(),
            kind: self.kind,
        }
    }
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &egui::Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::TextTitle),
        description: None,
        cancel: tr(Msg::TimeCancel),
        submit: tr(Msg::TimeOk),
    };
    let mut composing = wanted.composing;
    let Sheet {
        cancelled,
        submitted,
        ..
    } = style::sheet(ctx, "otofu-text", &text, &mut composing, |ui| {
        let across = ui.available_width();
        well(ui, across, "", |ui| {
            let name = tr(Msg::TextTitle);
            let field = text_field(ui, &mut wanted.text, name, across - 28.0);
            if !std::mem::replace(&mut wanted.focused, true) {
                field.request_focus();
                // Selected, so that typing replaces the words held.
                let mut state = TextEditState::load(ctx, field.id).unwrap_or_default();
                let end = CCursor::new(wanted.text.chars().count());
                state
                    .cursor
                    .set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
                state.store(ctx, field.id);
            }
        });
        options(
            ui,
            &mut wanted.kind,
            &[
                (TextKind::Expressive, tr(Msg::TextExpressive)),
                (TextKind::Technique, tr(Msg::TextTechnique)),
                (TextKind::TempoAlteration, tr(Msg::TextAlteration)),
            ],
        );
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
