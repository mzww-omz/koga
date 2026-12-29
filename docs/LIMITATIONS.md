# Known limitations and road to v0.1.0

This document is the honest gap list. Everything here is also reflected
in the protocol registry (`docs/PROTOCOLS.md`) and platform matrix
(`docs/PLATFORM_SUPPORT.md`).

## Not implemented (user-visible), as of v0.1.0-alpha.2

- **Graphics protocols (partial, Phase IV)**: SIXEL, Kitty graphics
  (direct transmission), and iTerm2 inline images are implemented and
  verified on the Linux GUI (screenshots). Limits: SIXEL leaves the
  cursor unchanged (cell metrics unknown to the protocol layer) and
  supports no macros; Kitty refuses file/shared-memory transmission
  media (security policy), and does not support unicode placeholders,
  animation, or frames; iTerm2 downloads (inline=0) are not implemented.
  Images are dropped on window resize (reflow invalidates line
  anchors). Kitty delete by image/placement id matches koga-internal
  ids, not the sender's ids (v1).
- **DECSLRM/DECLRMM** left/right margins: not implemented; DECRQM
  answers "not recognized".
- **Rectangular operations** (DECERA/DECFRA/DECCRA), ReGIS, Tektronix
  4014: not implemented.
- **DA3**: deliberately unanswered rather than answered wrongly.
- **Window opacity**: the clear color carries the configured alpha, but
  true per-window transparency needs a compositor (X11) / layer
  support (macOS) and is not wired end-to-end.
- **Search UI**: the core search engine exists (headless); no
  interactive find bar in the GUI yet.
- **Color emoji, partial**: CBDT/CBLC PNG strikes (Noto Color Emoji,
  Segoe UI Emoji) and sbix PNG strikes (Apple Color Emoji) are decoded
  and rendered in color — CBDT verified on Linux with screenshots;
  sbix is parser-tested with a synthetic font but NOT yet run against
  the real Apple Color Emoji (no macOS host). **Not supported**:
  COLR/CPAL vector color fonts, sbix jpg/tiff graphic types. ZWJ
  sequences and skin-tone modifiers are not shaped as single glyphs:
  the base emoji renders in color and each modifier/ZWJ component
  occupies its own cell (often as tofu). Single-codepoint emoji and
  emoji+VS16 work.
- **macOS screenshot flag**: `--screenshot` works on the GL backend
  only; Metal readback is not implemented (use Cmd+Shift+4).
- **Symbols for Legacy Computing** (U+1FB00–U+1FBFF): not
  procedurally rendered; fall back to font rendering. Rarely used by
  mainstream TUI apps.
- **Nerd Font icons**: rendered through font fallback, not
  procedurally. Quality depends on installed fonts — a Nerd Font
  (e.g. JetBrainsMono Nerd Font) must be installed for consistent
  icon rendering. Without one, PUA codepoints resolve to whatever
  font fontconfig/CoreText picks (possibly bitmap fonts like
  Unifont). Use `cargo run -p koga-text --example diagnose-glyphs`
  to trace the resolution path for specific codepoints.

## Implemented in the GUI (alpha.2), verified on Linux/Xvfb

- Window, OpenGL 3.3 renderer, PTY integration, resize/DPI handling.
- Tabs: create/close/switch/reorder, per-tab PTY + state, minimal tab
  bar (hidden when single, configurable).
- Keyboard: legacy VT, CSI u, modifyOtherKeys, Kitty protocol encoding,
  bracketed paste; IME preedit overlay (never sent to PTY) + commit.
- Mouse: selection (click/double/triple), wheel scrollback, X10/X11/
  SGR/URXVT reporting.
- Config hot reload (mtime polling, sessions preserved), letter
  spacing, background images (PNG/JPEG, cover/contain/stretch/center/
  tile, 9 anchors, opacity, decode-time blur).
- Metal renderer for macOS: **type-checked only, never run** (see
  PLATFORM_SUPPORT.md).

## Known technical limitations

- **Search performance**: ~120–190 ms over 100k lines (measured). A
  persistent search index is future work (Phase F).
- **Reflow cursor tracking** is approximate for wide chars at wrap
  boundaries; content is never lost or split, but the cursor column may
  be off by one cell in rare wide-char edge cases.
- **DECRQSS** answers only scroll-region (`r`) and SGR (`m`, reported as
  default rendition); other requests get the "invalid" response.
- **OSC 52** events are surfaced to the app layer with default-deny
  policy; the GUI wires writes to the system clipboard (arboard) when
  policy allows, and answers reads only under explicit ReadWrite
  policy. The headless runner drops them.
- **Alt-screen resize** reflows the alternate grid independently; some
  full-screen TUI apps may redraw differently after resize (standard
  behavior varies across terminals).
- **Plain-text throughput** (~32–67 MB/s measured) is dominated by
  per-line scroll + history push; row reuse across scrolls is a known
  optimization opportunity (Phase F/L.1).

## Not verified

- All non-Linux-x86_64 platforms (see PLATFORM_SUPPORT.md).
- Long-duration stability (1h/8h/24h runs) — reproducible commands are
  provided by the test suite but were not executed at duration.
- Any performance comparison vs Alacritty/Ghostty/kitty/WezTerm.
- CI workflow has not run (nothing pushed).

## Road to v0.1.0 (remaining phases)

- **Phase C** (rendering): winit window, common render model, OpenGL
  backend first (Linux), then Metal (macOS); glyph atlas, font
  fallback, shaping (rustybuzz), HiDPI.
- **Phase D** (protocols): keyboard input encoding (legacy + CSI u),
  mouse encoding, SIXEL, kitty graphics, synchronized output frame
  coalescing.
- **Phase E** (usability): tabs, search UI, clipboard integration,
  keybindings, hot reload wiring, background images.
- **Phase F** (optimization): row reuse, search index, parser
  throughput work, binary size re-measurement, long-duration stress.
- **Phase G/N** (portability): Windows/macOS/BSD builds and runtime
  verification, real TUI app matrix (neovim, emacs, zellij, btop,
  lazygit, yazi, fzf...).
- **Phase H/O/P** (release): packaging (.app, brew, winget/zip, deb/
  arch packages), documentation audit, compatibility audit, release
  gates per the master specification.

## Contributing

See the milestone structure in the master specification. Rules that
apply to all contributions: no stubs reported as done, no unmeasured
performance claims, no per-application hacks, regression tests for
every fixed bug, small focused commits.

## Phase VII additions (differential verification findings)

- **No font hinting**: fontdue rasterizes unhinted; complex glyphs
  (CJK) render dimmer than freetype-hinted references (kitty). Same
  characters, colors, and positions; stroke intensity differs. A
  hinting rasterizer or stem-darkening pass is future work.
- **Partial procedural box drawing**: dashed lines, arcs, diagonals,
  and mixed single/double variants render from the font (dimmer than
  the procedural light/heavy/double lines).
- **OSC 7501 (color-scheme query) unanswered**: apps that query it
  (e.g. Mistral Vibe at startup) wait for their timeout. kitty 0.32.2
  also does not answer it.
- **ZWJ emoji width follows current spec** (whole cluster = 2 cells,
  UAX #29 GB11); kitty 0.32.2 and xterm 390 split the cluster (4
  cells). Arbitrated in docs/verification/phase-vii/DEFECTS.md A1.
- **macOS verification pending hardware**: Metal rendering, Retina
  scaling, JIS keyboard, Japanese IME, native text input, clipboard,
  focus/modifier/Backspace-Delete behavior are UNTESTED on hardware;
  run scripts/macos/verify-macos.sh on a Mac and complete
  scripts/macos/README.md before claiming them.
- **Reference coverage**: WezTerm/Ghostty could not be downloaded
  (404) in the verification environment; macOS Terminal.app
  unavailable on Linux.
