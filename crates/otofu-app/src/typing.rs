//! The in-place text field: a single-line `TextEdit` standing over the ink it
//! replaces, in the same face, and the keys that end the edit.

use eframe::egui::{
    self, Color32, CornerRadius, Event, FontId, ImeEvent, Key, Margin, Modifiers, Pos2, Rect,
    Stroke, StrokeKind, TextEdit, Ui, WidgetInfo,
    accesskit::Role,
    pos2,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
    vec2,
};
use otofu_drawlist::TextAlign;
use otofu_engrave::layout::Source;
use otofu_font::FontLibrary;

use crate::{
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

/// The field over the text being typed, and what it has been through.
#[derive(Default)]
pub struct Field {
    /// The text the state below belongs to, so that editing another starts
    /// afresh.
    session: Option<Source>,
    /// Whether the field has been drawn and focused.
    started: bool,
    /// Whether the field has been focused, which is what makes losing focus
    /// the end of the edit.
    had_focus: bool,
    /// Whether an input method is part-way through a word.
    composing: bool,
}

impl Field {
    /// Whether the field is up and covers the ink, which is then not drawn.
    pub fn started(&self) -> bool {
        self.started
    }

    /// Shows the field over the text the editor is typing, and applies what
    /// ends the edit: Enter or a click elsewhere commits, Escape abandons.
    /// `top_left` is where the page's origin is on the screen.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        top_left: Pos2,
        zoom: f32,
        paper: Color32,
    ) {
        let library = editor.doc().text_fonts().clone();
        let Some(typing) = editor.typing_mut() else {
            *self = Self::default();
            return;
        };
        // The faces reach egui a frame after they are asked for.
        let Some(family) = score_family(ui.ctx(), &library, &typing.font) else {
            return;
        };
        if self.session != Some(typing.source) {
            // The click that opened the text is still being released, and a
            // click away from a field takes its focus; it starts a frame
            // later.
            *self = Self {
                session: Some(typing.source),
                ..Self::default()
            };
            ui.ctx().request_repaint();
            return;
        }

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
        let along = match typing.align {
            TextAlign::Start => 0.0,
            TextAlign::Center => 0.5,
            TextAlign::End => 1.0,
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

        let id = ui.make_persistent_id("typing");
        if !self.started {
            self.started = true;
            // Selected whole: typing over a title more often replaces it than
            // adds to it.
            let mut state = TextEditState::default();
            state.cursor.set_char_range(Some(CCursorRange::two(
                CCursor::new(0),
                CCursor::new(typing.text.chars().count()),
            )));
            state.store(ui.ctx(), id);
            ui.memory_mut(|memory| memory.request_focus(id));
        }

        // Enter that confirms a candidate and Escape that cancels one belong to
        // the input method. macOS does not pass them on (winit swallows the
        // key that produced a preedit or a commit), but an input method that
        // does would end the edit in the middle of a word.
        let composing = &mut self.composing;
        ui.input_mut(|input| {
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
                    key: Key::Enter | Key::Escape,
                    ..
                } => !*composing,
                _ => true,
            });
        });
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            editor.abandon_text();
            *self = Self::default();
            ui.ctx().request_repaint();
            return;
        }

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
                ui.put(
                    rect,
                    TextEdit::singleline(&mut typing.text)
                        .id(id)
                        .font(font)
                        .text_color(p.selected)
                        .frame(egui::Frame::NONE)
                        .margin(Margin::ZERO),
                )
            })
            .inner;
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, tr(Msg::CtxEditText)));

        let focused = response.has_focus();
        if self.had_focus && !focused {
            editor.commit_text();
            *self = Self::default();
            ui.ctx().request_repaint();
        }
        self.had_focus |= focused;
    }
}
