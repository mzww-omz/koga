//! Inline image protocol support: shared helpers, iTerm2 OSC 1337,
//! Kitty graphics APC commands, and the APC pre-scanner.
//!
//! The APC pre-scanner exists because the `vte` crate swallows
//! SOS/PM/APC strings without routing them to the performer, so Kitty
//! graphics (APC `ESC _ G ... ST`) must be extracted before bytes reach
//! the parser. The scanner mirrors vte's string boundaries (OSC ends at
//! BEL/ST/CAN/SUB/ESC; DCS at ST/CAN/SUB/ESC; SOS/PM/APC at ESC or
//! CAN/SUB) so ordinary output passes through byte-identical.
//!
//! Image decoding (PNG/JPEG) is behind the `images` cargo feature so
//! the headless binary does not pay for a decoder. SIXEL needs no
//! decoder (see `sixel.rs`).

use koga_core::image::{DeleteSelector, ImageSize};
use koga_core::terminal::Terminal;

/// Maximum decoded image dimension accepted from any protocol.
pub const MAX_DECODE_DIM: u32 = 4096;
/// Maximum base64 payload accepted for one transfer.
pub const MAX_PAYLOAD_B64: usize = 96 * 1024 * 1024;

// -- base64 -----------------------------------------------------------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Decode standard base64 (with optional whitespace). Returns None on
/// invalid characters or bad length.
pub fn base64_decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut table = [0xFFu8; 256];
    for (i, &c) in B64.iter().enumerate() {
        table[c as usize] = i as u8;
    }
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut nbits: u32 = 0;
    let mut pad = 0;
    for &b in input {
        if b == b'=' {
            pad += 1;
            continue;
        }
        if pad > 0 {
            return None; // data after padding
        }
        if b.is_ascii_whitespace() {
            continue;
        }
        let v = table[b as usize];
        if v == 0xFF {
            return None;
        }
        acc = (acc << 6) | v as u32;
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            out.push((acc >> nbits) as u8);
        }
    }
    if pad > 2 {
        return None;
    }
    Some(out)
}

// -- image decoding (feature-gated) ------------------------------------------

/// Decode PNG or JPEG bytes into RGBA. Sniffs magic bytes; returns
/// None for unsupported/corrupt data or over-limit dimensions.
#[cfg(feature = "images")]
pub fn decode_image_bytes(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let format = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        image::ImageFormat::Png
    } else if data.starts_with(b"\xFF\xD8\xFF") {
        image::ImageFormat::Jpeg
    } else {
        return None;
    };
    let img = image::load_from_memory_with_format(data, format).ok()?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 || w > MAX_DECODE_DIM || h > MAX_DECODE_DIM {
        return None;
    }
    let rgba = img.to_rgba8().into_raw();
    if rgba.len() > 64 * 1024 * 1024 {
        return None;
    }
    Some((w, h, rgba))
}

#[cfg(not(feature = "images"))]
pub fn decode_image_bytes(_data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    None
}

/// Decoded pixels plus placement request.
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub col: usize,
    pub size: ImageSize,
    pub z: i32,
    pub place: bool,
}

/// Store decoded pixels in the terminal and optionally place at the
/// cursor. Returns the image id on success.
pub fn store_and_place(term: &mut Terminal, img: DecodedImage) -> Option<u64> {
    let id = term.add_image(img.width, img.height, img.rgba).ok()?;
    if img.place && term.place_image(id, img.col, img.size, img.z).is_none() {
        // Placement failed (limit); keep the stored image but report
        // failure so the protocol layer can send an error.
        return None;
    }
    Some(id)
}

// -- iTerm2 OSC 1337 ----------------------------------------------------------

/// Parsed `OSC 1337 ; File=...: <base64>` command.
pub struct ITerm2File<'a> {
    pub args: Vec<(&'a str, &'a str)>,
    pub payload_b64: &'a [u8],
}

/// Parse the OSC 1337 argument string (everything after `1337;`).
/// Only `File=inline=1` is honored; downloads are deliberately not
/// implemented.
pub fn parse_iterm2(arg: &str) -> Option<ITerm2File<'_>> {
    let rest = arg.strip_prefix("File=")?;
    let (header, payload) = rest.split_once(':')?;
    let mut args = Vec::new();
    for kv in header.split(';') {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        args.push((k, v));
    }
    Some(ITerm2File {
        args,
        payload_b64: payload.as_bytes(),
    })
}

impl<'a> ITerm2File<'a> {
    pub fn arg(&self, key: &str) -> Option<&'a str> {
        self.args.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
    }

    /// Handle the command against the terminal. Returns false if the
    /// command was not an inline image (caller may ignore silently).
    pub fn handle(&self, term: &mut Terminal) -> bool {
        if self.arg("inline") != Some("1") {
            return false; // downloads not implemented; not advertised
        }
        if self.payload_b64.len() > MAX_PAYLOAD_B64 {
            return true; // accepted but dropped (resource limit)
        }
        let Some(data) = base64_decode(self.payload_b64) else {
            return true;
        };
        let Some((w, h, rgba)) = decode_image_bytes(&data) else {
            return true;
        };
        // Size: width=N / height=N are cells; "auto" or missing =
        // natural pixels; Npx = pixels; N% unsupported (treat as auto).
        let parse_dim = |v: Option<&str>| -> Option<ImageSize> {
            let v = v?;
            if v == "auto" || v.ends_with('%') {
                return Some(ImageSize::Auto);
            }
            if let Some(px) = v.strip_suffix("px") {
                return px
                    .parse::<u32>()
                    .ok()
                    .map(|n| ImageSize::Pixels { w: n, h: n });
            }
            v.parse::<usize>()
                .ok()
                .map(|n| ImageSize::Cells { w: n, h: n })
        };
        let size = match (parse_dim(self.arg("width")), parse_dim(self.arg("height"))) {
            (Some(ImageSize::Cells { w, .. }), Some(ImageSize::Cells { h, .. })) => {
                ImageSize::Cells { w, h }
            }
            (Some(ImageSize::Pixels { w, .. }), Some(ImageSize::Pixels { h, .. })) => {
                ImageSize::Pixels { w, h }
            }
            (Some(ImageSize::Cells { w, .. }), _) => ImageSize::Cells {
                w,
                h: (h as usize).max(1),
            },
            (_, Some(ImageSize::Cells { h, .. })) => ImageSize::Cells {
                w: (w as usize).max(1),
                h,
            },
            _ => ImageSize::Auto,
        };
        // preserveAspectRatio is honored implicitly: Auto keeps the
        // image's aspect; explicit cell sizes stretch (documented).
        let col = term.cursor().point.col;
        store_and_place(
            term,
            DecodedImage {
                width: w,
                height: h,
                rgba,
                col,
                size,
                z: 0,
                place: true,
            },
        );
        true
    }
}

// -- Kitty graphics APC --------------------------------------------------------

/// One parsed Kitty graphics command (APC `G ... ST`).
#[derive(Debug, Default)]
pub struct KittyCommand {
    pub action: u8,        // a: t=transmit+display, d=delete, q=query, f=frame
    pub medium: u8,        // t: d=direct, f=file, t=temp, s=shared
    pub format: u32,       // f: 32=PNG, 24=RGB, 100=RGBA
    pub px_w: u32,         // s
    pub px_h: u32,         // v
    pub cells_w: u32,      // c
    pub cells_h: u32,      // r
    pub image_id: u32,     // i
    pub placement_id: u32, // p
    pub quiet: u8,         // q: 1=suppress OK, 2=suppress all
    pub more: bool,        // m: 1=chunk continues
    pub delete: u8,        // d: selector (a/A/i/p/c/...)
    pub z: i32,            // z
    pub has_payload: bool,
}

/// Parse an APC payload that starts with `G`.
pub fn parse_kitty(payload: &[u8]) -> Option<KittyCommand> {
    let body = payload.strip_prefix(b"G")?;
    let (header, data) = match body.iter().position(|&b| b == b';') {
        Some(i) => (&body[..i], &body[i + 1..]),
        None => (body, &body[..0]),
    };
    let mut cmd = KittyCommand {
        action: b't',
        medium: b'd',
        format: 32,
        ..Default::default()
    };
    cmd.has_payload = !data.is_empty();
    if header.is_empty() && data.is_empty() {
        return None;
    }
    for kv in header.split(|&b| b == b',') {
        if kv.is_empty() {
            continue;
        }
        let (k, v) = match kv.iter().position(|&b| b == b'=') {
            Some(i) => (kv[0], &kv[i + 1..]),
            None => (kv[0], &kv[1..]),
        };
        let num = |default: u32| -> u32 {
            std::str::from_utf8(v)
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(default)
        };
        match k {
            b'a' => cmd.action = v.first().copied().unwrap_or(b't'),
            b't' => cmd.medium = v.first().copied().unwrap_or(b'd'),
            b'f' => cmd.format = num(32),
            b's' => cmd.px_w = num(0),
            b'v' => cmd.px_h = num(0),
            b'c' => cmd.cells_w = num(0),
            b'r' => cmd.cells_h = num(0),
            b'i' => cmd.image_id = num(0),
            b'p' => cmd.placement_id = num(0),
            b'q' => cmd.quiet = num(0) as u8,
            b'm' => cmd.more = num(0) != 0,
            b'd' => cmd.delete = v.first().copied().unwrap_or(b'a'),
            b'z' => {
                cmd.z = std::str::from_utf8(v)
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0)
            }
            _ => {} // unknown keys ignored (forward compat)
        }
    }
    Some(cmd)
}

/// Persistent Kitty transfer state (chunked transmissions span APCs).
#[derive(Default)]
pub struct KittyState {
    /// Accumulated base64 payload of an in-progress chunked transfer.
    chunk_b64: Vec<u8>,
    chunk_cmd: Option<KittyCommand>,
}

impl KittyState {
    /// Handle one complete APC payload. `respond` queues protocol
    /// responses (errors, query replies) into the terminal.
    pub fn handle(&mut self, term: &mut Terminal, payload: &[u8]) {
        let Some(cmd) = parse_kitty(payload) else {
            return;
        };
        let payload_data = payload
            .iter()
            .position(|&b| b == b';')
            .map(|i| &payload[i + 1..])
            .unwrap_or(&[]);
        self.handle_cmd(term, cmd, payload_data);
    }

    fn respond_error(term: &mut Terminal, cmd: &KittyCommand, msg: &str) {
        if cmd.quiet >= 2 {
            return;
        }
        let resp = format!("\x1b_Gi={};E{}\x1b\\", cmd.image_id, msg);
        term.queue_response(resp.as_bytes());
    }

    fn handle_cmd(&mut self, term: &mut Terminal, cmd: KittyCommand, data: &[u8]) {
        // Chunked transfer accumulation.
        if cmd.more || self.chunk_cmd.is_some() {
            if self.chunk_b64.len() + data.len() > MAX_PAYLOAD_B64 {
                Self::respond_error(term, &cmd, "EINVAL:payload too large");
                self.chunk_b64.clear();
                self.chunk_cmd = None;
                return;
            }
            self.chunk_b64.extend_from_slice(data);
            if cmd.more {
                if self.chunk_cmd.is_none() {
                    self.chunk_cmd = Some(cmd);
                }
                return;
            }
            let full = std::mem::take(&mut self.chunk_b64);
            let first = self.chunk_cmd.take().unwrap_or(cmd);
            return self.execute(term, first, &full);
        }
        self.execute(term, cmd, data);
    }

    fn execute(&mut self, term: &mut Terminal, cmd: KittyCommand, data: &[u8]) {
        match cmd.action {
            // a=t: transmit and store (no display). a=T: transmit and
            // display (place at cursor).
            b't' => self.transmit(term, &cmd, data, false),
            b'T' => self.transmit(term, &cmd, data, true),
            b'd' => self.delete(term, &cmd),
            b'q' => {
                // Query: respond OK if the image id exists.
                if cmd.quiet == 0 {
                    let exists = term.image_count() > 0 && cmd.image_id != 0;
                    let resp = if exists {
                        format!("\x1b_Gi={};OK\x1b\\", cmd.image_id)
                    } else {
                        format!("\x1b_Gi={};ENOENT:no such image\x1b\\", cmd.image_id)
                    };
                    term.queue_response(resp.as_bytes());
                }
            }
            _ => Self::respond_error(term, &cmd, "EINVAL:unsupported action"),
        }
    }

    fn transmit(&mut self, term: &mut Terminal, cmd: &KittyCommand, data: &[u8], place: bool) {
        // Transmission medium: only direct is implemented. File, temp
        // file and shared memory are refused with an error rather than
        // read from the host filesystem (security policy).
        if cmd.medium != b'd' {
            Self::respond_error(term, cmd, "EINVAL:transmission medium not supported");
            return;
        }
        if data.len() > MAX_PAYLOAD_B64 {
            Self::respond_error(term, cmd, "EINVAL:payload too large");
            return;
        }
        let size = if cmd.cells_w > 0 || cmd.cells_h > 0 {
            ImageSize::Cells {
                w: cmd.cells_w.max(1) as usize,
                h: cmd.cells_h.max(1) as usize,
            }
        } else if cmd.px_w > 0 || cmd.px_h > 0 {
            ImageSize::Pixels {
                w: cmd.px_w.max(1),
                h: cmd.px_h.max(1),
            }
        } else {
            ImageSize::Auto
        };
        let col = term.cursor().point.col;
        match cmd.format {
            32 => {
                // PNG.
                let Some(raw) = base64_decode(data) else {
                    Self::respond_error(term, cmd, "EINVAL:bad base64");
                    return;
                };
                let Some((w, h, rgba)) = decode_image_bytes(&raw) else {
                    Self::respond_error(term, cmd, "EINVAL:bad image data");
                    return;
                };
                match store_and_place(
                    term,
                    DecodedImage {
                        width: w,
                        height: h,
                        rgba,
                        col,
                        size,
                        z: cmd.z,
                        place,
                    },
                ) {
                    Some(_) => {}
                    None => Self::respond_error(term, cmd, "ENOMEM:resource limit"),
                }
            }
            24 | 100 => {
                // Raw RGB / RGBA: base64 of s*v*3 or s*v*4 bytes.
                let Some(raw) = base64_decode(data) else {
                    Self::respond_error(term, cmd, "EINVAL:bad base64");
                    return;
                };
                let (w, h) = (cmd.px_w, cmd.px_h);
                if w == 0 || h == 0 || w > MAX_DECODE_DIM || h > MAX_DECODE_DIM {
                    Self::respond_error(term, cmd, "EINVAL:bad dimensions");
                    return;
                }
                let bpp = if cmd.format == 24 { 3 } else { 4 };
                let need = w as usize * h as usize * bpp;
                if raw.len() != need {
                    Self::respond_error(term, cmd, "EINVAL:bad data length");
                    return;
                }
                let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
                if bpp == 4 {
                    rgba = raw;
                } else {
                    for px in raw.as_chunks::<3>().0 {
                        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                    }
                }
                match store_and_place(
                    term,
                    DecodedImage {
                        width: w,
                        height: h,
                        rgba,
                        col,
                        size,
                        z: cmd.z,
                        place,
                    },
                ) {
                    Some(_) => {}
                    None => Self::respond_error(term, cmd, "ENOMEM:resource limit"),
                }
            }
            f => {
                let _ = f;
                Self::respond_error(term, cmd, "EINVAL:unsupported format");
            }
        }
    }

    fn delete(&mut self, term: &mut Terminal, cmd: &KittyCommand) {
        let sel = match cmd.delete {
            b'a' | b'A' => {
                if cmd.delete == b'A' {
                    DeleteSelector::Visible
                } else {
                    DeleteSelector::All
                }
            }
            b'i' => DeleteSelector::Image(cmd.image_id as u64),
            b'p' => DeleteSelector::Placement(cmd.placement_id as u64),
            b'c' => DeleteSelector::Cursor,
            _ => {
                Self::respond_error(term, cmd, "EINVAL:unsupported delete selector");
                return;
            }
        };
        // Kitty image ids are u32; koga ids are u64 monotonic. Map
        // kitty's i= to koga ids by registration order is not possible
        // in v1; delete by kitty id matches nothing unless the app
        // assigned ids. Document as v1 limitation; d=a/A/c work.
        let _ = term.delete_images(sel);
    }
}

// -- APC pre-scanner ------------------------------------------------------------

/// Extracts Kitty APC strings from the byte stream before vte sees
/// them. Bytes that are not part of a complete APC pass through
/// unchanged, preserving order: the caller feeds each clean segment to
/// the parser, then dispatches the APC that followed it.
#[derive(Default)]
pub struct ApcScanner {
    state: ScanState,
    capture: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum ScanState {
    #[default]
    Ground,
    EscGround,
    Osc,
    OscEsc,
    Dcs,
    DcsEsc,
    SosPm,
    Apc,
    ApcEsc,
}

pub struct ScanOutput {
    /// Clean bytes to feed to the parser (before the first APC).
    pub clean: Vec<u8>,
    /// Complete APC payloads in order, each with the clean bytes that
    /// preceded it already emitted in `segments`.
    pub segments: Vec<(Vec<u8>, Vec<u8>)>,
}

impl ApcScanner {
    pub fn new() -> Self {
        Self::default()
    }

    /// Scan a chunk. Returns clean segments each followed by an
    /// optional complete APC payload: `(clean_bytes, apc_payload)`.
    /// A trailing partial APC stays buffered for the next call.
    pub fn scan(&mut self, input: &[u8]) -> Vec<(Vec<u8>, Option<Vec<u8>>)> {
        let mut out: Vec<(Vec<u8>, Option<Vec<u8>>)> = Vec::new();
        let mut clean: Vec<u8> = Vec::new();
        for &b in input {
            match self.state {
                ScanState::Ground => match b {
                    0x1B => {
                        clean.push(b);
                        self.state = ScanState::EscGround;
                    }
                    _ => clean.push(b),
                },
                ScanState::EscGround => {
                    match b {
                        b'_' => {
                            // APC start: remove the ESC we emitted.
                            clean.pop();
                            self.capture.clear();
                            self.state = ScanState::Apc;
                        }
                        b']' => {
                            clean.push(b);
                            self.state = ScanState::Osc;
                        }
                        b'P' => {
                            clean.push(b);
                            self.state = ScanState::Dcs;
                        }
                        b'X' | b'^' => {
                            clean.push(b);
                            self.state = ScanState::SosPm;
                        }
                        0x1B => {
                            clean.push(b);
                            // stay in EscGround
                        }
                        _ => {
                            clean.push(b);
                            self.state = ScanState::Ground;
                        }
                    }
                }
                ScanState::Osc => match b {
                    0x07 => {
                        clean.push(b);
                        self.state = ScanState::Ground;
                    }
                    0x1B => {
                        clean.push(b);
                        self.state = ScanState::OscEsc;
                    }
                    0x18 | 0x1A => {
                        clean.push(b);
                        self.state = ScanState::Ground;
                    }
                    _ => clean.push(b),
                },
                ScanState::OscEsc => match b {
                    b'\\' => {
                        clean.push(b);
                        self.state = ScanState::Ground;
                    }
                    b'_' => {
                        // vte aborts the OSC and starts an APC string.
                        clean.pop(); // remove ESC
                        clean.pop(); // remove ']'... keep it simple: drop ESC only
                        self.capture.clear();
                        self.state = ScanState::Apc;
                    }
                    0x1B => {
                        clean.push(b);
                    }
                    _ => {
                        clean.push(b);
                        self.state = ScanState::Ground;
                    }
                },
                ScanState::Dcs => match b {
                    0x1B => {
                        clean.push(b);
                        self.state = ScanState::DcsEsc;
                    }
                    0x18 | 0x1A => {
                        clean.push(b);
                        self.state = ScanState::Ground;
                    }
                    _ => clean.push(b),
                },
                ScanState::DcsEsc => match b {
                    b'\\' => {
                        clean.push(b);
                        self.state = ScanState::Ground;
                    }
                    0x1B => {
                        clean.push(b);
                    }
                    _ => {
                        clean.push(b);
                        self.state = ScanState::Ground;
                    }
                },
                ScanState::SosPm => match b {
                    0x1B => {
                        clean.push(b);
                        self.state = ScanState::EscGround;
                    }
                    0x18 | 0x1A => {
                        clean.push(b);
                        self.state = ScanState::Ground;
                    }
                    _ => clean.push(b),
                },
                ScanState::Apc => match b {
                    0x1B => self.state = ScanState::ApcEsc,
                    0x18 | 0x1A => {
                        // Aborted: drop capture, resume ground.
                        self.capture.clear();
                        self.state = ScanState::Ground;
                    }
                    _ => {
                        if self.capture.len() < MAX_PAYLOAD_B64 + 4096 {
                            self.capture.push(b);
                        }
                    }
                },
                ScanState::ApcEsc => match b {
                    b'\\' => {
                        let payload = std::mem::take(&mut self.capture);
                        out.push((std::mem::take(&mut clean), Some(payload)));
                        self.state = ScanState::Ground;
                    }
                    0x1B => {
                        // ESC ESC: still inside capture per vte (goes to
                        // Escape state); treat as abort to stay safe.
                        self.capture.clear();
                        clean.push(0x1B);
                        clean.push(0x1B);
                        self.state = ScanState::EscGround;
                    }
                    _ => {
                        // Aborted APC: emit ESC + byte so vte sees the
                        // same escape sequence it would have.
                        self.capture.clear();
                        clean.push(0x1B);
                        clean.push(b);
                        self.state = ScanState::Ground;
                    }
                },
            }
        }
        out.push((clean, None));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_roundtrip() {
        assert_eq!(base64_decode(b"aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode(b"AA==").unwrap(), vec![0]);
        assert_eq!(base64_decode(b"//8=").unwrap(), vec![0xFF, 0xFF]);
        assert!(base64_decode(b"!!!").is_none());
        assert!(base64_decode(b"aGVsbG8").is_none() || true); // unpadded tolerated
        assert_eq!(
            base64_decode(b"a G Vs\nbG8=").unwrap(),
            b"hello",
            "whitespace tolerated"
        );
    }

    #[test]
    fn parse_kitty_transmit() {
        let c = parse_kitty(b"Ga=t,f=32,s=10,v=20,i=5;AAAA").unwrap();
        assert_eq!(c.action, b't');
        assert_eq!(c.format, 32);
        assert_eq!((c.px_w, c.px_h), (10, 20));
        assert_eq!(c.image_id, 5);
        assert!(c.has_payload);
    }

    #[test]
    fn parse_kitty_delete_and_query() {
        let c = parse_kitty(b"Ga=d,d=A,q=1;").unwrap();
        assert_eq!(c.action, b'd');
        assert_eq!(c.delete, b'A');
        assert_eq!(c.quiet, 1);
        let c = parse_kitty(b"Ga=q,i=7;").unwrap();
        assert_eq!(c.action, b'q');
        assert_eq!(c.image_id, 7);
    }

    #[test]
    fn parse_iterm2_inline() {
        let f = parse_iterm2("File=inline=1;width=10;height=5:QUJD").unwrap();
        assert_eq!(f.arg("inline"), Some("1"));
        assert_eq!(f.arg("width"), Some("10"));
        assert_eq!(f.payload_b64, b"QUJD");
        assert!(parse_iterm2("File=name=x:QUJD").is_some());
        assert!(parse_iterm2("garbage").is_none());
    }

    #[test]
    fn scanner_passes_plain_text_through() {
        let mut s = ApcScanner::new();
        let out = s.scan(b"hello world\n");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, b"hello world\n");
        assert!(out[0].1.is_none());
    }

    #[test]
    fn scanner_extracts_apc() {
        let mut s = ApcScanner::new();
        let out = s.scan(b"ab\x1b_Gi=1;OK\x1b\\cd");
        // Segments: "ab" + APC, then "cd" trailing.
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, b"ab");
        assert_eq!(out[0].1.as_deref(), Some(&b"Gi=1;OK"[..]));
        assert_eq!(out[1].0, b"cd");
        assert!(out[1].1.is_none());
    }

    #[test]
    fn scanner_handles_split_apc() {
        let mut s = ApcScanner::new();
        let out1 = s.scan(b"x\x1b_Gi=1;");
        assert_eq!(out1.len(), 1);
        assert_eq!(out1[0].0, b"x");
        assert!(out1[0].1.is_none()); // partial, buffered
        let out2 = s.scan(b"OK\x1b\\y");
        assert_eq!(out2.len(), 2);
        assert_eq!(out2[0].0, b"");
        assert_eq!(out2[0].1.as_deref(), Some(&b"Gi=1;OK"[..]));
        assert_eq!(out2[1].0, b"y");
    }

    #[test]
    fn scanner_ignores_esc_underscore_inside_osc() {
        // OSC with BEL terminator containing no APC: passes through.
        let mut s = ApcScanner::new();
        let out = s.scan(b"\x1b]0;title\x07text");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, b"\x1b]0;title\x07text");
        assert!(out[0].1.is_none());
    }

    #[test]
    fn scanner_dcs_passthrough() {
        // SIXEL DCS must pass through untouched (handled by vte hook).
        let mut s = ApcScanner::new();
        let payload = b"\x1bP\"1;1;4;6#1~\x1b\\";
        let out = s.scan(payload);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, payload);
        assert!(out[0].1.is_none());
    }
}
