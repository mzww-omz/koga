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

/// Stream physical rows, retaining only a possible match prefix across wraps.
pub struct Scanner {
    needle: String,
    insensitive: bool,
    limit: usize,
    matches: Vec<Match>,
    pending: String,
    points: Vec<Point>,
}

impl Scanner {
    pub fn new(needle: &str, insensitive: bool, limit: usize) -> Self {
        Self {
            needle: if insensitive {
                needle.to_lowercase()
            } else {
                needle.to_owned()
            },
            insensitive,
            limit,
            matches: Vec::new(),
            pending: String::new(),
            points: Vec::new(),
        }
    }

    pub fn push(&mut self, line: Line, row: &crate::Row) -> bool {
        if self.needle.is_empty() || self.matches.len() >= self.limit {
            return false;
        }
        let mut text = std::mem::take(&mut self.pending);
        for (col, cell) in row.cells().iter().enumerate() {
            if cell.is_wide_spacer() {
                continue;
            }
            if row.extras().is_empty() {
                text.push(cell.c);
            } else {
                text.extend(row.cluster_at(col));
            }
        }
        if !row.wrapped {
            text.truncate(text.trim_end().len());
        }
        if self.insensitive {
            text = text.to_lowercase();
        }
        if text.contains(&self.needle) || row.wrapped {
            for (col, cell) in row.cells().iter().enumerate() {
                if cell.is_wide_spacer() {
                    continue;
                }
                if !self.insensitive && row.extras().is_empty() {
                    self.points.extend(std::iter::repeat_n(
                        Point::new(line, col),
                        cell.c.len_utf8(),
                    ));
                    continue;
                }
                for ch in row.cluster_at(col) {
                    let len = if self.insensitive {
                        ch.to_lowercase().map(char::len_utf8).sum()
                    } else {
                        ch.len_utf8()
                    };
                    self.points
                        .extend(std::iter::repeat_n(Point::new(line, col), len));
                }
            }
            let mut offset = 0;
            for (start, _) in text.match_indices(&self.needle) {
                offset = start + self.needle.len();
                self.matches.push(Match {
                    start: self.points[start],
                    end: self.points[offset - 1],
                });
                if self.matches.len() == self.limit {
                    return false;
                }
            }
            if row.wrapped {
                let mut keep = offset.max(text.len().saturating_sub(self.needle.len() - 1));
                while !text.is_char_boundary(keep) {
                    keep += 1;
                }
                self.pending.push_str(&text[keep..]);
                self.points.truncate(text.len());
                self.points.drain(..keep);
                return true;
            }
        }
        self.points.clear();
        true
    }

    pub fn finish(self) -> Vec<Match> {
        self.matches
    }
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
    let mut scanner = Scanner::new(needle, case_insensitive, limit);
    for (line, row) in grid.iter_all() {
        if !scanner.push(line, row) {
            break;
        }
    }
    scanner.finish()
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
    fn lowercase_expansion_keeps_cell_positions() {
        let t = term_with(&["İ界X"]);
        let hits = find_all(t.grid(), "x", true);
        assert_eq!(hits[0].start.col, 3);
    }

    #[test]
    fn wrapped_spaces_preserve_offsets() {
        let mut t = Terminal::new(4, 2, 0);
        for c in "ab  cd".chars() {
            t.print(c);
        }
        let hits = find_all(t.grid(), "b  c", false);
        assert_eq!(hits[0].end, Point::new(Line(1), 0));
    }

    #[test]
    fn limited_search_caps_results() {
        let t = term_with(&["foo foo foo foo foo"]);
        assert_eq!(find_all_limited(t.grid(), "foo", false, 3).len(), 3);
        assert_eq!(find_all_limited(t.grid(), "foo", false, 0).len(), 0);
        assert_eq!(find_all_limited(t.grid(), "foo", false, 100).len(), 5);
    }
}
