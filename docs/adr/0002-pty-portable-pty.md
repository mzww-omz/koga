# ADR-0002: PTY — adopt `portable-pty`

## Status
Accepted

## Context
koga needs POSIX PTY on Linux/macOS/BSD and ConPTY on Windows, with correct
session/controlling-terminal handling, resize, and child lifecycle.

## Decision
Use `portable-pty` (MIT), the PTY abstraction extracted from WezTerm.

## Rationale
- Cross-platform: Unix PTY (fork, setsid, TIOCSCTTY, dup2) and Windows ConPTY
  behind one API — matches the project requirement exactly.
- Proven in a shipping terminal emulator; handles the subtle Unix details
  (controlling terminal, process groups) that are easy to get wrong.
- Avoids writing and auditing a large block of unsafe fork/exec code in koga.

## Consequences
koga-pty is a thin, documented wrapper. Windows ConPTY support is inherited
but remains *untested* until run on Windows hardware (see platform matrix).
