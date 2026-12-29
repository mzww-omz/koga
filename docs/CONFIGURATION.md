# koga configuration reference

All persistent settings live in a single TOML file. Default location:

- `$XDG_CONFIG_HOME/koga/koga.toml`, or
- `~/.config/koga/koga.toml`

An empty or relative `XDG_CONFIG_HOME` is ignored, as required by the XDG
base-directory specification. If neither variable yields a path, koga uses
`koga.toml` in the current directory. Override with `--config <PATH>`.
An explicitly named file must exist and be valid; only an implicit missing
default file uses in-memory defaults. koga does not create a config file
automatically. Validate with `koga --check-config`. Print a complete default
file with `koga --print-default-config`.

Unknown keys are **errors** (not silently ignored), so typos are caught
by `--check-config`. All fields are optional; an empty file is valid.

## [general]

| Key | Type | Default | Description |
|---|---|---|---|
| `hot_reload` | bool | `true` | Reload config when the file changes (app layer). |
| `ambiguous_width` | `"narrow"` \| `"wide"` | `"narrow"` | Cell width of East Asian Ambiguous characters. |

## [window]

| Key | Type | Default | Description |
|---|---|---|---|
| `columns` | int | `80` | Initial width in cells (≥1). |
| `lines` | int | `24` | Initial height in cells (≥1). |
| `padding` | [float, float] | `[4.0, 4.0]` | Window padding in points [x, y]. |
| `decorations` | string | `"full"` | `"full"`, `"none"`, `"transparent"`, `"buttonless"`. |
| `opacity` | float | `1.0` | Window opacity, 0.0–1.0. |
| `startup_mode` | string | `"windowed"` | `"windowed"`, `"maximized"`, `"fullscreen"`. |

## [font]

| Key | Type | Default | Description |
|---|---|---|---|
| `family` | string | `"monospace"` | Primary font family. |
| `size` | float | `12.0` | Font size in points, 1.0–512.0; GUI zoom uses the same limits. |
| `line_height` | float | `1.0` | Line height multiplier, 0.5–4.0. |
| `letter_spacing` | float | `0.0` | Extra cell spacing in points. |
| `fallback` | [string] | `[]` | Fallback font families, tried in order. |
| `ligatures` | bool | `false` | OpenType ligatures (cell grid preserved). |

## [colors]

| Key | Type | Default | Description |
|---|---|---|---|
| `foreground` | "#rrggbb" | `"#e5e5e5"` | Default foreground. |
| `background` | "#rrggbb" | `"#000000"` | Default background. |
| `cursor` | "#rrggbb" | `"#e5e5e5"` | Cursor color. |
| `selection_background` | "#rrggbb" | `"#404040"` | Selection background. |
| `selection_foreground` | "#rrggbb" | `"#e5e5e5"` | Selection foreground. |
| `palette` | [16 × "#rrggbb"] | xterm palette | ANSI colors 0–15. |
| `follow_system_theme` | bool | `false` | Follow OS light/dark appearance. |

Dynamic changes via OSC 4/10/11/12 override these at runtime and are
reset by RIS or OSC 104/110/111/112.

## [appearance]

| Key | Type | Default | Description |
|---|---|---|---|
| `bold_uses_bright_colors` | bool | `false` | Map bold to bright palette colors. |
| `dim_opacity` | float | `0.66` | Opacity multiplier for dim text. |

## [background]

| Key | Type | Default | Description |
|---|---|---|---|
| `image` | string | `""` | Local image file. Empty = disabled (zero runtime cost). |
| `opacity` | float | `1.0` | Image opacity, 0.0–1.0. |
| `scaling` | string | `"cover"` | `"cover"`, `"contain"`, `"stretch"`, `"tile"`, `"center"`. |
| `position` | string | `"center"` | Image position. |
| `blur_radius` | float | `0.0` | Blur radius in points; 0 disables blur work. |

## [cursor]

| Key | Type | Default | Description |
|---|---|---|---|
| `style` | string | `"block"` | `"block"`, `"underline"`, `"beam"`. |
| `blinking` | bool | `true` | Cursor blinks. |
| `blink_interval_ms` | int | `550` | Blink interval (≥1). |
| `unfocused_hollow` | bool | `true` | Hollow cursor when unfocused. |

## [scrolling]

| Key | Type | Default | Description |
|---|---|---|---|
| `history` | int | `10000` | Scrollback lines (≤10,000,000). |
| `multiplier` | float | `3.0` | Mouse wheel scroll multiplier. |
| `reflow_on_resize` | bool | `true` | Reflow wrapped lines on resize. |

## [keyboard]

| Key | Type | Default | Description |
|---|---|---|---|
| `bindings` | [string] | `[]` | Extra bindings, `"Ctrl+Shift+C=copy"` form. |

## [mouse]

| Key | Type | Default | Description |
|---|---|---|---|
| `hide_when_typing` | bool | `false` | Hide pointer while typing. |

## [terminal]

| Key | Type | Default | Description |
|---|---|---|---|
| `term` | string | `"koga"` | TERM exported to the child. Must match installed terminfo. |
| `env` | [string] | `[]` | Extra environment, `"KEY=value"` form. |

## [shell]

| Key | Type | Default | Description |
|---|---|---|---|
| `program` | string | `""` | Shell program; empty = platform default. |
| `args` | [string] | `[]` | Shell arguments. |

## [tabs]

| Key | Type | Default | Description |
|---|---|---|---|
| `hide_when_single` | bool | `true` | Hide tab bar with one tab. |

## [security]

| Key | Type | Default | Description |
|---|---|---|---|
| `osc52` | `"deny"` \| `"write"` \| `"read-write"` | `"deny"` | OSC 52 clipboard policy. **Default deny**: a child process can neither read nor write your clipboard unless you opt in. |
| `allow_hyperlinks` | bool | `true` | Permit OSC 8 hyperlinks (opening still requires a user gesture). |

## Diagnostics

`koga --diagnostics` prints the configuration path/source and a one-shot
font probe: requested and resolved family, selected face and source,
configured fallback chain, and effective pixel size/cell metrics. Its font
probe uses scale 1.0 and is labeled accordingly. In the GUI, `KOGA_DIAG=1`
emits the same details at startup and after each successful font reload,
using the actual window scale. Detailed diagnostics are disabled by default
and do not log per frame. An unavailable primary family always produces a
one-time warning naming the configured fallback or explicit monospace
substitute; unresolved fallback entries appear as `unavailable` in the
diagnostic chain.

## Hot reload (GUI)

When `[general].hot_reload` is true, the GUI watches the config file (mtime
polling, 500 ms). Saving the file re-applies colors, appearance, font,
padding, cursor and background image **live**, without respawning PTYs or
replacing terminal sessions. Font changes rebuild the font system, invalidate
GPU glyph uploads, and re-derive the grid; resulting metric changes may
resize/reflow terminal grids and send `SIGWINCH`. Scrollback and selection
are retained subject to that resize/reflow. Invalid TOML is reported on
stderr and the previous config stays active.

Disabling `hot_reload` takes effect on that reload. To re-enable it after
any disable, edit the file and restart koga; reload events are ignored while
the active setting is false. Shell program/args and terminal environment
changes apply only to newly spawned tabs. OSC 52 policy is read from the
active config and therefore changes live; review it after reloading.

## GUI keyboard shortcuts (defaults)

| Keys | Action |
|---|---|
| `Ctrl+Shift+T` (macOS: `Cmd+T`) | New tab |
| `Ctrl+Shift+W` (macOS: `Cmd+W`) | Close tab (last tab exits) |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Ctrl+Shift+PageUp` / `PageDown` | Reorder tab left / right |
| `Ctrl+Shift+C` / `V` (macOS: `Cmd+C/V`) | Copy / paste |
| `Ctrl+Shift +=` / `-` / `Space` | Font size up / down / reset |

## SSH without koga terminfo

If the remote host lacks koga's terminfo entry:

```sh
# one-time copy:
infocmp -x koga | ssh <host> 'tic -x -o ~/.terminfo -'
# or per-session fallback:
TERM=xterm-256color ssh <host>
```

koga implements the xterm sequences common applications use, so the
fallback is safe; the terminfo entry simply describes koga precisely.
