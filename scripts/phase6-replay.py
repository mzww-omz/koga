#!/usr/bin/env python3
"""Compare visible text and cursor with pyte, using the same byte stream."""
import pathlib
import subprocess
import sys
import pyte

fixtures = {
    "erase": b"abc" + b"\x08 \x08" * 3,
    "wide": "日本語 abc\r\n世界".encode(),
    "editing": b"ABCDE\x1b[2D\x1b[P\x1b[@X",
    "scroll": b"\x1b[2;5r\x1b[5;1Hfoo\r\nbar",
    "colors": b"\x1b[48;2;12;34;56m\x1b[2J\x1b[38;5;200mhello\x1b[0m",
    "restore": b"abc\x1b7\x1b[4;4Hxyz\x1b8!",
    "wrap": b"x" * 81,
}
if sys.argv[1:]:
    fixtures = {path: pathlib.Path(path).read_bytes() for path in sys.argv[1:]}
failed = False
for name, data in fixtures.items():
    screen = pyte.Screen(80, 24)
    stream = pyte.ByteStream(screen)
    for byte in data:
        stream.feed(bytes([byte]))
    expected = [f"{screen.cursor.y} {screen.cursor.x}", *(row.rstrip() for row in screen.display)]
    actual = subprocess.check_output(["target/debug/examples/replay"], input=data).decode().split("\n")[:-1]
    if expected != actual:
        failed = True
        print(name, "DIFF", [(i, a, b) for i, (a, b) in enumerate(zip(expected, actual)) if a != b])
    else:
        print(name, "PASS")
sys.exit(failed)
