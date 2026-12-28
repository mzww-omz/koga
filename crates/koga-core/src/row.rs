//! A row of cells plus row-level metadata.
//!
//! Zero-width grapheme continuations (combining marks, ZWJ sequences,
//! variation selectors beyond the first scalar) are stored in `extras`,
//! keyed by the column of the cell they attach to. This keeps `Cell` small
//! while preserving exact text for selection, copy, and search.

use crate::cell::Cell;
use crate::color::Color;

/// Zero-width characters attached to a cell at `col`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowExtra {
    pub col: u16,
    /// Continuation scalars (everything after the cell's own char),
    /// in logical order.
    pub chars: Box<[char]>,
}

/// Shell-integration marker (OSC 133 / OSC 633) attached to a line.
/// Markers travel with their row during scrolling and reflow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineMarker {
    PromptStart,
    CommandStart,
    CommandExecuted,
    CommandFinished,
}

/// One line of the terminal grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    cells: Vec<Cell>,
    extras: Vec<RowExtra>,
    /// Hyperlink ids (OSC 8) per column, sparse and sorted.
    links: Vec<(u16, u32)>,
    /// Shell integration marker for this line, if any.
    pub marker: Option<LineMarker>,
    /// True when the *next* line is a visual continuation of this line
    /// (soft wrap). Used by reflow, selection and search.
    pub wrapped: bool,
}

impl Row {
    pub fn new(cols: usize) -> Row {
        Row {
            cells: vec![Cell::default(); cols],
            extras: Vec::new(),
            links: Vec::new(),
            marker: None,
            wrapped: false,
        }
    }

    pub fn with_bg(cols: usize, bg: Color) -> Row {
        Row {
            cells: vec![Cell::blank_with_bg(bg); cols],
            extras: Vec::new(),
            links: Vec::new(),
            marker: None,
            wrapped: false,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    #[inline]
    pub fn cell(&self, col: usize) -> &Cell {
        &self.cells[col]
    }

    #[inline]
    pub fn cell_mut(&mut self, col: usize) -> &mut Cell {
        &mut self.cells[col]
    }

    #[inline]
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    pub fn shrink_to(&mut self, cols: usize) {
        self.cells.truncate(cols);
        self.extras.retain(|e| (e.col as usize) < cols);
        self.links.retain(|(c, _)| (*c as usize) < cols);
    }

    pub fn grow_to(&mut self, cols: usize, template: Cell) {
        if cols > self.cells.len() {
            self.cells.resize(cols, template);
        }
    }

    /// Remove any wide-char pairing that would dangle after truncation.
    pub fn clear_dangling_wide(&mut self) {
        self.repair_wide(Color::Background);
    }

    pub(crate) fn repair_wide(&mut self, bg: Color) {
        let len = self.cells.len();
        for i in 0..len {
            let wide = self.cells[i].is_wide_char();
            let spacer = self.cells[i].is_wide_spacer();
            if (wide && (i + 1 >= len || !self.cells[i + 1].is_wide_spacer()))
                || (spacer && (i == 0 || !self.cells[i - 1].is_wide_char()))
            {
                self.cells[i] = Cell::blank_with_bg(bg);
                self.clear_extras_at(i);
                self.set_link(i, None);
            }
        }
    }

    /// Attach zero-width continuation scalars to the cell at `col`.
    pub fn push_extra(&mut self, col: usize, chars: &[char]) {
        if chars.is_empty() {
            return;
        }
        match self.extras.binary_search_by_key(&(col as u16), |e| e.col) {
            Ok(idx) => {
                let mut merged: Vec<char> = self.extras[idx].chars.to_vec();
                merged.extend_from_slice(chars);
                self.extras[idx].chars = merged.into_boxed_slice();
            }
            Err(idx) => {
                self.extras.insert(
                    idx,
                    RowExtra {
                        col: col as u16,
                        chars: chars.into(),
                    },
                );
            }
        }
    }

    /// All scalars of the grapheme cluster rooted at `col`.
    pub fn cluster_at(&self, col: usize) -> Vec<char> {
        let mut out = vec![self.cells[col].c];
        if let Ok(idx) = self.extras.binary_search_by_key(&(col as u16), |e| e.col) {
            out.extend_from_slice(&self.extras[idx].chars);
        }
        out
    }

    pub fn extras(&self) -> &[RowExtra] {
        &self.extras
    }

    pub fn clear_extras_at(&mut self, col: usize) {
        if let Ok(idx) = self.extras.binary_search_by_key(&(col as u16), |e| e.col) {
            self.extras.remove(idx);
        }
    }

    /// Remove extras in a column range [start, end).
    pub fn clear_extras_range(&mut self, start: usize, end: usize) {
        self.extras
            .retain(|e| (e.col as usize) < start || (e.col as usize) >= end);
    }

    /// Shift extras at columns >= `from` by `delta` (used by insert/delete).
    pub fn shift_extras(&mut self, from: usize, delta: isize, cols: usize) {
        self.extras
            .retain(|e| (e.col as usize) < from || (e.col as isize + delta) < cols as isize);
        for e in self.extras.iter_mut() {
            if e.col as usize >= from {
                let new = (e.col as isize) + delta;
                e.col = new.clamp(0, cols.saturating_sub(1) as isize) as u16;
            }
        }
        self.extras.sort_by_key(|e| e.col);
        // Merge any entries that collapsed onto the same column.
        let mut merged: Vec<RowExtra> = Vec::with_capacity(self.extras.len());
        for e in self.extras.drain(..) {
            if let Some(last) = merged.last_mut() {
                if last.col == e.col {
                    let mut chars = last.chars.to_vec();
                    chars.extend_from_slice(&e.chars);
                    last.chars = chars.into_boxed_slice();
                    continue;
                }
            }
            merged.push(e);
        }
        self.extras = merged;
    }

    /// Last column with meaningful content (non-blank char, attributes,
    /// non-default colors, extras or hyperlink), if any.
    pub fn last_content_col(&self) -> Option<usize> {
        let mut last = None;
        for (i, c) in self.cells.iter().enumerate() {
            let meaningful = c.c != ' '
                || c.flags != crate::cell::Flags::empty()
                || c.fg != Color::Foreground
                || c.bg != Color::Background;
            if meaningful {
                last = Some(i);
            }
        }
        for e in &self.extras {
            last = Some(last.map_or(e.col as usize, |l: usize| l.max(e.col as usize)));
        }
        for (c, _) in &self.links {
            last = Some(last.map_or(*c as usize, |l: usize| l.max(*c as usize)));
        }
        last
    }

    /// Text content of the row, including zero-width clusters.
    /// Wide spacers contribute nothing.
    pub fn text(&self) -> String {
        let mut s = String::new();
        let mut col = 0;
        while col < self.cells.len() {
            let cell = &self.cells[col];
            if cell.is_wide_spacer() {
                col += 1;
                continue;
            }
            for c in self.cluster_at(col) {
                s.push(c);
            }
            col += if cell.is_wide_char() { 2 } else { 1 };
        }
        s
    }

    /// Remove trailing blank cells' *extras* only; cell storage always stays
    /// exactly `cols` wide so indexing invariants hold everywhere.
    pub fn normalize(&mut self) {
        let len = self.cells.len();
        self.extras.retain(|e| (e.col as usize) < len);
    }

    // -- crate-internal accessors used by grid reflow -----------------------

    pub(crate) fn cells_len(&self) -> usize {
        self.cells.len()
    }

    pub(crate) fn cells_slice(&self) -> &[Cell] {
        &self.cells
    }

    pub(crate) fn extras_slice(&self) -> &[RowExtra] {
        &self.extras
    }

    pub(crate) fn links_slice(&self) -> &[(u16, u32)] {
        &self.links
    }

    pub(crate) fn append_cells(&mut self, next: &mut Row) {
        self.cells.append(&mut next.cells);
    }

    pub(crate) fn take_extras(&mut self) -> Vec<RowExtra> {
        std::mem::take(&mut self.extras)
    }

    pub(crate) fn take_links(&mut self) -> Vec<(u16, u32)> {
        std::mem::take(&mut self.links)
    }

    pub(crate) fn push_link_raw(&mut self, col: usize, id: u32) {
        self.links.push((col as u16, id));
    }

    pub(crate) fn push_extra_raw(&mut self, col: usize, chars: &[char]) {
        self.extras.push(RowExtra {
            col: col as u16,
            chars: chars.into(),
        });
    }

    pub(crate) fn from_parts(cells: Vec<Cell>, extras: Vec<RowExtra>, wrapped: bool) -> Row {
        Row {
            cells,
            extras,
            links: Vec::new(),
            marker: None,
            wrapped,
        }
    }

    // -- hyperlinks (OSC 8) -------------------------------------------------

    /// Associate a hyperlink id with a cell column.
    pub fn set_link(&mut self, col: usize, id: Option<u32>) {
        self.links.retain(|(c, _)| *c as usize != col);
        if let Some(id) = id {
            match self.links.binary_search_by_key(&(col as u16), |(c, _)| *c) {
                Ok(idx) => self.links[idx].1 = id,
                Err(idx) => self.links.insert(idx, (col as u16, id)),
            }
        }
    }

    /// Hyperlink id at a column, if any.
    pub fn link_at(&self, col: usize) -> Option<u32> {
        self.links
            .binary_search_by_key(&(col as u16), |(c, _)| *c)
            .ok()
            .map(|idx| self.links[idx].1)
    }

    pub fn clear_links_range(&mut self, start: usize, end: usize) {
        self.links
            .retain(|(c, _)| (*c as usize) < start || (*c as usize) >= end);
    }

    pub fn shift_links(&mut self, from: usize, delta: isize, cols: usize) {
        self.links
            .retain(|(c, _)| (*c as usize) < from || (*c as isize + delta) < cols as isize);
        for (c, _) in self.links.iter_mut() {
            if *c as usize >= from {
                let new = (*c as isize) + delta;
                *c = new.clamp(0, cols.saturating_sub(1) as isize) as u16;
            }
        }
        self.links.sort_by_key(|(c, _)| *c);
        self.links.dedup_by_key(|(c, _)| *c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_text_includes_extras() {
        let mut row = Row::new(10);
        row.cell_mut(0).c = 'e';
        row.push_extra(0, &['\u{0301}']); // combining acute
        row.cell_mut(1).c = 'x';
        assert_eq!(row.text().trim_end(), "e\u{0301}x");
    }

    #[test]
    fn wide_char_text_skips_spacer() {
        let mut row = Row::new(4);
        {
            let c = row.cell_mut(0);
            c.c = '世';
            c.flags.insert(crate::cell::Flags::WIDE_CHAR);
        }
        row.cell_mut(1)
            .flags
            .insert(crate::cell::Flags::WIDE_SPACER);
        row.cell_mut(2).c = 'a';
        assert_eq!(row.text(), "世a ");
    }

    #[test]
    fn extras_merge_on_same_column() {
        let mut row = Row::new(5);
        row.push_extra(2, &['a']);
        row.push_extra(2, &['b']);
        assert_eq!(row.extras().len(), 1);
        assert_eq!(row.cluster_at(2), vec![' ', 'a', 'b']);
    }

    #[test]
    fn shift_extras_clamps_and_merges() {
        let mut row = Row::new(5);
        row.push_extra(3, &['x']);
        row.push_extra(4, &['y']);
        row.shift_extras(3, -5, 5);
        assert!(row.extras().iter().all(|e| e.col == 0));
        assert_eq!(row.extras().len(), 1);
    }

    #[test]
    fn clear_dangling_wide_after_truncate() {
        let mut row = Row::new(4);
        row.cell_mut(2).c = '世';
        row.cell_mut(2).flags.insert(crate::cell::Flags::WIDE_CHAR);
        row.cell_mut(3)
            .flags
            .insert(crate::cell::Flags::WIDE_SPACER);
        row.shrink_to(3);
        row.clear_dangling_wide();
        assert!(!row.cell(2).is_wide_char());
    }
}
