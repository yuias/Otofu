//! The Change Instrument dialog: what the selected bars are given to. It is the
//! list of the panel of instruments and nothing else, so one click or Enter
//! answers it.

use eframe::egui::{self, Id, Modal};
use otofu_model::Instrument;
use otofu_session::BarRange;

use crate::{
    i18n::{Msg, tr},
    instrument_list::{InstrumentList, compose},
    style::{self, FIELD_HEIGHT},
};

const WIDTH: f32 = 360.0;
/// What the dialog and the space around it take beside the rows of the list.
const REST: f32 = 180.0;

pub struct Wanted {
    /// The bars selected when the dialog opened.
    pub bars: BarRange,
    list: InstrumentList,
    composing: bool,
}

/// How the dialog was answered.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Choose(Instrument),
    Cancel,
}

impl Wanted {
    /// Over `bars`, whose first one `current` plays.
    pub fn new(bars: BarRange, current: Option<Instrument>) -> Self {
        Self {
            bars,
            list: InstrumentList::for_bars(current),
            composing: false,
        }
    }
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &egui::Context, wanted: &mut Wanted) -> Option<Outcome> {
    compose(ctx, &mut wanted.composing);
    let p = style::palette(ctx.theme() == egui::Theme::Dark);
    let height = (ctx.content_rect().height() - REST).clamp(2.0 * FIELD_HEIGHT, 360.0);
    let modal = Modal::new(Id::unique("otofu-instrument"))
        .backdrop_color(p.scrim)
        .frame(style::dialog_frame(&ctx.global_style()))
        .show(ctx, |ui| {
            // The frame's padding and its 1 px border come off the width.
            ui.set_width(style::sheet_width(ctx, WIDTH) - 46.0);
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.heading(tr(Msg::InstrumentChange));
            ui.spacing_mut().item_spacing.y = 4.0;
            wanted.list.show(ui, height, wanted.composing)
        });
    // What is marked changes after the rows were drawn.
    if ctx.input(|input| !input.events.is_empty()) {
        ctx.request_repaint();
    }
    match modal.inner {
        Some(instrument) => Some(Outcome::Choose(instrument)),
        None => modal.should_close().then_some(Outcome::Cancel),
    }
}
