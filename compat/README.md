# Koga compatibility corpus (Phase VII)

Version-controlled differential-testing fixtures. Each `fixtures/*.bin` is a
raw byte stream replayed identically into a reference terminal (kitty,
primary; xterm, secondary) and into koga at identical grid geometry; the
resulting semantic screen text is compared.

## Fixture metadata (`fixtures/*.yaml`)

| field | meaning |
|---|---|
| `origin` | `synthetic` (hand-built) or `recorded` (real application PTY capture) |
| `application` | real application the fixture derives from, if any |
| `subsystem` | parser / screen-buffer / terminal-state / input / rendering |
| `spec` | relevant specification (ECMA-48, xterm ctlseqs, UAX #11, ...) |
| `capabilities` | terminal capabilities the fixture requires |
| `expected` | expected behavior in prose |
| `pin` | fixed grid geometry `ROWSxCOLS` for geometry-sensitive fixtures |
| `tab_decode` | kitty get-text tab-cell decoding model (`next-8`, `last-col`) |
| `arbitration` | documented reference disagreement; koga's verified side |
| `verification` | latest run status (PASS / FAIL / BLOCKED / arbitrated) |

## Reference disagreements (arbitrated)

Where kitty and xterm disagree, the disagreement is resolved against the
documented specification and recorded in the fixture's `arbitration` field.
Current arbitrated differences (koga's intentional side in parentheses):

- **CUB/CUF from pending-wrap**: kitty moves from the one-past-last
  position; xterm and koga move from the last column (DEC docs: cursor
  remains AT the right margin). (koga = xterm)
- **SOS (ESC X) strings**: kitty prints the content as text; xterm and
  koga consume until ST per ECMA-48. (koga = xterm/spec)
- **8-bit C1 bytes in UTF-8 mode**: kitty drops them; xterm renders
  placeholders; koga drops them. (koga = kitty)
- **Alt-screen enter (1047/1049)**: kitty homes the cursor; xterm
  preserves it. koga follows kitty (primary reference); the difference is
  masked by the 1049 exit restore. (koga = kitty)
- **Mode 1048**: kitty ignores it; xterm and koga implement the documented
  save/restore. (koga = xterm/spec)
- **HT with no tab stops**: kitty falls back to the last column; koga
  matches kitty. (koga = kitty)

## Regenerating and running

    python3 scripts/diff/gen_corpus.py compat     # regenerate fixtures
    scripts/diff/run_corpus.sh compat             # run all vs kitty
    scripts/diff/step-diff.sh <scenario>         # DSR cursor arbitration

Evidence from runs lives in `docs/verification/phase-vii/`.
