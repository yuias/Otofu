//! The Custom Key dialog: the signs of a key signature of the composer's own,
//! typed for the selected bars.

use eframe::egui::{
    self, Key,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};
use otofu_model::Key as Signature;
use otofu_session::BarRange;

use crate::{
    i18n::{Msg, tr},
    style::{self, Sheet, SheetText, well},
};

/// What the dialog holds while it is open. The signs stay as typed, and
/// nothing reaches the app until OK.
pub struct Wanted {
    /// The bars selected when the dialog opened.
    pub range: BarRange,
    text: String,
    focused: bool,
    composing: bool,
}

/// How the dialog was answered.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Apply(Signature),
    Cancel,
}

impl Wanted {
    /// Starting from the signs in force.
    pub fn new(range: BarRange, signs: String) -> Self {
        Self {
            range,
            text: signs,
            focused: false,
            composing: false,
        }
    }
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &egui::Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::CustomKeyTitle),
        description: None,
        cancel: tr(Msg::TimeCancel),
        submit: tr(Msg::TimeOk),
    };
    let mut composing = wanted.composing;
    let Sheet {
        inner,
        cancelled,
        submitted,
        ..
    } = style::sheet_sized(
        ctx,
        "otofu-key",
        520.0,
        &text,
        &mut composing,
        |_| false,
        Option::is_some,
        |ui| {
            let width = ui.available_width();
            well(ui, width, "", |ui| {
                let name = tr(Msg::CustomKeyTitle);
                let edit = egui::TextEdit::singleline(&mut wanted.text)
                    .hint_text("Bb F#")
                    .font(style::medium(15.0))
                    .margin(egui::Margin::symmetric(10, 0))
                    .desired_width(width - 28.0);
                let field = style::field(ui, edit, name, width - 28.0);
                if !std::mem::replace(&mut wanted.focused, true) {
                    field.request_focus();
                    // Selected, so that what is typed on opening replaces it.
                    let mut state = TextEditState::load(ctx, field.id).unwrap_or_default();
                    let end = CCursor::new(wanted.text.chars().count());
                    let all = CCursorRange::two(CCursor::new(0), end);
                    state.cursor.set_char_range(Some(all));
                    state.store(ctx, field.id);
                }
                // A single-line field gives up the focus on Enter, which does
                // not close the dialog while the signs cannot be read.
                if field.lost_focus()
                    && ui.input(|input| input.key_pressed(Key::Enter))
                    && Signature::read(&wanted.text).is_none()
                {
                    field.request_focus();
                }
            });
            Signature::read(&wanted.text)
        },
    );
    wanted.composing = composing;
    if cancelled {
        Some(Outcome::Cancel)
    } else if submitted {
        inner.map(Outcome::Apply)
    } else {
        None
    }
}
