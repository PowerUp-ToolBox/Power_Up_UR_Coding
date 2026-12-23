# PowerUp on Windows and Linux (preview)

The Windows and Linux app is being built ticket by ticket (spec #103). It is
not packaged yet (installers come with #182 to #184), so for now you build it
yourself. This page says what works today and how to try it. The
[parity table](parity.md) matches every macOS screen with its counterpart
here, and is the checklist to run before a release.

## What works today

- The transcript: your prompts, Claude's replies (streamed as they arrive),
  tool lines, notes and errors, in the same five kinds of bubbles as the
  macOS app. Each project folder keeps its own history, restored when you
  come back.
- The prompt box: Enter sends, Shift+Enter starts a new line, and Enter
  waits while an input method (Chinese, Japanese, …) is still composing.
- Dictation, on Windows: the mic button, the shortcuts below and a
  controller's talk triggers.
- Controllers on Windows: a DualSense, an Xbox pad or another gamepad, with
  the macOS app's default buttons. The newest one you connect is used
  (Automatic) unless you choose one in Settings → Devices. Only that one
  lights up and rumbles.
- Spoken replies on Windows, in a voice that fits each reply's language.
- Settings (the ⚙ button or Ctrl+,): General, Devices, Voice, Buttons,
  Feedback and Remote. Buttons changes what each control of a DualSense,
  an Xbox pad or another gamepad does; each kind keeps its own layout, and
  **Reset to Defaults** brings back the built-in one. Pairing steps for
  each kind of pad are there and in Devices.
- Pressing the other talk trigger while you hold one cancels the recording:
  nothing is sent, a short notice says so, and the pad buzzes twice. You can choose the project folder there or with **Choose…**, and
  download a speech model from Settings → Voice.
- The header: the mode, controller, status, model, effort, permission-mode
  and cost chips, as in the macOS app (the cost chip hides when the agent
  reports no cost).
- Replies with inline formatting (bold, italics, `code`), tool lines and
  notes. Links show their address when you hover over them; clicking one
  doesn't open it yet.
- The permission banner, when an agent asks: Allow becomes Confirm for a
  destructive request, which takes a second press. Only ACP agents ask
  this way, and they reach this app in a later step.
- The tray icon: Start/Stop Listening (talk to Claude, sent when you stop),
  Speak Replies, Show PowerUp and Quit PowerUp. Closing the window keeps
  PowerUp running in the tray, so a controller still works; quit from the
  tray.
- Foot pedals and macro pads that send F13–F24 (Settings → Devices →
  Pedals and Macro Keys). They are off until you turn them on, because
  while they are on PowerUp takes those keys from every other app, even in
  the background. They work beside the controller in use; set what each
  key does in Settings → Buttons → Keys (F13 holds to talk by default).
- Chinese, Japanese and Korean input: input methods compose in the prompt
  box, and Enter picks a candidate rather than sending.

Not here yet:
- Remote Control (typing into another app).
- ACP agents.
- Summaries of long spoken replies.
- Choosing a speaker: replies use the system's default one.
- Media keys, registered devices and plugins.

Linux has no controllers, dictation or spoken replies yet; they come with
its own adapters.

## Building it

You need Rust (rustup), and on Linux WebKitGTK 4.1
(`sudo apt install libwebkit2gtk-4.1-dev`). From the repository:

```sh
cd rust
cargo run -p powerup-app --release
```

The first time, paste the full path of your project folder into the bar at
the top and choose **Use This Folder**. Claude Code starts there.

Settings and transcripts are kept in `%APPDATA%\PowerUp` on Windows and
`~/.config/PowerUp` on Linux.

## Keyboard shortcuts

These are the macOS app's shortcuts, with Ctrl in place of ⌘:

| Shortcut | What it does |
|---|---|
| Ctrl+D | Dictate into the prompt box: press to start, press again to stop. Nothing is sent until you send it. |
| Ctrl+Shift+D | Talk to Claude: press to start, press again to stop, and what you said is sent at once. |
| Ctrl+Enter (or Enter) | Send the prompt box. |
| Ctrl+N | Start a new session. |
| Ctrl+, | Open Settings. |

Clicking the mic is the same as Ctrl+D. Pressing either shortcut, or the
mic, while a recording runs stops it.

## Setting up dictation (Windows)

Dictation runs on your computer with [whisper.cpp](https://github.com/ggerganov/whisper.cpp);
nothing you say leaves the machine. It needs two things:

1. **`whisper-cli.exe`** from a whisper.cpp release. Put it next to
   `powerup.exe` or in a folder on your PATH.
2. **A speech model**, downloaded once from **Settings → Voice**. `small`
   (about 490 MB) hears better and `base` (about 150 MB) is quicker.
   Nothing is downloaded until you press **Download**.

If either is missing, the app says which one when you press the mic. If
nothing was heard, nothing happens: no empty prompt is sent.
