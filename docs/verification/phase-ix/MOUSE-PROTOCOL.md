# Phase IX mouse reporting differential

## Defect and fix

At `3762566`, koga did not track physical held-button state independently of
text selection. A left drag in mouse-reporting mode therefore produced no
motion report. SGR release also used button 3 (none) rather than identifying
the released button.

The GUI now tracks left/middle/right physical state, clears it on focus loss,
and reports press, drag, and release. SGR and SGR-pixels releases preserve the
button number; legacy encodings retain their required button-3 release.
Button-event mode rejects motion while no button is held. Other mouse buttons
remain unsupported and are recorded as registry limitations.

## Differential method

`scripts/diff/mouse_diff.sh` runs kitty and koga sequentially on a disposable
Xvfb display and refuses to reuse active kitty/koga processes or displays.
Both lanes use monospace 12 pt, zero padding, an 80x24 cell grid (800x456
pixels), the same local `mouse_probe.py` child, and the same X11 input:

1. Enable DEC mode 1002 (button-event tracking) and mode 1006 (SGR encoding).
2. Move to cell column 6, row 4; press left.
3. Drag to column 8, row 4 while holding left.
4. Release left and compare the exact child input byte streams.

This is a terminal-semantics comparison, not an application-appearance
comparison. It uses deterministic local input and requires no credentials or
external services.

## Result

| Lane | kitty | koga | Verdict |
|---|---|---|---|
| Baseline `3762566` | 28 bytes | 18 bytes | FAIL: missing drag; release was `CSI < 3 ; 8 ; 4 m` |
| Fixed working tree | 28 bytes | 28 bytes | PASS: identical bytes |

Both fixed streams were exactly:

```text
ESC [ < 0 ; 6 ; 4 M   left press at 6,4
ESC [ < 32 ; 8 ; 4 M  left drag at 8,4
ESC [ < 0 ; 8 ; 4 m   left release at 8,4
```

Evidence: `mouse/baseline/` and `mouse/fixed/` contain both JSON captures,
the comparison, and the verdict. Reproduce with:

```sh
DISPLAY_NUM=:110 scripts/diff/mouse_diff.sh /tmp/koga-mouse-diff
```

Unit tests additionally cover exact left/middle/right SGR releases, legacy
release encoding, X10 suppression, and held-button transitions. The final
run passed 388 workspace tests, strict Clippy, both macOS GUI type-checks,
and the Apple Silicon Metal type-check. Linux/Xvfb evidence does not verify
native macOS mouse delivery; that remains on the hardware checklist.

## Registry audit

The regenerated `docs/PROTOCOLS.md` has 108 entries: **91 implemented, 15
partial, 2 not implemented**. Common mouse tracking/encoding modes are
implemented with explicit other-button limitations; SGR-pixels remains
partial because the GUI supplies cell rather than physical-pixel coordinates.
OSC 8 is partial because hyperlink opening is not wired; OSC 52 is partial
because requested selections are ignored and GUI read replies hardcode `c`.
CSI-u and Kitty keyboard negotiation limitations are now stated explicitly.
