# ADR-0003: Unicode width and segmentation

## Status
Accepted

## Context
Terminal cell width is not character count. koga needs East Asian Width
resolution (including an Ambiguous-width policy) and grapheme cluster
segmentation for wide chars, combining marks, emoji ZWJ sequences, and
variation selectors.

## Decision
- `unicode-width` for per-scalar width, with the crate's CJK mode used when
  the user configures "ambiguous = wide".
- `unicode-segmentation` for grapheme clusters.

## Rationale
Both are the standard, widely used crates (Alacritty ecosystem included),
Unicode-data-driven, and small. Cell-width policy stays in koga-core so the
behavior is consistent and testable independent of any GUI.

## Consequences
Width of a grapheme cluster = max width of its scalars under the active
policy, with koga-specific rules (VS16 emoji presentation, regional
indicators) layered on top and covered by tests.
