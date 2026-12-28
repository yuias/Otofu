//! The Tempo Mark dialog: tempo words, and a metronome mark's note value and
//! rate.

use eframe::egui::{
    self, RichText,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};
use otofu_engrave::layout::Source;
use otofu_model::{Duration, NoteValue};
use otofu_session::TempoText;

use super::text::drop_opening_key;
use crate::{
    i18n::{Msg, tr},
    status::duration_name,
    style::{
        self, MenuItem, Sheet, SheetText, checkbox, keep_enter, menu_item, palette_of, select,
        text_field, well,
    },
};

/// The note values offered, each with its dots.
const BEATS: [(NoteValue, u8); 8] = [
    (NoteValue::Whole, 0),
    (NoteValue::Half, 1),
    (NoteValue::Half, 0),
    (NoteValue::Quarter, 1),
    (NoteValue::Quarter, 0),
    (NoteValue::Eighth, 1),
    (NoteValue::Eighth, 0),
    (NoteValue::Sixteenth, 0),
];

/// What the dialog holds while it is open. Nothing reaches the app until OK.
pub struct Wanted {
    /// The selection when the dialog opened.
    pub sources: Vec<Source>,
    text: String,
    beat: (NoteValue, u8),
    /// The value the dialog opened with, which stays on offer where [`BEATS`]
    /// lacks it.
    opened: (NoteValue, u8),
    per_minute: String,
    parentheses: bool,
    focused: bool,
    composing: bool,
    /// Whether the key that opened the dialog is still down.
    key_down: bool,
}

/// How the dialog was answered. An emptied half is sent too: it removes that
/// half.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Apply(TempoText),
    Cancel,
}

impl Wanted {
    pub fn new(sources: Vec<Source>, held: TempoText) -> Self {
        Self {
            sources,
            text: held.text,
            beat: (held.beat, held.dots),
            opened: (held.beat, held.dots),
            per_minute: held.per_minute,
            parentheses: held.parentheses,
            focused: false,
            composing: false,
            key_down: false,
        }
    }

    fn result(&self) -> TempoText {
        TempoText {
            text: self.text.clone(),
            beat: self.beat.0,
            dots: self.beat.1,
            per_minute: self.per_minute.clone(),
            parentheses: self.parentheses,
        }
    }
}

fn beat_name((value, dots): (NoteValue, u8)) -> String {
    duration_name(Duration::Written {
        value,
        dots,
        tuplet: None,
    })
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &egui::Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::TempoTitle),
        description: None,
        cancel: tr(Msg::TimeCancel),
        submit: tr(Msg::TimeOk),
    };
    drop_opening_key(ctx, egui::Key::X, &mut wanted.key_down, !wanted.focused);
    let mut composing = wanted.composing;
    let Sheet {
        cancelled,
        submitted,
        ..
    } = style::sheet(ctx, "otofu-tempo", &text, &mut composing, |ui| {
        let across = ui.available_width();
        well(ui, across, "", |ui| {
            let p = palette_of(ui);
            ui.spacing_mut().item_spacing.y = 8.0;
            let name = tr(Msg::TextTitle);
            let field = text_field(ui, &mut wanted.text, name, across - 28.0);
            if !std::mem::replace(&mut wanted.focused, true) {
                field.request_focus();
                // Selected, so that typing replaces the words there.
                let mut state = TextEditState::load(ctx, field.id).unwrap_or_default();
                let end = CCursor::new(wanted.text.chars().count());
                state
                    .cursor
                    .set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
                state.store(ctx, field.id);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let half = (across - 28.0 - 12.0 - 7.0) / 2.0;
                let response = select(
                    ui,
                    "tempo-beat",
                    tr(Msg::TempoBeat),
                    &beat_name(wanted.beat),
                    half,
                    |ui| {
                        let unlisted = (!BEATS.contains(&wanted.opened)).then_some(wanted.opened);
                        for beat in unlisted.into_iter().chain(BEATS) {
                            let row = MenuItem {
                                label: &beat_name(beat),
                                checked: wanted.beat == beat,
                                ..MenuItem::default()
                            };
                            if menu_item(ui, &row).clicked() {
                                wanted.beat = beat;
                                ui.close();
                            }
                        }
                    },
                );
                keep_enter(ui, &response);
                ui.label(RichText::new("=").color(p.muted));
                text_field(ui, &mut wanted.per_minute, tr(Msg::TempoRate), half);
            });
            checkbox(ui, &mut wanted.parentheses, tr(Msg::TempoParentheses));
        });
    });
    wanted.composing = composing;
    // As in the Text dialog.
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
