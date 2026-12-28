#!/usr/bin/env bash
# macOS native verification runner — Koga Phase VII (section 11).
#
# Run this ON an Apple Silicon Mac:
#     bash scripts/macos/verify-macos.sh [report-path]
#
# It builds koga, then executes the macOS-specific compatibility checks
# and writes a report with explicit status categories:
#   PASS              — verified on this machine by this script
#   FAIL              — confirmed defect on this machine
#   PENDING-HARDWARE  — requires physical hardware interaction (JIS
#                       layout keys, real Japanese IME) and was NOT
#                       verified by this script
#   BLOCKED           — environment/dependency unavailable
#
# IMPORTANT (mission section 11): synthetic key events do NOT verify
# physical JIS layout or real IME behavior. Checks that inject synthetic
# events are labeled SYNTHETIC and never counted as hardware verification.
#
# Sensitive-data warning: the diagnostic log may contain raw PTY data
# (passwords, keys, private messages). Review before sharing; never
# upload automatically.
set -uo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
REPORT="${1:-$ROOT/docs/verification/phase-vii/macos-report-$(date +%Y%m%d-%H%M%S).md}"
KOGA="$ROOT/target/release/koga"
DIAG_LOG="$(dirname "$REPORT")/macos-diag-$(date +%Y%m%d-%H%M%S).log"
mkdir -p "$(dirname "$REPORT")"

PASS=0; FAIL=0; PENDING=0; BLOCKED=0
: >"$REPORT"

emit() { echo "$@" | tee -a "$REPORT"; }
check() { # check <status> <name> <detail>
    local status="$1" name="$2" detail="$3"
    case "$status" in
        PASS) PASS=$((PASS+1));;
        FAIL) FAIL=$((FAIL+1));;
        PENDING-HARDWARE) PENDING=$((PENDING+1));;
        BLOCKED) BLOCKED=$((BLOCKED+1));;
    esac
    emit "| $status | $name | $detail |"
}

emit "# Koga macOS verification report"
emit ""
emit "Date: $(date)"
emit "Host: $(uname -a)"
emit "Model: $(sysctl -n hw.model 2>/dev/null || echo unknown)"
emit "Chip: $(sysctl -n machdep.cpu.brand_string 2>/dev/null || echo unknown)"
emit "macOS: $(sw_vers -productVersion 2>/dev/null || echo unknown)"
emit "Report: $REPORT"
emit "Diagnostic log: $DIAG_LOG"
emit ""
emit "WARNING: $DIAG_LOG may contain raw PTY data (passwords, API keys,"
emit "private messages). Review it locally before sharing; nothing is"
emit "uploaded automatically."
emit ""
emit "| Status | Check | Detail |"
emit "|--------|-------|--------|"

# --- A. build ---------------------------------------------------------------
emit ""
emit "## A. Build and environment"
if [ ! -x "$KOGA" ] || [ "$ROOT/Cargo.toml" -nt "$KOGA" ]; then
    ( cd "$ROOT" && cargo build --release ) >>"$REPORT.build.log" 2>&1 \
        && check PASS "cargo build --release" "built $KOGA" \
        || check FAIL "cargo build --release" "see $REPORT.build.log"
else
    check PASS "cargo build --release" "up to date"
fi
if [ "$(uname -s)" != "Darwin" ]; then
    check BLOCKED "macOS host" "this script must run on macOS (Darwin); got $(uname -s)"
    emit ""
    emit "## Summary: PASS=$PASS FAIL=$FAIL PENDING-HARDWARE=$PENDING BLOCKED=$BLOCKED"
    emit "Run this script on an Apple Silicon Mac to complete verification."
    exit 2
fi
check PASS "macOS host" "$(sw_vers -productVersion) on $(uname -m)"

# --- B. renderer ------------------------------------------------------------
emit ""
emit "## B. Metal renderer"
if system_profiler SPDisplaysDataType 2>/dev/null | grep -qi metal; then
    check PASS "Metal available" "system_profiler reports Metal support"
else
    check BLOCKED "Metal available" "system_profiler did not report Metal"
fi
# Launch the GUI briefly with diagnostics and inspect the renderer line.
rm -f "$DIAG_LOG"
KOGA_DIAG=1 KOGA_DIAG_LOG="$DIAG_LOG" "$KOGA" --diag-log "$DIAG_LOG" \
    --smoke-test 4 >/dev/null 2>&1 &
GUI_PID=$!
sleep 6
kill $GUI_PID 2>/dev/null; wait $GUI_PID 2>/dev/null
if [ -f "$DIAG_LOG" ] && grep -qi "metal" "$DIAG_LOG"; then
    check PASS "GUI uses Metal backend" "$(grep -i metal "$DIAG_LOG" | head -1)"
elif [ -f "$DIAG_LOG" ]; then
    check FAIL "GUI uses Metal backend" "no Metal line in diagnostic log: $(head -3 "$DIAG_LOG")"
else
    check BLOCKED "GUI uses Metal backend" "no diagnostic log produced (window server unavailable?)"
fi

# --- C. Retina scaling -------------------------------------------------------
emit ""
emit "## C. Retina scaling"
SCALE=$(osascript -e 'tell application "System Events" to get properties of desktop 1' 2>/dev/null | grep -o "scale factor: [0-9.]*" | head -1 || true)
if [ -n "$SCALE" ]; then
    check PASS "display scale detected" "$SCALE (verify koga diag log scale= matches)"
else
    check PENDING-HARDWARE "Retina scale factor" "run on a Retina Mac and confirm koga diag 'scale=2' and crisp glyphs"
fi
if [ -f "$DIAG_LOG" ] && grep -q "scale=2" "$DIAG_LOG"; then
    check PASS "koga scale_factor=2" "diagnostic log reports scale=2"
elif [ -f "$DIAG_LOG" ]; then
    check PENDING-HARDWARE "koga scale_factor=2" "log shows $(grep -o 'scale=[0-9.]*' "$DIAG_LOG" | head -1 || echo 'no scale line') — confirm on Retina hardware"
fi

# --- D. window resizing -------------------------------------------------------
emit ""
emit "## D. Window resizing"
check PENDING-HARDWARE "interactive window resize" \
    "manual: resize the koga window across cell boundaries; grid must reflow without artifacts (see docs/verification/phase-vii/macos-checklist.md)"

# --- E. clipboard --------------------------------------------------------------
emit ""
emit "## E. Clipboard"
TESTSTR="koga-clipboard-test-$$"
if printf '%s' "$TESTSTR" | pbcopy 2>/dev/null && [ "$(pbpaste 2>/dev/null)" = "$TESTSTR" ]; then
    check PASS "pbcopy/pbpaste roundtrip" "system clipboard operational"
else
    check BLOCKED "pbcopy/pbpaste roundtrip" "system clipboard unavailable"
fi
check PENDING-HARDWARE "koga OSC-52 / Cmd-C clipboard integration" \
    "manual: select text in koga, Cmd-C, pbpaste must match; and printf '\\e]52;c;%s\\a' \"\$(printf test | base64)\" inside koga must set the clipboard (policy permitting)"

# --- F. font discovery ---------------------------------------------------------
emit ""
emit "## F. Font discovery and fallback"
if [ -d /System/Library/Fonts ] || [ -d /Library/Fonts ]; then
    check PASS "system font dirs present" "macOS font locations exist"
else
    check BLOCKED "system font dirs" "no standard font directories found"
fi
check PENDING-HARDWARE "font fallback for CJK/emoji on macOS" \
    "manual: run scripts/diff/shot_diff.sh fixtures on this Mac (koga vs kitty) and compare CJK/emoji rendering; macOS font fallback uses CoreText, not fontconfig"

# --- G. keyboard ---------------------------------------------------------------
emit ""
emit "## G. Keyboard input"
check PENDING-HARDWARE "JIS layout physical keys" \
    "manual (PHYSICAL HARDWARE REQUIRED): on a JIS keyboard verify yen/backslash, ro, muhenkan/henkan, katakana/hiragana keys send correct bytes; synthetic events do NOT verify this"
check PENDING-HARDWARE "Japanese IME (real)" \
    "manual (PHYSICAL HARDWARE REQUIRED): type Japanese with a real IME (e.g. macOS Japanese IM); verify preedit inline display, commit, and cursor positioning; synthetic events do NOT verify this"
check PENDING-HARDWARE "Backspace/Delete distinction" \
    "manual: verify Backspace sends 0x7f and Delete (fn+Backspace) sends the delete sequence in both normal and application cursor modes"
check PENDING-HARDWARE "modifier keys" \
    "manual: verify Cmd/Ctrl/Option/Shift combinations, especially Cmd-C/Cmd-V not leaking to the PTY"
check PENDING-HARDWARE "native focus events" \
    "manual: focus/unfocus koga; focus reporting mode apps (vim, tmux) must receive focus in/out events"

# --- H. core checks (run anywhere, included for completeness) -------------------
emit ""
emit "## H. Core protocol checks (headless, hardware-independent)"
if [ -x "$KOGA" ]; then
    if "$KOGA" --headless --cols 80 --rows 24 -e sh -c 'printf "hello\n"' 2>/dev/null | grep -q hello; then
        check PASS "headless core run" "parser+grid operational"
    else
        check FAIL "headless core run" "headless mode failed"
    fi
    if [ -f "$ROOT/scripts/diff/run_corpus.sh" ]; then
        if bash "$ROOT/scripts/diff/run_corpus.sh" "$ROOT/compat" /tmp/koga-macos-corpus >/dev/null 2>&1; then
            check PASS "compatibility corpus" "see /tmp/koga-macos-corpus/summary.txt"
        else
            check FAIL "compatibility corpus" "corpus failures — see /tmp/koga-macos-corpus/summary.txt"
        fi
    fi
fi

# --- summary --------------------------------------------------------------------
emit ""
emit "## Summary"
emit "PASS=$PASS FAIL=$FAIL PENDING-HARDWARE=$PENDING BLOCKED=$BLOCKED"
emit ""
emit "Checks marked PENDING-HARDWARE require physical interaction on this"
emit "Mac; complete docs/verification/phase-vii/macos-checklist.md and"
emit "attach the results before claiming macOS verification."
emit ""
emit "Report written to: $REPORT"
