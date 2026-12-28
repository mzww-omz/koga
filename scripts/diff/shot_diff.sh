#!/usr/bin/env bash
# Phase VII screenshot differential (section 5): render the same byte
# stream in kitty (reference) and koga (GUI) under Xvfb, capture actual
# window screenshots, and compare them at the cell-grid level with
# rasterization tolerance (scripts/diff/compare_img.py).
#
# Fonts and colors are matched on both sides (monospace 12, koga default
# palette) so remaining differences are rasterization-level, not
# configuration-level. Semantic cell differences (missing backgrounds,
# missing glyphs, wrong colors, positioning, seams) are classified.
#
# Usage: shot_diff.sh <fixture.bin> <name> [outdir]
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
source "$HERE/lib.sh"

FIXTURE="$(readlink -f "$1")"
NAME="$2"
OUT="$(readlink -f "${3:-$DIFF_EVIDENCE/screenshots/$NAME}")"
COLS=80
ROWS=24
mkdir -p "$OUT"
cp "$FIXTURE" "$OUT/fixture.bin"

# --- kitty lane ------------------------------------------------------------
# Matched font/colors to koga defaults; pinned geometry via resize loop.
INNER="i=0
while true; do
    cur=\$(stty size); echo \"\$cur\" > '$OUT/kitty.cur'
    [ \"\$cur\" = \"$ROWS $COLS\" ] && break
    i=\$((i+1)); [ \$i -gt 300 ] && exit 1
    sleep 0.1
done
stty raw -echo
cat '$FIXTURE'
sleep 30"

diff_kitty_start -o font_family=monospace -o font_size=12 \
    -o foreground=#eeeeee -o background=#000000 -o cursor=#eeeeee \
    -o window_padding_width=0 \
    sh -c "$INNER" || { echo "BLOCKED: kitty start" | tee "$OUT/verdict.txt"; exit 2; }

for i in $(seq 1 40); do
    [ -s "$OUT/kitty.size" ] && break
    WID="$(diff_kitty_window_id)"
    if [ -n "$WID" ] && [ -s "$OUT/kitty.cur" ]; then
        read -r CR CC <"$OUT/kitty.cur"
        eval "$(xdotool getwindowgeometry --shell "$WID" 2>/dev/null)"
        if [ -n "${CC:-}" ] && [ "${CC:-0}" -gt 0 ] 2>/dev/null; then
            xdotool windowsize "$WID" $(( COLS * WIDTH / CC )) $(( ROWS * HEIGHT / CR )) 2>/dev/null
        fi
    fi
    sleep 0.3
done
# record final size
WID="$(diff_kitty_window_id)"
if [ -n "$WID" ]; then
    xdotool getwindowgeometry --shell "$WID" >"$OUT/kitty.geom" 2>/dev/null
    import -window "$WID" "$OUT/kitty.png" 2>/dev/null
fi
diff_kitty_gettext screen "$OUT/kitty.screen.txt"
diff_kitty_stop

# --- koga GUI lane ----------------------------------------------------------
diff_ensure_xvfb
pkill -x koga 2>/dev/null
sleep 0.3
setsid nohup "$DIFF_KOGA" --config "$HERE/koga-test-config.toml" \
    --cols "$COLS" --rows "$ROWS" --smoke-test 6 \
    --screenshot "$OUT/koga.png" \
    -e sh -c "stty raw -echo; cat '$FIXTURE'; sleep 30" \
    >/tmp/koga-shot.log 2>&1 </dev/null &
KG=$!
sleep 9
kill "$KG" 2>/dev/null
wait "$KG" 2>/dev/null

# --- compare ------------------------------------------------------------------
if [ ! -s "$OUT/kitty.png" ] || [ ! -s "$OUT/koga.png" ]; then
    echo "BLOCKED: missing screenshot (kitty=$(ls -la "$OUT/kitty.png" 2>/dev/null | wc -l) koga=$(ls -la "$OUT/koga.png" 2>/dev/null | wc -l))" \
        | tee "$OUT/verdict.txt"
    exit 2
fi

python3 "$HERE/compare_img.py" "$OUT/kitty.png" "$OUT/koga.png" \
    --cols "$COLS" --rows "$ROWS" --tolerance 24 \
    --outdir "$OUT" --diff-image "$OUT/diff.png" >"$OUT/img-diff.json"
RC=$?

python3 - "$OUT" <<'PY'
import json, sys
out = sys.argv[1]
try:
    d = json.load(open(f"{out}/img-diff.json"))
except Exception as e:
    print(f"BLOCKED: comparator error {e}")
    sys.exit(2)
counts = d.get("semantic_differences", {})
total = d.get("total_semantic_cells", 0)
print(f"cell ref={d.get('cell_ref')} koga={d.get('cell_koga')} tolerance={d['tolerance']}")
print(f"pixels within tolerance: {d['pixels_within_tolerance_pct']}%")
print(f"semantic differences: {counts} (total cells: {total})")
if total == 0:
    print("PASS (no semantic cell differences)")
    open(f"{out}/verdict.txt", "w").write("PASS (no semantic cell differences)\n")
    sys.exit(0)
else:
    print(f"FAIL ({total} cells with semantic differences — see img-diff.json)")
    open(f"{out}/verdict.txt", "w").write(f"FAIL ({total} semantic cells)\n")
    sys.exit(1)
PY
