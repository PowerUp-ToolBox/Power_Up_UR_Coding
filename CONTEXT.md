# PowerUp

PowerUp turns physical input devices and a voice into a remote for AI coding
harnesses. This glossary is the one vocabulary shared by every implementation
(the Swift macOS app, the Rust daemon and device plugins, the wire protocol,
the docs). Implementation detail belongs in DESIGN.md and the ADRs, not here.

## Language

### Input

**Device**:
Any physical or virtual input source a person uses to drive PowerUp: a gamepad,
a foot pedal, a macropad, a headset, a phone, a protocol client. The host
computer's own keyboard is a device only for the shortcuts a person records
on it (the Keyboard, ADR 0020); otherwise it and the mouse always work and are
never selected or ignored.
_Avoid_: controller (as the umbrella), input, peripheral

**Controller**:
A device that provides controls a person presses: a gamepad, a foot pedal, a
macropad, a phone registered as a device. Also the name of the slot that
holds the one controller in use.
_Avoid_: gamepad (as the general term), pad, control device, input device

**Slot**:
One of the three roles a device can fill, each holding at most one device:
Controller (where presses come from), Input (the microphone), Output (the
speaker). A device in no slot is ignored.
_Avoid_: active device, selection, channel

**Input**:
The slot holding the microphone PowerUp listens to.
_Avoid_: mic device (when meaning the slot), voice source, recorder

**Output**:
The slot holding the speaker PowerUp speaks through.
_Avoid_: speaker device (when meaning the slot), playback, sink

**Audio device**:
A microphone or speaker. Always qualified with "audio" so it is never confused
with an input device.
_Avoid_: device (bare) when meaning a mic or speaker

**Input level meter**:
The bar under the Input picker in Settings → Devices that shows how loud the
Input microphone is. It runs only while the Devices drawer is open. It
measures and drops the audio: it never records.
_Avoid_: mic test, recording check, VU meter

**Profile**:
The description of a kind of controller as data: a stable id and the list of
controls it has. One profile covers every connected controller of that kind.
Only controllers have profiles.
_Avoid_: device definition, layout, schema, setup

**Profiles folder**:
The per-user folder PowerUp reads profile files from, at start-up and on
Rescan: `PowerUp/Profiles` under Application Support on macOS, `%APPDATA%`
on Windows and `$XDG_CONFIG_HOME` (else `~/.config`) on Linux. Only `.json`
files directly in it are read.
_Avoid_: plugins folder, profile library (the macOS class), config folder

**Element binding**:
A profile file control's `element` key: which standard gamepad button
(`south`, `right-trigger`, `guide`, …) the control is, so a gamepad that uses
the file reaches it. Only a file with at least one can attach to a gamepad.
_Avoid_: button mapping (that is an action binding), remap, element id

**Profile pick**:
The profile a person chose by hand for one controller, in the Profile
menu under the picture (`controllerProfiles`, by controller id). It comes before a profile file's
match, which comes before the built-in profile. Automatic is no pick.
_Avoid_: profile override, forced profile, pin (that is the Controller slot's)

**Picture**:
A built-in profile drawn as an original illustration of its device (DESIGN
v2.73): the body's art and one clickable shape per control, each with a
short label. The art lives as SVG in `assets/pictures/`; the core serves it
as data. The main window shows it (ADR 0019)
so a person can click a control to change its action. It is data about how a profile
looks, never a mapping. Registered devices and profile files have none.
_Avoid_: layout (the code uses it for a default mapping), diagram, image

**Plugin**:
A unit that adds a profile or an adapter to PowerUp. Official plugins ship
with the app; community plugins are designed to be installable later.
_Avoid_: extension, module, driver

**Control**:
One thing on a device a person can press, hold, move, or hit: a button, a
trigger, a stick axis, a key, a pedal. Identified by a stable string id within
its profile.
_Avoid_: button (as the general term), input, key (as the general term)

**Shortcut**:
A key combination a person records on the Keyboard (ADR 0020): ⌃, ⌥
or ⌘ (Ctrl, Alt or Win/Super) with one key. Each is a control with a stable
id (`shortcut-<n>`) and an action, works from any app, and has a press and a
release, so it can be held. PowerUp takes it from other apps only while it
has an action and the Keyboard Shortcuts switch is on (on Wayland, while it is
recorded). The fixed window shortcuts (⇧⌘D, ⌘↩, …) are not shortcuts in this
sense.
_Avoid_: hotkey (except for the OS service), keybinding, macro, chord (in
user-facing text)

**Macro Pad**:
The built-in device for the F13–F24 keys a foot pedal, a macro pad or a spare
keyboard sends, working beside the Controller slot. Its profile id is
`keyboard`, kept from before it had this name (DESIGN v2.75), so
`deviceMappings.keyboard` and `keyboardKeysEnabled` are the Macro Pad's.
_Avoid_: Keys, "the keyboard" (as its name; `keyboard` is only its id)

**Media Remote**:
The built-in device for the media keys (play/pause, next and previous track,
volume, mute) of a keyboard, a headset or a remote, beside the Controller
slot. Its profile id is `media-keys` (DESIGN v2.75).
_Avoid_: Media Keys (as the device's name; "media keys" still names the keys)

**Keyboard**:
The host computer's own keyboard as a device: its controls are the shortcuts
a person records (ADR 0020). Its profile id is `shortcuts`, never `keyboard`
(that is the Macro Pad), and code and DESIGN v2.74 call it the Shortcuts
device (DESIGN v2.75).
_Avoid_: Shortcuts (as the device's name), "the keyboard profile" (that is the
Macro Pad's id)

**Phase**:
Whether a control just began (pressed) or ended (released).
_Avoid_: state, event type, down/up

**Registered device**:
A controller a protocol client presents over the PowerUp protocol: it sends
a profile, then its controls' phases. It joins the Controller menu as
`Registered/<profile id>`, fills the Controller slot only when a person picks
it (Automatic never does), and leaves with its connection.
_Avoid_: virtual controller, plugin device, script pad

**Trust**:
A person's permission for a registered device's profile to start the
microphone (`trustedDeviceProfiles`, by profile id). Without it the device's
hold actions are refused; its other actions need none.
_Avoid_: pairing, authorization (that is the token's), allow-list

### Meaning

**Intent**:
A device-agnostic user request, such as begin voice capture, approve, cycle
model. The only vocabulary the app's dispatcher understands; every input
source ends up producing intents.
_Avoid_: command, event, action (when meaning an intent)

**Action**:
What a person assigns to a control in a mapping: push to talk, approve, cycle
model. An action becomes an intent when its control fires.
_Avoid_: controller action, command, binding

**Hold**:
An action that runs for as long as its control stays pressed and finishes on
release, such as push to talk. Whether an action is a hold is a property of
the action, not of the control.
_Avoid_: long press, press-and-hold, hold control

**Device chip**:
One of the main window header's chips, one per shown profile, that picks
which profile's picture the button editor shows. Its dot says whether that
device is in use, connected but not in use, or off. Picking a chip never
changes the Controller slot.
_Avoid_: device tab, device switcher, slot picker

**Settings drawer**:
The panel that slides in from the right of the main window with one
settings section: Devices, Voice, Where Input Goes, Feedback or Plugins
(ADR 0019). It replaces the Settings window and the Settings overlay. Done,
Escape or a click beside it closes it. Button mappings are not in a drawer:
the main window is the button editor.
_Avoid_: settings window, settings sheet, preferences, inspector

**Where Input Goes**:
The settings drawer that chooses what presses and voice drive: Built-in
mode (with its harness, project and starting settings) or Remote mode
(with its remote target and Claude Code's hooks). Remote and General were
two places before ADR 0019.
_Avoid_: Remote settings, General settings, routing, output (that is the speaker)

**Mapping**:
The per-profile table from control id to the action a person assigned it.
_Avoid_: binding, config (when meaning the table), keymap

**Test mode**:
The button editor's state in which each press still resolves to its
action and runs through the hold rule on a tracker of its own, and the
result is reported on screen, never dispatched: nothing is sent, recorded
or buzzed. It ends when a settings drawer opens or the window loses focus.
It is not "capture", which means voice capture.
_Avoid_: capture mode, capture-only mode, dry run, preview mode

**Activity feed**:
The in-memory list of the last 20 presses, each with its control, its
action, what it did and where it went (the harness or the remote target),
in remote mode the statuses Claude Code's hooks report, and the errors
made while no press was open (a session error, a microphone that failed).
It is never stored or sent. The transcript is the conversation, kept on
disk; the feed is what the buttons did and what went wrong. The main
window shows it, always open.
_Avoid_: log, history (the transcript is the history), event list

**Last reply card**:
The main window's card that shows exactly what Replay Last Reply would
speak: the newest built-in reply, or the focused remote session's Stop
reply. While a built-in turn streams it shows the live text, titled
"Replying…". Its button is Replay, or Stop while PowerUp speaks.
_Avoid_: chat, reply view, reply bubble

**Prompt box**:
The main window's small field (one to three lines) where typed and
dictated words wait to be sent: Dictate to Prompt Box puts words in it and
Send Prompt Box sends it. It is not a chat: nothing it sends is drawn.
_Avoid_: composer, chat box, input bar

**Transcript**:
Every note of a project's conversation (what was sent, replies, tool
lines, system notes and errors), kept in memory and in a per-project file
on disk; on macOS each new entry is also sent to protocol clients. The
main window doesn't draw it (ADR 0015).
_Avoid_: chat, scrollback, conversation view

**Built-in mode**:
The control mode in which PowerUp runs the harness itself. The same name on
every operating system.
_Avoid_: builtin, embedded, owned session

**Remote mode**:
The control mode in which PowerUp drives a harness session that already
exists elsewhere, by way of an injector. The same name on every operating
system.
_Avoid_: injection mode, external mode, attach mode

**Injector**:
The per-operating-system mechanism remote mode uses to deliver text to an
existing session: cmux, Accessibility typing, SendInput, X11 typing, the
Remote Desktop portal, the uinput virtual keyboard.
_Avoid_: target (when meaning the mechanism), backend, driver

**Remote target**:
Where remote mode delivers: a cmux workspace, a named app or window, or
whatever is in front. Chosen in Settings → Where Input Goes by its kind (`cmux`,
`app`, `frontmost`); which kinds work depends on the operating system and,
on Linux, the desktop.
_Avoid_: destination, injector (when meaning where)

**Hook relay**:
What a Claude Code hook runs to reach PowerUp's local listener with the
hook's event: on macOS the `powerup-hook.sh` script, on Windows and Linux
the app itself as `"<powerup>" hook-relay`. It never makes Claude wait,
and it exits quietly when PowerUp isn't running. Installed into Claude
Code's settings file only by Install Claude Code Hooks.
_Avoid_: hook script (on Windows and Linux), webhook, callback

**Claude Code settings folder**:
The folder whose `settings.json` Install Claude Code Hooks writes into:
Claude Code's home folder (`~/.claude`, on Windows `%USERPROFILE%\.claude`)
unless the person chose another in Settings → Where Input Goes → Claude
Code Hooks (the `claudeConfigDir` setting). `CLAUDE_CONFIG_DIR` is only ever a hint for it,
never read as the choice. Moving it reports hooks left in the old folder
as out of date there; it never moves them.
_Avoid_: config dir, Claude home (when a chosen folder is meant)

**Core**:
The logic of PowerUp written once, as a library every OS app compiles in:
intents, mappings, slots, harness adapters, sessions, configuration, the
protocol server.
_Avoid_: backend, daemon, engine

**Platform adapter**:
The per-operating-system code the core cannot contain: device input, speech
recognition, text to speech, audio devices, the injector.
_Avoid_: driver, provider, native layer

**Effect**:
What the core asks a platform adapter to do: start the harness, append a
transcript entry, inject text. The core decides; the platform only carries
it out, in order.
_Avoid_: command, callback, side effect (when meaning one of these)

**Harness**:
The AI coding agent PowerUp drives: Claude Code built in, or any agent
reached over the Agent Client Protocol.
_Avoid_: backend, agent (bare, when meaning the harness), model
