#!/usr/bin/env python3
"""Chunked fixture replay: write a fixture to stdout in small pieces with
tiny delays, simulating fragmented PTY delivery.

Usage: replay_chunked.py <fixture.bin> <chunk-size>
"""
import sys
import time


def main():
    path = sys.argv[1]
    chunk = int(sys.argv[2]) if len(sys.argv) > 2 else 1
    with open(path, "rb") as f:
        data = f.read()
    out = sys.stdout.buffer
    for i in range(0, len(data), chunk):
        out.write(data[i:i + chunk])
        out.flush()
        time.sleep(0.002)


if __name__ == "__main__":
    main()
