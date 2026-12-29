# Phase IX configuration and font-reload verification

Baseline: `51d6aa2`. These are Linux x86_64 results, not macOS hardware
results. Detailed logs and losslessly recompressed screenshots are beside
this report in `differential/` and `config-reload/`.

## Semantic compatibility corpus

The 47-fixture corpus was replayed against kitty with identical geometry:
**44 PASS, 3 arbitrated KNOWN-DIFF, 0 FAIL, 0 BLOCKED**. The three known
diffs are the previously documented reference/specification disagreements.
See `corpus-summary.txt`.

## Kitty screenshot differentials

Conditions: kitty 0.32.2, Xvfb/llvmpipe, 80x24 cells, monospace 12pt,
identical fixtures and full pinned palette, cursor hidden. koga and kitty
both measured 10x19 cells. The comparator classifies semantic cells
separately from rasterization-only differences.

| Fixture | Semantic cells | Rasterization-only cells | Pixels within tolerance | Result |
|---|---:|---:|---:|---|
| `shot1` | 0 | 2 | 99% | PASS |
| `boxes2` | 0 | 19 | 99% | PASS |
| `text2` | 0 | 20 | 98% | PASS |
| `wide2` | 0 un-arbitrated; 4 documented ZWJ known-diffs | 10 | 99% | PASS |

The `wide2` arbitration is unchanged: koga follows UAX #29 grapheme
clustering and assigns the ZWJ sequence two cells; kitty 0.32.2/xterm 390
split it into four. No application-specific workaround was added.

Reproduce on a disposable display (the helpers stop kitty/koga processes):

```sh
scripts/diff/shot_diff.sh docs/verification/phase-vii/screenshots/shot1.bin shot1 /tmp/shot1
scripts/diff/shot_diff.sh docs/verification/phase-vii/screenshots/boxes2.bin boxes2 /tmp/boxes2
scripts/diff/shot_diff.sh docs/verification/phase-vii/screenshots/text2.bin text2 /tmp/text2
scripts/diff/shot_diff.sh docs/verification/phase-vii/screenshots/wide2.bin wide2 /tmp/wide2
```

## Live configuration reload

`scripts/smoke-config-reload.sh` uses its own Xvfb display and koga
processes. A static shell writes its PID once and prints `reload-marker`.
The config changes from DejaVu Sans Mono 12pt (16px, 10x19 cells) to 18pt
(24px, 15x28 cells), then invalid TOML is saved. A fresh 18pt launch is
resized to identical client geometry as the rendering oracle.

| Check | Result |
|---|---|
| Shell PID before/after reload and after invalid reload | Identical (`pid-before`, `pid-after`, `pid-after-invalid`) |
| Initial A vs reloaded B | 1,913 changed pixels; font change is visible |
| Reloaded B vs invalid-reload frame | 0 changed pixels; previous config retained |
| Reloaded B vs fresh B at identical geometry | 0 changed pixels |
| Explicit `/dev/null` through real GUI startup | Logs `source=file`, not missing defaults (`special-config.log`) |
| Negative control: GL epoch invalidation disabled | Test FAILs; 1,493 pixels differ from fresh B |

This verifies live font changes, monochrome GPU atlas replacement,
invalid-reload rollback, and shell-process preservation under software GL.
It does not verify Metal on Apple Silicon. The remaining native checklist
is in `docs/MACOS.md`.

## Automated checks

- 380 workspace tests passed, zero failures.
- Strict `cargo clippy --workspace --all-targets -- -D warnings` passed.
- `aarch64-apple-darwin` and `x86_64-apple-darwin` GUI type-checks passed;
  `koga-render-metal` also type-checked for Apple Silicon.
- `koga-app --no-default-features` check passed; the headless-only build
  does not acquire the GUI font-diagnostics dependency.
