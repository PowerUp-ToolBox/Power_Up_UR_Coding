# Devices

*[← Back to README](../README.md) · [All docs](../README.md#documentation)*

PowerUp works with more than a DualSense. This guide covers how it picks the
devices it uses, how to add one without changing any code, and how to help
test a device the maintainer doesn't own.

## The three slots

PowerUp uses one device in each of three **slots**. Any other device is
ignored, not merged.

| Slot | What fills it | Where you pick it |
|---|---|---|
| **Controller** | The device whose controls fire actions: a gamepad, a foot pedal, a macro pad, a script | Settings → Devices → Controller (Automatic, or a pinned device) |
| **Input** | The microphone | Settings → Devices → Microphone and Speaker |
| **Output** | The speaker | Settings → Devices → Microphone and Speaker |

The device chips at the top of the main window only pick which device's
picture you edit; they never change the Controller slot. The chip of the
controller in use says "In use".

Your computer's own keyboard and mouse sit outside the slots and keep
working as usual. Three key devices can work alongside the Controller:
the **Macro Pad** (the F13–F24 keys of a pedal or macro pad), the **Media
Remote** (the media keys) and the **Keyboard** (only the shortcuts you
record on your own keyboard, such as ⌃⌥P or Ctrl+Alt+F9). See
[Buttons & controls](controls.md#foot-pedals-and-macro-pads-f13f20),
[Media keys](controls.md#media-keys) and
[Your own keyboard shortcuts](controls.md#your-own-keyboard-shortcuts).

## What PowerUp knows already

A **profile** describes a kind of controller: its controls, their names and
glyphs, and its default layout. PowerUp ships five built-in profiles:

| Profile | Covers |
|---|---|
| `dualsense` | PS5 DualSense (the light bar and rumble included) |
| `xbox` | Xbox Wireless Controllers |
| `generic-gamepad` | Any other gamepad macOS recognises |
| `keyboard` | The **Macro Pad**: F13–F20 from pedals and macro pads that type keys |
| `media-keys` | The **Media Remote**: play/pause, next, previous, volume and mute |

The **Keyboard** chip isn't one of them, and its id is `shortcuts`, not
`keyboard` (that one is the Macro Pad): its controls are the shortcuts you
record, so it has no file and no default layout, and the id `shortcuts` is
kept for it (a profile file or registered device can't use it).

**Settings → Plugins** lists the profiles, together with anything you added. Each
row says where it came from, whether it's on and, for a file that didn't
load, why. Turning a profile off hides it from the pickers. This is a list,
not a store: nothing is downloaded or installed from it.

## Adding a device

There are two ways, and neither needs a code change.

### A profile file

Write a JSON file describing the device and drop it in your profiles folder:

| OS | Folder |
|---|---|
| macOS | `~/Library/Application Support/PowerUp/Profiles/` |
| Windows | `%APPDATA%\PowerUp\Profiles\` |
| Linux | `$XDG_CONFIG_HOME/PowerUp/Profiles/`, or `~/.config/PowerUp/Profiles/` when `XDG_CONFIG_HOME` isn't set |

Then press **Rescan** in Settings → Plugins, where **Show Folder** opens
the folder (and makes it the first time), on macOS, Windows and Linux.
When a gamepad connects and a file's `match` holds for it, and the file's
controls name the gamepad buttons they are (their `element`s), the
gamepad uses that file's controls and layout instead of the built-in
ones. A Rescan applies a new or changed file to a gamepad that is already
connected. The format, the match rules, the element names and a full
example are in [Device profile files](profiles.md). The
[JSON Schema](profile-schema.json) lets your editor check the file as you
type.

#### Picking a controller's profile by hand

The line under the picture in the main window shows, for the controller in
use, which profile it has and why: "Uses: Acme Pad — Matched acme-pad.json
by name "8BitDo*"", "Picked by hand" or "Built in for this kind of
controller". The **Profile for this controller** menu beside it overrides
that:

- **Automatic** (the default) uses a matching file, else the built-in
  profile.
- **DualSense**, **Xbox** or **Other gamepad** use a built-in profile, for
  a pad PowerUp guessed wrong.
- A **profile file** that names its elements uses that file, even with no
  `match`.

The pick is saved for that controller and comes back when it reconnects.
See [Which profile a controller uses](profiles.md#which-profile-a-controller-uses)
for the full order and what each system reports.

### A script that registers a device

A script or plugin in any language can present itself as a controller over
the local [PowerUp protocol](protocol.md#devices). It sends its profile, then
the presses and releases of its controls.
[`examples/fake-pedal.py`](examples/fake-pedal.py) is a complete one in about
40 lines of standard-library Python:

```sh
python3 docs/examples/fake-pedal.py <listener token> [port]
```

The token is in **Settings → Plugins → Local Listener**, with a Copy button.
The script works the same on macOS, Windows and Linux.

- **You stay in charge.** The device joins the Controller menu, but PowerUp
  uses it only once you pick it there. It can't start the microphone until you
  turn on **May start the microphone** for it in **Settings → Devices →
  Registered Devices** (on a Mac also in Settings → Plugins). Its other
  buttons work without that, since they do no more than their actions.
- **Registered Devices lists it.** The group shows each connected device,
  then each one you allowed that isn't connected now. **Remove** on one that
  isn't connected takes its permission back, so the row goes away. To stop a
  connected one, quit its script or pick another controller.
- **It hears the status back.** The device is sent a `deviceState` with the
  status, the light a pad would show and each haptic cue, so a pedal with an
  LED can mirror PowerUp.
- **It goes away cleanly.** When the script quits, anything it was holding is
  let go.

## Testing a device

The maintainer owns a DualSense and nothing else, so every other device is
checked by people who have one.

- **A gamepad PowerUp already supports** (an Xbox pad or another gamepad).
  Run its checklist in [Community testing](community-testing.md) and post
  the results.
- **A device you'd like supported, and can test.** Open a
  [device testing issue](https://github.com/PowerUp-ToolBox/Power_Up_UR_Coding/issues/new?template=device_testing.yml)
  ("I have device X and will test it"). Say how it connects and what controls
  it has. If you wrote a profile file for it, attach the file.
- **A device you'd like but can't test.** A
  [device request](https://github.com/PowerUp-ToolBox/Power_Up_UR_Coding/issues/new?template=device_request.yml)
  still helps scope it.
