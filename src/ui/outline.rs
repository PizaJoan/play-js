//! The lines of text each result takes up and where they go. No drawing.

use std::collections::HashSet;

use rust_runjs::output::{
    Body, Entry, Exception, Key, Level, Property, Span, SpanKind, Table, Value,
};

/// Which value inside an entry: the index at each level. Empty for the entry itself.
pub type Path = Vec<usize>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    Body,
    Dim,
    Span(SpanKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub ink: Ink,
}

impl Piece {
    fn new(text: impl Into<String>, ink: Ink) -> Self {
        Self {
            text: text.into(),
            ink,
        }
    }
}

impl From<Span> for Piece {
    fn from(span: Span) -> Self {
        Self::new(span.text, Ink::Span(span.kind))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Where the text starts, in steps of [`Space::indent`]. A toggle sits one step before it.
    pub indent: usize,
    pub toggle: Option<Toggle>,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toggle {
    pub path: Path,
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text(Vec<Piece>),
    /// A stack frame and the source line it points at.
    Frame(Vec<Piece>, u32),
    TableHead,
    TableRow(usize),
}

pub struct Space<'a> {
    pub width: f32,
    pub indent: f32,
    pub measure: &'a mut dyn FnMut(char) -> f32,
}

pub fn outline<'a>(entry: &Entry, open: &'a HashSet<Path>, space: Space<'a>) -> Vec<Line> {
    let mut outliner = Outliner {
        open,
        space,
        lines: Vec::new(),
    };
    outliner.entry(entry);
    outliner.lines
}

struct Outliner<'a> {
    open: &'a HashSet<Path>,
    space: Space<'a>,
    lines: Vec<Line>,
}

impl Outliner<'_> {
    fn entry(&mut self, entry: &Entry) {
        let indent = entry.depth;
        match &entry.body {
            Body::Values(values) => self.values(values, entry.level, indent),
            Body::Uncaught(value) => {
                let mut pieces = vec![Piece::new("Uncaught ", Ink::Span(SpanKind::Error))];
                pieces.extend(value.spans().into_iter().map(Piece::from));
                match value {
                    Value::Error(error) => {
                        self.wrapped(indent, pieces);
                        self.frames(error, indent + 1);
                    }
                    _ => self.node(pieces, value, vec![], indent),
                }
            }
            Body::Table(table) => {
                let rows = (0..table.rows.len()).map(Content::TableRow);
                let contents = std::iter::once(Content::TableHead).chain(rows);
                self.lines.extend(contents.map(|content| Line {
                    indent,
                    toggle: None,
                    content,
                }));
            }
        }
    }

    fn values(&mut self, values: &[Value], level: Level, indent: usize) {
        let mut pieces = Vec::new();
        for (index, value) in values.iter().enumerate() {
            if index > 0 {
                pieces.push(Piece::new(" ", Ink::Body));
            }
            match value {
                Value::String(text) if level != Level::Result => {
                    pieces.push(Piece::new(text, Ink::Body));
                }
                _ => pieces.extend(value.literal_spans().into_iter().map(Piece::from)),
            }
        }

        let expandable = || {
            let values = values.iter().enumerate();
            values.filter(|(_, value)| is_expandable(value))
        };
        if expandable().next().is_none() {
            return self.wrapped(indent, pieces);
        }
        let open = self.open.contains(&vec![]);
        self.clipped(indent + 1, vec![], open, pieces);
        if !open {
            return;
        }
        let only = expandable().count() == 1;
        for (index, value) in expandable() {
            if only {
                self.children(value, vec![index], indent + 2);
            } else {
                let pieces = value.spans().into_iter().map(Piece::from).collect();
                self.node(pieces, value, vec![index], indent + 1);
            }
        }
    }

    /// A value on its own line, with a toggle when there is more to show.
    fn node(&mut self, pieces: Vec<Piece>, value: &Value, path: Path, indent: usize) {
        if !is_expandable(value) {
            return self.wrapped(indent + 1, pieces);
        }
        let open = self.open.contains(&path);
        self.clipped(indent + 1, path.clone(), open, pieces);
        if open {
            self.children(value, path, indent + 2);
        }
    }

    fn children(&mut self, value: &Value, path: Path, indent: usize) {
        match value {
            Value::Object(object) => {
                self.properties(&object.properties, &path, indent - 1);
                if object.omitted > 0 {
                    let text = format!("{} more not shown", object.omitted);
                    self.wrapped(indent, vec![Piece::new(text, Ink::Dim)]);
                }
            }
            Value::Error(error) => {
                self.frames(error, indent);
                self.properties(&error.properties, &path, indent - 1);
            }
            Value::String(_) | Value::Atom(..) => {}
        }
    }

    fn properties(&mut self, properties: &[Property], path: &Path, indent: usize) {
        for (index, property) in properties.iter().enumerate() {
            let punctuation = Ink::Span(SpanKind::Punctuation);
            let mut pieces = match &property.key {
                Key::Position => vec![Piece::new(format!("{index}: "), punctuation)],
                Key::Name(name) => vec![
                    Piece::new(name, Ink::Span(SpanKind::Key)),
                    Piece::new(": ", punctuation),
                ],
                Key::Symbol(symbol) => vec![
                    Piece::new(format!("[{symbol}]"), Ink::Span(SpanKind::Key)),
                    Piece::new(": ", punctuation),
                ],
                Key::Value(key) => {
                    let mut pieces: Vec<_> = key.spans().into_iter().map(Piece::from).collect();
                    pieces.push(Piece::new(" => ", punctuation));
                    pieces
                }
            };
            pieces.extend(property.value.literal_spans().into_iter().map(Piece::from));
            let mut path = path.clone();
            path.push(index);
            self.node(pieces, &property.value, path, indent);
        }
    }

    fn frames(&mut self, error: &Exception, indent: usize) {
        for frame in &error.stack {
            let at = match frame.function.as_str() {
                "" => format!("at line {}", frame.line),
                function => format!("at {function}, line {}", frame.line),
            };
            let pieces = clip(
                vec![Piece::new(at, Ink::Dim)],
                self.width(indent),
                self.space.measure,
            );
            self.lines.push(Line {
                indent,
                toggle: None,
                content: Content::Frame(pieces, frame.line),
            });
        }
    }

    fn width(&mut self, indent: usize) -> f32 {
        let narrowest = 8.0 * (self.space.measure)('0');
        (self.space.width - indent as f32 * self.space.indent).max(narrowest)
    }

    fn wrapped(&mut self, indent: usize, pieces: Vec<Piece>) {
        let lines = wrap(pieces, self.width(indent), self.space.measure);
        self.lines.extend(lines.into_iter().map(|pieces| Line {
            indent,
            toggle: None,
            content: Content::Text(pieces),
        }));
    }

    fn clipped(&mut self, indent: usize, path: Path, open: bool, pieces: Vec<Piece>) {
        let pieces = clip(pieces, self.width(indent), self.space.measure);
        self.lines.push(Line {
            indent,
            toggle: Some(Toggle { path, open }),
            content: Content::Text(pieces),
        });
    }
}

fn is_expandable(value: &Value) -> bool {
    match value {
        Value::Object(object) => !object.properties.is_empty() || object.omitted > 0,
        Value::Error(error) => !error.stack.is_empty() || !error.properties.is_empty(),
        Value::String(_) | Value::Atom(..) => false,
    }
}

/// The byte range of `pieces`, taken as one text.
fn slice(pieces: &[Piece], from: usize, to: usize) -> Vec<Piece> {
    let mut start = 0;
    let mut out = Vec::new();
    for piece in pieces {
        let end = start + piece.text.len();
        let range = from.max(start)..to.min(end);
        if !range.is_empty() {
            let text = &piece.text[range.start - start..range.end - start];
            out.push(Piece::new(text, piece.ink));
        }
        start = end;
    }
    out
}

fn chars(pieces: &[Piece]) -> impl Iterator<Item = char> {
    pieces.iter().flat_map(|piece| piece.text.chars())
}

/// Breaks after the last space that fits, or anywhere when a word is wider than the line.
fn wrap(pieces: Vec<Piece>, width: f32, measure: &mut dyn FnMut(char) -> f32) -> Vec<Vec<Piece>> {
    let mut lines = Vec::new();
    let mut line_start = 0;
    let mut used = 0.0;
    let mut space: Option<(usize, f32)> = None;
    let mut at = 0;
    for c in chars(&pieces) {
        if c == '\n' {
            lines.push(slice(&pieces, line_start, at));
            at += 1;
            line_start = at;
            used = 0.0;
            space = None;
            continue;
        }
        let advance = measure(c);
        if used + advance > width && at > line_start && c != ' ' {
            let (end, before) = space.take().unwrap_or((at, used));
            lines.push(slice(&pieces, line_start, end));
            line_start = end;
            used -= before;
        }
        used += advance;
        at += c.len_utf8();
        if c == ' ' {
            space = Some((at, used));
        }
    }
    if line_start == 0 {
        return vec![pieces];
    }
    lines.push(slice(&pieces, line_start, at));
    lines
}

/// The first line of `pieces`, cut to `width` with an ellipsis when something is left out.
pub fn clip(pieces: Vec<Piece>, width: f32, measure: &mut dyn FnMut(char) -> f32) -> Vec<Piece> {
    let ellipsis = measure('…');
    let mut used = 0.0;
    let mut at = 0;
    let mut fits = 0;
    let mut cut = false;
    for c in chars(&pieces) {
        used += measure(c);
        cut = used > width || c == '\n';
        if cut {
            break;
        }
        at += c.len_utf8();
        if used + ellipsis <= width {
            fits = at;
        }
    }
    if !cut {
        return pieces;
    }
    let mut clipped = slice(&pieces, 0, fits);
    clipped.push(Piece::new("…", Ink::Dim));
    clipped
}

/// A width for every column. The widest give way first when the table does not fit.
pub fn column_widths(
    table: &Table,
    width: f32,
    padding: f32,
    measure: &mut dyn FnMut(char) -> f32,
) -> Vec<f32> {
    let mut widths: Vec<f32> = table
        .columns
        .iter()
        .map(|name| name.chars().map(&mut *measure).sum())
        .collect();
    for row in &table.rows {
        for (cell, widest) in row.iter().zip(&mut widths) {
            let spans = cell.as_ref().map(Value::spans).unwrap_or_default();
            let text = spans.iter().flat_map(|span| span.text.chars());
            *widest = text.map(&mut *measure).sum::<f32>().max(*widest);
        }
    }
    let narrowest = 4.0 * measure('0');
    for width in &mut widths {
        *width = width.max(narrowest) + padding;
    }

    let mut ascending = widths.clone();
    ascending.sort_by(f32::total_cmp);
    let mut left = width;
    let mut limit = f32::INFINITY;
    for (index, column) in ascending.iter().enumerate() {
        let share = left / (ascending.len() - index) as f32;
        if *column > share {
            limit = share.max(narrowest + padding);
            break;
        }
        left -= column;
    }
    widths.into_iter().map(|width| width.min(limit)).collect()
}

/// Where a row goes, measured from the top of the results.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub row: usize,
    pub top: f32,
}

/// One row after the other.
pub fn in_order(heights: impl Iterator<Item = f32>) -> Vec<Placed> {
    let mut next = 0.0;
    let place = |(row, height)| {
        let top = next;
        next += height;
        Placed { row, top }
    };
    heights.enumerate().map(place).collect()
}

/// Each row at the height of its source line, or right below the rows before it when those reach
/// further down. Rows of the same line keep their order. A row without a line stays with the row
/// it came after.
pub fn beside_code(rows: &[(Option<u32>, f32)], line_tops: &[f32]) -> Vec<Placed> {
    let mut line = 1;
    let mut order: Vec<(u32, usize)> = Vec::with_capacity(rows.len());
    for (row, (at, _)) in rows.iter().enumerate() {
        line = at.unwrap_or(line);
        order.push((line, row));
    }
    order.sort();

    let mut next: f32 = 0.0;
    let place = |(line, row): (u32, usize)| {
        let index = (line as usize).clamp(1, line_tops.len().max(1)) - 1;
        let top = next.max(line_tops.get(index).copied().unwrap_or_default());
        next = top + rows[row].1;
        Placed { row, top }
    };
    order.into_iter().map(place).collect()
}

#[cfg(test)]
mod tests {
    use rust_runjs::output::{Atom, Frame, Object, Shape};

    use super::*;

    fn number(n: i32) -> Value {
        Value::Atom(Atom::Number, n.to_string())
    }

    fn string(text: &str) -> Value {
        Value::String(text.to_owned())
    }

    fn object(properties: Vec<(&str, Value)>) -> Value {
        let property = |(name, value): (&str, Value)| Property {
            key: Key::Name(name.to_owned()),
            value,
        };
        Value::Object(Object {
            label: None,
            shape: Shape::Record,
            properties: properties.into_iter().map(property).collect(),
            omitted: 0,
        })
    }

    fn entry(level: Level, body: Body) -> Entry {
        Entry {
            line: Some(1),
            level,
            depth: 0,
            body,
        }
    }

    fn show(entry: &Entry, open: &[&[usize]], width: f32) -> Vec<String> {
        let open = open.iter().map(|path| path.to_vec()).collect();
        let space = Space {
            width,
            indent: 2.0,
            measure: &mut |_| 1.0,
        };
        let line = |line: Line| {
            let text = match line.content {
                Content::Text(pieces) | Content::Frame(pieces, _) => chars(&pieces).collect(),
                Content::TableHead => "head".to_owned(),
                Content::TableRow(row) => format!("row {row}"),
            };
            let toggle = match line.toggle {
                None => " ",
                Some(Toggle { open: true, .. }) => "v",
                Some(Toggle { open: false, .. }) => ">",
            };
            format!("{}{toggle}{text}", " ".repeat(line.indent))
        };
        outline(entry, &open, space).into_iter().map(line).collect()
    }

    fn log(values: Vec<Value>) -> Entry {
        entry(Level::Log, Body::Values(values))
    }

    #[test]
    fn logged_strings_are_raw_and_results_are_quoted() {
        assert_eq!(
            show(&log(vec![string("a"), number(1)]), &[], 40.0),
            [" a 1"]
        );
        let result = entry(Level::Result, Body::Values(vec![string("a")]));
        assert_eq!(show(&result, &[], 40.0), [" \"a\""]);
    }

    #[test]
    fn long_text_wraps_at_spaces_and_newlines() {
        let text = log(vec![string("one two three\n\nabcdefghijklm")]);
        assert_eq!(
            show(&text, &[], 9.0),
            [" one two ", " three", " ", " abcdefghi", " jklm"]
        );
    }

    #[test]
    fn a_closed_object_takes_one_line() {
        let user = log(vec![object(vec![
            ("name", string("Ada")),
            ("born", number(1815)),
        ])]);
        assert_eq!(show(&user, &[], 14.0), [" >{name: \"Ada…"]);
        assert_eq!(show(&user, &[], 80.0), [" >{name: \"Ada\", born: 1815}"]);
    }

    #[test]
    fn opening_an_object_shows_its_properties() {
        let inner = object(vec![("b", number(1))]);
        let entry = log(vec![
            string("x"),
            object(vec![("a", inner), ("c", number(2))]),
        ]);
        assert_eq!(
            show(&entry, &[&[], &[1, 0]], 80.0),
            [
                " vx {a: {b: 1}, c: 2}",
                "  va: {b: 1}",
                "    b: 1",
                "   c: 2"
            ]
        );
    }

    #[test]
    fn several_objects_open_separately() {
        let entry = log(vec![
            object(vec![("a", number(1))]),
            object(vec![("b", number(2))]),
        ]);
        assert_eq!(
            show(&entry, &[&[], &[1]], 80.0),
            [" v{a: 1} {b: 2}", "  >{a: 1}", "  v{b: 2}", "    b: 2"]
        );
    }

    #[test]
    fn uncaught_errors_show_the_stack() {
        let error = Value::Error(Exception {
            name: "TypeError".into(),
            message: "no".into(),
            stack: vec![
                Frame {
                    function: "f".into(),
                    line: 3,
                },
                Frame {
                    function: String::new(),
                    line: 7,
                },
            ],
            properties: vec![],
        });
        assert_eq!(
            show(&entry(Level::Error, Body::Uncaught(error)), &[], 80.0),
            [" Uncaught TypeError: no", "  at f, line 3", "  at line 7"]
        );
    }

    #[test]
    fn opening_an_error_shows_its_stack_and_properties() {
        let entry = log(vec![Value::Error(Exception {
            name: "Error".into(),
            message: "no".into(),
            stack: vec![Frame {
                function: "f".into(),
                line: 3,
            }],
            properties: vec![Property {
                key: Key::Symbol("Symbol(id)".into()),
                value: string("a"),
            }],
        })]);
        assert_eq!(
            show(&entry, &[&[]], 80.0),
            [
                " vError: no {[Symbol(id)]: \"a\"}",
                "   at f, line 3",
                "   [Symbol(id)]: \"a\""
            ]
        );
    }

    #[test]
    fn wide_columns_shrink_first() {
        let table = Table {
            columns: vec!["(index)".into(), "text".into()],
            rows: vec![vec![Some(number(0)), Some(string("a very long cell"))]],
        };
        let widths = |width| column_widths(&table, width, 1.0, &mut |_| 1.0);
        assert_eq!(widths(100.0), [8.0, 17.0]);
        assert_eq!(widths(20.0), [8.0, 12.0]);
        assert_eq!(widths(1.0), [5.0, 5.0]);
    }

    fn tops(placed: Vec<Placed>) -> Vec<(usize, f32)> {
        placed.into_iter().map(|p| (p.row, p.top)).collect()
    }

    #[test]
    fn rows_stack_in_order() {
        assert_eq!(
            tops(in_order([1.0, 3.0, 1.0].into_iter())),
            [(0, 0.0), (1, 1.0), (2, 4.0)]
        );
    }

    #[test]
    fn rows_sit_beside_their_line_and_push_down_the_rest() {
        let lines = [0.0, 1.0, 2.0, 3.0, 4.0];
        let rows = [
            (Some(5), 1.0),
            (Some(2), 3.0),
            (Some(3), 1.0),
            (Some(2), 1.0),
            (None, 1.0),
            (Some(99), 1.0),
        ];
        assert_eq!(
            tops(beside_code(&rows, &lines)),
            [(1, 1.0), (3, 4.0), (4, 5.0), (2, 6.0), (0, 7.0), (5, 8.0)]
        );
    }
}
