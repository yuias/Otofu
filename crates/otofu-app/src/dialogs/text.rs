//! The Text dialog: words for a staff or a dynamic typed out, and which of
//! Finale's kinds they are.

use eframe::egui::{
    self, Event, Key,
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
    /// Whether the key that opened the dialog is still down.
    key_down: bool,
}

/// Drops what `opener` types while it is still down from opening a field,
/// since held it repeats into the field, over the words selected there.
/// `opening` is set in the field's first frame, which still holds the press
/// that asked for it.
pub(crate) fn drop_opening_key(ctx: &egui::Context, opener: Key, down: &mut bool, opening: bool) {
    ctx.input_mut(|input| {
        // The text of a press is the event right after it.
        let mut typing = false;
        input.events.retain(|event| match event {
            Event::Key {
                key,
                physical_key,
                pressed,
                repeat,
                ..
            } => {
                typing = false;
                if physical_key.unwrap_or(*key) == opener {
                    if !*pressed {
                        *down = false;
                    } else if opening && !*repeat {
                        *down = true;
                    }
                    typing = *down && *pressed;
                }
                true
            }
            // The release goes to the other window.
            Event::WindowFocused(false) => {
                *down = false;
                true
            }
            Event::Text(_) => !std::mem::take(&mut typing),
            _ => true,
        });
    });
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
            key_down: false,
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
    drop_opening_key(ctx, Key::X, &mut wanted.key_down, !wanted.focused);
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
                (TextKind::Dynamic, tr(Msg::TextDynamic)),
            ],
        );
    });
    wanted.composing = composing;
    // An input method would take the repeats as a composition, and the release
    // with them, so it stays off until the key is up.
    if wanted.key_down {
        ctx.output_mut(|output| output.ime = None);
    }
    if cancelled {
        Some(Outcome::Cancel)
    } else if submitted {
        Some(Outcome::Apply(wanted.result()))
    } else {
        None
    }
}
