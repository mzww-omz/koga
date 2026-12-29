#!/usr/bin/env python3
"""Terminal query-response probe (Phase VII).

Runs INSIDE the terminal under test (kitty, koga headless, xterm, ...).
Emits a battery of standard terminal queries, captures the raw response
bytes for each, and writes one hex line per query to the output file.

Usage (inside the terminal):  python3 probe.py <outfile>

The probe puts stdin into raw mode itself, so it is safe to run from an
interactive shell. Each query is answered within a silence window; the
response hex is recorded verbatim so differences can be classified as
intentional (different terminal identity) or defective (spec violation).
"""
import os
import select
import sys
import termios
import time
import tty

QUERIES = [
    # name, query bytes, silence window (s), total timeout (s)
    ("DA1", b"\x1b[c", 0.4, 2.0),
    ("DA2", b"\x1b[>c", 0.4, 2.0),
    ("DSR-5-status", b"\x1b[5n", 0.4, 2.0),
    ("DSR-6-cursor", b"\x1b[6n", 0.4, 2.0),
    ("DECRQM-1-appcursor", b"\x1b[?1$p", 0.4, 2.0),
    ("DECRQM-6-origin", b"\x1b[?6$p", 0.4, 2.0),
    ("DECRQM-69-margins", b"\x1b[?69$p", 0.4, 2.0),
    ("DECRQM-7-autowrap", b"\x1b[?7$p", 0.4, 2.0),
    ("DECRQM-25-cursorvis", b"\x1b[?25$p", 0.4, 2.0),
    ("DECRQM-1000-mouse", b"\x1b[?1000$p", 0.4, 2.0),
    ("DECRQM-1006-sgrmouse", b"\x1b[?1006$p", 0.4, 2.0),
    ("DECRQM-2004-bracketpaste", b"\x1b[?2004$p", 0.4, 2.0),
    ("DECRQM-2026-syncoutput", b"\x1b[?2026$p", 0.4, 2.0),
    ("DECRQM-999-bogus", b"\x1b[?999$p", 0.4, 2.0),
    ("XTGETTCAP-TN", b"\x1bP+q544e\x1b\\", 0.4, 2.0),
    ("XTGETTCAP-RGB", b"\x1bP+q524742\x1b\\", 0.4, 2.0),
    ("XTGETTCAP-Co", b"\x1bP+q436f\x1b\\", 0.4, 2.0),
    ("OSC-10-fg", b"\x1b]10;?\x07", 0.4, 2.0),
    ("OSC-11-bg", b"\x1b]11;?\x07", 0.4, 2.0),
    ("OSC-12-cursor", b"\x1b]12;?\x07", 0.4, 2.0),
    ("XTWINOPS-18-cellpx", b"\x1b[18t", 0.4, 2.0),
    ("XTWINOPS-14-winpx", b"\x1b[14t", 0.4, 2.0),
    ("DECRQSS-SGR", b"\x1bP$qm\x1b\\", 0.4, 2.0),
    ("DECRQSS-DECSTBM", b"\x1bP$qr\x1b\\", 0.4, 2.0),
    ("DECRQSS-DECSCA", b"\x1bP$q\" q\x1b\\", 0.4, 2.0),
    ("DECRQSS-DECSCUSR", b"\x1bP$q q\x1b\\", 0.4, 2.0),
    ("kitty-kbd-flags", b"\x1b[?u", 0.4, 2.0),
    ("XTVERSION", b"\x1b[>0q", 0.4, 2.0),
    ("DECXCPR", b"\x1b[?6n", 0.4, 2.0),
    ("DSR-origin", b"\x1b[5;20r\x1b[?6h\x1b[H\x1b[6n", 0.4, 2.0),
    ("DECXCPR-origin", b"\x1b[?6n", 0.4, 2.0),
    ("DSR-origin-reset", b"\x1b[?6l\x1b[r\x1b[6n", 0.4, 2.0),
]


def drain(fd, silence, total):
    """Read until `silence` seconds pass with no data (or `total` elapses)."""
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
    out_path = sys.argv[1]
    fd = 0
    old = termios.tcgetattr(fd)
    tty.setraw(fd)
    # Settle: discard anything pending.
    drain(fd, 0.3, 1.0)
    results = []
    try:
        for name, query, silence, total in QUERIES:
            os.write(1, query)
            resp = drain(fd, silence, total)
            results.append((name, resp.hex()))
    finally:
        termios.tcsetattr(fd, termios.TCSANOW, old)
    with open(out_path, "w") as f:
        for name, hexresp in results:
            f.write(f"{name} {hexresp}\n" if hexresp else f"{name}\n")


if __name__ == "__main__":
    main()
