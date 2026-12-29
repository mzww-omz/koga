#!/usr/bin/env python3
"""Record mouse-report bytes from a deterministic local PTY child."""

import json
import os
import select
import sys
import termios
import time
import tty


def main() -> int:
    if len(sys.argv) != 2:
        print(f"usage: {sys.argv[0]} OUTPUT.json", file=sys.stderr)
        return 2
    output = sys.argv[1]
    attrs = termios.tcgetattr(0)
    data = bytearray()
    try:
        # Button-event tracking + SGR encoding. The outer driver supplies
        # one press, one left-drag motion, and one release.
        os.write(1, b"\x1b[?1002h\x1b[?1006h")
        tty.setraw(0)
        deadline = time.monotonic() + 8.0
        while time.monotonic() < deadline:
            idle = 0.5 if data else max(0.0, deadline - time.monotonic())
            readable, _, _ = select.select([0], [], [], idle)
            if not readable:
                break
            chunk = os.read(0, 4096)
            if not chunk:
                break
            data.extend(chunk)
        os.write(1, b"\x1b[?1006l\x1b[?1002l")
    finally:
        termios.tcsetattr(0, termios.TCSANOW, attrs)
    with open(output, "w", encoding="utf-8") as handle:
        json.dump({"hex": data.hex(), "length": len(data)}, handle, indent=2)
        handle.write("\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
