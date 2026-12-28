# Known limitations and road to v0.1.0

This document is the honest gap list. Everything here is also reflected
in the protocol registry (`docs/PROTOCOLS.md`) and platform matrix
(`docs/PLATFORM_SUPPORT.md`).

## Not implemented (user-visible)

- **GUI runner**: no window, no tabs, no rendering. The project
  currently provides the complete terminal *data path* (PTY → parser →
  core) with a headless text runner, not a windowed application.
  Consequently: no font rendering, no glyph atlas, no HiDPI, no IME, no
  mouse input, no keyboard input encoding, no background images, no
  opacity/blur.
- **Graphics protocols**: SIXEL, Kitty graphics, iTerm2 inline images
  are parsed-and-discarded; DA1 does not advertise them.
- **Keyboard protocols**: CSI u, Kitty keyboard (query answers flags=0),
  modifyOtherKeys — mode state tracked, key encoding not implemented
  (no input layer yet).
- **Mouse reporting**: modes tracked; event encoding not implemented.
- **DECSLRM/DECLRMM** left/right margins: not implemented; DECRQM
  answers "not recognized".
- **Rectangular operations** (DECERA/DECFRA/DECCRA), ReGIS, Tektronix
  4014: not implemented.
- **DA3**: deliberately unanswered rather than answered wrongly.

## Known technical limitations

- **Search performance**: ~120–190 ms over 100k lines (measured). A
  persistent search index is future work (Phase F).
- **Reflow cursor tracking** is approximate for wide chars at wrap
  boundaries; content is never lost or split, but the cursor column may
  be off by one cell in rare wide-char edge cases.
- **DECRQSS** answers only scroll-region (`r`) and SGR (`m`, reported as
  default rendition); other requests get the "invalid" response.
- **OSC 52** events are surfaced to the app layer with default-deny
  policy; the headless runner drops them. No system clipboard
  integration exists yet.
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
