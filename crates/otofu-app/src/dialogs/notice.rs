//! The notices and prompts that ask nothing beyond a button: the newer-file
//! notice, the confirm before saving over an older file, the one before saving
//! over a file that changed, the unsaved-changes prompt, the offer of a
//! recovery copy, and a failure to read or write a file.

use eframe::egui::{self, Align, Id, Layout, Modal, RichText, Theme};

use crate::{
    i18n::{Msg, tr, trf},
    style::{self, dialog_frame, dialog_width, primary_button, text_button},
};

/// What the dialog says. The unsaved prompt and a failure carry what they
/// quote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice<'a> {
    /// The file came from a newer Otofu.
    Newer,
    /// Saving would replace a file older builds can read with one they may
    /// not.
    Older,
    /// Saving would replace what another program wrote to the file.
    Changed { name: &'a str },
    /// The document has edits that closing or replacing it would lose.
    Unsaved { name: &'a str },
    /// A copy of unsaved edits was left by an Otofu that did not close.
    Recover { name: &'a str },
    /// A file could not be read or written.
    Failed(&'a str),
}

/// The button pressed. The scrim and Escape answer as the way out of the
/// notice: `Ok` for a notice that has only that, `Cancel` otherwise, which for
/// a recovery copy means "later".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Ok,
    Save,
    DontSave,
    Restore,
    Discard,
    Replace,
    SaveAs,
    Cancel,
}

/// Shows `notice` over the window until it is answered.
pub fn show(ctx: &egui::Context, notice: Notice<'_>) -> Option<Answer> {
    let p = style::palette(ctx.theme() == Theme::Dark);
    let (title, body) = match notice {
        Notice::Newer => (
            tr(Msg::VersionNewerTitle).to_owned(),
            Some(tr(Msg::VersionNewerBody)),
        ),
        Notice::Older => (
            tr(Msg::VersionOlderTitle).to_owned(),
            Some(tr(Msg::VersionOlderBody)),
        ),
        Notice::Changed { name } => (
            trf(Msg::AppChangedTitle, &[("name", name)]),
            Some(tr(Msg::AppChangedBody)),
        ),
        Notice::Unsaved { name } => (
            trf(Msg::AppUnsavedTitle, &[("name", name)]),
            Some(tr(Msg::AppUnsavedBody)),
        ),
        Notice::Recover { name } => (
            trf(Msg::RecoverTitle, &[("name", name)]),
            Some(tr(Msg::RecoverBody)),
        ),
        Notice::Failed(message) => (message.to_owned(), None),
    };
    let way_out = match notice {
        Notice::Newer | Notice::Failed(_) => Answer::Ok,
        Notice::Older
        | Notice::Changed { .. }
        | Notice::Unsaved { .. }
        | Notice::Recover { .. } => Answer::Cancel,
    };

    let mut answer = None;
    let modal = Modal::new(Id::unique("otofu-notice"))
        .backdrop_color(p.scrim)
        .frame(dialog_frame(&ctx.global_style()))
        .show(ctx, |ui| {
            // The frame's padding and its 1 px border come off the dialog's
            // width.
            ui.set_width(dialog_width(ctx) - 46.0);
            ui.spacing_mut().item_spacing.y = 16.0;
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.heading(title);
                if let Some(body) = body {
                    ui.label(RichText::new(body).text_style(style::sm()).color(p.muted));
                }
            });
            // Laid out from the right, so the main button comes first.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                match notice {
                    Notice::Newer | Notice::Failed(_) => {
                        if primary_button(ui, tr(Msg::VersionOk), &[]).clicked() {
                            answer = Some(Answer::Ok);
                        }
                    }
                    Notice::Older => {
                        if primary_button(ui, tr(Msg::VersionSave), &[]).clicked() {
                            answer = Some(Answer::Save);
                        }
                        if text_button(ui, tr(Msg::VersionCancel)).clicked() {
                            answer = Some(Answer::Cancel);
                        }
                    }
                    // The main button keeps both files.
                    Notice::Changed { .. } => {
                        if primary_button(ui, tr(Msg::AppChangedSaveAs), &[]).clicked() {
                            answer = Some(Answer::SaveAs);
                        }
                        if text_button(ui, tr(Msg::AppChangedCancel)).clicked() {
                            answer = Some(Answer::Cancel);
                        }
                        if text_button(ui, tr(Msg::AppChangedReplace)).clicked() {
                            answer = Some(Answer::Replace);
                        }
                    }
                    Notice::Unsaved { .. } => {
                        if primary_button(ui, tr(Msg::AppUnsavedSave), &[]).clicked() {
                            answer = Some(Answer::Save);
                        }
                        if text_button(ui, tr(Msg::AppUnsavedCancel)).clicked() {
                            answer = Some(Answer::Cancel);
                        }
                        if text_button(ui, tr(Msg::AppUnsavedDontSave)).clicked() {
                            answer = Some(Answer::DontSave);
                        }
                    }
                    Notice::Recover { .. } => {
                        if primary_button(ui, tr(Msg::RecoverRestore), &[]).clicked() {
                            answer = Some(Answer::Restore);
                        }
                        if text_button(ui, tr(Msg::RecoverDiscard)).clicked() {
                            answer = Some(Answer::Discard);
                        }
                    }
                }
            });
        });
    if modal.should_close() {
        answer.get_or_insert(way_out);
    }
    answer
}
