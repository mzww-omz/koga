#!/usr/bin/env python3
"""Instrumented step probe: run a scenario with DSR cursor queries
interleaved, recording cursor position after each step.

Usage (inside the terminal): python3 step_probe.py <outfile> <scenario>

Scenarios are defined below as lists of (label, bytes). After each step
a CSI 6n query is emitted and the response recorded, giving ground-truth
cursor positions in any terminal (kitty, xterm, koga, ...).
"""
import os
import select
import sys
import termios
import time
import tty

ESC = b"\x1b"
CSI = ESC + b"["

SCENARIOS = {
    # DECSTR: does it home the cursor? reset rendition? keep content?
    "decstr": [
        ("print-AB", b"AB"),
        ("sgr-red", CSI + b"31m"),
        ("decstr", CSI + b"!p"),
        ("print-C", b"C"),
        ("dsr-final", b""),
    ],
    # Alt screen 1047: cursor on enter/exit
    "alt1047": [
        ("print-P1", b"P1"),
        ("enter-1047", CSI + b"?1047h"),
        ("print-ALT", b"ALT"),
        ("exit-1047", CSI + b"?1047l"),
        ("print-P2", b"P2"),
    ],
    # Alt screen 1049: cursor save/restore
    "alt1049": [
        ("print-P1", b"P1"),
        ("enter-1049", CSI + b"?1049h"),
        ("print-ALT", b"ALT"),
        ("exit-1049", CSI + b"?1049l"),
        ("print-P2", b"P2"),
    ],
    # Alt screen 1048: cursor save/restore only, same buffer
    "alt1048": [
        ("print-P1", b"P1"),
        ("save-1048", CSI + b"?1048h"),
        ("move", CSI + b"10;10H"),
        ("restore-1048", CSI + b"?1048l"),
        ("print-P2", b"P2"),
    ],
    # Emoji and wide-char cell widths (DSR after each print)
    "emoji-width": [
        ("print-A", b"A"),
        ("print-grin", "\U0001F600".encode()),
        ("print-zwj-woman-laptop", "\U0001F469\u200D\U0001F4BB".encode()),
        ("print-flag-US", "\U0001F1FA\U0001F1F8".encode()),
        ("print-cjk", "\u4E2D".encode()),
        ("print-combining-e-acute", "e\u0301".encode()),
        ("print-Z", b"Z"),
    ],
    # Pending wrap: cursor report while pending, and CUB from pending
    "pending-wrap": [
        ("fill-row", b"a" * 80),
        ("dsr-pending", b""),
        ("cub-1", CSI + b"D"),
        ("dsr-after-cub", b""),
        ("print-B", b"B"),
        ("dsr-after-B", b""),
    ],
    # The exact malformed-sequences fixture, step by step
    "malformed-steps": [
        ("print-A", b"A"),
        ("cup-huge", CSI + b"99999999;88888888H"),
        ("print-B", b"B"),
        ("cuf-C", CSI + b"C"),
        ("esc-X", ESC + b"X"),
        ("print-D", b"D"),
        ("osc-bad", ESC + b"]bad-osc\x07"),
        ("print-E", b"E"),
        ("c0-nul-soh", b"\x00\x01"),
        ("print-F", b"F"),
        ("decset-huge", CSI + b"?999999h"),
        ("print-G", b"G"),
    ],
    # Huge CUP params: where does the cursor clamp?
    "cup-clamp": [
        ("print-A", b"A"),
        ("cup-huge", CSI + b"99999999;88888888H"),
        ("print-B", b"B"),
    ],
    # CUF while wrap-pending at the last column
    "cuf-pending": [
        ("fill-row", b"a" * 80),
        ("cuf-1", CSI + b"C"),
        ("print-B", b"B"),
    ],
    # CUB while wrap-pending (already covered by pending-wrap scenario)
    # Wrap at the bottom-right corner: scroll behavior
    "wrap-bottom": [
        ("cup-bottom-right", CSI + b"24;80H"),
        ("print-X", b"X"),
        ("print-Y", b"Y"),
        ("print-Z", b"Z"),
    ],
    # Malformed OSC is ignored
    "osc-malformed": [
        ("print-A", b"A"),
        ("osc-bad", ESC + b"]bad-osc\x07"),
        ("print-B", b"B"),
    ],
    # SOS (ESC X) control string: is the content consumed until ST?
    "sos": [
        ("print-A", b"A"),
        ("sos-start", ESC + b"X"),
        ("sos-content", b"garbage"),
        ("sos-end", ESC + b"\\"),
        ("print-B", b"B"),
    ],
    # 8-bit C1 controls in UTF-8 mode
    "c1": [
        ("print-A", b"A"),
        ("c1-ind-0x84", b"\x84"),
        ("print-B", b"B"),
        ("c1-ri-0x8d", b"\x8d"),
        ("print-C", b"C"),
    ],
}


def drain(fd, silence=0.3, total=1.5):
    buf = b""
    start = time.monotonic()
    last = start
    while True:
        now = time.monotonic()
        if now - last >= silence or now - start >= total:
            break
        r, _, _ = select.select([fd], [], [], min(silence, total - (now - start)))
        if not r:
            break
        chunk = os.read(fd, 65536)
        if not chunk:
            break
        buf += chunk
        last = time.monotonic()
    return buf


def main():
    out_path, scenario = sys.argv[1], sys.argv[2]
    steps = SCENARIOS[scenario]
    fd = 0
    old = termios.tcgetattr(fd)
    tty.setraw(fd)
    drain(fd, 0.3, 1.0)
    out = open(out_path, "w")
    try:
        for label, data in steps:
            if data:
                os.write(1, data)
                time.sleep(0.15)
                drain(fd, 0.15, 0.6)
            # cursor query after every step
            os.write(1, CSI + b"6n")
            resp = drain(fd, 0.3, 1.5)
            out.write(f"{label} {resp.hex()}\n")
            out.flush()
    finally:
        termios.tcsetattr(fd, termios.TCSANOW, old)
        out.write("END \n")
        out.close()


if __name__ == "__main__":
    main()
