#!/usr/bin/env bash
# Measure three sequential keyboard exchanges during sustained PTY output,
# then verify a final red frame. Disposable display/process tree; software GL.
set -euo pipefail

cd "$(dirname "$0")/.."
OUT=$(mktemp -d /tmp/koga-pty-responsiveness.XXXXXX)
DISPLAY_NUM=${DISPLAY_NUM:-:103}
ITERATIONS=${ITERATIONS:-3}
TIMEOUT_MS=${TIMEOUT_MS:-5000}
SETTLE_SECONDS=${SETTLE_SECONDS:-0.5}
XVFB_PID=
KOGA_PID=

export DISPLAY=$DISPLAY_NUM
terminate_tree() {
    local parent=${1:-} child
    [ -n "$parent" ] || return 0
    for child in $(pgrep -P "$parent" 2>/dev/null || true); do
        terminate_tree "$child"
    done
    kill "$parent" 2>/dev/null || true
}
cleanup() {
    [ -z "$KOGA_PID" ] || terminate_tree "$KOGA_PID"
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
    LIBGL_ALWAYS_SOFTWARE=1 ./target/release/koga --config "$run/koga.toml" \
        --execute /bin/sh -c '
            if [ "${STREAM:-1}" = 1 ]; then
                yes "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ-0123456789abcdefghijklmnopqrstuvwxyz" &
            else
                sleep 30 &
            fi
            producer=$!
            echo "$$ $producer" > "$4"
            trap "kill $producer 2>/dev/null" EXIT
            while IFS= read -r line; do
                case "$line" in
                    MARKER)
                        echo "$$ $producer" > "$1"
                        printf "MARKER_OK\n"
                        ;;
                    PING)
                        echo "$$ $producer" > "$2"
                        printf "PING_OK\n"
                        ;;
                    STOP)
                        kill $producer 2>/dev/null
                        wait $producer 2>/dev/null
                        printf "\033[41m\033[2J\033[HINPUT_OK\033[0m\n"
                        echo "$$ $producer" > "$3"
                        ;;
                esac
            done
        ' sh "$run/result" "$run/result-ping" "$run/result-stop" "$run/setup" \
        >"$run/koga.log" 2>&1 &
    KOGA_PID=$!
    wait_window "$KOGA_PID"
    for _ in $(seq 1 100); do
        [ -s "$run/setup" ] && break
        sleep 0.05
    done
    [ -s "$run/setup" ] || { echo "producer did not start" >&2; return 1; }
    sleep "$SETTLE_SECONDS"
    ps -o rss= -o nlwp= -p "$KOGA_PID" >"$run/resources-before"
    xdotool windowfocus --sync "$WID"

    python3 - "$WID" "$run" "$TIMEOUT_MS" >"$run/latencies-ms" <<'PY'
import os, subprocess, sys, time
wid, run, timeout_ms = sys.argv[1], sys.argv[2], int(sys.argv[3])

def exchange(text, filename):
    result = os.path.join(run, filename)
    start = time.monotonic_ns()
    subprocess.run(["xdotool", "type", text], check=True)
    subprocess.run(["xdotool", "key", "Return"], check=True)
    while not os.path.exists(result):
        elapsed = (time.monotonic_ns() - start) / 1_000_000
        if elapsed > timeout_ms:
            print(f"FAIL: {text} not acknowledged within {timeout_ms} ms", file=sys.stderr)
            sys.exit(1)
        time.sleep(0.005)
    return (time.monotonic_ns() - start) / 1_000_000

values = [
    exchange("MARKER", "result"),
    exchange("PING", "result-ping"),
    exchange("STOP", "result-stop"),
]
print(" ".join(f"{value:.3f}" for value in values))
PY
    read -r first second third <"$run/latencies-ms"
    printf '%s\n' "$first" >"$run/latency-ms"
    printf '%s\n' "$second" >"$run/latency-ping-ms"
    printf '%s\n' "$third" >"$run/latency-stop-ms"
    sleep 0.5
    ps -o rss= -o nlwp= -p "$KOGA_PID" >"$run/resources-after"
    import -window "$WID" "$run/final.png"
    python3 - "$run/final.png" >"$run/red-coverage" <<'PY'
from PIL import Image
import sys
image = Image.open(sys.argv[1]).convert("RGB")
pixels = list(image.getdata())
red = sum(
    1
    for r, g, b in pixels
    if r >= 150 and g <= 80 and b <= 80 and r > g * 1.5 and r > b * 1.5
)
coverage = red / len(pixels)
print(f"{coverage:.6f}")
if coverage < 0.95:
    print(f"FAIL: red background coverage is only {coverage:.3%}", file=sys.stderr)
    raise SystemExit(1)
PY
    RED_COVERAGE=$(cat "$run/red-coverage")
    terminate_tree "$KOGA_PID"
    wait "$KOGA_PID" 2>/dev/null || true
    KOGA_PID=
    printf 'run %d: MARKER=%s ms PING=%s ms STOP=%s ms red-coverage=%s\n' \
        "$iteration" "$first" "$second" "$third" "$RED_COVERAGE"
}

for iteration in $(seq 1 "$ITERATIONS"); do
    run_iteration "$iteration"
done

python3 - "$OUT" "$ITERATIONS" <<'PY'
import pathlib, statistics, sys
out = pathlib.Path(sys.argv[1])
count = int(sys.argv[2])
for name in ["latency-ms", "latency-ping-ms", "latency-stop-ms"]:
    values = [float((out / f"run-{i}" / name).read_text()) for i in range(1, count + 1)]
    print(f"{name}: min={min(values):.3f} median={statistics.median(values):.3f} max={max(values):.3f} mean={statistics.mean(values):.3f}; runs={values}")
PY
printf 'Evidence: %s\n' "$OUT"
printf 'NOTE: Xvfb/llvmpipe software rendering; not a macOS hardware result.\n'
