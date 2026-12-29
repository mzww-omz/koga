//! Terminal semantics tests. Each test names the spec behavior it verifies.

use super::*;
use crate::cell::Flags;
use crate::grid::Line;

fn term(cols: usize, rows: usize) -> Terminal {
    Terminal::new(cols, rows, 100)
}

fn row_text(t: &Terminal, line: isize) -> String {
    t.grid()
        .screen_line(Line(line))
        .text()
        .trim_end()
        .to_string()
}

fn type_str(t: &mut Terminal, s: &str) {
    for c in s.chars() {
        t.print(c);
    }
}

// -- basic printing & wrapping ------------------------------------------------

#[test]
fn print_advances_cursor() {
    let mut t = term(10, 5);
    type_str(&mut t, "abc");
    assert_eq!(t.cursor().point.col, 3);
    assert_eq!(row_text(&t, 0), "abc");
}

#[test]
fn pending_wrap_at_last_column() {
    let mut t = term(5, 5);
    type_str(&mut t, "abcde");
    // Cursor stays on the last column with wrap pending.
    assert_eq!(t.cursor().point.col, 4);
    assert_eq!(t.cursor().point.line, Line(0));
    assert!(t.pending_wrap);
    // Next printable character wraps first.
    t.print('f');
    assert_eq!(t.cursor().point.line, Line(1));
    assert_eq!(t.cursor().point.col, 1);
    assert_eq!(row_text(&t, 0), "abcde");
    assert_eq!(row_text(&t, 1), "f");
    assert!(t.grid().screen_line(Line(0)).wrapped);
}

#[test]
fn no_autowrap_clamps() {
    let mut t = term(5, 5);
    t.modes.autowrap = false;
    type_str(&mut t, "abcdefg");
    assert_eq!(t.cursor().point.line, Line(0));
    // Last cell overwritten repeatedly.
    assert_eq!(row_text(&t, 0), "abcdg");
    assert_eq!(t.grid().screen_line(Line(0)).cell(4).c, 'g');
}

#[test]
fn wide_char_occupies_two_cells() {
    let mut t = term(10, 5);
    t.print('世');
    assert_eq!(t.cursor().point.col, 2);
    let row = t.grid().screen_line(Line(0));
    assert!(row.cell(0).is_wide_char());
    assert!(row.cell(1).is_wide_spacer());
    assert_eq!(row_text(&t, 0), "世");
}

#[test]
fn wide_char_at_last_column_wraps() {
    let mut t = term(5, 5);
    type_str(&mut t, "abcd");
    t.print('世');
    // Wide char did not fit at col 4; wrapped to next line.
    assert_eq!(t.cursor().point.line, Line(1));
    assert_eq!(row_text(&t, 1), "世");
}

#[test]
fn combining_char_attaches_to_previous_cell() {
    let mut t = term(10, 5);
    t.print('e');
    t.print('\u{0301}');
    assert_eq!(t.cursor().point.col, 1, "zero-width char does not advance");
    let row = t.grid().screen_line(Line(0));
    assert_eq!(row.cluster_at(0), vec!['e', '\u{0301}']);
    assert_eq!(row_text(&t, 0), "e\u{0301}");
}

#[test]
fn insert_mode_shifts_right() {
    let mut t = term(10, 5);
    type_str(&mut t, "acd");
    t.goto_col(1);
    t.modes.insert = true;
    t.print('b');
    assert_eq!(row_text(&t, 0), "abcd");
}

// -- cursor movement -----------------------------------------------------------

#[test]
fn cursor_movement_clamps_at_edges() {
    let mut t = term(10, 5);
    t.goto(0, 0);
    t.move_up(10);
    assert_eq!(t.cursor().point.line, Line(0));
    t.move_back(10);
    assert_eq!(t.cursor().point.col, 0);
    t.move_down(100);
    assert_eq!(t.cursor().point.line, Line(4));
    t.move_forward(100);
    assert_eq!(t.cursor().point.col, 9);
}

#[test]
fn cursor_movement_clears_pending_wrap() {
    let mut t = term(5, 5);
    type_str(&mut t, "abcde");
    assert!(t.pending_wrap);
    t.move_back(1);
    assert!(!t.pending_wrap);
    assert_eq!(t.cursor().point.col, 3);
    // Printing now overwrites at the cursor instead of wrapping.
    t.print('X');
    assert_eq!(t.cursor().point.line, Line(0));
    assert_eq!(row_text(&t, 0), "abcXe");
}

#[test]
fn origin_mode_addressing() {
    let mut t = term(10, 10);
    t.set_scroll_region(2, 5);
    t.set_mode_dec(6, true); // DECOM
    t.goto(0, 0);
    assert_eq!(t.cursor().point.line, Line(2));
    t.goto(1, 0);
    assert_eq!(t.cursor().point.line, Line(3));
    // Clamped to region bottom.
    t.goto(99, 0);
    assert_eq!(t.cursor().point.line, Line(5));
}

#[test]
fn decom_reset_homes_cursor() {
    let mut t = term(10, 10);
    t.set_scroll_region(2, 5);
    t.goto(5, 5);
    t.set_mode_dec(6, true); // DECOM
    assert_eq!(t.cursor().point.line, Line(2));
    assert_eq!(t.cursor().point.col, 0);
}

// -- scroll region ---------------------------------------------------------------

#[test]
fn linefeed_scrolls_at_bottom_margin() {
    let mut t = term(5, 5);
    t.set_scroll_region(1, 3);
    t.goto(3, 0);
    type_str(&mut t, "x");
    t.linefeed();
    // Line 1 scrolled away within region; cursor stays at line 3.
    assert_eq!(t.cursor().point.line, Line(3));
    assert_eq!(row_text(&t, 1), "");
    assert_eq!(row_text(&t, 2), "x");
}

#[test]
fn linefeed_outside_region_does_not_scroll() {
    let mut t = term(5, 5);
    t.set_scroll_region(1, 2);
    t.goto(4, 0);
    type_str(&mut t, "y");
    t.linefeed();
    assert_eq!(t.cursor().point.line, Line(4), "already at screen bottom");
    assert_eq!(row_text(&t, 4), "y");
}

#[test]
fn scroll_up_pushes_top_lines_to_history() {
    let mut t = term(5, 3);
    type_str(&mut t, "one");
    t.linefeed();
    t.carriage_return();
    type_str(&mut t, "two");
    t.linefeed();
    t.carriage_return();
    type_str(&mut t, "three");
    t.linefeed(); // scrolls "one" into history
    assert_eq!(t.grid().history_size(), 1);
    assert_eq!(
        t.grid().history_line(Line(-1)).unwrap().text().trim_end(),
        "one"
    );
}

#[test]
fn reverse_linefeed_scrolls_down_at_top_margin() {
    let mut t = term(5, 5);
    t.set_scroll_region(1, 3);
    t.goto(2, 0);
    type_str(&mut t, "a");
    t.goto(1, 0);
    t.reverse_linefeed();
    assert_eq!(t.cursor().point.line, Line(1));
    assert_eq!(row_text(&t, 1), "");
    assert_eq!(row_text(&t, 2), "");
    assert_eq!(row_text(&t, 3), "a");
}

#[test]
fn decstbm_homes_cursor() {
    let mut t = term(10, 10);
    t.goto(5, 5);
    t.set_scroll_region(2, 8);
    assert_eq!(t.cursor().point.line, Line(0));
    assert_eq!(t.cursor().point.col, 0);
}

#[test]
fn invalid_scroll_region_is_ignored() {
    let mut t = term(10, 10);
    t.set_scroll_region(5, 5); // top == bottom: invalid
    assert_eq!(t.scroll_region().start, Line(0));
    assert_eq!(t.scroll_region().end, Line(9));
}

// -- erase operations --------------------------------------------------------------

#[test]
fn erase_line_modes() {
    let mut t = term(10, 5);
    type_str(&mut t, "abcdefghij");
    t.goto_col(4);
    t.erase_line(0);
    assert_eq!(row_text(&t, 0), "abcd");
    t.erase_line(1);
    assert_eq!(row_text(&t, 0), "");
}

#[test]
fn erase_display_modes() {
    let mut t = term(5, 3);
    type_str(&mut t, "aaa");
    t.linefeed();
    t.carriage_return();
    type_str(&mut t, "bbb");
    t.linefeed();
    t.carriage_return();
    type_str(&mut t, "ccc");
    t.goto(1, 2);
    t.erase_display(0);
    assert_eq!(row_text(&t, 0), "aaa");
    assert_eq!(row_text(&t, 1), "bb");
    assert_eq!(row_text(&t, 2), "");
    t.erase_display(2);
    assert_eq!(row_text(&t, 0), "");
}

#[test]
fn erase_display_3_clears_scrollback() {
    let mut t = term(5, 2);
    type_str(&mut t, "l1");
    t.linefeed();
    t.carriage_return();
    type_str(&mut t, "l2");
    t.linefeed();
    t.carriage_return();
    type_str(&mut t, "l3");
    t.linefeed();
    assert!(t.grid().history_size() > 0);
    t.erase_display(3);
    assert_eq!(t.grid().history_size(), 0);
}

#[test]
fn erase_uses_current_background() {
    let mut t = term(5, 2);
    t.cursor.pen.bg = Color::Named(1);
    type_str(&mut t, "ab");
    t.goto_col(0);
    t.erase_line(2);
    assert_eq!(t.grid().screen_line(Line(0)).cell(0).bg, Color::Named(1));
}

#[test]
fn selective_erase_skips_protected_cells() {
    let mut t = term(5, 2);
    type_str(&mut t, "abcde");
    // Protect column 2.
    t.goto_col(2);
    t.set_protection(true);
    t.print('X');
    t.set_protection(false);
    t.goto_col(0);
    t.erase_line_selective(2);
    let row = t.grid().screen_line(Line(0));
    assert_eq!(row.cell(2).c, 'X', "protected cell survives");
    assert_eq!(row.cell(0).c, ' ');
}

// -- insert/delete --------------------------------------------------------------------

#[test]
fn insert_and_delete_chars() {
    let mut t = term(10, 5);
    type_str(&mut t, "abcdef");
    t.goto_col(2);
    t.insert_blank(2);
    assert_eq!(row_text(&t, 0), "ab  cdef");
    t.delete_chars(2);
    assert_eq!(row_text(&t, 0), "abcdef");
}

#[test]
fn insert_delete_lines() {
    let mut t = term(5, 4);
    for (i, s) in ["l0", "l1", "l2", "l3"].iter().enumerate() {
        t.goto(i, 0);
        type_str(&mut t, s);
    }
    t.goto(1, 0);
    t.insert_lines(1);
    assert_eq!(row_text(&t, 1), "");
    assert_eq!(row_text(&t, 2), "l1");
    t.delete_lines(1);
    assert_eq!(row_text(&t, 1), "l1");
}

#[test]
fn erase_chars_does_not_move_cursor() {
    let mut t = term(10, 5);
    type_str(&mut t, "abcdef");
    t.goto_col(2);
    t.erase_chars(2);
    assert_eq!(t.cursor().point.col, 2);
    assert_eq!(row_text(&t, 0), "ab  ef");
}

// -- alternate screen ------------------------------------------------------------------

#[test]
fn alt_screen_switch_preserves_primary() {
    let mut t = term(10, 5);
    type_str(&mut t, "primary");
    t.set_mode_dec(1049, true);
    assert_eq!(t.active_grid_kind(), GridKind::Alternate);
    assert_eq!(row_text(&t, 0), "", "alt screen starts cleared");
    type_str(&mut t, "alt");
    t.set_mode_dec(1049, false);
    assert_eq!(t.active_grid_kind(), GridKind::Primary);
    assert_eq!(row_text(&t, 0), "primary");
}

#[test]
fn alt_screen_has_no_scrollback() {
    let mut t = term(5, 2);
    t.set_mode_dec(1049, true);
    type_str(&mut t, "a");
    t.linefeed();
    t.carriage_return();
    type_str(&mut t, "b");
    t.linefeed();
    t.carriage_return();
    type_str(&mut t, "c");
    t.linefeed();
    assert_eq!(t.grid().history_size(), 0);
}

#[test]
fn mode_1048_saves_cursor_only() {
    let mut t = term(10, 5);
    t.goto(3, 4);
    t.set_mode_dec(1048, true);
    t.goto(0, 0);
    t.set_mode_dec(1048, false);
    assert_eq!(t.cursor().point.line, Line(3));
    assert_eq!(t.cursor().point.col, 4);
    assert_eq!(t.active_grid_kind(), GridKind::Primary);
}

// -- save/restore cursor ------------------------------------------------------------------

#[test]
fn decsc_de_crc_roundtrip() {
    let mut t = term(10, 5);
    t.goto(2, 3);
    t.cursor.pen.flags.insert(Flags::BOLD);
    t.save_cursor();
    t.goto(0, 0);
    t.cursor.pen = Pen::default();
    t.restore_cursor();
    assert_eq!(t.cursor().point.line, Line(2));
    assert_eq!(t.cursor().point.col, 3);
    assert!(t.cursor().pen.flags.contains(Flags::BOLD));
}

// -- SGR -------------------------------------------------------------------------------------

#[test]
fn sgr_colors_and_attrs() {
    let mut t = term(10, 5);
    t.sgr(&[1, 31, 42]);
    t.print('X');
    let cell = t.grid().screen_line(Line(0)).cell(0);
    assert!(cell.flags.contains(Flags::BOLD));
    assert_eq!(cell.fg, Color::Named(1));
    assert_eq!(cell.bg, Color::Named(2));
    t.sgr(&[0]);
    t.print('Y');
    let cell = t.grid().screen_line(Line(0)).cell(1);
    assert!(!cell.flags.contains(Flags::BOLD));
    assert_eq!(cell.fg, Color::Foreground);
}

#[test]
fn sgr_true_color() {
    let mut t = term(10, 5);
    t.sgr(&[38, 2, 10, 20, 30]);
    t.print('X');
    assert_eq!(
        t.grid().screen_line(Line(0)).cell(0).fg,
        Color::Spec(crate::color::Rgb::new(10, 20, 30))
    );
}

#[test]
fn sgr_indexed_color() {
    let mut t = term(10, 5);
    t.sgr(&[48, 5, 200]);
    t.print('X');
    assert_eq!(
        t.grid().screen_line(Line(0)).cell(0).bg,
        Color::Indexed(200)
    );
}

#[test]
fn sgr_underline_styles() {
    let mut t = term(10, 5);
    t.sgr_subparam(4, &[3]);
    t.print('X');
    assert_eq!(
        t.grid().screen_line(Line(0)).cell(0).flags.underline(),
        UnderlineStyle::Curly
    );
    t.sgr(&[24]);
    t.print('Y');
    assert_eq!(
        t.grid().screen_line(Line(0)).cell(1).flags.underline(),
        UnderlineStyle::None
    );
}

// -- tabs ---------------------------------------------------------------------------------------

#[test]
fn tab_moves_to_next_stop() {
    let mut t = term(80, 5);
    t.tab();
    assert_eq!(t.cursor().point.col, 8);
    t.tab_back(1);
    assert_eq!(t.cursor().point.col, 0);
}

// -- reset -----------------------------------------------------------------------------------------

#[test]
fn hard_reset_clears_everything() {
    let mut t = term(10, 5);
    type_str(&mut t, "junk");
    t.modes.insert = true;
    t.set_scroll_region(1, 2);
    t.reset();
    assert_eq!(row_text(&t, 0), "");
    assert!(!t.modes.insert);
    assert_eq!(t.scroll_region().start, Line(0));
    assert_eq!(t.cursor().point, Point::default());
}

#[test]
fn soft_reset_keeps_screen_content() {
    let mut t = term(10, 5);
    type_str(&mut t, "keep");
    t.modes.origin = true;
    t.soft_reset();
    assert_eq!(row_text(&t, 0), "keep");
    assert!(!t.modes.origin);
}

// -- resize -------------------------------------------------------------------------------------------

#[test]
fn resize_clamps_cursor() {
    let mut t = term(10, 10);
    t.goto(9, 9);
    t.resize(5, 3);
    assert_eq!(t.cursor().point.line, Line(2));
    assert_eq!(t.cursor().point.col, 4);
}

#[test]
fn shrinking_early_prompt_preserves_visible_rows() {
    for alternate in [false, true] {
        let mut t = term(80, 26);
        if alternate {
            t.set_mode_dec(1049, true);
        }
        t.set_scroll_region(1, 20);
        type_str(&mut t, "test> ");
        for _ in 0..3 {
            t.resize(80, 24);
            assert_eq!(row_text(&t, 0), "test>");
            assert_eq!(t.cursor().point.col, 6);
            assert_eq!(t.grid().history_size(), 0);
            t.resize(80, 26);
        }
    }
}

#[test]
fn shrinking_keeps_nonblank_and_colored_bottom_rows() {
    let mut t = term(80, 26);
    t.goto(25, 0);
    type_str(&mut t, "bottom");
    t.goto(0, 0);
    t.resize(80, 24);
    assert_eq!(row_text(&t, 23), "bottom");
    t.resize(80, 26);
    t.goto(25, 0);
    t.sgr(&[41]);
    t.erase_line(2);
    let bg = t.grid().screen_line(Line(25)).cell(0).bg;
    t.goto(0, 0);
    t.resize(80, 24);
    assert_eq!(t.grid().screen_line(Line(23)).cell(0).bg, bg);
}

#[test]
fn resize_preserves_content() {
    let mut t = term(10, 5);
    type_str(&mut t, "hello");
    t.resize(20, 5);
    assert_eq!(row_text(&t, 0), "hello");
    t.resize(3, 5);
    assert_eq!(row_text(&t, 0), "hel");
}

// -- queries ---------------------------------------------------------------------------------------------

#[test]
fn dsr_cursor_position_report() {
    let mut t = term(10, 5);
    t.goto(2, 3);
    t.send_dsr(6);
    assert_eq!(t.take_response(), b"\x1b[3;4R");
}

#[test]
fn decdsr_cursor_position_report_preserves_private_marker() {
    let mut t = term(10, 5);
    t.goto(2, 3);
    t.send_decdsr(6);
    assert_eq!(t.take_response(), b"\x1b[?3;4R");
    t.send_decdsr(5);
    assert!(t.take_response().is_empty(), "private mode 5 is undefined");
}

#[test]
fn dsr_origin_mode_reports_region_relative_position() {
    let mut t = term(80, 24);
    t.set_scroll_region(4, 19);
    t.set_mode_dec(6, true);
    t.goto(2, 3);
    assert_eq!(t.cursor().point, Point::new(Line(6), 3));
    t.send_dsr(6);
    assert_eq!(t.take_response(), b"\x1b[3;4R");
    t.send_decdsr(6);
    assert_eq!(t.take_response(), b"\x1b[?3;4R");
}

#[test]
fn da1_advertises_only_implemented_features() {
    let mut t = term(10, 5);
    t.send_da1();
    let resp = String::from_utf8(t.take_response()).unwrap();
    // Must not advertise SIXEL (4) since graphics are not implemented.
    assert!(!resp.contains(";4;"), "no SIXEL claim: {resp}");
    assert!(resp.starts_with("\x1b[?62;"));
}

#[test]
fn decrqm_reports_unknown_modes_as_unrecognized() {
    let mut t = term(10, 5);
    t.report_mode(9999, true);
    assert_eq!(t.take_response(), b"\x1b[?9999;0$y");
    t.report_mode(6, true);
    assert_eq!(t.take_response(), b"\x1b[?6;2$y"); // DECOM reset
    t.set_mode_dec(6, true);
    t.report_mode(6, true);
    assert_eq!(t.take_response(), b"\x1b[?6;1$y"); // DECOM set
}

// -- damage ------------------------------------------------------------------------------------------------

#[test]
fn damage_tracks_lines() {
    let mut t = term(10, 5);
    t.take_damage();
    t.print('a');
    let d = t.take_damage();
    assert!(d.lines[0]);
    assert!(!d.lines[1]);
    assert!(d.cursor);
    // Taking again yields a clean slate.
    assert!(!t.take_damage().is_damaged());
}

// -- hyperlinks & markers -------------------------------------------------------------------------------------

#[test]
fn hyperlink_storage() {
    let mut t = term(10, 5);
    t.set_hyperlink("https://example.com");
    t.print('x');
    t.set_hyperlink("");
    t.print('y');
    let row = t.grid().screen_line(Line(0));
    let id = row.link_at(0).expect("link on first cell");
    assert_eq!(t.hyperlink_uri(id), Some("https://example.com"));
    assert_eq!(row.link_at(1), None);
}

#[test]
fn line_markers_travel_with_scroll() {
    let mut t = term(5, 2);
    t.set_line_marker(LineMarker::PromptStart);
    type_str(&mut t, "a");
    t.linefeed();
    t.carriage_return();
    type_str(&mut t, "b");
    t.linefeed(); // scrolls marker line into history
    assert_eq!(
        t.grid().history_line(Line(-1)).unwrap().marker,
        Some(LineMarker::PromptStart)
    );
}

// -- emoji grapheme clusters ----------------------------------------------------------------------------------

#[test]
fn emoji_modifier_joins_base_cell() {
    let mut t = term(10, 5);
    type_str(&mut t, "👍\u{1F3FB}"); // thumbs up + light skin tone
    assert_eq!(t.cursor().point.col, 2, "modifier must not advance cursor");
    let row = t.grid().screen_line(Line(0));
    assert!(row.cell(0).is_wide_char());
    assert!(row.cell(1).is_wide_spacer());
    let cluster = row.cluster_at(0);
    assert_eq!(cluster, vec!['👍', '\u{1F3FB}']);
    assert_eq!(row_text(&t, 0), "👍\u{1F3FB}");
}

#[test]
fn emoji_modifier_after_plain_text_stays_separate() {
    let mut t = term(10, 5);
    type_str(&mut t, "a\u{1F3FB}");
    // No emoji base: the modifier keeps its own (wide) cell.
    assert_eq!(t.cursor().point.col, 3);
}

#[test]
fn zwj_family_is_single_wide_cell() {
    let mut t = term(10, 5);
    type_str(&mut t, "👨\u{200D}👩\u{200D}👧\u{200D}👦");
    assert_eq!(t.cursor().point.col, 2, "ZWJ sequence occupies 2 cells");
    let row = t.grid().screen_line(Line(0));
    assert!(row.cell(0).is_wide_char());
    assert!(row.cell(1).is_wide_spacer());
    assert_eq!(row.cluster_at(0).len(), 7);
    assert_eq!(row_text(&t, 0), "👨\u{200D}👩\u{200D}👧\u{200D}👦");
}

#[test]
fn regional_indicator_pair_is_single_wide_cell() {
    let mut t = term(10, 5);
    type_str(&mut t, "🇯🇵");
    assert_eq!(t.cursor().point.col, 2, "flag pair occupies 2 cells");
    let row = t.grid().screen_line(Line(0));
    assert!(row.cell(0).is_wide_char());
    assert_eq!(row.cluster_at(0).len(), 2);
}

#[test]
fn vs16_widens_narrow_emoji_base() {
    let mut t = term(10, 5);
    type_str(&mut t, "❤\u{FE0F}"); // heart + emoji presentation selector
    assert_eq!(t.cursor().point.col, 2, "VS16 cluster is wide");
    let row = t.grid().screen_line(Line(0));
    assert!(row.cell(0).is_wide_char());
    assert!(row.cell(1).is_wide_spacer());
    assert_eq!(row.cluster_at(0), vec!['❤', '\u{FE0F}']);
}

#[test]
fn vs16_on_plain_ascii_keeps_narrow_cell() {
    let mut t = term(10, 5);
    type_str(&mut t, "a\u{FE0F}");
    assert_eq!(t.cursor().point.col, 1, "VS16 on text must not widen");
    let row = t.grid().screen_line(Line(0));
    assert!(!row.cell(0).is_wide_char());
    assert_eq!(row.cluster_at(0), vec!['a', '\u{FE0F}']);
}

#[test]
fn keycap_sequence_is_single_wide_cell() {
    let mut t = term(10, 5);
    type_str(&mut t, "1\u{FE0F}\u{20E3}");
    assert_eq!(t.cursor().point.col, 2, "keycap occupies 2 cells");
    let row = t.grid().screen_line(Line(0));
    assert!(row.cell(0).is_wide_char());
    assert_eq!(row.cluster_at(0).len(), 3);
}

#[test]
fn fragmented_cluster_input_matches_whole_string() {
    // Byte-level fragmentation is the parser's concern; at the core
    // level, scalar-by-scalar delivery must equal whole-string delivery.
    let sequence = "A👍\u{1F3FB}B👨\u{200D}👩\u{200D}👧\u{200D}👦C🇯🇵D❤\u{FE0F}E";
    let mut whole = term(40, 5);
    type_str(&mut whole, sequence);
    let mut fragmented = term(40, 5);
    for c in sequence.chars() {
        fragmented.print(c);
    }
    assert_eq!(whole.cursor().point, fragmented.cursor().point);
    for line in 0..5 {
        assert_eq!(row_text(&whole, line), row_text(&fragmented, line));
    }
    // Cursor lands after all clusters: A(1) + 👍🏻(2) + B(1) + family(2)
    // + C(1) + flag(2) + D(1) + ❤️(2) + E(1) = 13
    assert_eq!(whole.cursor().point.col, 13);
}

#[test]
fn cluster_survives_selection_text_extraction() {
    let mut t = term(10, 5);
    type_str(&mut t, "x👍\u{1F3FB}y");
    let row = t.grid().screen_line(Line(0));
    // Mirror selection.rs: skip wide spacers, take full clusters.
    let mut text = String::new();
    for c in 0..4 {
        if row.cell(c).is_wide_spacer() {
            continue;
        }
        for ch in row.cluster_at(c) {
            text.push(ch);
        }
    }
    assert_eq!(text, "x👍\u{1F3FB}y");
}

#[test]
fn overwrite_clears_cluster_extras() {
    let mut t = term(10, 5);
    type_str(&mut t, "👍\u{1F3FB}");
    t.carriage_return();
    type_str(&mut t, "ab");
    let row = t.grid().screen_line(Line(0));
    assert_eq!(row.cluster_at(0), vec!['a']);
    assert_eq!(row_text(&t, 0), "ab");
}

#[test]
fn decstr_does_not_home_cursor() {
    // Phase VII defect: soft_reset homed the cursor, so text printed after
    // DECSTR overwrote earlier content. Verified via DSR probe: kitty and
    // xterm both preserve the cursor position across DECSTR.
    let mut t = term(80, 24);
    type_str(&mut t, "AB");
    t.set_mode_dec(7, false); // autowrap off (something DECSTR resets)
    t.sgr(&[1, 31]);
    t.soft_reset();
    assert_eq!(t.cursor().point.col, 2, "DECSTR must not move the cursor");
    assert_eq!(t.cursor().point.line.0, 0);
    type_str(&mut t, "C");
    assert_eq!(row_text(&t, 0), "ABC");
}

#[test]
fn alt_1047_exit_carries_cursor_and_preserves_content() {
    // Phase VII defect: leaving the alt screen via 1047 restored the
    // primary cursor and cleared the alt screen. Both kitty and xterm
    // carry the cursor position and preserve alt content (verified via
    // DSR probes and screenshot diff).
    let mut t = term(80, 24);
    type_str(&mut t, "P1");
    t.set_mode_dec(1047, true);
    assert_eq!(t.cursor().point.col, 0, "alt enter homes (kitty behavior)");
    type_str(&mut t, "ALT");
    assert_eq!(t.cursor().point.col, 3);
    t.set_mode_dec(1047, false);
    assert_eq!(
        t.cursor().point.col,
        3,
        "1047 exit must carry the cursor, not restore the primary one"
    );
    // Alt content persists across the switch.
    t.set_mode_dec(1047, true);
    assert_eq!(row_text(&t, 0), "ALT");
}

#[test]
fn alt_1049_restores_cursor_on_exit() {
    let mut t = term(80, 24);
    type_str(&mut t, "P1");
    t.set_mode_dec(1049, true);
    type_str(&mut t, "ALT");
    t.set_mode_dec(1049, false);
    assert_eq!(t.cursor().point.col, 2, "1049 exit restores saved cursor");
    assert_eq!(row_text(&t, 0), "P1", "primary content intact");
}

#[test]
fn alt_1049_redundant_transitions_preserve_cursor_and_content() {
    let mut t = term(80, 24);
    type_str(&mut t, "P1");
    t.goto(1, 2);
    t.set_mode_dec(1049, true);
    type_str(&mut t, "ALT");
    t.goto(3, 4);

    t.set_mode_dec(1049, true);
    assert_eq!(t.cursor().point, Point::new(Line(3), 4));
    assert_eq!(row_text(&t, 0), "ALT", "redundant enter must not clear");

    t.set_mode_dec(1049, false);
    assert_eq!(
        t.cursor().point,
        Point::new(Line(1), 2),
        "redundant enter must not overwrite the primary saved cursor"
    );
    assert_eq!(row_text(&t, 0), "P1");

    t.goto(6, 7);
    t.set_mode_dec(1049, false);
    assert_eq!(
        t.cursor().point,
        Point::new(Line(6), 7),
        "redundant exit must not restore a stale cursor"
    );
}

#[test]
fn alt_1049_enter_after_1047_carries_then_exit_homes() {
    let mut t = term(80, 24);
    t.set_mode_dec(1047, true);
    type_str(&mut t, "ALT");
    t.goto(3, 4);
    t.set_mode_dec(1049, true);
    assert_eq!(
        t.cursor().point,
        Point::new(Line(3), 4),
        "cross-mode enter carries the cursor in both kitty and xterm"
    );
    assert_eq!(
        row_text(&t, 0),
        "",
        "a genuine 1049 enter still clears an already-active alternate grid"
    );
    t.set_mode_dec(1049, false);
    assert_eq!(
        t.cursor().point,
        Point::default(),
        "cross-mode exit homes when this 1049 enter saved no primary cursor"
    );
}

#[test]
fn alt_1048_saves_and_restores_cursor_only() {
    // kitty ignores 1048 entirely; xterm and koga implement the documented
    // save/restore semantics (known reference difference, koga follows
    // the xterm ctlseqs definition).
    let mut t = term(80, 24);
    type_str(&mut t, "P1");
    t.set_mode_dec(1048, true);
    t.goto(9, 9);
    t.set_mode_dec(1048, false);
    assert_eq!(t.cursor().point.col, 2);
    assert_eq!(t.cursor().point.line.0, 0);
    assert_eq!(
        t.active_grid_kind(),
        GridKind::Primary,
        "1048 never switches grids"
    );
}

#[test]
fn scrolling_and_line_edits_fill_with_current_background() {
    let mut t = term(8, 3);
    let bg = Color::Spec(crate::color::Rgb::new(12, 34, 56));
    t.cursor.pen.bg = bg;
    t.goto(2, 0);
    t.linefeed();
    assert!(t
        .grid()
        .screen_line(Line(2))
        .cells()
        .iter()
        .all(|c| c.bg == bg));
    t.goto(0, 0);
    t.reverse_linefeed();
    assert_eq!(t.grid().screen_line(Line(0)).cell(0).bg, bg);
    t.goto(1, 0);
    t.insert_lines(1);
    assert_eq!(t.grid().screen_line(Line(1)).cell(0).bg, bg);
    t.delete_lines(1);
    assert_eq!(t.grid().screen_line(Line(2)).cell(0).bg, bg);
}

#[test]
fn editing_wide_and_combining_cells_removes_orphaned_content() {
    for edit in [
        Terminal::delete_chars,
        Terminal::erase_chars,
        Terminal::insert_blank,
    ] {
        let mut t = term(8, 2);
        type_str(&mut t, "界\u{301}x");
        t.goto_col(1);
        edit(&mut t, 1);
        let row = t.grid().screen_line(Line(0));
        assert_eq!(row.cell(0).c, ' ');
        assert!(row.extras().is_empty());
    }
    let mut t = term(4, 2);
    type_str(&mut t, "a\u{301}bcx\u{301}");
    t.goto_col(0);
    t.delete_chars(1);
    assert_eq!(row_text(&t, 0), "bcx\u{301}");
    t.insert_blank(2);
    assert_eq!(row_text(&t, 0), "  bc");
}
