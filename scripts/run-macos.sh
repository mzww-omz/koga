#!/usr/bin/env bash
# Build (if needed) and launch koga on macOS.
#
# Usage:
#   scripts/run-macos.sh              # build release .app and open it
#   scripts/run-macos.sh --foreground # run in the terminal (stderr visible)
#   scripts/run-macos.sh --debug      # debug build
set -euo pipefail

cd "$(dirname "$0")/.."

FOREGROUND=0
DEBUG=0
for arg in "$@"; do
    case "$arg" in
        --foreground) FOREGROUND=1 ;;
        --debug) DEBUG=1 ;;
        *) echo "unknown argument: $arg" >&2; exit 2 ;;
    esac
done

ARCH=$(uname -m)
case "$ARCH" in
    arm64) TARGET="aarch64-apple-darwin" ;;
    x86_64) TARGET="x86_64-apple-darwin" ;;
    *) echo "unsupported architecture: $ARCH" >&2; exit 1 ;;
esac

if [ "$DEBUG" = "1" ]; then
    scripts/build-macos.sh --debug
    BIN="target/$TARGET/debug/koga"
else
    scripts/build-macos.sh
    BIN="target/$TARGET/koga.app/Contents/MacOS/koga"
    APP="target/$TARGET/koga.app"
fi

if [ "$FOREGROUND" = "1" ]; then
    exec "$BIN" "$@"
else
    if [ "$DEBUG" = "1" ]; then
        exec "$BIN"
    fi
    open "$APP"
fi
