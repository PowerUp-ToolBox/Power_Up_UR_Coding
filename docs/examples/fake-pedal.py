#!/usr/bin/env python3
"""A fake foot pedal for PowerUp (docs/profiles.md): python3 fake-pedal.py TOKEN [PORT]
Launched by PowerUp as a plugin, it reads POWERUP_TOKEN and POWERUP_PORT instead.
Press Enter to hold the pedal down, Enter again to let it go. Standard library only."""
import base64, json, os, socket, struct, sys, threading

# PowerUp's messages are UTF-8, arrows and all; on Windows a pipe would use the ANSI code page.
sys.stdout.reconfigure(encoding="utf-8")
sys.stdin.reconfigure(encoding="utf-8")

token = sys.argv[1] if len(sys.argv) > 1 else os.environ["POWERUP_TOKEN"]
port = int(sys.argv[2] if len(sys.argv) > 2 else os.environ.get("POWERUP_PORT", "48738"))
sock = socket.create_connection(("127.0.0.1", port))
key = base64.b64encode(os.urandom(16)).decode()
sock.sendall(f"GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
             f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
reader = sock.makefile("rb")
while reader.readline() not in (b"\r\n", b""):  # skip the 101 response
    pass

def send(message):  # one masked text frame, as every client frame must be
    data, mask = json.dumps(message).encode(), os.urandom(4)
    size = bytes([0x80 | len(data)]) if len(data) < 126 else bytes([0xFE]) + struct.pack(">H", len(data))
    sock.sendall(b"\x81" + size + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

def receive():  # print what PowerUp says; leave when it closes
    while len(head := reader.read(2)) == 2:
        length = head[1] & 0x7F
        if length > 125:
            length = struct.unpack(">H" if length == 126 else ">Q", reader.read(2 if length == 126 else 8))[0]
        payload = reader.read(length)
        if head[0] & 0x0F == 1:
            print(payload.decode(), flush=True)
    os._exit(0)

send({"type": "hello", "token": token, "protocol": 1})
send({"type": "registerDevice", "profile": {"formatVersion": 1, "id": "fake-pedal", "displayName": "Fake Pedal",
      "controls": [{"id": "pedal", "kind": "button", "displayName": "Pedal", "symbolName": "circle"}],
      "defaultMapping": {"pedal": {"pushToTalk": {}}}}})
threading.Thread(target=receive, daemon=True).start()
down = False
for _ in sys.stdin:
    down = not down
    send({"type": "control", "profile": "fake-pedal", "control": "pedal", "phase": "began" if down else "ended"})
