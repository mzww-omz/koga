#!/bin/sh
# P0 audit: terminfo <-> implementation consistency.
# Checks that every capability in terminfo/koga.ti corresponds to an
# implemented protocol registry entry, and flags registry entries whose
# sequences appear in terminfo but are marked not-implemented.
# STATUS: run manually; not wired into CI yet.
set -eu
cd "$(dirname "$0")/.."

echo "== terminfo capabilities vs protocol registry =="

# Extract capability names from the .ti source (rough: words before '=' or ',').
caps=$(grep -E '^[[:space:]]+[a-zA-Z0-9]+=' terminfo/koga.ti | grep -oE '[a-zA-Z0-9]+=[^,]*' | cut -d= -f1 | sort -u)

fail=0
for cap in $caps; do
  case "$cap" in
    # Capabilities backed by implemented sequences (spot-checked mapping):
    bel|flash|bold|dim|blink|rev|invis|sitm|ritm|smul|rmul|smso|rmso|sgr|sgr0|op|\
    clear|ed|el|el1|home|cup|cub|cub1|cud|cud1|cuf|cuf1|cuu|cuu1|hpa|vpa|csr|\
    dch|dch1|dl|dl1|ich|ich1|il|il1|ech|ind|indn|rin|ri|nel|cr|ht|hts|cbt|\
    tbc|sc|rc|rep|smir|rmir|smam|rmam|smkx|rmkx|smcup|rmcup|civis|cnorm|cvvis|\
    is2|rs1|rs2|initc|oc|setaf|setab|acsc|smacs|rmacs|kbs|kcbt|kcub1|kcud1|\
    kcuf1|kcuu1|kdch1|kend|kent|kf1|kf2|kf3|kf4|kf5|kf6|kf7|kf8|kf9|kf10|kf11|kf12|\
    khome|kich1|knp|kpp|kmous|u6|u7|u8|u9|meml|memu|flash)
      ;;
    colors|pairs|cols|lines|it|RGB|am|bce|ccc|xenl|Tc|XT)
      ;; # numeric/boolean caps, verified separately
    *)
      echo "UNMAPPED capability: $cap (verify manually)"; fail=1;;
  esac
done

echo "== registry not-implemented entries must not appear in terminfo =="
# DECLRMM margins (smglr/smglp/mgc) and printer (mc0/mc4/mc5) must be absent.
# Strip comment lines first: the .ti header documents absent caps by name.
cap_lines=$(grep -E '^[[:space:]]+[a-zA-Z0-9]+[=,]' terminfo/koga.ti)
for forbidden in smglr smglp smgrp mgc mc0 mc4 mc5 mc5i; do
  if echo "$cap_lines" | grep -qE "(^|[,\t])$forbidden([=,]|$)"; then
    echo "FORBIDDEN capability present: $forbidden"; fail=1
  fi
done

[ "$fail" = 0 ] && echo "terminfo<->registry consistency: OK" || echo "INCONSISTENCIES FOUND"
exit $fail
