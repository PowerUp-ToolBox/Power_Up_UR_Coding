"""A fake whisper.cpp `whisper-cli` for the recognizer's test (#169).

Checks the WAV it is given, floods stderr (the recognizer must drain it
while waiting), writes `<-of>.txt` as whisper does with -otxt, and logs
its argv beside itself. With FAKE_WHISPER_SLEEP beside it, it hangs
instead, for the timeout test.
"""
import json
import os
import sys
import time
import wave

HERE = os.path.dirname(os.path.abspath(__file__))
args = sys.argv[1:]
with open(os.path.join(HERE, "whisper-argv.json"), "w", encoding="utf-8") as log:
    json.dump(args, log)
if os.path.exists(os.path.join(HERE, "FAKE_WHISPER_SLEEP")):
    time.sleep(30)
value = lambda flag: args[args.index(flag) + 1]
with wave.open(value("-f"), "rb") as wav:
    assert wav.getframerate() == 16000 and wav.getnchannels() == 1 and wav.getsampwidth() == 2
    seconds = wav.getnframes() / 16000.0
sys.stderr.write(("whisper_init_from_file: loading model\n" * 4000))
sys.stdout.write("[00:00.000 --> 00:01.000] ignored stdout\n")
with open(value("-of") + ".txt", "w", encoding="utf-8") as text:
    text.write("把 parseConfig\n改成 async [BLANK_AUDIO]\n(%.1f s)\n" % seconds)
