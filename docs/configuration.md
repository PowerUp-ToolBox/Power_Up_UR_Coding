# Configuration & sessions

*[← Back to README](../README.md) · [All docs](../README.md#documentation)*

## Where settings live

Most day-to-day settings live in the app itself. The button mapping is
edited on the device picture in the main window. Everything else is in
**Settings**, whose entries along the bottom of the window (or ⌘, on a Mac,
Ctrl+, on Windows and Linux) open a drawer on the right: Devices (the
Controller, Input and Output slots, pedals and media keys), Voice
(text-to-speech and speech-to-text options), Where Input Goes (Built-in or
Remote Control mode; in Built-in the harness, project folder, model,
permission mode and claude binary path; in Remote the target and the Claude
Code hooks), Feedback (haptics and light bar toggles; the light bar toggle is
greyed out on macOS 27.2 and later, which no longer lets apps color it, see
[The light bar](controls.md#the-light-bar)), and Plugins (profiles,
harnesses and the local listener).

Under the hood, configuration is stored as JSON at:

```
~/Library/Application Support/PowerUp/config.json
```

You normally never need to touch this file directly — it's just there for
backup/inspection. If it ever becomes corrupted, PowerUp automatically backs
it up to `config.json.bak` and starts fresh from defaults rather than
crashing. Separately, the first time an app update needs to rewrite the file
in a newer shape (for example the button-mapping format change), PowerUp
keeps a one-time copy of the old file as `config.pre-profiles.json`, so your
bindings are always recoverable.

### Device slots in `config.json`

The three [device slots](controls.md#one-controller-one-microphone-one-speaker)
are three keys. Each is absent (or `null`) by default, which means "pick for
me"; **Settings → Devices** writes them for you.

| Key | Slot | Absent / `null` means | Otherwise |
|---|---|---|---|
| `controllerDeviceID` | Controller | **Automatic**: the most recently connected controller | the pinned controller's id, e.g. `"DualSense/DualSense Wireless Controller"` |
| `audioInputUID` | Input | the system-default microphone | the chosen microphone's id: on a Mac its Core Audio UID, on Windows `wavein:<n>` (the Microphones list of `powerup-dev devices`), on Linux its PulseAudio/PipeWire source name (`pactl list sources`) |
| `audioOutputUID` | Output | the system-default output | the chosen speaker's id: on a Mac its Core Audio UID, on Windows the speech voice's (SAPI) output token id (`powerup-dev outputs`), on Linux its PulseAudio/PipeWire sink name (`pactl list sinks`) |

A controller id is the controller's kind and name, with `#2`, `#3`, … added
when an identical controller was already connected (macOS gives PowerUp no
serial number, so two identical controllers are told apart by the order they
connected in). An id that matches no connected controller leaves the
Controller slot empty until that controller connects; delete the key, or
pick **Automatic**, to go back to the default. An empty string is read as absent.

`controllerProfiles` holds the profile you picked by hand for a controller
with **Profile for this controller** under its picture in the main window,
by the controller's id (the same id `controllerDeviceID` stores), for
example `{"Gamepad/8BitDo Pro 2": "acme-pad"}`. A controller not listed is
**Automatic**: a matching
[profile file](profiles.md#which-profile-a-controller-uses), else its
built-in profile. A pick of a profile that isn't loaded, is turned off, or
doesn't fit a gamepad is read as Automatic. The keys are sorted, and the
object is written only when it isn't empty; one that holds anything but
strings is read as empty, which leaves every controller on Automatic.

`keyboardKeysEnabled` turns on the [F13–F20 pedal and macro keys](controls.md#foot-pedals-and-macro-pads-f13f20),
the **Macro Pad**. It is `false` by default and written only when it is
`true`. The keys' mappings live under `deviceMappings.keyboard`: the id
`keyboard` is the Macro Pad's, not the Keyboard chip's.

`mediaKeysEnabled` turns on the [media keys](controls.md#media-keys), the
**Media Remote**. It
works the same way: it is `false` by default and written only when it is
`true`. Their mappings live under `deviceMappings["media-keys"]`, and every
key starts at `none`.

`keyboardShortcuts` holds the shortcuts you recorded on the **Keyboard**
device (profile id `shortcuts`), in the order you recorded them, at most 12. Each is
`{"id": "shortcut-1", "modifiers": ["ctrl", "alt"], "key": "KeyP"}`, with
`"name"` when you named it and `"generation"` once you recorded it again.
`modifiers` are `ctrl`, `alt`, `shift` and `meta` (⌘, Win or Super), and
`key` is the key's web `KeyboardEvent.code` name (`KeyP`, `Digit5`, `F9`, `Space`,
`ArrowUp`). Each one needs ctrl, alt or meta. Their actions live under
`deviceMappings.shortcuts`, by id, and start at `none`. An item PowerUp
can't read is dropped alone, and the list is written only when it isn't
empty. `keyboardShortcutsEnabled` is the **Keyboard Shortcuts** switch in
Settings → Devices → Keyboard: `true` by
default and written only when it is `false`; while it is off PowerUp
holds none of them. `keyboardShortcutsNextID` is the number the next
shortcut's id starts from, so a removed shortcut's id (and its action)
never comes back; it is written only when it is above 1. Record and edit
shortcuts in the main window rather than by hand: PowerUp checks each one
against your system's shortcuts when you record it.

`trustedDeviceProfiles` lists the ids of the
[registered devices](profiles.md#registered-devices) you let start the
microphone (Settings → Devices → Registered Devices). It is sorted, holds no
repeats, and is written only when it isn't empty. A list holding anything but
strings is read as empty, which trusts no device.

`claudeConfigDir` is the Claude Code settings folder that **Install Claude
Code Hooks** writes into (Settings → Where Input Goes → Claude Code Hooks;
see [Another Claude Code settings folder](remote-control.md#another-claude-code-settings-folder)).
Absent means Claude Code's home folder: `~/.claude` on a Mac and on Linux,
`%USERPROFILE%\.claude` on Windows. Otherwise it is a folder's full path,
for example `"/Users/me/.claude-work"`, and the hooks go into its
`settings.json`. It is written only when set, and an empty string is read as
absent. Settings never stores a path that isn't a full path; one typed into
the file by hand is ignored (the home folder is used) and Settings says so.
PowerUp never reads `CLAUDE_CONFIG_DIR` to fill it in.

`disabledPlugins` lists the profiles and harness adapters you turned off, as
`profile:<id>` and `harness:<id>` keys (`harness:claude`,
`harness:acp:opencode`, …). A turned-off entry is hidden from the pickers:
the Controller menu, the device chips and the harness choice. It
stays in the plugin list, so it can be turned back on, and whatever is in use
right now is never hidden. The list is sorted, holds no repeats, and is
written only when it isn't empty.

## How sessions & resume work

PowerUp keeps a single long-lived `claude` subprocess running per project,
and **every project folder is its own conversation**: each folder's session
id is remembered separately (`sessionIDsByProject`), so switching folders —
via the project chip's folder picker, the Settings → Where Input Goes →
Project recents list, or a button mapped to **Cycle Project** — swaps in
that folder's transcript history and resumes *its* conversation with
`--resume`. The recent-folders list keeps the last 8 you've chosen. Use
**New Session** (in the prompt bar, Settings → Where Input Goes → Session,
or mapped to a controller button) whenever you want to discard that history
and start clean. If a resumed session fails to start (for example because
the session ID has gone stale), PowerUp automatically retries once as a
fresh session.

## Transcript history

The transcript (what you sent, replies, tool lines, notes and errors) is still
saved per project, as JSON Lines under
`~/Library/Application Support/PowerUp/transcripts/` (on Windows and Linux,
in the app's data folder; see [Windows and Linux](windows-linux.md)). When
PowerUp starts — or you switch project folders — the recent history of that
project is loaded again, marked with "Earlier conversation restored".

The main window no longer draws it (ADR 0015): it shows only the
[Last reply card](controls.md#the-last-reply-card) and the Activity feed. On
the Mac, Windows and Linux alike, each new entry is still sent to the local
protocol clients that hold the token; the restored history is not. Since
sessions resume via `--resume`, Claude
still remembers the conversation you're resuming.

History is a local convenience: about the last 200 entries are loaded, files
are trimmed to the newest 2,000 entries automatically, and deleting the
`transcripts` folder (or any file in it) simply clears it — see
[Privacy](privacy.md) for the full data story.

## Cost display

PowerUp accumulates the `total_cost_usd` reported after each turn and shows
a running total for the current session — useful for keeping an eye on spend
during a long pairing session. This is an estimate reported by the CLI, not a
billing-accurate figure.
