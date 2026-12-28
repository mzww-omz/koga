# Platform support and verification status

koga distinguishes clearly between what is **verified** and what is not.
Statuses used below:

- **Not tested** — never built or run on this platform
- **Compiled** — builds successfully
- **Unit tested** — automated tests pass on this platform
- **Runtime tested** — the binary runs and performs real work
- **GUI tested** — windowed/GPU operation verified
- **Hardware verified** — verified on real physical hardware

Last updated: v0.1.0-alpha.1 development session (Linux x86_64 host).

## Summary matrix

| Platform | Build | Core/protocol tests | PTY runtime | Real apps | GUI/Renderer |
|---|---|---|---|---|---|
| Linux x86_64 | ✅ Compiled | ✅ Unit tested (194 tests) | ✅ Runtime tested (headless) | ✅ vim, tmux, less | ❌ Not implemented |
| Linux ARM64 | ❌ Not tested | ❌ | ❌ | ❌ | ❌ |
| macOS ARM64 (Apple Silicon) | ❌ Not tested | ❌ | ❌ | ❌ | ❌ |
| macOS x86_64 (Intel) | ❌ Not tested | ❌ | ❌ | ❌ | ❌ |
| Windows x86_64 | ❌ Not tested | ❌ | ❌ | ❌ | ❌ |
| Windows ARM64 | ❌ Not tested | ❌ | ❌ | ❌ | ❌ |
| FreeBSD | ❌ Not tested | ❌ | ❌ | ❌ | ❌ |
| OpenBSD | ❌ Not tested | ❌ | ❌ | ❌ | ❌ |
| NetBSD | ❌ Not tested | ❌ | ❌ | ❌ | ❌ |

## What "runtime tested" means here

On the Linux x86_64 development host, the following were executed and
verified in this session:

- `cargo test --workspace` — 194 tests pass (core, protocol, conformance
  incl. fuzz smoke, PTY, config, app E2E).
- `koga --headless -e /bin/sh -c ...` — real shells execute; screen
  output, SGR colors, cursor addressing, erase, alternate screen,
  scrollback, wide chars, OSC titles, and exit codes verified.
- `vim`, `tmux`, `less` run inside koga with `TERM=koga` against
  koga's own compiled terminfo (`terminfo/koga.ti`, validated with
  `tic -x`). These run as automated tests that skip when unavailable.
- `koga-bench` — performance measurements recorded in
  `benchmarks/results.json`.
- Release binary size measured: 1.2 MB.

## What is NOT verified (explicitly)

- **No GUI exists yet.** There is no winit window, no Metal renderer,
  no OpenGL renderer, no font rasterization, no tabs, no mouse/keyboard
  input layer. Nothing in this document should be read as claiming
  otherwise. The render-model separation required for future backends
  (core exposes grid/cells/damage) is in place.
- **No other OS has been built or run.** Windows ConPTY support comes
  from `portable-pty` but is untested. macOS/BSD are untested. The
  code uses `cfg(unix)`-agnostic APIs where possible, but portability
  is a hypothesis until tested.
- **No performance comparison** against Alacritty/Ghostty/kitty has
  been performed. Internal benchmarks only.
- **No long-duration stability tests** (1h/8h/24h) have been run.
- **No hardware GPU verification** of any kind.

## CI

`.github/workflows/ci.yml` runs fmt, clippy, tests, and release builds
on Linux x86_64, macOS ARM64, macOS x86_64, and Windows x86_64, plus a
benchmark job. **This CI has not been executed** (no remote push was
made; per project rules, nothing is published without permission).

BSD has no GitHub-hosted runners. A reproducible VM procedure is
provided at `scripts/bsd-vm-check.sh` (FreeBSD/OpenBSD/NetBSD via
QEMU); it has **not been executed** in this session.

## Per-platform notes for future verification

### Linux
- Wayland and X11 must be tested separately once a GUI exists.
- IBus/Fcitx5 IME integration is untested (no input layer yet).
- Fractional scaling behavior untested.

### macOS
- Metal renderer, CoreText font backend, native IME, Command-key
  shortcuts, .app bundling: all unimplemented/untested.
- Apple Silicon (M-series) is the primary target when rendering lands.

### Windows
- ConPTY via portable-pty: untested.
- OpenGL driver compatibility across GPUs: untested.
- Per-monitor DPI awareness: untested.
- PowerShell/cmd.exe/WSL behavior: untested.

### BSD
- `portable-pty` supports the BSDs; koga itself has not been compiled
  there. Linux-specific assumptions audit is pending (Phase N.4).
