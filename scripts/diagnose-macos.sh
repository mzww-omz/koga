#!/usr/bin/env bash
# Collect koga startup diagnostics on macOS.
#
# Builds koga (release), runs it in the foreground with KOGA_DIAG=1 for a
# few seconds, and prints everything needed to diagnose a first-launch
# problem: OS version, chip, GPU, Metal device, layer configuration,
# font metrics, PTY spawn, and the first presented frame.
#
# Usage:
#   scripts/diagnose-macos.sh [seconds]   # default 6 seconds
#
# The diagnostic output goes to stderr of the koga process; this script
# captures it to a log file and prints it. Nothing is uploaded anywhere.
set -euo pipefail

cd "$(dirname "$0")/.."

SECONDS_TO_RUN="${1:-6}"
LOG="$(pwd)/koga-diag-$(date +%Y%m%d-%H%M%S).log"

echo "== system =="
sw_vers
echo "chip: $(uname -m)"
echo

echo "== displays / GPU =="
system_profiler SPDisplaysDataType 2>/dev/null | sed -n '1,40p' || true
echo

echo "== building koga (release) =="
scripts/build-macos.sh --no-bundle

ARCH=$(uname -m)
case "$ARCH" in
    arm64) TARGET="aarch64-apple-darwin" ;;
    x86_64) TARGET="x86_64-apple-darwin" ;;
    *) echo "unsupported architecture: $ARCH" >&2; exit 1 ;;
esac
BIN="target/$TARGET/release/koga"

echo
echo "== running koga with KOGA_DIAG=1 for ${SECONDS_TO_RUN}s =="
echo "log: $LOG"
echo

set +e
KOGA_DIAG=1 "$BIN" --smoke-test "$SECONDS_TO_RUN" \
    --smoke-script 'printf "koga diagnostics OK\n"; sleep 2' \
    >"$LOG" 2>&1
STATUS=$?
set -e

echo "== koga exit status: $STATUS =="
echo
echo "== diagnostic log =="
cat "$LOG"
echo
echo "== quick checklist =="
for pattern in \
    "metal: device created" \
    "metal: layer pixelFormat" \
    "metal: renderer ready" \
    "metal: first drawable acquired" \
    "metal: first frame presented" \
    "pty: spawned ok" \
    "font: px="; do
    if grep -q "$pattern" "$LOG"; then
        echo "PASS  $pattern"
    else
        echo "FAIL  $pattern   <-- investigate this stage"
    fi
done
echo
echo "Full log saved at: $LOG"
echo "When reporting an issue, include this log plus the output of:"
echo "  sw_vers; uname -m; system_profiler SPDisplaysDataType"
