#!/usr/bin/env bash
# Phase VII query-response differential: run scripts/diff/probe.py inside
# kitty and inside koga (headless), then compare the raw response bytes.
#
# Usage: query-diff.sh <name> [outdir]
#
# Note: response differences are EXPECTED where terminals legitimately
# identify themselves differently (DA1/DA2/XTVERSION/XTGETTCAP-TN). The
# diff output is triage material: each differing query must be classified
# as intentional (documented) or a defect (spec violation).
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
source "$HERE/lib.sh"

NAME="$1"
OUT="${2:-$DIFF_EVIDENCE/runs/$NAME}"
PROBE="${PROBE:-$HERE/probe.py}"
mkdir -p "$OUT"

# --- kitty -----------------------------------------------------------------
diff_kitty_start sh -c "stty raw -echo; python3 '$PROBE' '$OUT/kitty.responses.txt'; sleep 30" \
    || { echo "BLOCKED: kitty did not start" | tee "$OUT/verdict.txt"; exit 2; }
for i in $(seq 1 60); do [ -s "$OUT/kitty.responses.txt" ] && break; sleep 0.5; done
diff_kitty_stop
[ -s "$OUT/kitty.responses.txt" ] || { echo "BLOCKED: no kitty responses" | tee "$OUT/verdict.txt"; exit 2; }

# --- koga headless ----------------------------------------------------------
# Geometry must match kitty's for cursor-position responses to compare.
# Run a sizing probe first.
diff_kitty_start sh -c "stty raw -echo; stty size > '$OUT/kitty.size'; sleep 20"
for i in $(seq 1 40); do [ -s "$OUT/kitty.size" ] && break; sleep 0.25; done
read -r ROWS COLS <"$OUT/kitty.size"
diff_kitty_stop

diff_koga_headless "$COLS" "$ROWS" "$OUT/koga.screen.txt" "" \
    sh -c "stty raw -echo; python3 '$PROBE' '$OUT/koga.responses.txt'; sleep 0.5"
[ -s "$OUT/koga.responses.txt" ] || { echo "BLOCKED: no koga responses" | tee "$OUT/verdict.txt"; exit 2; }

# --- Compare -----------------------------------------------------------------
{
    echo "query | kitty | koga | class"
    while read -r q kh; do
        kg=$(grep -E "^$q " "$OUT/koga.responses.txt" | awk '{print $2}')
        if [ "$kh" = "$kg" ]; then class="identical";
        else class="DIFFERS"; fi
        printf '%s | %s | %s | %s\n' "$q" "${kh:-<none>}" "${kg:-<none>}" "$class"
    done <"$OUT/kitty.responses.txt"
} | tee "$OUT/response-diff.txt"

NDIFF=$(grep -c DIFFERS "$OUT/response-diff.txt" || true)
if [ "$NDIFF" = 0 ]; then
    echo "PASS (all query responses identical)" | tee "$OUT/verdict.txt"
else
    echo "PARTIAL ($NDIFF queries differ — classify each: intentional vs defect)" | tee "$OUT/verdict.txt"
fi
