//! Full semantic terminal-state dump as JSON.
//!
//! Used by the Phase VII differential verification harness: a headless run
//! can emit the complete observable terminal state (grid contents, colors,
//! attributes, cursor, modes) so it can be stored as a compatibility-corpus
//! expectation and compared against reference terminals.

use koga_core::cell::Flags;
use koga_core::color::Color;
use koga_core::terminal::Terminal;

fn color_json(c: &Color) -> String {
    match c {
        Color::Spec(rgb) => format!("\"#{:02x}{:02x}{:02x}\"", rgb.r, rgb.g, rgb.b),
        Color::Indexed(i) => format!("\"indexed:{}\"", i),
        Color::Foreground => "\"fg\"".to_string(),
        Color::Background => "\"bg\"".to_string(),
        Color::Cursor => "\"cursor\"".to_string(),
        Color::Named(n) => format!("\"named:{}\"", n),
    }
}

fn flags_json(f: Flags) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if f.contains(Flags::BOLD) {
        parts.push("bold");
    }
    if f.contains(Flags::DIM) {
        parts.push("dim");
    }
    if f.contains(Flags::ITALIC) {
        parts.push("italic");
    }
    if f.contains(Flags::BLINK) {
        parts.push("blink");
    }
    if f.contains(Flags::INVERSE) {
        parts.push("inverse");
    }
    if f.contains(Flags::HIDDEN) {
        parts.push("hidden");
    }
    if f.contains(Flags::STRIKETHROUGH) {
        parts.push("strikethrough");
    }
    if f.contains(Flags::WIDE_CHAR) {
        parts.push("wide");
    }
    if f.contains(Flags::WIDE_SPACER) {
        parts.push("wide_spacer");
    }
    if f.contains(Flags::PROTECTED) {
        parts.push("protected");
    }
    let ul = f.underline();
    if ul != koga_core::cell::UnderlineStyle::None {
        parts.push(match ul {
            koga_core::cell::UnderlineStyle::Single => "underline",
            koga_core::cell::UnderlineStyle::Double => "underline_double",
            koga_core::cell::UnderlineStyle::Curly => "underline_curly",
            koga_core::cell::UnderlineStyle::Dotted => "underline_dotted",
            koga_core::cell::UnderlineStyle::Dashed => "underline_dashed",
            koga_core::cell::UnderlineStyle::None => unreachable!(),
        });
    }
    format!(
        "[{}]",
        parts
            .iter()
            .map(|p| format!("\"{}\"", p))
            .collect::<Vec<_>>()
            .join(",")
    )
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Serialize the complete observable state of `term` as JSON.
pub fn dump_state_json(term: &Terminal) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"cols\": {},\n", term.cols()));
    out.push_str(&format!("  \"rows\": {},\n", term.rows()));
    out.push_str(&format!("  \"title\": \"{}\",\n", esc(&term.title)));
    out.push_str(&format!("  \"icon_name\": \"{}\",\n", esc(&term.icon_name)));
    match &term.cwd {
        Some(c) => out.push_str(&format!("  \"cwd\": \"{}\",\n", esc(c))),
        None => out.push_str("  \"cwd\": null,\n"),
    }
    let cur = term.cursor();
    // Effective visibility: the cursor's own state (DECSCUSR) conjunct
    // DECTCEM mode 25, matching what the renderer draws.
    let effective_visible = cur.visible && term.modes.cursor_visible;
    out.push_str(&format!(
        "  \"cursor\": {{\"row\": {}, \"col\": {}, \"visible\": {}, \"style\": \"{:?}\", \"fg\": {}, \"bg\": {}}},\n",
        cur.point.line.0,
        cur.point.col,
        effective_visible,
        cur.style,
        color_json(&cur.pen.fg),
        color_json(&cur.pen.bg)
    ));
    let m = &term.modes;
    out.push_str(&format!(
        "  \"modes\": {{\"insert\": {}, \"lnm\": {}, \"app_cursor\": {}, \"origin\": {}, \"autowrap\": {}, \"cursor_visible\": {}, \"reverse_video\": {}, \"lr_margin\": {}, \"focus_reporting\": {}, \"bracketed_paste\": {}, \"mouse\": \"{:?}\", \"mouse_encoding\": \"{:?}\"}},\n",
        m.insert,
        m.line_feed_new_line,
        m.cursor_keys_application,
        m.origin,
        m.autowrap,
        m.cursor_visible,
        m.reverse_video,
        m.lr_margin,
        m.focus_reporting,
        m.bracketed_paste,
        m.mouse_mode,
        m.mouse_encoding
    ));
    let sr = term.scroll_region();
    out.push_str(&format!(
        "  \"scroll_region\": {{\"top\": {}, \"bottom\": {}}},\n",
        sr.start.0, sr.end.0
    ));
    out.push_str(&format!(
        "  \"active_grid\": \"{:?}\",\n",
        term.active_grid_kind()
    ));
    out.push_str(&format!(
        "  \"pending_wrap\": {},\n",
        term.pending_wrap()
    ));
    out.push_str(&format!(
        "  \"history_size\": {},\n",
        term.grid().history_size()
    ));

    // Visible screen grid.
    out.push_str("  \"screen\": [\n");
    for r in 0..term.rows() {
        let row = term.grid().screen_line(koga_core::grid::Line(r as isize));
        out.push_str("    [");
        for c in 0..term.cols() {
            let cell = row.cell(c);
            if c > 0 {
                out.push_str(", ");
            }
            let cluster: String = row.cluster_at(c).iter().collect();
            let link = row
                .link_at(c)
                .and_then(|id| term.hyperlink_uri(id))
                .map(|u| format!("\"{}\"", esc(u)))
                .unwrap_or_else(|| "null".to_string());
            out.push_str(&format!(
                "{{\"c\": \"{}\", \"fg\": {}, \"bg\": {}, \"ul\": {}, \"f\": {}, \"link\": {}}}",
                esc(&cluster),
                color_json(&cell.fg),
                color_json(&cell.bg),
                color_json(&cell.underline_color),
                flags_json(cell.flags),
                link
            ));
        }
        if r + 1 < term.rows() {
            out.push_str("],\n");
        } else {
            out.push_str("]\n");
        }
    }
    out.push_str("  ]\n");
    out.push_str("}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use koga_core::terminal::Terminal;

    #[test]
    fn dump_contains_cursor_and_screen() {
        let mut term = Terminal::new(10, 3, 100);
        term.print('h');
        term.print('i');
        let json = dump_state_json(&term);
        assert!(json.contains("\"cols\": 10"));
        assert!(json.contains("\"c\": \"h\""));
        assert!(json.contains("\"cursor\""));
        assert!(json.contains("\"screen\""));
    }

    #[test]
    fn dump_marks_wide_chars() {
        let mut term = Terminal::new(10, 3, 100);
        term.print('\u{754c}'); // wide CJK char
        let json = dump_state_json(&term);
        assert!(json.contains("wide"));
    }
}
