# macOS verification checklist (Phase VII, section 11)

Koga's primary target is Apple Silicon macOS. Linux graphical testing
(under Xvfb) does **not** establish macOS correctness. This checklist
companion to `scripts/macos/verify-macos.sh` must be completed **on a
physical Mac** before any macOS claim is marked verified.

Status categories: PASS / FAIL / PENDING-HARDWARE / BLOCKED / UNTESTED.

## Automated (run on the Mac)

```sh
bash scripts/macos/verify-macos.sh docs/verification/phase-vii/macos-report.md
```

The script builds koga, checks the Metal backend via the diagnostic
log, detects the display scale factor, verifies the system clipboard,
and runs the hardware-independent core checks. It writes a markdown
report with explicit status categories.

## Manual — REQUIRED physical hardware (never verifiable synthetically)

| # | Check | How to verify | Status |
|---|-------|---------------|--------|
| 1 | Metal rendering | Run koga; confirm smooth rendering and `metal` in the KOGA_DIAG log; compare against kitty on the same Mac | PENDING-HARDWARE |
| 2 | Retina scaling | On a Retina Mac confirm diag `scale=2`, crisp glyphs, correct cell metrics; drag the window between Retina and non-Retina displays | PENDING-HARDWARE |
| 3 | JIS keyboard layout | On a physical JIS keyboard: yen/backslash key, ro, muhenkan/henkan, katakana/hiragana, and their shifted forms send the correct bytes in normal and application-cursor modes | PENDING-HARDWARE |
| 4 | Japanese IME (real) | With macOS Japanese IM: preedit displays inline at the cursor, committing inserts the text, cursor positioning during preedit is correct, Esc cancels cleanly | PENDING-HARDWARE |
| 5 | Native text-input integration | Marked text (preedit) uses the system input window/inline style per config; no double-rendering | PENDING-HARDWARE |
| 6 | Clipboard | Cmd-C/Cmd-V work; OSC 52 write/read behaves per the security policy; pbpaste/pbcopy interop | PENDING-HARDWARE |
| 7 | Window resizing | Resize across cell boundaries: grid reflows, no artifacts, no crashed renderer; reflow setting behaves | PENDING-HARDWARE |
| 8 | Native focus events | Focus/unfocus: focus-reporting apps (vim, tmux) get correct events; unfocused cursor renders hollow | PENDING-HARDWARE |
| 9 | Modifier keys | Cmd-C/Cmd-V never leak to the PTY; Ctrl/Option/Shift combos correct; Cmd-Left/Right line movement in shells | PENDING-HARDWARE |
| 10 | Backspace/Delete | Backspace sends 0x7f; fn+Backspace (Delete) sends the delete sequence; both work in vim insert mode and shell line editing | PENDING-HARDWARE |
| 11 | Font discovery/fallback | macOS font book fonts resolve; CJK/emoji fallback matches system behavior; compare with kitty via `scripts/diff/shot_diff.sh` on the Mac | PENDING-HARDWARE |
| 12 | Diagnostic mode | `koga --diag-log /tmp/koga-diag.log` records; SIGUSR1 snapshot works; metadata-only mode leaks nothing; redaction works | PENDING-HARDWARE |

## Synthetic-event checks (NOT hardware verification)

Synthetic key events (e.g. injected via `osascript` or test harnesses)
may be used for regression testing of the input pipeline, but per the
Phase VII mission they must never be recorded as verifying physical
JIS layout or real IME behavior. Any result obtained that way is
labeled SYNTHETIC in the report.

## Environment notes

- WezTerm and Ghostty could not be downloaded in the Linux verification
  environment (404); if available on the Mac, add them as extra
  reference terminals for the screenshot differentials.
- macOS Terminal.app can serve as an additional reference for
  query-response comparisons.
