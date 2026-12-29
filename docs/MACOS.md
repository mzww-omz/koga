# koga on macOS

Build and run koga on your Mac (Apple Silicon or Intel). **Four commands:**

```sh
xcode-select --install        # once, if you don't have the CLT already
git clone <your-koga-checkout> && cd koga
scripts/build-macos.sh        # release build + koga.app + ad-hoc codesign
open target/aarch64-apple-darwin/koga.app     # Apple Silicon
# or: open target/x86_64-apple-darwin/koga.app # Intel
```

Or simply `scripts/run-macos.sh` to build and launch in one step.
Add `--foreground` to run from the terminal (stderr stays visible):

```sh
scripts/run-macos.sh --foreground
```

## Verification status (read this first)

| Level | Status |
|---|---|
| Compiles for `aarch64-apple-darwin` | **Verified** (`cargo check --target`, zero warnings) |
| Compiles for `x86_64-apple-darwin` | **Verified** (`cargo check --target`, zero warnings) |
| Links into a binary on macOS | Not yet verified (no Mac in the dev environment) |
| Runs / renders on macOS hardware | **Not yet verified** — you are the first runner |

The Metal backend (`koga-render-metal`) and the macOS platform layer
(`koga-gui/src/macos.rs`) were type-checked against the exact
`objc2-metal 0.3.2` / `objc2 0.6.5` bindings, but have never executed.
Please report anything that fails — logs and screenshots help.

## What to expect on first run

- A window titled **koga** opens directly into your shell (`$SHELL`, or
  the `[shell]` section of the config).
- One line on stderr: `koga: metal device: Apple M...` — confirms the
  Metal device was created.
- Rendering is event-driven: nothing is drawn while the terminal is idle.

## Configuration

Config file: `~/.config/koga/config.toml` (created on first run with
defaults if missing). See `docs/CONFIGURATION.md` for the full reference.
Minimal example:

```toml
[font]
family = "JetBrains Mono"
size = 13.0
# fallback list is tried in order for missing glyphs (CJK, emoji, ...)
fallback = ["Hiragino Sans", "Apple Color Emoji", "Symbols Nerd Font"]

[window]
opacity = 1.0
padding = [4.0, 4.0]

[colors]
background = "#000000"
foreground = "#c0c0c0"
```

Recommended fonts (install separately; koga bundles no fonts):
JetBrains Mono, Iosevka, Fira Code, IBM Plex Mono, Hack, UDEV Gothic,
PlemolJP, or any Nerd Font variant. macOS system fonts (SF Mono,
Menlo, Hiragino) work via CoreText-backed font discovery.

Background image example:

```toml
[background]
image = "/Users/you/Pictures/bg.png"
opacity = 0.3
```

## terminfo (for ssh / tmux)

koga uses `TERM=koga` when macOS can find its entry. Otherwise it uses
`xterm-256color` for new sessions. Install the terminfo entry so
local and remote applications know koga's capabilities:

```sh
tic -x -o ~/.terminfo terminfo/koga.ti        # local
infocmp -x koga
TERM=koga tput cub1 | od -An -tx1            # 08
TERM=koga tput kbs | od -An -tx1             # 7f
# for remote hosts without koga terminfo, either copy it:
infocmp -x koga | ssh user@host 'tic -x -o ~/.terminfo -'
# or start koga with a compatible TERM:
koga --config <(printf '[terminal]\nterm = "xterm-256color"\n')
```

## Known limitations (alpha.2)

- **Not yet run on real hardware** — see the verification table above.
- `--screenshot` (smoke-test flag) is not implemented on the Metal
  backend yet; use macOS screenshot UI (Cmd+Shift+4) instead.
- Color emoji: sbix (Apple Color Emoji) support is implemented
  (PNG graphic type, strike selection by target size) and parser-tested
  with a synthetic font, but **not yet verified against the real Apple
  Color Emoji font** — please check emoji rendering on first run and
  report via `scripts/diagnose-macos.sh`. CBDT/CBLC (Noto/Segoe) is
  verified on Linux. See `docs/LIMITATIONS.md`.
- Tabs, config hot-reload and image protocols (SIXEL/Kitty/iTerm2) are
  still in progress; check `docs/LIMITATIONS.md` for the current list.
- IME: preedit text is displayed as an overlay and committed text is
  sent to the PTY; candidate window positioning follows the cursor cell.
  Inline candidate windows are basic in this alpha.

## Metal implementation audit (static, pre-hardware)

Audited against the Phase III checklist; items that can be verified
without hardware were fixed, the rest are listed as unverified.

Fixed after audit:

- **Alpha blending parity** — both backends now use straight-alpha
  "over" compositing with alpha factors `ONE / ONE_MINUS_SRC_ALPHA`
  (GL: `glBlendFuncSeparate`; Metal: pipeline alpha blend factors).
  Previously the alpha channel used `SRC_ALPHA`, which left
  antialiased glyph edges with framebuffer alpha < 1; CAMetalLayer
  (non-opaque by default) would have composited the desktop through
  glyph edges on macOS. RGB factors are unchanged, so pixel colors are
  identical on opaque displays.
- **Layer color space** — the CAMetalLayer colorspace is now set to
  sRGB explicitly. Without it, drawable values are interpreted in the
  window's color space (Display P3 on wide-gamut Macs), shifting all
  configured colors relative to the sRGB values used by the GL backend
  and the TOML config.
- **Texture upload row alignment** — image uploads pad rows to a
  64-byte multiple (`bytesPerRow`), required by Apple-silicon Metal
  validation for `replaceRegion`. The glyph atlas (1024px R8 rows) was
  already aligned.
- **CPU/GPU synchronization** — vertex buffers and textures use
  `StorageModeShared`; unlike OpenGL, Metal does not rename or sync
  these behind the application's back. In-flight command buffers are
  now capped at 3, waiting for the oldest before the CPU reuses shared
  resources, preventing frame N+1 from overwriting data frame N is
  still reading.

Checked and found correct:

- Blending RGB factors, shader alpha conventions (straight alpha in
  both backends), image texture format (RGBA8 both), clear-color
  semantics, viewport/clip semantics, top-left origin convention.
- Drawable lifetime (acquired, rendered, presented within one call;
  nil `nextDrawable` skips the frame instead of blocking — correct for
  occluded windows).
- Object ownership via objc2 `Retained` (no manual retain/release; no
  autorelease-pool-dependent patterns in koga code).
- Main-thread usage: the Metal surface is only touched from the winit
  event loop thread.
- Buffer sizes/alignment for `setVertexBytes` (16-byte uniforms).

Not verifiable without hardware (do not claim as verified):

- Actual first-drawable/first-presentation behavior, presentation
  timing and VSync feel, sleep/wake recovery, window occlusion
  behavior, Retina backing-scale transitions, external-GPU and
  Intel-iGPU driver quirks, and real-world frame pacing under load.
- Use `scripts/diagnose-macos.sh` and `scripts/smoke-macos.sh` on the
  target Mac; both report exactly which startup stage completed.

## Diagnostics (KOGA_DIAG=1)

Set `KOGA_DIAG=1` in the environment to get a step-by-step startup trace
on stderr (Metal device, CAMetalLayer configuration, shader library and
pipeline creation, first drawable, first presented frame, font metrics,
PTY spawn). Normal launches print nothing extra; diagnostics are never
uploaded or persisted by koga itself.

Two scripts automate the common cases:

```sh
# Full diagnostic report (system info, GPU, staged checklist, log file):
scripts/diagnose-macos.sh

# Smoke test: build .app, launch, screenshot, verify first frame:
scripts/smoke-macos.sh
```

If the smoke test fails, the checklist in its output names the exact
startup stage that did not complete; include the saved log when
reporting the issue.

## Troubleshooting

- **`error: linking with cc failed`** — install the Command Line Tools:
  `xcode-select --install`.
- **"koga" cannot be opened because the developer cannot be verified** —
  the build script ad-hoc signs the bundle; if you moved the binary
  without the bundle, re-run `scripts/build-macos.sh` or sign manually:
  `codesign --force --sign - target/*/koga.app`.
- **Blank window** — run `scripts/diagnose-macos.sh` and check which
  checklist line FAILs (device / layer / renderer / first drawable /
  first frame). Also try Apple's Metal validation layer
  (`MTL_DEBUG_LAYER=1`) for validation messages.
- **Wrong font / CJK glyphs missing** — extend `[font].fallback`.
