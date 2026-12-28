# Phase VII performance report (section 12)

Measured with `scripts/diff/perf_report.sh` on the verification
machine; raw numbers in `raw.txt`. Correctness was never traded for
benchmark results — all measurements were taken after the
correctness fixes of this phase.

## Environment and methodology

- CPU: AMD Ryzen 9 9955HX (4 cores visible), 4 GB RAM
- OS: Linux 7.3.11 (arch1) x86_64
- Display: Xvfb :99 1920x1080x24, **software rendering (llvmpipe)** —
  GPU numbers on real hardware will differ substantially
- Terminals: koga 0.1.0-alpha.1, kitty 0.32.2, alacritty 0.13.2
- GUI lanes pinned to 80x24, font size 12, default configs otherwise
- 3 runs each, medians reported; idle sampled over 10 s after 3 s
  settle

## Results

| Metric | koga | kitty | alacritty |
|--------|------|-------|-----------|
| GUI startup (launch → mapped window) | **0.053 s** | 0.517 s | 0.106 s |
| Idle CPU (10 s sample) | **0.10 %** | 1.30 % | 0.00 % |
| Idle RSS | 124 MB | 151 MB | 126 MB |
| Headless PTY throughput (parser+grid) | 27.0 MB/s | n/a | n/a |
| cat 2.6 MB (PTY drain, see caveat) | **0.005–0.014 s** | 0.053–0.067 s | 0.070–0.098 s |
| cat 2000 unicode lines (PTY drain) | 0.002–0.003 s | 0.001–0.001 s | 0.006–0.009 s |
| 100k-line scrollback load (headless) | 0.28 s, 32 MB maxrss, 38.3 MB/s | n/a | n/a |

## Caveats (read before citing any number)

1. **Software rendering**: all GUI numbers were taken under Xvfb with
   llvmpipe. RSS in particular includes software-GL buffers and is
   not representative of GPU-backed macOS Metal rendering. Idle CPU
   for kitty includes its render loop behavior under Xvfb.
2. **"cat" lanes measure PTY drain rate, not render completion**: the
   timer stops when the writer finishes writing to the PTY, which
   happens when the terminal reads from the master — rendering may
   lag behind. koga's batched PTY reading drains faster than kitty's
   render-paced reading; this is a throughput characteristic, not a
   claim that pixels appear sooner. The unicode-lane numbers are
   noise-dominated at these sizes (milliseconds) and are reported for
   completeness only.
3. **Headless throughput (27–38 MB/s)** measures parser + grid update
   with no rendering; it is the core's ceiling, not an end-to-end
   user-visible rate.
4. Startup measures time to first mapped window, not time to first
   correctly rendered frame.

## Conclusions

- koga starts fastest (0.053 s vs 0.106/0.517 s) and idles at lower
  CPU than kitty (0.10 % vs 1.30 %) in this environment.
- Core throughput (27–38 MB/s parse+grid) is adequate for typical
  workloads; the 100k-line scrollback loads in 0.28 s with 32 MB
  maxrss, so large-scrollback memory is linear and modest.
- No performance regression was introduced by the Phase VII
  correctness fixes (procedural box drawing adds rects only for
  box/block cells; pixel snapping is arithmetic per item).
- **Not measured** (environment limits): GPU frame pacing, rendering
  latency under real GPUs, macOS Metal performance, search
  responsiveness over large scrollback (interactive). These remain
  UNTESTED and are listed as follow-ups, not claimed.
