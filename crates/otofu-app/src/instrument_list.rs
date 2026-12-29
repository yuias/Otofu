//! The instruments under their families with a search field: where the panel
//! adds a part, the menu in which a row chooses another instrument, the Change
//! Instrument dialog, and where File > New picks them.

use eframe::egui::{
    self, Context, Event, EventFilter, Id, ImeEvent, Key, Modifiers, ScrollArea, TextEdit, Ui,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
    vec2,
};
use otofu_model::{Family, Instrument};

use crate::{
    dialogs::new_score::interface_names,
    i18n::{Locale, Msg, tr},
    style::{self, MenuItem, menu_heading, menu_item},
};

/// The heading a family stands under, in the language of the interface.
fn family_name(family: Family) -> &'static str {
    family.names()[match Locale::current() {
        Locale::En => 0,
        Locale::Ja => 1,
    }]
}

/// Whether bars of a part can be given to `instrument`: not a plain staff,
/// which is only a choice of a new one.
fn plays_bars(instrument: Instrument) -> bool {
    !matches!(instrument, Instrument::TrebleStaff | Instrument::BassStaff)
}

/// Keeps the keys of an input method from a list and what it stands in: the
/// Enter that accepts a candidate neither chooses an instrument nor applies a
/// name. `composing` is whether a word was part-way at the last frame.
pub fn compose(ctx: &Context, composing: &mut bool) {
    ctx.input_mut(|input| {
        input.events.retain(|event| match event {
            Event::Ime(ImeEvent::Preedit { text, .. }) => {
                *composing = !text.is_empty();
                true
            }
            Event::Ime(ImeEvent::Commit(_)) => {
                *composing = false;
                true
            }
            Event::Key {
                key: Key::Enter | Key::Escape | Key::ArrowUp | Key::ArrowDown | Key::Tab,
                ..
            } => !*composing,
            _ => true,
        });
    });
}

pub struct InstrumentList {
    /// The field's id, apart for the panel's list and a row's menu.
    field: Id,
    /// Whether one click chooses, as in a menu. Else the list stays open for
    /// the next, and takes a double click or Enter.
    menu: bool,
    search: String,
    /// What the arrows move and Enter chooses.
    marked: Option<Instrument>,
    /// The instrument a menu opens on.
    current: Option<Instrument>,
    /// Whether to take the focus and select the text at the next frame.
    focus: bool,
    /// Whether it was asked for at the last frame.
    asked: bool,
    /// Whether to bring the marked row into view.
    reveal: bool,
    /// Whether Tab passes the rows by.
    pointer_only: bool,
    /// Whether only what bars of a part can be given to is listed.
    for_bars: bool,
}

impl InstrumentList {
    /// The list that stays open under the panel's rows.
    pub fn adding() -> Self {
        Self::new(Id::unique("instruments_add"), false, None)
    }

    /// The menu of a row whose instrument is `current`.
    pub fn choosing(current: Option<Instrument>) -> Self {
        Self::new(Id::unique("instruments_choose"), true, current)
    }

    /// What plays some bars of a part, `current` now: in the dialog and in a
    /// panel row of a change of instrument.
    pub fn for_bars(current: Option<Instrument>) -> Self {
        Self {
            for_bars: true,
            ..Self::new(Id::unique("instruments_bars"), true, current)
        }
    }

    /// The list of File > New, which does not take the focus as it is shown.
    /// Its ids are its own: the panel's list may stand open behind the dialog.
    pub fn in_dialog() -> Self {
        Self {
            focus: false,
            // Tab goes on to what is picked, not through every instrument.
            pointer_only: true,
            ..Self::new(Id::unique("instruments_new"), false, None)
        }
    }

    /// Gives the search field the focus at the next frame shown.
    pub fn focus(&mut self) {
        self.focus = true;
    }

    fn new(field: Id, menu: bool, current: Option<Instrument>) -> Self {
        Self {
            field,
            menu,
            search: String::new(),
            marked: current,
            current,
            focus: true,
            asked: false,
            reveal: true,
            pointer_only: false,
            for_bars: false,
        }
    }

    /// The search field and `height` of the instruments under it. Returns what
    /// was chosen. `composing` is whether an input method is part-way through
    /// a word, whose keys are its own.
    pub fn show(&mut self, ui: &mut Ui, height: f32, composing: bool) -> Option<Instrument> {
        // Not in the frame that sizes a menu, whose widgets cannot hold it.
        // Asked for until it is there: the page menu that a dialog opens from
        // takes it away again as it closes.
        if self.asked && ui.memory(|memory| memory.has_focus(self.field)) {
            (self.focus, self.asked) = (false, false);
        }
        if self.focus && !ui.is_sizing_pass() {
            self.asked = true;
            ui.memory_mut(|memory| memory.request_focus(self.field));
            let end = CCursor::new(self.search.chars().count());
            let mut state = TextEditState::load(ui.ctx(), self.field).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
            state.store(ui.ctx(), self.field);
            // The field can hold its keys only from its second frame on.
            ui.ctx().request_repaint();
        }
        // Before the field, which would take the arrows for its cursor and
        // lose the focus at Enter.
        let (mut steps, mut entered) = (0, false);
        if ui.memory(|memory| memory.has_focus(self.field)) && !composing {
            ui.input_mut(|input| {
                steps = input.count_and_consume_key(Modifiers::NONE, Key::ArrowDown) as isize
                    - input.count_and_consume_key(Modifiers::NONE, Key::ArrowUp) as isize;
                // A key held down repeats, which must not add one instrument
                // after another.
                entered = input.events.iter().any(|event| {
                    matches!(
                        event,
                        Event::Key {
                            key: Key::Enter,
                            pressed: true,
                            repeat: false,
                            ..
                        }
                    )
                });
                input.consume_key(Modifiers::NONE, Key::Enter);
            });
        }
        let response = style::field(
            ui,
            TextEdit::singleline(&mut self.search)
                .id(self.field)
                .hint_text(tr(Msg::PartsSearch))
                .font(style::regular(13.0))
                .margin(egui::Margin::symmetric(10, 0))
                .desired_width(ui.available_width())
                .event_filter(EventFilter {
                    tab: false,
                    horizontal_arrows: true,
                    // Or egui moves the focus off the field with them.
                    vertical_arrows: true,
                    escape: false,
                }),
            tr(Msg::PartsSearch),
            ui.available_width(),
        );

        let mut found = Instrument::search(&self.search);
        if self.for_bars {
            found.retain(|&instrument| plays_bars(instrument));
        }
        if response.changed() {
            self.marked = match Instrument::best_match(&self.search, interface_names()) {
                // The best of all may be one this list leaves out.
                Some(best) if !found.contains(&best) => found.first().copied(),
                best => best.or(self.current),
            };
            self.reveal = true;
        }
        if steps != 0 && !found.is_empty() {
            let at = self
                .marked
                .and_then(|marked| found.iter().position(|&each| each == marked));
            let next = match at {
                Some(at) => at as isize + steps,
                None if steps > 0 => steps - 1,
                None => found.len() as isize + steps,
            };
            self.marked = found
                .get(next.clamp(0, found.len() as isize - 1) as usize)
                .copied();
            self.reveal = true;
        }
        let mut chosen = None;
        if entered {
            chosen = self.marked.filter(|marked| found.contains(marked));
        }

        let reveal = std::mem::take(&mut self.reveal);
        let language = interface_names();
        ScrollArea::vertical()
            .id_salt(self.field)
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
                let mut family = None;
                for &instrument in &found {
                    let row = instrument.row();
                    if family != Some(row.family) {
                        family = Some(row.family);
                        menu_heading(ui, family_name(row.family));
                    }
                    let item = MenuItem {
                        label: row.name(language),
                        highlighted: self.marked == Some(instrument),
                        pointer_only: self.pointer_only,
                        ..MenuItem::default()
                    };
                    let response = menu_item(ui, &item);
                    if reveal && self.marked == Some(instrument) {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        self.marked = Some(instrument);
                        if self.menu || response.double_clicked() {
                            chosen = Some(instrument);
                        } else {
                            // The keys stay the field's.
                            ui.memory_mut(|memory| memory.request_focus(self.field));
                        }
                    }
                }
            });

        // What is typed next takes the place of the text.
        if chosen.is_some() && !self.menu {
            self.focus = true;
            ui.ctx().request_repaint();
        }
        chosen
    }
}
