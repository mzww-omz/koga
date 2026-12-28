# Post-merge integration verification

Merge commit: `da5916189aae9f7922cae4a81f667e86a116d592`

Parents: `6c812e9b89806066eebdc883fb45c70e13900786` (local Phase VII)
and `7205833b6a24a1a0d3669d43d21e56a7f16baa28` (`origin/main`).

The merge preserved both sides' parser, grid, font, renderer, input,
and diagnostic changes. Conflict resolutions were reviewed independently
for protocol/core and render/text. The merged tree was formatted and
passes strict Clippy.

## Final results on the merged HEAD

| Check | Result | Evidence |
|---|---|---|
| `cargo fmt --all -- --check` | PASS | `build-verification.txt` |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS | `build-verification.txt` |
| `cargo test --release --workspace` | **360 passed, 0 failed, 1 ignored** | `build-verification.txt` |
| Headless release build (`--no-default-features`) | PASS | `build-verification.txt` |
| Compatibility corpus, 47 fixtures | **44 PASS / 3 KNOWN-DIFF / 0 FAIL / 0 BLOCKED** | `corpus-summary.txt`, `../corpus-runs/` |
| Real-application matrix, 24 apps | **22 PASS / 2 PARTIAL / 0 FAIL / 0 BLOCKED** | `app-matrix-summary.txt`, `../app-matrix/` |
| Screenshot differentials | **4/4 PASS**, zero un-arbitrated semantic cells | `screenshot-summary.txt`, `screenshot-*.txt`, `../screenshots/` |

The two PARTIAL application results are htop and btop: their live CPU,
memory, and clock measurements naturally differ between sequential runs.
Raw diffs are retained for structure review. `wide2` retains four
explicitly arbitrated ZWJ emoji-width cells; these are not un-arbitrated
failures. macOS verification remains PENDING-HARDWARE.

## Harness defect found during integration

The first post-merge matrix run produced failures in tig, ranger,
OpenCode, and Codex. Recordings showed cursor positions such as `120G`
and `40d` even though the scenario requested 80x24. A direct environment
probe of the background runner showed:

```text
COLUMNS=120 LINES=40 TERM=xterm-256color
```

Applications including tig and OpenCode may prefer `COLUMNS`/`LINES`
over `TIOCSWINSZ`, so both lanes were rendering a different geometry.
This was a test-harness control defect, not evidence of a Koga terminal
regression.

`scripts/diff/drive.py` now sets `COLUMNS=80` and `LINES=24` before
`pty.fork()` and records `env_columns`/`env_lines` in every recording's
JSON metadata. The retry passed tig, ranger, OpenCode, and Codex with
recorded 80x24 geometry; the final full 24-app run then passed with the
counts above. The initial and retry logs are retained as
`app-matrix-driver.txt` and `app-matrix-retry-driver.txt`; the authoritative
final run is `app-matrix-final-driver.txt` and `app-matrix-summary.txt`.

The initial tmux mismatch contained only a wall-clock minute change in
its status bar. `compare_text.py --normalize-clock` now provides an
explicit secondary comparison that replaces only HH:MM fields. For tmux
and ranger, `run_app_matrix.sh` preserves the raw diff and labels a
clock-only mismatch PARTIAL only when the normalized screens are
identical; all other differences remain FAIL. A negative control using
the initial tig geometry mismatch still failed after clock normalization.
In the final run tmux and ranger matched without normalization.

## Reproduction

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --release --workspace
cargo build --release -p koga-app --no-default-features
cargo build --release -p koga-app
bash scripts/diff/run_corpus.sh compat /tmp/koga-corpus
bash scripts/diff/run_app_matrix.sh /tmp/koga-apps
bash scripts/diff/shot_diff.sh docs/verification/phase-vii/screenshots/shot1.bin shot1 /tmp/koga-shots/shot1
bash scripts/diff/shot_diff.sh docs/verification/phase-vii/screenshots/boxes2.bin boxes2 /tmp/koga-shots/boxes2
bash scripts/diff/shot_diff.sh docs/verification/phase-vii/screenshots/text2.bin text2 /tmp/koga-shots/text2
bash scripts/diff/shot_diff.sh docs/verification/phase-vii/screenshots/wide2.bin wide2 /tmp/koga-shots/wide2
```

Run GUI lanes sequentially: they share Xvfb `:99`, the Kitty remote-control
socket, and process-cleanup helpers.
