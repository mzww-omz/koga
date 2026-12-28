# koga binary size report (P13)

Measured on the Linux x86_64 development environment, Rust 1.100.1,
release profile: `lto = "thin"`, `strip = true`, `codegen-units = 1`,
default `opt-level = 3`. All numbers are the `koga` executable itself
(no dylibs; macOS .app bundle not built here — no macOS host).

| Build | Size | vs goal |
|---|---|---|
| Headless release (`--no-default-features`) | 1,232,960 B (1.18 MiB) | within 1–3 MB stretch goal |
| **GUI release (default features)** | **5,176,704 B (4.94 MiB)** | within 5 MiB; above 5,000,000 B decimal |
| GUI debug | 148,868,912 B (142 MiB) | debug info dominates; not distributed |

Dependency count (unique crates in tree):

| Tree | Crates |
|---|---|
| Headless | 47 |
| GUI (adds winit, glutin, glow, arboard, image, fontdb…) | 171 |

## Where the GUI size goes (approximate, from incremental measurements)

| Addition | Δ release binary |
|---|---|
| Headless core (parser, terminal, PTY, config) | 1.18 MiB (baseline) |
| winit + glutin + glow + arboard + koga-gui/render-gl | +3.2 MiB (measured at GUI milestone: 4,416,456 B) |
| `image` crate (png + jpeg decoders) | +0.76 MiB (5,176,704 B total) |

## Notes and honest caveats

- The 5 MB goal is met under the MiB interpretation (4.94 MiB < 5 MiB)
  but exceeded under the decimal interpretation (5.18 MB > 5.00 MB).
  Further reduction would need feature gating (e.g. jpeg decoder behind
  a non-default feature) — deferred rather than cutting user-visible
  format support, per the rule that size goals must not break
  compatibility.
- The headless binary meets the 1–3 MB stretch goal.
- macOS .app bundle size: not measured (no macOS host). The Metal path
  adds objc2 family crates; expect a larger binary than Linux GUI.
- Windows size: not measured (no Windows host).
- Strip is already enabled in the release profile; no separate
  stripped measurement is meaningful.
- Compressed distribution size: not measured (no packaging step yet).

## Reproduction

```sh
cargo build --release -p koga-app                        # GUI
stat -c%s target/release/koga
cargo build --release -p koga-app --no-default-features # headless
stat -c%s target/release/koga
cargo tree -p koga-app --prefix none | sort -u | wc -l
```
