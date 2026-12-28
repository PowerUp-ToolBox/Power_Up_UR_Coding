# Privacy

*[← Back to README](../README.md) · [All docs](../README.md#documentation)*

PowerUp is a local app. It contains **no telemetry, no analytics, and no
accounts** — nothing about your usage is collected by the PowerUp project.
Here is exactly where your data goes:

## Your voice

- **Speech-to-text** uses Apple's speech recognition. With **Settings → Voice
  → On-device recognition** turned **on**, audio is processed entirely on your
  Mac and never leaves it. With it **off** (the default, which is usually more
  accurate), macOS may send audio to Apple's servers for recognition under
  [Apple's privacy terms](https://www.apple.com/legal/privacy/). PowerUp
  itself never stores or transmits your audio anywhere.
- **The input level meter** in Settings → Devices opens the microphone
  only while that drawer is open, on your computer. It measures how loud
  the sound is and drops the audio at once: nothing is recorded, kept,
  transcribed or sent.
- **Text-to-speech** (`AVSpeechSynthesizer`) runs entirely on your Mac.

## Your conversations

- What you send to Claude — spoken or typed — goes to **Anthropic** through
  the `claude` CLI, exactly as if you had typed it into Claude Code yourself.
  PowerUp adds no other network destination for your prompts.
- With **Settings → Voice → Summarize long replies** on (off by default), a
  long reply is also sent to a fast model (Haiku) through the same `claude`
  login, to write the short summary that is spoken. That is one more
  request to Anthropic per long reply; it runs in your temp folder, with no
  project files and no tools. On the Mac, Windows and Linux alike.
- The transcript (what you sent, Claude's replies, tool lines and notes) is
  stored **locally** per project (under
  `~/Library/Application Support/PowerUp/` on a Mac, `%APPDATA%\PowerUp` on
  Windows, `~/.config/PowerUp` on Linux). The window doesn't draw it; it
  shows only the last reply. Delete that folder at any time to erase it.
  On the Mac, Windows and Linux alike, a local protocol client that holds
  the listener token also receives each new entry (see "The local listener"
  below). The restored history is never sent.

## The activity feed

- The **Activity** feed in the main window lists the last 20 things
  PowerUp did: each button or key press, what it did and where it went,
  in Remote Control the statuses Claude Code's hooks report, and errors no
  press caused (their text, which can quote a reply or a path). Prompts
  appear in it exactly as they were sent.
- The feed is kept **in memory only**. It is never written to disk, never
  sent to protocol clients or anywhere else, and it is gone when PowerUp
  quits.

## Keyboard shortcuts

- PowerUp only ever hears the **shortcuts you recorded**: each one is
  registered with the system (Carbon hot keys on macOS, system hotkeys on
  Windows and X11, the Global Shortcuts portal on Wayland), which tells
  PowerUp when that combination goes down and up and nothing else. No
  other key you type reaches it, and on macOS this needs no Input
  Monitoring or Accessibility.
- **Recording happens only inside PowerUp's window**, while the Record
  button says "Press your shortcut…". The keys you press then are read to
  make the shortcut and nothing else.
- Shortcuts and their presses are **never logged**. config.json keeps
  each shortcut's keys, its name and its action; the Activity feed (in
  memory only) names a press by the shortcut's name or keys.

## Pedal and macro keys

- With **Settings → Devices → Macro Pad** turned on, PowerUp listens for
  key presses while other apps are in front, which is why macOS asks for Input
  Monitoring. It reacts only to F13–F20. Every other key is ignored as soon
  as it arrives, nothing you type is recorded or stored, and every key still
  reaches the app you are typing in. With the switch off, PowerUp doesn't
  listen at all.
- With **Settings → Devices → Media Remote** turned on, PowerUp sees only the media keys, and only
  takes the ones you gave an action. On macOS this needs Accessibility, the
  same access Remote Control uses. On Windows and on Linux (X11) it needs
  no permission: each mapped key is registered as a system hotkey, so
  PowerUp hears only that key, and only while it has an action.

## The local listener

- Remote Control read-back runs a small HTTP listener bound to
  **127.0.0.1 only** (never a network interface), authenticated with a random
  token stored in your local config. Claude Code hooks on your own machine
  POST to it; nothing remote can reach it. This is the same on the Mac,
  Windows and Linux. On Windows and Linux the token comes from the
  system's secure random source the first time PowerUp starts.
- On Windows the listener holds its port exclusively. Another program on
  your computer can't bind the same port beside PowerUp and take the hook
  posts or protocol clients meant for it.
- The same listener serves the [PowerUp protocol](protocol.md). A program on
  your computer that holds the token can send prompts, approve permissions
  and change settings, and register a device, on the Mac, Windows and Linux
  alike. It also receives each new transcript entry (your prompts, Claude's
  replies and tool lines) and every status change. A registered device does
  nothing until you pick it, and can't start the microphone until you allow
  it. The token is shown in Settings → Plugins → Local Listener so you can
  give it to a script you trust; keep it as private as a password.
- Claude Code's settings file changes only when you click **Install Claude
  Code Hooks** or **Remove Hooks** (or **Remove From Old Folder**, which
  edits the folder you moved away from). It is `settings.json` in the Claude
  Code settings folder you chose in Settings → Where Input Goes → Claude
  Code Hooks, by default `~/.claude/settings.json` (on Windows
  `%USERPROFILE%\.claude\settings.json`). Choosing a folder edits nothing.
  Each time PowerUp first saves a copy beside the file as
  `settings.json.powerup-backup-N`, and those copies stay there until you
  delete them. PowerUp keeps a list of the settings files it installed into
  (`hook-settings-path.txt` in its support folder on the Mac,
  `hook-settings.txt` beside `hook-relay.json` on Windows and Linux), so it
  can tell you when hooks are left in an old folder.

## Configuration

- On the Mac, all settings live in
  `~/Library/Application Support/PowerUp/config.json`, including the
  listener token. Nothing is synced anywhere.
- On Windows and Linux they live in `config.json` in `%APPDATA%\PowerUp` or
  `~/.config/PowerUp` (on Linux readable only by you).
- The hook relay's port and token are in `hook-relay.json`, in
  `%LOCALAPPDATA%\PowerUp` or `~/.local/share/PowerUp`, beside
  `hook-command.txt`, the hook command PowerUp last registered. On Linux
  both are readable only by you.

Any future feature that changes this — for example an optional cloud speech
backend — will be **opt-in and clearly labeled**, never a default.
