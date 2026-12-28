# Changelog

All notable changes to koga. Versions follow the release gates in the
project specification; dates are commit dates. The project has not yet
reached v0.1.0-beta.1 — see [docs/LIMITATIONS.md](docs/LIMITATIONS.md)
for why.

## Unreleased (Phase VII development)

### Phase VII — differential compatibility & reconstruction

Verified by differential testing against kitty 0.32.2 / xterm 390
(screenshot differentials, DSR query probes, driven real-application
sessions); evidence in `docs/verification/phase-vii/`. 12 root-caused
defects fixed this phase; 360 tests pass; corpus 44 PASS / 3
arbitrated KNOWN-DIFF / 0 FAIL; app matrix 22 PASS / 2 PARTIAL /
0 FAIL across 24 real applications; 4 screenshot fixtures PASS.
Remote Phase VI/compatibility work was merged in `da59161` and the
complete differential matrix was re-run on the integrated HEAD.

### Fixed

- **Differential harness geometry**: the app driver now pins
  `COLUMNS=80`/`LINES=24` as well as the PTY ioctl size and records both
  in metadata. This prevents a background runner's inherited 120x40
  environment from invalidating tig/OpenCode comparisons. Clock-only
  status-bar diffs have an explicit normalized secondary comparison;
  raw diffs remain preserved.
- **SGR extended colors (critical)**: semicolon-form `38;5;N`,
  `38;2;R;G;B`, `48;5;N` were never applied — parameters were
  dispatched individually, so `38;5;196` set BLINK instead of color
  and `38;2;0;…` reset the pen. All 256-color/truecolor applications
  rendered wrong colors. Parameters are now reassembled per sequence;
  colon-form color-space slot handled.
- **Mixed-script shaping (critical)**: runs were shaped with the
  first char's font but rasterized with per-char fallback fonts —
  glyph IDs are font-specific, so mixed text (e.g. `AB中C`) rendered
  .notdef boxes. Runs now split into face-homogeneous sub-runs.
- **Font resolution**: families and per-char fallback now resolve
  through fontconfig (`fc-match`, cached) on Linux/FreeBSD — generic
  aliases honor system configuration (was: FreeMono instead of the
  configured DejaVu Sans Mono; per-char fallback picked bitmap-only
  Unifont → invisible CJK). `.ttc` collection indices honored.
- **Blurred text**: glyph quads at fractional pixel positions were
  bilinearly resampled by the atlas sampler. All scene geometry is
  now pixel-snapped with shared cell edges, and cell metrics are
  integers (cell width = ceil max ASCII advance, exactly kitty's
  `calc_cell_width`); koga's geometry now matches kitty's exactly.
- **Box drawing / block elements**: procedural rendering (light/
  heavy/double lines, corners, tees, cross, half lines, all block
  elements, quadrants, shades) — full-intensity, seamlessly
  connecting lines instead of dim unhinted font glyphs.
- **DECTCEM**: `CSI ? 25 l` now actually hides the cursor (renderer
  consulted only DECSCUSR state, ignoring mode 25).
- **GUI geometry**: `--cols/--rows` and `window.columns/lines` are
  honored; the window is sized from real font metrics (was
  hardcoded 808x488 producing an 84x30 grid for an 80x24 request).

### Added

- **Differential verification tooling** (`scripts/diff/`): corpus
  runner, driven real-application matrix (24 apps incl. coding
  agents vibe/opencode/codex in unauthenticated mode), screenshot
  differential lane with cell-level semantic classification and
  arbitration sidecars, DSR query arbitration probes, performance
  measurements.
- **macOS verification runner** (`scripts/macos/`): automated
  checks + physical-hardware checklist; all macOS claims remain
  PENDING-HARDWARE until run on a Mac.
- **Diagnostic recording** (earlier in phase): `--diag-log`,
  `--diag-metadata-only`, SIGUSR1 snapshot, bounded buffers,
  redaction.

## Unreleased (Phase V development, after 0683109)

### Added

- **Emoji grapheme cluster model** (core): skin-tone modifiers
  (U+1F3FB–U+1F3FF), ZWJ-joined emoji and regional-indicator pairs
  attach to the previous cell instead of occupying new cells; VS16 and
  the keycap mark widen a narrow emoji base to a double-width cell when
  the cursor immediately follows it. Cluster width, cursor position,
  selection, copy and search now agree on one logical cell model;
  scalar-by-scalar (fragmented) input produces identical state.
- **Cluster-aware color emoji shaping**: `FontSystem::color_glyph_cluster`
  shapes the whole cluster with the color face via rustybuzz, so
  sequences (👍🏻, 👨‍👩‍👧‍👦, 🇯🇵, 1️⃣, ❤️, 👩‍💻) rasterize as one combined
  color glyph. Verified against Noto Color Emoji in the Linux GUI.
- **Scrollback search UI**: Ctrl+Shift+F (Cmd+F on macOS) opens a
  minimal bottom-edge bar; typing edits the query (never the PTY),
  Enter/Shift+Enter step through matches with wraparound and scroll the
  match into view, Alt+C toggles case-insensitive matching ([aa]
  indicator), Escape closes and returns focus to the terminal. Match
  highlighting draws all matches with the current one brighter. Results
  are capped at 1000 (`find_all_limited` stops scanning early: 100k-line
  hit-heavy query 227 ms → 85 ms measured). IME commit text extends the
  query while the bar is open; new PTY output does not yank the view
  while searching.
- **Overlay render items** (`OverlayRect`, `OverlayGlyph`): drawn after
  all terminal content in both the OpenGL and Metal backends so overlay
  UI (the search bar) can cover text and keep its own label on top.

### Verified (Linux GUI, Xvfb + xdotool)

- Emoji sequences render as single combined glyphs with correct cell
  advancement (screenshot-verified).
- Search: open, query, counter, case toggle, match stepping,
  scroll-to-match, Escape/focus return (screenshot-verified).
- Ligatures (JetBrains Mono): => -> != == === <= >= <=> :: ... render
  as combined glyphs with the cell grid preserved; mouse selection +
  copy yields the original character sequences (clipboard-verified).

### Changed

- Binary sizes: GUI 4,182,144 → 4,204,480 B (+22 KB: cluster model,
  cluster shaping, search UI); headless 1,199,096 → 1,201,240 B (+2 KB).
- Tests: 302 → 317 passing, 0 clippy warnings; both macOS targets
  still type-check clean.

## Unreleased (Phase IV development, after b5218f8)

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

## Unreleased (Phase III development, after 2da5c76)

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

## v0.1.0-alpha.2 (2da5c76 and earlier)

Working graphical terminal: winit window, OpenGL 3.3 renderer, Metal
renderer (type-checked only), PTY integration, tabs, keyboard/mouse/
IME input, TOML config with hot reload, background images, headless
runner, protocol registry, terminfo. 254 tests. Verified on
Linux/Xvfb+llvmpipe with real X11 key events (zsh, bash, dash, vim,
less, tmux, git).
