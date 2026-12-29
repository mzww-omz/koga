//! # koga-protocol
//!
//! Byte stream → terminal semantics. Wraps the `vte` parser (bounded OSC
//! buffer via its default `no_std`/`arrayvec` configuration) and dispatches
//! to `koga_core::Terminal`.
//!
//! Split escape sequences and split UTF-8 across reads are handled by
//! `vte`; [`Processor::feed`] can be called with arbitrarily chunked input.

pub mod images;
pub mod performer;
pub mod registry;
pub mod sixel;

pub use performer::{AppEvent, DcsState, Performer};

/// Diagnostic event sink (Phase VII diagnostic mode). The app layer
/// implements this to collect opt-in diagnostic recordings; the protocol
/// layer emits compact, bounded sequence summaries. Recording is disabled
/// unless a sink is installed.
pub trait DiagSink {
    /// Record one diagnostic event. `kind` is a short category
    /// (e.g. "csi", "esc", "osc", "ctrl", "dcs"); `detail` is a compact
    /// summary that must not contain unbounded payloads.
    fn event(&mut self, kind: &str, detail: &str);
}

use koga_core::terminal::Terminal;

/// OSC payload bound: matches the parser's internal buffer so a
/// unterminated OSC cannot grow memory without limit.
pub const OSC_BUF_SIZE: usize = 256 * 1024;

/// Incremental protocol processor. Owns the parser state across feeds.
#[derive(Default)]
pub struct Processor {
    parser: vte::Parser<OSC_BUF_SIZE>,
    /// Extracts Kitty APC strings before they reach the parser.
    apc: images::ApcScanner,
    /// Chunked Kitty transfer state.
    kitty: images::KittyState,
    /// DCS accumulation (persists across feeds for split strings).
    dcs: DcsState,
    last_char: Option<char>,
    pub modify_other_keys: u8,
}

impl Processor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed a chunk of PTY output. Returns app-level events produced by
    /// this chunk (clipboard requests, notifications).
    ///
    /// Kitty graphics APC strings are extracted by the scanner and
    /// applied in order: each clean segment is parsed first, then the
    /// APC that followed it, so image placements anchor to the cursor
    /// position at the right point in the stream.
    pub fn feed(&mut self, bytes: &[u8], term: &mut Terminal) -> Vec<AppEvent> {
        self.feed_impl(bytes, term, None)
    }

    /// Feed a chunk with a diagnostic sink installed (Phase VII
    /// diagnostic mode). The sink receives compact parser-event
    /// summaries for this chunk.
    pub fn feed_diag(
        &mut self,
        bytes: &[u8],
        term: &mut Terminal,
        diag: &mut dyn DiagSink,
    ) -> Vec<AppEvent> {
        self.feed_impl(bytes, term, Some(diag))
    }

    fn feed_impl(
        &mut self,
        bytes: &[u8],
        term: &mut Terminal,
        mut diag: Option<&mut (dyn DiagSink + '_)>,
    ) -> Vec<AppEvent> {
        let mut events = Vec::new();
        for (clean, apc) in self.apc.scan(bytes) {
            // Fresh reborrow of the sink for each segment so the
            // performer's lifetime stays per-iteration.
            let seg_diag: Option<&mut (dyn DiagSink + '_)> = match diag {
                Some(ref mut d) => Some(&mut **d),
                None => None,
            };
            if !clean.is_empty() {
                let mut performer = Performer::new(term, &mut events, &mut self.dcs, seg_diag);
                performer.last_char = self.last_char;
                performer.modify_other_keys = self.modify_other_keys;
                self.parser.advance(&mut performer, &clean);
                self.last_char = performer.last_char;
                self.modify_other_keys = performer.modify_other_keys;
            }
            if let Some(payload) = apc {
                if let Some(ref mut d) = diag {
                    d.event("apc", &format!("kitty-graphics {} bytes", payload.len()));
                }
                self.kitty.handle(term, &payload);
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use koga_core::grid::Line;

    fn feed_str(p: &mut Processor, t: &mut Terminal, s: &str) -> Vec<AppEvent> {
        p.feed(s.as_bytes(), t)
    }

    #[test]
    fn plain_text_prints() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "hello");
        assert_eq!(t.grid().screen_line(Line(0)).text().trim_end(), "hello");
    }

    #[test]
    fn split_escape_sequence_across_feeds() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        // "CSI 31 m" split at every possible byte boundary.
        let seq = b"\x1b[31mred";
        for chunk in seq.chunks(1) {
            p.feed(chunk, &mut t);
        }
        assert_eq!(t.grid().screen_line(Line(0)).text().trim_end(), "red");
        assert_eq!(
            t.grid().screen_line(Line(0)).cell(0).fg,
            koga_core::color::Color::Named(1)
        );
    }

    #[test]
    fn split_utf8_across_feeds() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        let bytes = "世".as_bytes();
        for chunk in bytes.chunks(1) {
            p.feed(chunk, &mut t);
        }
        assert_eq!(t.grid().screen_line(Line(0)).text().trim_end(), "世");
    }

    #[test]
    fn csi_cursor_and_erase() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "abc\x1b[2DXY");
        // Cursor at col 3 moves back 2 to col 1; XY overwrites "bc".
        assert_eq!(t.grid().screen_line(Line(0)).text().trim_end(), "aXY");
        feed_str(&mut p, &mut t, "\x1b[2J");
        assert_eq!(t.grid().screen_line(Line(0)).text().trim_end(), "");
    }

    #[test]
    fn osc_title() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b]2;my title\x07");
        assert_eq!(t.title, "my title");
        // ST-terminated form.
        feed_str(&mut p, &mut t, "\x1b]2;second\x1b\\");
        assert_eq!(t.title, "second");
    }

    #[test]
    fn osc8_hyperlink() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(
            &mut p,
            &mut t,
            "\x1b]8;;https://ex.com\x1b\\link\x1b]8;;\x1b\\",
        );
        let row = t.grid().screen_line(Line(0));
        let id = row.link_at(0).expect("hyperlink on cell");
        assert_eq!(t.hyperlink_uri(id), Some("https://ex.com"));
    }

    #[test]
    fn da1_response() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b[c");
        let resp = t.take_response();
        assert!(resp.starts_with(b"\x1b[?62;"), "DA1: {resp:?}");
    }

    #[test]
    fn da2_response() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b[>c");
        assert_eq!(t.take_response(), b"\x1b[>1;0;0c");
    }

    #[test]
    fn dsr_cursor_position() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b[5;10H\x1b[6n");
        assert_eq!(t.take_response(), b"\x1b[5;10R");
    }

    #[test]
    fn decdsr_cursor_position() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b[5;10H\x1b[?6n");
        assert_eq!(t.take_response(), b"\x1b[?5;10R");
        feed_str(&mut p, &mut t, "\x1b[5;20r\x1b[?6h\x1b[3;4H\x1b[6n\x1b[?6n");
        assert_eq!(t.take_response(), b"\x1b[3;4R\x1b[?3;4R");
    }

    #[test]
    fn dec_private_modes() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b[?6h"); // DECOM set
        assert!(t.modes.origin);
        feed_str(&mut p, &mut t, "\x1b[?6l");
        assert!(!t.modes.origin);
        // DECRQM query.
        feed_str(&mut p, &mut t, "\x1b[?6$p");
        assert_eq!(t.take_response(), b"\x1b[?6;2$y");

        feed_str(&mut p, &mut t, "\x1b[?1047h\x1b[?1048$p\x1b[?1049$p");
        assert_eq!(t.take_response(), b"\x1b[?1048;2$y\x1b[?1049;2$y");
        feed_str(&mut p, &mut t, "\x1b[?1048h\x1b[?1048$p");
        assert_eq!(t.take_response(), b"\x1b[?1048;1$y");
        feed_str(&mut p, &mut t, "\x1b[?1049h\x1b[?1049$p");
        assert_eq!(t.take_response(), b"\x1b[?1049;1$y");
    }

    #[test]
    fn declrmm_is_not_advertised_as_recognized() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b[?69h\x1b[?69$p");
        assert_eq!(t.take_response(), b"\x1b[?69;0$y");
        assert!(!t.modes.lr_margin);
    }

    #[test]
    fn unknown_sequences_are_ignored() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        // Unknown CSI, OSC, DCS, APC, PM, SOS — none may panic or kill state.
        feed_str(
            &mut p,
            &mut t,
            "\x1b[999z\x1b]999;junk\x07\x1bP999q\x1b\\\x1b_JUNK\x1b\\\x1b^PM\x1b\\\x1bXSOS\x1b\\ok",
        );
        assert_eq!(t.grid().screen_line(Line(0)).text().trim_end(), "ok");
    }

    #[test]
    fn cancelled_sequence_recovers() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        // CAN (0x18) cancels the CSI; following text prints normally.
        feed_str(&mut p, &mut t, "\x1b[31\x18X");
        assert_eq!(t.grid().screen_line(Line(0)).text().trim_end(), "X");
    }

    #[test]
    fn extremely_long_sequence_is_bounded() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        // 1MB unterminated OSC must not grow memory without bound and must
        // not disturb subsequent output.
        let mut junk = b"\x1b]52;c;".to_vec();
        junk.extend_from_slice(&vec![b'a'; 1024 * 1024]);
        junk.extend_from_slice(b"\x07done");
        p.feed(&junk, &mut t);
        assert_eq!(t.grid().screen_line(Line(0)).text().trim_end(), "done");
    }

    #[test]
    fn osc52_clipboard_write_event() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        let events = feed_str(&mut p, &mut t, "\x1b]52;c;aGVsbG8=\x07");
        assert_eq!(
            events,
            vec![AppEvent::ClipboardWrite {
                selection: "c".to_string(),
                data: b"hello".to_vec(),
            }]
        );
    }

    #[test]
    fn osc52_clipboard_read_is_a_request_not_a_response() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        let events = feed_str(&mut p, &mut t, "\x1b]52;c;?\x07");
        assert_eq!(
            events,
            vec![AppEvent::ClipboardRead {
                selection: "c".to_string()
            }]
        );
        // No data is ever written to the PTY without app permission.
        assert!(t.take_response().is_empty());
    }

    #[test]
    fn sgr_colon_subparameters() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b[4:3mc");
        assert_eq!(
            t.grid().screen_line(Line(0)).cell(0).flags.underline(),
            koga_core::cell::UnderlineStyle::Curly
        );
        feed_str(&mut p, &mut t, "\x1b[38:2:10:20:30md");
        assert_eq!(
            t.grid().screen_line(Line(0)).cell(1).fg,
            koga_core::color::Color::Spec(koga_core::color::Rgb::new(10, 20, 30))
        );
    }

    #[test]
    fn dec_special_graphics_via_escape() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        // Designate G0 as DEC special graphics, then draw.
        feed_str(&mut p, &mut t, "\x1b(0lqqk\x1b(B");
        assert_eq!(t.grid().screen_line(Line(0)).text().trim_end(), "┌──┐");
    }

    #[test]
    fn decaln_fills_e() {
        let mut p = Processor::new();
        let mut t = Terminal::new(10, 3, 100);
        feed_str(&mut p, &mut t, "\x1b#8");
        assert_eq!(t.grid().screen_line(Line(0)).text(), "EEEEEEEEEE");
    }

    #[test]
    fn rep_repeats_last_char() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "ab\x1b[3b");
        assert_eq!(t.grid().screen_line(Line(0)).text().trim_end(), "abbbb");
    }

    #[test]
    fn kitty_keyboard_query_advertises_no_features() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b[?u");
        assert_eq!(t.take_response(), b"\x1b[?0u");
    }

    #[test]
    fn xtgettcap_known_and_unknown() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        // "Co" hex-encoded = 436f
        feed_str(&mut p, &mut t, "\x1bP+q436f\x1b\\");
        let resp = String::from_utf8(t.take_response()).unwrap();
        assert!(resp.contains("436f="), "XTGETTCAP response: {resp}");
    }
}
