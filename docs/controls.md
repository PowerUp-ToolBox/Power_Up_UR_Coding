# Buttons & controls

*[← Back to README](../README.md) · [All docs](../README.md#documentation)*

## Default button mapping

PowerUp knows three kinds of controller and picks one by itself when a pad
connects (each has a device chip at the top of the main window, and every
kind keeps its own mapping):

- **DualSense** — the PS5 controller (a PS4 DualShock 4 uses the same
  layout).
- **Xbox Controller** — Xbox Series X|S and Bluetooth Xbox One pads.
- **Gamepad** — any other controller macOS recognizes. Its buttons are
  numbered, because PowerUp can't know how they are labelled.

The three layouts put the same actions in the same places. The tables
below are the defaults.

### DualSense

| Button | Action |
|---|---|
| R2 (trigger) | Push to Talk (hold to record, release to send) |
| Cross (✕) | Approve (sends "Yes") |
| Circle (○) | Interrupt (stops Claude's current turn) |
| Square (□) | Send prompt: "Continue" |
| Triangle (△) | Stop Speaking |
| L1 | Send Prompt Box |
| R1 | Toggle Speech (TTS on/off) |
| D-Pad Up | Send prompt: "Run the tests and report the results" |
| D-Pad Down | Send prompt: "Explain what you just did, briefly" |
| D-Pad Left | Send prompt: "Undo the last change you made" |
| D-Pad Right | Send prompt: "Commit the current changes with a good message" |
| Options | New Session |
| Create | Show Window |
| L3 (Left Stick Click) | Cycle Model |
| R3 (Right Stick Click) | Cycle Effort |
| Touchpad | Cycle Permission Mode |
| L2 (trigger) | Dictate to Prompt Box (hold to dictate; nothing is sent) |
| PS | None (unmapped by default — free for you to use) |

### Xbox controller

| Button | Action |
|---|---|
| RT (trigger) | Push to Talk (hold to record, release to send) |
| A | Approve (sends "Yes") |
| B | Interrupt (stops Claude's current turn) |
| X | Send prompt: "Continue" |
| Y | Stop Speaking |
| LB | Send Prompt Box |
| RB | Toggle Speech (TTS on/off) |
| D-Pad Up / Down / Left / Right | The same four prompts as on the DualSense |
| Menu | New Session |
| View | Show Window |
| Left Stick Click | Cycle Model |
| Right Stick Click | Cycle Effort |
| LT (trigger) | Dictate to Prompt Box (hold to dictate; nothing is sent) |
| Xbox button | None (macOS may take it for itself) |

The Xbox pad has no touchpad, so **Cycle Permission Mode** has no button by
default; map it to any button you like.

### Other gamepads

| Button | Action |
|---|---|
| Right Trigger | Push to Talk (hold to record, release to send) |
| Button 1 (bottom face button) | Approve (sends "Yes") |
| Button 2 (right face button) | Interrupt (stops Claude's current turn) |
| Button 3 (left face button) | Send prompt: "Continue" |
| Button 4 (top face button) | Stop Speaking |
| Button 5 (left shoulder) | Send Prompt Box |
| Button 6 (right shoulder) | Toggle Speech (TTS on/off) |
| D-Pad Up / Down / Left / Right | The same four prompts as on the DualSense |
| Start | New Session |
| Select | Show Window |
| Left Stick Click | Cycle Model |
| Right Stick Click | Cycle Effort |
| Left Trigger | Dictate to Prompt Box (hold to dictate; nothing is sent) |
| Home | None (macOS may take it for itself) |

Own an Xbox pad or another controller? The
[community testing checklist](community-testing.md) takes ten minutes and
is how these layouts get checked on real hardware.

Every mapping is fully customizable from the **button editor** in the main
window, including retargeting the built-in actions or attaching your own
custom prompts. "Reset to Defaults" restores the shown device's table at any
time and leaves the other kinds of controller alone.

### Changing a button on the picture

The main window is built around a **picture** of the device: a drawing of
the controller, keypad or media keys with every control on it, labelled ✕,
L2, F13 and so on. The
**device chips** at the top of the window (DualSense, Xbox, Other gamepad,
Macro Pad, Media Remote, Keyboard, and any device of your own) pick which picture
is shown;
they never change which controller is in use. The chip of the controller
in use says "In use" and carries its battery. Click a control (or Tab to it
and press Space) and the **Selected button** card beside the picture shows
its name and its **What it does** menu, with a line under it that says what
the action does in the current control mode. Hover a control to see what
it does now. A control with no action has a dashed outline and a dimmer
label. On the DualSense picture the light-bar strips beside the touchpad
show the light bar's colour while that DualSense is in use with its light
on, and stay grey otherwise.

- **Send Prompt…** shows the prompt box, filled with "Continue" if the
  button had no prompt before, and two helpers:
  - **Start from** fills the box with a ready prompt: "Continue", or one
    of the d-pad's defaults ("Run the tests and report the results" and so
    on). Edit it afterwards if you like.
  - **Send now** sends the prompt right away, exactly as pressing the
    button would. It's a real message to Claude, not a preview, so it
    needs a project folder (or Remote Control) and some text.
- A Send Prompt button with an empty prompt says **"This button sends
  nothing until it has a prompt."**
- **Show as list** switches to a list of every control with its menu, the
  way the editor used to look. It works well with the keyboard alone and
  with VoiceOver or Narrator. **Show picture** switches back.
- A device without a picture always uses the list. That covers devices
  that registered over the protocol, profile files and
  the [Keyboard](#your-own-keyboard-shortcuts), whose list shows each
  shortcut's keys.
- With the pedal and macro keys or the media keys turned off, the Macro Pad or
  Media Remote picture says so above it, with a **Turn On** button.

Edits save the moment you make them, in either view.

Beside the Selected button card, **Quick switches** turn spoken replies,
the light bar and haptics on and off, and **Presses go to** names where
your presses go now; click it to open **Settings → Where Input Goes**.

### Testing your buttons

Turn on **Test buttons** (in the Selected button card) to see what each
control does before you rely on it. While it's on:

- **Nothing is sent.** Presses don't reach Claude, nothing records, the pad
  doesn't rumble and nothing is added to the transcript file. **Send now**
  is off too.
- The control you hold lights up, in the picture and in the list. Hold R2
  and then L2 and both light, as they would mid-recording.
- One line says what the last press would have done: "Would start
  recording — sent when you let go", "Would cancel both recordings —
  nothing sent", "Would run Approve (Yes)", "Has no job yet" and so on.
  The control that would own the recording is ringed (macOS adds a
  **Would record** badge in the list).
- Pedals and macro keys (F13–F24) light the Macro Pad picture; on macOS the
  media keys light the Media Remote picture. Your recorded shortcuts light
  their row on the Keyboard list, the ones with no action too (test mode
  holds every shortcut while it's on, and it only runs while PowerUp's
  window is in front).

It can't be turned on while you're recording ("Finish the recording
first."). It turns off by itself when you open a Settings drawer, switch
to another app, or the window goes out of sight (minimized, hidden or
closed to the tray), so your controller never stays silent without you
seeing why. The mic button and the ⌘D/Ctrl+D shortcuts keep working while
it's on; only button presses are tested.

### Seeing what a press did

The **Activity** feed in the main window, beside the picture under the Last
reply card and always open (on every system), lists the last 20 presses,
newest first, each as *control · action → what happened*:

- `R2 Trigger · Talk → sent "Run the tests" to Claude Code`
- `L2 Trigger · Dictate → put "fix the flaky test" in the prompt box`
- `Cross (✕) · Approve → answered "Yes"`
- `R2 Trigger · Talk → heard nothing`, or `cancelled — two holds at once`
- `PS Button · has no job yet` for a button or key with nothing mapped to it
  (on a Mac, an unmapped F13–F20 or media key adds no line: it still does
  its usual job, such as changing the volume)
- `L1 Bumper · Send prompt box → the prompt box is empty` when there was
  nothing to send

A hold's line appears when its recording ends. A recorded shortcut's line
names it by its name, else its keys (`⌃⌥P · Talk → sent …`). The mic
button, PowerUp's own window shortcuts (⌘D, ⇧⌘D, ⌘↩ and so on) and test
mode add no lines. An error that no press
caused (a refused send from the prompt box, a Claude turn that ended with
an error, a microphone that failed) is a line of its own, in amber, such
as `Claude Code · No Claude session is running. …`; in Remote Control
mode it names the remote target instead. The feed is kept only while
PowerUp runs (see [Privacy](privacy.md#the-activity-feed)).

### The Last reply card

Above the feed, the **Last reply** card shows exactly what **Replay Last
Reply** would read aloud: Claude's newest reply in built-in mode, or the
focused session's reply in Remote Control mode. While Claude is still
writing, it shows the text so far, titled **Replying…**. Its button is
**Replay** (the same as a Replay Last Reply press), or **Stop** while
PowerUp is speaking (the same as Stop Speaking). Like every on-screen
button it adds no Activity line. The card keeps the last reply after New
Session and a project switch, because Replay does. Switching the control
mode (built-in ↔ Remote Control) empties it, and Replay with it: that reply
came from the session you just left. After a relaunch it is empty until the
next reply. Earlier replies and tool lines aren't shown:
they are in the [transcript file](configuration.md#transcript-history).

The reply is drawn with its inline formatting: bold, italics, `code`,
strikethrough and links. A link to a web page (an `http` or `https`
address, including a bare address the reply typed) opens in your default
browser when you click it; on Windows and Linux you can also Tab to it and
press Enter. Any other kind of link (a file, an e-mail address, a custom
app's link) shows its address when you hover over it and does nothing,
so a reply can never open something on your computer.

**Show as list** under the picture lists every control of the shown device
and whatever each one is currently mapped to — handy when you've customized
things and forgotten what's where.

> **A note on the PS button.** It ships unmapped by default, so this mostly
> doesn't come up — but if you do map something to it, depending on your macOS
> version and setup the PS/home button can be grabbed by the system (it may
> open the Game Overlay or do nothing at all) before PowerUp ever sees it. If
> your mapping doesn't fire, that's why — just remap the action to any other
> free button on the picture in the main window.

> **Upgrading from an older PowerUp?** Your saved `config.json` keeps
> whatever mapping you already had — L1/L2/L3/R3/Touchpad/PS will stay
> wherever you left them until you press **Reset to Defaults** in the
> **Selected button** card. Nothing changes underfoot automatically.

## The three core controls

Once your controller is paired, three buttons cover the whole voice loop
with Claude:

- **L2 — dictate to the prompt box.** Hold, speak, release; your words land
  in the prompt box for review. Nothing is sent yet.
- **L1 — send the prompt box.** Whatever's sitting in the box (typed,
  dictated, or a mix) goes to Claude right now.
- **R2 — talk straight to Claude.** Hold, speak, release; the transcript is
  sent the instant you let go, no review step.

Everything else on the pad — approve/interrupt/quick prompts/session
controls — builds on top of that core loop.

## Two ways to talk to Claude

There are two voice actions, and the difference is *when* your words leave the
building:

- **Push to Talk** (R2 by default) — hold, speak, release. The transcript goes
  straight to Claude the moment you let go. Fast, hands-free, no safety net.
- **Dictate to Prompt Box** (L2 by default) — hold, speak, release, and the
  words land in the prompt box at the bottom of the window instead. **Nothing
  is sent.** You get to read it first.

### Dictate → review → send

This is the flow to use when the instruction matters and you'd rather not
discover a misheard filename halfway through a refactor:

1. **Hold L2** and say what you want. The words stream into the prompt box
   live, as you speak — you can watch the sentence build up.
2. **Release L2.** The final transcript stays in the box. Claude hasn't seen
   anything yet.
3. **Edit it** if the recognizer got a name or a path wrong — click into the
   box and fix it like any other text field.
4. **Send it** with **L1** (Send Prompt Box), the send arrow in the
   window, or by pressing **Return** in the box. Typed text and dictated text
   go out through exactly the same door.

A few details worth knowing:

- If the box already has text in it, dictation is **appended** after it (with a
  space), so you can dictate a sentence, type a correction, and dictate some
  more.
- If nothing usable was heard, PowerUp puts the box back exactly as it was and
  buzzes the controller twice — your typed text is never eaten by a failed
  dictation.
- **Changed your mind? Press the other trigger.** Pressing a second voice
  button (say L2 while you hold R2) **cancels** the recording: nothing is
  sent, the prompt box goes back to how it was, and the controller buzzes
  twice. Releasing either trigger afterwards does nothing. Otherwise only the
  button that started the recording can end it. (The mic button and ⌘D are
  the exception: a click or press always stops whatever is recording. A
  controller press never cancels a recording you started from the mic button
  or the keyboard.)
- **In [Remote Control mode](remote-control.md)** the review happens where
  your session lives: releasing L2 **types the words into the remote input
  box** (cmux or the terminal) without pressing Enter — edit them there if
  needed, then send with **L1** (with PowerUp's own box empty, Send Prompt Box
  presses Enter in the target), the Approve button (✕), or Enter in that app.
  The L2 → L1 flow works the same in both modes.

## One controller, one microphone, one speaker

PowerUp has three **slots**, and each one holds at most one device:

- **Controller** — the controller your presses come from.
- **Input** — the microphone PowerUp listens to.
- **Output** — the speaker PowerUp talks through.

A device that is not in a slot is ignored, never merged. All three choices
sit together in **Settings → Devices**; Input and Output are covered in
[Voice & speech](voice.md#input-and-output-your-microphone-and-speaker).

**The Controller slot.** It is **Automatic** by default: the most recently
connected controller is the one in use, and if it disconnects the next most
recent takes over. With one controller nothing changes — it just works.
With two paired (say one on the desk and one on the couch), pick one in the
**Controller** menu to pin the slot to it:

- Only the controller in the slot does anything. A press on the other one is
  ignored, its light bar stays dark, and its low-battery warning never
  interrupts you. The menu marks the one in use with "— in use".
- If the pinned controller is switched off, the menu shows it as "— not
  connected" and **no** controller responds until it comes back; PowerUp
  shows "No Controller", and if another controller is on, the note above the
  picture names the one it is waiting for instead of showing the pairing
  steps. It takes the slot back by itself when it reconnects, so pinning is
  a one-time choice. Pick **Automatic** to use whichever controller is on
  instead.
- Changing the Controller slot (in Settings → Devices, or because the
  controller in use disconnected) while you are holding a voice button stops
  that recording, just as switching the controller off mid-hold does.

Your keyboard, the mouse and the on-screen mic button are not devices in a
slot: they keep working whatever the Controller slot holds, even when it is
empty. That includes the [shortcuts you record](#your-own-keyboard-shortcuts):
a hold on one isn't ended by a controller leaving.

**Two voice holds cancel both.** On the controller in use, pressing a
second voice button while you hold the first (L2 while holding R2, or the
other way round) **cancels** the recording: nothing is sent, the prompt box
goes back to how it was, and the controller buzzes twice. Releasing either trigger
afterwards does nothing. A light brush of a trigger does not count as a
press, so it never cancels a dictation. A controller press never cancels a
recording you started from the mic button or the keyboard; it is ignored
instead.

## The light bar

On macOS before 27.2, the DualSense light bar shows what PowerUp is doing:
green when ready, red while it listens, amber while Claude works, purple
while it speaks, and dark with no controller in use. Turn it off in
**Settings → Feedback → Light bar**.

**On macOS 27.2 and later the light bar does not change.** macOS no longer
passes an app's light-bar colors to the controller, over Bluetooth or USB,
so the bar keeps the dim red macOS gives it. PowerUp stops sending colors
there, and the **Light bar** toggle is off and greyed out with a short note.
Your saved choice is kept, so it comes back if a later macOS lets apps
color the bar again. The status dot in the PowerUp window still shows the
same colors.

## No controller? Keyboard and mouse cover everything

The controller is an accessory, not a requirement — the whole record →
review → send loop works without one:

- **Click the mic button** (the round button left of the prompt box) to start
  dictating into the prompt box; click it again to stop. Exactly like the L2
  hold, nothing is sent until you send it.
- **⌘D — Dictate to Prompt Box.** Same as clicking the mic: press once to
  start, press again to stop. Also in the **Voice** menu.
- **⇧⌘D — Talk to Claude.** The keyboard version of R2: press to start
  recording, press again to stop — and the transcript is **sent immediately**
  when you stop.
- **⌘↩ (or the send arrow)** sends the prompt box, same as L1. **⌘N** starts
  a new session.

A click of the mic (or ⌘D / ⇧⌘D) while *anything* is recording — including a
capture started from a controller hold — stops that recording. The prompt
box's placeholder, the mic button's tooltip and the menus show the
shortcuts too, so you never have to remember them.

Tool permission prompts are covered as well: the banner that appears when the
agent asks to run something has **Allow** and **Deny** buttons you can click —
the same rules as ✕/○, including the two-click confirm on destructive
requests. In [Remote Control mode](remote-control.md), clicking the mic (or
⌘D) dictates into the **remote session's** input box, exactly like an L2
hold there.

## Foot pedals and macro pads (F13–F20)

A foot pedal, macro pad or spare keyboard that sends **F13–F20** is
PowerUp's **Macro Pad**, and it works alongside the controller. Turn it on
in **Settings → Devices → Macro Pad**. It is off by default.

| Key | Default action |
|---|---|
| F13 | Talk to Claude: hold to record, release to send (like R2) |
| F14 | Dictate to the prompt box (like L2) |
| F15 | Send the prompt box |
| F16 | Approve (like ✕) |
| F17 | Interrupt (like ○) |
| F18 | Stop speaking |
| F19, F20 | nothing |

Change these by picking the **Macro Pad** chip at the top of the main window.
Most pedal makers' apps can be set to send F13–F20. The Macro Pad picture shows
F13–F20 on macOS and F13–F24 on Windows and Linux.

- **It works while any app is in front.** PowerUp only *listens* for these
  keys; they still reach the app in front. Your ⌘ shortcuts are unchanged,
  and an F-key pressed with ⌘, ⌃ or ⌥ is left alone.
- **macOS asks for Input Monitoring.** Settings explains why before macOS
  shows its prompt. PowerUp reacts only to F13–F20 and never records or
  stores what you type. macOS may ask you to quit and reopen PowerUp after
  you allow it.
- **The pedal and the controller share one hold.** Holding F13 while you also
  hold R2 cancels both, just as two triggers do. The controller turning off
  doesn't end a recording you're holding with the pedal.
- **F21–F24** are not available on macOS, which has no key codes for them.

## Media keys

The media keys of a keyboard, headset or remote can be PowerUp buttons
too, as the **Media Remote**:

- play/pause
- next track
- previous track
- volume up
- volume down
- mute

Turn them on in **Settings → Devices → Media Remote**. They are off by
default. Give a key an action by picking the **Media Remote** chip at the top
of the main window: every key starts at *Nothing*.

**A media key you give an action is taken from every other app.** If
play/pause starts a recording, it no longer plays or pauses your music.
Keys left at *Nothing* keep working as usual, and so does any media key
pressed with ⌘, ⌃ or ⌥. Turn the switch off to give the keys back.

Taking a key from other apps needs **Accessibility** access. It is the same
access Remote Control uses, asked for with the same **Grant Access** button.

On **Windows and Linux** it is the same switch and the same Media Remote
chip:

- There is no access to grant. Each key you give an action is registered as
  a system hotkey while the switch is on, and let go again when you set it
  back to *None* (the macOS app says *Nothing*) or turn the switch off.
- On Linux this works on X11 only. Wayland desktops, even with the Global
  Shortcuts portal, don't let an app take only the keys you mapped, so the
  switch is off and says why, and the Media Remote chip says
  "Unavailable here".
- Your desktop may already keep a key (GNOME's and KDE's media keys on
  X11). Then Settings → Devices → Media Remote says "Your desktop or another
  app keeps Play/Pause", and the key keeps its usual job. Free it in the
  desktop's keyboard shortcut settings, then turn the switch off and on.
- On Windows a mapped volume key no longer shows the volume overlay.
- Holding a media key to talk depends on the keyboard or headset telling
  Windows the key is still down; if a hold ends at once, give the key a
  tap action instead.

## Your own keyboard shortcuts

Without a pedal you can still drive Claude Code from the keyboard you
have, from any app, holds included. Pick the **Keyboard** chip at the top
of the main window:

1. Click **Record Shortcut** and press the combination, say ⌃⌥P on a Mac
   or Ctrl+Alt+F9 on Windows. While you hold the modifiers the button
   shows them; Escape cancels.
2. The shortcut appears in the list with its keys. Pick **What it does**
   for it in the Selected button card, as for any button. Talk to Claude
   works as a hold: press to start recording, let go to send.
3. Give it a **Name** if you like ("Walkie"). **Record Again** changes its
   keys and keeps its name and action; **Remove Shortcut** gives the keys
   back to other apps.

Rules that keep your typing safe:

- **A shortcut needs ⌃, ⌥ or ⌘** (Ctrl, Alt or Win on Windows, Ctrl, Alt
  or Super on Linux). Shift alone isn't enough, so plain typing is never
  caught.
- PowerUp refuses, and says why, a combination that would break
  something: Escape, its own window shortcuts (⌘D, ⇧⌘D, ⌘N, ⌘↩, ⌘,), your
  system's (⌘Q, ⌘Tab, Alt+Tab, the shortcuts on in System Settings ›
  Keyboard › Keyboard Shortcuts …), every app's Copy, Paste, Cut, Undo,
  Redo and Select All, and ⌃C and ⌃D (a terminal's stop and end). On a
  Mac ⌥ alone (or ⌥⇧) can't be used; on Windows F12 can't, nor Ctrl+Alt
  with a letter, digit or punctuation key, which is AltGr there.
- A risky but useful combination is allowed with a note under the bar
  (⌘ alone with a letter, a ⌃ key on a Mac, a Win or Super chord,
  Ctrl+Alt+Space on Windows, ⌃⌥ with VoiceOver on).
- Up to 12 shortcuts.
- **A key is named by the letter it types.** On a German keyboard ⌘ with
  the key marked Z is ⌘Z (Undo, so refused), wherever that key sits. A key
  whose character PowerUp doesn't know (ß, é) can't be part of a
  shortcut.

**A shortcut works in any app once it has an action.** Only then is it
taken from other apps; one left at *Nothing* reaches the app in front as
usual. Each one's line in the Selected button card says whether it is on
("On: works in any app.") or why not ("Couldn't claim ⌃⌥P: another app
uses it."). While you record, every shortcut is let go so the new keys
reach PowerUp, and the line is hidden until you're done.

**Holds end when you walk away.** Locking the screen, the computer going
to sleep or switching users ends a held shortcut, so a Talk hold never
keeps the microphone on.

**One switch for all of them:** **Keyboard Shortcuts** in Settings →
Devices → **Keyboard**. Off, PowerUp holds none, other apps get those
keys, and the chip reads Off. **Show Shortcuts** there opens the Keyboard
chip.

Per system:

- **macOS** needs no permission: PowerUp registers each shortcut with
  macOS and only ever hears those. If another app has Secure Keyboard
  Entry on (Terminal's menu, or a password field), macOS may hold your
  shortcuts back until it ends; the bar says so.
- **Windows:** a Win shortcut that Windows keeps reads "Windows keeps it,
  or another app uses it". An Alt or Win shortcut doesn't open the menu
  bar or the Start menu when you let go.
- **Linux on X11** works like Windows. A shortcut whose key your keyboard
  layout doesn't have says so.
- **Linux on Wayland** (GNOME 48 or later, KDE Plasma, Hyprland) goes
  through the desktop's Global Shortcuts dialog: your desktop asks you to
  confirm the list, and the keys you recorded are only a suggestion, so
  the line says which keys the desktop chose ("On: your desktop set it to
  …"). There every recorded shortcut is bound, and one with no action is
  ignored. Recording, removing or recording again asks again; renaming
  doesn't. If you declined, **Ask Again** shows the dialog again. A desktop
  with neither X11 nor that dialog says "Unavailable here".

## Your own devices

A device PowerUp doesn't know can get its own names, glyphs and default
layout from a profile file you write. See [Device profile files](profiles.md).

When a profile file matches a gamepad, its controls and layout replace the
built-in table above for that gamepad, and the line under its picture says
so ("Uses: <profile> — Matched <file> by …"). Its **Profile for this
controller** menu picks a profile by hand, or goes back to the built-in one.
See [Which profile a controller uses](profiles.md#which-profile-a-controller-uses).

## Session control actions

Three actions step through a value instead of sending a fixed message —
handy for changing how Claude behaves mid-session without touching a
keyboard:

- **Cycle Model** — advances `Model Cycle` (Settings → Where Input Goes →
  Starting Settings, default `sonnet, opus, haiku, fable`) to the next alias
  and applies it to the *running* session immediately, no restart needed.
- **Cycle Effort** — advances through
  `low → medium → high → xhigh → ultra → low…`. **Ultra** is more than a
  level: it runs Claude Code at maximum effort *and* asks it to orchestrate
  dynamic multi-agent workflows on substantial tasks (your prompts carry the
  `ultracode` keyword) — expect deeper, slower, costlier turns. Built-in
  Claude Code only; ACP harnesses have no effort setting. The `default`
  setting (which simply omits the `--effort` flag) is not part of the cycle
  — it's only reachable from **Settings → Where Input Goes → Starting
  Settings → Effort**. Unlike model and permission mode, effort has no live
  switch: PowerUp restarts the `claude` process with `--effort` and
  `--resume <sessionID>`, so **the conversation is preserved** — you just
  get a brief pause while the session comes back up. If Claude is mid-turn
  when you cycle effort, PowerUp waits for the turn to finish first, then
  restarts.
- **Cycle Project** *(unmapped by default — assign it on the picture in the
  main window)* — steps through your recent project folders. **Each folder
  is its own conversation**: its transcript file swaps in and its own
  session resumes, so you can bounce between several pieces of work from the
  pad. Folders join the recent list whenever you pick them with the folder
  picker (kept in Settings → Where Input Goes → Project, up to 8).
- **Cycle Session Focus** *(unmapped by default; Remote Control mode)* — when
  several Claude sessions are running (cmux workspaces, background agents),
  every reply is spoken by default. Focus steps through **All → each active
  session → All**; with a focus set, only that session is read aloud, buzzes,
  drives the amber light and fills the Last reply card — everything else
  still logs (folder-prefixed) in the transcript file, and its "finished"
  shows in the Activity feed. The focused folder shows as an amber chip in
  the session strip under the status header.
- **Cycle Permission Mode** — advances through `acceptEdits → plan →
  default → acceptEdits…` and applies live. `bypassPermissions` is
  deliberately left out of this cycle — a stray button press should never
  silently escalate to auto-approving everything; switch to it explicitly
  in Settings → Where Input Goes → Starting Settings if you want it.

Each cycle announces what changed as a spoken phrase (e.g. "Effort: high")
when TTS is on, and always logs a note in the transcript file. The current
model, effort, and permission mode are also shown live as capsule chips in
the **session strip** under the status header at the top of the window.
The header above it shows the status word and a line with the controller's
name and battery (on Windows an Xbox pad shows one of four steps, or "Wired"
on a cable; on Linux a pad shows its battery when its driver reports one; a
pad that reports none shows "--%" on its chip) — so a controller-driven
change is visible at a glance and updates the instant it happens. If the CLI rejects a
change, PowerUp reverts the setting and shows the error in the Activity feed
rather than leaving the app and the session out of sync.

## Interrupting Claude

Pressing **Interrupt** (Circle by default, or mapped to any other button)
sends a stop request to the running `claude` process using its documented
control-request protocol, which safely halts the current turn without
ending the session or losing conversation history — you can keep talking
right away. If nothing is running yet, Interrupt is a no-op and PowerUp
tells you there's nothing to interrupt rather than pretending it worked.
