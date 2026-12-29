"""Probe the unresolved 1047 -> 1049 -> 1049-reset cursor interaction.

This is intentionally separate from alt_probe.py: the repeated-1049 regression
passes, while this cross-mode sequence currently records a known kitty diff.
"""

import os
import select
import sys
import termios
import time
import tty

STEPS = [
    ("primary", b"\x1b[2;3H\x1b[6n"),
    ("enter-1047", b"\x1b[?1047h\x1b[6n"),
    ("alt-position", b"\x1b[4;5H\x1b[6n"),
    ("alt-content", b"A"),
    ("enter-1049", b"\x1b[?1049h\x1b[6n"),
    ("exit-1049", b"\x1b[?1049l\x1b[6n"),
]


def drain(fd, silence=0.15, total=2.0):
    data = bytearray()
    start = last = time.monotonic()
    while True:
        now = time.monotonic()
        if now - last >= silence or now - start >= total:
            return bytes(data)
        readable, _, _ = select.select(
            [fd], [], [], min(silence, total - (now - start))
        )
        if not readable:
            return bytes(data)
        chunk = os.read(fd, 4096)
        if not chunk:
            return bytes(data)
        data.extend(chunk)
        last = time.monotonic()


def main():
    if len(sys.argv) != 2:
        raise SystemExit(f"usage: {sys.argv[0]} OUTPUT")
    old = termios.tcgetattr(0)
    tty.setraw(0)
    results = []
    try:
        drain(0, 0.2, 1.0)
        for name, payload in STEPS:
            os.write(1, payload)
            response = drain(0) if payload.endswith(b"\x1b[6n") else b""
            results.append((name, response.hex()))
    finally:
        termios.tcsetattr(0, termios.TCSANOW, old)
    with open(sys.argv[1], "w", encoding="utf-8") as handle:
        for name, response in results:
            handle.write(f"{name} {response}\n" if response else f"{name}\n")


if __name__ == "__main__":
    main()
