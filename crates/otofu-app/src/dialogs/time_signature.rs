//! The Time Signature dialog: the metre the selected bars are divided by.

use eframe::egui::{
    self, Key, RichText,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};
use otofu_model::{TimeSignature, TimeSymbol, read_groups};

use crate::{
    i18n::{Msg, tr},
    style::{
        self, MenuItem, Sheet, SheetText, checkbox, keep_enter, menu_item, palette_of, select,
        text_field, well,
    },
};

/// A beat is a note value, so no other number can be chosen.
const UNITS: [u8; 7] = [1, 2, 4, 8, 16, 32, 64];

/// What the dialog holds while it is open. The beats stay as typed, one number
/// or groups such as `3+2`, and nothing reaches the app until OK.
pub struct Wanted {
    beats: String,
    unit: u8,
    /// Whether to draw C or its struck form, where one stands for the metre.
    abbreviate: bool,
    /// No metre at all, which leaves the other choices unused.
    free: bool,
    focused: bool,
    composing: bool,
}

/// How the dialog was answered.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Apply(TimeSignature),
    Cancel,
}

impl Wanted {
    /// Starting from `time`, the metre in force where the change begins.
    pub fn new(time: &TimeSignature) -> Self {
        // Free time has no numbers to start from.
        let free = *time == TimeSignature::Free;
        let (groups, unit) = match time {
            TimeSignature::Free => (&[4][..], 4),
            TimeSignature::Measured { .. } => (time.groups(), time.beat_type()),
        };
        let groups: Vec<String> = groups.iter().map(u8::to_string).collect();
        Self {
            beats: groups.join("+"),
            unit,
            abbreviate: time.symbol() != TimeSymbol::Numeric,
            free,
            // A field that opens turned off takes no focus, then or later.
            focused: free,
            composing: false,
        }
    }

    /// The metre asked for, or `None` while the beats cannot be read.
    fn result(&self) -> Option<TimeSignature> {
        if self.free {
            return Some(TimeSignature::Free);
        }
        let symbol = self.sign().filter(|_| self.abbreviate).unwrap_or_default();
        Some(TimeSignature::grouped(read_groups(&self.beats)?, self.unit).with_symbol(symbol))
    }

    /// C or its struck form, neither of which stands for beats in groups.
    fn sign(&self) -> Option<TimeSymbol> {
        match read_groups(&self.beats)?[..] {
            [beats] => TimeSymbol::standing_for(beats, self.unit),
            _ => None,
        }
    }
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &egui::Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::TimeTitle),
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
        "otofu-time-signature",
        520.0,
        &text,
        &mut composing,
        |_| false,
        Option::is_some,
        |ui| {
            let across = ui.available_width();
            well(ui, across, "", |ui| {
                let p = palette_of(ui);
                ui.add_enabled_ui(!wanted.free, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let field = (across - 28.0 - 12.0 - 7.0) / 2.0;
                        let beats = text_field(ui, &mut wanted.beats, tr(Msg::NewBeats), field);
                        if !std::mem::replace(&mut wanted.focused, true) {
                            beats.request_focus();
                            // Selected, so that a number typed on opening replaces it.
                            let mut state = TextEditState::load(ctx, beats.id).unwrap_or_default();
                            let end = CCursor::new(wanted.beats.chars().count());
                            let all = CCursorRange::two(CCursor::new(0), end);
                            state.cursor.set_char_range(Some(all));
                            state.store(ctx, beats.id);
                        }
                        // A single-line field gives up the focus on Enter, which does
                        // not close the dialog while the beats cannot be read.
                        if beats.lost_focus()
                            && ui.input(|input| input.key_pressed(Key::Enter))
                            && read_groups(&wanted.beats).is_none()
                        {
                            beats.request_focus();
                        }
                        ui.label(RichText::new("/").color(p.muted));
                        let response = select(
                            ui,
                            "time-unit",
                            tr(Msg::NewUnit),
                            &wanted.unit.to_string(),
                            field,
                            |ui| {
                                for unit in UNITS {
                                    let row = MenuItem {
                                        label: &unit.to_string(),
                                        checked: wanted.unit == unit,
                                        ..MenuItem::default()
                                    };
                                    if menu_item(ui, &row).clicked() {
                                        wanted.unit = unit;
                                        ui.close();
                                    }
                                }
                            },
                        );
                        keep_enter(ui, &response);
                    });
                    // Shown ticked only where it applies, and remembered meanwhile.
                    let applies = wanted.sign().is_some();
                    let mut ticked = applies && wanted.abbreviate;
                    ui.add_enabled_ui(applies, |ui| {
                        checkbox(ui, &mut ticked, tr(Msg::TimeAbbreviate));
                    });
                    if applies {
                        wanted.abbreviate = ticked;
                    }
                });
                checkbox(ui, &mut wanted.free, tr(Msg::TimeFree));
            });
            wanted.result()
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
