# Phase VII verification evidence index

Differential compatibility & reconstruction phase — evidence
repository. Every claim in `REPORT.md` and `DEFECTS.md` traces to
artifacts here or to version-controlled fixtures in `compat/`.

## Layout

| Path | Contents |
|------|----------|
| `REPORT.md` | Final phase report with PASS/FAIL/PARTIAL/BLOCKED/UNTESTED status per scenario |
| `DEFECTS.md` | Defect inventory with root causes, fixes, verification, commit hashes |
| `corpus-runs/` | Compatibility corpus run: `summary.txt` (44 PASS / 0 FAIL / 3 KNOWN-DIFF) + per-fixture screen texts, koga state dumps, verdicts |
| `app-matrix/` | Real-application matrix: per-app kitty/koga screen captures, PTY recordings, state dumps, text diffs, verdicts (24 apps incl. coding agents) |
| `screenshots/` | Screenshot differentials: reference + koga PNGs, diff images, `img-diff.json` cell-level classification, verdicts; fixture `.bin` files and the `wide2` arbitration sidecar |
| `query-diffs/emoji-width/` | DSR cursor-position arbitration probe (kitty vs xterm vs koga) for emoji/ZWJ/CJK/combining widths |
| `performance/` | Performance report + raw measurements |
| `integration/` | Post-merge `da59161` verification, harness root-cause analysis, and final logs |
| `macos/` | macOS runner output location (run `scripts/macos/verify-macos.sh` on a Mac; all macOS claims are PENDING-HARDWARE until then) |

## Reproduction

All evidence is regenerable on a Linux machine with Xvfb, kitty,
xterm, alacritty, and the apps listed in `scripts/diff/run_app_matrix.sh`:

```sh
# unit + conformance tests
cargo test --release

# compatibility corpus (47 fixtures, text-level differential vs kitty)
bash scripts/diff/run_corpus.sh compat /tmp/corpus-rerun

# real-application matrix (24 apps, driven PTY sessions vs kitty)
bash scripts/diff/run_app_matrix.sh /tmp/apps-rerun

# screenshot differentials (GUI rendering vs kitty, cell-level)
bash scripts/diff/shot_diff.sh docs/verification/phase-vii/screenshots/shot1.bin shot1 /tmp/shot-rerun
bash scripts/diff/shot_diff.sh docs/verification/phase-vii/screenshots/boxes2.bin boxes2 /tmp/shot-rerun
bash scripts/diff/shot_diff.sh docs/verification/phase-vii/screenshots/text2.bin text2 /tmp/shot-rerun
bash scripts/diff/shot_diff.sh docs/verification/phase-vii/screenshots/wide2.bin wide2 /tmp/shot-rerun

# query-response arbitration probes
bash scripts/diff/step-diff.sh emoji-width /tmp/step-rerun

# performance
bash scripts/diff/perf_report.sh /tmp/perf-rerun

# macOS (ON A MAC ONLY)
bash scripts/macos/verify-macos.sh docs/verification/phase-vii/macos/report.md
```

## Environment of the recorded runs

- Linux x86_64, Xvfb :99 1920x1080x24 (llvmpipe software GL)
- kitty 0.32.2 (primary reference), xterm 390, alacritty 0.13.2
- WezTerm/Ghostty: BLOCKED (downloads returned 404)
- macOS Terminal.app: unavailable on Linux — macOS claims are
  PENDING-HARDWARE
- Locale C.UTF-8, geometry pinned 80x24, font monospace 12pt,
  koga default palette pinned on the kitty side for screenshot lanes

## Sensitive-data note

PTY recordings and diagnostic logs may contain passwords, keys, or
private messages. The recordings here were produced from
synthetic/deterministic scenarios only. Diagnostic recording is
opt-in (`--diag-log`), bounded, redactable, metadata-only on request,
and never uploaded automatically.
