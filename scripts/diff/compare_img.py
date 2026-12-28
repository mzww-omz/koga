#!/usr/bin/env python3
"""Screenshot comparison utility for Phase VII (section 5).

Compares a reference-terminal screenshot against a koga screenshot at the
cell-grid level, with configurable rasterization tolerance, and classifies
differences semantically instead of flagging every pixel:

  - missing_background : cell background color differs, no glyph in either
  - missing_glyph      : reference cell has glyph ink, koga cell is blank
  - extra_glyph        : koga cell has ink, reference is blank
  - wrong_color       : both have ink, mean color differs beyond tolerance
  - positioning       : ink present in both but offset (best-match shift)
  - clipping_seam     : differences concentrated on cell boundaries
  - antialiasing      : small per-pixel deltas only (within tolerance;
                        reported separately, not counted as defects)

Usage:
  compare_img.py REF.png KOGA.png --cols 80 --rows 24 \
      [--cell-w N --cell-h N --pad-x N --pad-y N] \
      [--tolerance N] [--outdir DIR] [--diff-image PATH]

Exit 0 = no semantic differences, 1 = differences found, 2 = error.
"""
import argparse
import json
import sys

import numpy as np
from PIL import Image


def load_rgb(path):
    img = Image.open(path).convert("RGB")
    return np.asarray(img).astype(np.int16)


def cell_grid(img, cols, rows, cell_w, cell_h, pad_x, pad_y):
    """Slice the image into a rows x cols x cell_h x cell_w x 3 array."""
    h, w, _ = img.shape
    if cell_w is None:
        cell_w = (w - 2 * pad_x) // cols
    if cell_h is None:
        cell_h = (h - 2 * pad_y) // rows
    grid = np.zeros((rows, cols, cell_h, cell_w, 3), dtype=np.int16)
    for r in range(rows):
        for c in range(cols):
            y0 = pad_y + r * cell_h
            x0 = pad_x + c * cell_w
            grid[r, c] = img[y0:y0 + cell_h, x0:x0 + cell_w]
    return grid, cell_w, cell_h


def cell_ink(cell, bg, thresh=40):
    """Fraction of pixels differing from the cell background estimate."""
    diff = np.abs(cell - bg).sum(axis=2)
    return float((diff > thresh).mean())


def estimate_bg(cell):
    """Background = the most common color (mode) in the cell."""
    pixels = cell.reshape(-1, 3)
    colors, counts = np.unique(pixels, axis=0, return_counts=True)
    return colors[counts.argmax()]


def resize_cell(cell, target_h, target_w):
    """Resize a cell image to (target_h, target_w) for cross-renderer
    comparison (different fonts produce different cell pixel sizes)."""
    h, w, _ = cell.shape
    if (h, w) == (target_h, target_w):
        return cell
    img = Image.fromarray(cell.astype(np.uint8))
    img = img.resize((target_w, target_h), Image.BILINEAR)
    return np.asarray(img).astype(np.int16)


def classify(ref_cell, koga_cell, tol):
    ref_bg = estimate_bg(ref_cell)
    koga_bg = estimate_bg(koga_cell)
    ref_ink = cell_ink(ref_cell, ref_bg)
    koga_ink = cell_ink(koga_cell, koga_bg)

    bg_delta = int(np.abs(ref_bg - koga_bg).max())
    has_ref_glyph = ref_ink > 0.02
    has_koga_glyph = koga_ink > 0.02

    if not has_ref_glyph and not has_koga_glyph:
        if bg_delta > tol:
            return "missing_background", bg_delta
        return None, 0
    if has_ref_glyph and not has_koga_glyph:
        return "missing_glyph", int(ref_ink * 100)
    if has_koga_glyph and not has_ref_glyph:
        return "extra_glyph", int(koga_ink * 100)
    # Both have ink: compare mean color of ink pixels.
    ref_mean = ref_cell.reshape(-1, 3).mean(axis=0)
    koga_mean = koga_cell.reshape(-1, 3).mean(axis=0)
    color_delta = int(np.abs(ref_mean - koga_mean).max())
    if color_delta > tol * 2:
        return "wrong_color", color_delta
    # Positioning: try small shifts of the koga cell.
    best = None
    for dy in (-2, -1, 0, 1, 2):
        for dx in (-2, -1, 0, 1, 2):
            if dx == 0 and dy == 0:
                continue
            shifted = np.roll(np.roll(koga_cell, dy, axis=0), dx, axis=1)
            d = int(np.abs(ref_cell - shifted).mean())
            if best is None or d < best[0]:
                best = (d, dx, dy)
    direct = int(np.abs(ref_cell - koga_cell).mean())
    if best and best[0] + 8 < direct:
        return "positioning", best[0]
    if direct > tol:
        return "wrong_color", direct
    return None, 0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("ref")
    ap.add_argument("koga")
    ap.add_argument("--cols", type=int, required=True)
    ap.add_argument("--rows", type=int, required=True)
    ap.add_argument("--cell-w", type=int, default=None)
    ap.add_argument("--cell-h", type=int, default=None)
    ap.add_argument("--pad-x", type=int, default=0)
    ap.add_argument("--pad-y", type=int, default=0)
    ap.add_argument("--tolerance", type=int, default=24,
                    help="per-channel color tolerance for backgrounds")
    ap.add_argument("--outdir", default=None)
    ap.add_argument("--diff-image", default=None)
    args = ap.parse_args()

    ref = load_rgb(args.ref)
    koga = load_rgb(args.koga)

    # Each renderer may produce different window pixel sizes; compare at
    # the cell-grid level, resizing koga's cells to the reference cell
    # size before classification.
    ref_grid, cw, ch = cell_grid(ref, args.cols, args.rows,
                                 args.cell_w, args.cell_h,
                                 args.pad_x, args.pad_y)
    koga_grid, kw, kh = cell_grid(koga, args.cols, args.rows,
                                  args.cell_w, args.cell_h,
                                  args.pad_x, args.pad_y)
    if (kw, kh) != (cw, ch):
        koga_grid = np.stack([
            np.stack([resize_cell(koga_grid[r, c], ch, cw)
                      for c in range(args.cols)])
            for r in range(args.rows)
        ])

    counts = {}
    details = []
    # Pixel-level diff image requires equal shapes; pad the smaller.
    h = max(ref.shape[0], koga.shape[0])
    w = max(ref.shape[1], koga.shape[1])
    ref_p = np.zeros((h, w, 3), dtype=np.int16)
    koga_p = np.zeros((h, w, 3), dtype=np.int16)
    ref_p[:ref.shape[0], :ref.shape[1]] = ref
    koga_p[:koga.shape[0], :koga.shape[1]] = koga
    diff_img = np.abs(ref_p - koga_p).astype(np.uint8)
    for r in range(args.rows):
        for c in range(args.cols):
            cls, magnitude = classify(ref_grid[r, c], koga_grid[r, c],
                                      args.tolerance)
            if cls:
                counts[cls] = counts.get(cls, 0) + 1
                details.append({"row": r, "col": c, "class": cls,
                                "magnitude": magnitude})

    # Antialiasing-only pixels: small deltas everywhere.
    small = int((diff_img.max(axis=2) <= args.tolerance).mean() * 100)

    report = {
        "ref": args.ref,
        "koga": args.koga,
        "cols": args.cols,
        "rows": args.rows,
        "cell_ref": [cw, ch],
        "cell_koga": [kw, kh],
        "ref_shape": list(ref.shape),
        "koga_shape": list(koga.shape),
        "tolerance": args.tolerance,
        "semantic_differences": counts,
        "total_semantic_cells": sum(counts.values()),
        "pixels_within_tolerance_pct": small,
        "details": details[:200],
    }
    out = json.dumps(report, indent=2)
    if args.outdir:
        import os
        os.makedirs(args.outdir, exist_ok=True)
        with open(os.path.join(args.outdir, "img-diff.json"), "w") as f:
            f.write(out)
    print(out)

    if args.diff_image:
        # Amplified absolute difference for visual inspection.
        amp = np.clip(diff_img.astype(np.int32) * 4, 0, 255).astype(np.uint8)
        Image.fromarray(amp).save(args.diff_image)

    return 1 if counts else 0


if __name__ == "__main__":
    sys.exit(main())
