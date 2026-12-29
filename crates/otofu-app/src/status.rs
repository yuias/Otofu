//! The status bar: what the selection is, and the keys that act on it.
//!
//! The wording follows `web/src/App.svelte`, which reads the same catalogue.

use std::fmt::Debug;

use eframe::egui::{
    Align, Frame, Label, Layout, Margin, Panel, RichText, Ui, WidgetInfo, accesskit::Role,
};
use otofu_engrave::layout::MarkRole;
use otofu_model::{Duration, NotePlacement, NoteValue};
use otofu_session::{EntryMode, Held, Reading};

use crate::{
    actions::Action,
    editor::Pick,
    i18n::{Msg, tr, trf},
    style::{self, KeycapOn, STATUS_HEIGHT, keycap, palette_of},
};

/// The keys of one thing the selection can be asked to do. A hint without
/// keys is a plain sentence.
pub struct Hint {
    pub keys: Vec<String>,
    pub label: &'static str,
}

/// A name from the catalogue, built from the variant as the engine spells it:
/// `role_Notehead`, `value_Quarter`, `stem_Up`. A variant the catalogue lacks
/// is said as it is spelled, rather than as nothing.
fn named(prefix: &str, variant: &impl Debug) -> String {
    let key = format!("{prefix}_{variant:?}");
    Msg::ALL
        .into_iter()
        .find(|msg| msg.key() == key)
        .map_or_else(|| format!("{variant:?}"), |msg| tr(msg).to_owned())
}

/// A note value as the catalogue names it.
pub fn value_name(value: NoteValue) -> String {
    named("value", &value)
}

/// The rest of a value a palette button gives; no other can be entered.
pub fn rest_name(value: NoteValue) -> String {
    named("rest", &value)
}

/// A kind of mark as the catalogue names it.
pub fn role_name(role: MarkRole) -> String {
    named("role", &role)
}

pub(crate) fn fraction(beats: otofu_model::Beats) -> String {
    match *beats.denom() {
        1 => beats.numer().to_string(),
        denom => format!("{}/{denom}", beats.numer()),
    }
}

/// A duration as a reader would say it.
pub(crate) fn duration_name(duration: Duration) -> String {
    match duration {
        Duration::Measure => tr(Msg::DurationMeasure).to_owned(),
        Duration::Exact(beats) => trf(Msg::DurationExact, &[("fraction", &fraction(beats))]),
        Duration::Written { value, dots, .. } => {
            let value = named("value", &value);
            match dots {
                0 => value,
                1 => trf(Msg::ValueDotted, &[("value", &value)]),
                2 => trf(Msg::ValueDoubleDotted, &[("value", &value)]),
                dots => format!("{value}{}", ".".repeat(dots.into())),
            }
        }
    }
}

/// A placement as a reader would say it: C♯5, or where a drum sits.
pub(crate) fn spelled(placement: NotePlacement) -> String {
    match placement {
        NotePlacement::Pitched(pitch) => {
            let alteration = match pitch.alter_quarters {
                -4 => "𝄫".to_owned(),
                -3 => "¾♭".to_owned(),
                -2 => "♭".to_owned(),
                -1 => "¼♭".to_owned(),
                0 => String::new(),
                1 => "¼♯".to_owned(),
                2 => "♯".to_owned(),
                3 => "¾♯".to_owned(),
                4 => "𝄪".to_owned(),
                // Past a double sharp or flat, which only a file can hold, the
                // number of semitones is said.
                quarters => format!("{:+}", f32::from(quarters) / 2.0),
            };
            format!("{:?}{alteration}{}", pitch.step, pitch.octave)
        }
        NotePlacement::Unpitched {
            display: Some((step, octave)),
            ..
        } => {
            format!("unpitched, on {step:?}{octave}")
        }
        NotePlacement::Unpitched { display: None, .. } => "unpitched".to_owned(),
    }
}

/// What the status line says about a selection.
pub fn describe(picks: &[Pick]) -> String {
    let [only] = picks else {
        return match picks.len() {
            0 => tr(Msg::StatusNothing).to_owned(),
            count => trf(Msg::StatusSelected, &[("count", &count.to_string())]),
        };
    };
    if let Some(bars) = &only.bars {
        let (first, last) = (bars.held.first.to_string(), bars.held.last.to_string());
        return match first == last {
            true => trf(Msg::StatusBar, &[("number", &first)]),
            false => trf(Msg::StatusBars, &[("first", &first), ("last", &last)]),
        };
    }
    let role = match only.reading {
        // A grace note's head is drawn as any other, but is not read as one;
        // its slur is part of it, not a slur of the score.
        Some(Reading::Note { grace: Some(_), .. })
            if matches!(only.role, MarkRole::Notehead | MarkRole::Slur) =>
        {
            tr(Msg::RoleGraceNote).to_owned()
        }
        _ => named("role", &only.role),
    };
    let what = match only.reading {
        None => return role,
        Some(Reading::Note { placement, .. }) => spelled(placement),
        Some(Reading::Grace { value, slash }) => {
            let msg = if slash {
                Msg::DescribeGraceSlashed
            } else {
                Msg::DescribeGrace
            };
            trf(msg, &[("value", &named("value", &value))])
        }
        Some(Reading::Chord { duration, stem }) => trf(
            Msg::DescribeChord,
            &[
                ("duration", &duration_name(duration)),
                ("stem", &named("stem", &stem)),
            ],
        ),
    };
    trf(Msg::DescribePick, &[("role", &role), ("what", &what)])
}

/// What the keys offer for what is held. A note, a chord and a rest each
/// stand for a different set, a tie or slur can only be deleted, and anything
/// else (a barline) offers none.
/// While entering, `entering` says whether anything is picked, and the keys
/// are those of entry, and `mode` is the one a click enters in, so that the
/// Alt hint can name the other. With `bars` selected the plain arrows move those,
/// and the pitch takes Alt.
pub fn hints(
    held: &Held,
    entering: Option<bool>,
    mode: Option<EntryMode>,
    bars: bool,
    mac: bool,
) -> Vec<Hint> {
    let keys = |actions: &[Action]| -> Vec<String> {
        actions.iter().flat_map(|action| action.keys(mac)).collect()
    };
    let hint = |actions: &[Action], label: Msg| Hint {
        keys: keys(actions),
        label: tr(label),
    };
    let values = hint(&values(), Msg::HintValue);
    let delete = hint(&[Action::Delete], Msg::HintDelete);
    let rest = hint(&[Action::Rest], Msg::HintRest);
    let stem = hint(&[Action::Stem], Msg::HintStem);
    let dot = hint(&[Action::Dot], Msg::HintDot);
    let navigate = hint(&[Action::Next, Action::Previous], Msg::HintNavigate);
    // A grace note's head counts among the notes held, but takes no stem key,
    // dot or rest.
    let graces_alone = held.chords.is_empty() && !held.graces.is_empty();
    if let Some(picked) = entering {
        let mut hints = vec![
            Hint {
                keys: Vec::new(),
                label: tr(Msg::HintPlace),
            },
            values,
        ];
        // Nothing is there to delete or toggle until entry has left a note
        // selected.
        if picked {
            hints.push(delete);
            if !graces_alone {
                hints.push(rest);
            }
        }
        hints.push(hint(&[Action::Select], Msg::HintLeave));
        // `None` where a click is in neither entry mode.
        if let Some(mode) = mode {
            hints.push(Hint {
                keys: vec![if mac { "⌥" } else { "Alt" }.to_owned()],
                label: tr(match mode {
                    EntryMode::Insert => Msg::HintClickOverwrite,
                    EntryMode::Overwrite => Msg::HintClickInsert,
                }),
            });
        }
        hints.push(Hint {
            keys: vec!["Shift".to_owned()],
            label: tr(Msg::HintClickChord),
        });
        return hints;
    }
    let pitch = hint(
        if bars {
            &[Action::PitchUp, Action::PitchDown]
        } else {
            &[Action::Up, Action::Down]
        },
        Msg::HintPitch,
    );
    let accidental = hint(
        &[Action::Sharp, Action::Flat, Action::Natural],
        Msg::HintAccidental,
    );
    if graces_alone {
        // Only a head moves or takes a sign.
        let mut hints = if held.notes.is_empty() {
            Vec::new()
        } else {
            vec![pitch, accidental]
        };
        hints.extend([values, navigate, delete]);
        hints
    } else if !held.notes.is_empty() {
        vec![pitch, accidental, stem, values, dot, navigate, delete, rest]
    } else if !held.chords.is_empty() {
        vec![stem, values, dot, navigate, delete, rest]
    } else if !held.rests.is_empty() {
        vec![values, dot, navigate, delete, rest]
    } else if !held.curves.is_empty() || !held.lines.is_empty() {
        vec![delete]
    } else {
        Vec::new()
    }
}

/// What the keys offer in the lengths mode; only the way out where no note or
/// rest is `selected`.
pub fn length_hints(selected: bool, mac: bool) -> Vec<Hint> {
    let hint = |actions: &[Action], label: Msg| Hint {
        keys: actions.iter().flat_map(|action| action.keys(mac)).collect(),
        label: tr(label),
    };
    let leave = hint(&[Action::Select], Msg::HintLeave);
    if !selected {
        return vec![leave];
    }
    vec![
        hint(&values(), Msg::HintValue),
        hint(&[Action::Dot], Msg::HintDot),
        hint(&[Action::EnterRest], Msg::HintRestBefore),
        hint(&[Action::Next, Action::Previous], Msg::HintNavigate),
        leave,
    ]
}

/// The value keys, longest first.
fn values() -> [Action; 6] {
    [
        NoteValue::Whole,
        NoteValue::Half,
        NoteValue::Quarter,
        NoteValue::Eighth,
        NoteValue::Sixteenth,
        NoteValue::ThirtySecond,
    ]
    .map(Action::Value)
}

/// Draws the bar along the bottom of the window.
pub fn show(ui: &mut Ui, status: &str, hints: &[Hint]) {
    let p = palette_of(ui);
    let frame = Frame::NONE.fill(p.surface).inner_margin(Margin {
        left: 14,
        right: 14,
        top: 0,
        bottom: 0,
    });
    Panel::bottom("status")
        .exact_size(STATUS_HEIGHT)
        .frame(frame)
        .show(ui, |ui| {
            // The hints are placed from the right edge, which leaves the status
            // the width that is left; the layout fills from the end, so they go
            // in reversed.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (at, hint) in hints.iter().enumerate().rev() {
                    if at + 1 < hints.len() {
                        ui.add_space(10.0);
                    }
                    ui.add(Label::new(
                        RichText::new(hint.label)
                            .font(style::regular(12.0))
                            .color(p.muted),
                    ));
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for key in hint.keys.iter().rev() {
                        keycap(ui, key, KeycapOn::Surface);
                    }
                    ui.spacing_mut().item_spacing.x = 4.0;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let response = ui.add(
                        Label::new(
                            RichText::new(status)
                                .font(style::medium(12.0))
                                .color(p.text),
                        )
                        .truncate(),
                    );
                    response.widget_info(|| WidgetInfo::labeled(Role::Status, true, status));
                });
            });
        });
}
