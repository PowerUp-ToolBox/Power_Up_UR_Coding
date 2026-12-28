# Windows adapters: hardware checklist (3.1.2 to 3.1.7)

Spec #102, step 3.1. The adapters' rules are tested on every OS, and CI's
`windows-2025` runner runs the Windows code itself. That covers device
enumeration, SendInput typing into a window the test owns, the hook relay,
the Claude driver against a fake CLI, and SAPI's voice list. What CI can't
check is real hardware, a real microphone, a real voice and a real
`claude`. This page is that check, for the maintainer's Windows machine.
Fill in the results and paste the filled page into #102.

Build the harness once, on the Windows machine, from `rust/`:

```powershell
cargo build --release -p powerup-platform-windows --bin powerup-dev
$dev = ".\target\release\powerup-dev.exe"
```

## Versions

Run
`powershell -NoProfile -ExecutionPolicy Bypass -File docs\research\spikes\windows-common\collect-versions.ps1`
and paste its rows here. Then add the rows it doesn't collect:

| Item | Value |
|---|---|
| (paste collect-versions.ps1 rows) | |
| DualSense firmware (PS5 → Settings → Accessories, or "unknown") | |
| DualSense connection tested | USB / Bluetooth / both |
| Xbox controller model and connection | |
| Microphone | |
| whisper-cli build (`whisper-cli --version` or the release name) | |
| Model tested (`base` / `small`) | |
| `claude --version` | |

## 3.1.2 Controllers (#165, DESIGN v2.31)

| # | Step | Expected | Result |
|---|---|---|---|
| 1 | `& $dev devices` with a DualSense on USB | It is listed as a game controller with profile `dualsense` | |
| 2 | `& $dev controller 60`: press every button, the D-pad and L2/R2 | `slot` names the pad; each control prints `pressed` then `released`, with its action | |
| 3 | In step 2, watch the light bar, then hold the talk button | The light shows the idle color, turns to the listening color while held, and the pad rumbles briefly as listening starts | |
| 4 | Steps 2 and 3 over Bluetooth | The same events, light and rumble | |
| 5 | Unplug the pad mid-run, then plug it back in | `disconnected`, then `connected` within about 1 s, with the same id; the slot follows | |
| 6 | An Xbox pad: `& $dev controller 60` | Buttons, the D-pad and both triggers print; rumble pulses as listening starts | |
| 7 | Two pads at once | The second prints `(not in the slot: inert)` | |

## 3.1.3 Typing (#166, DESIGN v2.32)

| # | Step | Expected | Result |
|---|---|---|---|
| 1 | Open Notepad, then `& $dev type --app notepad "héllo 你好 🎮"` | Notepad comes to the front, the text arrives exactly, then Enter | |
| 2 | Hold Ctrl while the step 1 command runs (start it with a 3 s delay: `Start-Sleep 3; & $dev type …`) | The text still arrives as text (no Ctrl shortcuts); Ctrl is still held afterwards | |
| 3 | `& $dev type --app notepad --no-enter "line one"` | No Enter at the end | |
| 4 | Target a window running as administrator, from a normal shell | A friendly message that Windows blocked it, not a crash | |

## 3.1.4 Hooks (#167, DESIGN v2.33)

Use a scratch settings file, never your real `~\.claude\settings.json`:

| # | Step | Expected | Result |
|---|---|---|---|
| 1 | `& $dev hooks install --settings $env:TEMP\pu-settings.json`, then `hooks status` with the same flag | The file holds the relay entries; status says installed | |
| 2 | In a second shell, `& $dev listen 60`. Then, in the first, `'{"hook_event_name":"Stop"}' \| & $dev hook-relay` | The listener prints the hook event within about 1 s | |
| 3 | `& $dev hooks uninstall --settings $env:TEMP\pu-settings.json` | The entries are gone, everything else kept, and a numbered backup is beside the file | |

## 3.1.5 Claude (#168, DESIGN v2.34)

This runs a real Claude Code session under your login.

| # | Step | Expected | Result |
|---|---|---|---|
| 1 | `& $dev claude --cwd C:\some\scratch\repo` and type `say hi in five words` | The reply streams in, then the session goes back to idle | |
| 2 | `/model sonnet` in the same session, then another prompt | The model changes without a restart | |
| 3 | Start a long prompt, then type `/interrupt` | The turn stops and the session stays open | |
| 4 | `/quit` | The process exits; no window was ever shown | |

## 3.1.6 Speech capture and recognition (#169, DESIGN v2.35)

| # | Step | Expected | Result |
|---|---|---|---|
| 1 | `& $dev models download small` | The size shows and it asks first; progress runs to 100% | |
| 2 | `& $dev dictate --whisper <path>\whisper-cli.exe`, then say a mixed sentence from S5's corpus | The transcript is right, within S5's budget (median under 2.5 s); note the time it prints | |
| 3 | The same with `--device wavein:N` for a second microphone (`devices` lists them) | It records from that microphone | |
| 4 | Press Enter twice without speaking | It says "nothing heard" and sends nothing | |

## 3.1.7 Speaking (#170, DESIGN v2.36)

| # | Step | Expected | Result |
|---|---|---|---|
| 1 | `& $dev voices` | The installed voices, each with its language | |
| 2 | `& $dev say --demo` | An English sentence in an English voice, then a Chinese one in a Chinese voice (if one is installed; otherwise the default) | |
| 3 | Press Enter while a sentence plays | It stops at once and prints how long it played | |
| 4 | `& $dev say --rate 0.8 "faster now"` | Noticeably faster than step 2 | |

## Media keys in the PowerUp app (#272, DESIGN v2.62)

In the PowerUp app itself, not `powerup-dev`: Settings → Devices → Media
Remote on, a project folder chosen, Spotify (or another player) playing.

| # | Step | Expected | Result |
|---|---|---|---|
| 1 | Pick Media Remote at the top of the window: give Play/Pause **Approve**, leave the rest at None; press Play/Pause | The Activity feed says "Play/Pause · Approve …"; the music doesn't pause | |
| 2 | Press Volume Up | The volume goes up and its overlay shows; no Activity line | |
| 3 | Give Volume Up **Hold to talk**; hold it, speak, let go | It records while held and sends on release (if it ends at once, write down the keyboard: the release is polled with `GetAsyncKeyState`) | |
| 4 | Set Play/Pause back to None | Play/Pause pauses the music again, without restarting PowerUp | |
| 5 | A headset's (USB or Bluetooth) play button, mapped to an action | The action runs; write down the headset | |
| 6 | Turn Media Remote off (Settings → Devices) | Every media key does its usual job again; the F13–F24 keys, if on, still work | |
| 7 | Pick Media Remote at the top of the window and turn on Test buttons in the Selected button card; press Volume Up, left at None | Nothing lights and the volume changes: Windows only hears the keys PowerUp takes (unlike macOS) | |
| 8 | While holding a mapped key (or an F13 pedal) to talk, change another media key's action in Buttons | The window and the tray keep answering; the new key works | |

## Sign-off

| Who | Date | Notes |
|---|---|---|
| | | |
