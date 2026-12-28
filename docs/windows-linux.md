# PowerUp on Windows and Linux (preview)

The Windows and Linux app is released as a Windows zip and a Linux
AppImage and deb ([Installing a release](#installing-a-release)). To set
one up from scratch, follow [Getting started on Windows](getting-started-windows.md)
or [on Linux](getting-started-linux.md). This page says what works on each
system and how to build it yourself. The
[parity table](parity.md) matches every part of the macOS window with its
counterpart here, and is the checklist to run before a release. Both apps
have the same Device first window (ADR 0019): a status header with the
device chips, the device picture with the Selected button card, the prompt
bar, and Settings as drawers opened from the bottom of the window.

## What works today

- The Last reply card, as on macOS: Claude's newest reply (shown as it
  streams, titled "Replying…"), which is also read aloud, with **Replay**,
  or **Stop** while PowerUp speaks. The window is not a chat: earlier
  replies, tool lines and notes are saved in each project folder's
  transcript file, not shown.
- The prompt box, one to three lines: Enter sends, Shift+Enter starts a new line, and Enter
  waits while an input method (Chinese, Japanese, …) is still composing.
- Dictation, on Windows and Linux: the mic button, the shortcuts below and
  a controller's talk triggers.
- Controllers on Windows: a DualSense, an Xbox pad or another gamepad, with
  the macOS app's default buttons. The newest one you connect is used
  (Automatic) unless you choose one in Settings → Devices. Only that one
  lights up and rumbles.
- Spoken replies, in a voice that fits each reply's language: Windows'
  own voices, and speech-dispatcher on Linux.
- Spoken summaries of long replies (Settings → Voice, off until you turn
  it on): a fast model writes a one-to-two-sentence summary through your
  `claude` login, and that is spoken instead; Replay reads the full reply
  ([Spoken summaries](voice.md#spoken-summaries--hear-the-conclusion-not-the-essay)).
- The button editor, always on screen: a picture of the pad with a device
  chip for each kind at the top of the window (picking a chip changes only
  the picture, never the controller in use). Click a control to change
  what it does in the **Selected button** card, or use **Show as list**.
  Each kind keeps its own layout, and **Reset to Defaults** brings back the
  built-in one. **Test buttons** lights each control you press and says
  what it would do, without sending anything; it turns off when you open a
  Settings drawer, switch to another window, or hide the window. Pairing
  steps for each kind of pad are above the picture while no controller is
  connected, and in Settings → Devices. **Quick switches** beside it turn
  spoken replies, the light bar and haptics on and off.
- Settings, along the bottom of the window (or Ctrl+,, which opens the last
  one you used): Devices, Voice, Where Input Goes, Feedback and Plugins.
  Each opens a drawer on the right; Escape, **Done** or a click beside it
  closes it.
- Settings → Devices checks your devices: a level meter under Input moves
  as you speak (it runs only while the drawer is open and keeps no
  audio), **Play Test Sound** speaks through the Output speaker you pick
  (Windows: SAPI's speakers; Linux: your PulseAudio or PipeWire ones), and
  **Pair a Controller** opens the system's Bluetooth settings.
- Pressing the other talk trigger while you hold one cancels the recording:
  nothing is sent, a short notice says so, and the pad buzzes twice.
- You can choose the project folder with the project chip at the top of
  the window (or **Choose…** in the project card while none is chosen),
  and download a speech model from Settings → Voice.
- The status header: the status, one line with the controller, its
  battery and where presses go, and under it the project, focus, model,
  effort, permission-mode and cost chips, as in the macOS app (the cost
  chip hides when the agent reports no cost).
- The Last reply card with inline formatting (bold, italics, `code`,
  links). A web link (`http` or `https`) opens in your default browser
  when you click it; any other link only shows its address when you hover
  over it. On Linux this needs `xdg-open` or `gio`, which every desktop has.
- The battery gauge on the in-use controller's device chip (the status
  line says the same in words). A DualSense shows its percent and
  a bolt while it charges. On Windows an Xbox pad shows one of four steps
  (10, 30, 65 or 100%, which is all XInput reports, and never a bolt), or
  "Wired" when it is plugged in by cable; an Xbox One or Series pad on USB
  always reads "Wired". On Linux any pad whose driver gives it a battery
  shows its percent, including a DualSense without the udev rule below
  and xpadneo or wireless xpad pads. A pad without one, such as a wired
  xpad pad or many generic gamepads, shows "--%".
- The permission banner, when an ACP agent asks: Allow becomes Confirm for
  a destructive request, which takes a second press. On the controller, ✕
  (Approve) allows it, pressed twice for a destructive request. ○ is
  Interrupt by default: it cancels the request and the agent's whole turn
  rather than denying just that tool. To deny one request and let the agent
  carry on, click Deny, or map a button to Reject on the picture. While a
  Settings drawer is open the banner shows at the top of the drawer.
  Claude Code asks in its reply instead.
- The Activity feed beside the picture, under the Last reply card, always
  open: the last 20
  controller and key presses, what each did and where it went ("D-Pad Up ·
  Send prompt → sent … to Claude Code", "PS Button · has no job yet"), and
  in amber any error no press caused. It is kept only while PowerUp runs.
  With the hooks installed, a remote session's statuses are in it too
  ("Claude Code · app → finished").
- The tray icon: Start/Stop Listening (talk to Claude, sent when you stop),
  Speak Replies, Show PowerUp and Quit PowerUp. Closing the window keeps
  PowerUp running in the tray, so a controller still works; quit from the
  tray.
- Foot pedals and macro pads that send F13–F24 (Settings → Devices →
  Macro Pad). They are off until you turn them on, because
  while they are on PowerUp takes those keys from every other app, even in
  the background. They work beside the controller in use; set what each
  key does by picking the Macro Pad chip at the top of the window (F13 holds to
  talk by default).
- Media keys (play/pause, next and previous track, volume up and down,
  mute) on Windows and on X11 (Settings → Devices → Media Remote, off
  until you turn it on). Only a key you give an action on the Media Remote
  picture is taken from other apps; the others keep playing music and
  changing the volume. On Windows a mapped volume key no longer shows the
  volume overlay. Your desktop may already keep some of these keys (GNOME
  and KDE on X11 often do): Settings → Devices names them, and you free
  them in the desktop's keyboard shortcut settings. Wayland doesn't let an
  app take only the keys you mapped, so media keys aren't available there.
- Your own keyboard shortcuts (the Keyboard chip; **Keyboard Shortcuts** in Settings →
  Devices → Keyboard turns them all off). Record one, such as
  Ctrl+Alt+F9, and give it an action: it then works in any app, holds
  included, so Ctrl+Alt+F9 can be Talk to Claude. A shortcut needs Ctrl,
  Alt or Win (Super on Linux). On Windows, Ctrl+Alt with a letter, digit
  or punctuation key is refused because it is AltGr there, and F12 can't
  be used. Locking the screen or sleeping ends a held one. See
  [Your own keyboard shortcuts](controls.md#your-own-keyboard-shortcuts).
- Your own profile files (docs/profiles.md): drop them in
  `%APPDATA%\PowerUp\Profiles\` on Windows or
  `~/.config/PowerUp/Profiles/` on Linux (`$XDG_CONFIG_HOME/PowerUp/Profiles/`
  when it is set). Settings → Plugins lists them, with the error of any
  that didn't load, and has Show Folder and Rescan; each gets a device
  chip. A file whose `match` holds for a connected pad, and whose controls
  name their `element`s, drives that pad; the line under the pad's picture
  says which profile the pad uses and why, and picks one by hand
  ([Which profile a controller uses](profiles.md#which-profile-a-controller-uses)).
  Linux reports a pad's vendor and product ids; on Windows only a DualSense
  has them, so an Xbox pad can match only by its name.
- Chinese, Japanese and Korean input: input methods compose in the prompt
  box, and Enter picks a candidate rather than sending.
- Remote Control: your words and buttons go into a Claude Code session you
  run yourself, in cmux or a terminal window (Settings → Where Input Goes).
  On Windows PowerUp types with SendInput; on Linux the table below says
  how.
- Read-back for Remote Control: with **Install Claude Code Hooks** in
  Settings → Where Input Goes → Claude Code Hooks, the light bar follows the
  remote session, its replies are spoken, and the focus chip shows a
  focused session. The button edits your Claude Code settings file after
  backing it up
  ([Read-back on Windows and Linux](remote-control.md#read-back-on-windows-and-linux)).
  If you start Claude Code with `CLAUDE_CONFIG_DIR`, choose the same
  **Claude Code settings folder** there first
  ([Another Claude Code settings folder](remote-control.md#another-claude-code-settings-folder)).
  On Windows, extract the zip before installing the hooks: the hooks name
  `powerup.exe`'s path, and a copy run from Explorer's zip view lives in a
  temporary folder. An AppImage registers the AppImage file itself, so
  moving it means installing the hooks again.

- Protocol clients ([protocol](protocol.md)): a script that says hello with
  the listener token (Settings → Plugins → Local Listener) sends intents and
  hears the status, the session and the transcript, as on a Mac. A device it
  registers joins the Controller menu, does nothing until you pick it, and
  can't start the microphone until you allow it in Settings → Devices →
  Registered Devices
  ([A script that registers a device](devices.md#a-script-that-registers-a-device)).

- ACP agents (Settings → Where Input Goes → Harness → ACP agent): opencode, the
  Claude Code and Codex bridges through `npx`, or a custom command, as on a
  Mac. Where PowerUp looks for them, and what it does to their PATH, is in
  [Harnesses on Windows and Linux](harnesses.md#windows-and-linux).
- Controllers on Linux: a DualSense (light bar and rumble need the udev
  rule below), an Xbox pad or another gamepad. If PowerUp isn't allowed to
  open a controller, Settings → Devices says so and points at the rule.

## Linux: what works on which desktop

On Linux the same feature can be possible, need your desktop's permission,
or be impossible, depending on the session. **cmux works everywhere**:
PowerUp drives it directly, with no typing into other windows, so it is the
first choice whenever it is installed. PowerUp checks the session when it
starts and says which of these applies (`powerup-linux-dev probe` prints the
same).

<!-- probe-matrix:begin (generated from Tests/Fixtures/linux/probe.json) -->
| Session | Typing into other apps | F13–F24 keys | Media keys | What PowerUp says |
|---|---|---|---|---|
| Ubuntu on Xorg (X11) | Yes (XTEST) | Yes (key grabs) | Yes (key grabs, mapped keys only) | PowerUp can type into other apps on this X11 desktop. |
| X11 started with startx from a console | Yes (XTEST) | Yes (key grabs) | Yes (key grabs, mapped keys only) | PowerUp can type into other apps on this X11 desktop. |
| GNOME on Wayland (GNOME 48 or later) | After your desktop's prompt (Remote Desktop portal) | Yes (Global Shortcuts portal) | No | PowerUp can type into other apps after you allow it: your desktop asks once each session (Remote Desktop). The F13–F24 keys go through your desktop's shortcut settings. |
| GNOME on Wayland, before GNOME 48 | After your desktop's prompt (Remote Desktop portal) | No | No | PowerUp can type into other apps after you allow it: your desktop asks once each session (Remote Desktop). The F13–F24 keys aren't available on this desktop. |
| KDE Plasma on Wayland | After your desktop's prompt (Remote Desktop portal) | Yes (Global Shortcuts portal) | No | PowerUp can type into other apps after you allow it: your desktop asks once each session (Remote Desktop). The F13–F24 keys go through your desktop's shortcut settings. |
| Sway (wlroots) | No: use cmux | No | No | This desktop doesn't let apps type into other windows, so PowerUp can't type here. cmux works everywhere: PowerUp drives it directly, with no typing needed. The F13–F24 keys aren't available on this desktop. |
| Sway with cmux installed | No: use cmux | No | No | This desktop doesn't let apps type into other windows, so PowerUp can't type here. cmux is installed, so PowerUp drives it directly: no typing needed. The F13–F24 keys aren't available on this desktop. |
| Sway with the virtual keyboard allowed | After you allow the virtual keyboard (uinput) | No | No | PowerUp types into other apps through its virtual keyboard (uinput), as you allowed. The F13–F24 keys aren't available on this desktop. |
| Sway with the virtual keyboard allowed but no udev rule | No: use cmux | No | No | PowerUp can't open /dev/uinput for its virtual keyboard. Add the udev rule from the Linux guide, then log out and back in. cmux works everywhere: PowerUp drives it directly, with no typing needed. The F13–F24 keys aren't available on this desktop. |
| Hyprland with its shortcuts portal | No: use cmux | Yes (Global Shortcuts portal) | No | This desktop doesn't let apps type into other windows, so PowerUp can't type here. cmux works everywhere: PowerUp drives it directly, with no typing needed. The F13–F24 keys go through your desktop's shortcut settings. |
| A Wayland display with no session type | No: use cmux | No | No | This desktop doesn't let apps type into other windows, so PowerUp can't type here. cmux works everywhere: PowerUp drives it directly, with no typing needed. The F13–F24 keys aren't available on this desktop. |
| XWayland: a Wayland session with DISPLAY set | After your desktop's prompt (Remote Desktop portal) | No | No | PowerUp can type into other apps after you allow it: your desktop asks once each session (Remote Desktop). The F13–F24 keys aren't available on this desktop. |
| A text console or SSH (unknown) | No: use cmux | No | No | No desktop session was found (no X11 or Wayland display), so PowerUp can't type into other apps. cmux works everywhere: PowerUp drives it directly, with no typing needed. |
| No session variables at all | No: use cmux | No | No | No desktop session was found (no X11 or Wayland display), so PowerUp can't type into other apps. cmux works everywhere: PowerUp drives it directly, with no typing needed. |
<!-- probe-matrix:end -->

Your own keyboard shortcuts work wherever the F13–F24 keys column says
yes: through key grabs on X11, and on Wayland through the same Global
Shortcuts portal, where the desktop binds every recorded shortcut and
shows which keys it chose.

Wayland can't match X11 by design: it has no way for an app to type into
other windows without the desktop's say (ADR 0009).

The "Typing into other apps" column is what Remote Control's typing target
kinds need. **Whatever is in front** works wherever the column says yes or
"after"; **A window or program** works only on X11, because Wayland can't
bring another app's window forward; **cmux** works on every row once cmux
is installed. Settings → Where Input Goes marks each kind the same way.

- **GNOME and KDE.** PowerUp types through the Remote Desktop portal. Your
  desktop asks you to allow it the first time, and PowerUp keeps the
  permission for later runs where the desktop allows. The F13–F24 keys
  and your recorded shortcuts go through the Global Shortcuts portal,
  which shows its own dialog to confirm them. A recorded shortcut's keys
  are only a suggestion there: the desktop may pick others, and the
  shortcut's line names them. Recording, removing or recording one again
  shows the dialog again; renaming one doesn't. If you declined, Ask
  Again on the shortcut shows it again.
- **Sway and other wlroots desktops.** Settings → Where Input Goes says
  typing is unsupported here, and offers **Use cmux** in one click.
- **The virtual keyboard (uinput).** A fallback for desktops without the
  portal. It is off unless you install its udev rule and turn it on in
  Settings → Where Input Goes → On This Desktop, because while it is on any
  program you run could type
  into every window. It can type only English (US) letters, digits and
  punctuation.
- **Bringing a window forward.** On Wayland, PowerUp can't bring another
  app's window forward; click into it first, or use cmux.

### Controller permissions (udev)

Xbox and other gamepads usually work as they are. For a DualSense's light
bar and rumble, PowerUp reads the controller's raw HID device, which needs
a udev rule (without it the buttons still work):

```sh
sudo cp packaging/linux/70-powerup-controllers.rules /etc/udev/rules.d/
sudo udevadm control --reload && sudo udevadm trigger
```

Then unplug the controller and plug it in again.
`powerup-linux-dev controller` prints every press and says if a device
can't be opened.

### Typing and the F13–F24 keys on X11

On X11, PowerUp types into other apps through XTEST, the same way remote
mode does on the other systems. It can type any character: one your layout
lacks goes through a spare key for a moment. Try it with
`powerup-linux-dev type --app gnome-terminal "hello"`, or leave out
`--app` to type into whichever window has the focus after three seconds.
The F13–F24 keys (Settings → Devices) and each recorded shortcut with an
action are grabbed from the X server while they are on. A shortcut whose
key your keyboard layout has no key for isn't grabbed, and says so. The virtual keyboard's
rule is `packaging/linux/71-powerup-uinput.rules`; install it the same way,
then log out and back in.

## Installing a release

Each release on GitHub has:

- **Windows:** `PowerUp-<version>-windows-x64.zip`. Unzip it anywhere and
  run `powerup.exe`; it needs Windows 10 or 11 with the WebView2 runtime,
  which both ship with.
- **Linux, deb (Ubuntu, Debian):** `sudo apt install ./PowerUp_<version>_amd64.deb`.
  The install prints how to add the controller rule; it never installs a
  udev rule by itself. The rules are in `/usr/share/powerup/udev/`.
- **Linux, AppImage (other distributions):** make it executable and run
  it. The rules are inside it, in `usr/share/powerup/udev/`; copy them
  from `packaging/linux/` in the repository instead if that is easier.

Each file has a `.sha256` beside it. Dictation's `whisper-cli` and speech
model are not in the packages (see [Setting up dictation](#setting-up-dictation)).

## Building it

You need Rust (rustup), and on Linux WebKitGTK 4.1
(`sudo apt install libwebkit2gtk-4.1-dev`). From the repository:

```sh
cd rust
cargo run -p powerup-app --release
```

The first time, paste the full path of your project folder into the bar at
the top and choose **Use This Folder**. Claude Code starts there.

Settings and transcripts are kept in `%APPDATA%\PowerUp` on Windows and
`~/.config/PowerUp` on Linux. The transcripts are saved there, one file per
project, but the window doesn't show them.

## Keyboard shortcuts

These are the macOS app's shortcuts, with Ctrl in place of ⌘:

| Shortcut | What it does |
|---|---|
| Ctrl+D | Dictate into the prompt box: press to start, press again to stop. Nothing is sent until you send it. |
| Ctrl+Shift+D | Talk to Claude: press to start, press again to stop, and what you said is sent at once. |
| Ctrl+Enter (or Enter) | Send the prompt box. |
| Ctrl+N | Start a new session. |
| Ctrl+, | Open Settings: the drawer you used last (Devices the first time). |
| Escape | Close the Settings drawer (not while an input method is composing). |

The mic's tooltip names Ctrl+D and the New Session button's names Ctrl+N.
Clicking the mic is the same as Ctrl+D. Pressing either shortcut, or the
mic, while a recording runs stops it.

## Setting up dictation

Dictation runs on your computer with [whisper.cpp](https://github.com/ggerganov/whisper.cpp);
nothing you say leaves the machine. It needs two things:

1. **whisper.cpp's `whisper-cli`.** On Windows, `whisper-cli.exe` comes
   in a whisper.cpp release. On Linux, build it from whisper.cpp (or use
   your distribution's package). Put it next to PowerUp or in a folder on
   your PATH.
2. **A speech model**, downloaded once from **Settings → Voice**. `small`
   (about 490 MB) hears better and `base` (about 150 MB) is quicker.
   Nothing is downloaded until you press **Download**.

If either is missing, the app says which one when you press the mic. If
nothing was heard, nothing happens: no empty prompt is sent.

On Linux the microphone is recorded with `parecord` (PulseAudio and
PipeWire both answer it), else `pw-record`, else `arecord`. Ubuntu's
desktop has `parecord` already; elsewhere it is in `pulseaudio-utils`. The
Input picker lists what `pactl` reports. Spoken replies use
speech-dispatcher's `spd-say`, installed on Ubuntu's desktop; elsewhere,
install `speech-dispatcher`.
