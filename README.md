# koga

**Just a terminal. Anywhere.**

koga is a cross-platform terminal emulator written in Rust, licensed MIT.
It aims to be small in size, broad in compatibility, and beautiful in
every cell — a fast, lightweight terminal that stays out of the way of
your shell, your tools, and your workflow.

> **Current status: v0.1.0-alpha (Phase IX dev).** Linux differential
> evidence includes a 47-fixture compatibility corpus, a 24-application
> driven matrix, and cell-level screenshot comparisons against
> kitty/xterm ([Phase VII evidence](docs/verification/phase-vii)).
> Native Metal rendering and subsequent macOS input/resize fixes through
> `51d6aa2` are user-confirmed on Apple Silicon; new Phase IX changes
> still require the separate Mac checklist in
> [docs/MACOS.md](docs/MACOS.md). See
> [docs/PLATFORM_SUPPORT.md](docs/PLATFORM_SUPPORT.md) for verification
> levels and [docs/LIMITATIONS.md](docs/LIMITATIONS.md) for open gaps.

## What works today

- **Terminal core** (`koga-core`): grid with ring-buffer screen and
  bounded scrollback, cursor state and styles, SGR attributes incl.
  true color and colon subparameters, scrolling regions, origin mode,
  insert mode, pending-wrap semantics, alternate screen (1047/1048/1049),
  save/restore cursor, tab stops, charsets (incl. DEC Special Graphics),
  selective erase with DECSCA protection, resize with **reflow**
  (cursor tracked through rewrap), selection (simple/semantic/line),
  and scrollback search over logical (joined) lines.
- **Protocol layer** (`koga-protocol`): ECMA-48/VT parser built on the
  `vte` crate with bounded input buffers; C0/C1/ESC/CSI/OSC/DCS dispatch;
  responses for DA1/DA2, DSR, DECRQM/DECRPM, DECRQSS, XTGETTCAP, OSC
  color queries; OSC 4/7/8/10/11/12/52/104/133/633; a **protocol
  registry** (100+ entries) emitted as Markdown/JSON that tests keep
  honest — unimplemented features are never advertised.
- **PTY layer** (`koga-pty`): cross-platform child process + PTY via
  `portable-pty` (POSIX PTY on Unix, ConPTY on Windows); resize
  forwarding, clean child teardown (no zombies).
- **Configuration** (`koga-config`): single TOML file, 14 categories,
  strict unknown-key rejection, value validation, safe defaults
  (OSC 52 clipboard default **deny**).
- **CLI** (`koga`): `--version`, `--help`, `--config`,
  `--working-directory`, `--execute`, `--check-config`,
  `--print-default-config`, `--diagnostics`, `--protocols json|md`,
  `--headless`.
- **Headless runner**: runs a shell in a PTY, pumps output through the
  parser into the terminal core, and prints the resulting screen — the
  full terminal data path without a GPU. Used by the end-to-end tests.
- **Terminfo**: `terminfo/koga.ti` (compiles cleanly with `tic -x`),
  containing only implemented capabilities.

## Quick start

```sh
cargo build --release
./target/release/koga                    # GUI: window + your shell
./target/release/koga --headless -e /bin/sh -c 'echo hello from koga'
./target/release/koga --diagnostics
cargo test --workspace
cargo run --release -p koga-bench -- --json benchmarks/results.json
```

GUI keys: `Ctrl+Shift+T` new tab · `Ctrl+Shift+W` close tab ·
`Ctrl+Tab` next tab · `Ctrl+Shift+PageUp/PageDown` reorder ·
`Ctrl+Shift+C/V` copy/paste · `Ctrl+Shift+F` search ·
`Ctrl+Shift +/-` font size · `Ctrl+Shift+Space` reset the configured size.
Edit `~/.config/koga/koga.toml` while running — enabled changes apply live
without respawning shell sessions. An explicit `--config <PATH>` must name
an existing valid file; a missing implicit default file uses defaults.

Headless GUI verification on a machine without a display:

```sh
scripts/smoke-gui.sh        # Xvfb + llvmpipe: window, GL, shell, pixels
scripts/smoke-tabs.sh       # tabs driven by real X11 key events
scripts/smoke-config-reload.sh  # live fonts, GPU invalidation, shell preservation
scripts/validate-apps.sh    # vim, less, tmux, git, shells on the GUI
```

Install the terminfo so `TERM=koga` works inside koga:

```sh
tic -x -o ~/.terminfo terminfo/koga.ti
```

SSH to a host without koga's terminfo:

```sh
infocmp -x koga | ssh <host> 'tic -x -o ~/.terminfo -'
# or simply: TERM=xterm-256color for that session
```

## Architecture

```
┌─ koga-app ─────────────────────────────────────────────┐
│ CLI · headless runner                                   │
├─ koga-gui ──────────────────────────────────────────────┤
│ winit event loop · tabs · input · hot reload ·          │
│   ├─ Linux/Win/BSD: glutin OpenGL 3.3 (koga-render-gl)  │
│   └─ macOS: Metal (koga-render-metal, cfg-gated)        │
├─ koga-render ───────────────┬─ koga-text ──────────────┤
│ shared Scene model · tabs   │ fontdb · rustybuzz ·      │
│   (both backends consume)   │ fontdue · glyph atlas     │
├─ koga-config ───────────────┼─ koga-pty ────────────────┤
│ TOML config, validation     │ child process + PTY       │
├─ koga-protocol ─────────────┴───────────────────────────┤
│ vte parser → Perform → semantics · responses · registry │
├─ koga-core ──────────────────────────────────────────────┤
│ grid · cells · cursor · modes · scrollback · reflow ·    │
│ selection · search · unicode width policy                │
└──────────────────────────────────────────────────────────┘
    no OS, no GPU dependencies in core/protocol → fully
    headless-testable (cargo test -p koga-core -p koga-protocol)
```

Design decisions are recorded in [docs/adr/](docs/adr/). The protocol
compatibility matrix is generated from the registry:
[docs/PROTOCOLS.md](docs/PROTOCOLS.md).

## Performance (measured, this machine only)

Release build on AMD Ryzen 9 9955HX, Linux x86_64 — see
[benchmarks/results.json](benchmarks/results.json) for full data with
p50/p95/p99:

| Benchmark | Result |
|---|---|
| Parser, mixed workload | ~55–66 MB/s |
| SGR color per character | ~250 MB/s |
| Unicode (CJK + emoji + combining) | ~50–77 MB/s |
| Parser, byte-at-a-time feeding | ~44–48 MB/s |
| scroll_up (full screen) | ~0.5 µs |
| erase_display(2) | ~9 µs |
| Resize + reflow 100→60 cols | ~5 ms |
| Search, 100k lines | ~123 ms (miss, fat LTO) / ~190 ms (hit) |
| Release binary size | headless **1.20 MB** · GUI **4.18 MB** (target: ≤5 MB) |

These are koga-internal measurements, not comparisons against other
terminals. No performance claim is made without measurement; GUI-side
metrics (input latency, frame times, idle CPU) are not yet measured.
Software rendering (llvmpipe) numbers are reference values only, not
GPU performance. See [docs/SIZE.md](docs/SIZE.md) for the binary size
report and profile experiments.

## Documentation

- [docs/PLATFORM_SUPPORT.md](docs/PLATFORM_SUPPORT.md) — per-OS
  verification status (what is tested where, and what is not)
- [docs/PROTOCOLS.md](docs/PROTOCOLS.md) — protocol registry (generated)
- [docs/CONFIGURATION.md](docs/CONFIGURATION.md) — full TOML reference
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — crate responsibilities
  and data flow
- [docs/adr/](docs/adr/) — architecture decision records
- [docs/LIMITATIONS.md](docs/LIMITATIONS.md) — known limitations and
  the road to v0.1.0

## License

MIT — see [LICENSE](LICENSE).
