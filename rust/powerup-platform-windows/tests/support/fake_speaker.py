"""A fake speaker for ProcessSynthesizer's test (#170, #276): records the
text from stdin and the voice, rate and speaker from the environment beside
itself, then "speaks" for as long as the text asks ("long" means 30 s).
Given --outputs after its folder argument, it is the speaker lister
instead: it prints SAPI-style `id<TAB>default<TAB>description` lines."""
import json
import os
import sys
import time

if len(sys.argv) > 2 and sys.argv[2] == "--outputs":
    sys.stdout.buffer.write(
        "token\\usb-headset\t0\tUSB Headset (耳机)\r\ntoken\\speakers\t1\tSpeakers\r\n".encode("utf-8")
    )
    sys.exit(0)

HERE = os.path.dirname(os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else __file__))
text = sys.stdin.buffer.read().decode("utf-8")
log = os.path.join(HERE, "spoken.jsonl")
with open(log, "a", encoding="utf-8") as out:
    out.write(json.dumps({
        "text": text,
        "voice": os.environ.get("POWERUP_TTS_VOICE", ""),
        "rate": os.environ.get("POWERUP_TTS_RATE", ""),
        "output": os.environ.get("POWERUP_TTS_OUTPUT", "(unset)"),
    }, ensure_ascii=False) + "\n")
time.sleep(30 if "long" in text else 0.2)
