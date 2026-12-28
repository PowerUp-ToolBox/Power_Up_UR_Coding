# Harnesses — using PowerUp beyond Claude Code

*[← Back to README](../README.md) · [All docs](../README.md#documentation)*

PowerUp's built-in session doesn't have to be Claude Code. **Settings →
General → Harness** picks what the controller and your voice actually drive:

| Choice | What runs | Notes |
|---|---|---|
| **Claude Code (built-in)** | The `claude` CLI over its streaming protocol | The default. Full feature set: live model switch, effort, cost display, session resume |
| **ACP agent → opencode** | [opencode](https://opencode.ai) natively | Needs `opencode` installed and logged in (`opencode auth login`) |
| **ACP agent → Claude Code (ACP bridge)** | Claude Code through the standard [Agent Client Protocol](https://agentclientprotocol.com) bridge | Same login as the CLI; useful as a fallback path |
| **ACP agent → Codex (ACP bridge)** | OpenAI Codex through [codex-acp](https://github.com/agentclientprotocol/codex-acp) | Needs a Codex login; the bridge downloads itself via `npx` |
| **ACP agent → Custom command** | Any ACP-speaking agent you point it at | e.g. a Gemini ACP bridge — paste the command line |

**Settings → Plugins** lists these harnesses too. Turning one off there
removes it from this choice (the one in use stays). The
[devices guide](devices.md) explains the list. In the Windows and Linux
app the ACP rows show as unavailable for now, because that app runs
Claude Code only.

Switching takes effect with your **next message** (the old session is
stopped; nothing is sent anywhere until you speak or type again). Everything
else works the same regardless of harness: push-to-talk, dictate-to-draft,
TTS read-back, the Last reply card, spoken summaries, light bar, haptics,
transcript history.

## Approving what the agent does — from the controller

ACP agents ask before running tools (depending on their permission mode).
When that happens, PowerUp buzzes, says **"Approval needed"**, and the
permission banner under the top bar shows what the agent wants, with Allow
and Deny buttons — e.g. *"The agent wants to: Edit — main.swift"*. The
transcript file keeps the note ("… Press ✕ to allow or ○ to deny.").

- **✕ (Approve)** allows it — always as *allow once*, never "always allow":
  a controller press must not silently grant standing permissions.
- **○ (Reject)** denies it (also *once*).
- **Destructive requests take two presses.** If the request looks like it
  deletes or rewrites things (`rm -rf`, `git reset --hard`, force-push, drop
  table, a `delete`-kind tool…), the first ✕ only *arms* it — PowerUp says
  "Destructive — press again to confirm" and the banner turns red. The second
  ✕ approves; ○ cancels at any point. The two presses must come one after the
  other: if you do anything else in between, the request is disarmed and the
  next ✕ arms it again. One misheard word can never approve a deleted branch.
- A request left hanging when the turn ends or you interrupt is cancelled
  automatically — the agent never waits on a button you'll never press.

## Honest limitations of ACP harnesses (today)

- **Model names are the agent's own.** The Model setting and Model Cycle list
  must use ids the agent knows (opencode examples:
  `openai/gpt-5.3-chat-latest`) — or leave Model on **Default** and let the
  agent decide. Unknown ids are rejected by the agent and PowerUp rolls the
  setting back.
- **No effort setting** (including Ultra/dynamic workflows) — Cycle Effort
  tells you so instead of pretending.
- **No dollar cost** — ACP doesn't report dollars. When the agent reports
  token usage (the Claude bridge does), the cost chip shows tokens instead
  ("12.3k tok"); when nothing is reported (opencode), the chip hides rather
  than show a misleading $0.00.
- **No session resume** — an ACP session starts fresh each time (the
  project's transcript file still keeps the history as usual).
- **Gemini**: no preset yet — install its ACP bridge and use *Custom
  command*. (Codex has a preset; its native cost/resume integration is
  tracked in issue #9.)

## Troubleshooting

**"Couldn't find the … command"** — the agent isn't installed where PowerUp
looks (`~/.opencode/bin`, `/opt/homebrew/bin`, `/usr/local/bin` for opencode;
`npx` for the bridge). Install it, or use *Custom command* with the full
path.

**"The ACP agent couldn't create a session. Is it logged in?"** — run the
agent's login once in a terminal (e.g. `opencode auth login`), then send
your message again.

**The reply chip shows a strange model name** — that's the agent's real
model id (e.g. `opencode/big-pickle` is opencode's default alias); pick a
specific one in Settings → General → Model if you prefer.
