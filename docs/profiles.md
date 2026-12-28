# Device profile files

*[← Back to README](../README.md) · [All docs](../README.md#documentation)*

A **profile** describes a device to PowerUp. It lists the device's
controls, with their names and glyphs, its default layout, and how to
recognise the hardware. PowerUp ships profiles for the DualSense, Xbox
controllers, other gamepads, F13–F20 keys and the media keys. You can add
your own by dropping a file in your **profiles folder**, with no code
change.

## Where the files go

| OS | Folder |
|---|---|
| macOS | `~/Library/Application Support/PowerUp/Profiles/` |
| Windows | `%APPDATA%\PowerUp\Profiles\` |
| Linux | `$XDG_CONFIG_HOME/PowerUp/Profiles/`, or `~/.config/PowerUp/Profiles/` when `XDG_CONFIG_HOME` isn't set |

PowerUp reads every `.json` file in the folder, but not in subfolders. It
reads them at start-up and again when you press **Rescan** in
**Settings → Plugins**, where **Show Folder** opens the folder, on every
OS. Files are read in name order.

In the Windows and Linux app each file profile also gets its own device chip
at the top of the main window, whose picture or list shows its
`defaultMapping` until you change it. **Reset to Defaults** brings the
file's layout back. On macOS a file profile gets a chip while a controller
uses it. A file attaches to a gamepad when its `match` holds and its
controls name their `element`s; see
[Which profile a controller uses](#which-profile-a-controller-uses).

If a file doesn't load, PowerUp skips it and lists it by name in
**Settings → Plugins** with the reason. The other files still load. A profile whose id is already taken is
also skipped:

- **A built-in id** (`dualsense`, `xbox`, `generic-gamepad`, `keyboard`,
  `media-keys`): the built-in profile wins.
- **An id an earlier file took:** the first file in name order wins.

## The format (version 1)

```json
{
  "formatVersion": 1,
  "id": "acme-pedal",
  "displayName": "Acme Foot Pedal",
  "controls": [
    { "id": "left",   "kind": "button", "displayName": "Left",   "symbolName": "l.circle" },
    { "id": "middle", "kind": "button", "displayName": "Middle", "symbolName": "circle" },
    { "id": "right",  "kind": "button", "displayName": "Right",  "symbolName": "r.circle" }
  ],
  "defaultMapping": {
    "left":   { "pushToTalk": {} },
    "middle": { "approve": {} },
    "right":  { "sendPrompt": { "_0": "Run the tests" } }
  },
  "match": { "namePattern": "Acme*Pedal*" }
}
```

| Key | Required | What it is |
|---|---|---|
| `formatVersion` | yes | The number `1`. A file made for a newer PowerUp says so instead of half-loading. |
| `id` | yes | 1–64 lowercase letters, digits and dashes, starting and ending with a letter or digit. Your mappings are stored under it. |
| `displayName` | yes | The name PowerUp shows. |
| `controls` | yes | At least one control: `id` (no spaces or `/`, unique in the file), `kind` (`button`, `axis` or `key`), `displayName`, and `symbolName` (an SF Symbol name on macOS). A button may also name its `element`; see below. |
| `defaultMapping` | no | Control id to action, in the same shape `config.json` uses. It is used until you change the mapping in the main window's button editor. Every key must be one of the file's controls. An action this PowerUp doesn't know drops only that one binding. |
| `match` | no | How to recognise the hardware. Every rule you give must hold. See the rules table below. |
| `report` | no | Reserved for a raw HID report layout. It is kept and ignored by this version. |

The rules a `match` can hold:

| Rule | What it checks |
|---|---|
| `vendorID` | The vendor id, a number from 0 to 65535. |
| `productID` | The product id, a number from 0 to 65535. |
| `productCategory` | The product category, compared without case. |
| `namePattern` | The whole device name, compared without case. `*` is any run of characters and `?` is one character. |

When several profiles match one device, the one with the most rules wins.
Among profiles with the same number of rules, the first in name order wins.
A rule on something the system doesn't report never holds. For example,
macOS doesn't give PowerUp a gamepad's vendor id.

Keys PowerUp doesn't know are skipped, so a file written for a newer
version still loads.

### Element bindings

A gamepad tells PowerUp which of its standard buttons was pressed, by
position. For a file to drive a gamepad, each control it wants reached
names that button in its `element` key:

```json
{
  "formatVersion": 1,
  "id": "acme-pad",
  "displayName": "Acme Pad",
  "controls": [
    { "id": "jump", "kind": "button", "displayName": "Jump", "symbolName": "j.circle", "element": "south" },
    { "id": "dash", "kind": "button", "displayName": "Dash", "symbolName": "d.circle", "element": "east" }
  ],
  "defaultMapping": { "jump": { "pushToTalk": {} } },
  "match": { "namePattern": "8BitDo*" }
}
```

| Element | The button |
|---|---|
| `south`, `east`, `west`, `north` | The four face buttons by position (✕ ○ □ △ on a DualSense, A B X Y on an Xbox pad). |
| `dpad-up`, `dpad-down`, `dpad-left`, `dpad-right` | The D-pad. |
| `left-shoulder`, `right-shoulder` | L1/R1, LB/RB. |
| `left-trigger`, `right-trigger` | L2/R2, LT/RT, pressed past the threshold. |
| `left-stick`, `right-stick` | The stick clicks. |
| `back` | The small button left of centre (Create, View, Select). |
| `start` | The small button right of centre (Options, Menu, Start). |
| `guide` | The logo button (PS, Xbox, Home). |
| `touchpad` | The DualSense touchpad click. |

- Only a `button` can name an element, and each element only once.
- A control without an element is still listed in the button editor, but
  no gamepad button reaches it.
- An element name this PowerUp doesn't know is skipped, so a file written
  for a newer version still loads.
- Older versions of PowerUp read the file and ignore `element`, so the file
  just doesn't attach to a gamepad there.

## Which profile a controller uses

When a gamepad connects, PowerUp picks its profile in this order:

1. **The profile you picked by hand** for that controller, with **Profile
   for this controller** under its picture in the main window. Automatic
   is the default.
2. **The best-matching profile file**: of the files whose `match` holds and
   that have at least one element binding, the one with the most rules,
   and of equals the first in name order.
3. **The built-in profile** for the kind of controller: DualSense, Xbox
   controller, or another gamepad.

The line under the picture says which profile the controller in use has and
why, for example "Uses: Acme Pad — Matched acme-pad.json by name "8BitDo*"",
"Picked by hand" or "Built in for this kind of controller".

- **Files without element bindings never attach to a gamepad**, so a
  pedal's file can't take over your controller.
- **A profile you turn off** in Settings → Plugins isn't given to a
  controller that connects after that, and can't be picked. A controller
  already using it keeps it until it reconnects.
- **What each system reports.** macOS reports a gamepad's product category
  and name, but no vendor or product id, so a `vendorID` or `productID`
  rule never holds there. Linux reports both ids and the name. On Windows,
  PowerUp drives DualSense pads (with their ids) and Xbox pads through
  XInput (name only, "Xbox Controller"), so an id rule can only match a
  DualSense there.
- **A pick follows the controller's id**, as the Controller pin does. Two
  identical controllers are told apart by the order they connected in, so
  after you reconnect them the other way round, a pick can move to the
  other one.
- A file that matches a DualSense keeps its light bar and rumble.

## Registered devices

A script or plugin can bring its own profile over the
[PowerUp protocol](protocol.md#devices) instead of a file: it sends the
same document in a `registerDevice` message, then the presses and
releases of its controls. [`examples/fake-pedal.py`](examples/fake-pedal.py)
is a complete one in about 40 lines of standard-library Python:

```sh
python3 docs/examples/fake-pedal.py <listener token> [port]
```

Press Enter to hold the pedal down and Enter again to let it go. The script
prints what PowerUp sends it, so you can watch its `deviceState` follow the
status: green while idle, red while listening. Started by PowerUp as a
plugin, it reads the token and port from `POWERUP_TOKEN` and
`POWERUP_PORT` instead of its arguments.

- **It is listed, not picked.** The device joins the Controller menu as
  **Fake Pedal**. Automatic never chooses a registered device, so a script
  can't take over by connecting last. Pick it in the menu to make it the
  Controller. The pick is remembered, so the same script finds it again
  next time.
- **The microphone needs your permission.** Until you allow the device in
  Settings → Devices → Registered Devices, a press of a control mapped to
  push-to-talk is refused, and the script is told `untrusted_device`.
  Every other action works without it.
- **Its layout.** The `defaultMapping` the script sent is used for each
  control you haven't mapped yourself. Map its controls in the mapping
  window like any other Controller's.
- **When it leaves.** When the script's connection closes, or the listener
  stops, the device leaves the menu and anything it held is let go: a
  push-to-talk it was holding ends.

## Turning a profile off

**Settings → Plugins** lists every profile and harness PowerUp knows: the
built-in ones, the files in your profiles folder and the devices scripts
registered. Each row says where it came from. Turn a profile off and it
leaves the pickers (the Controller menu, the device chips). A controller
that is in use keeps working. On a Mac, a registered device's row also has
its **May start the microphone** switch; on Windows and Linux that switch is
in **Settings → Devices → Registered Devices**. Harnesses work the same way:
turning one off removes it from the harness choice in Settings → Where Input
Goes → Harness.

## The schema

[`profile-schema.json`](profile-schema.json) is the JSON Schema (draft
2020-12) for format 1. It is built from the same rules PowerUp checks, and
CI fails if the published file falls behind. Point your editor at it to
have your file checked as you type:

```json
{ "$schema": "https://github.com/PowerUp-ToolBox/Power_Up_UR_Coding/blob/main/docs/profile-schema.json" }
```

Some checks are beyond the schema: duplicate control ids, and
`defaultMapping` keys that name a control the file doesn't have. PowerUp
reports these when it loads the file.
