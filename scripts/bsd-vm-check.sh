#!/bin/sh
# Reproducible BSD verification procedure (Phase N.4 / Section 18).
#
# GitHub Actions has no BSD runners. This script builds a QEMU VM for
# FreeBSD, OpenBSD, or NetBSD, then builds and smoke-tests koga inside
# it. STATUS: provided but NOT executed in the initial development
# session — run it on a machine with QEMU and record results in
# docs/PLATFORM_SUPPORT.md before claiming any BSD support.
#
# Usage:  sh scripts/bsd-vm-check.sh [freebsd|openbsd|netbsd]

set -eu
BSD="${1:-freebsd}"
WORKDIR="${WORKDIR:-$PWD/.bsd-vm}"
mkdir -p "$WORKDIR"

case "$BSD" in
  freebsd)
    IMAGE_URL="https://download.freebsd.org/releases/VM-IMAGES/14.1-RELEASE/amd64/Latest/FreeBSD-14.1-RELEASE-amd64.raw.xz"
    IMAGE="$WORKDIR/freebsd.raw"
    ;;
  openbsd)
    IMAGE_URL="https://cdn.openbsd.org/pub/OpenBSD/7.6/amd64/install76.img"
    IMAGE="$WORKDIR/openbsd.img"
    ;;
  netbsd)
    IMAGE_URL="https://cdn.netbsd.org/pub/NetBSD/NetBSD-10.0/amd64/installation/netbsd-10.0-amd64-install.img.gz"
    IMAGE="$WORKDIR/netbsd.img"
    ;;
  *)
    echo "unknown BSD: $BSD" >&2; exit 1;;
esac

echo "== $BSD verification =="
echo "1. Download VM image (if missing): $IMAGE_URL"
[ -f "$IMAGE" ] || echo "   curl -LO $IMAGE_URL  (then decompress into $IMAGE)"

echo "2. Boot VM with SSH forward:"
cat <<EOF
   qemu-system-x86_64 -m 2G -smp 2 \\
     -drive file=$IMAGE,format=raw \\
     -netdev user,id=n0,hostfwd=tcp::2222-:22 -device e1000,netdev=n0 \\
     -nographic
EOF

echo "3. Inside the VM, install prerequisites:"
case "$BSD" in
  freebsd) echo "   pkg install -y rust cargo git";;
  openbsd) echo "   pkg_add rust git";;
  netbsd)  echo "   pkgin -y install rust git";;
esac

echo "4. Copy the source and run the verification:"
cat <<'EOF'
   scp -P 2222 -r koga user@localhost:/tmp/koga
   ssh -p 2222 user@localhost 'cd /tmp/koga && \
     cargo build --release 2>&1 | tail -5 && \
     cargo test --workspace 2>&1 | tail -15 && \
     ./target/release/koga --version && \
     ./target/release/koga --headless -e /bin/sh -c "echo BSD-PTY-OK"'
EOF

echo "5. Record the outcome in docs/PLATFORM_SUPPORT.md with one of:"
echo "   Not tested / Compiled / Unit tested / Runtime tested / GUI tested / Hardware verified"
