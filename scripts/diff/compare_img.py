#!/usr/bin/env python3
"""Screenshot comparison utility for Phase VII (section 5).

Compares a reference-terminal screenshot against a koga screenshot at the
cell-grid level with configurable rasterization tolerance, and classifies
differences semantically instead of flagging every pixel:

  Semantic (defect candidates, counted in semantic_differences):
    missing_background : both cells blank, backgrounds differ beyond tol
    wrong_background   : both cells have ink, backgrounds differ beyond tol
    missing_glyph      : reference cell has glyph ink, koga cell is blank
    extra_glyph        : koga cell has ink, reference cell is blank
    wrong_color        : both have ink, mean ink color differs beyond tol
    positioning        : ink present in both but centroid offset beyond
                         20% of the cell size

  Non-semantic (reported as statistics, not defects):
    rasterization      : both have ink, aligned, colors match, but
                         per-pixel deltas exceed tolerance (antialiasing,
                         hinting, gamma — different renderers legitimately
                         differ here)

Cell geometry: each image is sliced with its own (possibly fractional)
cell size — renderers legitimately produce different cell pixel sizes —
and koga cells are resampled to the reference cell size before
classification. Cell boundaries are rounded per cell so fractional cell
widths do not accumulate drift.

Usage:
  compare_img.py REF.png KOGA.png --cols 80 --rows 24 \
      [--ref-cell-w N --ref-cell-h N] [--koga-cell-w N --koga-cell-h N] \
      [--pad-x N --pad-y N] [--tolerance N] [--outdir DIR] \
      [--diff-image PATH]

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


def cell_boundaries(length, cells, cell, pad):
    """Per-cell pixel boundaries for a (possibly fractional) cell size."""
    if cell is None:
        cell = (length - 2 * pad) / cells
    edges = [int(round(pad + i * cell)) for i in range(cells + 1)]
    edges[-1] = min(edges[-1], length)
    return edges, cell


def slice_grid(img, cols, rows, cell_w, cell_h, pad_x, pad_y):
    """Slice the image into a list of rows x cols cell arrays."""
    h, w, _ = img.shape
    xs, cw = cell_boundaries(w, cols, cell_w, pad_x)
    ys, ch = cell_boundaries(h, rows, cell_h, pad_y)
    grid = []
    for r in range(rows):
        row = []
        for c in range(cols):
            row.append(img[ys[r]:ys[r + 1], xs[c]:xs[c + 1]])
        grid.append(row)
    return grid, cw, ch


def resize_cell(cell, target_h, target_w):
    """Resample a cell to (target_h, target_w) for cross-renderer
    comparison (different fonts produce different cell pixel sizes)."""
    h, w, _ = cell.shape
    if (h, w) == (target_h, target_w) or h == 0 or w == 0:
        return cell
    img = Image.fromarray(cell.astype(np.uint8))
    img = img.resize((max(target_w, 1), max(target_h, 1)), Image.BILINEAR)
    return np.asarray(img).astype(np.int16)


def estimate_bg(cell):
    """Background = the most common color (mode) in the cell."""
    pixels = cell.reshape(-1, 3)
    colors, counts = np.unique(pixels, axis=0, return_counts=True)
    return colors[counts.argmax()]


def ink_mask(cell, bg, thresh=40):
    return np.abs(cell - bg).sum(axis=2) > thresh


def centroid(mask):
    ys, xs = np.nonzero(mask)
    if len(ys) == 0:
        return None
    return float(xs.mean()), float(ys.mean())


def classify(ref_cell, koga_cell, tol):
    """Return (class, magnitude) or (None, 0). Classes starting with
    'rasterization' are non-semantic."""
    ref_bg = estimate_bg(ref_cell)
    koga_bg = estimate_bg(koga_cell)
    ref_ink = ink_mask(ref_cell, ref_bg)
    koga_ink = ink_mask(koga_cell, koga_bg)
    ref_frac = float(ref_ink.mean())
    koga_frac = float(koga_ink.mean())
    has_ref = ref_frac > 0.02
    has_koga = koga_frac > 0.02
    bg_delta = int(np.abs(ref_bg - koga_bg).max())

    if not has_ref and not has_koga:
        if bg_delta > tol:
            return "missing_background", bg_delta
        return None, 0
    if has_ref and not has_koga:
        return "missing_glyph", int(ref_frac * 100)
    if has_koga and not has_ref:
        return "extra_glyph", int(koga_frac * 100)

    # Both cells have ink.
    if bg_delta > tol:
        return "wrong_background", bg_delta
    # Intended ink color = per-channel 90th percentile of ink pixels
    # (robust peak, approximating the glyph core). Comparing MEANS
    # conflates antialiasing coverage with color and flags legitimate
    # rasterizer differences (freetype-hinted vs fontdue-unhinted
    # glyphs, different fallback fonts) as color defects; comparing
    # peaks still catches real color bugs (e.g. ignored 38;5;N
    # rendering default fg instead of the requested color).
    ref_peak = np.percentile(ref_cell[ref_ink], 90, axis=0) if ref_ink.any() else ref_bg
    koga_peak = np.percentile(koga_cell[koga_ink], 90, axis=0) if koga_ink.any() else koga_bg
    color_delta = int(np.abs(ref_peak - koga_peak).max())
    peak_tol = max(tol, 38)  # ~15% of full scale
    if color_delta > peak_tol:
        # Hue-aware arbitration: a real color defect changes the HUE
        # (e.g. ignored 38;5;N renders default white instead of red).
        # Same-hue intensity differences are gamma/hinting/coverage
        # differences between rasterizers (freetype hints stems to full
        # pixels; fontdue does not) — legitimate rasterization
        # differences, not color defects.
        r_max = max(float(ref_peak.max()), 1.0)
        k_max = max(float(koga_peak.max()), 1.0)
        if r_max >= 30 and k_max >= 30:
            r_hue = ref_peak / r_max
            k_hue = koga_peak / k_max
            hue_delta = float(np.abs(r_hue - k_hue).max())
            if hue_delta <= 0.25:
                return "rasterization", round(color_delta, 1)
        return "wrong_color", color_delta
    rc = centroid(ref_ink)
    kc = centroid(koga_ink)
    h, w, _ = ref_cell.shape
    if rc and kc:
        dist = ((rc[0] - kc[0]) ** 2 + (rc[1] - kc[1]) ** 2) ** 0.5
        if dist > 0.2 * min(h, w):
            return "positioning", round(dist, 2)
    direct = float(np.abs(ref_cell - koga_cell).mean())
    if direct > tol:
        return "rasterization", round(direct, 2)
    return None, 0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("ref")
    ap.add_argument("koga")
    ap.add_argument("--cols", type=int, required=True)
    ap.add_argument("--rows", type=int, required=True)
    ap.add_argument("--ref-cell-w", type=float, default=None)
    ap.add_argument("--ref-cell-h", type=float, default=None)
    ap.add_argument("--koga-cell-w", type=float, default=None)
    ap.add_argument("--koga-cell-h", type=float, default=None)
    ap.add_argument("--pad-x", type=int, default=0)
    ap.add_argument("--pad-y", type=int, default=0)
    ap.add_argument("--tolerance", type=int, default=24,
                    help="per-channel color tolerance for backgrounds")
    ap.add_argument("--outdir", default=None)
    ap.add_argument("--diff-image", default=None)
    ap.add_argument("--arbitration", default=None,
                    help="JSON file with known-diff cells to exclude: "
                         '{"cells": [[row, col], ...], "reason": "..."}')
    args = ap.parse_args()

    arbitrated = set()
    arbitration_reason = ""
    if args.arbitration:
        try:
            with open(args.arbitration) as f:
                arb = json.load(f)
            arbitrated = {tuple(cell) for cell in arb.get("cells", [])}
            arbitration_reason = arb.get("reason", "")
        except Exception as e:
            print(f"BLOCKED: cannot read arbitration file: {e}", file=sys.stderr)
            return 2

    ref = load_rgb(args.ref)
    koga = load_rgb(args.koga)

    ref_grid, cw, ch = slice_grid(ref, args.cols, args.rows,
                                  args.ref_cell_w, args.ref_cell_h,
                                  args.pad_x, args.pad_y)
    koga_grid, kw, kh = slice_grid(koga, args.cols, args.rows,
                                   args.koga_cell_w, args.koga_cell_h,
                                   args.pad_x, args.pad_y)

    # Resample koga cells to the reference cell size for comparison.
    th = max(int(round(ch)), 1)
    tw = max(int(round(cw)), 1)
    koga_grid = [[resize_cell(koga_grid[r][c], th, tw)
                  for c in range(args.cols)] for r in range(args.rows)]
    ref_grid = [[resize_cell(ref_grid[r][c], th, tw)
                 for c in range(args.cols)] for r in range(args.rows)]

    counts = {}
    rasterization = 0
    known_diffs = []
    details = []
    for r in range(args.rows):
        for c in range(args.cols):
            cls, magnitude = classify(ref_grid[r][c], koga_grid[r][c],
                                      args.tolerance)
            if cls is None:
                continue
            if cls == "rasterization":
                rasterization += 1
                continue
            if (r, c) in arbitrated:
                known_diffs.append({"row": r, "col": c, "class": cls,
                                    "magnitude": magnitude})
                continue
            counts[cls] = counts.get(cls, 0) + 1
            details.append({"row": r, "col": c, "class": cls,
                            "magnitude": magnitude})

    # Pixel-level diff image requires equal shapes; pad the smaller.
    h = max(ref.shape[0], koga.shape[0])
    w = max(ref.shape[1], koga.shape[1])
    ref_p = np.zeros((h, w, 3), dtype=np.int16)
    koga_p = np.zeros((h, w, 3), dtype=np.int16)
    ref_p[:ref.shape[0], :ref.shape[1]] = ref
    koga_p[:koga.shape[0], :koga.shape[1]] = koga
    diff_img = np.abs(ref_p - koga_p).astype(np.uint8)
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
        "rasterization_cells": rasterization,
        "known_diffs": known_diffs,
        "arbitration_reason": arbitration_reason,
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
        amp = np.clip(diff_img.astype(np.int32) * 4, 0, 255).astype(np.uint8)
        Image.fromarray(amp).save(args.diff_image)

    return 1 if counts else 0


if __name__ == "__main__":
    sys.exit(main())
