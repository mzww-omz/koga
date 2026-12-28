#!/usr/bin/env bash
# macOS smoke test: launch koga.app, render a known screen, capture a
# screenshot, and verify the Metal pipeline reached first presentation.
#
# Usage:
#   scripts/smoke-macos.sh [seconds]      # default 8 seconds
#
# What it checks:
#   1. koga.app builds and launches.
#   2. KOGA_DIAG log shows: Metal device, layer, renderer (queue/library/
#      pipelines), first drawable, first presented frame, PTY spawn.
#   3. A screenshot of the window is saved for visual inspection.
#
# This is a smoke test, not a performance benchmark. Run it after every
# Metal-related change on real hardware. Results are only meaningful on
# the machine that ran them.
set -euo pipefail

cd "$(dirname "$0")/.."

SECONDS_TO_RUN="${1:-8}"
SHOT="$(pwd)/koga-smoke-$(date +%Y%m%d-%H%M%S).png"
LOG="$(pwd)/koga-smoke-$(date +%Y%m%d-%H%M%S).log"

echo "== building koga.app =="
scripts/build-macos.sh

ARCH=$(uname -m)
case "$ARCH" in
    arm64) TARGET="aarch64-apple-darwin" ;;
    x86_64) TARGET="x86_64-apple-darwin" ;;
    *) echo "unsupported architecture: $ARCH" >&2; exit 1 ;;
esac
APP="target/$TARGET/koga.app"

echo "== launching $APP for ${SECONDS_TO_RUN}s (KOGA_DIAG=1) =="
# Launch the bare binary in the background so stderr is captured;
# the .app bundle is equivalent (same executable).
KOGA_DIAG=1 "$APP/Contents/MacOS/koga" \
    --smoke-test "$SECONDS_TO_RUN" \
    --smoke-script 'printf "\033[1;31mRED\033[0m \033[1;32mGREEN\033[0m \033[1;34mBLUE\033[0m\nbox: \342\224\214\342\224\200\342\224\220\342\224\220\342\224\220\nCJK: \346\227\245\346\234\254\350\252\236 \344\270\255\346\226\207 \355\225\234\355\217\255\n"; sleep 5' \
    >"$LOG" 2>&1 &
KOGA_PID=$!

# Let the window map and the smoke script print, then capture the screen.
sleep 4
screencapture -x "$SHOT" || echo "WARN: screencapture failed" >&2

wait "$KOGA_PID" || true

echo
echo "== checklist =="
FAIL=0
for pattern in \
    "metal: device created" \
    "metal: layer pixelFormat" \
    "metal: renderer ready" \
    "metal: first drawable acquired" \
    "metal: first frame presented" \
    "pty: spawned ok"; do
    if grep -q "$pattern" "$LOG"; then
        echo "PASS  $pattern"
    else
        echo "FAIL  $pattern"
        FAIL=1
    fi
done

echo
if [ -f "$SHOT" ]; then
    echo "screenshot: $SHOT"
    echo "Inspect it: text must be sharp, colors correct, box-drawing"
    echo "continuous, CJK glyphs present (not tofu)."
else
    echo "WARN: no screenshot captured"
    FAIL=1
fi
echo "diag log: $LOG"
echo
if [ "$FAIL" = "0" ]; then
    echo "SMOKE TEST PASSED (startup + first frame + PTY)"
    echo "Note: this verifies startup only. Visual quality, IME, sleep/wake"
    echo "and long-run stability still need manual verification."
else
    echo "SMOKE TEST FAILED — see the FAIL lines above and $LOG"
    echo "Run scripts/diagnose-macos.sh for a full diagnostic report."
    exit 1
fi
