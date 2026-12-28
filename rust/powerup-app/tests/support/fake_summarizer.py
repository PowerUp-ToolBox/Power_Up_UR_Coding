"""A fake `claude` for spoken summaries' one-shot process (#275, DESIGN
v2.65). Never a real claude, never the network.

It records beside itself its argv (argv.json), its working folder
(cwd.txt) and its pid (pid.txt), then reads the mode the test wrote in
mode.txt:

- ok: reads stdin to the end into stdin.txt, prints summary.txt, exits 0.
- empty: reads stdin, prints nothing, exits 0.
- fail: reads stdin, prints summary.txt, exits 1.
- sleep: reads stdin, then sleeps well past any test's deadline.
- deaf: closes stdin at once without reading it (#213), then exits 3.
"""
import json
import os
import sys
import time

# The pipes are UTF-8 on every OS; Python's default on Windows is the ANSI
# code page, which would garble the prompt.
sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")

HERE = os.path.dirname(os.path.abspath(__file__))


def beside(name):
    return os.path.join(HERE, name)


def read(name, default=""):
    try:
        with open(beside(name), encoding="utf-8") as handle:
            return handle.read()
    except OSError:
        return default


with open(beside("argv.json"), "w", encoding="utf-8") as handle:
    json.dump(sys.argv[1:], handle)
with open(beside("cwd.txt"), "w", encoding="utf-8") as handle:
    handle.write(os.getcwd())
with open(beside("pid.txt"), "w", encoding="utf-8") as handle:
    handle.write(str(os.getpid()))

mode = read("mode.txt", "ok").strip()

if mode == "deaf":
    sys.stdin.close()
    time.sleep(1)
    sys.exit(3)

prompt = sys.stdin.read()
with open(beside("stdin.txt"), "w", encoding="utf-8", newline="") as handle:
    handle.write(prompt)

if mode == "sleep":
    time.sleep(10)
    sys.exit(0)
if mode == "empty":
    sys.exit(0)

sys.stdout.write(read("summary.txt"))
sys.stdout.flush()
sys.exit(1 if mode == "fail" else 0)
