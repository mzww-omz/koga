//! The terminal: complete emulation state, independent of any OS or GPU.
//!
//! `Terminal` owns the grid(s), cursor, modes, charsets, tab stops and
//! scroll region, and implements the *semantics* of terminal operations.
//! The protocol layer (`koga-protocol`) translates escape sequences into
//! calls on this type; the app layer drains responses and damage events.

use crate::cell::{Cell, Flags, UnderlineStyle};
use crate::charset::Charsets;
use crate::color::Color;
use crate::cursor::{Cursor, CursorStyle, Pen};
use crate::grid::{Grid, Line, LineRange, Point};
use crate::mode::Modes;
use crate::row::LineMarker;
use crate::tabs::TabStops;
use crate::unicode::{
    is_emoji_joinable, is_emoji_modifier, is_regional_indicator, is_zero_width, WidthPolicy,
};

/// Cursor handling when switching grids (see `switch_grid`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GridCursor {
    Restore,
    Home,
    Carry,
}

/// Which grid is active.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GridKind {
    Primary,
    Alternate,
}

/// Damage tracking for renderers: which parts of the screen changed.
#[derive(Clone, Debug, Default)]
pub struct Damage {
    /// Everything must be redrawn (resize, font change, full erase...).
    pub full: bool,
    /// Per-visible-line damage bits.
    pub lines: Vec<bool>,
    /// Cursor shape/position/visibility changed.
    pub cursor: bool,
    /// Title or icon changed.
    pub title: bool,
    /// Bell rang.
    pub bell: bool,
}

impl Damage {
    fn new(screen_lines: usize) -> Damage {
        Damage {
            full: false,
            lines: vec![false; screen_lines],
            cursor: false,
            title: false,
            bell: false,
        }
    }

    fn resize(&mut self, screen_lines: usize) {
        self.lines.resize(screen_lines, true);
        self.full = true;
    }

    pub fn is_damaged(&self) -> bool {
        self.full || self.cursor || self.title || self.bell || self.lines.iter().any(|l| *l)
    }
}

/// Saved cursor state (DECSC/DECRC, and mode 1048/1049).
#[derive(Clone, Copy, Debug)]
struct SavedCursor {
    cursor: Cursor,
    charsets: Charsets,
    origin: bool,
    pending_wrap: bool,
}

/// The terminal emulation state.
#[derive(Clone, Debug)]
pub struct Terminal {
    cols: usize,
    rows: usize,
    grid: Grid,
    alt_grid: Grid,
    active: GridKind,
    cursor: Cursor,
    saved_cursor: Option<SavedCursor>,
    saved_cursor_alt: Option<SavedCursor>,
    saved_cursor_1049: Option<SavedCursor>,
    pub modes: Modes,
    pub tabs: TabStops,
    pub charsets: Charsets,
    scroll_region: Option<LineRange>,
    pending_wrap: bool,
    width_policy: WidthPolicy,
    reflow_on_resize: bool,
    /// Window title (OSC 0/2) and icon name (OSC 1).
    pub title: String,
    pub icon_name: String,
    /// Hyperlink table: id -> URI (OSC 8).
    hyperlinks: Vec<String>,
    current_link: Option<u32>,
    /// Current working directory reported via OSC 7.
    pub cwd: Option<String>,
    /// Active colors incl. dynamic OSC overrides.
    pub colors: crate::color::Colors,
    /// Damage since last `take_damage`.
    damage: Damage,
    /// Bytes the terminal wants to send back to the child (query responses).
    response: Vec<u8>,
    /// Max response bytes queued before old responses are dropped
    /// (bounds memory if the child never reads them).
    max_response: usize,
    /// Terminal-received inline images (SIXEL/Kitty/iTerm2).
    /// `pub(crate)` so the image module can implement Terminal methods.
    pub(crate) images: Vec<crate::image::TerminalImage>,
    pub(crate) placements: Vec<crate::image::ImagePlacement>,
    pub(crate) next_image_id: u64,
    pub(crate) next_placement_id: u64,
    pub(crate) aggregate_image_bytes: usize,
    /// Whether to advertise SIXEL in DA1. Set by the app when image
    /// support is compiled in (the protocol feature gate lives in
    /// koga-protocol, which core cannot see).
    sixel_capable: bool,
    /// Pixel dimensions of the text area, when the app layer knows them
    /// (GUI). Used for XTWINOPS pixel-size reports (CSI 14 t). Headless
    /// runs leave this unset and do not answer pixel queries.
    pixel_size: Option<(u32, u32)>,
}

impl Terminal {
    pub fn new(cols: usize, rows: usize, max_history: usize) -> Terminal {
        let cols = cols.max(2);
        let rows = rows.max(1);
        Terminal {
            cols,
            rows,
            grid: Grid::new(cols, rows, max_history),
            alt_grid: Grid::new(cols, rows, 0),
            active: GridKind::Primary,
            cursor: Cursor::default(),
            saved_cursor: None,
            saved_cursor_alt: None,
            saved_cursor_1049: None,
            modes: Modes::default(),
            tabs: TabStops::new(cols),
            charsets: Charsets::default(),
            scroll_region: None,
            pending_wrap: false,
            width_policy: WidthPolicy::default(),
            reflow_on_resize: true,
            title: String::new(),
            icon_name: String::new(),
            hyperlinks: Vec::new(),
            current_link: None,
            cwd: None,
            colors: crate::color::Colors::default(),
            damage: Damage::new(rows),
            response: Vec::new(),
            max_response: 64 * 1024,
            images: Vec::new(),
            placements: Vec::new(),
            next_image_id: 0,
            next_placement_id: 0,
            aggregate_image_bytes: 0,
            sixel_capable: false,
            pixel_size: None,
        }
    }

    // -- basic accessors -----------------------------------------------------

    #[inline]
    pub fn cols(&self) -> usize {
        self.cols
    }

    #[inline]
    pub fn rows(&self) -> usize {
        self.rows
    }

    #[inline]
    pub fn cursor(&self) -> &Cursor {
        &self.cursor
    }

    #[inline]
    /// Get a grid by kind (used by the image module).
    pub(crate) fn grid_of(&self, kind: GridKind) -> &Grid {
        match kind {
            GridKind::Primary => &self.grid,
            GridKind::Alternate => &self.alt_grid,
        }
    }

    /// Mark the whole screen damaged (used by the image module).
    pub(crate) fn mark_full_damage(&mut self) {
        self.damage.full = true;
    }

    pub fn grid(&self) -> &Grid {
        match self.active {
            GridKind::Primary => &self.grid,
            GridKind::Alternate => &self.alt_grid,
        }
    }

    #[inline]
    pub fn grid_mut(&mut self) -> &mut Grid {
        match self.active {
            GridKind::Primary => &mut self.grid,
            GridKind::Alternate => &mut self.alt_grid,
        }
    }

    #[inline]
    pub fn active_grid_kind(&self) -> GridKind {
        self.active
    }

    #[inline]
    pub fn scroll_region(&self) -> LineRange {
        self.scroll_region
            .unwrap_or(LineRange::new(Line(0), Line(self.rows as isize - 1)))
    }

    pub fn set_width_policy(&mut self, policy: WidthPolicy) {
        self.width_policy = policy;
        self.damage.full = true;
    }

    pub fn width_policy(&self) -> WidthPolicy {
        self.width_policy
    }

    pub fn set_reflow_on_resize(&mut self, value: bool) {
        self.reflow_on_resize = value;
    }

    pub fn hyperlink_uri(&self, id: u32) -> Option<&str> {
        self.hyperlinks.get(id as usize).map(|s| s.as_str())
    }

    // -- damage & responses --------------------------------------------------

    pub fn take_damage(&mut self) -> Damage {
        std::mem::replace(&mut self.damage, Damage::new(self.rows))
    }

    pub fn damage(&self) -> &Damage {
        &self.damage
    }

    fn damage_line(&mut self, line: Line) {
        if line.0 >= 0 && (line.0 as usize) < self.rows {
            self.damage.lines[line.0 as usize] = true;
        }
    }

    fn damage_all(&mut self) {
        self.damage.full = true;
    }

    /// Queue bytes to send back to the child process.
    pub fn queue_response(&mut self, bytes: &[u8]) {
        if self.response.len() + bytes.len() > self.max_response {
            // Drop oldest data to bound memory.
            let excess = self.response.len() + bytes.len() - self.max_response;
            self.response.drain(0..excess.min(self.response.len()));
        }
        self.response.extend_from_slice(bytes);
    }

    pub fn take_response(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.response)
    }

    // -- resize ---------------------------------------------------------------

    /// Resize the terminal. Both grids are resized; the cursor is tracked
    /// through reflow so it stays on the same logical content.
    /// Returns true if the size actually changed.
    pub fn resize(&mut self, cols: usize, rows: usize) -> bool {
        let cols = cols.max(2);
        let rows = rows.max(1);
        if cols == self.cols && rows == self.rows {
            return false;
        }
        let reflow = self.reflow_on_resize;

        // Cursor position in absolute (history-inclusive) coordinates.
        let abs_line = self.grid().line_to_absolute(self.cursor.point.line);
        let cursor = Some((abs_line, self.cursor.point.col));

        let outcome = match self.active {
            GridKind::Primary => self.grid.resize(cols, rows, reflow, cursor),
            GridKind::Alternate => {
                // Resize the primary grid without cursor tracking, and the
                // alternate grid with it.
                self.grid.resize(cols, rows, reflow, None);
                self.alt_grid.resize(cols, rows, reflow, cursor)
            }
        };
        if self.active == GridKind::Primary {
            self.alt_grid.resize(cols, rows, reflow, None);
        }

        if let Some((new_abs, new_col)) = outcome.reflowed_cursor {
            self.cursor.point.line = self.grid().absolute_to_line(new_abs);
            self.cursor.point.col = new_col;
        } else {
            self.cursor.point.line = self.cursor.point.line.offset(outcome.cursor_line_delta);
        }

        self.cols = cols;
        self.rows = rows;
        // Image placements anchor to logical lines; reflow rewraps
        // lines, so anchors would point at wrong content. v1 policy:
        // drop placements on resize (documented in LIMITATIONS.md).
        self.clear_images();
        self.tabs.resize(cols);
        self.scroll_region = None; // DECSTBM region does not survive resize
        self.pending_wrap = false;
        self.clamp_cursor();
        self.damage.resize(rows);
        true
    }

    fn clamp_cursor(&mut self) {
        self.cursor.point.line = Line(self.cursor.point.line.0.clamp(0, self.rows as isize - 1));
        self.cursor.point.col = self.cursor.point.col.min(self.cols - 1);
    }

    // -- cursor movement ------------------------------------------------------

    /// Move cursor to an absolute position, applying origin mode (DECOM)
    /// and clamping to margins. `row`/`col` are 0-based parameters as
    /// received from CUP/HVP (protocol layer subtracts 1).
    pub fn goto(&mut self, row: usize, col: usize) {
        self.pending_wrap = false;
        let (line, column) = if self.modes.origin {
            let region = self.scroll_region();
            let line = region
                .start
                .offset(row as isize)
                .min(region.end)
                .max(region.start);
            (line, col.min(self.cols - 1))
        } else {
            (
                Line((row as isize).clamp(0, self.rows as isize - 1)),
                col.min(self.cols - 1),
            )
        };
        self.cursor.point = Point::new(line, column);
        self.damage.cursor = true;
    }

    pub fn goto_col(&mut self, col: usize) {
        self.pending_wrap = false;
        self.cursor.point.col = col.min(self.cols - 1);
        self.damage.cursor = true;
    }

    pub fn goto_line(&mut self, row: usize) {
        self.pending_wrap = false;
        let line = if self.modes.origin {
            let region = self.scroll_region();
            region
                .start
                .offset(row as isize)
                .clamp(region.start, region.end)
        } else {
            Line((row as isize).clamp(0, self.rows as isize - 1))
        };
        self.cursor.point.line = line;
        self.damage.cursor = true;
    }

    pub fn move_up(&mut self, n: usize) {
        self.pending_wrap = false;
        let region = self.scroll_region();
        let _min = if self.cursor.point.line >= region.start && self.modes.origin
            || self.cursor.point.line > region.start
        {
            region.start
        } else {
            Line(0)
        };
        // CUU stops at the top margin only when the cursor is inside the
        // region; otherwise it stops at line 0.
        let min = if region.contains(self.cursor.point.line) {
            region.start
        } else {
            Line(0)
        };
        let _ = min;
        let new = (self.cursor.point.line.0 - n as isize).max(min.0);
        self.cursor.point.line = Line(new);
        self.damage.cursor = true;
    }

    pub fn move_down(&mut self, n: usize) {
        self.pending_wrap = false;
        let region = self.scroll_region();
        let max = if region.contains(self.cursor.point.line) {
            region.end
        } else {
            Line(self.rows as isize - 1)
        };
        let new = (self.cursor.point.line.0 + n as isize).min(max.0);
        self.cursor.point.line = Line(new);
        self.damage.cursor = true;
    }

    pub fn move_forward(&mut self, n: usize) {
        self.pending_wrap = false;
        self.cursor.point.col = (self.cursor.point.col + n).min(self.cols - 1);
        self.damage.cursor = true;
    }

    pub fn move_back(&mut self, n: usize) {
        self.pending_wrap = false;
        self.cursor.point.col = self.cursor.point.col.saturating_sub(n);
        self.damage.cursor = true;
    }

    pub fn move_down_and_cr(&mut self, n: usize) {
        self.move_down(n);
        self.cursor.point.col = 0;
    }

    pub fn move_up_and_cr(&mut self, n: usize) {
        self.move_up(n);
        self.cursor.point.col = 0;
    }

    // -- C0 controls -----------------------------------------------------------

    pub fn carriage_return(&mut self) {
        self.pending_wrap = false;
        self.cursor.point.col = 0;
        self.damage.cursor = true;
    }

    /// Line feed: move down, scrolling at the bottom margin. With LNM
    /// (mode 20) also performs a carriage return.
    pub fn linefeed(&mut self) {
        self.pending_wrap = false;
        let region = self.scroll_region();
        if self.cursor.point.line == region.end {
            let bg = self.cursor.pen.bg;
            self.grid_mut()
                .scroll_up_with_bg(region.start, region.end, 1, bg);
            self.damage_all();
        } else if self.cursor.point.line.0 < self.rows as isize - 1 {
            self.cursor.point.line = self.cursor.point.line.offset(1);
        }
        if self.modes.line_feed_new_line {
            self.cursor.point.col = 0;
        }
        self.damage.cursor = true;
    }

    /// Reverse index (ESC M): move up, scrolling down at the top margin.
    pub fn reverse_linefeed(&mut self) {
        self.pending_wrap = false;
        let region = self.scroll_region();
        if self.cursor.point.line == region.start {
            let bg = self.cursor.pen.bg;
            self.grid_mut()
                .scroll_down_with_bg(region.start, region.end, 1, bg);
            self.damage_all();
        } else if self.cursor.point.line.0 > 0 {
            self.cursor.point.line = self.cursor.point.line.offset(-1);
        }
        self.damage.cursor = true;
    }

    pub fn backspace(&mut self) {
        self.pending_wrap = false;
        self.cursor.point.col = self.cursor.point.col.saturating_sub(1);
        self.damage.cursor = true;
    }

    pub fn tab(&mut self) {
        self.pending_wrap = false;
        self.cursor.point.col = self.tabs.next(self.cursor.point.col);
        self.damage.cursor = true;
    }

    pub fn tab_back(&mut self, n: usize) {
        self.pending_wrap = false;
        for _ in 0..n {
            self.cursor.point.col = self.tabs.prev(self.cursor.point.col);
        }
        self.damage.cursor = true;
    }

    pub fn tab_forward(&mut self, n: usize) {
        self.pending_wrap = false;
        for _ in 0..n {
            self.cursor.point.col = self.tabs.next(self.cursor.point.col);
        }
        self.damage.cursor = true;
    }

    pub fn bell(&mut self) {
        self.damage.bell = true;
    }

    pub fn set_tabstop(&mut self) {
        self.tabs.set(self.cursor.point.col);
    }

    pub fn clear_tabstop(&mut self, all: bool) {
        self.tabs.clear(self.cursor.point.col, all);
    }

    // -- printing ---------------------------------------------------------------

    /// Print one scalar. Applies charset mapping, zero-width attachment,
    /// insert mode, wrapping and wide-character handling.
    pub fn print(&mut self, c: char) {
        if c.is_control() {
            return;
        }
        let c = self.charsets.map_gl(c);
        self.charsets.clear_single_shift();

        let width = self.width_policy.char_width(c);

        // Zero-width scalars attach to the previous cell. VS16 and the
        // keycap mark may also widen a narrow base to emoji width.
        if width == 0 || is_zero_width(c) {
            let widen = matches!(c, '\u{FE0F}' | '\u{20E3}');
            self.attach_zero_width(c, widen);
            return;
        }

        // Emoji sequence scalars (skin-tone modifiers, ZWJ-joined
        // emoji, regional-indicator pairs) combine with the previous
        // cell instead of occupying new cells. Cheap range pre-check
        // keeps ordinary text off the slow path.
        if matches!(c as u32,
            0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF
            | 0x2300..=0x23FF | 0x2190..=0x21FF)
            && self.joins_previous_cluster(c)
        {
            self.attach_zero_width(c, true);
            return;
        }

        if self.pending_wrap && self.modes.autowrap {
            self.wrap_line();
        }

        let cols = self.cols;
        let mut col = self.cursor.point.col;

        // Wide char that does not fit on this line.
        if col + width > cols {
            if self.modes.autowrap {
                self.wrap_line();
                col = self.cursor.point.col;
            } else {
                // No autowrap: clamp so the char fits (overwrite last cells).
                col = cols.saturating_sub(width);
                self.cursor.point.col = col;
            }
        }

        if self.modes.insert {
            self.insert_blanks_at_cursor(width);
        }

        let line = self.cursor.point.line;
        let pen = self.cursor.pen;
        let link = self.current_link;
        {
            let row = self.grid_mut().screen_line_mut(line);
            for target in col..col + width {
                let partner = if row.cell(target).is_wide_spacer() && target > 0 {
                    target - 1
                } else if row.cell(target).is_wide_char() && target + 1 < cols {
                    target + 1
                } else {
                    continue;
                };
                *row.cell_mut(partner) = Cell::blank_with_bg(pen.bg);
                row.clear_extras_at(partner);
                row.set_link(partner, None);
            }

            let mut cell = Cell::new(c, pen.fg, pen.bg);
            cell.flags = pen.flags;
            cell.flags.remove(Flags::WIDE_CHAR | Flags::WIDE_SPACER);
            cell.underline_color = pen.underline_color;
            *row.cell_mut(col) = cell;
            row.clear_extras_at(col);
            row.set_link(col, link);

            if width == 2 && col + 1 < cols {
                let mut spacer = Cell::new(' ', pen.fg, pen.bg);
                spacer.flags = pen.flags;
                spacer.flags.remove(Flags::WIDE_CHAR);
                spacer.flags.insert(Flags::WIDE_SPACER);
                *row.cell_mut(col + 1) = spacer;
                row.clear_extras_at(col + 1);
                row.cell_mut(col).flags.insert(Flags::WIDE_CHAR);
                row.set_link(col + 1, link);
            }
        }
        self.damage_line(line);

        // Advance the cursor.
        let new_col = col + width;
        if new_col >= cols {
            self.cursor.point.col = cols - 1;
            if self.modes.autowrap {
                self.pending_wrap = true;
            }
        } else {
            self.cursor.point.col = new_col;
        }
        self.damage.cursor = true;
    }

    /// Attach a zero-width scalar to the cell before the cursor.
    /// When `widen` is set, a narrow base cell is upgraded to a double-width
    /// cell if the resulting cluster requires emoji presentation (VS16,
    /// keycap mark, emoji modifier, ZWJ sequence, flag pair).
    fn attach_zero_width(&mut self, c: char, widen: bool) {
        let Some((line, col)) = self.prev_attach_target() else {
            return;
        };
        self.grid_mut().screen_line_mut(line).push_extra(col, &[c]);
        self.damage_line(line);
        if widen {
            self.try_widen_cell(line, col);
        }
    }

    /// The cell that combining / zero-width / sequence scalars attach to:
    /// the cell before the cursor, skipping wide spacers, honoring
    /// pending-wrap and wrapped-line continuation. None when there is
    /// nothing to attach to.
    fn prev_attach_target(&self) -> Option<(Line, usize)> {
        let line = self.cursor.point.line;
        let (target_line, mut col) = if self.pending_wrap {
            (line, self.cols - 1)
        } else if self.cursor.point.col == 0 {
            if line.0 > 0 {
                let prev = line.offset(-1);
                if self.grid().screen_line(prev).wrapped {
                    (prev, self.cols - 1)
                } else {
                    return None;
                }
            } else {
                return None;
            }
        } else {
            (line, self.cursor.point.col - 1)
        };
        // Skip wide spacers: attach to the wide char itself.
        if col > 0
            && self
                .grid()
                .screen_line(target_line)
                .cell(col)
                .is_wide_spacer()
        {
            col -= 1;
        }
        Some((target_line, col))
    }

    /// True when scalar `c` combines with the previous cell's cluster
    /// instead of being printed into a new cell: emoji skin-tone modifiers
    /// after an emoji base, regional-indicator flag pairs, and emoji
    /// following a ZWJ.
    fn joins_previous_cluster(&self, c: char) -> bool {
        let Some((line, col)) = self.prev_attach_target() else {
            return false;
        };
        let cluster = self.grid().screen_line(line).cluster_at(col);
        let Some(&base) = cluster.first() else {
            return false;
        };
        if is_emoji_modifier(c) {
            return is_emoji_joinable(base) || cluster.contains(&'\u{FE0F}');
        }
        if is_regional_indicator(c) {
            // Pair with a lone preceding regional indicator.
            return cluster.len() == 1 && is_regional_indicator(base);
        }
        // ZWJ sequence: the previous cluster ends with a joiner.
        is_emoji_joinable(c) && cluster.last() == Some(&'\u{200D}')
    }

    /// Upgrade a narrow cell to a wide (2-cell) cluster when an emoji
    /// presentation scalar arrives after the base was already printed.
    /// Only applies when the cursor immediately follows the base cell and
    /// the next cell is still blank; otherwise the cluster keeps its
    /// original width rather than corrupting neighboring cells.
    fn try_widen_cell(&mut self, line: Line, col: usize) {
        if self.pending_wrap || col + 1 >= self.cols {
            return;
        }
        if self.cursor.point.line != line || self.cursor.point.col != col + 1 {
            return;
        }
        {
            let row = self.grid_mut().screen_line_mut(line);
            let cell = row.cell(col);
            if cell.is_wide_char() || cell.is_wide_spacer() {
                return;
            }
            let base = cell.c;
            let cluster = row.cluster_at(col);
            // Widen only for genuinely emoji clusters: an emoji-range base
            // or a keycap mark. A bare VS16 on ordinary text (e.g. "a️")
            // must not change the cell width.
            let emoji_cluster = is_emoji_joinable(base) || cluster.contains(&'\u{20E3}');
            if !emoji_cluster {
                return;
            }
            let next = row.cell(col + 1);
            if next.c != ' ' || next.is_wide_char() || next.is_wide_spacer() {
                return;
            }
            if row.extras().iter().any(|e| e.col as usize == col + 1) {
                return;
            }
            let fg = cell.fg;
            let bg = cell.bg;
            let flags = cell.flags;
            let link = row.link_at(col);
            let mut spacer = Cell::new(' ', fg, bg);
            spacer.flags = flags;
            spacer.flags.remove(Flags::WIDE_CHAR);
            spacer.flags.insert(Flags::WIDE_SPACER);
            *row.cell_mut(col + 1) = spacer;
            row.cell_mut(col).flags.insert(Flags::WIDE_CHAR);
            row.set_link(col + 1, link);
        }
        self.damage_line(line);
        // Shift the cursor past the new spacer cell.
        let new_col = col + 2;
        if new_col >= self.cols {
            self.cursor.point.col = self.cols - 1;
            if self.modes.autowrap {
                self.pending_wrap = true;
            }
        } else {
            self.cursor.point.col = new_col;
        }
        self.damage.cursor = true;
    }

    /// Perform an automatic wrap: CR + LF with the wrapped flag set.
    fn wrap_line(&mut self) {
        let line = self.cursor.point.line;
        self.grid_mut().screen_line_mut(line).wrapped = true;
        self.cursor.point.col = 0;
        self.pending_wrap = false;
        self.linefeed();
    }

    fn insert_blanks_at_cursor(&mut self, n: usize) {
        let line = self.cursor.point.line;
        let col = self.cursor.point.col;
        let cols = self.cols;
        let bg = self.cursor.pen.bg;
        let row = self.grid_mut().screen_line_mut(line);
        let count = n.min(cols - col);
        for i in (col..cols - count).rev() {
            let cell = *row.cell(i);
            *row.cell_mut(i + count) = cell;
        }
        for i in col..col + count {
            *row.cell_mut(i) = Cell::blank_with_bg(bg);
        }
        row.shift_extras(col, count as isize, cols);
        row.shift_links(col, count as isize, cols);
        row.clear_extras_range(col, col + count);
        row.clear_links_range(col, col + count);
        row.repair_wide(bg);
        self.damage_line(line);
    }

    // -- editing operations ------------------------------------------------------

    /// ICH: insert `n` blank cells at the cursor.
    pub fn insert_blank(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.pending_wrap = false;
        self.insert_blanks_at_cursor(n);
    }

    /// DCH: delete `n` cells at the cursor, pulling the rest of the line left.
    pub fn delete_chars(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.pending_wrap = false;
        let line = self.cursor.point.line;
        let col = self.cursor.point.col;
        let cols = self.cols;
        let count = n.min(cols - col);
        let bg = self.cursor.pen.bg;
        let row = self.grid_mut().screen_line_mut(line);
        for i in col..cols - count {
            let cell = *row.cell(i + count);
            *row.cell_mut(i) = cell;
        }
        for i in cols - count..cols {
            *row.cell_mut(i) = Cell::blank_with_bg(bg);
        }
        row.clear_extras_range(col, col + count);
        row.clear_links_range(col, col + count);
        row.shift_extras(col + count, -(count as isize), cols);
        row.shift_links(col + count, -(count as isize), cols);
        row.clear_extras_range(cols - count, cols);
        row.clear_links_range(cols - count, cols);
        row.repair_wide(bg);
        self.damage_line(line);
    }

    /// ECH: erase `n` cells at the cursor (replaced with blanks, cursor stays).
    pub fn erase_chars(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.pending_wrap = false;
        let line = self.cursor.point.line;
        let col = self.cursor.point.col;
        let cols = self.cols;
        let count = n.min(cols - col);
        let bg = self.cursor.pen.bg;
        let erase_control = self.modes.erase_control;
        let row = self.grid_mut().screen_line_mut(line);
        for i in col..col + count {
            if row.cell(i).flags.contains(Flags::PROTECTED) && erase_control {
                continue;
            }
            *row.cell_mut(i) = Cell::blank_with_bg(bg);
        }
        row.clear_extras_range(col, col + count);
        row.clear_links_range(col, col + count);
        row.repair_wide(bg);
        self.damage_line(line);
    }

    /// IL: insert `n` blank lines at the cursor line (within scroll region).
    pub fn insert_lines(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.pending_wrap = false;
        let region = self.scroll_region();
        let line = self.cursor.point.line;
        if !region.contains(line) {
            return;
        }
        self.cursor.point.col = 0;
        let bg = self.cursor.pen.bg;
        self.grid_mut().scroll_down_with_bg(line, region.end, n, bg);
        self.damage_all();
    }

    /// DL: delete `n` lines at the cursor line (within scroll region).
    pub fn delete_lines(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.pending_wrap = false;
        let region = self.scroll_region();
        let line = self.cursor.point.line;
        if !region.contains(line) {
            return;
        }
        self.cursor.point.col = 0;
        let bg = self.cursor.pen.bg;
        self.grid_mut().scroll_up_with_bg(line, region.end, n, bg);
        self.damage_all();
    }

    /// SU: scroll up `n` lines (whole scroll region).
    pub fn scroll_up(&mut self, n: usize) {
        self.pending_wrap = false;
        let region = self.scroll_region();
        let bg = self.cursor.pen.bg;
        self.grid_mut()
            .scroll_up_with_bg(region.start, region.end, n, bg);
        self.damage_all();
    }

    /// SD: scroll down `n` lines (whole scroll region).
    pub fn scroll_down(&mut self, n: usize) {
        self.pending_wrap = false;
        let region = self.scroll_region();
        let bg = self.cursor.pen.bg;
        self.grid_mut()
            .scroll_down_with_bg(region.start, region.end, n, bg);
        self.damage_all();
    }

    // -- erase operations ---------------------------------------------------------

    /// ED: erase display. mode 0 = cursor to end, 1 = start to cursor,
    /// 2 = whole display, 3 = whole display + scrollback.
    pub fn erase_display(&mut self, mode: usize) {
        self.pending_wrap = false;
        let bg = self.cursor.pen.bg;
        let point = self.cursor.point;
        let cols = self.cols;
        let rows = self.rows;
        match mode {
            0 => {
                for line in point.line.0..rows as isize {
                    let line = Line(line);
                    let start = if line == point.line { point.col } else { 0 };
                    self.erase_range(line, start, cols, bg, false);
                }
            }
            1 => {
                for line in 0..=point.line.0 {
                    let line = Line(line);
                    let end = if line == point.line {
                        point.col + 1
                    } else {
                        cols
                    };
                    self.erase_range(line, 0, end, bg, false);
                }
            }
            2 => {
                for line in 0..rows as isize {
                    self.erase_range(Line(line), 0, cols, bg, false);
                }
            }
            3 => {
                for line in 0..rows as isize {
                    self.erase_range(Line(line), 0, cols, bg, false);
                }
                self.grid_mut().clear_history();
            }
            _ => {}
        }
        self.damage_all();
    }

    /// EL: erase line. mode 0 = cursor to end, 1 = start to cursor,
    /// 2 = whole line.
    pub fn erase_line(&mut self, mode: usize) {
        self.pending_wrap = false;
        let bg = self.cursor.pen.bg;
        let point = self.cursor.point;
        let cols = self.cols;
        match mode {
            0 => self.erase_range(point.line, point.col, cols, bg, false),
            1 => self.erase_range(point.line, 0, point.col + 1, bg, false),
            2 => self.erase_range(point.line, 0, cols, bg, false),
            _ => {}
        }
        self.damage_line(point.line);
    }

    /// DECSED/DECSEL: selective erase (skips PROTECTED cells).
    pub fn erase_display_selective(&mut self, mode: usize) {
        self.pending_wrap = false;
        let bg = self.cursor.pen.bg;
        let point = self.cursor.point;
        let cols = self.cols;
        let rows = self.rows;
        match mode {
            0 => {
                for l in point.line.0..rows as isize {
                    let line = Line(l);
                    let start = if line == point.line { point.col } else { 0 };
                    self.erase_range(line, start, cols, bg, true);
                }
            }
            1 => {
                for l in 0..=point.line.0 {
                    let line = Line(l);
                    let end = if line == point.line {
                        point.col + 1
                    } else {
                        cols
                    };
                    self.erase_range(line, 0, end, bg, true);
                }
            }
            2 => {
                for l in 0..rows as isize {
                    self.erase_range(Line(l), 0, cols, bg, true);
                }
            }
            _ => {}
        }
        self.damage_all();
    }

    pub fn erase_line_selective(&mut self, mode: usize) {
        self.pending_wrap = false;
        let bg = self.cursor.pen.bg;
        let point = self.cursor.point;
        let cols = self.cols;
        match mode {
            0 => self.erase_range(point.line, point.col, cols, bg, true),
            1 => self.erase_range(point.line, 0, point.col + 1, bg, true),
            2 => self.erase_range(point.line, 0, cols, bg, true),
            _ => {}
        }
        self.damage_line(point.line);
    }

    fn erase_range(&mut self, line: Line, start: usize, end: usize, bg: Color, selective: bool) {
        let cols = self.cols;
        let row = self.grid_mut().screen_line_mut(line);
        for col in start..end.min(cols) {
            if selective && row.cell(col).flags.contains(Flags::PROTECTED) {
                continue;
            }
            *row.cell_mut(col) = Cell::blank_with_bg(bg);
        }
        row.clear_extras_range(start, end);
        row.clear_links_range(start, end);
        row.repair_wide(bg);
        self.damage_line(line);
    }

    // -- modes ----------------------------------------------------------------------

    /// DECSTBM: set scrolling region (0-based inclusive params from protocol).
    pub fn set_scroll_region(&mut self, top: usize, bottom: usize) {
        let top = top.min(self.rows - 1);
        let bottom = bottom.min(self.rows - 1);
        if top < bottom {
            self.scroll_region = Some(LineRange::new(Line(top as isize), Line(bottom as isize)));
        } else {
            self.scroll_region = None;
        }
        // DECSTBM moves the cursor to the home position.
        self.pending_wrap = false;
        self.cursor.point = Point::new(Line(0), 0);
        if self.modes.origin {
            self.cursor.point.line = self.scroll_region().start;
        }
        self.damage.cursor = true;
    }

    /// DECSLRM: set left/right margins. Only meaningful when DECLRMM is set.
    /// Currently accepted and stored as the scroll region substitute is NOT
    /// implemented; left/right margins are a registered limitation.
    pub fn set_lr_margin(&mut self, _left: usize, _right: usize) -> bool {
        false // not implemented; see protocol registry
    }

    pub fn set_mode_ansi(&mut self, mode: u16, value: bool) -> bool {
        let changed = self.modes.set_ansi(mode, value);
        if changed {
            self.damage_all();
        }
        changed
    }

    pub fn set_mode_dec(&mut self, mode: u16, value: bool) -> bool {
        // Handle modes with side effects first.
        match mode {
            1049 => {
                // A repeated 1049 set/reset is a true no-op. Track the mode
                // independently because 1047 can share the alternate grid.
                if self.modes.mode_1049 == value {
                    return true;
                }
                if value {
                    match self.active {
                        GridKind::Primary => {
                            // Kitty homes on a normal 1049 enter; xterm carries
                            // the cursor (a recorded reference difference).
                            self.saved_cursor_1049 = Some(SavedCursor {
                                cursor: self.cursor,
                                charsets: self.charsets,
                                origin: self.modes.origin,
                                pending_wrap: self.pending_wrap,
                            });
                            self.switch_grid(GridKind::Alternate, true, GridCursor::Home);
                        }
                        GridKind::Alternate => {
                            // Both kitty and xterm clear but carry the cursor
                            // when 1049 is set over an existing 1047 grid.
                            // There is no primary cursor saved by this enter,
                            // so the corresponding exit homes the cursor.
                            self.saved_cursor_1049 = None;
                            self.grid_mut().clear_screen();
                        }
                    }
                } else {
                    self.switch_grid(GridKind::Primary, false, GridCursor::Carry);
                    if let Some(saved) = self.saved_cursor_1049.take() {
                        self.restore_saved_cursor(saved);
                    } else {
                        self.cursor.point = Point::default();
                        self.pending_wrap = false;
                        self.clamp_cursor();
                        self.damage.cursor = true;
                    }
                }
                self.modes.mode_1049 = value;
                self.modes.alt_screen = value;
                self.damage_all();
                return true;
            }
            1047 => {
                // Pure buffer switch. Entering homes the cursor (kitty;
                // xterm carries it — known reference difference). Exiting
                // carries the cursor position and preserves the alternate
                // screen content: both kitty and xterm verified to do
                // exactly this (DSR probes + screenshot diff).
                if value {
                    self.switch_grid(GridKind::Alternate, false, GridCursor::Home);
                } else {
                    self.switch_grid(GridKind::Primary, false, GridCursor::Carry);
                }
                self.modes.alt_screen = value;
                self.damage_all();
                return true;
            }
            1048 => {
                if value {
                    self.save_cursor_primary();
                } else {
                    self.restore_cursor_primary();
                }
                self.modes.save_cursor_only = value;
                return true;
            }
            3 => {
                // DECCOLM: changing sets 80/132 columns; the app layer must
                // resize the window. We clear the screen per spec.
                if self.modes.deccolm != value {
                    self.modes.deccolm = value;
                    self.erase_display(2);
                    self.goto(0, 0);
                    self.damage_all();
                }
                return true;
            }
            5 => {
                // DECSCNM: reverse video is a render-time concern; flag damage.
                self.modes.reverse_video = value;
                self.damage_all();
                return true;
            }
            6 => {
                // DECOM: switching origin mode homes the cursor.
                self.modes.origin = value;
                self.goto(0, 0);
                return true;
            }
            _ => {}
        }
        let ok = self.modes.set_dec(mode, value);
        if ok {
            self.damage_all();
        }
        ok
    }

    fn save_cursor_primary(&mut self) {
        self.saved_cursor = Some(SavedCursor {
            cursor: self.cursor,
            charsets: self.charsets,
            origin: self.modes.origin,
            pending_wrap: self.pending_wrap,
        });
    }

    fn restore_saved_cursor(&mut self, saved: SavedCursor) {
        self.cursor = saved.cursor;
        self.charsets = saved.charsets;
        self.modes.origin = saved.origin;
        self.pending_wrap = saved.pending_wrap;
        self.clamp_cursor();
        self.damage.cursor = true;
    }

    fn restore_cursor_primary(&mut self) {
        if let Some(saved) = self.saved_cursor {
            self.restore_saved_cursor(saved);
        }
    }

    /// How the cursor is treated when entering a grid.
    ///
    /// `Restore` brings back the cursor saved for that grid, `Home` moves
    /// to the origin (kitty's alt-screen enter behavior), and `Carry`
    /// keeps the current position across the switch (both kitty and xterm
    /// do this when leaving the alternate screen via mode 1047).
    fn switch_grid(&mut self, kind: GridKind, clear: bool, cursor: GridCursor) {
        if self.active == kind {
            if clear {
                self.grid_mut().clear_screen();
            }
            return;
        }
        // Save the current cursor for the grid we are leaving.
        match self.active {
            GridKind::Primary => {
                self.saved_cursor = Some(SavedCursor {
                    cursor: self.cursor,
                    charsets: self.charsets,
                    origin: self.modes.origin,
                    pending_wrap: self.pending_wrap,
                });
            }
            GridKind::Alternate => {
                self.saved_cursor_alt = Some(SavedCursor {
                    cursor: self.cursor,
                    charsets: self.charsets,
                    origin: self.modes.origin,
                    pending_wrap: self.pending_wrap,
                });
            }
        }
        self.active = kind;
        if clear {
            self.grid_mut().clear_screen();
        }
        match cursor {
            GridCursor::Carry => {}
            GridCursor::Home => {
                self.cursor.point = Point::default();
                self.pending_wrap = false;
            }
            GridCursor::Restore => {
                let saved = match kind {
                    GridKind::Primary => self.saved_cursor,
                    GridKind::Alternate => self.saved_cursor_alt,
                };
                if let Some(saved) = saved {
                    self.cursor = saved.cursor;
                    self.charsets = saved.charsets;
                    self.modes.origin = saved.origin;
                    self.pending_wrap = saved.pending_wrap;
                } else {
                    self.cursor.point = Point::default();
                    self.pending_wrap = false;
                }
            }
        }
        self.clamp_cursor();
        self.damage_all();
    }

    // -- save/restore cursor (DECSC/DECRC) -------------------------------------------

    pub fn save_cursor(&mut self) {
        self.saved_cursor = Some(SavedCursor {
            cursor: self.cursor,
            charsets: self.charsets,
            origin: self.modes.origin,
            pending_wrap: self.pending_wrap,
        });
    }

    pub fn restore_cursor(&mut self) {
        if let Some(saved) = self.saved_cursor {
            self.cursor = saved.cursor;
            self.charsets = saved.charsets;
            self.modes.origin = saved.origin;
            self.pending_wrap = saved.pending_wrap;
            self.clamp_cursor();
            self.damage.cursor = true;
        }
    }

    // -- SGR ---------------------------------------------------------------------------

    /// Apply SGR parameters. `params` are the raw numeric parameters;
    /// subparameters are passed flattened with `subparams` marking group
    /// boundaries is handled by the protocol layer, which calls the
    /// `sgr_*` helpers below for colon-separated forms.
    pub fn sgr(&mut self, params: &[u16]) {
        let mut i = 0;
        while i < params.len() {
            match params[i] {
                0 => self.cursor.pen = Pen::default(),
                1 => self.cursor.pen.flags.insert(Flags::BOLD),
                2 => self.cursor.pen.flags.insert(Flags::DIM),
                3 => self.cursor.pen.flags.insert(Flags::ITALIC),
                4 => self.cursor.pen.set_underline_style(UnderlineStyle::Single),
                5 => self.cursor.pen.flags.insert(Flags::BLINK),
                7 => self.cursor.pen.flags.insert(Flags::INVERSE),
                8 => self.cursor.pen.flags.insert(Flags::HIDDEN),
                9 => self.cursor.pen.flags.insert(Flags::STRIKETHROUGH),
                21 => self.cursor.pen.set_underline_style(UnderlineStyle::Double),
                22 => {
                    self.cursor.pen.flags.remove(Flags::BOLD);
                    self.cursor.pen.flags.remove(Flags::DIM);
                }
                23 => self.cursor.pen.flags.remove(Flags::ITALIC),
                24 => self.cursor.pen.set_underline_style(UnderlineStyle::None),
                25 => self.cursor.pen.flags.remove(Flags::BLINK),
                27 => self.cursor.pen.flags.remove(Flags::INVERSE),
                28 => self.cursor.pen.flags.remove(Flags::HIDDEN),
                29 => self.cursor.pen.flags.remove(Flags::STRIKETHROUGH),
                30..=37 => self.cursor.pen.fg = Color::Named((params[i] - 30) as u8),
                38 => {
                    if let Some((color, consumed)) = parse_extended_color(&params[i..]) {
                        self.cursor.pen.fg = color;
                        i += consumed;
                    }
                }
                39 => self.cursor.pen.fg = Color::Foreground,
                40..=47 => self.cursor.pen.bg = Color::Named((params[i] - 40) as u8),
                48 => {
                    if let Some((color, consumed)) = parse_extended_color(&params[i..]) {
                        self.cursor.pen.bg = color;
                        i += consumed;
                    }
                }
                49 => self.cursor.pen.bg = Color::Background,
                58 => {
                    if let Some((color, consumed)) = parse_extended_color(&params[i..]) {
                        self.cursor.pen.underline_color = color;
                        self.cursor.pen.flags.insert(Flags::UNDERLINE_COLOR);
                        i += consumed;
                    }
                }
                59 => {
                    self.cursor.pen.underline_color = Color::Foreground;
                    self.cursor.pen.flags.remove(Flags::UNDERLINE_COLOR);
                }
                90..=97 => self.cursor.pen.fg = Color::Named((params[i] - 90 + 8) as u8),
                100..=107 => self.cursor.pen.bg = Color::Named((params[i] - 100 + 8) as u8),
                _ => {}
            }
            i += 1;
        }
        self.damage.cursor = true;
    }

    /// SGR with subparameters (colon form), e.g. `4:3` for curly underline.
    pub fn sgr_subparam(&mut self, main: u16, sub: &[u16]) {
        match main {
            4 => {
                let style = match sub.first().copied().unwrap_or(1) {
                    0 => UnderlineStyle::None,
                    1 => UnderlineStyle::Single,
                    2 => UnderlineStyle::Double,
                    3 => UnderlineStyle::Curly,
                    4 => UnderlineStyle::Dotted,
                    5 => UnderlineStyle::Dashed,
                    _ => UnderlineStyle::Single,
                };
                self.cursor.pen.set_underline_style(style);
                if style != UnderlineStyle::None && sub.len() >= 2 {
                    // 4:3:r:g:b style underline color is handled by the
                    // protocol layer via sgr() for 58.
                }
            }
            38 | 48 | 58 => {
                // Colon-form extended color: 38:2:r:g:b or 38:5:n
                let target = match main {
                    38 => 0,
                    48 => 1,
                    _ => 2,
                };
                if let Some(&mode) = sub.first() {
                    let color = match mode {
                        5 => sub.get(1).map(|n| Color::Indexed(*n as u8)),
                        // 38:2:r:g:b (no color-space slot) or
                        // 38:2:<space>:r:g:b (with slot, often empty,
                        // which vte delivers as 0). Five or more
                        // subparams means the slot is present.
                        2 => match &sub[if sub.len() >= 5 { 2 } else { 1 }..] {
                            [r, g, b, ..] => Some(Color::Spec(crate::color::Rgb::new(
                                *r as u8, *g as u8, *b as u8,
                            ))),
                            _ => None,
                        },
                        _ => None,
                    };
                    if let Some(color) = color {
                        match target {
                            0 => self.cursor.pen.fg = color,
                            1 => self.cursor.pen.bg = color,
                            _ => {
                                self.cursor.pen.underline_color = color;
                                self.cursor.pen.flags.insert(Flags::UNDERLINE_COLOR);
                            }
                        }
                    }
                }
            }
            _ => self.sgr(&[main]),
        }
        self.damage.cursor = true;
    }

    /// DECSCA: set character protection attribute.
    pub fn set_protection(&mut self, protected: bool) {
        self.cursor.pen.flags.set(Flags::PROTECTED, protected);
    }

    // -- misc ESC ------------------------------------------------------------------------

    /// DECALN: fill the screen with 'E'.
    pub fn decaln(&mut self) {
        self.pending_wrap = false;
        let cols = self.cols;
        for line in 0..self.rows as isize {
            let row = self.grid_mut().screen_line_mut(Line(line));
            for col in 0..cols {
                *row.cell_mut(col) = Cell::new('E', Color::Foreground, Color::Background);
            }
            row.clear_extras_range(0, cols);
        }
        self.damage_all();
    }

    /// RIS: hard reset.
    pub fn reset(&mut self) {
        self.clear_images();
        self.grid.reset();
        self.alt_grid.reset();
        self.active = GridKind::Primary;
        self.cursor = Cursor::default();
        self.saved_cursor = None;
        self.saved_cursor_alt = None;
        self.saved_cursor_1049 = None;
        self.modes = Modes::default();
        self.tabs.reset();
        self.charsets = Charsets::default();
        self.scroll_region = None;
        self.pending_wrap = false;
        self.title.clear();
        self.icon_name.clear();
        self.current_link = None;
        self.colors.reset_overrides();
        self.damage_all();
        self.damage.cursor = true;
    }

    /// DECSTR: soft reset.
    pub fn soft_reset(&mut self) {
        self.modes.soft_reset();
        self.cursor.pen = Pen::default();
        self.cursor.style = CursorStyle::default();
        self.cursor.visible = true;
        self.charsets = Charsets::default();
        self.scroll_region = None;
        self.pending_wrap = false;
        self.modes.origin = false;
        // DECSTR does not move the cursor (verified against kitty and
        // xterm via DSR probes); it resets modes/rendition/margins only.
        self.damage_all();
    }

    pub fn set_cursor_style(&mut self, style: CursorStyle) {
        self.cursor.style = style;
        self.cursor.visible = style != CursorStyle::Hidden;
        self.damage.cursor = true;
    }

    // -- OSC state ------------------------------------------------------------------------

    pub fn set_title(&mut self, title: &str) {
        self.title = title.to_string();
        self.damage.title = true;
    }

    pub fn set_icon_name(&mut self, icon: &str) {
        self.icon_name = icon.to_string();
        self.damage.title = true;
    }

    pub fn set_cwd(&mut self, cwd: &str) {
        self.cwd = Some(cwd.to_string());
    }

    /// OSC 8 hyperlink: `uri` empty closes the current link.
    pub fn set_hyperlink(&mut self, uri: &str) {
        if uri.is_empty() {
            self.current_link = None;
            return;
        }
        // Reuse an existing id for the same URI to bound table growth.
        let id = match self.hyperlinks.iter().position(|u| u == uri) {
            Some(id) => id as u32,
            None => {
                if self.hyperlinks.len() >= 4096 {
                    // Bound memory; reuse slot 0 rather than growing forever.
                    0
                } else {
                    self.hyperlinks.push(uri.to_string());
                    (self.hyperlinks.len() - 1) as u32
                }
            }
        };
        if self.hyperlinks.len() <= id as usize {
            self.hyperlinks.resize(id as usize + 1, String::new());
        }
        self.hyperlinks[id as usize] = uri.to_string();
        self.current_link = Some(id);
    }

    /// OSC 133 / 633 shell integration marker for the current line.
    pub fn set_line_marker(&mut self, marker: LineMarker) {
        let line = self.cursor.point.line;
        self.grid_mut().screen_line_mut(line).marker = Some(marker);
        self.damage_line(line);
    }

    // -- queries (responses are queued for the app layer) -------------------------------

    /// DA1: primary device attributes.
    pub fn send_da1(&mut self) {
        // VT220-class device. Feature codes advertised: 6 = selective
        // erase, 22 = ANSI color, and 4 = SIXEL when image support is
        // compiled in. Unimplemented features are never advertised.
        if self.sixel_capable {
            self.queue_response(b"\x1b[?62;4;6;22c");
        } else {
            self.queue_response(b"\x1b[?62;6;22c");
        }
    }

    /// Set whether DA1 advertises SIXEL graphics (app-level capability
    /// flag; see the `images` feature in koga-protocol).
    pub fn set_sixel_capable(&mut self, capable: bool) {
        self.sixel_capable = capable;
    }

    /// DA2: secondary device attributes.
    pub fn send_da2(&mut self, version: u16) {
        // VT420-style response; version patched by the app if desired.
        let resp = format!("\x1b[>1;{version};0c");
        self.queue_response(resp.as_bytes());
    }

    /// DSR: device status report. mode 5 = OK, 6 = cursor position.
    pub fn send_dsr(&mut self, mode: usize) {
        self.send_dsr_impl(mode, false);
    }

    /// DECDSR: private device status report. Only mode 6 (DECXCPR) is defined.
    pub fn send_decdsr(&mut self, mode: usize) {
        self.send_dsr_impl(mode, true);
    }

    fn send_dsr_impl(&mut self, mode: usize, private: bool) {
        match mode {
            5 if !private => self.queue_response(b"\x1b[0n"),
            6 => {
                let line = if self.modes.origin {
                    self.cursor
                        .point
                        .line
                        .0
                        .saturating_sub(self.scroll_region().start.0)
                        .max(0)
                        + 1
                } else {
                    self.cursor.point.line.0 + 1
                };
                let col = self.cursor.point.col + 1;
                let marker = if private { "?" } else { "" };
                let resp = format!("\x1b[{marker}{line};{col}R");
                self.queue_response(resp.as_bytes());
            }
            _ => {}
        }
    }

    // -- dynamic colors (OSC 4/10/11/12) -------------------------------------

    /// OSC 4: set palette color `idx` (None resets to configured color).
    pub fn set_palette_color(&mut self, idx: usize, color: Option<crate::color::Rgb>) {
        self.colors.set_palette(idx, color);
        self.damage_all();
    }

    /// OSC 10/11/12: set foreground/background/cursor color override.
    pub fn set_special_color(&mut self, which: u8, color: Option<crate::color::Rgb>) {
        match which {
            10 => self.colors.set_foreground(color),
            11 => self.colors.set_background(color),
            12 => self.colors.set_cursor(color),
            _ => return,
        }
        self.damage_all();
    }

    /// Query response payload for OSC 4/10/11/12 (`?` queries).
    pub fn color_query_response(&self, which: u8, idx: Option<usize>) -> Option<String> {
        use crate::color::format_color_query;
        match which {
            4 => idx.map(|i| format_color_query(self.colors.palette_color(i))),
            10 => Some(format_color_query(self.colors.foreground())),
            11 => Some(format_color_query(self.colors.background())),
            12 => Some(format_color_query(self.colors.cursor())),
            _ => None,
        }
    }

    /// DECRQM: report mode state. `dec` selects DEC private modes.
    pub fn report_mode(&mut self, mode: u16, dec: bool) {
        let state = if dec {
            self.modes.get_dec(mode)
        } else {
            self.modes.get_ansi(mode)
        };
        let value = match state {
            Some(true) => 1,  // set
            Some(false) => 2, // reset
            None => 0,        // not recognized — must not claim support
        };
        let prefix = if dec { "?" } else { "" };
        let resp = format!("\x1b[{prefix}{mode};{value}$y");
        self.queue_response(resp.as_bytes());
    }

    /// Set the pixel dimensions of the text area (GUI only). Enables
    /// XTWINOPS CSI 14 t pixel-size reports.
    pub fn set_pixel_size(&mut self, width: u32, height: u32) {
        self.pixel_size = Some((width, height));
    }

    /// Current text-area pixel size, if known.
    pub fn pixel_size(&self) -> Option<(u32, u32)> {
        self.pixel_size
    }

    /// Whether a wrap is pending (cursor at the right margin after
    /// printing there). Part of the observable terminal state.
    pub fn pending_wrap(&self) -> bool {
        self.pending_wrap
    }

    /// Serialize the current pen (SGR) state as SGR parameters, for
    /// DECRQSS SGR responses. Matches the xterm convention of a leading
    /// `0` followed by the active attribute codes; default colors are
    /// omitted. The result always reproduces the current rendition when
    /// replayed, which is what DECRQSS promises.
    pub fn sgr_state_string(&self) -> String {
        use crate::cell::Flags;
        let pen = &self.cursor.pen;
        let mut params: Vec<String> = vec!["0".to_string()];
        let f = pen.flags;
        if f.contains(Flags::BOLD) {
            params.push("1".into());
        }
        if f.contains(Flags::DIM) {
            params.push("2".into());
        }
        if f.contains(Flags::ITALIC) {
            params.push("3".into());
        }
        if f.contains(Flags::BLINK) {
            params.push("5".into());
        }
        if f.contains(Flags::INVERSE) {
            params.push("7".into());
        }
        if f.contains(Flags::HIDDEN) {
            params.push("8".into());
        }
        if f.contains(Flags::STRIKETHROUGH) {
            params.push("9".into());
        }
        match f.underline() {
            crate::cell::UnderlineStyle::None => {}
            crate::cell::UnderlineStyle::Single => params.push("4".into()),
            crate::cell::UnderlineStyle::Double => params.push("4:2".into()),
            crate::cell::UnderlineStyle::Curly => params.push("4:3".into()),
            crate::cell::UnderlineStyle::Dotted => params.push("4:4".into()),
            crate::cell::UnderlineStyle::Dashed => params.push("4:5".into()),
        }
        if f.contains(Flags::UNDERLINE_COLOR) {
            push_color_params(&mut params, &pen.underline_color, 58);
        }
        push_color_params(&mut params, &pen.fg, 38);
        push_color_params(&mut params, &pen.bg, 48);
        params.join(";")
    }

    /// DECSCUSR style number (0-6) for the current cursor style, for
    /// DECRQSS DECSCUSR responses. `Hidden` has no DECSCUSR equivalent
    /// and returns None (the query is answered as invalid).
    pub fn decscusr_number(&self) -> Option<u8> {
        match self.cursor.style {
            crate::cursor::CursorStyle::BlinkingBlock => Some(1),
            crate::cursor::CursorStyle::Block => Some(2),
            crate::cursor::CursorStyle::BlinkingUnderline => Some(3),
            crate::cursor::CursorStyle::Underline => Some(4),
            crate::cursor::CursorStyle::BlinkingBeam => Some(5),
            crate::cursor::CursorStyle::Beam => Some(6),
            crate::cursor::CursorStyle::Hidden => None,
        }
    }

    /// Current DECSCA protection state (for DECRQSS DECSCA responses).
    pub fn protection(&self) -> bool {
        self.cursor
            .pen
            .flags
            .contains(crate::cell::Flags::PROTECTED)
    }
}

/// Push SGR parameters reproducing `color` onto `params`, using `base`
/// (38 = fg, 48 = bg, 58 = underline color). Default colors (the
/// terminal's configured foreground/background) are omitted, matching
/// the xterm DECRQSS convention.
fn push_color_params(params: &mut Vec<String>, color: &Color, base: u16) {
    match color {
        Color::Foreground | Color::Background | Color::Cursor => {}
        Color::Named(n) => {
            if *n < 8 {
                params.push(format!("{}", base - 8 + *n as u16));
            } else {
                params.push(format!("{}", base + 52 + (*n as u16 - 8)));
            }
        }
        Color::Indexed(n) => params.push(format!("{base};5;{n}")),
        Color::Spec(rgb) => params.push(format!("{base};2;{};{};{}", rgb.r, rgb.g, rgb.b)),
    }
}

/// Parse an extended color starting at `params[0]` (which is 38/48/58).
/// Returns the color and the number of *additional* params consumed.
fn parse_extended_color(params: &[u16]) -> Option<(Color, usize)> {
    match params.get(1)? {
        5 => {
            let n = *params.get(2)?;
            Some((Color::Indexed(n as u8), 2))
        }
        2 => {
            // 38;2;r;g;b (semicolon form; the colon form with a
            // color-space slot is handled via sgr_subparam).
            let r = *params.get(2)? as u8;
            let g = *params.get(3)? as u8;
            let b = *params.get(4)? as u8;
            Some((Color::Spec(crate::color::Rgb::new(r, g, b)), 4))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
