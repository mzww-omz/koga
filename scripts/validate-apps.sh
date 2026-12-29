#!/usr/bin/env bash
# P11: real-application validation on the actual GUI.
#
# Drives koga under Xvfb with real X11 key events (xdotool XTEST) and
# checks each application renders and survives interaction. Screenshots
# are saved for inspection; koga must stay alive and the screen must
# have real content.
#
# Installs koga's terminfo first (tmux/vim need it) — this also
# validates terminfo/koga.ti.
#
# Usage: scripts/validate-apps.sh [outdir]
set -uo pipefail

cd "$(dirname "$0")/.."
OUT="${1:-/tmp/koga-appval}"
mkdir -p "$OUT"
DISPLAY_NUM="${DISPLAY_NUM:-:99}"
export DISPLAY=$DISPLAY_NUM
export TMUX_TMPDIR="$OUT/tmux"
mkdir -p "$TMUX_TMPDIR"

if ! xdpyinfo >/dev/null 2>&1; then
    setsid nohup Xvfb "$DISPLAY_NUM" -screen 0 1280x720x24 \
        >/tmp/koga-xvfb.log 2>&1 </dev/null &
    sleep 2
fi

# Install terminfo so full-screen apps (tmux, vim, less) can start.
tic -x -o ~/.terminfo terminfo/koga.ti 2>/dev/null || true

cargo build --release -p koga-app

PASS=0; FAIL=0
run_app() {
    name="$1"; cmd="$2"; keys="$3"
    ./target/release/koga --smoke-test 20 --smoke-script "$cmd" 2>"$OUT/$name.err" &
    KP=$!
    sleep 3.5
    WID=$(xdotool search --name "^koga$" | head -1)
    if [ -z "$WID" ]; then
        echo "FAIL $name: no window"; FAIL=$((FAIL+1)); kill $KP 2>/dev/null; return
    fi
    xdotool windowfocus --sync "$WID"
    sleep 0.5
    for k in $keys; do xdotool key "$k"; sleep 0.4; done
    sleep 1
    import -window root "$OUT/$name.png"
    if kill -0 $KP 2>/dev/null; then
        COLS=$(convert "$OUT/$name.png" -crop 808x488+0+0 +repage -format %k info:)
        if [ "$COLS" -ge 8 ]; then
            echo "PASS $name (colors=$COLS, screenshot: $OUT/$name.png)"
            PASS=$((PASS+1))
        else
            echo "FAIL $name: screen looks empty (colors=$COLS)"; FAIL=$((FAIL+1))
        fi
    else
        echo "FAIL $name: koga exited unexpectedly"; head -3 "$OUT/$name.err"
        FAIL=$((FAIL+1))
    fi
    kill $KP 2>/dev/null; wait $KP 2>/dev/null
    sleep 0.5
}

# Shells
run_app zsh 'echo SHELL-OK; echo -e "\e[31mred\e[0m"' ""
run_app bash 'bash -c "echo BASH-OK"' ""
run_app dash 'dash -c "echo DASH-OK"' ""

# vim: open, insert, quit (alternate screen restore)
printf 'line one\nline two\nline three\n' > "$OUT/vimtest.txt"
run_app vim "vim $OUT/vimtest.txt" "j i Escape colon q Return"

# less: page down twice, quit
seq 1 200 > "$OUT/lines.txt"
run_app less "less $OUT/lines.txt" "space space q"

# tmux: needs the installed terminfo; pane + status bar
run_app tmux "tmux new-session 'echo TMUX-INSIDE; exec zsh'" ""

# git: colored output
run_app git "git -C "$(pwd)" status" ""

echo "=== PASS=$PASS FAIL=$FAIL (screenshots in $OUT)"
echo "Unverified in this environment (not installed): nvim fzf btop htop"
echo "lazygit yazi ranger bat eza fastfetch fish nushell ksh csh tcsh"
[ "$FAIL" -eq 0 ]
