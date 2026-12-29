//! The Ending Numbers dialog: the passes the ending over the selected bars is
//! played on.

use eframe::egui::{
    self, Key,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};
use otofu_session::{BarRange, read_ending_numbers};

use crate::{
    i18n::{Msg, tr},
    style::{self, Sheet, SheetText, text_field, well},
};

/// What the dialog holds while it is open. The numbers stay as typed, and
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
    Apply(Vec<u8>),
    Cancel,
}

impl Wanted {
    /// Starting from the numbers the ending has.
    pub fn new(range: BarRange, numbers: &[u8]) -> Self {
        let numbers: Vec<String> = numbers.iter().map(u8::to_string).collect();
        Self {
            range,
            text: numbers.join(", "),
            focused: false,
            composing: false,
        }
    }
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &egui::Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::EndingTitle),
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
        "otofu-ending",
        520.0,
        &text,
        &mut composing,
        |_| false,
        Option::is_some,
        |ui| {
            let width = ui.available_width();
            well(ui, width, "", |ui| {
                let name = tr(Msg::EndingTitle);
                let field = text_field(ui, &mut wanted.text, name, width - 28.0);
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
                // not close the dialog while the numbers cannot be read.
                if field.lost_focus()
                    && ui.input(|input| input.key_pressed(Key::Enter))
                    && read_ending_numbers(&wanted.text).is_none()
                {
                    field.request_focus();
                }
            });
            read_ending_numbers(&wanted.text)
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
