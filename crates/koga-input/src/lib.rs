//! # koga-input
//!
//! Keyboard and mouse *encoding* — turning input events into the byte
//! sequences a terminal sends to the child process. Pure functions, no
//! window-system types, fully unit-testable headlessly.
//!
//! Protocols implemented:
//! - Keyboard: legacy VT100/VT220 encodings, application cursor keys
//!   (DECCKM), application keypad (DECKPAM), Ctrl/Alt combinations,
//!   CSI u, xterm modifyOtherKeys, Kitty keyboard protocol (progressive
//!   enhancement flags).
//! - Mouse: X10, X11 normal, UTF-8, SGR (1006), URXVT (1015),
//!   SGR-Pixels (1016).
//!
//! Key events and committed text are distinct inputs: IME composition
//! text must never be encoded as key events (see `encode_text`).

use koga_core::mode::{Modes, MouseEncoding, MouseMode};

/// Keyboard modifiers, matching winit's `ModifiersState` semantics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub super_key: bool,
}

impl Modifiers {
    pub const NONE: Modifiers = Modifiers {
        shift: false,
        ctrl: false,
        alt: false,
        super_key: false,
    };

    /// xterm modifier parameter: 1 + (shift=1|alt=2|ctrl=4|super=8).
    pub fn xterm_param(self) -> u8 {
        1 + (self.shift as u8)
            + ((self.alt as u8) << 1)
            + ((self.ctrl as u8) << 2)
            + ((self.super_key as u8) << 3)
    }

    /// Kitty keyboard modifier bits (same bit layout, no +1).
    pub fn kitty_bits(self) -> u8 {
        (self.shift as u8)
            | ((self.alt as u8) << 1)
            | ((self.ctrl as u8) << 2)
            | ((self.super_key as u8) << 3)
    }

    fn any(self) -> bool {
        self.shift || self.ctrl || self.alt || self.super_key
    }
}

/// Logical keys that have terminal encodings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Tab,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Insert,
    Delete,
    PageUp,
    PageDown,
    F(u8), // F1..=F35
    Space,
}

/// Keyboard protocol selection, derived from terminal modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardProtocol {
    Legacy,
    ModifyOtherKeys(u8),
    /// Kitty flags (bit 0 = disambiguate, 1 = report event types, ...).
    Kitty(u16),
    CsiU,
}

/// Determine the active keyboard protocol from modes and app state.
pub fn keyboard_protocol(
    modes: &Modes,
    modify_other_keys: u8,
    kitty_flags: u16,
    csi_u: bool,
) -> KeyboardProtocol {
    if kitty_flags & 0x1 != 0 {
        KeyboardProtocol::Kitty(kitty_flags)
    } else if modify_other_keys >= 2 {
        KeyboardProtocol::ModifyOtherKeys(modify_other_keys)
    } else if csi_u {
        KeyboardProtocol::CsiU
    } else {
        let _ = modes;
        KeyboardProtocol::Legacy
    }
}

/// Encode a key press into bytes for the PTY.
///
/// `text` is the committed text for this key event (from the input
/// method / OS text input), if any. When present and no Ctrl/Super is
/// held, the text wins over key encoding — this is what makes IME and
/// dead keys work: committed characters are sent as text, never
/// re-encoded as key sequences.
///
/// Returns `None` when the key produces no output (e.g. bare modifier
/// press, or a key the active protocol does not cover).
pub fn encode_key(
    key: Key,
    mods: Modifiers,
    text: Option<&str>,
    modes: &Modes,
    protocol: KeyboardProtocol,
) -> Option<Vec<u8>> {
    // Committed text wins unless Ctrl/Super is held (those are shortcuts).
    if !mods.ctrl && !mods.super_key {
        if let Some(t) = text {
            if !t.is_empty() {
                let mut out = Vec::with_capacity(t.len() + 1);
                if mods.alt {
                    out.push(0x1b);
                }
                out.extend_from_slice(t.as_bytes());
                return Some(out);
            }
        }
    }

    match protocol {
        KeyboardProtocol::Kitty(flags) => encode_kitty(key, mods, text, modes, flags),
        KeyboardProtocol::ModifyOtherKeys(level) => {
            encode_modify_other_keys(key, mods, text, modes, level)
        }
        KeyboardProtocol::CsiU => encode_csi_u(key, mods, text, modes),
        KeyboardProtocol::Legacy => encode_legacy(key, mods, text, modes),
    }
}

/// Encode committed text (IME commit, paste). Never interprets it as
/// key events. Bracketed paste framing is applied by the caller.
pub fn encode_text(text: &str, alt: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 1);
    if alt {
        out.push(0x1b);
    }
    out.extend_from_slice(text.as_bytes());
    out
}

/// Bracketed paste framing (mode 2004).
pub fn bracketed_paste(data: &[u8], enabled: bool) -> Vec<u8> {
    if !enabled {
        return data.to_vec();
    }
    let mut out = Vec::with_capacity(data.len() + 12);
    out.extend_from_slice(b"\x1b[200~");
    out.extend_from_slice(data);
    out.extend_from_slice(b"\x1b[201~");
    out
}

fn ctrl_code(c: char) -> Option<u8> {
    // Ctrl+@ .. Ctrl+_ map to 0x00..0x1F; Ctrl+? is 0x7F.
    let c = c.to_ascii_uppercase();
    match c {
        '@' => Some(0x00),
        'A'..='Z' => Some(c as u8 - b'A' + 1),
        '[' => Some(0x1b),
        '\\' => Some(0x1c),
        ']' => Some(0x1d),
        '^' => Some(0x1e),
        '_' => Some(0x1f),
        '?' => Some(0x7f),
        ' ' => Some(0x00),
        '2' => Some(0x00),
        '3' => Some(0x1b),
        '4' => Some(0x1c),
        '5' => Some(0x1d),
        '6' => Some(0x1e),
        '7' => Some(0x1f),
        '8' => Some(0x7f),
        _ => None,
    }
}

fn with_alt(mut out: Vec<u8>, mods: Modifiers) -> Vec<u8> {
    if mods.alt {
        out.insert(0, 0x1b);
    }
    out
}

/// Legacy VT encoding.
fn encode_legacy(key: Key, mods: Modifiers, text: Option<&str>, modes: &Modes) -> Option<Vec<u8>> {
    // Ctrl combinations produce C0 codes.
    if mods.ctrl && !mods.alt {
        let code = match key {
            Key::Char(c) => ctrl_code(c),
            Key::Space => Some(0x00),
            Key::Enter => Some(0x0a), // Ctrl+Enter = LF
            Key::Backspace => Some(0x08),
            Key::Tab => Some(0x09),
            _ => None,
        };
        if let Some(b) = code {
            return Some(vec![b]);
        }
    }

    let app_cursor = modes.cursor_keys_application;
    let out = match key {
        Key::Char(c) => {
            if mods.any() && !mods.shift && !mods.alt {
                return None;
            }
            let mut s = String::new();
            s.push(c);
            // Shift+Char arrives as text normally; if we only have the
            // base char, apply shift for letters.
            if mods.shift && c.is_ascii_lowercase() {
                s = c.to_ascii_uppercase().to_string();
            }
            with_alt(s.into_bytes(), mods)
        }
        Key::Space => with_alt(b" ".to_vec(), mods),
        Key::Enter => with_alt(b"\r".to_vec(), mods),
        Key::Backspace => {
            if mods.alt {
                vec![0x1b, 0x7f]
            } else {
                vec![0x7f]
            }
        }
        Key::Tab => {
            if mods.shift {
                b"\x1b[Z".to_vec()
            } else {
                with_alt(b"\t".to_vec(), mods)
            }
        }
        Key::Escape => with_alt(vec![0x1b], mods),
        Key::Up => arrow(b"A", mods, app_cursor),
        Key::Down => arrow(b"B", mods, app_cursor),
        Key::Right => arrow(b"C", mods, app_cursor),
        Key::Left => arrow(b"D", mods, app_cursor),
        Key::Home => {
            if app_cursor {
                with_alt(b"\x1bOH".to_vec(), mods)
            } else {
                with_alt(b"\x1b[H".to_vec(), mods)
            }
        }
        Key::End => {
            if app_cursor {
                with_alt(b"\x1bOF".to_vec(), mods)
            } else {
                with_alt(b"\x1b[F".to_vec(), mods)
            }
        }
        Key::Insert => with_alt(b"\x1b[2~".to_vec(), mods),
        Key::Delete => with_alt(b"\x1b[3~".to_vec(), mods),
        Key::PageUp => with_alt(b"\x1b[5~".to_vec(), mods),
        Key::PageDown => with_alt(b"\x1b[6~".to_vec(), mods),
        Key::F(n) => function_key(n, mods, modes.keypad_application),
    };
    let _ = text;
    Some(out)
}

fn arrow(final_byte: &[u8; 1], mods: Modifiers, app_cursor: bool) -> Vec<u8> {
    if mods.any() {
        // Modified arrows use CSI 1;modX; xterm_param covers every
        // combination (shift alone = 2, ctrl = 5, ctrl+shift = 6, ...).
        return with_alt(
            format!("\x1b[1;{}{}", mods.xterm_param(), final_byte[0] as char).into_bytes(),
            mods,
        );
    }
    if app_cursor {
        with_alt([0x1b, b'O', final_byte[0]].to_vec(), mods)
    } else {
        with_alt([0x1b, b'[', final_byte[0]].to_vec(), mods)
    }
}

fn function_key(n: u8, mods: Modifiers, app_keypad: bool) -> Vec<u8> {
    let base: &[u8] = match n {
        1 => b"\x1bOP",
        2 => b"\x1bOQ",
        3 => b"\x1bOR",
        4 => b"\x1bOS",
        5 => b"\x1b[15~",
        6 => b"\x1b[17~",
        7 => b"\x1b[18~",
        8 => b"\x1b[19~",
        9 => b"\x1b[20~",
        10 => b"\x1b[21~",
        11 => b"\x1b[23~",
        12 => b"\x1b[24~",
        13 => b"\x1b[25~",
        14 => b"\x1b[26~",
        15 => b"\x1b[28~",
        16 => b"\x1b[29~",
        17 => b"\x1b[31~",
        18 => b"\x1b[32~",
        19 => b"\x1b[33~",
        20 => b"\x1b[34~",
        _ => b"",
    };
    let _ = app_keypad;
    if base.is_empty() {
        return Vec::new();
    }
    if mods.any() && n >= 5 {
        // Modified function keys: CSI number;mod~.
        let num = match n {
            5 => 15,
            6 => 17,
            7 => 18,
            8 => 19,
            9 => 20,
            10 => 21,
            11 => 23,
            12 => 24,
            _ => return with_alt(base.to_vec(), mods),
        };
        return with_alt(
            format!("\x1b[{num};{}~", mods.xterm_param()).into_bytes(),
            mods,
        );
    }
    with_alt(base.to_vec(), mods)
}

/// CSI u encoding (fixterms): CSI unicode;modifiers u.
fn encode_csi_u(key: Key, mods: Modifiers, text: Option<&str>, modes: &Modes) -> Option<Vec<u8>> {
    if !mods.any() {
        return encode_legacy(key, mods, text, modes);
    }
    let code = match key {
        Key::Char(c) => c as u32,
        Key::Enter => 13,
        Key::Tab => 9,
        Key::Backspace => 127,
        Key::Escape => 27,
        Key::Space => 32,
        _ => return encode_legacy(key, mods, text, modes),
    };
    Some(with_alt(
        format!("\x1b[{code};{}u", mods.xterm_param()).into_bytes(),
        mods,
    ))
}

/// xterm modifyOtherKeys: CSI 27;mod;key~ for keys that would otherwise
/// be ambiguous; level 2 also encodes more keys.
fn encode_modify_other_keys(
    key: Key,
    mods: Modifiers,
    text: Option<&str>,
    modes: &Modes,
    level: u8,
) -> Option<Vec<u8>> {
    if !mods.any() {
        return encode_legacy(key, mods, text, modes);
    }
    let code = match key {
        Key::Char(c) => c as u32,
        Key::Enter => 13,
        Key::Tab => 9,
        Key::Backspace => 127,
        Key::Escape => 27,
        Key::Space => 32,
        _ => return encode_legacy(key, mods, text, modes),
    };
    if level == 1 && !mods.ctrl && !mods.alt {
        return encode_legacy(key, mods, text, modes);
    }
    Some(with_alt(
        format!("\x1b[27;{};{}~", mods.xterm_param(), code).into_bytes(),
        mods,
    ))
}

/// Kitty keyboard protocol encoding.
///
/// CSI unicode-key-code:alternate-key-code ; modifiers:event-type ;
/// text-codepoints u
///
/// We implement the disambiguate flag (0b1) and report-all-keys (0b10)
/// semantics for press events; event types beyond press are not
/// generated by the GUI layer yet.
fn encode_kitty(
    key: Key,
    mods: Modifiers,
    text: Option<&str>,
    modes: &Modes,
    flags: u16,
) -> Option<Vec<u8>> {
    let disambiguate = flags & 0x1 != 0;
    let report_all = flags & 0x2 != 0;

    // Without disambiguate, unmodified keys keep legacy encoding.
    if !disambiguate && !mods.any() && !report_all {
        return encode_legacy(key, mods, text, modes);
    }

    let (code, legacy_fallback): (u32, bool) = match key {
        Key::Char(c) => (c as u32, false),
        Key::Enter => (13, true),
        Key::Backspace => (127, true),
        Key::Tab => (9, true),
        Key::Escape => (27, true),
        Key::Space => (32, false),
        Key::Up => (57352, true),
        Key::Down => (57353, true),
        Key::Left => (57354, true),
        Key::Right => (57355, true),
        Key::Home => (57356, true),
        Key::End => (57357, true),
        Key::PageUp => (57366, true),
        Key::PageDown => (57367, true),
        Key::Insert => (57348, true),
        Key::Delete => (57349, true),
        Key::F(n) => (57364 + n as u32, true),
    };

    // Keys with legacy forms keep them unless modifiers require the
    // full form (kitty spec: functional keys use CSI number;mod u only
    // when modified, else legacy sequence).
    if legacy_fallback && !mods.any() && !report_all {
        return encode_legacy(key, mods, text, modes);
    }

    let mut out = String::from("\x1b[");
    out.push_str(&code.to_string());
    if mods.any() {
        out.push(';');
        out.push_str(&mods.kitty_bits().to_string());
        out.push_str(";1"); // event type: press
    }
    out.push('u');
    let mut bytes = out.into_bytes();
    if mods.alt {
        bytes.insert(0, 0x1b);
    }
    let _ = text;
    let _ = modes;
    Some(bytes)
}

// -- mouse -------------------------------------------------------------------

/// Mouse button for reporting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    /// Released button number: 0=left, 1=middle, 2=right, 3=none/other.
    Release(u8),
    WheelUp,
    WheelDown,
    /// Motion with `buttons` held (bitmask: 1=left, 2=middle, 4=right).
    Motion(u8),
}

/// Encode a mouse event per the active reporting mode. Returns `None`
/// when mouse reporting is off or the event is not reportable in the
/// active mode (e.g. motion in X10).
pub fn encode_mouse(
    button: MouseButton,
    mods: Modifiers,
    col: usize, // 0-based cell column
    row: usize, // 0-based cell row
    modes: &Modes,
) -> Option<Vec<u8>> {
    if modes.mouse_mode == MouseMode::None {
        return None;
    }
    let (cb, is_motion) = mouse_cb(button, mods, modes.mouse_mode, modes.mouse_encoding)?;
    let x = col + 1;
    let y = row + 1;
    match modes.mouse_encoding {
        MouseEncoding::Sgr | MouseEncoding::SgrPixels => {
            let final_byte = if matches!(button, MouseButton::Release(_)) && !is_motion {
                b'm'
            } else {
                b'M'
            };
            Some(format!("\x1b[<{cb};{x};{y}{}", final_byte as char).into_bytes())
        }
        MouseEncoding::Urxvt => Some(format!("\x1b[{cb};{x};{y}M").into_bytes()),
        MouseEncoding::Utf8 => {
            let mut out = vec![0x1b, b'[', b'M', cb.wrapping_add(32)];
            out.extend(encode_utf8_char(x as u32 + 32));
            out.extend(encode_utf8_char(y as u32 + 32));
            Some(out)
        }
        MouseEncoding::Default => {
            // X10/X11 normal: CSI M Cb Cx Cy, all +32, clamped to 223.
            if x > 223 || y > 223 {
                return None; // unencodable in default encoding
            }
            Some(vec![
                0x1b,
                b'[',
                b'M',
                cb.wrapping_add(32),
                (x as u8).wrapping_add(32),
                (y as u8).wrapping_add(32),
            ])
        }
    }
}

fn encode_utf8_char(cp: u32) -> Vec<u8> {
    let mut buf = [0u8; 4];
    let s = char::from_u32(cp)
        .unwrap_or('\u{fffd}')
        .encode_utf8(&mut buf);
    s.as_bytes().to_vec()
}

/// Compute the Cb byte and whether this is a motion event.
fn mouse_cb(
    button: MouseButton,
    mods: Modifiers,
    mode: MouseMode,
    encoding: MouseEncoding,
) -> Option<(u8, bool)> {
    let mut cb: u8 = match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::Release(button) => match encoding {
            // SGR reports the released button; legacy encodings use 3.
            MouseEncoding::Sgr | MouseEncoding::SgrPixels => button,
            _ => 3,
        },
        MouseButton::WheelUp => 64,
        MouseButton::WheelDown => 65,
        MouseButton::Motion(buttons) => {
            if mode == MouseMode::X10
                || mode == MouseMode::Normal
                || (mode == MouseMode::ButtonEvent && buttons == 0)
            {
                return None; // motion not reportable in this mode/state
            }
            // `buttons` is a bitmask (1=left, 2=middle, 4=right); Cb low
            // bits encode the button NUMBER (0=left, 1=middle, 2=right,
            // 3=none).
            let button_number = if buttons & 1 != 0 {
                0
            } else if buttons & 2 != 0 {
                1
            } else if buttons & 4 != 0 {
                2
            } else {
                3
            };
            32 + button_number
        }
    };
    if mods.shift {
        cb |= 4;
    }
    if mods.alt {
        cb |= 8;
    }
    if mods.ctrl {
        cb |= 16;
    }
    let is_motion = matches!(button, MouseButton::Motion(_));
    // X10 reports press only.
    if mode == MouseMode::X10
        && (matches!(button, MouseButton::Release(_)) || matches!(button, MouseButton::Motion(_)))
    {
        return None;
    }
    Some((cb, is_motion))
}

#[cfg(test)]
mod tests;
