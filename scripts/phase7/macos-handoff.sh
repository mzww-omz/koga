#!/usr/bin/env bash
# Phase VII macOS handoff: build koga, run Unicode fixtures, print
# font resolution diagnostics, exercise procedural glyphs, and enable
# direct comparison with kitty and Ghostty.
#
# Run this on your Mac:
#   bash scripts/phase7/macos-handoff.sh
#
# What it does:
#   1. Builds koga (release) for aarch64-apple-darwin
#   2. Runs the Unicode test fixtures through koga's headless runner
#   3. Prints font resolution diagnostics for problem codepoints
#   4. Runs the full test suite (includes procedural glyph tests)
#   5. Generates comparison fixtures for kitty/Ghostty side-by-side
#
# What remains UNVERIFIED on macOS (requires visual inspection):
#   - Metal renderer pixel output (no readback path; use Cmd+Shift+4)
#   - CoreText cascade resolution (coretext.rs is compile-verified
#     only; this script exercises it but cannot assert on results
#     without a reference)
#   - Retina DPR scaling in the Metal backend
#   - Direct screenshot diff vs Ghostty (Ghostty must be installed)

set -euo pipefail

cd "$(dirname "$0")/../.."
REPO_ROOT="$(pwd)"
REPORT_DIR="docs/verification/phase-vii/macos/handoff-$(date +%Y%m%d-%H%M%S)"
mkdir -p "$REPORT_DIR"

log() { echo "[handoff] $*" | tee -a "$REPORT_DIR/log.txt"; }

log "=== koga Phase VII macOS handoff ==="
log "Date: $(date)"
log "Host: $(uname -a)"
log "Repo: $REPO_ROOT"

# --- 1. Build -----------------------------------------------------------
log ""
log "--- Step 1: Build koga (release) ---"
if cargo build --release --target aarch64-apple-darwin 2>&1 | tee -a "$REPORT_DIR/build.txt"; then
    log "BUILD: PASS"
else
    log "BUILD: FAIL — see $REPORT_DIR/build.txt"
    exit 1
fi

KOGA="$REPO_ROOT/target/aarch64-apple-darwin/release/koga"
if [ ! -x "$KOGA" ]; then
    KOGA="$REPO_TARGET/target/release/koga"
fi
if [ ! -x "$KOGA" ]; then
    log "ERROR: koga binary not found at $KOGA"
    exit 1
fi
log "Binary: $KOGA"

# --- 2. Font diagnostics ------------------------------------------------
log ""
log "--- Step 2: Font resolution diagnostics ---"
log "Configured font and system font state:"
{
    echo "=== fc-list equivalent (system fonts) ==="
    system_profiler SPFontsDataType 2>/dev/null | head -40 || true
    echo ""
    echo "=== koga font diagnostics ==="
    "$KOGA" --diagnostics 2>&1 || true
} | tee -a "$REPORT_DIR/font-diagnostics.txt"

# --- 3. Unicode fixture runs --------------------------------------------
log ""
log "--- Step 3: Unicode fixture runs (headless) ---"

# Generate fixture strings for all problem ranges.
FIXTURE_DIR="$REPORT_DIR/fixtures"
mkdir -p "$FIXTURE_DIR"

# Braille: all 256 patterns
python3 -c "
import sys
chars = ''.join(chr(0x2800 + i) for i in range(256))
# 16 per line
for i in range(0, 256, 16):
    print(chars[i:i+16])
" > "$FIXTURE_DIR/braille-all.txt"

# Box drawing: all of U+2500-U+257F
python3 -c "
chars = ''.join(chr(0x2500 + i) for i in range(128))
for i in range(0, 128, 16):
    print(chars[i:i+16])
" > "$FIXTURE_DIR/box-drawing-all.txt"

# Block elements: all of U+2580-U+259F
python3 -c "
chars = ''.join(chr(0x2580 + i) for i in range(32))
print(chars)
" > "$FIXTURE_DIR/block-elements-all.txt"

# Powerline separators
python3 -c "
chars = ''.join(chr(0xE0B0 + i) for i in range(16))
print(chars)
print(''.join(chr(0xE0C0 + i) for i in range(9)))
" > "$FIXTURE_DIR/powerline-all.txt"

# Mixed: ASCII + CJK + combining + wide
cat > "$FIXTURE_DIR/mixed.txt" << 'FIXTURE'
ASCII: The quick brown fox jumps over the lazy dog 0123456789
CJK: 中文日本語한국어 테스트
Combining: éêë öü Å
Wide: ＡＢＣ　ＸＹＺ　　fullwidth
Mixed: ABC中文DEF日本語GHI
Braille sample: ⠁⠂⠄⠈⠐⠠⠀⠃⠋⠛⠟⠿⡿⣿
Box sample: ┌─┐│─│└─┘├─┤┬─┴─┼══║╔╗╚╝
Block sample: ▀▄█▌▐░▒▓▁▂▃▄▅▆▇
Powerline: 
FIXTURE

log "Fixtures written to $FIXTURE_DIR/"

# Run each fixture through koga's headless runner and capture output.
for fixture in "$FIXTURE_DIR"/*.txt; do
    name="$(basename "$fixture" .txt)"
    log "  Running fixture: $name"
    "$KOGA" --headless --cols 80 --rows 24 --feed "$fixture" \
        --dump-state > "$REPORT_DIR/fixture-$name-state.txt" 2>&1 || {
        log "  WARNING: fixture $name failed (may need GUI for rendering)"
    }
done

# --- 4. Test suite -------------------------------------------------------
log ""
log "--- Step 4: Full test suite ---"
if cargo test --target aarch64-apple-darwin --workspace 2>&1 | tee -a "$REPORT_DIR/tests.txt"; then
    log "TESTS: PASS"
else
    log "TESTS: FAIL — see $REPORT_DIR/tests.txt"
fi

# --- 5. Procedural glyph verification ------------------------------------
log ""
log "--- Step 5: Procedural glyph unit tests (targeted) ---"
cargo test --target aarch64-apple-darwin -p koga-render --lib -- \
    procedural braille powerline pixel 2>&1 | tee -a "$REPORT_DIR/procedural-tests.txt"
log "Procedural tests complete."

# --- 6. Comparison instructions ------------------------------------------
log ""
log "--- Step 6: Manual comparison with kitty and Ghostty ---"
cat << 'EOF' | tee -a "$REPORT_DIR/comparison-instructions.txt"

=== MANUAL ACCEPTANCE CHECKLIST ===

Run each of these in koga, kitty, and Ghostty side by side.
Use the SAME font (UDEV Gothic 35NF, 13pt) in all three.

1. Braille patterns:
   cat docs/verification/phase-vii/macos/handoff-*/fixtures/braille-all.txt
   → All 256 patterns visible, dots evenly spaced, no missing glyphs.
   → Compare dot positions between koga and Ghostty.

2. Box drawing:
   cat .../fixtures/box-drawing-all.txt
   → All lines connect seamlessly across cell boundaries.
   → No gaps at corners, tees, crosses.
   → Dashed lines have consistent dash patterns.
   → Rounded corners (╭╮╯╰) look smooth.

3. Block elements:
   cat .../fixtures/block-elements-all.txt
   → Full block (█) covers entire cell with no gaps.
   → Half blocks (▀▄▌▐) tile exactly.
   → Shades (░▒▓) have correct density (25%/50%/75%).

4. Powerline:
   cat .../fixtures/powerline-all.txt
   → Triangles () connect seamlessly to adjacent backgrounds.
   → Chevrons () are thin and crisp.

5. Mixed text:
   cat .../fixtures/mixed.txt
   → ASCII, CJK, combining chars, wide chars all render correctly.
   → No missing glyphs (tofu boxes).

6. Real-world TUI apps (if installed):
   - vim/neovim: status lines, popup menus, syntax highlighting
   - btop/htop: Braille graphs, box drawing borders
   - lazygit: border characters, panel separators
   - fzf: preview window borders, pointer glyphs
   - tmux: status line with Powerline separators

7. Mistral Vibe startup logo:
   → Run `vibe` in koga. Logo should render without missing glyphs.

=== KNOWN UNVERIFIED ITEMS (require macOS hardware) ===

- Metal renderer pixel output: koga's Metal backend has no screenshot
  readback. Use Cmd+Shift+4 for visual comparison.
- CoreText cascade: coretext.rs is compile-verified only. The handoff
  script exercises it but cannot assert correctness without a reference
  implementation running on the same machine.
- Retina DPR: fractional scaling (1.25x, 1.5x) in Metal backend.
- Ghostty comparison: requires Ghostty.app installed.

EOF

log ""
log "=== Handoff complete ==="
log "Report directory: $REPORT_DIR"
log ""
log "Next steps:"
log "  1. Review $REPORT_DIR/log.txt for build/test results"
log "  2. Follow $REPORT_DIR/comparison-instructions.txt"
log "  3. Report any visual differences vs kitty/Ghostty"
