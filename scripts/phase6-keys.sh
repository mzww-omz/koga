#!/bin/bash
set -eu
umask 077
KOGA_TRACE_INPUT=1 "${1:-target/release/koga}" --smoke-test 10 --execute /bin/sh -c 'stty sane erase "^?" echoe; printf "\033[2J\033[H"; read -r line; printf "\r\nresult=<%s>\r\n" "$line"; sleep 1' 2>"${2:-dist/keys.log}" &
pid=$!
sleep 2
swift -e "import CoreGraphics; import Darwin; for code: CGKeyCode in [0,11,8,51,51,51,36] { for down in [true,false] { CGEvent(keyboardEventSource:nil,virtualKey:code,keyDown:down)?.postToPid($pid); usleep(150000) } }"
wait "$pid"
python3 - "${2:-dist/keys.log}" <<'CHECK'
import re
import sys
log = open(sys.argv[1]).read()
def stream(direction):
    chunks = re.findall(r" " + direction + r" \[([^]]*)\]", log)
    return bytes.fromhex(" ".join(chunks).replace(",", ""))
assert stream("TX") == b"abc\x7f\x7f\x7f\r"
assert b"abc" + b"\x08 \x08" * 3 in stream("RX")
assert b"result=<>" in stream("RX")
print("Canonical backspace passed")
CHECK
