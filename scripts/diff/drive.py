#!/usr/bin/env python3
"""Real-application driver for Phase VII differential testing.

Runs INSIDE the terminal under test (kitty window or koga headless).
Spawns a real application in a fresh PTY of fixed geometry, feeds it a
deterministic input script, optionally records all output bytes, and
exits. The outer terminal renders everything the application outputs,
so the terminal's final screen is the comparison artifact.

Usage:
    drive.py <scenario> <outdir> [--record <file>] [--max-seconds N] <command...>

The driver self-limits to --max-seconds (default 20): when the budget
expires it kills the application and exits, so the outer terminal's own
timeout is never hit.

The scenario is looked up in SCENARIOS below. Input steps are bytes sent
to the application's PTY; waits let the application redraw. The app PTY
is put in raw mode so bytes pass through unmodified.

Environment notes:
- The application inherits TERM from the outer terminal (xterm-kitty
  inside kitty, koga inside koga) — native capability negotiation.
- Geometry is fixed at 80x24 via TIOCSWINSZ on the app PTY.
"""
import fcntl
import json
import os
import pty
import select
import struct
import sys
import termios
import time

COLS = 80
ROWS = 24

# Scenario = list of steps. Each step is one of:
#   ("send", b"...")        write bytes to the app PTY
#   ("wait", seconds)       sleep
#   ("wait_for", b"pat", timeout)  wait until pattern appeared in output
#   ("record_mark", "label")       marker in the recording metadata
#   ("finish",)                   kill the app now; its last frame stays
#                                 visible on the outer terminal (alt screen
#                                 apps keep their UI instead of restoring
#                                 an empty primary screen on clean exit)
SCENARIOS = {
    "shell-basic": [
        ("wait", 1.0),
        ("send", b"echo hello-world\n"),
        ("wait", 0.6),
        ("send", b"printf '\\033[31mred\\033[0m \\033[1mbold\\033[0m\\n'\n"),
        ("wait", 0.6),
        ("send", b"printf 'unicode: h\\u00e9llo w\\u00f6rld \\u4e2d\\u6587 \\U0001F600\\n'\n"),
        ("wait", 0.6),
        ("send", b"exit\n"),
        ("wait", 0.8),
    ],
    "vim-edit": [
        ("wait", 1.5),
        ("send", b"i"),
        ("wait", 0.4),
        ("send", b"hello from vim\nsecond line\n"),
        ("wait", 0.5),
        ("send", b"\x1b"),  # Esc
        ("wait", 0.3),
        ("send", b":w\n"),
        ("wait", 0.8),
        ("finish",),
    ],
    "vim-showcase": [
        ("wait", 1.5),
        ("send", b":syntax on\n"),
        ("wait", 0.5),
        ("send", b":set number\n"),
        ("wait", 0.8),
        ("finish",),
    ],
    "nano-edit": [
        ("wait", 1.2),
        ("send", b"hello from nano\n"),
        ("wait", 0.8),
        ("finish",),
    ],
    "tmux-basic": [
        ("wait", 1.5),
        ("send", b"echo inside-tmux\n"),
        ("wait", 0.8),
        ("send", b"\x02c"),  # C-b c: new window
        ("wait", 0.8),
        ("send", b"echo second-window\n"),
        ("wait", 1.0),
        ("finish",),
    ],
    # Coding-agent TUI startup, UNAUTHENTICATED mode: empty scratch HOME,
    # type into the input box but never press Enter (no prompt is
    # submitted, no API is invoked). The startup/auth screen and input
    # handling are the comparison targets.
    "agent-startup": [
        ("wait", 4.0),
        ("send", b"hello"),
        ("wait", 1.0),
        ("finish",),
    ],
    "htop-quit": [
        ("wait", 2.0),
        ("send", b"/"),  # search prompt
        ("wait", 0.5),
        ("send", b"bash\n"),
        ("wait", 1.0),
        ("finish",),
    ],
    "btop-quit": [
        ("wait", 2.5),
        ("send", b"m"),  # cycle memory view
        ("wait", 1.0),
        ("finish",),
    ],
    "fzf-select": [
        ("wait", 1.2),
        ("send", b"two"),
        ("wait", 1.0),
        ("finish",),
    ],
    "less-scroll": [
        ("wait", 1.2),
        ("send", b" "),  # page down
        ("wait", 0.6),
        ("send", b" "),
        ("wait", 0.8),
        ("finish",),
    ],
    "man-scroll": [
        ("wait", 1.5),
        ("send", b"/"),
        ("wait", 0.4),
        ("send", b"OPTIONS\n"),
        ("wait", 0.8),
        ("finish",),
    ],
    "lazygit-quit": [
        ("wait", 2.0),
        ("send", b"\x1b"),  # dismiss first-run popup if present
        ("wait", 0.6),
        ("send", b"2"),  # files panel
        ("wait", 0.8),
        ("send", b"j"),
        ("wait", 0.8),
        ("finish",),
    ],
    "tig-quit": [
        ("wait", 2.0),
        ("send", b"j"),
        ("wait", 0.8),
        ("finish",),
    ],
    "ranger-quit": [
        ("wait", 1.5),
        ("send", b"j"),
        ("wait", 0.8),
        ("finish",),
    ],
    "nnn-quit": [
        ("wait", 1.2),
        ("send", b"j"),
        ("wait", 0.8),
        ("finish",),
    ],
    "yazi-quit": [
        ("wait", 1.8),
        ("send", b"j"),
        ("wait", 0.8),
        ("finish",),
    ],
    "python-repl": [
        ("wait", 1.2),
        ("send", b"print('hi', 1+1)\n"),
        ("wait", 0.6),
        ("send", b"'unicode: \\u4e2d\\u6587'\n"),
        ("wait", 0.6),
        ("send", b"exit()\n"),
        ("wait", 0.6),
    ],
    "node-repl": [
        ("wait", 1.2),
        ("send", b"console.log('hi', 1+1)\n"),
        ("wait", 0.6),
        ("send", b".exit\n"),
        ("wait", 0.6),
    ],
    "git-add-p": [
        ("wait_for", b"Stage this hunk", 8.0),
        ("send", b"y\n"),
        ("wait_for", b"Stage this hunk", 8.0),
        ("send", b"q\n"),
        ("wait", 0.8),
    ],
    "unicode-demo": [
        ("wait", 0.8),
        ("send", b"printf '\\u2500\\u2502\\u250c\\u2510\\u2514\\u2518 \\u2588\\u2591\\u2592\\u2593 \\u00e9\\u00e8\\u00ea \\u4e2d\\u6587\\u6d4b\\u8bd5 \\U0001F600\\U0001F3FB \\u2764\\ufe0f\\n'\n"),
        ("wait", 0.8),
        ("send", b"exit\n"),
        ("wait", 0.6),
    ],
}


def set_winsize(fd, rows, cols):
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))


def main():
    args = sys.argv[1:]
    record_path = None
    if "--record" in args:
        i = args.index("--record")
        record_path = args[i + 1]
        del args[i:i + 2]
    max_seconds = 20.0
    if "--max-seconds" in args:
        i = args.index("--max-seconds")
        max_seconds = float(args[i + 1])
        del args[i:i + 2]
    scenario_name, outdir = args[0], args[1]
    cmd = args[2:]
    if scenario_name not in SCENARIOS:
        sys.stderr.write(f"unknown scenario: {scenario_name}\n")
        sys.exit(2)
    steps = SCENARIOS[scenario_name]
    deadline = time.monotonic() + max_seconds
    os.makedirs(outdir, exist_ok=True)

    # Our own stdin is the outer terminal's PTY. Put it in raw mode (like
    # a real shell does before running a full-screen app) so query
    # responses from the outer terminal are not echoed back as text, and
    # forward those responses to the application — this makes capability
    # negotiation real end-to-end.
    stdin_attrs = None
    try:
        stdin_attrs = termios.tcgetattr(0)
        raw = termios.tcgetattr(0)
        raw[0] &= ~(termios.ICRNL | termios.INLCR | termios.IGNCR | termios.IXON)
        raw[1] &= ~termios.OPOST
        raw[3] &= ~(termios.ECHO | termios.ICANON | termios.ISIG | termios.IEXTEN)
        raw[6][termios.VMIN] = 0
        raw[6][termios.VTIME] = 0
        termios.tcsetattr(0, termios.TCSANOW, raw)
    except termios.error:
        stdin_attrs = None

    # Applications such as tig and OpenCode may prefer COLUMNS/LINES over
    # TIOCSWINSZ. Background runners can export their own geometry (for
    # example 120x40), so pin both channels to the scenario's 80x24 grid.
    os.environ["COLUMNS"] = str(COLS)
    os.environ["LINES"] = str(ROWS)

    pid, fd = pty.fork()
    if pid == 0:
        # Child: exec the application.
        os.environ["TERM"] = os.environ.get("TERM", "xterm")
        os.execvp(cmd[0], cmd)
        os._exit(127)

    set_winsize(fd, ROWS, COLS)
    # Raw mode on the app PTY so bytes pass through unmodified.
    attrs = termios.tcgetattr(fd)
    attrs[0] &= ~(termios.ICRNL | termios.INLCR | termios.IGNCR | termios.IXON)
    attrs[1] &= ~termios.OPOST
    attrs[3] &= ~(termios.ECHO | termios.ICANON | termios.ISIG | termios.IEXTEN)
    termios.tcsetattr(fd, termios.TCSANOW, attrs)

    recorded = bytearray()
    marks = []

    def pump(timeout):
        """Read app output for up to `timeout` seconds, forwarding every
        byte to our stdout so the OUTER terminal renders it. Also forward
        any terminal query responses arriving on our stdin to the app."""
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            r, _, _ = select.select([fd, 0], [], [],
                                    max(0.0, end - time.monotonic()))
            if not r:
                break
            if 0 in r:
                try:
                    resp = os.read(0, 65536)
                    if resp:
                        os.write(fd, resp)
                except OSError:
                    pass
            if fd in r:
                try:
                    chunk = os.read(fd, 65536)
                except OSError:
                    break
                if not chunk:
                    break
                recorded.extend(chunk)
                try:
                    os.write(1, chunk)
                except OSError:
                    pass

    exited = False
    for step in steps:
        if time.monotonic() > deadline:
            break
        kind = step[0]
        if kind == "send":
            os.write(fd, step[1])
            pump(0.05)
        elif kind == "wait":
            pump(step[1])
        elif kind == "wait_for":
            pat, timeout = step[1], step[2]
            end = time.monotonic() + timeout
            start_len = len(recorded)
            while time.monotonic() < end:
                if pat in recorded[start_len:]:
                    break
                pump(0.2)
        elif kind == "record_mark":
            marks.append({"label": step[1], "offset": len(recorded)})
        elif kind == "finish":
            break
        # Check if the child exited.
        try:
            done, status = os.waitpid(pid, os.WNOHANG)
            if done:
                exited = True
        except ChildProcessError:
            exited = True
        if exited:
            break

    # Drain remaining output briefly.
    pump(0.5)
    # Reap the app; kill it if it outlives the budget.
    try:
        done, _ = os.waitpid(pid, os.WNOHANG)
        if not done:
            import signal
            os.kill(pid, signal.SIGKILL)
            os.waitpid(pid, 0)
    except (ChildProcessError, ProcessLookupError):
        pass
    try:
        os.close(fd)
    except OSError:
        pass

    if stdin_attrs is not None:
        try:
            termios.tcsetattr(0, termios.TCSANOW, stdin_attrs)
        except termios.error:
            pass

    if record_path:
        with open(record_path, "wb") as f:
            f.write(recorded)
        with open(record_path + ".json", "w") as f:
            json.dump({
                "scenario": scenario_name,
                "command": cmd,
                "cols": COLS,
                "rows": ROWS,
                "env_columns": os.environ.get("COLUMNS", ""),
                "env_lines": os.environ.get("LINES", ""),
                "term": os.environ.get("TERM", ""),
                "bytes": len(recorded),
                "marks": marks,
            }, f, indent=2)

    # Summary for the driver log.
    with open(os.path.join(outdir, "driver-summary.json"), "w") as f:
        json.dump({"scenario": scenario_name, "bytes": len(recorded),
                   "exited": exited}, f)


if __name__ == "__main__":
    main()
