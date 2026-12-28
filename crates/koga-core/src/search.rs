//! Scrollback search: plain text, case-insensitive, and regex-lite
//! (substring) search over logical (reflow-joined) lines.

use crate::grid::{Grid, Line, Point};

/// A search match: the line and column range where the needle was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub start: Point,
    pub end: Point, // inclusive
}

/// Search direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Backward,
}

/// Search options.
#[derive(Clone, Copy, Debug)]
pub struct SearchOptions {
    pub case_insensitive: bool,
    pub direction: Direction,
}

impl Default for SearchOptions {
    fn default() -> Self {
        SearchOptions {
            case_insensitive: false,
            direction: Direction::Forward,
        }
    }
}

/// A logical line: the text of a row plus its wrapped continuations,
/// with a mapping from text offset back to (line, col).
struct LogicalLine {
    text: String,
    /// For each byte offset in `text`, the cell it came from.
    cells: Vec<(Line, usize)>,
    start_line: Line,
}

fn logical_lines(grid: &Grid) -> Vec<LogicalLine> {
    let mut out = Vec::new();
    let mut current: Option<LogicalLine> = None;

    for (line, row) in grid.iter_all() {
        let text = row.text();
        let trimmed_len = text.trim_end().len();
        let mut cells = Vec::with_capacity(text.len());
        let mut col = 0;
        for ch in text.chars() {
            let cell = row.cell(col.min(grid.cols() - 1));
            for _ in 0..ch.len_utf8() {
                cells.push((line, col));
            }
            col += if cell.is_wide_char() { 2 } else { 1 };
            if col >= grid.cols() {
                break;
            }
        }
        cells.truncate(trimmed_len);

        match current.as_mut() {
            Some(cur) if cur.start_line.add(-1) == line || grid.line(cur.start_line).map(|r| r.wrapped).unwrap_or(false) => {
                // Continue the previous logical line if it was wrapped.
                let prev_wrapped = grid
                    .line(line.add(-1))
                    .map(|r| r.wrapped)
                    .unwrap_or(false);
                if prev_wrapped {
                    cur.text.push_str(text.trim_end());
                    cur.cells.extend(cells);
                    continue;
                }
            }
            _ => {}
        }

        if let Some(cur) = current.take() {
            out.push(cur);
        }
        current = Some(LogicalLine {
            text: text.trim_end().to_string(),
            cells,
            start_line: line,
        });
    }
    if let Some(cur) = current.take() {
        out.push(cur);
    }
    out
}

/// Find all matches of `needle` in the grid (history + screen).
/// Returns matches in absolute order (oldest first).
pub fn find_all(grid: &Grid, needle: &str, case_insensitive: bool) -> Vec<Match> {
    if needle.is_empty() {
        return Vec::new();
    }
    let mut results = Vec::new();
    for logical in logical_lines(grid) {
        let haystack = if case_insensitive {
            logical.text.to_lowercase()
        } else {
            logical.text.clone()
        };
        let needle_cmp = if case_insensitive {
            needle.to_lowercase()
        } else {
            needle.to_string()
        };
        let mut start = 0;
        while let Some(pos) = haystack[start..].find(&needle_cmp) {
            let abs = start + pos;
            let end = abs + needle_cmp.len();
            // Map byte offsets back to cells. Offsets are byte-based;
            // cells vec is per-byte so indexing is direct.
            let start_cell = logical.cells.get(abs).copied();
            let end_cell = logical
                .cells
                .get(end.saturating_sub(1))
                .copied()
                .or(start_cell);
            if let (Some((sl, sc)), Some((el, ec))) = (start_cell, end_cell) {
                results.push(Match {
                    start: Point::new(sl, sc),
                    end: Point::new(el, ec),
                });
            }
            start = end.max(abs + 1);
            if start >= haystack.len() {
                break;
            }
        }
    }
    results
}

/// Find the next match from `from`, in the given direction.
pub fn find_next(
    grid: &Grid,
    needle: &str,
    from: Point,
    options: SearchOptions,
) -> Option<Match> {
    let matches = find_all(grid, needle, options.case_insensitive);
    match options.direction {
        Direction::Forward => matches.into_iter().find(|m| m.start >= from),
        Direction::Backward => matches.into_iter().rev().find(|m| m.start < from),
    }
}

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
    fn finds_plain_text() {
        let t = term_with(&["hello world", "world peace"]);
        let matches = find_all(t.grid(), "world", false);
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].start, Point::new(Line(0), 6));
        assert_eq!(matches[1].start, Point::new(Line(1), 0));
    }

    #[test]
    fn case_insensitive() {
        let t = term_with(&["Hello WORLD"]);
        assert_eq!(find_all(t.grid(), "hello", false).len(), 0);
        assert_eq!(find_all(t.grid(), "hello", true).len(), 1);
    }

    #[test]
    fn search_spans_wrapped_lines() {
        let mut t = Terminal::new(5, 3, 100);
        for c in "abcdefgh".chars() {
            t.print(c);
        }
        // "cdef" straddles the wrap boundary.
        let matches = find_all(t.grid(), "cdef", false);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].start, Point::new(Line(0), 2));
        assert_eq!(matches[0].end.line, Line(1));
    }

    #[test]
    fn search_includes_scrollback() {
        let mut t = Terminal::new(10, 2, 100);
        for c in "needle".chars() {
            t.print(c);
        }
        t.linefeed();
        t.carriage_return();
        for c in "x".chars() {
            t.print(c);
        }
        t.linefeed(); // "needle" -> history
        let matches = find_all(t.grid(), "needle", false);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].start.line, Line(-1));
    }

    #[test]
    fn find_next_direction() {
        let t = term_with(&["foo bar foo"]);
        let fwd = find_next(
            t.grid(),
            "foo",
            Point::new(Line(0), 0),
            SearchOptions::default(),
        );
        assert_eq!(fwd.unwrap().start.col, 0);
        let fwd2 = find_next(
            t.grid(),
            "foo",
            Point::new(Line(0), 1),
            SearchOptions::default(),
        );
        assert_eq!(fwd2.unwrap().start.col, 8);
        let back = find_next(
            t.grid(),
            "foo",
            Point::new(Line(0), 9),
            SearchOptions {
                case_insensitive: false,
                direction: Direction::Backward,
            },
        );
        assert_eq!(back.unwrap().start.col, 8);
    }

    #[test]
    fn empty_needle_returns_nothing() {
        let t = term_with(&["abc"]);
        assert!(find_all(t.grid(), "", false).is_empty());
    }
}
