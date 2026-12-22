//! The edits that the editor of the toolkit does not have, as pure functions.

use std::ops::Range;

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

    pub fn is_caret(self) -> bool {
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
    /// Puts the selection between this character and the one that closes it.
    Wrap(char),
    ToggleComment,
    DeleteLine,
    DuplicateLine,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edited {
    pub text: String,
    pub selection: Selection,
}

/// `None` when there is nothing to do.
pub fn apply(edit: Edit, text: &str, selection: Selection) -> Option<Edited> {
    match edit {
        Edit::Wrap(opener) => wrap(opener, text, selection),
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

/// Replaces `range` and leaves the caret `caret` bytes into the replacement.
fn replace(text: &str, range: Range<usize>, with: &str, caret: usize) -> Edited {
    let selection = Selection::caret(range.start + caret);
    let mut text = text.to_owned();
    text.replace_range(range, with);
    Edited { text, selection }
}

fn wrap(opener: char, text: &str, selection: Selection) -> Option<Edited> {
    let close = closer(opener).filter(|_| !selection.is_caret())?;
    let range = selection.range();
    let wrapped = format!("{opener}{}{close}", &text[range.clone()]);
    let mut text = text.to_owned();
    text.replace_range(range, &wrapped);
    Some(Edited {
        text,
        selection: selection.map(|at| at + opener.len_utf8()),
    })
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

/// The part of `old` that is not in `new`, and what is there instead.
pub fn difference<'a>(old: &str, new: &'a str) -> (Range<usize>, &'a str) {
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
    (before..old.len() - after, &new[before..new.len() - after])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_difference_leaves_out_what_stayed() {
        assert_eq!(difference("a\nc", "a\nb\nc"), (2..2, "b\n"));
        assert_eq!(difference("a\nb\nc", "a\nc"), (2..4, ""));
        assert_eq!(difference("aa", "aaa"), (2..2, "a"));
        assert_eq!(difference("é", "è"), (0..2, "è"));
        assert_eq!(difference("x", "x"), (1..1, ""));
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
    fn wrapping_keeps_the_selection() {
        assert_eq!(edit(Edit::Wrap('('), "a ^b + c| d"), "a (^b + c|) d");
        assert_eq!(edit(Edit::Wrap('"'), "|né^e"), "\"|né^\"e");
        assert_eq!(edit(Edit::Wrap(')'), "^a|"), "unhandled");
        assert_eq!(edit(Edit::Wrap('('), "a|"), "unhandled");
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
