//! Encoding tests. Expected values derive from the protocol specs
//! (VT100/VT220 user manuals, xterm ctlseqs, kitty keyboard spec),
//! not from the implementation.

use super::*;
use koga_core::mode::Modes;

fn legacy() -> KeyboardProtocol {
    KeyboardProtocol::Legacy
}

fn modes() -> Modes {
    Modes::default()
}

#[test]
fn plain_char_is_text() {
    let m = modes();
    assert_eq!(
        encode_key(Key::Char('a'), Modifiers::NONE, Some("a"), &m, legacy()),
        Some(b"a".to_vec())
    );
}

#[test]
fn alt_prefixes_escape() {
    let m = modes();
    assert_eq!(
        encode_key(
            Key::Char('x'),
            Modifiers {
                alt: true,
                ..Modifiers::NONE
            },
            Some("x"),
            &m,
            legacy()
        ),
        Some(b"\x1bx".to_vec())
    );
}

#[test]
fn ctrl_letters_are_c0_codes() {
    let m = modes();
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    assert_eq!(
        encode_key(Key::Char('a'), ctrl, None, &m, legacy()),
        Some(vec![0x01])
    );
    assert_eq!(
        encode_key(Key::Char('c'), ctrl, None, &m, legacy()),
        Some(vec![0x03])
    );
    assert_eq!(
        encode_key(Key::Char('d'), ctrl, None, &m, legacy()),
        Some(vec![0x04])
    );
    assert_eq!(
        encode_key(Key::Char('l'), ctrl, None, &m, legacy()),
        Some(vec![0x0c])
    );
    assert_eq!(
        encode_key(Key::Char('z'), ctrl, None, &m, legacy()),
        Some(vec![0x1a])
    );
    assert_eq!(
        encode_key(Key::Char('['), ctrl, None, &m, legacy()),
        Some(vec![0x1b])
    );
    assert_eq!(
        encode_key(Key::Space, ctrl, None, &m, legacy()),
        Some(vec![0x00])
    );
}

#[test]
fn enter_tab_backspace_escape() {
    let m = modes();
    assert_eq!(
        encode_key(Key::Enter, Modifiers::NONE, None, &m, legacy()),
        Some(b"\r".to_vec())
    );
    assert_eq!(
        encode_key(Key::Tab, Modifiers::NONE, None, &m, legacy()),
        Some(b"\t".to_vec())
    );
    assert_eq!(
        encode_key(
            Key::Tab,
            Modifiers {
                shift: true,
                ..Modifiers::NONE
            },
            None,
            &m,
            legacy()
        ),
        Some(b"\x1b[Z".to_vec())
    );
    assert_eq!(
        encode_key(Key::Backspace, Modifiers::NONE, None, &m, legacy()),
        Some(vec![0x7f])
    );
    assert_eq!(
        encode_key(Key::Escape, Modifiers::NONE, None, &m, legacy()),
        Some(vec![0x1b])
    );
}

#[test]
fn arrows_normal_and_application_mode() {
    let mut m = modes();
    // Normal mode: CSI A/B/C/D (VT100 ANSI mode).
    assert_eq!(
        encode_key(Key::Up, Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1b[A".to_vec())
    );
    assert_eq!(
        encode_key(Key::Down, Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1b[B".to_vec())
    );
    assert_eq!(
        encode_key(Key::Left, Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1b[D".to_vec())
    );
    assert_eq!(
        encode_key(Key::Right, Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1b[C".to_vec())
    );
    // Application cursor keys (DECCKM set): SS3 A/B/C/D.
    m.cursor_keys_application = true;
    assert_eq!(
        encode_key(Key::Up, Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1bOA".to_vec())
    );
    assert_eq!(
        encode_key(Key::Left, Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1bOD".to_vec())
    );
}

#[test]
fn modified_arrows_use_csi_1_mod() {
    let m = modes();
    let shift = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::NONE
    };
    assert_eq!(
        encode_key(Key::Up, shift, None, &m, legacy()),
        Some(b"\x1b[1;2A".to_vec())
    );
    assert_eq!(
        encode_key(Key::Up, ctrl, None, &m, legacy()),
        Some(b"\x1b[1;5A".to_vec())
    );
    assert_eq!(
        encode_key(Key::Down, ctrl_shift, None, &m, legacy()),
        Some(b"\x1b[1;6B".to_vec())
    );
}

#[test]
fn function_keys_match_vt220() {
    let m = modes();
    assert_eq!(
        encode_key(Key::F(1), Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1bOP".to_vec())
    );
    assert_eq!(
        encode_key(Key::F(4), Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1bOS".to_vec())
    );
    assert_eq!(
        encode_key(Key::F(5), Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1b[15~".to_vec())
    );
    assert_eq!(
        encode_key(Key::F(12), Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1b[24~".to_vec())
    );
}

#[test]
fn navigation_keys() {
    let m = modes();
    assert_eq!(
        encode_key(Key::Home, Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1b[H".to_vec())
    );
    assert_eq!(
        encode_key(Key::End, Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1b[F".to_vec())
    );
    assert_eq!(
        encode_key(Key::Insert, Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1b[2~".to_vec())
    );
    assert_eq!(
        encode_key(Key::Delete, Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1b[3~".to_vec())
    );
    assert_eq!(
        encode_key(Key::PageUp, Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1b[5~".to_vec())
    );
    assert_eq!(
        encode_key(Key::PageDown, Modifiers::NONE, None, &m, legacy()),
        Some(b"\x1b[6~".to_vec())
    );
}

#[test]
fn csi_u_encoding() {
    let m = modes();
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    // Ctrl+Shift+A: CSI 97;6u (a=97, modifiers 1+1+4=6).
    let cs = Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::NONE
    };
    assert_eq!(
        encode_key(Key::Char('a'), cs, None, &m, KeyboardProtocol::CsiU),
        Some(b"\x1b[97;6u".to_vec())
    );
    assert_eq!(
        encode_key(Key::Char('i'), ctrl, None, &m, KeyboardProtocol::CsiU),
        Some(b"\x1b[105;5u".to_vec())
    );
    // Unmodified keys keep legacy encoding under CSI u.
    assert_eq!(
        encode_key(
            Key::Char('a'),
            Modifiers::NONE,
            Some("a"),
            &m,
            KeyboardProtocol::CsiU
        ),
        Some(b"a".to_vec())
    );
}

#[test]
fn modify_other_keys_encoding() {
    let m = modes();
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    // Ctrl+Space: CSI 27;5;32~
    assert_eq!(
        encode_key(
            Key::Space,
            ctrl,
            None,
            &m,
            KeyboardProtocol::ModifyOtherKeys(2)
        ),
        Some(b"\x1b[27;5;32~".to_vec())
    );
    // Ctrl+Enter: CSI 27;5;13~
    assert_eq!(
        encode_key(
            Key::Enter,
            ctrl,
            None,
            &m,
            KeyboardProtocol::ModifyOtherKeys(2)
        ),
        Some(b"\x1b[27;5;13~".to_vec())
    );
}

#[test]
fn kitty_keyboard_disambiguate() {
    let m = modes();
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    // flags=1 (disambiguate): Ctrl+A -> CSI 97;5u (kitty bits: ctrl=4, +1? no:
    // kitty modifier field is bits+1 encoded as (bits+1)? Spec: modifiers are
    // encoded as 1+bits like xterm. Our kitty_bits returns raw bits; the
    // encoded param uses kitty_bits()+... see implementation note.
    let out = encode_key(Key::Char('a'), ctrl, None, &m, KeyboardProtocol::Kitty(0x1));
    assert!(out.is_some());
    let s = String::from_utf8(out.unwrap()).unwrap();
    assert!(s.starts_with("\x1b[97;"), "kitty encoding: {s}");
    assert!(s.ends_with('u'));
    // Unmodified char with disambiguate: CSI 97u (no legacy).
    let out = encode_key(
        Key::Char('a'),
        Modifiers::NONE,
        None,
        &m,
        KeyboardProtocol::Kitty(0x1),
    );
    assert_eq!(out, Some(b"\x1b[97u".to_vec()));
}

#[test]
fn kitty_functional_keys_keep_legacy_when_unmodified() {
    let m = modes();
    // Without report-all-keys, unmodified arrows keep legacy sequences.
    assert_eq!(
        encode_key(
            Key::Up,
            Modifiers::NONE,
            None,
            &m,
            KeyboardProtocol::Kitty(0x1)
        ),
        Some(b"\x1b[A".to_vec())
    );
}

#[test]
fn ime_commit_text_is_never_key_encoded() {
    let m = modes();
    // Japanese IME commit: the text goes through as UTF-8 bytes even
    // though it could look like multiple key presses.
    let out = encode_key(
        Key::Char('\u{3042}'),
        Modifiers::NONE,
        Some("あ"),
        &m,
        legacy(),
    );
    assert_eq!(out, Some("あ".as_bytes().to_vec()));
    // With Ctrl held, text is NOT sent (shortcut takes over).
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    let out = encode_key(Key::Char('a'), ctrl, Some("あ"), &m, legacy());
    assert_eq!(out, Some(vec![0x01]), "ctrl wins over IME text");
}

#[test]
fn bracketed_paste_framing() {
    assert_eq!(
        bracketed_paste(b"hello", true),
        b"\x1b[200~hello\x1b[201~".to_vec()
    );
    assert_eq!(bracketed_paste(b"hello", false), b"hello".to_vec());
}

#[test]
fn modifier_params_match_xterm() {
    let m = Modifiers {
        shift: true,
        alt: true,
        ctrl: true,
        super_key: true,
    };
    assert_eq!(m.xterm_param(), 1 + 1 + 2 + 4 + 8);
    assert_eq!(Modifiers::NONE.xterm_param(), 1);
    let ctrl_only = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    assert_eq!(ctrl_only.xterm_param(), 5);
}

// -- mouse -------------------------------------------------------------------

fn mouse_modes(mode: MouseMode, enc: MouseEncoding) -> Modes {
    Modes {
        mouse_mode: mode,
        mouse_encoding: enc,
        ..Modes::default()
    }
}

#[test]
fn mouse_reporting_off_by_default() {
    let m = modes();
    assert_eq!(
        encode_mouse(MouseButton::Left, Modifiers::NONE, 0, 0, &m),
        None
    );
}

#[test]
fn x10_press_only() {
    let m = mouse_modes(MouseMode::X10, MouseEncoding::Default);
    // Left press at cell (0,0) -> CSI M space ! " ... cb=0+32=' ', x=1+32='!'
    let out = encode_mouse(MouseButton::Left, Modifiers::NONE, 0, 0, &m).unwrap();
    assert_eq!(out, vec![0x1b, b'[', b'M', 32, 33, 33]);
    // Release is not reportable in X10.
    assert_eq!(
        encode_mouse(MouseButton::Release(0), Modifiers::NONE, 0, 0, &m),
        None
    );
    // Motion is not reportable in X10.
    assert_eq!(
        encode_mouse(MouseButton::Motion(1), Modifiers::NONE, 0, 0, &m),
        None
    );
}

#[test]
fn sgr_mouse_encoding() {
    let m = mouse_modes(MouseMode::Normal, MouseEncoding::Sgr);
    // Left press at col 5 row 3 (0-based) -> CSI <0;6;4M
    let out = encode_mouse(MouseButton::Left, Modifiers::NONE, 5, 3, &m).unwrap();
    assert_eq!(out, b"\x1b[<0;6;4M".to_vec());
    // SGR release preserves button identity and uses lowercase m.
    for (button, expected) in [
        (MouseButton::Release(0), &b"\x1b[<0;6;4m"[..]),
        (MouseButton::Release(1), &b"\x1b[<1;6;4m"[..]),
        (MouseButton::Release(2), &b"\x1b[<2;6;4m"[..]),
    ] {
        let out = encode_mouse(button, Modifiers::NONE, 5, 3, &m).unwrap();
        assert_eq!(out, expected);
    }
    // Wheel up: button 64.
    let out = encode_mouse(MouseButton::WheelUp, Modifiers::NONE, 0, 0, &m).unwrap();
    assert_eq!(out, b"\x1b[<64;1;1M".to_vec());
    // Ctrl+Left: cb = 0|16 = 16.
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    let out = encode_mouse(MouseButton::Left, ctrl, 0, 0, &m).unwrap();
    assert_eq!(out, b"\x1b[<16;1;1M".to_vec());
}

#[test]
fn urxvt_mouse_encoding() {
    let m = mouse_modes(MouseMode::Normal, MouseEncoding::Urxvt);
    let out = encode_mouse(MouseButton::Left, Modifiers::NONE, 5, 3, &m).unwrap();
    assert_eq!(out, b"\x1b[0;6;4M".to_vec());
}

#[test]
fn legacy_release_uses_button_three() {
    let m = mouse_modes(MouseMode::Normal, MouseEncoding::Default);
    let out = encode_mouse(MouseButton::Release(2), Modifiers::NONE, 5, 3, &m).unwrap();
    assert_eq!(out, vec![0x1b, b'[', b'M', 35, 38, 36]);

    let m = mouse_modes(MouseMode::Normal, MouseEncoding::Urxvt);
    let out = encode_mouse(MouseButton::Release(2), Modifiers::NONE, 5, 3, &m).unwrap();
    assert_eq!(out, b"\x1b[3;6;4M".to_vec());
}

#[test]
fn default_encoding_clamps_large_coordinates() {
    let m = mouse_modes(MouseMode::Normal, MouseEncoding::Default);
    // Column 300 is unencodable in the default (byte+32) encoding.
    assert_eq!(
        encode_mouse(MouseButton::Left, Modifiers::NONE, 300, 0, &m),
        None
    );
    // Column 100 is fine.
    assert!(encode_mouse(MouseButton::Left, Modifiers::NONE, 100, 0, &m).is_some());
}

#[test]
fn motion_reported_only_in_button_event_modes() {
    let normal = mouse_modes(MouseMode::Normal, MouseEncoding::Sgr);
    assert_eq!(
        encode_mouse(MouseButton::Motion(1), Modifiers::NONE, 1, 1, &normal),
        None,
        "normal tracking does not report motion"
    );
    let button_event = mouse_modes(MouseMode::ButtonEvent, MouseEncoding::Sgr);
    let out = encode_mouse(MouseButton::Motion(1), Modifiers::NONE, 1, 1, &button_event).unwrap();
    // Motion bit (32) + left button (0) = 32.
    assert_eq!(out, b"\x1b[<32;2;2M".to_vec());
    assert_eq!(
        encode_mouse(MouseButton::Motion(0), Modifiers::NONE, 1, 1, &button_event),
        None,
        "button-event tracking requires a held button"
    );
    let any = mouse_modes(MouseMode::AnyEvent, MouseEncoding::Sgr);
    assert!(encode_mouse(MouseButton::Motion(0), Modifiers::NONE, 1, 1, &any).is_some());
}

#[test]
fn utf8_mouse_encoding() {
    let m = mouse_modes(MouseMode::Normal, MouseEncoding::Utf8);
    let out = encode_mouse(MouseButton::Left, Modifiers::NONE, 0, 0, &m).unwrap();
    assert_eq!(&out[..4], &[0x1b, b'[', b'M', 32]);
    assert_eq!(out.len(), 6, "cb + 2 coords as single-byte UTF-8");
}
