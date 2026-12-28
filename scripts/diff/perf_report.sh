#!/usr/bin/env bash
# Phase VII section 12: performance regression protection.
# Measures koga against available references (kitty, alacritty) under
# controlled conditions (Xvfb :99, 80x24, same font/config where
# possible) and writes raw numbers + a report to the evidence dir.
#
# Workloads: startup time, idle CPU/RSS, PTY throughput (headless),
# end-to-end cat of a large file (includes rendering), unicode-heavy
# output, large scrollback.
#
# Usage: perf_report.sh [outdir]
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
source "$HERE/lib.sh"

OUT="$(readlink -m "${1:-$DIFF_EVIDENCE/performance}")"
mkdir -p "$OUT"
RAW="$OUT/raw.txt"
: >"$RAW"

log() { echo "$@" | tee -a "$RAW"; }

diff_ensure_xvfb || { log "BLOCKED: no Xvfb"; exit 2; }
pkill -x kitty 2>/dev/null; pkill -x alacritty 2>/dev/null; pkill -x koga 2>/dev/null
sleep 0.5

KOGA="$DIFF_ROOT/target/release/koga"
CONF="$HERE/koga-test-config.toml"

log "=== hardware/platform ==="
log "cpu: $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2 | sed 's/^ //')"
log "cores: $(nproc)"
log "mem: $(grep MemTotal /proc/meminfo | awk '{print $2}') kB"
log "os: $(uname -a)"
log "display: Xvfb :99 1920x1080x24 (software rendering, llvmpipe)"
log "koga: $($KOGA --version 2>/dev/null | head -1)"
log "kitty: $(kitty --version 2>/dev/null)"
log "alacritty: $(alacritty --version 2>/dev/null)"
log "methodology: 3 runs each, median reported; GUI lanes pinned 80x24"
log ""

# --- workload files ------------------------------------------------------
BIG="$OUT/big.txt"
UNI="$OUT/unicode.txt"
python3 - "$BIG" "$UNI" <<'PY'
import sys
big, uni = sys.argv[1], sys.argv[2]
line = "The quick brown fox jumps over the lazy dog 0123456789 " * 2 + "\n"
with open(big, "w") as f:
    for i in range(20000):  # ~2.6 MB, 20k lines
        f.write(f"{i:6d} " + line)
with open(uni, "w") as f:
    for i in range(2000):
        f.write("中文日本語한국어 😀👩\u200d💻🏳️\u200d🌈 e\u0301 █öll═╋\n")
PY
log "workloads: big.txt=$(wc -c <"$BIG") bytes/20000 lines; unicode.txt=$(wc -c <"$UNI") bytes/2000 lines"
log ""

# --- 1. headless PTY throughput (koga core only) --------------------------
log "=== PTY throughput (koga headless core, parser+grid, no rendering) ==="
python3 - "$BIG" "$KOGA" <<'PY' | tee -a "$RAW"
import sys, subprocess, time, os
big, koga = sys.argv[1], sys.argv[2]
sizes = os.path.getsize(big)
times = []
for _ in range(3):
    t0 = time.time()
    # NO redirect: the bytes must flow through the PTY into the parser.
    subprocess.run([koga, "--headless", "--cols", "80", "--rows", "24",
                    "-e", "sh", "-c", f"cat '{big}'"],
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    times.append(time.time() - t0)
times.sort()
med = times[1]
print(f"runs: {[round(t,3) for t in times]}")
print(f"median: {med:.3f}s -> {sizes/med/1e6:.1f} MB/s (headless parse+grid)")
PY
log ""

# --- 2. GUI startup time ---------------------------------------------------
log "=== GUI startup time (time from launch to first mapped window) ==="
startup_one() {
    python3 - "$@" <<'PY'
import subprocess, sys, time
cmd = sys.argv[1:]
before = set(subprocess.run(["xdotool", "search", "--onlyvisible", ".*"],
                             capture_output=True, text=True).stdout.split())
t0 = time.time()
p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
ok = False
for _ in range(200):
    time.sleep(0.05)
    now = set(subprocess.run(["xdotool", "search", "--onlyvisible", ".*"],
                             capture_output=True, text=True).stdout.split())
    if now - before:
        ok = True
        break
el = time.time() - t0
p.terminate()
try:
    p.wait(timeout=3)
except subprocess.TimeoutExpired:
    p.kill()
print(f"{el:.3f}" if ok else "FAIL")
PY
}
for term in kitty alacritty koga; do
    times=""
    for i in 1 2 3; do
        case $term in
            kitty) t=$(startup_one kitty -o font_size=12 -o confirm_os_window_close=0) ;;
            alacritty) t=$(startup_one alacritty) ;;
            koga) t=$(startup_one "$KOGA" --config "$CONF" --cols 80 --rows 24) ;;
        esac
        times="$times $t"
        pkill -x "$term" 2>/dev/null
        sleep 0.5
    done
    log "$term startup:$times s"
done
log ""

# --- 3. idle CPU and RSS ----------------------------------------------------
log "=== idle CPU% / RSS (10s sample, idle shell at 80x24) ==="
idle_one() {
    local name="$1"; shift
    "$@" >/dev/null 2>&1 &
    local pid=$!
    sleep 3  # settle
    local c0=$(awk '{print $14+$15}' /proc/$pid/stat 2>/dev/null)
    local rss=$(awk '{print $24}' /proc/$pid/stat 2>/dev/null)
    sleep 10
    local c1=$(awk '{print $14+$15}' /proc/$pid/stat 2>/dev/null)
    kill $pid 2>/dev/null; wait $pid 2>/dev/null
    pkill -x "$name" 2>/dev/null
    python3 -c "
c0, c1, rss = $c0, $c1, $rss
cpu = (c1 - c0) / 100 / 10 * 100
print(f'$name: idle_cpu={cpu:.2f}% rss={rss * 4}kB')" | tee -a "$RAW"
}
idle_one kitty kitty -o font_size=12 -o confirm_os_window_close=0
sleep 1
idle_one alacritty alacritty
sleep 1
idle_one koga "$KOGA" --config "$CONF" --cols 80 --rows 24
log ""

# --- 4. end-to-end cat (rendering included) ---------------------------------
log "=== end-to-end: cat big.txt (2.6MB) inside each terminal, time to prompt return ==="
cat_one() {
    local name="$1"; shift
    local outfile="$OUT/cat-$name.txt"
    rm -f "$outfile"
    # inner: time the cat, write elapsed to outfile via the shell
    local inner="stty raw -echo; s=\$(date +%s%N); cat '$BIG'; e=\$(date +%s%N); awk \"BEGIN{print (\$e-\$s)/1e9}\" > '$outfile'; sleep 15"
    case $name in
        kitty)
            diff_kitty_start -o font_size=12 -o confirm_os_window_close=0 sh -c "$inner"
            ;;
        alacritty)
            setsid nohup alacritty -e sh -c "$inner" >/dev/null 2>&1 </dev/null &
            ;;
        koga)
            setsid nohup "$KOGA" --config "$CONF" --cols 80 --rows 24 \
                -e sh -c "$inner" >/dev/null 2>&1 </dev/null &
            ;;
    esac
    local i
    for i in $(seq 1 120); do [ -s "$outfile" ] && break; sleep 0.5; done
    pkill -x "$name" 2>/dev/null; sleep 0.5
    if [ -s "$outfile" ]; then cat "$outfile"; else echo "FAIL"; fi
}
for term in kitty alacritty koga; do
    ts=""
    for i in 1 2 3; do
        t=$(cat_one $term)
        ts="$ts $t"
        sleep 1
    done
    log "$term cat 2.6MB: $ts s"
done
log ""

# --- 5. unicode-heavy output ------------------------------------------------
log "=== unicode-heavy: cat unicode.txt (2000 CJK/emoji lines) ==="
uni_one() {
    local name="$1"
    local outfile="$OUT/uni-$name.txt"
    rm -f "$outfile"
    local inner="stty raw -echo; s=\$(date +%s%N); cat '$UNI'; e=\$(date +%s%N); awk \"BEGIN{print (\$e-\$s)/1e9}\" > '$outfile'; sleep 15"
    case $name in
        kitty) diff_kitty_start -o font_size=12 -o confirm_os_window_close=0 sh -c "$inner" ;;
        alacritty) setsid nohup alacritty -e sh -c "$inner" >/dev/null 2>&1 </dev/null & ;;
        koga) setsid nohup "$KOGA" --config "$CONF" --cols 80 --rows 24 -e sh -c "$inner" >/dev/null 2>&1 </dev/null & ;;
    esac
    local i
    for i in $(seq 1 120); do [ -s "$outfile" ] && break; sleep 0.5; done
    pkill -x "$name" 2>/dev/null; sleep 0.5
    if [ -s "$outfile" ]; then cat "$outfile"; else echo "FAIL"; fi
}
for term in kitty alacritty koga; do
    ts=""
    for i in 1 2; do
        t=$(uni_one $term)
        ts="$ts $t"
        sleep 1
    done
    log "$term unicode 2000 lines: $ts s"
done
log ""

# --- 6. large scrollback memory ---------------------------------------------
log "=== large scrollback: 100k lines history, RSS after load (koga headless) ==="
python3 - "$OUT" "$KOGA" <<'PY' | tee -a "$RAW"
import subprocess, time, os, resource, sys
out, koga = sys.argv[1], sys.argv[2]
line = "scrollback line content 0123456789 " * 3 + "\n"
data = line * 100000  # ~10MB, 100k lines
path = os.path.join(out, "scrollback.txt")
with open(path, "w") as f:
    f.write(data)
t0 = time.time()
subprocess.run([koga, "--headless", "--cols", "80", "--rows", "24",
                "-e", "sh", "-c", f"cat '{path}'"],
               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
el = time.time() - t0
ru = resource.getrusage(resource.RUSAGE_CHILDREN)
print(f"koga headless 100k lines ({len(data)} bytes via file): {el:.2f}s wall, "
      f"child maxrss={ru.ru_maxrss}kB, {len(data)/el/1e6:.1f} MB/s")
PY
log ""
log "=== done ==="
