#!/usr/bin/env bash
# P0.3: Portable source delivery for macOS verification.
#
# Creates, in ./dist/:
#   koga-source-<commit>.tar.gz   source archive (no .git; small, for quick copy)
#   koga-repo-<commit>.bundle     git bundle (full history; clone-able)
#   SHA256SUMS                    checksums of both artifacts
#   COMMIT.txt                    exact commit identifier
#   TRANSFER.md                   copy + build instructions for the Mac
#
# Nothing is uploaded anywhere. Copy dist/ to the Mac via USB stick,
# scp, AirDrop, or any channel you trust.
#
# Usage: scripts/make-source-bundle.sh [output-dir]
set -euo pipefail

cd "$(dirname "$0")/.."
OUT="${1:-dist}"
COMMIT=$(git rev-parse HEAD)
SHORT=$(git rev-parse --short=12 HEAD)
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)

mkdir -p "$OUT"
ARCHIVE="$OUT/koga-source-$SHORT.tar.gz"
BUNDLE="$OUT/koga-repo-$SHORT.bundle"

echo "== commit: $COMMIT"
echo "== version: $VERSION"

# Source archive without .git and without target/ (small, fast to copy).
echo "== creating source archive (no .git, no target/)"
tar --exclude='./.git' --exclude='./target' --exclude='./dist' \
    -czf "$ARCHIVE" .

# Git bundle with full history (clone-able on the Mac).
echo "== creating git bundle (full history)"
git bundle create "$BUNDLE" --all

# Checksums.
echo "== writing checksums"
( cd "$OUT" && sha256sum "$(basename "$ARCHIVE")" "$(basename "$BUNDLE")" > SHA256SUMS )

# Exact commit identifier.
echo "$COMMIT" > "$OUT/COMMIT.txt"

# Transfer instructions.
cat > "$OUT/TRANSFER.md" <<EOF
# koga $VERSION — source transfer (commit $SHORT)

Exact commit: $COMMIT

## Option A — source archive (no git history needed)

On this machine:
  scp $ARCHIVE you@mac:~/
  # or copy via USB stick / AirDrop

On the Mac:
  tar xzf koga-source-$SHORT.tar.gz
  cd koga-source-$SHORT 2>/dev/null || cd .
  xcode-select --install        # once, if needed
  scripts/run-macos.sh          # build + launch

## Option B — git bundle (full history)

On this machine:
  scp $BUNDLE you@mac:~/

On the Mac:
  git clone koga-repo-$SHORT.bundle koga
  cd koga
  git checkout $COMMIT
  scripts/run-macos.sh

## Verify integrity

  sha256sum -c SHA256SUMS

## What to report back

- scripts/diagnose-macos.sh output (run it on the Mac)
- scripts/smoke-macos.sh result
- Any stderr output from the first launch
- Screenshot of the window (Cmd+Shift+4)

See docs/MACOS.md for details and known limitations.
EOF

echo
echo "== done. Artifacts in $OUT/:"
ls -la "$OUT"
echo
echo "SHA-256:"
cat "$OUT/SHA256SUMS"
