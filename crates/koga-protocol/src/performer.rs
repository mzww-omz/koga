//! `vte::Perform` implementation translating escape sequences into
//! `koga_core::Terminal` operations.
//!
//! Security properties:
//! - Sequences with too many parameters/intermediates arrive with
//!   `ignore = true` and are dropped (vte bounds: 32 params, 2 intermediates).
//! - OSC payloads are bounded by the parser's fixed buffer (256 KiB).
//! - DCS payloads are bounded by `MAX_DCS_LEN` before processing.
//! - Unknown sequences are ignored, never fatal.
//! - Query responses never claim unimplemented features.

use koga_core::charset::Charset;
use koga_core::color::parse_color_spec;
use koga_core::cursor::CursorStyle;
use koga_core::row::LineMarker;
use koga_core::terminal::Terminal;
use vte::{Params, Perform};

/// Events that the terminal core cannot handle itself; the app layer
/// decides policy (clipboard permissions, notifications, ...).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppEvent {
    /// OSC 52 clipboard write request (base64 already decoded).
    ClipboardWrite { selection: String, data: Vec<u8> },
    /// OSC 52 clipboard read request (`?`). Default policy: deny.
    ClipboardRead { selection: String },
    /// OSC 9 / OSC 777 notification.
    Notify { body: String },
}

/// Max bytes accepted for one DCS string before it is dropped.
const MAX_DCS_LEN: usize = 4 * 1024 * 1024;

/// DCS handler selected by `hook`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DcsHandler {
    /// Ignore payload (unsupported feature).
    #[default]
    Ignore,
    /// SIXEL graphics: payload decoded at unhook.
    Sixel,
    /// DECRQSS: payload is the requested sequence.
    DecRqss,
    /// XTGETTCAP: payload is hex-encoded capability names.
    XtGetTcapt,
}

/// Persistent DCS accumulation state. Lives in `Processor` (not the
/// per-feed `Performer`) so DCS strings split across reads — SIXEL
/// images, DECRQSS — accumulate correctly.
#[derive(Default)]
pub struct DcsState {
    pub handler: DcsHandler,
    pub buf: Vec<u8>,
    /// Set when the buffer hit its cap (payload dropped at unhook).
    pub overflow: bool,
}

/// Stateful performer. Created per `feed` call; persistent parser state
/// lives in the `vte::Parser` and `DcsState` owned by `Processor`.
pub struct Performer<'a, 'b> {
    pub term: &'a mut Terminal,
    pub events: &'a mut Vec<AppEvent>,
    dcs: &'a mut DcsState,
    /// Optional diagnostic sink (Phase VII diagnostic mode). Separate
    /// lifetime: the sink borrow may outlive the per-chunk borrows.
    diag: Option<&'b mut (dyn crate::DiagSink + 'b)>,
    /// Last printed character, for REP (CSI b).
    last_char: Option<char>,
    /// modifyOtherKeys mode (xterm), accepted but limited.
    pub modify_other_keys: u8,
    /// Kitty keyboard flags (accepted; only flag 0 advertised).
    pub kitty_keyboard_flags: u16,
}

impl<'a, 'b> Performer<'a, 'b> {
    pub fn new(
        term: &'a mut Terminal,
        events: &'a mut Vec<AppEvent>,
        dcs: &'a mut DcsState,
        diag: Option<&'b mut (dyn crate::DiagSink + 'b)>,
    ) -> Self {
        Performer {
            term,
            events,
            dcs,
            diag,
            last_char: None,
            modify_other_keys: 0,
            kitty_keyboard_flags: 0,
        }
    }

    /// Emit a diagnostic event if a sink is installed.
    fn diag(&mut self, kind: &str, detail: &str) {
        if let Some(d) = self.diag.as_mut() {
            d.event(kind, detail);
        }
    }

    /// Compact parameter summary for diagnostics (bounded length).
    fn diag_params(params: &Params) -> String {
        let mut out = String::new();
        for sub in params.iter().take(8) {
            if !out.is_empty() {
                out.push(';');
            }
            for (i, p) in sub.iter().take(4).enumerate() {
                if i > 0 {
                    out.push(':');
                }
                out.push_str(&p.to_string());
            }
        }
        if out.len() > 64 {
            out.truncate(64);
        }
        out
    }

    /// First subparameter of the idx-th parameter, if present.
    fn param(params: &Params, idx: usize) -> Option<u16> {
        params.iter().nth(idx).and_then(|sub| sub.first().copied())
    }

    /// Parameter with default applied when missing *or zero* (the common
    /// CSI convention for movement/erase sequences).
    fn param_or(params: &Params, idx: usize, default: u16) -> u16 {
        match Self::param(params, idx) {
            Some(0) | None => default,
            Some(v) => v,
        }
    }

    // -- OSC -----------------------------------------------------------------

    fn handle_osc(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        if params.is_empty() {
            return;
        }
        let cmd = String::from_utf8_lossy(params[0]).to_string();
        let arg = |i: usize| -> String {
            params
                .get(i)
                .map(|p| String::from_utf8_lossy(p).to_string())
                .unwrap_or_default()
        };
        match cmd.as_str() {
            "1337" => {
                // iTerm2 inline images. vte splits OSC params at ';',
                // so rejoin everything after the command.
                let joined = params[1..]
                    .iter()
                    .map(|p| String::from_utf8_lossy(p).into_owned())
                    .collect::<Vec<_>>()
                    .join(";");
                if let Some(f) = crate::images::parse_iterm2(&joined) {
                    f.handle(self.term);
                }
            }
            "0" => {
                let s = arg(1);
                self.term.set_icon_name(&s);
                self.term.set_title(&s);
            }
            "1" => self.term.set_icon_name(&arg(1)),
            "2" => self.term.set_title(&arg(1)),
            "4" => self.osc4(params),
            "7" => {
                // OSC 7: file://host/path — record the path as cwd.
                let uri = arg(1);
                if let Some(path) = uri.strip_prefix("file://") {
                    let path = match path.find('/') {
                        Some(i) => &path[i..],
                        None => "",
                    };
                    self.term.set_cwd(path);
                }
            }
            "8" => {
                // OSC 8 ; params ; URI
                let uri = arg(2);
                self.term.set_hyperlink(&uri);
            }
            "9" => {
                self.events.push(AppEvent::Notify { body: arg(1) });
            }
            "10" | "11" | "12" => {
                let which: u8 = cmd.parse().unwrap_or(0);
                let spec = arg(1);
                if spec == "?" {
                    if let Some(resp) = self.term.color_query_response(which, None) {
                        let out = format!("\x1b]{which};{resp}\x1b\\");
                        self.term.queue_response(out.as_bytes());
                    }
                } else {
                    let color = parse_color_spec(&spec);
                    self.term.set_special_color(which, color);
                }
            }
            "52" => self.osc52(params),
            "104" => {
                // Reset palette color(s); empty arg resets all.
                let a = arg(1);
                if a.is_empty() {
                    for i in 0..16 {
                        self.term.set_palette_color(i, None);
                    }
                } else if let Ok(i) = a.parse::<usize>() {
                    self.term.set_palette_color(i, None);
                }
            }
            "110" => self.term.set_special_color(10, None),
            "111" => self.term.set_special_color(11, None),
            "112" => self.term.set_special_color(12, None),
            "133" | "633" => {
                // Shell integration markers (FinalTerm / VS Code specs).
                let marker = match arg(1).as_str() {
                    "A" => Some(LineMarker::PromptStart),
                    "B" => Some(LineMarker::CommandStart),
                    "C" => Some(LineMarker::CommandExecuted),
                    "D" => Some(LineMarker::CommandFinished),
                    _ => None,
                };
                if let Some(m) = marker {
                    self.term.set_line_marker(m);
                }
            }
            "777" => {
                self.events.push(AppEvent::Notify { body: arg(1) });
            }
            _ => {} // unknown OSC: safely ignored
        }
    }

    fn osc4(&mut self, params: &[&[u8]]) {
        // OSC 4 ; idx ; spec [; idx ; spec ...]
        let mut i = 1;
        while i + 1 < params.len() {
            let idx: usize = match String::from_utf8_lossy(params[i]).parse() {
                Ok(v) => v,
                Err(_) => break,
            };
            let spec = String::from_utf8_lossy(params[i + 1]).to_string();
            if spec == "?" {
                if let Some(resp) = self.term.color_query_response(4, Some(idx)) {
                    let out = format!("\x1b]4;{idx};{resp}\x1b\\");
                    self.term.queue_response(out.as_bytes());
                }
            } else {
                let color = parse_color_spec(&spec);
                self.term.set_palette_color(idx, color);
            }
            i += 2;
        }
    }

    fn osc52(&mut self, params: &[&[u8]]) {
        // OSC 52 ; selection ; base64-data
        if params.len() < 3 {
            return;
        }
        let selection = String::from_utf8_lossy(params[1]).to_string();
        let data = params[2];
        if data == b"?" {
            // Read request: the app applies permission policy (default deny).
            self.events.push(AppEvent::ClipboardRead { selection });
            return;
        }
        if let Some(decoded) = base64_decode(data) {
            self.events.push(AppEvent::ClipboardWrite {
                selection,
                data: decoded,
            });
        }
    }

    // -- DCS -----------------------------------------------------------------

    fn handle_dcs_hook(&mut self, intermediates: &[u8], action: char) {
        self.dcs.buf.clear();
        self.dcs.overflow = false;
        self.dcs.handler = match (intermediates, action) {
            (b"$", 'q') => DcsHandler::DecRqss,
            (b"+", 'q') => DcsHandler::XtGetTcapt,
            // DCS p1;p2;p3 q with no intermediates is SIXEL.
            ([], 'q') => DcsHandler::Sixel,
            _ => DcsHandler::Ignore,
        };
    }

    fn handle_dcs_unhook(&mut self) {
        let buf = std::mem::take(&mut self.dcs.buf);
        let overflow = self.dcs.overflow;
        self.dcs.overflow = false;
        match self.dcs.handler {
            DcsHandler::Ignore => {}
            DcsHandler::Sixel => {
                if !overflow {
                    self.sixel(&buf);
                }
            }
            DcsHandler::DecRqss => self.dec_rqss(&buf),
            DcsHandler::XtGetTcapt => self.xt_get_tcap(&buf),
        }
        self.dcs.handler = DcsHandler::Ignore;
    }

    /// SIXEL: decode the payload and place the image at the cursor.
    /// Failures (malformed/oversized) are dropped silently — SIXEL has
    /// no error response mechanism.
    fn sixel(&mut self, buf: &[u8]) {
        use crate::images::store_and_place;
        use koga_core::image::ImageSize;
        let Ok(img) = crate::sixel::SixelDecoder::decode(buf) else {
            return;
        };
        let col = self.term.cursor().point.col;
        store_and_place(
            self.term,
            crate::images::DecodedImage {
                width: img.width,
                height: img.height,
                rgba: img.rgba,
                col,
                size: ImageSize::Pixels {
                    w: img.width,
                    h: img.height,
                },
                z: 0,
                place: true,
            },
        );
        // v1 cursor policy: leave the cursor unchanged (cell metrics are
        // not known to the protocol layer). Documented in LIMITATIONS.md.
    }

    /// DECRQSS: respond `DCS 1 $ r <seq> ST` for recognized requests,
    /// `DCS 0 $ r <seq> ST` (invalid) otherwise. Never claim support for
    /// sequences we do not implement, and never report state we do not
    /// actually hold (a false "valid" response is worse than invalid).
    fn dec_rqss(&mut self, req: &[u8]) {
        let req_str = String::from_utf8_lossy(req).to_string();
        let response = match req_str.as_str() {
            // DECSTBM query: report current scroll region.
            "r" => {
                let region = self.term.scroll_region();
                let top = region.start.0 + 1;
                let bottom = region.end.0 + 1;
                format!("\x1bP1$r{top};{bottom}r\x1b\\")
            }
            // SGR state: report the actual current pen rendition.
            "m" => format!("\x1bP1$r{}m\x1b\\", self.term.sgr_state_string()),
            // DECSCUSR query: report current cursor style.
            " q" => match self.term.decscusr_number() {
                Some(n) => format!("\x1bP1$r{n} q\x1b\\"),
                None => "\x1bP0$r q\x1b\\".to_string(),
            },
            // DECSCA query: report current protection state.
            "\" q" => {
                let v = if self.term.protection() { 1 } else { 0 };
                format!("\x1bP1$r{v}\" q\x1b\\")
            }
            _ => format!("\x1bP0$r{req_str}\x1b\\"),
        };
        self.term.queue_response(response.as_bytes());
    }

    /// XTGETTCAP: respond for known capabilities only.
    fn xt_get_tcap(&mut self, req: &[u8]) {
        let hex = String::from_utf8_lossy(req).to_string();
        let bytes = match hex_to_bytes(&hex) {
            Some(b) => b,
            None => {
                self.term.queue_response(b"\x1bP0+r\x1b\\");
                return;
            }
        };
        let cap = String::from_utf8_lossy(&bytes).to_string();
        let value = match cap.as_str() {
            "Co" | "colors" => Some("256".to_string()),
            "TN" => Some("koga".to_string()),
            "RGB" => Some("8".to_string()),
            "Tc" => Some("4".to_string()),
            "XT" => Some("1".to_string()),
            _ => None,
        };
        let mut response = String::from("\x1bP1+r");
        response.push_str(&hex);
        response.push('=');
        if let Some(v) = value {
            response.push_str(&str_to_hex(&v));
        }
        response.push_str("\x1b\\");
        self.term.queue_response(response.as_bytes());
    }

    // -- CSI private markers ---------------------------------------------------

    /// Handle CSI sequences whose first intermediate is a private marker
    /// (`?`, `>`, `=`, `<`). `rest` holds any further intermediates
    /// (e.g. `$` for DECRQM).
    fn csi_private(&mut self, params: &Params, action: char, marker: u8, rest: &[u8]) {
        match (marker, rest, action) {
            (b'?', [], 'h') => {
                for p in params.iter() {
                    if let Some(mode) = p.first() {
                        self.term.set_mode_dec(*mode, true);
                    }
                }
            }
            (b'?', [], 'l') => {
                for p in params.iter() {
                    if let Some(mode) = p.first() {
                        self.term.set_mode_dec(*mode, false);
                    }
                }
            }
            (b'?', b"$", 'p') => {
                // DECRQM: request DEC private mode state.
                if let Some(mode) = Self::param(params, 0) {
                    self.term.report_mode(mode, true);
                }
            }
            (b'?', [], 'c') => self.term.send_da1(),
            (b'?', [], 'n') => {
                // DECDSR
                if let Some(mode) = Self::param(params, 0) {
                    self.term.send_dsr(mode as usize);
                }
            }
            (b'?', [], 'J') => {
                // DECSED: selective erase display.
                let mode = Self::param_or(params, 0, 0) as usize;
                self.term.erase_display_selective(mode);
            }
            (b'?', [], 'K') => {
                // DECSEL: selective erase line.
                let mode = Self::param_or(params, 0, 0) as usize;
                self.term.erase_line_selective(mode);
            }
            (b'>', [], 'c') => self.term.send_da2(0),
            (b'>', [], 'q') => {
                // XTVERSION: query terminal name and version.
                // xterm: `DCS > | XTerm(390) ST`; kitty: `kitty(0.32.2)`.
                if Self::param_or(params, 0, 0) == 0 {
                    let resp = format!(
                        "\x1bP>|koga({})\x1b\\",
                        env!("CARGO_PKG_VERSION")
                    );
                    self.term.queue_response(resp.as_bytes());
                }
            }
            (b'>', [], 'm') => {
                // modifyOtherKeys: accept and store (input side is app-layer).
                self.modify_other_keys = Self::param_or(params, 0, 0) as u8;
            }
            (b'>', [], 'u') => {
                // Kitty keyboard push: accept flags, advertise none.
                self.kitty_keyboard_flags = Self::param_or(params, 0, 0);
            }
            (b'=', [], 'c') => {
                // DA3: not implemented — do not respond (see registry).
            }
            (b'=', [], 'u') => {
                // Kitty keyboard pop/set: accept.
            }
            (b'?', [], 'u') => {
                // Kitty keyboard query: respond with flags 0 (no features
                // implemented yet — honest capability advertisement).
                self.term.queue_response(b"\x1b[?0u");
            }
            _ => {}
        }
    }

    // -- SGR ---------------------------------------------------------------------

    fn dispatch_sgr(&mut self, params: &Params) {
        // vte yields one slice per semicolon-separated parameter, with
        // colon subparameters inside a slice. Extended colors in the
        // semicolon form span MULTIPLE slices (38;5;196 is three
        // slices), so single-element slices must be reassembled into
        // one run and handed to sgr() together — its extended-color
        // parsing looks ahead within the slice. (Previously each slice
        // was dispatched separately, so 38;5;196 set the BLINK flag
        // from the "5" and applied no color, and 38;2;r;g;b reset the
        // pen via the "0" component — found by screenshot diff.)
        let slices: Vec<&[u16]> = params.iter().collect();
        if slices.is_empty() {
            // Empty SGR (CSI m) means reset.
            self.term.sgr(&[0]);
            return;
        }
        let mut i = 0;
        while i < slices.len() {
            let sub = slices[i];
            if sub.is_empty() {
                self.term.sgr(&[0]);
                i += 1;
                continue;
            }
            if sub.len() > 1 {
                // Colon form: one logical parameter with subparams.
                self.term.sgr_subparam(sub[0], &sub[1..]);
                i += 1;
                continue;
            }
            // Semicolon form: gather the run of single-element slices
            // (up to the next colon-form or empty slice) and dispatch
            // it as one parameter list.
            let start = i;
            while i < slices.len() && slices[i].len() == 1 {
                i += 1;
            }
            let flat: Vec<u16> = slices[start..i].iter().map(|sl| sl[0]).collect();
            self.term.sgr(&flat);
        }
    }

    fn designate(&mut self, slot: usize, final_byte: u8) {
        let charset = match final_byte {
            b'0' => Some(Charset::DecSpecialGraphics),
            b'A' => Some(Charset::Uk),
            b'B' => Some(Charset::Ascii),
            b'4' => Some(Charset::DecSupplemental),
            _ => None,
        };
        if let Some(cs) = charset {
            self.term.charsets.designate(slot, cs);
        }
    }
}

impl Perform for Performer<'_, '_> {
    fn print(&mut self, c: char) {
        self.last_char = Some(c);
        self.term.print(c);
    }

    fn execute(&mut self, byte: u8) {
        self.diag("ctrl", &format!("0x{byte:02x}"));
        if self.dcs.handler == DcsHandler::Sixel {
            // Controls inside SIXEL data (some encoders emit CR/LF)
            // must not move the cursor or ring the bell.
            return;
        }
        match byte {
            0x07 => self.term.bell(),                 // BEL
            0x08 => self.term.backspace(),            // BS
            0x09 => self.term.tab(),                  // HT
            0x0A..=0x0C => self.term.linefeed(),      // LF/VT/FF
            0x0D => self.term.carriage_return(),      // CR
            0x0E => self.term.charsets.lock_shift(1), // SO -> G1
            0x0F => self.term.charsets.lock_shift(0), // SI -> G0
            // 8-bit C1 controls (0x80..=0x9F) are NOT executed: in UTF-8
            // mode these bytes are continuation bytes, and mature
            // terminals (kitty drops them, xterm renders a placeholder)
            // never execute them as controls. Executing them made any
            // binary/latin-1 output jump the cursor or scroll the screen.
            // (Phase VII defect, verified by DSR probe against kitty and
            // xterm.) 7-bit equivalents (ESC D, ESC M, ...) still work.
            0x80..=0x9F => {}
            _ => {} // CAN/SUB handled by parser; rest ignored
        }
    }

    fn hook(&mut self, _params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if ignore {
            self.dcs.handler = DcsHandler::Ignore;
            return;
        }
        self.handle_dcs_hook(intermediates, action);
    }

    fn put(&mut self, byte: u8) {
        if self.dcs.buf.len() < MAX_DCS_LEN {
            self.dcs.buf.push(byte);
        } else {
            self.dcs.overflow = true;
        }
    }

    fn unhook(&mut self) {
        self.handle_dcs_unhook();
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], bell_terminated: bool) {
        // Record only the OSC command number, never the payload (which
        // may contain titles, paths, or clipboard data).
        let cmd = params
            .first()
            .map(|p| String::from_utf8_lossy(p).to_string())
            .unwrap_or_default();
        self.diag("osc", &format!("{}{}", cmd, if bell_terminated { " BEL" } else { " ST" }));
        self.handle_osc(params, bell_terminated);
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        let inter: String = intermediates.iter().map(|b| *b as char).collect();
        self.diag(
            "csi",
            &format!("{}{}{} {}{}", if ignore { "!" } else { "" }, Self::diag_params(params), inter, action, ""),
        );
        if ignore {
            return; // too many params/intermediates: drop safely
        }
        // Private markers (<=>?) arrive as the first intermediate byte;
        // further intermediates (e.g. $ for DECRQM) follow it.
        if let Some(&marker) = intermediates.first() {
            if matches!(marker, b'?' | b'>' | b'=' | b'<') {
                self.csi_private(params, action, marker, &intermediates[1..]);
                return;
            }
        }

        match (intermediates, action) {
            ([], 'A') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.move_up(n);
            }
            ([], 'B') | ([], 'e') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.move_down(n);
            }
            ([], 'C') | ([], 'a') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.move_forward(n);
            }
            ([], 'D') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.move_back(n);
            }
            ([], 'E') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.move_down_and_cr(n);
            }
            ([], 'F') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.move_up_and_cr(n);
            }
            ([], 'G') | ([], '`') => {
                let col = Self::param_or(params, 0, 1) as usize;
                self.term.goto_col(col.saturating_sub(1));
            }
            ([], 'H') | ([], 'f') => {
                let row = Self::param_or(params, 0, 1) as usize;
                let col = Self::param_or(params, 1, 1) as usize;
                self.term.goto(row.saturating_sub(1), col.saturating_sub(1));
            }
            ([], 'I') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.tab_forward(n);
            }
            ([], 'J') => {
                let mode = Self::param_or(params, 0, 0) as usize;
                self.term.erase_display(mode);
            }
            ([], 'K') => {
                let mode = Self::param_or(params, 0, 0) as usize;
                self.term.erase_line(mode);
            }
            ([], 'L') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.insert_lines(n);
            }
            ([], 'M') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.delete_lines(n);
            }
            ([], 'P') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.delete_chars(n);
            }
            ([], 'S') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.scroll_up(n);
            }
            ([], 'T') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.scroll_down(n);
            }
            ([], 'X') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.erase_chars(n);
            }
            ([], 'Z') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.tab_back(n);
            }
            ([], 'b') => {
                // REP: repeat the preceding character.
                let n = Self::param_or(params, 0, 1) as usize;
                if let Some(c) = self.last_char {
                    for _ in 0..n.min(65535) {
                        self.term.print(c);
                    }
                }
            }
            ([], 'c') => self.term.send_da1(),
            ([], 'd') => {
                let row = Self::param_or(params, 0, 1) as usize;
                self.term.goto_line(row.saturating_sub(1));
            }
            ([], 'g') => {
                let mode = Self::param_or(params, 0, 0) as usize;
                self.term.clear_tabstop(mode == 3);
            }
            ([], 'h') => {
                for p in params.iter() {
                    if let Some(mode) = p.first() {
                        self.term.set_mode_ansi(*mode, true);
                    }
                }
            }
            ([], 'l') => {
                for p in params.iter() {
                    if let Some(mode) = p.first() {
                        self.term.set_mode_ansi(*mode, false);
                    }
                }
            }
            ([], 'm') => self.dispatch_sgr(params),
            ([], 'n') => {
                let mode = Self::param_or(params, 0, 0) as usize;
                self.term.send_dsr(mode);
            }
            ([], 'r') => {
                let top = Self::param_or(params, 0, 1) as usize;
                let bottom = Self::param_or(params, 1, self.term.rows() as u16) as usize;
                self.term
                    .set_scroll_region(top.saturating_sub(1), bottom.saturating_sub(1));
            }
            ([], 's') => self.term.save_cursor(), // ANSI.SYS convention
            ([], 'u') => self.term.restore_cursor(),
            ([], 't') => {
                // Window manipulation: report text area size in cells
                // (18) and, when the app layer knows the pixel geometry,
                // in pixels (14). All other window ops ignored (no
                // remote window control).
                match Self::param(params, 0) {
                    Some(18) => {
                        let resp =
                            format!("\x1b[8;{};{}t", self.term.rows(), self.term.cols());
                        self.term.queue_response(resp.as_bytes());
                    }
                    Some(14) => {
                        if let Some((w, h)) = self.term.pixel_size() {
                            let resp = format!("\x1b[4;{h};{w}t");
                            self.term.queue_response(resp.as_bytes());
                        }
                        // Headless: pixel geometry unknown — stay silent
                        // rather than fabricate a value.
                    }
                    _ => {}
                }
            }
            ([], '@') => {
                let n = Self::param_or(params, 0, 1) as usize;
                self.term.insert_blank(n);
            }
            (b"!", 'p') => {
                // DECSTR: soft reset.
                self.term.soft_reset();
            }
            (b"\"", 'q') => {
                // DECSCA: select character protection attribute.
                let mode = Self::param_or(params, 0, 0);
                self.term.set_protection(mode == 1);
            }
            (b"\"", 'p') => {
                // DECSCL: conformance level; accepted, no state change
                // beyond what we already implement.
            }
            (b" ", 'q') => {
                // DECSCUSR: set cursor style.
                let style = match Self::param_or(params, 0, 1) {
                    0 | 1 => CursorStyle::BlinkingBlock,
                    2 => CursorStyle::Block,
                    3 => CursorStyle::BlinkingUnderline,
                    4 => CursorStyle::Underline,
                    5 => CursorStyle::BlinkingBeam,
                    6 => CursorStyle::Beam,
                    _ => return,
                };
                self.term.set_cursor_style(style);
            }
            _ => {} // unknown CSI: safely ignored
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        let inter: String = intermediates.iter().map(|b| *b as char).collect();
        self.diag("esc", &format!("{}{} 0x{byte:02x}", inter, if ignore { "!" } else { "" }));
        if ignore {
            return;
        }
        match (intermediates, byte) {
            ([], b'7') => self.term.save_cursor(),      // DECSC
            ([], b'8') => self.term.restore_cursor(),   // DECRC
            ([], b'D') => self.term.linefeed(),         // IND
            ([], b'M') => self.term.reverse_linefeed(), // RI
            ([], b'E') => {
                // NEL
                self.term.carriage_return();
                self.term.linefeed();
            }
            ([], b'H') => self.term.set_tabstop(), // HTS
            ([], b'c') => self.term.reset(),       // RIS
            ([], b'=') => {
                // DECKPAM
                self.term.modes.keypad_application = true;
            }
            ([], b'>') => {
                // DECKPNM
                self.term.modes.keypad_application = false;
            }
            ([], b'N') => self.term.charsets.single_shift(2), // SS2
            ([], b'O') => self.term.charsets.single_shift(3), // SS3
            ([], b'\\') => {}                                 // ST (handled by parser)
            ([b'#'], b'8') => self.term.decaln(),             // DECALN
            ([b'('], f) => self.designate(0, f),
            ([b')'], f) => self.designate(1, f),
            ([b'*'], f) => self.designate(2, f),
            ([b'+'], f) => self.designate(3, f),
            ([b'%'], b'G') => {} // UTF-8 mode select: always UTF-8
            ([b'%'], b'@') => {} // default: always UTF-8
            ([b' '], b'F') => {} // S7C1T: 7-bit controls (we accept both)
            ([b' '], b'G') => {} // S8C1T
            _ => {}              // unknown ESC: safely ignored
        }
    }
}

/// Minimal base64 decoder (standard alphabet, with/without padding).
/// Returns None on invalid input.
pub fn base64_decode(data: &[u8]) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(data.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut nbits = 0;
    for &b in data {
        if b == b'=' {
            break;
        }
        if b == b'\n' || b == b'\r' {
            continue;
        }
        let v = val(b)? as u32;
        acc = (acc << 6) | v;
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            out.push((acc >> nbits) as u8);
        }
    }
    Some(out)
}

fn hex_to_bytes(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect()
}

fn str_to_hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Processor;

    #[test]
    fn base64_roundtrip() {
        assert_eq!(base64_decode(b"aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode(b"aGVsbG8").unwrap(), b"hello");
        assert_eq!(base64_decode(b"").unwrap(), b"");
        assert!(base64_decode(b"!!!").is_none());
        assert_eq!(base64_decode(b"AAECAwQ=").unwrap(), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn hex_helpers() {
        assert_eq!(hex_to_bytes("4142").unwrap(), b"AB");
        assert!(hex_to_bytes("414").is_none());
        assert_eq!(str_to_hex("AB"), "4142");
    }

    fn feed_str(p: &mut Processor, t: &mut Terminal, s: &str) {
        p.feed(s.as_bytes(), t);
    }

    #[test]
    fn decrqss_sgr_reports_actual_state() {
        // Phase VII defect: DECRQSS SGR hardcoded `0m` regardless of the
        // real pen state. References (xterm, kitty) report actual state.
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b[1;31;4m");
        feed_str(&mut p, &mut t, "\x1bP$qm\x1b\\");
        let resp = String::from_utf8(t.take_response()).unwrap();
        assert!(
            resp.starts_with("\x1bP1$r"),
            "expected valid response, got {resp:?}"
        );
        assert!(resp.contains('1'), "bold missing: {resp:?}");
        assert!(resp.contains("31"), "red fg missing: {resp:?}");
        assert!(resp.contains('4'), "underline missing: {resp:?}");
        assert!(!resp.contains("0m\x1b"), "hardcoded default: {resp:?}");
    }

    #[test]
    fn decrqss_sgr_default_state() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1bP$qm\x1b\\");
        let resp = String::from_utf8(t.take_response()).unwrap();
        assert_eq!(resp, "\x1bP1$r0m\x1b\\");
    }

    #[test]
    fn decrqss_decscusr_reports_style() {
        // Phase VII gap: koga answered invalid; kitty and xterm both
        // report the current DECSCUSR style.
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b[5 q"); // blinking beam
        feed_str(&mut p, &mut t, "\x1bP$q q\x1b\\");
        let resp = String::from_utf8(t.take_response()).unwrap();
        assert_eq!(resp, "\x1bP1$r5 q\x1b\\");
    }

    #[test]
    fn decrqss_decscusr_default() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1bP$q q\x1b\\");
        let resp = String::from_utf8(t.take_response()).unwrap();
        // Default cursor style is a steady block (DECSCUSR 2), like xterm.
        assert_eq!(resp, "\x1bP1$r2 q\x1b\\");
    }

    #[test]
    fn xtversion_responds() {
        // Phase VII gap: koga was silent; both references answer.
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b[>0q");
        let resp = String::from_utf8(t.take_response()).unwrap();
        assert!(resp.starts_with("\x1bP>|koga("), "got {resp:?}");
        assert!(resp.ends_with(")\x1b\\"), "got {resp:?}");
    }

    #[test]
    fn xtwinops_14_silent_without_pixel_size() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b[14t");
        assert!(t.take_response().is_empty());
    }

    #[test]
    fn xtwinops_14_reports_pixels_when_known() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        t.set_pixel_size(640, 384);
        feed_str(&mut p, &mut t, "\x1b[14t");
        let resp = String::from_utf8(t.take_response()).unwrap();
        assert_eq!(resp, "\x1b[4;384;640t");
    }

    #[test]
    fn decrqss_decstbm_still_works() {
        let mut p = Processor::new();
        let mut t = Terminal::new(80, 24, 100);
        feed_str(&mut p, &mut t, "\x1b[3;20r");
        feed_str(&mut p, &mut t, "\x1bP$qr\x1b\\");
        let resp = String::from_utf8(t.take_response()).unwrap();
        assert_eq!(resp, "\x1bP1$r3;20r\x1b\\");
    }
}
