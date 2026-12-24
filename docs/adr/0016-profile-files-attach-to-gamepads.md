# 16. Profile files attach to gamepads

Date: 2026-12-23

## Status

Accepted (2026-12-23; #270 builds it, DESIGN v2.61 specifies it). It
supersedes DESIGN v2.24 C's "Not yet applied" bullet and v2.60 D's "`in_use`
can't hold yet". It changes the published profile file format (an additive
key in format 1), the platform contract (`ConnectedDevice`) and the config
schema (`controllerProfiles`).

## Context

A profile file can carry a `match` object (vendor id, product id, product
category, name pattern) so that it attaches to the hardware it describes
(#108, user story 3). The core has the rule (`profile_file::matching_profile`)
and macOS has its bridge (`CoreBridge.matchingProfileID`), but nothing calls
them. Three things are missing:

1. **A file's controls can't be reached.** A file's control ids are free
   text ("jump", "left-paddle"). A gamepad reports standard elements
   (`south`, `right-trigger`, …, `profile::GAMEPAD_ELEMENTS`), and nothing
   says which of the file's controls an element is.
2. **The platform contract has nothing to match on.** On Windows and Linux,
   `platform::ConnectedDevice` carries an id, a built-in profile id and a
   display name. It has no vendor id, product id or raw name.
3. **A person can't overrule a match.** No setting records "use this
   profile for this controller".

## Decision

1. **A control of a profile file may name its element.** The optional
   per-control key `element` binds that control to one standard gamepad
   element:

   ```json
   {"id": "jump", "kind": "button", "displayName": "Jump",
    "symbolName": "j.circle", "element": "south"}
   ```

   - The format stays **formatVersion 1**, because it only adds a key.
     Older builds read unknown control keys past (`ControlDescriptor`'s
     hand-written `Deserialize` ignores them). An older build loads such a
     file and never applies it to a gamepad, which is acceptable.
   - An element name this build doesn't know is read past, as an unknown
     match rule is, so a newer element never breaks an older build.
   - An element named twice fails the file. So does an element on a
     control that isn't a `button`. Every built-in gamepad control,
     triggers included, is a button.
   - `docs/profile-schema.json` gains the key.
2. **`ConnectedDevice` carries a `DeviceIdentity`.** It holds what a match
   rule sees: the raw name, and the vendor and product ids where the
   adapter knows them. The Windows and Linux adapters fill it in. On macOS,
   `ControllerService` keeps the same identity per pad: GameController's
   `productCategory` and `vendorName`, and never a vendor id.
3. **A new config key, `controllerProfiles`**, maps a controller device id
   to a profile id: the profile the person picked by hand. It is keyed as
   `controllerDeviceID` is, so it survives a reconnect. It is absent when
   empty.
4. **The precedence is the core's (`profile_file::pad_profile`):** the pick,
   then the best-matching file (`matching_profile`'s rule: the most rules
   win, and of equals the first in load order), then today's built-in rule.
   - Only a file with at least one element binding can attach to a
     gamepad, by a pick or a match. So a pedal file never deadens a pad.
   - A profile turned off in Settings → Plugins is never newly picked or
     matched. But a pad that uses it keeps it until it reconnects (DESIGN
     v2.28 D, "a controller that is in use keeps working").
   - The core also writes the sentence both apps show ("Matched acme.json
     by name "8BitDo*"", "Picked by hand", "Built in for this kind of
     controller").
5. **Light, rumble and the DualSense chip stay keyed to the adapter's
   built-in profile**, never to the file. A file that matches a DualSense
   keeps its light bar and haptics.

## Considered options

- **(a) An `element` key per control.** **Chosen.** It reads well in a file
  and in the Buttons editor, the control keeps its own name, and the change
  only adds to the format.
- **(b) A naming convention: control id == element name.** Rejected. The
  editor would show "south" and "left-shoulder" as control names, and an
  existing file's ids would have to change.
- **(c) formatVersion 2.** Rejected. Every existing file would stop loading
  in older builds, for an addition that older builds can safely read past.
- **(d) Apply files only to registered devices.** Rejected. Story 3 is about
  real hardware (a pad with a vendor id), and registered devices already
  bring their own profile.

## Consequences

- On macOS, files that use only `vendorID`/`productID` never match, because
  GameController doesn't report them. The docs say so (DESIGN v2.24 C
  already did).
- On Windows the adapter drives only DualSense pads (raw HID, with ids) and
  Xbox pads (XInput, name only). A `vendorID`/`productID` file can
  therefore match only a DualSense there. Other HID pads are listed but not
  driven yet.
- A pick follows the controller device id. For two identical pads that id
  is an ordinal ("… #2"), so after a reconnect swap a pick can attach to
  the other pad, as the Controller pin can.
- When the slot's pad changes profile (a Rescan, a pick, a Plugins toggle),
  its held controls mean other controls now. Both apps release them as on
  a slot change (DESIGN v2.7 C), so push-to-talk can't wedge.
- A file profile's id joins macOS's `DeviceProfile.registered` so the window
  can name it. A registered device with the same id still shadows it, a
  collision that already existed.
