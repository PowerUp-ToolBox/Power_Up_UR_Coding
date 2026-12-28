# 20. The ordinary keyboard becomes a device: recorded shortcuts

Date: 2026-12-24

## Status

Accepted (2026-12-24; the maintainer chose "Keyboard as a device" and
"Shortcuts with a modifier" on #301; DESIGN v2.74 specifies it). It
amends CONTEXT.md's **Device** entry, which said the host computer's own
keyboard is never a device. It keeps ADR 0006 (mappings are per profile)
and the v2.21/v2.62 Keys and Media Keys profiles as they are. Amended
2026-12-24 by DESIGN v2.75 (#303), names only: see the Amendment below.

## Context

PowerUp maps a gamepad, F13–F24 from a pedal or macro pad (the Keys
chip, profile `keyboard`), the media keys and registered devices. The
ordinary keyboard only reaches PowerUp through a few fixed window
shortcuts (⇧⌘D for Talk, ⌘↩ for Send …), which work only while PowerUp's
window is in front. People without a pedal want to drive Claude Code
from the keyboard they already have, from any app, with holds (Push to
Talk) as on a controller.

Seven things have to be decided:

1. Whether the keyboard is a device, and what its controls are.
2. Which key combinations may be mapped.
3. When PowerUp takes a combination from other apps.
4. How each OS captures it, with press and release.
5. How the ids stay stable across rename, re-record and the Wayland portal.
6. What the editor shows.
7. How the person turns it all off.

## Decision

1. **The keyboard is a device, chip "Shortcuts"** (profile id
   `shortcuts`), beside Keys and Media Keys and, like them, outside the
   Controller slot. Its controls are the **shortcuts the person records**,
   up to 12. Each is a `key` control with an id `shortcut-<n>` that is
   never reused and stays across a rename or a re-record. An action is
   chosen for it like for any button, and holds work: a shortcut's press
   and release both arrive, so it can be Push to Talk. The id `shortcuts`
   is reserved: no profile file or registered device may use it. Keys
   keeps its name.
2. **A shortcut must include ⌃, ⌥ or ⌘ (Ctrl, Alt or Win/Super)**, so
   plain typing is never captured; Shift alone is not enough. The core
   refuses, with words that say why, the combinations that would break
   something: Escape (it cancels recording), PowerUp's own window
   shortcuts, the OS's reserved ones, every app's Copy/Paste/Undo
   family, ⌃C and ⌃D (they stop a command and end a session in a
   terminal), ⌥ alone on macOS (`RegisterEventHotKey` can't use it),
   F12 on Windows (kept for debuggers) and Ctrl+Alt with a character
   key on Windows (it is AltGr). Combinations that are risky but useful
   are allowed with a caution. On macOS the check reads the symbolic hot
   keys that are on in System Settings, so ⌃⌥Space is refused only where
   it selects the next input source.
3. **A shortcut is taken from other apps only while it has an action**
   and the Shortcuts switch is on, and never while the recorder listens.
   Test mode takes every usable shortcut, since it only runs while
   PowerUp's window is in front. **The Wayland exception:** the portal
   binds the whole list at once and asks the person each time, so there
   every usable shortcut is bound and an unmapped one's presses are
   ignored.
4. **Capture is the OS's global hot key service**, never a key logger:
   macOS Carbon `RegisterEventHotKey` (asked for with
   `kEventHotKeyExclusive`; one that another app registered without
   exclusivity may act in both), Windows and X11 through the
   `tauri-plugin-global-shortcut` / `global-hotkey` crates already in the
   app, and Wayland through the GlobalShortcuts portal, where the
   recorded combination is only the preferred trigger and the desktop
   has the final say. Each Wayland bind asks the person again, so only a
   new or re-recorded shortcut, or one removed, rebinds; renaming one
   doesn't. A letter, digit or punctuation key is named by the
   character the keyboard layout types on it, on every OS, because that
   is how each OS's own shortcuts and hot keys match: on a German QWERTZ
   Mac the key labelled Z is ⌘Z (Undo, refused) wherever it sits. A key
   whose character PowerUp's table hasn't (ß, é) can't be used, and a
   shortcut whose character the current layout can't type isn't held
   ("Your keyboard layout has no key for …"). PowerUp only ever sees the combinations it
   registered, recording happens only inside its window, and nothing is
   logged. A combination another app already holds may never reach the
   recorder; the recorder says so after a few seconds, and a claim that
   fails is reported on the shortcut. The core has no Platform trait for
   this (Keys and Media Keys have none either); each shell drives its OS
   service and the core owns the rules.
5. **Ids:** `shortcut-<n>` comes from a persisted counter and is above
   every n in the list and in the mapping, so a removed id's action never
   comes back. Each shortcut carries a `generation` that a re-record to a
   new chord increases; the Wayland portal's id is
   `<id>-g<generation>`, so a re-recorded shortcut is a new portal
   shortcut and its preferred trigger is honoured.
6. **The editor is the list** in v1: each recorded shortcut is a row
   showing its keycaps and name, with Record Shortcut above and the
   Selected button card's Record Again, Name and Remove Shortcut. There
   is no picture: the maintainer rejected pictures that aren't realistic,
   and a profile with no picture already gets the list.
7. **One switch, `keyboardShortcutsEnabled`, on by default.** Off holds
   no shortcut on any OS, so other apps get those keys; the chip reads
   Off and its notice offers Turn On.

## Considered options

- **(a) Recorded shortcuts with a modifier, as a device.** **Chosen.**
- **(b) Any key, including plain letters.** Rejected: PowerUp would have
  to watch all typing (a key logger, an Input Monitoring permission on
  macOS) and would steal ordinary keys.
- **(c) A fixed set of PowerUp shortcuts** (say ⌃⌥1–⌃⌥9). Rejected: the
  set collides with other apps on some machines and can't be changed.
- **(d) Renaming Keys to Keyboard and adding chords to it.** Rejected:
  F13–F24 are plain keys from another device, and the maintainer kept
  the Keys name.
- **(e) A keycap picture of the keyboard.** Deferred: not realistic, so
  not without sign-off; an open point.

## Consequences

- CONTEXT.md's Device entry changes: the host keyboard is a device for
  its recorded shortcuts, and otherwise still always works and is never
  selected.
- config.json gains three keys (`keyboardShortcuts`,
  `keyboardShortcutsEnabled`, `keyboardShortcutsNextID`); an older
  PowerUp ignores them.
- A new core module, FFI exports, IPC types, four device tables and four
  view tables played by both apps; every refusal and caution is a
  fixture row.
- On a Mac where "Select next source in Input menu" is on, issue #301's
  example ⌃⌥Space is refused with how to free it; the empty state's
  example is ⌃⌥P.
- A shortcut recorded on one OS may not be usable on another (Insert on
  a Mac, AltGr chords on Windows); it stays in the file and reads
  "PowerUp can't use this shortcut on this computer".
- Switching keyboard layout moves a shortcut to the key that types its
  character now (macOS re-registers on the layout change); a layout
  with no Latin letters uses the Latin layout macOS keeps for shortcuts.
- Hand checks: each OS's capture, holds, a taken combination, Secure
  Keyboard Entry on macOS, a German QWERTZ and a French AZERTY layout on
  macOS, a screen lock while holding, the Windows input-language
  switch, and a GNOME and a KDE Wayland desktop (a rename asks
  nothing).

## Amendment (2026-12-24, #303, DESIGN v2.75)

The maintainer renamed the three keyboard-type devices after the device
rather than after what they send: the chip "Shortcuts" (profile id
`shortcuts`) is now **Keyboard**, Keys (`keyboard`, F13–F24) is
**Macro Pad** and Media Keys (`media-keys`) is **Media Remote**. That
replaces Decision 1's chip name "Shortcuts" and its "Keys keeps its
name", and the Settings → Devices groups take the same names; the switch
is still called Keyboard Shortcuts. Only the user-facing names change:
the profile ids, the hold ids, the portal ids, the config keys and every
mapping stay as they are, so no config migrates. Option (d) stays
rejected: F13–F24 and recorded chords are still two separate devices,
and the new Keyboard is `shortcuts`, never `keyboard`. The text above is
left as it was decided.
