//! The in-place text field: a single-line `TextEdit` standing over the ink it
//! replaces, in the same face, and the keys that end the edit or move the field
//! to the next note.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Event, EventFilter, FontFamily, FontId, ImeEvent,
    Key, Margin, Modifiers, Pos2, Rect, Stroke, StrokeKind, TextEdit, Ui, WidgetInfo,
    accesskit::Role,
    pos2,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
    vec2,
};
use otofu_drawlist::TextAlign;
use otofu_engrave::layout::Source;
use otofu_font::FontLibrary;
use otofu_session::{Leave, TypePlace, chord_name_paste, lyric_paste};

use crate::{
    dialogs::text::drop_opening_key,
    editor::{Editor, Typing},
    i18n::{Msg, tr},
    style::{palette_of, score_family},
};

/// Room left after the last letter for the caret to stand in.
const CARET_ROOM: f32 = 2.0;

/// The size of the field's font, in points: the page sets a run by the cap
/// height of its first face, and egui sets a font by its em.
pub fn font_size(typing: &Typing, library: &FontLibrary, zoom: f32) -> f32 {
    let cap = library
        .cap_height_in(Some(&typing.font.family))
        .filter(|cap| *cap > 0.0)
        .unwrap_or(1.0);
    typing.size / cap * zoom
}

/// Which edit the state of a [`Field`] belongs to.
#[derive(Clone, Copy, PartialEq)]
enum Edit {
    Text(Source),
    /// A field that goes along the notes stays one edit as it moves, so that
    /// it keeps the focus and with it the input method.
    Along(u64),
}

/// What a key asks of a field along the notes.
enum Asked {
    Abandon,
    Leave(Leave),
}

/// The field over the text being typed, and what it has been through.
#[derive(Default)]
pub struct Field {
    /// The edit the state below belongs to, so that another starts afresh.
    session: Option<Edit>,
    /// Whether the field has been drawn and focused.
    started: bool,
    /// Whether the field has been focused, which is what makes losing focus
    /// the end of the edit.
    had_focus: bool,
    /// Whether an input method is part-way through a word.
    composing: bool,
    /// The stop of a field along the notes that the cursor was set for.
    stop: u64,
    /// The face last drawn in, for the frame in which another is still loading.
    family: Option<FontFamily>,
    /// Events that came after a key which may move the field, for the next
    /// frame.
    held: Vec<Event>,
    /// Whether the key that opened a field along the notes is still down.
    key_down: bool,
}

impl Field {
    /// Whether the field is up and covers the ink, which is then not drawn.
    pub fn started(&self) -> bool {
        self.started
    }

    /// Shows the field over the text the editor is typing, and applies what
    /// ends the edit: Enter or a click elsewhere commits, Escape abandons.
    /// A field along the notes also moves with its keys and takes in the text
    /// as it is typed. `top_left` is where the page's origin is on the screen.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        top_left: Pos2,
        zoom: f32,
        paper: Color32,
    ) {
        let library = editor.doc().text_fonts().clone();
        let Some(typing) = editor.typing() else {
            *self = Self::default();
            return;
        };
        // Only playback turns the page from under a field, which the other
        // turns end first.
        if typing
            .along
            .as_ref()
            .is_some_and(|along| along.page != editor.index())
        {
            self.end(ui, editor, Editor::commit_text);
            return;
        }
        let edit = match &typing.along {
            Some(along) => Edit::Along(along.run),
            None => Edit::Text(typing.source),
        };
        if let Some(along) = &typing.along {
            let opener = match along.at {
                TypePlace::Syllable { .. } => Key::V,
                TypePlace::ChordName { .. } => Key::K,
            };
            // Read before anything can end the frame early: the first frame of
            // a field holds the press that asked for it.
            let opening = self.session != Some(edit);
            drop_opening_key(ui.ctx(), opener, &mut self.key_down, opening);
        }
        // The faces reach egui a frame after they are asked for. A field in
        // use is drawn meanwhile, or it would lose the focus.
        let loaded = score_family(ui.ctx(), &library, &typing.font);
        let Some(family) = loaded.or_else(|| self.family.clone()) else {
            return;
        };
        if self.session != Some(edit) {
            // The click that opened the text is still being released, and a
            // click away from a field takes its focus; it starts a frame
            // later.
            *self = Self {
                session: Some(edit),
                key_down: self.key_down,
                ..Self::default()
            };
            ui.ctx().request_repaint();
            return;
        }
        self.family = Some(family.clone());

        let id = ui.make_persistent_id("typing");
        if !self.started {
            self.started = true;
            if typing.along.is_none() {
                // Selected whole: typing over a title more often replaces it
                // than adds to it.
                restart(ui.ctx(), id, &typing.text, true);
            } else {
                // The keys are locked to the field from its second frame on.
                ui.ctx().request_repaint();
            }
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        self.follow(ui.ctx(), id, editor);

        let place = editor
            .typing()
            .and_then(|typing| typing.along.as_ref())
            .map(|along| along.at);
        let moving = place.is_some();
        let asked = self.take_keys(ui, id, editor);
        if !moving {
            if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
                self.end(ui, editor, Editor::abandon_text);
                return;
            }
        } else if let Some(asked) = asked {
            match asked {
                Asked::Abandon => editor.abandon_text(),
                Asked::Leave(leave) => editor.type_on(leave),
            }
            self.follow(ui.ctx(), id, editor);
            ui.ctx().request_repaint();
        }
        let Some(typing) = editor.typing_mut() else {
            self.end(ui, editor, |_| {});
            return;
        };
        let family = score_family(ui.ctx(), &library, &typing.font).unwrap_or(family);

        let p = palette_of(ui);
        let font = FontId::new(font_size(typing, &library, zoom), family);
        let painter = ui.painter();
        // The field is as tall as its font's line, with its baseline where
        // the ink's is, and as wide as its text. It grows from the ink's
        // anchor, so a centred title grows both ways.
        let line = painter.layout_no_wrap("H".into(), font.clone(), Color32::PLACEHOLDER);
        let ascent = line.rows[0].glyphs[0].pos.y;
        let text_width = painter
            .layout_no_wrap(typing.text.clone(), font.clone(), Color32::PLACEHOLDER)
            .size()
            .x;
        let width = text_width.max(font.size * 2.0) + CARET_ROOM;
        let (align, along) = match typing.align {
            TextAlign::Start => (Align::Min, 0.0),
            TextAlign::Center => (Align::Center, 0.5),
            TextAlign::End => (Align::Max, 1.0),
        };
        let anchor_x = typing.rect.left + (typing.rect.right - typing.rect.left) * along;
        let baseline = typing.rect.top + typing.size;
        let rect = Rect::from_min_size(
            pos2(
                top_left.x + anchor_x * zoom - width * along,
                top_left.y + baseline * zoom - ascent,
            ),
            vec2(width, line.size().y),
        );

        ui.painter().rect(
            rect,
            CornerRadius::ZERO,
            paper,
            Stroke::new(1.0, p.selected),
            StrokeKind::Outside,
        );
        let response = ui
            .scope(|ui| {
                let visuals = ui.visuals_mut();
                visuals.selection.bg_fill = p.selected.gamma_multiply(0.25);
                visuals.selection.stroke = Stroke::new(1.0, p.selected);
                let mut field = TextEdit::singleline(&mut typing.text)
                    .id(id)
                    .font(font)
                    .text_color(p.selected)
                    .frame(egui::Frame::NONE)
                    .margin(Margin::ZERO);
                if moving {
                    // A field is wider than a short syllable, so the text is
                    // set in it as the syllable is, not from its left edge.
                    field = field.align(Align2([align, Align::Min]));
                    // Tab, the arrows and Escape would otherwise take the
                    // focus off the field.
                    field = field.event_filter(EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    });
                }
                ui.put(rect, field)
            })
            .inner;
        let name = match place {
            Some(TypePlace::Syllable { .. }) => Msg::CtxLyrics,
            Some(TypePlace::ChordName { .. }) => Msg::CtxChordNames,
            None => Msg::CtxEditText,
        };
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, tr(name)));
        // An input method would take the repeats as a composition, and the
        // release with them, so it stays off until the key is up.
        if self.key_down {
            ui.ctx().output_mut(|output| output.ime = None);
        }

        let focused = response.has_focus();
        if self.had_focus && !focused {
            self.end(ui, editor, Editor::commit_text);
            return;
        }
        self.had_focus |= focused;

        // Nothing is cut or applied while an input method is composing.
        let changed = !self.composing
            && editor.typing().is_some_and(|typing| {
                typing
                    .along
                    .as_ref()
                    .is_some_and(|along| along.was != typing.text)
            });
        if changed {
            editor.type_on(Leave::Stay);
            match editor.typing().and_then(|typing| typing.along.as_ref()) {
                // The status line, drawn already, may have changed too.
                Some(_) => ui.ctx().request_repaint(),
                None => self.end(ui, editor, |_| {}),
            }
        }
    }

    /// Ends the edit as `last` says, and lets go of the focus.
    fn end(&mut self, ui: &Ui, editor: &mut Editor, last: impl FnOnce(&mut Editor)) {
        last(editor);
        let id = ui.make_persistent_id("typing");
        ui.memory_mut(|memory| memory.surrender_focus(id));
        *self = Self::default();
        ui.ctx().request_repaint();
    }

    /// Starts the cursor and the field's undo afresh where the field along the
    /// notes has been given another place or text.
    fn follow(&mut self, ctx: &egui::Context, id: egui::Id, editor: &Editor) {
        let Some(typing) = editor.typing() else {
            return;
        };
        let Some(along) = &typing.along else { return };
        if along.stop != self.stop {
            self.stop = along.stop;
            restart(ctx, id, &typing.text, along.whole);
        }
    }

    /// Takes from this frame's events what is not the text field's: the keys
    /// of a composition, and in a field along the notes the keys that move it.
    fn take_keys(&mut self, ui: &Ui, id: egui::Id, editor: &Editor) -> Option<Asked> {
        let along = editor.typing().filter(|typing| typing.along.is_some());
        let chords = matches!(
            along.and_then(|typing| typing.along.as_ref()),
            Some(found) if matches!(found.at, TypePlace::ChordName { .. })
        );
        let length = along.map_or(0, |typing| typing.text.chars().count());
        let range = TextEditState::load(ui.ctx(), id).and_then(|state| state.cursor.char_range());
        let selected = range.is_some_and(|range| range.primary.index != range.secondary.index);
        // Whether a paste takes the place of all that the field holds.
        let replaces_all = range.map_or(0, |range| {
            range.primary.index.0.abs_diff(range.secondary.index.0)
        }) == length;
        // Where the cursor stands, with nothing selected.
        let cursor = range
            .filter(|_| !selected)
            .map(|range| range.primary.index.0);

        let mut events = std::mem::take(&mut self.held);
        ui.input_mut(|input| events.append(&mut input.events));
        let mut events = events.into_iter().peekable();
        let mut kept = Vec::new();
        let mut asked = None;
        // Whether an event kept for this frame may change the text or cursor.
        let mut dirty = false;
        while let Some(event) = events.next() {
            match &event {
                Event::Ime(ImeEvent::Preedit { text, .. }) => self.composing = !text.is_empty(),
                Event::Ime(ImeEvent::Commit(_)) => self.composing = false,
                // They belong to the input method. macOS does not pass them on
                // (winit swallows the key that produced a preedit or a
                // commit), but an input method that does would end the edit or
                // move the field in the middle of a word.
                Event::Key { pressed: true, .. } if self.composing => continue,
                Event::Text(text)
                    if self.composing && matches!(text.as_str(), " " | "\u{3000}") =>
                {
                    continue;
                }
                _ => {}
            }
            if along.is_none() {
                kept.push(event);
                continue;
            }
            match event {
                // The selection was read before the events of this frame, so
                // what changes it has to be seen first.
                Event::Paste(text) if dirty => {
                    self.held.push(Event::Paste(text));
                    self.held.extend(events.by_ref());
                    break;
                }
                Event::Paste(text) => kept.push(Event::Paste(match chords {
                    true => chord_name_paste(&text, replaces_all),
                    false => lyric_paste(&text, replaces_all),
                })),
                Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    repeat,
                    modifiers,
                } => {
                    // With an input method on, the logical key can be anything.
                    let pressed = physical_key.unwrap_or(key);
                    if let Some(inside) = inside_syllable(key, pressed, modifiers, events.peek()) {
                        // In place of the text the system makes of the press,
                        // where it makes one.
                        events.next_if(|next| matches!(next, Event::Text(_)));
                        // A chord name has nothing to keep together.
                        if !chords {
                            kept.push(Event::Text(inside.to_owned()));
                        }
                    } else {
                        let found = match pressed {
                            Key::Escape => Some((Asked::Abandon, None)),
                            Key::Enter => Some((Asked::Leave(Leave::End), None)),
                            Key::Tab if modifiers.is_none() => {
                                Some((Asked::Leave(Leave::NextBar), None))
                            }
                            Key::Tab if modifiers.shift_only() => {
                                Some((Asked::Leave(Leave::PreviousBar), None))
                            }
                            Key::ArrowDown if modifiers.is_none() => {
                                Some((Asked::Leave(Leave::VerseDown), None))
                            }
                            Key::ArrowUp if modifiers.is_none() => {
                                Some((Asked::Leave(Leave::VerseUp), None))
                            }
                            Key::ArrowLeft if modifiers.is_none() => {
                                Some((Asked::Leave(Leave::Previous), Some(0)))
                            }
                            Key::ArrowRight if modifiers.is_none() => {
                                Some((Asked::Leave(Leave::Next), Some(length)))
                            }
                            // Held down to delete, it stops at the start
                            // rather than go on into the notes before.
                            Key::Backspace if modifiers.is_none() && !repeat => {
                                Some((Asked::Leave(Leave::Join), Some(0)))
                            }
                            Key::Space if modifiers.shift_only() => {
                                Some((Asked::Leave(Leave::Previous), None))
                            }
                            _ => None,
                        };
                        let event = Event::Key {
                            key,
                            physical_key,
                            pressed: true,
                            repeat,
                            modifiers,
                        };
                        match found {
                            // What came before it is to be seen first.
                            Some(_) if dirty => {
                                self.held.push(event);
                                self.held.extend(events.by_ref());
                                break;
                            }
                            Some((found, at)) if at.is_none_or(|at| cursor == Some(at)) => {
                                if pressed == Key::Space {
                                    events.next_if(|next| matches!(next, Event::Text(_)));
                                }
                                asked = Some(found);
                                self.held.extend(events.by_ref());
                                break;
                            }
                            _ => kept.push(event),
                        }
                    }
                }
                other => kept.push(other),
            }
            // What replaces a selection reaches the session by itself. A space
            // typed over a syllable moves on from it, but one more in the same
            // text would take the syllable out.
            if selected
                && matches!(
                    kept.last(),
                    Some(
                        Event::Text(_)
                            | Event::Paste(_)
                            | Event::Cut
                            | Event::Key {
                                key: Key::Backspace | Key::Delete,
                                pressed: true,
                                ..
                            }
                    )
                )
            {
                self.held.extend(events.by_ref());
                break;
            }
            dirty |= matches!(
                kept.last(),
                Some(
                    Event::Text(_)
                        | Event::Paste(_)
                        | Event::Cut
                        | Event::Ime(_)
                        | Event::Key { pressed: true, .. }
                )
            );
        }
        ui.input_mut(|input| input.events = kept);
        if !self.held.is_empty() {
            ui.ctx().request_repaint();
        }
        asked
    }
}

/// The character a press puts inside a syllable, where typing the key alone
/// would cut the text there. `next` is the event after the press, which holds
/// the text the system makes of it, where it makes one.
fn inside_syllable(
    key: Key,
    physical: Key,
    modifiers: Modifiers,
    next: Option<&Event>,
) -> Option<&'static str> {
    if modifiers.shift || modifiers.mac_cmd {
        return None;
    }
    // Option+Space on a Mac, Alt+Space or Ctrl+Space elsewhere.
    if physical == Key::Space && modifiers.alt != modifiers.ctrl {
        return Some("\u{a0}");
    }
    // Ctrl with Alt is AltGr, which types characters of its own.
    if !modifiers.alt || modifiers.ctrl {
        return None;
    }
    // Layouts have "-" on different keys, so the text tells which was pressed.
    let dash = match next {
        Some(Event::Text(text)) => matches!(text.as_str(), "-" | "\u{2013}"),
        _ => key == Key::Minus,
    };
    dash.then_some("\u{2013}")
}

/// A fresh state for the text field, so that its undo does not reach back to
/// another text: the whole of `text` selected, or the cursor at its end.
fn restart(ctx: &egui::Context, id: egui::Id, text: &str, whole: bool) {
    let end = CCursor::new(text.chars().count());
    let start = if whole { CCursor::new(0) } else { end };
    let mut state = TextEditState::default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::two(start, end)));
    state.store(ctx, id);
}
