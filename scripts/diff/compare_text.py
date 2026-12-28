#!/usr/bin/env python3
"""Semantic text-grid comparison for Phase VII differential testing.

Compares two screen-text captures (reference terminal vs koga) after
normalization:
  - kitty get-text is captured with --add-wrap-markers: '\r' marks wrap
    points (logical-line joins) and '\r\n' hard line ends; both are
    split into physical lines here
  - kitty serializes HT-skipped blank runs as literal '\t' (its internal
    tab-cell model). Tabs are decoded to cell positions using the
    fixture's tab-stop model (default: stops every 8 columns; a tab
    advances to the next stop, or to the last column when no stops
    remain). The model can be overridden per fixture via metadata
    (tab_decode: next-8 | last-col | literal).
  - trailing whitespace per line is stripped (renderers differ in how
    they report blank cells)
  - trailing empty lines are dropped

Usage: compare_text.py <reference.txt> <koga.txt> [--tab-mode=M] [--cols=N] [--verbose] [--normalize-clock]
Exit 0 = identical, 1 = differences (diff printed to stdout),
2 = usage/io error.

--normalize-clock replaces HH:MM wall-clock fields with <TIME> before
comparison. It is only for a documented secondary comparison of dynamic
status bars; the raw comparison remains the default and is preserved.
"""
import sys


def split_physical(text):
    """Split kitty --add-wrap-markers output into physical lines."""
    text = text.replace("\r\n", "\n")
    text = text.replace("\r", "\n")
    lines = text.split("\n")
    if lines and lines[-1] == "":
        lines.pop()
    return lines


def decode_tabs(line, cols, mode):
    """Expand kitty's tab-cell serialization to a cell-accurate string.

    mode 'next-8': tab advances to the next multiple of 8 (default stops).
    mode 'last-col': tab advances to the last column (stops cleared).
    mode 'literal': leave tabs as-is (no decoding).
    Wide chars count as 2 columns for positioning.
    """
    if mode == "literal" or "\t" not in line:
        return line
    out = []
    col = 0
    for ch in line:
        if ch == "\t":
            if mode == "last-col":
                target = cols - 1
            else:
                target = ((col // 8) + 1) * 8
            if target <= col:
                target = col + 1
            out.append(" " * (target - col))
            col = target
        else:
            out.append(ch)
            col += 2 if ord(ch) > 0x1100 and _is_wide(ch) else 1
    return "".join(out)


def _is_wide(ch):
    import unicodedata
    return unicodedata.east_asian_width(ch) in ("W", "F")


def load(path, cols, tab_mode, is_reference):
    with open(path, "r", encoding="utf-8", errors="replace") as f:
        text = f.read()
    if is_reference:
        lines = split_physical(text)
        lines = [decode_tabs(ln, cols, tab_mode) for ln in lines]
    else:
        lines = text.split("\n")
        if lines and lines[-1] == "":
            lines.pop()
    lines = [ln.rstrip() for ln in lines]
    while lines and lines[-1] == "":
        lines.pop()
    return lines


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    opts = {a[2:].split("=")[0]: a[2:].split("=", 1)[1]
            for a in sys.argv[1:] if a.startswith("--") and "=" in a}
    if len(args) < 2:
        print(__doc__)
        return 2
    cols = int(opts.get("cols", "80"))
    tab_mode = opts.get("tab-mode", "next-8")
    verbose = "--verbose" in sys.argv

    ref = load(args[0], cols, tab_mode, is_reference=True)
    koga = load(args[1], cols, tab_mode, is_reference=False)

    normalize_clock = "--normalize-clock" in sys.argv
    if normalize_clock:
        import re
        ref = [re.sub(r"\b\d{2}:\d{2}\b", "<TIME>", ln) for ln in ref]
        koga = [re.sub(r"\b\d{2}:\d{2}\b", "<TIME>", ln) for ln in koga]

    if ref == koga:
        if normalize_clock:
            print(f"IDENTICAL AFTER CLOCK NORMALIZATION ({len(ref)} lines)")
        else:
            print(f"IDENTICAL ({len(ref)} lines)")
        return 0

    print(f"DIFFER: reference {len(ref)} lines vs koga {len(koga)} lines")
    n = max(len(ref), len(koga))
    shown = 0
    total = 0
    for i in range(n):
        a = ref[i] if i < len(ref) else "<missing>"
        b = koga[i] if i < len(koga) else "<missing>"
        if a != b:
            total += 1
            if shown < 25 or verbose:
                print(f"line {i + 1}:")
                print(f"  ref : {a!r}")
                print(f"  koga: {b!r}")
                shown += 1
    if total > shown:
        print(f"  ... ({total - shown} more differing lines)")
    return 1


if __name__ == "__main__":
    sys.exit(main())
