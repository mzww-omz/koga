#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p dist
cargo test --workspace --locked
cargo test -p koga-protocol --test fuzz --locked -- --ignored
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --release --locked -p koga-app -p koga-bench
cargo build --locked -p koga-protocol --example replay
python3 scripts/phase6-replay.py
bash scripts/audit-terminfo.sh
tic -x -o dist/terminfo terminfo/koga.ti
target/release/koga-bench
if [[ $(uname) == Darwin ]]; then
    scripts/phase6-scene.sh target/release/koga dist/check
    sips -m "/System/Library/ColorSync/Profiles/sRGB Profile.icc" dist/check.png --out dist/check-srgb.png
    cargo run -p koga-gui --example pixels -- dist/check-srgb.png dist/check-srgb.png 0
    scripts/phase6-keys.sh
fi
