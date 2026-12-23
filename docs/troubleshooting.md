# Troubleshooting

*[← Back to README](../README.md) · [All docs](../README.md#documentation)*

Remote Control problems (text not typing into the target app, no voice
read-back, testing the listener with curl) have their own section in
[Remote Control mode](remote-control.md#troubleshooting-remote-control).

**`swift build` says "PowerUp needs its Rust core" or "does not contain a
binary artifact".** The Rust core's bridge hasn't been built yet. Run
`./scripts/build-core.sh debug` (it needs [Rust](https://rustup.rs) and a
full Xcode install), then build again. `./scripts/build.sh` does this for
you.

**My dictation comes out as gibberish, the wrong words, or the wrong
script.** Almost always a recognition-language mismatch: **Settings → Voice →
Speech Recognition** must be set to the language you're actually speaking
(e.g. English (United States)). Also make sure **On-device recognition** is
off — the on-device engine is noticeably less accurate. And check **System
Settings → Sound → Input**: if a Bluetooth headset mic was auto-selected, its
telephone-quality audio hurts recognition badly — the Mac's built-in mic
usually transcribes better.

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
pinned to that controller and waits for it (the sidebar says so too). Pick
the controller you are holding, or **Automatic**
(the most recently connected controller). See
[Buttons & controls](controls.md#one-controller-one-microphone-one-speaker).

**My pedal's F13 does nothing.** Check four things:

1. **Settings → Devices → Pedals and Macro Keys** is turned on, and it shows
   "Listening for F13–F20".
2. PowerUp is allowed under **System Settings → Privacy & Security → Input
   Monitoring**. Quit and reopen PowerUp after you allow it.
3. The pedal really sends F13–F20, not F21–F24, which macOS can't see.
4. No ⌘, ⌃ or ⌥ is held: an F-key pressed with one of them is ignored.

A rebuilt app that isn't stably signed loses the permission; see
`scripts/setup-signing.sh`. To reset the permission and be asked again:
`tccutil reset ListenEvent com.powerup.claudepad`.

**My profile file doesn't show up.** Open **Settings → Plugins** and press
**Rescan**. A file that didn't load is listed by name with the reason, such
as invalid JSON, a missing field or an id that is already taken. See
[Device profile files](profiles.md).

**PowerUp says it can't find the `claude` binary.** Open **Settings →
General** and set the "Claude binary path" override to the output of
`which claude` (or `command -v claude`) run in the same shell you normally
use it from.

**Nothing happens when I launch the app / permissions seem broken.** Make
sure you launched the built `.app` bundle with `open build/PowerUp.app`
rather than running the executable inside it directly — TCC (permissions)
tracks the bundle identity, and running the raw binary will misattribute or
silently deny permission requests.

**Settings → Remote shows Accessibility red even though System Settings shows
PowerUp enabled.** The System Settings toggle is stale: macOS binds the grant
to the app's exact code signature, and an ad-hoc-signed build gets a *new*
signature on every rebuild — so the listed entry refers to a previous build
and no longer applies (PowerUp's red dot is telling the truth). The fix, once:

```sh
./scripts/setup-signing.sh                            # stable identity (one password dialog)
./scripts/build.sh                                    # rebuild, now stably signed
tccutil reset Accessibility com.powerup.claudepad     # clear the stale entries
open build/PowerUp.app                                # grant once — it now sticks forever
```

See [stable signing](remote-control.md#accessibility--stable-signing-persistent-permissions)
for the background. (cmux targets never need Accessibility at all.)
