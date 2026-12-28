# ADR-0004: Crate layout — logical separation, not microservices

## Status
Accepted

## Context
The master specification lists many possible crates. Excessive fragmentation
hurts build times and encourages abstraction overhead.

## Decision
Five crates:

| Crate | Responsibility |
|---|---|
| `koga-core` | Terminal state: grid, cells, cursor, modes, scrollback, reflow, selection, search. No OS, no GPU. |
| `koga-protocol` | Byte stream → terminal semantics (`vte::Perform` impl), responses, protocol registry. |
| `koga-pty` | Child process + PTY lifecycle (cross-platform via portable-pty). |
| `koga-config` | TOML configuration, defaults, validation. |
| `koga-app` | CLI entry point and runners (headless driver now; GUI later). |

Rendering backends (Metal/OpenGL) will be added as `koga-render-*` crates
when a display is available for verification; the common render model will
live in `koga-core`/`koga-render` so both backends consume one model.

## Consequences
Hot paths (parser → core) are static dispatch within two crates; no dynamic
dispatch is introduced. GUI-independent tests run with `cargo test -p
koga-core -p koga-protocol`.
