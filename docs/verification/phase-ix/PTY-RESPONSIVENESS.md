# Phase IX PTY responsiveness and bounded-work verification

## Defect and reproduction

At `eef4e4e`, each PTY proxy event drained its channel until empty and the
reader queued one proxy event per 16-KiB read. During continuous `yes`
output, real X11 keyboard input was not acknowledged within **2,000 ms**.
A first revision with only a bounded drain still timed out at **5,000 ms**,
demonstrating that per-turn limits alone did not remove the proxy-event
backlog. A paused-producer control acknowledged the same input in
**63.743 ms**, validating the harness.

See `pty-responsiveness/baseline/timeout.txt`.

## Change

- At most 64 KiB and 16 chunks are parsed per GUI event turn; one chunk is
  always accepted so an oversized read cannot stall progress.
- A pending chunk preserves FIFO order across budgets. Split escape and
  UTF-8 sequences remain byte-identical.
- Reader wakeups are coalesced with a per-tab atomic flag instead of one
  proxy event per read. Races may cause a harmless duplicate empty wakeup.
- A 64-chunk sync channel applies backpressure (64 × 16 KiB = 1 MiB queued
  chunks per tab, excluding current/parser/terminal storage) instead of
  unbounded channel/proxy growth.
- Child exit is deferred until pending output has drained. Manual tab/window
  closure remains immediate.
- Metal presentation, drawable count, resource synchronization, IME event
  handling, and synchronized-output logic are unchanged.

Transport tests cover 1,000 chunks in FIFO order, chunk/byte limits, an
escape/UTF-8 sequence split at the budget boundary, a single oversized
chunk, and empty/disconnected channels.

## Measured input acknowledgment

Conditions: AMD Ryzen 9 9955HX, Linux x86_64, Xvfb + llvmpipe software GL,
DejaVu Sans Mono 12pt, 80x24, 1,000 lines of scrollback, continuous `yes`
output for five seconds before input, then real X11 `MARKER` + Return.
The shell acknowledges input by creating a local result file. Three runs:

| Run | Latency | RSS before → after | Threads before → after |
|---|---:|---:|---:|
| 1 | 94.397 ms | 127,356 → 127,356 KiB | 14 → 14 |
| 2 | 147.791 ms | 127,148 → 127,148 KiB | 14 → 14 |
| 3 | 167.298 ms | 127,156 → 127,156 KiB | 14 → 14 |

Minimum **94.397 ms**, median **147.791 ms**, maximum **167.298 ms**, mean
**136.495 ms**. RSS/thread samples are identical before input and 0.5 s
after acknowledgment in each run. These short samples do not establish
long-duration stability or a memory-leak guarantee.

Reproduce:

```sh
SETTLE_SECONDS=5 scripts/smoke-pty-responsiveness.sh
# Paused-producer control:
STREAM=0 ITERATIONS=1 TIMEOUT_MS=2000 scripts/smoke-pty-responsiveness.sh
```

Evidence is in `pty-responsiveness/run-*`. This is software-rendering input
latency, **not macOS hardware performance**. Native Metal input/presentation
correlation and two-drawable behavior still require the macOS checklist.

## Post-change kitty differentials

All four screenshot fixtures pass after the scheduling change with identical
10x19 cells and zero un-arbitrated semantic cells: `shot1` (2
rasterization-only cells), `boxes2` (19), `text2` (20), and `wide2` (10 plus
four previously arbitrated ZWJ cells). Evidence is in `runtime-differential/`.

The first runtime run exposed a reference-harness flake: stale two-point
calibration produced an 800x461 kitty image versus koga's 800x456 and 33
false semantic cells. A geometry guard correctly blocked a later 800x460
mismatch. `scripts/diff/shot_diff.sh` now uses kitty's native
`resize-os-window --unit cells` and rejects pixel-shape mismatches instead
of inventing fractional cells. All four final results above use that path.

## Automated checks

- 384 workspace tests passed, zero failures.
- Strict `cargo clippy --workspace --all-targets -- -D warnings` passed.
- Both macOS GUI targets and `koga-render-metal` type-checked successfully.
- Isolated real-GUI smoke plus zsh/bash/dash/Vim/less/tmux/Git scenarios:
  7/7 passed (`gui-apps/summary.txt`). Vim insert/exit and less scroll/exit
  were exercised; this is not the complete mandatory application matrix.
