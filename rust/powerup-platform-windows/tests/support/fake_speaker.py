"""A fake speaker for ProcessSynthesizer's test (#170): records the text
from stdin and the voice and rate from the environment beside itself,
then "speaks" for as long as the text asks ("long" means 30 s)."""
import json
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else __file__))
text = sys.stdin.buffer.read().decode("utf-8")
log = os.path.join(HERE, "spoken.jsonl")
with open(log, "a", encoding="utf-8") as out:
    out.write(json.dumps({
        "text": text,
        "voice": os.environ.get("POWERUP_TTS_VOICE", ""),
        "rate": os.environ.get("POWERUP_TTS_RATE", ""),
    }, ensure_ascii=False) + "\n")
time.sleep(30 if "long" in text else 0.2)
