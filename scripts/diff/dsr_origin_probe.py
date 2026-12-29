"""Step probe for absolute and origin-relative DSR/DECXCPR reports.

The general probe checks origin-home against kitty. This focused probe also
checks relative CUP movement against xterm, whose origin addressing differs
from kitty. Xterm appends a page parameter to DECXCPR; koga intentionally
emits the two-parameter form used by kitty.
"""

import os
import select
import sys
import termios
import time
import tty

STEPS = [
    ("region", b"\x1b[5;20r\x1b[6n"),
    ("origin-home", b"\x1b[?6h\x1b[H\x1b[6n"),
    ("private-origin-home", b"\x1b[?6n"),
    ("origin-cup", b"\x1b[3;4H\x1b[6n"),
    ("private-origin-cup", b"\x1b[?6n"),
    ("reset", b"\x1b[?6l\x1b[r\x1b[6n"),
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
            results.append((name, drain(0).hex()))
    finally:
        termios.tcsetattr(0, termios.TCSANOW, old)
    with open(sys.argv[1], "w", encoding="utf-8") as handle:
        for name, response in results:
            handle.write(f"{name} {response}\n" if response else f"{name}\n")


if __name__ == "__main__":
    main()
