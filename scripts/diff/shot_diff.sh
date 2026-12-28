#!/usr/bin/env bash
# Phase VII screenshot differential (section 5): render the same byte
# stream in kitty (reference) and koga (GUI) under Xvfb, capture actual
# window screenshots, and compare them at the cell-grid level with
# rasterization tolerance (scripts/diff/compare_img.py).
#
# Controlled variables (section 4): geometry pinned to exactly COLS x ROWS
# on both sides (kitty via two-point cell calibration + minimization,
# koga via --cols/--rows which sizes the window from real font metrics),
# font family/size matched (monospace 12pt = 16px at 96 DPI on both),
# and the full color configuration pinned to koga's defaults on the
# kitty side (foreground/background/cursor/selection + all 16 ANSI
# colors) so remaining differences are renderer-level, not
# configuration-level. The cursor is hidden at the end of the stream so
# blink phase cannot cause false positives; cursor rendering itself is
# covered by a dedicated fixture.
#
# Semantic cell differences (missing backgrounds, missing glyphs, wrong
# colors, positioning, clipping) are classified by compare_img.py;
# antialiasing-only differences are reported as statistics, not defects.
#
# Usage: shot_diff.sh <fixture.bin> <name> [outdir]
# Exit: 0 PASS, 1 FAIL (semantic differences), 2 BLOCKED.
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
source "$HERE/lib.sh"

FIXTURE="$(readlink -f "$1")"
NAME="$2"
OUT="$(readlink -m "${3:-$DIFF_EVIDENCE/screenshots/$NAME}")"
COLS=80
ROWS=24
mkdir -p "$OUT"
cp "$FIXTURE" "$OUT/fixture.bin"

blocked() { echo "BLOCKED: $1" | tee "$OUT/verdict.txt"; exit 2; }

# koga default colors (crates/koga-core/src/color.rs DEFAULT_PALETTE and
# koga-config Colors::default) pinned on the kitty side.
PALETTE_OPTS=(
    -o foreground=#e5e5e5 -o background=#000000 -o cursor=#e5e5e5
    -o selection_foreground=#e5e5e5 -o selection_background=#404040
    -o color0=#000000 -o color1=#cd0000 -o color2=#00cd00 -o color3=#cdcd00
    -o color4=#0000ee -o color5=#cd00cd -o color6=#00cdcd -o color7=#e5e5e5
    -o color8=#7f7f7f -o color9=#ff0000 -o color10=#00ff00 -o color11=#ffff00
    -o color12=#5c5cff -o color13=#ff00ff -o color14=#00ffff -o color15=#ffffff
)

# --- kitty lane ------------------------------------------------------------
# The inner shell reports `stty size` continuously (geometry feedback for
# the calibration loop) and only cats the fixture once the outer script
# signals that the geometry is pinned (go file).
INNER="while true; do stty size < /dev/tty > '$OUT/kitty.cur' 2>/dev/null; sleep 0.1; done &
RP=\$!
while [ ! -f '$OUT/go' ]; do sleep 0.05; done
kill \$RP 2>/dev/null
stty raw -echo
cat '$FIXTURE'
printf '\033[?25l'
sleep 30"

rm -f "$OUT/go" "$OUT/kitty.cur"
diff_kitty_start -c NONE "${PALETTE_OPTS[@]}" \
    -o font_family=monospace -o font_size=12 \
    -o window_padding_width=0 -o cursor_blink_interval=0 \
    -o tab_bar_min_tabs=2 -o confirm_os_window_close=0 \
    sh -c "$INNER" || blocked "kitty start"

WID="$(diff_kitty_window_id)"
[ -n "$WID" ] || blocked "kitty window id"

set_size() { xdotool windowsize "$WID" "$1" "$2" 2>/dev/null; sleep 0.35; }
read_cur() { cat "$OUT/kitty.cur" 2>/dev/null; }

for _ in $(seq 1 50); do [ -s "$OUT/kitty.cur" ] && break; sleep 0.2; done
[ -s "$OUT/kitty.cur" ] || { diff_kitty_stop; blocked "kitty geometry reporter"; }

# Two-point calibration of kitty's cell metrics: grid = floor(size/cell).
set_size 400 300;  read -r R1 C1 <<<"$(read_cur)"
set_size 1600 1000; read -r R2 C2 <<<"$(read_cur)"
[ -n "${C1:-}" ] && [ -n "${C2:-}" ] && [ "$C2" -gt "$C1" ] 2>/dev/null \
    || { diff_kitty_stop; blocked "kitty calibration feedback (C1=$C1 C2=$C2)"; }
read -r CW CH <<<"$(python3 -c "
c1,c2,r1,r2 = $C1,$C2,$R1,$R2
print(round(1200/(c2-c1), 3), round(700/(r2-r1), 3))")"

# Converge on a window size that yields exactly COLS x ROWS.
W=$(( COLS * ${CW%.*} )); H=$(( ROWS * ${CH%.*} ))
[ "$W" -gt 0 ] 2>/dev/null || W=800
[ "$H" -gt 0 ] 2>/dev/null || H=456
CONVERGED=0
for _ in $(seq 1 40); do
    set_size "$W" "$H"
    read -r CR CC <<<"$(read_cur)"
    if [ "${CR:-0}" = "$ROWS" ] && [ "${CC:-0}" = "$COLS" ]; then
        CONVERGED=1; break
    fi
    [ "${CC:-0}" -lt "$COLS" ] 2>/dev/null && W=$(( W + ${CW%.*} + 1 ))
    [ "${CC:-0}" -gt "$COLS" ] 2>/dev/null && W=$(( W - ${CW%.*} - 1 ))
    [ "${CR:-0}" -lt "$ROWS" ] 2>/dev/null && H=$(( H + ${CH%.*} + 1 ))
    [ "${CR:-0}" -gt "$ROWS" ] 2>/dev/null && H=$(( H - ${CH%.*} - 1 ))
    [ "$W" -gt 100 ] && [ "$H" -gt 100 ] 2>/dev/null || break
done
[ "$CONVERGED" = 1 ] || { diff_kitty_stop; blocked "kitty geometry did not converge (last ${CR:-?}x${CC:-?})"; }

# Minimize dead space: shrink each dimension while the grid stays exact,
# so the derived cell size (image/cols) drifts by less than 1px total.
for _ in $(seq 1 15); do
    set_size $(( W - 1 )) "$H"
    read -r CR CC <<<"$(read_cur)"
    [ "${CC:-0}" = "$COLS" ] && [ "${CR:-0}" = "$ROWS" ] || break
    W=$(( W - 1 ))
done
for _ in $(seq 1 15); do
    set_size "$W" $(( H - 1 ))
    read -r CR CC <<<"$(read_cur)"
    [ "${CC:-0}" = "$COLS" ] && [ "${CR:-0}" = "$ROWS" ] || break
    H=$(( H - 1 ))
done
set_size "$W" "$H"
read -r CR CC <<<"$(read_cur)"
[ "${CR:-0}" = "$ROWS" ] && [ "${CC:-0}" = "$COLS" ] \
    || { diff_kitty_stop; blocked "kitty geometry lost after minimization"; }
echo "$W $H" >"$OUT/kitty.window"

# Geometry pinned: release the fixture.
touch "$OUT/go"
sleep 2
xdotool getwindowgeometry --shell "$WID" >"$OUT/kitty.geom" 2>/dev/null
import -window "$WID" "$OUT/kitty.png" 2>/dev/null
diff_kitty_gettext screen "$OUT/kitty.screen.txt"
diff_kitty_stop
[ -s "$OUT/kitty.png" ] || blocked "kitty screenshot missing"

# --- koga GUI lane ----------------------------------------------------------
# koga sizes its window from --cols/--rows and real font metrics, so the
# grid is exact by construction. KOGA_DIAG captures the true cell metrics
# for the comparator. Cursor blinking is disabled in the test config.
diff_ensure_xvfb
pkill -x koga 2>/dev/null
sleep 0.3
KOGA_DIAG=1 setsid nohup "$DIFF_KOGA" --config "$HERE/koga-test-config.toml" \
    --cols "$COLS" --rows "$ROWS" --smoke-test 6 \
    --screenshot "$OUT/koga.png" \
    -e sh -c "stty raw -echo; cat '$FIXTURE'; printf '\033[?25l'; sleep 30" \
    >"$OUT/koga.log" 2>&1 </dev/null &
KG=$!
sleep 9
kill "$KG" 2>/dev/null
wait "$KG" 2>/dev/null
[ -s "$OUT/koga.png" ] || blocked "koga screenshot missing (see koga.log)"

# True koga cell metrics from the diag log (fall back to image-derived).
KOGA_CELL=$(grep -a "font: px=" "$OUT/koga.log" | head -1 \
    | sed -n 's/.*cell=\([0-9.]*\)x\([0-9.]*\).*/\1 \2/p')
KOGA_CW=$(echo "$KOGA_CELL" | cut -d' ' -f1)
KOGA_CH=$(echo "$KOGA_CELL" | cut -d' ' -f2)

# --- compare ------------------------------------------------------------------
CMD=(python3 "$HERE/compare_img.py" "$OUT/kitty.png" "$OUT/koga.png"
    --cols "$COLS" --rows "$ROWS" --tolerance 24
    --outdir "$OUT" --diff-image "$OUT/diff.png")
[ -n "${KOGA_CW:-}" ] && CMD+=(--koga-cell-w "$KOGA_CW" --koga-cell-h "$KOGA_CH")
# Arbitration sidecar next to the fixture declares verified known-diffs
# (reference disagreements where koga intentionally follows the spec).
ARB="${FIXTURE%.bin}.arbitration.json"
[ -f "$ARB" ] && CMD+=(--arbitration "$ARB") && cp "$ARB" "$OUT/arbitration.json"
"${CMD[@]}" >"$OUT/img-diff.json"
RC=$?

python3 - "$OUT" "$RC" <<'PY'
import json, sys
out, rc = sys.argv[1], int(sys.argv[2])
try:
    d = json.load(open(f"{out}/img-diff.json"))
except Exception as e:
    print(f"BLOCKED: comparator error {e}")
    open(f"{out}/verdict.txt", "w").write(f"BLOCKED: comparator error {e}\n")
    sys.exit(2)
counts = d.get("semantic_differences", {})
total = d.get("total_semantic_cells", 0)
print(f"cell ref={d.get('cell_ref')} koga={d.get('cell_koga')} tolerance={d['tolerance']}")
print(f"pixels within tolerance: {d['pixels_within_tolerance_pct']}%")
print(f"rasterization-only cells: {d.get('rasterization_cells', 0)}")
print(f"semantic differences: {counts} (total cells: {total})")
kd = d.get("known_diffs", [])
if kd:
    print(f"known-diffs (arbitrated): {len(kd)} cells — {d.get('arbitration_reason', '')}")
if rc == 2:
    print("BLOCKED (comparator error)")
    sys.exit(2)
if total == 0:
    print("PASS (no semantic cell differences)")
    open(f"{out}/verdict.txt", "w").write("PASS (no semantic cell differences)\n")
    sys.exit(0)
print(f"FAIL ({total} cells with semantic differences — see img-diff.json)")
open(f"{out}/verdict.txt", "w").write(f"FAIL ({total} semantic cells: {counts})\n")
sys.exit(1)
PY
