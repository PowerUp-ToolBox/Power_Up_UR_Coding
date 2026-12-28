# AGENTS.md

Guidance for AI coding agents working on this repository. It carries the same
rules as CLAUDE.md (which Claude Code reads); where anything here seems to
disagree with DESIGN.md, DESIGN.md wins.

PowerUp is a native macOS SwiftUI app that turns a PS5 DualSense controller
into a voice remote for coding agents — Claude Code natively, and opencode,
Codex, and other harnesses through the ACP (Agent Client Protocol) adapter.
Swift 5.9 / SwiftPM, no Xcode project, no third-party dependencies.

## Read these first

- **DESIGN.md** — the **binding implementation contract**. It specifies exact
  cross-module signatures, the verified `claude` CLI wire protocol, and default
  behavior, amended by addenda (v1.1 … v2.2; higher-numbered addenda supersede
  lower-numbered text where they conflict). Code against it exactly; don't invent, rename, or
  widen cross-module APIs. If a module needs something the contract doesn't
  provide, solve it privately inside that module's file. Protocol details
  marked "verified live" were tested against a real claude CLI (v2.1.243) —
  treat them as ground truth over intuition.
- **DEVELOPMENT.md** — the cross-platform/multi-device/multi-harness roadmap:
  milestones M1–M6, workstreams (`ws:*` issue labels), and ADR-gated open
  decisions.
- **CONTRIBUTING.md** — contributor-facing build/test/PR rules.
- **README.md** is a short front page by design; user documentation lives in
  `docs/` (getting-started, controls, voice, harnesses, remote-control,
  configuration, troubleshooting, privacy, protocol). A change that alters
  user-facing behavior must update the matching `docs/` guide in the same PR —
  never re-grow the README. ADRs live in `docs/adr/`; the glossary is
  `CONTEXT.md` — use its terms. README.md changes must
  be mirrored in README.zh-CN.md and README.ja.md (English is canonical).

## Build, test, run

```sh
./scripts/build-core.sh debug  # Rust core bridge; once, and after any rust/ change
swift build            # debug build
swift test             # unit tests — fast, no hardware, no network
./scripts/build.sh     # release build → build/PowerUp.app (assembled + signed)
open build/PowerUp.app # ALWAYS launch as a bundle — macOS TCC permissions
                       # track bundle identity; running the raw binary breaks them
```

CI (`.github/workflows/ci.yml`) runs build, tests, the bundle pipeline, and
bundle verification on every PR; green CI is a merge requirement. `dco.yml`
enforces DCO sign-offs.

## The Rust core (stage 2)

Stage 2 of `PLAN-any-device-any-os.md` moves platform-independent logic into
the Rust library `powerup-core` (ADR 0012); Swift keeps the UI and every
Apple-framework adapter.

```sh
(cd rust && cargo test && cargo clippy --all-targets -- -D warnings)
./scripts/build-core.sh debug     # bridge → rust/build/ (xcframework + Swift)
swift test                        # app tests plus Tests/PowerUpCoreTests
```

`cargo test` needs Python 3 for the mock ACP agent test
(`tests/acp_mock_agent.rs`; `POWERUP_PYTHON`, else `python3`, else
`python`); it skips without one, except on CI, where that fails.

The app always links the core (slice 2.2): `swift build` and `swift test`
need `./scripts/build-core.sh` to have run, and again after any change under
`rust/`; without `rust/build/` the manifest stops with that instruction.
Rust and a full Xcode are build requirements, and `scripts/build.sh` fails
clearly without them. CI runs the cargo job on macOS, Windows and Linux.

- **Workspace.** `rust/` holds `powerup-core` (the logic), `powerup-core-ffi`
  (the uniffi bridge the macOS app links), `powerup-platform-windows` (the
  Windows platform adapters and the `powerup-dev` harness; it builds on every
  OS, its Windows code behind `cfg(windows)`), `powerup-app` (the Tauri v2
  app for Windows and Linux) and `uniffi-bindgen` (generates the Swift side).
  The compiler is pinned in `rust/rust-toolchain.toml`.
- **The Tauri app.** `powerup-app` is not a default workspace member, so
  plain `cargo build` and `cargo test` skip it. Build it with
  `cargo build -p powerup-app` (Linux needs WebKitGTK 4.1:
  `libwebkit2gtk-4.1-dev`). Its front end is static files in `ui/`, with no
  build step and no npm dependencies, and it reaches the Rust side only
  through the typed IPC in `src/ipc.rs`. `index.html` and `style.css` are
  the Device first window (DESIGN v2.72, ADR 0019); `view.js` holds the pure
  view rules (no DOM), `dom.js` the shared DOM helpers and render roots,
  `app.js` the status header, banners, reply card, activity feed and prompt
  bar, `editor.js` the device chips and the always-on button editor,
  `drawer.js` the Settings drawer (open, close, Escape, the focus trap) and
  `settings.js` the five drawer sections. `node --test "ui-tests/*.test.js"`
  (run from `rust/powerup-app`) checks the view rules and, in
  `markup.test.js`, the window's markup (every id the scripts look up, no
  `style=` or `innerHTML`, the dialog and radio group roles). On a Mac,
  build it with `TAURI_CONFIG='{"identifier":"com.powerup.tauri-dev"}'` so
  its web view data never shares the macOS app's bundle id. It keeps its
  files in `~/Library/Application Support/PowerUp (Tauri dev)` there, never
  the macOS app's. A cross-check for Windows from another OS needs `llvm-rc`
  for the app's Windows resource. CI's Windows job builds it natively.
- **Platform adapters.** `powerup_core::platform` defines them as traits, with
  mocks in `platform::mock` and the rules on top of them in `platform::drive`.
  Logic tests use the mocks, never hardware. To check Windows code from
  another OS: `rustup target add x86_64-pc-windows-msvc`, then
  `cargo clippy --target x86_64-pc-windows-msvc -p powerup-platform-windows --all-targets`.
- **What lives there.** The device layer (intents, actions, mappings,
  profiles, the Controller slot rule and the hold rule) lives in
  `powerup-core` since slice 2.2; the app reaches it only through
  `CoreBridge.swift` (DESIGN v2.11). Since slice 2.3 it also holds the
  Claude adapter's rules (`harness::claude`: the stream-json parser, the
  stdout line splitter, the stdin lines, the launch argv and the process
  rules, played against `Tests/Fixtures/harness/`), the session state
  machine with remote mode (`session`, played against every
  `Tests/Fixtures/session/` scenario), the status derivation (`status`,
  against `Tests/Fixtures/status/`) and the destructive-action classifier
  (`harness::destructive`), reached through `CoreBridgeHarness.swift` and
  `CoreBridgeSession.swift` (DESIGN v2.12). The core returns effects and
  the platform carries them out in order (CONTEXT.md, "Effect"):
  ClaudeService owns the process and pipes, AppState the adapters,
  config, transcript, speech and remote injector. Since slice 2.4 it also
  holds the ACP adapter's JSON-RPC rules, the agent presets and the
  environment scrub list (`harness::acp`, DESIGN v2.13), played against
  `Tests/Fixtures/harness/acp-*.json` and the scripted mock agent and
  reached through `CoreBridgeACP.swift`; ACPAdapter owns the agent
  process, its pipes and timers, the install paths and PATH. Since slice
  2.5 it also holds the configuration schema (`config`: the defaults, how
  config.json's bytes read, as `JSONDecoder` reads them, and the bytes it is
  saved as, as `JSONEncoder` writes them; `json::decoder` and
  `json::encoder`), played against `Tests/Fixtures/config/` and reached
  through `CoreBridgeConfig.swift` (DESIGN v2.14); ConfigStore keeps the
  file, its path, the atomic write and the backups. It also holds the
  transcript's JSON Lines (`transcript`: the line an entry is written as,
  how a file's bytes load and compact, and each project's file name),
  played against `Tests/Fixtures/transcript/` and reached through
  `CoreBridgeTranscript.swift`; TranscriptStore keeps the folder, the
  append, the atomic rewrite and the standardized project path. It also
  holds the Claude Code hooks merge (`hooks`: what installing or removing
  the hooks does to `~/.claude/settings.json`, the command, the hook
  script's text and the install state), played against
  `Tests/Fixtures/hooks/` and reached through `CoreBridgeHooks.swift`;
  HookInstaller keeps the paths and their test seams, reading both files,
  the numbered backup, the settings writer and the script's 0755 write.
  Core tests never read or write a real settings file: they play fixture
  text. It also holds remote mode's text safety rules (`text_safety`:
  flattening line breaks, the escape-safe `cmux send` segments, parsing
  `cmux list-workspaces` and its titles' activity glyphs, and the friendly
  message for a failed cmux command), played against
  `Tests/Fixtures/text-safety/` and reached through
  `CoreBridgeTextSafety.swift`; RemoteControlService keeps the injector:
  the route and target choice, running cmux (the `--` separator, the
  pauses, the deadlines, the socket password) and the Accessibility
  typing, and sends nothing when the core cannot make text safe. It also holds the speech text rules (`speech`: a
  markdown reply's spoken text, with fenced code becoming a placeholder
  before the language decision, the fixed stripping order and the cut at
  a sentence ender; the language decision with its gates, a pure-Rust
  detector, whatlang, standing in for NLLanguageRecognizer; the language
  a voice is routed for; and the pure rules of spoken summaries), played
  against `Tests/Fixtures/speech/` and reached through
  `CoreBridgeSpeech.swift`; TTSService keeps the voices (resolution,
  ranking, the simplified or traditional Chinese region), the synthesizer
  and audio routing, SummaryService the summarizer process, and AppState
  the generation counter and the fallbacks to the full reply. A text the
  two detectors decide differently is recorded in
  `language-agreement.json` and the ledger (HK-420 to HK-425). Since slice
  2.6 it also holds the PowerUp protocol (`protocol`: the client and server
  messages, the error codes and the version rule, the protocol name table,
  the request head with its bare-LF tolerance, the WebSocket upgrade and
  framing, and the loopback listener's connection policy as a state
  machine, `protocol::listener`, with the spec constants
  `docs/protocol.md` documents), played against `Tests/Fixtures/protocol/`
  and the `Tests/Fixtures/listener/` scenarios and reached through
  `CoreBridgeProtocol.swift` and `CoreBridgeListener.swift` (DESIGN
  v2.15); RemoteListener keeps the sockets (NWListener and NWConnection on
  one serial queue), the timers and the order the effects run in.
  `ProtocolServerTests` stays the only test that opens a real loopback
  port, a random one that is never the default.
  The activity feed's rules (`activity`: the short action labels, the
  target labels, how the steps of one press become its line, the hook
  status lines, newest first and at most 20) are the core's too, reached
  through `CoreBridgeActivity.swift`; AppState gathers a press's steps at
  its effect funnel and keeps the feed in memory (DESIGN v2.57).
- **Panic rule.** Every public core function is total: it returns its
  value, or a `Result` when it can fail, and never panics. Library code
  never calls `unwrap`, `expect` or `panic!` (clippy denies the first two).
  The one exception is the bridge probe `probe::panic_with`, which exists to
  test the boundary. The bridge runs every call inside `catch_unwind`, so a
  core panic reaches Swift as `CoreBridgeError.Panicked`, never as a crash;
  this needs the default `panic = "unwind"`, so no Cargo profile may set
  `panic = "abort"`.
- **Fixture rule.** Core tests read the shared `Tests/Fixtures/` in place
  (`rust/powerup-core/tests/support`), never a copy. A slice ports a rule by
  making its fixtures pass in Rust and recording that in `verifiedBy`: add
  `"rust"` to a session scenario's list, or name the Rust test in a case
  table's `verifiedBy` sentence.
- **Ledger rule.** `PORTING-LEDGER.md` lists the hidden knowledge the port
  must keep. A slice's PR updates the rows it owns; CI fails if any row says
  todo.
- **Licenses.** `rust/deny.toml` allows permissive licenses only (MPL-2.0 for
  the uniffi crates alone). After changing dependencies, run
  `python3 scripts/third-party-licenses.py` and commit
  `rust/THIRD-PARTY-LICENSES.md`; CI fails when it is stale.

## Hard constraints

- Swift 5.9 only; macOS 14.2 SDK APIs at most. `ObservableObject` +
  `@Published` everywhere (no `@Observable` macro) — a uniformity choice, not
  a per-file debate.
- Every service is `@MainActor`; background work (pipes, audio taps,
  recognition callbacks) hops to the main actor before touching published
  state or invoking contract callbacks.
- No force-unwraps of runtime-nullable things; parse CLI/hook JSON
  defensively — unknown types and fields are silently ignored, never fatal.
- No third-party dependencies. Keep user-facing strings friendly.
- The bundle ID `com.powerup.claudepad` is stable — never change it.
- The flat control-request shape `{"type":"control_request","subtype":…}`
  kills the CLI (exit 1). Always use the nested `request` envelope with a
  `request_id` (see DESIGN.md, v1.1 addendum §A).

## Repo layout

Everything lives in `Sources/PowerUp/` (one file per module) with tests in
`Tests/PowerUpTests/`. Don't add files beyond the documented layout without a
contract change.

| File | Purpose |
| --- | --- |
| `PowerUpApp.swift` | `@main` entry point, scenes, environment injection |
| `AppState.swift` | Central glue; routes inputs to the core's session rules and carries out their effects (DESIGN v2.12) |
| `Intent.swift` | High-level intent abstraction + `IntentMapper` wire conversion |
| `Models.swift` | Data model contracts (buttons, actions, config, transcript) |
| `Harness.swift` | `HarnessAdapter` protocol; `HarnessEvent`/configuration contracts |
| `ClaudeService.swift` | `claude` CLI subprocess adapter (spawn, pipes, kill grace); parsing and the adapter rules run in the core |
| `ACPAdapter.swift` | ACP agent subprocess adapter for external harnesses (opencode, Codex, …): spawn, pipes, kill grace, install paths, PATH; its rules run in the core |
| `ControllerService.swift` | DualSense input, light bar, haptics, battery |
| `SpeechService.swift` | Push-to-talk STT (AVAudioEngine + SFSpeechRecognizer) |
| `TTSService.swift` | Text-to-speech: voice resolution and ranking, the Chinese region, the synthesizer, audio routing; the spoken text and the language decision are the core's |
| `SummaryService.swift` | Lightweight claude process that summarizes replies for TTS: its arguments, the timeout, latest-wins; the prompt and which answer is spoken are the core's |
| `DestructiveActionClassifier.swift` | Thin wrapper; the destructive-action rule and pattern list live in the core |
| `ControllerSlot.swift` | Controller slot (`ControllerSlotSelector`), hold (`HoldTracker`) and Buttons test mode (`TestModeTracker`, `TestPress`) value types; the rules run in the Rust core |
| `ControllerPicker.swift` | Pure rows and caption for the Settings → Devices Controller picker |
| `ViewLogic.swift` | Pure view rules extracted from MainView/ComponentViews (#126; DESIGN v2.7 §F) |
| `ProfilePicture.swift` | A built-in profile's Picture (its illustration's art: roles, path segments, controls) as plain value types, cached from the core; the conversion is in `CoreBridge.swift`, so this file never imports the core (DESIGN v2.54, v2.73) |
| `RemoteControlService.swift` | Routes text/keys to cmux or keyboard injection: the route and target choice, running cmux, Accessibility typing; the text safety rules (flattening, escape-safe segments, the workspace list, failure messages) are the core's |
| `RemoteListener.swift` | The loopback listener's sockets for the Claude Code hook posts and the protocol (`/ws`): NWListener and NWConnection on one queue, the timers, carrying out the core's effects in order; the messages, framing and connection policy are the core's |
| `HookInstaller.swift` | Installs/manages hooks in `~/.claude/settings.json`: paths and test seams, file reads, backup, the settings writer, the script file; the merge, command, script text and install state are the core's |
| `ConfigStore.swift` | Persistent config file: path, debounced atomic save, corrupt and pre-profiles backups; the schema and bytes are the core's |
| `TranscriptStore.swift` | Per-project transcript persistence (JSON Lines): folder, append, atomic rewrite; the line format, loading and file name are the core's |
| `MainView.swift` | The Device first main window (DESIGN v2.72, ADR 0019): the status header, the session strip, the banners, the picture column beside the aside (Quick switches, the Last reply card, the activity feed), the prompt bar |
| `MappingView.swift` | The button editor, always on screen: `ButtonsEditorState`, the device chips, the picture and list mode, the pad-profile line, the Selected button card with the test row |
| `SettingsView.swift` | The five Settings drawer sections: Devices, Voice, Where Input Goes, Feedback and Plugins (with Local Listener) |
| `SettingsDrawer.swift` | The Settings drawer: the scrim and panel, Done, the footer nav, the app menu's Settings… item (`SettingsMenuItem`) and the main window's hooks (no Settings scene) |
| `ComponentViews.swift` | Shared SwiftUI pieces: the `Theme` tokens, cards, chips, settings rows and groups, the transcript banner |
| `CoreBridge.swift` | Imports the Rust core (with the other `CoreBridge*.swift` files, the only files that do): launch check and the device-layer wrappers (DESIGN v2.10, v2.11) |
| `CoreBridgeHarness.swift` | Bridge wrappers for the Claude harness: line parser, `LineBuffer`, stdin lines, argv, the `ClaudeAdapter` object (DESIGN v2.12) |
| `CoreBridgeSession.swift` | Bridge wrappers for the session: the `Session` object and its effects, status derivation, classifier, cycles (DESIGN v2.12) |
| `CoreBridgeACP.swift` | Bridge wrappers for the ACP harness: the `ACPStateMachine` object and its effects, the permission choice, the agent presets, the environment scrub list (DESIGN v2.13) |
| `CoreBridgeConfig.swift` | Bridge wrappers for the configuration schema: defaults, load, encode, the project bookkeeping migration, the fixed vocabularies (DESIGN v2.14) |
| `CoreBridgeTranscript.swift` | Bridge wrappers for the transcript: the line an entry is written as, loading a file, the file name, the limits (DESIGN v2.14) |
| `CoreBridgeHooks.swift` | Bridge wrappers for the Claude Code hooks: the install and uninstall edits, the command, the script text, the install state (DESIGN v2.14) |
| `CoreBridgeTextSafety.swift` | Bridge wrappers for remote mode's text safety: flattening line breaks, the escape-safe cmux segments, the workspace list and its glyphs, condensing, the failure message (DESIGN v2.14) |
| `CoreBridgeSpeech.swift` | Bridge wrappers for the speech text rules: the spoken reply and its language, the language decision, the voice language, the summary threshold, prompt and check (DESIGN v2.14) |
| `CoreBridgeProtocol.swift` | Bridge wrappers for the PowerUp protocol: client and server messages, the name table, the handshake, the accept key, frames (DESIGN v2.15) |
| `CoreBridgeListener.swift` | Bridge wrappers for the listener's connection policy: the `ListenerPolicy` object and its effects, the spec constants (DESIGN v2.15) |
| `CoreBridgeActivity.swift` | Bridge wrappers for the activity feed: the press entry from its steps, the hook status line, the failure line, the targets, recording with the cap (DESIGN v2.57) |

The Rust core lives in `rust/` (see "The Rust core" above); its bridge tests
are in `Tests/PowerUpCoreTests/`.

## Safety rails for testing and verification

- **Never** run `cmux send` / `cmux send-key` against the user's real
  workspaces. Read-only cmux commands (ping, list-workspaces, --help) are
  fine. If a live round-trip must be verified, use a disposable workspace
  (`cmux new-workspace --name powerup-test --command cat --focus false`) and
  always close it afterwards.
- **Never** modify the real `~/.claude/settings.json`, PowerUp's real
  `config.json` or `~/Library/Application Support/PowerUp/` in tests. Use the
  seams: `ConfigStore(fileURL:)`; HookInstaller's injectable `settingsURL`
  plus `settingsURLOverride` and `supportDirectoryOverride` (see
  `HookInstallerTests`); `TranscriptStore.supportDirectoryOverride`. In
  tearDown call `TestSandbox.parkOverrides()` (or
  `parkHookInstallerOverrides()` off the main actor), never `= nil`, so a
  late write cannot fall through to the real folders. `HermeticStorageTests`
  enforces this: it fails on `ConfigStore()`, `AppState()`, `= nil` resets
  or a `HookInstaller` call without `settingsURL:` anywhere in
  `Tests/PowerUpTests/`.
- **Never** connect to, signal or stop the user's running PowerUp or its
  configured listener port. `ProtocolServerTests` starts its own listener
  on a random port that is never the default; a live plugin check does the
  same.
- Don't spawn real `claude` sessions from tests; the stream parser is
  testable via `ClaudeService.events(fromLine:)` (a wrapper over the core;
  `cargo test` plays `Tests/Fixtures/harness/`). An end-to-end test points
  `config.claudePath` at a fake CLI script it writes (`ClaudeFakeCLITests`).
- Don't spawn real ACP agents or npx bridges (opencode, `claude-agent-acp`,
  `codex-acp`) from tests or ad-hoc verification — they hit the network and
  run under the user's real agent logins. ACPAdapter is tested against the
  scripted mock agent (`Tests/Fixtures/harness/acp-mock-agent.py`, run by
  `ACPAdapterTests`; `cargo test` runs it too, `tests/acp_mock_agent.rs`); live wire shapes come from
  DESIGN.md's verified probes.
- The tests pin many wire-protocol details; update tests and DESIGN.md
  together only if the CLI genuinely changes.

## Testing AppState

AppState's orchestration rules are tested through one seam. Don't invent
another one.

- **Construct:** in a `@MainActor` XCTestCase, call
  `env = try AppStateTestEnvironment(config:)` in setUp, where `config` is
  written to a sandboxed `config.json` and nil means first launch. Then
  `let app = env.makeAppState(configStore:controller:speech:tts:claude:harness:acpHarness:remote:listener:audioDevices:transcriptStore:clock:)`,
  where every argument is optional. Call `env.tearDown()` in tearDown. The
  environment is `Tests/PowerUpTests/AppStateTestSupport.swift`. It calls the
  internal `AppState.init(configStore:…, sideEffects: [])`, so nothing
  starts: no controller, audio devices, listener port, keyboard monitor,
  terminate observer or cmux probe. The config file, the support folder and
  the Claude settings file all resolve into its temp directory.
- **Fakes:**
  - `FakeHarnessAdapter` (`harness:`). It records `calls` and emits queued
    `HarnessEvent`s synchronously via `emitNext()`, `emitAll()` and
    `emit(_:)`. Without `harness:` the environment supplies a fresh one, so
    no test can spawn a real `claude` or ACP agent. Alone it is the harness for every harness kind; with a second fake as
    `acpHarness:`, the two stand in for the Claude and ACP adapters and the
    harness kind picks between them (harness-switch tests).
  - `ScriptedSpeechEngine` (`speech: SpeechService(engine:)`). It scripts
    authorization, partials and the final transcript, and records its own
    `calls`. `holdsPermissionPrompt = true` keeps the permission prompt up
    until `answerPermissionPrompt(_:)`. `onCall` sees each call as it is
    recorded.
  - Spoken replies: pass `TTSService()` as `tts:` with
    `recordsOutput = true` set first. `speak`/`stop` go to
    `recordedOutput` and nothing is heard; a recorded `speak` sets
    `isSpeaking` until `stop()` or `finishRecordedSpeech()`.
  - Controller input needs no fake. Pass `ControllerService()` and drive
    its test hooks: `simulateConnect()`, `simulateButton(_:pressed:)` and
    `simulateDisconnect()` (a drop releases held buttons, then fires
    `onDisconnect`), or invoke `onButtonDown`, `onButtonUp`, `onDisconnect`
    and `onLowBattery` directly. With `recordsOutput = true`, light and
    haptic writes are recorded in `recordedOutput`. For two pads, connect
    twice (`simulateConnect` returns the `ConnectedController`; the newest
    is active unless `pinnedControllerID` / `config.controllerDeviceID`
    pins one), then pass `on: id` to `simulateButton`, `simulateDisconnect`
    and `simulateBattery(level:state:on:)`. `recordedWrites` names the pad
    each write went to.
  - `RecordingInjector` (`env.injector`). The environment's default
    `remote` delivers into it, so remote mode records text and keys instead
    of typing into cmux or the frontmost app. Never construct
    `RemoteControlService()` in a test (the source scan rejects it); pass
    `RemoteControlService(injector:)`. Deliver hooks through your own
    `RemoteListener()` (`listener:`) by calling `onEvent`.
  - `ManualRemoteTurnClock` (`clock:`). `advance(by:)` runs remote-turn
    expiry checks and the error haptic's second buzz (140 ms) as they fall
    due; never wait. Without `clock:` the environment supplies one that
    nobody advances.
  - Audio devices need no fake either. Pass `AudioDeviceStore()` as
    `audioDevices:`; `simulateDevices(_:)` sets the launch enumeration
    (no callback) and `simulateHotPlug(_:)` runs the hot-plug path (lists,
    then `onDevicesChanged`). See `AppStateAudioDeviceScenarioTests`.
- **Conventions:**
  - Set `config.ttsEnabled = false`, because TTS is real and would speak,
    unless the suite passes a TTS service with `recordsOutput = true`
    (then also keep `speakSummaries = false`: a summary runs a real
    `claude`).
  - Pin the mapping a test presses.
  - Set `config.projectDir` to a temp folder for any send path.
  - Keep `app` alive while driving callbacks, because they capture it
    weakly.
  - Never sleep. Wait on main-actor Tasks with the bounded `settle(until:)`
    from `AppStateTestSupport.swift`.
  - Assert on published state and on what the fakes recorded. Never assert
    on private fields or on the order of internal calls.
- **Session rules are fixtures.** These are the rules for resume, restarts,
  permissions, effort, turns and remote-mode turn tracking. Pin one by adding a JSON scenario to
  `Tests/Fixtures/session/`, named `<name>.json`, rather than writing a
  bespoke test. The format is documented in `Tests/Fixtures/README.md`.
  `SessionScenarioTests` runs every scenario through the seam. The parser is
  strict, so an unknown key is a load error. The Rust core plays the same
  files on its session machine (`cargo test`, `tests/session.rs`), and since
  slice 2.3 AppState runs those very rules through the bridge, so the Swift
  runner exercises the core too. Keep them plain JSON with the header and a
  `reason`, list `"rust"` in `verifiedBy`, and make a new one pass in both.
  `lastAssistantReply` checks the reply Replay speaks.
- **Rule: orchestration changes ship with a seam test.** Any change to an
  AppState rule, including a bug fix, comes with a test through
  `AppStateTestEnvironment` that fails without the change.

## Commits and PRs

- Sign off every commit (`git commit -s`) — DCO is CI-enforced.
- Keep PRs focused on one logical change; describe *why*, not just what.
- Add or update tests for anything in the pure-logic modules (parser, config,
  speech text, hook installer, protocol framing), and a seam test (see
  "Testing AppState") for any change to AppState's orchestration.
- Deviating from DESIGN.md must be stated explicitly in the PR along with the
  proposed contract change. Architecture-level decisions (new dependency, new
  module, protocol changes) need a short ADR in `docs/adr/` — copy the format
  of the existing ones.
