# Phase IX emulator state fixes

Baseline: `d3aebb1`. Each defect was reproduced before the fix and compared
with mature terminals using the same local child, geometry, and raw response
captures. These are terminal-semantics checks, not appearance comparisons.
An independent read-only re-review reported no blocking findings in the final
diff.

## 1. DSR / DECXCPR report formatting

Two report defects were fixed:

- `CSI ? 6 n` was routed through ordinary DSR and lost its private `?` marker.
- Both standard and private cursor reports used an absolute row in DECOM
  origin mode instead of a scroll-region-relative row.

| Probe | kitty before | koga before | koga after |
|---|---|---|---|
| Absolute `CSI ? 6 n` | `CSI ? 1 ; 1 R` | `CSI 1 ; 1 R` | `CSI ? 1 ; 1 R` |
| Origin-home `CSI 6 n` | `CSI 1 ; 1 R` | `CSI 5 ; 1 R` | `CSI 1 ; 1 R` |
| Origin-home `CSI ? 6 n` | `CSI ? 1 ; 1 R` | `CSI ? 5 ; 1 R` | `CSI ? 1 ; 1 R` |

Ordinary absolute DSR remains unchanged. Undefined private mode 5 receives no
response. Private DECDSR has a separate entry point and supports mode 6.

Xterm confirms origin-relative movement and reporting: after a 5–20 scroll
region, DECOM, and `CSI 3 ; 4 H`, both xterm and fixed koga report standard
`CSI 3 ; 4 R`. All four standard DSR rows in the focused xterm comparison are
identical. Kitty instead reports row 1 for that CUP sequence; this reference
movement difference is recorded in `dsr-origin-kitty/arbitration.txt`, and
koga follows xterm/DECOM addressing rather than changing report bytes to match
kitty.

Xterm appends `; 1` (page) to DECXCPR. Koga emits the requested and kitty
two-parameter form, `CSI ? row ; col R`; those two private rows are explicit
arbitrated differences in `dsr-origin-xterm/comparison.txt`.

Evidence: `protocol-state/decdsr-*`, `dsr-origin-baseline/`,
`dsr-origin-kitty/`, `dsr-origin-xterm/`, and `query-fixed/`.

## 2. Redundant ALT-1049 transitions

A repeated `CSI ? 1049 h` cleared the alternate grid and overwrote the saved
primary cursor with the alternate cursor. A repeated `CSI ? 1049 l` could
restore a stale cursor while already on the primary grid. Repeated 1049
set/reset requests are now true no-ops.

| Step | kitty | koga before | koga after |
|---|---|---|---|
| Redundant enter | `CSI 4 ; 6 R` | same | same |
| Following alt exit | `CSI 2 ; 3 R` | `CSI 4 ; 6 R` | `CSI 2 ; 3 R` |
| Redundant exit | `CSI 7 ; 8 R` | `CSI 4 ; 6 R` | `CSI 7 ; 8 R` |

All eight fixed probe rows are identical to kitty. A unit regression also
verifies that redundant enter preserves alternate-screen content, which the
cursor-byte probe cannot observe.

Evidence: `protocol-state/alt-baseline/` and `alt-fixed/`. Reproduce with:

```sh
PROBE="$PWD/scripts/diff/alt_probe.py" \
  scripts/diff/query-diff.sh alt-fixed /tmp/koga-alt-fixed
```

## 3. Cross-mode 1047 → 1049 cursor state

The review identified a related cross-mode defect. Setting 1049 over an
active 1047 alternate grid overwrote the saved primary cursor with the
alternate cursor; exit then restored that alternate position. Both kitty and
xterm instead carry the cursor on this cross-mode enter and home on the
subsequent 1049 exit.

Koga now tracks mode 1049 independently and has a dedicated 1049 saved-cursor
slot:

- Normal primary → 1049 entry saves the primary cursor and homes (kitty
  behavior; xterm's normal-entry carry remains a documented reference diff).
- Existing 1047 alternate grid → 1049 entry clears but carries the cursor and
  records no primary save for that 1049 transition.
- Exit restores the dedicated save, or homes if that transition saved none.
- DEC mode queries now report 1047, 1048, and 1049 independently; the 1048
  side-effect handler also updates its own mode flag.

The fixed cross-mode probe is identical to kitty in all six rows, including
`exit-1049 = CSI 1 ; 1 R`. Xterm independently reports the same exit position.
Unit tests cover enter carry, screen clearing, exit home, and normal saved
cursor restoration.

Evidence: `protocol-state/alt-cross-baseline/` and `alt-cross-fixed/`.
Reproduce with:

```sh
PROBE="$PWD/scripts/diff/alt_cross_probe.py" \
  scripts/diff/query-diff.sh alt-cross /tmp/koga-alt-cross
```

## 4. DECLRMM capability honesty

The registry already declared left/right margins unimplemented, but mode 69
was stored and DECRQM reported it as recognized. Mode 69 now returns
“not recognized” and cannot be set. No partial margins behavior is advertised.

| Lane | kitty | koga |
|---|---|---|
| Before | `CSI ? 69 ; 0 $ y` | `CSI ? 69 ; 2 $ y` |
| After | `CSI ? 69 ; 0 $ y` | `CSI ? 69 ; 0 $ y` |

The `lr-margin-mode` fixture metadata previously claimed margin wrapping was
expected despite a passing grid replay. It now states the actual behavior:
unsupported sequences leave the grid unchanged, and the exact DECRQM response
is covered separately by `scripts/diff/probe.py`.

Evidence: `protocol-state/mode69-baseline/` and `query-fixed/`.

## Verification and remaining reference differences

- **394 workspace tests passed**, zero failures.
- Strict workspace Clippy passed.
- `aarch64-apple-darwin` and `x86_64-apple-darwin` GUI type-checks passed;
  `koga-render-metal` type-checked for Apple Silicon.
- Corpus: **44 PASS, 3 arbitrated known-diffs, 0 FAIL, 0 BLOCKED**.
  Summary: `corpus-summary.txt`.
- Regenerated registry: **109 entries — 92 implemented, 15 partial, 2 not
  implemented** (`docs/PROTOCOLS.md`).
- The general fixed query probe still reports 11 unrelated identity, color,
  window, and request-format differences. They remain triage items; this
  milestone claims only the focused rows documented above.
- Known reference differences are not hidden: normal 1047/1049 entry cursor
  behavior can differ between kitty and xterm; kitty origin CUP differs from
  xterm/koga; xterm appends a DECXCPR page parameter.

No native macOS hardware behavior was changed or verified by these Linux
tests. Metal presentation, drawable scheduling, IME handling, and macOS
input code were not modified.
