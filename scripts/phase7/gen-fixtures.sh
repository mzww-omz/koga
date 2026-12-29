#!/usr/bin/env bash
# Phase VII P4: Generate Unicode comparison fixtures and run them
# through koga's headless runner. Fixtures cover all problem ranges
# from the Phase VII defect report.
#
# Usage: bash scripts/phase7/gen-fixtures.sh [output-dir]

set -euo pipefail

cd "$(dirname "$0")/../.."
OUT_DIR="${1:-compat/fixtures/phase7}"
mkdir -p "$OUT_DIR"

echo "Generating Phase VII fixtures in $OUT_DIR/"

# --- Braille: all 256 patterns (16 per line) ---
python3 -c "
chars = ''.join(chr(0x2800 + i) for i in range(256))
for i in range(0, 256, 16):
    print(chars[i:i+16])
" > "$OUT_DIR/braille-all.txt"

# --- Braille: individual dots (for position verification) ---
python3 -c "
# Each line isolates one dot bit
for bit in range(8):
    print(chr(0x2800 + (1 << bit)))
" > "$OUT_DIR/braille-dots.txt"

# --- Box drawing: all of U+2500-U+257F ---
python3 -c "
chars = ''.join(chr(0x2500 + i) for i in range(128))
for i in range(0, 128, 16):
    print(chars[i:i+16])
" > "$OUT_DIR/box-drawing-all.txt"

# --- Box drawing: connectivity test (adjacent cells) ---
python3 -c "
# Horizontal lines side by side — must connect seamlessly
print('\u2500' * 20)
print('\u2501' * 20)
# Vertical lines stacked — must connect seamlessly
for _ in range(5):
    print('\u2502')
# Box grid
print('\u250c' + '\u2500' * 18 + '\u2510')
for _ in range(3):
    print('\u2502' + ' ' * 18 + '\u2502')
print('\u2514' + '\u2500' * 18 + '\u2518')
# Double line box
print('\u2554' + '\u2550' * 18 + '\u2557')
for _ in range(3):
    print('\u2551' + ' ' * 18 + '\u2551')
print('\u255a' + '\u2550' * 18 + '\u255d')
# Rounded box
print('\u256d' + '\u2500' * 18 + '\u256e')
for _ in range(3):
    print('\u2502' + ' ' * 18 + '\u2502')
print('\u2570' + '\u2500' * 18 + '\u256f')
# Dashed lines
print('\u2504' * 20)
print('\u2508' * 20)
print('\u254c' * 20)
# Diagonals
print('\u2571\u2572\u2573' * 7)
" > "$OUT_DIR/box-connectivity.txt"

# --- Block elements: all of U+2580-U+259F ---
python3 -c "
chars = ''.join(chr(0x2580 + i) for i in range(32))
print(chars)
print()
# Tiling tests
print('\u2580' * 20)  # upper half row
print('\u2584' * 20)  # lower half row
print('\u2588' * 20)  # full block
print('\u258c' * 10 + '\u2590' * 10)  # left+right halves
# Eighth blocks
print(''.join(chr(0x2581 + i) for i in range(8)))
print(''.join(chr(0x2589 + i) for i in range(3)) + ''.join(chr(0x258d + i) for i in range(3)))
# Quadrants
print(''.join(chr(0x2596 + i) for i in range(10)))
# Shades
print('\u2591' * 20)
print('\u2592' * 20)
print('\u2593' * 20)
" > "$OUT_DIR/block-elements-all.txt"

# --- Powerline separators ---
python3 -c "
# All Powerline codepoints
print(''.join(chr(0xE0B0 + i) for i in range(16)))
print(''.join(chr(0xE0C0 + i) for i in range(9)))
print()
# Simulated powerline statusline with colored segments
# (SGR sequences for background colors)
import sys
# Segment 1: red bg, white fg
sys.stdout.write('\x1b[41m\x1b[97m file \x1b[0m')
# Separator: red bg -> green bg (E0B0 with fg=green)
sys.stdout.write('\x1b[41m\x1b[92m\ue0b0\x1b[0m')
# Segment 2: green bg
sys.stdout.write('\x1b[42m\x1b[97m branch \x1b[0m')
# Separator: green bg -> blue bg
sys.stdout.write('\x1b[42m\x1b[94m\ue0b0\x1b[0m')
# Segment 3: blue bg
sys.stdout.write('\x1b[44m\x1b[97m status \x1b[0m')
# Final separator: blue bg -> default
sys.stdout.write('\x1b[44m\x1b[39m\ue0b0\x1b[0m')
print()
" > "$OUT_DIR/powerline-all.txt"

# --- Nerd Font / PUA sample (common icons) ---
python3 -c "
# Common Nerd Font codepoints (these need a Nerd Font installed)
icons = [
    0xE0A0, 0xE0A1, 0xE0A2,  # PM branch symbols
    0xF024, 0xF015, 0xF07C,  # FA folder/home/folder-open
    0xF489, 0xF48A,          # Octicons
    0xE5FA, 0xE5FB,          # Devicons
    0xF104, 0xF105,          # FA angle left/right
    0xF00A, 0xF00B,          # FA search/plus
]
print(''.join(chr(c) for c in icons))
" > "$OUT_DIR/nerd-font-sample.txt"

# --- Mixed text: ASCII + CJK + combining + wide ---
cat > "$OUT_DIR/mixed-text.txt" << 'FIXTURE'
ASCII: The quick brown fox jumps over the lazy dog 0123456789 !@#$%^&*()
CJK: 中文日本語한국어 테스트 한국어
Combining: é é é ö ü Å ñ ç
Wide: ＡＢＣ　ＸＹＺ　　ｆｕｌｌｗｉｄｔｈ
Mixed: ABC中文DEF日本語GHI한국어JKL
Emoji: 😀 🎉 👍 🏳️‍🌈
FIXTURE

# --- True color backgrounds + adjacent regions ---
python3 -c "
import sys
# True color gradient
for r in range(0, 256, 32):
    sys.stdout.write(f'\x1b[48;2;{r};0;0m  ')
sys.stdout.write('\x1b[0m\n')
for g in range(0, 256, 32):
    sys.stdout.write(f'\x1b[48;2;0;{g};0m  ')
sys.stdout.write('\x1b[0m\n')
for b in range(0, 256, 32):
    sys.stdout.write(f'\x1b[48;2;0;0;{b}m  ')
sys.stdout.write('\x1b[0m\n')
# Adjacent contrasting regions
sys.stdout.write('\x1b[41mRED\x1b[42mGREEN\x1b[44mBLUE\x1b[43mYELLOW\x1b[0m\n')
# Powerline with true color
sys.stdout.write('\x1b[48;2;200;30;30m\x1b[38;2;255;255;255m A \x1b[38;2;30;200;30m\ue0b0\x1b[48;2;30;200;30m B \x1b[38;2;30;30;200m\ue0b0\x1b[48;2;30;30;200m C \x1b[38;2;255;255;255m\ue0b0\x1b[0m\n')
" > "$OUT_DIR/truecolor.txt"

# --- YAML metadata for each fixture ---
for f in "$OUT_DIR"/*.txt; do
    name="$(basename "$f" .txt)"
    cat > "$OUT_DIR/$name.yaml" << YAML
origin: synthetic
application: null
subsystem: rendering
spec: "Unicode code charts, Phase VII defect report"
capabilities: [unicode, rendering]
expected: "All characters render without missing glyphs; procedural ranges (Braille, box drawing, block elements, Powerline) have correct geometry"
pin: "24x80"
verification: pending
YAML
done

echo ""
echo "Fixtures generated:"
ls -la "$OUT_DIR/"
echo ""
echo "To run these through koga headless:"
echo "  koga --headless --cols 80 --rows 24 --feed $OUT_DIR/braille-all.txt --dump-state"
