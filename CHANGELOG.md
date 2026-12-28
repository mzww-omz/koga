# Changelog

All notable changes to koga. Versions follow the release gates in the
project specification; dates are commit dates. The project has not yet
reached v0.1.0-beta.1 — see [docs/LIMITATIONS.md](docs/LIMITATIONS.md)
for why.

## Unreleased (Phase IV development, after 29576b3)

### Added

- **sbix color emoji support** (Apple Color Emoji): bounds-checked
  sbix table parser with strike selection by target size, integrated
  into the shared color-glyph pipeline (same PNG decode + color atlas
  as CBDT). Parser-tested with a synthetic font; real-font verification
  on macOS still pending (no macOS host here).

- **Inline image protocols displayed in the GUI** (verified with
  screenshots on Xvfb): SIXEL (DCS decoder: raster attributes, color
  registers, repeats, bands; advertised in DA1), Kitty graphics
  (APC pre-scanner, direct PNG/RGB/RGBA transmission, chunked
  transfers, placement, delete, error responses; file/shared-memory
  mediums refused by policy), iTerm2 OSC 1337 inline PNG/JPEG.
- **Shared inline image model** (`koga-core::image`): image store with
  resource limits (dim/bytes/count), cell- or pixel-sized placements
  anchored to logical lines that scroll with content (lazy re-anchoring
  via a history-eviction counter), alternate-screen separation,
  deletion selectors with garbage collection, AboveText scene layer
  with UV-correct clipping in both renderers.
- **Persistent DCS state** in `Processor`: DCS strings split across
  reads (SIXEL images, DECRQSS) now accumulate correctly — previously
  the per-feed performer reset the accumulation buffer.

### Changed

- Protocol registry: 87 implemented / 18 partial / 3 not implemented
  (SIXEL, KITTY-GRAPHICS, OSC-1337 moved from not-implemented to
  partial with accurate limitation notes).
- Binary sizes: GUI 4,002,384 → 4,180,512 B (+178 KB: image protocol
  code and decode paths); headless 1,166,008 → 1,199,096 B (+33 KB:
  SIXEL decoder, Kitty parser, image model — no PNG decoder, which
  stays feature-gated to GUI builds).

## Unreleased (Phase III development, after 40aed89)

### Fixed

- **Orphaned wide-char spacer** (found by the new fuzz tests): writing
  a wide char over the first half of an existing wide pair left the
  pair's spacer cell flagged `WIDE_SPACER` without a preceding
  `WIDE_CHAR`, corrupting rendering/selection/reflow invariants.
  Fixed in `koga-core` `Terminal::print` with a regression test.
- **Metal/GL alpha blending parity**: the alpha channel now uses
  `ONE / ONE_MINUS_SRC_ALPHA` in both backends, so drawing over an
  opaque clear keeps framebuffer alpha at exactly 1.0. Previously AA
  glyph edges ended at alpha < 1, which `CAMetalLayer` would have
  composited with the desktop behind the window (fringing on macOS).
  RGB output is unchanged on opaque displays.
- **CAMetalLayer color space** is now explicitly sRGB; previously
  drawable values were interpreted in the window's color space
  (Display P3 on wide-gamut Macs), shifting all configured colors.
- **Metal texture upload alignment**: image uploads pad rows to a
  64-byte `bytesPerRow` multiple (Apple-silicon validation
  requirement); odd image widths would have failed at runtime.
- **Metal CPU/GPU synchronization**: in-flight command buffers are
  capped at 3 with a wait before reusing `StorageModeShared` vertex
  buffers/textures (Metal, unlike GL drivers, does not prevent the
  CPU overwriting resources the GPU is still reading).
- **`--diagnostics`** now reports the real renderer/display/font
  backends instead of stale "not implemented" placeholders.

### Added

- **Color emoji** via CBDT/CBLC PNG strikes (Noto Color Emoji on
  Linux, Segoe UI Emoji on Windows): bounds-checked parser, RGBA color
  atlas with LRU eviction, bounded glyph cache, `RenderItem::ColorGlyph`
  in the shared scene model, drawn by both backends. Feature-gated
  (`color-emoji`, GUI builds only; headless binary unchanged).
  Verified with real screenshots on Xvfb. sbix (Apple Color Emoji)
  and COLR/CPAL remain unsupported; ZWJ/modifier sequences are not
  shaped as single glyphs yet.
- **Runtime diagnostics** (`KOGA_DIAG=1`): opt-in stderr trace of
  startup stages (GL renderer string, Metal device/layer/pipeline,
  first drawable, first presented frame, font metrics, PTY spawn).
- **macOS verification scripts**: `scripts/diagnose-macos.sh`
  (staged PASS/FAIL checklist + system report) and
  `scripts/smoke-macos.sh` (build, launch, screenshot, verify first
  presentation).
- **Portable source delivery**: `scripts/make-source-bundle.sh`
  (tar.gz + git bundle + SHA-256 + commit id + transfer instructions).
- **Deterministic fuzz + invariant tests**
  (`crates/koga-protocol/tests/fuzz.rs`): seeded adversarial input
  generator checking cursor bounds, grid dims, scrollback limits, row
  lengths, wide-char pair consistency, fragmentation independence,
  resize integrity, and bounded OSC handling. A 2000-seed campaign
  (~48 MB of adversarial input) passes.

### Changed

- **GUI binary size 5,176,704 B → 4,002,384 B** (−23%): dependency
  audit found `glutin-winit`'s default features pulled the entire
  Wayland client stack into X11-only builds (−920 KB); release profile
  switched from thin to fat LTO (−303 KB, runtime-neutral-to-better
  in benchmarks). `opt-level="z"` was measured and rejected (−45%
  parser throughput). See [docs/SIZE.md](docs/SIZE.md).
- Headless binary: 1,232,960 B → 1,166,008 B.

## v0.1.0-alpha.2 (40aed89 and earlier)

Working graphical terminal: winit window, OpenGL 3.3 renderer, Metal
renderer (type-checked only), PTY integration, tabs, keyboard/mouse/
IME input, TOML config with hot reload, background images, headless
runner, protocol registry, terminfo. 254 tests. Verified on
Linux/Xvfb+llvmpipe with real X11 key events (zsh, bash, dash, vim,
less, tmux, git).
