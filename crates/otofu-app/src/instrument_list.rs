//! The instruments under their families with a search field: where the panel
//! adds a part, the menu in which a row chooses another instrument, and where
//! File > New picks them.

use eframe::egui::{
    self, Event, EventFilter, Id, Key, Modifiers, ScrollArea, TextEdit, Ui,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
    vec2,
};
use otofu_model::{Family, Instrument, instrument::name_words};

use crate::{
    dialogs::new_score::interface_names,
    i18n::{Locale, Msg, tr},
    style::{self, MenuItem, menu_heading, menu_item},
};

/// The heading a family stands under, in the language of the interface.
fn family_name(family: Family) -> &'static str {
    let names = match family {
        Family::Woodwinds => ["Woodwinds", "木管楽器"],
        Family::Saxophones => ["Saxophones", "サックス"],
        Family::Brass => ["Brass", "金管楽器"],
        Family::Percussion => ["Percussion", "打楽器"],
        Family::Keyboards => ["Keyboards", "鍵盤楽器"],
        Family::Plucked => ["Plucked Strings", "撥弦楽器"],
        Family::Voices => ["Voices", "声楽"],
        Family::Strings => ["Strings", "弦楽器"],
        Family::Staves => ["Staves", "譜表"],
    };
    names[match Locale::current() {
        Locale::En => 0,
        Locale::Ja => 1,
    }]
}

/// Words as a search compares them: hiragana as katakana, and a flat sign as
/// the "b" typed for it.
fn searched(text: &str) -> String {
    name_words(&text.replace('♭', "b"))
        .join(" ")
        .chars()
        .map(|c| match c {
            '\u{3041}'..='\u{3096}' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// The one of `found`, what searching `text` gives, to have chosen before the
/// user picks: that with the shortest name starting with the text, so that
/// "bass" is no bass clarinet. Where no name starts so, the one the text is
/// read as, else the first found. `None` for a text with no letters.
fn best_match(text: &str, found: &[Instrument]) -> Option<Instrument> {
    let query = searched(text);
    if query.is_empty() {
        return None;
    }
    let shortest = found
        .iter()
        .filter_map(|&instrument| {
            // Full names only: "Cel." would make "cel" the celesta.
            let length = instrument
                .row()
                .names
                .iter()
                .map(|name| searched(name))
                .filter(|name| name.starts_with(&query))
                .map(|name| name.chars().count())
                .min()?;
            Some((length, instrument))
        })
        .min_by_key(|&(length, _)| length)
        .map(|(_, instrument)| instrument);
    shortest
        .or_else(|| Instrument::from_name(text, None).filter(|read| found.contains(read)))
        .or_else(|| found.first().copied())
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
    /// Whether to bring the marked row into view.
    reveal: bool,
    /// Whether Tab passes the rows by.
    pointer_only: bool,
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
            reveal: true,
            pointer_only: false,
        }
    }

    /// The search field and `height` of the instruments under it. Returns what
    /// was chosen. `composing` is whether an input method is part-way through
    /// a word, whose keys are its own.
    pub fn show(&mut self, ui: &mut Ui, height: f32, composing: bool) -> Option<Instrument> {
        // Not in the frame that sizes a menu, whose widgets cannot hold it.
        let focus = !ui.is_sizing_pass() && std::mem::take(&mut self.focus);
        if focus {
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

        let found = Instrument::search(&self.search);
        if response.changed() {
            self.marked = best_match(&self.search, &found).or(self.current);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortest_name_is_marked() {
        use Instrument::*;
        for (text, expected) in [
            ("bass", Some(Bass)),
            ("cel", Some(Cello)),
            ("ちぇろ", Some(Cello)),
            ("FL", Some(Flute)),
            ("vc", Some(Cello)),
            // No name starts so: the reader says which is meant.
            ("クラリネット", Some(ClarinetBFlat)),
            ("xyz", None),
            (" ", None),
        ] {
            assert_eq!(
                best_match(text, &Instrument::search(text)),
                expected,
                "{text}"
            );
        }
    }
}
