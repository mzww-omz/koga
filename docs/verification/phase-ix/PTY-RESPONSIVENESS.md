# Phase IX PTY responsiveness and bounded-work verification

## Defect reproduction and follow-up

At `eef4e4e`, each PTY proxy event drained until empty and the reader queued
one proxy event per 16-KiB read. Continuous `yes` output prevented real X11
input from being acknowledged within **2,000 ms**. A bounded-drain-only
revision still timed out at **5,000 ms**. A paused-producer control passed in
**63.743 ms**, validating the harness.

The first coalescing revision (`cde8d1c`) passed initial trials, but review
identified a remaining always-deferred risk: self-queued user events could
keep winit from reaching `AboutToWait`. The final follow-up removes GUI
self-wakeups entirely and moves bounded drains into `AboutToWait`.

See `pty-responsiveness/baseline/timeout.txt`.

## Final scheduling model

- User events only mark `pty_more` and request `ControlFlow::Poll`; they do
  not drain or requeue themselves.
- `AboutToWait` parses at most 64 KiB and 16 chunks per flagged tab, then
  handles exit closure and dirty redraw. Polling continues only while work
  remains, allowing input between budgets. Idle operation returns to `Wait`.
- A pending chunk preserves FIFO order. Split escape and UTF-8 sequences
  remain byte-identical; one oversized chunk is always accepted.
- The reader wake flag stays set during drains. An empty drain clears it and
  rechecks the channel, preserving a concurrent chunk and preventing a lost
  wake. Sustained output therefore cannot continuously requeue user events.
- A 64-chunk sync channel applies backpressure (1 MiB of queued 16-KiB chunks
  per tab, excluding current/parser/terminal storage).
- Child exit waits for pending output. Manual tab/window closure is immediate.
- Metal presentation, drawable count, resource synchronization, IME handling,
  and synchronized-output logic are unchanged.

Transport tests cover 1,000-chunk FIFO order, chunk/byte limits, split
escape/UTF-8 boundaries, oversized chunks, disconnected channels, and the
empty-drain recheck path.

## Measured input and redraw liveness

Conditions: AMD Ryzen 9 9955HX, Linux x86_64, Xvfb + llvmpipe software GL,
DejaVu Sans Mono 12pt, 80x24, 1,000 lines of scrollback. Continuous `yes`
output runs for five seconds before `MARKER`. `PING` is then sent while the
producer is still active. `STOP` ends the producer and requests a full red
frame. Each exchange has a five-second deadline.

| Run | MARKER | PING | STOP | RSS before → after | Threads | Red coverage |
|---|---:|---:|---:|---:|---:|---:|
| 1 | 55.412 ms | 51.092 ms | 41.889 ms | 127,068 → 127,616 KiB | 14 → 14 | 97.1596% |
| 2 | 65.052 ms | 43.047 ms | 43.590 ms | 128,084 → 128,428 KiB | 14 → 14 | 97.1596% |
| 3 | 58.175 ms | 40.349 ms | 40.500 ms | 127,528 → 127,816 KiB | 14 → 14 | 97.1596% |

- MARKER: min **55.412**, median **58.175**, max **65.052**, mean **59.546 ms**.
- PING: min **40.349**, median **43.047**, max **51.092**, mean **44.829 ms**.
- STOP: min **40.500**, median **41.889**, max **43.590**, mean **41.993 ms**.

The strengthened harness acknowledges STOP only after the red output, then
requires at least 95% of pixels to pass explicit red/green/blue thresholds;
the former red-channel mean could not reject an incomplete frame. Every run
passed at 97.1596% coverage. RSS increased 288–548 KiB after final readback;
thread count stayed at 14. These short samples do not establish long-duration
stability or a memory-leak guarantee. Recursive process-tree cleanup left no
test processes behind.

Reproduce:

```sh
SETTLE_SECONDS=5 scripts/smoke-pty-responsiveness.sh
# Paused-producer control:
STREAM=0 ITERATIONS=1 TIMEOUT_MS=2000 scripts/smoke-pty-responsiveness.sh
```

Evidence is in `pty-responsiveness/run-*`. These are software-rendering
results, **not macOS hardware performance**.

## Final kitty differentials

All four screenshot fixtures pass on the final scheduler with identical
10x19 cells and zero un-arbitrated semantic cells: `shot1` (2
rasterization-only cells), `boxes2` (19), `text2` (20), and `wide2` (10 plus
four previously arbitrated ZWJ cells). Evidence is in `runtime-differential/`.

An earlier harness flake produced mismatched 800x461/800x460 reference images
and false semantic cells. `scripts/diff/shot_diff.sh` now uses kitty's native
`resize-os-window --unit cells` and rejects pixel-shape mismatches. All final
results use that deterministic path.

## Automated checks

- 388 workspace tests passed, zero failures.
- Strict `cargo clippy --workspace --all-targets -- -D warnings` passed.
- Release build and both macOS GUI type-checks passed.
- Final isolated real-GUI smoke plus zsh/bash/dash/Vim/less/tmux/Git
  scenarios passed 7/7 (`gui-apps/summary.txt`), including Vim insert/exit
  and less scroll/exit. This is not the complete application matrix.

Native Metal input/presentation correlation and two-drawable behavior still
require the macOS checklist. No 1h/8h/24h stability claim is made.
