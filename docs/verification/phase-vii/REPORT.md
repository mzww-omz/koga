# Koga Phase VII — final report

Differential compatibility & reconstruction phase. Mission: discover
defects independently via differential testing against mature
terminals, fix root causes, verify against references. Starting HEAD
`7205833`; this report covers the phase's work on top of the
earlier Phase VII commits (`768f92a`, `426857e`, `346fc59`) and this
session's fixes (`6922375`, `2a9e7cb`, `c6160de`, `bd57251`,
`e40d3cf`). Merge commit `da59161` integrates the remote Phase VI and
compatibility work from `origin/main` (`7205833`); the complete
verification matrix was re-run on that integrated HEAD (see
`integration/`).

**Status categories**: PASS — verified against a reference with the
interaction performed and differences investigated; FAIL — confirmed
defect; PARTIAL — some scenarios verified; BLOCKED — environment or
dependency unavailable; UNTESTED — not executed;
PENDING-HARDWARE — requires a physical Mac.

## Summary dashboard

| Area | Status | Evidence |
|------|--------|----------|
| Unit + conformance tests | PASS (360 passed, 0 failed, 1 ignored, 27 suites) | `cargo test --release --workspace`; `integration/build-verification.txt` |
| Compatibility corpus (47 fixtures) | PASS 44, KNOWN-DIFF 3, FAIL 0, BLOCKED 0 | `corpus-runs/summary.txt` |
| Real-application matrix (24 apps) | PASS 22, PARTIAL 2, FAIL 0, BLOCKED 0 | `app-matrix/` |
| Screenshot differentials (4 fixtures) | PASS 4 (1 with 4 arbitrated known-diff cells) | `screenshots/` |
| Query-response arbitration | PASS (emoji-width probed and arbitrated) | `query-diffs/emoji-width/` |
| Diagnostic mode (section 10) | PASS (opt-in, bounded, redactable, SIGUSR1 snapshot) | commit `346fc59` |
| Performance (section 12) | PASS (measured; caveats documented) | `performance/` |
| macOS native verification (section 11) | PENDING-HARDWARE | `scripts/macos/`, `macos/` |
| WezTerm / Ghostty references | BLOCKED (downloads 404) | `DEFECTS.md` G4 |
| Daily-driver readiness | NOT DECLARED — see open gaps below | `DEFECTS.md` |

## What was done this phase

### Methodology change

The phase replaced "internal tests pass" with differential
verification: every claim traces to a reference comparison. Two
verification lanes were built this session:

1. **Screenshot differential lane** (`scripts/diff/shot_diff.sh` +
   `compare_img.py`): renders identical byte streams in kitty and
   koga GUI under Xvfb with pinned geometry (two-point cell
   calibration + minimization), pinned full palette, matched font,
   disabled cursor blink, and compares at the cell level with
   semantic classification (missing/extra glyph, wrong
   background/color, positioning) separate from rasterization
   differences, plus arbitration sidecars for verified reference
   disagreements.
2. **DSR query arbitration** (`step-diff.sh` scenarios): cursor
   position probes across kitty/xterm/koga for behaviors where
   references disagree.

The screenshot lane immediately began finding defects the text-only
lanes could not see — color bugs, glyph-shape bugs, and rendering
geometry bugs are invisible to text comparison.

### Defects found and fixed (12 + harness fixes)

See `DEFECTS.md` for full root-cause analysis. Headlines:

- **D9 (critical)**: all 256-color/truecolor SGR sequences were
  never applied — `38;5;196` set BLINK instead of color,
  `38;2;0;…` reset the pen. Every color-using application rendered
  wrong colors.
- **D10 (critical)**: mixed-script text rendered .notdef boxes
  (glyph IDs shaped with one font, rasterized with another).
- **D5**: all text blurred by fractional-pixel geometry; fixed with
  pixel snapping + integer cell metrics matching kitty exactly.
- **D2/D11**: font resolution bypassed fontconfig entirely (wrong
  primary font, arbitrary per-char fallback incl. bitmap-only
  Unifont → invisible CJK).
- **D4**: `CSI ?25l` (hide cursor) had no visual effect.
- **D6/D7/D8**: box drawing and block elements dim/blurred; fixed
  with procedural rendering (with a self-introduced quadrant mapping
  bug caught by the differential and regression-tested).
- **D1**: GUI ignored `--cols/--rows`; window hardcoded.

### Verification results

- **Corpus**: 44 PASS / 3 KNOWN-DIFF (arbitrated reference
  disagreements documented in `compat/README.md`) / 0 FAIL /
  0 BLOCKED across 47 fixtures.
- **App matrix**: 24 applications driven through identical PTY
  scenarios in kitty and koga — bash, zsh, fish, vim, nvim, nano,
  tmux, htop, btop, lazygit, fzf, tig, ranger, nnn, less, man,
  python3, node, git add -p, unicode demo, yazi, plus coding agents
  **vibe, opencode, codex** (unauthenticated local mode, no
  credentials, no API calls). 22 PASS, 2 PARTIAL (htop/btop live
  system metrics differ between any two runs; structure reviewed),
  0 FAIL, 0 BLOCKED.
- **Screenshots**: 4 fixtures covering colors/box-drawing/CJK/emoji,
  heavy+double lines/tees/blocks/quadrants/shades, text attributes/
  underline styles/256-color/truecolor, wide/combining/emoji — all
  PASS with zero un-arbitrated semantic cell differences; wide2
  carries 4 arbitrated known-diff cells (ZWJ emoji width, A1 in
  `DEFECTS.md`).
- **Performance**: koga fastest startup (0.053 s vs 0.106/0.517 s),
  lower idle CPU than kitty (0.10 % vs 1.30 %), 27–38 MB/s core
  throughput, 100k-line scrollback in 0.28 s / 32 MB. Caveats
  (software rendering, PTY-drain vs render-completion) documented in
  `performance/README.md`.

### Post-merge integration verification

Merge `da59161` preserved both local Phase VII fixes and remote Phase
VI/compatibility fixes, including combined scalar/colon SGR dispatch,
chunk-persistent REP/keyboard negotiation, BCE/wide-cell edits,
collection-index-aware font loading, concealed-cell rendering, wrapped
search highlighting, and face-homogeneous shaping. The integrated tree
passes fmt and strict Clippy, with **360 passed / 0 failed / 1 ignored**
in the release workspace tests and a successful headless release build.

The full post-merge differential rerun reproduced the earlier final
results: corpus **44 PASS / 3 KNOWN-DIFF / 0 FAIL / 0 BLOCKED**;
application matrix **22 PASS / 2 PARTIAL / 0 FAIL / 0 BLOCKED**;
screenshots **4/4 PASS** with zero un-arbitrated semantic cells. The
two PARTIALs are live htop/btop metrics. Details and logs are in
`integration/`.

The first integrated matrix run also exposed a harness defect: the
background runner exported `COLUMNS=120 LINES=40`, which some apps
preferred over the requested 80x24 PTY size. `drive.py` now pins and
records both environment values. After that fix, the complete matrix
was re-run successfully. Clock-only tmux/ranger status-bar differences
have an explicit normalized secondary comparison; raw diffs are kept
and non-clock differences still fail.

## Open gaps (honest status)

- **G1** OSC 7501 color-scheme query unanswered (both koga and kitty
  0.32) — vibe proceeds after timeout.
- **G2** Dashed/arc/diagonal/mixed box-drawing variants render from
  the font (dimmer than procedural).
- **G3** No font hinting (fontdue) — complex glyphs dimmer than
  freetype-hinted references; correctness unaffected.
- **G4** WezTerm/Ghostty/macOS Terminal.app unavailable as
  references (BLOCKED).
- **G5** All macOS-specific behavior (Metal, Retina, JIS, IME,
  clipboard, focus, modifiers) is **PENDING-HARDWARE** — runner and
  checklist produced (`scripts/macos/`), nothing claimed verified.
- **UNTESTED**: GPU frame pacing, real-GPU rendering latency, search
  responsiveness over large scrollback, physical input devices.

**Daily-driver readiness is NOT declared**: G1–G5 and the
PENDING-HARDWARE macOS checks remain open. The Linux-verified
surface (parser, grid, queries, rendering geometry, colors, box
drawing, real applications) is substantially more trustworthy than
at phase start, with 12 root-caused defects fixed and every fix
verified by re-running the differential that found it.

## Deliverables

- Incremental commits: `6922375`, `2a9e7cb`, `c6160de`, `bd57251`,
  `e40d3cf`, integration merge `da59161` (plus earlier phase commits).
- Differential tooling: `scripts/diff/` (replay, corpus, app matrix,
  screenshot diff, query probes, perf).
- Compatibility corpus: `compat/` (47 fixtures + metadata) and
  screenshot fixtures in `docs/verification/phase-vii/screenshots/`.
- Defect inventory + root causes: `DEFECTS.md`.
- Evidence: this directory (see `README.md` for the index and
  reproduction commands).
- macOS runner: `scripts/macos/verify-macos.sh` + checklist.
- Performance report: `performance/README.md` + `raw.txt`.
- Diagnostic mode: `koga --diag-log <path>`, `--diag-metadata-only`,
  SIGUSR1 snapshot (commit `346fc59`).
- Source archive, full-history git bundle, SHA-256 checksums:
  `dist/koga-phase-vii-source.tar.gz`, `dist/koga-phase-vii.bundle`,
  `dist/SHA256SUMS`, `dist/TRANSFER-phase-vii.md`. Verified by
  cloning the bundle into a clean directory (full history + evidence
  present, HEAD matches) and running `cargo build --release` +
  `cargo test --release --workspace` there: 360 passed, 0 failed,
  1 ignored. The source archive was extracted and diffed against the
  committed tree: identical, including the now-tracked `Cargo.lock`.
  Final artifact checksums and clean-clone results are recorded in
  `dist/SHA256SUMS` and `dist/TRANSFER-phase-vii.md`.

