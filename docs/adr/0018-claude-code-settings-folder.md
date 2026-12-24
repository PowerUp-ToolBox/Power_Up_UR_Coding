# 18. A Claude Code settings folder setting for the hooks, in both apps

Date: 2026-12-24

## Status

Accepted (2026-12-24; #289 builds it, DESIGN v2.71 specifies it). It
supersedes ADR 0014 point 3 ("The settings file is
`%USERPROFILE%\.claude\settings.json` on Windows and
`$HOME/.claude/settings.json` on Linux … `CLAUDE_CONFIG_DIR` is not read")
and the "always `~/.claude/settings.json`" wording of DESIGN v1.4 and
v2.14.

## Context

Install Claude Code Hooks writes PowerUp's hook entries into Claude Code's
user settings file. Both apps have always used the home folder's file:
`~/.claude/settings.json` on macOS (`HookInstaller.defaultSettingsURL`),
`%USERPROFILE%\.claude\settings.json` on Windows and
`$HOME/.claude/settings.json` on Linux (`real_settings_path`).

Claude Code can be pointed at another folder with `CLAUDE_CONFIG_DIR`.
Someone who does that today has to copy PowerUp's hooks into that folder
by hand (`docs/remote-control.md`), and has to do it again after a port
change. ADR 0014 point 3 kept the environment variable out on purpose: a
GUI app's environment is not the terminal's, so honouring it could edit a
file the session never reads. It said a later change could add the folder
to both apps at once. #289 is that change.

Five things have to be decided:

1. Where the choice is stored, and what "no choice" means.
2. Whether `CLAUDE_CONFIG_DIR` plays any part.
3. What counts as a valid folder.
4. What happens to hooks already installed in the old place when the
   folder moves.
5. Whether the sessions PowerUp starts get the variable.

## Decision

1. **Both apps store one setting, `claudeConfigDir`: an optional absolute
   folder path.** It is a config.json key that the core reads and writes
   (`config::AppConfig::claude_config_dir`), kept verbatim like every other
   path (HK-159). Absent means Claude Code's home folder: `~/.claude` on
   macOS, `%USERPROFILE%\.claude` on Windows, `$HOME/.claude` on Linux. The
   file is always `<folder>/settings.json`. Install, Remove, the hooks
   state line and the listener's script or relay-configuration refresh all
   use that file.
2. **`CLAUDE_CONFIG_DIR` still never picks the file.** 0014's reasoning
   stands: an app started from Finder, the Start menu or a desktop
   launcher doesn't see the terminal's environment. The variable is read
   only to show a hint, "Your terminal's CLAUDE_CONFIG_DIR is …", when this
   process can see it (for example, PowerUp started from that terminal) and
   it isn't the chosen folder already. **Use It** sets the setting, and
   only when the person clicks it.
3. **A blank value is the default, and a value that isn't absolute is
   refused.** Settings never stores a relative folder. A stored value that
   isn't absolute (a hand-edited config.json) counts as absent, and
   Settings shows a problem line naming it.
4. **The chosen settings file is still written only by Install or
   Remove**, with the numbered backup, the symlink rule (Windows and Linux)
   and the atomic write unchanged.
5. **Moving the folder edits nothing. The old place is reported, not
   moved.** Each Install adds the file it wrote to a list
   (`hook-settings.txt` beside `hook-command.txt` on Windows and Linux,
   `hook-settings-path.txt` in the support folder on macOS). Remove, or
   **Remove From Old Folder**, takes a file off the list. After a move,
   Settings looks at the listed files and the home default, other than the
   chosen one. If one still registers PowerUp (the core's `is_registered`,
   or `isInstalled` on macOS), Settings says "Hooks are still in <file>
   (out of date there)" and offers **Remove From Old Folder**, which
   removes only PowerUp's entries there, with the same backup. Install
   never edits the old file, so someone who uses two config folders on
   purpose can keep both.
6. **PowerUp never sets `CLAUDE_CONFIG_DIR` on the sessions it starts.**
   That is out of scope. It doesn't remove it either: the built-in
   session and the summary `claude -p` inherit PowerUp's own environment,
   as before. Started from the Dock, Finder, the Start menu or a desktop
   launcher, that has no `CLAUDE_CONFIG_DIR`, so they read the home
   folder. Started from a terminal that sets it (the case where point 2's
   hint shows), they read that folder, whatever `claudeConfigDir` says.

The Windows and Linux app adds one IPC setting key (`claudeConfigDir`) and
one IPC command (`removeOldHooks`) between the web view and the runtime.
The core adds one config key. The hooks merge, the install-state rules,
the `hooks/` fixtures and the FFI's install-state enum don't change.

## Considered options

- **Honouring `CLAUDE_CONFIG_DIR` when the app sees it.** Rejected: the
  app usually doesn't see it, and when it does it may be a leftover from
  another terminal. Then Install would edit a file the person's session
  never reads, and the hooks would look installed while they never fire.
- **Install moving the entries out of the old place automatically.**
  Rejected: it writes a file the person didn't pick this time, and it
  breaks a deliberate two-folder setup.
- **A new core install state (for example `InstalledElsewhere`).**
  Rejected: it widens the FFI enum and the `install-state.json` fixture for
  what is really a second, independent check of another file.
- **Remembering only the last file installed.** Rejected: after moving B
  to C and installing in C, B would be forgotten while it still has
  PowerUp's entries. The list keeps every file until a Remove clears it.

## Consequences

- People who use `CLAUDE_CONFIG_DIR` pick the same folder once in Settings
  and install there. Nothing has to be copied by hand any more.
- Hooks left in an old folder keep firing for sessions that read it. They
  share PowerUp's hook script (macOS) or relay configuration (Windows and
  Linux) with the chosen folder's hooks. **The rule is the same on every
  OS:** a port change refreshes that file only while the chosen folder
  registers PowerUp (macOS `AppState.refreshHookScriptIfInstalled`, Tauri
  `WindowsHookHost::refresh_config`, both checking only the chosen file).
  So a port change before Install in the new folder leaves the old
  folder's hooks posting to the old port; Install in the new folder
  rewrites the shared file and they reach the listener again. The one
  difference is Remove in the chosen folder: Windows and Linux delete the
  relay configuration, so the old folder's hooks go quiet at once; macOS
  keeps the hook script, so they keep working until the next port change.
  Hence "out of date there".
- The old-place check reads a file the person moved away from. One that
  is gone or isn't valid JSON gives no line, and nothing changes.
- On macOS a folder under Desktop, Documents or Downloads may need a
  permission the open panel's grant doesn't cover on a later launch. A
  file PowerUp can't read reads "Hooks not installed", and Install shows
  why it couldn't read it.
- Tests stay hermetic. On macOS, while the settings override is set, a
  folder outside the temporary directory resolves to the override, and
  `HermeticStorageTests` forbids a real home path next to the setting. On
  Windows and Linux the default is the path the injected hooks host was
  built with, and a test fails if the runtime or the read-back ever looks
  the real path up.
- Not verified here: that Claude Code reads its hooks from
  `<CLAUDE_CONFIG_DIR>/settings.json` on each OS. Tests may not start a
  real `claude`, so it is a maintainer hand check
  (`docs/community-testing.md`).
