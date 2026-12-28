#!/usr/bin/env bash
# Phase VII differential verification — common helpers.
#
# Sourced by the other scripts in scripts/diff/. Provides:
#   diff_ensure_xvfb     start Xvfb on $DISPLAY if not running
#   diff_kitty_start     launch kitty with remote control, running a command
#   diff_kitty_stop      kill the reference kitty
#   diff_kitty_gettext   extract screen/scrollback text from kitty
#   diff_shot            screenshot an X window by class

_diff_src="${BASH_SOURCE[0]:-$0}"
if [ -z "${DIFF_ROOT:-}" ]; then
    DIFF_ROOT="$(git -C "$(dirname "$_diff_src")" rev-parse --show-toplevel 2>/dev/null)"
    if [ -z "$DIFF_ROOT" ]; then
        DIFF_ROOT="$(cd "$(dirname "$_diff_src")/../.." && pwd)"
    fi
fi
DIFF_DISPLAY="${DIFF_DISPLAY:-:99}"
DIFF_SOCK="${DIFF_SOCK:-/tmp/koga-diff-kitty.sock}"
DIFF_KOGA="$DIFF_ROOT/target/release/koga"
DIFF_EVIDENCE="$DIFF_ROOT/docs/verification/phase-vii"

# Controlled environment for reference runs: fixed locale, no user config.
export LC_ALL=C.UTF-8
export LANG=C.UTF-8

diff_ensure_xvfb() {
    export DISPLAY="$DIFF_DISPLAY"
    if ! xdpyinfo >/dev/null 2>&1; then
        setsid nohup Xvfb "$DIFF_DISPLAY" -screen 0 1920x1080x24 \
            >/tmp/koga-diff-xvfb.log 2>&1 </dev/null &
        sleep 2
    fi
    xdpyinfo >/dev/null 2>&1 || { echo "Xvfb unavailable on $DISPLAY" >&2; return 1; }
}

# diff_kitty_start <command...> — launches kitty running the given command.
diff_kitty_start() {
    diff_ensure_xvfb || return 1
    pkill -x kitty 2>/dev/null; sleep 0.5
    rm -f "$DIFF_SOCK"
    setsid nohup kitty --listen-on "unix:$DIFF_SOCK" \
        -o allow_remote_control=yes \
        -o font_size=11 \
        -o confirm_os_window_close=0 \
        "$@" >/tmp/koga-diff-kitty.log 2>&1 </dev/null &
    local i
    for i in $(seq 1 40); do
        [ -S "$DIFF_SOCK" ] && return 0
        sleep 0.25
    done
    echo "kitty socket never appeared; log:" >&2
    tail -5 /tmp/koga-diff-kitty.log >&2
    return 1
}

diff_kitty_stop() {
    pkill -x kitty 2>/dev/null
    sleep 0.3
    rm -f "$DIFF_SOCK"
}

# diff_kitty_gettext <extent> <outfile>
# Uses --add-wrap-markers so wrapped (logical) lines can be split back into
# physical lines by the comparator: kitty emits '\r' at wrap points and
# '\r\n' at hard line ends. Note kitty also serializes HT-skipped blank
# runs as literal '\t' (its internal tab-cell model); the comparator
# decodes those per the fixture's tab-stop model.
diff_kitty_gettext() {
    kitty @ --to "unix:$DIFF_SOCK" get-text --extent "$1" --add-wrap-markers >"$2" 2>/dev/null
}

# diff_shot <x-window-id> <outfile>
diff_shot() {
    import -window "$1" "$2" 2>/dev/null
}

# diff_kitty_window_id — X window id of the kitty window.
diff_kitty_window_id() {
    xdotool search --class 'kitty' 2>/dev/null | head -1
}

# diff_koga_headless <cols> <rows> <outfile> [dumpstate] <command...>
# Set DIFF_CWD to run the child in a specific working directory.
diff_koga_headless() {
    local cols="$1" rows="$2" out="$3" dump="$4"
    shift 4
    local args=(--headless --cols "$cols" --rows "$rows"
        --config "$DIFF_ROOT/scripts/diff/koga-test-config.toml")
    [ -n "$dump" ] && args+=(--dump-state "$dump")
    [ -n "${DIFF_CWD:-}" ] && args+=(--working-directory "$DIFF_CWD")
    "$DIFF_KOGA" "${args[@]}" -e "$@" >"$out" 2>>"$out.err"
}
