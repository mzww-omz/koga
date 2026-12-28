//! # koga-app
//!
//! Application layer: CLI entry point and runners.
//!
//! Currently provided runners:
//! - `headless`: runs a shell in a PTY, pumps output through the protocol
//!   processor into the terminal core, and renders the final screen as
//!   text. This is a fully functional terminal data path (PTY → parser →
//!   grid) used for end-to-end testing and for environments without a
//!   display. The GUI runner (winit + GPU renderers) is a separate,
//!   not-yet-implemented target — see docs/PLATFORM_SUPPORT.md.

pub mod diagnostics;
pub mod headless;
pub mod state_dump;

use koga_core::grid::Line;
use koga_core::terminal::Terminal;

/// Render the visible screen as plain text lines (no escape codes).
/// Used by the headless runner and by tests.
pub fn screen_to_string(term: &Terminal) -> String {
    let mut out = String::new();
    for i in 0..term.rows() {
        let row = term.grid().screen_line(Line(i as isize));
        out.push_str(row.text().trim_end());
        out.push('\n');
    }
    out
}

/// Render the visible screen including SGR color escapes, so output can be
/// compared against a real terminal's visible result.
pub fn screen_to_ansi_string(term: &Terminal) -> String {
    use koga_core::color::Color;
    let mut out = String::new();
    for i in 0..term.rows() {
        let row = term.grid().screen_line(Line(i as isize));
        let mut current_fg = Color::Foreground;
        let mut current_bg = Color::Background;
        for col in 0..term.cols() {
            let cell = row.cell(col);
            if cell.is_wide_spacer() {
                continue;
            }
            if cell.fg != current_fg || cell.bg != current_bg {
                out.push_str("\x1b[0m");
                if let Color::Named(n) = cell.fg {
                    if n < 8 {
                        out.push_str(&format!("\x1b[{}m", 30 + n));
                    } else {
                        out.push_str(&format!("\x1b[{}m", 90 + n - 8));
                    }
                }
                if let Color::Named(n) = cell.bg {
                    if n < 8 {
                        out.push_str(&format!("\x1b[{}m", 40 + n));
                    } else {
                        out.push_str(&format!("\x1b[{}m", 100 + n - 8));
                    }
                }
                current_fg = cell.fg;
                current_bg = cell.bg;
            }
            for c in row.cluster_at(col) {
                out.push(c);
            }
        }
        out.push_str("\x1b[0m\n");
    }
    out
}
