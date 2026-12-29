"""Run after cargo build --profile profiling --bin koga on a Retina display."""
import math
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import time
import tty

ROOT = Path(__file__).resolve().parents[1]


def workload(geometry):
    tty.setraw(0)
    time.sleep(0.8)
    size = os.get_terminal_size()
    geometry.write_text(f"{size.columns}x{size.lines}")
    row = b"vim abcdefghijklmnopqrstuvwxyz0123456789" * 2
    os.write(1, b"\033[2J\033[H\033[?25l" + (row + b"\r\n") * 23)
    for _ in range(120):
        key = os.read(0, 1)
        os.write(1, b"\r" + (b"\033[47m  \033[0m" if key == b"v" else b"  "))


def measure(command, probe, geometry):
    geometry.unlink(missing_ok=True)
    process = subprocess.Popen(
        [*command, sys.executable, __file__, "--workload", geometry],
        env=dict(os.environ, KOGA_PROFILE="1", KOGA_TRACE_INPUT="0"),
        stderr=subprocess.DEVNULL,
    )
    try:
        time.sleep(2)
        if geometry.read_text() != "80x24":
            raise RuntimeError("Unexpected grid geometry")
        rows = subprocess.check_output([probe, str(process.pid)], text=True).splitlines()
        if len(rows) != 64:
            raise RuntimeError("Incomplete input sequence")
        times = []
        for seq, row in enumerate(rows, 1):
            index, value, width, height = row.split()
            if int(index) != seq or (width, height) != ("1632", "1008"):
                raise RuntimeError("Unexpected frame dimensions or sequence")
            if value != "missing":
                times.append(float(value))
        times.sort()
        if not times:
            raise RuntimeError("No visible marker transitions")
        print("observed", len(times), "missing", 64 - len(times), "ms p50 p95 p99 max",
              *(round(times[math.ceil(len(times)*q)-1], 2) for q in (0.5, 0.95, 0.99, 1)))
        return statistics.median(times)
    finally:
        process.terminate()
        process.wait()


def main():
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)
        probe = directory / "pixels"
        subprocess.run(["clang", "-mmacosx-version-min=14.0", "-Wno-deprecated-declarations",
                        "-fobjc-arc", "-framework", "Foundation", "-framework", "CoreGraphics",
                        "-framework", "QuartzCore", ROOT / "scripts/macos-pixels.m",
                        "-o", probe], check=True)
        config = directory / "koga.toml"
        config.write_text('[font]\nfamily="Menlo"\nsize=12\n[window]\npadding=[8,8]\n')
        commands = {
            "koga": [ROOT / "target/profiling/koga", "--config", config, "--execute"],
            "Ghostty": ["/Applications/Ghostty.app/Contents/MacOS/ghostty",
                        "--config-default-files=false", "--window-save-state=never",
                        "--shell-integration=none", "--window-width=80", "--window-height=24",
                        "--font-family=Menlo", "--font-size=16", "--background=000000",
                        "--foreground=e5e5e5", "--window-padding-x=4", "--window-padding-y=4",
                        "--adjust-cell-width=1", "--adjust-cell-height=1", "-e"],
        }
        results = {key: [] for key in commands}
        for key in ("koga", "Ghostty", "Ghostty", "koga", "koga", "Ghostty"):
            print(key, end=" ", flush=True)
            results[key].append(measure(commands[key], probe, directory / "size"))
        for key, medians in results.items():
            print(key, "run median standard deviation ms", round(statistics.stdev(medians), 2))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--workload"]:
        workload(Path(sys.argv[2]))
    else:
        main()
