#!/usr/bin/env python3
"""Generate the Phase VII compatibility corpus fixtures.

Each fixture is a raw byte stream replayed identically into kitty
(reference) and koga. A YAML sidecar records classification metadata:
origin, subsystem, relevant specification, required capabilities,
expected behavior, and verification status.

Usage: gen_corpus.py [outdir]   (default: <repo>/compat)
"""
import os
import sys

ESC = b"\x1b"
CSI = ESC + b"["
OSC = ESC + b"]"
DCS = ESC + b"P"
ST = ESC + b"\\"

FIXTURES = []


def fixture(name, data, subsystem, spec, expected, origin="synthetic",
            app="", capabilities="", notes="", pin="", tab_decode="",
            arbitration=""):
    meta = {
        "name": name,
        "origin": origin,
        "application": app,
        "subsystem": subsystem,
        "spec": spec,
        "capabilities": capabilities,
        "expected": expected,
        "notes": notes,
        "verification": "UNTESTED",
    }
    if pin:
        meta["pin"] = pin
    if tab_decode:
        meta["tab_decode"] = tab_decode
    if arbitration:
        meta["arbitration"] = arbitration
    FIXTURES.append({"name": name, "data": data, "metadata": meta})


# --- Parser / CSI ----------------------------------------------------------

fixture(
    "csi-omitted-params",
    b"AAA" + CSI + b"3;4H" + b"X" + CSI + b"H" + b"Y" + CSI + b"2J" + b"Z",
    "parser",
    "ECMA-48 CSI parameter defaults",
    "Omitted CSI params default per-parameter (H -> 1;1, J -> 0). "
    "X at row 3 col 4, Y at row 1 col 1, screen cleared, Z at 1;1.",
    pin="24x80"
)

fixture(
    "csi-colon-sgr",
    CSI + b"38:2::255:0:0m" + b"R" + CSI + b"0m" +
    CSI + b"4:3m" + b"U" + CSI + b"0m" +
    CSI + b"58:5:196m" + b"V" + CSI + b"0m",
    "parser",
    "ITU-T T.416 colon subparameters; xterm ctlseqs SGR",
    "Colon-form truecolor fg, curly underline, and underline color are "
    "accepted; text renders with those attributes.",
)

fixture(
    "sgr-reset-semantics",
    CSI + b"1;31;42m" + b"A" + CSI + b"22m" + b"B" + CSI + b"39m" + b"C" +
    CSI + b"49m" + b"D" + CSI + b"0m" + b"E" + CSI + b"m" + b"F",
    "parser",
    "ECMA-48 SGR reset semantics",
    "22 clears bold only; 39/49 clear fg/bg only; 0 and bare CSI m reset all.",
    pin="24x80"
)

fixture(
    "sgr-truecolor-forms",
    CSI + b"38;2;10;20;30m" + b"A" + CSI + b"48;2;40;50;60m" + b"B" +
    CSI + b"0m" + CSI + b"38:2:70:80:90m" + b"C" + CSI + b"0m",
    "parser",
    "xterm ctlseqs truecolor (semicolon and colon forms)",
    "Both 38;2;r;g;b and 38:2:r:g:b set the same truecolor foreground.",
)

fixture(
    "bce-erase",
    CSI + b"41m" + CSI + b"2J" + CSI + b"H" + b"XY" + CSI + b"K" +
    CSI + b"0m" + CSI + b"2J",
    "screen-buffer",
    "xterm ctlseqs BCE (background color erase)",
    "Erased cells take the current background color (BCE); after SGR 0 "
    "erase uses the default background.",
    pin="24x80"
)

fixture(
    "alt-screen-1049",
    b"primary-line-1\r\n" + CSI + b"?1049h" + b"alt-screen" +
    CSI + b"?1049l" + b"back-on-primary",
    "screen-buffer",
    "xterm ctlseqs alternate screen 1047/1048/1049",
    "1049 switches to alt buffer saving cursor; leaving restores primary "
    "content and cursor.",
    pin="24x80"
)

fixture(
    "alt-screen-1047-1048",
    b"P1" + CSI + b"?1047h" + b"ALT47" + CSI + b"?1047l" + b"P2" +
    CSI + b"?1048h" + CSI + b"?1048l" + b"P3",
    "screen-buffer",
    "xterm ctlseqs alternate screen variants",
    "1047 switches buffer without cursor save; 1048 saves/restores cursor "
    "only, keeping the same buffer.",
    pin="24x80"
)

fixture(
    "cursor-save-restore",
    b"AB" + ESC + b"7" + b"CD" + ESC + b"8" + b"E" +
    CSI + b"s" + b"F" + CSI + b"u" + b"G",
    "screen-buffer",
    "ECMA-48 DECSC/DECRC (ESC 7 / ESC 8); ANSI.SYS CSI s/u",
    "DECSC/DECRC and CSI s/u save and restore cursor position (DECSC also "
    "saves rendition). E lands where AB ended; G lands where F started.",
    pin="24x80"
)

fixture(
    "decsc-restores-rendition",
    CSI + b"31m" + b"A" + ESC + b"7" + CSI + b"32m" + b"B" + ESC + b"8" + b"C",
    "screen-buffer",
    "DECSC/DECRC save rendition (xterm ctlseqs)",
    "DECRC restores the saved rendition: C prints red like A, not green. "
    "(Verified via state dump colors; text grid shows ABC either way.)",
    pin="24x80"
)

fixture(
    "decset-decrst-modes",
    CSI + b"?7l" + b"abcdefgh" + CSI + b"?7h" + b"ij" +
    CSI + b"?25l" + b"X" + CSI + b"?25h",
    "terminal-state",
    "DECSET/DECRST private modes",
    "DEKAWM off: writing past the last column does not wrap; cursor "
    "visibility toggles without affecting text.",
    pin="24x80"
)

fixture(
    "origin-mode",
    CSI + b"?6h" + CSI + b"5;10r" + CSI + b"H" + b"TOP" + CSI + b"?6l" +
    CSI + b"H" + b"ABS",
    "terminal-state",
    "DECOM origin mode (xterm ctlseqs)",
    "With DECOM set, CSI H homes to the top margin (row 5), not row 1; "
    "reset returns to absolute row 1.",
    pin="24x80"
)

fixture(
    "malformed-sequences",
    b"A" + ESC + b"[99999999;88888888H" + b"B" + ESC + b"[" + b"C" +
    ESC + b"X" + b"D" + ESC + b"]bad-osc\x07" + b"E" + b"\x00\x01F" +
    CSI + b"?999999h" + b"G",
    "parser",
    "ECMA-48 error handling; xterm ctlseqs",
    "Absurd parameters clamp without crash; incomplete/invalid sequences "
    "are consumed safely; NUL/SOH ignored; unknown private modes ignored.",
    pin="24x80",
    arbitration="kitty prints SOS (ESC X) string content as text; xterm "
    "and koga consume it until ST per ECMA-48 (verified with non-"
    "perturbing end-only DSR probe). koga intentionally follows xterm. "
    "The focused fixtures (cup-clamp, wrap-bottom, osc-malformed, "
    "sos-string, c0-ignored) cover each behavior separately and PASS.",
)

fixture(
    "c1-controls",
    b"A\x8dB" + b"\x9b" + b"31m" + b"C" + b"\x9d0;title\x07" + b"D",
    "parser",
    "8-bit C1 bytes in UTF-8 mode (ECMA-48 vs de-facto terminal behavior)",
    "8-bit C1 bytes are NOT executed as controls in UTF-8 mode: kitty "
    "drops them, xterm renders placeholders, koga drops them (fixed in "
    "Phase VII — previously koga executed them, moving the cursor on "
    "binary output). 7-bit equivalents (ESC D etc.) still work.",
    arbitration="kitty drops 8-bit C1 bytes; xterm renders a placeholder "
    "glyph; koga drops them (follows kitty). Verified via DSR step probe "
    "(step-diff.sh c1).",
)

# --- Screen buffer ---------------------------------------------------------

fixture(
    "deferred-wrap",
    b"a" * 80 + b"B" + b"C" + b"\r\n" + b"D",
    "screen-buffer",
    "DECAWM pending-wrap semantics (xterm ctlseqs)",
    "80 chars fill row 0 exactly (pending wrap). B wraps to row 1 col 0; "
    "C follows at col 1. CR/LF then moves to row 2 for D.",
    pin="24x80",
)

fixture(
    "deferred-wrap-cursor-move",
    b"a" * 80 + CSI + b"D" + b"B" + b"C",
    "screen-buffer",
    "DECAWM pending-wrap cancellation by cursor movement",
    "After 80 chars (pending wrap), CUB cancels the pending wrap; "
    "references disagree on the resulting column (see arbitration).",
    pin="24x80",
    arbitration="kitty moves CUB from the one-past-last position (B lands "
    "on col 79, C wraps); xterm and koga move from the last column (B on "
    "col 78, C on col 79). DEC VT docs describe the cursor as remaining AT "
    "the right margin, supporting xterm/koga. Verified via DSR step probe "
    "(scripts/diff/step-diff.sh pending-wrap). koga intentionally follows "
    "xterm.",
)

fixture(
    "wide-char-basics",
    "AB\u754cCD\r\n".encode() + "XY\u00e9Z\r\n".encode() +
    "\u4e2d\u6587\u6d4b\u8bd5\r\n".encode(),
    "screen-buffer",
    "UAX #11 East Asian Width; xterm ctlseqs",
    "Wide chars occupy two cells; the second cell is a spacer; narrow "
    "text after a wide char starts at the correct column.",
)

fixture(
    "wide-char-last-column",
    b"A" * 79 + "\u754c".encode() + b"B" + b"\r\n" + b"C",
    "screen-buffer",
    "Wide char at the right margin (xterm/kitty behavior)",
    "79 chars leave only the last column free; the wide char does not fit "
    "and must wrap (or leave a blank) exactly as the reference does.",
    pin="24x80",
)

fixture(
    "wide-char-exact-fit",
    b"A" * 78 + "\u754c".encode() + b"B" + b"\r\n" + b"C",
    "screen-buffer",
    "Wide char exactly filling the last two columns",
    "78 chars + wide char fill row 0 exactly (pending wrap); B wraps to "
    "row 1 col 0.",
    pin="24x80",
)

fixture(
    "wide-char-overwrite",
    "\u754c\u754c".encode() + CSI + b"2D" + b"xy" + CSI + b"2D" +
    CSI + b"2@" + b"z",
    "screen-buffer",
    "Overwriting wide chars (xterm ctlseqs)",
    "Overwriting half of a wide char clears the whole cluster; inserting "
    "at a wide boundary keeps the grid consistent (no orphaned spacers).",
)

fixture(
    "combining-clusters",
    "e\u0301\u0301X\r\n".encode() + "a\u0308\u0301b\r\n".encode() +
    "\U0001F469\u200D\U0001F4BB Y\r\n".encode(),
    "screen-buffer",
    "UAX #29 grapheme clusters",
    "Combining marks attach to their base cell; ZWJ emoji sequences "
    "occupy a single cell cluster; following text aligns correctly.",
)

fixture(
    "emoji-widths",
    "\U0001F600\U0001F3FB\U0001F1FA\U0001F1F8\r\n".encode() +
    "2\uFE0F\u20E3X\r\n".encode() + "\u2764\uFE0F Y\r\n".encode(),
    "screen-buffer",
    "UAX #11 + emoji presentation sequences",
    "Emoji with modifiers, flag pairs, and keycap sequences occupy the "
    "width the reference assigns them.",
)

fixture(
    "insert-delete-chars",
    b"abcdef" + CSI + b"3D" + CSI + b"2@" + b"XY" + CSI + b"5D" +
    CSI + b"P" + b"Q" + CSI + b"2X" + b"R",
    "screen-buffer",
    "ECMA-48 ICH/DCH/ECH",
    "Insert blanks, delete chars, erase chars shift/blank exactly the "
    "requested counts, clamped at the margin.",
    pin="24x80"
)

fixture(
    "insert-delete-lines",
    b"L1\r\nL2\r\nL3\r\nL4\r\nL5" + CSI + b"2;4r" + CSI + b"2H" +
    CSI + b"2L" + b"INS" + CSI + b"4H" + CSI + b"M" + b"DEL",
    "screen-buffer",
    "ECMA-48 IL/DL within scroll region",
    "IL/DL operate only inside the scroll region; lines outside are "
    "untouched; cursor column is unchanged.",
    pin="24x80"
)

fixture(
    "erase-variants",
    CSI + b"2J" + b"aaa\r\nbbb\r\nccc" + CSI + b"2;2H" +
    CSI + b"1K" + b"X" + CSI + b"3;3H" + CSI + b"0K" + b"Y" +
    CSI + b"1;1H" + CSI + b"1J" + b"Z",
    "screen-buffer",
    "ECMA-48 ED/EL modes 0/1/2",
    "EL 1 erases start-of-line through cursor; EL 0 cursor-to-end; "
    "ED 1 start-through-cursor; cursor positions unchanged.",
    pin="24x80"
)

fixture(
    "scroll-region-su-sd",
    b"".join(b"line%02d\r\n" % i for i in range(1, 8)) +
    CSI + b"2;5r" + CSI + b"2H" + CSI + b"2S" + b"TOP" +
    CSI + b"5H" + CSI + b"2T" + b"BOT",
    "screen-buffer",
    "ECMA-48 SU/SD with DECSTBM",
    "SU scrolls up within margins only; SD scrolls down within margins; "
    "text outside the region is preserved.",
    pin="24x80"
)

fixture(
    "index-at-margin",
    CSI + b"2;4r" + CSI + b"4H" + b"A\nB\nC\nD\nE",
    "screen-buffer",
    "IND/RI/LF at scroll margins (xterm ctlseqs)",
    "Linefeed at the bottom margin scrolls the region; reverse linefeed "
    "at the top margin scrolls down; outside margins they move freely.",
    pin="24x80"
)

fixture(
    "scrollback-and-ed3",
    b"".join(b"hist%02d\r\n" % i for i in range(1, 30)) +
    b"VISIBLE" + CSI + b"3J",
    "screen-buffer",
    "xterm ctlseqs ED 3 (erase saved lines)",
    "Lines scrolled off the top enter scrollback; ED 3 clears scrollback "
    "without touching the visible screen.",
    pin="24x80"
)

fixture(
    "tab-stops-default",
    b"A\tB\tC\r\n" + CSI + b"5C" + b"D" + CSI + b"3C" + b"E" +
    CSI + b"2Z" + b"F" + CSI + b"1I" + b"G",
    "screen-buffer",
    "ECMA-48 HT/CBT/CHT with default tab stops (every 8 columns)",
    "Row 0: A(0) B(8) C(16) via HT. Row 1: D at col 5 (CUF), E at col 9 "
    "(CUF), CBT 2 back to col 0, F(0), CHT 1 forward to col 8, G(8). "
    "No character is printed inside a tab-skipped span (kitty's get-text "
    "tab-cell serialization is ambiguous in that case).",
    pin="24x80",
    tab_decode="next-8",
)

fixture(
    "tab-stops-cleared",
    CSI + b"3g" + b"A\tB",
    "screen-buffer",
    "ECMA-48 TBC 3 (clear all stops) then HT",
    "With all tab stops cleared, HT moves to the LAST column (kitty "
    "source: screen_tab falls back to columns-1). B lands on the last "
    "column.",
    pin="24x80",
    tab_decode="last-col",
)

fixture(
    "insert-mode-irm",
    b"abcdef" + CSI + b"3D" + CSI + b"4h" + b"XYZ" + CSI + b"4l" + b"Q",
    "terminal-state",
    "ECMA-48 IRM insert/replace mode",
    "With IRM set, printing shifts existing cells right; reset restores "
    "overwrite behavior.",
    pin="24x80"
)

fixture(
    "reverse-video-mode",
    CSI + b"?5h" + b"A" + CSI + b"?5l" + b"B",
    "terminal-state",
    "DECSCNM reverse video (DEC mode 5)",
    "Mode 5 toggles reverse video rendering; text content is unchanged "
    "(visible in state dump modes.reverse_video, not in text grid).",
)

fixture(
    "charset-dec-special",
    b"\x0e" + b"`abc~" + b"\x0f" + b"plain" + ESC + b"(0" + b"qqqk" +
    ESC + b"(B" + b"ok",
    "parser",
    "DEC Special Graphics charset (xterm ctlseqs)",
    "SO/SI and ESC ( 0 select the DEC line-drawing charset; letters map "
    "to box-drawing glyphs; ESC ( B restores ASCII.",
)

fixture(
    "osc-title-and-hyperlink",
    OSC + b"0;my-title\x07" + b"text" + OSC + b"8;;https://example.com\x07" +
    b"link" + OSC + b"8;;\x07" + b" plain",
    "parser",
    "OSC 0/2 title; OSC 8 hyperlinks (xterm/kitty)",
    "Title is set; hyperlink wraps only 'link'; closing OSC 8 ends it.",
)

fixture(
    "decstr-soft-reset",
    CSI + b"1;31m" + b"A" + CSI + b"?7l" + CSI + b"!p" + b"B" + CSI + b"6n",
    "terminal-state",
    "DECSTR soft reset (xterm ctlseqs)",
    "DECSTR restores default rendition, modes, and margins but keeps "
    "the screen content.",
    pin="24x80"
)

fixture(
    "ris-hard-reset",
    b"junk" + CSI + b"2J" + ESC + b"c" + b"after-reset",
    "terminal-state",
    "RIS hard reset (ECMA-48)",
    "RIS clears screen, scrollback, modes, and rendition; subsequent "
    "text starts from a clean default state.",
    pin="24x80"
)

fixture(
    "decaln",
    ESC + b"#8" + b"X",
    "screen-buffer",
    "DECALN alignment test (xterm ctlseqs)",
    "DECALN fills the screen with 'E'; subsequent text overwrites "
    "normally.",
    pin="24x80"
)

fixture(
    "synchronized-output",
    CSI + b"?2026h" + b"A" * 100 + CSI + b"?2026l" + b"B",
    "terminal-state",
    "xterm ctlseqs mode 2026 synchronized output",
    "BSU/ESU bracket output; content identical to unsynchronized replay.",
    pin="24x80"
)

fixture(
    "lr-margin-mode",
    CSI + b"?69h" + CSI + b"5;60s" + b"".join(
        b"%03d" % i * 20 for i in range(3)) + CSI + b"?69l",
    "terminal-state",
    "DECLRMM left/right margins (xterm ctlseqs)",
    "With DECLRMM set, DECSLRM limits the writable column range; "
    "wrapping occurs at the right margin.",
    pin="24x80"
)

fixture(
    "selective-erase-decsca",
    CSI + b"1\"q" + b"PROT" + CSI + b"0\"q" + b"plain" +
    CSI + b"2;1H" + CSI + b"?J" + b"X",
    "screen-buffer",
    "DECSCA selective erase (xterm ctlseqs)",
    "Cells written while DECSCA protection is on survive DECSED/DECSEL; "
    "unprotected cells are erased.",
    pin="24x80"
)

fixture(
    "rectangular-ops",
    b"".join(b"row%02d-col%02d\r\n" % (r, c) for r in range(1, 5) for c in [1]) +
    CSI + b"1;1H" + CSI + b"2;5;2;10" + b" " + b"$x" + b"FILLED",
    "screen-buffer",
    "DECFRA rectangular fill (xterm ctlseqs) — capability probe",
    "DECFRA fills the rectangle (rows 2-5, cols 2-10) with the current "
    "background; records whether each terminal implements it.",
    pin="24x80",
)

fixture(
    "fragmented-escape",
    b"AA" + ESC + b"[3" + b"1m" + b"BB" + ESC + b"]0;ti" + b"tle\x07CC",
    "parser",
    "Fragmented escape sequences across writes",
    "Sequences split across write boundaries parse identically to "
    "contiguous delivery. (Replayed chunked by run_corpus.sh.)",
    notes="chunked",
)

fixture(
    "utf8-fragmented",
    "A\u754c".encode()[:4] + b"B" + "\u754c".encode()[1:2] + b"C\r\nD",
    "parser",
    "UTF-8 split across write boundaries",
    "Multi-byte UTF-8 split across writes decodes correctly; invalid "
    "continuation bytes render as replacement or are skipped per reference.",
    notes="chunked",
)


fixture(
    "cup-clamp",
    b"A" + CSI + b"99999999;88888888H" + b"B",
    "parser",
    "CUP parameter clamping (ECMA-48 / xterm ctlseqs)",
    "Absurd CUP params clamp to the bottom-right cell; B prints there. "
    "Verified identical via DSR probe in all three terminals.",
    pin="24x80",
)

fixture(
    "wrap-bottom",
    CSI + b"24;80H" + b"XYZ",
    "screen-buffer",
    "Wrap at the bottom-right corner scrolls the screen",
    "X at the last cell (pending); Y wraps, scrolling the screen up one "
    "row; Z follows Y. Verified identical via DSR probe.",
    pin="24x80",
)

fixture(
    "osc-malformed",
    b"A" + OSC + b"bad-osc\x07" + b"B",
    "parser",
    "Malformed OSC content is ignored safely",
    "Unparseable OSC content is discarded without side effects; B "
    "follows A. Verified identical via DSR probe.",
    pin="24x80",
)

fixture(
    "sos-string",
    b"A" + ESC + b"Xgarbage" + ESC + b"\\" + b"B",
    "parser",
    "ECMA-48 SOS control string consumed until ST",
    "SOS content is consumed until ST and discarded; B follows A. xterm "
    "and koga consume; kitty prints the content (kitty deviation, see "
    "arbitration on malformed-sequences).",
    pin="24x80",
    arbitration="kitty prints SOS content as text; xterm and koga consume "
    "it until ST (ECMA-48). Verified with non-perturbing end-only DSR "
    "probe. koga follows xterm/spec.",
)

fixture(
    "c0-ignored",
    b"A\x00\x01\x02B",
    "parser",
    "NUL/SOH/STX C0 controls are ignored",
    "NUL, SOH, STX produce no visible effect; B follows A.",
    pin="24x80",
)


def write_yaml(meta, path):
    lines = []
    for k, v in meta.items():
        v = str(v).replace("\n", " ")
        lines.append(f'{k}: "{v}"')
    with open(path, "w") as f:
        f.write("\n".join(lines) + "\n")


def main():
    outdir = sys.argv[1] if len(sys.argv) > 1 else "compat"
    fdir = os.path.join(outdir, "fixtures")
    os.makedirs(fdir, exist_ok=True)
    for fx in FIXTURES:
        with open(os.path.join(fdir, fx["name"] + ".bin"), "wb") as f:
            f.write(fx["data"])
        write_yaml(fx["metadata"], os.path.join(fdir, fx["name"] + ".yaml"))
    print(f"wrote {len(FIXTURES)} fixtures to {fdir}")


if __name__ == "__main__":
    main()
