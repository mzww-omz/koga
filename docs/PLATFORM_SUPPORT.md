# Platform support and verification status

koga distinguishes clearly between what is **verified** and what is not.
Statuses used below:

- **Not tested** — never built or run on this platform
- **Compiled** — builds successfully
- **Unit tested** — automated tests pass on this platform
- **Runtime tested** — the binary runs and performs real work
- **GUI tested** — windowed/GPU operation verified
- **Hardware verified** — verified on real physical hardware

Last updated: v0.1.0-alpha.2 development session (Linux x86_64 host).

## Summary matrix

| Platform | Build | Core/protocol tests | PTY runtime | Real apps | GUI/Renderer |
|---|---|---|---|---|---|
| Linux x86_64 | ✅ Compiled | ✅ Unit tested (254 tests) | ✅ Runtime tested | ✅ zsh, bash, dash, vim, less, tmux, git | ✅ GUI tested (Xvfb + llvmpipe **software** rendering, real X11 input) |
| Linux ARM64 | ❌ Not tested | ❌ | ❌ | ❌ | ❌ |
| macOS ARM64 (Apple Silicon) | ✅ Compiled (cargo check, cross from Linux; zero warnings) | ❌ | ❌ | ❌ | ⚠️ Metal path type-checked only — **not linked or run on hardware** |
| macOS x86_64 (Intel) | ✅ Compiled (cargo check, cross) | ❌ | ❌ | ❌ | ⚠️ same as ARM64 |
| Windows x86_64 | ❌ Not tested (CI configured, not run) | ❌ | ❌ | ❌ | ❌ |
| Windows ARM64 | ❌ Not tested | ❌ | ❌ | ❌ | ❌ |
| FreeBSD | ❌ Not tested | ❌ | ❌ | ❌ | ❌ |
| OpenBSD | ❌ Not tested | ❌ | ❌ | ❌ | ❌ |
| NetBSD | ❌ Not tested | ❌ | ❌ | ❌ | ❌ |

### Verification levels achieved (Linux x86_64, this session)

1. **Compilation** — ✅ workspace builds clean, zero warnings.
2. **Headless logical rendering tests** — ✅ scene-model tests in
   koga-render (no GPU).
3. **Offscreen rendering** — ✅ GL renderer reads pixels back
   (`read_pixels`), used by the screenshot path.
4. **Virtual display runtime test** — ✅ Xvfb :99, real winit window.
5. **Software OpenGL runtime test** — ✅ Mesa llvmpipe (OpenGL 4.5
   core); screenshots inspected: colors, CJK, box drawing, tabs,
   background images all render correctly.
6. **Hardware GPU verification** — ❌ not possible in this environment.
7. **Actual user interaction verification** — ✅ partially: real X11
   key/mouse events via xdotool XTEST (typing, shortcuts, tab
   switching, vim insert mode); not a human daily-drive.

**Software rendering performance is never reported as hardware
performance.** No fps/latency claims are made from llvmpipe numbers.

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

- **The Metal renderer has never been linked or executed.** It is
  type-checked (`cargo check --target aarch64-apple-darwin` and
  `x86_64-apple-darwin`, zero warnings, APIs verified against the
  exact objc2-metal 0.3.2 bindings) but no macOS host has built or run
  it. First real run happens on the developer's MacBook Air — see
  [MACOS.md](MACOS.md). Treat macOS rendering as unverified until then.
- **Windows has never been built or run.** The GUI path there is
  winit + glutin (WGL) + ConPTY via portable-pty — all untested. CI
  jobs are configured but no remote is connected, so they have not
  run either.
- **BSD has never been built or run.**
- **Linux ARM64, Wayland** untested. The winit `wayland` feature is
  disabled (system libs unavailable in the dev environment); only the
  X11 backend is compiled.
- **Hardware GPU performance is unmeasured.** All GUI verification used
  Mesa llvmpipe (software). No latency/throughput/fps claims exist.
- **No performance comparison** against Alacritty/Ghostty/kitty has
  been performed on the GUI. Internal core benchmarks only
  (benchmarks/results.json).
- **Image protocols (SIXEL, Kitty graphics, iTerm2 inline images)** are
  still parsed-and-discarded; the shared-model image infrastructure
  (SceneImage/PlacedImage + texture paths in both backends) exists for
  background images, but terminal-received images are not yet placed.
- **Long-duration stability tests** (1h/8h/24h) not run.
- **Color emoji** (CBDT/sbix) not rasterized by fontdue — monochrome or
  tofu; see LIMITATIONS.md.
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
