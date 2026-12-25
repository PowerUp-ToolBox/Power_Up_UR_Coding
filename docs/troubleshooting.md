# Troubleshooting

*[← Back to README](../README.md) · [All docs](../README.md#documentation)*

Remote Control problems (text not typing into the target app, no voice
read-back, testing the listener with curl) have their own section in
[Remote Control mode](remote-control.md#troubleshooting-remote-control).
On Windows and Linux, read-back problems (the listener dot, "out of
date", a port in use) are in
[Read-back on Windows and Linux](remote-control.md#read-back-on-windows-and-linux).

**`swift build` says "PowerUp needs its Rust core" or "does not contain a
binary artifact".** The Rust core's bridge hasn't been built yet. Run
`./scripts/build-core.sh debug` (it needs [Rust](https://rustup.rs) and a
full Xcode install), then build again. `./scripts/build.sh` does this for
you.

**My dictation comes out as gibberish, the wrong words, or the wrong
script.** Almost always a recognition-language mismatch: **Settings → Voice
→ Listening → Language you speak** must be set to the language you're
actually speaking (e.g. English (United States)). Also make sure **On-device
recognition** is off — the on-device engine is noticeably less accurate. And
check **System Settings → Sound → Input**: if a Bluetooth headset mic was
auto-selected, its telephone-quality audio hurts recognition badly — the
Mac's built-in mic usually transcribes better.

**Microphone or speech recognition isn't working / I denied the permission
prompt by mistake.** Reset the permissions and relaunch the app so macOS
asks again:

```sh
tccutil reset Microphone com.powerup.claudepad
tccutil reset SpeechRecognition com.powerup.claudepad
```

**The controller doesn't respond when PowerUp isn't the frontmost app.**
PowerUp explicitly enables background controller monitoring on launch, so
this should work out of the box. If it doesn't, try re-pairing the
controller: forget it in System Settings → Bluetooth, then hold PS + Create
to re-enter pairing mode and pair again.

**A controller is on but nothing responds (PowerUp shows "No Controller"),
or only one of two controllers works.** Only the controller in the
Controller slot does anything. Open **Settings → Devices**: if the
**Controller** menu shows a controller as "— not connected", the slot is
pinned to that controller and waits for it (the note above the picture says
so too). Pick the controller you are holding, or **Automatic** (the most
recently connected controller). See
[Buttons & controls](controls.md#one-controller-one-microphone-one-speaker).

**My pedal's F13 does nothing.** Check four things:

1. **Settings → Devices → Macro Pad** is turned on, and it shows
   "Listening for F13–F20".
2. PowerUp is allowed under **System Settings → Privacy & Security → Input
   Monitoring**. Quit and reopen PowerUp after you allow it.
3. The pedal really sends F13–F20, not F21–F24, which macOS can't see.
4. No ⌘, ⌃ or ⌥ is held: an F-key pressed with one of them is ignored.

A rebuilt app that isn't stably signed loses the permission; see
`scripts/setup-signing.sh`. To reset the permission and be asked again:
`tccutil reset ListenEvent com.powerup.claudepad`.

**Recording a shortcut, nothing happens ("Nothing arrived?").** Another
app or the system already holds that combination, so it never reaches
PowerUp's window. Free it in that app or in System Settings › Keyboard ›
Keyboard Shortcuts (Windows: the app's own settings; Linux: your desktop's
keyboard settings), or record another. The same goes for a shortcut whose
line says "Couldn't claim …: another app uses it."

**A recorded shortcut does nothing.** Check four things:

1. It has an action: a shortcut left at *Nothing* isn't taken from other
   apps ("Give it an action to turn it on.").
2. **Keyboard Shortcuts** in Settings → Devices → **Keyboard** is on.
3. Its line in the Selected button card says "On". "Couldn't claim …"
   means another app (or Windows) keeps it: record another.
4. On a Mac, no app has Secure Keyboard Entry on (Terminal › Secure
   Keyboard Entry, iTerm2 while it asks for a password, a password
   field): while it is, macOS may hold your shortcuts back, and the bar
   says so.

On Wayland the desktop has the final say: if you declined its dialog,
press **Ask Again** on the shortcut; if it chose other keys, the line
names them; "Your desktop hasn't given it a key yet" means setting one in
your desktop's keyboard settings. "Your keyboard layout has no key for …"
(X11 and macOS) means the current layout can't type that key: switch to a
Latin layout, or record another.

**My profile file doesn't show up.** Open **Settings → Plugins** and press
**Rescan**. A file that didn't load is listed by name with the reason, such
as invalid JSON, a missing field or an id that is already taken. See
[Device profile files](profiles.md).

**PowerUp says it can't find the `claude` binary.** Open **Settings → Where
Input Goes → Starting Settings** (with the Built-in card picked) and set the
Claude Binary override to the output of `which claude` (or
`command -v claude`) run in the same shell you normally use it from.

**Nothing happens when I launch the app / permissions seem broken.** Make
sure you launched the built `.app` bundle with `open build/PowerUp.app`
rather than running the executable inside it directly — TCC (permissions)
tracks the bundle identity, and running the raw binary will misattribute or
silently deny permission requests.

**Settings → Where Input Goes shows Accessibility red even though System
Settings shows PowerUp enabled.** The System Settings toggle is stale: macOS
binds the grant to the app's exact code signature, and an ad-hoc-signed
build gets a *new* signature on every rebuild — so the listed entry refers
to a previous build and no longer applies (PowerUp's red dot is telling the
truth). The fix, once:

```sh
./scripts/setup-signing.sh                            # stable identity (one password dialog)
./scripts/build.sh                                    # rebuild, now stably signed
tccutil reset Accessibility com.powerup.claudepad     # clear the stale entries
open build/PowerUp.app                                # grant once — it now sticks forever
```

See [stable signing](remote-control.md#accessibility--stable-signing-persistent-permissions)
for the background. (cmux targets never need Accessibility at all.)

## Windows

**"Windows protected your PC" when opening powerup.exe.** That is
SmartScreen: the build isn't code-signed yet. Choose **More info**, then
**Run anyway**. If there is no Run anyway, right-click `powerup.exe` →
**Properties**, tick **Unblock**, choose **OK** and open it again.

**The window is blank or doesn't open.** PowerUp draws its window with
Microsoft's WebView2 runtime, which comes with Windows 10 and 11 but can
be removed. Install the "Evergreen" WebView2 runtime from Microsoft and
open PowerUp again.

**"Dictation needs whisper.cpp's whisper-cli".** `whisper-cli.exe` must
sit next to `powerup.exe` (or in a folder on your PATH), with the `.dll`
files that came with it. Without the DLLs it fails to start.

**Nothing is heard when I dictate.** Open Windows **Settings → Privacy &
security → Microphone**, and turn on **Let desktop apps access your
microphone**. Then check the Input picker in PowerUp's Settings → Devices.

**PowerUp can't find `claude`.** It looks on your PATH and in the native
installer's `%USERPROFILE%\.local\bin`. Open a new PowerShell window and
run `claude --version`. If that works but PowerUp still can't find it,
set the path in Settings → Where Input Goes → Starting Settings.

**"Couldn't find the opencode command" (or npx).** With an ACP agent
chosen, PowerUp looks for opencode in `%USERPROFILE%\.opencode\bin` and
on your PATH, and for npm's `npx.cmd` on your PATH and in
`%APPDATA%\npm`. Open a new PowerShell window and run `opencode --version`
or `npx --version`. If a bridge starts and stops at once, `node` isn't
beside `npx`: reinstall Node.js. [Harnesses on Windows and
Linux](harnesses.md#windows-and-linux) has the details.

**A dev server or a browser that Claude started closed when I pressed
Stop.** On Windows, PowerUp ends a helper together with everything it
started, so no `node` or `cmd.exe` is left behind after Stop, New Session,
a harness switch or quitting. That includes what Claude's tools start
fresh: a dev server, `code .`, or a browser opened when none was running.
They also end when the session ends on its own. A browser or editor that
was already open isn't touched. On macOS these keep running. Start such a
program yourself, outside PowerUp, if it must outlive the session.

**A `node.exe` is left running after Stop.** If Windows refuses to group
a helper with its own helpers (usually because PowerUp was started from a
terminal or IDE that doesn't allow it), PowerUp still works, but stopping
Claude ends only `cmd.exe`. It then prints "PowerUp couldn't group a
helper's processes" once on its error output (run `powerup.exe 2>
powerup-log.txt` to see it). End the leftover in Task Manager, or start
PowerUp from the Start menu.

## Linux

**The DualSense's buttons work but its light bar and rumble don't, or
Settings → Devices says the controller can't be opened.** The udev rule
isn't installed, or the controller was connected before it was. Install it:

```sh
sudo cp /usr/share/powerup/udev/70-powerup-controllers.rules /etc/udev/rules.d/
sudo udevadm control --reload && sudo udevadm trigger
```

Then unplug the controller and plug it in again (or turn it off and on
over Bluetooth). With the AppImage, the rule is `packaging/linux/` in the
repository.

**"a recorder for the microphone" when I dictate.** PowerUp records with
`parecord`, `pw-record` or `arecord`, and none was found. On Ubuntu:
`sudo apt install pulseaudio-utils`.

**"Couldn't find the opencode command" (or npx).** With an ACP agent
chosen, PowerUp looks for opencode in `~/.opencode/bin` and on your PATH,
and for `npx` on your PATH (then `/usr/local/bin` and `~/.local/bin`). A
desktop menu may start PowerUp with a shorter PATH than your terminal's,
without nvm's folder. Then choose *Custom command* with npx's full path,
for example `/home/you/.nvm/versions/node/v22.12.0/bin/npx -y
@agentclientprotocol/claude-agent-acp`: the `node` beside it is found too.
[Harnesses on Windows and Linux](harnesses.md#windows-and-linux) has the
details.

**Replies aren't spoken.** PowerUp speaks through speech-dispatcher. Check
that `spd-say "hello"` speaks in a terminal; if the command is missing,
`sudo apt install speech-dispatcher`.

**Typing into another app does nothing on Wayland.** Settings → Where Input
Goes → On This Desktop says what your desktop allows. GNOME and KDE ask once
to allow it (the Remote Desktop portal). If you declined, run it again and
allow it. On Sway and other wlroots desktops, choose **Use cmux** there. The
virtual keyboard (uinput) is a last resort; read
[its warning](windows-linux.md#linux-what-works-on-which-desktop) first.

**The F13–F24 keys don't work.** On Wayland they go through the desktop's
Global Shortcuts dialog, which must be confirmed. Some desktops have
neither that nor X11; Settings → Devices then says the keys can't be used.

**A media key does nothing in PowerUp.** Check three things:

1. Settings → Devices → Media Remote is on, and the key has an action on the
   Media Remote picture (its chip at the top of the window). A key left at
   None is never taken, so it keeps its usual job.
2. You're on X11. Wayland doesn't let an app take only the keys you
   mapped, so the switch is off there and says why.
3. Settings → Devices doesn't say "Your desktop or another app keeps …". If
   it does, free that key in your desktop's keyboard shortcut settings
   (GNOME: Settings → Keyboard → Keyboard Shortcuts → Sound and Media),
   then turn the switch off and on.

