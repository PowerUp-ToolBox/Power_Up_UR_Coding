"""A fake `claude` CLI for the process host's end-to-end test (#168).

Speaks the stream-json protocol the core's Claude adapter uses: an init
per turn (the model a live set_model chose shows there), a streamed reply
echoing the prompt, a result; control requests get a success response.
It records its argv beside itself, so the test can check that the flags
survive the trip (on Windows, through npm-style claude.cmd and cmd.exe).
"""
import json
import os
import sys

# The CLI's pipes are UTF-8 on every OS; Python's default on Windows is the
# ANSI code page, which would garble the prompt.
sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")

HERE = os.path.dirname(os.path.abspath(__file__))
model = "claude-fake-1"


def out(message):
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


with open(os.path.join(HERE, "argv.json"), "w", encoding="utf-8") as argv:
    json.dump(sys.argv[1:], argv)

for raw in sys.stdin:
    raw = raw.strip()
    if not raw:
        continue
    message = json.loads(raw)
    if message.get("type") == "user":
        content = message["message"]["content"]
        text = content if isinstance(content, str) else "".join(block.get("text", "") for block in content)
        out({"type": "system", "subtype": "init", "session_id": "fake-session", "model": model, "cwd": os.getcwd()})
        reply = "Echo: " + text
        out({"type": "stream_event", "event": {"type": "content_block_delta", "index": 0,
                                                "delta": {"type": "text_delta", "text": reply[:6]}}})
        out({"type": "assistant", "message": {"content": [{"type": "text", "text": reply}]}})
        out({"type": "result", "subtype": "success", "is_error": False, "result": reply, "total_cost_usd": 0.01})
    elif message.get("type") == "control_request":
        request = message.get("request", {})
        if request.get("subtype") == "set_model":
            model = request.get("model", model)
        out({"type": "control_response", "response": {"subtype": "success", "request_id": message.get("request_id")}})
