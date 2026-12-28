#!/usr/bin/env bash
# Phase VII differential replay: run a recorded byte-stream fixture through
# both kitty (reference) and koga (headless core) at identical grid geometry
# and compare the resulting semantic screen text.
#
# Usage: replay.sh <fixture.bin> <name> [outdir] [--keep]
#
# Evidence written to outdir (default docs/verification/phase-vii/runs/<name>):
#   kitty.size        rows/cols reported inside kitty
#   kitty.screen.txt  kitty visible screen text (remote control get-text)
#   kitty.all.txt     kitty screen+scrollback text
#   kitty.png         kitty window screenshot
#   koga.screen.txt   koga visible screen text
#   koga.state.json   koga full semantic state dump
#   koga.png          koga GUI screenshot (when --gui is passed)
#   text-diff.txt     comparator output
#   verdict.txt       PASS/FAIL/PARTIAL line
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
source "$HERE/lib.sh"

FIXTURE="$1"; NAME="$2"
OUT="${3:-$DIFF_EVIDENCE/runs/$NAME}"
GUI=0
KEEP=0
for a in "${@:4}"; do
    case "$a" in
        --gui) GUI=1 ;;
        --keep) KEEP=1 ;;
    esac
done

mkdir -p "$OUT"
cp "$FIXTURE" "$OUT/fixture.bin"

# --- Reference run: kitty -------------------------------------------------
diff_kitty_start sh -c "stty raw -echo; stty size > '$OUT/kitty.size'; cat '$FIXTURE'; sleep 30" \
    || { echo "BLOCKED: kitty did not start" | tee "$OUT/verdict.txt"; exit 2; }

for i in $(seq 1 40); do [ -s "$OUT/kitty.size" ] && break; sleep 0.25; done
if [ ! -s "$OUT/kitty.size" ]; then
    echo "BLOCKED: no size from kitty" | tee "$OUT/verdict.txt"
    diff_kitty_stop; exit 2
fi
read -r ROWS COLS <"$OUT/kitty.size"
sleep 1.5  # let the fixture finish parsing

diff_kitty_gettext screen "$OUT/kitty.screen.txt"
diff_kitty_gettext all "$OUT/kitty.all.txt"
WID="$(diff_kitty_window_id)"
[ -n "$WID" ] && diff_shot "$WID" "$OUT/kitty.png"
diff_kitty_stop

# --- Koga run: headless core at identical geometry ------------------------
diff_koga_headless "$COLS" "$ROWS" "$OUT/koga.screen.txt" "$OUT/koga.state.json" \
    sh -c "stty raw -echo; cat '$FIXTURE'; sleep 0.5"

# --- Optional koga GUI screenshot lane ------------------------------------
if [ "$GUI" = 1 ]; then
    diff_ensure_xvfb
    pkill -x koga 2>/dev/null; sleep 0.3
    setsid nohup "$DIFF_KOGA" --config "$HERE/koga-test-config.toml" \
        --cols "$COLS" --rows "$ROWS" --smoke-test 6 \
        --screenshot "$OUT/koga.png" \
        -e sh -c "stty raw -echo; cat '$FIXTURE'; sleep 30" \
        >/tmp/koga-diff-gui.log 2>&1 </dev/null &
    KG=$!
    sleep 8
    kill "$KG" 2>/dev/null
fi

# --- Compare ---------------------------------------------------------------
python3 "$HERE/compare_text.py" "$OUT/kitty.screen.txt" "$OUT/koga.screen.txt" \
    >"$OUT/text-diff.txt"
RC=$?

if [ "$RC" = 0 ]; then
    VERDICT="PASS (text grid identical to kitty at ${COLS}x${ROWS})"
elif [ "$RC" = 1 ]; then
    VERDICT="FAIL (text grid differs from kitty — see text-diff.txt)"
else
    VERDICT="BLOCKED (comparator error)"
fi
echo "$VERDICT" | tee "$OUT/verdict.txt"
[ "$KEEP" = 0 ] && diff_kitty_stop
exit "$RC"
