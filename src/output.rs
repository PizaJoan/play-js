//! What a script produced, detached from the JS engine so it can cross threads.

use std::fmt;

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Entry {
    /// 1-based line in the user's source.
    pub line: Option<u32>,
    pub level: Level,
    /// `console.group` depth.
    pub depth: usize,
    pub body: Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    /// The value of a top-level expression.
    Result,
    Log,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Body {
    Values(Vec<Value>),
    Table(Table),
    /// Thrown and never caught, or a syntax error.
    Uncaught(Value),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Table {
    pub columns: Vec<String>,
    /// Every row has one cell per column.
    pub rows: Vec<Vec<Option<Value>>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Value {
    String(String),
    /// Anything else that shows as one token, already formatted.
    Atom(Atom, String),
    Error(Exception),
    Object(Object),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Atom {
    Nullish,
    Bool,
    Number,
    Symbol,
    Function,
    Date,
    RegExp,
    /// `[Circular]`, `[Getter]` and similar stand-ins for a value that is not shown.
    Note,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Exception {
    pub name: String,
    pub message: String,
    pub stack: Vec<Frame>,
    /// `cause` and anything else the script attached.
    pub properties: Vec<Property>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Frame {
    pub function: String,
    /// 1-based line in the user's source.
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Object {
    /// `Map(2)`, `Point`. `None` for a plain object or array.
    pub label: Option<String>,
    pub shape: Shape,
    pub properties: Vec<Property>,
    /// Properties dropped because the object was too big to show.
    pub omitted: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shape {
    /// Shown in square brackets.
    List,
    /// Shown in braces.
    Record,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Property {
    pub key: Key,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Key {
    /// Array index or set member. The position is the key.
    Position,
    Name(String),
    /// `Symbol(id)`.
    Symbol(String),
    /// A `Map` key.
    Value(Box<Value>),
}

/// A piece of a formatted value that has one color.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub kind: SpanKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanKind {
    String,
    Atom(Atom),
    Key,
    Label,
    Error,
    Punctuation,
}

impl Value {
    /// The value on one line, except that a string is shown as it is. Strings inside other values
    /// are quoted.
    pub fn spans(&self) -> Vec<Span> {
        let mut line = Line::default();
        match self {
            Self::String(text) => line.push(SpanKind::String, text),
            Self::Error(error) => line.error(error),
            _ => line.nested(self),
        }
        line.0
    }

    /// Like [`Self::spans`], but a string is quoted. This tells `"1"` from `1`.
    pub fn literal_spans(&self) -> Vec<Span> {
        match self {
            Self::String(text) => vec![Span {
                text: quote(text),
                kind: SpanKind::String,
            }],
            _ => self.spans(),
        }
    }
}

#[derive(Default)]
struct Line(Vec<Span>);

impl Line {
    fn push(&mut self, kind: SpanKind, text: impl Into<String>) {
        self.0.push(Span {
            text: text.into(),
            kind,
        });
    }

    fn punctuation(&mut self, text: &str) {
        self.push(SpanKind::Punctuation, text);
    }

    fn nested(&mut self, value: &Value) {
        match value {
            Value::String(text) => self.push(SpanKind::String, quote(text)),
            Value::Atom(atom, text) => self.push(SpanKind::Atom(*atom), text),
            Value::Error(error) => {
                self.punctuation("[");
                self.error(error);
                self.punctuation("]");
            }
            Value::Object(object) => {
                if let Some(label) = &object.label {
                    self.push(SpanKind::Label, label);
                    self.punctuation(" ");
                }
                let (open, close) = match object.shape {
                    Shape::List => ("[", "]"),
                    Shape::Record => ("{", "}"),
                };
                self.punctuation(open);
                self.properties(&object.properties);
                if object.omitted > 0 {
                    if !object.properties.is_empty() {
                        self.punctuation(", ");
                    }
                    let note = format!("… {} more", object.omitted);
                    self.push(SpanKind::Atom(Atom::Note), note);
                }
                self.punctuation(close);
            }
        }
    }

    fn error(&mut self, error: &Exception) {
        self.push(SpanKind::Error, error.to_string());
        if !error.properties.is_empty() {
            self.punctuation(" {");
            self.properties(&error.properties);
            self.punctuation("}");
        }
    }

    fn properties(&mut self, properties: &[Property]) {
        for (index, Property { key, value }) in properties.iter().enumerate() {
            if index > 0 {
                self.punctuation(", ");
            }
            match key {
                Key::Position => {}
                Key::Name(name) if is_identifier(name) => {
                    self.push(SpanKind::Key, name);
                    self.punctuation(": ");
                }
                Key::Name(name) => {
                    self.push(SpanKind::Key, quote(name));
                    self.punctuation(": ");
                }
                Key::Symbol(symbol) => {
                    self.push(SpanKind::Key, format!("[{symbol}]"));
                    self.punctuation(": ");
                }
                Key::Value(key) => {
                    self.nested(key);
                    self.punctuation(" => ");
                }
            }
            self.nested(value);
        }
    }
}

fn quote(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

fn is_identifier(name: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    name.starts_with(|c: char| is_part(c) && !c.is_numeric()) && name.chars().all(is_part)
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.spans()
            .iter()
            .try_for_each(|span| f.write_str(&span.text))
    }
}

/// The name and message, without the stack.
impl fmt::Display for Exception {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match (self.name.as_str(), self.message.as_str()) {
            (name, "") => f.write_str(name),
            ("", message) => f.write_str(message),
            (name, message) => write!(f, "{name}: {message}"),
        }
    }
}

/// Plain text for the clipboard. Tables are tab separated, errors come with their stack.
impl fmt::Display for Entry {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let values = match &self.body {
            Body::Values(values) => values.as_slice(),
            Body::Uncaught(value) => {
                f.write_str("Uncaught ")?;
                std::slice::from_ref(value)
            }
            Body::Table(table) => {
                f.write_str(&table.columns.join("\t"))?;
                for row in &table.rows {
                    let cells: Vec<_> = row
                        .iter()
                        .map(|cell| cell.as_ref().map_or_else(String::new, Value::to_string))
                        .collect();
                    write!(f, "\n{}", cells.join("\t"))?;
                }
                return Ok(());
            }
        };
        let texts: Vec<_> = values.iter().map(Value::to_string).collect();
        f.write_str(&texts.join(" "))?;
        for value in values {
            if let Value::Error(error) = value {
                for Frame { function, line } in &error.stack {
                    write!(f, "\n    at {function} (line {line})")?;
                }
            }
        }
        Ok(())
    }
}
