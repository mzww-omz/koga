#!/usr/bin/env bash
# Phase VII differential replay: run a recorded byte-stream fixture through
# both kitty (reference) and koga (headless core) at identical grid geometry
# and compare the resulting semantic screen text.
#
# Usage: replay.sh <fixture.bin> <name> [outdir] [--pin ROWSxCOLS] [--gui] [--keep]
#
# Geometry control:
#   default : kitty's natural size is measured after a settle loop; the
#             size is re-verified after the fixture runs (unstable geometry
#             => BLOCKED, never silently mis-compared).
#   --pin   : the kitty OS window is resized until the PTY reports exactly
#             ROWSxCOLS cells before the fixture is replayed.
#
# Evidence written to outdir (default docs/verification/phase-vii/runs/<name>):
#   kitty.size / kitty.size2   geometry before/after the fixture
#   kitty.screen.txt           kitty visible screen (wrap markers, tab cells)
#   kitty.all.txt              kitty screen+scrollback
#   kitty.png                  kitty window screenshot
#   koga.screen.txt            koga visible screen text
#   koga.state.json            koga full semantic state dump
#   koga.png                   koga GUI screenshot (with --gui)
#   text-diff.txt              comparator output
#   verdict.txt                PASS/FAIL/BLOCKED line
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
source "$HERE/lib.sh"

FIXTURE="$(readlink -f "$1")"
NAME="$2"
shift 2
OUT=""
PIN=""
GUI=0
KEEP=0
while [ $# -gt 0 ]; do
    case "$1" in
        --pin) PIN="$2"; shift 2 ;;
        --gui) GUI=1; shift ;;
        --keep) KEEP=1; shift ;;
        *) OUT="$1"; shift ;;
    esac
done
OUT="$(readlink -f "${OUT:-$DIFF_EVIDENCE/runs/$NAME}")"

mkdir -p "$OUT"
cp "$FIXTURE" "$OUT/fixture.bin"
META="${FIXTURE%.bin}.yaml"
TAB_MODE="next-8"
if [ -f "$META" ]; then
    T=$(grep -o 'tab_decode: "[^"]*"' "$META" | head -1 | cut -d'"' -f2)
    [ -n "$T" ] && TAB_MODE="$T"
fi

# --- Reference run: kitty -------------------------------------------------
if [ -n "$PIN" ]; then
    PIN_ROWS="${PIN%x*}"
    PIN_COLS="${PIN#*x}"
    read -r PIN_ROWS PIN_COLS <<<"${PIN/x/ }"
    INNER="i=0
while true; do
    cur=\$(stty size)
    echo \"\$cur\" > '$OUT/kitty.cur'
    if [ \"\$cur\" = \"$PIN_ROWS $PIN_COLS\" ]; then break; fi
    i=\$((i+1))
    if [ \$i -gt 300 ]; then echo TIMEOUT > '$OUT/kitty.size'; exit 1; fi
    sleep 0.1
done
stty size > '$OUT/kitty.size'
cat '$FIXTURE'
stty size > '$OUT/kitty.size2'
sleep 30"
else
    INNER="sleep 1.5
s1=""; stable=0
while [ \$stable -lt 3 ]; do
    s2=\$(stty size)
    if [ \"\$s1\" = \"\$s2\" ]; then stable=\$((stable+1)); else stable=0; fi
    s1=\"\$s2\"
    sleep 0.2
done
stty size > '$OUT/kitty.size'
cat '$FIXTURE'
stty size > '$OUT/kitty.size2'
sleep 30"
fi

diff_kitty_start sh -c "stty raw -echo; $INNER" \
    || { echo "BLOCKED: kitty did not start" | tee "$OUT/verdict.txt"; exit 2; }

# Outer pinning loop: resize the OS window until the PTY size matches.
if [ -n "$PIN" ]; then
    for i in $(seq 1 40); do
        [ -s "$OUT/kitty.size" ] && break
        WID="$(diff_kitty_window_id)"
        if [ -n "$WID" ] && [ -s "$OUT/kitty.cur" ]; then
            read -r CR CC <"$OUT/kitty.cur"
            eval "$(xdotool getwindowgeometry --shell "$WID" 2>/dev/null)"
            if [ -n "${CR:-}" ] && [ -n "${CC:-}" ] && [ "${CC:-0}" -gt 0 ] 2>/dev/null; then
                CELLW=$(( WIDTH / CC ))
                CELLH=$(( HEIGHT / CR ))
                [ "$CELLW" -gt 0 ] && [ "$CELLH" -gt 0 ] && \
                    xdotool windowsize "$WID" $(( PIN_COLS * CELLW )) $(( PIN_ROWS * CELLH )) 2>/dev/null
            fi
        fi
        sleep 0.3
    done
fi

for i in $(seq 1 80); do [ -s "$OUT/kitty.size" ] && break; sleep 0.25; done
if [ ! -s "$OUT/kitty.size" ] || grep -q TIMEOUT "$OUT/kitty.size" 2>/dev/null; then
    echo "BLOCKED: kitty geometry never settled${PIN:+ (pin $PIN)}" | tee "$OUT/verdict.txt"
    diff_kitty_stop
    exit 2
fi
read -r ROWS COLS <"$OUT/kitty.size"
sleep 1.5  # let the fixture finish parsing

diff_kitty_gettext screen "$OUT/kitty.screen.txt"
diff_kitty_gettext all "$OUT/kitty.all.txt"
WID="$(diff_kitty_window_id)"
[ -n "$WID" ] && diff_shot "$WID" "$OUT/kitty.png"
diff_kitty_stop

# Geometry stability check.
if [ -f "$OUT/kitty.size2" ]; then
    read -r R2 C2 <"$OUT/kitty.size2"
    if [ "$R2" != "$ROWS" ] || [ "$C2" != "$COLS" ]; then
        echo "BLOCKED: kitty geometry changed during run (${COLS}x${ROWS} -> ${C2}x${R2})" \
            | tee "$OUT/verdict.txt"
        exit 2
    fi
fi

# --- Koga run: headless core at identical geometry ------------------------
diff_koga_headless "$COLS" "$ROWS" "$OUT/koga.screen.txt" "$OUT/koga.state.json" \
    sh -c "stty raw -echo; cat '$FIXTURE'; sleep 0.5"
if [ -s "$OUT/koga.screen.txt.err" ]; then
    echo "BLOCKED: koga run errored (see koga.screen.txt.err)" | tee "$OUT/verdict.txt"
    exit 2
fi

# --- Optional koga GUI screenshot lane ------------------------------------
if [ "$GUI" = 1 ]; then
    diff_ensure_xvfb
    pkill -x koga 2>/dev/null
    sleep 0.3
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
    --cols="$COLS" --tab-mode="$TAB_MODE" >"$OUT/text-diff.txt"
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
