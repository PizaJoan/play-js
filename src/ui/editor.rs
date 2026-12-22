//! The code editor: egui's text field plus a gutter, highlighting and the edits in `editing`.

use std::time::Duration;

use eframe::egui::{
    Align, Align2, Context, Event, Frame, Id, Key, Modifiers, Pos2, Rangef, Rect, Shape, TextEdit,
    Ui,
    layers::ShapeIdx,
    text::{CCursor, CCursorRange, LayoutJob, TextFormat},
    util::undoer::Undoer,
};
use rust_runjs::compile::Language;

use super::command::{self, Command};
use super::document::Document;
use super::editing::{self, Edit, Selection};
use super::highlight;
use super::theme::{self, Palette};

/// In seconds, a little more than the pause that ends an undo step.
const STEP_PAUSE: f64 = 1.1;

pub struct Editor {
    id: Id,
    /// Input that has to wait for the text field to catch up. See [`Editor::take_keystrokes`].
    waiting: Vec<Event>,
    /// The text field has its own, which also counts every move of the caret as a step.
    history: Undoer<String>,
    /// In the time that egui counts.
    changed_at: f64,
    highlighted: Option<Highlighted>,
    /// 1-based source line to scroll to.
    reveal: Option<u32>,
}

/// The last highlighted text, and everything else its look depends on.
struct Highlighted {
    language: Language,
    dark: bool,
    font_size: f32,
    job: LayoutJob,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caret {
    pub line: usize,
    pub column: usize,
}

pub struct Shown {
    pub changed: bool,
    pub caret: Caret,
    /// Top of each source line, measured from the top of the editor.
    pub line_tops: Vec<f32>,
    pub height: f32,
    /// Where to draw the background of a line so that it ends up under the text.
    backdrop: ShapeIdx,
    lines: Rangef,
}

impl Shown {
    /// From the top of the editor.
    fn line_range(&self, line: u32) -> Option<Rangef> {
        let index = (line as usize).checked_sub(1)?;
        let top = *self.line_tops.get(index)?;
        let bottom = self.line_tops.get(index + 1).unwrap_or(&self.lines.max);
        Some(Rangef::new(top, *bottom))
    }

    pub fn highlight_line(&self, ui: &Ui, line: u32) {
        if let Some(range) = self.line_range(line) {
            let top = ui.max_rect().top();
            let rect = Rect::from_x_y_ranges(
                ui.max_rect().x_range(),
                Rangef::new(top + range.min, top + range.max),
            );
            let fill = Palette::of(ui.visuals()).linked_line;
            ui.painter()
                .set(self.backdrop, Shape::rect_filled(rect, 0.0, fill));
        }
    }
}

impl Editor {
    pub fn new(tab: u64) -> Self {
        Self {
            id: Id::unique(("editor", tab)),
            waiting: Vec::new(),
            history: Undoer::default(),
            changed_at: 0.0,
            highlighted: None,
            reveal: None,
        }
    }

    pub fn focus(&self, ctx: &Context) {
        ctx.memory_mut(|memory| memory.request_focus(self.id));
    }

    pub fn go_to_line(&mut self, ctx: &Context, text: &str, line: u32) {
        let lines = text.split_inclusive('\n').take(line as usize - 1);
        let start = lines.map(str::len).sum();
        self.select(ctx, text, Selection::caret(start));
        self.focus(ctx);
        self.reveal = Some(line);
    }

    fn select(&self, ctx: &Context, text: &str, selection: Selection) {
        let mut state = TextEdit::load_state(ctx, self.id).unwrap_or_default();
        let chars = |at: usize| CCursor::new(text[..at].chars().count());
        let range = CCursorRange::two(chars(selection.anchor), chars(selection.head));
        state.cursor.set_char_range(Some(range));
        state.store(ctx, self.id);
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        document: &mut Document,
        font_size: f32,
        min_height: f32,
    ) -> Shown {
        let edited = self.take_keystrokes(ui, &mut document.text);

        let palette = Palette::of(ui.visuals());
        let font = theme::code_font(font_size);
        let cell = ui.fonts_mut(|fonts| fonts.glyph_width(&font, '0'));
        let area = ui.max_rect();
        let line_count = document.text.split('\n').count();
        let digits = line_count.to_string().len().max(2) as f32;
        let gutter = digits * cell + 26.0;
        let backdrop = ui.painter().add(Shape::Noop);

        let language = document.language;
        let highlighted = &mut self.highlighted;
        let mut layouter = |ui: &Ui, text: &dyn eframe::egui::TextBuffer, width: f32| {
            let mut job = highlight(highlighted, ui, text.as_str(), language, font_size).clone();
            job.wrap.max_width = width;
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        };
        let text_rect = Rect::from_min_max(
            Pos2::new(area.left() + gutter, area.top()),
            Pos2::new(area.right() - 6.0, area.top() + min_height),
        );
        let field = TextEdit::multiline(&mut document.text)
            .id(self.id)
            .frame(Frame::NONE)
            .lock_focus(true)
            .cursor_at_end(false)
            .desired_width(text_rect.width())
            .min_size(text_rect.size())
            .layouter(&mut layouter);
        let output = ui
            .scope_builder(eframe::egui::UiBuilder::new().max_rect(text_rect), |ui| {
                field.show(ui)
            })
            .inner;

        let changed = edited || output.response.changed();
        let now = ui.input(|input| input.time);
        if changed {
            self.changed_at = now;
        }
        self.history.feed_state(now, &document.text);
        if self.history.is_in_flux() {
            let left = (self.changed_at + STEP_PAUSE - now).max(0.0);
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(left));
        }

        let head = output
            .state
            .cursor
            .char_range()
            .map_or(CCursor::default(), |range| range.primary);
        let from_top = output.galley_pos.y - area.top();
        let rows = &output.galley.rows;
        let starts_line = |index: usize| index == 0 || rows[index - 1].ends_with_newline;
        let shown = Shown {
            changed,
            caret: caret(&document.text, head.index.0),
            line_tops: (0..rows.len())
                .filter(|index| starts_line(*index))
                .map(|index| from_top + rows[index].pos.y)
                .collect(),
            height: output.response.rect.height(),
            backdrop,
            lines: Rangef::new(from_top, from_top + output.galley.size().y),
        };

        let focused = output.response.has_focus();
        let line_height = theme::line_height(font_size);
        if focused && let Some(range) = shown.line_range(shown.caret.line as u32) {
            let rect = Rect::from_min_max(
                Pos2::new(area.left(), area.top() + range.min),
                Pos2::new(area.right(), area.top() + range.max),
            );
            let fill = Shape::rect_filled(rect, 0.0, palette.current_line);
            ui.painter().set(backdrop, fill);
        }
        for (index, top) in shown.line_tops.iter().enumerate() {
            let middle = area.top() + top + line_height / 2.0;
            if middle < ui.clip_rect().top() - line_height {
                continue;
            }
            if middle > ui.clip_rect().bottom() + line_height {
                break;
            }
            let is_current = focused && index + 1 == shown.caret.line;
            ui.painter().text(
                Pos2::new(text_rect.left() - 14.0, middle),
                Align2::RIGHT_CENTER,
                index + 1,
                font.clone(),
                if is_current { palette.ink } else { palette.dim },
            );
        }

        // The text field only scrolls to the caret after edits it made itself.
        if edited {
            let caret = output.galley.pos_from_cursor(head);
            ui.scroll_to_rect(caret.translate(output.galley_pos.to_vec2()), None);
        }
        if let Some(range) = self.reveal.take().and_then(|line| shown.line_range(line)) {
            let rect = Rect::from_x_y_ranges(
                area.x_range(),
                Rangef::new(area.top() + range.min, area.top() + range.max),
            );
            if !ui.clip_rect().contains_rect(rect) {
                ui.scroll_to_rect(rect, Some(Align::Center));
            }
        }
        shown
    }

    /// Handles the keystrokes in [`editing`] before the text field sees them.
    ///
    /// Several can arrive in one frame. Once the field has input of its own to handle, the next
    /// of ours waits for the following frame, so that they take effect in the order they came.
    fn take_keystrokes(&mut self, ui: &Ui, text: &mut String) -> bool {
        if !ui.memory(|memory| memory.has_focus(self.id)) {
            self.waiting.clear();
            return false;
        }
        let mut events = std::mem::take(&mut self.waiting);
        ui.input_mut(|input| events.append(&mut input.events));

        let mut edited = false;
        let mut for_field = Vec::with_capacity(events.len());
        let mut field_acts = false;
        let mut events = events.into_iter();
        while let Some(event) = events.next() {
            if let Some(keystroke) = keystroke(&event) {
                if field_acts {
                    self.waiting = std::iter::once(event).chain(events).collect();
                    ui.ctx().request_repaint();
                    break;
                }
                if self.handle(ui.ctx(), text, keystroke) {
                    edited = true;
                    continue;
                }
            }
            field_acts |= acts_on_text(&event);
            for_field.push(event);
        }
        ui.input_mut(|input| input.events = for_field);
        edited
    }

    fn handle(&mut self, ctx: &Context, text: &mut String, keystroke: Keystroke) -> bool {
        let restored = match keystroke {
            Keystroke::Edit(edit) => return self.edit(ctx, text, edit),
            Keystroke::Undo => self.history.undo(text),
            Keystroke::Redo => self.history.redo(text),
        };
        let Some(restored) = restored.cloned() else {
            return false;
        };
        let caret = editing::end_of_change(text, &restored);
        *text = restored;
        self.select(ctx, text, Selection::caret(caret));
        true
    }

    fn edit(&mut self, ctx: &Context, text: &mut String, edit: Edit) -> bool {
        let state = TextEdit::load_state(ctx, self.id).unwrap_or_default();
        let range = state.cursor.char_range().unwrap_or_default();
        let bytes = |cursor: CCursor| {
            let mut chars = text.char_indices();
            chars.nth(cursor.index.0).map_or(text.len(), |(at, _)| at)
        };
        let selection = Selection {
            anchor: bytes(range.secondary),
            head: bytes(range.primary),
        };
        let Some(edited) = editing::apply(edit, text, selection) else {
            return false;
        };
        let is_typing = matches!(edit, Edit::Type(_) | Edit::Enter | Edit::Backspace);
        let own_step = !is_typing || !range.is_empty();
        if own_step {
            self.history.add_undo(text);
        }
        *text = edited.text;
        if own_step {
            self.history.add_undo(text);
        }
        self.select(ctx, text, edited.selection);
        true
    }
}

enum Keystroke {
    Edit(Edit),
    Undo,
    Redo,
}

fn keystroke(event: &Event) -> Option<Keystroke> {
    match event {
        Event::Text(typed) => {
            let mut chars = typed.chars();
            chars
                .next()
                .filter(|_| chars.next().is_none())
                .map(|typed| Keystroke::Edit(Edit::Type(typed)))
        }
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => {
            if let Some(Command::Edit(edit)) = command::for_key(*key, *modifiers) {
                return Some(Keystroke::Edit(edit));
            }
            let ctrl = modifiers.command && !modifiers.alt;
            Some(match key {
                Key::Enter if !modifiers.command && !modifiers.alt => Keystroke::Edit(Edit::Enter),
                Key::Tab if modifiers.is_none() => Keystroke::Edit(Edit::Indent),
                Key::Tab if modifiers.shift_only() => Keystroke::Edit(Edit::Outdent),
                Key::Backspace if modifiers.is_none() => Keystroke::Edit(Edit::Backspace),
                Key::Z if ctrl && !modifiers.shift => Keystroke::Undo,
                Key::Z | Key::Y if ctrl => Keystroke::Redo,
                _ => return None,
            })
        }
        _ => None,
    }
}

/// The text field changes its text or its selection in response.
fn acts_on_text(event: &Event) -> bool {
    match event {
        Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Ime(_) => true,
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => {
            let moves = matches!(
                key,
                Key::ArrowUp
                    | Key::ArrowDown
                    | Key::ArrowLeft
                    | Key::ArrowRight
                    | Key::Home
                    | Key::End
                    | Key::PageUp
                    | Key::PageDown
                    | Key::Backspace
                    | Key::Delete
            );
            moves || modifiers.contains(Modifiers::COMMAND) || modifiers.alt
        }
        _ => false,
    }
}

fn highlight<'a>(
    last: &'a mut Option<Highlighted>,
    ui: &Ui,
    text: &str,
    language: Language,
    font_size: f32,
) -> &'a LayoutJob {
    let dark = ui.visuals().dark_mode;
    let same = |last: &Highlighted| {
        last.language == language
            && last.dark == dark
            && last.font_size == font_size
            && last.job.text == text
    };
    if !last.as_ref().is_some_and(same) {
        let palette = Palette::of(ui.visuals());
        let mut job = LayoutJob {
            keep_trailing_whitespace: true,
            ..LayoutJob::default()
        };
        let format = |color| {
            let mut format = TextFormat::simple(theme::code_font(font_size), color);
            format.line_height = Some(theme::line_height(font_size));
            format
        };
        for (piece, token) in highlight::lex(text, language) {
            job.append(piece, 0.0, format(palette.token(token)));
        }
        if text.is_empty() {
            job.append("", 0.0, format(palette.ink));
        }
        *last = Some(Highlighted {
            language,
            dark,
            font_size,
            job,
        });
    }
    &last.as_ref().expect("just highlighted").job
}

fn caret(text: &str, chars: usize) -> Caret {
    let mut caret = Caret { line: 1, column: 1 };
    for c in text.chars().take(chars) {
        if c == '\n' {
            caret.line += 1;
            caret.column = 1;
        } else {
            caret.column += 1;
        }
    }
    caret
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_counts_lines_and_characters_from_one() {
        let at = |chars| caret("né\n\nx", chars);
        assert_eq!(at(0), Caret { line: 1, column: 1 });
        assert_eq!(at(2), Caret { line: 1, column: 3 });
        assert_eq!(at(4), Caret { line: 3, column: 1 });
        assert_eq!(at(99), Caret { line: 3, column: 2 });
    }
}
