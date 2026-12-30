//! The Tuplet dialog: how many notes go in the space of how many.

use eframe::egui::{
    self, Event,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};
use otofu_model::{Id, TupletRatio};
use otofu_session::EntryMode;

use super::new_score::clamp;
use crate::{
    i18n::{Msg, tr},
    style::{self, Sheet, SheetText, text_field, well},
};

/// What the dialog holds while it is open. The numbers stay as typed, and
/// nothing reaches the app until OK.
pub struct Wanted {
    /// The selection when the dialog opened.
    pub ids: Vec<Id>,
    /// The entry mode in force then, which says how room is made for a new
    /// tuplet.
    pub entering: Option<EntryMode>,
    /// The ratio of the tuplet the selection was in, which OK changes; `None`
    /// where OK makes one.
    pub had: Option<TupletRatio>,
    actual: String,
    normal: String,
    focused: bool,
    composing: bool,
}

/// How the dialog was answered.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Apply(TupletRatio),
    Cancel,
}

impl Wanted {
    /// Starting from the ratio `had`, or from a triplet.
    pub fn new(ids: Vec<Id>, entering: Option<EntryMode>, had: Option<TupletRatio>) -> Self {
        let first = had.unwrap_or(TupletRatio::new(3, 2));
        Self {
            ids,
            entering,
            had,
            actual: first.actual.to_string(),
            normal: first.normal.to_string(),
            focused: false,
            composing: false,
        }
    }

    fn result(&self) -> TupletRatio {
        let number = |text: &str| clamp(text, 2.0, 16.0) as u16;
        TupletRatio::new(number(&self.actual), number(&self.normal))
    }
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &egui::Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::TupletTitle),
        description: None,
        cancel: tr(Msg::TimeCancel),
        submit: tr(Msg::TimeOk),
    };
    // Alt+9, which opens this, can type a character too ("ª" on a Mac, the
    // digit elsewhere), and held it repeats it. Neither is meant for a field.
    ctx.input_mut(|input| {
        let alt = input
            .events
            .iter()
            .any(|event| matches!(event, Event::Key { modifiers, .. } if modifiers.alt));
        if alt {
            input
                .events
                .retain(|event| !matches!(event, Event::Text(_)));
        }
    });
    let mut composing = wanted.composing;
    let Sheet {
        cancelled,
        submitted,
        ..
    } = style::sheet(ctx, "otofu-tuplet", &text, &mut composing, |ui| {
        let column = (ui.available_width() - 8.0) / 2.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            well(ui, column, tr(Msg::TupletActual), |ui| {
                let name = tr(Msg::TupletActual);
                let actual = text_field(ui, &mut wanted.actual, name, column - 28.0);
                if !std::mem::replace(&mut wanted.focused, true) {
                    actual.request_focus();
                    // Selected, so that a number typed on opening replaces it.
                    let mut state = TextEditState::load(ctx, actual.id).unwrap_or_default();
                    let all = CCursorRange::two(CCursor::new(0), CCursor::new(wanted.actual.len()));
                    state.cursor.set_char_range(Some(all));
                    state.store(ctx, actual.id);
                }
            });
            well(ui, column, tr(Msg::TupletNormal), |ui| {
                let name = tr(Msg::TupletNormal);
                text_field(ui, &mut wanted.normal, name, column - 28.0);
            });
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
