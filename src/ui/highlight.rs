//! A lexer for JavaScript and TypeScript, precise enough to colour code.

use rust_runjs::compile::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Plain,
    Comment,
    String,
    Number,
    Regex,
    Keyword,
    /// `true`, `null` and other names with a fixed value.
    Constant,
    Function,
    Property,
}

const KEYWORDS: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "finally",
    "for",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

/// Ordinary names unless another name follows or, for the infix ones, a value comes before.
const CONTEXTUAL: &[&str] = &["as", "from", "get", "of", "set"];

const TYPESCRIPT_CONTEXTUAL: &[&str] = &[
    "abstract",
    "asserts",
    "declare",
    "enum",
    "implements",
    "infer",
    "interface",
    "is",
    "keyof",
    "namespace",
    "private",
    "protected",
    "public",
    "readonly",
    "satisfies",
    "type",
];

const INFIX: &[&str] = &["as", "from", "of", "is", "satisfies"];

const CONSTANTS: &[&str] = &["false", "Infinity", "NaN", "null", "true", "undefined"];

/// Splits `source` into consecutive pieces that together cover all of it.
pub fn lex(source: &str, language: Language) -> Vec<(&str, Token)> {
    let mut lexer = Lexer::new(source, language);
    let mut pieces: Vec<(&str, Token)> = Vec::new();
    while lexer.at < source.len() {
        let start = lexer.at;
        let token = lexer.next();
        let piece = &source[start..lexer.at];
        match pieces.last_mut() {
            Some((last, kind)) if *kind == token => {
                *last = &source[start - last.len()..lexer.at];
            }
            _ => pieces.push((piece, token)),
        }
    }
    pieces
}

/// Whether the next character after `source` belongs to a comment, a regex or the text of a
/// string rather than to code.
pub fn ends_inside_literal(source: &str) -> bool {
    let mut lexer = Lexer::new(source, Language::JavaScript);
    while lexer.at < source.len() {
        lexer.next();
    }
    lexer.unterminated
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    Paren,
    Square,
    Brace,
    /// The `${` of a template literal.
    Template,
}

/// What came before, ignoring whitespace and comments. Tells a regex from a division and a
/// property from a variable.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Before {
    Value,
    Operator,
    Keyword,
    Dot,
}

struct Lexer<'a> {
    source: &'a str,
    language: Language,
    at: usize,
    open: Vec<Open>,
    before: Before,
    /// The source ended inside a comment, a regex or the text of a string.
    unterminated: bool,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str, language: Language) -> Self {
        Self {
            source,
            language,
            at: 0,
            open: Vec::new(),
            before: Before::Operator,
            unterminated: false,
        }
    }

    fn rest(&self) -> &'a str {
        &self.source[self.at..]
    }

    fn skip_while(&mut self, accept: impl Fn(char) -> bool) {
        let rest = self.rest();
        self.at += rest.find(|c| !accept(c)).unwrap_or(rest.len());
    }

    fn skip_to_end(&mut self) {
        self.at = self.source.len();
        self.unterminated = true;
    }

    fn skip_line(&mut self) {
        match self.rest().find('\n') {
            Some(at) => self.at += at,
            None => self.skip_to_end(),
        }
    }

    fn next(&mut self) -> Token {
        let rest = self.rest();
        let first = rest.chars().next().unwrap_or_default();
        match first {
            c if c.is_whitespace() => {
                self.skip_while(char::is_whitespace);
                Token::Plain
            }
            '/' if rest.starts_with("//") => {
                self.skip_line();
                Token::Comment
            }
            '/' if rest.starts_with("/*") => {
                match rest[2..].find("*/") {
                    Some(at) => self.at += at + 4,
                    None => self.skip_to_end(),
                }
                Token::Comment
            }
            '#' if self.at == 0 && rest.starts_with("#!") => {
                self.skip_line();
                Token::Comment
            }
            '"' | '\'' => {
                self.quoted(first);
                self.value(Token::String)
            }
            '`' => {
                self.at += 1;
                self.template()
            }
            '}' if self.open.last() == Some(&Open::Template) => {
                self.open.pop();
                self.at += 1;
                self.template()
            }
            '/' if self.before != Before::Value && self.regex() => self.value(Token::Regex),
            c if c.is_ascii_digit()
                || c == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit()) =>
            {
                self.number();
                self.value(Token::Number)
            }
            c if starts_name(c) => self.name(),
            _ => self.punctuation(first),
        }
    }

    fn value(&mut self, token: Token) -> Token {
        self.before = Before::Value;
        token
    }

    fn quoted(&mut self, quote: char) {
        let mut chars = self.rest().char_indices().skip(1);
        while let Some((at, c)) = chars.next() {
            match c {
                '\\' => _ = chars.next(),
                '\n' => {
                    self.at += at;
                    return;
                }
                c if c == quote => {
                    self.at += at + 1;
                    return;
                }
                _ => {}
            }
        }
        self.skip_to_end();
    }

    /// Reads up to the closing backtick or up to and including the next `${`.
    fn template(&mut self) -> Token {
        let mut chars = self.rest().char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            match c {
                '\\' => _ = chars.next(),
                '`' => {
                    self.at += at + 1;
                    return self.value(Token::String);
                }
                '$' if chars.next_if(|(_, next)| *next == '{').is_some() => {
                    self.at += at + 2;
                    self.open.push(Open::Template);
                    self.before = Before::Operator;
                    return Token::String;
                }
                _ => {}
            }
        }
        self.skip_to_end();
        self.value(Token::String)
    }

    /// `false`, having read nothing, when the line has no closing slash.
    fn regex(&mut self) -> bool {
        let mut in_class = false;
        let mut chars = self.rest().char_indices().skip(1);
        while let Some((at, c)) = chars.next() {
            match c {
                '\\' => _ = chars.next(),
                '\n' => return false,
                '[' => in_class = true,
                ']' => in_class = false,
                '/' if !in_class => {
                    self.at += at + 1;
                    self.skip_while(|c| c.is_ascii_alphabetic());
                    return true;
                }
                _ => {}
            }
        }
        self.unterminated = true;
        false
    }

    fn number(&mut self) {
        let prefixed = matches!(
            self.rest().as_bytes(),
            [b'0', b'x' | b'X' | b'b' | b'B' | b'o' | b'O', ..]
        );
        let mut previous = '\0';
        let mut end = self.rest().len();
        for (at, c) in self.rest().char_indices() {
            let exponent_sign =
                matches!(c, '+' | '-') && matches!(previous, 'e' | 'E') && !prefixed;
            if !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.') || exponent_sign) {
                end = at;
                break;
            }
            previous = c;
        }
        self.at += end;
    }

    fn name(&mut self) -> Token {
        let start = self.at;
        self.at += 1;
        while !self.source.is_char_boundary(self.at) {
            self.at += 1;
        }
        self.skip_while(continues_name);
        let name = &self.source[start..self.at];
        let after = self.rest().trim_start();

        if self.before != Before::Dot {
            if self.is_keyword(name, after) {
                self.before = match name {
                    "this" | "super" => Before::Value,
                    _ => Before::Keyword,
                };
                return Token::Keyword;
            }
            if CONSTANTS.contains(&name) {
                return self.value(Token::Constant);
            }
        }
        let is_key = self.open.last() == Some(&Open::Brace)
            && self.before == Before::Operator
            && self.rest().starts_with(':');
        let is_property = self.before == Before::Dot || is_key || name.starts_with('#');
        self.value(if after.starts_with('(') || after.starts_with("?.(") {
            Token::Function
        } else if is_property {
            Token::Property
        } else {
            Token::Plain
        })
    }

    fn is_keyword(&self, name: &str, after: &str) -> bool {
        if after.starts_with(':') && self.open.last() == Some(&Open::Brace) && name != "default" {
            return false;
        }
        if KEYWORDS.contains(&name) {
            return true;
        }
        let contextual = CONTEXTUAL.contains(&name)
            || self.language == Language::TypeScript && TYPESCRIPT_CONTEXTUAL.contains(&name);
        contextual
            && (after.starts_with(starts_name)
                || self.before == Before::Value && INFIX.contains(&name))
    }

    fn punctuation(&mut self, first: char) -> Token {
        let rest = self.rest();
        self.at += first.len_utf8();
        self.before = match first {
            '.' if !rest.starts_with("..") => Before::Dot,
            '?' if rest.starts_with("?.") => {
                self.at += 1;
                Before::Dot
            }
            '.' => {
                self.skip_while(|c| c == '.');
                Before::Operator
            }
            // `i++ / 2` divides: the operator belongs to the value before it.
            '+' | '-' if rest[1..].starts_with(first) => {
                self.at += 1;
                self.before
            }
            '(' => self.push(Open::Paren),
            '[' => self.push(Open::Square),
            '{' => self.push(Open::Brace),
            ')' | ']' | '}' => {
                self.open.pop();
                Before::Value
            }
            _ => Before::Operator,
        };
        Token::Plain
    }

    fn push(&mut self, open: Open) -> Before {
        self.open.push(open);
        Before::Operator
    }
}

fn starts_name(c: char) -> bool {
    c.is_alphabetic() || matches!(c, '_' | '$' | '#' | '@')
}

fn continues_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$' | '\u{200c}' | '\u{200d}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(source: &str, language: Language) -> Vec<(&str, Token)> {
        let pieces = lex(source, language);
        let joined: std::string::String = pieces.iter().map(|(text, _)| *text).collect();
        assert_eq!(joined, source, "the pieces cover the source");
        pieces
            .into_iter()
            .filter(|(_, token)| *token != Token::Plain)
            .collect()
    }

    fn js(source: &str) -> Vec<(&str, Token)> {
        tokens(source, Language::JavaScript)
    }

    use Token::*;

    #[test]
    fn comments_and_strings() {
        assert_eq!(js("a // b\nc"), [("// b", Comment)]);
        assert_eq!(
            js("/* a\n */ b /* c"),
            [("/* a\n */", Comment), ("/* c", Comment)]
        );
        assert_eq!(
            js(r#""a\"b" + 'c'"#),
            [(r#""a\"b""#, String), ("'c'", String)]
        );
        assert_eq!(js("'open\nx"), [("'open", String)]);
        assert_eq!(js("'https://x'"), [("'https://x'", String)]);
    }

    #[test]
    fn nested_template_literals() {
        assert_eq!(
            js("`a ${ { b: `c ${1} d` } } e` + 2"),
            [
                ("`a ${", String),
                ("b", Property),
                ("`c ${", String),
                ("1", Number),
                ("} d`", String),
                ("} e`", String),
                ("2", Number),
            ]
        );
        assert_eq!(js("`a \\${1} $x`"), [("`a \\${1} $x`", String)]);
    }

    #[test]
    fn slash_is_a_regex_or_a_division() {
        assert_eq!(js("x = /[/]\\/a/gi"), [("/[/]\\/a/gi", Regex)]);
        assert_eq!(js("a / b / c"), []);
        assert_eq!(js("f(a) / 2"), [("f", Function), ("2", Number)]);
        assert_eq!(js("i++ / 2 / 1"), [("2", Number), ("1", Number)]);
        assert_eq!(js("return /a/"), [("return", Keyword), ("/a/", Regex)]);
        assert_eq!(js("x = /open\n1"), [("1", Number)]);
    }

    #[test]
    fn numbers() {
        for number in ["0xFF", "1_000", "1.5e-3", ".5", "10n", "0b11"] {
            assert_eq!(js(number), [(number, Number)]);
        }
        assert_eq!(js("1-2"), [("1", Number), ("2", Number)]);
        assert_eq!(js("0xe+1"), [("0xe", Number), ("1", Number)]);
    }

    #[test]
    fn names() {
        assert_eq!(
            js("const a = b.map(c.d)"),
            [("const", Keyword), ("map", Function), ("d", Property)]
        );
        assert_eq!(js("a?.if"), [("if", Property)]);
        assert_eq!(js("({ a: 1, of: null })").len(), 4);
        assert_eq!(js("a ? b : c"), []);
        assert_eq!(js("[...items]"), []);
        assert_eq!(
            js("for (const x of [1])"),
            [
                ("for", Keyword),
                ("const", Keyword),
                ("of", Keyword),
                ("1", Number)
            ]
        );
        assert_eq!(js("ñandú(1)"), [("ñandú", Function), ("1", Number)]);
    }

    #[test]
    fn typescript_words_are_ordinary_names_in_javascript() {
        let source = "type A = B";
        assert_eq!(js(source), []);
        assert_eq!(tokens(source, Language::TypeScript), [("type", Keyword)]);
        assert_eq!(tokens("type = 1", Language::TypeScript), [("1", Number)]);
    }

    #[test]
    fn any_prefix_of_a_program_is_covered() {
        let source = "`${`${/a/}`}`;x=/[/;'\\";
        for end in 0..=source.len() {
            js(&source[..end]);
        }
    }
}
