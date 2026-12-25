# macOS ↔ Windows/Linux parity table

Every part of the macOS app's window, its Settings drawers and its menus,
matched with the Windows/Linux (Tauri) app. This table is spec #103's
acceptance checklist: before a release, run the **Check** column by hand on
Windows and on Linux. The macOS app is the reference; [DESIGN.md](../DESIGN.md)
v2.37 and the later Tauri addenda (through v2.72) say how each piece is
built. Since v2.72 ([ADR 0019](adr/0019-device-first-main-window.md)) both
windows have the same Device first layout: a status header with the device
chips, the device picture with the Selected button card beside it, the
prompt bar, and a footer whose entries open Settings as a drawer on the
right.

Status:
- **Done**: works the same way.
- **Differs**: works, with the difference noted.
- **Not yet**: planned; the step that brings it is named.
- **N/A**: has no meaning on this system.

## Main window

| macOS | Windows/Linux | Status | Check |
|---|---|---|---|
| Status header: the status dot and word, then one line "<controller> · <battery> → <target>" with the controller's help as its tooltip | Same header | Done (DESIGN v2.72 A) | Ready → Listening → Claude is working → Speaking; while an approval waits the dot has a ring; with no controller the tooltip says "pair one in Settings → Devices" |
| The line's target (Built-in / ACP agent / Remote target) | Same, at the end of the line | Done | Shows "→ Built-in" with Claude Code and "→ Built-in · opencode" with that ACP agent; in remote mode "→ Remote · cmux ws 3", "→ Remote · WindowsTerminal" or "→ Remote · frontmost" |
| The line's controller and battery; the in-use device chip's battery gauge | Same | Done (DESIGN v2.64, v2.70; a DualSense reports its battery. On Windows an Xbox pad shows a band, 10, 30, 65 or 100%, never with a bolt, or "Wired" on a cable. On Linux a pad read through evdev shows its kernel power supply's percent, a DualSense without the udev rule included; a pad without one, such as a wired xpad pad or many generic pads, still shows "--%" on its chip and no battery in the line) | Pad name appears when it connects; with a DualSense the gauge shows a percent within a moment, a bolt while it charges, amber under 35% and red under 15%. On Windows an Xbox pad over USB shows "Wired", and over the wireless adapter or Bluetooth a band. On Linux an xpadneo or wireless xpad pad shows a percent |
| Device chips: one per profile shown (DualSense, Xbox, Other gamepad, Macro Pad, Media Remote, Keyboard, a registered device in the slot), each with its state in words | Same chips, a radio group with the arrow keys, plus a chip for each profiles-folder file and each connected registered device (DESIGN v2.63 D) | Differs: the Media Remote chip says "Unavailable here" on Wayland, and the Keyboard chip where the desktop has neither X11 nor the Global Shortcuts portal; each loaded profile file gets a chip (the macOS window shows the built-ins, the active registered device, and a file profile's chip only while a controller uses it) | Pick Xbox while a DualSense is in use: the picture changes and the DualSense still drives; drop a valid profile file, Rescan: its chip shows its default layout, and turning it off in Plugins hides it |
| Session strip: project, focus, model, effort, permission, cost (hidden when empty) | Same strip | Done (DESIGN v2.58 for the focus chip) | Effort "max" reads "ultra"; bypass is red; the cost shows dollars after a Claude turn; with the hooks installed and Cycle Session Focus mapped, focus a session: the chip names its folder |
| Project chip: one click opens the folder picker; "Choose Project Folder…" in amber with no project | Same | Done | Click it: the folder dialog opens; pick a folder and the chip names it |
| Remote Accessibility warning banner, with Open Where Input Goes | — | N/A: no Accessibility permission here; Settings → Where Input Goes says under each target kind whether it works | |
| Permission banner (Allow → Confirm when armed); drawn at the top of the drawer while one is open | Banner under the header; moved into the drawer's head while one is open | Done (DESIGN v2.67: an ACP agent's request; ✕ approves it, a button mapped to Reject denies it, and ○ (Interrupt) cancels it with the turn. DESIGN v2.72 F.4) | With an ACP agent, a tool call shows the banner; a destructive request: Confirm on the second press; open Settings → Voice, then trigger a request: the banner shows in the drawer and Allow works |
| The picture (an illustration of the device, DESIGN v2.73; click a control; a dashed outline on a control with no action; the light-bar strips follow the light bar for the slot's DualSense) | The same picture, from the core's Pictures | Done; Macro Pad shows F13–F20 on macOS and F13–F24 here | Click ✕ (or A) on the picture, change its action, press it; turn the light bar off: the strips beside the touchpad go grey |
| The note above the picture: Turn On for the keys, the pinned-away note, the pairing steps | Same | Done (DESIGN v2.72 C.1) | Turn off Use F13–F24 keys and pick Macro Pad: the note offers Turn On; pin a pad and unplug it: the note says so; with no controller the pairing steps name this system's Bluetooth settings |
| Show as list / Show picture | Same | Done | Show as list lists the same controls; a screen reader (Narrator, Orca) reads each one's name and action |
| Selected button card: What it does, Start from, Send now, the empty-prompt warning, the action's help line, Reset to Defaults | Same card | Done | Set a control to Send Prompt…: the box fills with "Continue"; clear it: the warning shows and Send now is off; the help line under the menu changes with the control mode |
| Keyboard (your shortcuts): Record Shortcut, the list with keycaps, the Selected button card's Record Again, Name, status line and Remove Shortcut (ADR 0020, DESIGN v2.74) | Same editor, the same refusals and status words from the core | Differs: on Wayland the desktop binds every recorded shortcut and has the final say on its keys (the line names them; Ask Again after Decline); Ctrl+Alt with a character key is refused on Windows (AltGr); the Tauri app also ends recording on a click elsewhere | Record ⌃⌥P / Ctrl+Alt+F9, give it Talk to Claude: hold it in another app, let go: the words are sent; try ⌘C / Ctrl+C: refused with why; lock the screen while holding: the recording ends |
| Test buttons (presses shown, nothing sent; off when a drawer opens or the window goes) | The same switch, line and lit controls | Differs: on Media Remote, a key left at None doesn't light on Windows and Linux (the app only hears the keys it takes, DESIGN v2.62 B) | Turn it on, press R2 then L2: both light, "Would cancel both recordings", nothing recorded, no rumble; open a drawer: it is off |
| "Uses: <profile> — <reason>" and Profile for this controller under the picture (a matching profile file, a pick by hand, the built-in profile; DESIGN v2.61) | The same line and menu, from the core's `pad_profile` and its reason | Differs: macOS matches only a file's `namePattern` and `productCategory` (GameController gives no ids); on Windows only a DualSense has ids; the macOS menu is hidden for a registered device | Drop a file whose `match` holds for your pad and whose controls name `element`s, press Rescan: the line says "Matched <file> by …" and its buttons do the file's actions; pick Other gamepad: "Picked by hand", and it stays after a reconnect |
| Quick switches: Speak Claude's replies, Light bar, Haptic feedback, Presses go to › | Same | Done (DESIGN v2.72 D) | Turn off Speak Claude's replies: Settings → Voice shows it off too; Presses go to opens Where Input Goes |
| Last reply card (what Replay speaks; "Replying…" with the live text; Replay/Stop) | Same card in the aside | Done (DESIGN v2.59) | Send a prompt: "Replying…" while it streams, then "Last reply"; Replay reads it, Stop while speaking; with the hooks installed a remote Stop fills it with "From the Claude Code session in your terminal."; switching the control mode empties it |
| Inline Markdown in the Last reply card | Bold, italics, code, strikethrough, links (titles, `<…>` and bare addresses), references, images as their text | Differs: one level only, so a style inside a style (`**a *b* c**`, a link in bold) shows as typed, where macOS nests them; rarer named references (`&frac58;`) show as typed (DESIGN v2.64 D). On both apps only a web link opens | `**bold**` and `` `code` `` render; clicking an https link opens the default browser, and Enter on it when focused; a `file:` or `mailto:` link does nothing |
| No-project card | Project bar with Choose… and a path box | Done | Choose… opens the folder dialog |
| Activity feed in the aside, always open (the last 20 presses, where each went, hook statuses, errors outside a press) | Same, under the Last reply card | Differs: an unmapped F13–F24 key says "has no job yet", because this app takes all twelve keys (a Mac's tap only listens, so it adds no line) | Press D-Pad Up: "D-Pad Up · Send prompt → sent … to Claude Code"; press the PS button: "has no job yet"; in remote mode a press names the target ("cmux ws 3"); with the hooks installed a remote Stop adds "Claude Code · <folder> → finished"; a path that isn't a folder in the project bar (Windows/Linux) or a Claude turn that ends with an error adds an amber "Claude Code · …" line |
| The keyboard shortcuts: in the prompt's placeholder, the mic's tooltip and the menus | The mic's and New Session's tooltips and the [Windows/Linux guide](windows-linux.md#keyboard-shortcuts) | Differs: no menu bar here | |
| Prompt bar: the prompt box (one to three lines; Enter sends, Shift+Enter new line), Interrupt, New Session, Send | Same | Done | |
| Mic button and push-to-talk banner | Same | Done (dictation on Windows and Linux) | Ctrl+D, speak, Ctrl+D: the words land in the box |
| Cancel by two holds (buzz) | Buzz plus a short notice | Differs: the notice is new here | Hold R2, press L2 |
| Footer: "Settings", then Devices, Voice, Where Input Goes, Feedback, Plugins | Same footer | Done (DESIGN v2.72 A.6) | Each entry opens its drawer, marked while it is open |

## Menus and shortcuts

| macOS | Windows/Linux | Status | Check |
|---|---|---|---|
| ⌘N New Claude Session | Ctrl+N, New Session button | Done | |
| ⌘D Dictate to Prompt Box | Ctrl+D, mic button | Done | |
| ⇧⌘D Talk to Claude | Ctrl+Shift+D | Done | |
| ⌘↩ Send prompt box | Ctrl+Enter (and Enter) | Done | |
| ⌘, and Settings… open the last drawer used (Devices the first time); a closed window reopens first | Ctrl+, and the footer entries | Done (DESIGN v2.72 F) | Press it twice: the second press keeps the drawer open |
| Escape closes the drawer (not while an input method composes, not with a panel open) | Same (not while an input method composes) | Done | Type `nihao` with Pinyin in a drawer's text box and press Escape: the candidates close, the drawer stays |
| App menu, window menus | The system's own window controls | N/A | |
| — (no tray on macOS) | Tray: Start/Stop Listening, Speak Replies, Show PowerUp, Quit PowerUp | Done | Closing the window keeps PowerUp in the tray; Quit ends it |

## Settings

Settings is one drawer at a time, opened from the footer. There is no
Buttons drawer (the editor is in the main window) and no General drawer
(its rows are in Where Input Goes).

| macOS drawer → group | Windows/Linux | Status | Check |
|---|---|---|---|
| Devices → Controller, Microphone and Speaker | Same order | Done (DESIGN v2.66: an unplugged Output pick falls back to the default, with a note under the picker and in the transcript file) | Pin, disconnect, return (ADR 0013) with two pads; pin a USB headset as Output, unplug it: the note shows and replies play on the default; plug it back in and open Devices again (or wait about 30 s): replies move back |
| Devices → Controller: Pair a Controller (always shown) and the pairing steps | Same rows | Done (Linux: off with a `bluetoothctl` hint when no Bluetooth panel is installed) | Open Bluetooth Settings opens Bluetooth & devices (Windows) or the desktop's Bluetooth panel (Linux) |
| Devices → Input level meter | Same bar under Input | Done | Speak: the bar moves; close the drawer or hide the window: the microphone indicator goes away |
| Devices → Play Test Sound | Same button beside Output | Done (DESIGN v2.66) | Pick a speaker that isn't the default and press it with spoken replies off: the phrase plays on that speaker |
| Devices → Registered Devices | Same group (DESIGN v2.63) | Differs: a trusted device that isn't connected also has Remove, which takes its trust back | Run `docs/examples/fake-pedal.py` with the token: it is listed and in the Controller menu; pick it, press: refused with the feed line until you turn on May start the microphone; quit the script: the row says "— not connected", Remove takes it away |
| Devices → Macro Pad (F13–F20) | Devices → Macro Pad (F13–F24, global shortcuts) | Done, off by default | Turn on: F13 holds to talk, even with the window in the background |
| Devices → Keyboard (the Keyboard Shortcuts switch, "{n} recorded, {m} on.", Show Shortcuts) | Same group (DESIGN v2.74 E.5, v2.75) | Differs: unavailable (said on the switch) where shortcuts can't work | Turn it off: every shortcut reads "Shortcuts are off" and other apps get the keys; Show Shortcuts closes the drawer and picks the chip |
| Devices → Media Remote | Same group (global shortcuts, DESIGN v2.62) | Differs: Windows and X11 only (Wayland and no display: unavailable, said on the switch); no Accessibility prompt; a key the desktop keeps is named under the switch | Turn on and give Play/Pause an action: it runs it and your music doesn't pause; Volume Up, left at None, still changes the volume; on Wayland the switch is off with the reason |
| Voice → Reading Replies Aloud (on, voice, rate, length, Test Voice) | Same | Done (Windows: SAPI; Linux: speech-dispatcher) | Test Voice speaks |
| Voice → Summarize long replies | Same toggle and note (DESIGN v2.65) | Differs: a cancelled or timed-out summary's `claude` is stopped (macOS lets it run on), on Windows with its whole process tree, the `node` under `claude.cmd` included (DESIGN v2.69); a summary that arrives after spoken replies went off is dropped | Turn it on, ask for a long answer: a one-to-two-sentence summary is spoken and "Summary: …" is in the transcript file; Replay reads the full reply; set `summaryModel` to `no-such-model` in the config file and restart: a long reply is spoken in full |
| Voice → Voice Quality (system voice settings) | — | N/A | |
| Voice → Listening (language, on-device) | Language and whisper.cpp models with Download | Differs: always on-device | Download shows progress |
| Where Input Goes → Control Mode (the Built-in and Remote cards) | Same cards | Done | Pick Remote: the Remote groups replace the Built-in ones |
| Where Input Goes → Send To, Accessibility (Remote) | Where Input Goes → Send To (kind, window or program name, cmux workspace, Press Enter) | Differs: the target kinds depend on the system (DESIGN v2.56 E); no Accessibility permission, a note under each kind instead | Remote Control with Whatever is in front: Approve presses Enter in the terminal, Cycle Permission Mode presses Shift+Tab |
| Where Input Goes → Accessibility prompt | Linux: Where Input Goes → On This Desktop (what this desktop allows, Use cmux, the uinput consent) | Differs: per desktop (the probe matrix in the [guide](windows-linux.md)) | On Sway: the unsupported message and Use cmux; on GNOME Wayland: the portal prompt, then typing |
| Where Input Goes → Claude Code Hooks (the listener's line with Local Listener ›, the Claude Code settings folder, the hooks) | Same group: the listener's line, the Claude Code settings folder (Choose…, a typed path, Use Default, the CLAUDE_CONFIG_DIR hint, Remove From Old Folder), hooks line, Install Claude Code Hooks, Remove Hooks | Differs: the folder can also be typed, because the Linux dialog hides dot-folders (v2.71 E) | Install, start a new Claude Code session in the project folder, send a prompt: the bar goes amber, then the reply is spoken; Remove takes out only PowerUp's entries. Choose another folder: the note names its settings.json, Install writes only there, and the old folder reads "out of date there" until Remove From Old Folder |
| Where Input Goes → Harness (Claude Code / ACP agent; Built-in) | Same: Harness, Agent and Custom command (DESIGN v2.67) | Differs: a bare custom command name is looked up on PATH (so an npm `.cmd` shim works); macOS runs it as typed | Choose ACP agent → opencode: a prompt streams a reply, the session strip shows the model and tokens; Custom command runs by full path and by a bare name on PATH |
| Where Input Goes → Project (Choose…, recents) | Same, with a path box | Done | Switch moves between recent folders |
| Where Input Goes → Starting Settings (Model, Effort, Model Cycle, Permission Mode, Claude Binary) | Same | Done | |
| Where Input Goes → Session (New Session) | Same | Done | |
| Feedback → Light Bar Now, Controller Feedback (Haptics, Light bar) | Same | Done | Only the slot's pad lights up |
| Plugins (profiles and harnesses, on/off, why one is unavailable; the profiles folder's path, Show Folder, Rescan) | Same inventory and the same Profiles header (DESIGN v2.60) | Done; the ACP harnesses switch on and off as on macOS (DESIGN v2.67); a registered device is listed, but its "May start the microphone" switch is only in Devices → Registered Devices | Turn Xbox off: its device chip goes; on Wayland, Media Remote shows why it is unavailable; turn opencode off: it leaves Where Input Goes → Harness → Agent unless chosen; drop a broken `.json` in the profiles folder and press Rescan: its error shows; Show Folder opens the folder |
| Plugins → Local Listener (running or stopped, Port, Token with Copy, Copy curl Test) | Same group: the listener dot, Port, Token with Copy | Differs: there is no Copy curl Test (DESIGN v2.63 E) | Change Port: the dot comes back green on the new port and installed hooks follow it |
| Prompt box: Send Prompt Box with an empty box presses Enter in the target (remote mode) | Same | Done | Remote mode: dictate with L2, then L1 with the box empty: the words are sent there and the Activity feed says "L1 … → pressed Enter in …" |
| Dictate to Prompt Box types into the target without Enter (remote mode) | Same | Done | Remote mode: hold L2, speak: the words appear in the terminal, not sent, and the Activity feed says "L2 Trigger · Dictate → typed "…" into …" |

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
