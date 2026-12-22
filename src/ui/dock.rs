//! Draws the results, below the code or to the right of it.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::Icon;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::window_paddings;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, FontId, HighlightStyle, KeyDownEvent, MouseButton,
    Pixels, Role, ScrollEvent, ScrollStrategy, SharedString, Stateful, StyledText, Window, div, px,
    uniform_list,
};
use rust_runjs::output::{Body, Level, Table, Value};

use super::app::{App, SPLITTER};
use super::command::Command;
use super::look;
use super::outline::{self, Content, Ink, Line, Piece};
use super::results::{CELL_PADDING, Filter, Fit, LineId, Row};
use super::session::Dock;
use super::sidebar;
use super::status;
use super::theme::Color;
use super::widgets::{self, Mark, choice, icon, icon_button};

const BAR_HEIGHT: f32 = 38.0;
const PADDING: f32 = 14.0;
const MARK: f32 = 14.0;
const TOGGLE: f32 = 14.0;
/// Below this width the filters show marks instead of words.
const NARROW: f32 = 270.0;

/// Where things are in a line, from left to right.
#[derive(Clone, Copy)]
struct Columns {
    number: f32,
    /// The start of the text without an indent.
    text: f32,
    indent: f32,
    line_height: f32,
}

/// How wide each character is in the font of the code.
#[derive(Default)]
pub struct Advances {
    of: Option<(FontId, Pixels)>,
    widths: HashMap<char, f32>,
}

impl Advances {
    fn measure(&mut self, font: FontId, size: Pixels, c: char, window: &Window) -> f32 {
        if self.of != Some((font, size)) {
            self.of = Some((font, size));
            self.widths.clear();
        }
        let measure = || window.text_system().layout_width(font, size, c).into();
        *self.widths.entry(c).or_insert_with(measure)
    }
}

/// The space to the right of the sidebar.
pub fn main_width(window: &Window) -> f32 {
    let paddings = window_paddings(window);
    let width = window.viewport_size().width - paddings.left - paddings.right;
    f32::from(width) - sidebar::WIDTH
}

/// What the results have to know about the editor to be beside the code.
#[derive(Clone, Copy, PartialEq)]
pub struct Beside {
    /// Changes with every change to where the lines are.
    version: usize,
    scroll: f64,
    /// From the top of the editor to its first line.
    top: f32,
}

impl App {
    pub(super) fn dock(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let results = self.results(window, cx);
        let bar = self.dock_bar(window, cx);
        let dock = div().size_full().flex().flex_col();
        // The first line of the results has to be as high up as the first line of the code.
        if self.settings.aligned() {
            dock.child(results).child(bar)
        } else {
            dock.child(bar).child(results)
        }
    }

    fn dock_bar(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_narrow = self.results_width(window) < NARROW;
        let theme = self.theme.clone();
        let palette = &theme.palette;
        let playground = &self.tabs.active().playground;
        // A short run would only flicker.
        if !playground.just_started() {
            self.run_state = status::describe(&playground.state).into();
        }
        let results = &playground.results;
        let filters = Filter::EVERY.map(|filter| {
            let (id, name, mark) = match filter {
                Filter::All => ("all", "All", None),
                Filter::Warnings => ("warnings", "Warnings", Some(Mark::Warning)),
                Filter::Errors => ("errors", "Errors", Some(Mark::Error)),
            };
            let count = results.count(filter);
            let button = match mark {
                Some(mark) if is_narrow => {
                    choice(id, count.to_string(), results.filter == filter, palette)
                        .icon(Icon::new(mark))
                        .accessibility_label(format!("{name} {count}"))
                        .tooltip(format!("{name} {count}"))
                }
                _ => choice(
                    id,
                    format!("{name} {count}"),
                    results.filter == filter,
                    palette,
                ),
            };
            button.on_click(cx.listener(move |app, _, _, cx| {
                let results = &mut app.tabs.active_mut().playground.results;
                results.filter = filter;
                results.current = None;
                cx.notify();
            }))
        });
        let places = [
            ("below", Mark::Below, "Results below the code", Dock::Below),
            (
                "right",
                Mark::Right,
                "Results to the right of the code",
                Dock::Right,
            ),
        ];
        let places = places.map(|(id, mark, hint, dock)| {
            let chosen = self.settings.dock == dock;
            icon_button(
                id,
                mark,
                hint,
                Some(Command::MoveResults.shortcut()),
                palette,
            )
            .toggled(chosen)
            .when(chosen, |button| {
                button.bg(palette.hover).text_color(palette.ink)
            })
            .on_click(cx.listener(move |app, _, window, cx| {
                app.change_settings(window, cx, |settings| settings.dock = dock);
            }))
        });
        div()
            .flex_none()
            .h(px(BAR_HEIGHT))
            .pl(px(8.0))
            .pr(px(6.0))
            .flex()
            .items_center()
            .gap(px(2.0))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .gap(px(2.0))
                    .children(filters),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(!is_narrow, |place| place.px(px(8.0)))
                    .truncate()
                    .text_right()
                    .text_size(look::SMALL_TEXT_SIZE)
                    .text_color(palette.dim)
                    .when(!is_narrow, |place| place.child(self.run_state.clone())),
            )
            .children(places)
    }

    /// Computed instead of measured, because the lines have to be broken before they are drawn.
    fn results_width(&mut self, window: &Window) -> f32 {
        let main = main_width(window);
        match self.settings.dock {
            Dock::Below => main,
            Dock::Right => main - main * *self.split() - SPLITTER,
        }
    }

    fn results(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let font = look::code_font(&self.settings);
        let font_size = px(self.settings.font_size);
        let line_height = self.settings.line_height();
        let width = self.results_width(window);
        let beside = self.settings.aligned().then(|| self.beside(cx));
        let line_tops = beside.map(|_| self.line_tops(cx));

        let font_id = window.text_system().resolve_font(&font);
        let mut advances = std::mem::take(&mut self.advances);
        let mut measure = |c| advances.measure(font_id, font_size, c, window);
        let results = &mut self.tabs.active_mut().playground.results;
        let digit = measure('0');
        let digits = results.last_source_line().max(10).ilog10() + 1;
        let number = PADDING + digits as f32 * digit;
        let columns = Columns {
            number,
            text: number + 10.0 + MARK + 8.0,
            indent: (2.0 * digit).max(TOGGLE + 2.0),
            line_height,
        };
        let fit = Fit {
            width: width - columns.text - PADDING,
            indent: columns.indent,
            font_size: font_size.into(),
            font: font.family.to_string(),
        };
        let lines = results.lay_out(fit, line_tops.as_deref(), &mut measure);
        self.advances = advances;

        let is_empty = lines.is_empty();
        let has_keyboard =
            self.results_focus.is_focused(window) && window.last_input_was_keyboard();
        let list = match (beside, line_tops) {
            (Some(beside), Some(_)) => self.beside_code(&lines, beside, columns, window, cx),
            _ => self.below_code(lines.clone(), columns, cx),
        };
        let message = is_empty.then(|| self.nothing_to_show()).flatten();
        let list = div()
            .size_full()
            .font(font)
            .text_size(font_size)
            .line_height(px(line_height))
            .child(list);
        let message = message.map(|message| {
            div()
                .absolute()
                .inset_0()
                .px(px(PADDING))
                .py(px(8.0))
                .text_color(self.theme.palette.dim)
                .child(message)
        });
        self.results_pane(cx)
            .children(message)
            .child(list)
            .when(has_keyboard, |pane| {
                // On top of the lines, because a border would move them.
                let ring = div().absolute().inset_0().border_2();
                pane.child(ring.border_color(self.theme.palette.link))
            })
            .context_menu({
                let app = cx.weak_entity();
                move |menu, _, cx| {
                    let texts = app.upgrade().map(|app| app.read(cx).copyable());
                    let (this, every) = texts.unwrap_or_default();
                    let copy = |name: &'static str, text: Option<String>| {
                        let item = PopupMenuItem::new(name).disabled(text.is_none());
                        item.on_click(move |_, _, cx| {
                            let text = text.clone().unwrap_or_default();
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        })
                    };
                    menu.item(copy("Copy result", this))
                        .item(copy("Copy all results", every))
                }
            })
            .into_any_element()
    }

    /// Everything around the lines: focus and keys.
    fn results_pane(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id("results")
            .role(Role::List)
            .aria_label("Results")
            .track_focus(&self.results_focus)
            .on_key_down(cx.listener(Self::results_key))
            // A click leaves the keyboard in the code.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
    }

    fn nothing_to_show(&self) -> Option<String> {
        let playground = &self.tabs.active().playground;
        let (count, filter) = (playground.results.len(), playground.results.filter);
        match filter {
            Filter::Warnings if count > 0 => Some("No warnings.".to_owned()),
            Filter::Errors if count > 0 => Some("No errors.".to_owned()),
            _ => status::nothing_to_show(&playground.state, &self.settings),
        }
    }

    fn below_code(
        &self,
        lines: Rc<Vec<LineId>>,
        columns: Columns,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let draw = cx.processor(move |app: &mut Self, range: Range<usize>, window, cx| {
            let draw = |at| app.line(at, &lines, columns, window, cx).into_any_element();
            range.map(draw).collect::<Vec<_>>()
        });
        let count = self.tabs.active().playground.results.line_count();
        div()
            .relative()
            .size_full()
            .child(
                uniform_list("lines", count, draw)
                    .size_full()
                    .pb(px(8.0))
                    .track_scroll(&self.results_scroll),
            )
            .vertical_scrollbar(&self.results_scroll)
            .into_any_element()
    }

    /// Scrolls together with the editor.
    fn beside_code(
        &mut self,
        lines: &[LineId],
        beside: Beside,
        columns: Columns,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let line_height = columns.line_height;
        let view = f32::from(window.viewport_size().height);
        self.editor().update(cx, |editor, cx| {
            // The editor has to scroll as far as the results go, and the bar covers some of them.
            let last = lines.len() + (BAR_HEIGHT / line_height).ceil() as usize;
            let beyond = last.saturating_sub(editor.display_map().display_row_count());
            let blank = (view / 2.0 / line_height) as usize;
            let beyond = beyond.max(blank);
            editor.set_scroll_beyond_last_line(Some(beyond), window, cx);
        });

        let top = beside.top + beside.scroll as f32;
        let first = (-top / line_height).max(0.0) as usize;
        let last = first + (view / line_height) as usize + 2;
        let shown = first.min(lines.len())..last.min(lines.len());
        let drawn = shown.map(|at| {
            let y = top + at as f32 * line_height;
            let line = self.line(at, lines, columns, window, cx);
            line.absolute().top(px(y)).left_0().right_0()
        });
        let drawn: Vec<_> = drawn.collect();
        let scroll = cx.listener(move |app, event: &ScrollEvent, _, cx| {
            let by = event.delta.pixel_delta(px(line_height)).y;
            app.editor()
                .update(cx, |editor, cx| editor.scroll_by_y_f64(by.into(), cx));
        });
        // The editor only knows where its lines are once it has been drawn.
        cx.on_next_frame(window, move |app, _, cx| {
            let now = app.beside(cx);
            if app.settings.aligned() && now != beside {
                app.code_top = now.top;
                cx.notify();
            }
        });
        div()
            .id("lines")
            .relative()
            .size_full()
            .on_scroll(scroll)
            .children(drawn)
            .into_any_element()
    }

    fn beside(&self, cx: &gpui_kit::App) -> Beside {
        let editor = self.editor().read(cx);
        let map = editor.display_map();
        let scroll = editor.scroll_y_f64();
        // Something can be above the code, like the search bar.
        let top = || {
            let row = editor.visible_row_range()?.start;
            let row_top = editor.row_bounds(row)?.top();
            let rows_above = map.buffer_line_to_display_row(row) as f32;
            let above = rows_above * f32::from(editor.line_height()?) + scroll as f32;
            let panes_top = self.panes_top.get();
            Some(f32::from(row_top - panes_top) - above)
        };
        Beside {
            version: map.version(),
            scroll,
            top: top().unwrap_or(self.code_top),
        }
    }

    /// Where each source line starts, counted in lines on the screen.
    fn line_tops(&self, cx: &gpui_kit::App) -> Vec<usize> {
        let map = self.editor().read(cx).display_map();
        let lines = 0..map.buffer_line_count();
        lines
            .map(|line| map.buffer_line_to_display_row(line))
            .collect()
    }

    fn line(
        &self,
        at: usize,
        lines: &[LineId],
        columns: Columns,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = &self.theme.palette;
        let results = &self.tabs.active().playground.results;
        let element = div()
            .id(("line", at))
            .relative()
            .w_full()
            .h(px(columns.line_height))
            .whitespace_nowrap();
        let found = lines.get(at).copied().flatten().and_then(|(index, line)| {
            let row = results.row(index)?;
            Some((index, row, line, row.lines.get(line)?))
        });
        let Some((index, row, line_index, line)) = found else {
            return element;
        };
        let is_first = line_index == 0;
        let pointed = self.pointed.and_then(|at| lines.get(at).copied().flatten());
        let pointed = pointed.is_some_and(|(pointed, _)| pointed == index);
        let fill = match row.entry.level {
            Level::Warn => Some(palette.warn_fill),
            Level::Error => Some(palette.error_fill),
            Level::Result | Level::Log | Level::Info => None,
        };
        let source_line = row.entry.line;
        let on_hover = cx.listener(move |app: &mut Self, inside: &bool, _, cx| {
            if *inside {
                app.pointed = Some(at);
                app.linked.set(source_line);
            } else if app.pointed == Some(at) {
                app.pointed = None;
                app.linked.set(None);
            }
            cx.notify();
        });
        let is_current = results.current == Some(index) && self.results_focus.is_focused(window);

        element
            .role(Role::ListItem)
            .aria_label(spoken(row, line, is_first))
            .when_some(line.toggle.as_ref(), |element, toggle| {
                element.aria_expanded(toggle.open)
            })
            .when_some(fill, |element, fill| element.bg(fill))
            .when(pointed || is_current, |element| element.bg(palette.linked))
            .on_hover(on_hover)
            .when(is_first, |element| {
                element
                    .children(source_line.map(|line| self.line_number(line, columns, cx)))
                    .children(self.level_mark(row.entry.level, columns))
            })
            .child(self.content(index, row, line, columns, cx))
    }

    /// Goes to the line in the code when clicked.
    fn line_number(&self, line: u32, columns: Columns, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = &self.theme.palette;
        let ink = palette.ink;
        div()
            .id("number")
            .absolute()
            .left_0()
            .top_0()
            .w(px(columns.number))
            .text_right()
            .text_color(palette.dim)
            .cursor_pointer()
            .hover(move |number| number.text_color(ink).underline())
            .child(line.to_string())
            .on_click(cx.listener(move |app, _, window, cx| {
                cx.stop_propagation();
                app.go_to_line(line, window, cx);
            }))
    }

    /// A different shape for each level, so that telling them apart does not take colour vision.
    fn level_mark(&self, level: Level, columns: Columns) -> Option<impl IntoElement + use<>> {
        let palette = &self.theme.palette;
        let mark = match level {
            Level::Log => return None,
            Level::Result => {
                let equals = div().w(px(MARK)).text_center().text_color(palette.dim);
                equals.child("=").into_any_element()
            }
            Level::Info => icon(Mark::Info, MARK, palette.link).into_any_element(),
            Level::Warn => icon(Mark::Warning, MARK, palette.warn).into_any_element(),
            Level::Error => icon(Mark::Error, MARK, palette.error).into_any_element(),
        };
        let place = div()
            .absolute()
            .left(px(columns.number + 10.0))
            .top_0()
            .bottom_0()
            .flex()
            .items_center();
        Some(place.child(mark))
    }

    fn content(
        &self,
        index: usize,
        row: &Row,
        line: &Line,
        columns: Columns,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = &self.theme.palette;
        let level = row.entry.level;
        let left = columns.text + line.indent as f32 * columns.indent;
        let content = div()
            .id("content")
            .h_full()
            .ml(px(left - columns.indent))
            .pl(px(columns.indent));
        match &line.content {
            Content::Text(pieces) => {
                let content = content.child(self.styled(pieces, level));
                let Some(toggle) = line.toggle.clone() else {
                    return content;
                };
                let mark = if toggle.open {
                    Mark::Open
                } else {
                    Mark::Closed
                };
                let chevron = div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .child(icon(mark, TOGGLE, palette.dim));
                content
                    .cursor_pointer()
                    .child(chevron)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        let results = &mut app.tabs.active_mut().playground.results;
                        results.toggle(index, toggle.clone());
                        cx.notify();
                    }))
            }
            Content::Frame(pieces, line) => {
                let line = *line;
                content
                    .cursor_pointer()
                    .hover(|frame| frame.underline())
                    .child(self.styled(pieces, level))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.go_to_line(line, window, cx);
                    }))
            }
            Content::TableHead => {
                let Body::Table(table) = &row.entry.body else {
                    return content;
                };
                let names = table.columns.iter().zip(&row.columns).enumerate();
                let cells = names.map(|(at, (name, width))| {
                    let pieces = vec![Piece {
                        text: name.clone(),
                        ink: Ink::Dim,
                    }];
                    self.cell(at, pieces, *width, level)
                });
                content.child(div().flex().children(cells))
            }
            Content::TableRow(number) => {
                let Body::Table(table) = &row.entry.body else {
                    return content;
                };
                let cells = cells(table, *number).zip(&row.columns).enumerate();
                let cells = cells.map(|(at, (pieces, width))| {
                    let cell = self.cell(at, pieces, *width, level);
                    cell.border_t_1().border_color(palette.edge)
                });
                content.child(div().h_full().flex().children(cells))
            }
        }
    }

    fn cell(&self, at: usize, pieces: Vec<Piece>, width: f32, level: Level) -> Stateful<Div> {
        let full: String = pieces.iter().map(|piece| piece.text.as_str()).collect();
        let known = |c: char| self.advances.widths.get(&c).copied().unwrap_or_default();
        let room = width - CELL_PADDING;
        // Half a pixel, because the widths were added up in another order.
        let shown = outline::clip(pieces, room + 0.5, &mut { known });
        let is_cut = shown.last().is_some_and(|piece| piece.text == "…");
        div()
            .id(("cell", at))
            .flex_none()
            .w(px(width))
            .pr(px(CELL_PADDING))
            .overflow_hidden()
            .child(self.styled(&shown, level))
            .when(is_cut, |cell| cell.tooltip(widgets::tooltip(full)))
    }

    fn styled(&self, pieces: &[Piece], level: Level) -> StyledText {
        let palette = &self.theme.palette;
        let color = |ink| match ink {
            Ink::Body => match level {
                Level::Warn => palette.warn,
                Level::Error => palette.error,
                Level::Result | Level::Log | Level::Info => palette.ink,
            },
            Ink::Dim => palette.dim,
            Ink::Span(kind) => self.theme.span(kind),
        };
        let mut text = String::new();
        let mut runs = Vec::new();
        for piece in pieces {
            let start = text.len();
            text.push_str(&piece.text);
            let color: Color = color(piece.ink);
            let style = HighlightStyle::color(color.into());
            runs.push((start..text.len(), style));
        }
        StyledText::new(text).with_highlights(runs)
    }

    fn results_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let results = &mut self.tabs.active_mut().playground.results;
        if keystroke.modifiers.control && keystroke.key == "c" {
            if let Some(text) = self.copyable().0 {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            return cx.stop_propagation();
        }
        if keystroke.modifiers.modified() {
            return;
        }
        let top = match keystroke.key.as_str() {
            "up" => results.move_current(-1),
            "down" => results.move_current(1),
            "home" => results.move_current(isize::MIN),
            "end" => results.move_current(isize::MAX),
            "right" => {
                results.open_current(true);
                None
            }
            "left" => {
                results.open_current(false);
                None
            }
            "enter" | "space" => {
                let row = results.current.and_then(|row| results.row(row));
                let line = row.and_then(|row| row.entry.line);
                if let Some(line) = line {
                    self.go_to_line(line, window, cx);
                }
                None
            }
            "escape" => {
                self.focus_editor(window, cx);
                None
            }
            _ => return,
        };
        cx.stop_propagation();
        if let Some(top) = top {
            self.reveal_result(top, window, cx);
        }
        let results = &self.tabs.active().playground.results;
        let row = results.current.and_then(|row| results.row(row));
        self.linked.set(row.and_then(|row| row.entry.line));
        cx.notify();
    }

    /// Scrolls so that the line `at` of the results can be seen.
    fn reveal_result(&self, at: usize, window: &Window, cx: &mut Context<Self>) {
        self.results_scroll
            .scroll_to_item(at, ScrollStrategy::Nearest);
        if self.settings.aligned() {
            let line_height = f64::from(self.settings.line_height());
            let view = f64::from(f32::from(window.viewport_size().height)) / 2.0;
            let top = at as f64 * line_height;
            self.editor().update(cx, |editor, cx| {
                let scroll = -editor.scroll_y_f64();
                if top < scroll || top + line_height > scroll + view {
                    editor.set_scroll_y_f64(-(top - view / 2.0).max(0.0), cx);
                }
            });
        }
    }

    /// The text of the result that the pointer or else the keyboard is on, and of every result
    /// that is shown.
    fn copyable(&self) -> (Option<String>, Option<String>) {
        let results = &self.tabs.active().playground.results;
        let pointed = self.pointed.and_then(|at| results.row_at(at));
        let row = pointed.or(results.current).and_then(|row| results.row(row));
        let this = row.map(|row| row.entry.to_string());
        let every: Vec<_> = results.shown().map(|row| row.entry.to_string()).collect();
        (this, (!every.is_empty()).then(|| every.join("\n")))
    }
}

fn cells(table: &Table, row: usize) -> impl Iterator<Item = Vec<Piece>> {
    let cells = table.rows[row].iter();
    cells.map(|cell| {
        let spans = cell.as_ref().map(Value::spans).unwrap_or_default();
        spans.into_iter().map(Piece::from).collect()
    })
}

/// What a screen reader says for a line.
fn spoken(row: &Row, line: &Line, is_first: bool) -> SharedString {
    let text = |pieces: &[Piece]| pieces.iter().map(|piece| piece.text.as_str()).collect();
    let content: String = match (&line.content, &row.entry.body) {
        (Content::Text(pieces) | Content::Frame(pieces, _), _) => text(pieces),
        (Content::TableHead, Body::Table(table)) => table.columns.join(", "),
        (Content::TableRow(number), Body::Table(table)) => {
            let cells = cells(table, *number).map(|cell| text(&cell));
            cells.collect::<Vec<String>>().join(", ")
        }
        _ => String::new(),
    };
    let level = match row.entry.level {
        _ if !is_first => "",
        Level::Result | Level::Log => "",
        Level::Info => "Info: ",
        Level::Warn => "Warning: ",
        Level::Error => "Error: ",
    };
    match row.entry.line.filter(|_| is_first) {
        Some(line) => format!("Line {line}. {level}{content}").into(),
        None => format!("{level}{content}").into(),
    }
}
