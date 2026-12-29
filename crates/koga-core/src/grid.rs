//! The terminal grid: visible screen (ring buffer) + scrollback history.
//!
//! Line indexing follows the Alacritty convention:
//! - `Line(0 .. screen_lines)` are visible lines, 0 = top of screen.
//! - Negative lines address scrollback: `Line(-1)` is the most recent
//!   history line (the one just above the screen top).

use std::collections::VecDeque;

use crate::cell::Cell;
use crate::row::{Row, RowExtra};

/// A line index. Negative values index into scrollback history.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash, Default)]
pub struct Line(pub isize);

impl Line {
    /// Offset this line by `n`. Named `offset` to avoid confusion with
    /// `std::ops::Add`.
    pub fn offset(self, n: isize) -> Line {
        Line(self.0 + n)
    }
}

/// A column index.
pub type Column = usize;

/// A position in the terminal.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Default, PartialOrd, Ord)]
pub struct Point {
    pub line: Line,
    pub col: Column,
}

impl Point {
    pub fn new(line: Line, col: Column) -> Point {
        Point { line, col }
    }
}

/// Inclusive range of lines, e.g. the scrolling region.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LineRange {
    pub start: Line,
    pub end: Line, // inclusive
}

impl LineRange {
    pub fn new(start: Line, end: Line) -> LineRange {
        LineRange { start, end }
    }

    pub fn contains(&self, line: Line) -> bool {
        line >= self.start && line <= self.end
    }

    pub fn len(&self) -> usize {
        (self.end.0 - self.start.0 + 1).max(0) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.end < self.start
    }
}

/// The result of a grid resize, describing how the cursor maps to the new
/// geometry.
#[derive(Clone, Copy, Debug, Default)]
pub struct ResizeOutcome {
    /// For non-reflow resizes: delta to apply to the cursor's screen line.
    pub cursor_line_delta: isize,
    /// For reflow resizes: the cursor's new (absolute line, column).
    pub reflowed_cursor: Option<(usize, usize)>,
}

/// The grid: screen lines plus scrollback.
#[derive(Clone, Debug)]
pub struct Grid {
    cols: usize,
    screen_lines: usize,
    max_history: usize,
    /// Monotonic count of history lines evicted from the front.
    /// Absolute line indices are relative to the oldest retained line,
    /// so each eviction shifts them down by one; image placements use
    /// this counter to re-anchor lazily.
    pub evictions: u64,
    /// Scrollback, oldest first. `history[len-1]` is Line(-1).
    history: VecDeque<Row>,
    /// Ring buffer of visible lines; logical line `i` lives at
    /// `screen[(zero + i) % screen_lines]`.
    screen: Vec<Row>,
    zero: usize,
}

impl Grid {
    pub fn new(cols: usize, screen_lines: usize, max_history: usize) -> Grid {
        let cols = cols.max(1);
        let screen_lines = screen_lines.max(1);
        Grid {
            cols,
            screen_lines,
            max_history,
            history: VecDeque::new(),
            screen: (0..screen_lines).map(|_| Row::new(cols)).collect(),
            zero: 0,
            evictions: 0,
        }
    }

    #[inline]
    pub fn cols(&self) -> usize {
        self.cols
    }

    #[inline]
    pub fn screen_lines(&self) -> usize {
        self.screen_lines
    }

    #[inline]
    pub fn history_size(&self) -> usize {
        self.history.len()
    }

    #[inline]
    pub fn max_history(&self) -> usize {
        self.max_history
    }

    pub fn set_max_history(&mut self, max: usize) {
        self.max_history = max;
        self.truncate_history();
    }

    fn truncate_history(&mut self) {
        while self.history.len() > self.max_history {
            self.history.pop_front();
        }
    }

    #[inline]
    fn phys(&self, line: Line) -> usize {
        (self.zero + line.0 as usize) % self.screen_lines
    }

    /// Get a visible line (0..screen_lines).
    #[inline]
    pub fn screen_line(&self, line: Line) -> &Row {
        debug_assert!(line.0 >= 0 && (line.0 as usize) < self.screen_lines);
        &self.screen[self.phys(line)]
    }

    #[inline]
    pub fn screen_line_mut(&mut self, line: Line) -> &mut Row {
        debug_assert!(line.0 >= 0 && (line.0 as usize) < self.screen_lines);
        let idx = self.phys(line);
        &mut self.screen[idx]
    }

    /// Get a history line. `Line(-1)` is the newest history entry.
    pub fn history_line(&self, line: Line) -> Option<&Row> {
        debug_assert!(line.0 < 0);
        let idx = self.history.len() as isize + line.0; // -1 -> len-1
        if idx < 0 {
            None
        } else {
            self.history.get(idx as usize)
        }
    }

    /// Access any line: visible or history.
    pub fn line(&self, line: Line) -> Option<&Row> {
        if line.0 >= 0 {
            if (line.0 as usize) < self.screen_lines {
                Some(self.screen_line(line))
            } else {
                None
            }
        } else {
            self.history_line(line)
        }
    }

    pub fn line_mut(&mut self, line: Line) -> Option<&mut Row> {
        if line.0 >= 0 {
            if (line.0 as usize) < self.screen_lines {
                Some(self.screen_line_mut(line))
            } else {
                None
            }
        } else {
            let idx = self.history.len() as isize + line.0;
            if idx < 0 {
                None
            } else {
                self.history.get_mut(idx as usize)
            }
        }
    }

    /// Total number of lines addressable (history + screen).
    pub fn total_lines(&self) -> usize {
        self.history.len() + self.screen_lines
    }

    /// Convert an absolute index (0 = oldest history line) to a `Line`.
    pub fn absolute_to_line(&self, abs: usize) -> Line {
        Line(abs as isize - self.history.len() as isize)
    }

    pub fn line_to_absolute(&self, line: Line) -> usize {
        (line.0 + self.history.len() as isize).max(0) as usize
    }

    /// Scroll the region `[start, end]` (visible lines) up by `n` lines.
    /// Lines scrolled off the top of a region that starts at line 0 are
    /// pushed into scrollback. `wrapped` flags travel with their content.
    pub fn scroll_up(&mut self, start: Line, end: Line, n: usize) {
        self.scroll_up_with_bg(start, end, n, crate::color::Color::Background);
    }

    pub(crate) fn scroll_up_with_bg(
        &mut self,
        start: Line,
        end: Line,
        n: usize,
        bg: crate::color::Color,
    ) {
        let span = (end.0 - start.0 + 1).max(0) as usize;
        let n = n.min(span);
        if n == 0 {
            return;
        }
        for _ in 0..n {
            let top_phys = self.phys(start);
            let top = std::mem::replace(&mut self.screen[top_phys], Row::with_bg(self.cols, bg));

            // Rotate the region up by one via swaps; the blank inserted at
            // `start` bubbles down to `end`.
            for i in 0..(end.0 - start.0) {
                let dst = self.phys(start.offset(i));
                let src = self.phys(start.offset(i + 1));
                self.screen.swap(dst, src);
            }

            if start.0 == 0 {
                self.push_history(top);
            }
        }
    }

    /// Scroll the region `[start, end]` down by `n` lines. Content scrolled
    /// off the bottom is discarded.
    pub fn scroll_down(&mut self, start: Line, end: Line, n: usize) {
        self.scroll_down_with_bg(start, end, n, crate::color::Color::Background);
    }

    pub(crate) fn scroll_down_with_bg(
        &mut self,
        start: Line,
        end: Line,
        n: usize,
        bg: crate::color::Color,
    ) {
        let span = (end.0 - start.0 + 1).max(0) as usize;
        let n = n.min(span);
        if n == 0 {
            return;
        }
        for _ in 0..n {
            let bottom_phys = self.phys(end);
            let _discarded =
                std::mem::replace(&mut self.screen[bottom_phys], Row::with_bg(self.cols, bg));

            for i in (0..(end.0 - start.0)).rev() {
                let dst = self.phys(start.offset(i + 1));
                let src = self.phys(start.offset(i));
                self.screen.swap(dst, src);
            }
        }
    }

    /// Push a line into scrollback, evicting the oldest line when full.
    pub fn push_history(&mut self, row: Row) {
        if self.max_history == 0 {
            return;
        }
        if self.history.len() >= self.max_history {
            self.history.pop_front();
            self.evictions = self.evictions.wrapping_add(1);
        }
        self.history.push_back(row);
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
    }

    /// Resize the grid. When `reflow` is true, wrapped lines are rejoined
    /// and re-wrapped to the new width.
    ///
    /// `cursor` is the cursor position as (absolute line, column) in the
    /// *old* geometry. Returns how the cursor map changed so the terminal
    /// layer can keep the cursor on the same logical content.
    pub fn resize(
        &mut self,
        cols: usize,
        screen_lines: usize,
        reflow: bool,
        cursor: Option<(usize, usize)>,
    ) -> ResizeOutcome {
        let cols = cols.max(1);
        let screen_lines = screen_lines.max(1);
        if cols == self.cols && screen_lines == self.screen_lines {
            return ResizeOutcome::default();
        }

        if reflow && cols != self.cols {
            return self.reflow(cols, screen_lines, cursor);
        }

        for row in self.screen.iter_mut().chain(self.history.iter_mut()) {
            row.shrink_to(cols);
            row.grow_to(cols, Cell::default());
            row.clear_dangling_wide();
        }
        self.cols = cols;

        let cursor_row = cursor.map(|(line, _)| line.saturating_sub(self.history.len()));
        let delta = self.resize_lines(screen_lines, cursor_row);
        ResizeOutcome {
            cursor_line_delta: delta,
            reflowed_cursor: None,
        }
    }

    /// Change only the number of visible lines, moving lines between
    /// scrollback and screen as needed. Returns the line delta that the
    /// cursor's *screen* line experiences (positive when history lines are
    /// pulled in above the cursor).
    fn resize_lines(&mut self, screen_lines: usize, cursor_row: Option<usize>) -> isize {
        if screen_lines == self.screen_lines {
            return 0;
        }
        // Materialize current visible lines in logical order.
        let mut visible: Vec<Row> = (0..self.screen_lines)
            .map(|i| self.screen[self.phys(Line(i as isize))].clone())
            .collect();

        let mut delta = 0isize;
        if screen_lines > self.screen_lines {
            let extra = screen_lines - self.screen_lines;
            // Reveal scrollback at the top first...
            let mut pulled = 0usize;
            while pulled < extra {
                if let Some(row) = self.history.pop_back() {
                    visible.insert(0, row);
                    delta += 1;
                } else {
                    // ...then add blank lines at the bottom.
                    visible.push(Row::new(self.cols));
                }
                pulled += 1;
            }
        } else {
            // A provisional window height can shrink after the shell has
            // printed its prompt. Discard blank rows below the cursor first.
            if let Some(row) = cursor_row {
                while visible.len() > screen_lines
                    && visible.len() > row + 1
                    && visible.last().is_some_and(row_is_blank)
                {
                    visible.pop();
                }
            }
            let remove = visible.len() - screen_lines;
            let removed: Vec<Row> = visible.drain(0..remove).collect();
            let mut pushed = 0isize;
            for row in removed {
                // Only lines above the cursor push it up; the terminal
                // clamps afterwards, so report the full amount.
                self.push_history(row);
                pushed += 1;
            }
            delta = -pushed;
        }

        self.screen = visible;
        self.zero = 0;
        self.screen_lines = screen_lines;
        delta
    }

    /// Reflow all lines (history + screen) to a new column count and
    /// visible-line count, tracking the cursor through the rewrap.
    fn reflow(
        &mut self,
        new_cols: usize,
        new_screen_lines: usize,
        cursor: Option<(usize, usize)>,
    ) -> ResizeOutcome {
        // Gather all lines in absolute order.
        let mut lines: Vec<Row> = Vec::with_capacity(self.total_lines());
        for row in self.history.drain(..) {
            lines.push(row);
        }
        for i in 0..self.screen_lines {
            lines.push(self.screen[self.phys(Line(i as isize))].clone());
        }
        let old_history_len = self.history.len();

        // Join soft-wrapped lines into logical lines. Each logical line
        // records where each source physical line's content begins, so the
        // cursor can be mapped through the join.
        struct Logical {
            row: Row,
            /// (source absolute line, cell offset of that line's start)
            segments: Vec<(usize, usize)>,
        }
        let mut logical: Vec<Logical> = Vec::new();
        let mut iter = lines.into_iter().enumerate();
        while let Some((abs, mut row)) = iter.next() {
            let mut segments = vec![(abs, 0usize)];
            loop {
                if !row.wrapped {
                    break;
                }
                match iter.next() {
                    Some((next_abs, next)) => {
                        let offset = row.cells_len();
                        row.join(next);
                        segments.push((next_abs, offset));
                    }
                    None => {
                        row.wrapped = false;
                        break;
                    }
                }
            }
            logical.push(Logical { row, segments });
        }

        // Map the cursor into logical-line coordinates.
        let cursor_logical: Option<(usize, usize)> = cursor.and_then(|(abs_line, col)| {
            // `abs_line` is relative to the *old* history length.
            let idx = abs_line;
            for (li, l) in logical.iter().enumerate() {
                for (seg_abs, seg_off) in &l.segments {
                    if *seg_abs == idx {
                        let content = l.row.cells_len();
                        let c = (*seg_off + col).min(content);
                        return Some((li, c));
                    }
                }
            }
            None
        });

        // Re-wrap to the new width, recording where each output row starts
        // within its logical line.
        let mut physical: Vec<Row> = Vec::new();
        let mut row_starts: Vec<(usize, usize)> = Vec::new(); // (logical idx, start col)
        for (li, l) in logical.iter().enumerate() {
            let rows = l.row.clone().split(new_cols);
            let n = rows.len();
            let mut s = 0usize;
            for (ri, r) in rows.iter().enumerate() {
                row_starts.push((li, s));
                if ri + 1 < n {
                    s += new_cols;
                }
                let _ = r;
            }
            physical.extend(rows);
        }

        // Map the cursor to its new physical row.
        let reflowed_cursor = cursor_logical.and_then(|(li, col)| {
            // Find the last row of this logical line whose start <= col.
            let mut best: Option<usize> = None;
            for (ri, (rli, start)) in row_starts.iter().enumerate() {
                if *rli == li && *start <= col {
                    best = Some(ri);
                }
            }
            best.map(|ri| {
                let (_, start) = row_starts[ri];
                (ri, col.saturating_sub(start))
            })
        });

        // Drop trailing blank rows that overflow the new screen height
        // before pushing content into history: empty space below the
        // content should disappear first, not scroll real content away.
        let cursor_row = reflowed_cursor.map(|(ri, _)| ri);
        while physical.len() > new_screen_lines {
            let Some(last) = physical.last() else { break };
            if !row_is_blank(last) {
                break;
            }
            if let Some(cr) = cursor_row {
                if cr >= physical.len() - 1 {
                    break; // never trim the cursor's own row
                }
            }
            physical.pop();
        }

        // The last `new_screen_lines` lines stay visible; the rest becomes
        // history (oldest first), bounded by max_history.
        let total = physical.len();
        let keep = total.min(new_screen_lines);
        let hist_count = total - keep;

        let mut new_history: VecDeque<Row> = physical[..hist_count].iter().cloned().collect();
        while new_history.len() > self.max_history {
            new_history.pop_front();
        }
        let dropped = hist_count - new_history.len();

        let mut new_screen: Vec<Row> = physical[hist_count..].to_vec();
        // Pad at the bottom: content stays top-aligned.
        while new_screen.len() < new_screen_lines {
            new_screen.push(Row::new(new_cols));
        }

        self.history = new_history;
        self.screen = new_screen;
        self.zero = 0;
        self.cols = new_cols;
        self.screen_lines = new_screen_lines;

        // Adjust the cursor's absolute line for dropped history and for the
        // visible window: keep the cursor row on screen when possible.
        let reflowed_cursor = reflowed_cursor.map(|(ri, col)| {
            let abs = ri.saturating_sub(dropped);
            // If the cursor row is above the visible window, pull lines
            // from history back onto the screen top.
            let hist_len = self.history.len();
            if abs < hist_len && !self.history.is_empty() {
                let pull = (hist_len - abs).min(self.screen_lines.saturating_sub(1));
                for _ in 0..pull {
                    if let Some(row) = self.history.pop_back() {
                        self.screen.insert(0, row);
                        if self.screen.len() > self.screen_lines {
                            self.screen.pop();
                        }
                    }
                }
            }
            let new_abs = abs.min(self.history.len() + self.screen_lines - 1);
            (new_abs, col)
        });
        let _ = old_history_len;

        ResizeOutcome {
            cursor_line_delta: 0,
            reflowed_cursor,
        }
    }

    /// Iterate over all lines from oldest history to bottom of screen.
    pub fn iter_all(&self) -> impl Iterator<Item = (Line, &Row)> + '_ {
        let hist = self.history.len() as isize;
        let screen = &self.screen;
        let zero = self.zero;
        let screen_lines = self.screen_lines;
        self.history
            .iter()
            .enumerate()
            .map(move |(i, r)| (Line(i as isize - hist), r))
            .chain(
                (0..screen_lines)
                    .map(move |i| (Line(i as isize), &screen[(zero + i) % screen_lines])),
            )
    }

    /// Clear the whole grid (both screen and history).
    pub fn reset(&mut self) {
        self.history.clear();
        for row in self.screen.iter_mut() {
            *row = Row::new(self.cols);
        }
        self.zero = 0;
    }

    /// Clear only visible lines.
    pub fn clear_screen(&mut self) {
        for i in 0..self.screen_lines {
            *self.screen_line_mut(Line(i as isize)) = Row::new(self.cols);
        }
    }
}

/// True when a row has no meaningful content (all default blank cells, no
/// extras, links or marker).
fn row_is_blank(row: &Row) -> bool {
    if row.marker.is_some() || !row.extras_slice().is_empty() || !row.links_slice().is_empty() {
        return false;
    }
    row.cells_slice().iter().all(|c| {
        c.c == ' '
            && c.flags == crate::cell::Flags::empty()
            && c.fg == crate::color::Color::Foreground
            && c.bg == crate::color::Color::Background
    })
}

impl Row {
    /// Append another row's content to this one (used by reflow when
    /// joining soft-wrapped lines).
    fn join(&mut self, mut next: Row) {
        let offset = self.cells_len();
        self.append_cells(&mut next);
        for e in next.take_extras() {
            self.push_extra_raw(e.col as usize + offset, &e.chars);
        }
        for (c, id) in next.take_links() {
            self.push_link_raw(c as usize + offset, id);
        }
        if self.marker.is_none() {
            self.marker = next.marker;
        }
        self.wrapped = next.wrapped;
    }

    /// Split this (logical) row into physical rows of exactly `cols` cells.
    /// Wide characters are kept atomic: a wide char that would straddle a
    /// boundary moves wholly to the next row. Trailing padding cells beyond
    /// the last meaningful cell are dropped so blank space does not multiply
    /// into extra lines.
    fn split(self, cols: usize) -> Vec<Row> {
        let cols = cols.max(2); // a wide char needs at least 2 columns
        let full_total = self.cells_len();
        let cells = self.cells_slice();
        let extras = self.extras_slice();
        let links = self.links_slice();
        let marker = self.marker;

        // Content ends at the last meaningful cell (content, attributes,
        // non-default colors, extras or links).
        let mut total = 0usize;
        for (i, cell) in cells.iter().enumerate() {
            let meaningful = cell.c != ' '
                || cell.flags != crate::cell::Flags::empty()
                || cell.fg != crate::color::Color::Foreground
                || cell.bg != crate::color::Color::Background;
            if meaningful {
                total = i + 1;
            }
        }
        for e in extras {
            total = total.max(e.col as usize + 1);
        }
        for (c, _) in links {
            total = total.max(*c as usize + 1);
        }
        // Include the spacer of a trailing wide char.
        if total < full_total && total > 0 && cells[total - 1].is_wide_char() {
            total += 1;
        }
        let total = total.min(full_total);

        let mut out: Vec<Row> = Vec::new();
        let mut i = 0usize;
        let mut extra_idx = 0usize;
        let mut link_idx = 0usize;

        while i < total || out.is_empty() {
            let mut row_cells: Vec<Cell> = Vec::with_capacity(cols);
            let mut row_extras: Vec<RowExtra> = Vec::new();
            let mut row_links: Vec<(u16, u32)> = Vec::new();

            while row_cells.len() < cols && i < total {
                let cell = cells[i];
                if cell.is_wide_char() && row_cells.len() + 2 > cols {
                    // Wide char would straddle the boundary: pad this row
                    // and emit the wide char on the next row.
                    break;
                }
                // Gather extras belonging to this cell.
                while extra_idx < extras.len() && (extras[extra_idx].col as usize) < i {
                    extra_idx += 1; // orphan extra; drop
                }
                if extra_idx < extras.len() && (extras[extra_idx].col as usize) == i {
                    row_extras.push(RowExtra {
                        col: row_cells.len() as u16,
                        chars: extras[extra_idx].chars.clone(),
                    });
                    extra_idx += 1;
                }
                while link_idx < links.len() && (links[link_idx].0 as usize) < i {
                    link_idx += 1;
                }
                if link_idx < links.len() && (links[link_idx].0 as usize) == i {
                    row_links.push((row_cells.len() as u16, links[link_idx].1));
                    link_idx += 1;
                }
                row_cells.push(cell);
                i += 1;
                if cell.is_wide_char() && i < total && cells[i].is_wide_spacer() {
                    row_cells.push(cells[i]);
                    i += 1;
                }
            }

            // Fix dangling spacers at row start.
            if row_cells
                .first()
                .map(|c| c.is_wide_spacer())
                .unwrap_or(false)
            {
                row_cells[0] = Cell::default();
            }
            // A wide char at the last position without its spacer.
            if let Some(last) = row_cells.last_mut() {
                if last.is_wide_char() {
                    last.flags.remove(crate::cell::Flags::WIDE_CHAR);
                }
            }

            while row_cells.len() < cols {
                row_cells.push(Cell::default());
            }

            let wrapped = i < total;
            let mut row = Row::from_parts(row_cells, row_extras, wrapped);
            for (c, id) in row_links {
                row.push_link_raw(c as usize, id);
            }
            if out.is_empty() {
                row.marker = marker;
            }
            out.push(row);
            if i >= total {
                break;
            }
        }

        if out.is_empty() {
            out.push(Row::new(cols));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::Flags;

    fn grid(cols: usize, lines: usize, hist: usize) -> Grid {
        Grid::new(cols, lines, hist)
    }

    fn fill_row(row: &mut Row, ch: char) {
        for i in 0..row.len() {
            row.cell_mut(i).c = ch;
        }
    }

    #[test]
    fn scroll_up_pushes_to_history() {
        let mut g = grid(5, 3, 10);
        fill_row(g.screen_line_mut(Line(0)), 'a');
        fill_row(g.screen_line_mut(Line(1)), 'b');
        fill_row(g.screen_line_mut(Line(2)), 'c');
        g.scroll_up(Line(0), Line(2), 1);
        assert_eq!(g.screen_line(Line(0)).cell(0).c, 'b');
        assert_eq!(g.screen_line(Line(1)).cell(0).c, 'c');
        assert_eq!(g.screen_line(Line(2)).cell(0).c, ' ');
        assert_eq!(g.history_size(), 1);
        assert_eq!(g.history_line(Line(-1)).unwrap().cell(0).c, 'a');
    }

    #[test]
    fn scroll_up_multiple() {
        let mut g = grid(5, 3, 10);
        fill_row(g.screen_line_mut(Line(0)), 'a');
        fill_row(g.screen_line_mut(Line(1)), 'b');
        fill_row(g.screen_line_mut(Line(2)), 'c');
        g.scroll_up(Line(0), Line(2), 2);
        assert_eq!(g.screen_line(Line(0)).cell(0).c, 'c');
        assert_eq!(g.history_size(), 2);
        assert_eq!(g.history_line(Line(-2)).unwrap().cell(0).c, 'a');
        assert_eq!(g.history_line(Line(-1)).unwrap().cell(0).c, 'b');
    }

    #[test]
    fn scroll_up_with_region_preserves_outside() {
        let mut g = grid(5, 4, 10);
        for (i, ch) in ['a', 'b', 'c', 'd'].iter().enumerate() {
            fill_row(g.screen_line_mut(Line(i as isize)), *ch);
        }
        g.scroll_up(Line(1), Line(2), 1);
        assert_eq!(g.screen_line(Line(0)).cell(0).c, 'a');
        assert_eq!(g.screen_line(Line(1)).cell(0).c, 'c');
        assert_eq!(g.screen_line(Line(2)).cell(0).c, ' ');
        assert_eq!(g.screen_line(Line(3)).cell(0).c, 'd');
        assert_eq!(g.history_size(), 0, "region not at top: no history");
    }

    #[test]
    fn scroll_down_discards_bottom() {
        let mut g = grid(5, 3, 10);
        fill_row(g.screen_line_mut(Line(0)), 'a');
        fill_row(g.screen_line_mut(Line(1)), 'b');
        fill_row(g.screen_line_mut(Line(2)), 'c');
        g.scroll_down(Line(0), Line(2), 1);
        assert_eq!(g.screen_line(Line(0)).cell(0).c, ' ');
        assert_eq!(g.screen_line(Line(1)).cell(0).c, 'a');
        assert_eq!(g.screen_line(Line(2)).cell(0).c, 'b');
        assert_eq!(g.history_size(), 0);
    }

    #[test]
    fn scroll_up_preserves_wrapped_flag() {
        let mut g = grid(5, 3, 10);
        g.screen_line_mut(Line(0)).wrapped = true;
        fill_row(g.screen_line_mut(Line(0)), 'a');
        fill_row(g.screen_line_mut(Line(1)), 'b');
        g.scroll_up(Line(0), Line(2), 1);
        // The wrapped flag travels with the content into history.
        assert!(g.history_line(Line(-1)).unwrap().wrapped);
    }

    #[test]
    fn history_is_bounded() {
        let mut g = grid(5, 2, 3);
        for i in 0..10u8 {
            let mut row = Row::new(5);
            row.cell_mut(0).c = (b'a' + i) as char;
            g.push_history(row);
        }
        assert_eq!(g.history_size(), 3);
        assert_eq!(g.history_line(Line(-1)).unwrap().cell(0).c, 'j');
        assert_eq!(g.history_line(Line(-3)).unwrap().cell(0).c, 'h');
        assert!(g.history_line(Line(-4)).is_none());
    }

    #[test]
    fn resize_grows_screen_from_history_then_blanks() {
        let mut g = grid(5, 2, 10);
        let mut r = Row::new(5);
        r.cell_mut(0).c = 'h';
        g.push_history(r);
        fill_row(g.screen_line_mut(Line(0)), 'a');
        fill_row(g.screen_line_mut(Line(1)), 'b');
        g.resize(5, 4, false, None);
        assert_eq!(g.screen_lines(), 4);
        assert_eq!(g.screen_line(Line(0)).cell(0).c, 'h');
        assert_eq!(g.screen_line(Line(1)).cell(0).c, 'a');
        assert_eq!(g.screen_line(Line(2)).cell(0).c, 'b');
        assert_eq!(g.screen_line(Line(3)).cell(0).c, ' ');
        assert_eq!(g.history_size(), 0);
    }

    #[test]
    fn resize_shrinks_screen_into_history() {
        let mut g = grid(5, 3, 10);
        fill_row(g.screen_line_mut(Line(0)), 'a');
        fill_row(g.screen_line_mut(Line(1)), 'b');
        fill_row(g.screen_line_mut(Line(2)), 'c');
        g.resize(5, 2, false, None);
        assert_eq!(g.screen_lines(), 2);
        assert_eq!(g.history_size(), 1);
        assert_eq!(g.screen_line(Line(0)).cell(0).c, 'b');
        assert_eq!(g.history_line(Line(-1)).unwrap().cell(0).c, 'a');
    }

    #[test]
    fn resize_cols_truncates_and_grows() {
        let mut g = grid(5, 2, 10);
        g.screen_line_mut(Line(0)).cell_mut(4).c = 'x';
        g.resize(3, 2, false, None);
        assert_eq!(g.cols(), 3);
        assert_eq!(g.screen_line(Line(0)).len(), 3);
        g.resize(6, 2, false, None);
        assert_eq!(g.screen_line(Line(0)).len(), 6);
        assert_eq!(g.screen_line(Line(0)).cell(5).c, ' ');
    }

    #[test]
    fn reflow_joins_wrapped_lines() {
        let mut g = grid(5, 4, 10);
        {
            let r = g.screen_line_mut(Line(0));
            for (i, ch) in "abcde".chars().enumerate() {
                r.cell_mut(i).c = ch;
            }
            r.wrapped = true;
        }
        {
            let r = g.screen_line_mut(Line(1));
            for (i, ch) in "fghij".chars().enumerate() {
                r.cell_mut(i).c = ch;
            }
        }
        g.resize(10, 4, true, None);
        assert_eq!(g.cols(), 10);
        let text: String = g.screen_line(Line(0)).text().trim_end().to_string();
        assert_eq!(text, "abcdefghij");
        assert!(!g.screen_line(Line(0)).wrapped);
    }

    #[test]
    fn reflow_splits_long_lines() {
        let mut g = grid(10, 4, 10);
        {
            let r = g.screen_line_mut(Line(0));
            for (i, ch) in "abcdefghij".chars().enumerate() {
                r.cell_mut(i).c = ch;
            }
        }
        g.resize(5, 4, true, None);
        assert_eq!(g.screen_line(Line(0)).text().trim_end(), "abcde");
        assert!(g.screen_line(Line(0)).wrapped);
        assert_eq!(g.screen_line(Line(1)).text().trim_end(), "fghij");
    }

    #[test]
    fn reflow_keeps_wide_chars_atomic() {
        let mut g = grid(4, 4, 10);
        {
            let r = g.screen_line_mut(Line(0));
            r.cell_mut(0).c = 'a';
            r.cell_mut(1).c = 'b';
            // Wide char at col 2 occupies cols 2-3.
            r.cell_mut(2).c = '世';
            r.cell_mut(2).flags.insert(Flags::WIDE_CHAR);
            r.cell_mut(3).flags.insert(Flags::WIDE_SPACER);
            r.wrapped = true;
        }
        {
            let r = g.screen_line_mut(Line(1));
            r.cell_mut(0).c = 'c';
        }
        // Reflow to width 3: "ab" + wide char cannot fit in remaining 1 col.
        g.resize(3, 4, true, None);
        // The wide char must survive whole, on exactly one row, either on
        // screen or in history (content above the window scrolls back).
        let mut found = 0;
        for (_, row) in g.iter_all() {
            let text = row.text();
            if text.contains('世') {
                found += 1;
                // Wide char occupies a full cell pair on this row.
                let cols: Vec<_> = (0..row.len()).filter(|&i| row.cell(i).c == '世').collect();
                assert_eq!(cols.len(), 1, "wide char appears once per row");
                let i = cols[0];
                assert!(row.cell(i).is_wide_char());
                assert!(i + 1 < row.len() && row.cell(i + 1).is_wide_spacer());
            }
        }
        assert_eq!(found, 1, "wide char preserved exactly once");
    }

    #[test]
    fn absolute_line_mapping() {
        let mut g = grid(5, 2, 10);
        g.push_history(Row::new(5));
        g.push_history(Row::new(5));
        assert_eq!(g.absolute_to_line(0), Line(-2));
        assert_eq!(g.absolute_to_line(2), Line(0));
        assert_eq!(g.line_to_absolute(Line(-1)), 1);
        assert_eq!(g.line_to_absolute(Line(1)), 3);
    }

    #[test]
    fn iter_all_covers_history_and_screen() {
        let mut g = grid(5, 2, 10);
        g.push_history(Row::new(5));
        let count = g.iter_all().count();
        assert_eq!(count, 3);
        let lines: Vec<Line> = g.iter_all().map(|(l, _)| l).collect();
        assert_eq!(lines, vec![Line(-1), Line(0), Line(1)]);
    }
}
