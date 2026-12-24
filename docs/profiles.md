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

In the Windows and Linux app each file profile also gets its own tab in
**Settings → Buttons**, showing its `defaultMapping` until you change it.
**Reset to Defaults** brings the file's layout back. As on macOS, a file
profile doesn't attach to a connected device yet, so its layout isn't
pressed by anything for now.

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
| `controls` | yes | At least one control: `id` (no spaces or `/`, unique in the file), `kind` (`button`, `axis` or `key`), `displayName`, and `symbolName` (an SF Symbol name on macOS). |
| `defaultMapping` | no | Control id to action, in the same shape `config.json` uses. It is used until you change the mapping in Settings. Every key must be one of the file's controls. An action this PowerUp doesn't know drops only that one binding. |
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
leaves the pickers (the Controller menu, the mapping window's tabs). A
controller that is in use keeps working. A registered device's row also has
its **May start the microphone** switch. Harnesses work the same way:
turning one off removes it from the harness choice in Settings → General.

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
