# 19. The main window is built around the device; settings open in a drawer

Date: 2026-12-24

## Status

Accepted (2026-12-24; the maintainer chose the "Device first" design, #294
builds it for Windows and Linux and #295 for macOS, DESIGN v2.72 specifies
it). It amends ADR 0015 Decision 1, where the main window's parts are
placed, and keeps ADR 0015 Decisions 2–6. It supersedes the Settings route
of DESIGN v2.6 C ("Opening Settings": the Settings scene and the menu item
fired by `sendAction`) and every place DESIGN puts a part of Settings in a
tab. The v2.6 C keyboard delivery rule is kept.

## Context

Both apps' main windows show a chip header, the last reply card, the
activity feed and the prompt box (ADR 0015). Settings is somewhere else:
on macOS a separate Settings window with seven tabs, on Windows and Linux
a modal overlay with the same seven. Button mappings, the thing a person
changes most, are one of those tabs, two clicks and a window away from
the controller they describe.

The maintainer chose the canvas's "Device first" layout. It shows a large
picture of the chosen device with the button editor beside it, and moves
every other setting into a drawer. The canvas is a sketch. It leaves out
real features (the prompt box, the reply card, the session chips,
approvals) and draws features PowerUp does not have (Open at login, a
menu bar icon, a low battery setting, a Settings file, clicks that act as
real presses).

Six things have to be decided:

1. What the main window shows, and in what order.
2. Where Settings goes, and how it is opened on each OS.
3. What happens to the Buttons, General and Remote tabs.
4. What the canvas shows that the apps will not build.
5. What the window looks like: colours, fonts, contrast.
6. What test mode does now that the editor is always on screen.

## Decision

1. **Both windows show, top to bottom:**
   - a **status header**: the status dot and word, one status line
     ("<controller>[ · <battery>] → <where input goes>"), and the **device
     chips**, one per shown profile;
   - the **session strip**: ADR 0015's chips other than mode and
     controller (project, focus, model, effort, permission, cost);
   - the banners (the permission request; on macOS the Accessibility
     warning);
   - two columns: the **picture column** (a notice, the picture, the hint
     and Show as list, the pad-profile line) and an **aside** (the Selected
     button card, Quick switches, the Last reply card, the activity feed).
     A narrow window stacks them;
   - the **prompt bar**: the prompt box, the mic, Interrupt (Stop), New
     Session and Send;
   - a **footer nav** labelled "Settings" with five entries.

   Every part ADR 0015 placed is still on screen. Only its place changes.
2. **Settings open as a drawer** on the right of the main window, one
   section at a time: Devices, Voice, Where Input Goes, Feedback, Plugins.
   It closes with Done, Escape (never mid-composition) or a click on the
   scrim. ⌘, (macOS) and Ctrl+, (Windows, Linux) open the last section
   used. macOS has no Settings scene: the app menu's Settings… item opens
   the drawer, and it reopens the main window first if it was closed. An
   approval request is shown inside the open drawer, so it is never
   covered and never inert.
3. **Buttons is not a settings section**: the main window is the button
   editor. **Remote and General become one section, Where Input Goes**,
   which holds the control mode (cards titled Built-in and Remote), the
   harness, project and starting settings, the remote target and Claude
   Code's hooks. The local listener moves to Plugins → Local Listener,
   beside the harnesses and profiles that use it. The glossary keeps
   "Harness", "Built-in mode" and "Remote mode" as names.
4. **Only what is real is built.** Open at login, the menu bar icon, the
   low battery setting, the Settings file, clicks that act as presses,
   "Try it" and the canvas's demo approval are not built. Each would need
   its own issue.
5. **Both apps share one flat dark palette** with system fonts (no network
   font). Every border and indicator a person must see reaches 3:1 against
   what it sits on, and states never depend on colour alone (a dashed
   border for a button with no action, words in each chip's accessible
   name).
6. **Test mode keeps its meaning** (presses are shown, nothing is sent).
   It now also ends when a drawer opens or the window loses focus, so the
   controller never seems dead after a switch to the terminal.

## Considered options

- **(a) Device first, with every real function placed.** **Chosen.** It
  puts the editor where the controller is and keeps all of ADR 0015.
- **(b) A restyle only.** Rejected: it is not the chosen design, and
  mappings stay two clicks away.
- **(c) The canvas as drawn**: a one-line activity, no prompt box, no reply
  card, no session chips. Rejected: it drops what ADR 0015 built and what
  people use every turn.
- **(d) A native inspector on macOS** (`.inspector`). Rejected: it is not
  modal, it resizes the content beside it, and it would make the two
  apps' Settings differ.
- **(e) Keep the macOS Settings window beside the drawer.** Rejected: two
  routes to the same rows, and the v2.6 C menu-firing workaround stays.

## Consequences

- Every user-facing string that names a place in Settings changes:
  "Settings → Remote", "→ General", "→ Buttons", "→ Read-back" and "the
  sidebar" go. The core's and both apps' strings, their fixtures and the
  user guides change together (DESIGN v2.72 I).
- The macOS sidebar (the pairing steps, the six-row Controls summary, the
  keyboard hints card) and toolbar go. The pairing steps move into
  Settings → Devices and the picture's notice; the summary is replaced by
  the key styling and the list mode. ⇧⌘D is then in the mic's help and
  the Voice menu, ⌘↩ in the prompt field's placeholder, and ⌘N in the
  File menu and the New Session button's help ("Start a fresh Claude
  session with an empty context (⌘N)"). On Windows and Linux the New
  Session button's title says "(Ctrl+N)".
- On Windows and Linux the window reads Settings whenever it changes, not
  only while the overlay is open. The runtime keeps the microphone list
  instead of listing it for every read (DESIGN v2.72 H).
- One new view table per new rule, played by both apps (DESIGN v2.72 J).
- People who know the old Settings window or overlay need the guides; the
  hand checks cover macOS 14 and 26, Windows 11, one X11 and one Wayland
  desktop.
