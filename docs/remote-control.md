# Remote Control mode

*[← Back to README](../README.md) · [All docs](../README.md#documentation)*

By default, PowerUp runs its own persistent `claude` session for you. But you
can also use it to **drive an existing Claude Code session** running in another
window — either in a **cmux** workspace, a terminal, or any other app. Your
voice, buttons, and text input go *in*, and Claude's replies come *back* via
text-to-speech and the controller lights/haptics, exactly as if you were using
the built-in session.

## When to use Remote Control

You might prefer this if you're already running Claude Code in a terminal or
`cmux` workspace and want to keep all your context there — or if you're working
with someone else and want to share the session and controller-driven input
without spawning a second Claude process. The controller's full palette of
actions (approve, interrupt, cycle model/effort/permission mode, replay,
etc.) all work the same way.

## Setting up Remote Control

1. **Choose a target:** Open **Settings → Where Input Goes**, pick the
   **Remote** card under **Control Mode**, and pick where PowerUp should
   send input under **Send To**. There are three target kinds, and the
   **Target Kind** picker always says which two need a permission:

   - **cmux (no permission needed)** — the default, and the easiest option.
     PowerUp drives cmux over its own local control socket (the `cmux` CLI),
     typing text and sending keys straight into a workspace/surface. Because
     this never goes through the OS's keyboard, macOS doesn't ask for
     Accessibility at all. Pick a workspace from the list, or leave it on
     **Auto (selected workspace)** to always target whichever workspace cmux
     currently shows as `[selected]` (the first one listed when none is).
   - **Terminal / specific app** — PowerUp types into a chosen *running* app
     using **keystroke injection** (simulated key presses), which is why this
     kind **requires Accessibility permission**. To save you hunting through a
     list of every running app, a row of one-click presets for common terminal
     apps — **Terminal, iTerm2, Ghostty, WezTerm, Warp, Alacritty** — sits
     above the running-apps picker; click one to set the target bundle
     directly. (cmux is deliberately *not* one of these presets: injecting
     keystrokes into the cmux window would work, but the dedicated **cmux**
     target kind above reaches it over the socket with no permission needed,
     so the UI steers you there instead.)
   - **Frontmost app** — PowerUp types into whatever app happens to be in
     front at the moment you press a mapped button or finish dictating. This
     is also keystroke injection, so it likewise **requires Accessibility
     permission**.
   - **Auto-submit**: if toggled on (default), PowerUp presses Enter after
     typed text to send it immediately; if off, text lands in the input box and
     waits for you to press Enter yourself.

   If you pick an injection target (Terminal/specific app or Frontmost) and
   Accessibility isn't granted yet, PowerUp doesn't wait for a failed send
   to tell you: the **Accessibility** group in Settings → Where Input Goes
   shows an "Access needed" state with a one-click **Switch to cmux** button
   (flips the target back to cmux, no permission required), and the same
   warning appears as a banner under the **main window's status header** the
   moment you're in Remote mode on an injection target without access —
   *"Remote typing needs Accessibility — use cmux or grant access in
   Settings → Where Input Goes"*, with an **Open Where Input Goes** button.
   Grant access with the **Grant Access** button, or open **System Settings
   → Privacy & Security → Accessibility** and add PowerUp to the list
   manually.

2. **Install Claude Code hooks** (required for voice read-back): PowerUp needs
   to hear when Claude replies, so it installs a small hook into your
   Claude Code settings file (`~/.claude/settings.json`, or the
   `settings.json` of the folder you choose, see
   [Another Claude Code settings folder](#another-claude-code-settings-folder))
   that sends replies to a local listener. Click
   **Install Claude Code Hooks** in the **Claude Code Hooks** group of
   **Settings → Where Input Goes**. This will:
   - Create a numbered backup of your `settings.json` (e.g.
     `settings.json.powerup-backup-1`) in case you need to undo it.
   - Add hook definitions for the `Stop`, `UserPromptSubmit`,
     `Notification`, `SessionEnd` and `PostToolUse` events — these fire for
     **every Claude Code session** you run (including sessions in cmux,
     Terminal, VS Code, or anything else), not just PowerUp. PowerUp only listens to the sessions working in your
     chosen project folder (or a folder inside it) and ignores the rest; with
     no folder chosen it hears every session.
   - **Automatically start a local listener** on your machine (port 48738 by
     default, token-authenticated) that receives those hooks and feeds
     replies back to PowerUp for text-to-speech and the Last reply card. Its
     port and token are in **Settings → Plugins → Local Listener** (the
     **Local Listener ›** link beside its state line takes you there).
   - The listener is only accessible from your machine (`127.0.0.1`), and all
     requests are validated with an auth token generated and stored in your
     config.
   - You can **uninstall the hooks** from the same group at any time — it will
     remove only entries it added and preserve your other hook definitions
     verbatim.
   - A `settings.json` PowerUp can't read as UTF-8 JSON (a syntax error, or
     a file saved as UTF-16) is never touched: install and uninstall stop
     with a message instead.

3. **Toggle mode**: Pick the **Built-in** or **Remote** card under
   **Control Mode** in **Settings → Where Input Goes**, or map the **Toggle
   Built-in / Remote** action to a controller button on the picture in the
   main window. The end of the status line at the top of the window shows
   which mode is active: "→ Built-in" or "→ Remote · cmux ws 11" (or app
   name / frontmost), and **Presses go to** in Quick switches says the
   same; click it to open Where Input Goes.

## How Remote Control works

- **Your input** (voice via push-to-talk, buttons, typed text, etc.) is
  delivered one of two ways depending on the target kind:
  - **cmux target** — shelled out to the `cmux` CLI over its local control
    socket (`cmux send` for text, `cmux send-key` for Enter/Escape/Shift+Tab).
    No macOS permission involved.
  - **Terminal/specific app or Frontmost app** — simulated keystrokes
    (keystroke injection) posted directly to that app, which is why these two
    kinds require Accessibility permission.
- **Multi-line text arrives as one line.** In a terminal a line break is
  Enter, so PowerUp turns every line break in your text (including a pasted
  or dictated paragraph break) into a space before it types anything, on
  every target; the prompt is sent only when Enter is pressed on purpose.
  For cmux, text holding a backslash followed by n, r or t (`\n`, `\r`,
  `\t`, as in a regex or a Windows path) is sent in pieces, so cmux types
  those two characters as written instead of pressing Enter or Tab. PowerUp
  makes at most 12 such cuts, though: in a text with more than a dozen of
  these sequences, cmux still reads the later ones as Enter or Tab, so send
  that kind of text in smaller parts. If
  PowerUp ever can't prepare the text this way, it sends nothing and says
  so ("PowerUp couldn't make that text safe to type…"), rather than typing
  something that might submit early.
- **Dictate to Prompt Box** (L2 by default) adapts to remote mode: releasing
  the hold **types your words into the target's input box without pressing
  Enter** — review and edit them right in cmux/the terminal, then send with
  **L1** (Send Prompt Box: when PowerUp's own box is empty, it presses Enter
  in the target), the Approve button (✕ = Enter), or Enter in that app.
  Push to Talk (R2) still sends immediately, honoring the Auto-submit toggle.
- **Claude's replies** come back via the listener hooks: the focused
  session's reply shows on the **Last reply card** (with "From the Claude
  Code session in your terminal."), is read aloud by text-to-speech (if
  enabled), and triggers light/haptic feedback as usual. Every reply is
  also saved in PowerUp's transcript file. Switching the control mode, either
  way, empties the card and Replay: the reply belongs to the session you left.
- **Session controls** (cycle model, cycle effort, cycle permission mode)
  translate to typed commands (e.g. `/model sonnet`, `/effort high`,
  Shift+Tab for permission mode).
- PowerUp does **not** run a separate `claude` process in remote mode — it's
  purely a remote control for whatever session is already there.
- If the listener detects a reply from a session PowerUp is also running
  locally (unlikely, but possible), it filters it out to avoid echo.
- **Check where a press went in the Activity feed.** The Activity feed
  in the main window names the target of every press, the way the status
  line does:
  `D-Pad Up · Send prompt → sent "Continue" to cmux ws 11`, or
  `Circle (○) · Interrupt → pressed Esc in cmux ws 11`, with the focused
  session after it when you've picked one. A delivery that fails later
  gets its own line (`Remote Control · cmux ws 11 → …`), and the hooks'
  statuses show there too (`Claude Code · my-app → finished`; macOS only
  for now). In Automatic, the workspace named is the one cmux had selected
  when PowerUp last looked.

## cmux remote target — enabling automation access (one-time)

cmux ships with its automation socket locked to `cmuxOnly`, so it rejects control
from any app it didn't launch — including PowerUp (you'll see "cmux refused the
connection"). To let PowerUp drive a cmux session:

1. In cmux: **Settings → Automation → Socket control mode** → choose **Password**
   (recommended) or **Automation**. For Password mode, set a password.
2. **Quit and reopen cmux** — this setting only takes effect on restart.
3. In PowerUp: **Settings → Where Input Goes**, Target Kind = **cmux**, and
   (Password mode) type the same password into "cmux socket password". Click
   **Test connection** — it should flip to "cmux is available" and list your
   workspaces.

If PowerUp instead says "cmux isn’t running", the cmux app is closed (its control
socket doesn't exist yet): open cmux and click **Test connection** again. No
settings need changing.

No Accessibility permission is needed for the cmux target. (The Terminal / Frontmost
targets use keystroke injection instead and require Accessibility.)

## Accessibility & stable signing (persistent permissions)

**If you only use cmux remote targets, you can ignore Accessibility
entirely** — cmux drives the session over its own socket, so PowerUp never
needs it. The "Access needed" note in Settings → Where Input Goes only
applies to the *Frontmost App* and *Specific App* injection targets.

If you *do* want those app-injection targets, macOS needs an Accessibility grant —
but there's a catch for a locally-built app: the default build is **ad-hoc signed**,
and every rebuild gets a new signature, so macOS treats it as a new app and drops
your grant. To make the grant **persist across rebuilds**, create a stable
self-signed identity once:

```bash
./scripts/setup-signing.sh     # asks for your macOS password once (trust step)
./scripts/build.sh             # now signs with the stable identity automatically
tccutil reset Accessibility com.powerup.claudepad   # clear any stale grant
open build/PowerUp.app          # grant Accessibility once — it now sticks
```

`build.sh` uses the stable identity automatically whenever it exists, and falls
back to ad-hoc signing otherwise (so a fresh clone still builds with no setup).

## Another Claude Code settings folder

If you start Claude Code with `CLAUDE_CONFIG_DIR` set, it reads its
settings, and its hooks, from that folder instead of `~/.claude`. PowerUp
can't tell which folder your terminal uses: an app started from the Dock,
Finder, the Start menu or a desktop launcher doesn't see your terminal's
environment. So you tell it once, in **Settings → Where Input Goes → Claude
Code Hooks** (that Claude Code takes its hooks from
`<CLAUDE_CONFIG_DIR>/settings.json` on every system is still being checked;
see [community testing](community-testing.md)):

- **Claude Code settings folder** shows the folder Install uses.
  "Default (~/.claude)" means Claude Code's home folder (on Windows
  `%USERPROFILE%\.claude`).
- **Choose…** picks another folder; hidden folders such as
  `.claude-work` are shown. On Windows and Linux you can also type the
  folder's full path and click **Use This Folder** (the Linux file dialog
  hides folders whose name starts with a dot). **Use Default** goes back
  to the home folder. A path that isn't a full path is refused.
- When PowerUp itself was started from a terminal that sets
  `CLAUDE_CONFIG_DIR` (most often on Linux), Settings shows "Your
  terminal's CLAUDE_CONFIG_DIR is …" with **Use It**. That is only a
  hint: nothing changes until you click.

Choosing a folder doesn't touch any file. Click **Install Claude Code
Hooks** afterwards to add PowerUp to `<folder>/settings.json`, with the
same backup as always, then start a new Claude Code session.

If PowerUp's hooks are still in the folder you moved away from, Settings
says "Hooks are still in <file> (out of date there)". They keep working
for sessions that use that folder, but PowerUp no longer keeps them up to
date. The old folder's hooks share PowerUp's hook script (on a Mac) or
its relay configuration (on Windows and Linux) with the new folder, and
PowerUp brings that up to date after a port change only while the folder
you chose has PowerUp's hooks. So on every system, if you change the port
before you install in the new folder, the old folder's hooks keep sending
to the old port and PowerUp no longer hears them; **Install Claude Code
Hooks** in the new folder fixes that. **Remove Hooks** in the new folder
differs: on Windows and Linux it deletes the relay configuration, so the
old folder's hooks stop reaching PowerUp at once; on a Mac it leaves the
script, so they keep working until the next port change. **Remove From Old Folder**
takes PowerUp's entries out of that file only, after a backup. If you use
two Claude Code folders on purpose, you can install into both: choose
each in turn and click Install, then leave the line alone.

PowerUp never sets `CLAUDE_CONFIG_DIR` for the sessions it starts, and
the folder you choose here doesn't change which folder they read. They get
PowerUp's own environment: started from the Dock, Finder, the Start menu or
a desktop launcher, that has no `CLAUDE_CONFIG_DIR`, so the built-in
session uses the home folder. If PowerUp was started from a terminal that
sets it (when Settings shows the "Your terminal's CLAUDE_CONFIG_DIR is …"
hint), the built-in session reads that folder instead.

## Windows and Linux

The Windows and Linux app has Remote Control too. Open **Settings → Where
Input Goes**, pick the **Remote** card under **Control Mode**, and pick a
target kind under **Send To**. Each kind says under it whether it works on
your system, and why not when it doesn't.

| Target kind | Windows | Linux on X11 | GNOME or KDE on Wayland | Sway and other wlroots desktops |
|---|---|---|---|---|
| **cmux workspace** | When the cmux CLI is installed | When the cmux CLI is installed | When the cmux CLI is installed | When the cmux CLI is installed |
| **A window or program** | Yes | Yes | No | No |
| **Whatever is in front** | Yes | Yes | After your desktop asks once | Only with the virtual keyboard (uinput) turned on |

- **A window or program** brings that window forward, then types. Give the
  program's name: `WindowsTerminal` or `wezterm-gui` on Windows,
  `gnome-terminal`, `konsole` or `wezterm` on Linux. Part of a window's
  title works too, but a short word can match the wrong window.
- **Whatever is in front** types into the window that has the focus when
  you press, so keep the Claude Code session in front. That includes a
  password field. It never types into PowerUp's own window: when PowerUp
  is in front, the Activity feed says so, and nothing is typed. Click into
  your terminal first, then press again. **A window or program** leaves
  PowerUp's own windows out of its search too.
- **cmux** needs the `cmux` command on your PATH. PowerUp checks for it
  each time you open Settings → Where Input Goes (**Check cmux again**
  checks once more).
  The cmux app itself is made for macOS; a port or the cmux TUI may work
  on Windows and Linux, but nobody has confirmed that its commands match
  yet. A `cmux.cmd` or `cmux.bat` is refused, because Windows would read
  characters such as `&` and `%` in your words as commands; install the
  program itself (`cmux.exe`).
- **Windows: windows that run as administrator.** Windows doesn't let an
  app type into a window that runs as administrator unless the app does
  too. Run PowerUp as administrator only if your terminal runs that way.
- **Wayland.** GNOME and KDE show a dialog the first time PowerUp types;
  PowerUp keeps that permission for later runs where the desktop allows.
  No Wayland desktop lets an app bring another app's window forward, so
  **A window or program** isn't offered there. The
  [Linux matrix](windows-linux.md#linux-what-works-on-which-desktop) says
  what each desktop allows.

### Read-back on Windows and Linux

Spoken replies, the Last reply card, the working light, the activity lines
and session focus come back from Claude Code's hooks, as on the Mac.
Without the hooks your words, dictation and buttons still reach the
session; you just read the replies there.

1. Open **Settings → Where Input Goes** with the **Remote** card picked.
   In **Claude Code Hooks** the dot should be green with "Listener running
   on 127.0.0.1:48738" (**Local Listener ›** opens its port and token in
   Settings → Plugins). PowerUp listens only on your own computer, so the
   Windows firewall never asks.
2. Click **Install Claude Code Hooks**. This is the only thing in PowerUp
   that edits Claude Code's settings file, `settings.json` in the
   **Claude Code settings folder** shown just above the button. By
   default that is:
   - Windows: `%USERPROFILE%\.claude\settings.json`
   - Linux: `~/.claude/settings.json`

   PowerUp copies the file to `settings.json.powerup-backup-1` (the next
   free number) first, then adds its own entries for five hooks
   (UserPromptSubmit, PostToolUse, Notification, Stop, SessionEnd). It
   leaves everything else in the file as it was. A settings file that is a
   symlink stays a symlink. **Remove Hooks** takes out only PowerUp's
   entries.
3. Start a new Claude Code session. A session that was already running
   doesn't pick up new hooks.

Each hook runs PowerUp itself, as `"<path to powerup>" hook-relay`, for
example `"C:/Users/me/PowerUp/powerup.exe" hook-relay` or
`"/home/me/Apps/PowerUp.AppImage" hook-relay`. The relay passes the event
to PowerUp in the background and exits at once with status 0, so Claude
never waits for it. If PowerUp isn't running, the hook does nothing and
says nothing. That is on purpose: a hook must never get in Claude's way.
The relay reads its port and token from `hook-relay.json`, in
`%LOCALAPPDATA%\PowerUp` on Windows and `~/.local/share/PowerUp` on Linux.
Settings → Plugins → Local Listener shows the token with a Copy button, for
scripts that use the [PowerUp protocol](protocol.md); there is no Copy curl
Test there.

Things to know:

- **Where PowerUp lives matters.** The hooks name the program's path.
  - On Windows, extract the zip first. A `powerup.exe` run from inside
    Explorer's zip view lives in a temporary folder that goes away.
  - If you move the app or the AppImage, Settings says "out of date".
    Click **Install Claude Code Hooks** again. It replaces the old
    entries.
  - PowerUp refuses a folder whose path has `$`, `%`, `!`, a backtick or a
    double quote, and on Linux a backslash, because Claude Code's shell
    would change those characters. Move PowerUp somewhere without them.
- **Only the remote session's folder counts.** As on the Mac, PowerUp keeps
  only sessions in your project folder or a folder inside it.
- **Using `CLAUDE_CONFIG_DIR`?** Choose the same folder in Claude Code
  Hooks, as
  [Another Claude Code settings folder](#another-claude-code-settings-folder)
  explains. PowerUp never reads the variable on its own.
- **WSL sessions aren't heard.** Their hooks live in the Linux home inside
  WSL, not in your Windows settings file.
- **AppImage without libfuse2.** If your system can't start the AppImage,
  its hook can't start either. Install the deb instead.
- **Moved several times?** PowerUp remembers only the last place it
  registered. Older entries from a copy that's gone stay in the file;
  delete them by hand (each is a `hook-relay` command).

If something goes wrong there:

- **The dot is red.** The line next to it says why. "Port 48738 is already
  in use" means another program, or another user's PowerUp on Linux, holds
  the port: pick another **Port** in Settings → Plugins → Local Listener.
  Hooks already installed follow the new port; the settings file isn't
  touched. On Windows PowerUp holds its port exclusively, so no other
  program can share it while PowerUp listens. A port Windows keeps for
  itself (the ranges Hyper-V, WSL or Docker reserve) also reads "already in
  use"; pick another **Port** there too.
- **Settings says "out of date".** You moved PowerUp, or an older install
  is missing an event. Click **Install Claude Code Hooks** again.
- **The light never goes amber.** Check that Control Mode is Remote,
  that the session runs in your project folder, and that you started it
  after installing the hooks.

- **Not sure where a press went?** Look at the **Activity** feed under the
  Last reply card: each press says what it typed and into which target, and
  a delivery that failed gets a line of its own.
- **Nothing appears and the Activity feed shows an error.** The error says
  what failed: cmux not found or not running, a window not found, or the
  desktop refusing to type. Fix that, or pick another target kind.
- **Words land in the wrong window.** Use the program name instead of a
  title word, or use cmux.
- **Nothing types on Wayland.** Accept your desktop's dialog the first
  time. If you said no, the next press asks again.
- **The target kind you want says "unavailable here".** On Sway, use cmux,
  or turn on the virtual keyboard in Settings → Where Input Goes → On This
  Desktop.

## Troubleshooting Remote Control

**The controller is stuck on amber ("Claude is working…") and won't go
idle.** The working state is driven by hooks: a turn starts on
`UserPromptSubmit` and clears on `Stop` — or on `SessionEnd` if the session
closes mid-turn. Three layers of recovery:

1. **Right now:** press **Interrupt** (○) or **Reject** — both hard-reset the
   turn state. Toggling Built-in/Remote does too.
2. If the hooks line in **Settings → Where Input Goes → Claude Code Hooks**
   says *"out of date — reinstall"*, click **Install Claude Code Hooks**:
   older installs are missing the `SessionEnd` hook, which is exactly what
   clears the state when a session dies without replying.
3. As a last resort, a turn with no hook activity for 15 minutes expires on
   its own, counted from its last sign of life (a tool call or a "Claude
   needs your attention" notification counts). (Long-running turns can legitimately exceed this — the light may
   then go idle early and self-corrects on the session's next event.)

Also worth knowing: the hooks fire for **every** Claude session on your
machine. PowerUp keeps only the sessions working in your project folder or a
folder inside it; sessions in other folders never reach the transcript file,
the Last reply card, the read-back or the light. Switching the project folder drops the old folder's
sessions at once. (With no folder chosen, every session counts.) Within the
folder, any session mid-turn — including a background one — shows as
"working" (map **Cycle Session Focus** to a button to pick ONE session for
read-back, the Last reply card and the light; the rest still log into the
transcript file, and their "finished" shows in the Activity feed). Tool calls
act as a heartbeat (`PostToolUse`), so a long busy turn stays visibly alive —
after updating PowerUp, reinstall the hooks when Settings says "out of date"
to get the heartbeat event added. When a session that never replied goes away, the transcript file notes
"Claude session ended before replying." and the Activity feed shows
"session ended".

**Text isn't appearing in the target app (keystroke injection).** This
requires Accessibility permission — open **Settings → Where Input Goes →
Accessibility** and make sure "Grant Access" worked. Or check **System
Settings → Privacy & Security → Accessibility** manually; PowerUp should be
in the list. After you add it, switch back to PowerUp and try again.

**You're sending text but not hearing voice replies.** Check:
1. Look at the listener's state in **Settings → Plugins → Local Listener**
   (also shown in Where Input Goes → Claude Code Hooks) — does it say
   "Listener running"? If not, the listener isn't bound; click **Install
   Claude Code Hooks** again to restart it. If Settings says the port is
   already in use, another program holds it: PowerUp tries again three times
   (after 2, 4 and 6 seconds) and then stays stopped, so pick a different
   port in **Settings → Plugins → Local Listener**; PowerUp points the
   installed hook script at the new port itself.
2. Are the hooks actually installed? The status line next to the buttons
   should say "Hooks installed". If it says "Hooks not installed", click
   **Install Claude Code Hooks**; if it says "out of date — reinstall", the
   installed script no longer matches your port/token — reinstalling fixes it.
3. Is the Claude Code session actually running in the target app/workspace?
   PowerUp can only read back what exists.
4. Check your firewall — the listener binds to `127.0.0.1:48738` locally; no
   remote traffic should interfere, but a strict localhost firewall could.

**Test the listener directly** (for debugging): the **Token** row in
**Settings → Plugins → Local Listener** shows the token (with a Copy
button), and **Copy curl Test** puts a ready-made test command on the
clipboard. It looks like this:

```sh
curl -s -X POST \
  -H "X-PowerUp-Token: <token from Settings → Plugins → Local Listener>" \
  --data '{"hook_event_name":"Stop","last_assistant_message":"hello"}' \
  http://127.0.0.1:48738/event
```

If this returns a 204 response (or no visible output), the listener is running
and authenticating correctly. If you see a 403 or timeout, check the token
matches what's shown in Settings and the listener status dot is green.
