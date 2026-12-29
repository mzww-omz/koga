# Phase VII defect inventory and root-cause analysis

All defects below were discovered by differential testing against
reference terminals (kitty 0.32.2 primary, xterm 390 secondary) —
not by reading the code first. Each entry lists: how it was found,
root cause, fix, and verification. Commit hashes refer to this
phase's history on `main`.

Status categories: FIXED (verified by re-run) / KNOWN-DIFF (arbitrated
reference disagreement, koga follows spec) / GAP (known limitation,
not yet fixed) / PENDING-HARDWARE.

---

## D1. GUI ignored requested geometry; window size hardcoded — FIXED

- **Found**: screenshot differential showed koga's grid at 84x30 in an
  808x488 window when 80x24 was requested; color blocks drifted
  progressively left vs kitty.
- **Root cause**: `koga-gui::run()` hardcoded `80*10+8 x 24*20+8` for
  the window while deriving the grid from real font metrics
  (9.6x16 px cells at the time); `--cols/--rows` never reached
  `GuiOptions`; the initial grid computation also skipped the tab-bar
  height that `resize()` subtracts.
- **Fix**: window sized from requested geometry × real metrics
  (ceiled so the grid is exact); `--cols/--rows` plumbed into
  `GuiOptions`; initial grid computation matches `resize()`.
- **Verified**: diag log shows `resize window to fit 80x24 grid:
  808x488 -> 800x456`; grid exactly 80x24.
- **Commit**: `6922375`.

## D2. Font family resolution bypassed fontconfig — FIXED

- **Found**: koga rendered "monospace" with FreeMono (cell 9.6x16,
  baseline 12.8 = the 0.8/0.2 fallback metrics) while `fc-match
  monospace` and every reference terminal use DejaVu Sans Mono.
- **Root cause**: fontdb `Query` never consults fontconfig; generic
  aliases resolved to fontdb's internal pick; user fontconfig aliases
  and /etc/fonts configuration were ignored entirely.
- **Fix**: `koga-text/src/fontconfig.rs` resolves families through
  `fc-match` (cached, no new build dependency, fontdb fallback);
  generic aliases always resolve, specific unknown families return
  None to preserve fallback-chain semantics. Regression tests compare
  against `fc-match` itself.
- **Verified**: diag `font: px=16 cell=10x19 baseline=15` (DejaVu
  metrics, matching kitty's 10x19 cells).
- **Commit**: `6922375`.

## D3. `.ttc` collection index ignored — FIXED

- **Found**: code review during D2 fix.
- **Root cause**: `fontdue::FontSettings::default()` has
  `collection_index: 0`; the fontdb paths passed the face index
  separately but never into fontdue, so the wrong face of a
  collection was loaded.
- **Fix**: pass `collection_index` in all three fontdue load sites.
- **Commit**: `6922375`.

## D4. DECTCEM (CSI ? 25 l) had no visual effect — FIXED

- **Found**: screenshot diff — koga kept drawing the cursor block
  after `CSI ?25l`; kitty hid it. Headless dump-state confirmed
  `cursor.visible: True` with `modes.cursor_visible: False`.
- **Root cause**: the render gate in `koga-render` consulted only
  `cursor().visible` (DECSCUSR state); `modes.cursor_visible`
  (mode 25) was recorded but never read by the renderer.
- **Fix**: cursor requires both flags; state dump reports effective
  visibility; regression test `dectcem_hides_cursor`.
- **Commit**: `2a9e7cb`.

## D5. All text rendered blurred (fractional geometry) — FIXED

- **Found**: screenshot diff — white-on-red text peaked at alpha
  0.70 (kitty: 1.0); ink spread wider than the reference; box lines
  at ~81% intensity.
- **Root cause**: (a) glyph quads positioned at fractional pixel
  coordinates (font bearings, fractional baseline 15.04, fractional
  cell width 9.6328px) — the backends' LINEAR atlas sampling
  bilinearly resampled every glyph; (b) fractional cell width made
  box-drawing/block-element patterns (designed on integer pixel
  grids) impossible to render crisply.
- **Fix**: (a) all scene geometry snapped to whole pixels with shared
  cell edges (glyphs, backgrounds, cursor, decorations, tab bar,
  IME); (b) integer cell metrics — cell width = ceil(max ASCII
  advance), exactly kitty's `calc_cell_width` (verified in kitty
  source `freetype.c`), baseline rounded. koga's geometry now matches
  kitty exactly (10x19 cells, 800x456 window at 80x24/12pt).
- **Verified**: white-on-red peaks at full (229,229,229); shot1
  fixture PASS.
- **Commit**: `2a9e7cb`.

## D6. Box drawing / block elements dim and blurred — FIXED

- **Found**: screenshot diff — 8 semantic cell diffs, all box/shade
  cells; kitty (freetype-hinted) renders crisp full-intensity lines,
  koga (unhinted fontdue) rendered ~81% intensity lines and blurred
  shade dithers.
- **Root cause**: fontdue has no hinting; 1px font glyph features
  land between pixels.
- **Fix**: procedural rendering (`koga-render/src/boxes.rs`) for
  light/heavy lines, corners/tees/cross, half lines, double lines and
  corners, double tees/cross, all block elements, quadrants, and
  shades (absolute-phase dither, seamless across cells). Uncovered
  variants (dashed, arcs, diagonals, mixed single/double) fall back
  to font rendering — recorded as GAP G2.
- **Verified**: boxes2 fixture (heavy, double, tees, half lines,
  eighths, quadrants, halves, shades) PASS with 0 semantic diffs;
  8 unit tests.
- **Commit**: `2a9e7cb` + quadrant correction in `c6160de`.

## D7. Quadrant codepoint mapping permuted (introduced, then caught) — FIXED

- **Found**: boxes2 screenshot diff flagged quadrant cells; checking
  against `unicodedata` names showed the initial boxes.rs mapping of
  U+2599–U+259F shapes was permuted (e.g. U+2599 is
  UL+LL+LR, not UR-only). kitty and all system fonts were correct.
- **Root cause**: developer error transcribing the code chart.
- **Fix**: corrected mapping + regression test
  `procedural_quadrant_mapping_matches_unicode` asserting all ten
  shapes against the Unicode names.
- **Commit**: `c6160de`.

## D8. Half-block complementarity bug — FIXED

- **Found**: boxes2 diff — koga's ▄ covered 10 of 19 rows (overlapping
  ▀ by one row) vs kitty's 9; the mode color flipped →
  wrong_background magnitude 255.
- **Root cause**: ▄ anchored at `y + h/2` with height `h - h/2`
  instead of complementary ceil/floor split.
- **Fix**: halves split upper/left = ceil, lower/right = floor
  (matching kitty's measured convention); quadrants split
  upper/left = floor (kitty's measured convention); regression test
  `procedural_halves_tile_exactly`.
- **Commit**: `c6160de`.

## D9. SGR extended colors never applied (semicolon form) — FIXED (critical)

- **Found**: text2 screenshot diff — `38;5;196` text rendered in
  default fg, `48;5;21` background missing, truecolor ignored.
  Text-only comparisons (corpus, app matrix) could not see this:
  every color bug was invisible to them.
- **Root cause**: `dispatch_sgr` handed each semicolon-separated
  parameter to `sgr()` separately. `38;5;196` became `sgr(&[38])`
  (ignored), `sgr(&[5])` (**set BLINK**), `sgr(&[196])` (ignored);
  `38;2;0;255;128` reset the pen via its `0` component and set DIM
  via `2`. All 256-color and truecolor applications rendered wrong
  colors (and wrong attributes) in koga.
- **Fix**: single-element param slices are reassembled into one run
  per `sgr()` call so extended-color lookahead works; colon-form
  color-space slot (`38:2::r:g:b`) handled. Six regression tests.
- **Verified**: text2 fixture (256-color, truecolor, bg, attributes,
  underline styles) PASS; conformance tests 41/41.
- **Commit**: `c6160de`.

## D10. Mixed-script runs rendered .notdef boxes — FIXED (critical)

- **Found**: wide2 screenshot diff — "AB中C" rendered 中 as a small
  box; row starting with Latin then CJK lost all CJK glyphs.
- **Root cause**: the whole run was shaped with the first char's
  face, then each glyph ID was rasterized with its per-char fallback
  face — but glyph IDs are font-specific, so DejaVu's glyph 0 was
  drawn with WenQuanYi (its .notdef box).
- **Fix**: runs split into face-homogeneous sub-runs; each sub-run
  shaped and rasterized with the same font (ligatures still form
  within a sub-run).
- **Verified**: wide2 CJK cells render real glyphs (IoU 0.98 vs the
  resolved font's own bitmap).
- **Commit**: `c6160de`.

## D11. Per-char font fallback ignored fontconfig — FIXED

- **Found**: wide2 diff — 测/试 rendered nothing (missing_glyph);
  other CJK in wrong shapes.
- **Root cause**: fontdb iteration order picked arbitrary fonts —
  Unifont, whose CJK glyphs are bitmap-only strikes that fontdue
  cannot rasterize (empty bitmap → blank cell), and IPAGothic.
- **Fix**: `fontconfig::resolve_char` — `fc-match` charset query
  (cached, coverage-verified via ttf-parser); CJK now resolves to
  WenQuanYi Zen Hei Mono, fontconfig's top preference for
  `monospace:charset=…`, the same authority kitty uses.
- **Commit**: `c6160de`.

## D12. Screenshot harness defects (methodology) — FIXED

Found while building the section-5 screenshot lane; each would have
produced false PASS/FAIL results:

- kitty lane did not pin the ANSI palette (kitty's default blue is
  #0d73cc vs koga's xterm #0000ee) or the correct foreground
  (#eeeeee vs koga's #e5e5e5) → configuration differences masked as
  defects.
- kitty window not pinned to an exact cell multiple — kitty centers
  the grid in leftover space (7px top offset observed), misaligning
  every cell slice.
- Cursor blink phase differences between the two screenshots.
- Background-job stdin redirected from /dev/null broke the `stty`
  geometry reporter.
- `readlink -f` failed on multi-component non-existent output paths.
- compare_img.py used integer division for cell sizes (9.6px cells
  sliced as 9px → 48px drift by column 80) and mean-based color
  comparison that flagged legitimate hinting differences as color
  defects.
- Fixes: full palette pinning, `-c NONE` hermetic config, two-point
  cell calibration + minimization for exact geometry, cursor blink
  disabled both sides + cursor hidden at end of stream, `/dev/tty`
  stdin, `readlink -m`, fractional cell slicing with per-cell rounded
  boundaries, peak/hue-aware color classification, arbitration
  sidecars.

## D13. App-matrix geometry inheritance and clock-only diffs (methodology) — FIXED

- **Found**: the first post-merge matrix run failed tig, ranger,
  OpenCode, and Codex. Recordings contained 120-column/40-row cursor
  positions despite the scenario's 80x24 PTY setting. A direct probe
  showed the background runner exported `COLUMNS=120 LINES=40`.
- **Root cause**: applications such as tig and OpenCode may prefer
  `COLUMNS`/`LINES` over `TIOCSWINSZ`; the driver controlled only the
  ioctl channel, so both lanes could render a different geometry.
  Separately, tmux/ranger status bars contain the current minute, which
  can change between sequential lanes.
- **Fix**: `drive.py` pins `COLUMNS=80` and `LINES=24` before `pty.fork`
  and records both in recording metadata. A documented secondary
  `--normalize-clock` comparison handles only HH:MM status-bar fields;
  raw diffs are preserved and non-clock differences still fail.
- **Verified**: retry and final full matrix recordings contain 80x24
  metadata; final result 22 PASS / 2 PARTIAL (live htop/btop metrics) /
  0 FAIL / 0 BLOCKED. The initial tig geometry mismatch remained FAIL
  under clock normalization (negative control). See `integration/`.

---

## Arbitrated reference disagreements (KNOWN-DIFF)

### A1. ZWJ emoji sequence cell width — koga follows the spec

- DSR probe (`scripts/diff/step-diff.sh emoji-width`, evidence in
  `query-diffs/emoji-width/`): for U+1F469 U+200D U+1F4BB, kitty
  0.32.2 and xterm 390 advance **4 cells** (splitting the grapheme
  cluster: woman=2, ZWJ=0, laptop=2); koga advances **2** (whole
  cluster). Flags, plain emoji, CJK, and combining chars agree across
  all three.
- Arbitration: UAX #29 GB11 makes the ZWJ sequence one grapheme
  cluster; emoji presentation width is 2. Modern terminals (recent
  kitty, WezTerm, foot) render it as one 2-cell glyph. kitty 0.32.2
  and xterm 390 predate grapheme-cluster emoji sizing.
- **koga follows the current Unicode spec.** Recorded as known-diff
  in `screenshots/wide2/arbitration.json`.

### A2. CJK glyph shapes/intensity — rasterization difference

- koga renders CJK from fontconfig's top preference (WenQuanYi Zen
  Hei Mono) with unhinted fontdue rasterization; kitty uses its own
  fallback font with freetype hinting. Same characters, same colors,
  same positions; glyph shapes and stroke intensity differ (peak
  intensity 150-193 vs 220-223 on complex glyphs).
- Arbitration: legitimate rasterizer/fallback difference per mission
  section 5 ("different renderers can correctly produce different
  antialiasing and glyph rasterization"). The comparator classifies
  same-hue intensity differences as rasterization, not defects.

## Known gaps (not yet fixed)

- **G1. OSC 7501 (color-scheme query) unanswered** — neither kitty
  0.32.2 nor koga answers it (verified by probe); vibe proceeds after
  its timeout. Not a differential defect vs the available reference;
  recorded for future implementation.
- **G2. ~~Partial procedural box-drawing coverage~~ RESOLVED** —
  dashed lines (U+2504–250B, U+254C–254F), rounded corners
  (U+256D–2570), diagonals (U+2571–2573), and mixed single/double
  junctions (U+2520–254B) are now procedurally rendered. See D10.
- **G3. No font hinting** — fontdue is unhinted; complex glyphs
  (CJK) render dimmer than freetype-hinted references. Documented as
  a rasterizer limitation; correctness (right glyph, color, position)
  is unaffected.
- **G4. WezTerm / Ghostty unavailable** — downloads returned 404
  (9-byte "Not Found" files); macOS Terminal.app unavailable on
  Linux. Recorded as BLOCKED reference scenarios.
- **G5. macOS-specific behavior** — CoreText cascade
  (coretext.rs) is compile-verified only (`cargo check --target
  aarch64-apple-darwin`); not run on macOS hardware. Metal renderer
  pixel output has no readback path. See `scripts/phase7/macos-handoff.sh`
  for the user-run verification script.
- **G6. Symbols for Legacy Computing (U+1FB00–U+1FBFF)** — sextant
  block mosaics (U+1FB00–U+1FB3B, 60 chars) are now procedurally
  rendered (commit `a5b128d`). Remaining Legacy Computing characters
  (diagonal blocks U+1FB3C–U+1FBFF, vertical/horizontal line
  segments) fall back to font rendering. Lower priority (rarely used
  by mainstream TUI apps).

---

## D10. Braille patterns render as missing glyphs — FIXED (Phase VII follow-up)

- **Found**: user report on Apple Silicon Mac with UDEV Gothic 35NF;
  Braille Patterns (U+2800–U+28FF) render as missing glyphs. Ghostty
  renders the same strings correctly.
- **Root cause**: verified on Linux with fontTools — DejaVu Sans Mono
  has **0/256** Braille coverage. The font fallback chain resolved
  Braille to FreeMono (fontconfig) — a monospace font with different
  cell metrics, causing misaligned dots. On macOS (before CoreText
  fallback was added), the fontdb scan picked fonts in arbitrary
  order, often non-monospace fonts with wrong metrics or no coverage
  at all. UDEV Gothic 35NF (a Japanese font, even the Nerd Font
  patched variant) has zero Braille coverage.
- **Fix**: (a) procedural Braille rendering in `koga-render/src/boxes.rs`
  — all 256 patterns with mathematically correct dot positions (2×4
  grid, standard dot numbering), DPR-independent, renderer-independent
  (shared Scene/RenderItem model for GL + Metal); (b) `.notdef`
  rejection in `Face::glyph_index` (glyph ID 0 no longer counts as
  coverage); (c) CoreText cascade fallback on macOS
  (`koga-text/src/coretext.rs`).
- **Verified**: 17 new tests (dot positions, all-256 dot counts,
  bounds at 5 cell sizes, DPR scaling, quadrant centroid verification
  via CPU rasterizer). Corpus fixture `phase7-braille-all` PASS vs
  kitty. Diagnostic: `cargo run -p koga-text --example diagnose-glyphs`.
- **Commits**: `704a4ea`, `99e662c`, `cd7237d`.

## D11. Powerline symbols missing — FIXED (Phase VII follow-up)

- **Found**: user report — Powerline symbols including U+E0B0 and
  U+E0B2 are missing on macOS. Ghostty renders them correctly.
- **Root cause**: verified on Linux — DejaVu Sans Mono has **zero**
  Powerline PUA coverage. On Linux, fontconfig luckily finds JetBrains
  Mono (Nerd Font patched, in ~/.fonts). On macOS without a Nerd Font
  installed, the fontdb scan (pre-CoreText) picked arbitrary fonts or
  none. UDEV Gothic 35NF's Nerd Font patch may cover some Powerline
  codepoints but not all.
- **Fix**: (a) procedural Powerline rendering — filled triangles
  (E0B0/E0B2), thin chevrons (E0B1/E0B3), half/corner triangles
  (E0B4–E0BF), drawn as horizontal pixel strips for crisp edges at
  any DPR; (b) CoreText cascade fallback on macOS for any remaining
  PUA codepoints; (c) `.notdef` rejection prevents wrong-glyph
  rendering.
- **Verified**: 8 new tests (triangle geometry, mirror symmetry,
  edge-reaching, chevron vs triangle area, bounds at 5 sizes).
  Corpus fixture `phase7-powerline-all` PASS vs kitty. Screenshot
  differential: 1 wrong_color cell (procedural triangle edge vs font
  glyph edge antialiasing — both valid renderings).
- **Commits**: `704a4ea`, `99e662c`, `cd7237d`.

## D12. Some Nerd Font icons render, others don't — ROOT CAUSE DOCUMENTED

- **Found**: user report — some Nerd Font icons render correctly
  while others do not.
- **Root cause**: verified on Linux — no Nerd Font is installed.
  Each PUA codepoint resolves independently via fontconfig to
  whatever font happens to cover it: Unifont Sample (bitmap font,
  poor quality), MathJax (FA-Ext), DejaVu Sans (partial Octicons).
  The "some work, some don't" pattern is because different PUA
  ranges are covered by different fallback fonts with inconsistent
  quality and metrics. On macOS with UDEV Gothic 35NF (Nerd Font
  patched), icons in the patched ranges render; icons outside those
  ranges depend on the CoreText cascade (now implemented).
- **Fix**: (a) `.notdef` rejection prevents rendering wrong glyphs;
  (b) CoreText cascade on macOS provides system-recommended fallback;
  (c) diagnostic tool `diagnose-glyphs` shows the exact resolution
  path per codepoint. **User action required**: install a Nerd Font
  (e.g. JetBrainsMono Nerd Font, UDEV Gothic NF) for consistent icon
  rendering. Procedural rendering deliberately does NOT fabricate
  arbitrary Nerd Font icons.
- **Verified**: diagnostic output documents resolution path for
  representative PUA codepoints (U+F07C → Unifont Sample bitmap,
  U+F401 → Unifont Sample). Corpus fixture `phase7-nerd-font-sample`
  PASS (text-level; pixel quality depends on installed fonts).
- **Commits**: `bf0ca33`.

## D13. Glyph ID 0 (.notdef) treated as valid coverage — FIXED

- **Found**: code review during Phase VII font resolution audit.
- **Root cause**: `Face::glyph_index` returned `Some(0)` for chars
  mapped to glyph ID 0 (.notdef) in the cmap. Some fonts map unused
  codepoints to glyph 0, which was treated as "covers this char",
  causing .notdef boxes to render instead of falling through to a
  font with real coverage.
- **Fix**: `Face::glyph_index` now rejects glyph ID 0. Same filter
  applied to `fontconfig::resolve_char`, the fontdb scan path, and
  the new `coretext::resolve_char`. Added `Face::raw_glyph_index`
  for diagnostics to distinguish "not in cmap" from "mapped to
  .notdef".
- **Verified**: existing test suite passes (139 koga-core + 45
  koga-render + all others). Diagnostic tool shows raw vs filtered
  glyph index for each codepoint.
- **Commits**: `704a4ea`.
