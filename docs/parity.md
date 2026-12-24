# macOS ↔ Windows/Linux parity table

Every screen, card and menu item of the macOS app, matched with the
Windows/Linux (Tauri) app. This table is spec #103's acceptance checklist:
before a release, run the **Check** column by hand on Windows and on Linux.
The macOS app is the reference; [DESIGN.md](../DESIGN.md) v2.37 and the
later Tauri addenda (through v2.71) say how each piece is built.

Status:
- **Done**: works the same way.
- **Differs**: works, with the difference noted.
- **Not yet**: planned; the step that brings it is named.
- **N/A**: has no meaning on this system.

## Main window

| macOS | Windows/Linux | Status | Check |
|---|---|---|---|
| Mode chip (Built-in / ACP agent / Remote target) | Header, first chip | Done | Shows "Built-in" with Claude Code and "Built-in · opencode" with that ACP agent; in remote mode "Remote · cmux ws 3", "Remote · WindowsTerminal" or "Remote · frontmost" |
| Focus chip (remote read-back focus) | Header chip after the mode chip | Done (DESIGN v2.58) | With the hooks installed and Cycle Session Focus mapped, focus a session: the chip names its folder |
| Controller chip: name, dot, battery | Header chip: name, tooltip and battery gauge | Done (DESIGN v2.64, v2.70; a DualSense reports its battery. On Windows an Xbox pad shows a band, 10, 30, 65 or 100%, never with a bolt, or "Wired" on a cable. On Linux a pad read through evdev shows its kernel power supply's percent, a DualSense without the udev rule included; a pad without one, such as a wired xpad pad or many generic pads, still shows "--%") | Pad name appears when it connects; with a DualSense the gauge shows a percent within a moment, a bolt while it charges, amber under 35% and red under 15%. On Windows an Xbox pad over USB shows "Wired", and over the wireless adapter or Bluetooth a band. On Linux an xpadneo or wireless xpad pad shows a percent |
| Status pill | Header pill | Done | Ready → Listening → Claude is working → Speaking |
| Model, effort, permission chips | Header chips | Done | Effort "max" reads "ultra"; bypass is red |
| Cost chip (hidden when not reported) | Header chip | Done | Shows dollars after a Claude turn |
| Remote Accessibility warning banner | — | N/A: no Accessibility permission here; Settings → Remote says under each target kind whether it works | |
| Permission banner (Allow → Confirm when armed) | Banner under the header | Done (DESIGN v2.67: an ACP agent's request; ✕ approves it, a button mapped to Reject denies it, and ○ (Interrupt) cancels it with the turn) | With an ACP agent, a tool call shows the banner; a destructive request: Confirm on the second press |
| Last reply card (what Replay speaks; "Replying…" with the live text; Replay/Stop) | Same card under the header | Done (DESIGN v2.59) | Send a prompt: "Replying…" while it streams, then "Last reply"; Replay reads it, Stop while speaking; with the hooks installed a remote Stop fills it with "From the Claude Code session in your terminal."; switching the control mode empties it |
| Inline Markdown in the Last reply card | Bold, italics, code, strikethrough, links (titles, `<…>` and bare addresses), references, images as their text | Differs: one level only, so a style inside a style (`**a *b* c**`, a link in bold) shows as typed, where macOS nests them; rarer named references (`&frac58;`) show as typed (DESIGN v2.64 D). On both apps only a web link opens | `**bold**` and `` `code` `` render; clicking an https link opens the default browser, and Enter on it when focused; a `file:` or `mailto:` link does nothing |
| No-project card | Project bar with Choose… and a path box | Done | Choose… opens the folder dialog |
| Sidebar: Controls card (the button layout) | Settings → Buttons | Differs: no sidebar | |
| Activity feed in the main pane, always open (the last 20 presses, where each went, hook statuses, errors outside a press) | Same, under the Last reply card | Differs: an unmapped F13–F24 key says "has no job yet", because this app takes all twelve keys (a Mac's tap only listens, so it adds no line) | Press D-Pad Up: "D-Pad Up · Send prompt → sent … to Claude Code"; press the PS button: "has no job yet"; in remote mode a press names the target ("cmux ws 3"); with the hooks installed a remote Stop adds "Claude Code · <folder> → finished"; a path that isn't a folder in the project bar (Windows/Linux) or a Claude turn that ends with an error adds an amber "Claude Code · …" line |
| Sidebar: Keyboard hints card | [Windows/Linux guide](windows-linux.md#keyboard-shortcuts) | Differs: in the docs, not on screen | |
| Sidebar: Pairing hint card | Settings → Devices (no controller) and Buttons | Differs: in Settings | Steps name this system's Bluetooth settings |
| Devices → Pair a new controller (always shown) | Same row | Done (Linux: off with a `bluetoothctl` hint when no Bluetooth panel is installed) | Open Bluetooth Settings opens Bluetooth & devices (Windows) or the desktop's Bluetooth panel (Linux) |
| Sidebar: Pinned controller away card | Controller chip tooltip and Devices note | Differs: no card | Pin a pad, unplug it: the note says so |
| Prompt box (one to three lines): Enter sends, Shift+Enter new line | Same | Done | |
| Mic button and push-to-talk banner | Same | Done (dictation on Windows and Linux) | Ctrl+D, speak, Ctrl+D: the words land in the box |
| Cancel by two holds (buzz) | Buzz plus a short notice | Differs: the notice is new here | Hold R2, press L2 |

## Menus and shortcuts

| macOS | Windows/Linux | Status | Check |
|---|---|---|---|
| ⌘N New Claude Session | Ctrl+N, New Session button | Done | |
| ⌘D Dictate to Prompt Box | Ctrl+D, mic button | Done | |
| ⇧⌘D Talk to Claude | Ctrl+Shift+D | Done | |
| ⌘↩ Send prompt box | Ctrl+Enter (and Enter) | Done | |
| ⌘, Settings | Ctrl+, and the ⚙ button | Done | |
| App menu, window menus | The system's own window controls | N/A | |
| — (no tray on macOS) | Tray: Start/Stop Listening, Speak Replies, Show PowerUp, Quit PowerUp | Done | Closing the window keeps PowerUp in the tray; Quit ends it |

## Settings

| macOS tab → section | Windows/Linux | Status | Check |
|---|---|---|---|
| General → Project (Choose…, recents) | General → Project | Done | Switch moves between recent folders |
| General → Harness (Claude Code / ACP agent) | General → Harness, Agent and Custom command (DESIGN v2.67) | Differs: a bare custom command name is looked up on PATH (so an npm `.cmd` shim works); macOS runs it as typed | Choose ACP agent → opencode: a prompt streams a reply, the header shows the model and tokens; Custom command runs by full path and by a bare name on PATH |
| General → Model, Effort, Model Cycle, Permission Mode | Same | Done | |
| General → Claude Binary | Same | Done | |
| General → Session (New Session) | Same | Done | |
| Devices → Controller, Input, Output | Same order | Done (DESIGN v2.66: an unplugged Output pick falls back to the default, with a note under the picker and in the transcript file) | Pin, disconnect, return (ADR 0013) with two pads; pin a USB headset as Output, unplug it: the note shows and replies play on the default; plug it back in and switch Settings tabs (or wait about 30 s): replies move back |
| Devices → Input level meter | Same bar under Input | Done | Speak: the bar moves; switch tabs or hide the window: the microphone indicator goes away |
| Devices → Play Test Sound | Same button beside Output | Done (DESIGN v2.66) | Pick a speaker that isn't the default and press it with spoken replies off: the phrase plays on that speaker |
| Devices → Registered Devices | Devices → Registered Devices (DESIGN v2.63) | Differs: a trusted device that isn't connected also has Remove, which takes its trust back | Run `docs/examples/fake-pedal.py` with the token: it is listed and in the Controller menu; pick it, press: refused with the feed line until you turn on May start the microphone; quit the script: the row says "— not connected", Remove takes it away |
| Devices → Pedals and Macro Keys (F13–F24) | Devices → Pedals and Macro Keys (global shortcuts) | Done, off by default | Turn on: F13 holds to talk, even with the window in the background |
| Devices → Media Keys | Devices → Media Keys (global shortcuts, DESIGN v2.62) | Differs: Windows and X11 only (Wayland and no display: unavailable, said on the switch); no Accessibility prompt; a key the desktop keeps is named under the switch | Turn on and give Play/Pause an action: it runs it and your music doesn't pause; Volume Up, left at None, still changes the volume; on Wayland the switch is off with the reason |
| Settings → Plugins (profiles and harnesses, on/off, why one is unavailable; the profiles folder's path, Show Folder, Rescan) | Settings → Plugins, the same inventory and the same Profiles header (DESIGN v2.60) | Done; the ACP harnesses switch on and off as on macOS (DESIGN v2.67); a registered device is listed, but its "May start the microphone" switch is only in Devices → Registered Devices | Turn Xbox off: its Buttons tab goes; on Wayland, Media Keys shows why it is unavailable; turn opencode off: it leaves General → Harness → Agent unless chosen; drop a broken `.json` in the profiles folder and press Rescan: its error shows; Show Folder opens the folder |
| Voice → Text to Speech (on, voice, rate, length, Test Voice) | Same | Done (Windows: SAPI; Linux: speech-dispatcher) | Test Voice speaks |
| Voice → Summarize long replies | Same toggle and note (DESIGN v2.65) | Differs: a cancelled or timed-out summary's `claude` is stopped (macOS lets it run on), on Windows with its whole process tree, the `node` under `claude.cmd` included (DESIGN v2.69); a summary that arrives after spoken replies went off is dropped | Turn it on, ask for a long answer: a one-to-two-sentence summary is spoken and "Summary: …" is in the transcript file; Replay reads the full reply; set `summaryModel` to `no-such-model` in the config file and restart: a long reply is spoken in full |
| Voice → Voice Quality (system voice settings) | — | N/A | |
| Voice → Speech Recognition (language, on-device) | Language and whisper.cpp models with Download | Differs: always on-device | Download shows progress |
| Buttons (DualSense, Xbox, Other gamepad, Keys, Media Keys) | Buttons (DualSense, Xbox, Other gamepad, Keys, Media Keys, then a tab for each profiles-folder file and each connected registered device, DESIGN v2.63 D) | Differs: Media Keys says "Unavailable" on Wayland; each loaded profile file gets a tab with its default layout (the macOS mapping window shows the built-ins, the active registered device, and a file profile's tab only while a controller uses it) | Rebind a button, press it; Media Keys shows six keys, all None; drop a valid profile file, Rescan: its tab shows its default layout, and turning it off in Plugins hides the tab |
| Buttons: the picture editor (click a control; Start from…, Send now, the empty-prompt warning; Show as list) | Buttons: the same picture and editor, from the core's Pictures | Done; Keys shows F13–F20 on macOS and F13–F24 here | Click ✕ (or A) on the picture, change its action, press it; Show as list lists the same controls |
| Buttons: Test buttons (presses shown, nothing sent; off when the tab or window goes) | Buttons: the same switch, line and lit controls | Differs: on Media Keys, a key left at None doesn't light on Windows and Linux (the app only hears the keys it takes, DESIGN v2.62 B) | Turn it on, press R2 then L2: both light, "Would cancel both recordings", nothing recorded, no rumble |
| Buttons: "Uses: <profile> — <reason>" and Profile for this controller (a matching profile file, a pick by hand, the built-in profile; DESIGN v2.61) | Buttons: the same line and menu, from the core's `pad_profile` and its reason | Differs: macOS matches only a file's `namePattern` and `productCategory` (GameController gives no ids); on Windows only a DualSense has ids; the macOS menu is hidden for a registered device | Drop a file whose `match` holds for your pad and whose controls name `element`s, press Rescan: the line says "Matched <file> by …" and its buttons do the file's actions; pick Other gamepad: "Picked by hand", and it stays after a reconnect |
| Feedback → Haptics, Light bar | Same | Done | Only the slot's pad lights up |
| Remote → Control Mode, Target, Accessibility | Remote → Control Mode and Target (kind, window or program name, cmux workspace, Press Enter) | Differs: the target kinds depend on the system (DESIGN v2.56 E); no Accessibility permission, a note under each kind instead | Remote Control with Whatever is in front: Approve presses Enter in the terminal, Cycle Permission Mode presses Shift+Tab |
| Prompt box: Send Prompt Box with an empty box presses Enter in the target (remote mode) | Same | Done | Remote mode: dictate with L2, then L1 with the box empty: the words are sent there and the Activity feed says "L1 … → pressed Enter in …" |
| Dictate to Prompt Box types into the target without Enter (remote mode) | Same | Done | Remote mode: hold L2, speak: the words appear in the terminal, not sent, and the Activity feed says "L2 Trigger · Dictate → typed "…" into …" |
| Remote → Accessibility prompt | Linux: Remote → On This Desktop (what this desktop allows, Use cmux, the uinput consent) | Differs: per desktop (the probe matrix in the [guide](windows-linux.md)) | On Sway: the unsupported message and Use cmux; on GNOME Wayland: the portal prompt, then typing |
| Remote → Read-back (hooks, listener, Claude Code settings folder) | Remote → Read-back: listener dot, Port, Claude Code settings folder (Choose…, a typed path, Use Default, the CLAUDE_CONFIG_DIR hint, Remove From Old Folder), hooks line, Install Claude Code Hooks, Remove Hooks | Differs: the token row has Copy but there is no Copy curl Test (DESIGN v2.63 E); the folder can also be typed, because the Linux dialog hides dot-folders (v2.71 E) | Install, start a new Claude Code session in the project folder, send a prompt: the bar goes amber, then the reply is spoken; Remove takes out only PowerUp's entries. Choose another folder: the note names its settings.json, Install writes only there, and the old folder reads "out of date there" until Remove From Old Folder |

## Text and input (CJK, IME)

These are checked by hand on Windows and on Linux, in the prompt box.

1. Switch to a Chinese input method (Microsoft Pinyin on Windows; on
   Linux, IBus or Fcitx with Pinyin).
2. Type `nihao`, then pick 你好 from the candidates with Space or a
   number key.
   - While the candidates show, Enter must commit the text, not send the
     prompt.
   - After the text is committed, Enter sends.
3. Do the same with a Japanese input method (`nihongo` → 日本語), then a
   Korean one (`dkssud` → 안녕).
4. Paste the test string below. Every character must show (no boxes), the
   Chinese characters in Chinese glyph shapes, and nothing may be cut when
   it is sent and when it comes back in the reply.

Test string:

```
你好，世界：测试中文输入法。繁體中文：測試。日本語の入力をテストします。한국어 입력 테스트. Emoji 👍🏽 and Latin: déjà vu.
```

The rule that Enter waits while a composition is open (`isSendKey`:
`isComposing`, and key code 229 for older input methods) is in
`rust/powerup-app/ui/view.js` and tested under `node --test`.
