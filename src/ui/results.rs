//! The results of a run, laid out in lines of equal height. `dock` draws them.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use rust_runjs::output::{Body, Entry, Level};

use super::outline::{self, Line, Path, Space, Toggle};

pub const CELL_PADDING: f32 = 14.0;

#[derive(Default)]
pub struct Results {
    rows: Vec<Row>,
    /// What is expanded in each row. Kept when the code runs again.
    open: HashMap<usize, HashSet<Path>>,
    pub filter: Filter,
    /// The row that the keyboard is on.
    pub current: Option<usize>,
    /// The lines in `rows` were made for this much space.
    fitted: Option<Fit>,
    lines: Rc<Vec<LineId>>,
}

pub struct Row {
    pub entry: Entry,
    /// Empty until the row has been fitted.
    pub lines: Vec<Line>,
    /// Column widths when the entry is a table.
    pub columns: Vec<f32>,
}

/// A line of a row. `None` is an empty line that keeps the rest beside its code.
pub type LineId = Option<(usize, usize)>;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Warnings,
    Errors,
}

impl Filter {
    pub const EVERY: [Self; 3] = [Self::All, Self::Warnings, Self::Errors];

    fn shows(self, entry: &Entry) -> bool {
        match self {
            Self::All => true,
            Self::Warnings => entry.level == Level::Warn,
            Self::Errors => entry.level == Level::Error,
        }
    }
}

/// Everything the layout of the lines depends on, apart from the results themselves.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub width: f32,
    pub indent: f32,
    pub font_size: f32,
    pub font: String,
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

    pub fn row(&self, index: usize) -> Option<&Row> {
        self.rows.get(index)
    }

    /// As of the last time they were laid out.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// The row that the line `at` belongs to.
    pub fn row_at(&self, at: usize) -> Option<usize> {
        let line = self.lines.get(at).copied().flatten();
        line.map(|(row, _)| row)
    }

    pub fn shown(&self) -> impl Iterator<Item = &Row> {
        let rows = self.rows.iter();
        rows.filter(|row| self.filter.shows(&row.entry))
    }

    pub fn count(&self, filter: Filter) -> usize {
        let shown = self.rows.iter().filter(|row| filter.shows(&row.entry));
        shown.count()
    }

    pub fn last_source_line(&self) -> u32 {
        let lines = self.rows.iter().filter_map(|row| row.entry.line);
        lines.max().unwrap_or_default()
    }

    /// Breaks into lines the rows that are new, just toggled, or made for another space, and
    /// puts them one after the other. Given where each source line starts, it puts them beside
    /// the code instead.
    pub fn lay_out(
        &mut self,
        fit: Fit,
        code: Option<&[usize]>,
        measure: &mut dyn FnMut(char) -> f32,
    ) -> Rc<Vec<LineId>> {
        let refit = self.fitted.as_ref() != Some(&fit);
        let nothing_open = HashSet::new();
        for (index, row) in self.rows.iter_mut().enumerate() {
            if !refit && !row.lines.is_empty() {
                continue;
            }
            row.lines = outline::outline(
                &row.entry,
                self.open.get(&index).unwrap_or(&nothing_open),
                Space {
                    width: fit.width,
                    indent: fit.indent,
                    measure,
                },
            );
            if let Body::Table(table) = &row.entry.body {
                let width = fit.width - row.entry.depth as f32 * fit.indent;
                row.columns = outline::column_widths(table, width, CELL_PADDING, measure);
            }
        }
        self.fitted = Some(fit);

        let rows = self.rows.iter().enumerate();
        let shown: Vec<_> = rows
            .filter(|(_, row)| self.filter.shows(&row.entry))
            .collect();
        let mut lines: Vec<LineId> = Vec::new();
        let add = |lines: &mut Vec<LineId>, index: usize, row: &Row| {
            lines.extend((0..row.lines.len()).map(|line| Some((index, line))));
        };
        match code {
            None => {
                for (index, row) in shown {
                    add(&mut lines, index, row);
                }
            }
            Some(line_tops) => {
                let sizes: Vec<_> = shown
                    .iter()
                    .map(|(_, row)| (row.entry.line, row.lines.len()))
                    .collect();
                for placed in outline::beside_code(&sizes, line_tops) {
                    let (index, row) = shown[placed.row];
                    lines.resize(placed.top, None);
                    add(&mut lines, index, row);
                }
            }
        }
        if *self.lines != lines {
            self.lines = Rc::new(lines);
        }
        self.lines.clone()
    }

    pub fn toggle(&mut self, row: usize, Toggle { path, open }: Toggle) {
        let expanded = self.open.entry(row).or_default();
        if open {
            expanded.remove(&path);
        } else {
            expanded.insert(path);
        }
        if let Some(row) = self.rows.get_mut(row) {
            row.lines.clear();
        }
    }

    /// Opens or closes the current row, when it can be.
    pub fn open_current(&mut self, open: bool) {
        let row = self.current.and_then(|row| Some((row, self.row(row)?)));
        let toggle = row.and_then(|(index, row)| {
            let mut toggles = row.lines.iter().filter_map(|line| line.toggle.clone());
            Some((index, toggles.next()?))
        });
        if let Some((row, toggle)) = toggle.filter(|(_, toggle)| toggle.open != open) {
            self.toggle(row, toggle);
        }
    }

    /// Moves the keyboard by `by` rows among the ones that are shown. Returns the line where the
    /// row that it is on starts.
    pub fn move_current(&mut self, by: isize) -> Option<usize> {
        let starts: Vec<_> = self
            .lines
            .iter()
            .enumerate()
            .filter_map(|(at, line)| {
                line.filter(|(_, line)| *line == 0)
                    .map(|(row, _)| (at, row))
            })
            .collect();
        let last = starts.len().checked_sub(1)?;
        let on = self.current;
        let now = starts.iter().position(|(_, row)| Some(*row) == on);
        let next = match now {
            Some(now) => now.saturating_add_signed(by).min(last),
            None if by < 0 => last,
            None => 0,
        };
        self.current = Some(starts[next].1);
        Some(starts[next].0)
    }
}

#[cfg(test)]
mod tests {
    use rust_runjs::output::{Key, Object, Property, Shape, Value};

    use super::*;

    fn entry(line: u32, level: Level, text: &str) -> Entry {
        Entry {
            line: Some(line),
            level,
            depth: 0,
            body: Body::Values(vec![Value::String(text.to_owned())]),
        }
    }

    fn fit(width: f32) -> Fit {
        Fit {
            width,
            indent: 2.0,
            font_size: 10.0,
            font: "a".to_owned(),
        }
    }

    fn lay_out(results: &mut Results, width: f32, code: Option<&[usize]>) -> Vec<LineId> {
        let lines = results.lay_out(fit(width), code, &mut |_| 1.0);
        lines.to_vec()
    }

    #[test]
    fn a_long_result_takes_several_lines() {
        let mut results = Results::default();
        results.push(entry(1, Level::Log, "one two three"));
        results.push(entry(1, Level::Log, "four"));
        let on = |row, line| Some((row, line));
        assert_eq!(lay_out(&mut results, 80.0, None), [on(0, 0), on(1, 0)]);
        assert_eq!(
            lay_out(&mut results, 9.0, None),
            [on(0, 0), on(0, 1), on(1, 0)]
        );
    }

    #[test]
    fn a_filter_hides_the_rest_and_counts_stay() {
        let mut results = Results::default();
        results.push(entry(1, Level::Log, "a"));
        results.push(entry(2, Level::Warn, "b"));
        results.push(entry(3, Level::Error, "c"));
        results.filter = Filter::Warnings;
        assert_eq!(lay_out(&mut results, 80.0, None), [Some((1, 0))]);
        assert_eq!(Filter::EVERY.map(|filter| results.count(filter)), [3, 1, 1]);
    }

    #[test]
    fn empty_lines_keep_results_beside_their_code() {
        let mut results = Results::default();
        results.push(entry(4, Level::Log, "a"));
        results.push(entry(2, Level::Log, "b"));
        // The second source line is wrapped into two.
        let lines = lay_out(&mut results, 80.0, Some(&[0, 1, 3, 4]));
        assert_eq!(lines, [None, Some((1, 0)), None, None, Some((0, 0))]);
    }

    #[test]
    fn the_keyboard_goes_from_row_to_row() {
        let mut results = Results::default();
        assert_eq!(results.move_current(1), None);
        results.push(entry(1, Level::Log, "one two three"));
        results.push(entry(2, Level::Log, "b"));
        lay_out(&mut results, 9.0, None);
        let steps = [1, 1, 1, -1].map(|by| (results.move_current(by), results.current));
        assert_eq!(
            steps,
            [
                (Some(0), Some(0)),
                (Some(2), Some(1)),
                (Some(2), Some(1)),
                (Some(0), Some(0))
            ]
        );
    }

    #[test]
    fn a_row_that_was_opened_stays_open_in_the_next_run() {
        let object = || Entry {
            body: Body::Values(vec![Value::Object(Object {
                label: None,
                shape: Shape::Record,
                properties: vec![Property {
                    key: Key::Name("a".to_owned()),
                    value: Value::String("b".to_owned()),
                }],
                omitted: 0,
            })]),
            ..entry(1, Level::Result, "")
        };
        let mut results = Results::default();
        results.push(object());
        assert_eq!(lay_out(&mut results, 80.0, None).len(), 1);
        results.current = Some(0);
        results.open_current(true);
        assert_eq!(lay_out(&mut results, 80.0, None).len(), 2);
        results.open_current(true);
        assert_eq!(lay_out(&mut results, 80.0, None).len(), 2);

        results.clear();
        results.push(object());
        assert_eq!(lay_out(&mut results, 80.0, None).len(), 2);
        results.open_current(false);
        assert_eq!(lay_out(&mut results, 80.0, None).len(), 1);
    }
}
