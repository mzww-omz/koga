//! Scrollback search: plain text, case-insensitive, and substring search
//! over logical (reflow-joined) lines.
//!
//! Performance note (measured with koga-bench): cell mapping is built
//! lazily — only for lines that actually contain a match — because
//! building it for every line dominated search time over large
//! scrollback buffers.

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

/// A logical line: text of a row plus its wrapped continuations.
struct LogicalLine {
    text: String,
    start_line: Line,
    end_line: Line,
}

fn logical_lines(grid: &Grid) -> Vec<LogicalLine> {
    let mut out: Vec<LogicalLine> = Vec::new();
    for (line, row) in grid.iter_all() {
        let prev_wrapped = grid
            .line(line.offset(-1))
            .map(|r| r.wrapped)
            .unwrap_or(false);
        let text = row.text();
        let trimmed = text.trim_end();
        match out.last_mut() {
            Some(cur) if prev_wrapped => {
                cur.text.push_str(trimmed);
                cur.end_line = line;
                continue;
            }
            _ => {}
        }
        out.push(LogicalLine {
            text: trimmed.to_string(),
            start_line: line,
            end_line: line,
        });
    }
    out
}

/// Build the byte-offset -> cell map for one logical line, walking its
/// rows once. Built lazily: only for lines that contain a match.
fn cell_map(grid: &Grid, logical: &LogicalLine) -> Vec<(Line, usize)> {
    let mut cells = Vec::with_capacity(logical.text.len());
    let mut line = logical.start_line;
    while let Some(row) = grid.line(line) {
        let has_extras = !row.extras().is_empty();
        let mut col = 0usize;
        while col < row.len() {
            let cell = row.cell(col);
            if cell.is_wide_spacer() {
                col += 1;
                continue;
            }
            if has_extras {
                for c in row.cluster_at(col) {
                    for _ in 0..c.len_utf8() {
                        cells.push((line, col));
                    }
                }
            } else {
                for _ in 0..cell.c.len_utf8() {
                    cells.push((line, col));
                }
            }
            col += if cell.is_wide_char() { 2 } else { 1 };
        }
        if line == logical.end_line {
            break;
        }
        line = line.offset(1);
    }
    cells.truncate(logical.text.len());
    cells
}

/// Find all matches of `needle` in the grid (history + screen).
/// Returns matches in absolute order (oldest first).
pub fn find_all(grid: &Grid, needle: &str, case_insensitive: bool) -> Vec<Match> {
    find_all_limited(grid, needle, case_insensitive, usize::MAX)
}

/// `find_all` with a result cap. Stops scanning once `limit` matches
/// are collected, bounding both memory and latency for queries with
/// very many hits over large scrollback buffers.
pub fn find_all_limited(
    grid: &Grid,
    needle: &str,
    case_insensitive: bool,
    limit: usize,
) -> Vec<Match> {
    if needle.is_empty() || limit == 0 {
        return Vec::new();
    }
    let needle_cmp = if case_insensitive {
        needle.to_lowercase()
    } else {
        needle.to_string()
    };
    let mut results = Vec::new();
    for logical in logical_lines(grid) {
        if logical.text.is_empty() {
            continue;
        }
        // Avoid cloning when case-sensitive: search the &str directly.
        let haystack_owned;
        let haystack: &str = if case_insensitive {
            haystack_owned = logical.text.to_lowercase();
            &haystack_owned
        } else {
            &logical.text
        };
        // Collect byte ranges first; build the cell map only if this
        // line actually matched (once per line, not once per match).
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        let mut start = 0usize;
        while start <= haystack.len() {
            let Some(pos) = haystack[start..].find(&needle_cmp) else {
                break;
            };
            let abs = start + pos;
            let end = abs + needle_cmp.len();
            ranges.push((abs, end));
            start = end.max(abs + 1);
        }
        if ranges.is_empty() {
            continue;
        }
        let cells = cell_map(grid, &logical);
        for (abs, end) in ranges {
            let start_cell = cells.get(abs).copied();
            let end_cell = cells.get(end.saturating_sub(1)).copied().or(start_cell);
            if let (Some((sl, sc)), Some((el, ec))) = (start_cell, end_cell) {
                results.push(Match {
                    start: Point::new(sl, sc),
                    end: Point::new(el, ec),
                });
                if results.len() >= limit {
                    return results;
                }
            }
        }
    }
    results
}

/// Find the next match from `from`, in the given direction.
pub fn find_next(grid: &Grid, needle: &str, from: Point, options: SearchOptions) -> Option<Match> {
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

    #[test]
    fn match_end_maps_to_last_char_cell() {
        let t = term_with(&["hello world"]);
        let matches = find_all(t.grid(), "world", false);
        assert_eq!(matches[0].end, Point::new(Line(0), 10));
    }

    #[test]
    fn unicode_needle_maps_correctly() {
        let t = term_with(&["a世b世界c"]);
        let matches = find_all(t.grid(), "世界", false);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].start, Point::new(Line(0), 4)); // a=0 世=1-2 b=3 世=4-5
    }

    #[test]
    fn limited_search_caps_results() {
        let t = term_with(&["foo foo foo foo foo"]);
        assert_eq!(find_all_limited(t.grid(), "foo", false, 3).len(), 3);
        assert_eq!(find_all_limited(t.grid(), "foo", false, 0).len(), 0);
        assert_eq!(find_all_limited(t.grid(), "foo", false, 100).len(), 5);
    }
}
