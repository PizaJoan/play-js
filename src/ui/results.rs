//! Draws the results. Only the rows in view are drawn, whatever their number.

use std::collections::{HashMap, HashSet};

use eframe::egui::{
    Align2, Color32, CursorIcon, Event, FontId, Id, Key, Pos2, Rect, Response, Role, Sense, Shape,
    Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    text::{LayoutJob, TextFormat},
    vec2,
};
use rust_runjs::output::{Body, Entry, Level, Table, Value};

use super::outline::{self, Content, Ink, Line, Path, Piece, Placed, Space, Toggle};
use super::theme::{self, Palette};

const CELL_PADDING: f32 = 8.0;

#[derive(Default)]
pub struct Results {
    rows: Vec<Row>,
    /// What is expanded in each row. Kept when the code runs again.
    open: HashMap<usize, HashSet<Path>>,
    /// The lines in `rows` were made for this much space.
    fitted: Option<Fit>,
    /// As of the last time they were shown.
    height: f32,
}

struct Row {
    entry: Entry,
    /// Empty until the row has been fitted.
    lines: Vec<Line>,
    /// Column widths when the entry is a table.
    columns: Vec<f32>,
}

#[derive(Clone, Copy, PartialEq)]
struct Fit {
    width: f32,
    font_size: f32,
}

pub enum Arrangement<'a> {
    InOrder,
    /// Beside the code, given the top of each source line.
    BesideCode(&'a [f32]),
}

#[derive(Default)]
pub struct Shown {
    pub height: f32,
    /// The source line of the row under the pointer.
    pub hovered_line: Option<u32>,
    /// The user asked to go to this source line.
    pub go_to_line: Option<u32>,
    /// For each source line with results in view, the middle of its first row.
    pub groups: Vec<(u32, f32)>,
}

impl Results {
    pub fn clear(&mut self) {
        self.rows.clear();
    }

    pub fn push(&mut self, entry: Entry) {
        self.rows.push(Row {
            entry,
            lines: Vec::new(),
            columns: Vec::new(),
        });
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn height(&self) -> f32 {
        self.height
    }

    /// Fills the width of `ui` from its top.
    pub fn show(&mut self, ui: &Ui, font_size: f32, arrangement: &Arrangement<'_>) -> Shown {
        let metrics = Metrics::new(ui, font_size, self.last_source_line());
        self.fit(ui, &metrics);

        let height = |row: &Row| row.lines.len() as f32 * metrics.line_height;
        let placed = match arrangement {
            Arrangement::InOrder => outline::in_order(self.rows.iter().map(height)),
            Arrangement::BesideCode(line_tops) => {
                let rows: Vec<_> = self
                    .rows
                    .iter()
                    .map(|row| (row.entry.line, height(row)))
                    .collect();
                outline::beside_code(&rows, line_tops)
            }
        };

        let mut shown = Shown {
            height: placed
                .last()
                .map_or(0.0, |last| last.top + height(&self.rows[last.row])),
            ..Shown::default()
        };
        if self.height != shown.height {
            self.height = shown.height;
            ui.ctx().request_repaint();
        }
        let origin = ui.max_rect().min;
        let view = ui.clip_rect().translate(-origin.to_vec2());
        let first = placed.partition_point(|p| p.top + height(&self.rows[p.row]) <= view.top());
        let mut toggled = None;
        for index in first..placed.len() {
            let Placed { row, top } = placed[index];
            if top >= view.bottom() {
                break;
            }
            let line = self.rows[row].entry.line;
            let starts_group = index == 0 || self.rows[placed[index - 1].row].entry.line != line;
            if let (true, Some(line)) = (starts_group, line) {
                let middle = origin.y + top + metrics.line_height / 2.0;
                shown.groups.push((line, middle));
            }
            let at = origin + vec2(0.0, top);
            if let Some(toggle) = self.rows[row].show(ui, &metrics, row, at, &mut shown) {
                toggled = Some((row, toggle));
            }
        }

        if let Some((row, Toggle { path, open })) = toggled {
            let expanded = self.open.entry(row).or_default();
            if open {
                expanded.remove(&path);
            } else {
                expanded.insert(path);
            }
            self.rows[row].lines.clear();
            ui.ctx().request_repaint();
        }
        shown
    }

    fn last_source_line(&self) -> u32 {
        let lines = self.rows.iter().filter_map(|row| row.entry.line);
        lines.max().unwrap_or_default()
    }

    /// Breaks into lines the rows that are new, just toggled, or made for another width.
    fn fit(&mut self, ui: &Ui, metrics: &Metrics) {
        let fit = Fit {
            width: metrics.text_width,
            font_size: metrics.font.size,
        };
        let refit = self.fitted.replace(fit) != Some(fit);
        let nothing_open = HashSet::new();
        for (index, row) in self.rows.iter_mut().enumerate() {
            if !refit && !row.lines.is_empty() {
                continue;
            }
            let mut measure = |c| metrics.advance(ui, c);
            row.lines = outline::outline(
                &row.entry,
                self.open.get(&index).unwrap_or(&nothing_open),
                Space {
                    width: metrics.text_width,
                    indent: metrics.indent,
                    measure: &mut measure,
                },
            );
            if let Body::Table(table) = &row.entry.body {
                let width = metrics.text_width - row.entry.depth as f32 * metrics.indent;
                row.columns =
                    outline::column_widths(table, width, 2.0 * CELL_PADDING, &mut measure);
            }
        }
    }
}

struct Metrics {
    font: FontId,
    line_height: f32,
    /// Advance of every printable ASCII character: the font is monospaced.
    cell: f32,
    indent: f32,
    number_width: f32,
    text_left: f32,
    text_width: f32,
    palette: &'static Palette,
}

impl Metrics {
    fn new(ui: &Ui, font_size: f32, last_source_line: u32) -> Self {
        let font = theme::code_font(font_size);
        let cell = ui.fonts_mut(|fonts| fonts.glyph_width(&font, '0'));
        let digits = last_source_line.to_string().len().max(2);
        let number_width = digits as f32 * cell + 10.0;
        let indent = (font_size * 1.2).round();
        let text_left = number_width + indent + 4.0;
        Self {
            line_height: theme::line_height(font_size),
            cell,
            indent,
            number_width,
            text_left,
            text_width: ui.max_rect().width() - text_left - 6.0,
            palette: Palette::of(ui.visuals()),
            font,
        }
    }

    fn advance(&self, ui: &Ui, c: char) -> f32 {
        if c.is_ascii_graphic() || c == ' ' {
            self.cell
        } else {
            ui.fonts_mut(|fonts| fonts.glyph_width(&self.font, c))
        }
    }

    fn text(&self, ui: &Ui, at: Pos2, pieces: &[Piece]) {
        let mut job = LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        job.break_on_newline = false;
        for piece in pieces {
            let color = match piece.ink {
                Ink::Body => self.palette.ink,
                Ink::Dim => self.palette.dim,
                Ink::Span(kind) => self.palette.span(kind),
            };
            let mut format = TextFormat::simple(self.font.clone(), color);
            format.line_height = Some(self.line_height);
            job.append(&piece.text, 0.0, format);
        }
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        ui.painter().galley(at, galley, self.palette.ink);
    }
}

impl Row {
    /// Returns the toggle that was used.
    fn show(
        &self,
        ui: &Ui,
        metrics: &Metrics,
        index: usize,
        at: Pos2,
        shown: &mut Shown,
    ) -> Option<Toggle> {
        let palette = metrics.palette;
        let height = self.lines.len() as f32 * metrics.line_height;
        let rect = Rect::from_min_size(at, vec2(ui.max_rect().width(), height));
        let id = ui.scope_id().with(index);
        let mut response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, self.entry.to_string()));

        let hovered = ui.rect_contains_pointer(rect);
        let fill = match self.entry.level {
            _ if hovered => palette.linked_line,
            Level::Warn => palette.warn_fill,
            Level::Error => palette.error_fill,
            Level::Result | Level::Log | Level::Info => Color32::TRANSPARENT,
        };
        ui.painter().rect_filled(rect, 0.0, fill);
        self.mark(ui, metrics, at);
        if hovered {
            shown.hovered_line = self.entry.line;
        }
        if let Some(line) = self.entry.line {
            let by_keyboard = response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if line_number(ui, metrics, id, at, line) || by_keyboard {
                shown.go_to_line = Some(line);
            }
        }

        let mut used = None;
        let mut focused = response.has_focus();
        let above = (ui.clip_rect().top() - at.y) / metrics.line_height;
        let below = (ui.clip_rect().bottom() - at.y) / metrics.line_height;
        let in_view =
            above.max(0.0) as usize..(below.ceil().max(0.0) as usize).min(self.lines.len());
        for number in in_view {
            let line = &self.lines[number];
            let top = at.y + number as f32 * metrics.line_height;
            let left = at.x + metrics.text_left + line.indent as f32 * metrics.indent;
            let start = Pos2::new(left, top);
            let to_edge = Rect::from_min_max(
                Pos2::new(
                    left - if line.toggle.is_some() {
                        metrics.indent
                    } else {
                        0.0
                    },
                    top,
                ),
                Pos2::new(rect.right(), top + metrics.line_height),
            );
            if let Some(toggle) = &line.toggle {
                let button = control(ui, to_edge, id.with(&toggle.path), Sense::click());
                if button.clicked() {
                    used = Some(toggle.clone());
                }
                let middle = Pos2::new(left - metrics.indent * 0.55, to_edge.center().y);
                triangle(
                    ui,
                    middle,
                    metrics.font.size * 0.32,
                    toggle.open,
                    palette.dim,
                );
                focused |= button.has_focus();
                response |= button;
            }
            match &line.content {
                Content::Text(pieces) => metrics.text(ui, start, pieces),
                Content::Frame(pieces, source) => {
                    let link = control(ui, to_edge, id.with(("frame", number)), Sense::click());
                    if link.hovered() {
                        shown.hovered_line = Some(*source);
                    }
                    if link.clicked() {
                        shown.go_to_line = Some(*source);
                    }
                    metrics.text(ui, start, pieces);
                    focused |= link.has_focus();
                    response |= link;
                }
                Content::TableHead | Content::TableRow(_) => {
                    if let Body::Table(table) = &self.entry.body {
                        self.table_line(ui, metrics, id.with(number), start, table, &line.content);
                    }
                }
            }
        }

        if response.has_focus() {
            focus_ring(ui, rect);
        }
        if focused && ui.input(|i| i.events.contains(&Event::Copy)) {
            ui.ctx().copy_text(self.entry.to_string());
        }
        response.context_menu(|ui| {
            if ui.button("Copy").clicked() {
                ui.ctx().copy_text(self.entry.to_string());
                ui.close();
            }
        });
        used
    }

    /// A shape for each level, so that telling them apart does not take colour vision.
    fn mark(&self, ui: &Ui, metrics: &Metrics, at: Pos2) {
        let palette = metrics.palette;
        let radius = metrics.font.size * 0.42;
        let centre = at
            + vec2(
                metrics.number_width + metrics.indent / 2.0,
                metrics.line_height / 2.0,
            );
        let letter = |text: &str, color| {
            let font = FontId::monospace(metrics.font.size * 0.75);
            ui.painter()
                .text(centre, Align2::CENTER_CENTER, text, font, color);
        };
        match self.entry.level {
            Level::Log => {}
            Level::Result => {
                let bar = Vec2::new(metrics.cell * 0.9, 1.5);
                for y in [-2.0, 2.0] {
                    let bar = Rect::from_center_size(centre + vec2(0.0, y), bar);
                    ui.painter().rect_filled(bar, 0.0, palette.accent);
                }
            }
            Level::Info => {
                let stroke = Stroke::new(1.0, palette.dim);
                ui.painter().circle_stroke(centre, radius, stroke);
                letter("i", palette.ink);
            }
            Level::Warn => {
                let radius = radius * 1.15;
                let corners = [
                    centre + vec2(0.0, -radius),
                    centre + vec2(radius, radius * 0.8),
                    centre + vec2(-radius, radius * 0.8),
                ];
                let warn = Shape::convex_polygon(corners.into(), palette.warn, Stroke::NONE);
                ui.painter().add(warn);
                letter("!", palette.warn_fill);
            }
            Level::Error => {
                ui.painter().circle_filled(centre, radius, palette.error);
                let arm = radius * 0.45;
                let stroke = Stroke::new(1.5, palette.error_fill);
                for [x, y] in [[arm, arm], [arm, -arm]] {
                    let ends = [centre - vec2(x, y), centre + vec2(x, y)];
                    ui.painter().line_segment(ends, stroke);
                }
            }
        }
    }

    fn table_line(
        &self,
        ui: &Ui,
        metrics: &Metrics,
        id: Id,
        at: Pos2,
        table: &Table,
        content: &Content,
    ) {
        let palette = metrics.palette;
        let width: f32 = self.columns.iter().sum();
        let rect = Rect::from_min_size(at, vec2(width, metrics.line_height));
        let grid = Stroke::new(1.0, palette.divider);
        if matches!(content, Content::TableHead) {
            ui.painter().rect_filled(rect, 0.0, palette.raised);
            ui.painter().hline(rect.x_range(), rect.top(), grid);
        }
        ui.painter().hline(rect.x_range(), rect.bottom(), grid);
        ui.painter().vline(rect.left(), rect.y_range(), grid);

        let mut left = at.x;
        for (column, width) in self.columns.iter().enumerate() {
            let pieces = match content {
                Content::TableRow(row) => {
                    let cell = table.rows[*row][column].as_ref();
                    let spans = cell.map(Value::spans).unwrap_or_default();
                    spans.into_iter().map(Piece::from).collect()
                }
                _ => vec![Piece {
                    text: table.columns[column].clone(),
                    ink: Ink::Body,
                }],
            };
            let full: String = pieces.iter().map(|piece| piece.text.as_str()).collect();
            let inner = width - 2.0 * CELL_PADDING;
            // The width came from summing the same advances, so leave room for rounding.
            let clipped = outline::clip(pieces, inner + 0.5, &mut |c| metrics.advance(ui, c));
            let is_cut = clipped
                .last()
                .is_some_and(|piece| piece.text == "…" && full != "…");
            metrics.text(ui, Pos2::new(left + CELL_PADDING, at.y), &clipped);
            let cell =
                Rect::from_min_size(Pos2::new(left, at.y), vec2(*width, metrics.line_height));
            if is_cut {
                ui.interact(cell, id.with(column), Sense::hover())
                    .on_hover_text(full);
            }
            left += width;
            ui.painter().vline(left, rect.y_range(), grid);
        }
    }
}

fn control(ui: &Ui, rect: Rect, id: Id, sense: Sense) -> Response {
    let response = ui
        .interact(rect, id, sense)
        .on_hover_cursor(CursorIcon::PointingHand);
    if response.has_focus() {
        focus_ring(ui, rect);
    }
    response
}

fn focus_ring(ui: &Ui, rect: Rect) {
    let stroke = Stroke::new(1.5, Palette::of(ui.visuals()).accent);
    ui.painter()
        .rect_stroke(rect, 2.0, stroke, StrokeKind::Inside);
}

/// `true` when clicked.
fn line_number(ui: &Ui, metrics: &Metrics, row: Id, at: Pos2, line: u32) -> bool {
    let rect = Rect::from_min_size(at, vec2(metrics.number_width, metrics.line_height));
    // Not a stop for the Tab key: Enter on the row does the same.
    let number = control(ui, rect, row.with("line"), Sense::CLICK);
    let color = if number.hovered() {
        metrics.palette.accent
    } else {
        metrics.palette.dim
    };
    let right = Pos2::new(rect.right() - 6.0, rect.center().y);
    let text = ui.painter().text(
        right,
        Align2::RIGHT_CENTER,
        line,
        metrics.font.clone(),
        color,
    );
    if number.hovered() {
        ui.painter()
            .hline(text.x_range(), text.bottom() - 1.0, Stroke::new(1.0, color));
    }
    number.clicked()
}

fn triangle(ui: &Ui, centre: Pos2, radius: f32, open: bool, color: Color32) {
    let points = if open {
        [vec2(-1.0, -0.6), vec2(1.0, -0.6), vec2(0.0, 0.8)]
    } else {
        [vec2(-0.6, -1.0), vec2(0.8, 0.0), vec2(-0.6, 1.0)]
    };
    let points = points.map(|point| centre + point * radius).into();
    ui.painter()
        .add(Shape::convex_polygon(points, color, Stroke::NONE));
}
