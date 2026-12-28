#!/bin/bash
set -eu
KOGA_DIAG=1 "$1" --smoke-test 6 --execute /bin/sh -c 'printf "\033[48;2;20;58;86m\033[2J\033[H\r\n\033[38;2;250;220;100m日本語  ┌─────┐  ████  á\r\n        └─────┘\033[999;1H\n"; sleep 8' >"$2.log" 2>&1 &
pid=$!
sleep 3
id=$(swift -e "import CoreGraphics; let windows = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as! [[String:Any]]; for w in windows where w[\"kCGWindowOwnerPID\"] as? Int == $pid && w[\"kCGWindowLayer\"] as? Int == 0 {print(w[\"kCGWindowNumber\"]!);break}")
test -n "$id"
screencapture -x -l "$id" "$2.png"
wait "$pid"
