# PowerUp — a DualSense remote for Claude Code

**English** | [简体中文](README.zh-CN.md) | [日本語](README.ja.md)

PowerUp turns a PS5 DualSense controller into a hands-on remote for
[Claude Code](https://www.anthropic.com/claude-code). Hold a trigger to speak
an instruction, hear Claude's replies read back to you, and map every button
on the controller to whatever action fits your workflow — approve a change,
interrupt a turn, replay the last reply, fire off a canned prompt, and more.
Prefer to check your words before they go out? Hold the other trigger and
dictate into the prompt box instead, then edit and send when you're happy.
The controller's light bar and haptics mirror what your Claude session is
doing, so you always know at a glance whether it's idle, listening, thinking,
or speaking. PowerUp's window is not a chat. It is built around your device:
the status and where your input goes at the top, a picture of the controller
you click to change a button, Claude's last reply, what each button did, a
small prompt box, and Settings drawers that open from the bottom of the
window.

On macOS it is a native SwiftUI app (no Xcode project required to build it —
just Swift Package Manager); on Windows and Linux it is a Tauri app built on
the same Rust core.

## Platforms

| Platform | Get it | Guide |
|---|---|---|
| macOS 14 or later | Build from source (`./scripts/build.sh`), or the zip on the Releases page | [Getting started](docs/getting-started.md) |
| Windows 10 and 11 | `PowerUp-<version>-windows-x64.zip` on the Releases page | [Getting started on Windows](docs/getting-started-windows.md) |
| Linux (X11 and Wayland) | The `.deb` or `.AppImage` on the Releases page | [Getting started on Linux](docs/getting-started-linux.md) |

Windows and Linux have the prompt box, the last-reply card, dictation,
spoken replies and controllers, and Remote Control types into other apps and
reads Claude Code's status back through its hooks. The
[parity table](docs/parity.md) lists every difference.

## The bigger picture

What exists today — macOS, DualSense, Claude Code — is **v1 of a much larger
open-source ambition**: let anyone vibe code hands-free with **any device**
(game controller, headset buttons, foot pedal, macropad, voice alone) driving
**any AI coding harness** (Claude Code, Codex CLI, Gemini CLI, opencode, …) on
**any OS** (macOS, Windows, Linux) — with the device giving live feedback
(lights, haptics, screens) about what your agent is doing.

The full plan lives in **[DEVELOPMENT.md](DEVELOPMENT.md)**; how to get
involved is in **[CONTRIBUTING.md](CONTRIBUTING.md)**. Contributions, device
ideas, and harness requests are all welcome — open an issue or a discussion.

## Quick start

```sh
./scripts/build.sh        # release build → build/PowerUp.app
open build/PowerUp.app    # always launch as a bundle (macOS permissions
                          # track the bundle identity)
```

You'll need macOS 14+, the `claude` CLI logged in, and, to build, a full
Xcode install and [Rust](https://rustup.rs); a DualSense paired over
Bluetooth is recommended but optional — the on-screen mic button and the
keyboard cover the whole loop without one.
On first use, approve the microphone and speech-recognition prompts and pick
a project folder — full details in
**[Getting started](docs/getting-started.md)**.

## The three core controls

Once your controller is paired, three buttons cover the whole conversational
loop with Claude:

- **L2 — dictate to the prompt box.** Hold, speak, release; your words land
  in the prompt box for review. Nothing is sent yet.
- **L1 — send the prompt box.** Whatever's sitting in the box (typed,
  dictated, or a mix) goes to Claude right now.
- **R2 — talk straight to Claude.** Hold, speak, release; the transcript is
  sent the instant you let go, no review step.

Everything else — approve (✕), interrupt (○), quick prompts on the D-pad,
cycling model/effort/permission mode on the sticks and touchpad — builds on
that loop, and every button is remappable: click it on the controller's
picture in the main window. The full
default mapping table is in **[Buttons & controls](docs/controls.md)**.

No controller handy? The same loop runs from the keyboard: **⌘D** dictates
into the prompt box (click the mic button for the same thing), **⇧⌘D** talks
straight to Claude, **⌘↩** sends. To drive it from any app, record your own
shortcuts on the **Shortcuts** chip (say ⌃⌥P, held to talk) and give each an
action like any button; see
**[Your own keyboard shortcuts](docs/controls.md#your-own-keyboard-shortcuts)**.

## Documentation

| Guide | What's in it |
|---|---|
| [Getting started](docs/getting-started.md) | Requirements, building, first run, permissions |
| [Getting started on Windows](docs/getting-started-windows.md) · [on Linux](docs/getting-started-linux.md) | Installing a release, dictation, pairing, udev, the first hands-free loop |
| [Windows and Linux](docs/windows-linux.md) | What works on each system and desktop, keyboard shortcuts, building it |
| [Buttons & controls](docs/controls.md) | Full default mapping, dictate→review→send, your own keyboard shortcuts, cycle model/effort/permission, interrupting |
| [Devices](docs/devices.md) | The three slots, adding a controller with a profile file or a script, the plugin list, testing a device |
| [Voice & speech](docs/voice.md) | Multilingual read-back, getting a better voice, spoken-length limit |
| [Harnesses](docs/harnesses.md) | Driving agents beyond Claude Code (opencode & other ACP agents), controller-button tool approval |
| [Remote Control mode](docs/remote-control.md) | Driving an existing session in cmux or a terminal, hooks setup, Accessibility & stable signing |
| [Configuration & sessions](docs/configuration.md) | Settings, `config.json`, session resume, cost display |
| [Troubleshooting](docs/troubleshooting.md) | Permission resets, controller, `claude` binary issues |
| [Privacy](docs/privacy.md) | Where your voice and data go (spoiler: mostly nowhere) |
| [The PowerUp protocol](docs/protocol.md) | Build your own device plugin or UI against the local WebSocket API |

For contributors: [CONTRIBUTING.md](CONTRIBUTING.md) (build/test/PR rules),
[DESIGN.md](DESIGN.md) (the binding implementation contract), and
[DEVELOPMENT.md](DEVELOPMENT.md) (roadmap, architecture, workstreams).
