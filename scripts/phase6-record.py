#!/usr/bin/env python3
"""Record a disposable local PTY session. Output contains raw terminal bytes."""
import fcntl
import os
import pathlib
import pty
import select
import signal
import struct
import sys
import termios
import time

output, *command = sys.argv[1:]
if not command:
    sys.exit("usage: phase6-record.py OUTPUT COMMAND [ARGS...]")
pid, fd = pty.fork()
if not pid:
    os.environ.update(TERM="koga", COLORTERM="truecolor")
    os.execvp(command[0], command)
def resize(rows, columns):
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, columns, 0, 0))
def drain(seconds):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if select.select([fd], [], [], 0.05)[0]:
            try:
                data = os.read(fd, 65536)
            except OSError:
                return
            if not data:
                return
            recording.write(data)
try:
    with pathlib.Path(output).open("xb") as recording:
        resize(24, 80)
        drain(0.6)
        for action in sys.stdin:
            action = action.strip()
            if action.startswith("resize "):
                resize(*map(int, action.split()[1:]))
            else:
                os.write(fd, bytes.fromhex(action))
            drain(0.25)
        drain(0.75)
    child, status = os.waitpid(pid, os.WNOHANG)
    if not child:
        sys.exit("child still running after last action")
    pid = 0
    sys.exit(os.waitstatus_to_exitcode(status))
finally:
    if pid:
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
    os.close(fd)
