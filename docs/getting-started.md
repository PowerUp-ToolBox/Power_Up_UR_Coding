# Getting started

*[← Back to README](../README.md) · [All docs](../README.md#documentation)*

On Windows or Linux? See [Getting started on Windows](getting-started-windows.md)
or [Getting started on Linux](getting-started-linux.md).

## Requirements

- macOS 14 (Sonoma) or later.
- The `claude` CLI installed and logged in (`claude` should work from your
  Terminal). See the [Claude Code docs](https://docs.claude.com/claude-code)
  if you haven't set it up yet.
- Optionally, a game controller (see [Pairing a controller](#pairing-a-controller)).
  The DualSense (PS5) is what PowerUp is built and tested on; Xbox pads and
  other gamepads work too, with their own button names and layout. A
  controller is the best way to drive PowerUp, but not a requirement —
  dictation and every other control also work from the
  [keyboard and mouse](controls.md#no-controller-keyboard-and-mouse-cover-everything),
  and [shortcuts you record](controls.md#your-own-keyboard-shortcuts) (say
  ⌃⌥P held to talk) work in any app.
- A full Xcode install (the Command Line Tools alone are not enough: the
  build uses `xcodebuild`).
- [Rust](https://rustup.rs), installed with rustup. Part of PowerUp's logic
  lives in a Rust core that every build compiles; rustup fetches the exact
  compiler version on first use.

## Pairing a controller

Pair the controller in **System Settings → Bluetooth** like any Bluetooth
device. PowerUp shows the same steps above the device picture whenever no
controller is connected, and **Settings → Devices → Controller** has them
too (with a picker for your kind of pad), beside a **Pair a Controller**
row whose **Open Bluetooth Settings** button takes you straight to System
Settings → Bluetooth.

- **DualSense (PS5):** hold the **PS** button and the **Create** button
  (left of the touchpad) until the light bar flashes, then click
  **Connect** next to "DualSense Wireless Controller". A USB-C cable works
  too. A PS4 DualShock 4 pairs the same way (PS + Share) and uses the same
  layout.
- **Xbox:** turn the pad on with the **Xbox** button, then hold the small
  **pair** button on its top edge until the Xbox button flashes quickly, and
  click **Connect** next to "Xbox Wireless Controller". Only Bluetooth Xbox
  pads work with a Mac: the Xbox Series X|S controller and the later Xbox
  One controller. The original Xbox One controller (its Xbox button sits in
  the top plastic beside the bumpers) has no Bluetooth.
- **Any other gamepad:** put it in Bluetooth pairing mode as its manual
  says, then connect it. PowerUp works with any controller macOS recognizes
  as a game controller and shows its buttons as numbered buttons.

Each kind of controller has its own default layout
([Buttons & controls](controls.md#default-button-mapping)). Xbox pads and
other gamepads are checked by people who own them: the
[community testing checklist](community-testing.md) is how to help.

## Building

From the repository root:

```sh
./scripts/build.sh
```

This builds the Rust core (`./scripts/build-core.sh`), runs
`swift build -c release`, assembles `build/PowerUp.app`, writes its
`Info.plist`, and ad-hoc code-signs the bundle. It also renders the app icon:
`scripts/IconGen.swift` is compiled with `swiftc` and produces
`build/AppIcon.icns`, which is copied into the bundle's `Resources`. The
generated icon is cached across builds — if you edit `scripts/IconGen.swift`,
force a re-render with:

```sh
REGEN_ICON=1 ./scripts/build.sh
```

Working on the code? `swift build` and `swift test` need the Rust core built
first: run `./scripts/build-core.sh debug` once, and again after any change
under `rust/`. Without it the build stops with a message saying so.

When it finishes, launch the app **as a bundle**, not as a raw binary — this
matters because macOS ties microphone and speech-recognition permissions to
the app bundle's identity:

```sh
open build/PowerUp.app
```

## First run

The first time you use push-to-talk, macOS will prompt you for microphone and
speech-recognition permission — approve both, or push-to-talk won't work.
You'll also be asked to choose a project folder on first launch (the
directory PowerUp runs `claude` in); click **Choose Project Folder…** at
the top of the window.

Once a project folder is chosen, PowerUp spawns a persistent `claude` session
for you automatically the moment your first message is sent — typed, dictated
and then sent with ⌘↩, spoken with ⇧⌘D, or fired from a mapped controller
button. (Merely starting a dictation doesn't spawn anything.)

### What the window shows

PowerUp's window is not a chat. It is built around your device. You talk
to Claude with your voice, the controller or the small prompt box, and it
shows:

- **the status header** at the top: the status dot and word, one line
  with the controller, its battery and where your presses go (built-in or
  remote, and the target), and a **device chip** for each kind of device
  (DualSense, Xbox, Other gamepad, Macro Pad, Media Remote, Keyboard). Under it the session
  strip shows the project, model, effort, permission and cost chips;
- a **picture of the device**: click a button on it to change what it does,
  in the **Selected button** card beside it. **Show as list** lists every
  control instead, and **Test buttons** shows what each press would do
  without doing it
  ([Buttons & controls](controls.md#changing-a-button-on-the-picture));
- **Quick switches** for spoken replies, the light bar and haptics;
- the **Last reply card**: Claude's newest reply, which is also read
  aloud. While Claude is writing it shows the text so far ("Replying…").
  Its **Replay** button reads the reply again, and turns into **Stop**
  while PowerUp is speaking;
- the **Activity** feed: what each button press did and where it went,
  and any error;
- the **prompt bar** at the bottom, with the mic, Interrupt, New Session
  and Send;
- **Settings** along the bottom edge: Devices, Voice, Where Input Goes,
  Feedback and Plugins. Each opens a drawer on the right of the window;
  ⌘, opens the last one you used, and Escape or **Done** closes it.

The whole conversation (tool lines and earlier replies included) is still
saved, one file per project; see
[Configuration → Transcript history](configuration.md#transcript-history).

## Next steps

- Learn the [buttons and controls](controls.md) — especially the three core
  controls that cover the whole voice loop.
- Set up [voice and speech](voice.md) — including how to get a much
  nicer-sounding voice.
- Want to drive a Claude Code session that's already running in a terminal or
  cmux? See [Remote Control mode](remote-control.md).
