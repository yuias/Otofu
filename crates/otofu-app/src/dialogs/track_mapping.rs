//! The Track/Channel Mapping dialog: which tracks and channels of a MIDI file
//! become which staves.

use eframe::egui::{Align, Context, Layout, RichText, ScrollArea, Ui, vec2};
use otofu_midi::{FileSummary, Split, StaffMapping, default_mapping};

use crate::{
    i18n::{Msg, tr, trf},
    midi::{CLEFS, Row, SplitKind, TRANSPOSITIONS},
    style::{
        self, MenuItem, Sheet, SheetText, checkbox, keep_enter, menu_heading_style, menu_item,
        palette_of, select, semibold, sm, text_button, text_field, well,
    },
};

/// The splits the Split select offers.
const SPLITS: [(SplitKind, Msg); 4] = [
    (SplitKind::None, Msg::MapSplitNone),
    (SplitKind::Fixed, Msg::MapSplitFixed),
    (SplitKind::Multiple, Msg::MapSplitMultiple),
    (SplitKind::Hand, Msg::MapSplitHand),
];

/// What the dialog holds while it is open: the file's summary, and what
/// Reset goes back to.
pub struct Wanted {
    summary: Option<FileSummary>,
    /// Each row with the key that keeps its fields from moving onto another
    /// row's when a row above it is removed.
    rows: Vec<(u64, Row)>,
    next_key: u64,
    composing: bool,
}

/// How the dialog was answered.
#[derive(Debug)]
pub enum Outcome {
    Apply(Vec<StaffMapping>),
    Cancel,
}

/// A change to the whole list of rows, asked for by a button.
enum Act {
    Add,
    Reset,
    Piano,
}

impl Wanted {
    /// Opens on `rows`. Without a summary, the file could not be read and
    /// Reset has nothing to go back to.
    pub fn new(summary: Option<&FileSummary>, rows: &[StaffMapping]) -> Self {
        let mut wanted = Self {
            summary: summary.cloned(),
            rows: Vec::new(),
            next_key: 0,
            composing: false,
        };
        wanted.set(rows);
        wanted
    }

    fn set(&mut self, rows: &[StaffMapping]) {
        self.rows = rows
            .iter()
            .map(|mapping| {
                self.next_key += 1;
                (self.next_key, Row::new(mapping))
            })
            .collect();
    }

    /// The rows these fields make.
    pub fn result(&self) -> Vec<StaffMapping> {
        self.rows.iter().map(|(_, row)| row.mapping()).collect()
    }
}

/// `label` over what `content` draws in a column `width` wide.
fn labelled<T>(ui: &mut Ui, width: f32, label: &str, content: impl FnOnce(&mut Ui) -> T) -> T {
    let p = palette_of(ui);
    ui.vertical(|ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(
            RichText::new(label)
                .text_style(menu_heading_style())
                .color(p.muted),
        );
        content(ui)
    })
    .inner
}

/// A low and a high key number side by side in a column `width` wide.
fn keys(ui: &mut Ui, low: &mut String, high: &mut String, width: f32) {
    let p = palette_of(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let field = (width - 8.0 - 8.0) / 2.0;
        text_field(ui, low, tr(Msg::MapLow), field);
        ui.label(RichText::new("\u{2013}").color(p.muted));
        text_field(ui, high, tr(Msg::MapHigh), field);
    });
}

/// One row's fields. Says whether Remove was clicked.
fn row(ui: &mut Ui, number: usize, row: &mut Row, across: f32) -> bool {
    let p = palette_of(ui);
    let mut remove = false;
    well(ui, across, "", |ui| {
        let column = (across - 28.0 - 12.0) / 3.0;
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(number.to_string())
                    .font(semibold(13.0))
                    .color(p.muted),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                remove = text_button(ui, tr(Msg::MapRemoveRow)).clicked();
            });
        });

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (label, text) in [
                (Msg::MapTracks, &mut row.tracks),
                (Msg::MapChannels, &mut row.channels),
                (Msg::MapName, &mut row.name),
            ] {
                labelled(ui, column, tr(label), |ui| {
                    text_field(ui, text, tr(label), column);
                });
            }
        });

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            labelled(ui, column, tr(Msg::MapFilter), |ui| {
                keys(ui, &mut row.low, &mut row.high, column);
            });
            labelled(ui, column, tr(Msg::MapSplit), |ui| {
                let current = SPLITS.iter().find(|(kind, _)| *kind == row.split);
                let name = current.map_or("", |(_, name)| tr(*name));
                let response = select(ui, "split", tr(Msg::MapSplit), name, column, |ui| {
                    for (kind, name) in SPLITS {
                        let item = MenuItem {
                            label: tr(name),
                            checked: row.split == kind,
                            ..MenuItem::default()
                        };
                        if menu_item(ui, &item).clicked() {
                            row.split = kind;
                            ui.close();
                        }
                    }
                });
                keep_enter(ui, &response);
            });
            // A percussion staff has neither a transposition nor a clef to
            // choose.
            ui.add_enabled_ui(!row.percussion, |ui| {
                labelled(ui, column, tr(Msg::MapTrans), |ui| {
                    let name = tr(TRANSPOSITIONS[row.transpose].0);
                    let response = select(ui, "transpose", tr(Msg::MapTrans), name, column, |ui| {
                        for (index, (name, _)) in TRANSPOSITIONS.iter().enumerate() {
                            let item = MenuItem {
                                label: tr(*name),
                                checked: row.transpose == index,
                                ..MenuItem::default()
                            };
                            if menu_item(ui, &item).clicked() {
                                row.transpose = index;
                                ui.close();
                            }
                        }
                    });
                    keep_enter(ui, &response);
                });
            });
        });

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add_enabled_ui(!row.percussion, |ui| {
                labelled(ui, column, tr(Msg::MapClef), |ui| {
                    let name = tr(CLEFS[row.clef].0);
                    let response = select(ui, "clef", tr(Msg::MapClef), name, column, |ui| {
                        for (index, (name, _)) in CLEFS.iter().enumerate() {
                            let item = MenuItem {
                                label: tr(*name),
                                checked: row.clef == index,
                                ..MenuItem::default()
                            };
                            if menu_item(ui, &item).clicked() {
                                row.clef = index;
                                ui.close();
                            }
                        }
                    });
                    keep_enter(ui, &response);
                });
            });
            // Level with the bottom of the select beside it.
            ui.vertical(|ui| {
                ui.add_space(31.0);
                checkbox(ui, &mut row.percussion, tr(Msg::MapPercussion));
            });
        });

        match row.split {
            SplitKind::Fixed => {
                let mut removed = None;
                let ranges = row.fixed.len();
                for (index, (low, high)) in row.fixed.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        keys(ui, low, high, column);
                        ui.add_enabled_ui(ranges > 1, |ui| {
                            if text_button(ui, tr(Msg::MapRemoveRow)).clicked() {
                                removed = Some(index);
                            }
                        });
                    });
                }
                if let Some(index) = removed {
                    row.fixed.remove(index);
                }
                ui.add_enabled_ui(ranges < 4, |ui| {
                    if text_button(ui, tr(Msg::MapAddRow)).clicked() {
                        row.fixed.push(Default::default());
                    }
                });
            }
            SplitKind::Multiple => {
                labelled(ui, 200.0, tr(Msg::MapStaves), |ui| {
                    text_field(ui, &mut row.staves, tr(Msg::MapStaves), 200.0);
                });
            }
            SplitKind::Hand => {
                labelled(ui, 200.0, tr(Msg::MapSpan), |ui| {
                    text_field(ui, &mut row.span, tr(Msg::MapSpan), 200.0);
                });
            }
            SplitKind::None => {}
        }
    });
    remove
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::MapTitle),
        description: None,
        cancel: tr(Msg::InfoCancel),
        submit: tr(Msg::InfoOk),
    };
    let mut composing = wanted.composing;
    let can_reset = wanted.summary.is_some();
    let mut act = None;
    let Sheet {
        cancelled,
        submitted,
        ..
    } = style::sheet_sized(
        ctx,
        "otofu-track-mapping",
        760.0,
        &text,
        &mut composing,
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if text_button(ui, tr(Msg::MapAddRow)).clicked() {
                act = Some(Act::Add);
            }
            ui.add_enabled_ui(can_reset, |ui| {
                if text_button(ui, tr(Msg::MapReset)).clicked() {
                    act = Some(Act::Reset);
                }
            });
            if text_button(ui, tr(Msg::MapPiano)).clicked() {
                act = Some(Act::Piano);
            }
            false
        },
        |_| true,
        |ui| {
            let p = palette_of(ui);
            let across = ui.available_width();
            ui.spacing_mut().item_spacing.y = 12.0;
            if let Some(summary) = &wanted.summary {
                well(ui, across, "", |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ScrollArea::vertical()
                        .id_salt("mapping-summary")
                        .max_height(96.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for track in &summary.tracks {
                                let line = trf(
                                    Msg::MapTrackLine,
                                    &[
                                        ("number", &(track.index + 1).to_string()),
                                        (
                                            "name",
                                            track.name.as_deref().unwrap_or(tr(Msg::MapUnnamed)),
                                        ),
                                        ("notes", &track.notes.to_string()),
                                        ("low", &track.lowest.to_string()),
                                        ("high", &track.highest.to_string()),
                                    ],
                                );
                                ui.label(RichText::new(line).text_style(sm()).color(p.muted));
                            }
                        });
                });
            }
            let mut removed = None;
            ScrollArea::vertical()
                .id_salt("mapping-rows")
                .max_height(ui.ctx().content_rect().height() * 0.46)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 8.0);
                    let across = ui.available_width();
                    for (index, (key, fields)) in wanted.rows.iter_mut().enumerate() {
                        let clicked = ui
                            .push_id(*key, |ui| row(ui, index + 1, fields, across))
                            .inner;
                        if clicked {
                            removed = Some(index);
                        }
                    }
                });
            if let Some(index) = removed {
                wanted.rows.remove(index);
            }
        },
    );
    wanted.composing = composing;
    match act {
        Some(Act::Add) => {
            wanted.next_key += 1;
            let key = wanted.next_key;
            wanted.rows.push((key, Row::new(&StaffMapping::default())));
        }
        Some(Act::Reset) => {
            if let Some(summary) = wanted.summary.clone() {
                wanted.set(&default_mapping(&summary));
            }
        }
        // Every track and channel as one grand staff, the hands told apart by
        // reach rather than register so that a melody dipping below middle C
        // stays on the top staff. The name is printed on the score, so it is
        // not translated with the interface.
        Some(Act::Piano) => wanted.set(&[StaffMapping {
            split: Split::HandWidth { span: 14 },
            name: Some("Piano".to_owned()),
            ..StaffMapping::default()
        }]),
        None => {}
    }
    if cancelled {
        Some(Outcome::Cancel)
    } else if submitted {
        Some(Outcome::Apply(wanted.result()))
    } else {
        None
    }
}
