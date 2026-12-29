# Platform support and verification status

Verification levels are distinct:

- **Compiled** — the target builds or type-checks successfully.
- **Unit tested** — automated tests pass on that target.
- **Runtime tested** — the binary performs real PTY/terminal work.
- **GUI tested** — a real window and renderer produce verified output.
- **Hardware verified** — the relevant path ran on physical hardware.

Current Phase IX development baseline: `51d6aa2`. Linux results below are
on x86_64. Xvfb/llvmpipe results are **software rendering**, never hardware
GPU performance evidence.

## Summary matrix

| Platform | Build | Tests / runtime | GUI / renderer |
|---|---|---|---|
| Linux x86_64 | Compiled | Workspace unit/integration tests; PTY and real-application runtime tested | GUI tested with X11/Xvfb + llvmpipe; kitty/xterm differential evidence |
| Linux ARM64 | Not tested in this environment | Not tested | Not tested |
| macOS ARM64 (Apple Silicon) | Native build and cross type-check verified | Native scenarios and user-confirmed interactive fixes through `51d6aa2`; full current workspace run not evidenced here | Metal hardware verified for the native scene and reported Metal/input/resize fixes; Phase IX reload changes need native pixel verification |
| macOS x86_64 (Intel) | Cross type-check verified | Not runtime tested | Not hardware verified |
| Windows x86_64 | Not tested in this environment | ConPTY path present, not runtime tested | OpenGL path present, not runtime tested |
| Windows ARM64 | Not tested | Not tested | Not tested |
| FreeBSD | Not tested | Not tested | Not tested |
| OpenBSD | Not tested | Not tested | Not tested |
| NetBSD | Not tested | Not tested | Not tested |
| Wayland (any OS) | Wayland winit/glutin features are not enabled in the current dependency configuration | Not tested | X11 execution is not Wayland evidence |

## Linux verification

- `cargo test --workspace`, strict Clippy, release builds, headless PTY
  tests, and real application scenarios are run locally.
- Phase VII evidence contains 47 compatibility fixtures, 24 driven
  applications, query arbitration, and cell-level screenshot comparisons.
  These are historical results; Phase IX changes require the new runs
  recorded in the Phase IX report.
- GUI smoke tests use a real winit window, OpenGL context, X11 input and
  pixel readback under Xvfb. `scripts/smoke-config-reload.sh` additionally
  verifies live font changes, GPU atlas replacement, invalid-reload
  rollback, and shell-process preservation with software GL.
- kitty and Alacritty are installed in the Phase IX Linux environment;
  kitty/xterm produced the recorded Phase VII evidence. No Ghostty or
  WezTerm result is claimed without an executed comparison.

## macOS verification

User-confirmed Apple Silicon behavior through `51d6aa2` includes native
Metal rendering, physical JIS Backspace/input fixes, Japanese IME event
handling, startup resize behavior, macOS terminfo fallback, shaped-run
caching, and two-drawable presentation. Phase VI records a native Apple M5
Retina scene. These results do not establish every key, application,
monitor, or sustained-workload scenario.

Phase IX font resolution/config diagnostics and cache-epoch upload
invalidation are cross type-checked for both macOS architectures and
runtime-tested only with Linux software GL. On Apple Silicon, verify live
font reload pixels, invalid-reload rollback, shell preservation, actual
Retina scale, two-drawable configuration, and input/presentation timing.
Sleep/wake, occlusion, monitor transitions, external GPUs, Intel macOS,
and long-duration pacing remain open.

## Not verified

- Native Windows builds/runtime, ConPTY behavior, DPI, clipboard and input.
- FreeBSD, OpenBSD and NetBSD builds/runtime; they are separate targets,
  not one generic "BSD" result. `scripts/bsd-vm-check.sh` is provided but
  has not been executed here.
- Native Wayland connection, EGL, input, clipboard and scaling.
- Long-duration (1h/8h/24h) stability and resource-growth runs.
- Hardware GPU performance comparisons. Software-rendering timings must
  not be presented as macOS or discrete-GPU performance.

## CI

`.github/workflows/ci.yml` defines Linux, macOS and Windows builds/tests,
strict linting, benchmarks, and Xvfb smoke tests. No remote CI run is
claimed in this local phase; nothing is pushed without permission.
