#!/bin/bash
set -eu
umask 077
KOGA_TRACE_INPUT=1 "${1:-target/release/koga}" --smoke-test 10 --execute /bin/sh -c 'stty sane erase "^?" echoe; printf "\033[2J\033[H"; read -r line; printf "\r\nresult=<%s>\r\n" "$line"; sleep 1' 2>"${2:-dist/keys.log}" &
pid=$!
sleep 2
swift -e "import CoreGraphics; import Darwin; for code: CGKeyCode in [0,11,8,51,51,51,36] { for down in [true,false] { CGEvent(keyboardEventSource:nil,virtualKey:code,keyDown:down)?.postToPid($pid); usleep(150000) } }"
wait "$pid"
grep -F 'result=<>' "${2:-dist/keys.log}"
