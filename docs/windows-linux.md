# PowerUp on Windows and Linux (preview)

The Windows and Linux app is being built ticket by ticket (spec #103). It is
not packaged yet (installers come with #182 to #184), so for now you build it
yourself. This page says what works today and how to try it.

## What works today

- The transcript: your prompts, Claude's replies (streamed as they arrive),
  tool lines, notes and errors, in the same five kinds of bubbles as the
  macOS app. Each project folder keeps its own history, restored when you
  come back.
- The prompt box: Enter sends, Shift+Enter starts a new line, and Enter
  waits while an input method (Chinese, Japanese, …) is still composing.
- Dictation, on Windows: the mic button and the shortcuts below.
- The header: the mode, controller, status, model, effort, permission-mode
  and cost chips, as in the macOS app (the cost chip hides when the agent
  reports no cost).
- Replies with inline formatting (bold, italics, `code`), tool lines and
  notes. Links show their address when you hover over them; clicking one
  doesn't open it yet.
- The permission banner, when an agent asks: Allow becomes Confirm for a
  destructive request, which takes a second press. Only ACP agents ask
  this way, and they reach this app in a later step.

Controllers, spoken replies, Settings and the tray come in the next steps.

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

Clicking the mic is the same as Ctrl+D. Pressing either shortcut, or the
mic, while a recording runs stops it.

## Setting up dictation (Windows)

Dictation runs on your computer with [whisper.cpp](https://github.com/ggerganov/whisper.cpp);
nothing you say leaves the machine. It needs two things:

1. **`whisper-cli.exe`** from a whisper.cpp release. Put it next to
   `powerup.exe` or in a folder on your PATH.
2. **A speech model**, downloaded once. A download button is coming to
   Settings → Voice. Until then, run this from `rust/`:

   ```sh
   cargo run -p powerup-platform-windows --bin powerup-dev -- models download small
   ```

   It shows the size (about 490 MB for `small`, 150 MB for `base`) and asks
   before downloading.

If either is missing, the app says which one when you press the mic. If
nothing was heard, nothing happens: no empty prompt is sent.
