//! Text selection over the grid (visible + scrollback).

use crate::grid::{Grid, Line, Point};

/// Selection granularity.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SelectionKind {
    /// Plain character-wise selection.
    Simple,
    /// Word-wise (semantic) selection: expands to whitespace-delimited words.
    Semantic,
    /// Whole lines.
    Lines,
}

/// A selection range. `start` may be after `end` (backward selection);
/// `normalized()` returns the ordered pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub start: Point,
    pub end: Point,
    pub kind: SelectionKind,
}

impl Selection {
    pub fn new(start: Point, end: Point, kind: SelectionKind) -> Selection {
        Selection { start, end, kind }
    }

    pub fn normalized(&self) -> (Point, Point) {
        if self.start <= self.end {
            (self.start, self.end)
        } else {
            (self.end, self.start)
        }
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Expand the selection according to its kind.
    pub fn expand(&self, grid: &Grid) -> Selection {
        match self.kind {
            SelectionKind::Simple => *self,
            SelectionKind::Lines => {
                let (mut a, mut b) = self.normalized();
                a.col = 0;
                b.col = grid.cols().saturating_sub(1);
                Selection::new(a, b, self.kind)
            }
            SelectionKind::Semantic => {
                let (a, b) = self.normalized();
                Selection::new(
                    expand_semantic(grid, a, true),
                    expand_semantic(grid, b, false),
                    self.kind,
                )
            }
        }
    }

    /// Extract the selected text. Wrapped lines are joined without
    /// inserting newlines; unwrapped line breaks become '\n'.
    pub fn to_text(&self, grid: &Grid) -> String {
        let (start, end) = self.normalized();
        let mut out = String::new();
        let mut line = start.line;
        loop {
            let Some(row) = grid.line(line) else {
                break;
            };
            let from = if line == start.line { start.col } else { 0 };
            let to = if line == end.line {
                end.col.min(grid.cols().saturating_sub(1))
            } else {
                // Intermediate lines extend to their last content cell, not
                // the full grid width (no trailing whitespace in copies).
                row.last_content_col().unwrap_or(0)
            };
            if from <= to && from < grid.cols() {
                let mut col = from;
                while col <= to && col < grid.cols() {
                    let cell = row.cell(col);
                    if cell.is_wide_spacer() {
                        col += 1;
                        continue;
                    }
                    for c in row.cluster_at(col) {
                        out.push(c);
                    }
                    col += if cell.is_wide_char() { 2 } else { 1 };
                }
            }
            if line == end.line {
                break;
            }
            // Newline unless the next line is a wrapped continuation.
            let next = line.add(1);
            let wrapped = row.wrapped;
            if !wrapped {
                out.push('\n');
            }
            line = next;
            if line.0 > end.line.0 {
                break;
            }
        }
        out
    }
}

fn is_word_char(c: char) -> bool {
    !c.is_whitespace() && !"()[]{}<>,\"'".contains(c)
}

/// Expand a point to word boundaries. `backward` expands toward the start.
fn expand_semantic(grid: &Grid, point: Point, backward: bool) -> Point {
    let Some(row) = grid.line(point.line) else {
        return point;
    };
    let cols = grid.cols();
    let mut col = point.col.min(cols - 1);
    let cell_char = |c: usize| row.cell(c).c;

    if backward {
        while col > 0 && is_word_char(cell_char(col - 1)) {
            col -= 1;
        }
    } else {
        while col + 1 < cols && is_word_char(cell_char(col + 1)) {
            col += 1;
        }
    }
    Point::new(point.line, col)
}

/// A semantic (word) selection at a point, for double-click.
pub fn semantic_selection_at(grid: &Grid, point: Point) -> Selection {
    let start = expand_semantic(grid, point, true);
    let end = expand_semantic(grid, point, false);
    Selection::new(start, end, SelectionKind::Semantic)
}

/// A line selection at a point, for triple-click.
pub fn line_selection_at(grid: &Grid, point: Point) -> Selection {
    Selection::new(
        Point::new(point.line, 0),
        Point::new(point.line, grid.cols().saturating_sub(1)),
        SelectionKind::Lines,
    )
}

#[allow(dead_code)]
fn _line_used(_: Line) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::Terminal;

    fn term_with(lines: &[&str]) -> Terminal {
        let mut t = Terminal::new(20, lines.len().max(1), 100);
        for (i, s) in lines.iter().enumerate() {
            t.goto(i, 0);
            for c in s.chars() {
                t.print(c);
            }
        }
        t
    }

    #[test]
    fn simple_selection_text() {
        let t = term_with(&["hello world"]);
        let sel = Selection::new(
            Point::new(Line(0), 0),
            Point::new(Line(0), 4),
            SelectionKind::Simple,
        );
        assert_eq!(sel.to_text(t.grid()), "hello");
    }

    #[test]
    fn backward_selection_normalizes() {
        let t = term_with(&["hello world"]);
        let sel = Selection::new(
            Point::new(Line(0), 4),
            Point::new(Line(0), 0),
            SelectionKind::Simple,
        );
        assert_eq!(sel.to_text(t.grid()), "hello");
    }

    #[test]
    fn multiline_selection_inserts_newlines() {
        let t = term_with(&["aaa", "bbb"]);
        let sel = Selection::new(
            Point::new(Line(0), 1),
            Point::new(Line(1), 1),
            SelectionKind::Simple,
        );
        assert_eq!(sel.to_text(t.grid()), "aa\nbb");
    }

    #[test]
    fn wrapped_lines_join_without_newline() {
        let mut t = Terminal::new(5, 3, 100);
        for c in "abcdefgh".chars() {
            t.print(c);
        }
        let sel = Selection::new(
            Point::new(Line(0), 0),
            Point::new(Line(1), 2),
            SelectionKind::Simple,
        );
        assert_eq!(sel.to_text(t.grid()), "abcdefgh");
    }

    #[test]
    fn semantic_selection_expands_to_word() {
        let t = term_with(&["foo bar baz"]);
        let sel = semantic_selection_at(t.grid(), Point::new(Line(0), 5));
        assert_eq!(sel.to_text(t.grid()), "bar");
    }

    #[test]
    fn line_selection_covers_whole_line() {
        let t = term_with(&["hello"]);
        let sel = line_selection_at(t.grid(), Point::new(Line(0), 2));
        assert_eq!(sel.to_text(t.grid()).trim_end(), "hello");
    }

    #[test]
    fn selection_spans_scrollback() {
        let mut t = Terminal::new(5, 2, 100);
        for c in "one".chars() {
            t.print(c);
        }
        t.linefeed();
        t.carriage_return();
        for c in "two".chars() {
            t.print(c);
        }
        t.linefeed(); // "one" -> history
        t.carriage_return();
        for c in "three".chars() {
            t.print(c);
        }
        let sel = Selection::new(
            Point::new(Line(-1), 0),
            Point::new(Line(0), 2),
            SelectionKind::Simple,
        );
        assert_eq!(sel.to_text(t.grid()), "one\ntwo");
    }
}
