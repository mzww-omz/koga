#!/bin/bash
set -eu
umask 077
log=$(mktemp -t koga-input)
echo "Trace: $log"
# Exercise canonical erase plus ECHOE with a disposable child.
KOGA_TRACE_INPUT=1 "${1:-target/release/koga}" --execute /bin/sh -c 'stty sane erase "^?" echoe; printf "\033[2J\033[H"; read -r line; printf "\r\nresult=<%s>\r\n" "$line"; sleep 1' 2>"$log"
cat "$log"
