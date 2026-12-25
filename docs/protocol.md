# The PowerUp protocol — spec v1

*[← Back to README](../README.md) · [All docs](../README.md#documentation)*

The PowerUp protocol lets any local program — a device plugin, an alternative
UI, a script — talk to a running PowerUp: receive live **status**,
**transcript**, and **session** events, and send **intents** (approve,
interrupt, send a prompt, …). It exists so new devices and surfaces can be
built in any language without touching PowerUp's internals
([DEVELOPMENT.md §3.1](../DEVELOPMENT.md), [ADR 0003](adr/0003-protocol-transport-websocket-json.md)).

**Scope note (2026-09-17).** This is the **local plugin API**: it binds to
127.0.0.1 only, and that is deliberate. Remote clients such as a phone app
need the transport-trust work in ADR 0010, which is deferred; nothing here
should be read as a phone feature. See ADR 0012 for where the protocol sits
in the architecture (beside the core, not between an app and its own logic).

**Version: 1.** Version 1 added device registration: a script can present
itself as a controller. A server speaking 1 refuses a `hello` that asks
for 0, and a `hello` that names no version gets 1. The `hello`/`welcome`
exchange carries the version, so a mismatch fails loudly instead of
misbehaving. See Versioning rules below.

## Transport

- **WebSocket**, endpoint `ws://127.0.0.1:<port>/ws`. The port is the one in
  **Settings → Plugins → Local Listener** (default `48738`) — the same
  listener that receives Claude Code hook posts on `POST /event`.
- The server binds **127.0.0.1 only**. Nothing off-machine can connect.
- **Windows and Linux.** The Windows and Linux app runs the same listener,
  with the same policy, and its hook relay (`powerup hook-relay`) posts to
  `POST /event` the way the Mac's hook script does. A `/ws` client there
  behaves as on a Mac: its intents run, it hears live `status`, `session`
  and `transcript` messages, and a device it registers joins the
  Controller menu and hears its `deviceState` (DESIGN v2.63, ADR 0017).
  That app launches no plugins, so there is no plugin token there: say
  hello with the listener token.
- Messages are **single JSON objects as WebSocket text frames**, at most
  **1 MB**, **no fragmentation** (a non-final data frame closes the
  connection). Encoded messages never contain raw newlines.
- WebSocket-level pings are answered with pongs carrying the same payload; a
  JSON `{"type":"ping"}` is answered with `{"type":"pong"}`. Both are
  answered before `hello` too. A close frame is answered with close 1000.
- Text only: a binary frame closes the connection (1003). Text that is not
  valid UTF-8 is a `malformed` message (close 1002, never 1007).
- Upgrade requests carrying an **`Origin` header are refused (403)** — see
  Security below. Native clients don't send one.

Try it from a terminal (token is in **Settings → Plugins → Local Listener**):

```sh
websocat ws://127.0.0.1:48738/ws
{"type":"hello","token":"YOUR-TOKEN","protocol":1}
{"type":"intent","intent":"sendPrompt","text":"run the tests"}
```

## Handshake

The **first message** a client sends must be `hello`:

```json
{"type": "hello", "token": "<listener token>", "protocol": 1}
```

- `token` — required; the listener token from Settings (also stored in
  `config.json`). Wrong token → `error` (`auth_failed`) and the connection
  closes (WebSocket code 4001).
  A plugin PowerUp starts itself gets a separate **plugin token** instead,
  in its environment: `POWERUP_TOKEN`, with the port in `POWERUP_PORT`.
  The plugin token is made fresh each time PowerUp starts and is never
  written to `config.json` or passed as an argument, so it never shows in
  `ps`. Scripts you start yourself keep using the listener token.
  A missing or empty token → `error` (`bad_hello`) and close (1002).
- `protocol` — optional, defaults to the server's version (1). A version the
  server doesn't speak, 0 included → `error` (`unsupported_protocol`) and
  close (1002).
- A client that hasn't authenticated **15 seconds** after it connected is
  disconnected, without a reply or a close frame.
- An `intent`, `registerDevice` or `control` before authentication →
  `error` (`not_authenticated`) and close (4003). A `ping` is answered, and a message that can't be read gets
  its error as it would after `hello` (unknown types and intents leave the
  connection open, until the 15 seconds are up).
- A second `hello` on an authenticated connection is ignored.

On success the server replies with `welcome`, then a snapshot (current
`status` and `session` messages), then live events as they happen:

```json
{"type": "welcome", "protocol": 1, "app": "PowerUp", "version": "1.0"}
{"type": "status", "status": "idle"}
{"type": "session", "model": "default", "liveModel": "claude-sonnet-5", "effort": "high",
 "permissionMode": "acceptEdits", "controlMode": "builtin", "sessionID": "…", "costUSD": 0.42}
```

## Server → client messages

| `type` | Fields | When |
|---|---|---|
| `welcome` | `protocol`, `app`, `version` | After a successful `hello` |
| `status` | `status`: `noController` \| `idle` \| `listening` \| `thinking` \| `speaking` | On every status change (mirrors the light bar) |
| `transcript` | `entry`: `{id, kind, text, date}` — `kind`: `user` \| `assistant` \| `tool` \| `system` \| `error`; `date`: epoch seconds | On every new transcript entry |
| `session` | `model`, `liveModel`?, `effort`, `permissionMode`, `controlMode` (`builtin` \| `remote`), `sessionID`?, `costUSD`, `tokens`? (present when the harness reports usage) | On any session-fact change. `model` is the configured alias (`"default"` = adapter default); `liveModel` is what the running session reports |
| `pong` | — | Answer to a JSON `ping` |
| `error` | `code`, `message` | See error codes below |
| `deviceState` | `status`, `light` (`#rrggbb`), `haptic`? (`intensity` 0–1, `seconds`) | Only to a connection that registered a device: on registration and whenever the status, the Controller or the light changes, and with each haptic cue. The device in the Controller slot gets the light a pad would show and the cues; any other registered device is dark (`#000000`) and gets no cues |

Clients MUST ignore unknown message types and unknown fields — new ones will
appear within v0.

## Client → server messages

| `type` | Fields | Meaning |
|---|---|---|
| `hello` | `token`, `protocol`? | Authenticate (first message only) |
| `intent` | `intent`, `text`? | Perform one intent (below) |
| `ping` | — | Liveness check |
| `registerDevice` | `profile` | Present this connection as a device (below) |
| `control` | `profile`, `control`, `phase` (`began` \| `ended`) | A press or release of the registered device's control (below) |

### Devices

A script or plugin can present itself as a controller. It registers a device
with a [profile file](profiles.md) document, then sends its controls' presses
and releases:

```json
{"type": "registerDevice", "profile": {"formatVersion": 1, "id": "fake-pedal",
  "displayName": "Fake Pedal",
  "controls": [{"id": "pedal", "kind": "button", "displayName": "Pedal", "symbolName": "circle"}],
  "defaultMapping": {"pedal": {"pushToTalk": {}}}}}
{"type": "control", "profile": "fake-pedal", "control": "pedal", "phase": "began"}
{"type": "control", "profile": "fake-pedal", "control": "pedal", "phase": "ended"}
```

- **The profile.** It is read by exactly the rules of a file in the profiles
  folder, and the reserved ids (the built-in `dualsense`, `xbox`, …, and
  `shortcuts`, the keyboard's Shortcuts device) are refused. A
  profile that can't be used gets `error` (`malformed_profile`) with the
  reason, and the connection stays open.
- **The control event.** A `control` without both ids, or with a phase other
  than `began` or `ended`, is `malformed`. A `control` for a profile this
  connection hasn't registered is `unknown_device`. Registering again on the
  same connection replaces the device.
- **Actions only.** A registered device reaches only the actions the person
  mapped to its controls, never intents directly.
- **The microphone.** Its hold actions (push-to-talk) need the person's
  permission. Without it the hold is refused with `untrusted_device`.

How a registered device becomes the Controller, and when its registration
ends, is described in [Device profile files](profiles.md).

### Intents

`{"type":"intent","intent":"<name>"}` — exactly the actions a mapped
controller button could perform:

`approve`, `reject`, `interrupt`, `stopSpeaking`, `replayLastReply`,
`toggleTTS`, `newSession`, `showWindow`, `cycleModel`, `cycleEffort`,
`cyclePermissionMode`, `cycleProject`, `cycleFocus`, `toggleControlMode`,
`sendDraft`, and `sendPrompt` (requires non-empty `text`).

Deliberately **not** in the vocabulary:

- **Voice capture** (`beginVoiceCapture`/`endVoiceCapture`) — the microphone
  is local to the app; remote clients send text via `sendPrompt`.
- **Any direct setter** for model/effort/permission mode — only the cycle
  intents exist, and the permission cycle's fixed order excludes
  `bypassPermissions` (see Safety invariants).

An unknown or disallowed intent gets `error` (`unknown_intent`) and the
connection stays open. Nothing is ever performed for an unrecognized name.

### Error codes

| `code` | Then |
|---|---|
| `auth_failed` | Connection closes (4001) |
| `not_authenticated` | Connection closes (4003) |
| `unsupported_protocol` | Connection closes (1002) |
| `bad_hello`, `malformed` | Connection closes (1002) |
| `unknown_type`, `unknown_intent` | Connection stays open |
| `malformed_profile` | Connection stays open: a `registerDevice` whose profile can't be used |
| `untrusted_device` | Connection stays open: a registered device's hold action the person hasn't allowed |
| `unknown_device` | Connection stays open: a `control` for a profile this connection hasn't registered |
| `server_busy` | Connection closes (1013) — client cap reached (16) |

The `code` strings and their messages are contract: clients may branch on
them.

### Close codes

| Code | Sent when |
|---|---|
| 1000 | The client sent a close frame |
| 1002 | A frame breaks the rules (unmasked, fragmented, reserved bits, an unknown opcode, a payload over 1 MB), or `malformed`, `bad_hello`, `unsupported_protocol` |
| 1003 | The client sent a binary frame |
| 1009 | More than 2 MB is waiting to be decoded |
| 1013 | `server_busy` |
| 4001 | `auth_failed` |
| 4003 | `not_authenticated` |

A close carries its code and no reason text. Each error message is sent
before its close frame.

## Security & threat model

The server can inject text into a coding session and approve agent actions,
so it is treated as an attack surface even though it never leaves the machine:

- **Network position.** Bound to 127.0.0.1 only; never `0.0.0.0`, never a LAN
  interface. Remote attackers have no path to it. On Windows the port is
  bound with `SO_EXCLUSIVEADDRUSE`, so another local socket can't share it,
  even with `SO_REUSEADDR`, and take connections meant for PowerUp.
- **Local processes.** Any local process can *connect*, but every action
  requires the token, which lives in the user's own
  `~/Library/Application Support/PowerUp/config.json` (user-only file access).
  A process that can read that file can already do anything the protocol can
  do more directly — the token gates accidental and cross-user access, not a
  same-user attacker, which no localhost design can.
- **Browsers (CSWSH).** A malicious web page can open
  `ws://127.0.0.1:…` — that's why upgrades bearing an `Origin` header are
  refused before any message is read, and why the token is required on top.
  A future browser-based UI needs an explicit Origin allowlist, designed then.
- **Resource limits.** The spec constants below. Violations close the
  connection; nothing is ever executed from a malformed message.
- **The hook endpoint** (`POST /event`, with the token in
  `X-PowerUp-Token`; a wrong or missing token is 403, and any request but
  this one and `/ws` is 404) answers `204 No Content` *before* it hands the hook to the
  app, so Claude Code's hook script (curl with a 1-second limit) or the
  Windows and Linux relay (also a 1-second limit) is never held up. It parses defensively, accepts bare-LF line endings (a real hook
  script sent them), answers `Expect: 100-continue`, and acts on nothing
  but the five hooks PowerUp installs (`Stop`, `UserPromptSubmit`,
  `Notification`, `SessionEnd`, `PostToolUse`); anything else is answered
  and dropped.

### Spec constants

These are part of the spec. The reference implementation keeps them as
constants of `rust/powerup-core/src/protocol/listener.rs`.

| Limit | Value | Past it |
|---|---|---|
| Connections at once | 32 | Accepting one more drops the oldest connection that is not an authenticated protocol client, unanswered. An authenticated client is never dropped this way, so a burst of hook posts can never sever a device plugin |
| Authenticated protocol clients | 16 | `server_busy`, close 1013 |
| Idle deadline | 15 s after the connection opened | Dropped unless it is an authenticated protocol client by then (hook posts included) |
| Request header block | 16 KB | 431 |
| Hook post body | 4 MB | 413 (also a negative `Content-Length`, or more than 16 KB + 4 MB received) |
| Frame payload | 1 MB | close 1002, as soon as the frame's header shows the length |
| Bytes waiting to be decoded | 2 MB | close 1009 |
| Read size | 32 KB | The reference platform layer reads at most this much from a connection at a time. With these reads the 2 MB limit above cannot be reached, since decoding leaves at most one partial frame (up to 1 MB) and its header waiting; a platform that reads larger chunks can reach it |
| Port | 1024–65535 | The reference implementation refuses a port below 1024 and doesn't start. The macOS app never hands it one: it replaces an unusable configured port (below 1024 or above 65535) with the default 48738 and listens there |
| Bind retries | 3, after 2, 4 and 6 s | A port that stays taken leaves the listener stopped, with the reason in Settings, until the next successful bind or a new start |

### Safety invariants

These hold for every input source — buttons, protocol clients, and future
devices — and are enforced by construction plus tests
(`Tests/Fixtures/protocol/intent-names.json`, `IntentMapperTests`,
`AppConfigTests`):

1. **No input can silently escalate permissions.** The only permission
   intent is `cyclePermissionMode`; its fixed cycle
   (`acceptEdits → plan → default`) excludes `bypassPermissions`. Reaching
   bypass requires the Settings UI, explicitly.
2. **Unknown input is inert.** Unknown message types, intents, fields, and
   hook events are answered or ignored — never partially executed.
3. **The protocol can't grow the attack surface quietly.** Adding a wire
   intent requires touching the core's name table
   (`intent_for_protocol_name` in `rust/powerup-core/src/protocol/message.rs`),
   whose fixture `Tests/Fixtures/protocol/intent-names.json` asserts the
   vocabulary — a new dangerous name is a reviewed decision, not an
   accident.

## Versioning rules

- `welcome.protocol` tells you what you got.
- Additions (new message types, new fields, new intents, new error codes)
  happen within a version — ignore what you don't know.
- **Breaking changes bump the version**, and the server refuses a `hello`
  it can't honor with `unsupported_protocol`.
- Version 1 (device registration) is the first bump. A server speaking 1
  refuses a `hello` asking for 0. A client written for 0 that sends no
  version keeps working, because every v0 message means the same thing in
  v1.

## Reference implementation notes

The reference implementation is the Rust core's `protocol` module
(`rust/powerup-core/src/protocol/`; DESIGN.md v2.15). This spec and that
module must change together:

- `message.rs` — every client and server message, the error codes and
  their text, the version rule, and the intent vocabulary;
- `handshake.rs` — the request head (bare LF included), the upgrade
  decision and `Sec-WebSocket-Accept`;
- `framing.rs` — RFC 6455 frames and the close codes;
- `listener.rs` — the connection policy: the hook endpoint, the hello
  gate, the caps, the idle deadline and the bind retry, as a state machine
  that turns what happened on a socket into effects.

Each platform keeps only its sockets: on macOS,
`Sources/PowerUp/RemoteListener.swift` (Network.framework) feeds the core
what happened and carries out its effects in order.

Tests: the shared fixtures `Tests/Fixtures/protocol/` (messages, handshake,
frames) and `Tests/Fixtures/listener/` (the policy, one scenario per rule)
run in both the Rust core and the Swift app, and `ProtocolServerTests.swift`
runs a live client against a real listener on a loopback port.
