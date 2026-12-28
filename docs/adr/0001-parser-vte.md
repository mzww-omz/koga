# ADR-0001: Parser — adopt the `vte` crate

## Status
Accepted

## Context
koga needs an ECMA-48 / VT parser that correctly handles split escape
sequences, split UTF-8, C0/C1 controls, and malformed input without panicking.

## Decision
Use the `vte` crate (MIT/Apache-2.0), the same parser family used by Alacritty.
koga implements `vte::Perform` and drives its own terminal core.

## Rationale
- Mature, fuzzed in production by multiple terminal emulators.
- Explicitly designed for incremental/feed-based parsing: arbitrary byte
  boundaries between reads are handled by the crate, not by koga.
- Small dependency tree, no unsafe in koga itself.
- Writing a parser from scratch would consume the reliability budget that the
  project should spend on terminal semantics.

## Consequences
Protocol *semantics* (what each sequence does) remain koga's own
implementation and are covered by koga's tests. The registry in
`koga-protocol::registry` tracks which semantics are implemented.
