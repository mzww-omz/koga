#!/usr/bin/env bash
# Build koga.app for macOS (Apple Silicon or Intel).
#
# Usage:
#   scripts/build-macos.sh              # release build + .app bundle + ad-hoc sign
#   scripts/build-macos.sh --debug      # debug build
#   scripts/build-macos.sh --no-bundle # binary only, no .app
#
# Requirements: Xcode Command Line Tools (`xcode-select --install`).
# The script detects the host architecture automatically.
set -euo pipefail

cd "$(dirname "$0")/.."

PROFILE="--release"
BUNDLE=1
for arg in "$@"; do
    case "$arg" in
        --debug) PROFILE="" ;;
        --no-bundle) BUNDLE=0 ;;
        *) echo "unknown argument: $arg" >&2; exit 2 ;;
    esac
done

ARCH=$(uname -m)
case "$ARCH" in
    arm64) TARGET="aarch64-apple-darwin" ;;
    x86_64) TARGET="x86_64-apple-darwin" ;;
    *) echo "unsupported architecture: $ARCH" >&2; exit 1 ;;
esac

echo "== building koga for $TARGET ($PROFILE)"
# shellcheck disable=SC2086
cargo build $PROFILE --target "$TARGET" -p koga-app

if [ "$PROFILE" = "--release" ]; then
    BIN="target/$TARGET/release/koga"
else
    BIN="target/$TARGET/debug/koga"
fi

if [ "$BUNDLE" = "0" ]; then
    echo "== built: $BIN"
    exit 0
fi

APP="target/$TARGET/koga.app"
echo "== creating $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

cp "$BIN" "$APP/Contents/MacOS/koga"
cp packaging/macos/Info.plist "$APP/Contents/Info.plist"

# Icon is optional: drop an icns at packaging/macos/koga.icns to include it.
if [ -f packaging/macos/koga.icns ]; then
    cp packaging/macos/koga.icns "$APP/Contents/Resources/koga.icns"
fi

# Ad-hoc code signature: required for the binary to run on Apple Silicon
# macOS. No Apple Developer account needed for local use.
echo "== ad-hoc codesign"
codesign --force --deep --sign - "$APP" 2>/dev/null \
    || codesign --force --sign - "$APP/Contents/MacOS/koga"

echo
echo "== done. Run with:"
echo "    open $APP"
echo "or directly:"
echo "    $APP/Contents/MacOS/koga"
echo
echo "NOTE: first GUI run on real hardware — please report issues."
echo "See docs/MACOS.md for configuration and known limitations."
