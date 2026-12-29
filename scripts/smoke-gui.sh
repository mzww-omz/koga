#!/usr/bin/env bash
# GUI smoke test for koga on a headless Linux machine.
#
# Verifies, in order:
#   1. winit event loop + window creation under Xvfb
#   2. OpenGL context creation (Mesa llvmpipe software rendering)
#   3. PTY spawn + shell interaction (command execution)
#   4. Actual pixel output captured to a PNG screenshot
#
# This is a SOFTWARE rendering test. It says nothing about hardware GPU
# performance. See docs/PLATFORM_SUPPORT.md for verification levels.
#
# Usage: scripts/smoke-gui.sh [screenshot.png]
set -euo pipefail

cd "$(dirname "$0")/.."

SHOT="${1:-/tmp/koga-smoke.png}"
DISPLAY_NUM="${DISPLAY_NUM:-:99}"

# Start Xvfb only if the display is not already available.
if ! DISPLAY=$DISPLAY_NUM xdpyinfo >/dev/null 2>&1; then
    echo "starting Xvfb on $DISPLAY_NUM"
    setsid nohup Xvfb "$DISPLAY_NUM" -screen 0 1280x720x24 \
        >/tmp/koga-xvfb.log 2>&1 </dev/null &
    sleep 2
fi

cargo build --release -p koga-app

rm -f "$SHOT"
DISPLAY=$DISPLAY_NUM LIBGL_ALWAYS_SOFTWARE=1 \
    timeout 90 ./target/release/koga \
    --smoke-test 6 \
    --screenshot "$SHOT" \
    --smoke-script 'printf "koga GUI smoke test\n"; echo -e "\e[31mRED\e[0m \e[32mGREEN\e[0m \e[34mBLUE\e[0m"; echo "box: ┌─┐ │ └─┘"; echo "CJK: こんにちは世界"'

if [ ! -s "$SHOT" ]; then
    echo "FAIL: no screenshot produced" >&2
    exit 1
fi

# The screenshot must not be a uniformly black frame: count distinct colors.
COLORS=$(convert "$SHOT" -format %k info:)
if [ "$COLORS" -lt 8 ]; then
    echo "FAIL: screenshot has only $COLORS colors; rendering looks broken" >&2
    exit 1
fi

echo "PASS: GUI smoke test OK (screenshot: $SHOT, distinct colors: $COLORS)"
echo "NOTE: software rendering (llvmpipe) — not a hardware GPU measurement."
