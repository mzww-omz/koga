#!/usr/bin/env bash
# Measure keyboard responsiveness during sustained PTY output on a
# disposable X11 display. The child acknowledges MARKER in a local file.
# Software GL only; this is not a hardware GPU latency measurement.
set -euo pipefail

cd "$(dirname "$0")/.."
OUT=$(mktemp -d /tmp/koga-pty-responsiveness.XXXXXX)
DISPLAY_NUM=${DISPLAY_NUM:-:103}
ITERATIONS=${ITERATIONS:-3}
TIMEOUT_MS=${TIMEOUT_MS:-5000}
SETTLE_SECONDS=${SETTLE_SECONDS:-0.5}
XVFB_PID=
KOGA_PID=
SETUP_FILE=

export DISPLAY=$DISPLAY_NUM
cleanup() {
    [ -z "$KOGA_PID" ] || kill "$KOGA_PID" 2>/dev/null || true
    if [ -n "$SETUP_FILE" ] && [ -f "$SETUP_FILE" ]; then
        shell_pid= producer_pid=
        read -r shell_pid producer_pid _ <"$SETUP_FILE" || true
        for pid in "$shell_pid" "$producer_pid"; do
            [ -z "$pid" ] || kill "$pid" 2>/dev/null || true
        done
    fi
    [ -z "$XVFB_PID" ] || kill "$XVFB_PID" 2>/dev/null || true
}
trap cleanup EXIT

if xdpyinfo >/dev/null 2>&1; then
    echo "refusing to reuse active display $DISPLAY_NUM" >&2
    exit 1
fi
Xvfb "$DISPLAY_NUM" -screen 0 1280x720x24 >"$OUT/xvfb.log" 2>&1 &
XVFB_PID=$!
sleep 1
cargo build --release -p koga-app

wait_window() {
    local pid=$1 i
    for i in $(seq 1 100); do
        WID=$(xdotool search --onlyvisible --pid "$pid" 2>/dev/null | head -1 || true)
        [ -z "$WID" ] || return 0
        sleep 0.1
    done
    echo "window did not appear for PID $pid" >&2
    return 1
}

run_iteration() {
    local iteration=$1 run="$OUT/run-$1"
    mkdir -p "$run"
    cat >"$run/koga.toml" <<'EOF'
[font]
family = "DejaVu Sans Mono"
size = 12.0
[cursor]
blinking = false
[scrolling]
history = 1000
[terminal]
term = "xterm-256color"
[window]
columns = 80
lines = 24
padding = [4.0, 4.0]
EOF
    SETUP_FILE="$run/setup"
    LIBGL_ALWAYS_SOFTWARE=1 ./target/release/koga --config "$run/koga.toml" \
        --execute /bin/sh -c '
            if [ "${STREAM:-1}" = 1 ]; then
                yes "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ-0123456789abcdefghijklmnopqrstuvwxyz" &
            else
                sleep 30 &
            fi
            producer=$!
            echo "$$ $producer" > "$2"
            trap "kill $producer 2>/dev/null" EXIT
            while IFS= read -r line; do
                if [ "$line" = MARKER ]; then
                    echo "$$ $producer" > "$1"
                    kill $producer 2>/dev/null
                    wait $producer 2>/dev/null
                    printf "INPUT_OK\n"
                    sleep 30
                fi
            done
        ' sh "$run/result" "$run/setup" >"$run/koga.log" 2>&1 &
    KOGA_PID=$!
    wait_window "$KOGA_PID"
    for _ in $(seq 1 100); do
        [ -s "$SETUP_FILE" ] && break
        sleep 0.05
    done
    [ -s "$SETUP_FILE" ] || { echo "producer did not start" >&2; return 1; }
    sleep "$SETTLE_SECONDS"
    ps -o rss= -o nlwp= -p "$KOGA_PID" >"$run/resources-before"
    xdotool windowfocus --sync "$WID"

    python3 - "$WID" "$run/result" "$TIMEOUT_MS" >"$run/latency-ms" <<'PY'
import os, subprocess, sys, time
wid, result, timeout_ms = sys.argv[1], sys.argv[2], int(sys.argv[3])
start = time.monotonic_ns()
subprocess.run(["xdotool", "type", "MARKER"], check=True)
subprocess.run(["xdotool", "key", "Return"], check=True)
while not os.path.exists(result):
    if (time.monotonic_ns() - start) / 1_000_000 > timeout_ms:
        print(f"FAIL: input not acknowledged within {timeout_ms} ms", file=sys.stderr)
        sys.exit(1)
    time.sleep(0.005)
print(f"{(time.monotonic_ns() - start) / 1_000_000:.3f}")
PY
    sleep 0.5
    ps -o rss= -o nlwp= -p "$KOGA_PID" >"$run/resources-after"
    import -window "$WID" "$run/final.png"
    kill "$KOGA_PID" 2>/dev/null || true
    wait "$KOGA_PID" 2>/dev/null || true
    KOGA_PID=
    read -r shell_pid producer_pid _ <"$SETUP_FILE"
    kill "$shell_pid" "$producer_pid" 2>/dev/null || true
    SETUP_FILE=
    printf 'run %d: %s ms\n' "$iteration" "$(cat "$run/latency-ms")"
}

for iteration in $(seq 1 "$ITERATIONS"); do
    run_iteration "$iteration"
done

python3 - "$OUT" "$ITERATIONS" <<'PY'
import pathlib, statistics, sys
out = pathlib.Path(sys.argv[1])
values = [float((out / f"run-{i}" / "latency-ms").read_text()) for i in range(1, int(sys.argv[2]) + 1)]
print(f"latency ms: min={min(values):.3f} median={statistics.median(values):.3f} max={max(values):.3f} mean={statistics.mean(values):.3f}")
print(f"runs={values}")
PY
printf 'Evidence: %s\n' "$OUT"
printf 'NOTE: Xvfb/llvmpipe software rendering; not a macOS hardware result.\n'
