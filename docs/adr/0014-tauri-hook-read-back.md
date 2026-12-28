# 14. Hook read-back on Windows and Linux: the app binary is its own hook relay

Date: 2026-12-23

## Status

Accepted (2026-12-23; approved by the maintainer in #266; DESIGN v2.58
specifies it and replaces v2.56 G). Point 5 is superseded by ADR 0017
(#273): protocol clients now drive the app. Point 3 is superseded by ADR
0018 (#289): both apps have a Claude Code settings folder setting.

## Context

In Remote Control mode the macOS app reads Claude Code's status back
through Claude Code's hooks. `HookInstaller` merges a quoted
`powerup-hook.sh` into `~/.claude/settings.json`, with a numbered backup
first. The script backgrounds a `curl` that posts the hook's event to
`RemoteListener` on 127.0.0.1, with the `X-PowerUp-Token` header. The core
owns the merge (DESIGN v2.14), the listener's connection policy and
framing (v2.15), and the session's remote-turn rules (`status.rs`,
`session/remote.rs`).

Stage 3.1.4 (v2.33) built the Windows pieces: `WindowsHookHost`,
`hook_relay` and `LoopbackSockets`. Only the `powerup-dev` harness uses
them. #264 (v2.56 G) left read-back out of the Tauri app on purpose,
because it writes the person's Claude settings file. Without it, in
remote mode the light never follows a turn and replies aren't spoken.

Four things have to be decided:

1. What the hook command runs on Windows and Linux.
2. Where the listener lives in the Tauri app.
3. Which settings file it edits.
4. What happens to `/ws` protocol clients, which the core's policy also
   admits on the same port.

## Decision

1. **The hook entry point is a subcommand of the app binary:
   `"<powerup>" hook-relay`.** `main()` dispatches it as its first
   statement, before any store, tray or window. The hook's process reads
   the event from stdin, hands it to a detached copy of itself
   (`hook-relay --post --config <path>`) and exits 0 at once. The copy
   posts it. The command uses the existing `Registration::relay` quoting
   rule: double quotes, forward slashes, and a refusal for `"`, `$`, a
   backtick, `%`, `!` and control characters. The rule means the same in
   Git Bash and in `cmd`. Off Windows a backslash is refused too. Inside
   an AppImage the AppImage file is the program, but only when the process
   really runs inside its own mount (`$APPDIR` set and the binary under
   it).
2. **The listener runs inside the runtime.** It is polled from
   `Runtime::poll()`, which the 15 ms loop in `main.rs` already calls.
   Accepts and reads are non-blocking and cheap under the lock. Hooks
   reach `SessionMachine::hook_event` in order, with no channel and no
   generation race. Tests are deterministic with the core's
   `MockSockets`.
3. **The settings file is `%USERPROFILE%\.claude\settings.json` on
   Windows and `$HOME/.claude/settings.json` on Linux**
   (`real_settings_path`), which Claude Code's own `os.homedir()` matches.
   `CLAUDE_CONFIG_DIR` is not read, as on macOS: the GUI's environment is
   not the terminal's, and honouring it could edit a file the session
   never reads. A later change can add it to both apps at once. The file
   changes only on **Install Claude Code Hooks** or **Remove Hooks**.
4. **Windows and Linux only.** A developer's Mac build of the Tauri app
   runs no listener and offers no Install. It would otherwise race the
   real macOS app for port 48738 and its `~/.claude/settings.json`.
5. **Protocol clients on the same port are welcomed, then left alone.**
   The core's policy admits a `/ws` hello with the listener token. The
   Tauri app answers it as macOS does, with the welcome, the status and
   the session, but it broadcasts nothing later and drops intents, device
   registrations and controls. v2.56 G's "WebSocket intent and
   registration policy" stays deferred. The plugin token stays empty, so
   it accepts no client.

The listener runs whenever the config has a token, as macOS
`syncListener` does. It binds 127.0.0.1 only, so the Windows firewall
never asks.

## Considered options

- **Entry point.**
  - (a) A subcommand of the app binary. **Chosen.** One file to ship: the
    Windows zip carries only `powerup.exe` (v2.48 A), and an AppImage can't
    let outside callers reach a second binary inside it. The path is the
    one the person already runs. The cost is that the binary links the
    web view (WebKitGTK, WebView2), so each hook pays a dynamic-load cost,
    twice. That is acceptable because Claude waits only for the first
    process, which reads stdin, spawns and exits.
  - (b) A separate small `powerup-hook-relay` binary. Fast, but three
    packages change (zip, deb, AppImage), an AppImage can't expose it, and
    the two binaries have to find each other. Rejected.
  - (c) A script, as on macOS: bash with curl, or PowerShell. Windows has
    no single shell (Git Bash or `cmd`). PowerShell takes 300 ms or more
    to start, on Claude's clock, and Windows PowerShell 5.1 aliases `curl`
    to `Invoke-WebRequest`. Rejected.
  - (d) A non-command hook type. Out of scope: the core's merge and every
    `hooks/` fixture assume command hooks.
- **Listener.**
  - (a) In the runtime, polled. **Chosen.**
  - (b) A dedicated thread with channels. More locking and ordering for
    no gain. Rejected.

## Consequences

- The person's settings file is written only by Install or Remove Hooks.
  Each write takes a numbered `settings.json.powerup-backup-N` first,
  merges or removes only PowerUp's entries, and writes atomically. A
  symlinked file stays a symlink and its target is written.
- The app records the command it registered (`hook-command.txt` beside
  the relay configuration). Moving the app or the AppImage breaks the
  hooks until they are installed again, but Settings says "out of date",
  and Install and Remove find the old entries.
- The listener token is minted at first load from the system's secure
  random source and kept in `config.json` (HK-168's rule). On Linux,
  `config.json`, `hook-relay.json` and the record are written 0600.
- Every Claude session on the machine pays a short process start per
  hook, PostToolUse included. It never waits for the post.
- Linux: each user's PowerUp binds its own port. A second user on the
  default port sees "Port in use" in Settings. A post with the wrong
  token is never delivered.
- WSL sessions aren't heard: their hooks live in the Linux home.
- Still left for the maintainer, from v2.33 H: whether Claude Code on
  Windows runs hooks through Git Bash or `cmd`. The command is written for
  both. PowerShell would need `&` in front of a quoted path.
