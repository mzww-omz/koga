# Phase VI verification and open issues

Baseline 27768a2 was the clean local checkout after history rewriting.
The requested 41eeb22 object was absent. Native Apple Silicon macOS,
Apple M5, Retina 2×, Rust 1.96.0. Cargo.lock records the resolved graph.
No runtime dependency was added. The separate Python reference uses pyte
0.8.2 and wcwidth 0.9.6 for visible text and cursor comparisons only.

## Reproduce

Use Xcode Command Line Tools, stable Rust, Python 3 and a graphical
macOS session with screen capture and event posting enabled. Install
the reference in a disposable virtual environment.

```sh
python3 -m venv /tmp/koga-reference
source /tmp/koga-reference/bin/activate
pip install pyte==0.8.2 wcwidth==0.9.6
scripts/phase6-verify.sh
scripts/build-macos.sh
codesign --verify --deep --strict target/aarch64-apple-darwin/koga.app
```

For a pixel regression check, save a reviewed sRGB capture and compare
with another capture on the same display, scale and window geometry.
The fourth argument is the permitted changed pixel count. Each pixel
allows four levels per channel. Window shadows and focus can vary.

```sh
cargo run -p koga-gui --example pixels -- reference.png dist/check-srgb.png 0
```

The synthetic scene draws Japanese, a combining accent, boxes and blocks
on a True Color surface and scrolls once. The initial probe scrolled its
first row out of view. The corrected fixture reserves a row before the
text. On this host the corrected baseline and final screenshots differed
at 1,473,747 pixels. The final image contained 1,468,423 blue and 3,161
yellow pixels after ColorSync conversion. This confirms color presence,
with no independent golden image for typography.

## Input and application checks

Run scripts/phase6-input.sh with a disposable test line. The trace logs
raw keys, IME events, PTY bytes and screen text. Keep it private. Test
ANSI and JIS with English and Japanese sources. Type abc, press Backspace
three times and Return. Expect three DEL writes, three BS SPACE BS echoes,
columns 2, 1, 0 and an empty result. The automated macOS probe passed
with synthetic events and canonical erase set to DEL. Physical JIS and
Japanese IME remain pending. If spaces appear, compare the key events,
TX, RX and cursor before inspecting the frame. Repeat with the actual
application and its original tty settings using stty -a.

Compose 日本語, move the candidate selection, cancel, reconvert and commit.
Expect no TX during preedit and one UTF-8 commit. Repeat during search,
source switching, focus changes and paste. Check candidate position after
resize and moving between monitors. Check forward Delete, Option, dead
keys, Ctrl combinations, function keys, application cursors and keypad.
The search bar currently removes a scalar per Backspace. Multi-scalar
deletion and paste during composition need further work.

```sh
export TERMINFO="$PWD/dist/terminfo"
scripts/phase6-record.py dist/nvim.bin nvim -u NONE -i NONE -n <<'INPUT'
69616263
7f7f7f
e697a5e69cace8aa9e
1b
resize 32 100
resize 24 80
3a7161210d
INPUT
target/debug/examples/replay < dist/nvim.bin
```

The recorder writes raw output to a new file. Feed hex input and resize
commands on stdin. Replay uses fixed 80×24 geometry, so resize timing
and query replies require live checks. Neovim exited successfully and
the replay restored a blank primary screen. Vim and less passed existing
headless PTY tests. zsh launched in the smoke runner. OpenCode and Codex
were installed but interactive sessions remain unverified. Vibe, tmux,
btop, lazygit, fzf and fish were absent from PATH. SSH and interactive
Git remain pending. For each application check startup, input, editing,
scrolling, resizing, colors, alternate screen, mouse and shell restoration.
Use a disposable repository and a test SSH host.

## Compatibility and defect audit

| Area | Evidence and remaining work |
| --- | --- |
| CSI and SGR | Scalar dispatch treated RGB operands as independent attributes. Fixed grouped colors, indexed colors and colon RGB slots. Fragmented tests cover resets, bold/dim leakage and underline color. |
| BCE and wide cells | Scrolling used default blanks. Editing could retain half glyphs, combining marks and links. Fixed and tested. Protected-cell metadata and reflow boundaries need more coverage. |
| Controls | Seven pyte comparisons passed for erase, wide text, editing, scroll margins, colors, save/restore and wrap. Existing protocol tests cover OSC, DCS, C0/C1, malformed input, queries, tabs, alternate screen and origin mode. REP now survives fragmented reads. |
| TERM | Removed memory lock, keypad Enter and flash claims. tic and registry checks passed. Full capability parity remains open. Install koga.ti on the target host. |
| Keyboard | modifyOtherKeys level persists across reads. Kitty reports zero supported flags. Focus reports and synchronized redraw suppression added. Test rapid mode changes and timeout recovery live. |
| Rendering | Fixed face-specific shaping, collection indices, conceal, fractional background edges and shared Metal resource overwrites. Native M5 scene passed. Multi-page atlas eviction, emoji, overlays, ligatures, other fonts, scaling and GL need pixel tests. |
| Search | Bounded 256-row transfers, generation rejection and capped results. Continuous PTY output may restart scans indefinitely. Cross-wrap highlights still need per-row ranges. |
| Lifecycle | macOS PTY tests hung in wait4 before draining output. Reading first resolved the hang. Large writes, child teardown and repeated windows need stress checks. |

Reference material includes XTerm control sequences and Alacritty's
terminal scrolling implementation. Koga retains its own core and renderer.

## Performance

Same native release benchmark, one run per revision. Search averages
use five iterations. These timings measure the scanner, excluding GUI
scheduling and snapshot transfer.

| Workload | Baseline | Final |
| --- | ---: | ---: |
| Mixed parser | 52.3 MB/s | 72.8 MB/s |
| Plain print | 88.0 MB/s | 98.9 MB/s |
| CJK and emoji | 75.6 MB/s | 81.5 MB/s |
| 100k search miss | 138.68 ms | 20.78 ms |
| 100k uncapped hit | 199.53 ms | 45.95 ms |
| 100k capped hit | 99.21 ms | 17.7 µs |

Pending measurements include startup, idle CPU and memory, PTY throughput,
input latency, frame pacing and resize stress. Native menus, title updates,
window restoration, transparency and lifecycle checks remain open.
Linux runtime and Intel macOS were not exercised in this phase.
