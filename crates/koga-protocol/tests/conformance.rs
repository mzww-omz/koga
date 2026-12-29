//! Phase I conformance tests: screen semantics, parameter edge cases,
//! fragmented input, and fuzz smoke testing with state invariants.
//!
//! Run with: cargo test -p koga-protocol --test conformance

use koga_core::cell::Flags;
use koga_core::grid::Line;
use koga_core::terminal::Terminal;
use koga_protocol::Processor;

fn feed(p: &mut Processor, t: &mut Terminal, s: &str) {
    p.feed(s.as_bytes(), t);
}

fn screen_line(t: &Terminal, line: isize) -> String {
    t.grid()
        .screen_line(Line(line))
        .text()
        .trim_end()
        .to_string()
}

#[test]
fn fragmented_editor_erase_sequences() {
    for erase in [b"\x08 \x08".as_slice(), b"\x1b[D\x1b[K", b"\x08\x1b[K"] {
        let mut t = Terminal::new(80, 24, 0);
        let mut p = Processor::new();
        feed(&mut p, &mut t, "vim");
        for remaining in (0..3).rev() {
            for byte in erase {
                p.feed(&[*byte], &mut t);
            }
            assert_eq!(t.cursor().point.col, remaining);
            assert_eq!(screen_line(&t, 0), "vim"[..remaining]);
        }
    }
}

/// State invariants that must hold after *any* input, fuzzed or not.
fn assert_consistent(t: &Terminal) {
    // Cursor within bounds.
    assert!(
        t.cursor().point.line.0 >= 0 && (t.cursor().point.line.0 as usize) < t.rows(),
        "cursor line out of bounds: {:?}",
        t.cursor().point
    );
    assert!(t.cursor().point.col < t.cols(), "cursor col out of bounds");
    // Every row has exactly `cols` cells; wide chars are paired.
    for (line, row) in t.grid().iter_all() {
        assert_eq!(row.len(), t.cols(), "row {line:?} has wrong width");
        for col in 0..row.len() {
            let cell = row.cell(col);
            if cell.is_wide_char() {
                assert!(
                    col + 1 < row.len() && row.cell(col + 1).is_wide_spacer(),
                    "unpaired wide char at {line:?}:{col}"
                );
            }
            if cell.is_wide_spacer() {
                assert!(
                    col > 0 && row.cell(col - 1).is_wide_char(),
                    "unpaired wide spacer at {line:?}:{col}"
                );
            }
        }
        for e in row.extras() {
            assert!((e.col as usize) < row.len(), "extra out of range");
        }
    }
    // History within bound.
    assert!(t.grid().history_size() <= t.grid().max_history());
}

// -- I.2: control sequence coverage -----------------------------------------

#[test]
fn missing_params_use_defaults() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "abc\x1b[H"); // CUP with no params = home
    assert_eq!(t.cursor().point.col, 0);
    assert_eq!(t.cursor().point.line, Line(0));
    feed(&mut p, &mut t, "\x1b[A"); // CUU no param = 1
    feed(&mut p, &mut t, "X");
    assert_eq!(screen_line(&t, 0), "Xbc");
}

#[test]
fn zero_params_use_defaults() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "abc\x1b[0;0H"); // 0 = default = 1;1
    assert_eq!(t.cursor().point.col, 0);
    assert_eq!(t.cursor().point.line, Line(0));
}

#[test]
fn subparameters_do_not_confuse_plain_sequences() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    // SGR with colon subparameters, then a plain sequence.
    feed(&mut p, &mut t, "\x1b[1:2mX\x1b[0mY");
    assert_eq!(screen_line(&t, 0), "XY");
}

#[test]
fn cancelled_sequences_leave_no_trace() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "\x1b[1;2;3\x18Z"); // CAN cancels the CSI
    assert_eq!(screen_line(&t, 0), "Z");
    feed(&mut p, &mut t, "\x1b[1;2\x1aW"); // SUB cancels too
    assert_eq!(screen_line(&t, 0), "ZW");
}

#[test]
fn truncated_sequence_then_new_sequence() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    // ESC [ 3 1 then ESC again: the pending CSI is aborted by the new ESC.
    feed(&mut p, &mut t, "\x1b[31\x1b[0mQ");
    assert_eq!(screen_line(&t, 0), "Q");
}

#[test]
fn extremely_long_csi_param_list_is_ignored() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    // 100 parameters exceed vte's 32-param bound -> ignore flag -> dropped.
    let mut seq = String::from("\x1b[");
    for _ in 0..100 {
        seq.push_str("1;");
    }
    seq.push('m');
    seq.push('R');
    feed(&mut p, &mut t, &seq);
    assert_eq!(screen_line(&t, 0), "R");
    assert_consistent(&t);
}

#[test]
fn invalid_numeric_params_are_safe() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    // Huge values must clamp, not overflow or panic.
    feed(&mut p, &mut t, "\x1b[99999;99999H\x1b[65535X\x1b[65535P");
    assert_consistent(&t);
    feed(&mut p, &mut t, "\x1b[999999999999999999999z"); // overflowing param
    assert_consistent(&t);
}

#[test]
fn fragmented_reads_arbitrary_boundaries() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let input = b"\x1b[1;31mRed\x1b[0m \xe4\xb8\x96\xe7\x95\x8c\x1b]8;;https://x.y\x1b\\link\x1b]8;;\x1b\\\n";
    // Feed one byte at a time.
    for b in input {
        p.feed(&[*b], &mut t);
    }
    assert_eq!(screen_line(&t, 0), "Red 世界link");
    assert_consistent(&t);
}

#[test]
fn nested_termination_edge_cases() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    // OSC terminated by ESC \ then more text; ESC inside OSC starts anew.
    feed(&mut p, &mut t, "\x1b]2;ti\x1b\\tle\x07X");
    assert_eq!(t.title, "ti");
    assert_eq!(screen_line(&t, 0), "tleX");
}

#[test]
fn c1_controls_in_8bit_form() {
    // Phase VII: 8-bit C1 bytes must NOT be executed as controls in UTF-8
    // mode. Verified by DSR probe: kitty drops them silently, xterm
    // renders a placeholder glyph; neither executes them. Previously koga
    // executed 0x84 as IND, so any binary/latin-1 output moved the cursor.
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    p.feed(&[b'a', 0x84, b'b'], &mut t);
    // The C1 byte is dropped; 'b' follows 'a' on the same line.
    assert_eq!(screen_line(&t, 0), "ab");
    assert_eq!(screen_line(&t, 1), "");
    // 7-bit equivalents still work.
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    p.feed(b"a\x1bDb", &mut t); // ESC D = IND
    assert_eq!(screen_line(&t, 0), "a");
    assert_eq!(screen_line(&t, 1), " b");
}

// -- I.3/I.4: DEC compatibility & screen semantics ----------------------------

#[test]
fn dec_awm_pending_wrap_edge() {
    let mut p = Processor::new();
    let mut t = Terminal::new(5, 3, 100);
    // Fill last column exactly; cursor stays, wrap pending.
    feed(&mut p, &mut t, "12345");
    assert_eq!(t.cursor().point.col, 4);
    // A control sequence that moves the cursor cancels the pending wrap.
    feed(&mut p, &mut t, "\x1b[D"); // CUB 1
    feed(&mut p, &mut t, "X");
    assert_eq!(screen_line(&t, 0), "123X5");
    assert_eq!(t.cursor().point.line, Line(0));
}

#[test]
fn dec_origin_mode_with_scroll_region() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "\x1b[5;10r"); // region lines 5-10 (1-based)
    feed(&mut p, &mut t, "\x1b[?6h"); // DECOM
    feed(&mut p, &mut t, "\x1b[H"); // home = top of region
    assert_eq!(t.cursor().point.line, Line(4));
    feed(&mut p, &mut t, "\x1b[99;1H"); // clamped to region bottom
    assert_eq!(t.cursor().point.line, Line(9));
}

#[test]
fn dec_stbm_invalid_region_ignored() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "\x1b[10;5r"); // top > bottom: invalid
    assert_eq!(t.scroll_region().start, Line(0));
    assert_eq!(t.scroll_region().end, Line(23));
}

#[test]
fn insert_mode_boundary() {
    let mut p = Processor::new();
    let mut t = Terminal::new(5, 3, 100);
    feed(&mut p, &mut t, "abcd\x1b[4h"); // IRM on
    feed(&mut p, &mut t, "\x1b[1;1HXY");
    assert_eq!(screen_line(&t, 0), "XYabc");
    // Insert at the last column pushes content off the edge.
    feed(&mut p, &mut t, "\x1b[1;5HZ");
    assert_eq!(screen_line(&t, 0), "XYabZ");
    assert_consistent(&t);
}

#[test]
fn delete_chars_pulls_left() {
    let mut p = Processor::new();
    let mut t = Terminal::new(10, 3, 100);
    feed(&mut p, &mut t, "abcdefgh\x1b[1;3H\x1b[2P");
    assert_eq!(screen_line(&t, 0), "abefgh");
}

#[test]
fn insert_lines_within_region_only() {
    let mut p = Processor::new();
    let mut t = Terminal::new(20, 6, 100);
    feed(&mut p, &mut t, "l0\r\nl1\r\nl2\r\nl3\r\nl4\r\nl5");
    feed(&mut p, &mut t, "\x1b[2;4r"); // region lines 2-4 (1-based)
    feed(&mut p, &mut t, "\x1b[3;1H\x1b[L"); // IL at line 3 (1-based)
    assert_eq!(screen_line(&t, 0), "l0");
    assert_eq!(screen_line(&t, 1), "l1");
    assert_eq!(screen_line(&t, 2), "");
    assert_eq!(screen_line(&t, 3), "l2");
    assert_eq!(screen_line(&t, 5), "l5", "outside region untouched");
}

#[test]
fn erase_display_preserves_scrollback_except_mode_3() {
    let mut p = Processor::new();
    let mut t = Terminal::new(10, 3, 100);
    feed(&mut p, &mut t, "one\r\ntwo\r\nthree\r\nfour\r\nfive");
    assert!(t.grid().history_size() > 0);
    feed(&mut p, &mut t, "\x1b[2J");
    assert!(t.grid().history_size() > 0, "ED 2 keeps scrollback");
    feed(&mut p, &mut t, "\x1b[3J");
    assert_eq!(t.grid().history_size(), 0, "ED 3 clears scrollback");
}

#[test]
fn bce_erase_uses_current_bg() {
    let mut p = Processor::new();
    let mut t = Terminal::new(10, 3, 100);
    feed(&mut p, &mut t, "\x1b[41m\x1b[K"); // red bg, erase line
    let cell = t.grid().screen_line(Line(0)).cell(0);
    assert_eq!(cell.bg, koga_core::color::Color::Named(1));
}

#[test]
fn saved_cursor_restores_pen_and_origin() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "\x1b[1;31m\x1b[?6h\x1b7"); // bold red, DECOM, save
    feed(&mut p, &mut t, "\x1b[0m\x1b[?6l\x1b[5;5H"); // change everything
    feed(&mut p, &mut t, "\x1b8"); // restore
    assert!(t.cursor().pen.flags.contains(Flags::BOLD));
    assert_eq!(t.cursor().pen.fg, koga_core::color::Color::Named(1));
    assert!(t.modes.origin);
}

#[test]
fn dec_alternate_screen_resize_keeps_primary() {
    let mut p = Processor::new();
    let mut t = Terminal::new(20, 5, 100);
    feed(&mut p, &mut t, "primary-content");
    feed(&mut p, &mut t, "\x1b[?1049h");
    feed(&mut p, &mut t, "alt");
    t.resize(40, 10);
    feed(&mut p, &mut t, "\x1b[?1049l");
    assert!(screen_line(&t, 0).contains("primary-content"));
    assert_consistent(&t);
}

#[test]
fn tab_stops_clear_and_reset() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "\x1b[3g"); // clear all stops
    feed(&mut p, &mut t, "a\tb"); // no stops: tab goes to last column
    assert_eq!(t.cursor().point.col, 80 - 1 + 1 - 1);
    feed(&mut p, &mut t, "\x1bc"); // RIS resets stops
    let mut t2 = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t2, "a\tb");
    assert_eq!(t2.cursor().point.col, 9); // default stop at 8
}

#[test]
fn dec_special_graphics_line_drawing() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    // Draw a box with DEC special graphics.
    feed(
        &mut p,
        &mut t,
        "\x1b(0lqqqk\x1b(B\r\n\x1b(0x   x\x1b(B\r\n\x1b(0mqqqj\x1b(B",
    );
    assert_eq!(screen_line(&t, 0), "┌───┐");
    assert_eq!(screen_line(&t, 1), "│   │");
    assert_eq!(screen_line(&t, 2), "└───┘");
}

#[test]
fn soft_reset_decstr() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "keep-me\x1b[1m\x1b[?6h\x1b[!p");
    assert_eq!(screen_line(&t, 0), "keep-me");
    assert!(!t.modes.origin);
    assert!(!t.cursor().pen.flags.contains(Flags::BOLD));
}

#[test]
fn resize_reflow_preserves_logical_lines() {
    let mut p = Processor::new();
    let mut t = Terminal::new(10, 5, 100);
    feed(&mut p, &mut t, "aaaaaaaaaabbbbbbbbbb"); // wraps at 10
    t.resize(20, 5);
    assert_eq!(screen_line(&t, 0), "aaaaaaaaaabbbbbbbbbb");
    t.resize(5, 5);
    // Re-wrapped to 5 columns: 4 physical lines.
    assert_eq!(screen_line(&t, 0), "aaaaa");
    assert_eq!(screen_line(&t, 1), "aaaaa");
    assert_consistent(&t);
}

// -- responses -----------------------------------------------------------------

#[test]
fn da1_does_not_advertise_graphics() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "\x1b[c");
    let resp = String::from_utf8(t.take_response()).unwrap();
    assert!(
        !resp.contains(";4;"),
        "SIXEL must not be advertised: {resp}"
    );
}

#[test]
fn decrqm_unknown_mode_not_recognized() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "\x1b[?9999$p");
    assert_eq!(t.take_response(), b"\x1b[?9999;0$y");
}

#[test]
fn dsr_reports_actual_cursor() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "\x1b[7;13H\x1b[6n");
    assert_eq!(t.take_response(), b"\x1b[7;13R");
}

#[test]
fn kitty_graphics_apc_no_false_success() {
    // Implemented since Phase IV: a *valid* transmission stores the
    // image and produces no response; an *invalid* one (missing
    // dimensions for raw RGBA) gets an error, never a false success.
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "\x1b_Ga=T,f=100,t=d;AAAA\x1b\\Z");
    let resp = t.take_response();
    assert!(
        !resp.windows(2).any(|w| w == b"OK"),
        "never a false success: {:?}",
        String::from_utf8_lossy(&resp)
    );
    assert_eq!(screen_line(&t, 0), "Z");
}

#[test]
fn kitty_unsupported_medium_refused() {
    // File/shared-memory transmission must be refused, never read from
    // the host filesystem.
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "\x1b_Ga=T,f=32,t=f;AAAA\x1b\\");
    let resp = t.take_response();
    assert!(
        String::from_utf8_lossy(&resp).contains('E'),
        "expected error response, got {:?}",
        String::from_utf8_lossy(&resp)
    );
    assert_eq!(t.image_count(), 0);
}

// -- fuzz smoke ------------------------------------------------------------------

/// Deterministic xorshift PRNG (no external deps, reproducible).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn byte(&mut self) -> u8 {
        (self.next() & 0xff) as u8
    }
}

#[test]
fn fuzz_random_bytes_never_panic_and_keep_invariants() {
    let mut rng = Rng(0x1234_5678_9abc_def0);
    for round in 0..200 {
        let mut p = Processor::new();
        let mut t = Terminal::new(20, 5, 50);
        const INTERESTING: &[u8] = b"[]()?>=;$#\"' P@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~0123456789;:\x07\x18\x1a";
        for _ in 0..500 {
            // Bias towards escape-related bytes to exercise the parser.
            let byte = match rng.next() % 4 {
                0 => 0x1b,
                1 => INTERESTING[(rng.next() % INTERESTING.len() as u64) as usize],
                _ => rng.byte(),
            };
            p.feed(&[byte], &mut t);
        }
        // Drain any responses (must not grow without bound either).
        let _ = t.take_response();
        assert_consistent(&t);
        // Resize mid-stream must also keep invariants.
        t.resize(10 + (round % 30) as usize, 2 + (round % 8) as usize);
        assert_consistent(&t);
    }
}

#[test]
fn fuzz_structured_sequences_never_panic() {
    let mut rng = Rng(0xdead_beef_cafe_f00d);
    let finals = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~@`";
    for _ in 0..300 {
        let mut p = Processor::new();
        let mut t = Terminal::new(15, 4, 20);
        for _ in 0..50 {
            let mut seq = Vec::new();
            match rng.next() % 5 {
                0 => {
                    // Random CSI
                    seq.extend_from_slice(b"\x1b[");
                    if rng.next().is_multiple_of(2) {
                        seq.push(b'?');
                    }
                    for _ in 0..(rng.next() % 6) {
                        seq.push(b'0' + (rng.byte() % 10));
                        seq.push(if rng.next().is_multiple_of(2) {
                            b';'
                        } else {
                            b':'
                        });
                    }
                    seq.push(finals[(rng.next() % finals.len() as u64) as usize]);
                }
                1 => {
                    // Random OSC
                    seq.extend_from_slice(b"\x1b]");
                    for _ in 0..(rng.next() % 20) {
                        seq.push(rng.byte() | 0x20);
                    }
                    seq.push(0x07);
                }
                2 => {
                    // Random DCS
                    seq.extend_from_slice(b"\x1bP");
                    for _ in 0..(rng.next() % 20) {
                        seq.push(rng.byte() | 0x20);
                    }
                    seq.extend_from_slice(b"\x1b\\");
                }
                3 => {
                    // Random ESC
                    seq.push(0x1b);
                    seq.push(rng.byte() | 0x20);
                }
                _ => {
                    seq.push(rng.byte());
                }
            }
            p.feed(&seq, &mut t);
        }
        let _ = t.take_response();
        assert_consistent(&t);
    }
}

#[test]
fn response_buffer_is_bounded() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    // Flood the terminal with queries without reading responses.
    let mut flood = Vec::new();
    for _ in 0..100_000 {
        flood.extend_from_slice(b"\x1b[6n");
    }
    p.feed(&flood, &mut t);
    let resp = t.take_response();
    assert!(
        resp.len() <= 64 * 1024,
        "response buffer must be bounded, got {} bytes",
        resp.len()
    );
}

// -- P0 audit (Phase II): independent DEC mode verification ------------------

#[test]
fn p0_decom_and_decawm_independent_set_reset_query() {
    // DECOM = mode 6, DECAWM = mode 7 (VT510). Each must set, reset, and
    // report independently of the other.
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);

    // Defaults: DECOM reset, DECAWM set.
    assert!(!t.modes.origin);
    assert!(t.modes.autowrap);

    // Set DECOM only.
    feed(&mut p, &mut t, "\x1b[?6h");
    assert!(t.modes.origin);
    assert!(t.modes.autowrap, "DECAWM unaffected by DECOM set");

    // Reset DECOM only.
    feed(&mut p, &mut t, "\x1b[?6l");
    assert!(!t.modes.origin);
    assert!(t.modes.autowrap);

    // Reset DECAWM only.
    feed(&mut p, &mut t, "\x1b[?7l");
    assert!(!t.modes.autowrap);
    assert!(!t.modes.origin, "DECOM unaffected by DECAWM reset");

    // Query each independently via DECRQM.
    feed(&mut p, &mut t, "\x1b[?6$p");
    assert_eq!(t.take_response(), b"\x1b[?6;2$y", "DECOM reset");
    feed(&mut p, &mut t, "\x1b[?7$p");
    assert_eq!(t.take_response(), b"\x1b[?7;2$y", "DECAWM reset");

    feed(&mut p, &mut t, "\x1b[?6h\x1b[?7h");
    feed(&mut p, &mut t, "\x1b[?6$p");
    assert_eq!(t.take_response(), b"\x1b[?6;1$y", "DECOM set");
    feed(&mut p, &mut t, "\x1b[?7$p");
    assert_eq!(t.take_response(), b"\x1b[?7;1$y", "DECAWM set");
}

#[test]
fn p0_alt_screen_cursor_restoration() {
    // 1049: save cursor, switch, restore on leave. Cursor position and pen
    // must return exactly.
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(&mut p, &mut t, "\x1b[1;31m\x1b[10;20H"); // red pen, row 10 col 20
    feed(&mut p, &mut t, "\x1b[?1049h");
    assert_eq!(
        t.active_grid_kind(),
        koga_core::terminal::GridKind::Alternate
    );
    feed(&mut p, &mut t, "\x1b[1;1H\x1b[0m"); // move + reset pen on alt
    feed(&mut p, &mut t, "\x1b[?1049l");
    assert_eq!(t.active_grid_kind(), koga_core::terminal::GridKind::Primary);
    assert_eq!(t.cursor().point.line, Line(9), "cursor line restored");
    assert_eq!(t.cursor().point.col, 19, "cursor col restored");
    assert_eq!(
        t.cursor().pen.fg,
        koga_core::color::Color::Named(1),
        "pen restored"
    );
}

#[test]
fn p0_mode_1048_cursor_only_no_grid_switch() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    feed(
        &mut p,
        &mut t,
        "primary\x1b[5;5H\x1b[?1048h\x1b[1;1H\x1b[?1048l",
    );
    assert_eq!(t.active_grid_kind(), koga_core::terminal::GridKind::Primary);
    assert_eq!(t.cursor().point.line, Line(4));
    assert_eq!(t.cursor().point.col, 4);
    assert_eq!(screen_line(&t, 0), "primary");
}

// ---- Phase VII: SGR extended color dispatch (semicolon form) ----
//
// Regression: dispatch_sgr previously handed each semicolon-separated
// parameter to sgr() separately, so 38;5;196 applied no color and set
// BLINK from the "5", and 38;2;0;255;128 reset the pen via the "0".
// Found by screenshot diff vs kitty (text-only comparisons cannot see
// color bugs).

fn pen_after(p: &mut Processor, t: &mut Terminal, s: &str) -> koga_core::cursor::Pen {
    feed(p, t, s);
    t.cursor().pen
}

#[test]
fn sgr_38_5_semicolon_applies_indexed_fg() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let pen = pen_after(&mut p, &mut t, "\x1b[38;5;196mX");
    assert_eq!(pen.fg, koga_core::color::Color::Indexed(196));
    assert!(!pen.flags.contains(Flags::BLINK), "5 must not set blink");
    assert!(!pen.flags.contains(Flags::DIM));
}

#[test]
fn sgr_48_5_semicolon_applies_indexed_bg() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let pen = pen_after(&mut p, &mut t, "\x1b[48;5;21mX");
    assert_eq!(pen.bg, koga_core::color::Color::Indexed(21));
}

#[test]
fn sgr_38_2_semicolon_applies_truecolor_fg() {
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let pen = pen_after(&mut p, &mut t, "\x1b[38;2;0;255;128mX");
    assert_eq!(
        pen.fg,
        koga_core::color::Color::Spec(koga_core::color::Rgb::new(0, 255, 128))
    );
    // The "0" green component must not reset the pen.
    assert!(!pen.flags.contains(Flags::DIM));
    assert!(!pen.flags.contains(Flags::BOLD));
}

#[test]
fn sgr_extended_color_followed_by_more_params() {
    // 38;5;196;1 — extended color then bold in the same sequence.
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let pen = pen_after(&mut p, &mut t, "\x1b[38;5;196;1mX");
    assert_eq!(pen.fg, koga_core::color::Color::Indexed(196));
    assert!(pen.flags.contains(Flags::BOLD));
}

#[test]
fn sgr_colon_form_still_works() {
    // Colon subparameters keep their existing meaning.
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let pen = pen_after(&mut p, &mut t, "\x1b[4:3mX");
    assert_eq!(
        pen.underline_style(),
        koga_core::cell::UnderlineStyle::Curly
    );
    let pen = pen_after(&mut p, &mut t, "\x1b[0m\x1b[38:5:196mX");
    assert_eq!(pen.fg, koga_core::color::Color::Indexed(196));
}

#[test]
fn sgr_mixed_semicolon_and_colon() {
    // 1;4:3;31 — bold, curly underline, red fg in one sequence.
    let mut p = Processor::new();
    let mut t = Terminal::new(80, 24, 100);
    let pen = pen_after(&mut p, &mut t, "\x1b[1;4:3;31mX");
    assert!(pen.flags.contains(Flags::BOLD));
    assert_eq!(
        pen.underline_style(),
        koga_core::cell::UnderlineStyle::Curly
    );
    assert_eq!(pen.fg, koga_core::color::Color::Named(1));
}

#[test]
fn fragmented_tui_colors_preserve_attributes_and_bce() {
    use koga_core::{Color, Flags, Line, Rgb, Terminal};
    let mut t = Terminal::new(8, 3, 0);
    let mut p = koga_protocol::Processor::new();
    for byte in b"\x1b[48;2;20;58;86m\x1b[2J\x1b[38;2;250;220;100;4:3;58;5;200mX\x1b[38:2::12:34:56;49mY\x1b[0mZ" {
        p.feed(&[*byte], &mut t);
    }
    let row = t.grid().screen_line(Line(0));
    assert_eq!(row.cell(0).fg, Color::Spec(Rgb::new(250, 220, 100)));
    assert_eq!(row.cell(0).bg, Color::Spec(Rgb::new(20, 58, 86)));
    assert_eq!(row.cell(0).underline_color, Color::Indexed(200));
    assert!(!row.cell(0).flags.contains(Flags::DIM));
    assert_eq!(row.cell(1).fg, Color::Spec(Rgb::new(12, 34, 56)));
    assert_eq!(row.cell(1).bg, Color::Background);
    assert_eq!(row.cell(2).fg, Color::Foreground);
    assert_eq!(t.grid().screen_line(Line(2)).cell(7).bg, row.cell(0).bg);
}

#[test]
fn repeat_and_keyboard_negotiation_survive_chunk_boundaries() {
    let mut term = koga_core::Terminal::new(12, 2, 0);
    let mut p = koga_protocol::Processor::new();
    for byte in b"x\x1b[3b\x1b[>4;2m" {
        p.feed(&[*byte], &mut term);
    }
    assert_eq!(
        term.grid()
            .screen_line(koga_core::Line(0))
            .text()
            .trim_end(),
        "xxxx"
    );
    assert_eq!(p.modify_other_keys, 2);
    p.feed(b"\x1b[>4;0m", &mut term);
    assert_eq!(p.modify_other_keys, 0);
}

#[test]
fn canonical_backspace_echo_erases_input() {
    let mut t = koga_core::Terminal::new(8, 2, 0);
    let mut p = koga_protocol::Processor::new();
    for byte in b"abc\x08 \x08\x08 \x08\x08 \x08" {
        p.feed(&[*byte], &mut t);
    }
    assert_eq!(t.cursor().point.col, 0);
    assert!(t
        .grid()
        .screen_line(koga_core::Line(0))
        .text()
        .trim()
        .is_empty());
}
