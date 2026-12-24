# 17. Protocol clients drive the Windows and Linux app

Date: 2026-12-23

## Status

Accepted (2026-12-23; #273 builds it, DESIGN v2.63 specifies it). It
supersedes ADR 0014 point 5, DESIGN v2.58 C's "dropped" bullet, v2.58 E's
"The token isn't shown" and v2.59 E's "sends protocol clients nothing after
the welcome".

Amended by ADR 0019 (DESIGN v2.72 G): the listener token is now in
Settings → Plugins → Local Listener.

## Context

Since #266 (ADR 0014) the Windows and Linux app runs the core's listener
(`protocol::listener::Listener`, DESIGN v2.15) for Claude Code's hooks. The
same port admits `/ws` protocol clients. ADR 0014 point 5 chose to welcome
them and then leave them alone: the app sends the welcome, the status and
the session, then drops their intents, device registrations and controls,
and broadcasts nothing.

On macOS a protocol client can do much more:

- drive intents (`sendPrompt`, `approve`, `cycleModel`, …);
- register a device (DESIGN v2.25, v2.26, ADR 0013). The device is a
  Controller candidate that is live only when the person picks it, and it
  can't start the microphone until the person allows it;
- hear `status`, `session` and `transcript` broadcasts and its own
  `deviceState` (v2.27).

All of that policy is already in the core: the listener's connection rules,
`intent_for_protocol_name` (which has no voice-capture intents),
`inventory::set_device_trusted`, `slots::connection_identity` and
`drive::light_color`. What is missing is the app side.

Four things have to be decided:

1. Whether the Windows and Linux app acts on clients at all, and under
   which trust model.
2. How a registered device joins the Controller slot.
3. What "remove" means in Settings → Devices → Registered Devices.
4. Which broadcasts the app sends, and whether Settings shows the token.

## Decision

1. **The app acts on protocol clients as macOS does, under the core's
   policy.** `ReadBack` (the one listener owner) now hands the runtime the
   intents, registrations and controls of the current listener generation,
   and every `DeviceGone` whatever its generation. The runtime runs an
   intent through the same `deliver` path a pad's press takes, without
   opening a press, so it makes no activity line. Voice-capture intents are
   dropped, as a second gate after the core's vocabulary. The trust model
   is ADR 0010's: loopback only, and the listener token is the key. The
   plugin token stays empty, because this app launches no plugins (there
   is no `PluginLauncher`). Scripts say hello with the listener token.
2. **A registered device is a Controller candidate, live only when
   picked.** Its id is `Registered/<profile id>`, with `#N` for a second
   instance. Automatic never picks it (ADR 0013): it fills the slot only
   when `controllerDeviceId` names it. A hold action from it needs the
   profile's trust (`trustedDeviceProfiles`, keyed by profile id, never by
   token). An untrusted hold is refused with `untrusted_device`, the
   connection stays open, and the feed says why. Any other action needs no
   trust. Its mapping is what is stored for its profile id, else the whole
   layout its registration brought: the same stored-else-file-default rule
   the profiles folder uses (DESIGN v2.60 D). So Buttons shows what a press
   does.
3. **Remove revokes trust for a device that isn't connected.** Settings →
   Devices → Registered Devices lists the connected devices, then the
   trusted ones that aren't connected, as macOS does. Each row has a "May
   start the microphone" switch. A trusted row that isn't connected also has
   **Remove**, which turns its trust off so the row goes away. Removing a
   live connection is out of scope: the core's `Listener` has no public
   disconnect, and adding one would widen a cross-module API.
4. **Status, session and transcript are broadcast, and the token is
   shown.**
   - `status` goes out when the app's status changes, as macOS
     `updateStatus` does.
   - `session` goes out when the facts change, as macOS
     `broadcastSessionIfChanged` does.
   - Every new `transcript` entry goes out, as macOS `appendEntry` does and
     `docs/protocol.md` lists. Restored history is not broadcast. The
     ticket asks only for status and session; the transcript is kept for
     parity.
   - A registered device gets its `deviceState` when it changes.
   - Settings → Remote → Read-back shows the listener token, read-only, with
     Copy. `docs/devices.md` sends script users there. macOS shows it in the
     same place.

## Considered options

- **Act on clients (chosen), or keep welcoming and ignoring them.** The
  read-only state makes `docs/examples/fake-pedal.py` and every intent
  script macOS-only, though the core already decides all of it.
- **Remove.** (a) Revoke trust of a device that isn't connected. **Chosen.**
  (b) Also close a live connection. That needs a new public core API, and
  the person can stop the script or pick another controller instead.
  (c) No Remove, only the switch, as macOS. The ticket asks for remove.
- **Transcript broadcast.** (a) In, as macOS. **Chosen.** (b) Out, as the
  ticket's wording. That would leave a client of the same protocol hearing
  different things on different systems.
- **Token.** (a) Shown in Read-back with Copy. **Chosen.** (b) Hidden, as
  v2.58 E. A script user would then have to open `config.json` by hand.
- **Mapping fallback for a registered device.** (a) Stored-else-registered
  layout, as a whole. **Chosen.** Buttons and a press agree. (b) Per
  control: `stored[control]`, else `default[control]` (macOS v2.26 B).
  The two differ only when a stored mapping lacks a control the
  registration's layout has. Buttons' first edit stores the whole layout,
  so in practice they agree.

## Consequences

- Any local process that holds the listener token can now send prompts,
  approve permissions and change settings on Windows and Linux, as on
  macOS. The token matters more. On Linux `config.json` is written 0600; on
  Windows it relies on the per-user profile's ACL. Showing it in Settings
  is a deliberate reversal of v2.58 E.
- A script can never take the slot by connecting, and can't start the
  microphone until the person allows it.
- A registered device whose profile id is also a profiles-folder file's
  takes the file's place only while it holds the slot, as on macOS
  `activeAction`. Until it is picked, a pad on that file keeps the file's
  layout and Buttons shows the file. Built-in ids are refused by the
  core's `registerDevice` rules.
- Installing hooks restarts the listener, so every registered device
  leaves. A hold it owned ends with what was said, as on macOS
  `restartListener`.
- `showWindow` from a client does nothing yet. It also does nothing from a
  pad, because the runtime has no window event for it.
- Hand checks on a real Windows 11 and Ubuntu (deb and AppImage) are left
  for the maintainer (DESIGN v2.63 G, `docs/community-testing.md`).
