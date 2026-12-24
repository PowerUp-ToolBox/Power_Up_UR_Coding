"""A helper that starts a helper of its own, for tests/process_tree.rs
(#287, DESIGN v2.69 E). Run through a `tree.cmd` shim, as npm runs node,
so the test's child is cmd.exe, this script is its child, and the sleeper
it starts is one level further down.

    fake_tree.py hold <pidfile>    start a sleeper that shares this
                                   script's output, write both PIDs,
                                   then sleep
    fake_tree.py orphan <pidfile>  start a sleeper with no output, write
                                   both PIDs, wait for <pidfile>.go, then
                                   exit and leave the sleeper behind
    fake_tree.py sleep             sleep (the sleeper)

The PIDs are written as "<own> <sleeper>" to a temporary file that is
then renamed, so the test never reads half of them.
"""

import os
import subprocess
import sys
import time

LIFETIME = 60


def sleeper(quiet):
    arguments = [sys.executable, os.path.abspath(__file__), "sleep"]
    if quiet:
        return subprocess.Popen(
            arguments,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    return subprocess.Popen(arguments)


def write_pids(pidfile, child):
    partial = pidfile + ".partial"
    with open(partial, "w", encoding="utf-8") as handle:
        handle.write(f"{os.getpid()} {child.pid}")
    os.replace(partial, pidfile)


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else "sleep"
    if mode == "sleep":
        time.sleep(LIFETIME)
        return
    pidfile = sys.argv[2]
    child = sleeper(quiet=mode == "orphan")
    write_pids(pidfile, child)
    if mode == "orphan":
        deadline = time.monotonic() + LIFETIME
        while not os.path.exists(pidfile + ".go") and time.monotonic() < deadline:
            time.sleep(0.02)
        return
    print("started", flush=True)
    time.sleep(LIFETIME)


main()
