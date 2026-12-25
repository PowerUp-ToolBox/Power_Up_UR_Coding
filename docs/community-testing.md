# Community testing: controllers

*[← Back to README](../README.md) · [All docs](../README.md#documentation)*

PowerUp's maintainer owns a DualSense and nothing else. Every other
controller is checked by people who have one. If you do, the checklist
for your pad below takes about ten minutes. Post the results on the
tracking issue for your pad or open a
[device request](https://github.com/PowerUp-ToolBox/Power_Up_UR_Coding/issues/new?template=device_request.yml)
and say "checklist report" in the title.

Before you start: quit any game or app that uses the controller, pair the
pad (with no controller connected, PowerUp shows the pairing steps above the
picture, and **Settings → Devices → Controller** has them with a picker for
your kind of pad), and open PowerUp. Copy the list into your report and tick
what worked. Write down anything that didn't, and how it went wrong.

Always include:

- macOS version (Apple menu → About This Mac)
- PowerUp version, or the commit you built
- the controller's exact name as **System Settings → Bluetooth** shows it
- Bluetooth or USB

## Xbox controller

PowerUp should treat the pad as an **Xbox Controller** (profile `xbox`).

- [ ] The status line at the top of the window names the pad.
- [ ] The main window shows the **Xbox** picture, its device chip marked
      "In use", and lists A, B, X, Y, the D-pad, LB, RB, LT, RT, both stick
      clicks, View, Menu and the Xbox button, with Xbox glyphs (no ✕ ○ □ △).
- [ ] **Show as list** shows the same names and glyphs.
- [ ] Hold **RT**, say "hello", release: the words are sent to Claude.
- [ ] Hold **LT**, say "hello", release: the words land in the prompt box,
      not sent. **LB** sends the prompt box.
- [ ] **A** approves a permission prompt and **B** interrupts a running
      turn.
- [ ] Holding **RT** and then pressing **LT** cancels the recording, and the
      pad buzzes twice (skip if your pad has no rumble).
- [ ] Each D-pad direction sends its prompt (see
      [Buttons & controls](controls.md#xbox-controller)).
- [ ] Remap **Y** to something else on the picture. It works, and the
      **DualSense** chip's layout is unchanged.
- [ ] **Reset to Defaults** with the Xbox chip picked brings back the Xbox
      layout.
- [ ] The **Xbox button** does nothing in PowerUp by default. If you map an
      action to it, write down whether it fires or macOS takes it first.
- [ ] Unplug or switch off the pad mid-hold of RT: the recording ends and
      is sent; PowerUp shows "No Controller".

## Other gamepads

Any pad that is neither a DualSense nor an Xbox pad (8BitDo, Nintendo
Switch Pro, MFi pads, …) should be a **Gamepad** (profile
`generic-gamepad`) with numbered buttons.

- [ ] The status line at the top of the window names the pad.
- [ ] The main window shows the **Other gamepad** picture, its device chip
      marked "In use", and lists Buttons 1–6, the D-pad, both triggers, both
      stick clicks, Select, Start and Home.
- [ ] Write down which physical button is **Button 1** (bottom), **2**
      (right), **3** (left) and **4** (top) on your pad. On a Nintendo
      layout the letters are swapped, and that's expected.
- [ ] Hold the **right trigger**, speak, release: the words are sent.
- [ ] Hold the **left trigger**, speak, release: the words land in the
      prompt box. **Button 5** (left shoulder) sends it.
- [ ] **Button 1** approves a permission prompt and **Button 2** interrupts.
- [ ] Remapping a button works and leaves the DualSense and Xbox layouts
      unchanged; **Reset to Defaults** restores the layout.
- [ ] **Home** does nothing by default; if you map it, note whether it
      fires.
- [ ] Note any button that never reaches PowerUp (turn on **Test
      buttons** and watch nothing light when you press it).

## DualSense

The DualSense is the maintainer's pad, but reports from other macOS
versions are welcome: run the Xbox list above with PlayStation names
(R2 talks, L2 dictates, Cross approves, Circle interrupts) and add:

- [ ] The touchpad click cycles the permission mode.
- [ ] On macOS 27.2 and later the light bar does not follow PowerUp's
      status (expected: macOS no longer lets apps color it, #203).

## Windows and Linux

The Windows and Linux app picks a pad's profile with one rule, by its USB
ids: a DualSense, a DualSense Edge or a DualShock 4 is **DualSense**; any
Microsoft pad is **Xbox Controller**; anything else is **Gamepad**. The
macOS app gives the same pads the same profiles.

Include in your report:

- Windows version (Settings → System → About), or your Linux distribution,
  its version and desktop (GNOME, KDE, Sway…) on X11 or Wayland
- the PowerUp version, or the commit you built
- the pad's USB ids. On Windows, run `powerup-dev devices`. On Linux, run
  `powerup-linux-dev controller` (or `lsusb`).
- Bluetooth or USB

Then:

- [ ] The main window shows the picture the rule above names, its device
      chip marked "In use", and the status line names the pad.
- [ ] Run the checklist for your kind of pad above (Xbox, Other gamepads
      or DualSense) with the Windows/Linux window: hold the talk trigger,
      approve, interrupt, the D-pad prompts, remapping and Reset to
      Defaults.
- [ ] Unplug the pad while holding the talk trigger: the recording ends
      and is sent, and the status says no controller is connected.
- [ ] **Windows only:** a DualSense lights up and rumbles. Xbox pads go
      through XInput, so any XInput pad shows as an Xbox Controller. A
      DualShock 4 and other non-XInput pads are listed by
      `powerup-dev devices` but not driven yet; report one only if it
      shows up in the app.
- [ ] **Linux only:** with the udev rule installed, a DualSense's light bar
      follows PowerUp's status and it rumbles. Without the rule,
      **Settings → Devices** says what to install. A DualShock 4 needs a
      kernel with the `hid-playstation` driver (6.2 or later) for the
      DualSense button names to be right; write down your kernel
      (`uname -r`) and any button that comes out wrong.


### Settings → Devices checks

Settings → Devices has an input level meter, a Play Test Sound button and
a Pair a Controller row (DESIGN v2.53). On Windows or Linux:

- [ ] Speak: the bar under **Input** moves, and a louder voice fills more
      of it. Pick another microphone: the bar follows it.
- [ ] The system's microphone-in-use indicator shows while Settings →
      Devices is open, and goes away when you open another drawer, close
      the drawer or close the window to the tray.
- [ ] Hold the talk trigger while the drawer is open: dictation works, and
      the bar comes back after it.
- [ ] **Play Test Sound** speaks "This is how PowerUp sounds on this
      speaker." through the Output speaker (the default one on System
      Default), even with spoken replies off.
- [ ] The **Output** picker lists your speakers. Pick one that isn't the
      default (a USB headset or Bluetooth speaker): Play Test Sound and the
      next reply play on it. On Linux, check that a screen reader (Orca)
      still speaks where it did.
- [ ] Unplug that speaker (or turn it off) and open Settings → Devices: the
      line "Your chosen speaker isn't connected …" shows under Output, and
      the test sound plays on the default. Plug it back in, close Settings →
      Devices and open it again (or wait about 30 seconds: PowerUp lists the
      speakers again then), and press Play Test Sound again: it plays on the
      headset. The transcript file has one "disconnected" note and one "is
      back" note.
- [ ] Linux: with the drawer closed, unplug the picked speaker and let a
      reply come straight away: it plays on the default speaker, not
      silently (write down PulseAudio or PipeWire).
- [ ] Linux: pick a speaker, then quit PowerUp from the tray. No
      `speech-dispatcher` with `speechd-<pid>.sock` in its arguments is
      left running (`pgrep -af speechd-`), and `$XDG_RUNTIME_DIR/powerup`
      has no `speechd-*` files.
- [ ] Windows: `powerup-dev outputs` lists the same speakers, and their
      ids stay the same after a restart and a replug (write down whether
      they do).
- [ ] **Open Bluetooth Settings** opens Bluetooth & devices (Windows) or
      your desktop's Bluetooth panel (Linux; write down the desktop). On a
      Linux desktop with none of GNOME's, KDE's or COSMIC's settings or
      blueman installed, the button is off and the row points at
      `bluetoothctl`.

### Button picture checks

The main window shows a picture of the pad (DESIGN v2.54, v2.72, v2.73). On
Windows or Linux:

- [ ] Each device chip (DualSense, Xbox, Other gamepad, Macro Pad) shows a
      picture with every control, and nothing is cut off or overlapping.
      Macro Pad shows F13–F24. Picking a chip doesn't change the controller in
      use. Every label is readable and inside or beside its control.
- [ ] Click ✕ (or A): it lights up and the **Selected button** card names
      it, with its **What it does** menu. Change the action, then press the
      button on the pad: the new action runs.
- [ ] Tab to a control and press Enter or Space: it is selected the same
      way (write down whether you're on WebView2 or WebKitGTK).
- [ ] Set a control to **Send Prompt…**: the box fills with "Continue".
      Clear the box: the warning shows and **Send now** is off. Pick one
      of the starters under the box: it fills in. With a project folder
      chosen, **Send now** sends it.
- [ ] **Show as list** lists every control with its menu; **Show picture**
      goes back. A screen reader (Narrator, Orca) reads each control's name
      and action on the picture.

### Test mode checks

**Test buttons** in the Selected button card shows what each press would do
without doing it (DESIGN v2.55). On Windows or Linux, with a pad connected
and a project folder chosen:

- [ ] Turn on **Test buttons** and press R2, then L2. Both controls light
      (in the picture and with **Show as list**), R2 is ringed until L2
      goes down, and the line says "Would cancel both recordings — nothing
      sent". Nothing records, the mic button stays idle and the pad doesn't
      rumble.
- [ ] Press ✕ (or A) and the d-pad: the line names the action ("Would run
      Approve (Yes)", "Would run Send Prompt: …") and nothing appears in
      the Activity feed or on the Last reply card. **Send now** is off
      while test mode is on.
- [ ] With **Use F13–F24 keys** on, press a pedal or F13: the Macro Pad picture
      lights that key.
- [ ] Turn test mode off, or open a Settings drawer, switch to another
      app, minimize the window or close it to the tray: test mode is off,
      and pressing ✕ approves for real again. Opening the **What it does**
      menu doesn't end it (write down WebView2 or WebKitGTK).
- [ ] Hold R2 to record, then try to turn on **Test buttons**: it stays off
      and says "Finish the recording first."

### Media keys checks

Settings → Devices → Media Remote (DESIGN v2.62, v2.75) works on Windows and on
Linux X11. Turn it on, and play music in any player.

- [ ] The Media Remote chip shows six keys, all at None. Give Play/Pause
      **Approve** and press it: it approves, and the music doesn't pause.
- [ ] Volume Up, left at None, still changes the volume and records
      nothing in the Activity feed.
- [ ] With the Media Remote chip picked and **Test buttons** on, Volume Up
      left at None doesn't light (unlike on a Mac) and still changes the
      volume.
- [ ] While you hold a mapped media key or an F13 pedal to talk, change
      another media key's action on the picture: PowerUp keeps answering.
- [ ] On GNOME or KDE on X11, if the desktop keeps a key, Settings →
      Devices → Media Remote names it; on Xfce a mapped key fires. Write down
      the desktop.
- [ ] On Wayland (Sway, GNOME, KDE): the switch is off with the reason,
      the Media Remote chip says "Unavailable here", and Plugins shows why.

### Remote Control checks

Remote Control types your words and button presses into a Claude Code
session you run yourself (DESIGN v2.56). Start `claude` in a terminal
first, and test only in a session you don't mind changing. For cmux, use
a throwaway workspace and close it afterwards.

- [ ] Settings → Where Input Goes: pick the **Remote** card under
      **Control Mode**. The status line ends "→ Remote · …", and each
      target kind says whether it works on your system.
- [ ] **Whatever is in front**: click into the terminal, then press ✕ (or
      A) on the pad: Enter is pressed there. ○ presses Escape, and Cycle
      Permission Mode presses Shift+Tab (Claude Code's mode line changes).
- [ ] Hold L2 and say a sentence: it is typed into the terminal and not
      sent; the Activity feed says "L2 Trigger · Dictate → typed "…" into
      …".
      Press L1 with PowerUp's prompt box empty: Enter is pressed there.
- [ ] **Whatever is in front** with PowerUp's own window in front: a press
      types nothing, and an amber Activity line says to click into your
      terminal first.
- [ ] Windows: click into PowerUp's prompt box, then hold L2 and say a
      sentence (or press L1 with text in the box): nothing is typed into
      PowerUp, and an amber Activity line says to click into your
      terminal first. Do it again with the project-folder picker open in front
      (the project chip, or Settings → Where Input Goes → Project, Choose…):
      nothing is typed into the picker either.
- [ ] Windows: **A window or program** with `WindowsTerminal` brings it
      forward and types. A terminal run as administrator gives an error
      that says why, unless PowerUp runs as administrator too.
- [ ] Linux on X11: **A window or program** with `gnome-terminal` (or
      `konsole`, `xterm`) brings it forward and types.
- [ ] GNOME or KDE on Wayland: the first press shows the desktop's dialog;
      after you allow it, typing works, and after a restart of PowerUp it
      works without asking again. **A window or program** is marked
      unavailable.
- [ ] Sway: both typing kinds are marked unavailable with the desktop's
      message, and **Use cmux** switches to cmux.
- [ ] cmux (only if a cmux build runs on your system): Settings → Where
      Input Goes lists the workspaces; a prompt sent from PowerUp lands in
      the chosen one. Without cmux, the cmux kind says it couldn't find the
      cmux CLI.

### Activity panel checks

- [ ] The **Activity** feed is always open under the Last reply card.
      Press D-Pad Up: a line says "D-Pad Up · Send prompt → sent "…" to
      Claude Code".
- [ ] Hold R2 (or RT), say a sentence, let go: one line says what was sent.
      Hold and say nothing: "heard nothing". Hold R2 and press L2: "cancelled
      — two holds at once".
- [ ] Press the PS (or Xbox) button, or F19 with **Use F13–F24 keys** on:
      "has no job yet".
- [ ] Press L1 (Send Prompt Box) with words in the prompt box: the line
      says what was sent. Press it with the box empty: "the prompt box is
      empty" (in Remote Control: "pressed Enter in …").
- [ ] The mic button, Ctrl+D and **Test buttons** add no lines. More than 20
      presses keep the newest 20.
- [ ] In Remote Control, a press names the target ("cmux ws 3",
      "WindowsTerminal" or "frontmost"); a press that can't be delivered
      adds a "Remote Control · …" line in amber, naming the target the
      press went to even if the target changed meanwhile.
- [ ] Type a path that isn't a folder into the project bar and choose
      **Use This Folder**: an amber line says "Claude Code · … isn't a
      folder PowerUp can open." (in Remote Control it names the target
      instead).

### Main window checks

The window draws no chat (DESIGN v2.59, v2.72): it shows the status
header, the device picture with the Selected button card, the Last reply
card, the Activity feed and the prompt bar.

- [ ] Send a prompt that takes a while. The card says **Replying…** and
      its text grows, with **Replay** off. When Claude is done it says
      **Last reply** with the whole reply, and the reply is read aloud.
- [ ] Click **Replay**: the reply is read again. While it speaks the
      button says **Stop**; click it and the voice stops. Neither adds an
      Activity line.
- [ ] Turn off Speak Replies (the tray, Quick switches or Settings → Voice):
      the card says "Spoken replies are off. Replay still reads it aloud.",
      and Replay still reads it.
- [ ] **New Session**: the card keeps the last reply, and Replay reads it.
- [ ] Switch to Remote Control and back (Settings → Where Input Goes, or
      Toggle Control Mode): each switch empties the card, and in Remote
      Control it says the reply shows here once the hooks are installed.
- [ ] A reply with `**bold**`, `` `code` `` and a link draws them; a
      long reply scrolls inside the card, and the Activity feed still
      has room on a small window.
- [ ] Ask for a reply with links (for example "Give me the links to the
      Rust and Python home pages, one as a Markdown link and one bare, and
      a mailto: link"). Clicking an https link opens your default browser
      (DESIGN v2.64); Tab to it and press Enter does the same. The
      `mailto:` link only shows its address when you hover over it.
      Dragging across a link to select text doesn't open it.
- [ ] Linux without `xdg-open` and `gio` on the `PATH` (a minimal box):
      clicking a link shows "Couldn't open the link: …" over the prompt box.
- [ ] A DualSense over USB, then over Bluetooth (on Linux, with the udev
      rule): the status line and the pad's device chip show a battery
      percent within a moment,
      a bolt while it charges, amber under 35% and red under 15%. Unplug
      it and plug it back in: the gauge never shows the old reading.
- [ ] Windows, an Xbox pad (DESIGN v2.70): over USB the chip shows
      "Wired"; over the Xbox Wireless Adapter or Bluetooth it shows 10,
      30, 65 or 100%, never a bolt, and the step drops as the battery runs
      down. An Xbox 360 wired pad shows "Wired".
- [ ] Linux, an Xbox pad: through xpadneo (Bluetooth) or a wireless xpad
      pad, the chip shows a percent within a second or two; a wired xpad
      pad shows "--%". A generic pad shows a percent only if
      `/sys/class/power_supply` lists a battery for it.
- [ ] Linux, a DualSense without the udev rule (buttons only): the chip
      shows a percent within a second or two, and a bolt while it charges.
- [ ] The prompt box grows to three lines at most; Shift+Enter makes a
      new line.
- [ ] The project's transcript file in `%APPDATA%\PowerUp` (Linux:
      `~/.config/PowerUp`) still grows with each prompt and reply.
- [ ] With the hooks installed, in Remote Control: a Stop from your
      terminal fills the card with "From the Claude Code session in your
      terminal."

### Device first window checks

The window is built around the device, and Settings opens as a drawer on
the right of it (DESIGN v2.72 K, ADR 0019). Run these on Windows 11, on one
X11 and one Wayland desktop and, for the macOS lines, on macOS 14 and 26
with the app launched as a bundle. Write down which system each answer is
from.

- [ ] Sizes. Windows and Linux: the window opens at 1100×680 and fits a
      1366×768 screen with the taskbar; shrunk to 560×420 it is one column
      with no sideways scrolling, and with a banner showing the page still
      scrolls to everything. macOS: 1180×760 and 980×640; at 980 wide with
      a registered device in the slot (six device chips) the chips wrap
      under the status line and nothing is cut off.
- [ ] The colours and the key states look like the design: a key with no
      action has a dashed outline, and the focus ring has a gap between it
      and the control.
- [ ] Menus and pickers stay readable on the dark window: the macOS
      pickers, WebView2's selects, and WebKitGTK's (also with a light GTK
      theme).
- [ ] Each footer entry under **Settings** (Devices, Voice, Where Input
      Goes, Feedback, Plugins) opens its drawer, and so do ⌘, (macOS) and
      Ctrl+, (Windows and Linux), on the last drawer you used. Escape, a
      click on the dark area and **Done** close it. Escape while a Japanese
      or Chinese input method is composing, or with an open panel, doesn't.
      Tab stays inside the drawer and focus goes back to what opened it.
      VoiceOver, Narrator and Orca announce a dialog. With reduced motion
      on, the drawer doesn't slide.
- [ ] macOS (do this on macOS 26): close the main window, then choose
      **Settings…** in the app menu and press ⌘,: each reopens the window
      with the drawer. The pad's Show Window reopens it with no drawer. Try
      it once after the window was shown, and once on a launch that never
      showed it. Type a listener port or a model cycle, press Escape (or
      Done, the dark area, another drawer), open it again: the value was
      kept.
- [ ] An approval request while a drawer is open shows its banner at the
      top of the drawer; Allow and Deny work with the mouse and with ✕/○.
- [ ] With a real DualSense, the outline of its picture follows the light
      bar, and stays grey with the light bar off or on a Mac that can't
      drive it.
- [ ] Test mode ends when you switch to the terminal, open a drawer,
      minimise the window or hide it to the tray, but not when you open the
      **What it does** menu (WebKitGTK, WebView2).
- [ ] Every function once: Send, Enter and ⌘↩ (Ctrl+Enter), dictation;
      Replay and Stop; Interrupt and New Session in the prompt bar; the
      project chip opens the folder picker in one click; picking a device
      chip leaves the controller in use alone; **Turn On** above the Macro Pad
      and Media Remote pictures; Send now (off in test mode); the input meter
      runs only while Devices is open; opening Where Input Goes checks the
      remote target again; the hooks and settings folder rows; Copy beside
      the token.
- [ ] Chinese, Japanese and Korean text shows in the right glyphs on
      Windows and Linux. macOS: the status header sits in the title bar's
      row, the window buttons clear the status dot and line up with the
      header, dragging an empty part of the header moves the window, full
      screen works, and the View menu has no Show Tab Bar.

### Profiles folder checks

Your own profile files live in `%APPDATA%\PowerUp\Profiles` on Windows and
`~/.config/PowerUp/Profiles` on Linux (DESIGN v2.60). The format is in
[Device profile files](profiles.md).

- [ ] Settings → Plugins: the Profiles group starts with the folder's path,
      **Show Folder** and **Rescan**. Show Folder opens Explorer (Windows)
      or the file manager (Linux, also from the AppImage) at that folder,
      making it the first time.
- [ ] Drop a file with broken JSON in the folder and press **Rescan**: a
      row named after the file says "Didn't load: …" and its switch is off.
- [ ] Drop a valid profile (the example in profiles.md) and press
      **Rescan**: it gets a row "Profiles folder · <file>" and a device
      chip in the main window with its `defaultMapping`. Change one
      control: the others keep the file's actions. **Reset to Defaults**
      brings the file's layout back.
- [ ] Turn the file's profile off in Plugins: its device chip goes.
- [ ] A file whose id is `xbox` is listed as not loaded, and the built-in
      Xbox profile stays on.

### Profile match checks

A file attaches to your pad when its `match` holds and its controls name
their `element`s (DESIGN v2.61, [Which profile a controller
uses](profiles.md#which-profile-a-controller-uses)). On Linux,
`powerup-linux-dev controller` (or `lsusb`) shows your pad's vendor and
product ids; on Windows only a DualSense has them, so use `vendorID` 1356
and `productID` 3302 there, or a `namePattern` of `Xbox Controller` for an
Xbox pad.

- [ ] Write a file with your pad's ids in `match` and `"element": "south"`
      on a control mapped to Approve, then press **Rescan**: the line under
      the picture says "Uses: <your file's name> — Matched <file> by vendor
      ID …", and the bottom face button approves.
- [ ] Pick **Other gamepad** in **Profile for this controller**: the line
      says "Picked by hand". Unplug the pad and plug it back in: the pick
      stays. Pick **Automatic**: the file applies again.
- [ ] Hold the talk trigger and press **Rescan** after editing the file:
      the recording stops, as when the pad disconnects; nothing stays stuck.
- [ ] On a DualSense matched by a file, the light bar and rumble still
      work.

### Hook read-back checks

Read-back edits your Claude Code settings file, so look at it before and
after (DESIGN v2.58). Test with a Claude Code session in a folder you
don't mind changing, set as PowerUp's project folder.

- [ ] Windows: extract the zip first. Settings → Plugins → Local
      Listener: the dot is green, "Listener running on 127.0.0.1:48738".
      Settings → Where Input Goes → Claude Code Hooks (with the Remote
      card picked) shows the same line, with **Local Listener ›** to get
      back to it.
- [ ] **Install Claude Code Hooks** (Where Input Goes): the line says "Hooks
      installed", and `%USERPROFILE%\.claude\settings.json` (Linux:
      `~/.claude/settings.json`) has PowerUp's five `hook-relay` entries
      beside anything that was there. A `settings.json.powerup-backup-1`
      holds the old file.
- [ ] Start a new Claude Code session in the project folder, in Remote
      Control mode, with a pad connected. Send a prompt: the light bar goes
      amber and the status word says Claude is working. When Claude replies,
      the reply is spoken and shown on the Last reply card, the bar goes
      back, and the Activity feed says "Claude Code · <folder> → finished".
- [ ] Windows: do that once in Windows Terminal with Git Bash and once with
      `cmd` as the shell, if you can choose it. Say which shell your
      Claude Code ran the hook with, if you know.
- [ ] Windows: put PowerUp in a folder with spaces and parentheses (for
      example `PowerUp (1)`), install again, and check a turn still lights
      the bar.
- [ ] A session in another folder doesn't light the bar and isn't spoken.
- [ ] Change **Port** (Plugins → Local Listener) to another number: the dot
      comes back green on the new port, the line still says "Hooks
      installed", and `settings.json` is unchanged (no new backup).
- [ ] Linux, AppImage: move the AppImage. Settings says "out of date".
      Install again: it says "Hooks installed", and the old path is gone
      from `settings.json`.
- [ ] **Remove Hooks**: only PowerUp's entries leave `settings.json`.
- [ ] Windows, with the dot green: a second program can't take the port.
      In PowerShell, `$s = [Net.Sockets.Socket]::new('InterNetwork',
      'Stream', 'Tcp'); $s.SetSocketOption('Socket', 'ReuseAddress', $true);
      $s.Bind([Net.IPEndPoint]::new([Net.IPAddress]::Loopback, 48738))`
      fails (use your Port if you changed it), then `$s.Close()`. The next
      turn still lights the bar.
- [ ] Windows: right after a turn, quit PowerUp and start it again. The
      dot is green again within about 12 seconds.

### Claude Code settings folder checks

These check that Claude Code really reads its hooks from
`<CLAUDE_CONFIG_DIR>/settings.json`, which PowerUp's tests can't (DESIGN
v2.71 I). Do them on Windows, Linux and, if you can, the Mac. Use an empty
folder made for the test, for example `~/.claude-powerup-test`.

- [ ] Settings → Where Input Goes → Claude Code Hooks: **Claude Code
      settings folder** says "Default (…)". **Choose…** shows dot-folders
      (on Linux, type the path and click **Use This Folder** if the dialog
      hides them). Pick the test folder: the note under the buttons names
      `<folder>/settings.json`, and no file changes yet.
- [ ] **Install Claude Code Hooks**: `<folder>/settings.json` has
      PowerUp's entries, and your home `.claude/settings.json` is
      unchanged.
- [ ] In a terminal, start Claude Code with `CLAUDE_CONFIG_DIR` set to the
      test folder, in the project folder, in Remote Control mode. Send a
      prompt: the light goes amber and the reply is spoken. Say whether it
      did, and on which system.
- [ ] Linux: start PowerUp from a terminal where `CLAUDE_CONFIG_DIR` is
      set to another folder. Claude Code Hooks shows "Your terminal's
      CLAUDE_CONFIG_DIR is …"; **Use It** picks it.
- [ ] **Use Default**. If the test folder still has PowerUp's hooks,
      Claude Code Hooks says "Hooks are still in … (out of date there)".
      **Remove From Old Folder**: only PowerUp's entries leave that file, a
      `settings.json.powerup-backup-N` is beside it, and the line goes
      away.
- [ ] Type a path that isn't a full path (Windows and Linux): Settings
      refuses it kindly and the folder doesn't change.

### Registered device checks

A script can present itself as a controller (DESIGN v2.63). Run the fake
pedal on Windows 11 and on Ubuntu (deb and AppImage), with PowerUp
running: `python3 docs/examples/fake-pedal.py <token> [port]`. Copy the
token from Settings → Plugins → Local Listener.

- [ ] The script prints a `welcome`, a `status`, a `session` and a
      `deviceState` with `"light":"#000000"`. Settings → Devices →
      Registered Devices lists Fake Pedal, and the Controller menu has it.
      The status line doesn't change: Automatic never picks it.
- [ ] Pick **Fake Pedal** in the Controller menu. The script prints a
      `deviceState` with the idle light (`#00ff33`).
- [ ] Press Enter in the script (the pedal goes down), then Enter again.
      The script prints an `untrusted_device` error, nothing records, and
      the Activity feed says "Pedal · … may not start the microphone —
      allow it in Settings → Devices".
- [ ] Turn on **May start the microphone** for it. Hold the pedal (Enter),
      speak, release (Enter): it records and sends, and the script prints
      `listening`, then the other states.
- [ ] Hold the pedal and press Ctrl-C in the script: the recording ends
      and what you said is sent. Fake Pedal leaves the Controller menu
      (it stays listed as "not connected" while it is picked), and its row
      shows "— not connected" with **Remove**. Remove takes the row away.
- [ ] Run `websocat ws://127.0.0.1:48738/ws`, say hello with the token, then
      `{"type":"intent","intent":"sendPrompt","text":"say hi"}`: the prompt
      is sent, and the client hears `status` and `transcript` messages.

### ACP agent checks

PowerUp drives ACP agents on Windows and Linux too (DESIGN v2.67). Run
these on Windows 11 and on Ubuntu (X11 and Wayland, deb and AppImage),
with opencode and Node.js installed and logged in. The tests only ever
run a scripted mock agent, so these are the only checks with real
agents.

- [ ] Settings → Where Input Goes → Harness (with the Built-in card
      picked) → **ACP agent**, Agent **opencode**. Send a prompt: the reply
      streams, the status line ends "→ Built-in · opencode", and the
      session strip shows the model and, after the turn, tokens instead of
      dollars.
- [ ] Agent **Claude Code (ACP bridge)** (npx). Ask for a file edit: the
      banner shows what it wants. Allow it once from the banner, and the
      next one with ✕ on the controller. Ask for `git reset --hard`: the
      first Allow turns the button into Confirm, the second answers.
- [ ] Start PowerUp from a terminal running Claude Code, and repeat the
      bridge check: the bridge still starts.
- [ ] Agent **Codex (ACP bridge)**: the session reaches ready.
- [ ] Agent **Custom command**, by full path and by a bare name on PATH
      (on Windows an npm `.cmd` shim): it runs. Note a full path that
      holds a space: it doesn't (as on a Mac).
- [ ] Press Stop and New Session: no agent, `node` or `cmd.exe` is left
      running (Task Manager, `ps -ef | grep -E 'node|opencode'`). On
      Windows none is expected at all (DESIGN v2.69); report any you see.
- [ ] Rename opencode out of the way: "Couldn't find the opencode command"
      shows, and nothing starts.
- [ ] Settings → Plugins lists the four ACP agents with working switches.
      Turn one off: it leaves the Agent picker unless it is the chosen one.
- [ ] Windows: `powerup-dev acp --agent claudeBridge` runs the bridge in a
      terminal; `/allow` answers a request, `/quit` ends it.

### Leftover process checks (Windows)

On Windows PowerUp ends each helper together with what it started
(DESIGN v2.69). Run these on Windows 11 with Claude Code installed by npm
(so `claude` is `claude.cmd`), with Node.js, and with Task Manager's
Details tab open. After each step, no `node.exe` or `cmd.exe` of
PowerUp's is left.

- [ ] Built-in Claude Code: send a prompt, then press **Stop**; send
      another, then **New Session**; then switch **Harness** to ACP agent
      and back to Claude Code.
- [ ] Agent **Claude Code (ACP bridge)** (npx): Stop and New Session.
- [ ] Turn on Summarize long replies, ask for a long answer, and start
      talking while the summary is being made: its `claude` ends.
- [ ] Quit PowerUp from the tray while a turn runs.
- [ ] Ask Claude to start a dev server in the background, then press
      Stop: the server ends too (on purpose; macOS keeps it). A browser
      that was already open stays open.
- [ ] Start PowerUp from Windows Terminal and from VS Code's terminal:
      Claude still starts. If its error output says "couldn't group a
      helper's processes", note the terminal and the Windows build.
