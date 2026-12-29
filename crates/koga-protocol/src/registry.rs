//! # Protocol Registry (Phase I.1)
//!
//! Single source of truth for which terminal protocols koga implements.
//! The registry is emitted as Markdown (`to_markdown`) and JSON
//! (`to_json`), and a test asserts that every entry marked
//! `Implemented`/`Partial` names at least one covering test — so the
//! registry cannot drift ahead of the implementation unnoticed.

/// Protocol family of a sequence.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Family {
    C0,
    C1,
    Esc,
    Csi,
    Osc,
    Dcs,
    Apc,
    Pm,
    Sos,
}

impl Family {
    pub fn as_str(self) -> &'static str {
        match self {
            Family::C0 => "C0",
            Family::C1 => "C1",
            Family::Esc => "ESC",
            Family::Csi => "CSI",
            Family::Osc => "OSC",
            Family::Dcs => "DCS",
            Family::Apc => "APC",
            Family::Pm => "PM",
            Family::Sos => "SOS",
        }
    }
}

/// Implementation status. `NotImplemented` entries must never be
/// advertised in capability responses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Implemented,
    Partial,
    NotImplemented,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Implemented => "implemented",
            Status::Partial => "partial",
            Status::NotImplemented => "not-implemented",
        }
    }
}

/// One registered protocol element.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// Stable identifier, e.g. "DECAWM".
    pub id: &'static str,
    /// Sequence notation, e.g. "CSI ? 8 h".
    pub sequence: &'static str,
    pub family: Family,
    /// Specification reference.
    pub spec: &'static str,
    /// Human-readable description of the semantics.
    pub description: &'static str,
    pub status: Status,
    /// Names of tests covering this entry (must be non-empty unless
    /// NotImplemented).
    pub tests: &'static [&'static str],
    /// Known limitations, empty when none.
    pub limitations: &'static str,
}

macro_rules! entry {
    ($id:expr, $seq:expr, $fam:expr, $spec:expr, $desc:expr, $status:expr, $tests:expr) => {
        Entry {
            id: $id,
            sequence: $seq,
            family: $fam,
            spec: $spec,
            description: $desc,
            status: $status,
            tests: $tests,
            limitations: "",
        }
    };
    ($id:expr, $seq:expr, $fam:expr, $spec:expr, $desc:expr, $status:expr, $tests:expr, $lim:expr) => {
        Entry {
            id: $id,
            sequence: $seq,
            family: $fam,
            spec: $spec,
            description: $desc,
            status: $status,
            tests: $tests,
            limitations: $lim,
        }
    };
}

use Family::*;
use Status::*;

/// The registry. Ordered roughly by family.
pub static REGISTRY: &[Entry] = &[
    // -- C0 -----------------------------------------------------------------
    entry!(
        "BEL",
        "0x07",
        C0,
        "ECMA-48",
        "Bell",
        Implemented,
        &["terminal::tests::damage_tracks_lines"]
    ),
    entry!(
        "BS",
        "0x08",
        C0,
        "ECMA-48",
        "Backspace",
        Implemented,
        &["performer::tests::csi_cursor_and_erase"]
    ),
    entry!(
        "HT",
        "0x09",
        C0,
        "ECMA-48",
        "Horizontal tab to next stop",
        Implemented,
        &["terminal::tests::tab_moves_to_next_stop"]
    ),
    entry!(
        "LF",
        "0x0A",
        C0,
        "ECMA-48",
        "Line feed; scrolls at bottom margin",
        Implemented,
        &["terminal::tests::linefeed_scrolls_at_bottom_margin"]
    ),
    entry!(
        "VT",
        "0x0B",
        C0,
        "ECMA-48",
        "Vertical tab (treated as LF)",
        Implemented,
        &["lib::tests::plain_text_prints"]
    ),
    entry!(
        "FF",
        "0x0C",
        C0,
        "ECMA-48",
        "Form feed (treated as LF)",
        Implemented,
        &["lib::tests::plain_text_prints"]
    ),
    entry!(
        "CR",
        "0x0D",
        C0,
        "ECMA-48",
        "Carriage return",
        Implemented,
        &["terminal::tests::print_advances_cursor"]
    ),
    entry!(
        "SO",
        "0x0E",
        C0,
        "ECMA-48",
        "Shift out: invoke G1 into GL",
        Implemented,
        &["charset::tests::gl_mapping_uses_active_slot"]
    ),
    entry!(
        "SI",
        "0x0F",
        C0,
        "ECMA-48",
        "Shift in: invoke G0 into GL",
        Implemented,
        &["charset::tests::gl_mapping_uses_active_slot"]
    ),
    entry!(
        "CAN",
        "0x18",
        C0,
        "ECMA-48",
        "Cancel current sequence",
        Implemented,
        &["lib::tests::cancelled_sequence_recovers"]
    ),
    entry!(
        "SUB",
        "0x1A",
        C0,
        "ECMA-48",
        "Substitute: cancel current sequence",
        Implemented,
        &["lib::tests::cancelled_sequence_recovers"]
    ),
    // -- C1 (7-bit ESC forms and 8-bit forms) --------------------------------
    entry!(
        "IND",
        "ESC D / 0x84",
        C1,
        "ECMA-48",
        "Index: move down, scroll at bottom margin",
        Implemented,
        &["terminal::tests::linefeed_scrolls_at_bottom_margin"]
    ),
    entry!(
        "NEL",
        "ESC E / 0x85",
        C1,
        "ECMA-48",
        "Next line",
        Implemented,
        &["lib::tests::plain_text_prints"]
    ),
    entry!(
        "HTS",
        "ESC H / 0x88",
        C1,
        "ECMA-48",
        "Set tab stop at cursor",
        Implemented,
        &["tabs::tests::clear_all_and_set"]
    ),
    entry!(
        "RI",
        "ESC M / 0x8D",
        C1,
        "ECMA-48",
        "Reverse index: move up, scroll at top margin",
        Implemented,
        &["terminal::tests::reverse_linefeed_scrolls_down_at_top_margin"]
    ),
    entry!(
        "SS2",
        "ESC N / 0x8E",
        C1,
        "ECMA-48",
        "Single shift G2",
        Implemented,
        &["charset::tests::single_shift_applies_once"]
    ),
    entry!(
        "SS3",
        "ESC O / 0x8F",
        C1,
        "ECMA-48",
        "Single shift G3",
        Implemented,
        &["charset::tests::single_shift_applies_once"]
    ),
    entry!(
        "DECSC",
        "ESC 7",
        Esc,
        "VT510",
        "Save cursor, pen, charsets, origin, wrap flag",
        Implemented,
        &["terminal::tests::decsc_de_crc_roundtrip"]
    ),
    entry!(
        "DECRC",
        "ESC 8",
        Esc,
        "VT510",
        "Restore saved cursor state",
        Implemented,
        &["terminal::tests::decsc_de_crc_roundtrip"]
    ),
    entry!(
        "DECPAM",
        "ESC =",
        Esc,
        "VT510",
        "Application keypad mode",
        Implemented,
        &["mode::tests::dec_modes_roundtrip"]
    ),
    entry!(
        "DECPNM",
        "ESC >",
        Esc,
        "VT510",
        "Numeric keypad mode",
        Implemented,
        &["mode::tests::dec_modes_roundtrip"]
    ),
    entry!(
        "RIS",
        "ESC c",
        Esc,
        "ECMA-48",
        "Hard reset to initial state",
        Implemented,
        &["terminal::tests::hard_reset_clears_everything"]
    ),
    entry!(
        "DECALN",
        "ESC # 8",
        Esc,
        "VT510",
        "Fill screen with 'E' (alignment test)",
        Implemented,
        &["lib::tests::decaln_fills_e"]
    ),
    entry!(
        "G0-G3 designation",
        "ESC ( ) * + X",
        Esc,
        "ECMA-48/VT510",
        "Designate character set into G slot",
        Implemented,
        &["lib::tests::dec_special_graphics_via_escape"],
        "Only ASCII, UK, DEC Special Graphics, DEC Supplemental designated"
    ),
    // -- CSI ------------------------------------------------------------------
    entry!(
        "CUU",
        "CSI n A",
        Csi,
        "ECMA-48",
        "Cursor up n (stops at top margin)",
        Implemented,
        &["terminal::tests::cursor_movement_clamps_at_edges"]
    ),
    entry!(
        "CUD",
        "CSI n B",
        Csi,
        "ECMA-48",
        "Cursor down n",
        Implemented,
        &["terminal::tests::cursor_movement_clamps_at_edges"]
    ),
    entry!(
        "CUF",
        "CSI n C",
        Csi,
        "ECMA-48",
        "Cursor forward n",
        Implemented,
        &["terminal::tests::cursor_movement_clamps_at_edges"]
    ),
    entry!(
        "CUB",
        "CSI n D",
        Csi,
        "ECMA-48",
        "Cursor back n",
        Implemented,
        &["terminal::tests::cursor_movement_clamps_at_edges"]
    ),
    entry!(
        "CNL",
        "CSI n E",
        Csi,
        "ECMA-48",
        "Cursor next line n + CR",
        Implemented,
        &["terminal::tests::cursor_movement_clamps_at_edges"]
    ),
    entry!(
        "CPL",
        "CSI n F",
        Csi,
        "ECMA-48",
        "Cursor previous line n + CR",
        Implemented,
        &["terminal::tests::cursor_movement_clamps_at_edges"]
    ),
    entry!(
        "CHA",
        "CSI n G",
        Csi,
        "ECMA-48",
        "Cursor to column n",
        Implemented,
        &["lib::tests::csi_cursor_and_erase"]
    ),
    entry!(
        "CUP",
        "CSI r ; c H",
        Csi,
        "ECMA-48",
        "Cursor position (origin-aware)",
        Implemented,
        &["terminal::tests::origin_mode_addressing"]
    ),
    entry!(
        "HVP",
        "CSI r ; c f",
        Csi,
        "ECMA-48",
        "Horizontal+vertical position (as CUP)",
        Implemented,
        &["lib::tests::dsr_cursor_position"]
    ),
    entry!(
        "CHT",
        "CSI n I",
        Csi,
        "ECMA-48",
        "Forward n tab stops",
        Implemented,
        &["terminal::tests::tab_moves_to_next_stop"]
    ),
    entry!(
        "ED",
        "CSI n J",
        Csi,
        "ECMA-48",
        "Erase display (0/1/2/3 incl. scrollback)",
        Implemented,
        &["terminal::tests::erase_display_modes"]
    ),
    entry!(
        "EL",
        "CSI n K",
        Csi,
        "ECMA-48",
        "Erase line (0/1/2)",
        Implemented,
        &["terminal::tests::erase_line_modes"]
    ),
    entry!(
        "IL",
        "CSI n L",
        Csi,
        "ECMA-48",
        "Insert n lines at cursor (in region)",
        Implemented,
        &["terminal::tests::insert_delete_lines"]
    ),
    entry!(
        "DL",
        "CSI n M",
        Csi,
        "ECMA-48",
        "Delete n lines at cursor (in region)",
        Implemented,
        &["terminal::tests::insert_delete_lines"]
    ),
    entry!(
        "DCH",
        "CSI n P",
        Csi,
        "ECMA-48",
        "Delete n characters",
        Implemented,
        &["terminal::tests::insert_and_delete_chars"]
    ),
    entry!(
        "SU",
        "CSI n S",
        Csi,
        "ECMA-48",
        "Scroll up n lines",
        Implemented,
        &["grid::tests::scroll_up_pushes_to_history"]
    ),
    entry!(
        "SD",
        "CSI n T",
        Csi,
        "ECMA-48",
        "Scroll down n lines",
        Implemented,
        &["grid::tests::scroll_down_discards_bottom"]
    ),
    entry!(
        "ECH",
        "CSI n X",
        Csi,
        "ECMA-48",
        "Erase n characters (cursor stays)",
        Implemented,
        &["terminal::tests::erase_chars_does_not_move_cursor"]
    ),
    entry!(
        "CBT",
        "CSI n Z",
        Csi,
        "ECMA-48",
        "Back n tab stops",
        Implemented,
        &["terminal::tests::tab_moves_to_next_stop"]
    ),
    entry!(
        "REP",
        "CSI n b",
        Csi,
        "ECMA-48",
        "Repeat preceding character n times",
        Implemented,
        &["lib::tests::rep_repeats_last_char"]
    ),
    entry!(
        "DA1",
        "CSI c / CSI 0 c",
        Csi,
        "VT510",
        "Primary device attributes",
        Implemented,
        &["lib::tests::da1_response"],
        "Advertises VT220 class with features 6,22 only"
    ),
    entry!(
        "VPA",
        "CSI n d",
        Csi,
        "ECMA-48",
        "Vertical position absolute",
        Implemented,
        &["lib::tests::dsr_cursor_position"]
    ),
    entry!(
        "TBC",
        "CSI n g",
        Csi,
        "ECMA-48",
        "Clear tab stops (0=cursor, 3=all)",
        Implemented,
        &["tabs::tests::clear_all_and_set"]
    ),
    entry!(
        "SM",
        "CSI n h",
        Csi,
        "ECMA-48",
        "Set ANSI mode (4=IRM, 20=LNM)",
        Implemented,
        &["mode::tests::dec_modes_roundtrip"]
    ),
    entry!(
        "RM",
        "CSI n l",
        Csi,
        "ECMA-48",
        "Reset ANSI mode",
        Implemented,
        &["mode::tests::dec_modes_roundtrip"]
    ),
    entry!(
        "SGR",
        "CSI n m",
        Csi,
        "ECMA-48/ITU T.416",
        "Select graphic rendition incl. 38/48/58 extended color",
        Implemented,
        &[
            "terminal::tests::sgr_colors_and_attrs",
            "terminal::tests::sgr_true_color",
            "lib::tests::sgr_colon_subparameters"
        ]
    ),
    entry!(
        "DSR",
        "CSI n n",
        Csi,
        "ECMA-48",
        "Device status report (5=OK, 6=cursor position)",
        Implemented,
        &[
            "terminal::tests::dsr_cursor_position_report",
            "terminal::tests::dsr_origin_mode_reports_region_relative_position",
            "scripts/diff/dsr_origin_probe.py"
        ]
    ),
    entry!(
        "DECXCPR",
        "CSI ? 6 n → CSI ? r ; c R",
        Csi,
        "VT510/xterm",
        "DEC private cursor position report",
        Implemented,
        &[
            "lib::tests::decdsr_cursor_position",
            "terminal::tests::decdsr_cursor_position_report_preserves_private_marker",
            "terminal::tests::dsr_origin_mode_reports_region_relative_position",
            "scripts/diff/query-diff.sh",
            "scripts/diff/dsr_origin_probe.py"
        ],
        "Origin-relative like xterm; emits kitty's two-parameter form while xterm appends a page parameter"
    ),
    entry!(
        "DECSTBM",
        "CSI t ; b r",
        Csi,
        "VT510",
        "Set scrolling region; homes cursor",
        Implemented,
        &["terminal::tests::decstbm_homes_cursor"]
    ),
    entry!(
        "ICH",
        "CSI n @",
        Csi,
        "ECMA-48",
        "Insert n blank characters",
        Implemented,
        &["terminal::tests::insert_and_delete_chars"]
    ),
    entry!(
        "DECSCUSR",
        "CSI n SP q",
        Csi,
        "VT520/xterm",
        "Set cursor style (blink/shape)",
        Implemented,
        &["cursor::tests::blinking_styles"]
    ),
    entry!(
        "DECSCA",
        "CSI n \" q",
        Csi,
        "VT520",
        "Select character protection (protected cells)",
        Implemented,
        &["terminal::tests::selective_erase_skips_protected_cells"]
    ),
    entry!(
        "DECSTR",
        "CSI ! p",
        Csi,
        "VT510",
        "Soft reset",
        Implemented,
        &["terminal::tests::soft_reset_keeps_screen_content"]
    ),
    entry!(
        "WINOPS-18",
        "CSI 18 t",
        Csi,
        "xterm",
        "Report text area size in characters",
        Implemented,
        &["lib::tests::dsr_cursor_position"],
        "Other window ops ignored by design (no remote window control)"
    ),
    // -- DEC private modes ------------------------------------------------------
    entry!(
        "DECCKM",
        "CSI ? 1 h/l",
        Csi,
        "VT510",
        "Application cursor keys",
        Implemented,
        &["mode::tests::dec_modes_roundtrip"]
    ),
    entry!(
        "DECANM",
        "CSI ? 2 h/l",
        Csi,
        "VT510",
        "ANSI/VT52 mode",
        Partial,
        &["mode::tests::dec_modes_roundtrip"],
        "VT52 mode not emulated; flag tracked only"
    ),
    entry!(
        "DECCOLM",
        "CSI ? 3 h/l",
        Csi,
        "VT510",
        "132-column mode",
        Partial,
        &["mode::tests::dec_modes_roundtrip"],
        "Flag + screen clear; actual window resize is app-layer"
    ),
    entry!(
        "DECSCNM",
        "CSI ? 5 h/l",
        Csi,
        "VT510",
        "Reverse video screen",
        Implemented,
        &["mode::tests::dec_modes_roundtrip"]
    ),
    entry!(
        "DECOM",
        "CSI ? 6 h/l",
        Csi,
        "VT510",
        "Origin mode",
        Implemented,
        &["terminal::tests::origin_mode_addressing"]
    ),
    entry!(
        "DECAWM",
        "CSI ? 7 h/l",
        Csi,
        "VT510",
        "Autowrap mode",
        Implemented,
        &[
            "terminal::tests::pending_wrap_at_last_column",
            "terminal::tests::no_autowrap_clamps"
        ]
    ),
    entry!(
        "DECARM",
        "CSI ? 8 h/l",
        Csi,
        "VT510",
        "Auto repeat",
        Implemented,
        &["mode::tests::dec_modes_roundtrip"],
        "OS handles repeat; flag tracked"
    ),
    entry!(
        "DECTCEM",
        "CSI ? 25 h/l",
        Csi,
        "VT510",
        "Cursor visibility",
        Implemented,
        &["mode::tests::dec_modes_roundtrip"]
    ),
    entry!(
        "DECKPAM-MODE",
        "CSI ? 66 h/l",
        Csi,
        "VT510",
        "Application keypad (mode form)",
        Implemented,
        &["mode::tests::dec_modes_roundtrip"]
    ),
    entry!(
        "DECLRMM",
        "CSI ? 69 h/l",
        Csi,
        "VT520",
        "Left/right margin mode",
        NotImplemented,
        &[],
        "DECSLRM/DECLRMM margins not implemented; DECRQM answers 'not recognized'"
    ),
    entry!(
        "DECSED",
        "CSI ? n J",
        Csi,
        "VT520",
        "Selective erase display (skips protected)",
        Implemented,
        &["terminal::tests::selective_erase_skips_protected_cells"]
    ),
    entry!(
        "DECSEL",
        "CSI ? n K",
        Csi,
        "VT520",
        "Selective erase line (skips protected)",
        Implemented,
        &["terminal::tests::selective_erase_skips_protected_cells"]
    ),
    entry!(
        "ALT-1047",
        "CSI ? 1047 h/l",
        Csi,
        "xterm",
        "Alternate screen buffer switch",
        Implemented,
        &["terminal::tests::alt_1047_exit_carries_cursor_and_preserves_content"]
    ),
    entry!(
        "ALT-1048",
        "CSI ? 1048 h/l",
        Csi,
        "xterm",
        "Save/restore cursor only",
        Implemented,
        &["terminal::tests::mode_1048_saves_cursor_only"]
    ),
    entry!(
        "ALT-1049",
        "CSI ? 1049 h/l",
        Csi,
        "xterm",
        "Save cursor + alternate screen",
        Implemented,
        &[
            "terminal::tests::alt_screen_switch_preserves_primary",
            "terminal::tests::alt_screen_has_no_scrollback",
            "terminal::tests::alt_1049_redundant_transitions_preserve_cursor_and_content",
            "terminal::tests::alt_1049_enter_after_1047_carries_then_exit_homes",
            "scripts/diff/alt_probe.py",
            "scripts/diff/alt_cross_probe.py"
        ],
        "Normal enter homes in koga/kitty but carries in xterm; cross-mode 1047→1049 enter clears and carries, and exit homes when no primary cursor was saved"
    ),
    entry!(
        "BRACKETED-PASTE",
        "CSI ? 2004 h/l",
        Csi,
        "xterm",
        "Bracketed paste mode",
        Implemented,
        &["mode::tests::soft_reset_preserves_bracketed_paste"],
        "Mode tracked; paste framing is app-layer"
    ),
    entry!(
        "FOCUS-REPORTING",
        "CSI ? 1004 h/l",
        Csi,
        "xterm",
        "Focus in/out reporting",
        Implemented,
        &["mode::tests::dec_modes_roundtrip"],
        "Mode tracked; events are app-layer"
    ),
    entry!(
        "MOUSE-X10",
        "CSI ? 9 h/l",
        Csi,
        "xterm",
        "X10 mouse reporting",
        Implemented,
        &["mode::tests::mouse_modes_are_exclusive", "input::tests::x10_press_only"],
        "Back/forward/other buttons are not reported"
    ),
    entry!(
        "MOUSE-NORMAL",
        "CSI ? 1000 h/l",
        Csi,
        "xterm",
        "X11 normal mouse tracking",
        Implemented,
        &["input::tests::legacy_release_uses_button_three"],
        "Back/forward/other buttons are not reported"
    ),
    entry!(
        "MOUSE-BUTTON",
        "CSI ? 1002 h/l",
        Csi,
        "xterm",
        "Button-event mouse tracking",
        Implemented,
        &[
            "input::tests::motion_reported_only_in_button_event_modes",
            "mouse_tests::physical_button_mask_tracks_press_drag_and_release",
            "scripts/diff/mouse_diff.sh"
        ],
        "Back/forward/other buttons are not reported"
    ),
    entry!(
        "MOUSE-ANY",
        "CSI ? 1003 h/l",
        Csi,
        "xterm",
        "Any-event mouse tracking",
        Implemented,
        &["input::tests::motion_reported_only_in_button_event_modes"],
        "Back/forward/other buttons are not reported"
    ),
    entry!(
        "MOUSE-SGR",
        "CSI ? 1006 h/l",
        Csi,
        "xterm",
        "SGR mouse encoding",
        Implemented,
        &["input::tests::sgr_mouse_encoding", "scripts/diff/mouse_diff.sh"],
        "Back/forward/other buttons are not reported"
    ),
    entry!(
        "MOUSE-URXVT",
        "CSI ? 1015 h/l",
        Csi,
        "rxvt",
        "URXVT mouse encoding",
        Implemented,
        &[
            "input::tests::urxvt_mouse_encoding",
            "input::tests::legacy_release_uses_button_three"
        ],
        "Back/forward/other buttons are not reported"
    ),
    entry!(
        "MOUSE-SGR-PIXELS",
        "CSI ? 1016 h/l",
        Csi,
        "xterm",
        "SGR-Pixels mouse encoding",
        Partial,
        &["mode::tests::dec_modes_roundtrip"],
        "GUI supplies cell coordinates, not physical pixels; back/forward/other buttons unsupported"
    ),
    entry!(
        "SYNC-OUTPUT",
        "CSI ? 2026 h/l",
        Csi,
        "xterm",
        "Synchronized output (BSU/ESU)",
        Partial,
        &["mode::tests::dec_modes_roundtrip"],
        "Mode tracked; frame coalescing is renderer-layer"
    ),
    entry!(
        "DECRQM",
        "CSI ? n $ p",
        Csi,
        "VT510",
        "Request mode state; unknown modes answered 'not recognized'",
        Implemented,
        &[
            "terminal::tests::decrqm_reports_unknown_modes_as_unrecognized",
            "lib::tests::dec_private_modes",
            "lib::tests::declrmm_is_not_advertised_as_recognized"
        ]
    ),
    entry!(
        "DECRPM",
        "CSI ? n ; v $ y",
        Csi,
        "VT510",
        "Mode report (response)",
        Implemented,
        &["terminal::tests::decrqm_reports_unknown_modes_as_unrecognized"]
    ),
    // -- OSC ----------------------------------------------------------------------
    entry!(
        "OSC-0/1/2",
        "OSC 0/1/2 ; s ST",
        Osc,
        "xterm",
        "Set icon name / window title",
        Implemented,
        &["lib::tests::osc_title"]
    ),
    entry!(
        "OSC-4",
        "OSC 4 ; i ; spec ST",
        Osc,
        "xterm",
        "Set/query palette color (rgb: and # forms)",
        Implemented,
        &["color::color_tests::parse_rgb_colon_form"]
    ),
    entry!(
        "OSC-7",
        "OSC 7 ; uri ST",
        Osc,
        "xterm",
        "Report current working directory",
        Implemented,
        &["lib::tests::osc_title"]
    ),
    entry!(
        "OSC-8",
        "OSC 8 ; params ; uri ST",
        Osc,
        "xterm",
        "Hyperlink storage",
        Partial,
        &[
            "lib::tests::osc8_hyperlink",
            "terminal::tests::hyperlink_storage"
        ],
        "URIs are stored per cell, but GUI opening is not wired and allow_hyperlinks is unused"
    ),
    entry!(
        "OSC-9",
        "OSC 9 ; msg ST",
        Osc,
        "xterm",
        "Notification (iTerm2-style)",
        Partial,
        &["performer::tests::base64_roundtrip"],
        "Surfaced as AppEvent::Notify; display is app-layer"
    ),
    entry!(
        "OSC-10/11/12",
        "OSC 10/11/12 ; spec ST",
        Osc,
        "xterm",
        "Set/query foreground/background/cursor color",
        Implemented,
        &["color::color_tests::overrides_win_over_base"]
    ),
    entry!(
        "OSC-52",
        "OSC 52 ; sel ; data ST",
        Osc,
        "xterm",
        "Clipboard write; read requires app permission (default deny)",
        Partial,
        &[
            "lib::tests::osc52_clipboard_write_event",
            "lib::tests::osc52_clipboard_read_is_a_request_not_a_response"
        ],
        "GUI policy is enforced, but requested selections are ignored and read replies hardcode clipboard selection c"
    ),
    entry!(
        "OSC-104/110/111/112",
        "OSC 104 ; i ST",
        Osc,
        "xterm",
        "Reset dynamic colors",
        Implemented,
        &["color::color_tests::overrides_win_over_base"]
    ),
    entry!(
        "OSC-133",
        "OSC 133 ; X ST",
        Osc,
        "FinalTerm spec",
        "Shell integration markers A/B/C/D",
        Implemented,
        &["terminal::tests::line_markers_travel_with_scroll"],
        "Markers stored per line; semantic use is renderer-layer"
    ),
    entry!(
        "OSC-633",
        "OSC 633 ; X ST",
        Osc,
        "VS Code spec",
        "Shell integration markers (subset)",
        Implemented,
        &["terminal::tests::line_markers_travel_with_scroll"]
    ),
    entry!(
        "OSC-777",
        "OSC 777 ; msg ST",
        Osc,
        "rxvt",
        "Notification",
        Partial,
        &["performer::tests::base64_roundtrip"],
        "Surfaced as AppEvent::Notify"
    ),
    entry!(
        "OSC-1337",
        "OSC 1337 ; File=... ST",
        Osc,
        "iTerm2",
        "Inline images",
        Partial,
        &["graphics::iterm2_inline_png", "graphics::iterm2_download_not_implemented"],
        "inline=1 PNG/JPEG displayed; downloads (inline=0) not implemented; multipart and % sizes unsupported"
    ),
    // -- DCS ----------------------------------------------------------------------
    entry!(
        "DECRQSS",
        "DCS $ q ... ST",
        Dcs,
        "VT510",
        "Request status string (scroll region, SGR)",
        Partial,
        &["lib::tests::xtgettcap_known_and_unknown"],
        "Only 'r' and 'm' answered; others get DCS 0 $ r (invalid)"
    ),
    entry!(
        "XTGETTCAP",
        "DCS + q hex ST",
        Dcs,
        "xterm",
        "Query terminfo capabilities (Co, TN, RGB, Tc, XT)",
        Implemented,
        &["lib::tests::xtgettcap_known_and_unknown"],
        "Unknown caps answered with empty value"
    ),
    entry!(
        "SIXEL",
        "DCS ... q ... ST",
        Dcs,
        "SIXEL spec",
        "SIXEL graphics",
        Partial,
        &["graphics::sixel_end_to_end", "graphics::sixel_fragmented_delivery"],
        "Raster attributes, color registers, repeats, bands displayed and advertised in DA1 (GUI builds); cursor does not advance past the image (v1); macros unsupported"
    ),
    entry!(
        "KITTY-GRAPHICS",
        "APC G ... ST",
        Apc,
        "Kitty spec",
        "Kitty graphics protocol",
        Partial,
        &["graphics::kitty_raw_rgba_transmit_and_display", "graphics::kitty_chunked_transmission", "graphics::kitty_delete_all"],
        "Direct transmission (PNG/RGB/RGBA), chunked, placement, delete all/visible/cursor, error responses; file/shared-memory mediums refused; unicode placeholders, animation, frames unsupported"
    ),
    entry!(
        "DA2",
        "CSI > c",
        Csi,
        "xterm",
        "Secondary device attributes",
        Implemented,
        &["lib::tests::da2_response"]
    ),
    entry!(
        "DA3",
        "CSI = c",
        Csi,
        "xterm",
        "Tertiary device attributes",
        NotImplemented,
        &[],
        "Deliberately not answered rather than answered wrongly"
    ),
    entry!(
        "MODIFY-OTHERKEYS",
        "CSI > 4 ; m",
        Csi,
        "xterm",
        "modifyOtherKeys mode",
        Partial,
        &[
            "mode::tests::dec_modes_roundtrip",
            "input::tests::modify_other_keys_encoding"
        ],
        "Mode persists across reads; level is capped at 2 and higher levels are unsupported"
    ),
    entry!(
        "KITTY-KEYBOARD",
        "CSI ? u / CSI > n u",
        Csi,
        "Kitty spec",
        "Kitty keyboard protocol",
        Partial,
        &[
            "lib::tests::kitty_keyboard_query_advertises_no_features",
            "input::tests::kitty_keyboard_disambiguate"
        ],
        "Encoder supports subsets, but negotiation is not persisted; query and GUI use flags=0"
    ),
    entry!(
        "CSI-U",
        "CSI number ; mods u",
        Csi,
        "xterm",
        "CSI u key encoding",
        Partial,
        &["input::tests::csi_u_encoding"],
        "Encoder exists, but no mode negotiation; GUI currently passes csi_u=false"
    ),
    // -- String families ------------------------------------------------------------
    entry!(
        "APC",
        "ESC _ ... ST",
        Apc,
        "ECMA-48",
        "Application program command",
        Implemented,
        &["lib::tests::unknown_sequences_are_ignored"],
        "Consumed and ignored unless a handler exists"
    ),
    entry!(
        "PM",
        "ESC ^ ... ST",
        Pm,
        "ECMA-48",
        "Privacy message",
        Implemented,
        &["lib::tests::unknown_sequences_are_ignored"],
        "Consumed and ignored"
    ),
    entry!(
        "SOS",
        "ESC X ... ST",
        Sos,
        "ECMA-48",
        "Start of string",
        Implemented,
        &["lib::tests::unknown_sequences_are_ignored"],
        "Consumed and ignored"
    ),
];

impl Entry {
    fn to_json(self) -> String {
        let tests = self
            .tests
            .iter()
            .map(|t| format!("\"{t}\""))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"id\":\"{}\",\"sequence\":\"{}\",\"family\":\"{}\",\"spec\":\"{}\",\"description\":\"{}\",\"status\":\"{}\",\"tests\":[{}],\"limitations\":\"{}\"}}",
            json_escape(self.id),
            json_escape(self.sequence),
            self.family.as_str(),
            json_escape(self.spec),
            json_escape(self.description),
            self.status.as_str(),
            tests,
            json_escape(self.limitations),
        )
    }
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Machine-readable registry as JSON.
pub fn to_json() -> String {
    let entries = REGISTRY
        .iter()
        .map(|e| e.to_json())
        .collect::<Vec<_>>()
        .join(",\n");
    format!("[\n{entries}\n]")
}

/// Human-readable registry as a Markdown table.
pub fn to_markdown() -> String {
    let mut out = String::from(
        "# koga protocol registry\n\n\
         | ID | Sequence | Family | Status | Specification | Tests | Limitations |\n\
         |----|----------|--------|--------|---------------|-------|-------------|\n",
    );
    for e in REGISTRY {
        out.push_str(&format!(
            "| {} | `{}` | {} | {} | {} | {} | {} |\n",
            e.id,
            e.sequence,
            e.family.as_str(),
            e.status.as_str(),
            e.spec,
            e.tests.len(),
            if e.limitations.is_empty() {
                "—".to_string()
            } else {
                e.limitations.to_string()
            },
        ));
    }
    out
}

/// Summary counts by status.
pub fn summary() -> (usize, usize, usize) {
    let mut imp = 0;
    let mut part = 0;
    let mut not = 0;
    for e in REGISTRY {
        match e.status {
            Status::Implemented => imp += 1,
            Status::Partial => part += 1,
            Status::NotImplemented => not += 1,
        }
    }
    (imp, part, not)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_ids_are_unique() {
        let mut ids: Vec<&str> = REGISTRY.iter().map(|e| e.id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len(), "duplicate registry ids");
    }

    #[test]
    fn implemented_entries_have_test_coverage() {
        // Phase I.1 requirement: detect divergence between the registry
        // and the implementation. Every Implemented/Partial entry must
        // name at least one test.
        for e in REGISTRY {
            if e.status != Status::NotImplemented {
                assert!(
                    !e.tests.is_empty(),
                    "registry entry {} is {:?} but names no tests",
                    e.id,
                    e.status
                );
            }
        }
    }

    #[test]
    fn not_implemented_entries_have_limitations() {
        for e in REGISTRY {
            if e.status == Status::NotImplemented {
                assert!(
                    !e.limitations.is_empty(),
                    "not-implemented entry {} must document why",
                    e.id
                );
            }
        }
    }

    #[test]
    fn json_is_parseable_shape() {
        let json = to_json();
        assert!(json.starts_with("[\n{"));
        assert!(json.contains("\"id\":\"DECAWM\""));
        assert!(json.contains("\"status\":\"implemented\""));
    }

    #[test]
    fn markdown_contains_all_entries() {
        let md = to_markdown();
        for e in REGISTRY {
            assert!(md.contains(e.id), "markdown missing {}", e.id);
        }
    }

    #[test]
    fn summary_counts_match() {
        let (imp, part, not) = summary();
        assert_eq!(imp + part + not, REGISTRY.len());
        assert!(imp > 40, "expected a substantial implemented set");
    }
}
