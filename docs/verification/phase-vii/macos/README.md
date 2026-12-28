# macOS verification evidence

This directory is populated by running the native runner **on an
Apple Silicon Mac**:

```sh
bash scripts/macos/verify-macos.sh docs/verification/phase-vii/macos/report.md
```

Until then, every macOS-specific claim (Metal rendering, Retina
scaling, JIS keyboard, Japanese IME, native text input, clipboard,
window resizing, focus events, modifier keys, Backspace/Delete, font
discovery) is **PENDING-HARDWARE** — see `scripts/macos/README.md`
for the physical-hardware checklist. Synthetic key events never
count as hardware verification.

The Linux verification environment cannot produce macOS evidence;
no macOS claim in `../REPORT.md` is marked verified.
