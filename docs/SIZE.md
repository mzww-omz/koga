# koga binary size report (P13 / Phase III P2.37–38)

Measured on the Linux x86_64 development environment, Rust 1.100.1.
Current release profile: `lto = "fat"`, `strip = true`,
`codegen-units = 1`, `panic = "abort"`, default `opt-level = 3`.
All numbers are the `koga` executable itself (no dylibs; macOS .app
bundle not built here — no macOS host).

| Build | Size | vs goal |
|---|---|---|
| Headless release (`--no-default-features`) | 1,199,096 B (1.14 MiB) | within 1–3 MB stretch goal; +33 KB vs Phase III (SIXEL decoder + Kitty parser + image model; PNG decoder stays feature-gated out) |
| **GUI release (default features)** | **4,180,512 B (3.99 MiB)** | below 5 MB primary; +178 KB vs Phase III final (inline image protocols: SIXEL decoder, Kitty parser, iTerm2, image model, scene layer) |
| GUI debug | ~142 MiB | debug info dominates; not distributed |

Dependency count (unique crates in `cargo tree -p koga-app --edges normal`):

| Tree | Crates (Phase II) | Crates (now) |
|---|---|---|
| Headless | 47 | 47 |
| GUI | 171 | 134 |

## Phase III size work (measured, not guessed)

### 1. Dependency audit finding: glutin-winit default features

`glutin-winit = "0.4"` used its default features, which include
`wayland` and `wgl`. This pulled the entire Wayland client stack
(wayland-client, wayland-backend, wayland-protocols,
smithay-client-toolkit, calloop, …) into every Linux build even though
koga's winit is X11-only (`default-features = false, features =
["x11", "rwh_05"]`). Fixed with:

```toml
glutin-winit = { version = "0.4", default-features = false,
                 features = ["egl", "glx", "x11"] }
```

Impact (release binary, thin LTO at the time): 5,176,704 B →
4,256,568 B (**−920 KB, −17.8%**) and 159 → 134 unique normal-deps.
No functionality change: GUI smoke tests, tab smoke tests, and all 260
tests pass identically before/after. Wayland support remains
disabled/unverified either way (see docs/PLATFORM_SUPPORT.md); this
change does not claim or remove Wayland support.

### 2. Release profile experiments (GUI binary, after fix 1)

| Profile | Size | Parser throughput | Notes |
|---|---|---|---|
| thin LTO, opt 3 (Phase II default) | 4,256,568 B | 50.8 MB/s | baseline |
| **fat LTO, opt 3 (adopted)** | **3,953,440 B** | 50.3 MB/s | −303 KB; plain-text print 54→69 MB/s, 100k search 140→123 ms (within noise to better) |
| thin LTO, opt-level="z" | 3,774,200 B | 27.9 MB/s | **rejected**: −45% parser throughput, search 140→224 ms |
| fat LTO, opt-level="z" | 3,103,592 B | ~28 MB/s (est.) | **rejected**: same throughput cost |

Decision: `lto = "fat"` with default `opt-level = 3`. (Later: color
emoji support — CBDT/CBLC parser + PNG decode in koga-text behind the
`color-emoji` feature, enabled by the GUI only — added +49 KB to the
GUI binary; the headless binary is unchanged at 1,166,008 B.) Fat LTO costs
longer link times (build-only). `opt-level="z"` was rejected because a
terminal emulator's parser/grid hot paths must not pay a 45–80%
throughput penalty for ~800 KB; the size goals are already met without
it. Benchmarks: `cargo run --release -p koga-bench` (x86_64 Linux,
llvmpipe host; CPU-bound numbers, not GPU measurements).

### 3. What was NOT done

- No feature gating of user-visible format support (jpeg decoder stays
  in the default build).
- No dependency removals beyond the glutin-winit feature fix; the
  remaining 134 crates were reviewed as platform essentials
  (winit/glutin/glow/x11rb), fonts (fontdue/fontdb/rustybuzz/
  ttf-parser), image decoding (image/png/jpeg), config (serde/toml),
  and their transitive deps.

## Honest caveats

- macOS .app bundle size: not measured (no macOS host). The Metal path
  adds the objc2 family; expect a different (likely larger) binary than
  Linux GUI. `scripts/build-macos.sh` produces it on a Mac.
- Windows size: not measured (no Windows host).
- Compressed distribution size: not measured (no packaging step yet).
- Software rendering (llvmpipe) numbers above are CPU-bound parser/grid
  benchmarks; they say nothing about GPU performance.

## Reproduction

```sh
cargo build --release -p koga-app                        # GUI
stat -c%s target/release/koga
cargo build --release -p koga-app --no-default-features # headless
stat -c%s target/release/koga
# NOTE: the headless build overwrites target/release/koga; rebuild
# with default features before GUI use.
cargo tree -p koga-app --edges normal --prefix none | sort -u | wc -l
cargo run --release -p koga-bench
```
