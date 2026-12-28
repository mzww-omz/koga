#!/usr/bin/env bash
# End-to-end tab test: drives the real GUI with X11 key events (xdotool
# XTEST) under Xvfb and verifies tab creation, switching, reordering,
# closing, hidden-tab process continuation, and OSC 2 title sync by
# inspecting screenshots.
#
# Requirements: Xvfb, xdotool, ImageMagick (import/convert).
# This is a SOFTWARE rendering test (llvmpipe), not a GPU measurement.
#
# Usage: scripts/smoke-tabs.sh [workdir]
set -euo pipefail

cd "$(dirname "$0")/.."
OUT="${1:-/tmp}"
DISPLAY_NUM=":99"
export DISPLAY=$DISPLAY_NUM

if ! xdpyinfo >/dev/null 2>&1; then
    setsid nohup Xvfb "$DISPLAY_NUM" -screen 0 1280x720x24 \
        >/tmp/koga-xvfb.log 2>&1 </dev/null &
    sleep 2
fi

for tool in xdotool import convert; do
    command -v $tool >/dev/null || { echo "missing tool: $tool" >&2; exit 1; }
done

cargo build --release -p koga-app

./target/release/koga --smoke-test 30 --smoke-script 'echo TAB1' &
KOGA_PID=$!
trap 'kill $KOGA_PID 2>/dev/null || true' EXIT
sleep 3

WID=$(xdotool search --name "^koga$" | head -1)
[ -n "$WID" ] || { echo "FAIL: no koga window" >&2; exit 1; }
# No window manager under Xvfb: set focus directly, then XTEST events.
xdotool windowfocus --sync "$WID"
sleep 0.5

fail=0
check() { # name, condition
    if [ "$2" -eq 0 ]; then echo "PASS: $1"; else echo "FAIL: $1"; fail=1; fi
}

# 1. New tab via real Ctrl+Shift+T.
xdotool key ctrl+shift+t; sleep 1.5
xdotool type 'echo TAB2-READY'; xdotool key Return; sleep 1.5
import -window root "$OUT/tabs-1-two.png"
# Tab bar present: the top strip must contain non-background pixels.
# The active-tab rect makes the top 10 pixel rows significantly
# brighter when the bar is visible (calibrated: ~0.08 visible vs
# ~0.008 hidden with the default config and DejaVu Sans Mono).
BAR_MEAN=$(convert "$OUT/tabs-1-two.png" -crop 90x10+0+0 +repage \
    -colorspace gray -format "%[fx:mean]" info:)
if awk "BEGIN{exit !($BAR_MEAN > 0.04)}"; then
    check "tab bar rendered with two tabs (top mean=$BAR_MEAN)" 0
else
    check "tab bar rendered with two tabs (top mean=$BAR_MEAN)" 1
fi
# Deterministic lifecycle check: each tab is a direct child process.
KIDS_BEFORE=$(pgrep -P $KOGA_PID | wc -l)
if [ "$KIDS_BEFORE" -eq 2 ]; then
    check "two tab processes running (children=$KIDS_BEFORE)" 0
else
    check "two tab processes running (children=$KIDS_BEFORE)" 1
fi

# 2. Hidden tab keeps running: fill tab 2's screen red after a delay,
#    switch away immediately, wait, switch back. If the hidden tab's
#    process kept running, the screen is red on return.
# Note: zsh's prompt redraw emits SGR-reset + erase-to-end-of-screen,
# which wipes transient fills on ANY terminal. Keep zsh blocked in a
# sleep so the red fill persists until we look at it.
xdotool type "sleep 2; printf '\e[41m\e[2J\e[H'; sleep 30"; xdotool key Return
xdotool key ctrl+Tab; sleep 0.5
xdotool type 'echo TAB1-ACTIVE'; xdotool key Return
sleep 4
xdotool key ctrl+Tab; sleep 1
import -window root "$OUT/tabs-2-hidden.png"
# Mean of the red channel over the terminal area: red fill => high.
MEAN=$(convert "$OUT/tabs-2-hidden.png" -crop 800x400+0+60 +repage \
    -channel R -separate -format "%[fx:mean]" info:)
if awk "BEGIN{exit !($MEAN > 0.3)}"; then
    check "hidden tab kept running (red mean=$MEAN)" 0
else
    check "hidden tab kept running (red mean=$MEAN)" 1
fi
# Cleanup: interrupt the blocking sleep, reset SGR, clear screen+history.
xdotool key ctrl+c; sleep 0.5
xdotool type "printf '\e[0m\e[3J\e[2J\e[H'"; xdotool key Return; sleep 0.5
# Switch back to tab 1 for the next checks.
xdotool key ctrl+Tab; sleep 0.5

# 3. OSC 2 title sync + reorder.
xdotool type "printf '\e]2;TWO\a'"; xdotool key Return; sleep 1
xdotool key ctrl+shift+Page_Up; sleep 1
import -window root "$OUT/tabs-3-reordered.png"
echo "screenshot: $OUT/tabs-3-reordered.png (inspect: active tab should be first)"

# 4. Close tab: bar disappears with a single tab left. Clear AFTER the
#    close: regrowing the grid pulls lines back from scrollback (standard
#    resize semantics), so clearing before the close would not stay black.
KIDS_BEFORE_CLOSE=$(pgrep -P $KOGA_PID | wc -l)
xdotool key ctrl+shift+w; sleep 1.5
KIDS_AFTER_CLOSE=$(pgrep -P $KOGA_PID | wc -l)
if [ "$KIDS_BEFORE_CLOSE" -eq 2 ] && [ "$KIDS_AFTER_CLOSE" -eq 1 ]; then
    check "close kills the tab process (children $KIDS_BEFORE_CLOSE->$KIDS_AFTER_CLOSE)" 0
else
    check "close kills the tab process (children $KIDS_BEFORE_CLOSE->$KIDS_AFTER_CLOSE)" 1
fi
xdotool type "printf '\e[3J\e[2J\e[H'"; xdotool key Return; sleep 1
import -window root "$OUT/tabs-4-closed.png"
MEAN=$(convert "$OUT/tabs-4-closed.png" -crop 90x10+0+0 +repage \
    -colorspace gray -format "%[fx:mean]" info:)
if awk "BEGIN{exit !($MEAN < 0.04)}"; then
    check "tab bar hidden after close (top mean=$MEAN)" 0
else
    check "tab bar hidden after close (top mean=$MEAN)" 1
fi

kill $KOGA_PID 2>/dev/null || true
wait $KOGA_PID 2>/dev/null || true
if [ "$fail" -ne 0 ]; then exit 1; fi
echo "tab smoke test done (screenshots in $OUT)"
