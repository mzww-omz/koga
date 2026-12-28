#!/usr/bin/env bash
# Run step_probe.py scenarios inside kitty, xterm, and koga (headless),
# and decode the cursor-position responses side by side for arbitration.
#
# Usage: step-diff.sh <scenario> [outdir] [cols rows]
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
source "$HERE/lib.sh"

SCEN="$1"
OUT="$(readlink -f "${2:-/tmp/step-diff/$SCEN}")"
COLS="${3:-80}"
ROWS="${4:-24}"
mkdir -p "$OUT"
rm -f "$OUT"/*.txt

# --- kitty (pinned) --------------------------------------------------------
PIN_ROWS="$ROWS"; PIN_COLS="$COLS"
INNER="i=0
while true; do
    cur=\$(stty size); echo \"\$cur\" > '$OUT/kitty.cur'
    [ \"\$cur\" = \"$PIN_ROWS $PIN_COLS\" ] && break
    i=\$((i+1)); [ \$i -gt 300 ] && exit 1
    sleep 0.1
done
python3 '$HERE/step_probe.py' '$OUT/kitty.txt' '$SCEN'
sleep 20"
diff_kitty_start sh -c "stty raw -echo; $INNER" || exit 2
for i in $(seq 1 40); do
    [ -s "$OUT/kitty.txt" ] && break
    WID="$(diff_kitty_window_id)"
    if [ -n "$WID" ] && [ -s "$OUT/kitty.cur" ]; then
        read -r CR CC <"$OUT/kitty.cur"
        eval "$(xdotool getwindowgeometry --shell "$WID" 2>/dev/null)"
        if [ -n "${CC:-}" ] && [ "${CC:-0}" -gt 0 ] 2>/dev/null; then
            xdotool windowsize "$WID" $(( PIN_COLS * WIDTH / CC )) $(( PIN_ROWS * HEIGHT / CR )) 2>/dev/null
        fi
    fi
    sleep 0.3
done
for i in $(seq 1 60); do grep -q '^END' "$OUT/kitty.txt" 2>/dev/null && break; sleep 0.5; done
diff_kitty_stop

# --- xterm ------------------------------------------------------------------
pkill -x xterm 2>/dev/null; sleep 0.5
setsid nohup xterm -geometry "${COLS}x${ROWS}" -e sh -c \
    "stty raw -echo; python3 '$HERE/step_probe.py' '$OUT/xterm.txt' '$SCEN'; sleep 20" \
    >/dev/null 2>&1 </dev/null &
for i in $(seq 1 60); do grep -q '^END' "$OUT/xterm.txt" 2>/dev/null && break; sleep 0.5; done
pkill -x xterm 2>/dev/null

# --- koga headless ----------------------------------------------------------
diff_koga_headless "$COLS" "$ROWS" "$OUT/koga.screen" "" \
    sh -c "stty raw -echo; python3 '$HERE/step_probe.py' '$OUT/koga.txt' '$SCEN'; sleep 0.5"
for i in $(seq 1 20); do grep -q '^END' "$OUT/koga.txt" 2>/dev/null && break; sleep 0.5; done

# --- Decode and compare -----------------------------------------------------
python3 - "$OUT" <<'PY'
import sys, re
out = sys.argv[1]
def load(term):
    rows = {}
    try:
        for line in open(f"{out}/{term}.txt"):
            label, _, hexr = line.partition(" ")
            raw = bytes.fromhex(hexr.strip()).decode("latin1")
            m = re.match(r"\x1b\[(\d+);(\d+)R", raw)
            rows[label] = f"row={m.group(1)},col={m.group(2)}" if m else repr(raw)
    except FileNotFoundError:
        pass
    return rows
kitty, xterm, koga = load("kitty"), load("xterm"), load("koga")
labels = list(dict.fromkeys(list(kitty) + list(xterm) + list(koga)))
print(f"{'step':18s} {'kitty':18s} {'xterm':18s} {'koga':18s} verdict")
for lb in labels:
    k, x, g = kitty.get(lb, "-"), xterm.get(lb, "-"), koga.get(lb, "-")
    agree = "AGREE" if k == x == g else ("koga=xterm" if x == g else ("koga=kitty" if k == g else "ALL-DIFFER"))
    print(f"{lb:18s} {k:18s} {x:18s} {g:18s} {agree}")
PY
