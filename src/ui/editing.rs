//! The edits a code editor makes on top of plain typing, as pure functions.

use std::ops::Range;

use super::highlight;

const INDENT: &str = "  ";
const COMMENT: &str = "//";

/// Byte offsets into the text. `head` is the end that moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn caret(at: usize) -> Self {
        Self {
            anchor: at,
            head: at,
        }
    }

    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    fn is_caret(self) -> bool {
        self.anchor == self.head
    }

    fn map(self, f: impl Fn(usize) -> usize) -> Self {
        Self {
            anchor: f(self.anchor),
            head: f(self.head),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Type(char),
    Enter,
    Backspace,
    Indent,
    Outdent,
    ToggleComment,
    DeleteLine,
    DuplicateLine,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edited {
    pub text: String,
    pub selection: Selection,
}

/// `None` when the keystroke needs nothing beyond what a plain text field does.
pub fn apply(edit: Edit, text: &str, selection: Selection) -> Option<Edited> {
    match edit {
        Edit::Type(typed) => type_char(typed, text, selection),
        Edit::Enter => Some(enter(text, selection)),
        Edit::Backspace => delete_pair(text, selection),
        Edit::Indent if selection.is_caret() => {
            Some(replace(text, selection.range(), INDENT, INDENT.len()))
        }
        Edit::Indent => Some(change_lines(text, selection, |line| {
            (!line.is_empty()).then_some(Change::insert(0, INDENT))
        })),
        Edit::Outdent => Some(change_lines(text, selection, |line| {
            let width = if line.starts_with('\t') {
                1
            } else {
                let indent = line.bytes().take(INDENT.len());
                indent.take_while(|b| *b == b' ').count()
            };
            (width > 0).then_some(Change::remove(0, width))
        })),
        Edit::ToggleComment => Some(toggle_comment(text, selection)),
        Edit::DeleteLine => Some(delete_line(text, selection)),
        Edit::DuplicateLine => Some(duplicate_line(text, selection)),
    }
}

fn closer(opener: char) -> Option<char> {
    match opener {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '"' | '\'' | '`' => Some(opener),
        _ => None,
    }
}

fn is_closer(c: char) -> bool {
    matches!(c, ')' | ']' | '}' | '"' | '\'' | '`')
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn char_before(text: &str, at: usize) -> Option<char> {
    text[..at].chars().next_back()
}

fn char_after(text: &str, at: usize) -> Option<char> {
    text[at..].chars().next()
}

/// Replaces `range` and leaves the caret `caret` bytes into the replacement.
fn replace(text: &str, range: Range<usize>, with: &str, caret: usize) -> Edited {
    let selection = Selection::caret(range.start + caret);
    let mut text = text.to_owned();
    text.replace_range(range, with);
    Edited { text, selection }
}

fn type_char(typed: char, text: &str, selection: Selection) -> Option<Edited> {
    let range = selection.range();
    let close = closer(typed);
    if !selection.is_caret() {
        let close = close?;
        let inner = &text[range.clone()];
        let wrapped = format!("{typed}{inner}{close}");
        let mut text = text.to_owned();
        text.replace_range(range, &wrapped);
        return Some(Edited {
            text,
            selection: selection.map(|at| at + typed.len_utf8()),
        });
    }

    let (before, after) = (
        char_before(text, range.start),
        char_after(text, range.start),
    );
    if before == Some('\\') {
        return None;
    }
    if is_closer(typed) && after == Some(typed) {
        return Some(Edited {
            text: text.to_owned(),
            selection: Selection::caret(range.start + typed.len_utf8()),
        });
    }
    let close = close?;
    let is_template_value = typed == '{' && before == Some('$');
    if !is_template_value && highlight::ends_inside_literal(&text[..range.start]) {
        return None;
    }
    let has_room =
        after.is_none_or(|c| c.is_whitespace() || is_closer(c) || matches!(c, ',' | ';' | ':'));
    // An apostrophe in `don't` is not an opening quote. A backtick after a word is a template tag.
    let ends_word = matches!(typed, '"' | '\'') && before.is_some_and(|c| is_word(c) || c == typed);
    (has_room && !ends_word)
        .then(|| replace(text, range, &format!("{typed}{close}"), typed.len_utf8()))
}

fn enter(text: &str, selection: Selection) -> Edited {
    let range = selection.range();
    let line_start = text[..range.start].rfind('\n').map_or(0, |at| at + 1);
    let head = &text[line_start..range.start];
    let indent = &head[..head.len() - head.trim_start().len()];

    let opener = head
        .trim_end()
        .chars()
        .next_back()
        .filter(|c| matches!(c, '(' | '[' | '{'));
    let Some(opener) = opener else {
        let with = format!("\n{indent}");
        return replace(text, range, &with, with.len());
    };
    let inner = format!("\n{indent}{INDENT}");
    if char_after(text, range.end) == closer(opener) {
        let with = format!("{inner}\n{indent}");
        replace(text, range, &with, inner.len())
    } else {
        replace(text, range, &inner, inner.len())
    }
}

fn delete_pair(text: &str, selection: Selection) -> Option<Edited> {
    let at = selection.is_caret().then_some(selection.head)?;
    let before = char_before(text, at)?;
    let pair = closer(before)?;
    (char_after(text, at) == Some(pair))
        .then(|| replace(text, at - before.len_utf8()..at + pair.len_utf8(), "", 0))
}

/// The lines the selection touches, without the last newline. A selection that ends at the very
/// start of a line does not touch that line.
fn touched_lines(text: &str, selection: Selection) -> Range<usize> {
    let range = selection.range();
    let start = text[..range.start].rfind('\n').map_or(0, |at| at + 1);
    let last = if range.end > range.start && text[..range.end].ends_with('\n') {
        range.end - 1
    } else {
        range.end
    };
    let end = text[last..].find('\n').map_or(text.len(), |at| last + at);
    start..end
}

struct Change {
    /// Offset into the line.
    at: usize,
    remove: usize,
    insert: &'static str,
}

impl Change {
    fn insert(at: usize, insert: &'static str) -> Self {
        Self {
            at,
            remove: 0,
            insert,
        }
    }

    fn remove(at: usize, remove: usize) -> Self {
        Self {
            at,
            remove,
            insert: "",
        }
    }
}

/// Applies at most one change to each line the selection touches and keeps the selection on the
/// same text.
fn change_lines(
    text: &str,
    selection: Selection,
    change: impl Fn(&str) -> Option<Change>,
) -> Edited {
    let lines = touched_lines(text, selection);
    let start_of_selection = (!selection.is_caret()).then_some(selection.range().start);

    let mut out = String::with_capacity(text.len() + 64);
    out.push_str(&text[..lines.start]);
    let mut moved = selection;
    let mut at = lines.start;
    for (index, line) in text[lines.clone()].split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        match change(line) {
            None => out.push_str(line),
            Some(Change {
                at: column,
                remove,
                insert,
            }) => {
                out.push_str(&line[..column]);
                out.push_str(insert);
                out.push_str(&line[column + remove..]);

                let from = at + column;
                let shift = |old: usize, new: usize| {
                    if old < from || (old == from && start_of_selection == Some(old)) {
                        new
                    } else {
                        new + insert.len() - remove.min(old - from)
                    }
                };
                moved = Selection {
                    anchor: shift(selection.anchor, moved.anchor),
                    head: shift(selection.head, moved.head),
                };
            }
        }
        at += line.len() + 1;
    }
    out.push_str(&text[lines.end..]);
    Edited {
        text: out,
        selection: moved,
    }
}

fn toggle_comment(text: &str, selection: Selection) -> Edited {
    let lines = &text[touched_lines(text, selection)];
    let indent_of = |line: &str| line.len() - line.trim_start().len();
    let written = || lines.split('\n').filter(|line| !line.trim().is_empty());

    if written().count() > 0 && written().all(|line| line.trim_start().starts_with(COMMENT)) {
        return change_lines(text, selection, |line| {
            let at = indent_of(line);
            let rest = line[at..].strip_prefix(COMMENT)?;
            Some(Change::remove(
                at,
                COMMENT.len() + usize::from(rest.starts_with(' ')),
            ))
        });
    }
    let column = written().map(indent_of).min().unwrap_or(0);
    let only_blank = written().count() == 0;
    change_lines(text, selection, |line| {
        (only_blank || !line.trim().is_empty())
            .then(|| Change::insert(column.min(line.len()), "// "))
    })
}

fn delete_line(text: &str, selection: Selection) -> Edited {
    let lines = touched_lines(text, selection);
    let column = selection.head.saturating_sub(lines.start);
    let removed = if lines.end < text.len() {
        lines.start..lines.end + 1
    } else {
        lines.start.saturating_sub(1)..lines.end
    };
    let mut edited = replace(text, removed, "", 0);

    let caret = edited.selection.head;
    let start = edited.text[..caret].rfind('\n').map_or(0, |at| at + 1);
    let line = edited.text[start..].split('\n').next().unwrap_or_default();
    edited.selection = Selection::caret(start + line.floor_char_boundary(column));
    edited
}

fn duplicate_line(text: &str, selection: Selection) -> Edited {
    let lines = touched_lines(text, selection);
    let copy = format!("\n{}", &text[lines.clone()]);
    let mut text = text.to_owned();
    text.insert_str(lines.end, &copy);
    Edited {
        text,
        selection: selection.map(|at| at + copy.len()),
    }
}

/// Where the text that differs from `old` ends in `new`.
pub fn end_of_change(old: &str, new: &str) -> usize {
    let same = |(a, b): &(char, char)| a == b;
    let length = |(c, _): (char, char)| c.len_utf8();
    let before: usize = new
        .chars()
        .zip(old.chars())
        .take_while(same)
        .map(length)
        .sum();
    let after: usize = new[before..]
        .chars()
        .rev()
        .zip(old[before..].chars().rev())
        .take_while(same)
        .map(length)
        .sum();
    new.len() - after
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_a_change_ignores_what_stayed() {
        assert_eq!(end_of_change("a\nc", "a\nb\nc"), 4);
        assert_eq!(end_of_change("a\nb\nc", "a\nc"), 2);
        assert_eq!(end_of_change("aa", "aaa"), 3);
        assert_eq!(end_of_change("é", "è"), 2);
        assert_eq!(end_of_change("x", "x"), 1);
    }

    /// `|` marks the caret and `^` the other end of a selection.
    fn parse(marked: &str) -> (String, Selection) {
        let text = marked.replace(['|', '^'], "");
        let offset = |mark: char| {
            marked
                .find(mark)
                .map(|at| marked[..at].replace(['|', '^'], "").len())
        };
        let head = offset('|').expect("a caret");
        let anchor = offset('^').unwrap_or(head);
        (text, Selection { anchor, head })
    }

    fn render(edited: Edited) -> String {
        let Edited {
            mut text,
            selection: Selection { anchor, head },
        } = edited;
        if anchor > head {
            text.insert(anchor, '^');
        }
        text.insert(head, '|');
        if anchor < head {
            text.insert(anchor, '^');
        }
        text
    }

    fn edit(edit: Edit, marked: &str) -> String {
        let (text, selection) = parse(marked);
        apply(edit, &text, selection).map_or_else(|| "unhandled".to_owned(), render)
    }

    #[test]
    fn opening_a_pair_inserts_its_end() {
        assert_eq!(edit(Edit::Type('('), "log|"), "log(|)");
        assert_eq!(edit(Edit::Type('['), "f(|)"), "f([|])");
        assert_eq!(edit(Edit::Type('{'), "`$|`"), "`${|}`");
        assert_eq!(edit(Edit::Type('"'), "x = |;"), "x = \"|\";");
        assert_eq!(edit(Edit::Type('`'), "html|"), "html`|`");
    }

    #[test]
    fn opening_a_pair_before_a_word_types_one_character() {
        assert_eq!(edit(Edit::Type('('), "|name"), "unhandled");
        assert_eq!(edit(Edit::Type('"'), "|name"), "unhandled");
    }

    #[test]
    fn an_apostrophe_inside_a_word_is_not_a_pair() {
        assert_eq!(edit(Edit::Type('\''), "// don|"), "unhandled");
    }

    #[test]
    fn strings_and_comments_get_no_pairs() {
        assert_eq!(edit(Edit::Type('"'), "'|'"), "unhandled");
        assert_eq!(edit(Edit::Type('('), "'|'"), "unhandled");
        assert_eq!(edit(Edit::Type('\''), "`${name}|`"), "unhandled");
        assert_eq!(edit(Edit::Type('"'), "split(/|"), "unhandled");
        assert_eq!(edit(Edit::Type('"'), "// |"), "unhandled");
        assert_eq!(edit(Edit::Type('"'), "`${|}`"), "`${\"|\"}`");
        assert_eq!(edit(Edit::Type('"'), "'a' + |"), "'a' + \"|\"");
    }

    #[test]
    fn typing_over_a_closing_character_skips_it() {
        assert_eq!(edit(Edit::Type(')'), "f(|)"), "f()|");
        assert_eq!(edit(Edit::Type('"'), "\"a|\""), "\"a\"|");
        assert_eq!(edit(Edit::Type(')'), "f(|"), "unhandled");
    }

    #[test]
    fn an_escaped_quote_does_not_skip_the_end_of_the_string() {
        assert_eq!(edit(Edit::Type('"'), "\"\\|\""), "unhandled");
    }

    #[test]
    fn opening_a_pair_wraps_the_selection_and_keeps_it() {
        assert_eq!(edit(Edit::Type('('), "a ^b + c| d"), "a (^b + c|) d");
        assert_eq!(edit(Edit::Type('"'), "|né^e"), "\"|né^\"e");
        assert_eq!(edit(Edit::Type(')'), "^a|"), "unhandled");
    }

    #[test]
    fn backspace_deletes_an_empty_pair() {
        assert_eq!(edit(Edit::Backspace, "f(|)"), "f|");
        assert_eq!(edit(Edit::Backspace, "f(|a)"), "unhandled");
        assert_eq!(edit(Edit::Backspace, "|"), "unhandled");
    }

    #[test]
    fn enter_keeps_the_indentation() {
        assert_eq!(edit(Edit::Enter, "  a;| b"), "  a;\n  | b");
        assert_eq!(edit(Edit::Enter, " | a"), " \n | a");
        assert_eq!(edit(Edit::Enter, "  ^x|y"), "  \n  |y");
    }

    #[test]
    fn enter_after_an_opening_bracket_adds_a_level() {
        assert_eq!(edit(Edit::Enter, "  if (a) { |"), "  if (a) { \n    |");
        assert_eq!(edit(Edit::Enter, "  f([|])"), "  f([\n    |\n  ])");
        assert_eq!(edit(Edit::Enter, "f(|]"), "f(\n  |]");
    }

    #[test]
    fn indent_moves_the_caret_or_every_selected_line() {
        assert_eq!(edit(Edit::Indent, "a|b"), "a  |b");
        assert_eq!(edit(Edit::Indent, "a\n^b\n\nc|\nd"), "a\n^  b\n\n  c|\nd");
        assert_eq!(edit(Edit::Indent, "^a\nb\n|c"), "^  a\n  b\n|c");
    }

    #[test]
    fn outdent_removes_up_to_one_level() {
        assert_eq!(edit(Edit::Outdent, "    a|"), "  a|");
        assert_eq!(edit(Edit::Outdent, "^  a\n b\n\tc\nd|"), "^a\nb\nc\nd|");
        assert_eq!(edit(Edit::Outdent, " | a"), "|a");
    }

    #[test]
    fn comments_toggle_at_the_shallowest_indent() {
        assert_eq!(
            edit(Edit::ToggleComment, "  ^a\n\n    b|"),
            "  ^// a\n\n  //   b|"
        );
        assert_eq!(
            edit(Edit::ToggleComment, "  ^// a\n\n  //   b|"),
            "  ^a\n\n    b|"
        );
        assert_eq!(edit(Edit::ToggleComment, "//a|"), "a|");
        assert_eq!(edit(Edit::ToggleComment, "|"), "// |");
    }

    #[test]
    fn a_partly_commented_block_gets_commented() {
        assert_eq!(edit(Edit::ToggleComment, "^// a\nb|"), "^// // a\n// b|");
    }

    #[test]
    fn delete_line_keeps_the_column() {
        assert_eq!(edit(Edit::DeleteLine, "a\nbcd|e\nfghij"), "a\nfgh|ij");
        assert_eq!(edit(Edit::DeleteLine, "abc\nd|"), "a|bc");
        assert_eq!(edit(Edit::DeleteLine, "a|"), "|");
        assert_eq!(edit(Edit::DeleteLine, "^a\nb|\nc"), "c|");
        assert_eq!(edit(Edit::DeleteLine, "ab|\né"), "é|");
    }

    #[test]
    fn duplicate_line_moves_to_the_copy() {
        assert_eq!(edit(Edit::DuplicateLine, "a|b\nc"), "ab\na|b\nc");
        assert_eq!(edit(Edit::DuplicateLine, "^a\nb|"), "a\nb\n^a\nb|");
    }
}
