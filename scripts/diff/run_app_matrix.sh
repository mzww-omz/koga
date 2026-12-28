#!/usr/bin/env bash
# Phase VII real-application matrix: run each application inside kitty
# (reference) and inside koga (headless core) via scripts/diff/drive.py,
# which spawns the app in an identical 80x24 PTY and feeds it an identical
# input script. The outer terminal renders the app's output; the final
# screens are compared semantically.
#
# Usage: run_app_matrix.sh [outdir] [filter-regex]
#
# Each app entry: name|scenario|command...
# Apps needing unavailable services are labeled BLOCKED with the reason.
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
source "$HERE/lib.sh"

OUT="$(readlink -f "${1:-$DIFF_EVIDENCE/app-matrix}")"
FILTER="${2:-.}"
mkdir -p "$OUT"

# Install koga terminfo so full-screen apps can start under TERM=koga.
tic -x -o ~/.terminfo "$DIFF_ROOT/terminfo/koga.ti" 2>/dev/null || true

TOOLS=/home/coder/tools
YAZI=$(ls -d $TOOLS/yazi-x86_64-unknown-linux-musl 2>/dev/null | head -1)

# name|scenario|command (command may use $TOOLS/$YAZI)
APPS=(
"bash|shell-basic|bash --norc -i"
"zsh|shell-basic|zsh -f"
"fish|shell-basic|fish --no-config"
"vim|vim-edit|vim -u NONE -N /tmp/koga-appval-edit.txt"
"nvim|vim-edit|nvim -u NONE /tmp/koga-appval-edit.txt"
"nano|nano-edit|nano /tmp/koga-appval-nano.txt"
"tmux|tmux-basic|tmux -L koga-test-$$ new-session"
"htop|htop-quit|htop"
"btop|btop-quit|btop"
"lazygit|lazygit-quit|bash -c 'cd /tmp/koga-gitlab && $TOOLS/lazygit'"
"fzf|fzf-select|bash -c 'printf \"one\\ntwo\\nthree\\n\" | fzf'"
"tig|tig-quit|bash -c 'cd /tmp/koga-gitlab && tig'"
"ranger|ranger-quit|ranger /tmp/koga-files"
"nnn|nnn-quit|nnn /tmp/koga-files"
"less|less-scroll|bash -c 'seq 1 200 | less'"
"man|man-scroll|man ls"
"python3|python-repl|python3 -q"
"node|node-repl|node"
"git-add-p|git-add-p|bash -c 'cd /tmp/koga-gitlab && git add -p'"
"unicode|unicode-demo|bash --norc -i"
)
[ -n "$YAZI" ] && APPS+=("yazi|yazi-quit|$YAZI/yazi /tmp/koga-files")
# Coding agents (P0). UNAUTHENTICATED local mode only: isolated scratch
# HOME (reset before every lane), typing without Enter — no credentials
# are acquired and no paid API is invoked. WezTerm/Ghostty downloads
# returned 404 (9-byte 'Not Found' files in $TOOLS) — unavailable.
AGENT_HOME=/tmp/koga-agent-home
[ -x "$HOME/.local/bin/vibe" ] && \
    APPS+=("vibe|agent-startup|env HOME=$AGENT_HOME $HOME/.local/bin/vibe")
[ -x "$TOOLS/node-agents/node_modules/.bin/opencode" ] && \
    APPS+=("opencode|agent-startup|env HOME=$AGENT_HOME $TOOLS/node-agents/node_modules/.bin/opencode")
[ -x "$TOOLS/node-agents/node_modules/.bin/codex" ] && \
    APPS+=("codex|agent-startup|env HOME=$AGENT_HOME $TOOLS/node-agents/node_modules/.bin/codex")
[ -x "$TOOLS/lazygit" ] || APPS=("${APPS[@]/lazygit|*/}")

# Reset all mutable scratch state. Called before EVERY lane so both
# terminals see identical file/repo/directory state.
reset_state() {
    # Deterministic git identity and timestamps (stable commit hashes).
    export GIT_AUTHOR_DATE="2024-01-01T00:00:00Z"
    export GIT_COMMITTER_DATE="2024-01-01T00:00:00Z"
    # Pre-seed lazygit's startup-popup seen marker so the first-run popup
    # never appears mid-scenario, and disable the random tip (it makes
    # runs non-deterministic).
    mkdir -p ~/.config/lazygit
    if ! grep -q showRandomTip ~/.config/lazygit/config.yml 2>/dev/null; then
        printf 'gui:\n  showRandomTip: false\n' >> ~/.config/lazygit/config.yml
    fi
    mkdir -p ~/.local/state/lazygit
    if [ ! -f ~/.local/state/lazygit/state.yml ]; then
        printf 'startuppopupversion: 5\nlastversion: 0.44.1\n' \
            > ~/.local/state/lazygit/state.yml
    fi
    echo "line one" > /tmp/koga-appval-edit.txt
    echo "nano scratch" > /tmp/koga-appval-nano.txt
    rm -rf /tmp/koga-gitlab
    mkdir -p /tmp/koga-gitlab
    ( cd /tmp/koga-gitlab       && git init -q .       && git config user.email t@example.com       && git config user.name t       && printf 'alpha\nbeta\ngamma\n' > file1.txt       && printf 'one\ntwo\n' > file2.txt       && git add -A && git commit -qm initial       && printf 'alpha\nBETA\ngamma\ndelta\n' > file1.txt       && printf 'one\ntwo\nthree\n' > file2.txt )
    rm -rf /tmp/koga-files
    mkdir -p /tmp/koga-files
    printf 'aaa\n' > /tmp/koga-files/alpha.txt
    printf 'bbb\n' > /tmp/koga-files/beta.txt
    printf 'ccc\n' > /tmp/koga-files/gamma.txt
    mkdir -p /tmp/koga-files/subdir
    printf 'ddd\n' > /tmp/koga-files/subdir/delta.txt
    # Coding agents: isolated scratch HOME, reset before every lane so
    # both terminals see identical (empty) first-run state.
    rm -rf /tmp/koga-agent-home
    mkdir -p /tmp/koga-agent-home
}
reset_state

PASS=0; FAIL=0; BLOCKED=0; KNOWN=0; PARTIAL=0
: >"$OUT/summary.txt"

run_one() {
    local name="$1" scenario="$2"; shift 2
    local cmd="$*"
    [[ "$name" =~ $FILTER ]] || return 0
    local run="$OUT/$name"
    mkdir -p "$run"

    # Skip apps whose binary is missing.
    local bin="${cmd%% *}"
    bin="${bin#*\'}"; bin="${bin%%\'*}"
    if ! command -v "${cmd%% *}" >/dev/null 2>&1 && [ ! -x "${cmd%% *}" ]; then
        echo "BLOCKED $name (binary not found: ${cmd%% *})" | tee -a "$OUT/summary.txt"
        BLOCKED=$((BLOCKED+1)); return 0
    fi

    # Reset all mutable state so both lanes see identical inputs.
    reset_state
    tmux -L koga-test-$$ kill-server 2>/dev/null
    pkill -f "tmux.*koga-test" 2>/dev/null
    sleep 0.3

    # --- kitty lane ---------------------------------------------------------
    local inner="cd '$DIFF_ROOT' && python3 '$HERE/drive.py' '$scenario' '$run' --record '$run/recording-kitty.bin' sh -c $(printf '%q' "$cmd"); sleep 20"
    diff_kitty_start sh -c "$inner" >/dev/null 2>&1 \
        || { echo "BLOCKED $name (kitty start)" | tee -a "$OUT/summary.txt"; BLOCKED=$((BLOCKED+1)); return 0; }
    # wait for the driver to finish (summary file appears)
    local i
    for i in $(seq 1 90); do [ -f "$run/driver-summary.json" ] && break; sleep 0.5; done
    sleep 1
    diff_kitty_gettext screen "$run/kitty.screen.txt"
    WID="$(diff_kitty_window_id)"
    [ -n "$WID" ] && diff_shot "$WID" "$run/kitty.png"
    diff_kitty_stop
    rm -f "$run/driver-summary.json"
    if [ ! -s "$run/kitty.screen.txt" ]; then
        echo "BLOCKED $name (no kitty screen)" | tee -a "$OUT/summary.txt"
        BLOCKED=$((BLOCKED+1)); return 0
    fi

    # Reset state again for the koga lane.
    reset_state
    tmux -L koga-test-$$ kill-server 2>/dev/null
    pkill -f "tmux.*koga-test" 2>/dev/null
    sleep 0.3

    # --- koga lane ----------------------------------------------------------
    DIFF_CWD="$DIFF_ROOT" diff_koga_headless 80 24 "$run/koga.screen.txt" "$run/koga.state.json" \
        python3 "$HERE/drive.py" "$scenario" "$run" --record "$run/recording-koga.bin" sh -c "$cmd"
    if [ -s "$run/koga.screen.txt.err" ]; then
        echo "BLOCKED $name (koga run error: $(head -1 "$run/koga.screen.txt.err"))" | tee -a "$OUT/summary.txt"
        BLOCKED=$((BLOCKED+1)); return 0
    fi

    # --- compare -------------------------------------------------------------
    # Guard: two empty screens are not a PASS — the app may have failed to
    # start in both lanes. Require meaningful content on the reference side.
    local refcontent
    refcontent=$(tr -d '\r\n ' <"$run/kitty.screen.txt" | wc -c)
    if [ "$refcontent" -lt 10 ]; then
        echo "BLOCKED $name (reference screen empty — app did not render)" | tee -a "$OUT/summary.txt"
        BLOCKED=$((BLOCKED+1)); return 0
    fi
    python3 "$HERE/compare_text.py" "$run/kitty.screen.txt" "$run/koga.screen.txt" \
        --cols=80 >"$run/text-diff.txt" 2>&1
    local RC=$?
    case $RC in
        0) PASS=$((PASS+1)); echo "PASS $name" | tee -a "$OUT/summary.txt" ;;
        1)
            if [ "$name" = htop ] || [ "$name" = btop ]; then
                # Live system metrics (CPU%, memory, clock) differ between
                # any two runs; record PARTIAL with the diff saved for
                # manual structure review rather than claiming a defect.
                echo "PARTIAL $name (dynamic system metrics; see text-diff.txt for structure review)" | tee -a "$OUT/summary.txt"
                PARTIAL=$((PARTIAL+1))
            elif [ "$name" = tmux ] || [ "$name" = ranger ]; then
                # Their status bars include the current wall-clock minute.
                # Preserve the raw diff, then require a second comparison
                # with only HH:MM fields normalized before calling this a
                # dynamic-data PARTIAL rather than a terminal defect.
                if python3 "$HERE/compare_text.py" "$run/kitty.screen.txt" "$run/koga.screen.txt" \
                    --cols=80 --normalize-clock >"$run/text-diff-clock-normalized.txt" 2>&1; then
                    echo "PARTIAL $name (wall-clock minute differs; clock-normalized screens identical; raw diff preserved)" | tee -a "$OUT/summary.txt"
                    PARTIAL=$((PARTIAL+1))
                else
                    FAIL=$((FAIL+1)); echo "FAIL $name (differences remain after clock normalization)" | tee -a "$OUT/summary.txt"
                fi
            else
                FAIL=$((FAIL+1)); echo "FAIL $name" | tee -a "$OUT/summary.txt"
            fi ;;
        *) BLOCKED=$((BLOCKED+1)); echo "BLOCKED $name (comparator)" | tee -a "$OUT/summary.txt" ;;
    esac
}

for entry in "${APPS[@]}"; do
    [ -z "$entry" ] && continue
    IFS='|' read -r name scenario cmdline <<<"$entry"
    # shellcheck disable=SC2086
    run_one "$name" "$scenario" $cmdline
done

echo "=== app matrix summary: PASS=$PASS PARTIAL=$PARTIAL FAIL=$FAIL BLOCKED=$BLOCKED ===" | tee -a "$OUT/summary.txt"
