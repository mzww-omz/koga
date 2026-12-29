#!/usr/bin/env bash
# Real GUI config-reload verification on a disposable X11 display.
# Checks live font changes, GPU atlas replacement, invalid-reload rollback,
# and preservation of the original shell process. Software GL only.
set -euo pipefail

cd "$(dirname "$0")/.."
OUT=$(mktemp -d /tmp/koga-config-reload.XXXXXX)
DISPLAY_NUM=${DISPLAY_NUM:-:100}
KOGA_PID=
REF_PID=
XVFB_PID=

cleanup() {
    for pid in "$KOGA_PID" "$REF_PID" "$XVFB_PID"; do
        [ -z "$pid" ] || kill "$pid" 2>/dev/null || true
    done
}
trap cleanup EXIT

if DISPLAY=$DISPLAY_NUM xdpyinfo >/dev/null 2>&1; then
    echo "refusing to reuse active display $DISPLAY_NUM" >&2
    exit 1
fi
Xvfb "$DISPLAY_NUM" -screen 0 1280x720x24 >"$OUT/xvfb.log" 2>&1 &
XVFB_PID=$!
sleep 1
cargo build --release -p koga-app

write_config() {
    local size=$1
    cat >"$OUT/koga.toml" <<EOF
[general]
hot_reload = true
[font]
family = "DejaVu Sans Mono"
size = $size
[cursor]
blinking = false
[terminal]
term = "xterm-256color"
[window]
columns = 40
lines = 10
padding = [4.0, 4.0]
EOF
}

launch() {
    local duration=$1 shot=$2 log=$3 pidfile=$4
    DISPLAY=$DISPLAY_NUM LIBGL_ALWAYS_SOFTWARE=1 KOGA_DIAG=1 \
        ./target/release/koga --config "$OUT/koga.toml" \
        --smoke-test "$duration" --screenshot "$shot" \
        --execute /bin/sh -c 'echo $$ > "$1"; printf "reload-marker\n"; sleep 30' \
        sh "$pidfile" >"$log" 2>&1 &
    LAST_PID=$!
}

wait_window() {
    local pid=$1 i
    for i in $(seq 1 100); do
        WID=$(DISPLAY=$DISPLAY_NUM xdotool search --onlyvisible --pid "$pid" 2>/dev/null | head -1 || true)
        [ -z "$WID" ] || return 0
        sleep 0.1
    done
    echo "window did not appear for PID $pid" >&2
    return 1
}

wait_process() {
    local pid=$1 i
    for i in $(seq 1 150); do
        if ! kill -0 "$pid" 2>/dev/null; then
            wait "$pid"
            return
        fi
        sleep 0.1
    done
    echo "process $pid did not exit" >&2
    return 1
}

capture() {
    DISPLAY=$DISPLAY_NUM import -window "$1" "$2"
}

metric() {
    local output rc=0
    output=$(compare -metric AE "$1" "$2" null: 2>&1) || rc=$?
    if [ "$rc" -gt 1 ] || [[ ! "$output" =~ ^[0-9]+$ ]]; then
        echo "pixel comparison failed for $1 vs $2: $output" >&2
        return 2
    fi
    printf '%s\n' "$output"
}

assert_same_pixels() {
    local value
    if ! value=$(metric "$1" "$2"); then
        return 1
    fi
    if [ "$value" != 0 ]; then
        echo "expected identical pixels: $1 vs $2 (AE=$value)" >&2
        return 1
    fi
}

assert_different_pixels() {
    local value
    if ! value=$(metric "$1" "$2"); then
        return 1
    fi
    if [ "$value" -eq 0 ]; then
        echo "expected different pixels: $1 vs $2" >&2
        return 1
    fi
}

write_config 12.0
launch 9 "$OUT/final.png" "$OUT/reload.log" "$OUT/session.pid"
KOGA_PID=$LAST_PID
wait_window "$KOGA_PID"
RELOAD_WID=$WID
sleep 2
capture "$RELOAD_WID" "$OUT/initial-a.png"
cp "$OUT/session.pid" "$OUT/pid-before"
eval "$(DISPLAY=$DISPLAY_NUM xdotool getwindowgeometry --shell "$RELOAD_WID")"
GEOMETRY_WIDTH=$WIDTH
GEOMETRY_HEIGHT=$HEIGHT

write_config 18.0
sleep 2
capture "$RELOAD_WID" "$OUT/reloaded-b.png"
cp "$OUT/session.pid" "$OUT/pid-after"
printf '[font]\nsize = nan\n' >"$OUT/koga.toml"
sleep 2
capture "$RELOAD_WID" "$OUT/invalid-reload.png"
wait_process "$KOGA_PID"
KOGA_PID=
cp "$OUT/session.pid" "$OUT/pid-after-invalid"

cmp "$OUT/pid-before" "$OUT/pid-after"
cmp "$OUT/pid-before" "$OUT/pid-after-invalid"
assert_same_pixels "$OUT/reloaded-b.png" "$OUT/invalid-reload.png"
assert_different_pixels "$OUT/initial-a.png" "$OUT/reloaded-b.png"
grep -q 'config reloaded from' "$OUT/reload.log"
grep -q 'config reload failed (keeping previous)' "$OUT/reload.log"
grep -q 'effective size: 16.00px' "$OUT/reload.log"
grep -q 'effective size: 24.00px' "$OUT/reload.log"

# A fresh B launch, resized to the exact same client geometry, is the
# rendering oracle. This catches stale GPU pages when write counters collide.
write_config 18.0
launch 7 "$OUT/fresh-final.png" "$OUT/fresh.log" "$OUT/fresh-session.pid"
REF_PID=$LAST_PID
wait_window "$REF_PID"
FRESH_WID=$WID
sleep 1
DISPLAY=$DISPLAY_NUM xdotool windowsize "$FRESH_WID" "$GEOMETRY_WIDTH" "$GEOMETRY_HEIGHT"
sleep 2
capture "$FRESH_WID" "$OUT/fresh-b.png"
assert_same_pixels "$OUT/reloaded-b.png" "$OUT/fresh-b.png"
wait_process "$REF_PID"
REF_PID=

# Exercise the actual GuiOptions/startup reporting path with an explicit
# non-regular file. Path::is_file() would misreport this as missing defaults.
DISPLAY=$DISPLAY_NUM LIBGL_ALWAYS_SOFTWARE=1 KOGA_DIAG=1 \
    ./target/release/koga --config /dev/null \
    --smoke-test 2 --screenshot "$OUT/special-config.png" \
    --execute /bin/sh -c 'sleep 30' >"$OUT/special-config.log" 2>&1 &
REF_PID=$!
wait_process "$REF_PID"
REF_PID=
grep -q 'config: path=/dev/null source=file' "$OUT/special-config.log"
if grep -q 'config: path=/dev/null source=defaults' "$OUT/special-config.log"; then
    echo "explicit /dev/null was misreported as defaults" >&2
    exit 1
fi

printf 'PASS: live font reload, atlas replacement, rollback, and shell preservation\n'
printf 'Evidence: %s\n' "$OUT"
printf 'NOTE: Xvfb/llvmpipe software rendering; not a macOS hardware result.\n'
