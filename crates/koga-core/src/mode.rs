//! Terminal modes: ANSI modes (SM/RM) and DEC private modes (DECSET/DECRST).

/// Mouse reporting protocols.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MouseMode {
    #[default]
    None,
    /// X10 compatibility (button press only).
    X10,
    /// X11 normal tracking.
    Normal,
    /// Button-event tracking (1002).
    ButtonEvent,
    /// Any-event tracking (1003).
    AnyEvent,
}

/// Encoding used for mouse reports.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MouseEncoding {
    #[default]
    /// X10/UTF-8-less default encoding.
    Default,
    Utf8,      // 1005
    Sgr,       // 1006
    Urxvt,     // 1015
    SgrPixels, // 1016
}

/// All terminal modes in one place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Modes {
    // ANSI modes
    /// IRM (4): insert mode.
    pub insert: bool,
    /// LNM (20): line feed/new line mode.
    pub line_feed_new_line: bool,

    // DEC private modes
    /// DECCKM (1): application cursor keys.
    pub cursor_keys_application: bool,
    /// DECANM (2): ANSI/VT52 mode (VT52 supported = false means ANSI).
    pub ansi_mode: bool,
    /// DECCOLM (3): 132-column mode.
    pub deccolm: bool,
    /// DECSCLM (5): smooth scroll (accepted, rendering concern only).
    pub smooth_scroll: bool,
    /// DECSCNM (6): reverse video screen.
    pub reverse_video: bool,
    /// DECOM (7): origin mode.
    pub origin: bool,
    /// DECAWM (8): auto wrap.
    pub autowrap: bool,
    /// DECARM (9): auto repeat (accepted; OS handles repeat).
    pub auto_repeat: bool,
    /// DECKPAM (66): application keypad.
    pub keypad_application: bool,
    /// DECNKM (67): numeric keypad mode.
    pub num_lock: bool,
    /// DECTCEM (25): cursor visible.
    pub cursor_visible: bool,
    /// Legacy state-dump field; DECLRMM margins are unsupported and mode 69
    /// is never set or reported as recognized.
    pub lr_margin: bool,
    /// DECEC (87): erase control (DECSED/DECSEL semantics).
    pub erase_control: bool,

    // xterm extensions
    pub mouse_mode: MouseMode,
    pub mouse_encoding: MouseEncoding,
    /// 1004: focus event reporting.
    pub focus_reporting: bool,
    /// 1006 is mouse_encoding Sgr; 1015 urxvt; 1005 utf8.
    /// 1047: alternate screen buffer.
    pub alt_screen: bool,
    /// 1048: save/restore cursor only.
    pub save_cursor_only: bool,
    /// 1049: save cursor and alternate screen; independent of 1047's grid use.
    pub mode_1049: bool,
    /// 2026: synchronized output (BSU/ESU).
    pub synchronized_output: bool,
    /// 2027: application escape mode (accepted, unused).
    pub application_escape: bool,
    /// 2004: bracketed paste.
    pub bracketed_paste: bool,
}

impl Default for Modes {
    fn default() -> Self {
        Modes {
            insert: false,
            line_feed_new_line: false,
            cursor_keys_application: false,
            ansi_mode: true,
            deccolm: false,
            smooth_scroll: false,
            reverse_video: false,
            origin: false,
            autowrap: true,
            auto_repeat: true,
            keypad_application: false,
            num_lock: false,
            cursor_visible: true,
            lr_margin: false,
            erase_control: false,
            mouse_mode: MouseMode::None,
            mouse_encoding: MouseEncoding::Default,
            focus_reporting: false,
            alt_screen: false,
            save_cursor_only: false,
            mode_1049: false,
            synchronized_output: false,
            application_escape: false,
            bracketed_paste: false,
        }
    }
}

impl Modes {
    /// Get a DEC private mode by number (for DECRQM/DECRPM responses).
    /// Returns `None` for modes koga does not implement at all; such queries
    /// must not be answered as if supported.
    pub fn get_dec(&self, mode: u16) -> Option<bool> {
        Some(match mode {
            1 => self.cursor_keys_application,
            2 => self.ansi_mode,
            3 => self.deccolm,
            4 => self.smooth_scroll,
            5 => self.reverse_video,
            6 => self.origin,
            7 => self.autowrap,
            8 => self.auto_repeat,
            9 => self.mouse_mode == MouseMode::X10,
            25 => self.cursor_visible,
            66 => self.keypad_application,
            67 => self.num_lock,
            69 => return None, // DECLRMM/DECSLRM margins unsupported
            87 => self.erase_control,
            1004 => self.focus_reporting,
            1047 => self.alt_screen,
            1048 => self.save_cursor_only,
            1049 => self.mode_1049,
            2004 => self.bracketed_paste,
            2026 => self.synchronized_output,
            1000 => self.mouse_mode == MouseMode::Normal,
            1002 => self.mouse_mode == MouseMode::ButtonEvent,
            1003 => self.mouse_mode == MouseMode::AnyEvent,
            1005 => self.mouse_encoding == MouseEncoding::Utf8,
            1006 => self.mouse_encoding == MouseEncoding::Sgr,
            1015 => self.mouse_encoding == MouseEncoding::Urxvt,
            1016 => self.mouse_encoding == MouseEncoding::SgrPixels,
            1001 => return None, // highlight tracking unsupported
            _ => return None,
        })
    }

    /// Set a DEC private mode. Returns false if the mode is not implemented.
    pub fn set_dec(&mut self, mode: u16, value: bool) -> bool {
        match mode {
            1 => self.cursor_keys_application = value,
            2 => self.ansi_mode = value,
            3 => self.deccolm = value,
            4 => self.smooth_scroll = value,
            5 => self.reverse_video = value,
            6 => self.origin = value,
            7 => self.autowrap = value,
            8 => self.auto_repeat = value,
            9 => {
                self.mouse_mode = if value {
                    MouseMode::X10
                } else {
                    MouseMode::None
                }
            }
            25 => self.cursor_visible = value,
            66 => self.keypad_application = value,
            67 => self.num_lock = value,
            69 => return false, // DECLRMM/DECSLRM margins unsupported
            87 => self.erase_control = value,
            1004 => self.focus_reporting = value,
            1047 => self.alt_screen = value,
            1048 => self.save_cursor_only = value,
            1049 => self.mode_1049 = value,
            2004 => self.bracketed_paste = value,
            2026 => self.synchronized_output = value,
            1000 => {
                self.mouse_mode = if value {
                    MouseMode::Normal
                } else if self.mouse_mode == MouseMode::Normal {
                    MouseMode::None
                } else {
                    self.mouse_mode
                }
            }
            1002 => {
                self.mouse_mode = if value {
                    MouseMode::ButtonEvent
                } else if self.mouse_mode == MouseMode::ButtonEvent {
                    MouseMode::None
                } else {
                    self.mouse_mode
                }
            }
            1003 => {
                self.mouse_mode = if value {
                    MouseMode::AnyEvent
                } else if self.mouse_mode == MouseMode::AnyEvent {
                    MouseMode::None
                } else {
                    self.mouse_mode
                }
            }
            1005 => {
                if value {
                    self.mouse_encoding = MouseEncoding::Utf8
                } else if self.mouse_encoding == MouseEncoding::Utf8 {
                    self.mouse_encoding = MouseEncoding::Default
                }
            }
            1006 => {
                if value {
                    self.mouse_encoding = MouseEncoding::Sgr
                } else if self.mouse_encoding == MouseEncoding::Sgr {
                    self.mouse_encoding = MouseEncoding::Default
                }
            }
            1015 => {
                if value {
                    self.mouse_encoding = MouseEncoding::Urxvt
                } else if self.mouse_encoding == MouseEncoding::Urxvt {
                    self.mouse_encoding = MouseEncoding::Default
                }
            }
            1016 => {
                if value {
                    self.mouse_encoding = MouseEncoding::SgrPixels
                } else if self.mouse_encoding == MouseEncoding::SgrPixels {
                    self.mouse_encoding = MouseEncoding::Default
                }
            }
            _ => return false,
        }
        true
    }

    /// Get an ANSI mode by number (for DECRQM).
    pub fn get_ansi(&self, mode: u16) -> Option<bool> {
        match mode {
            4 => Some(self.insert),
            20 => Some(self.line_feed_new_line),
            _ => None,
        }
    }

    pub fn set_ansi(&mut self, mode: u16, value: bool) -> bool {
        match mode {
            4 => self.insert = value,
            20 => self.line_feed_new_line = value,
            _ => return false,
        }
        true
    }

    /// DECSTR soft reset: restore default modes (subset per DEC STD 070).
    pub fn soft_reset(&mut self) {
        let bracketed = self.bracketed_paste;
        let mouse_mode = self.mouse_mode;
        let mouse_encoding = self.mouse_encoding;
        *self = Modes::default();
        // DECSTR does not reset these xterm extensions.
        self.bracketed_paste = bracketed;
        self.mouse_mode = mouse_mode;
        self.mouse_encoding = mouse_encoding;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dec_modes_roundtrip() {
        let mut m = Modes::default();
        assert_eq!(m.get_dec(6), Some(false)); // DECOM default reset
        assert!(m.set_dec(6, true));
        assert_eq!(m.get_dec(6), Some(true));
        assert_eq!(m.get_dec(7), Some(true)); // DECAWM default set
        assert!(m.set_dec(1047, true));
        assert_eq!(m.get_dec(1047), Some(true));
        assert_eq!(m.get_dec(1048), Some(false));
        assert_eq!(m.get_dec(1049), Some(false));
        assert!(m.set_dec(1048, true));
        assert!(m.set_dec(1049, true));
        assert_eq!(m.get_dec(1048), Some(true));
        assert_eq!(m.get_dec(1049), Some(true));
        assert_eq!(m.get_dec(9999), None);
        assert!(!m.set_dec(9999, true));
    }

    #[test]
    fn mouse_modes_are_exclusive() {
        let mut m = Modes::default();
        m.set_dec(1002, true);
        assert_eq!(m.mouse_mode, MouseMode::ButtonEvent);
        m.set_dec(1003, true);
        assert_eq!(m.mouse_mode, MouseMode::AnyEvent);
        m.set_dec(1003, false);
        assert_eq!(m.mouse_mode, MouseMode::None);
    }

    #[test]
    fn soft_reset_preserves_bracketed_paste() {
        let mut m = Modes::default();
        m.set_dec(2004, true);
        m.set_dec(6, true); // DECOM
        m.soft_reset();
        assert!(m.bracketed_paste);
        assert!(!m.origin);
        assert!(m.autowrap);
    }

    #[test]
    fn unimplemented_mode_not_reported_as_supported() {
        let mut m = Modes::default();
        // Highlight mouse tracking and left/right margins are not implemented:
        // DECRQM must not claim support, and setting them must not change that.
        assert_eq!(m.get_dec(1001), None);
        assert_eq!(m.get_dec(69), None);
        assert!(!m.set_dec(69, true));
        assert_eq!(m.get_dec(69), None);
        assert!(!m.lr_margin);
    }
}
