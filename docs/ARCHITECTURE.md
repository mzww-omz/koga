# Architecture

## Crate map

| Crate | Responsibility | Depends on |
|---|---|---|
| `koga-core` | Terminal state machine: grid, cells, cursor, modes, scrollback, reflow, selection, search, unicode width policy. **No OS, no GPU, no I/O.** | unicode-width, unicode-segmentation |
| `koga-protocol` | Byte stream → semantics. `vte::Perform` impl, query responses, protocol registry (JSON/Markdown). | koga-core, vte |
| `koga-pty` | Child process + PTY lifecycle (POSIX PTY / ConPTY). | portable-pty |
| `koga-config` | TOML configuration, defaults, validation. | serde, toml, koga-core |
| `koga-app` | CLI + runners (headless now; GUI planned). | all of the above |
| `koga-bench` | Benchmark suite (bin). | koga-core, koga-protocol |

## Data flow (headless runner, identical shape for a future GUI)

```
child process ──PTY──▶ reader thread ──chunk──▶ Processor::feed
                                                      │ vte parse
                                                      ▼
                                              koga_core::Terminal
                                              (grid/cursor/modes)
                                                      │
                              ┌───────────────────────┼───────────────────────┐
                              ▼                       ▼                       ▼
                       take_response()          take_damage()           AppEvent
                              │                       │                  (clipboard,
                              ▼                       ▼                   notify)
                       PTY writer              (future) renderer
```

Input path (future GUI): window events → key/mouse encoding → PTY writer.

## Key invariants

- **Cell width ≠ character count.** A `Cell` stores one `char`; zero-width
  grapheme continuations live in the row (`RowExtra`), hyperlinks in a
  sparse per-row map. Wide chars occupy a `WIDE_CHAR` + `WIDE_SPACER`
  cell pair; invariants are asserted after fuzz input.
- **Line indexing**: `Line(0..rows)` visible, negative = scrollback
  (`Line(-1)` = newest history line).
- **Bounded everything**: scrollback (config), OSC parser buffer (256 KiB,
  vte `arrayvec`), DCS payload (4 MiB), response queue (64 KiB),
  hyperlink table (4096), history (config ≤ 10M).
- **Honest capabilities**: DA1 advertises only implemented features;
  DECRQM answers "not recognized" for unknown modes; unimplemented
  queries (DA3) are not answered at all; the registry tests fail if an
  entry claims implementation without naming tests.
- **No unsafe in koga code.** Unsafe lives inside dependencies
  (`portable-pty`, `vte` is safe). If unsafe is ever added, it requires
  a written safety argument next to it.

## Rendering model (prepared, not yet implemented)

`Terminal::take_damage()` returns a `Damage` struct (full redraw flag,
per-line dirty bits, cursor/title/bell flags). A future renderer
consumes the grid + damage; Metal and OpenGL backends will share one
render-model crate so both interpret terminal state identically
(Phase K.1 requirement). Frame scheduling, glyph atlas, and font
shaping are deliberately absent until a display is available to verify
them.

## Threading (current)

Headless runner: main thread (parse + state) + one PTY reader thread +
optional stdin thread. No mutexes on the hot path; chunks cross a
channel. A GUI runner will keep parsing on the event thread and move
only rasterization off-thread if measurements justify it (Phase K.6:
measure first).
