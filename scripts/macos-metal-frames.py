"""Run with python3 scripts/macos-metal-frames.py after building release koga."""
import os
import re
import statistics
import subprocess
import sys
import time
from pathlib import Path


def workload():
    row = b"vim abcdefghijklmnopqrstuvwxyz0123456789" * 2
    time.sleep(0.4)
    for i in range(160):
        os.write(1, b"\x1b[H" + (row + b"\r\n") * 23 + str(i).encode())
        time.sleep(0.035)
    time.sleep(4)


def benchmark():
    binary = Path(__file__).resolve().parents[1] / "target/release/koga"
    result = subprocess.run(
        [binary, "--smoke-test", "8", "--execute", sys.executable, __file__, "--workload"],
        env=dict(os.environ, KOGA_DIAG="1", KOGA_TRACE_INPUT="0"),
        stderr=subprocess.PIPE, text=True, check=True, timeout=20,
    )
    frames = re.findall(
        r"elapsed_us=(\d+) model_us=(\d+) submit_us=(\d+) glyphs=(\d+)", result.stderr
    )
    samples = [(int(model), int(submit)) for elapsed, model, submit, glyphs in frames
               if int(glyphs) > 1000 and int(elapsed) < 6600000]
    if len(samples) < 100:
        raise SystemExit(f"Insufficient full-screen frames: {len(samples)}")
    print(f"{len(samples)} frames for 160 updates")
    for name, values in zip(("model", "submit"), zip(*samples)):
        q = statistics.quantiles(values, n=100)
        print(name, "p50/p95/p99 µs", *(round(q[i - 1]) for i in (50, 95, 99)))


if __name__ == "__main__":
    if sys.argv[1:] == ["--workload"]:
        workload()
    else:
        benchmark()
