#!/usr/bin/env python3
"""Ein Mensch am Terminal eines Anmeldelaufs, für den Lauf auf der frischen
Maschine (GitHub #201).

Startet einen Befehl an einem Pseudoterminal, zeigt seine Ausgabe und tippt
jede Zeile von `--input` erst, wenn seit der letzten Eingabe eine
Eingabeaufforderung (`> `) erschienen ist, so wie die Stellvertreter fragen.
Endet mit dem Exit-Code des Befehls; nach `--timeout` Sekunden beendet er
ihn und endet mit 124.

Aufruf: drive.py [--input ZEILE]... [--timeout S] -- BEFEHL [ARG]...
"""

import argparse
import os
import pty
import select
import signal
import sys
import time


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--input", action="append", default=[])
    parser.add_argument("--timeout", type=float, default=180.0)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if not command:
        parser.error("no command")

    pid, fd = pty.fork()
    if pid == 0:
        os.execvp(command[0], command)

    pending = list(args.input)
    seen = b""
    deadline = time.monotonic() + args.timeout
    while True:
        left = deadline - time.monotonic()
        if left <= 0:
            os.kill(pid, signal.SIGTERM)
            os.waitpid(pid, 0)
            print("\ndrive.py: the command did not end in time", file=sys.stderr)
            return 124
        ready, _, _ = select.select([fd], [], [], min(left, 0.5))
        if ready:
            try:
                chunk = os.read(fd, 4096)
            except OSError:
                chunk = b""
            if not chunk:
                break
            sys.stdout.buffer.write(chunk)
            sys.stdout.buffer.flush()
            seen += chunk
        if pending and b"> " in seen:
            os.write(fd, pending.pop(0).encode() + b"\r")
            seen = b""
    _, status = os.waitpid(pid, 0)
    if pending:
        print(f"\ndrive.py: {len(pending)} line(s) never asked for", file=sys.stderr)
        return 1
    return os.waitstatus_to_exitcode(status)


if __name__ == "__main__":
    sys.exit(main())
