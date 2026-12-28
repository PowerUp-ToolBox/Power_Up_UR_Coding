# 15. The main window shows status, the last reply and the activity feed, not a chat

Date: 2026-12-23

## Status

Accepted (2026-12-23; the maintainer chose the last-reply card in #258, and
#267 builds it; DESIGN v2.59 specifies it). It closes decision #258. It
amends DESIGN's MainView spec ("Center: transcript list…", "Bottom bar"),
the v1.x "B. Main-window layout" text, v2.37's transcript list for the
Tauri window and v2.57 D's place for the activity feed.

Amended by ADR 0019 (2026-12-24, DESIGN v2.72): Decision 1's order and
places are replaced by the Device first window (the status header and
device chips, the session strip, the picture column and the aside that
holds the Last reply card and the feed, the prompt bar, the footer nav).
Decisions 2–6 stand as written.

## Context

PowerUp is becoming a hardware and routing manager: devices, button
mapping, voice in and out, where input goes, feedback and plugins. You talk
to Claude Code where it already runs.

Both main windows are still built around a chat:

- macOS: `ConversationPane`, `TranscriptScrollView` and `ComposerBar` in
  `MainView.swift`, and the bubble views in `ComponentViews.swift`.
- Windows and Linux: `<main id="transcript">` in `index.html`, and
  `bubble()`, `renderEntries()` and `renderLive()` in `app.js`.

In remote mode the transcript is mostly hook notes. But Built-in mode must
stay:

- On Windows and Linux it is the zero-setup default.
- ACP agents run only built-in.
- Remote read-back on Windows and Linux comes from #266 (ADR 0014), and it
  needs the hooks installed in the person's Claude settings file.

So the built-in session's replies need a home that is not a chat.

## Decision

1. **Both windows show, top to bottom:**
   - the header as it is: the status pill, the mode chip, the focus chip,
     the project picker or chip, the session chips. This is the "status
     and where input goes" surface.
   - the permission banner, as it is.
   - a **Last reply card**.
   - the **activity feed**, moved into the main pane and always open.
   - a **compact prompt box** with the mic and Send. The Tauri app keeps
     Stop and New Session beside it, as the macOS toolbar keeps them.
2. **The card shows exactly what Replay Last Reply would speak.**
   - Built-in mode: the newest successful turn's result text. Remote mode:
     the focused session's Stop reply.
   - While a built-in turn streams, the card shows the live text, titled
     "Replying…".
   - Replies are still spoken as today. The card's Replay/Stop button goes
     through the same intents as the pad's buttons.
3. **Approvals stay on the banner** (Allow/Confirm/Deny) and on ✕/○.
   Nothing about them depended on the transcript view.
4. **The prompt box stays**, as a field of one to three lines. It is not a
   chat composer: it has no history.
5. **The transcript is still recorded exactly as today:**
   - the per-project JSON Lines file on disk (`TranscriptStore` on macOS,
     the Tauri `Store`);
   - the 800-entry list in memory and its restore when a project opens;
   - on macOS, each new entry is still sent to protocol clients as a
     `transcript` message. The restored history never was, and the Tauri
     app sends protocol clients nothing after the welcome (ADR 0014).
   It is only not drawn.
6. **An Error note made while no press is open is a Failure line in the
   feed**, so that removing the bubbles never hides an error. This covers
   session errors and the app's own (a microphone that fails during a
   toggle capture, speech recognition not allowed, a settings file that
   can't be saved). An error inside a press stays that press's result. A
   remote delivery failure keeps its own line (v2.57), and makes no second
   one.

## Considered options

- **(a) A last-reply card.** **Chosen.** It is the smallest change, it
  keeps Built-in mode, and it is the same shape on every OS.
- **(b) Make Remote the default.** Rejected:
  - the first run would need a terminal or cmux, and the hooks installed,
    which writes `~/.claude/settings.json`;
  - ACP agents can't run remotely.
- **(c) Drop Built-in mode.** Rejected. It removes the only zero-setup
  path, the ACP harnesses, and the model, effort, permission and cost
  chips. #258 says Built-in stays.
- **(d) Keep the transcript (the status quo).** Rejected by #258.

What to do with the prompt box:

- **(i) Remove it.** Rejected. Removing it breaks:
  - Dictate to Prompt Box (L2/LT) and Send Prompt Box (L1/LB) in built-in
    mode, whose review step is the box;
  - the Tauri app's Send Prompt Box, which works only because the web view
    answers the `sendDraft` event from `#prompt`;
  - v2.57's refusal words (`PROMPT_BOX_EMPTY`);
  - the promise that the app works with no controller (⌘D/⌘↩, Ctrl+D, the
    mic button).
- **(ii) Keep it as a small field that is always shown.** **Chosen.**
- **(iii) Hide it behind a setting.** Rejected. It adds a core config key,
  and when hidden it breaks dictation review.

## Consequences

- Built-in users no longer see tool lines, earlier replies or the restored
  history. They stay in the per-project transcript file, and on macOS new
  entries still reach protocol clients.
- The card keeps the previous reply across New Session and project
  switches, because Replay does: the core only ever replaces the last
  reply. After a relaunch the card is empty until the next reply.
- The replies of unfocused remote sessions stay out of the card. The feed
  shows their "finished" status line.
- Some notes were seen only as bubbles. They now go only to the transcript
  file:
  - battery low (the controller chip shows the battery);
  - a microphone or speaker going away or coming back;
  - "Spoken replies on/off" (the pad's haptic, the tray and Settings show
    it);
  - "Focused session ended — back to hearing everything." (the focus chip
    goes away);
  - "<folder> Claude session ended before replying." (the feed shows
    "session ended");
  - the hooks' "installed" and "removed" notes, which Settings → Remote
    also shows (macOS: the hook status line; Tauri: the read-back notice);
  - a built-in harness Notification, which is still spoken.
  A later ticket can add "Open transcript file" if people miss them.
- The activity feed now also holds errors made outside a press, so
  `CONTEXT.md`'s "Activity feed" grows, and the privacy guide says error
  text may be in it.
- The Swift transcript views and the Tauri bubble code are deleted.
- No protocol, config or wire change.
