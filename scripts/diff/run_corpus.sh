#!/usr/bin/env bash
# Phase VII corpus runner: replay every compat/fixtures/*.bin through
# both kitty (reference) and koga, compare semantic screen text, and
# aggregate a report. Fixtures with 'pin: "ROWSxCOLS"' metadata are
# replayed at pinned geometry; 'tab_decode' metadata selects the tab
# model for kitty's tab-cell serialization.
#
# Usage: run_corpus.sh [corpus-dir] [outdir] [filter-regex]
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
source "$HERE/lib.sh"

CORPUS="$(readlink -f "${1:-$DIFF_ROOT/compat}")"
OUT="$(readlink -f "${2:-$DIFF_EVIDENCE/corpus-runs}")"
FILTER="${3:-.}"
mkdir -p "$OUT"

PASS=0; FAIL=0; BLOCKED=0; KNOWN=0
: >"$OUT/summary.txt"

for bin in "$CORPUS"/fixtures/*.bin; do
    name="$(basename "$bin" .bin)"
    [[ "$name" =~ $FILTER ]] || continue
    meta="$CORPUS/fixtures/$name.yaml"
    run="$OUT/$name"
    mkdir -p "$run"

    PIN=""
    if [ -f "$meta" ]; then
        P=$(grep -o 'pin: "[^"]*"' "$meta" | head -1 | cut -d'"' -f2)
        [ -n "$P" ] && PIN="--pin $P"
    fi

    # shellcheck disable=SC2086
    "$HERE/replay.sh" "$bin" "$name" "$run" $PIN >/dev/null 2>&1
    RC=$?

    # Fixtures with arbitration metadata document a verified reference
    # disagreement where koga intentionally follows the other reference
    # (or the spec). A text diff there is a KNOWN-DIFF, not a defect.
    ARB=0
    [ -f "$meta" ] && grep -q '^arbitration:' "$meta" && ARB=1

    case $RC in
        0) PASS=$((PASS+1)); echo "PASS $name" | tee -a "$OUT/summary.txt"
           [ -f "$meta" ] && sed -i 's/^verification: .*/verification: "PASS"/' "$meta" ;;
        1)
           if [ "$ARB" = 1 ]; then
               KNOWN=$((KNOWN+1)); echo "KNOWN-DIFF $name (arbitrated: koga follows xterm/spec)" | tee -a "$OUT/summary.txt"
               [ -f "$meta" ] && sed -i 's/^verification: .*/verification: "PASS (arbitrated known-diff vs kitty)"/' "$meta"
           else
               FAIL=$((FAIL+1)); echo "FAIL $name" | tee -a "$OUT/summary.txt"
               [ -f "$meta" ] && sed -i 's/^verification: .*/verification: "FAIL"/' "$meta"
           fi ;;
        *) BLOCKED=$((BLOCKED+1)); echo "BLOCKED $name" | tee -a "$OUT/summary.txt"
           [ -f "$meta" ] && sed -i 's/^verification: .*/verification: "BLOCKED"/' "$meta" ;;
    esac
done

echo "=== corpus summary: PASS=$PASS FAIL=$FAIL KNOWN-DIFF=$KNOWN BLOCKED=$BLOCKED ===" | tee -a "$OUT/summary.txt"
[ "$FAIL" = 0 ] && [ "$BLOCKED" = 0 ]
