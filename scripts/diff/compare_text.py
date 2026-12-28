#!/usr/bin/env python3
"""Semantic text-grid comparison for Phase VII differential testing.

Compares two screen-text captures (reference terminal vs koga) after
normalization:
  - trailing whitespace per line is stripped (renderers differ in how
    they report blank cells)
  - trailing empty lines are dropped
  - a trailing newline at EOF is ignored

Usage: compare_text.py <reference.txt> <koga.txt> [--verbose]
Exit 0 = identical, 1 = differences (diff printed to stdout),
2 = usage/io error.
"""
import sys


def load(path):
    with open(path, "r", encoding="utf-8", errors="replace") as f:
        text = f.read()
    lines = text.split("\n")
    if lines and lines[-1] == "":
        lines.pop()
    lines = [ln.rstrip() for ln in lines]
    while lines and lines[-1] == "":
        lines.pop()
    return lines


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    ref = load(sys.argv[1])
    koga = load(sys.argv[2])
    verbose = "--verbose" in sys.argv

    if ref == koga:
        print(f"IDENTICAL ({len(ref)} lines)")
        return 0

    print(f"DIFFER: reference {len(ref)} lines vs koga {len(koga)} lines")
    n = max(len(ref), len(koga))
    shown = 0
    for i in range(n):
        a = ref[i] if i < len(ref) else "<missing>"
        b = koga[i] if i < len(koga) else "<missing>"
        if a != b:
            print(f"line {i + 1}:")
            print(f"  ref : {a!r}")
            print(f"  koga: {b!r}")
            shown += 1
            if shown >= 25 and not verbose:
                print(f"  ... ({sum(1 for j in range(n) if (ref[j] if j < len(ref) else '<missing>') != (koga[j] if j < len(koga) else '<missing>')) - shown} more differing lines)")
                break
    return 1


if __name__ == "__main__":
    sys.exit(main())
