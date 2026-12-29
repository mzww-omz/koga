#!/usr/bin/env bash
# Differential mouse press/drag/release test against kitty. Uses only a
# disposable display and refuses to kill pre-existing kitty/koga processes.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
source "$HERE/lib.sh"
ROOT=$(git rev-parse --show-toplevel)
OUT=$(readlink -m "${1:-/tmp/koga-mouse-diff}")
DISPLAY_NUM=${DISPLAY_NUM:-:110}
mkdir -p "$OUT"
XVFB_PID=
KOGA_PID=
KITTY_STARTED=0

cleanup() {
    [ -z "$KOGA_PID" ] || kill "$KOGA_PID" 2>/dev/null || true
    [ "$KITTY_STARTED" = 0 ] || diff_kitty_stop >/dev/null 2>&1 || true
    [ -z "$XVFB_PID" ] || kill "$XVFB_PID" 2>/dev/null || true
}
trap cleanup EXIT

blocked() {
    echo "BLOCKED: $*" | tee "$OUT/verdict.txt"
    exit 2
}

if pgrep -x kitty >/dev/null 2>&1 || pgrep -x koga >/dev/null 2>&1; then
    blocked "pre-existing kitty/koga process; refusing to kill it"
fi
if DISPLAY=$DISPLAY_NUM xdpyinfo >/dev/null 2>&1; then
    blocked "display $DISPLAY_NUM is already active"
fi
Xvfb "$DISPLAY_NUM" -screen 0 1280x720x24 >"$OUT/xvfb.log" 2>&1 &
XVFB_PID=$!
sleep 1
export DISPLAY=$DISPLAY_NUM
cd "$ROOT"
cargo build --release -p koga-app

wait_file() {
    local path=$1
    for _ in $(seq 1 80); do
        [ -s "$path" ] && return 0
        sleep 0.1
    done
    return 1
}

drive_mouse() {
    local wid=$1
    eval "$(xdotool getwindowgeometry --shell "$wid")"
    [ "$WIDTH" = 800 ] && [ "$HEIGHT" = 456 ] \
        || blocked "geometry mismatch: ${WIDTH}x${HEIGHT}, expected 800x456"
    xdotool windowfocus --sync "$wid"
    xdotool mousemove "$((X + 55))" "$((Y + 66))"
    xdotool mousedown 1
    sleep 0.15
    xdotool mousemove "$((X + 75))" "$((Y + 66))"
    sleep 0.15
    xdotool mouseup 1
}

# Reference lane: monospace 12pt, no padding, native 80x24 cell geometry.
rm -f "$OUT/kitty.json"
diff_kitty_start -c NONE \
    -o font_family=monospace -o font_size=12 \
    -o window_padding_width=0 -o cursor_blink_interval=0 \
    -o tab_bar_min_tabs=2 -o confirm_os_window_close=0 \
    python3 "$HERE/mouse_probe.py" "$OUT/kitty.json" \
    >"$OUT/kitty.log" 2>&1 || blocked "kitty start"
KITTY_STARTED=1
kitty @ --to "unix:$DIFF_SOCK" resize-os-window --match all \
    --unit cells --width 80 --height 24 >/dev/null 2>&1 \
    || blocked "kitty resize"
WID=$(diff_kitty_window_id)
[ -n "$WID" ] || blocked "kitty window"
sleep 0.5
drive_mouse "$WID"
wait_file "$OUT/kitty.json" || blocked "kitty produced no mouse report"
diff_kitty_stop
KITTY_STARTED=0

# Koga lane with identical font, geometry, child fixture, and X11 events.
rm -f "$OUT/koga.json"
LIBGL_ALWAYS_SOFTWARE=1 "$ROOT/target/release/koga" \
    --config "$HERE/koga-test-config.toml" --cols 80 --rows 24 \
    --execute python3 "$HERE/mouse_probe.py" "$OUT/koga.json" \
    >"$OUT/koga.log" 2>&1 &
KOGA_PID=$!
for _ in $(seq 1 80); do
    WID=$(xdotool search --onlyvisible --pid "$KOGA_PID" 2>/dev/null | head -1 || true)
    [ -z "$WID" ] || break
    sleep 0.1
done
[ -n "${WID:-}" ] || blocked "koga window"
sleep 0.5
drive_mouse "$WID"
wait_file "$OUT/koga.json" || blocked "koga produced no mouse report"
for _ in $(seq 1 50); do
    kill -0 "$KOGA_PID" 2>/dev/null || break
    sleep 0.1
done
if kill -0 "$KOGA_PID" 2>/dev/null; then
    blocked "koga did not exit after child exit"
fi
wait "$KOGA_PID" || blocked "koga exit status"
KOGA_PID=

python3 - "$OUT" <<'PY' | tee "$OUT/comparison.txt"
import json, pathlib, sys
out = pathlib.Path(sys.argv[1])
ref = json.loads((out / "kitty.json").read_text())
koga = json.loads((out / "koga.json").read_text())
r = bytes.fromhex(ref["hex"])
k = bytes.fromhex(koga["hex"])
print(f"kitty ({len(r)} bytes): {r!r}")
print(f"koga  ({len(k)} bytes): {k!r}")
if r != k:
    print("FAIL: mouse byte streams differ")
    (out / "verdict.txt").write_text("FAIL: mouse byte streams differ\n")
    raise SystemExit(1)
print("PASS: identical mouse byte streams")
(out / "verdict.txt").write_text("PASS: identical mouse byte streams\n")
PY
