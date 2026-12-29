//! The New Score dialog: what to write for, in which key and time, how many
//! bars, on which paper, and in which language the instruments are named.

use eframe::egui::{
    self, Align, Align2, CornerRadius, EventFilter, Id, Key, Layout, Modifiers, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, accesskit::Role, pos2,
    vec2,
};
use otofu_drawlist::PageSize;
use otofu_model::{Ensemble, Instrument, NameLanguage, TimeSymbol, instrument::placed};
use otofu_session::NewDocument;

use crate::{
    dialogs::preferences::names_select,
    i18n::{Locale, Msg, tr, trf},
    icons::{self, Icon},
    instrument_list::InstrumentList,
    prefs::InstrumentNames,
    style::{
        self, CONTROL_HEIGHT, FIELD_HEIGHT, MenuItem, Sheet, SheetText, icon_button, keep_enter,
        menu_item, menu_separator, on_hover_tip, palette_of, select, text_field, well,
    },
};

const WIDTH: f32 = 720.0;
const LISTS_LEAST: f32 = 140.0;
/// What the dialog takes besides the lists, with a margin around it.
const REST: f32 = 360.0;
const CHOICES_WIDTH: f32 = 200.0;
/// The height of a picked instrument's row, which is that of a menu's.
const ROW_HEIGHT: f32 = 30.0;
/// The room a menu's rule takes, with the gap on each side of it.
const RULE_HEIGHT: f32 = 11.0;

/// The height of the lists that shows every choice, above picking.
fn full_lists() -> f32 {
    // All rows but picking's are scrolled, a point apart; the box keeps six
    // points around them.
    let scrolled = (Choice::all().len() - 1) as f32;
    scrolled * (ROW_HEIGHT + 1.0) - 1.0 + RULE_HEIGHT + ROW_HEIGHT + 12.0
}

/// The papers worth offering, in millimetres upright.
pub const PAPERS: [(&str, f32, f32); 5] = [
    ("A4", 210.0, 297.0),
    ("A5", 148.0, 210.0),
    ("JIS B4", 257.0, 364.0),
    ("JIS B5", 182.0, 257.0),
    ("Letter", 215.9, 279.4),
];

/// The key signatures by how many sharps they carry, flats counting negative.
pub const KEYS: [(i8, Msg); 15] = [
    (-7, Msg::KeyFlats7),
    (-6, Msg::KeyFlats6),
    (-5, Msg::KeyFlats5),
    (-4, Msg::KeyFlats4),
    (-3, Msg::KeyFlats3),
    (-2, Msg::KeyFlats2),
    (-1, Msg::KeyFlats1),
    (0, Msg::KeyNone),
    (1, Msg::KeySharps1),
    (2, Msg::KeySharps2),
    (3, Msg::KeySharps3),
    (4, Msg::KeySharps4),
    (5, Msg::KeySharps5),
    (6, Msg::KeySharps6),
    (7, Msg::KeySharps7),
];

/// A row of the list of what to write for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// An index into [`Ensemble::all`].
    Ensemble(usize),
    /// A plain treble or bass staff.
    Staff(Instrument),
    /// Instruments picked one by one.
    Picked,
}

impl Choice {
    /// The rows from the top.
    fn all() -> Vec<Self> {
        (0..Ensemble::all().len())
            .map(Self::Ensemble)
            .chain([Instrument::TrebleStaff, Instrument::BassStaff].map(Self::Staff))
            .chain([Self::Picked])
            .collect()
    }

    fn name(self) -> &'static str {
        match self {
            Self::Ensemble(index) => {
                Ensemble::all()[index].names[match Locale::current() {
                    Locale::En => 0,
                    Locale::Ja => 1,
                }]
            }
            Self::Staff(staff) => staff.row().name(interface_names()),
            Self::Picked => tr(Msg::NewChoose),
        }
    }
}

/// What the dialog holds, open or not. The numbers stay as typed so that the
/// two halves of a time signature can be edited one at a time, and nothing
/// reaches the app until Create.
pub struct Wanted {
    pub choice: Choice,
    /// The parts from the top: those of `choice`, or those picked.
    pub instruments: Vec<Instrument>,
    /// The setting for the language of the names, which the app remembers as
    /// chosen here once the score is made.
    pub names: InstrumentNames,
    pub fifths: i8,
    pub beats: String,
    pub unit: String,
    /// Whether to draw C or its struck form, where one stands for the metre.
    pub abbreviate: bool,
    pub measures: String,
    /// An index into [`PAPERS`].
    pub paper: usize,
    pub landscape: bool,
    search: InstrumentList,
    /// The picked instrument that Up, Down and the keys act on.
    marked: usize,
    /// Whether to give a list the keys, as the dialog opens.
    focus: bool,
    /// Whether to give the search field the keys at the next frame.
    to_search: bool,
    /// Whether to bring the chosen row, and the marked one, into view.
    reveal_choice: bool,
    reveal_marked: bool,
    composing: bool,
}

impl Default for Wanted {
    fn default() -> Self {
        Self {
            choice: Choice::Ensemble(0),
            instruments: Ensemble::all()[0].instruments.to_vec(),
            names: InstrumentNames::default(),
            fifths: 0,
            beats: "4".to_owned(),
            unit: "4".to_owned(),
            abbreviate: false,
            measures: "8".to_owned(),
            paper: 0,
            landscape: false,
            search: InstrumentList::in_dialog(),
            marked: 0,
            focus: true,
            to_search: false,
            reveal_choice: true,
            reveal_marked: false,
            composing: false,
        }
    }
}

/// A typed number kept within `least..=most`: rounded, and the least where it
/// is not a number.
pub(crate) fn clamp(text: &str, least: f64, most: f64) -> f64 {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
        .map_or(least, |number| number.round().clamp(least, most))
}

/// The language of the interface as one that names are written in.
pub(crate) fn interface_names() -> NameLanguage {
    match Locale::current() {
        Locale::En => NameLanguage::English,
        Locale::Ja => NameLanguage::Japanese,
    }
}

impl Wanted {
    /// Readies the dialog to be shown, with `names` as the setting has it. The
    /// rest is as the dialog was left.
    pub fn open(&mut self, names: InstrumentNames) {
        self.names = names;
        self.search = InstrumentList::in_dialog();
        self.focus = true;
        self.to_search = false;
        self.reveal_choice = true;
        self.composing = false;
    }

    fn choose(&mut self, choice: Choice) {
        self.choice = choice;
        // Picking starts from what was chosen before it.
        match choice {
            Choice::Ensemble(index) => {
                self.instruments = Ensemble::all()[index].instruments.to_vec();
            }
            Choice::Staff(staff) => self.instruments = vec![staff],
            Choice::Picked => {}
        }
        self.marked = 0;
    }

    /// Puts one more where the order of a score has it, else last.
    fn add(&mut self, instrument: Instrument) {
        let held: Vec<_> = self.instruments.iter().copied().map(Some).collect();
        let at = placed(&held, instrument).unwrap_or(held.len());
        self.instruments.insert(at, instrument);
        self.marked = at;
        self.reveal_marked = true;
    }

    fn remove(&mut self, at: usize) {
        if at >= self.instruments.len() {
            return;
        }
        self.instruments.remove(at);
        if at < self.marked || self.marked == self.instruments.len() {
            self.marked = self.marked.saturating_sub(1);
        }
        self.reveal_marked = true;
    }

    /// The metre the typed numbers make.
    fn metre(&self) -> (u8, u8) {
        (
            clamp(&self.beats, 1.0, 32.0) as u8,
            clamp(&self.unit, 1.0, 64.0) as u8,
        )
    }

    /// The sign that stands for the metre, where one does.
    fn sign(&self) -> Option<TimeSymbol> {
        let (beats, unit) = self.metre();
        TimeSymbol::standing_for(beats, unit)
    }

    /// The score these choices ask for.
    pub fn settings(&self) -> NewDocument {
        let (_, width, height) = PAPERS[self.paper];
        let page = PageSize::new(width, height);
        NewDocument {
            instruments: self.instruments.clone(),
            names: self.names.language(),
            fifths: self.fifths,
            time: self.metre(),
            symbol: self.sign().filter(|_| self.abbreviate).unwrap_or_default(),
            measures: clamp(&self.measures, 1.0, 999.0) as u32,
            page: if self.landscape {
                page.landscape()
            } else {
                page
            },
        }
    }
}

/// How the dialog was answered.
#[derive(Debug)]
pub enum Outcome {
    Create(NewDocument),
    Cancel,
}

pub fn key_name(fifths: i8) -> &'static str {
    KEYS.iter()
        .find(|(candidate, _)| *candidate == fifths)
        .map_or("", |(_, name)| tr(*name))
}

/// A panel of the lists, `size` large. With an `id` it is one stop for Tab,
/// which keeps the up and down arrows while it has the focus. Returns by how
/// many rows they ask to move, and whether it has the focus.
fn list_box(
    ui: &mut Ui,
    size: Vec2,
    id: Option<Id>,
    name: &str,
    content: impl FnOnce(&mut Ui),
) -> (isize, bool) {
    let p = palette_of(ui);
    let (_, rect) = ui.allocate_space(size);
    let (mut steps, mut focused) = (0, false);
    if let Some(id) = id {
        let response = ui.interact(rect, id, Sense::focusable_noninteractive());
        response.widget_info(|| WidgetInfo::labeled(Role::ListBox, true, name));
        focused = response.has_focus();
        if focused {
            ui.input_mut(|input| {
                steps = input.count_and_consume_key(Modifiers::NONE, Key::ArrowDown) as isize
                    - input.count_and_consume_key(Modifiers::NONE, Key::ArrowUp) as isize;
            });
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    id,
                    EventFilter {
                        vertical_arrows: true,
                        ..EventFilter::default()
                    },
                );
            });
        }
    }
    ui.painter().rect_filled(rect, 14, p.well);
    if focused {
        ui.painter()
            .rect_stroke(rect, 14, Stroke::new(1.5, p.accent), StrokeKind::Inside);
    }
    let mut inside = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink(6.0))
            .layout(Layout::top_down(Align::Min)),
    );
    inside.spacing_mut().item_spacing = vec2(4.0, 1.0);
    content(&mut inside);
    (steps, focused)
}

/// The ensembles, the plain staves, and picking the instruments oneself. The
/// arrows stop before picking, which is a stop of its own for Tab, so that it
/// starts from whichever row they chose.
fn choices(ui: &mut Ui, wanted: &mut Wanted, size: Vec2) {
    let id = Id::unique("new-choices");
    if wanted.focus && !ui.is_sizing_pass() {
        wanted.focus = false;
        // On what was picked, the arrows of the choices would replace it.
        let first = match wanted.choice {
            Choice::Picked => Id::unique("new-picked"),
            _ => id,
        };
        ui.memory_mut(|memory| memory.request_focus(first));
        // The arrows can be held to the list only from its second frame on.
        ui.ctx().request_repaint();
    }
    let reveal = std::mem::take(&mut wanted.reveal_choice);
    let all = Choice::all();
    let row = |ui: &mut Ui, wanted: &mut Wanted, choice: Choice| {
        let chosen = wanted.choice == choice;
        let picking = choice == Choice::Picked;
        let item = MenuItem {
            label: choice.name(),
            highlighted: chosen,
            pointer_only: !picking,
            ..MenuItem::default()
        };
        let response = menu_item(ui, &item);
        response
            .widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, choice.name()));
        if reveal && chosen && !picking {
            response.scroll_to_me(None);
        }
        if response.has_focus() {
            let accent = palette_of(ui).accent;
            ui.painter().rect_stroke(
                response.rect,
                8,
                Stroke::new(1.5, accent),
                StrokeKind::Inside,
            );
        }
        if response.clicked() {
            wanted.choose(choice);
            if picking {
                // At the next frame: this one's click would take the focus back.
                wanted.to_search = true;
            } else {
                ui.memory_mut(|memory| memory.request_focus(id));
            }
            ui.ctx().request_repaint();
        }
        keep_enter(ui, &response);
    };
    let (steps, _) = list_box(ui, size, Some(id), tr(Msg::NewEnsemble), |ui| {
        // Picking stands below the scrolled rows, so that it is always seen.
        let height = ui.available_height() - ROW_HEIGHT - RULE_HEIGHT;
        ScrollArea::vertical()
            .id_salt("new-choices-rows")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for &choice in all.iter().filter(|&&choice| choice != Choice::Picked) {
                    row(ui, wanted, choice);
                }
            });
        menu_separator(ui);
        row(ui, wanted, Choice::Picked);
    });
    if steps != 0 {
        // Picking is the last row, which the arrows leave out.
        let last = all.len() - 2;
        let next = match all.iter().position(|&choice| choice == wanted.choice) {
            Some(at) if at <= last => at.saturating_add_signed(steps).min(last),
            // From what was picked, in at the end the arrow comes from.
            _ if steps > 0 => 0,
            _ => last,
        };
        wanted.choose(all[next]);
        wanted.reveal_choice = true;
        ui.ctx().request_repaint();
    }
}

/// The instruments the score is to have, from the top. Those picked can be
/// removed and moved.
fn parts(ui: &mut Ui, wanted: &mut Wanted, size: Vec2) {
    let picking = wanted.choice == Choice::Picked;
    let id = Id::unique("new-picked");
    let reveal = std::mem::take(&mut wanted.reveal_marked);
    let language = interface_names();
    let (mut removed, mut moved) = (None, None);
    let (steps, focused) = list_box(ui, size, picking.then_some(id), tr(Msg::PartsPanel), |ui| {
        let p = palette_of(ui);
        let foot = if picking { CONTROL_HEIGHT + 4.0 } else { 0.0 };
        let height = ui.available_height() - foot;
        ScrollArea::vertical()
            .id_salt("new-parts-rows")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for (at, instrument) in wanted.instruments.iter().enumerate() {
                    let name = instrument.row().name(language);
                    let marked = picking && at == wanted.marked;
                    let sense = if picking {
                        Sense::CLICK
                    } else {
                        Sense::hover()
                    };
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), sense);
                    response
                        .widget_info(|| WidgetInfo::selected(Role::ListItem, true, marked, name));
                    if marked {
                        ui.painter().rect_filled(rect, 8, p.accent_soft);
                        if reveal {
                            response.scroll_to_me(None);
                        }
                    }
                    ui.painter().text(
                        pos2(rect.left() + 10.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        name,
                        style::regular(13.0),
                        p.text,
                    );
                    if !picking {
                        continue;
                    }
                    if response.clicked() {
                        wanted.marked = at;
                        ui.memory_mut(|memory| memory.request_focus(id));
                        ui.ctx().request_repaint();
                    }
                    // Not a stop for Tab: Delete removes the marked row.
                    let button = Rect::from_center_size(
                        pos2(rect.right() - 16.0, rect.center().y),
                        Vec2::splat(24.0),
                    );
                    let remove = ui.interact(button, id.with(at), Sense::CLICK);
                    let label = trf(Msg::PartsRemove, &[("part", name)]);
                    remove.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
                    if remove.hovered() {
                        ui.painter().rect_filled(button, 8, p.item_hover);
                    }
                    icons::paint(ui, Icon::Close, button.center(), 14.0, p.muted);
                    if on_hover_tip(remove, &label, &[]).clicked() {
                        removed = Some(at);
                        ui.memory_mut(|memory| memory.request_focus(id));
                    }
                }
            });
        if picking {
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                for (icon, name, by) in [
                    (Icon::Up, Msg::PartsUp, -1),
                    (Icon::Down, Msg::PartsDown, 1),
                ] {
                    // Not off at the ends: the button would lose the focus
                    // there, and the next Enter would create the score.
                    let response = ui
                        .add_enabled_ui(wanted.instruments.len() > 1, |ui| {
                            icon_button(ui, icon, tr(name))
                        })
                        .inner;
                    if response.clicked() {
                        moved = Some(by);
                    }
                    keep_enter(ui, &response);
                }
            });
        }
    });
    if focused
        && ui.input_mut(|input| {
            input.consume_key(Modifiers::NONE, Key::Delete)
                || input.consume_key(Modifiers::NONE, Key::Backspace)
        })
    {
        removed = Some(wanted.marked);
    }
    let last = wanted.instruments.len().saturating_sub(1);
    if steps != 0 {
        wanted.marked = wanted.marked.saturating_add_signed(steps).min(last);
        wanted.reveal_marked = true;
    }
    if let Some(by) = moved {
        let to = wanted.marked.saturating_add_signed(by).min(last);
        wanted.instruments.swap(wanted.marked, to);
        wanted.marked = to;
        wanted.reveal_marked = true;
    }
    if let Some(at) = removed {
        wanted.remove(at);
    }
    if steps != 0 || moved.is_some() || removed.is_some() {
        ui.ctx().request_repaint();
    }
}

/// The search list of the panel of instruments, to pick from.
fn search(ui: &mut Ui, wanted: &mut Wanted, size: Vec2, composing: bool) {
    let mut chosen = None;
    list_box(ui, size, None, "", |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let height = ui.available_height() - FIELD_HEIGHT - 4.0;
        chosen = wanted.search.show(ui, height, composing);
    });
    if let Some(instrument) = chosen {
        wanted.add(instrument);
        ui.ctx().request_repaint();
    }
}

/// One orientation button: the paper drawn upright or on its side.
fn turn(ui: &mut Ui, wanted: &mut Wanted, landscape: bool) {
    let p = palette_of(ui);
    let name = tr(if landscape {
        Msg::NewLandscape
    } else {
        Msg::NewPortrait
    });
    let chosen = wanted.landscape == landscape;
    let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, name));
    if chosen {
        ui.painter().rect_filled(rect, 10, p.accent_soft);
    }
    // The web's icon, 8 x 13 or 13 x 8 on a 20-unit grid drawn 16 points wide.
    let size = if landscape {
        vec2(13.0, 8.0)
    } else {
        vec2(8.0, 13.0)
    } * 0.8;
    ui.painter().rect_stroke(
        Rect::from_center_size(rect.center(), size),
        CornerRadius::same(1),
        Stroke::new(1.2, if chosen { p.accent_strong } else { p.muted }),
        StrokeKind::Middle,
    );
    if on_hover_tip(response, name, &[]).clicked() {
        wanted.landscape = landscape;
    }
}

/// The button that puts C or its struck form in place of the numbers. Off where
/// neither stands for the metre, with the choice kept for when one does again.
fn abbreviate(ui: &mut Ui, wanted: &mut Wanted) {
    let p = palette_of(ui);
    let name = tr(Msg::TimeAbbreviate);
    let sign = wanted.sign();
    let applies = sign.is_some();
    let on = applies && wanted.abbreviate;
    let sense = if applies {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), sense);
    response.widget_info(|| WidgetInfo::selected(Role::Button, applies, on, name));
    if on {
        ui.painter().rect_filled(rect, 10, p.accent_soft);
    }
    if response.has_focus() {
        ui.painter()
            .rect_stroke(rect, 10, Stroke::new(1.5, p.accent), StrokeKind::Inside);
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        if sign == Some(TimeSymbol::Cut) {
            "¢"
        } else {
            "C"
        },
        style::semibold(15.0),
        match (applies, on) {
            (false, _) => p.faint,
            (true, false) => p.muted,
            (true, true) => p.accent_strong,
        },
    );
    // Enter would also create the score.
    keep_enter(ui, &response);
    if on_hover_tip(response, name, &[]).clicked() {
        wanted.abbreviate = !on;
    }
}

/// Shows the dialog over the window until it is answered.
pub fn show(ctx: &egui::Context, wanted: &mut Wanted) -> Option<Outcome> {
    let text = SheetText {
        heading: tr(Msg::NewTitle),
        description: Some(tr(Msg::NewDescription)),
        cancel: tr(Msg::NewCancel),
        submit: tr(Msg::NewCreate),
    };
    if std::mem::take(&mut wanted.to_search) {
        wanted.search.focus();
        ctx.request_repaint();
    }
    let mut composing = wanted.composing;
    // Asked before the sheet, which keeps only Enter from an input method: the
    // search list has to leave it the arrows too.
    let part_way = ctx.input(|input| {
        input
            .events
            .iter()
            .fold(composing, |held, event| match event {
                egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => !text.is_empty(),
                egui::Event::Ime(egui::ImeEvent::Commit(_)) => false,
                _ => held,
            })
    });
    let lists = (ctx.content_rect().height() - REST).clamp(LISTS_LEAST, full_lists());
    let Sheet {
        cancelled,
        submitted,
        ..
    } = style::sheet_sized(
        ctx,
        "otofu-new-score",
        WIDTH,
        &text,
        &mut composing,
        |_| false,
        |&ready| ready,
        |ui| {
            let p = palette_of(ui);
            let across = ui.available_width();

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                choices(ui, wanted, vec2(CHOICES_WIDTH, lists));
                let rest = across - CHOICES_WIDTH - 8.0;
                if wanted.choice == Choice::Picked {
                    let half = (rest - 8.0) / 2.0;
                    search(ui, wanted, vec2(half, lists), part_way);
                    parts(ui, wanted, vec2(half, lists));
                } else {
                    parts(ui, wanted, vec2(rest, lists));
                }
            });

            let key = ((across - 16.0) * 0.4).floor();
            let time = ((across - 16.0) * 0.36).floor();
            let measures = across - 16.0 - key - time;
            let column = (across - 8.0) / 2.0;
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                well(ui, key, tr(Msg::NewKey), |ui| {
                    let response = select(
                        ui,
                        "new-key",
                        tr(Msg::NewKey),
                        key_name(wanted.fifths),
                        key - 28.0,
                        |ui| {
                            for (fifths, name) in KEYS {
                                let row = MenuItem {
                                    label: tr(name),
                                    checked: wanted.fifths == fifths,
                                    ..MenuItem::default()
                                };
                                if menu_item(ui, &row).clicked() {
                                    wanted.fifths = fifths;
                                    ui.close();
                                }
                            }
                        },
                    );
                    keep_enter(ui, &response);
                });
                well(ui, time, tr(Msg::NewTime), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let field = (time - 28.0 - 18.0 - 7.0 - 32.0) / 2.0;
                        text_field(ui, &mut wanted.beats, tr(Msg::NewBeats), field);
                        ui.label(RichText::new("/").color(p.muted));
                        text_field(ui, &mut wanted.unit, tr(Msg::NewUnit), field);
                        abbreviate(ui, wanted);
                    });
                });
                well(ui, measures, tr(Msg::NewMeasures), |ui| {
                    text_field(
                        ui,
                        &mut wanted.measures,
                        tr(Msg::NewMeasures),
                        measures - 28.0,
                    );
                });
            });
            // The row's own gap to the buttons is the dialog's.
            ui.spacing_mut().item_spacing.y = 16.0;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let inner = column - 28.0;
                well(ui, column, tr(Msg::NewPaper), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let response = select(
                            ui,
                            "new-paper",
                            tr(Msg::NewPaper),
                            PAPERS[wanted.paper].0,
                            inner - 6.0 - 66.0 - 6.0,
                            |ui| {
                                for (index, (name, ..)) in PAPERS.iter().enumerate() {
                                    let row = MenuItem {
                                        label: name,
                                        checked: wanted.paper == index,
                                        ..MenuItem::default()
                                    };
                                    if menu_item(ui, &row).clicked() {
                                        wanted.paper = index;
                                        ui.close();
                                    }
                                }
                            },
                        );
                        keep_enter(ui, &response);
                        ui.spacing_mut().item_spacing.x = 2.0;
                        turn(ui, wanted, false);
                        turn(ui, wanted, true);
                    });
                });
                well(ui, column, tr(Msg::NamesLanguage), |ui| {
                    let response = names_select(ui, "new-names", &mut wanted.names, inner);
                    keep_enter(ui, &response);
                });
            });
            !wanted.instruments.is_empty()
        },
    );
    wanted.composing = composing;
    if cancelled {
        Some(Outcome::Cancel)
    } else if submitted {
        Some(Outcome::Create(wanted.settings()))
    } else {
        None
    }
}
