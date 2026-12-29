"""Check actual prompt pixels on a Retina Mac with ImageMagick and Screen Recording access."""
import os
from pathlib import Path
import subprocess
import tempfile
import time


def check_prompt():
    binary = Path(__file__).resolve().parents[1] / "target/release/koga"
    env = dict(os.environ, PS1="test> ", HISTFILE="/dev/null", KOGA_TRACE_INPUT="0")
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "window.png"
        process = subprocess.Popen([binary, "--execute", "/bin/zsh", "-f"], env=env)
        try:
            time.sleep(0.6)
            query = f"""import CoreGraphics
for window in CGWindowListCopyWindowInfo(.optionOnScreenOnly, 0) as! [[String:Any]] {{
    if window["kCGWindowOwnerPID"] as! Int == {process.pid} {{
        print(window["kCGWindowNumber"]!)
    }}
}}"""
            window = subprocess.check_output(["swift", "-e", query], text=True).strip()
            subprocess.run(["screencapture", "-x", "-l", window, path], check=True)
            # Trim the translucent shadow. Default Retina geometry has a
            # 64px title bar, 8px padding and five 20px prompt cells.
            bounds = subprocess.check_output([
                "magick", path, "-alpha", "extract", "-threshold", "99%", "-trim",
                "-format", "%X %Y", "info:"
            ]).split()
            x, y = map(int, bounds)
            for cell in range(5):
                crop = f"20x35+{x + 8 + cell * 20}+{y + 72}"
                peak = float(subprocess.check_output([
                    "magick", path, "-crop", crop, "-format", "%[fx:maxima]", "info:"
                ]))
                if peak < 0.4:
                    raise SystemExit(f"Blank prompt cell {cell}")
        finally:
            process.terminate()
            process.wait()


if __name__ == "__main__":
    check_prompt()
