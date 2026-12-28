# PowerUp — DualSense controller for Claude Code (macOS)


A native SwiftUI macOS app that turns a PS5 DualSense controller into a remote for
Claude Code: hold a trigger to speak an instruction (speech-to-text → sent to a
persistent Claude Code session), hear replies via text-to-speech, and map every
button to configurable actions (approve, interrupt, quick prompts, …). The
controller light bar and haptics mirror session state.

**This document is the binding contract for implementation. Implementers: code
against the exact signatures below. Do not invent, rename, or widen any
cross-module API. If your module needs something not listed here, solve it
privately inside your own file(s).**

## Stack & constraints (verified against this machine)

- Swift 5.9 / SwiftPM executable target → packaged into a `.app` bundle by `scripts/build.sh`.
- macOS 14+ (`LSMinimumSystemVersion 14.0`), macOS 14.2 SDK (the installed Xcode). Do NOT use APIs newer than macOS 14.2 SDK (no SpeechAnalyzer, no `@Observable`-requiring-later features — `@Observable` macro IS fine, it's macOS 14, but we standardize on `ObservableObject` + `@Published` everywhere for uniformity).
- Frameworks: SwiftUI, AppKit, GameController, CoreHaptics, Speech, AVFoundation/AVFAudio, Foundation. No third-party dependencies.
- The app is NOT sandboxed, ad-hoc signed. No entitlements file. TCC works via Info.plist usage strings; the app must be launched as a bundle (`open build/PowerUp.app`), never as a raw binary.
- There is NO AVAudioSession on macOS. Mic capture = `AVAudioEngine.inputNode` tap using `inputNode.outputFormat(forBus: 0)` (never a hand-rolled format).
- `GCController.shouldMonitorBackgroundEvents = true` must be set at startup or a non-frontmost app gets zero controller events on macOS 11.3+.

## File layout

```
Package.swift
Sources/PowerUp/
  PowerUpApp.swift        # @main SwiftUI App + scenes (module: Entry)
  AppState.swift          # central glue/state machine (module: Entry)
  Models.swift            # shared types (module: Foundation)
  ConfigStore.swift       # config persistence (module: Foundation)
  ControllerService.swift # DualSense input/haptics/light (module: Controller)
  SpeechService.swift     # push-to-talk STT (module: Speech)
  TTSService.swift        # text-to-speech (module: Speech)
  ClaudeService.swift     # claude CLI subprocess, stream-json (module: Claude)
  MainView.swift          # main window UI (module: MainUI)
  ComponentViews.swift    # reusable UI pieces (module: MainUI)
  SettingsView.swift      # settings scenes (module: SettingsUI)
  MappingView.swift       # button-mapping editor (module: SettingsUI)
scripts/build.sh          # SPM build → .app bundle → ad-hoc codesign (module: Foundation)
README.md                 # setup/usage/troubleshooting (module: Foundation)
```

`Package.swift`: swift-tools-version 5.9; package name `PowerUp`; `platforms: [.macOS(.v14)]`; one executable target `PowerUp` at `Sources/PowerUp`. No dependencies, no plugins.

## Module: Foundation — Models.swift (exact contract)

```swift
import Foundation

enum ControllerButton: String, Codable, CaseIterable, Identifiable, Hashable {
    case cross, circle, square, triangle
    case dpadUp, dpadDown, dpadLeft, dpadRight
    case l1, r1, l2, r2, l3, r3
    case create      // left small button (GCExtendedGamepad.buttonOptions)
    case options     // right small button (GCExtendedGamepad.buttonMenu)
    case touchpad    // touchpad click (GCDualSenseGamepad.touchpadButton)
    case ps          // PS/home button (buttonHome) — mappable but default .none

    var id: String { rawValue }
    var displayName: String { ... }   // "Cross (✕)", "D-Pad Up", "L2 Trigger", "Create", ...
    var symbolName: String { ... }    // SF Symbol name; e.g. "xmark.circle", "circle.circle",
                                      // "square.circle", "triangle.circle", "dpad.up.filled",
                                      // "l1.button.roundedbottom.horizontal", "playstation.logo", ...
                                      // pick symbols that exist in SF Symbols 5 / macOS 14.
}

enum ControllerAction: Codable, Hashable {
    case none
    case pushToTalk               // hold to record, release to send transcript to Claude
    case sendPrompt(String)       // send a fixed text prompt to Claude
    case approve                  // sends "Yes" to Claude
    case reject                   // sends "No" to Claude
    case interrupt                // interrupt Claude's current turn
    case stopSpeaking             // stop TTS immediately
    case replayLastReply          // speak lastAssistantReply again
    case toggleTTS                // flip config.ttsEnabled
    case newSession               // discard session id, restart claude fresh
    case showWindow               // bring PowerUp to the foreground

    var displayName: String { ... }       // "Push to Talk", "Send Prompt…", "Approve (Yes)", ...
    var isHoldAction: Bool { self == .pushToTalk }
}

struct AppConfig: Codable, Equatable {
    var projectDir: String?               // absolute path of the coding project; nil = not chosen
    var model: String                     // "default" | "sonnet" | "opus" | "haiku" | "fable"
    var permissionMode: String            // "acceptEdits" (default) | "default" | "plan" | "bypassPermissions"
    var claudePath: String?               // manual override of the claude binary path
    var lastSessionID: String?            // for --resume across app launches
    var ttsEnabled: Bool
    var ttsRate: Float                    // AVSpeechUtterance rate; default AVSpeechUtteranceDefaultSpeechRate
    var ttsVoiceID: String?               // AVSpeechSynthesisVoice identifier; nil = best available en voice
    var maxSpokenChars: Int               // cap spoken reply length; default 600
    var localeID: String                  // STT locale; default "en-US"
    var onDeviceRecognition: Bool         // default false
    var hapticsEnabled: Bool              // default true
    var lightEnabled: Bool                // default true
    var mapping: [ControllerButton: ControllerAction]

    static func defaultConfig() -> AppConfig   // uses defaultMapping()
    static func defaultMapping() -> [ControllerButton: ControllerAction]
}
```

Default mapping (chosen from prior-art research — VibePad/ClaudeGamepad conventions):

| Button | Action |
|---|---|
| r2 | pushToTalk (hold) |
| cross | approve |
| circle | interrupt |
| square | sendPrompt("Continue") |
| triangle | stopSpeaking |
| l1 | replayLastReply |
| r1 | toggleTTS |
| dpadUp | sendPrompt("Run the tests and report the results") |
| dpadDown | sendPrompt("Explain what you just did, briefly") |
| dpadLeft | sendPrompt("Undo the last change you made") |
| dpadRight | sendPrompt("Commit the current changes with a good message") |
| options | newSession |
| create | showWindow |
| touchpad, l2, l3, r3, ps | none |

```swift
enum AppStatus: Equatable {
    case noController      // light: off (0,0,0) — or dim white
    case idle              // light: green  (0.0, 1.0, 0.2)
    case listening         // light: red    (1.0, 0.0, 0.0)
    case thinking          // light: amber  (1.0, 0.45, 0.0)
    case speaking          // light: purple (0.55, 0.0, 1.0)
    var label: String { ... }   // "No Controller", "Ready", "Listening…", "Claude is working…", "Speaking"
}

struct TranscriptEntry: Identifiable, Equatable {
    enum Kind: Equatable { case user, assistant, tool, system, error }
    let id: UUID
    let kind: Kind
    var text: String
    let date: Date
    init(kind: Kind, text: String)   // id/date auto
}

enum ClaudeState: Equatable { case stopped, starting, ready, working }

enum ClaudeEvent {
    case ready(sessionID: String, model: String)         // system/init parsed
    case textDelta(String)                               // stream_event text_delta
    case assistantMessage(String)                        // joined text blocks of an assistant message
    case toolUse(name: String, detail: String)           // e.g. ("Edit", "src/main.py")
    case turnCompleted(resultText: String?, costUSD: Double?, isError: Bool, subtype: String)
    case processError(String)                            // stderr content / spawn failure
    case terminated(exitCode: Int32)
}
```

`ControllerAction` uses Swift's synthesized Codable for enums with associated
values (Swift 5.5+ auto-synthesis) — do not hand-write coding.
`[ControllerButton: ControllerAction]` encodes as a keyed dictionary because the
key is `RawRepresentable<String>` (`CodingKeyRepresentable`, Swift 5.6+).

## Module: Foundation — ConfigStore.swift (exact contract)

```swift
@MainActor
final class ConfigStore: ObservableObject {
    @Published var config: AppConfig      // mutating triggers debounced save
    static var configURL: URL             // ~/Library/Application Support/PowerUp/config.json
    init()                                // load or defaultConfig(); tolerate/repair corrupt json
    func save()
    func resetMappingToDefault()
}
```

Persist as pretty-printed JSON. On decode failure, back up the bad file to
`config.json.bak` and start from defaults (never crash).

## Module: Controller — ControllerService.swift (exact contract)

```swift
@MainActor
final class ControllerService: ObservableObject {
    @Published private(set) var isConnected: Bool
    @Published private(set) var controllerName: String?     // e.g. "DualSense Wireless Controller"
    @Published private(set) var isDualSense: Bool           // productCategory == GCProductCategoryDualSense
    @Published private(set) var batteryLevel: Float?        // 0...1, polled every 60s + on connect
    @Published private(set) var isCharging: Bool

    var onButtonDown: ((ControllerButton) -> Void)?
    var onButtonUp: ((ControllerButton) -> Void)?

    func start()                                            // observers + discovery + existing controllers
    func setLight(r: Float, g: Float, b: Float)             // no-op if none/unsupported
    func rumble(intensity: Float, duration: TimeInterval)   // CoreHaptics transient/continuous; no-op if unsupported
}
```

Implementation requirements (from SDK-header research):
- `GCController.shouldMonitorBackgroundEvents = true` inside `start()`.
- Observe `.GCControllerDidConnect`/`.GCControllerDidDisconnect` AND seed from `GCController.controllers()` (already-paired controllers fire no synthetic connect).
- `startWirelessControllerDiscovery`.
- Use `pressedChangedHandler` on every button (including L2/R2 — their built-in hysteresis is fine for press/release semantics). Wire ALL `ControllerButton` cases: face buttons via `buttonA`(cross)/`buttonB`(circle)/`buttonX`(square)/`buttonY`(triangle), `dpad.up/.down/.left/.right` individual button inputs, `leftShoulder`/`rightShoulder`, `leftTrigger`/`rightTrigger`, `leftThumbstickButton`/`rightThumbstickButton`, `buttonOptions`(create)/`buttonMenu`(options), `buttonHome`(ps), and if the profile casts to `GCDualSenseGamepad`, `touchpadButton`.
- Fall back gracefully to plain `GCExtendedGamepad` for non-DualSense pads (light/haptics/touchpad become no-ops).
- Handlers arrive on the main queue by default (`GCDevice.handlerQueue`) — keep it that way.
- Haptics: `controller.haptics?.createEngine(withLocality: .default)`, CHHapticPattern with a transient event (or continuous for duration > 0.1); guard nil, wrap in do/catch, recreate engine on reconnect. Keep one lazily-created engine cached per connection.
- Light: `controller.light?.color = GCColor(red:green:blue:)`.
- Battery: `controller.battery?.batteryLevel/batteryState`, polled on a Timer (60s).

## Module: Speech — SpeechService.swift (exact contract)

```swift
@MainActor
final class SpeechService: ObservableObject {
    enum AuthState: Equatable { case unknown, authorized, denied }
    @Published private(set) var authState: AuthState
    @Published private(set) var isListening: Bool
    @Published private(set) var partialTranscript: String    // live text while listening

    func configure(localeID: String, onDevice: Bool)         // safe to call anytime; applies to next start
    func requestPermissionsIfNeeded() async -> Bool          // speech auth (mic TCC fires on first engine start)
    func startListening()                                    // begins capture + recognition
    func stopListening(completion: @escaping (String?) -> Void)
        // ends audio; waits up to 1.5s for a final result, else uses the last
        // partial; completion exactly once, on main; nil/empty → no usable speech
}
```

Implementation requirements (from research):
- `SFSpeechRecognizer(locale:)`, `SFSpeechAudioBufferRecognitionRequest` with `shouldReportPartialResults = true`; `addsPunctuation = true` (macOS 13+, we target 14).
- `requiresOnDeviceRecognition` only when configured AND `recognizer.supportsOnDeviceRecognition`.
- Tap: `let fmt = engine.inputNode.outputFormat(forBus: 0); installTap(onBus: 0, bufferSize: 4096, format: fmt)` → `request.append(buffer)`. Install tap before `engine.start()`. Remove tap + stop engine on stop. Fully tear down request/task each cycle (fresh objects per press — server STT caps ~1min; push-to-talk is well inside).
- Guard reentrancy: `startListening()` while listening is a no-op; `stopListening` while not listening → `completion(nil)`.
- If recognizer unavailable or auth denied: set `partialTranscript` to a short error hint, stay not-listening.

## Module: Speech — TTSService.swift (exact contract)

```swift
@MainActor
final class TTSService: NSObject, ObservableObject {
    struct Voice: Identifiable, Hashable { let id: String; let name: String; let quality: String }
    @Published private(set) var isSpeaking: Bool
    @Published private(set) var availableVoices: [Voice]     // en-* voices sorted best-first
    var onFinished: (() -> Void)?                            // fired on didFinish AND didCancel

    func speak(_ text: String, voiceID: String?, rate: Float)  // stops current speech first
    func stop()
    static func speechText(fromMarkdown text: String, maxChars: Int) -> String
}
```

`speechText` rules: fenced code blocks → the phrase "code omitted"; strip inline
backticks, `#`/`*`/`>`/link syntax; collapse whitespace; hard-truncate at
`maxChars` at a sentence boundary if possible, appending "… reply truncated."
Voice pick: `voiceID` if installed, else best `en` voice by quality
(premium > enhanced > default), else `AVSpeechSynthesisVoice(language: "en-US")`.

## Module: Claude — ClaudeService.swift (exact contract)

```swift
@MainActor
final class ClaudeService: ObservableObject {
    @Published private(set) var state: ClaudeState
    @Published private(set) var sessionID: String?
    @Published private(set) var modelName: String?
    @Published private(set) var totalCostUSD: Double

    var onEvent: ((ClaudeEvent) -> Void)?    // always invoked on the main actor

    static func resolveClaudeBinary(override: String?) -> String?
        // 1) override if it exists+executable  2) `/bin/zsh -l -c 'command -v claude'`
        // 3) common paths: ~/.claude/local/claude, /opt/homebrew/bin/claude,
        //    /usr/local/bin/claude, ~/.local/bin/claude, ~/.npm-global/bin/claude

    func start(projectDir: URL, model: String, permissionMode: String,
               resumeSessionID: String?, claudePathOverride: String?)
        // spawns: claude -p --verbose --input-format stream-json --output-format stream-json
        //                --include-partial-messages [--model M unless "default"]
        //                --permission-mode MODE [--resume ID]
        // NOTE: --verbose is REQUIRED — verified live: without it the CLI exits with
        // "Error: When using --print, --output-format=stream-json requires --verbose".
        // cwd = projectDir; env = inherited + claude bin dir prepended to PATH
    func send(_ text: String)      // writes user-message envelope + "\n" to stdin
    func interrupt()               // writes {"type":"control_request","subtype":"interrupt"} + "\n"
    func stop()                    // close stdin, terminate() after 2s grace, state = .stopped
}
```

Wire protocol (validated against claude CLI v2.1.243 — parse defensively;
UNKNOWN message types and unknown fields MUST be silently ignored):

stdin, one JSON object per line:
```json
{"type":"user","message":{"role":"user","content":[{"type":"text","text":"PROMPT"}]},"parent_tool_use_id":null}
{"type":"control_request","request_id":"<uuid>","request":{"subtype":"interrupt"}}
```
DANGER (verified live): the flat shape `{"type":"control_request","subtype":"interrupt"}`
is FATAL — the CLI exits code 1 with "Error: Missing request on control_request".
Control requests MUST use the nested `request` envelope with a `request_id`.
See the v1.1 addendum for the full verified control protocol (set_model,
set_permission_mode, control_response handling).

stdout, one JSON object per line — mapping to `ClaudeEvent`. (These shapes were
verified LIVE against claude v2.1.243 on this machine, including quirks below.)
- `{"type":"system","subtype":"init","session_id":"…","model":"…","cwd":…,…}` → `.ready`; state `.ready` (first init only; later inits just refresh fields)
- `{"type":"stream_event","event":{"type":"content_block_delta","index":N,"delta":{"type":"text_delta","text":"…"}}}` → `.textDelta`. IGNORE all other delta types (`thinking_delta`, `signature_delta`, `input_json_delta`) and all other stream_event subtypes (`message_start`, `content_block_start/stop`, `message_delta`, `message_stop`).
- `{"type":"assistant","message":{"content":[…]}}` — VERIFIED QUIRK: this arrives MULTIPLE times per turn, roughly once per completed content block (e.g. first with only a `thinking` block, later with only a `text` block). Handling: skip `thinking` blocks entirely; join `text` blocks → one `.assistantMessage` (only if non-empty, and suppress if identical to the previous assistantMessage this turn); one `.toolUse` per `tool_use` block, `detail` = best short human string from `input` (file_path / command / description / pattern / url / prompt / first string value, truncated ~80 chars).
- `{"type":"result","subtype":"success"|…,"is_error":bool,"result":…,"total_cost_usd":…,"num_turns":…,…}` → `.turnCompleted(resultText:costUSD:isError: is_error || subtype != "success", subtype:)`; accumulate `totalCostUSD`; state `.ready`
- IGNORE silently (all verified to occur): `system` subtypes `status`, `hook_started`, `hook_response`, `thinking_tokens`, `api_retry`, `compact_boundary`; type `rate_limit_event`; type `user` echoes; anything else unknown.

State machine: `.starting` on spawn → `.ready` on init → `.working` when `send()`
is called → `.ready` on result. `send()` while `.working` is allowed (CLI queues
stdin messages) but still emits the event flow normally.

Process-management requirements:
- `Process` + three `Pipe`s. stdout MUST be consumed with
  `fileHandleForReading.readabilityHandler` (never blocking reads on the main
  thread), accumulating a `Data` buffer and splitting on `\n`; a trailing
  partial line waits for more data. Parse each line with `JSONSerialization`;
  non-JSON lines → ignore. Hop to `MainActor` (e.g. `Task { @MainActor in … }`)
  before touching state or calling `onEvent`.
- stderr: accumulate; on nonzero termination emit `.processError` with the tail
  (last ~500 chars) before `.terminated`.
- `terminationHandler` → `.terminated(exitCode:)`, state `.stopped`, clear
  readabilityHandlers (retain-cycle hazard: set them to nil).
- If the binary can't be resolved: emit `.processError("claude CLI not found — set the path in Settings")`, state `.stopped`, don't crash.
- `start()` while running: `stop()` first, then relaunch.

## Module: Entry — AppState.swift (exact contract)

```swift
@MainActor
final class AppState: ObservableObject {
    let configStore: ConfigStore
    let controller: ControllerService
    let speech: SpeechService
    let tts: TTSService
    let claude: ClaudeService

    @Published private(set) var transcript: [TranscriptEntry]
    @Published private(set) var status: AppStatus
    @Published private(set) var lastAssistantReply: String?
    @Published private(set) var liveAssistantText: String    // accumulating deltas this turn
    @Published private(set) var isPTTActive: Bool

    init()                       // builds services, wires callbacks, controller.start()
    func startSessionIfNeeded()  // spawn claude if stopped and projectDir chosen
    func newSession()            // clear lastSessionID, restart claude, transcript system-note
    func sendUserText(_ text: String)   // transcript .user entry + startSessionIfNeeded + claude.send
    func interruptClaude()
    func chooseProjectDirectory()       // NSOpenPanel (directories only) → config.projectDir + restart session
    func speakLastReply()
}
```

Behavior spec:
- **Button dispatch**: `controller.onButtonDown` looks up `configStore.config.mapping[button]`:
  `.pushToTalk` → PTT-start; every other action fires on DOWN. `onButtonUp` only matters for `.pushToTalk` → PTT-stop.
- **PTT-start**: `tts.stop()`; `speech.requestPermissionsIfNeeded()` (async) then `speech.startListening()`; `isPTTActive = true`; status `.listening`; haptic tick (0.5, 0.05s).
- **PTT-stop**: `speech.stopListening { text in … }`; `isPTTActive = false`; empty/nil → status back to idle + double haptic buzz (error); text → `sendUserText(text)`.
- **Actions**: approve → `sendUserText("Yes")`; reject → `sendUserText("No")`; sendPrompt(p) → `sendUserText(p)`; interrupt → `claude.interrupt()` + haptic; stopSpeaking → `tts.stop()`; replayLastReply → `speakLastReply()`; toggleTTS → flip config + if now off `tts.stop()`; newSession/showWindow as named (`showWindow`: `NSApp.activate(ignoringOtherApps: true)` + unminiaturize key window).
- **Claude events → UI**: textDelta appends `liveAssistantText`; assistantMessage appends a `.assistant` transcript entry (and clears `liveAssistantText`); toolUse appends `.tool` entry "Name — detail"; turnCompleted: set `lastAssistantReply = resultText` (only when non-error, non-empty), status timeline (below), success haptic (0.8, 0.1) + if `ttsEnabled` speak `TTSService.speechText(fromMarkdown: resultText, maxChars: config.maxSpokenChars)`; error subtype → `.error` transcript entry. ready → store `config.lastSessionID = sessionID`, `.system` entry "Session started (model)". processError → `.error` entry. terminated → status recompute; if termination was unexpected (not user-initiated stop) AND we were resuming, retry ONCE without `resumeSessionID` (covers stale session ids).
- **Status derivation** (single function, called on every change): noController if `!controller.isConnected`; else listening if `isPTTActive`; else speaking if `tts.isSpeaking`; else thinking if `claude.state == .working`; else idle. On status change: set light color per `AppStatus` table (respect `config.lightEnabled`).
- TTS `onFinished` → recompute status.
- Config changes to model/permissionMode/projectDir take effect on next session start; MappingView/Settings edits mutate `configStore.config` directly.

## Module: Entry — PowerUpApp.swift

```swift
@main struct PowerUpApp: App   // @StateObject AppState
```
- `WindowGroup("PowerUp")` → `MainView().environmentObject(appState)` (+ its sub-objects as environmentObjects: configStore, controller, speech, tts, claude — inject ALL so views can observe any of them directly), min size 980×640.
- `Settings` scene → `SettingsView()` with the same environment objects. *(Superseded by v2.72 F.6, ADR 0019: there is no Settings scene; `WindowGroup("PowerUp", id: "main")` is the only scene, and the app menu's Settings… item (`SettingsMenuItem`) opens a drawer in the main window.)*
- `.commands`: an app menu item "New Claude Session" (⌘N → appState.newSession()).

## Modules: MainUI / SettingsUI

*(Superseded by v2.72, ADR 0019, where this places things and for the look: the main window is the Device first window (v2.72 A–D) with the v2.72 B tokens, and Settings is a drawer with five sections (v2.72 E–G), not a `TabView`; Buttons is no longer a section, its editor is always on screen. The rows' content is kept where v2.72 G lists it.)*

Aesthetic: dark, premium "gamer-meets-developer" look. Dark gradient background
(near-black blue), one accent (electric blue #3B82F6-ish), monospaced font for
code/tool lines, rounded cards, subtle borders (white 8%). Use only system
capabilities (SF Symbols, gradients, materials). No external assets.

**MainView.swift** — `struct MainView: View` (uses environment objects only):
- Toolbar: project folder picker button (shows current dir name; calls `appState.chooseProjectDirectory()`), session status pill, "New Session" button, Interrupt button (prominent while thinking), Settings gear (opens the Settings scene via `SettingsLink` or selector fallback).
- Left sidebar (~280pt): controller card (big gamecontroller SF symbol, name, connection dot, battery gauge, DualSense badge), status card (`AppStatus.label` + colored dot matching light-bar color), quick legend of current mappings (button glyph → action name, from config).
- *(Amended by v2.59, ADR 0015: the center and the bottom bar are now the Last reply card, the activity feed and a compact prompt box; no transcript is drawn.)*
- Center: transcript list (ScrollViewReader auto-scroll to bottom): chat bubbles — user right-aligned accent, assistant left neutral card w/ markdown-ish plain text, tool entries as compact monospaced rows with icon, system/error entries as centered captions (error = red). While `claude.state == .working` and `liveAssistantText` non-empty, show it as a live "typing" bubble with a subtle pulsing indicator.
- Bottom bar: TextField for typed input (submit → `appState.sendUserText`), send button; big circular PTT indicator that glows red + shows `speech.partialTranscript` while `isPTTActive`.
- Empty states: no projectDir → centered call-to-action card "Choose a project folder"; no controller → hint card with pairing instructions (System Settings → Bluetooth, hold PS+Create).

**ComponentViews.swift**: the reusable bits used above (StatusPill, ControllerCard, BatteryGauge, TranscriptBubble, ToolRow, PTTIndicator, MappingLegendRow, card/background styles). Keep every view small. *(Amended by v2.59: the transcript views are gone; `ReplyText` draws the Last reply card's body.)*

**SettingsView.swift** — `struct SettingsView: View`: `TabView` with tabs *(superseded by v2.72 G: the drawer sections Devices, Voice, Where Input Goes, Feedback and Plugins; no `TabView`, no Buttons tab)*:
- General: project dir (path + Choose…), model Picker (default/sonnet/opus/haiku/fable), permission mode Picker with one-line explanations (acceptEdits recommended; bypassPermissions row in red "auto-approves everything"), claude binary path override (TextField + auto-detected path shown), session id (read-only) + "New Session" button.
- Voice: TTS enabled toggle, voice Picker from `tts.availableVoices`, rate Slider (0.3–0.7), max spoken chars Stepper, "Test voice" button; STT locale TextField ("en-US"), on-device toggle, speech auth status + "Request permissions" button.
- Buttons: embeds `MappingView()`. *(Superseded by v2.72 A.4 and C: the button editor is in the main window.)*
- Feedback: haptics toggle, light bar toggle.

**MappingView.swift** — `struct MappingView: View`: a List/Table of all `ControllerButton.allCases`: symbol + name | Picker of actions (none/pushToTalk/approve/reject/interrupt/stopSpeaking/replayLastReply/toggleTTS/newSession/showWindow/sendPrompt) | when `.sendPrompt`, an inline TextField editing the prompt text. Footer: "Reset to Defaults" button → `configStore.resetMappingToDefault()`. Live-highlight rows while their physical button is held (observe `controller` via a lightweight `@Published` last-pressed passthrough is NOT in the contract — instead highlight via `onButtonDown` is owned by AppState; MappingView just shows static rows. Keep it simple.). Edits write straight to `configStore.config.mapping`.

## Module: Foundation — scripts/build.sh + README.md

`scripts/build.sh` (bash, `set -euo pipefail`, run from repo root):
1. `swift build -c release --arch arm64`
2. Assemble `build/PowerUp.app/Contents/{MacOS,Resources}`; copy binary; `PkgInfo` = `APPL????`.
3. Write `Contents/Info.plist`: CFBundleExecutable=PowerUp, CFBundleIdentifier=`com.powerup.claudepad` (STABLE — never change), CFBundleName=PowerUp, CFBundleDisplayName=PowerUp, CFBundlePackageType=APPL, CFBundleShortVersionString=1.0, CFBundleVersion=1, LSMinimumSystemVersion=14.0, NSHighResolutionCapable=true, NSPrincipalClass=NSApplication, GCSupportsControllerUserInteraction=true, NSMicrophoneUsageDescription, NSSpeechRecognitionUsageDescription (friendly strings).
4. `codesign --force --deep --sign - build/PowerUp.app`
5. Print: `open build/PowerUp.app` reminder (never run the raw binary — TCC misattribution).

README.md: what it is, requirements (macOS 14+, claude CLI logged in, DualSense paired via Bluetooth), build (`./scripts/build.sh`), first-run (permissions prompts on first push-to-talk), default mapping table, configuration (Settings + `~/Library/Application Support/PowerUp/config.json`), troubleshooting (tccutil reset Microphone/SpeechRecognition com.powerup.claudepad; controller not responding in background → it's handled, but re-pair steps; claude not found → Settings path override), how sessions/resume work, cost display note.

## Cross-cutting rules

- Every service is `@MainActor`; background work (process I/O, audio taps, recognition callbacks) hops to the main actor before touching published state or invoking the callbacks in these contracts.
- No force-unwraps of anything that can be nil at runtime (optionals from GameController, JSON fields, file I/O). No `fatalError` outside truly impossible paths.
- No third-party dependencies; no new files beyond the layout above.
- Swift 5.9-compatible code ONLY (no typed throws, no noncopyable generics, nothing from Swift 5.10+).
- Keep user-facing strings friendly; the user may be new to some tooling.

---

# v1.1 addendum — TTS overhaul + session-control button actions

This section SUPERSEDES anything above where they conflict. Everything here was
verified live against claude CLI v2.1.243 on this machine on 2026-08-24.

## A. Verified control-request protocol (replaces all earlier control_request info)

All control requests use the nested envelope. `request_id` is any unique string
(use `UUID().uuidString`). The CLI acknowledges every request on stdout:

```json
→ {"type":"control_request","request_id":"R1","request":{"subtype":"interrupt"}}
← {"type":"control_response","response":{"subtype":"success","request_id":"R1","response":{"still_queued":[]}}}

→ {"type":"control_request","request_id":"R2","request":{"subtype":"set_model","model":"sonnet"}}
← {"type":"control_response","response":{"subtype":"success","request_id":"R2"}}
   (also emits a type:"user" message whose content is a plain STRING like
   "<local-command-stdout>Set model to sonnet (claude-sonnet-5)</local-command-stdout>" — ignore it;
   NOTE: user-message content can be a STRING, not always an array — the parser must not assume array)

→ {"type":"control_request","request_id":"R3","request":{"subtype":"set_permission_mode","mode":"plan"}}
← {"type":"control_response","response":{"subtype":"success","request_id":"R3","response":{"mode":"plan"}}}

→ unknown subtypes (e.g. set_effort — DOES NOT EXIST) are SAFE:
← {"type":"control_response","response":{"subtype":"error","request_id":"…","error":"Unsupported control request subtype: set_effort"}}
```

- The FLAT shape `{"type":"control_request","subtype":"…"}` KILLS the process (exit 1). Never send it.
- `set_model` and `set_permission_mode` apply LIVE mid-session — no restart needed.
- There is NO live effort switch. Changing effort = restart the process with
  `--effort <level>` + `--resume <sessionID>` (conversation is preserved).
- After a set_model, later `system/init` events carry the new model — refresh `modelName` from them.

## B. Contract changes — Models.swift

`ControllerAction` gains three cases (keep ALL existing cases including sendPrompt):
```swift
case cycleModel            // displayName "Cycle Model"
case cycleEffort           // displayName "Cycle Effort"
case cyclePermissionMode   // displayName "Cycle Permission Mode"
```

`AppConfig` gains:
```swift
var effort: String            // "default" (= omit --effort flag) | "low" | "medium" | "high" | "xhigh"; default "default"
var modelCycle: [String]      // default ["sonnet", "opus", "haiku", "fable"] — aliases cycleModel steps through
```
Give both properties decode defaults (custom `init(from:)` with
`decodeIfPresent` fallbacks for JUST these two new keys is acceptable — or a
wrapper — so existing config.json files keep decoding; all other keys unchanged).
Effort cycle order (fixed, not configurable): low → medium → high → xhigh → low….
Permission-mode cycle order (fixed): acceptEdits → plan → default → acceptEdits…
(bypassPermissions is deliberately EXCLUDED from the cycle — a stray button press
must never escalate to auto-approve-everything; it stays available in Settings).
`maxSpokenChars`: 0 now means "no limit" (speechText already returns full text
when maxChars <= 0); default for fresh configs becomes 1500.
Default mapping changes: l3 → cycleModel, r3 → cycleEffort, touchpad → cyclePermissionMode
(previously .none; all other defaults unchanged).

## C. Contract changes — ClaudeService.swift

```swift
func start(projectDir: URL, model: String, permissionMode: String, effort: String,
           resumeSessionID: String?, claudePathOverride: String?)
    // appends "--effort", effort when effort != "default"
func interrupt()                       // NESTED envelope + UUID request_id (fatal-flat-shape fix)
func setModel(_ model: String)         // control_request set_model
func setPermissionMode(_ mode: String) // control_request set_permission_mode
```

`ClaudeEvent` gains:
```swift
case controlResult(action: String, ok: Bool, detail: String)
// action: "interrupt" | "set_model" | "set_permission_mode" (the subtype sent)
// emitted by parsing type:"control_response" lines — match response.request_id
// against a [String: String] map of in-flight request ids → subtype recorded when sending;
// ok = (response.subtype == "success"); detail = error text when !ok, "" when ok.
// Unmatched request ids → ignore. Clear the in-flight map on process termination.
```
`modelName` must refresh from every `system/init` (not just the first).
The stdout parser must tolerate `type:"user"` messages whose `content` is a
plain string (see A) — current array assumption must not crash (it already
ignores user messages; just ensure no force-cast).

## D. Contract changes — TTSService.swift (the "voice readout" fix)

Voice selection was picking the legacy robotic "compact Samantha" (and could
pick novelty voices like Zarvox/Bubbles on some machines). New rules:

```swift
static func rankedVoices() -> [AVSpeechSynthesisVoice]
// All en-* voices, EXCLUDING: voiceTraits.contains(.isNoveltyVoice),
// identifiers containing "eloquence", and the legacy bucket
// (identifier hasPrefix "com.apple.speech.synthesis.voice").
// Sorted: quality desc (premium 3 > enhanced 2 > default 1),
// then Samantha first among defaults, then name asc.
```
- `resolveVoice(voiceID:)`: explicit voiceID if installed → else `rankedVoices().first`
  → else `AVSpeechSynthesisVoice(language: "en-US")`.
- `availableVoices` = `rankedVoices()` mapped to `Voice` (same struct); novelty/
  legacy/eloquence voices are NOT listed.
- speak() unchanged otherwise. speechText unchanged.

## E. Contract changes — AppState.swift behavior

New action handling (all fire on button DOWN; all give haptic tick 0.5/0.05):
- `.cycleModel`: advance `config.model` to the next entry of `config.modelCycle`
  (if current not in list, go to first; empty list → first of the default list).
  If `claude.state` is `.ready`/`.working` → `claude.setModel(newAlias)` (live).
  Transcript `.system` entry "Model → sonnet". Announce (below).
- `.cycleEffort`: advance `config.effort` through the fixed cycle. If claude is
  `.working` → transcript note "Effort → high (applies when this turn finishes)"
  and set a private `pendingEffortRestart = true`, honored on the next
  `.turnCompleted` (restart with resume). Otherwise restart now with
  `--resume` current sessionID (conversation preserved). Announce.
- `.cyclePermissionMode`: advance `config.permissionMode` through the fixed
  cycle; if running → `claude.setPermissionMode(mode)` (live). Transcript note. Announce.
- Announce = if `config.ttsEnabled`: `tts.speak(shortPhrase, voiceID:…, rate:…)`
  with phrases like "Model: Sonnet", "Effort: high", "Permissions: plan"
  (plain text, NOT run through speechText). If TTS disabled: transcript+haptic only.
- `.controlResult(action:ok:detail:)` handling: ok → nothing extra (the optimistic
  transcript entry already covered it). !ok → `.error` entry
  "Couldn't apply <action>: <detail>" + errorHaptic + REVERT the corresponding
  config field to what the CLI last confirmed (keep a small `lastConfirmed`
  snapshot per field, seeded at session start).
- Session spawn passes `effort: config.effort` through to `claude.start`.

## F. UI changes

- **MainView toolbar**: add a compact "session chips" cluster showing current
  model (claude.modelName ?? config.model), effort, and permission mode — small
  capsule chips, monospaced, so controller-driven changes are instantly visible.
- **MappingView**: the action Picker gains the three new kinds, grouped:
  Conversation (approve/reject/sendPrompt), Voice (pushToTalk/stopSpeaking/replayLastReply/toggleTTS),
  Session (interrupt/newSession/cycleModel/cycleEffort/cyclePermissionMode), App (showWindow/none).
  (Plain sections in one Picker menu are fine.)
- **SettingsView General tab**: add an Effort picker (default/low/medium/high/xhigh)
  and a "Model cycle" comma-separated TextField editing `config.modelCycle`
  (trim whitespace, drop empties; show hint "Aliases the Cycle Model button steps through").
- **SettingsView Voice tab**: max-spoken-chars Stepper now allows 0 with the
  label suffix "(0 = no limit)". Add a hint card: "For a much nicer voice,
  download an Enhanced or Premium voice (System Settings → Accessibility →
  Spoken Content → System Voice → Manage Voices…), then pick it here." with an
  "Open Voice Settings" button:
  `NSWorkspace.shared.open(URL(string:"x-apple.systempreferences:com.apple.preference.universalaccess")!)`.
- **README.md**: document the new actions, the new default mappings for
  L3/R3/touchpad, the voice-quality tip, effort restart semantics (session is
  resumed, nothing is lost), and correct the interrupt description if needed.

---

# v1.2 addendum — multilingual TTS + dictate-to-draft

Supersedes anything above where they conflict. Two changes only.

## A. Multilingual TTS (Chinese replies are currently silent)

Root cause: voice resolution always returns an `en-*` voice; AVSpeechSynthesizer
speaks nothing (or garbage) when handed CJK text with an English voice.

TTSService.swift contract changes (import NaturalLanguage, macOS 10.14+):

```swift
static func dominantLanguageCode(of text: String) -> String?
// NLLanguageRecognizer.dominantLanguage(for:) → primary code ("en","zh","ja",…);
// map NLLanguage.simplifiedChinese → "zh-Hans" handling: return the raw
// NLLanguage rawValue's primary subtag lowercased ("zh" for both zh-Hans/zh-Hant).

static func rankedVoices(languagePrefix: String) -> [AVSpeechSynthesisVoice]
// generalization of rankedVoices(): same exclusions (novelty traits, "eloquence",
// legacy "com.apple.speech.synthesis.voice" prefix), filtered to voices whose
// language's primary subtag matches languagePrefix; sort quality desc, then name.
// Keep rankedVoices() (en) delegating to this.
```

`speak(_:voiceID:rate:)` new resolution order:
1. `lang = dominantLanguageCode(of: text) ?? "en"`.
2. If `voiceID` is set AND that voice exists AND its language primary subtag == lang → use it.
3. Else `rankedVoices(languagePrefix: lang).first`.
4. Else `AVSpeechSynthesisVoice(language: fallbackBCP47(lang))` where fallbackBCP47
   maps "zh"→"zh-CN", "ja"→"ja-JP", "ko"→"ko-KR", "en"→"en-US", else "\(lang)-\(lang.uppercased())" attempt then nil.
5. Else fall back to the existing en chain (so speech never silently no-ops).

`availableVoices` (Settings picker): now ALL installed voices passing the
exclusion rules, any language — sorted language asc, quality desc, name asc;
`Voice.name` becomes "Name (language) · Quality" e.g. "Tingting (zh-CN) · Default".
(An explicitly picked voice still yields to language routing on mismatch — rule 2.)

`speechText(fromMarkdown:maxChars:)`: localize the two injected phrases by
detected language of the INPUT text: zh → "（代码已省略）" and "……回复已截断。";
everything else keeps "code omitted" / "… reply truncated.". Signature unchanged.

AppState announcements ("Model: …") are English constants — rule 1 detects en; no change needed.

## B. Dictate-to-draft with manual send

New ControllerAction cases (keep all existing):
```swift
case pushToTalkDraft   // hold: dictate into the prompt box; nothing is sent
case sendDraft         // send the prompt box's current text
// displayName: "Dictate to Prompt Box", "Send Prompt Box"
// isHoldAction is now: self == .pushToTalk || self == .pushToTalkDraft
```
Default mapping additions (fresh configs only): l2 → pushToTalkDraft, ps → sendDraft.
(README: note PS button may be reserved by the system in some setups; remap freely.)

AppState contract changes:
```swift
@Published var draftText: String          // the main window's input box text (moved from MainView local @State)
func sendDraft()                          // trimmed draftText non-empty → sendUserText(it), clear draftText;
                                          // empty → errorHaptic only
```
Behavior:
- AppState tracks a private `enum PTTMode { case send, draft }` for the active hold.
  Button DOWN with .pushToTalk → mode .send (existing flow, unchanged).
  DOWN with .pushToTalkDraft → mode .draft: tts.stop(), permissions, startListening,
  isPTTActive = true, status .listening, same haptic tick. A second hold press of
  either kind while one is active is ignored. Button UP only acts if it matches the active mode.
- Draft dictation is LIVE: on .draft DOWN, snapshot `draftBase = draftText`
  (+ " " separator if non-empty). While listening, observe
  `speech.$partialTranscript` (Combine sink, stored cancellable) and set
  `draftText = draftBase + partial` as partials arrive (only while mode == .draft).
  On UP: stopListening completion sets `draftText = draftBase + (finalText ?? lastShown)`;
  empty result → restore `draftText = original snapshot` + errorHaptic. NOTHING is sent.
- .sendDraft action → `sendDraft()`.
- MainView: the bottom-bar TextField binds to `$appState.draftText` (delete the
  local @State; keyboard submit calls `appState.sendDraft()` so typed and
  dictated text share one path; the send button likewise).
- MappingView picker: pushToTalkDraft joins the Voice group, sendDraft the
  Conversation group.
- README: document the review-then-send flow (hold L2 → words appear in the box →
  edit if needed → press the Send Prompt Box button or Enter).

---

# v1.3 addendum — layout defaults, slim controls list, top info bar, app icon, live chips

Supersedes anything above where they conflict. Four changes.

## A. Default mapping changes (Models.swift)

defaultMapping() changes ONLY these entries (all else unchanged):
| Button | Action |
|---|---|
| l2 | pushToTalkDraft (unchanged from v1.2) |
| l1 | sendDraft (was replayLastReply) |
| r2 | pushToTalk (unchanged) |
| ps | none (sendDraft moved to l1) |
replayLastReply simply has no default button now (still fully mappable).
README: update the default-mapping table; the three "core controls" story is
L2 = dictate to prompt box, L1 = send prompt box, R2 = talk straight to Claude.

## B. Main-window layout restructure (MainView.swift + ComponentViews.swift)

(**Superseded by v2.72 A** where it places things: the main window is the
Device first window (status header, session strip, two columns, prompt
bar, footer nav); v1.3 C's stale-chip rule is kept.)

*(Amended by v2.59, ADR 0015: "the transcript" below is now the main pane —
the Last reply card, the activity feed and the prompt box.)*

Goal: session/status info moves from the left sidebar to a TOP INFO BAR inside
the window content (NOT inside .toolbar — toolbar item refresh quirks are part
of the staleness bug); the sidebar shrinks to a compact "Controls" card.

- **Top info bar** (a horizontal strip directly under the title bar area, full
  width, above the transcript): controller chip (gamecontroller symbol + name +
  connection dot + battery %), status pill (existing colored-dot style), the
  model/effort/permission chips (moved OUT of .toolbar into this bar), and
  total cost. It must be built from small subviews that each declare the
  @EnvironmentObjects they read (controller, claude, configStore, appState) so
  every value re-renders live. Wrap in the existing card styling; keep it one
  row (HStack, Spacer-separated groups) that gracefully truncates.
- **Toolbar** keeps only: project folder picker, New Session, Interrupt, Settings gear.
- **Left sidebar** becomes a narrow (~240pt) single "Controls" card listing ONLY,
  in this order, each as glyph + short label:
  1. the button(s) mapped to pushToTalkDraft  → "Dictate to prompt box (hold)"
  2. the button(s) mapped to sendDraft        → "Send prompt box"
  3. the button(s) mapped to pushToTalk       → "Talk to Claude (hold)"
  4. button(s) → cycleModel  → "Change model"
  5. button(s) → cycleEffort → "Change effort"
  6. button(s) → cyclePermissionMode → "Change permission mode"
  Rows derive LIVE from configStore.config.mapping (reverse lookup; a row is
  hidden when nothing maps to its action). Below the rows: an "All Buttons…"
  button opening a SHEET (on MainView) — a controller cheat sheet: every
  ControllerButton (all 18, in a stable order), glyph + button name + mapped
  action displayName (or "—" for none), plus a footer hint "Edit in Settings →
  Buttons". Reuse existing row/card components where sensible. Pairing hint and
  no-project empty states stay as they are (pairing hint may live under the
  Controls card in the slim sidebar).

## C. Live chips fix (the "top info sometimes stale" bug)

Root cause 1: after a Cycle Model press, ClaudeService.modelName only refreshes
on the NEXT system/init (i.e. next turn), so the chip lags. Fix in
ClaudeService: on a successful set_model control_response, immediately set
modelName to the acked value (the in-flight map already carries it).
Root cause 2: chips lived in .toolbar items (macOS toolbar closures have
observation quirks) — solved structurally by section B's move into the content
hierarchy.
Chip display rules (in the new top bar): model chip shows config.model unless
it's "default", else claude.modelName ?? "default" — config.model changes
instantly on cycle, so the chip is optimistic/live; effort + permission chips
read config directly. Battery text refreshes from the existing 60s poll (also
refresh battery immediately inside the poll timer setup AND on connect — verify
it already does).

## D. App icon (scripts/ + build.sh)

New file `scripts/IconGen.swift` — a standalone CLI program (AppKit +
CoreGraphics, compiled with swiftc at build time) that renders the icon and
writes a finished `.icns`:
- 1024×1024 canvas, transparent background. Draw the macOS-style squircle
  (rounded rect 832×832 centered, corner radius ~186, NSBezierPath) filled with
  a diagonal gradient: deep navy (#0B1220) bottom-left → indigo (#1E3A8A) →
  electric blue (#3B82F6) top-right, plus a subtle lighter radial glow top-left.
- Centered white "gamecontroller.fill" SF Symbol (NSImage(systemSymbolName:),
  ~440pt, weight .medium, white, slight drop shadow). If symbol lookup fails,
  fall back to drawing a simple white rounded "PU" text monogram — never fail.
- Emit PNGs at 16/32/64/128/256/512/1024 (and @2x pairs) into a temp
  AppIcon.iconset via NSBitmapImageRep, then run iconutil -c icns to produce
  the final AppIcon.icns at the output path given as CommandLine argument.
`scripts/build.sh` additions: if `build/AppIcon.icns` is missing (or
`REGEN_ICON=1`), `swiftc scripts/IconGen.swift -o <tmp>/icongen && icongen
build/AppIcon.icns`; copy it to `Contents/Resources/AppIcon.icns`; add
`CFBundleIconFile = AppIcon` to the generated Info.plist. Keep the script
`set -euo pipefail`-clean.

---

# v1.4 addendum — Remote Control mode (drive cmux / terminal Claude Code sessions)

Supersedes anything above where they conflict. All protocol facts verified live
on this machine on 2026-08-25.

## Verified facts (ground truth)

- cmux is installed (/Applications/cmux.app) with a CLI at
  `/Applications/cmux.app/Contents/Resources/bin/cmux` controlling the app over
  a Unix socket. Verified: `cmux ping` → "PONG"; `cmux list-workspaces` (alias
  of `cmux workspace list`) prints lines like
  `* workspace:11  ⠐ Build PS5 controller voice app  [selected]` (leading `*` +
  `[selected]` mark the selected workspace; a legacy-alias notice line may
  precede output — suppress with env CMUX_QUIET=1); `cmux send [--workspace R]
  [--surface R] <text>` types text into a terminal surface; `cmux send-key
  [--workspace R] <key>` sends keys — verified help shows examples `enter`,
  `ctrl+c` (so `escape`, `shift+tab` use the same naming). No Accessibility
  permission needed for cmux.
- Claude Code hooks (v2.1.243, verified by live runs): `Stop` hook stdin JSON
  includes `hook_event_name:"Stop"`, `session_id`, `cwd`, `permission_mode` and
  **`last_assistant_message`** (the full final reply text — no transcript
  parsing needed). `UserPromptSubmit` hook stdin includes
  `hook_event_name:"UserPromptSubmit"`, `session_id`, `cwd`, `prompt`.
  `Notification` hook (not live-tested; per docs) includes `message`. Hooks
  configured in `~/.claude/settings.json` fire for EVERY claude session of this
  user — including sessions inside cmux (cmux wraps the same claude CLI) and
  PowerUp's own built-in session.

## Concept

`config.controlMode`: `"builtin"` (today's behavior, default) or `"remote"`.
In remote mode PowerUp does NOT run its own claude; instead controller/voice
input is delivered INTO an existing session (cmux surface, or any app via
keystroke injection), and replies come BACK via Claude Code hooks posting to a
local HTTP listener → TTS, transcript, lights, haptics as usual.

## Models.swift additions

```swift
// AppConfig new fields (all with decode-tolerant defaults like effort/modelCycle):
var controlMode: String          // "builtin" | "remote"; default "builtin"
var remoteTargetKind: String     // "cmux" (default) | "frontmost" | "app"
var remoteCmuxWorkspace: String? // "workspace:11" etc.; nil = auto (the [selected] one)
var remoteCmuxSurface: String?   // optional surface ref
var remoteAppBundleID: String?   // target for kind "app"
var remoteAutoSubmit: Bool       // default true — press Enter after typed text
var listenerPort: Int            // default 48738
var listenerToken: String        // default "" — ConfigStore.init MUST replace "" with UUID().uuidString and save

// New ControllerAction case:
case toggleControlMode           // displayName "Toggle Built-in / Remote"
```

## New file: RemoteControlService.swift

```swift
@MainActor final class RemoteControlService: ObservableObject {
    enum RemoteKey { case enter, escape, shiftTab }
    @Published private(set) var axTrusted: Bool          // AXIsProcessTrusted()
    @Published private(set) var cmuxAvailable: Bool      // binary found AND ping == PONG
    @Published private(set) var cmuxWorkspaces: [CmuxWorkspace]  // struct: ref, title, selected
    func refreshStatus()                                 // async probe: ping, AX, workspace list
    func requestAXTrust()                                // AXIsProcessTrustedWithOptions prompt
    func sendText(_ text: String, submit: Bool, config: AppConfig,
                  completion: @escaping (String?) -> Void)   // nil = ok, else user-facing error
    func sendKey(_ key: RemoteKey, config: AppConfig,
                 completion: @escaping (String?) -> Void)
}
```
- cmux route (kind "cmux"): resolve the binary (`/Applications/cmux.app/Contents/Resources/bin/cmux`,
  else `command -v cmux`). Workspace = config.remoteCmuxWorkspace, or when nil
  parse `list-workspaces` for the `[selected]` row at send time. Run
  `cmux send --workspace REF [--surface REF] -- TEXT` then, if submit,
  `cmux send-key --workspace REF [--surface REF] enter`. Keys: enter/escape/shift+tab.
  Env CMUX_QUIET=1. Process runs off-main (utility queue), completion hopped to
  main. Nonzero exit → completion(stderr tail).
- Injection route (kinds "frontmost"/"app"): requires axTrusted, else
  completion("Grant Accessibility access in Settings → Remote"). For "app":
  NSRunningApplication(bundleIdentifier).activate + 150ms delay. Type text via
  CGEvent(keyboardEventSource:) + CGEventKeyboardSetUnicodeString in chunks of
  ≤20 UTF-16 units (keyDown+keyUp per chunk, ~2ms spacing, posted to
  .cgSessionEventTap); enter = keycode 36, escape = 53, shiftTab = 48 with
  .maskShift. All posting on a background queue.

## New file: RemoteListener.swift

```swift
@MainActor final class RemoteListener: ObservableObject {
    @Published private(set) var isRunning: Bool
    @Published private(set) var lastError: String?
    var onEvent: ((RemoteHookEvent) -> Void)?            // main actor
    func start(port: UInt16, token: String)              // idempotent restart on port/token change
    func stop()
}
struct RemoteHookEvent {                                  // lives in RemoteListener.swift
    enum Kind { case stop, userPromptSubmit, notification }
    let kind: Kind; let text: String?    // last_assistant_message / prompt / message
    let sessionID: String?; let cwd: String?
}
```
Network.framework NWListener bound to 127.0.0.1 ONLY. Minimal HTTP: accept
POST /event with header `X-PowerUp-Token: <token>` (403 otherwise, 404 other
paths), body = the hook's stdin JSON verbatim; map hook_event_name → Kind;
respond `204 No Content` immediately. Tolerate garbage bodies silently.
Connection handling fully defensive; listener failure sets lastError, never crashes.

## New file: HookInstaller.swift

```swift
enum HookInstaller {
    static func hookScriptURL() -> URL        // ~/Library/Application Support/PowerUp/powerup-hook.sh
    static func writeHookScript(port: Int, token: String) throws  // rewrite every install
    static func isInstalled() -> Bool         // ~/.claude/settings.json Stop hooks contain our script path
    static func install(port: Int, token: String) throws
    static func uninstall() throws
}
```
Hook script (bash, chmod +x): body posts stdin to the listener without delaying
Claude: `curl -s -o /dev/null --max-time 1 -X POST -H "Content-Type: application/json" -H "X-PowerUp-Token: TOKEN" --data-binary @- "http://127.0.0.1:PORT/event" & exit 0`
— note stdin must be handed to curl before backgrounding (read into a var with
`payload=$(cat)` then `--data-binary "$payload"` in the backgrounded curl; ALWAYS exit 0).
install(): read ~/.claude/settings.json (**superseded by v2.71**: the chosen
Claude Code settings folder's settings.json) via JSONSerialization (invalid JSON →
throw with clear message, DO NOT touch the file; missing file → start from {});
back up to settings.json.powerup-backup-<timestamp-free counter n>; append to
hooks.Stop, hooks.UserPromptSubmit, hooks.Notification a matcherless group
`{"hooks":[{"type":"command","command":"<script path>"}]}` — idempotent (skip
arrays already containing the script path); preserve every unknown key
verbatim. uninstall(): remove only entries whose command == our script path,
pruning empty groups/arrays.

## AppState wiring

- New members: `let remote: RemoteControlService`, `let listener: RemoteListener`,
  `@Published private(set) var remoteTurnActive: Bool`.
- init: ensure config.listenerToken non-empty (ConfigStore does it; assert-not-crash),
  start listener with config port/token, wire onEvent; observe port/token
  changes → restart listener.
- **Routing in remote mode** (`config.controlMode == "remote"`): sendUserText →
  remote.sendText(text, submit: config.remoteAutoSubmit) (transcript .user entry
  kept; on error → .error entry + errorHaptic). approve → sendKey(.enter);
  reject/interrupt → sendKey(.escape); newSession → sendText("/clear", submit true);
  cycleModel → advance config.model then sendText("/model <alias>", submit true);
  cycleEffort → advance config.effort then sendText("/effort <level>", submit true)
  (if the target CLI lacks /effort it prints an error there — harmless);
  cyclePermissionMode → sendKey(.shiftTab) (interactive Claude Code cycles
  permission modes with Shift+Tab) — do NOT change config.permissionMode in
  remote mode (we can't know the resulting mode); transcript note "Permission
  mode cycled (see session)". PTT/draft flows unchanged — they terminate in
  sendUserText/sendDraft which route as above.
- **Mode switching** (.toggleControlMode action + Settings): builtin→remote:
  claude.stop() (expected termination), transcript note, announce "Remote
  control"; remote→builtin: announce "Built-in session", claude restarts
  lazily on next send (existing startSessionIfNeeded path).
- **Listener events** (only honored while in remote mode; ALWAYS ignore events
  whose sessionID == claude.sessionID to avoid echo from our own spawned
  session): userPromptSubmit → remoteTurnActive = true; stop →
  remoteTurnActive = false, transcript .assistant entry (prefix "[<cwd
  basename>] " when cwd differs from config.projectDir), lastAssistantReply =
  text (so replayLastReply works), success haptic, TTS speak via the existing
  speechText pipeline + config gates; notification → transcript .system entry +
  (if ttsEnabled) speak "Claude needs your attention".
- Status derivation: in remote mode `thinking` when remoteTurnActive (claude.state
  is .stopped there); other statuses unchanged.

## UI

- **Top info bar**: new mode chip FIRST in the chips cluster: "Built-in" or
  "Remote · cmux ws 11" / "Remote · <app name>" / "Remote · frontmost";
  in remote mode the model/effort chips stay (they now reflect what the cycle
  buttons will send) but the permission chip shows "—" (unknown remotely).
- **SettingsView**: new "Remote" tab: mode picker (Built-in / Remote) with a
  sentence explaining each; target section (kind picker; for cmux: availability
  dot + workspace Picker fed by remote.cmuxWorkspaces with an "Auto (selected
  workspace)" nil option + Refresh button + optional surface TextField; for
  app: Picker over NSWorkspace.shared.runningApplications where
  activationPolicy == .regular, storing bundle id; frontmost: caption only);
  auto-submit toggle; Accessibility row (status + Grant Access button + caption
  "cmux targets don't need this"); Read-back section: listener status dot +
  port field + "Install Claude Code hooks" / "Uninstall hooks" buttons with
  isInstalled() status + caption explaining hooks give voice read-back from ANY
  terminal/cmux Claude session (install button also rewrites the script with
  current port/token and restarts the listener).
- **MappingView**: toggleControlMode joins the Session group.
- **README**: full section on Remote Control mode (what it does, cmux
  first-class, hooks install + what gets modified + backups, Accessibility only
  for non-cmux targets, port/token, troubleshooting: curl-test command).

## Safety rails for implementers/integrators

Read-only cmux commands (ping/capabilities/list-workspaces/--help) are fine to
run. NEVER run `cmux send`/`send-key` against the user's real workspaces. The
integrator MAY verify the cmux round-trip ONLY via a disposable workspace:
`cmux new-workspace --name powerup-test --command cat --focus false` → send
text → `read-screen` to confirm → `close-workspace` on it — and MUST clean it
up. Never modify ~/.claude/settings.json during tests (test HookInstaller merge
logic against a COPY in a temp dir via dependency-injected path or careful review).

---

# v1.5 addendum — input ordering fix, remote terminal targets, clearer AX guidance

Supersedes anything above where it conflicts. Three fixes.

## A. Controller input ordering + de-dup (fixes the "two buttons at once bugs out")

Root cause (verified in code): ControllerService.wireButtons dispatches each
pressedChangedHandler event via an unstructured `Task { @MainActor in … }`, which
has NO ordering guarantee. Pressing a trigger + another button near-simultaneously
(or analog L2/R2 jitter across the press threshold) can deliver a button's `up`
Task before its `down` Task, leaving PTT started-but-never-stopped (mic + status
wedged). Fixes in ControllerService.swift:
1. Set `controller.handlerQueue = .main` explicitly when a controller connects.
2. In `wire(...)`, replace the `Task { @MainActor [weak self] in … }` hop with a
   SYNCHRONOUS `MainActor.assumeIsolated { … }` block (valid because the handler
   now runs on the main queue) so events are processed in exact delivery order.
   Keep the `[weak controller]` capture + `currentController === controller` guard.
3. Add `private var pressedButtons: Set<ControllerButton> = []`. In the handler:
   on `pressed == true`, ignore if already in the set, else insert and call
   `onButtonDown`; on `pressed == false`, ignore if not in the set, else remove
   and call `onButtonUp`. This de-dups analog-trigger threshold jitter and any
   duplicate events. Clear `pressedButtons` on disconnect and when (re)wiring.
4. On disconnect: after clearing state, also emit `onButtonUp` for any buttons
   still in `pressedButtons` BEFORE clearing (so AppState can release a stuck
   hold if the pad drops mid-press), then clear the set.

AppState safety net (AppState.swift): add `func forceReleaseHold()` that, if
`isPTTActive`/`pttHoldButton != nil`, clears `pttHoldButton` and calls
`stopPushToTalk()`; call it from the controller disconnect observer path (wire a
new `controller.onDisconnect: (() -> Void)?` callback in ControllerService that
AppState sets — set it in init next to onButtonDown/onButtonUp). This guarantees
a dropped controller can never strand the recorder.

## B. Remote terminal targets (fixes "voice not typing into the remote app" + "terminal for remote input")

Context: the two delivery routes are (1) the **cmux socket** (`cmux send`) which
needs NO permission, and (2) **keystroke injection** (CGEvent) into a frontmost/
specific app which REQUIRES Accessibility. The user was on an injection target
without Accessibility, so nothing typed. Changes:

Models.swift: extend the target vocabulary. `remoteTargetKinds` (the static used
by the picker) becomes `["cmux", "app", "frontmost"]` in that order, with display
names: cmux → "cmux (no permission needed)", app → "Terminal / specific app",
frontmost → "Frontmost app". Add:
```swift
static let knownTerminalApps: [(name: String, bundleID: String)] = [
    ("cmux", "com.cmuxterm.app"),
    ("Terminal", "com.apple.Terminal"),
    ("iTerm2", "com.googlecode.iterm2"),
    ("Ghostty", "com.mitchellh.ghostty"),
    ("WezTerm", "com.github.wez.wezterm"),
    ("Warp", "dev.warp.Warp-Stable"),
    ("Alacritty", "org.alacritty"),
]
```
Note: even though cmux appears in knownTerminalApps, targeting cmux is best done
via the "cmux" kind (socket, no permission), NOT the "app" injection kind — the
Settings UI must steer users there (below).

RemoteControlService.swift: injection robustness — in `activateIfNeeded`, after
`app.activate()`, poll `NSRunningApplication.frontmostApplication` up to ~400ms
until the target is frontmost before returning (so the first keystrokes don't go
to the wrong window); if the app isn't running, return a friendly error
("<name> isn't running — open it first."). Keep the AX gate. No other route change.

## C. Clear Accessibility guidance so the failure is never silent

The AX-blocked failure currently only shows as a transcript error after a send.
Make it visible up front:
- **Main-window top info bar** (MainView): when `config.controlMode == "remote"`
  AND the resolved route is injection (`remoteTargetKind` is "app" or "frontmost")
  AND `!remote.axTrusted`, show a compact amber warning chip/banner:
  "Remote typing needs Accessibility — use cmux or grant access in Settings → Remote".
  Not shown for the cmux target.
- **SettingsView Remote tab**: 
  - Target picker uses the new display names; when "app" is selected show the
    known-terminal presets as quick-pick buttons (set remoteAppBundleID) in
    addition to the running-apps picker.
  - When an injection kind is selected and `!remote.axTrusted`, render the
    existing Accessibility section in its "needed" (amber/red) state with a
    one-line "Or switch to cmux — it needs no permission" + a "Switch to cmux"
    button (sets remoteTargetKind = "cmux").
  - Add a top-of-tab one-liner: "cmux is the easiest target — it needs no
    macOS permission. Terminal/other apps use keystroke injection and require
    Accessibility."
- README: document the target kinds, that cmux needs no permission, terminal
  apps need Accessibility (+ the stable-signing note already added), and that
  voice/prompts are delivered by `cmux send` (socket) or keystroke injection
  depending on target.

---

# v1.6 addendum — transcript persistence

Supersedes anything above where it conflicts. One feature: the transcript
survives relaunch, per project, so a session resumed with `--resume` shows the
conversation it is resuming.

## New file: TranscriptStore.swift

```swift
@MainActor final class TranscriptStore {
    static var supportDirectoryOverride: URL?      // test seam, mirrors HookInstaller's
    static let maxStoredEntries = 2000             // compaction threshold on load
    static let defaultRestoreCount = 200

    static var transcriptsDirectory: URL           // <Application Support>/PowerUp/transcripts/
    static func fileURL(forProjectDir path: String) -> URL
        // "<slug of basename ≤40 chars>-<first 12 hex of SHA-256(standardized path)>.jsonl";
        // slug empty → hash alone. Same path → same file; same basename in
        // different parents → different files.

    private(set) var projectDir: String?
    func setProject(_ path: String?)               // nil/empty disables persistence
    func append(_ entry: TranscriptEntry)          // one JSON line; ALL failures swallowed
    func loadTail(maxEntries: Int = defaultRestoreCount) -> [TranscriptEntry]
        // newest maxEntries, oldest first; undecodable lines skipped; a file
        // holding > maxStoredEntries decodable entries is rewritten (atomic)
        // down to its newest maxStoredEntries during the load.
}
```

On-disk format: JSON Lines, one object per entry
(`{"id":"<UUID>","kind":"user","text":"…","date":<epoch seconds>}`), encoded
with `.secondsSince1970` dates. Parse defensively: unknown fields and
undecodable lines are ignored, never fatal.

## Models.swift

`TranscriptEntry` gains `Codable`; `Kind` gains `String` raw values
(`user`, `assistant`, `tool`, `system`, `error`). Nothing else changes.

## AppState behavior

- Owns a `private let transcriptStore = TranscriptStore()`. `init` sets the
  store's project from config and restores; `chooseProjectDirectory` re-points
  the store, and on an actual project change clears `transcript` and restores
  the new project's history — all before the "Project folder: …" entry is
  appended (so that entry lands in the new project's file).
- `appendEntry` persists every entry it accepts via `transcriptStore.append`.
- Restore replaces `transcript` with the loaded tail (capped to
  `maxTranscriptEntries - 1`) plus a trailing `.system` marker
  "Earlier conversation restored — New Session starts clean." The marker is
  set directly, NOT via `appendEntry` — it must never be persisted, or every
  launch would stack another one into the file.
- Restore happens only when the store returns at least one entry; an empty or
  missing history changes nothing.

Tests must use `supportDirectoryOverride` (see `TranscriptStoreTests`) — a
live installation's history is never touched.

---

# v1.7 addendum — intent/harness contracts + the PowerUp protocol server

Supersedes anything above where it conflicts. This is the M2 "protocol
extraction" milestone (DEVELOPMENT.md): devices and the session driver are
decoupled through three new contracts, and the listener grows a WebSocket
protocol endpoint. Behavior of the app is unchanged.

## New file: Intent.swift

```swift
enum VoiceCaptureMode: String, Equatable { case send, draft }

enum Intent: Equatable {
    case beginVoiceCapture(VoiceCaptureMode), endVoiceCapture
    case sendPrompt(String), sendDraft
    case approve, reject, interrupt
    case stopSpeaking, replayLastReply, toggleTTS
    case newSession, showWindow
    case cycleModel, cycleEffort, cyclePermissionMode, toggleControlMode
}

enum ControlPhase: Equatable { case began, ended }

enum IntentMapper {
    static func intent(for action: ControllerAction, phase: ControlPhase) -> Intent?
        // hold actions → begin/end pair; others fire on .began, nil on .ended
    static func intent(forProtocolName name: String, text: String?) -> Intent?
        // the wire-safe subset — NO voice capture, NO direct setters; unknown → nil
}
```

`AppState` dispatch: `handleButtonDown/Up` do the hold bookkeeping
(`pttHoldButton`) then translate via `IntentMapper` into `handle(_ intent:)` —
the single dispatcher every input source funnels into (buttons and protocol
clients alike). Button release for a recorded hold always emits
`.endVoiceCapture` regardless of the current mapping (a mid-hold mapping edit
must not strand the recorder). The old `perform(_ action:)` is gone; the old
private `PTTMode` is replaced by `VoiceCaptureMode`.

## New file: Harness.swift

```swift
typealias HarnessState = ClaudeState

struct HarnessConfiguration: Equatable {
    var projectDir: URL
    var model: String; var permissionMode: String; var effort: String
    var resumeSessionID: String?; var binaryPathOverride: String?
}

enum HarnessEvent: Equatable {
    case sessionReady(sessionID: String, model: String)
    case replyDelta(String), reply(String)
    case toolUse(name: String, detail: String)
    case turnCompleted(resultText: String?, costUSD: Double?, isError: Bool, detail: String)
    case controlResult(action: String, ok: Bool, detail: String, value: String?)
    case permissionRequest(id: String, name: String, detail: String)  // reserved
    case notification(String)                                         // reserved
    case runtimeError(String), ended(exitCode: Int32)

    static func from(_ event: ClaudeEvent) -> HarnessEvent   // total, 1:1, tested
}

@MainActor protocol HarnessAdapter: AnyObject {
    var state: HarnessState { get }
    var sessionID: String? { get }
    var modelName: String? { get }
    var totalCostUSD: Double { get }
    var onHarnessEvent: ((HarnessEvent) -> Void)? { get set }
    func start(_ configuration: HarnessConfiguration)
    func send(_ text: String); func interrupt()
    func setModel(_ model: String); func setPermissionMode(_ mode: String)
    func stop()
}
```

`ClaudeService` conforms: it gains the stored `onHarnessEvent` (fed from
`emit`, alongside the wire-level `onEvent`) and `start(_ configuration:)`
delegating to the existing `start(projectDir:…)`. **AppState's session logic
uses only `harness` (an `any HarnessAdapter` computed over `claude`) and
`HarnessEvent`** — the concrete `claude` remains exposed solely for the views
until the UI generalizes. `permissionRequest`/`notification` have no emitter
yet; AppState surfaces them as transcript entries + announcements when they
arrive.

## New files: WebSocketFraming.swift, PowerUpProtocol.swift

Pure, fully unit-tested:

- `WebSocketFraming` — server-side RFC 6455: `acceptKey(forClientKey:)`,
  `decodeFrames(from:maxPayload:)` (client frames must be masked, RSV must be
  0, data frames must be final — v0 forbids fragmentation; control frames
  ≤ 125 bytes; violations throw), `encodeFrame/encodeText/encodeClose`
  (server frames unmasked, final).
- `PowerUpProtocol` — the wire vocabulary of **docs/protocol.md** (spec and
  file must change together): `upgradeDecision(method:path:header:)`
  (`/ws` only; GET; upgrade headers; **any non-empty Origin → 403**;
  version 13; key required), `parseClientMessage` (hello/intent/ping →
  `ClientMessage`, everything else → typed `ClientMessageFailure` with wire
  `code`/`message`), and the server-message builders
  (welcome/status/transcript/session/pong/error + `encode`).

## RemoteListener additions (same class, same port)

```swift
var onIntent: ((Intent) -> Void)?                 // main actor
var welcomeSnapshot: (() -> [[String: Any]])?     // main actor
func broadcast(_ message: [String: Any])          // to all authed WS clients
```

`GET /ws` upgrades a connection into WebSocket mode (`HookConnection` gains
the mode switch, a 2 MB buffer cap, 1 MB frame cap); in-band `hello` with the
listener token authenticates (15 s deadline — the existing idle timer now
spares authenticated sockets); on auth the client gets `welcome` + the
snapshot, then live broadcasts. `ConnectionRegistry` tracks authenticated
handlers separately: hook bursts can never evict a protocol client, and
authenticated clients cap at 16 (`server_busy` beyond that).
`POST /event` behavior is byte-for-byte unchanged.

## AppState wiring

- `wireListener` sets `onIntent` (voice-capture intents are dropped
  defensively — they can't arrive) and `welcomeSnapshot` (current status +
  session message).
- Broadcasts: every `appendEntry` → `transcript` message; every actual status
  change → `status` message; `scheduleDerivedUpdate` ends with
  `broadcastSessionIfChanged()` (keyed on model/liveModel/effort/permission/
  controlMode/sessionID/cost).

## Safety invariants (normative)

1. No input source can set `bypassPermissions`: the only permission intent is
   the cycle, and `AppConfig.permissionModeCycle` excludes it.
2. Unknown wire input is answered or ignored, never partially executed.
3. Growing the protocol intent vocabulary requires editing
   `IntentMapper.intent(forProtocolName:)`, whose tests assert the allowed
   set — a reviewed decision, never an accident.

---

# v1.8 addendum — remote-mode draft dictation types into the target

Supersedes anything above where it conflicts. One behavior fix, reported live:
in remote mode, dictate-to-draft (L2) dropped the transcript into PowerUp's
own prompt box — a window the user typically isn't looking at while driving a
cmux/terminal session — so the dictation appeared to vanish, and sending it
with L1 would immediately auto-submit, defeating review.

## Behavior (AppState)

- A `.draft` voice hold captures whether it belongs to remote mode **at hold
  start** (`pttDraftTargetsRemote`); a control-mode toggle mid-hold cannot mix
  the paths.
- **Remote draft hold** (`controlMode == "remote"` at hold start): no live
  mirroring into `draftText` and the prompt box is never touched. On release,
  the final transcript (or the last partial, as in the local path) is
  delivered via `sendText(_, submit: false)` — TYPED into the remote target
  (cmux input box / terminal prompt) **without Enter**, regardless of
  `remoteAutoSubmit`. The user reviews it where the session lives and sends
  with Enter there or the Approve button (✕ = Enter in remote mode). A
  `.system` transcript entry records `Dictated into the remote session (not
  sent): …`; success = tick haptic, nothing usable heard = error buzz and
  nothing typed. The permission-denied teardown must not restore `draftText`
  for a remote hold (it never captured).
- **Local draft hold**: unchanged (v1.2 behavior).
- `AppState` gains `var draftDictationTargetsRemote: Bool` (computed from
  published state) for the UI.

## UI

`PTTIndicator` and `PTTTranscriptBanner` gain `isRemoteDraft: Bool = false`
and say "…typed into the remote session…" instead of "…the prompt box…" when
it's true; `MainView` passes `appState.draftDictationTargetsRemote`.

---

# v1.9 addendum — recognition-language safety + super-compact voice exclusion

Supersedes anything above where it conflicts. Root cause of a live "voice to
text is really really off" report: the STT locale was silently set to a
language the user wasn't speaking (`localeID: "zh-CN"`, plus
`onDeviceRecognition: true`), and nothing in the UI made that visible. A
mismatched recognizer doesn't degrade — it produces garbage. Separately, the
config had `ttsVoiceID` pointing at a `com.apple.voice.super-compact.*` voice:
the picker's legacy-prefix filter missed that modern identifier tier.

## SettingsView (Voice tab)

- The free-typed locale TextField is REPLACED by a Picker over
  `SFSpeechRecognizer.supportedLocales()` labeled **"Language you speak"** —
  rows are localized display names ("English (United States) — en-US"),
  sorted; identifiers normalize `_` to `-`. A saved value not in the supported
  set is kept as an extra row labeled "— not supported on this Mac" so the
  picker never lies about current state.
- Caption under the picker states plainly that a mismatch produces gibberish.
- The on-device toggle gains a caption: less accurate, leave off for best
  results.

## MainView / ComponentViews

`PTTTranscriptBanner` gains `recognitionLanguage: String?`; `MainView` passes
a display name whenever `config.localeID` doesn't start with "en", and the
listening hint appends "Recognizing <language> — change it in Settings →
Voice if that's wrong." The #1 misconfiguration is now visible at the exact
moment it bites.

## TTSService

- New pure helper `static func isExcludedVoiceIdentifier(_:) -> Bool`
  (tested): excludes "eloquence", the legacy
  "com.apple.speech.synthesis.voice" prefix, and identifiers containing
  "super-compact". Plain "compact" voices remain — they're the standard
  default tier and often a language's only voice.
- `passesQualityExclusions` delegates to it (novelty-trait check unchanged).
- Voice-resolution rule 2 (explicit `voiceID`) additionally requires
  `passesQualityExclusions` — a stale config pointing at a now-excluded voice
  yields to quality routing instead of being honored.

---

# v1.10 addendum — per-session remote turn tracking (the stuck-amber fix)

Supersedes anything above where it conflicts. Live report: a Claude session
closed mid-turn and the light bar stayed amber ("working") forever. Two root
causes: a session that dies mid-turn never emits `Stop` (and PowerUp didn't
subscribe to `SessionEnd`), and `remoteTurnActive` was one global Bool fed by
every session on the machine, so concurrent sessions interleaved into
nonsense.

## HookInstaller

- `hookEvents` gains **`SessionEnd`** (now Stop, UserPromptSubmit,
  Notification, SessionEnd).
- `installState` additionally verifies **every** event in `hookEvents` is
  registered with the current quoted command — an install from an older build
  (missing SessionEnd) reports `.outOfDate`, and the existing Settings UI
  already prompts the reinstall. `install()` idempotently adds only what's
  missing.

## RemoteListener

`RemoteHookEvent.Kind` gains `.sessionEnd`; `SessionEnd` payloads parse with
`reason` as the text field, plus the usual `session_id`/`cwd`.

## AppState

- `remoteTurnActive` is now DERIVED, never written directly:
  `remoteActiveTurns: [String: Date]` maps session id (or
  `"unknown-session"`) → last sign of life. `userPromptSubmit` inserts and
  schedules an expiry check; `stop` and `sessionEnd` remove their session's
  entry; a `notification` refreshes an existing entry's timestamp (a turn
  waiting on the user is alive) but never creates one.
  `remoteTurnActive = !remoteActiveTurns.isEmpty` after pruning.
- **Expiry**: an entry with no hook activity for 15 minutes
  (`remoteTurnExpiry`) is presumed dead — missed Stop (killed terminal,
  crashed CLI, Escape pressed directly in the session). A legitimate longer
  turn may go idle early and self-corrects on its next hook event; the
  reverse tradeoff (amber forever) has no recovery.
  *Amended by #118:* every sign of life that refreshes an entry (a
  `userPromptSubmit`, a v2.2 `postToolUse` heartbeat, or a `notification`
  for a turn already tracked) also re-arms the expiry check, so an entry
  clears 15 minutes after its LAST sign of life whatever that sign was. A
  notification used to refresh the timestamp without re-arming, which left
  a turn that went silent after a notification amber until an unrelated
  hook pruned it. Pinned by the `remote-*` scenarios in
  `Tests/Fixtures/session/`.
- `sessionEnd` for a session we believed was working appends a `.system`
  entry "Claude session ended before replying." (label-prefixed by cwd);
  sessions we weren't tracking end silently.
- `clearRemoteTurns()` empties the table and the flag — used by Interrupt,
  Reject, remote New Session, and every control-mode switch (the user's
  escape hatches, unchanged in behavior).

---

# v1.11 addendum — L1 submits the remote input box

Supersedes anything above where it conflicts. Live report, and a hole v1.8
opened: after L2 dictation started landing in the REMOTE input box, L1
("Send Prompt Box") still only sent PowerUp's local `draftText` — which that
flow leaves empty — so L1 error-buzzed, the dictated text sat unsubmitted,
and the idle session's Notification hook had PowerUp announcing "Claude
needs your attention."

`sendDraft()` behavior now:

- Local box NON-empty: unchanged (send via `sendUserText`, clear the box) —
  both modes.
- Local box EMPTY, built-in mode: unchanged (error haptic).
- Local box EMPTY, remote mode: press **Enter in the remote target**
  (`sendKey(.enter)`), submitting whatever is typed there — the v1.8 framing
  completed: in remote mode the "prompt box" IS the target's input line, so
  "Send Prompt Box" submits it. Transcript notes "Sent the remote input
  (Enter)."; tick haptic. The L2 → L1 dictate-review-send flow is thereby
  identical in both modes.

The remote-draft transcript note now names the send options ("send it with
L1, ✕, or Enter there"), and docs/controls.md + docs/remote-control.md say
the same.

---

# v1.12 addendum — spoken summaries (lightweight-model conclusions)

Supersedes anything above where it conflicts. User-requested: long replies
take minutes to read aloud; with the toggle on, a lightweight model writes a
1–2 sentence conclusion and THAT is spoken instead. Off by default.

## Models.swift — AppConfig

```swift
var speakSummaries: Bool      // default false — summaries cost tokens, opt-in
var summaryModel: String      // default "haiku"; blank on disk decodes to default
```
Both tolerant-decoded like every post-v1.0 field. No UI for `summaryModel`
(config.json-editable).

## New file: SummaryService.swift

```swift
@MainActor final class SummaryService: ObservableObject {
    static let timeout: TimeInterval = 30
    nonisolated static func arguments(model: String) -> [String]
        // ["-p", "--model", M, "--output-format", "text", "--permission-mode", "default"]
        // one-shot, tool-less, prompt via stdin, cwd = temp dir — never touches a project
    nonisolated static func prompt(for reply: String) -> String
        // spoken prose only, no markdown, same language as the reply
    func summarize(_ reply: String, model: String, claudePathOverride: String?,
                   completion: @escaping (String?) -> Void)
        // completion once, main actor; nil = fall back to the full reply.
        // A newer summarize() silently supersedes (old completion never fires).
        // Output is rejected (nil) when empty or not meaningfully shorter than
        // the reply (>= max(200, reply.count/2)).
    func cancel()
}
```
Binary resolution reuses `ClaudeService.resolveClaudeBinary`. Bounded wait
(30 s) with concurrent stdout drain; nonzero exit / spawn failure / timeout →
nil. Tests cover the pure parts only — never spawn real `claude` in tests.

## AppState behavior

- Both reply paths (built-in `turnCompleted`, remote `stop` hook) converge on
  `speakReply(_:)`: TTS off or empty → nothing; summaries off OR reply
  shorter than `summaryMinimumReplyLength` (350) → speak the full reply
  exactly as before; otherwise request a summary and speak it on arrival —
  any nil falls back to the full reply, so the toggle can never silence
  read-back.
- The summary is also appended as a `.system` "Summary: …" transcript entry
  (persisted + broadcast). `lastAssistantReply` remains the FULL reply —
  Replay Last Reply always reads the full text.
- Staleness: `speechTurnGeneration` guards the async completion; it's bumped
  (and the in-flight request cancelled) by `sendUserText`, `newSession`,
  PTT start, and the `.stopSpeaking` intent, and the completion additionally
  refuses to speak while `isPTTActive`.
- The summary is spoken through `TTSService.spokenReply` (markdown-stripped,
  no truncation) with its language routing, so non-English summaries get the
  matching voice.

## SettingsView (Voice tab)

Toggle "Summarize long replies (uses a fast model)" in the Text to Speech
section, with a caption covering cost, the transcript keeping the full text,
Replay behavior, and the fallback.

---

# v2.0 addendum — the ACP adapter (M3 harness expansion)

Supersedes anything above where it conflicts. Adds the second
`HarnessAdapter`: any Agent Client Protocol agent — opencode natively, Claude
Code via the `@agentclientprotocol/claude-agent-acp` bridge (NOTE: renamed
from `@zed-industries/claude-code-acp`), Codex/Gemini via their bridges when
installed. Decisions: ADR 0004 (ACP-first), ADR 0005 (built-in Claude stays
on stream-json).

## Verified facts (live probes, this machine, 2026-08-27)

- ACP = JSON-RPC 2.0, newline-delimited JSON over stdio. `initialize`
  (`protocolVersion: 1`, client declares `fs` capabilities) → agent
  capabilities + `agentInfo` + `authMethods`. `session/new {cwd, mcpServers}`
  → `{sessionId, models: {currentModelId, availableModels}}` (opencode) —
  the bridge also returns config options including a permission-mode select.
- `session/prompt {sessionId, prompt: [{type: "text", text}]}` streams
  `session/update` notifications: `agent_thought_chunk` /
  `agent_message_chunk` (`content.text`), `tool_call` (toolCallId, title,
  kind, locations, rawInput, `_meta.claudeCode.toolName` on the bridge),
  `tool_call_update`, `usage_update`, `available_commands_update`; the
  request resolves with `{stopReason: "end_turn" | …}` (the bridge adds token
  `usage`, no dollars).
- `session/request_permission` is an agent→CLIENT REQUEST carrying
  `toolCall` + `options: [{optionId, name, kind: allow_once | allow_always |
  reject_once | reject_always}]`; the client responds
  `{outcome: {outcome: "selected", optionId}}` or `{outcome: {outcome:
  "cancelled"}}`.
- The Claude bridge refuses to start when `CLAUDECODE` / `CLAUDE_CODE_*` env
  vars are present (nested-session guard) — spawn environments must strip
  them.

## Models.swift — AppConfig

```swift
var harnessKind: String       // "claude" (default) | "acp" — option-validated
var acpAgent: String          // "opencode" (default) | "claudeBridge" | "custom"
var acpCustomCommand: String  // space-split command line for "custom"
// + harnessKindOptions, acpAgentOptions, acpAgentDisplayName(_:)
```

## Harness.swift — contract additions

- `HarnessConfiguration` gains `agentCommand: [String]? = nil` (the spawn
  command for ACP adapters; nil for the Claude adapter).
- `HarnessAdapter` gains capability flags `supportsEffort` / `reportsCostUSD`
  (protocol-extension defaults false; ClaudeService overrides both true) and
  `respondToPermission(id:allow:)` (default no-op).

## New file: ACPAdapter.swift

`@MainActor final class ACPAdapter: ObservableObject, HarnessAdapter`.
- Pure, tested statics: `agentCommand(for:)` (opencode candidates →
  `[bin, "acp"]`; claudeBridge → `[npx, "-y",
  "@agentclientprotocol/claude-agent-acp"]`; custom → space-split; nil when
  unresolvable), `agentEnvironment(from:)` (strips `CLAUDECODE`,
  `CLAUDE_PID`, `CLAUDE_CODE_*`; appends install dirs to PATH),
  `permissionChoice(options:allow:)` (matches direction, PREFERS the
  `*_once` variant — a controller press never silently grants "always";
  nil → cancelled outcome).
- start: spawn → `initialize` → `session/new` (cwd = projectDir) →
  `.sessionReady(sessionId, currentModelId)`, state `.ready`; 30 s startup
  deadline → runtimeError + stop. No resume (ACP sessions start fresh;
  `lastSessionID` is never overwritten by ACP ids).
- send: prompts queue while `.starting`/`.working`, FIFO-flushed after each
  completion. Updates: message chunks → `replyDelta` + accumulate; thought
  chunks dropped; `tool_call` → `toolUse` (bridge toolName or title;
  detail = location basename or best rawInput string). Prompt resolution →
  `reply(accumulated)` + `turnCompleted(resultText:, costUSD: nil, isError:
  error || stopReason == "refusal", detail: stopReason)`.
- interrupt: `session/cancel` notification (+ optimistic ok controlResult);
  setModel/setPermissionMode: `session/set_model` / `session/set_mode`,
  success/error → `controlResult` (AppState's existing revert logic applies —
  aliases that the agent doesn't know are rejected and rolled back).
- `session/request_permission` → store pending rpc id, emit
  `permissionRequest(id: String(rpcID), name: toolCall.title, detail:)`;
  `respondToPermission` answers it; unanswered requests are cancelled on
  stop/interrupt so the agent never hangs. Unknown agent requests (fs/*,
  terminal/*) get a method-not-found error — we declared no such
  capabilities. All parsing defensive; unknown update kinds ignored.

## AppState

- `harness` now switches on `config.harnessKind` between `claude` and a
  lazily created, event-wired `ACPAdapter`. `harnessReportedModel` exposes
  the active adapter's model for the chip (ModelChip reads it instead of
  `claude.modelName`).
- `syncHarnessSelection()` (in the derived-update pass, keyed on
  kind|agent|customCommand) stops the outgoing session once per change; the
  new harness starts lazily on next send. `startSession` resolves
  `agentCommand` for ACP (friendly error when the binary is missing) and
  passes `resumeSessionID: nil` for ACP.
  *Amended by #119:* an ACP launch is never a resume, so the resume retry
  never fires for it and an agent's exit never clears the stored Claude
  session id. Events from an adapter that is no longer the active harness
  are ignored: a stopped claude process can flush output and exit up to 2 s
  after a switch, and none of that may touch the new session.
- Permission flow (issue #10): `.permissionRequest` stores
  `pendingPermissionID`, transcript entry "The agent wants to: … Press ✕ to
  allow or ○ to deny.", haptic + announce "Approval needed". While one is
  pending (built-in mode), Approve/Reject answer IT via
  `respondToPermission` instead of sending Yes/No. Cleared on turn
  completion, session end, and harness switches.
- `cycleEffort` refuses (transcript note + error haptic) when
  `!harness.supportsEffort`.

## SettingsView (General tab)

New "Harness" section above Model: segmented Claude Code (built-in) / ACP
agent; for ACP an agent picker (opencode / Claude Code (ACP bridge) /
Custom command + TextField) and a caption covering model-id requirements,
no effort, no cost reporting, and switch-on-next-message semantics.

Tests: pure statics + an integration suite driving the real adapter against
a scripted python mock agent over stdio (handshake, streamed updates,
thought-chunk filtering, the permission round-trip choosing `allow_once`,
set_model accept/reject). The mock is not a real harness — the live wire
shapes above were captured by probes, and changes there must update this
addendum and the adapter together.

---

# v2.2 addendum — M3 batch two: heartbeat, focus, destructive confirm, tokens, Codex

Supersedes anything above where it conflicts. Five changes.

## A. PostToolUse heartbeat (#61)

`HookInstaller.hookEvents` gains `PostToolUse` (fires per tool call; older
installs report `.outOfDate` → Settings prompts reinstall).
`RemoteHookEvent.Kind` gains `.postToolUse` (`tool_name` as text). AppState:
a PostToolUse refreshes — or CREATES — the session's `remoteActiveTurns`
entry, so a long tool-using turn never expires mid-flight and a turn already
running when PowerUp launches shows amber. The 15-minute expiry now only
bites turns with no tool activity at all.

## B. Remote session focus (#5)

- `knownRemoteSessions: [id: (cwd, lastSeen)]` — every hook is a sighting
  (SessionEnd removes; entries older than 30 min are pruned at cycle time).
  In-memory only, never persisted.
- `@Published remoteFocusSessionID: String?` — nil = everything (default).
  With a focus set: only the focused session's Stop speaks/haptics/sets
  `lastAssistantReply`, only its Notification announces, and only its turn
  drives `remoteTurnActive`; everything still logs (cwd-prefixed).
- New `ControllerAction`/`Intent`/wire-name `cycleFocus` ("Cycle Session
  Focus"; not in the default mapping): All → each session (ordered by cwd
  basename) → All, announcing "Focus: <folder>" / "Focus: everything".
  Built-in mode → explanatory note + error haptic. Focus clears on
  control-mode switch and when the focused session ends.
- `FocusChip` (amber, `scope`) appears in the top bar while focused.

## C. Destructive-action confirmation (#47)

New file `DestructiveActionClassifier.swift` (pure, tested):
`isDestructive(kind:title:detail:)` — true for tool kind "delete" or any
pinned pattern (`rm -rf`, `git reset --hard`, force-push, `drop table`,
`terraform destroy`, …). Deliberately substring-conservative: a false
positive costs one extra press.

`HarnessEvent.permissionRequest` gains `kind: String` (ACPAdapter passes the
toolCall kind). `AppState.pendingPermission` becomes a published struct
`PendingPermission {id, name, detail, isDestructive, armed}`. Approve on a
destructive request first ARMS it (transcript ⚠️ + "Destructive. Press again
to confirm" + error haptic); the second ✕ approves; ○ denies at any point.
*Amended by #116:* the two presses must be consecutive. Any other intent
between them disarms the request (it stays pending, unanswered), so the next
✕ arms again instead of approving. Interrupt (built-in mode) clears
`pendingPermission` at once, without a `respondToPermission`: the adapter
already cancels the agent's side of it on interrupt.
`PermissionRequestBanner` (MainView) shows every pending request under the
top bar — amber normally, red for destructive, with the ✕/○ legend.

## D. Cost/usage normalization step (#12)

`HarnessAdapter` gains `totalTokens: Int` (extension default 0). ACPAdapter
accumulates per-turn `usage.inputTokens + outputTokens` from prompt results
(the Claude bridge reports them; opencode doesn't) and resets on start.
`CostChip`: dollars when `reportsCostUSD`, else "N.Nk tok" when tokens are
known, else hidden — never a false $0.00. The protocol `session` message
gains optional `tokens` (present when > 0); broadcast change-key includes it.

## E. Codex bridge preset (#9, partial)

`acpAgentOptions` gains `codexBridge` ("Codex (ACP bridge)") →
`npx -y @agentclientprotocol/codex-acp`. Handshake verified live 2026-08-27
(bridge 1.7.0 responds to initialize; session/new requires the user's Codex
login, surfaced by the existing friendly error). ModeChip shows the harness
in built-in mode ("Built-in · opencode").

---

# v2.1 addendum — Ultra effort (dynamic workflows) + multiple conversations

Supersedes anything above where it conflicts. Two built-in-mode features.

## A. Ultra effort ("max")

Verified live: the installed claude CLI accepts `--effort max`. There is no
CLI flag for workflow orchestration — the documented opt-in is the
`ultracode` prompt keyword.

- `AppConfig.effortOptions` gains `"max"`; `effortCycle` becomes
  `low → medium → high → xhigh → max`. New
  `AppConfig.effortDisplayName(_:)` renders `"max"` as **Ultra** everywhere
  (Settings picker "Ultra (dynamic workflows)", cycle transcript entries and
  announcements, the effort chip shows "ultra").
- **Wire behavior**: when `effort == "max"` AND the harness kind is
  `"claude"`, `AppState.outgoingText(for:)` prefixes every outgoing built-in
  prompt with `"ultracode\n\n"` — the harness's documented multi-agent
  opt-in. The transcript keeps the user's own words. ACP harnesses and
  remote mode are NEVER prefixed (the keyword is Claude-Code-specific, and
  remote text belongs to someone else's session verbatim).
- Effort restart semantics are unchanged (`--effort max` + `--resume`).

## B. Multiple conversations (several folders)

Every project folder is its own conversation: its own resumable session id
and its own transcript history (v1.6).

- `AppConfig` gains `recentProjectDirs: [String]` (most-recent-first, capped
  at 8) and `sessionIDsByProject: [String: String]`; both tolerant-decoded.
  `AppState.seedProjectBookkeeping()` migrates old configs on launch (current
  folder joins recents; `lastSessionID` seeds its map entry).
- `ControllerAction`/`Intent` gain `cycleProject` ("Cycle Project"; NOT in
  the default mapping), wired through IntentMapper, the protocol vocabulary
  (`"cycleProject"`, additive in v0), MappingView's Session group, and a
  `folder.badge.gearshape` glyph.
- `adoptProject(_:movingToFrontOfRecents:)` is the single switch path
  (folder panel → front-of-recents; cycle/Settings switch → in place, so
  cycling can't ping-pong): sets `projectDir`, points `lastSessionID` at THE
  TARGET folder's saved id (no cross-folder resume), swaps transcript
  history, and (built-in mode) restarts the session resuming that folder's
  conversation. `sessionReady` records ids into `sessionIDsByProject`
  (claude kind only); `newSession` clears the current folder's entry.
- `cycleProject` steps through recents IN LIST ORDER, skipping folders that
  no longer exist; <2 usable folders → transcript note + error haptic.
  `switchProject(to:)` (also used by the Settings recents list) stops
  TTS/summaries/pending permissions before adopting and announces
  "Project: <folder>".
- SettingsView Project section lists the recents with Switch buttons and a
  "current" marker.

---

# v2.3 addendum — low-battery warning + haptics capability note

Supersedes anything above where it conflicts.

## A. Low-battery warning (#56)

- `ControllerService` gains `var onLowBattery: ((Float) -> Void)?` and an
  internal pure `BatteryWarningLatch` (threshold `0.2`). The battery poll
  fires the callback at most once per connection, only while the pack is
  `.discharging` (charging/full/unknown never warn), and treats a `0.0`
  level as "not populated yet" — GameController reports zeros briefly
  around connect. The latch resets on every (re)connect, including a
  fallback swap to another pad, and on full disconnect.
- `AppState` surfaces it as a `.system` transcript entry ("🔋 Controller
  battery is low (N%) — plug it in soon.") plus the error haptic. No new
  config; the existing `hapticsEnabled` gate applies to the buzz as usual.
- Pinned by `BatteryWarningLatchTests` (once per connection, discharging
  only — charging/full/unknown never warn, reset-on-reconnect, zero/nil
  ignored, threshold boundary, and non-firing readings never consume the
  latch). The latch takes the raw `GCDeviceBattery.State`, so the state
  mapping itself is test-pinned.
- The transcript percent is truncated, not rounded, so a sub-threshold
  reading can never display as the contradictory "20%".

## B. Haptics capability note (#18)

Clarifies the base spec's "light/haptics/touchpad become no-ops" line for
non-DualSense pads: haptics and the light bar are capability-gated, not
DualSense-gated — `rumble(...)` is gated on `controller.haptics` (not
`isDualSense`; haptics stay best-effort, engine failures swallowed), and
`setLight(...)` is likewise a no-op only when `controller.light == nil`.
Any pad exposing `GCDeviceHaptics` (e.g. Xbox pads on macOS 11+) rumbles.
Only the touchpad button remains genuinely DualSense-only.

---

# v2.4 addendum — device profiles: the (profile, control) → action keystone

Supersedes anything above where it conflicts. Implements the
storage/resolution keystone of ADR 0006 (#63, #62, and #14's first half —
string-typed event emission from input services lands with the second input
source, #67/#70, per the ADR's amendments); zero visible behavior change.

## A. Model types (Models.swift)

- `struct ControlDescriptor: Codable, Equatable, Hashable, Identifiable`
  — `{ id: String, kind: Kind (button|hold|axis|key), displayName: String,
  symbolName: String }`. String ids are the stable identity; never Swift
  enum cases in serialized form.
- `struct DeviceProfile: Codable, Equatable, Identifiable`
  — `{ id: String, displayName: String, controls: [ControlDescriptor] }`,
  plus `static let dualSenseID = "dualsense"` and `static let dualSense`,
  the built-in profile whose descriptors mirror `ControllerButton`'s
  display metadata (ids are the enum raw values), so the serialized profile
  and the enum can never disagree.
- `typealias DeviceMapping = [String: ControllerAction]` (controlId →
  action).

## B. AppConfig storage

- The stored mapping truth is now
  `var deviceMappings: [String: DeviceMapping]` (profileId → controlId →
  action); the on-disk key is `deviceMappings`, keyed objects all the way
  down. `mapping` remains as a **computed** compatibility view of the
  DualSense profile (get/set bridges to `deviceMappings`), so every
  existing call site (`MappingView`, legend, hints,
  `resetMappingToDefault`) keeps working against one source of truth.
- `static func defaultDeviceMappings()` wraps the pinned
  `defaultMapping()` under the dualsense profile id.
- Resolution goes through
  `func action(onProfile: String, control: String) -> ControllerAction`
  (`.none` when unmapped) — the single point every input surface routes
  through; `AppState.handleButtonDown` now resolves via it with
  `(DeviceProfile.dualSenseID, button.rawValue)`.

## C. Migration (tolerant decoder + ConfigStore)

- Decoding: a `deviceMappings` key wins outright when present, and is read
  **per-entry tolerantly** — an unrecognized action (a newer build's case,
  a hand-edit) drops that one binding, a malformed profile value drops that
  one profile, never the whole tree. Otherwise a legacy `mapping` key
  (`[ControllerButton: ControllerAction]`, read via a separate
  `LegacyCodingKeys`) migrates losslessly into the dualsense profile;
  neither key → defaults. Encoding writes only the new shape.
- `ConfigStore.backupConfigBeforeLossyLoadIfNeeded(at:data:)` (internal,
  URL-injected for tests) copies `config.json` once to
  `config.pre-profiles.json` before the first save can rewrite it lossily —
  triggered by the legacy shape (migration) or by a `deviceMappings` whose
  strict decode fails (entries would be dropped) — so a botched migration
  or app downgrade can always recover the user's bindings.
- The `mapping` bridge setter merges over the stored dualsense entry:
  button-keyed writes keep full button semantics (an absent button is
  unmapped), while non-button control ids under the profile survive bridge
  edits untouched.
- Pinned by `DeviceProfileTests` (profile↔enum agreement, lossless
  migration incl. parameterized `sendPrompt`, new-key-wins, encode shape,
  foreign-profile round-trip, per-entry tolerance, bridge write-through and
  foreign-id preservation, backup triggers incl. once-only) and the updated
  `AppConfigTests.testMappingEncodesAsKeyedObject`.

## D. Hold semantics (unchanged, recorded)

One hold at a time, owned by the control that started it: a second hold
press while one is active is ignored, and only the recorded control's
release ends the capture (`pttHoldButton` logic is unchanged). Cross-device
arbitration (several devices asserting holds) is deliberately deferred to
the virtual-device work (#67), which introduces the second input source.

---

# v2.5 addendum — audio device selection and routed speech output

Supersedes anything above where it conflicts. Implements #64, #65, #66
(Track A Phase 3, minus the mic level check which ships with the first-run
wizard, #30). Mechanisms verified by the 2026-08-30 spikes recorded on #65.

## A. AudioDeviceStore.swift (new module in the documented layout)

- `struct AudioDevice { id: AudioDeviceID, uid: String, name: String,
  inputChannels: Int, outputChannels: Int }` — `uid` is the persisted,
  stable identity; `id` is transient.
- `@MainActor final class AudioDeviceStore: ObservableObject` —
  `@Published inputDevices/outputDevices: [AudioDevice]`,
  `var onDevicesChanged: (() -> Void)?`, `func start()` (enumerate + a
  `kAudioHardwarePropertyDevices` listener block that hops to the main
  actor), `inputDeviceID(forUID:)` / `outputDeviceID(forUID:)` /
  `inputDevice(forUID:)` / `outputDevice(forUID:)`, and
  `nonisolated static func systemDefaultInputDeviceID()`.
- `struct AudioAvailabilityTracker` — pure came/went transition logic
  behind the transcript announcements; changing the configured UID
  rebaselines silently. Pinned by `AudioDeviceTests`.

## B. AppConfig

`audioInputUID: String?` and `audioOutputUID: String?` (nil = system
default), tolerant optional-string decode like every other optional field.

## C. SpeechService — chosen microphone

`var preferredInputDeviceID: (() -> AudioDeviceID?)?` (set by AppState).
`startListening()` resolves it and points the engine's input unit at the
device via `kAudioOutputUnitProperty_CurrentDevice` BEFORE reading the tap
format (the format follows the device); nil or an unplugged pick resolves
to the system default (queried explicitly, so a previous override never
sticks). Best-effort: a failed set leaves the current device, and the
existing 0 Hz format guard still protects. Resolution happens per press —
that is what makes unplug-fallback and auto-restore automatic.

## D. TTSService — routed speech output

`var preferredOutputDeviceID: (() -> AudioDeviceID?)?` (set by AppState).
When it resolves, `speak(...)` takes the routed path; otherwise the plain
system-route path is byte-for-byte unchanged.

Routed path (all spike-verified): a DEDICATED `renderSynthesizer` renders
via `write(_:toBufferCallback:)` (a shared instance cannot distinguish
renders from speech — `write` fires the same delegate callbacks and leaves
`isSpeaking` false); a locked `RenderCollector` gathers PCM buffers off the
callback's undocumented thread and completes idempotently at the FIRST
zero-length end marker (it arrives twice); buffers in any format other than
float32/deinterleaved (untested premium/personal voices) are normalized via
`AVAudioConverter` BEFORE the engine sees them — `connect(...)` raises an
uncatchable NSException on refused formats, so do/catch cannot be that
guard; playback goes collect-then-play through a fresh `AVAudioEngine` +
`AVAudioPlayerNode` connected with the normalized format (the mixer
resamples) and bound to the device via `kAudioOutputUnitProperty_CurrentDevice`
before `engine.start()`; the last buffer's `.dataPlayedBack` completion
ends the utterance. Failures (device vanished at start, conversion failure)
fall back to a default-route engine or resolve `isSpeaking`/`onFinished`
honestly. A device unplugged MID-playback is covered by
`recoverIfEngineDied()` — AppState calls it on every device-list change and
it resolves the utterance when the routed engine halted on its own (whether
the self-halt fires pending completions is undocumented; the hook makes
wedging impossible either way — physical-unplug verification pending).
`stop()` bumps the render generation (stale callbacks no-op), cancels the
render with an UNCONDITIONAL `stopSpeaking` (`isSpeaking` stays false
during renders, so guarding on it would orphan the render), and tears the
engine down. `isSpeaking`/`onFinished` semantics are unchanged for callers.

## E. AppState + Settings

- `let audioDevices = AudioDeviceStore()`, started with the other services
  and observed for derived updates; closures wire the two services'
  preferred-device resolution to config + store.
- Transcript announcements on a chosen device's unplug/return (via
  `AudioAvailabilityTracker`; selection changes are silent). The trackers
  are baselined at init and re-baselined by `syncAudioAvailabilityBaseline`
  (keyed on the two UIDs, run from the derived-update path) whenever the
  selection changes — without that, the first transition after launch or
  after a pick would be swallowed as a rebaseline.
- **Chosen microphone lost mid-capture (#123).** When a capture is
  recording from the chosen microphone (snapshotted as `captureInputUID`
  when the recognizer starts — nil when it records from the system
  default) and a device-list change shows that UID gone, AppState ends the
  capture at once, whoever started it: `isPTTActive`/`isDraftDictation`
  cleared, the hold tracker is reset (v2.7 §C; the still-held trigger's
  release is a no-op), a local draft hold restores the prompt box, the recognizer is
  stopped with its result discarded (nothing is sent or typed), one error
  transcript entry, the error haptic. The came/went announcement still
  follows, and the next capture falls back to the system default through
  the usual per-press resolution. A capture on the system default is left
  alone. The persisted `audioInputUID` is never touched.
- Settings → Voice gains an **Audio Devices** section: Microphone and
  Speech Output pickers ("System Default" + live device lists, with a
  "(Disconnected device)" placeholder entry so an unplugged pick stays
  visible instead of snapping back).

Premium/enhanced-voice render formats remain unverified (none installed on
the dev machine); the fallback chain covers a format the engine refuses.

---

# v2.6 addendum — keyboard & mouse voice control (the controller is optional)

Supersedes anything above where it conflicts. Motivation: the composer's mic
circle *looked* like a button (it even had "Push to talk" help text) but had
no action, and every voice path required a controller. The controller is now
an accessory, not a requirement: the full loop — record, review, send — works
from the keyboard and the mouse alone.

## A. AppState — toggle-style capture

```swift
func toggleVoiceCapture(_ mode: VoiceCaptureMode)  // mic button + keyboard
var canAcceptInput: Bool   // projectDir chosen, or remote mode
func answerPendingPermission(allow: Bool)  // banner Allow/Deny buttons
```

- `toggleVoiceCapture` is the entry point for input sources that have no
  press/release pair. Idle → `handle(.beginVoiceCapture(mode))`; active →
  clear `pttHoldButton`, then `handle(.endVoiceCapture)` — ending whatever
  capture is active, whichever source and mode started it.
- Clearing `pttHoldButton` on a toggle-stop is deliberate: a controller
  trigger still physically held after a keyboard stop must not end the
  *next* capture when it is finally released (`handleButtonUp` guards on
  `pttHoldButton == button` and then finds nothing to match).
- The reverse direction is already covered by v2.4's "one hold at a time":
  a hold press while a toggle-started capture is active is ignored
  (`guard pttHoldButton == nil, !isPTTActive`).
- `canAcceptInput` mirrors the composer's `canCompose` rule and gates the
  mic button and the Voice menu items. `toggleVoiceCapture` also refuses to
  *start* a capture while `!canAcceptInput` (stopping is always allowed) —
  a command menu's disabled state can lag the config, so the model-level
  guard is the one that holds. The UI gates make the same start/stop
  distinction: the mic button and the menu items disable on
  `!gate && !isPTTActive`, so the stop half of the toggle stays reachable
  when a capture is active while the gate is false (a controller hold with
  no project folder; a control-mode flip mid-recording).
- `forceReleaseHold()` (the controller-disconnect safety net) is narrowed
  to `guard pttHoldButton != nil`: it releases CONTROLLER-owned holds only.
  A toggle-started capture has nothing to do with the pad, keeps its
  working stop affordances, and must survive a pad powering off
  mid-dictation — force-ending a `.send` capture there would fire the
  half-finished transcript at the harness uninvited.
- `answerPendingPermission(allow:)` is the mouse path for a pending harness
  permission request: it routes through the same `.approve`/`.reject`
  intents as ✕/○ (destructive two-press arming included) and no-ops when
  nothing is pending, so a click racing the request's resolution can never
  fall through to approve()'s "send Yes/No as text" branch.
- `applyLight`'s memo key is `"\(controller.isConnected)|r,g,b"`: with
  activity outranking `.noController`, a pad that (re)connects mid-activity
  sees no status change, so color alone would memo-match and leave the
  fresh pad's light bar at its firmware default. Keying on `isConnected`
  forces the re-push (setLight while disconnected is a harmless no-op).

## B. Status derivation — activity outranks the missing controller

```swift
nonisolated static func derivedStatus(controllerConnected:isPTTActive:isSpeaking:isWorking:) -> AppStatus
```

`updateStatus()` now routes through this pure function. NEW precedence:
listening > speaking > thinking > (noController | idle). The v1 order put
`.noController` first, which would freeze the pill on "No Controller" while
a keyboard-started capture was recording. `.noController` is only the
resting state. `isWorking` folds in remote turns
(`harness.state == .working || (isRemoteMode && remoteTurnActive)`), as
before. Pinned by `StatusDerivationTests`.

## C. UI

- **ComposerBar (MainView.swift)**: the `PTTIndicator` is wrapped in a
  plain-style `Button` calling `appState.toggleVoiceCapture(.draft)`;
  disabled (0.6 opacity) when `!canCompose`. Click to start dictating into
  the prompt box, click again to stop — same review-then-send contract as
  the L2 hold.
- **PowerUpApp.swift**: a `CommandMenu("Voice")` with two items, both
  calling `toggleVoiceCapture`: "Dictate to Prompt Box" — retitled "Dictate
  to Remote Session" in remote mode, where that is where the words go —
  (⌘D, `.draft`) and "Talk to Claude (Sends on Stop)" (⇧⌘D, `.send`), each
  disabled when `!canAcceptInput && !isPTTActive`. Titles never swap
  Start/Stop (a closed menu could show it stale); only the dictation target
  varies.
- **Keyboard delivery (normative)**: every app shortcut — ⌘D, ⇧⌘D, ⌘N,
  ⌘↩, ⌘, — is performed by a local `NSEvent` keyDown monitor in AppState
  (`KeyboardCommand` + the pure `keyboardCommand(forKey:modifiers:)`,
  pinned by `KeyboardCommandTests`), which consumes the event. The
  `.keyboardShortcut` modifiers on menu items exist ONLY so the menu shows
  the glyphs: on macOS 26, AppKit's key-equivalent routing into a SwiftUI
  commands Button traps in `MainActor.assumeIsolated` inside
  `ButtonAction.callAsFunction` (verified crash, 2026-08-31, macOS 26.3
  25D5087f, macOS 14 SDK build) — the monitor runs first, so that path is
  never reached. Clicking the menu items still works normally. ⌘↩ through
  the monitor mirrors the composer's gate (`canAcceptInput`).
- **Opening Settings (normative)** (**superseded by v2.72 F.6**: no
  Settings scene; Settings is a drawer in the main window and the menu item
  is only the route back to a closed main window): `AppState.openSettingsWindow()` is the
  ONLY route — the gear button and the monitor's ⌘, both call it. It fires
  the app menu's own "Settings…" item (found by its "," key equivalent)
  via `sendAction(action, to: item.target, from: item)`. Probe-verified on
  macOS 26.3 (2026-08-31): `SettingsLink` silently does nothing in
  macOS 14 SDK builds, `showSettingsWindow:` is accepted (returns true)
  but never presents the window, and `openSettings` does not exist in the
  14.2 SDK — while firing the menu item's own action/target does open the
  Settings scene. The legacy selector remains only as the no-item fallback.
- **PermissionRequestBanner (MainView.swift)**: gains clickable **Allow**
  (retitled **Confirm** once a destructive request is armed) and **Deny**
  buttons calling `answerPendingPermission(allow:)`, so tool approvals
  never require a controller. The ✕/○ hint text stays.
- **PTTIndicator (ComponentViews.swift)**: new `isRemoteMode: Bool = false`
  parameter so the *idle* tooltip can say "dictate into the remote session"
  in remote mode (`isRemoteDraft` only exists once a capture runs).
- **Sidebar (MainView.swift)**: a small `KeyboardHintsCard` (⌘D, ⇧⌘D, ⌘↩,
  ⌘N) under the Controls card, always visible. (**Superseded by v2.72 A.5**:
  no sidebar; the chords are in the prompt field's placeholder, the mic's
  help and the menus.)
- Copy: `PTTIndicator` help/accessibility now describes click-to-dictate
  (and "click again to stop" while active); `EmptyTranscriptCard` and
  `PairingHintCard` mention the mic button and ⌘D so a controller-less
  launch never reads as a dead end.

## D. Semantics notes

- A `.send`-mode toggle capture sends the transcript when stopped — same as
  releasing an R2 hold. The `.draft` mode is the one wired to the mic
  button precisely so a *click* can never send anything by itself.
- Draft captures keep all v1.8 behavior: in remote mode the text is typed
  into the remote target (no Enter); locally it lands in the prompt box.
- No protocol change: voice-capture intents remain local-only
  (IntentMapper's protocol vocabulary is unchanged).

---

# v2.7 addendum — vocabulary, device slots, and hold semantics

Supersedes anything above where it conflicts. Recorded on 2026-09-17 from a
design session; the vocabulary is fixed in `CONTEXT.md`, the decisions in
ADR 0012 (core library, per-OS UI) and ADR 0013 (three device slots). This
addendum is implemented by #130–#132 (step 5 of plan stage 1), with tests,
before any logic migrates into the Rust core.

## A. Renames (Models.swift, Intent.swift)

- `enum ControllerAction` → `enum Action`. Every case, its `displayName`,
  its Codable shape (`{"approve":{}}`, `{"sendPrompt":{"_0":"…"}}`) and
  `isHoldAction` are unchanged, so on-disk `config.json` is byte-identical.
  Keep `typealias ControllerAction = Action` marked `@available(*,
  deprecated)` for one release so out-of-tree callers get a warning, not a
  break; delete it in the release after.
- `typealias DeviceMapping = [String: Action]`;
  `IntentMapper.intent(for action: Action, phase: ControlPhase)`;
  `AppConfig.action(onProfile:control:) -> Action`.
- `ControlDescriptor.Kind` loses `hold`: `enum Kind: String, Codable { case
  button, axis, key }`. Whether an action holds is a property of the
  **action** (`isHoldAction`), never of the control. Decoding tolerates a
  legacy `"hold"` value by mapping it to `.button`; encoding never writes
  it. No shipped profile used it.
- `ControllerButton` stays as the DualSense profile's display-metadata
  source; nothing else is renamed in this addendum.

## B. Device slots (AppConfig, ControllerService, AudioDeviceStore)

(**Placement superseded by v2.72 G**: in Settings these rows are groups of
the Devices drawer; their order is kept.)

Three slots, each holding at most one device (ADR 0013). Anything not in a
slot is ignored, never merged.

```swift
// AppConfig (Codable, defaults shown)
var controllerDeviceID: String?   // nil = Automatic; else a ControllerService instance id
var audioInputUID: String?        // unchanged from v2.5 — the Input slot
var audioOutputUID: String?       // unchanged from v2.5 — the Output slot

// ControllerService
struct ConnectedController: Identifiable, Equatable {
    let id: String            // stable per connection: vendor/product + GCController identity
    let profileID: String     // "dualsense" today; "xbox" / "generic-gamepad" in plan stage 4
    let displayName: String
}
@Published private(set) var connected: [ConnectedController]
@Published private(set) var active: ConnectedController?   // the Controller slot
```

- **Automatic** (`controllerDeviceID == nil`): the most recently connected
  controller fills the slot; when it disconnects, the next most recent
  takes over. An explicit id pins the slot to that device; if it is not
  connected the slot is empty (nothing responds) until it returns, and the
  Settings picker shows it greyed as "not connected". Input and Output keep
  v2.5's rule: chosen UID, else the system default, hot-plug safe.
- `ControllerService` delivers button events, light and haptic writes, and
  battery for the **active** controller only. Other connected pads are
  enumerated for the picker and otherwise inert: no events, no light, no
  low-battery warning.
- `AppState` continues to resolve through
  `config.action(onProfile: active.profileID, control: id)`; no new
  dispatch path.
- Implemented (#130). GameController exposes no serial number, so the id
  is `"<productCategory>/<vendorName>"`, with `#2`, `#3`, … when an
  identical pad is already connected. It is assigned at connect and never
  renumbered. A pad that reconnects alone gets its old id back, so a pin
  finds it again. Two identical pads are told apart only by connection
  order. `AppState` copies `controllerDeviceID` into the service's
  internal `pinnedControllerID`. When the slot changes, the outgoing pad's
  held buttons are released, then `onDisconnect` fires, and that drives
  `forceReleaseHold()` (§C). A connected pad outside the slot gets its
  light switched off. The low-battery latch resets whenever the slot
  changes (v2.3 A's "fallback swap").
- Settings, implemented (#132). A new **Devices** tab, placed after General,
  holds one "Devices" section with three pickers in the order Controller,
  Input, Output. Input and Output are v2.5's Microphone and Speech Output
  pickers, moved here from Settings → Voice unchanged apart from their
  labels and caption, which now use the slot words; a new intro caption
  explains the three slots. The Controller picker binds `controllerDeviceID`. Its rows come
  from the pure, internal `ControllerPicker.rows(connected:active:pinnedID:)`
  (ControllerPicker.swift): first Automatic (nil), then every entry of
  `connected` by `displayName`, with the active one suffixed "— in use",
  then, when the pin is not connected, a "<name> — not connected" row so
  the selection stays visible. The name comes from the internal
  `ControllerService.displayName(forID:)`, which inverts
  `connectionIdentity`. `ControllerPicker.note(...)` is the caption under
  the picker. Neither the picker nor the tab adds a menu key equivalent.
- The host keyboard and mouse are outside the slot model: the v2.6 local
  NSEvent monitor and mic button keep working regardless of the slot's
  contents.

## C. Hold semantics (replaces v2.4 §D and the v2.6 "reverse direction" note)

- **No cross-device arbitration.** Only the active controller can start a
  hold, so ownership is the control that started it, recorded as the
  owner in `AppState`'s `HoldTracker` (#131; it replaced `pttHoldButton`).
- **Two holds on the active controller cancel both.** If a second
  hold-mapped control is pressed while a hold capture is active, the
  capture ends **without sending or drafting** (partial transcript
  discarded), the owner clears, and the pad gets the error haptic
  (`0.9/60 ms`). Neither control's later release does anything. The
  existing trigger press threshold is unchanged so a brushed L2/R2 does not
  cancel a dictation.
- A hold press while a **toggle-started** capture (keyboard, mic button)
  is active is still ignored (v2.6), not a cancel: the pad never owned that
  capture.
- `forceReleaseHold()` keeps its v2.6 narrowing (controller-owned holds
  only) and also fires when the active controller changes slot.
- Pinned by new tests: cancel-both discards and pulses; toggle-started
  capture survives a hold press; slot change releases a controller hold.
- Implemented (#131). `AppState`'s private `holdTracker: HoldTracker`
  replaces `pttHoldButton`. Both button handlers pass every press and
  release to the tracker, with `toggleCaptureActive = isPTTActive &&
  owner == nil`, and apply the effect it returns. `beginCapture` and
  `endCapture` go through `handle(.beginVoiceCapture)` and
  `handle(.endVoiceCapture)`. `deliver` goes through `handle(intent)`.
  `cancelCapture` goes to a private discard path: it clears the capture
  state, restores the prompt box for a local draft hold, calls
  `speech.stopListening { _ in }` (the transcript is never read), plays the
  error haptic and adds no transcript entry. `forceReleaseHold()` is
  `releaseAll()` applied. The tracker is replaced with a fresh
  `HoldTracker()` on a toggle stop, a denied speech permission and a
  vanished microphone (v2.5 E).

## D. Profiles (ADR 0006, amended)

- Profiles describe **controllers** only. The Input and Output slots are
  plain audio-device picks with no profile.
- The profile JSON reserves two optional objects that this version neither
  writes nor interprets: `match` (how to recognise the hardware: vendor id,
  product id, product category, name pattern) and `report` (raw HID report
  layout, format to be defined by us later). Codable ignores unknown keys
  already; this note is so nobody claims those names for something else.

## E. Protocol v0 (docs/protocol.md)

Unchanged. Its role is the **local plugin API** for scripts and plugins on
the same machine; remote clients (phones) are deferred with ADR 0010. The
`intent` vocabulary, the loopback bind, the token and the Origin policy are
not touched by this addendum.

## F. Pure view rules (ViewLogic.swift)

- `enum ViewLogic` (#126) holds the product rules the main window shows as
  pure, Foundation-only functions (state in, text out): the push-to-talk
  hint, the empty-transcript prompt, the controller chip name and help, the
  permission banner labels and the cost chip. Internal to the module, like
  `AppState.derivedStatus` (v2.6); colors, symbols and layout stay in the
  views.
- `ViewLogic.pinnedControllerAwayNote(connected:active:pinnedID:)`: when
  the Controller slot is empty only because it is pinned to a controller
  that is away while another controller is connected, the controller chip's
  help and the sidebar say "<pinned name> isn't connected — choose
  Automatic in Settings → Devices to use another controller" instead of
  the pairing steps. With nothing connected at all, the pairing steps stay.

---

# v2.8 addendum — remote read-back is scoped to the project folder

Supersedes anything above where it conflicts (v1.4 "events from every claude
session", v1.10 per-session tracking, the Cycle Session Focus note that the
unfocused sessions "still log"). Recorded on 2026-10-26 after running
several agents in other repositories flooded PowerUp's transcript and
read-back.

## A. AppState — which hooks remote mode hears

- `handleRemoteEvent` drops a hook, before any other handling (no
  transcript line, no turn, no session-registry entry, no status change),
  unless `isInProjectFolder(event.cwd)`:
  - no project folder chosen (`projectDir` nil or empty): every hook counts,
    as before;
  - otherwise the hook's `cwd` must be the project folder or a folder below
    it, compared by whole path components after standardizing and resolving
    symlinks (`/work/app-old` is not inside `/work/app`);
  - a hook without a `cwd` cannot be placed, so it is dropped while a folder
    is chosen.
- The existing echo guard (our own `harness.sessionID`) still runs first.
- `adoptProject` in remote mode, when the folder actually changes, clears
  the remote turns, the known-session registry and the session focus: the
  old folder's hooks, including the Stop that would end its turns, are
  filtered out from then on.
- Labels are unchanged: the folder itself reads back unprefixed, a subfolder
  as `[<name>] `.
- Pinned by `Tests/Fixtures/session/remote-hooks-outside-the-project-folder-are-ignored.json`
  and `remote-project-switch-clears-the-old-folders-turns.json`.

# v2.9 addendum — the idle light is green

Supersedes the `AppStatus.idle` light color above. Recorded on 2026-10-28 at
the maintainer's request: a green bar reads as "ready, nothing running".

- `.idle` lights the bar `(0.0, 1.0, 0.2)`; the sidebar status dot for idle
  uses `Theme.success` so it still matches the bar.
- Every other status color is unchanged: listening red, thinking amber,
  speaking purple, no controller off.

# v2.10 addendum — the Rust core bridge (stage 2.1)

Recorded 2026-10-28 for #139 (ADR 0012, plan stage 2 step 1).

## A. Swift-side surface

- Module `PowerUpCore` (generated by uniffi from `rust/powerup-core-ffi`),
  linked only when the package is built with `POWERUP_CORE=1`; the app target
  then compiles with `POWERUP_CORE` defined. Until slice 2.2 the app builds
  and runs without it.
- Every bridge function is synchronous, called on the main actor, and
  `throws` `CoreBridgeError`:
  - `.Failed(message: String)`: the core reported a failure;
  - `.Panicked(message: String)`: the core panicked and the bridge caught it.
    A core panic never unwinds into or aborts the app.
- Stage 2.1 exports only the bridge probes: `probeEcho(text:) -> String`,
  `probeFail(message:) -> String` (always throws `.Failed`),
  `probePanic(message:) -> String` (always throws `.Panicked`).

## B. App behavior

- `CoreBridge.check()` calls `probeEcho` once at launch and logs the outcome
  (subsystem `com.powerup.claudepad`, category `core`): "Rust core linked and
  answering", "not linked", or "linked but failed". Nothing is shown to the
  person; the log is the stage 2 kill rule's evidence that the bridge runs
  inside the signed bundle.

# v2.11 addendum — the device layer moves into the Rust core (stage 2.2)

Recorded 2026-10-29 for spec #97 (tickets #143–#147, ADR 0012, plan stage 2
step 2). Supersedes v2.10 A/B on linking, and v2.4 B/C and v2.7 A/C on where
the rules live; the rules themselves are unchanged.

## A. The core is mandatory

- `Package.swift` always links `PowerUpCoreFFI` (the xcframework) and
  `PowerUpCore` (the generated Swift) from `rust/build/`. There is no
  `POWERUP_CORE` switch or compile define any more. When
  `rust/build/PowerUpCoreFFI.xcframework` or `rust/build/swift/PowerUpCore.swift`
  is missing, the manifest stops with a message telling the developer to run
  `./scripts/build-core.sh` first. (SwiftPM caches a passing evaluation, so a
  bridge deleted after a good build shows SwiftPM's own missing-artifact
  error instead; the fix is the same.)
- Rust (rustup) and a full Xcode install (`xcodebuild`) are build
  requirements. `scripts/build.sh` always builds the core (release) and
  fails with a clear message when either is missing; there is no build
  without the core and no `POWERUP_REQUIRE_CORE`.
- CI's macOS job builds the core, then runs `swift build` and `swift test`,
  then the bundle pipeline; the bundle check greps the app binary for the
  bridge's symbols.
- `CoreBridge.Status` is `answering | failed(String)`. The launch check and
  its log line are unchanged ("Rust core linked and answering", or "linked
  but failed: …", subsystem `com.powerup.claudepad`, category `core`); the
  "not linked" line is gone.
- `Sources/PowerUp/CoreBridge.swift` is the only app file that imports
  `PowerUpCore`.

## B. Bridge surface

Generated by uniffi into module `PowerUpCore` from
`rust/powerup-core-ffi/src/mapping.rs` and `src/device.rs`, which convert
to and from the `powerup-core` types (the core itself carries no uniffi).
Every generated type has a `Core` prefix so it never collides with the app's `Action` or
`Intent`, and uniffi spells names its own way (`toggleTts`, `profileId`,
`Json`), which the rename table cannot change.

| Generated Swift | Shape |
| --- | --- |
| `enum CoreAction` | `none, pushToTalk, sendPrompt(prompt: String), approve, reject, interrupt, stopSpeaking, replayLastReply, toggleTts, newSession, showWindow, cycleModel, cycleEffort, cyclePermissionMode, cycleProject, cycleFocus, pushToTalkDraft, sendDraft, toggleControlMode` |
| `enum CoreVoiceCaptureMode` | `send, draft` |
| `enum CoreControlPhase` | `began, ended` |
| `enum CoreIntent` | `beginVoiceCapture(mode: CoreVoiceCaptureMode), endVoiceCapture, sendPrompt(prompt: String), sendDraft, approve, reject, interrupt, stopSpeaking, replayLastReply, toggleTts, newSession, showWindow, cycleModel, cycleEffort, cyclePermissionMode, cycleProject, cycleFocus, toggleControlMode` |
| `enum CoreControlKind` | `button, axis, key` |
| `struct CoreControlDescriptor` | `id, kind: CoreControlKind, displayName, symbolName` |
| `struct CoreDeviceProfile` | `id, displayName, controls: [CoreControlDescriptor]` |
| `struct CoreMappingLoad` | `deviceMappings: [String: [String: CoreAction]], backupBeforeSave: Bool` |

### The mapping layer

Functions, each `throws CoreBridgeError`:

- `intentForAction(action:phase:) -> CoreIntent?`
- `actionIsHold(action:) -> Bool`
- `actionWireJson(action:) -> String` — compact JSON byte-identical to
  `JSONEncoder` with `.sortedKeys` (`/` written as `\/`).
- `resolveAction(deviceMappings:profileId:controlId:) -> CoreAction`
- `defaultDeviceMappings() -> [String: [String: CoreAction]]`
- `loadDeviceMappings(configJson:) -> CoreMappingLoad` — takes a config.json
  object as text; `.Failed` when the text is not a JSON object or nests
  deeper than 512 levels. That is JSONDecoder's own limit, so any file the
  app can decode loads; serde_json's default limit of 128 is lifted.
- `controlKindFromWire(name:) -> CoreControlKind?`
- `dualsenseProfile() -> CoreDeviceProfile`

Every call is synchronous, pure and stateless, so it is safe from any thread;
the app calls it from wherever it already runs. This relaxes v2.10 A's "called
on the main actor". There are no uniffi objects or callback interfaces: their
generated Swift needs Swift 5.10.

The app reaches these only through `enum CoreBridge`
(`Sources/PowerUp/CoreBridge.swift`), whose static wrappers take and return
the app's own types:

```swift
static func intent(for action: Action, phase: ControlPhase) -> Intent?
static func isHold(_ action: Action) -> Bool
static func wireJSON(of action: Action) -> String?
static func action(in deviceMappings: [String: DeviceMapping], profileID: String, controlID: String) -> Action
static func defaultDeviceMappings() -> [String: DeviceMapping]
struct MappingLoad: Equatable { let deviceMappings: [String: DeviceMapping]; let backupBeforeSave: Bool }
static func loadDeviceMappings(configJSON: String) -> MappingLoad?
static func controlKind(wireName: String) -> ControlDescriptor.Kind?
static func dualSenseProfile() -> DeviceProfile?
```

Config text crosses the bridge as `JSONValue` (an internal Codable JSON
value in CoreBridge.swift) written out with `.sortedKeys`. Its outermost
object is written by hand and only the members by JSONEncoder, which refuses
512 levels of nesting that JSONDecoder reads, so every config the app can
decode reaches the core whole.

**Failure policy.** A bridge error is a core bug: the core never fails or
panics on these inputs. Each wrapper logs it (subsystem
`com.powerup.claudepad`, category `core`, `.error`) and returns the inert
answer: intent → nil, isHold → false, resolve → `.none`, defaults → `[:]`,
loadDeviceMappings → nil (AppConfig then uses the defaults, so ConfigStore
first takes the `config.pre-profiles.json` copy as for any lossy load), controlKind → nil (the control fails to decode),
dualSenseProfile → nil (`DeviceProfile.dualSense` becomes a profile with no
controls, which `DeviceProfileTests.testDualSenseIDMatchesTheCore` catches).

### The device layer

| Generated Swift | Shape |
| --- | --- |
| `struct CoreConnectedController` | `id, profileId, displayName` |
| `struct CoreHoldState` | `owner: String?` — the hold rule's whole state |
| `enum CoreHoldEffect` | `beginCapture(mode: CoreVoiceCaptureMode), endCapture, cancelCapture, deliver(intent: CoreIntent), ignore` |
| `struct CoreHoldStep` | `state: CoreHoldState, effect: CoreHoldEffect` |

Functions, each `throws CoreBridgeError`:

- `selectActiveController(mostRecentlyConnectedFirst:pinnedId:) -> CoreConnectedController?`
  — the Controller slot rule (v2.7 B): Automatic (`nil`) takes the head of
  the caller's list; a pin takes the first entry with exactly that id, or
  nothing, and never falls back to Automatic.
- `holdTrackerStep(state:action:controlId:phase:toggleCaptureActive:) -> CoreHoldStep`
  — the hold rule (v2.7 C) for one input.
- `holdTrackerReleaseAll(state:) -> CoreHoldStep` — ends a hold the
  controller owns (never cancels it); ignored when it owns none.

The hold state is a value: the bridge keeps nothing between calls. Swift
passes the owner in and keeps the owner that comes back. When a capture ends
anywhere but through these two calls (a toggle stop, a denied permission, a
vanished microphone), the caller must reset it to no owner, as AppState
already does by replacing its `HoldTracker` (HK-032).

`CoreBridge` wrappers:

```swift
static func activeController(mostRecentlyConnectedFirst: [ConnectedController], pinnedID: String?) -> ConnectedController?
static func holdStep(owner: String?, action: Action, control: String, phase: ControlPhase,
                     toggleCaptureActive: Bool) -> (owner: String?, effect: HoldEffect)
static func holdReleaseAll(owner: String?) -> (owner: String?, effect: HoldEffect)
```

Failure policy, as for the mapping layer: activeController → nil (the slot
is empty); holdStep and holdReleaseAll → the owner unchanged and `.ignore`.

## C. What moved and what stayed

Moved into `powerup-core`, unchanged in behaviour: the intent rule
(`intent::intent_for`), `isHoldAction` (`Action::is_hold`), action
resolution (`mapping::resolve_action`), the default mapping
(`mapping::default_mapping`), the mapping subtree decode — per-entry
tolerance, legacy migration, the new key winning — and the backup decision
(`mapping::load_device_mappings`), the control-kind rule
(`ControlKind::from_wire`), the DualSense profile
(`profile::dualsense_profile`), the Controller slot rule
(`slots::select_active_controller`) and the hold rule (`hold::HoldState`).

Kept as thin Swift wrappers, so call sites and tests are unchanged:
`IntentMapper.intent(for:phase:)`, `Action.isHoldAction`,
`AppConfig.action(onProfile:control:)`, `AppConfig.defaultDeviceMappings()`
and `defaultMapping()`, `ControlDescriptor.Kind.init(from:)`,
`DeviceProfile.dualSense`, `ControllerSlotSelector.active`, and
`HoldTracker.effect(for:control:phase:toggleCaptureActive:)` and
`releaseAll()` (the tracker keeps only `owner`, the core's state). Each body
is one bridge call; the Swift rule bodies are deleted. They are not inlined
into their call sites and views never see generated types, because uniffi's
spelling (`toggleTts`, `profileId`) cannot match the app's (`toggleTTS`,
`profileID`) and the existing tests spell the app's.

Stayed in Swift:

- the protocol name table `IntentMapper.intent(forProtocolName:text:)`
  (until slice 2.6);
- `Action`'s synthesized `Encodable` and the config writer (until slice
  2.5). `Action` is no longer `Decodable`: only the core decodes actions. The
  shared `mapping/action-shape.json` table pins the two writers to the same
  bytes;
- the button-keyed `AppConfig.mapping` compatibility view;
- the backup copy itself (`config.pre-profiles.json`, once, never
  overwritten) in ConfigStore;
- ControllerService (GameController, connection order, id assignment,
  held-button release on a slot change), ViewLogic and ControllerPicker;
- capture orchestration around the hold effects: AppState applies each
  `HoldEffect` to SpeechService, the prompt box and the haptics.

`ControllerButton`'s `CodingKeyRepresentable` conformance is gone: nothing
encodes or decodes a button-keyed dictionary any more.

## D. Recorded rules

These are Swift's behaviour, pinned by the shared fixtures and now the
core's:

- Action decoding is Swift's synthesized enum `Codable`: the value must be an
  object; keys that are not case names are invisible; exactly one case key
  may remain; its payload must be an object; `sendPrompt` needs a string
  `_0`; extra payload keys are ignored (`mapping/action-decode.json`).
- A `deviceMappings` that is present but not an object (null, a string, an
  array) does not win, and still triggers the backup; `"deviceMappings": {}`
  means no bindings, not the defaults, and is not backed up; a legacy mapping
  with a key that is not a DualSense control id resets to the defaults; a
  legacy `{}` migrates to an empty DualSense profile. A known action with an
  unknown sibling key loads and is not backed up, so the sibling is lost on
  the next save — kept knowingly (`mapping/config-load.json`, ledger
  HK-385..389).
- `match` and `report` in a profile are read past and never written or
  claimed (v2.7 D); Swift's behaviour wins over "unknown-key preservation"
  (`device/profile-decode.json`, HK-391).

# v2.12 addendum — the Claude parser and the session state machine move into the Rust core (stage 2.3)

Recorded 2026-10-29 for spec #98 (tickets #148–#152, ADR 0012, plan stage 2
step 3). Supersedes v2.11 A on which files import `PowerUpCore`, and v2.11 B
on "no uniffi objects". The protocol rules themselves (v1.1 A and the
addenda after it) are unchanged.

The core gains `harness::claude` (the Claude adapter's rules: the stream-json
line reader and parser, the stdout line buffer, the stdin lines, the launch
argv and the process rules), `harness::destructive`, `status`, and a
top-level `session` module (AppState's session rules, remote mode included;
it is top-level because remote mode is not a harness). Sections A and B
describe the bridge surface (#151); C to E the effect executor, what moved
and the recorded rules (#152).

## A. Bridge surface

Generated by uniffi into module `PowerUpCore` from
`rust/powerup-core-ffi/src/harness.rs` and `src/session.rs`. As in v2.11 B
every type carries a `Core` prefix and uniffi's spelling (`sessionId`,
`costUsd`, `isPttActive`); `Vec<u8>` is `Data`, `u64` is `UInt64`, `i32` is
`Int32`, `f32` is `Float`. Every function, constructor and method `throws
CoreBridgeError`.

### The Claude harness

| Generated Swift | Shape |
| --- | --- |
| `enum CoreClaudeEvent` | `ready(sessionId:model:)`, `textDelta(text:)`, `assistantMessage(text:)`, `toolUse(name:detail:)`, `turnCompleted(resultText: String?, costUsd: Double?, isError: Bool, subtype: String)`, `controlResult(action:ok:detail:value: String?)`, `processError(message:)`, `terminated(exitCode: Int32)` |
| `enum CoreHarnessEvent` | `sessionReady(sessionId:model:)`, `replyDelta(text:)`, `reply(text:)`, `toolUse(name:detail:)`, `turnCompleted(resultText:costUsd:isError:detail:)`, `controlResult(action:ok:detail:value:)`, `permissionRequest(id:name:kind:detail:)`, `notification(message:)`, `runtimeError(message:)`, `ended(exitCode: Int32)` |
| `enum CoreHarnessState` | `stopped, starting, ready, working` |
| `struct CoreHarnessConfiguration` | `projectDir: String` (a path), `model`, `permissionMode`, `effort`, `resumeSessionId: String?`, `binaryPathOverride: String?`, `agentCommand: [String]?` |
| `struct CoreClaudeSnapshot` | `state: CoreHarnessState, sessionId: String?, modelName: String?, totalCostUsd: Double` |
| `enum CoreClaudeEffect` | `publish(snapshot:)`, `resolveBinary(generation: UInt64, binaryPathOverride: String?)`, `spawn(generation:executable:arguments:projectDir:)`, `writeStdin(line: Data)`, `closeStdin`, `terminateAfterGrace(seconds: Double)`, `emit(event: CoreHarnessEvent)` |
| `class CoreLineBuffer` | `init() throws`; `ingest(chunk: Data) -> [Data]` (the lines the chunk finishes; empty lines dropped, `\r` kept, a tail past 16 MiB dropped); `flushRemainder() -> Data?` (the tail at end of stream, emptying the buffer) |
| `class CoreClaudeAdapter` | `init(requestIdPrefix: String) throws`; `generation() -> UInt64`; `snapshot() -> CoreClaudeSnapshot`; `start(configuration:)`, `binaryResolved(generation:path:)`, `spawned(generation:)`, `spawnFailed(generation:executable:description:)`, `send(text:processRunning:)`, `interrupt(processRunning:)`, `setModel(model:processRunning:)`, `setPermissionMode(mode:processRunning:)`, `stop()`, `stdoutEvent(generation:event:)`, `terminated(generation:exitCode:clean:stderrTail:)`, `stdinWriteFailed(description:)`, each `-> [CoreClaudeEffect]` |

Functions:

- `claudeEventsFromLine(line: Data) -> [CoreClaudeEvent]` — one stdout line
  without its newline; anything unrecognized gives `[]`. The reader accepts
  exactly what Foundation's `JSONSerialization` accepts (ledger HK-393,
  HK-394) and never recurses, so a deeply nested line cannot overflow a
  pipe reader thread's stack.
- `harnessEventFromClaude(event:) -> CoreHarnessEvent` (HK-090).
- `claudeLaunchArguments(model:permissionMode:effort:resumeSessionId:) -> [String]`.
- `claudeUserTurnLine(text:) -> Data?` and
  `claudeControlRequestLine(requestId:subtype:value:) -> Data?` — newline
  included, keys in a fixed order (HK-395), control requests always in the
  nested envelope of v1.1 A. `subtype` is `interrupt`, `set_model` or
  `set_permission_mode`; a value that trims to nothing gives nil, any other
  subtype throws `.Failed` (the adapter builds its own requests, so only
  tests call it).

### The session

| Generated Swift | Shape |
| --- | --- |
| `enum CoreHarnessKind` | `claude, acp` |
| `struct CoreSessionSettings` | `harnessKind, acpAgent, acpCustomCommand, controlMode, model, modelCycle: [String], effort, permissionMode, projectDir: String?, lastSessionId: String?, sessionIdsByProject: [String: String], recentProjectDirs: [String], claudePath: String?, remoteAutoSubmit: Bool` |
| `struct CoreHarnessSnapshot` | `state, sessionId: String?, modelName: String?, supportsEffort: Bool` |
| `struct CoreSessionContext` | `settings, claude: CoreHarnessSnapshot, acp: CoreHarnessSnapshot?, acpAgentCommand: [String]?, now: Double` (seconds since the reference date) |
| `struct CorePlacedPath` | `components: [String]` (standardized, symlinks resolved, root first), `standardized: String`, `name: String` |
| `enum CoreHookKind` | `userPromptSubmit, postToolUse, notification, stop, sessionEnd` |
| `struct CoreHookEvent` | `kind, text: String?, sessionId: String?, cwd: String?, cwdPlace: CorePlacedPath?` |
| `enum CoreTranscriptKind` | `user, assistant, tool, system, error` |
| `enum CoreRemoteKey` | `enter, escape, shiftTab` |
| `struct CorePendingPermission` | `id, name, detail, isDestructive: Bool, armed: Bool` |
| `enum CoreConfigChange` | `model(value:)`, `effort(value:)`, `permissionMode(value:)`, `controlMode(value:)`, `projectDir(path:)`, `lastSessionId(sessionId: String?)`, `projectSessionId(projectDir:sessionId: String?)` (nil removes the entry), `recentProjectDirs(paths:)` |
| `enum CoreSessionEffect` | `startHarness(harness:configuration:)`, `sendToHarness(harness:text:)`, `interruptHarness(harness:)`, `setHarnessModel(harness:model:)`, `setHarnessPermissionMode(harness:mode:)`, `answerPermission(harness:id:allow:)`, `stopHarness(harness:)`, `changeConfig(change:)`, `appendTranscript(kind:text:)`, `showProjectTranscript(projectDir:restoreHistory:)`, `appendLiveReply(text:)`, `clearLiveReply`, `setLastReply(text:)`, `pendingPermissionChanged(permission:)`, `remoteTurnActiveChanged(active:)`, `remoteFocusChanged(sessionId:)`, `haptic(intensity: Float, duration: Double)`, `errorHaptic`, `announce(phrase:)`, `speakReply(text:)`, `cancelSummary`, `stopSpeaking`, `injectText(text:submit:)`, `injectKey(key:)`, `refreshRemoteStatus`, `scheduleRemoteTurnCheck(afterSeconds:)`, `deferEffortRestart`, `updateStatus` |
| `enum CoreAppStatus` | `noController, idle, listening, thinking, speaking` |
| `class CoreSession` | `init(initial: CoreSessionSettings) throws` (adopts the stored control mode and harness selection without acting, HK-166); `startSessionIfNeeded(context:)`, `newSession(context:)`, `sendUserText(context:text:)`, `interrupt(context:)`, `answerPendingPermission(context:allow:)`, `adoptProject(context:path:moveToFront:)`, `switchProject(context:path:)`, `cycleProject(context:existingRecents:)`, `handleIntent(context:intent: CoreIntent)`, `harnessEvent(context:from:event:)`, `hookEvent(context:hook:projectPlace:)`, `remoteTurnCheck(context:)`, `deferredEffortRestart(context:)`, `syncSettings(context:)`, `sendRefused(context:)`, `shutdown(context:)`, each `-> [CoreSessionEffect]`; queries `pendingPermission() -> CorePendingPermission?`, `remoteTurnActive() -> Bool`, `remoteFocus() -> String?`, `remoteFocusLabel() -> String?` |

Functions: `derivedStatus(controllerConnected:isPttActive:isSpeaking:isWorking:)
-> CoreAppStatus`, `derivedIsWorking(harnessState:isRemoteMode:remoteTurnActive:)
-> Bool`, `liveRemoteTurns(turns: [String: Double], now:expiry:) -> [String:
Double]`, `remoteTurnIsActive(turns:focus:) -> Bool`, `remoteTurnExpirySeconds()
-> Double`, `modelChipLabel(configured:reported:) -> String`,
`isDestructive(kind:title:detail:) -> Bool`, `destructivePatterns() ->
[String]` (the classifier's list, so the Swift suite can count its table
against it), `effortCycle()`,
`permissionModeCycle()`, `defaultModelCycle()` (each `-> [String]`),
`effortDisplayName(effort:)`, `acpAgentDisplayName(agent:)` (each `-> String`),
`isRemoteMode(controlMode:) -> Bool`, `harnessKindFromSetting(raw:) ->
CoreHarnessKind`. `CoreIntent` is v2.11's.

### The Swift wrappers

`Sources/PowerUp/CoreBridgeHarness.swift` and
`Sources/PowerUp/CoreBridgeSession.swift` extend `enum CoreBridge`; with
`CoreBridge.swift` they are the only app files that import `PowerUpCore`.
They take and return the app's own types (`ClaudeEvent`, `HarnessEvent`,
`ClaudeState`, `HarnessConfiguration` with `projectDir` as a directory URL,
`TranscriptEntry.Kind`, `RemoteControlService.RemoteKey`,
`AppState.PendingPermission`, `AppStatus`, `Intent`, `RemoteHookEvent`):

```swift
static func claudeEvents(fromLine line: Data) -> [ClaudeEvent]
static func harnessEvent(from event: ClaudeEvent) -> HarnessEvent
static func claudeLaunchArguments(model: String, permissionMode: String, effort: String, resumeSessionID: String?) -> [String]
static func claudeUserTurnLine(_ text: String) -> Data?
static func claudeControlRequestLine(requestID: String, subtype: String, value: String?) -> Data?
final class LineBuffer: @unchecked Sendable { init(); func ingest(_ chunk: Data) -> [Data]; func flushRemainder() -> Data? }
struct ClaudeSnapshot: Equatable { var state: ClaudeState; var sessionID: String?; var modelName: String?; var totalCostUSD: Double }
enum ClaudeAdapterEffect: Equatable {
    case publish(ClaudeSnapshot), resolveBinary(generation: UInt64, binaryPathOverride: String?)
    case spawn(generation: UInt64, executable: String, arguments: [String], projectDir: String)
    case writeStdin(Data), closeStdin, terminateAfterGrace(seconds: TimeInterval), emit(HarnessEvent)
}
final class ClaudeAdapter { init(requestIDPrefix: String); var generation: UInt64; var snapshot: ClaudeSnapshot
    /* one method per core method, `send(_:processRunning:)` etc., each -> [ClaudeAdapterEffect] */ }

enum HarnessKind: Equatable { case claude, acp }
struct HarnessSnapshot: Equatable { var state; var sessionID; var modelName; var supportsEffort; init(of adapter:) /* main actor */ }
struct PlacedPath: Equatable { let components: [String]; let standardized: String; let name: String
    static func place(_ path: String) -> PlacedPath }
struct SessionContext { var config: AppConfig; var claude: HarnessSnapshot; var acp: HarnessSnapshot?; var acpAgentCommand: [String]?; var now: Date }
enum ConfigChange: Equatable { case model, effort, permissionMode, controlMode, projectDir, lastSessionID, projectSessionID(projectDir:sessionID:), recentProjectDirs }
enum SessionEffect: Equatable { /* the CoreSessionEffect cases in the app's types; scheduleRemoteTurnCheck(after:) */ }
final class Session { init(initial config: AppConfig)
    /* one method per core call with (context:…), each -> [SessionEffect];
       hookEvent(context:hook: RemoteHookEvent, place:) places the hook's cwd and the project folder */
    var pendingPermission: AppState.PendingPermission?; var remoteTurnActive: Bool; var remoteFocus: String?; var remoteFocusLabel: String? }
static func derivedStatus(controllerConnected:isPTTActive:isSpeaking:isWorking:) -> AppStatus
static func derivedIsWorking(harnessState:isRemoteMode:remoteTurnActive:) -> Bool
static func liveRemoteTurns(_ turns: [String: Date], now: Date, expiry: TimeInterval) -> [String: Date]
static func remoteTurnIsActive(_ turns: [String: Date], focus: String?) -> Bool
static var remoteTurnExpiry: TimeInterval
static func modelChipLabel(configured: String, reported: String?) -> String
static func isDestructive(kind: String, title: String, detail: String) -> Bool
static func destructivePatterns() -> [String]
static func effortCycle() / permissionModeCycle() / defaultModelCycle() -> [String]
static func effortDisplayName(_:) / acpAgentDisplayName(_:) -> String
static func isRemoteMode(controlMode:) -> Bool; static func harnessKind(fromSetting:) -> HarnessKind
```

`PlacedPath.place` is the filesystem half of the folder rules (ledger
HK-398): `URL(fileURLWithPath: path, isDirectory: true).standardizedFileURL`
gives `standardized` and, after `resolvingSymlinksInPath()`, `components`;
`name` is the standardized path's last component. The core applies the
whole-component membership test and builds the `[name] ` label from these.

**Failure policy** (ledger HK-399), as in v2.11 B: a bridge error is a core
bug, so each wrapper logs it (subsystem `com.powerup.claudepad`, category
`core`, `.error`) and answers inertly. The line parser gives no events and
the line buffer no lines (or no tail); the adapter and session calls give no
effects; a snapshot reads as stopped and the generation as 0; the queries
read as nothing pending, no remote turn, no focus; an object whose
constructor failed answers every call that way. `harnessEvent(from:)` gives
`.runtimeError("PowerUp's core could not read an event.")`, so a lost event
is never silent; the stdin and argv functions give nil and `[]`, so nothing
is sent or spawned; the status gives `.noController`, `derivedIsWorking`
false, `liveRemoteTurns` the table unchanged, the expiry 15 minutes, the chip
the configured alias; `isDestructive` gives **true**, the safe side (one
extra press); the cycles and the pattern list give `[]` and the display
names their input.

## B. Objects

- **No callbacks.** Nothing in the core calls into Swift. uniffi callback
  interfaces and foreign traits generate Swift that needs 5.10, so they stay
  forbidden. Every call returns its lines, events or effects, and Swift
  acts on them in order.
- **Objects are allowed.** uniffi Objects (`#[derive(uniffi::Object)]`, an
  `Arc` with an inner `Mutex`) generate an `open class … @unchecked
  Sendable` whose Swift, fallible constructors included, compiles and runs
  under Swift 5.9.2 / Xcode 15.2. They replace v2.11's "no objects".
- **Lifetime is Swift's.** One `CoreLineBuffer` per launch, owned by that
  launch's `IOChannel`; one `CoreClaudeAdapter` per `ClaudeService`, alive
  across launches (the launch generation lives inside); one `CoreSession`
  per `AppState`, created in its initializer from the stored config. (It is
  made just before the launch bookkeeping is seeded, because Swift needs
  every stored property before the first method call; the seeding touches
  neither setting the session adopts.) The core object goes when its Swift
  owner does.
- **Threads.** `CoreLineBuffer` is the only object called off the main
  actor: the stdout readability handler and the termination drain feed it
  from GCD threads. Each launch has its own buffer, so its lock is never
  contended in the app. The adapter and the session are called on the main
  actor only, because their effects must run in the order the calls were
  made; their lock only keeps the object sound. A call that re-enters (an
  effect that makes an adapter report an event at once) cannot deadlock,
  because each call returns before its effects run.
- **Panics.** Every constructor and method runs inside `contain()`. A panic
  while an object's lock is held poisons it; the bridge takes the state
  anyway, so one caught core bug costs at most the call that hit it, never
  the object for the rest of the run.

## C. The effects and the executor

The core decides; the platform carries out what it decides, in order
(CONTEXT.md, **Effect**). Two machines, each one object:

- **The Claude adapter** (`CoreBridge.ClaudeAdapter`, one per
  `ClaudeService`). Its effects, in the glossary's words: *publish* the
  adapter's state; *resolve the binary* off the main thread, then report it;
  *spawn* the CLI with the core's argv in the project folder, then report
  `spawned` or `spawnFailed`; *write a line* on stdin or *close stdin*; *arm
  the kill* (terminate the process current now if it still runs after the
  grace, HK-078); *emit* a `HarnessEvent` to the session.
- **The session** (`CoreBridge.Session`, one per `AppState`). Its effects:
  the **Harness** — start it (fresh or resuming a session id), send a
  prompt, interrupt the turn, switch its model or permission mode live,
  answer a permission request, stop it, each addressed to the Claude or the
  ACP adapter; the **config** — each setting the rules write, in the order
  the Swift rules wrote them (the stored and per-project session ids
  included); the **transcript** — append an entry, switch to a project
  folder's history, the live reply text, the reply Replay speaks;
  **published state** — the pending permission request, the remote turn
  flag and the remote focus, each sent only when it changes, which AppState
  mirrors into its `@Published` properties; **feedback** — a haptic, the
  error buzz, a spoken confirmation, a spoken reply, cancelling a summary,
  stopping speech; **remote mode** — type text or press a key in the remote
  session, refresh what the remote target offers; **timing** — a remote-turn
  check after some seconds, the effort restart deferred past the current
  event delivery, a status update.

Every session call takes a `SessionContext` built at that moment: the config
as it is now (settings are read live, HK-165), each adapter's state (the ACP
adapter only once it exists, or is selected) and the injected clock's time.
Within one call the session models what its own harness commands do at once
(a start makes the adapter starting with the resumed id and no model, a send
makes it working, a stop makes it stopped and an ACP adapter drops its id),
exactly as both real adapters do synchronously.

**The executor contract** (ledger HK-400):

1. Effects run in order, each before the next, and before the next call into
   the same object.
2. A harness command that makes an adapter report an event at once (a fake
   in the tests, an ACP agent whose launch throws) re-enters the session with
   a fresh context from inside `execute`; that call's effects run before the
   rest of the outer list.
3. `sendToHarness` is checked again when it runs: if the adapter is stopped
   by then (its start failed at once), AppState calls `sendRefused(context:)`
   instead, which gives the same "No Claude session is running…" entry and
   error buzz as before.
4. The Claude adapter publishes its state at each point `ClaudeService`
   assigned its `@Published` fields, before the event that follows, so the
   session reads the same harness state while handling that event as it did
   before; `ClaudeService` assigns only the fields that changed. Parsed stdout
   events are fed one per call, in order; the core drops a retired launch's.
5. On an exit `ClaudeService` drains the launch's last events, releases the
   process, stdin and channel if they are still that launch's, and only then
   reports `terminated`: a resume retry started from the `ended` it emits
   installs a new process that must not be cleared afterwards.
6. `deferEffortRestart` becomes a fresh main-actor `Task` that calls
   `deferredEffortRestart(context:)` (HK-082);
   `scheduleRemoteTurnCheck(after:)` goes through the injected clock and calls
   `remoteTurnCheck(context:)`.
7. The derived-update pass calls `syncSettings(context:)`, which syncs the
   control mode and then the harness selection, each once per real change.

Hooks reach the session as `hookEvent(context:hook:)`; harness events as
`harnessEvent(context:from:event:)`, where `from` is the adapter that
reported it (the selected kind when it is the active harness). An event from
an adapter that is not the selected harness is dropped without even a status
update (HK-124).

## D. What moved and what stayed

Moved into `powerup-core`, unchanged in behaviour (every message byte for
byte):

- from `ClaudeService`: the launch generation, the queue of lines sent
  before the spawn (HK-269), the in-flight control requests and their acks,
  the assistant de-dupe, the init/turn state machine, the cost total, the
  "not found", "couldn't start", "can't send", "exited unexpectedly" and
  "couldn't reach" messages, the stdin lines and the argv;
- from `AppState`: the resume retry and expected exits, the effort restart,
  the destructive confirmation and the pending request, the model and
  permission cycles with rollback, `ultracode`, the harness and control-mode
  switches, project adoption, switching and cycling with the recents, the
  remote read-back (turn table, registry, focus, folder filter and label),
  and every transcript entry, announcement and haptic of those rules;
- the status derivation, the working input, the remote-turn helpers and
  expiry, the model chip, the destructive-action classifier and its
  patterns, the cycles and the effort and ACP agent display names.

Kept as thin Swift wrappers, so views and tests are unchanged:
`ClaudeService.events(fromLine:)`, `HarnessEvent.from(_:)`,
`DestructiveActionClassifier.isDestructive` and `.patterns`,
`AppConfig.defaultModelCycle`, `effortCycle`, `permissionModeCycle`,
`effortDisplayName` and `acpAgentDisplayName`, and AppState's
`derivedStatus`, `derivedIsWorking`, `liveRemoteTurns`,
`remoteTurnIsActive`, `remoteTurnExpiry`, `modelChipLabel` and
`remoteFocusLabel`. `ClaudeEvent` stays as the parse-level conversion type.

Stayed in Swift: the process, the pipes, the binary lookup (override, login
shell, install paths) and the child environment, SIGPIPE, the stderr ring
and its tail, the event FIFO and the thread hop, the kill timer, what counts
as a clean exit (code 0 and reason `.exit`); in AppState, capture, the
prompt box, speech and summaries, audio devices, the listener and protocol,
keyboard, light, haptics hardware and the transcript store; and two
one-line readings of the settings, `isRemoteMode` and the adapter selection,
pinned to the core's reading by
`AppStateSeamTests.testRuntimeNormalizationAgreesWithTheCore`.

Removed: `ClaudeService.onEvent`, the wire-level callback nothing read;
consumers use `onHarnessEvent`. Changed on the wire, recorded and harmless
(the CLI parses JSON and takes any unique id, v1.1 A): control request ids
are `"<UUID>-<n>"` per `ClaudeService` instead of one UUID per request
(HK-396), and stdin lines have a fixed key order (HK-395).

## E. Recorded rules

- The stream-json line is read exactly as `JSONSerialization` reads it:
  first of two equal keys wins, one leading BOM, one trailing comma, the
  512-container depth rule, overflow rejects the line and underflow reads
  as 0, one U+FEFF at the start of any string is dropped, and a stray 0xA9
  byte inside a string reads as U+FFFD where every other invalid byte
  rejects the line (HK-393); fields are read through Swift's NSNumber
  bridging (HK-394).
- Text rules copy Swift's `String`: trimming is Foundation's
  `whitespacesAndNewlines`, which is Unicode whitespace plus U+200B ZERO
  WIDTH SPACE; counts and cuts are extended grapheme clusters
  (`unicode-segmentation` pinned to match macOS's rules), and `condense`
  keeps a line break that a combining mark extends (HK-062, HK-063).
- The destructive classifier matches its patterns as whole Characters, as
  Swift's `String.contains` did: a combining mark right after a pattern
  hides it (HK-096).
- Strings are compared by scalar value in the core where Swift compares
  canonical equivalence; every compared value is an ASCII id, alias or
  mode, a standardized path, or a folder name that only orders the focus
  cycle (HK-397).
- The platform places paths (standardize, resolve symlinks) and lists the
  recents that exist; the core applies the folder rules (HK-398).
- Request ids are `<prefix>-<n>` from 1 per adapter (HK-396); stdin key
  order is fixed and `/` is written `\/` (HK-395).
- Session scenarios gained the `lastAssistantReply` expectation key (the
  reply Replay speaks, or null), and both runners — `SessionScenarioTests`
  through AppState and `rust/powerup-core/tests/session.rs` on the machine —
  play every scenario.
- `Tests/PowerUpTests/ClaudeFakeCLITests.swift` drives AppState and a real
  `ClaudeService` against a `/bin/sh` stand-in for `claude` that the test
  writes and points `claudePath` at (the override wins before any
  login-shell lookup, so no real claude can run): a turn through the real
  pipe, a live model change in the nested envelope, and an effort restart
  that resumes the same session id.

# v2.13 addendum — the ACP adapter state machine moves into the Rust core (stage 2.4)

Recorded 2026-10-29 for spec #99 (tickets #153–#155, ADR 0012, plan stage 2
step 4). The ACP protocol itself (v2.0, v2.2 E) is unchanged: its
verified-live facts stay ground truth, and they now live in the doc comments
of `harness::acp` (HK-126). v2.12 B (objects, no callbacks) and its failure
policy apply as written.

The core gains `harness::acp`: the adapter's JSON-RPC rules
(`acp::adapter::AcpAdapter`), the lines it writes (`rpc`), the update and
tool-detail rules (`update`), the permission choice (`permission`), the
agent presets (`agents`) and the environment scrub list (`environment`). The
slice 2.3 JSON reader moved from `harness::claude::json` to `harness::json`,
shared by both harnesses, and gained a writer. Sections A and B describe the
bridge surface; C the effect executor; D what moved; E the recorded rules.

## A. Bridge surface

Generated by uniffi into module `PowerUpCore` from
`rust/powerup-core-ffi/src/acp.rs`, with v2.12's conventions (a `Core`
prefix, uniffi's spelling, every call `throws CoreBridgeError`).
`CoreHarnessConfiguration`, `CoreHarnessEvent` and `CoreHarnessState` are
v2.12's.

| Generated Swift | Shape |
| --- | --- |
| `struct CoreAcpSnapshot` | `state: CoreHarnessState, sessionId: String?, modelName: String?, totalTokens: Int64` |
| `enum CoreAcpEffect` | `publish(snapshot:)`, `spawn(generation: UInt64, executable:, arguments: [String], projectDir:)`, `writeStdin(line: Data)`, `closeStdin`, `terminateAfterGrace(seconds: Double)`, `armStartWatchdog(generation: UInt64, seconds: Double)`, `emit(event: CoreHarnessEvent)` |
| `class CoreAcpAdapter` | `init() throws`; `generation() -> UInt64`; `snapshot() -> CoreAcpSnapshot`; `start(configuration:)`, `spawned(generation:)`, `spawnFailed(generation:executable:description:)`, `send(text:)`, `interrupt()`, `setModel(model:)`, `setPermissionMode(mode:)`, `respondToPermission(id:allow:)`, `stop()`, `stdoutLine(generation:line: Data)` (one raw line, newline removed), `terminated(generation:exitCode: Int32, stderrTail:)`, `startWatchdogFired(generation:)`, each `-> [CoreAcpEffect]` |
| `struct CoreAcpPermissionOption` | `optionId: String, kind: String` |
| `enum CoreAcpProgram` | `opencode`, `npx`, `command(executable:)` |
| `struct CoreAcpAgentLaunch` | `program: CoreAcpProgram, arguments: [String]` |
| `struct CoreAcpEnvironmentScrub` | `names: [String], prefixes: [String]` |

Functions: `acpPermissionChoice(options:allow:) -> String?` (nil: answer
cancelled), `acpAgentLaunch(agent:customCommand:) -> CoreAcpAgentLaunch?`
(the preset before the install-path lookup; nil for an unknown agent or an
empty custom command), `acpEnvironmentScrub() -> CoreAcpEnvironmentScrub`.

`Sources/PowerUp/CoreBridgeACP.swift` extends `enum CoreBridge` (with the
other `CoreBridge*.swift` files, the only app files that import
`PowerUpCore`) and speaks the app's types:

```swift
struct ACPSnapshot: Equatable { var state: HarnessState; var sessionID: String?; var modelName: String?; var totalTokens: Int
    static let stopped }
enum ACPEffect: Equatable {
    case publish(ACPSnapshot)
    case spawn(generation: UInt64, executable: String, arguments: [String], projectDir: String)
    case writeStdin(Data), closeStdin, terminateAfterGrace(seconds: TimeInterval)
    case armStartWatchdog(generation: UInt64, seconds: TimeInterval)
    case emit(HarnessEvent)
}
final class ACPStateMachine { init(); var generation: UInt64; var snapshot: ACPSnapshot
    /* one method per core method: start(_:), spawned(generation:), spawnFailed(generation:executable:description:),
       send(_:), interrupt(), setModel(_:), setPermissionMode(_:), respondToPermission(id:allow:), stop(),
       stdoutLine(generation:line:), terminated(generation:exitCode:stderrTail:), startWatchdogFired(generation:),
       each -> [ACPEffect] */ }
static func acpPermissionChoice(options: [(id: String, kind: String)], allow: Bool) -> String?
enum ACPAgentProgram: Equatable { case opencode, npx, command(String) }
struct ACPAgentLaunch: Equatable { let program: ACPAgentProgram; let arguments: [String] }
static func acpAgentLaunch(agent: String, customCommand: String) -> ACPAgentLaunch?
struct ACPEnvironmentScrub: Equatable { let names: [String]; let prefixes: [String]; func scrubs(_ key: String) -> Bool }
static var acpEnvironmentScrub: ACPEnvironmentScrub
```

The state machine wrapper is never named `ACPAdapter`: inside `extension
CoreBridge` that name would shadow the app's class. `totalTokens` converts
with `Int(clamping:)`.

**Failure policy** (ledger HK-409), as v2.12 A: a failed constructor or call
gives no effects, the snapshot reads stopped and the generation 0; a failed
permission choice answers the request cancelled, never a grant; a failed
agent launch gives no command, so the start reports "No ACP agent command is
configured"; a failed scrub list scrubs nothing (logged), and the Claude
bridge then refuses with its own visible nested-session error.

## B. Objects

One `CoreAcpAdapter` per `ACPAdapter`, alive across launches: the launch
generation and the JSON-RPC ids live inside, and the ids are never reset by
a start (HK-401). It is called on the main actor only. Each launch's
`LineQueue` splits stdout with its own `CoreLineBuffer` (v2.12 B) on the
pipe reader thread. Nothing calls back.

## C. The effects and the executor

The adapter's effects, in the glossary's words: *publish* the adapter's
state; *spawn* the agent in the project folder with the platform's agent
environment, then report `spawned` or `spawnFailed`; *write a line* on stdin
or *close stdin*; *arm the kill* (terminate the process current now if it
still runs after 2 s, HK-154); *arm the start watchdog* (a one-shot 30 s
timer that asks the core, HK-134); *emit* a `HarnessEvent` to the session.

**Publish rule** (HK-405): the adapter keeps the snapshot it last published
and pushes `publish` before any other effect whenever the state changed, and
at the end of every call. That reproduces what an observer of the old
`@Published` fields saw at each moment: the reply and `turnCompleted` are
emitted while the adapter still reads working, and ready is published after
them; a start publishes starting before its spawn, so a spawn failure
carried out inside it publishes stopped last.

**The executor contract** (ledger HK-410):

1. Effects run in order, each before the next and before the next call.
2. A spawn runs at once; `spawned` or `spawnFailed` is called before
   anything else, and its effects run nested, before the rest of the list.
3. A write goes to the stdin handle current when it runs, on the serial
   stdin queue, and is skipped once stdin is closed; the kill grace captures
   the process current when it is armed; the watchdog is a main-actor timer
   that calls `startWatchdogFired(generation:)` and is never cancelled (the
   core decides).
4. `publish` assigns only the fields that changed.
5. Stdout lines are fed one per call, in order (HK-408).
6. On an exit `ACPAdapter` releases the process, stdin and line queue if
   they are still that process's, then reports `terminated`. The stdout
   tail is not flushed and the late pipe is not drained, as before.

The core has finished its whole call when Swift runs an `emit`; the old
adapter emitted mid-function. That is unobservable, because no ACP event
makes the session call the ACP adapter synchronously (the resume retry and
the effort restart are Claude-only, and the restart is deferred anyway).

## D. What moved and what stayed

Moved into `powerup-core`, unchanged in behaviour (every message the same
JSON as before; only the key order, which JSONSerialization never kept
stable, is now fixed, see E and HK-404): the handshake, the JSON-RPC ids and pending requests, the dispatch of
every agent line, session updates and tool details, the permission requests,
their answers and their cancels, the prompt queue and the reply buffer, the
usage total, stop and exit bookkeeping, the watchdog's decision, the lines
written; and, as data, the agent presets (the bridge package names and their
last verification, HK-129, HK-130) and the environment scrub list (HK-127).

Kept as thin Swift wrappers, so call sites are unchanged:
`ACPAdapter.agentCommand(for:isExecutable:)`,
`agentEnvironment(from:)` and `permissionChoice(options:allow:)`.

Stayed in Swift: the process and its pipes, the stdin queue, the timers, the
stderr ring and its 500-character tail (HK-287), the install-path probe for
opencode and npx (HK-286), the PATH augmentation (HK-128, re-owned: it is
environment construction on macOS paths), and applying the scrub list to
`ProcessInfo`. `ACPAdapter` still never ignores SIGPIPE (only
`ClaudeService.spawn` does), so a run that only ever spawns an ACP agent
keeps SIGPIPE's default action: a pre-existing gap, left unchanged here
because this slice changes no behaviour. Ledger row HK-411 tracks it until
a maintainer files and fixes it as its own issue.

## E. Recorded rules

- Agent lines are read with the shared Foundation-matching reader; fields
  are read as Swift cast them (HK-403): ids with `as? Int` (1.0 and `true`
  match 1; `"1"` and 1.5 never do), token counts with NSNumber's `intValue`
  (truncated, saturated, a bool as 0 or 1, a string as 0), arrays of objects
  all or nothing (`options`, `locations`), and `error`, `result`, `params`,
  `usage` only as objects, so a string `error` reads as success. Numbers are
  kept as `f64`, so integers past 2^53 can differ (no agent sends them).
- Dispatch (HK-402): an int id that is pending is that request's response
  even when the message also has a method (an agent request reusing our id
  is swallowed); any other message with a method and an `id` key, `null`
  included, is an agent request, so `session/update` sent with an id gets
  -32601; an update's `sessionId` is never compared.
- Lines written (HK-404): compact JSON with a fixed key order (`jsonrpc`,
  `id`, `method`, `params`; or `result`/`error`), Swift's escaping (`/` as
  `\/`), one line plus `\n`; JSONSerialization wrote hash order, so the
  fixtures compare them as JSON. An agent's id is echoed as read, written
  without recursion.
- The start watchdog fires only while the launch is still starting, so a
  prompt queued during start keeps it from firing (kept, HK-406).
- Pending permission requests are cancelled in arrival order; Swift used
  dictionary order (HK-407).
- The launch-generation and stopped guard runs per stdout line, not per
  drained batch, and a retired exit releases the process references only
  when they still point at that process (HK-408).
- The scripted agent is the shared fixture
  `Tests/Fixtures/harness/acp-mock-agent.py`. `ACPAdapterIntegrationTests`
  runs it through the app, and `rust/powerup-core/tests/acp_mock_agent.rs`
  runs it through the core (Python 3 required; skipped locally without it,
  required on CI). Both check its record against the "mock agent:" cases of
  `acp-adapter.json`. Only the Swift test runs the real executor: the Rust
  one carries out spawn, write, close and emit in order, but only notes
  publish, the kill grace and the watchdog, and fails on a write after
  stdin closed rather than skipping it (HK-410).

## F. Left for the maintainer

Ticket #155's manual check, that opencode and Codex sessions behave as
before, needs a run with the real agents. Agents working on the slice may
not start real ACP agents or npx bridges (CLAUDE.md), so it is not recorded
here and stays open until a maintainer runs it before #155 closes.

# v2.14 addendum — config, transcript, hooks merge, text safety and speech text move into the Rust core (stage 2.5)

Recorded 2026-10-29 for spec #100 (tickets #156–#160, ADR 0011, ADR 0012,
plan stage 2 step 5), built up ticket by ticket; this text covers #156,
the configuration schema, #157, the transcript's JSON Lines, #158, the
hooks merge, #159, the remote text safety rules, and #160, the speech
text rules, the stage's last ticket: with it stage 2.5 is complete, and
no ledger row the slice owns is pending. It supersedes
v2.11 C's "`Action`'s synthesized
`Encodable` and the config writer (until slice 2.5)": the core reads and
writes config.json since this slice and `Action` is a plain value. The
on-disk format, every default and every tolerance rule of the config
sections of this document (v1.4, v2.4 B and C, v2.5, v2.7 B) are unchanged.
v2.12 B (plain functions and objects, no callbacks) applies as written.
For #157 it supersedes v1.6's "`TranscriptEntry` gains `Codable`" and
`fileURL(forProjectDir:) -> URL`: the core writes and reads each line and
names each project's file, `TranscriptEntry` is a plain value with an
`init(id:kind:text:date:)` for an entry read back, and `fileURL` returns
`URL?`. The transcripts folder, the file names and the line format of v1.6
are unchanged, except that a line's members now come in a fixed order
(HK-416).
For #158 the `HookInstaller` API of v1.4, v1.10 and v2.2 keeps its shape:
`hookCommand()` and `hookScriptBody(port:token:)` now return an optional
(nil only when the core fails), `hookEvents` is a computed property, and
`settingsBytes(fromCoreJSON:path:)` is new. What install and uninstall do
to `~/.claude/settings.json` (since v2.71, the chosen Claude Code settings
folder's file), the hook script and the install state are
unchanged, apart from the recorded differences of D (HK-417).
For #159 the `RemoteControlService` API of v1.4 keeps its shape
(`refreshStatus`, `sendText`, `sendKey`, `cmuxWorkspaces` of
`CmuxWorkspace` rows with `ref`, `title` and `selected`; `CommandResult`
stays the process runner's type). Its private text helpers
(`flattenLineBreaks(in:)`, `escapeSafeSegments(_:)`, `parseWorkspaces(_:)`,
`stripStatusGlyph(_:)`, `condense(_:maxChars:)`,
`failureMessage(action:result:)`) are deleted for the `CoreBridge`
wrappers of B, and the injector's own rules become internal so they can be
tested: `Route`, `route(for:)`, `trimmedOrNil(_:)`,
`autoTargetWorkspace(in:)` and `targetArguments(workspace:surface:)`. What
reaches the target and every message are unchanged, apart from what a
failed core call does (B).
For #160 it supersedes the TTSService contract's `speechText(fromMarkdown:
maxChars:)` with its rules, v1.2 A's `dominantLanguageCode(of:)`, its
localized phrases and step 1 of its resolution order, v1.12's
`SummaryService.prompt(for:)` with its rejection rule, the
`summaryMinimumReplyLength` and `TTSService.spokenReply` of v1.12's
AppState behavior, and the `TTSService.speechText` call in the first
behavior spec's `turnCompleted`: these and
`TTSService.spokenReply(fromMarkdown:maxChars:)` are deleted for the
`CoreBridge` wrappers of B, as are the internal
`TTSService.voiceLanguage(for:language:)`,
`SummaryService.usableSummary(_:for:)` and
`AppState.wantsSummary(of:speakSummaries:)` that the ticket's first commit
extracted so the tables could play them. `TTSService.speak(_:voiceID:rate:
language:)`, `rankedVoices`, `isExcludedVoiceIdentifier`,
`availableVoices` and SummaryService's `arguments(model:)`, `summarize`
and `cancel` keep their shape. What a reply sounds like, when it is
summarized and which voice reads it are unchanged, apart from the accepted
language differences of D (HK-420 to HK-425) and what a failed core call
does (B).

The core gains `config` (`AppConfig`, `load_config`, `encode_config`,
`seed_project_bookkeeping`, the defaults and the fixed vocabularies) and,
beside the slice 2.3 reader that moved from `harness::json` to a neutral
`json` module, `json::decoder` (config.json read as Swift's `JSONDecoder`
reads it) and `json::encoder` (written as `JSONEncoder` writes it).
With #157 it gains `transcript` (`TranscriptEntry`, `TranscriptKind`,
which the session machine now shares, `entry_line`, `decode_line`,
`load_tail`, `file_name` and the two limits), a private `sha256`, the text
helpers `lowercase_scalars` and `is_letter_or_number`, and the compact
writer `json::encoder::to_swift_compact`.
With #158 it gains `hooks` (`HOOK_EVENTS`, `hook_command`,
`hook_script_body`, `is_installed`, `install_state`, `install_edit`,
`uninstall_edit`, `InstallState`, `SettingsEdit`, `SettingsRefusal`); the
slice 2.3 reader's numbers keep their literal beside their value
(`json::JsonNumber`), `json::write_verbatim` writes a value back for
Foundation to read, and `text::replace_unless_extended` is Foundation's
`replacingOccurrences` for one character.
With #159 it gains `text_safety` (`flatten_line_breaks`,
`escape_safe_segments` with `MAX_SEND_SPLITS`, `parse_workspaces` into
`CmuxWorkspace` rows, `strip_status_glyph`, `condense` with an `i64` limit,
and `failure_message` for a `CommandResult`), and `text` gains
`trim_whitespaces` (Foundation's narrower `whitespaces` set),
`ends_with_clusters` (`hasSuffix`) and `split_once_on_space` (`split`
with one split). The slice 2.3 `text::condense` is the cut for limits of 0
or more.
With #160 it gains `speech` (`spoken_reply` with its `SpokenReply`,
`speech_text`, `dominant_language` and `cjk_script_language` with their
gates `MINIMUM_LETTERS`, `CJK_SHARE` and `CONFIDENCE_GATE`,
`voice_language`, the phrases and `SENTENCE_ENDERS`, and the summary rules
`wants_summary`, `usable_summary`, `summary_prompt` and
`SUMMARY_MINIMUM_REPLY_LENGTH`), whose private `markdown` module holds one
hand-written pass per NSRegularExpression the app ran and private
`evidence` module the alphabets and function-word lists a Latin- or
Cyrillic-script answer is checked against (HK-425), and the core's
first dependency beyond serde and unicode-segmentation: whatlang
`=0.18.0`, a pure-Rust trigram language detector (MIT, with no threads
and no I/O; its dependencies are permissive, `rust/deny.toml` admits
them, and `rust/THIRD-PARTY-LICENSES.md` lists them).

## A. Bridge surface

Generated by uniffi into module `PowerUpCore` from
`rust/powerup-core-ffi/src/config.rs`, with v2.12's conventions (a `Core`
prefix, uniffi's spelling, every call `throws CoreBridgeError`).

| Generated Swift | Shape |
| --- | --- |
| `struct CoreAppConfig` | the 35 settings of `AppConfig`, same order, uniffi's spelling (`lastSessionId`, `ttsVoiceId`, `localeId`, `audioInputUid`, `audioOutputUid`, `controllerDeviceId`, `remoteAppBundleId`, `sessionIdsByProject`); `ttsRate: Float`, `maxSpokenChars: Int64`, `listenerPort: Int64`, `deviceMappings: [String: [String: CoreAction]]` |
| `enum CoreConfigLoad` | `loaded(config: CoreAppConfig, backupBeforeSave: Bool)`, `corrupt` |
| `struct CoreConfigVocabulary` | `harnessKinds, acpAgents, controlModes, remoteTargetKinds: [String]`, in Settings order |

Functions: `defaultConfig() -> CoreAppConfig`, `loadConfig(bytes: Data) ->
CoreConfigLoad`, `encodeConfig(config:) -> Data` (UTF-8, no trailing
newline), `seedProjectBookkeeping(config:) -> CoreAppConfig`,
`configVocabulary() -> CoreConfigVocabulary`. The mapping-only export of
slice 2.2, `loadDeviceMappings(configJson:)` and `CoreMappingLoad`, is
deleted: the mapping subtree now crosses inside the whole config
(`mapping::load_device_mappings` stays in the core for
`mapping/config-load.json`).

From `rust/powerup-core-ffi/src/transcript.rs` (#157):

| Generated Swift | Shape |
| --- | --- |
| `enum CoreTranscriptKind` | `user`, `assistant`, `tool`, `system`, `error` (moved here from the session bridge, which uses the same type) |
| `struct CoreTranscriptEntry` | `id: String` (a `uuidString`), `kind: CoreTranscriptKind`, `text: String`, `dateSeconds: Double` (seconds since 1970) |
| `struct CoreTranscriptLoad` | `entries: [CoreTranscriptEntry]` (oldest first), `rewrite: Data?` (the file's new bytes when it outgrew the limit) |
| `struct CoreTranscriptLimits` | `maxStoredEntries: UInt32` (2000), `defaultRestoreCount: UInt32` (200) |

Functions: `transcriptLine(entry:) -> Data` (one line, LF included),
`transcriptLoad(bytes: Data, maxEntries: UInt32) -> CoreTranscriptLoad`,
`transcriptFileName(standardizedPath:) -> String` (`<slug>-<hash>.jsonl`)
and `transcriptLimits() -> CoreTranscriptLimits`.

From `rust/powerup-core-ffi/src/hooks.rs` (#158):

| Generated Swift | Shape |
| --- | --- |
| `enum CoreHookInstallState` | `notInstalled`, `installed`, `outOfDate` |
| `enum CoreSettingsRefusal` | `invalidJson`, `hooksNotAnObject`, `eventNotAnArray(event: String)` |
| `enum CoreSettingsEdit` | `unchanged`, `write(json: Data)` (the whole new file as compact UTF-8 JSON, every number spelled as the file spelled it), `refused(refusal: CoreSettingsRefusal)` |

Functions: `hookEvents() -> [String]`, `hookCommand(scriptPath:) -> String`,
`hookScriptBody(port: Int64, token:) -> String`,
`hooksInstalled(settings: Data?, scriptPath:) -> Bool`,
`hookInstallState(settings: Data?, scriptPath:, scriptOnDisk: Data?,
port: Int64, token:) -> CoreHookInstallState`,
`hookInstallEdit(settings: Data?, scriptPath:) -> CoreSettingsEdit` and
`hookUninstallEdit(settings: Data?, scriptPath:) -> CoreSettingsEdit`. A nil
`settings` or `scriptOnDisk` means there is no such file.

From `rust/powerup-core-ffi/src/text_safety.rs` (#159):

| Generated Swift | Shape |
| --- | --- |
| `struct CoreCmuxWorkspace` | `reference: String` (the `ref`: `workspace:N` or a bare UUID; `ref` is a Rust keyword), `title: String` (without its activity glyph), `selected: Bool` |
| `struct CoreCommandResult` | `status: Int64`, `standardOutput: String`, `standardError: String`, `timedOut: Bool`, `spawnFailed: Bool` |

Functions: `flattenLineBreaks(text:) -> String`,
`escapeSafeSegments(text:) -> [String]` (empty text: no segment),
`parseWorkspaces(output:) -> [CoreCmuxWorkspace]`,
`stripStatusGlyph(title:) -> String`,
`condense(text:maxChars: Int64) -> String` and
`failureMessage(action:result: CoreCommandResult) -> String`. They take and
return strings and values only: none runs cmux or posts a keystroke.

From `rust/powerup-core-ffi/src/speech.rs` (#160):

| Generated Swift | Shape |
| --- | --- |
| `struct CoreSpokenReply` | `text: String` (empty when nothing speakable is left), `language: String` (the lowercased primary subtag the phrases were chosen for, `"en"` when undecided) |

Functions: `spokenReply(markdown:maxChars: Int64) -> CoreSpokenReply`,
`speechText(markdown:maxChars: Int64) -> String`,
`dominantLanguage(text:) -> String?` (nil: undecided),
`voiceLanguage(text:language: String?) -> String`,
`wantsSummary(reply:speakSummaries: Bool) -> Bool`,
`usableSummary(summary: String?, reply:) -> String?` (a nil summary: the
summarizer gave none) and `summaryPrompt(reply:) -> String`. A `maxChars`
of 0 or less never cuts. They take and return strings and decisions only:
none picks a voice, speaks or runs the summarizer.

## B. Swift wrappers and the failure policy

`Sources/PowerUp/CoreBridgeConfig.swift` extends `enum CoreBridge` and
speaks the app's `AppConfig`, converting field by field (`Int(clamping:)`
for the two Int64s):

```swift
enum ConfigLoad: Equatable { case loaded(AppConfig, backupBeforeSave: Bool), corrupt }
struct ConfigVocabulary: Equatable { let harnessKinds, acpAgents, controlModes, remoteTargetKinds: [String] }
static func defaultConfig() -> AppConfig?
static func loadConfig(_ data: Data) -> ConfigLoad?
static func encodeConfig(_ config: AppConfig) -> Data?
static func seedProjectBookkeeping(_ config: AppConfig) -> AppConfig?
static func configVocabulary() -> ConfigVocabulary?
```

`AppConfig` keeps its stored properties, memberwise initializer, the
`mapping` view and its helpers, but is no longer `Codable`. New:
`AppConfig.decoded(from: Data) throws -> AppConfig` (the core's reading;
throws `ConfigFileError.corrupt` or `.coreUnavailable`), and
`ConfigStore.encode(_:) throws -> Data` now returns the core's bytes.
`AppConfig.defaultConfig()` and the four vocabulary lists
(`harnessKindOptions`, `acpAgentOptions`, `controlModeOptions`,
`remoteTargetKinds`) come from the core.

**Failure policy.** A bridge error is a core bug (the core never fails on
these inputs) and is logged under category `core`. A failed `defaultConfig`
or `configVocabulary` falls back to `AppConfig.coreUnavailableDefaults` and
literal lists, which `AppConfigTests.testCoreUnavailableDefaultsMatchTheCore`
pins equal to the core's. A failed `loadConfig` is never taken for a corrupt
file: ConfigStore keeps the file, copies it once to config.pre-profiles.json
and runs on the defaults. A failed `encodeConfig` throws, and `save()`
swallows it as it swallows every write failure, so nothing is written. A
failed `seedProjectBookkeeping` leaves the config as it is.

`Sources/PowerUp/CoreBridgeTranscript.swift` (#157) speaks the app's
`TranscriptEntry` (`id.uuidString` and `date.timeIntervalSince1970` one
way, `UUID(uuidString:)` and `Date(timeIntervalSince1970:)` the other):

```swift
struct TranscriptLoad: Equatable { let entries: [TranscriptEntry]; let rewrite: Data? }
static func transcriptLine(_ entry: TranscriptEntry) -> Data?
static func transcriptLoad(_ data: Data, maxEntries: Int) -> TranscriptLoad?
static func transcriptFileName(standardizedPath: String) -> String?
static var transcriptLimits: (maxStored: Int, restoreCount: Int)
```

Failure policy for the transcript: persistence is best-effort (HK-178), so
a failed call persists or restores nothing and never fails the session. No
line means nothing is appended; no file name means `fileURL` is nil and the
store neither appends nor loads; no load means an empty restore, and the
file is never rewritten. A failed `transcriptLimits` falls back to 2000 and
200, which `TranscriptStoreTests.testLimitsAreTheCores` pins equal to the
core's.

`Sources/PowerUp/CoreBridgeHooks.swift` (#158) speaks
`HookInstaller.InstallState` and two value types of its own:

```swift
enum SettingsRefusal: Equatable { case invalidJSON, hooksNotAnObject, eventNotAnArray(String) }
enum SettingsEdit: Equatable { case unchanged, write(Data), refused(SettingsRefusal) }
static var hookEvents: [String]
static func hookCommand(scriptPath: String) -> String?
static func hookScriptBody(port: Int, token: String) -> String?
static func hooksInstalled(settings: Data?, scriptPath: String) -> Bool
static func hookInstallState(settings: Data?, scriptPath: String, scriptOnDisk: Data?,
                             port: Int, token: String) -> HookInstaller.InstallState
static func hookInstallEdit(settings: Data?, scriptPath: String) -> SettingsEdit?
static func hookUninstallEdit(settings: Data?, scriptPath: String) -> SettingsEdit?
```

`HookInstaller` passes `hookScriptURL().path` as the script path, reads the
settings (nil for no file; a read failure still throws `fileError`) and
the script, and carries out the edit: `.unchanged` writes nothing and takes
no backup, `.write` goes through `settingsBytes(fromCoreJSON:path:)` (the
formatting half of the writer, no I/O) and the numbered backup and atomic
write, and each refusal throws the error text the installer always threw.

Failure policy for the hooks: a failed call never touches a file the
person owns. No edit throws "couldn't rewrite … safely" and leaves
settings.json alone; no script body throws `fileError` before anything is
written, so an empty script is never installed; a failed state reads as
`notInstalled` and a failed `hooksInstalled` as false, so Settings offers
an install; a failed `hookEvents` is empty and a failed `hookCommand` nil
(only tests read them: the app registers through the edits).

`Sources/PowerUp/CoreBridgeTextSafety.swift` (#159) speaks the service's
`CmuxWorkspace` and `RemoteControlService.CommandResult` (`Int64(status)`
one way, `reference` as `ref` the other):

```swift
static func flattenLineBreaks(_ text: String) -> String?
static func escapeSafeSegments(_ text: String) -> [String]?
static func parseWorkspaces(_ output: String) -> [CmuxWorkspace]?
static func stripStatusGlyph(_ title: String) -> String?
static func condense(_ text: String, maxChars: Int) -> String?
static func failureMessage(action: String, result: RemoteControlService.CommandResult) -> String
```

`sendText` flattens the text before any route, the injector seam included;
the cmux route asks for the segments before it resolves the target and
sends one `cmux send -- <segment>` per segment; `refreshStatus` and the
send-time target choice read `list-workspaces` through `parseWorkspaces`;
every failed cmux command is reported through `failureMessage`.
`parseWorkspaces` already strips the glyph and `failureMessage` already
condenses, so only the tests call those two wrappers directly.
`flattenLineBreaks` runs on the main actor, inside `sendText`; the other
calls run on the service's background queue; `CoreBridge` is safe from
either.

Failure policy for remote text: a failed call never lets raw text through,
since a line break typed into a terminal is Enter. No flattened text or no
segments means nothing is typed or sent, on any route, and the completion
reads "PowerUp couldn't make that text safe to type, so it didn't send
anything. Try again." (`textNotPreparedMessage`). A workspace list the
core could not read is never taken for "no workspaces" and nothing in it
is chosen as the target: at send time the send stops with "PowerUp
couldn't read cmux's workspace list — pick a workspace in Settings →
Remote.", and the status refresh shows no workspaces. A failed
`failureMessage` reads "<action> failed.", so the failure is still
reported; a failed `stripStatusGlyph` or `condense` is nil.

`Sources/PowerUp/CoreBridgeSpeech.swift` (#160) speaks the services' own
shapes (a tuple for the spoken reply, `Int` limits):

```swift
static func spokenReply(fromMarkdown markdown: String, maxChars: Int) -> (text: String, language: String)?
static func speechText(fromMarkdown markdown: String, maxChars: Int) -> String?
static func dominantLanguage(of text: String) -> String?
static func voiceLanguage(for text: String, language: String?) -> String
static func wantsSummary(of reply: String, speakSummaries: Bool) -> Bool
static func usableSummary(_ summary: String?, for reply: String) -> String?
static func summaryPrompt(for reply: String) -> String?
```

AppState's `speakReply` asks `wantsSummary` whether a completed reply goes
to the summarizer, and speaks the full reply (`speakFullReply`), the
summary (with a `maxChars` of 0) and Replay (`speakLastReply`) through
`spokenReply`, handing its language to `TTSService.speak`; announcements
keep passing `"en"`. `TTSService.resolveVoice` takes its language from
`voiceLanguage` and keeps everything after it. SummaryService's detached
task writes the stdin through `summaryPrompt`, runs the process and checks
the answer with `usableSummary`. `speechText` and `dominantLanguage` serve
the tests and the fixture runner. The reply rules run on the main actor,
the prompt and the check on the detached task; `CoreBridge` is safe from
either.

Failure policy for speech: a failed call never speaks raw markdown or
fenced code. A spoken reply the core could not make, for the full reply or
Replay, speaks "Sorry, I couldn't read that reply aloud." in English
(`AppState.unreadableReplyPhrase`, private) instead; a reply that is only
markup still speaks nothing, and its Replay still buzzes. A summary whose
spoken text fails falls back to the full reply, like an empty one; a
failed `summaryPrompt` runs no process and the completion comes with nil;
a failed `usableSummary` is nil and a failed `wantsSummary` false, so the
full reply is spoken (with no model call for the latter); a failed
`dominantLanguage` reads as undecided (English); a failed `voiceLanguage`
is the caller's language, else `"en"`. No test can make the core fail, so
these paths are pinned by their doc comments.

## C. What moved and what stayed

Moved into `powerup-core`, unchanged in behaviour: the schema and its
defaults (the 0.5 speech rate as a literal, so the core never links
AVFoundation; HK-159), every key's tolerance (HK-155 to HK-158, HK-018), the
corrupt-file decision (HK-160), the pre-profiles backup decision (HK-014,
now returned with the whole config), the exact save bytes (HK-162) and the
pre-multi-project migration (HK-164), which AppState applies once at
launch and writes only when it changes something.

Stayed in Swift: the file, its path and the `ConfigStore(fileURL:)` test
seam (HK-163), reading the bytes, the 0.5 s debounce and the atomic write
with failures swallowed (HK-161), moving a corrupt file to
config.json.bak, the once-only copy to config.pre-profiles.json, and
minting the listener token (HK-168). `JSONValue` moved to the test target,
its only user.

Transcript (#157). Moved, unchanged in behaviour: how a line is written and
read (HK-175), how a file loads, compacts past 2000 entries and returns the
newest 200 (HK-176), and the file name: slug and SHA-256 prefix (HK-174).
Stayed in Swift: the transcripts folder and the support-directory seam
(HK-179), standardizing the project path with `URL.standardizedFileURL`
(which on macOS also decomposes accents, voiced kana and Hangul; the core
hashes the bytes it is given), the append handle, the atomic rewrite with
the core's bytes, swallowing every I/O failure (HK-178), and AppState's
800-entry window with the restore marker that is never persisted (HK-177).

Hooks (#158). Moved, unchanged in behaviour: the five events and their
order (HK-180), the quoted command (HK-181), the legacy upgrade
(HK-182), what counts as ours (HK-183), the script's text, the token's
escaping and the port clamp (HK-184 to HK-186), the install state
(HK-187 to HK-189), the merge with its skip-write, pass-through and
refusals (HK-190 to HK-192) and the uninstall with its pruning (HK-195).
Stayed in Swift: the settings path and the support directory with their
test seams (HK-196), reading both files, the numbered backup (HK-193),
the settings writer (HK-194, HK-417: Foundation's `JSONSerialization`
with sorted keys, whose collation and number spelling the core would need
ICU to reproduce; it formats the core's JSON, whose number literals are
the person's, so the bytes are the ones it wrote before), and the atomic
0755 script write (HK-197). Ticket #158 asks that an install missing an
event report not installed; today such an install reads `outOfDate`,
which is what Settings turns into its reinstall prompt, and behaviour must
not change, so the core keeps `outOfDate` and the tables prove that a
missing event never reads `installed` (without Stop, `notInstalled`;
HK-188).

Remote text (#159). Moved, unchanged in behaviour: flattening every line
break before any delivery route (HK-198), the escape-safe `cmux send`
segments with their cap of 12 splits, which always join to the flattened
text (HK-199 to HK-201, HK-419), parsing `cmux list-workspaces` with its
selection markers and ref check (HK-202, HK-203; the legacy-notice guard of
HK-299 moved with the parser), stripping a title's activity glyph
(HK-205), condensing cmux output (HK-206, the cmux part of HK-173) and the
failure message (HK-207). Stayed in Swift, the injector: the route for a
target kind with its cmux fallback and the bundle id (HK-208, HK-209), the
target choice and its `--workspace`/`--surface` arguments, which run
`list-workspaces` (HK-204), running cmux (the `--` separator, the pauses,
CMUX_QUIET, the socket password, binary resolution, the pipes and
deadlines; HK-296 to HK-306), the exactly-once completion and the injector
seam (HK-307, HK-308), and Accessibility typing (HK-309 to HK-314). Each
OS has its own injector (CONTEXT.md), so these stay with the platform;
HK-204, HK-208 and HK-209 had no test and `RemoteRoutingTests` now pins
them. The one change in order: the cmux route asks for the segments before
it lists the workspaces, so no `list-workspaces` runs for text that would
not be sent; segmentation being pure, a working core sends exactly as
before.

Speech (#160). Moved, unchanged in behaviour: the code placeholder before
the language decision (HK-214), the decision made once with only Chinese
getting localized phrases (HK-211), the fixed stripping order (HK-215),
the cut at the last sentence ender with its localized note (HK-216, the
speech part of HK-173), the language decision's gates (HK-212, HK-213,
with whatlang in place of NLLanguageRecognizer, CJK decided by its script
alone and the accepted differences of D), the caller's language winning
over detection (HK-210), and the summary rules: the 350-Character
threshold, the prompt and which answer is spoken (HK-169, HK-170,
HK-172). Stayed in Swift: voice
resolution and ranking with the explicit voice, the exclusions and the
fallback chain (HK-336, HK-337), the simplified or traditional Chinese
region, which a recognizer constrained to the two scripts picks within the
best quality tier (HK-335: it chooses a voice, not a language, so
`TTSService` keeps it and `import NaturalLanguage`), the voice list
(HK-338), the synthesizer, the routed render and audio routing (HK-329 to
HK-334, HK-340), the recorder (HK-339), the summarizer process with its
arguments, timeout and latest-wins (HK-280 to HK-285), and in AppState the
English announcements (HK-210), the generation counter that drops a
summary arriving after its moment, the "Summary: …" entry and the
fallbacks to the full reply (HK-169, HK-171). The engines and voices are
each OS's own (ADR 0011); the text rules are shared, so every OS reads a
reply the same and routes it to the same language.

## D. Recorded rules

- config.json is read as `JSONDecoder` reads it, not as `JSONSerialization`
  (HK-412). A scan of the structure can fail the whole file (encoding,
  whitespace, nesting past 512 containers, a stray token, a non-object
  root, a root key that does not convert); a value is converted only when a
  field reads it, so a bad number or string costs that one field its
  default. A nested object's keys convert only when a field reads that
  object, so a bad key inside an unknown key's value is ignored while one
  inside `sessionIDsByProject` fails that field. Found by the differential
  below; the plan had assumed every key converted at scan time.
- Numbers convert as measured (HK-413): an Int through its double below
  2^53 (so `1e-400` reads as 0) and through Decimal from 2^53 to 2^63 (cut
  toward zero); a Float rounded once from the decimal; Foundation's
  true-zero check reads four bytes at a time, so `0.0e5` is zero but `0e5`
  fails its field. A literal of more than 38 significant digits above 2^53
  is cut where Decimal's own rounding was not measured.
- The save is `JSONEncoder` with `[.prettyPrinted, .sortedKeys]`, byte for
  byte (HK-414): keys in Unicode scalar order, `"key" : value`, empty
  containers around a blank line, `\/`, Float in Swift's shortest digits
  and layout. `config/round-trip.json` compares every case byte for byte,
  the first being a config.json the macOS app wrote.
- Canonically equivalent keys (`/é` precomposed and decomposed) are kept
  apart; Swift's dictionaries merged them (HK-415).
- Before the Swift path was deleted, a scratch differential compared it
  with the core on 40,000 generated config.json files (four seeds: wrong
  types, lazily invalid tokens, duplicates, trailing commas, BOM and
  UTF-16/32, deep mapping payloads, structural damage): saved bytes,
  corrupt or not, and the backup decision. After the nested-key fix it
  found no disagreement.
- Transcript lines (#157, HK-416, HK-175): the core writes a line's
  members as id, kind, text, date. Swift's `JSONEncoder` without
  `.sortedKeys` wrote them in a hash order that changed from launch to
  launch, so no line was ever byte-stable, and lines read by key: every
  line an older build wrote loads
  (`TranscriptStoreTests.testPersistedLinesFromBeforeTheSwapLoad`). A line reads through the same
  `json::decoder` as config.json; the id reads as `UUID(uuidString:)` reads
  it, as a C string, so an id followed by a NUL and anything reads as that
  id. A compaction writes each kept date as a `Date` holds it, through the
  2001 reference date and back (0.1 becomes 0.10000002384185791), as
  Swift's rewrite of its `Date` values did.
- The file name (HK-174) follows Swift's `String` and `URL`: lowercasing
  scalar by scalar (no final sigma), `Character.isLetter`/`isNumber` on
  the first scalar (macOS also calls 35 scalars of Apple's private-use area
  letters), each step re-reading the clusters, the cut at 40 Characters,
  and one leading U+FEFF dropped as `URL.lastPathComponent` drops it.
- Of two equally short spellings of a Float or Double, Swift's
  `description` writes the one ending in an even digit, where Rust's
  formatter rounds the tie up (HK-414). `json::encoder` breaks ties to even
  since #157, which also corrects config.json's writer of #156 for a value
  such as a `ttsRate` of 62117.3125.
- Before the Swift transcript code was deleted, a scratch differential
  compared it with the core over six seeds: every Unicode scalar as a
  folder name, 60,000 generated folder names, 60,000 generated lines,
  12,000 written entries, 360 loaded files (compactions included) and some
  700,000 dates and rates chosen to land on rounding ties. It found the
  NUL-terminated id, the dropped U+FEFF, the private-use letters and the
  float ties; after the fixes, no disagreement.
- The hooks merge (#158, HK-417): settings.json is read with the slice 2.3
  `JSONSerialization` reader, and the edit comes back as compact JSON that
  keeps every number's literal, writes only the first of two equal keys
  (an edit never uncovers a later duplicate it removed) and doubles a
  leading U+FEFF, because Foundation drops one when it reads the text
  back. Recorded differences: a UTF-16 or UTF-32 settings.json is refused
  as invalid JSON where Foundation read it (Claude Code reads UTF-8 only;
  `hooks/install.json` "a UTF-16 file is refused", synthetic); a number
  Foundation cannot read (more than 17 digits with an exponent Decimal
  cannot hold) no longer fails the whole file in the core, so such a file
  can read as installed or need no change, while any write still goes
  through Foundation, which refuses it as invalid JSON as before; and
  canonically equivalent keys spelled differently are both kept, where
  Swift's dictionary merged them.
- The command and the script are compared byte for byte (HK-418), where
  Swift compared Strings by canonical equivalence; the app's own path and
  token never tell the two apart.
- Foundation's `replacingOccurrences` skips a single quote only when a
  Grapheme_Cluster_Break=Extend scalar follows it; a spacing mark or ZWJ
  after it, or a prepended scalar before it, does not stop the match,
  though each joins the quote's Character (measured against every scalar;
  HK-181). The token is escaped per Character as Swift walked it, so a
  joined backslash, dollar or backtick stays as it is, and U+1FEF counts as
  a backtick (HK-185).
- Before the Swift installer code was deleted, a scratch differential
  compared it, copied pure, with the core and the new writer over 90,000
  generated settings files (nine seeds) for install, uninstall,
  isInstalled and the state against random ports, tokens and scripts, and
  over 60,000 random paths and tokens for the command and the script. It
  found the quote rule above, which the core first had as a cluster rule;
  after the fix only the three recorded classes remained, each counted.
- Remote text follows Swift's `String` as the macOS app used it (#159):
  flattening works on scalars, so a break that a combining mark follows is
  flattened too; everything else works on Characters, and the trims are
  Foundation's `whitespacesAndNewlines` for a list line and `whitespaces`
  after a marker or a glyph. Segmentation compares whole Characters: a
  backslash-n whose n a combining mark extends, or whose backslash a
  prepended scalar (U+0600) joins, is not split, though its bytes still
  hold backslash-n, which cmux may read as Enter (not verified live). Kept
  for parity, so every implementation agrees (HK-419).
- `cmux list-workspaces` lines are split on the LF Character only, so CRLF
  output, which cmux on macOS never prints, is one row; any text after
  `workspace:` is a ref, and a bare UUID is read as `UUID(uuidString:)`
  reads it: the canonical 8-4-4-4-12 hex form, as a C string, so a valid
  UUID that a NUL follows is accepted (measured on macOS 27.2; HK-203). The
  activity glyphs are Braille and Dingbats less the 15 Dingbats with
  Emoji_Presentation, a table measured with `Unicode.Scalar.Properties` on
  macOS 27.2 (HK-205). A negative `condense` limit always cuts, to the
  first Character and `…` (only `…` for empty text), as Swift's `Int` did;
  the app passes 160 and 200.
- Before the Swift helpers were deleted, `Tests/Fixtures/text-safety/`
  gained the 48 Swift behaviours no case pinned, each captured from the
  Swift code (196 cases in the six tables). A scratch differential then
  compared the Swift functions, copied pure, with the core over 300,000
  generated inputs in five seeds and found no difference.
- Speech text follows NSRegularExpression (ICU) as the app used it (#160,
  HK-215): `\s` is the White_Space property, line breaks included, so a
  heading or quote marker swallows the blank lines after it; `(?m)^`
  matches at the start and after U+000A to U+000D, U+0085, U+2028 and
  U+2029, but not between a CR and its LF (measured with
  NSRegularExpression on macOS 27.2), and is looked up in the text each
  pass was given; no regex crate matches those line starts, so each
  pattern is a hand-written pass. Star bullets pair as italic markers
  before the bullet rule runs (`* a\n* b\n* c` reads "a b c"), as in
  Swift. The placeholder becomes the phrase wherever a U+FFFC stands, the
  input's own ones too, except one a combining scalar extends
  (`replacingOccurrences`; HK-214); U+200B survives the whitespace
  collapse but not the final trim; the cut counts Characters and compares
  each ender as a whole Character, so an ender a combining mark extends
  is no ender (HK-216, HK-173).
- The language decision keeps Swift's gates (HK-212, HK-213): empty text
  is undecided; CJK script decides from a 20% share of the Alphabetic
  scalars (any kana ja, else any hangul ko, else zh, with the ranges of
  `language.json`); else a statistical answer needs 25 Alphabetic scalars
  and a check on how sure it is, and undecided reads as English. Swift
  trusted the recognizer's zh, ja or ko before the script rule; whatlang's
  zh, ja or ko is no statistical answer but a count of scripts, which takes
  the whole Halfwidth and Fullwidth Forms block (U+FF00..U+FFEF) for hangul
  (so "完成！！！" and "はい！！！" came out Korean) and weighs kana against
  Han by a 5% share of its own, so the core decides CJK by the script rule
  alone, and a zh, ja or ko the script does not back is undecided (HK-423).
  The fence placeholder is a space to whatlang, which reads every scalar
  outside ASCII punctuation and digits as part of a word, so a code block
  adds nothing to the reply around it (HK-214). The statistical answer is
  whatlang's, restricted to the 47 languages it shares with
  NLLanguageRecognizer (listed from the recognizer's hypotheses for every
  script on macOS 27.2), so the core never names a language the app could
  not have chosen (HK-422).
- Swift's check was a confidence above 0.7. whatlang's confidence is its
  margin over the runner-up, not a probability, and it grows with the
  length of text at the same lean (HK-424); on the short, terse prose
  replies are made of it is confidently wrong (English code-review prose
  French at 0.93 and Portuguese at 0.87, a Czech sentence Portuguese,
  Swahili Indonesian) and unsure of right answers (Russian at 0.13), so in
  a Latin or Cyrillic script no gate on it works. There the core checks
  the answer against the text instead (HK-425): every letter of the
  answer's script must be one its alphabet writes (ř is no Portuguese
  letter, і and ў no Russian ones; ASCII fits every Latin alphabet), and
  the text must hold more of the answer's commonest function words than
  of any other listed language's whose alphabet the letters fit, and than
  of English's whatever the letters. Words are runs of Alphabetic scalars,
  lowercased, a capital İ to i alone (Unicode lowers it to i and a
  combining dot above, which would end the word and give English an "i"
  in every Turkish sentence opening with İ). Identifiers, acronyms and
  labels are no words: a token runs on through letters, digits and a
  `-`, `_`, `.` or `/` between two of them, and one holding a digit or a
  joiner (M1, de-serialization, i.e., is_empty), one of two or more
  letters none of them lowercase (OS, CI) and a single capital a dot
  follows (the D. of "section D.") is skipped; read as words, they gave
  Portuguese, Italian, French or Catalan the only function word in a
  terse English status line. Each of the 24 listed Latin-
  and Cyrillic-script languages has an alphabet and a list, and the check
  takes no confidence. An answer in any other script (Arabic, Devanagari,
  Greek, Hebrew, Thai, …) keeps a confidence gate, above 0.59 on
  whatlang's scale (HK-421). The value was first tuned on Latin-script
  sentences, when the gate still held them; the agreement corpus measures
  it in the scripts it holds now, eleven of their languages: whatlang's
  right answers there are mostly 1.00 and decide from 0.62, short Hindi
  and Arabic replies around an identifier (0.48 to 0.57) and one Marathi
  sentence (0.29) fall under it, and the neighbour whatlang names for a
  language the core does not answer (Persian, Nepali, Central Kurdish,
  Pashto) stays under it, at 0.37 or less.
- Accepted differences, each a case of
  `Tests/Fixtures/speech/language-agreement.json` with `expected.core`
  (364 sentences, 85 of them differences), and of three kinds, which both
  runners enforce: the core undecided; CJK decided by its script where the
  recognizer named another CJK language; and the language a sentence is
  written in, the one its case is named after, where the recognizer named
  another or was undecided. So on the corpus, outside CJK, the core names
  a language the app did not only when it is the sentence's own. That is
  a measurement, here and in the differentials below, not a guarantee: no
  rule keeps the evidence from backing a wrong answer on some other text.
  The corpus holds at least four sentences of every listed Latin- and
  Cyrillic-script language and of eleven languages the confidence gate
  decides (ar, ur, hi, mr, he, el, th, ka, hy, bn, ta), terse English
  code-review prose, English quoting accented loanwords (crème brûlée,
  résumé) and terse English status lines whose acronyms, joined tokens,
  digits and labels are no words (OS, CI, de-serialization, i.e., D1,
  D.) among the English ones, Turkish opening with a capital İ, and
  German, French and Swedish naming Café, Hauptstraße and Müller.
  Han-only text with no kana is zh in the core, where the recognizer knew
  Japanese words written in kanji (東京駅, 日本語, 新幹線 and
  合計：１，２３４，５６７円 read ja in the app; 大丈夫 agrees; HK-420); a
  Japanese reply holds kana, and any kana decides ja in the core, however
  much Han is around it (株式会社日本経済新聞社代表取締役社長の挨拶 agrees,
  where whatlang alone said Chinese). The script rule also decides where
  the recognizer read the words around a quoted script (HK-423): Chinese
  or Korean quoting a katakana word (「ログイン」) is ja in the core and was
  zh or ko in the app, Korean with Han (大韓民國 헌법 제１조) is ko and was
  zh, and Korean with full-width exclamation marks is ko and was ja. Text
  whose only CJK-looking scalars are full-width forms is undecided in the
  core where the recognizer said ja (（１２／１２）, ｶﾀｶﾅ), and so is
  full-width English, which whatlang counts as hangul (HK-423). 73
  sentences are undecided in the core (HK-421, HK-422, HK-423, HK-425):
  26 the app read as English anyway, and 47 it read in another language,
  among them German (the repeated 'Bitte prüfe…' too, which a confidence
  gate alone read as French, HK-424), Dutch, Czech, Slovak, Croatian,
  Swedish, Danish and Norwegian (which share most function words),
  Russian, Bulgarian and Ukrainian, where whatlang's answer was another
  language or the function words did not settle it (Bulgarian's т.е. is
  an abbreviation, no word), German, French and Swedish naming Café,
  Hauptstraße or Müller, where one letter the answer's alphabet does not
  write vetoes it however long the reply (the veto that keeps whatlang's
  Portuguese from a Czech reply whose one telling letter is ř), and
  short Hindi, Arabic and Marathi under the confidence gate. Five languages only the recognizer names (Icelandic, Kazakh, Lao,
  Tibetan, Cherokee) and languages the core does not answer that the
  recognizer read as Arabic, Hindi or Urdu (Persian, Nepali, Central
  Kurdish, Pashto, whose neighbour in whatlang stays under the gate) are
  undecided in the core;
  so are some sentences in unlisted languages the recognizer named a
  Latin- or Cyrillic-script neighbour for (Slovene, Belarusian, Swahili,
  Galician, Estonian, Serbian), where others agree; and Amharic, which
  only whatlang names, is undecided in both (HK-422). Two
  Russian sentences read as Russian in the core where the recognizer said
  Kazakh, or was undecided (HK-425).
- The summary rules count Characters (HK-169, HK-170, HK-173): a reply is
  summarized from 350 Characters, untrimmed; an answer is spoken when,
  trimmed of `whitespacesAndNewlines`, it is not empty and shorter than
  max(200, reply Characters / 2, rounding down), the reply counted
  untrimmed; the prompt is fixed English text with the reply appended as
  it is (`summary-prompt.json` pins it whole, where the Swift test checked
  four substrings).
- Before the Swift speech code was deleted, `Tests/Fixtures/speech/` was
  captured from it (eight tables), and a scratch differential compared the
  Swift code, copied pure into an optimized binary, with the core: each of
  the 13 markdown passes on 70,000 random markdown inputs (it found the
  CR-LF line-start rule; after the fix no difference), the whole spoken
  text on 120,000 inputs wherever both chose the same zh or other phrases
  (no difference), and a debug build of the core on 80,000 inputs (same
  output, no panic). The language decision was compared on text outside
  the agreement corpus, with the base Swift `dominantLanguageCode` copied
  into a scratch binary (HK-421, HK-425). On English: 4,378 distinct lines
  of DESIGN.md, the docs and the contributor guides, 3,000 replies of one
  to three of their prose lines, 2,159 lines of this repository's commit
  messages and 5,535 lines of its source comments, a confidence gate alone
  named a language the app did not 89 times (French, Catalan, Romanian,
  Portuguese, German, …); with the evidence it names none, and 55 lines
  the app read in another language (mostly code, which the recognizer
  calls Norwegian or Dutch) read in English. On 153 held-out sentences in
  32 languages, written after the evidence was tuned and none of them in
  the corpus then, the core agrees 131 times and is undecided 21 times
  where the app chose a language; it named a language the app did not
  once, Russian the recognizer read as Kazakh (now a corpus case), and on
  3,000 replies built from those sentences, a quarter of them with a code
  block, it agrees 2,836 times, is undecided 136 times and reads that one
  Russian sentence as Russian 28 times. On the 155 coding replies a
  reviewer wrote in other languages, the core agrees 123 times and never
  names a language the app did not, where a confidence gate alone did five
  times (Czech as Portuguese twice, Slovene as Croatian where the app said
  Czech, Belarusian as Russian where it said Kazakh, Swahili as Indonesian
  where it was undecided). Terse English status lines were the exception
  until identifiers, acronyms and labels stopped counting as words: on
  7,000 templated change summaries (a verb and one to four nouns, with
  acronyms, hyphenated and dotted tokens, labels and identifiers with
  digits among them, the register of a short reply or a spoken summary),
  the core named Portuguese, French, Italian, Romanian, Catalan or Dutch
  161 times, 110 where the app read English and 51 where it was
  undecided (OS as Portuguese "os", CI as Italian "ci", de-serialization
  as French "de", D. as Catalan "d"); since, none. Re-run on that
  change, the differentials above name no language they did not before:
  the English corpora none, the 155 coding replies none the app did not,
  the held-out sentences and replies the one Russian sentence, while a
  few dozen English lines move between English and undecided. On 20,000 random strings mixing kana, Han,
  hangul, full-width forms and CJK punctuation the decisions differ 3,924
  times (8,143 while the core trusted whatlang's CJK answer, 5,495 of them
  Japanese read as Korean), and with the full-width comma the only
  full-width form, 3,412 times (3,836): the differences of HK-423 at
  random, where the recognizer weighs words and the core scripts (Chinese
  or Korean holding kana is ja in the core, Chinese holding hangul ko),
  and text holding only CJK punctuation is undecided where the recognizer
  said ja.

## E. Left for the maintainer

Ticket #156's acceptance criterion that a macOS-written configuration loads
unchanged is pinned by the first case of `config/round-trip.json`; a
maintainer's own config.json loading and saving unchanged on a real launch
(`open build/PowerUp.app`) is the manual check, and no agent runs it.

Ticket #157's acceptance criterion that transcripts persisted before the
swap load unchanged is pinned by
`TranscriptStoreTests.testPersistedLinesFromBeforeTheSwapLoad` (lines the
old encoder wrote) and
`transcript/lines.json`; opening a project with a real history from an
earlier build and seeing it restored is the manual check, and no agent
runs it.

Ticket #158's acceptance criteria are met by the tables and suites above:
the installer tests run through the bridge against temporary files and
never touch the real settings file (`HermeticStorageTests`), and a missing
event never reads as installed. Installing and removing the hooks from
Settings on a real machine, and seeing a real Claude Code session read
back, is the manual check; agents may not touch `~/.claude/settings.json`
(CLAUDE.md), so no agent runs it.

Ticket #159's first acceptance criterion, the 1.3 fixtures passing in both
languages, is met: `rust/powerup-core/tests/text_safety.rs` and
`TextSafetyFixtureTests` / `CmuxReportingFixtureTests`, through the
bridge, play all six tables. The second, that dictated multi-line text
injects as one line in remote mode, is the manual check on a real machine
(cmux and a terminal target); agents may not run `cmux send` or
`send-key` against real workspaces (CLAUDE.md), so no agent runs it.

Ticket #160's first acceptance criterion, the speech text fixtures passing
in Rust (and in Swift), is met: `rust/powerup-core/tests/speech.rs` and
`SpeechFixtureTests`, through the bridge, play all eight tables. The
second, that the agreement fixture lists any accepted differences, is met
by `language-agreement.json`'s `expected.core` cases with HK-420 to
HK-425. The third, that a mixed-language reply reads in the expected
voices, is the manual check with the app launched as a bundle and speech
on: a Chinese reply with English identifiers and a fenced code block reads
in a Chinese voice and says 代码已省略 for the code, an English reply quoting
a Chinese character or two stays in an English voice, and a Japanese reply
with kana reads in a Japanese voice. Agents do not play audio (their tests
record speech instead of speaking, AGENTS.md), so no agent runs it. With
#160 every ticket of stage 2.5 has landed.

# v2.15 addendum — the protocol, framing and listener policy move into the Rust core (stage 2.6)

Recorded 2026-10-29 for spec #101 (tickets #161–#163, ADR 0003, ADR 0012,
plan stage 2 step 6): with #163, the stage's last ticket, stage 2.6 is
complete, and no ledger row the slice owns is pending. The protocol of
`docs/protocol.md` (spec v0) is unchanged on the wire: every message, error
code, close code, limit and refusal is what it was, the listener still
binds 127.0.0.1 only, and the port and the token stay configuration
(`listenerPort`, `listenerToken`, minted by ConfigStore, HK-168). The core
is now the protocol's reference implementation, and the spec changes
together with it (HK-217). v2.10's bridge conventions, v2.12 B (objects, no
callbacks) and the executor contract of v2.12 C (HK-400) apply as written.

For #161 the core gains `protocol` (`rust/powerup-core/src/protocol/`):
`message`, every client message as it reads (`parse_client_message`), the
version rule (`PROTOCOL_VERSION`), the error codes and their text
(`ErrorCode`, `ClientMessageFailure` and the listener's three messages),
the protocol name table (`intent_for_protocol_name`) and every server
message as the exact text of its frame (`ServerMessage`, `SessionMessage`,
`encode`); `handshake`, the request head (`header_boundary`, bare LF
tolerated; `RequestHead::parse`), the upgrade decision
(`upgrade_decision`) and `accept_key`; and `framing`, RFC 6455 frames
(`decode_frames`, `encode_frame`, `encode_text`, `encode_close`) with the
close codes in use (`close_code`). SHA-1 is the private `sha1` module,
written by hand in the style of `sha256` with the FIPS 180 vectors and
every padding length, so no crate was added and the licence list is
unchanged. `json::read_any_encoding` gives the HK-393 reader the encoding
detection JSONSerialization applied to a client's frame (HK-430).

For #162 it gains `protocol::listener`, the connection policy: a state
machine (`Listener`) over the bind and abstract connections, numbered by
the machine. Its inputs are the start and stop, what became of the bind,
each accepted socket, each read, each end of stream, close and timer fire,
and the app's broadcasts and welcome answers; its effects are listed in C.
The spec constants are public constants of the module and documented in
`docs/protocol.md` ("Spec constants"). `hook_post` reads a hook post's body.

For #163 RemoteListener keeps only its socket layer and runs on the core
(C, D). This supersedes v1.4's "New file: RemoteListener.swift" behaviour
text as a description of Swift code (the behaviour is unchanged and now the
core's); v1.7's "New files: WebSocketFraming.swift, PowerUpProtocol.swift"
(both deleted) and, in "RemoteListener additions", `HookConnection`,
`ConnectionRegistry` and the `[[String: Any]]`/`[String: Any]` signatures
of `welcomeSnapshot` and `broadcast(_:)` (B); v1.7's safety invariant 3,
which named `IntentMapper.intent(forProtocolName:)`: growing the protocol
vocabulary now means editing the core's `intent_for_protocol_name`, whose
table `Tests/Fixtures/protocol/intent-names.json` asserts the allowed set;
v2.11 C's "the protocol name table `IntentMapper.intent(forProtocolName:text:)`
(until slice 2.6)"; and, in v2.12 D, "the listener and protocol" among what
stayed in AppState: the protocol and the policy moved, the sockets stayed.
v2.7 E (the protocol is the local plugin API; remote clients wait for
ADR 0010) is unchanged.

## A. Bridge surface

Generated by uniffi into module `PowerUpCore` from
`rust/powerup-core-ffi/src/protocol.rs` and `listener.rs`, with v2.12's
conventions (a `Core` prefix, uniffi's spelling, `Vec<u8>` as `Data`, every
call `throws CoreBridgeError`). `CoreIntent`, `CoreAppStatus`,
`CoreTranscriptEntry` and `CoreHookKind` are the earlier slices' types,
which gained the reverse conversions they lacked; no core type has two
bridge types.

| Generated Swift | Shape |
| --- | --- |
| `enum CoreClientMessage` | `hello(token:)`, `intent(intent: CoreIntent)`, `ping` |
| `struct CoreClientMessageFailure` | `code: String, message: String` (the wire code and the error message's text) |
| `enum CoreClientMessageRead` | `message(message: CoreClientMessage)`, `failure(failure: CoreClientMessageFailure)` |
| `struct CoreSessionMessage` | `model: String, liveModel: String?, effort: String, permissionMode: String, controlMode: String, sessionId: String?, costUsd: Double, tokens: Int64` |
| `enum CoreServerMessage` | `welcome(appVersion:)`, `status(status: CoreAppStatus)`, `transcript(entry: CoreTranscriptEntry)`, `session(session: CoreSessionMessage)`, `pong`, `error(code:message:)` |
| `enum CoreHandshake` | `incomplete`, `unparseable`, `notWebSocket(method:path:)`, `refuse(method:path:status: UInt16, reason:)`, `accept(method:path:acceptKey:)` |
| `enum CoreFrameOpcode` | `continuation`, `text`, `binary`, `close`, `ping`, `pong` |
| `struct CoreFrame` | `opcode: CoreFrameOpcode, payload: Data` |
| `enum CoreFrameDecode` | `frames(frames: [CoreFrame], consumed: UInt64)`, `violation` |
| `struct CoreListenerStatus` | `running: Bool, problem: String?` (the problem as the exact text Settings shows, `ListenerProblem::message`, not as a typed enum) |
| `enum CoreBindError` | `addressInUse`, `other(description:)` |
| `struct CoreHookPost` | `kind: CoreHookKind, text: String?, sessionId: String?, cwd: String?` |
| `enum CoreListenerEffect` | `publish(status:)`, `listen(generation: UInt64, port: UInt16)`, `stopListening`, `scheduleBindRetry(generation:seconds: Double)`, `admit(connection: UInt64)`, `refuse`, `armIdleDeadline(connection:seconds:)`, `send(connection:bytes: Data)`, `broadcast(connections: [UInt64], bytes: Data)`, `close(connection:)`, `cancel(connection:)`, `deliverHook(generation:hook: CoreHookPost)`, `deliverIntent(generation:intent: CoreIntent)`, `welcome(connection:)` |
| `class CoreListener` | `init() throws`; `generation() -> UInt64`; `status() -> CoreListenerStatus`; `connectionCount()`, `authenticatedCount() -> UInt64`; `start(port:token:)`, `stop()`, `bindReady(generation:)`, `bindWaiting(generation:error:)`, `bindFailed(generation:error:)`, `bindCancelled(generation:)`, `listenRefused(generation:detail:)`, `retryFired(generation:)`, `accepted(generation:)`, `received(connection:bytes:)`, `endOfStream(connection:)`, `closed(connection:)`, `deadlineFired(connection:)`, `broadcast(message: CoreServerMessage)`, `welcome(connection:appVersion:snapshot: [CoreServerMessage])`, each `-> [CoreListenerEffect]` |
| `struct CoreListenerLimits` | `maxConnections`, `maxAuthenticated`, `idleDeadlineSeconds`, `maxHeaderBytes`, `maxBodyBytes`, `maxPayloadBytes`, `maxWebsocketBufferBytes`, `receiveChunkBytes`, `maxBindRetries`, `bindRetryStepSeconds`, `minPort` |

Functions: `protocolClientMessage(payload: Data) -> CoreClientMessageRead`,
`protocolIntent(name:text: String?) -> CoreIntent?` (nil: refused),
`protocolEncode(message:) -> String?` (nil: a number JSON cannot spell, not
sent), `protocolHandshake(request: Data) -> CoreHandshake` (the raw bytes
received: boundary, head, then the upgrade decision),
`protocolAcceptKey(clientKey:) -> String`,
`protocolDecodeFrames(buffer: Data, maxPayload: UInt64) -> CoreFrameDecode`,
`protocolEncodeFrame(opcode:payload:)`, `protocolEncodeText(payload:)`,
`protocolEncodeClose(code: UInt16)`, each `-> Data`, and
`listenerLimits() -> CoreListenerLimits`. The CI bundle check looks for
`method_corelistener_received` and `func_listener_limits`.

## B. Swift wrappers and the failure policy

`Sources/PowerUp/CoreBridgeProtocol.swift` and `CoreBridgeListener.swift`
extend `enum CoreBridge` and speak the app's types (`Intent`, `AppStatus`,
`TranscriptEntry`, `RemoteHookEvent`):

```swift
enum ClientMessage: Equatable { case hello(token: String), intent(Intent), ping }
struct ClientMessageFailure: Error, Equatable { let code: String; let message: String }
static func clientMessage(_ payload: Data) -> Result<ClientMessage, ClientMessageFailure>?
static func protocolIntent(name: String, text: String?) -> Intent?
struct SessionMessage: Equatable { var model: String; var liveModel: String?; var effort: String
    var permissionMode: String; var controlMode: String; var sessionID: String?; var costUSD: Double; var tokens: Int }
enum ServerMessage: Equatable { case welcome(appVersion: String), status(AppStatus), transcript(TranscriptEntry),
    session(SessionMessage), pong, error(code: String, message: String) }
static func protocolEncode(_ message: ServerMessage) -> String?
enum Handshake: Equatable { case incomplete, unparseable, notWebSocket(method: String, path: String),
    refuse(method: String, path: String, status: Int, reason: String), accept(method: String, path: String, acceptKey: String) }
static func handshake(_ request: Data) -> Handshake?
static func acceptKey(forClientKey key: String) -> String?
enum FrameOpcode: Equatable, CaseIterable { case continuation, text, binary, close, ping, pong }
struct Frame: Equatable { let opcode: FrameOpcode; let payload: Data }
enum FrameDecode: Equatable { case frames([Frame], consumed: Int), violation }
static func decodeFrames(_ buffer: Data, maxPayload: Int) -> FrameDecode?
static func encodeFrame(opcode: FrameOpcode, payload: Data) -> Data?
static func encodeText(_ payload: Data) -> Data?
static func encodeClose(code: UInt16) -> Data?

struct ListenerStatus: Equatable { var isRunning: Bool; var lastError: String?; static let stopped }
enum BindError: Equatable { case addressInUse, other(String) }
enum ListenerEffect: Equatable { /* CoreListenerEffect case for case, in the app's types:
    deliverHook(generation: UInt64, RemoteHookEvent), deliverIntent(generation: UInt64, Intent), seconds as TimeInterval */ }
final class ListenerPolicy { init(); var generation: UInt64; var status: ListenerStatus
    var connectionCount: Int; var authenticatedCount: Int
    /* one method per CoreListener method, each -> [ListenerEffect] */ }
struct ListenerLimits: Equatable { /* the eleven constants */; static let fallback }
static var listenerLimits: ListenerLimits
```

RemoteListener's public surface (v1.4, v1.7) keeps its shape, with these
changes: `broadcast(_ message: CoreBridge.ServerMessage)` and
`welcomeSnapshot: (() -> [CoreBridge.ServerMessage])?` replace the
`[String: Any]` forms, so AppState builds its status, transcript and
session messages as values (`.status(status)`, `.transcript(entry)`,
`.session(SessionMessage(...))`); `activePort` is a computed, get-only
property; `RemoteHookEvent` is `Equatable` and is read by the core
(`hook_post`, HK-248). `IntentMapper.intent(forProtocolName:text:)` is
deleted; its callers use `CoreBridge.protocolIntent(name:text:)`.

**Failure policy** (ledger HK-432). A failed call is logged under category
`core` with its name. The pure wrappers return nil: no message is read (a
caller treats a nil frame decode as a violation), no intent is acted on,
nothing is encoded or sent. `ListenerPolicy` fails closed: a failed call
gives no effects, except that `accepted` gives `[.refuse]`, `received`,
`endOfStream`, `closed` and `deadlineFired` give `[.cancel(connection:)]`
for their connection, and `stop` gives `[.stopListening]`; a failed
constructor answers every call that way, so nothing ever listens, and no
byte a failed call saw is answered or delivered. `generation` reads 0,
`status` stopped and the counts 0. `listenerLimits` falls back to a literal
that `CoreBridgeObjectTests.testTheListenerLimitsFallbackIsTheCores` pins to
the core's values.

## C. The effects and the executor

The policy's effects, in the glossary's words: *publish* the listener's
state (`isRunning`, `lastError`); *listen* on 127.0.0.1 at a port, or *stop
listening*; *schedule a bind retry* (a one-shot timer); *admit* the socket
just accepted as a numbered connection, or *refuse* it; *arm the idle
deadline* (a one-shot timer); *send* bytes to a connection, or *broadcast*
one frame, encoded once, to several; *close* a connection once what was
sent before is written, or *cancel* it now; *deliver a hook* or *deliver an
intent* to the app, each with its generation; *welcome* an authenticated
client, which the app answers with the snapshot. Publish follows v2.13's
rule: it is pushed before any other effect whenever the state changed, and
at the end of every call.

**The executor contract** (ledger HK-293, HK-294, HK-400):

1. One `CoreBridge.ListenerPolicy` per RemoteListener, alive across starts,
   called only on the listener's serial queue
   (`com.powerup.remote-listener`, in the private `ListenerSockets`).
   Network.framework calls back on it and the timers fire on it; the main
   actor reaches it with `queue.sync` (start, stop, broadcast, the welcome
   answer, the generation read), and nothing on the queue ever waits for
   the main actor.
2. Effects run in order on the queue, each before the next and before the
   next call. A call an effect makes back into the policy runs its effects
   before the rest of the list: `listenRefused` when `NWListener(using:)`
   throws, and `closed` when a close finds nothing left to write.
3. *Listen* creates the NWListener (TCP, `acceptLocalOnly`,
   `requiredLocalEndpoint` 127.0.0.1, `allowLocalEndpointReuse`, `noDelay`)
   and reports `.ready`, `.waiting`, `.failed` and `.cancelled` with the
   effect's generation; EADDRINUSE crosses as `addressInUse`, anything else
   as `other(localizedDescription)`. Each accepted socket is reported with
   `accepted(generation:)`; *admit* keeps it in the connections dictionary,
   starts it and reads `receiveChunkBytes` (32 KB) at a time, and *refuse*
   cancels it.
4. *Send* and *broadcast* write in order and count each connection's
   pending sends; *close* marks the connection closing, stops its reads and
   calls `closed(connection:)` once the count is zero. *Cancel* drops the
   state handler and cancels. A receive error and a `.failed` or
   `.cancelled` connection are reported with `closed`, the end of the
   stream with `endOfStream`.
5. Both timers are `queue.asyncAfter` one-shots and are never cancelled;
   the core decides whether a fire still applies (HK-429).
6. The app's effects (*publish*, *deliver*, *welcome*) reach the main actor
   in order: at once for a call the main actor made, through
   `DispatchQueue.main.async` for a call made on the queue. Each publish
   carries a sequence number, so a late one never overwrites a newer one;
   a delivery whose generation is no longer the policy's is dropped
   (HK-291); *welcome* is answered with
   `welcome(connection:appVersion:snapshot:)` from `welcomeSnapshot` and
   `CFBundleShortVersionString` (else `"dev"`), and needs no check, since
   the core sends nothing to a connection that is gone or closing.

A hook post's 204 is a *send* the queue carries out before the *deliver
hook* that follows it hops to the main actor, so the reply comes before
the processing by construction (HK-247).

## D. What moved and what stayed

Moved into `powerup-core`, unchanged in behaviour except as E records: the
request head and the bare-LF tolerance, the hook routing, the token check,
`Expect: 100-continue`, how a body is found, the HTTP limits and every
response's text; the hook payload rules (HK-248); the upgrade decision and
the accept key; the frame rules and the close codes; the client messages,
the hello gate, the error replies and the name table; every server
message's bytes; the welcome and broadcast rules; the connection cap, the
authenticated cap and the hook-burst rule; the idle deadline; the
generation counter (HK-291), the start rule (HK-289) and the bind retry
with its backoff (HK-292), re-owned to slice 2.6 from stays in Swift; and
the problem texts Settings shows (`ListenerProblem::message`).

Deleted from Swift: `PowerUpProtocol.swift`, `WebSocketFraming.swift`,
`ConnectionRegistry`, `HookConnection` and `RequestHead`, and
`IntentMapper.intent(forProtocolName:text:)`.

Stayed in Swift: the sockets (`NWListener`, `NWConnection` and their
parameters: the loopback bind, `acceptLocalOnly`, endpoint reuse and
`noDelay`, HK-288, HK-290), the serial queue, the timers, the connections
dictionary that keeps sockets alive (HK-295), the EADDRINUSE mapping, the
app version and the stale-delivery drop; in AppState, the wiring
(`wireListener`), the voice-intent drop kept as defence in depth (HK-226,
now pinned by `AppStateSeamTests.testAVoiceIntentFromAProtocolClientIsDroppedAgain`),
the snapshot, the change-only session broadcast with its key, the
transcript and status broadcasts, `sanitizedPort` (pinned by
`testSanitizedPortKeepsUsablePortsAndDefaultsTheRest`) and the rule that
no token means no listener; and ConfigStore's token.

The tests: `rust/powerup-core/tests/protocol.rs` plays the seven tables of
`Tests/Fixtures/protocol/` and `tests/listener.rs` the 22 scenarios of
`Tests/Fixtures/listener/`, plus the constants, the hook-burst property over
0 to 16 plugins and random input that never panics. In Swift,
`ProtocolFixtureTests` plays the tables through the bridge (the
server-message table byte for byte), `ListenerScenarioTests` plays every
scenario through `CoreBridge.ListenerPolicy`, and `PowerUpProtocolTests`,
`WebSocketFramingTests` and `IntentMapperTests` keep every case through the
bridge. `ProtocolServerTests` stays the only test that opens a real
loopback port: each test binds a random port between 20000 and 60000 that
is never the default, and it gained an exact 204 for a raw bare-LF hook
post and an exact 403 for an Origin.

## E. Recorded rules

- **Spec constants**, public in `protocol::listener` and documented in
  `docs/protocol.md`: 32 connections, 16 authenticated clients, a 15 s idle
  deadline, a 16 KB header block, a 4 MB body, a 1 MB frame payload, a
  2 MB WebSocket buffer, 32 KB reads, 3 bind retries 2 s apart in steps
  (2, 4 and 6 s), and ports from 1024 (HK-245, HK-252, HK-255, HK-259,
  HK-261, HK-292).
- The cap evicts the **oldest** connections that are not authenticated;
  Swift took them in its dictionary's hash order (HK-261). Deliberate.
- A connection that has been answered, or has sent or been sent a close
  frame, reads and is sent nothing more: Swift handled the rest of the
  same read, so a wrong hello followed by a right one could authenticate,
  and an intent behind a close frame was delivered (HK-426). Deliberate.
- A client refused for the authenticated cap is not spared by the idle
  deadline; it is closing anyway (HK-427).
- Tokens are compared byte for byte, not by canonical equivalence; the
  app's token is a UUID string (HK-428). Header lookups likewise compare
  names exactly, safe for the ASCII names looked up.
- Timers are never cancelled, so there is no cancel-timer effect; the bind
  is a *listen* effect issued after the generation bump, so a listener the
  platform cannot create costs one generation nobody observes (HK-429).
- Kept as Swift did it: a start bumps the generation twice and a stop
  once (HK-291); the retry budget is reset only by a ready bind, not by an
  explicit start, though the old Swift comment said otherwise (HK-292);
  `Expect: 100-continue` is answered for any request once its head is
  read (HK-250); a chunked body is read to the end of the stream and not
  decoded (HK-251); a bare-LF head that ends in a CR LF blank line is never
  recognised (HK-254); one violation in a read discards every frame of
  that read (HK-242); 1009 is reachable only with reads larger than 32 KB
  (HK-259).
- A client's frame and a hook body are read as JSONSerialization read them
  (HK-430): encoding detection and transcoding shared with the JSONDecoder
  port (HK-412: `FF FE` is UTF-16LE before any UTF-32LE mark, a trailing
  partial unit is ignored), the HK-393 tolerances, and a hello's
  `protocol` through `NSNumber.intValue`, including the NSDecimalNumber
  Foundation reads for an integer past `UInt64` or a literal of more than
  17 significant digits with a fraction or exponent (a 128-bit mantissa,
  wrapped to 64 bits). All measured on macOS 27.2. A number that
  overflows a double is malformed only when it is positive or has more
  than 17 significant digits: Foundation reads `-1e400` as minus infinity
  (a ping holding it is answered pong, a hello's `protocol` of `-1e400` is
  `Int.min`, a hook body holding it is delivered), so the reader keeps it,
  for every caller (this supersedes v2.12 E's "overflow rejects the
  line"); `json::write` refuses to write it, as `JSONSerialization` did, so
  an ACP id of `-1e400` is answered by no line, and the macOS settings
  writer refuses a merge that holds one (HK-393, HK-417). Recorded: a
  literal whose decimal exponent leaves -128...127, which Foundation
  refuses as malformed, is read here (the HK-393 reader's difference); no
  client sends one.
- A server message's members come in a fixed order and doubles are
  written as `%.17g`, with Foundation's string escaping and the transcript
  id uppercased (HK-431); Swift's order changed from launch to launch, so
  clients read by key. The `%.17g` writer was compared with macOS's
  `printf` over 149,947 doubles and with Python over 200,000, with no
  difference; both runners compare `server-message.json` byte for byte.
- No differential against the old Swift policy was possible: it had no
  seam. The scenarios' expected effects were written from
  `RemoteListener.swift` at 4c7abe6, line by line, and each step that
  departs from it says so; random-input tests check that nothing panics,
  that the caps hold and that no accept ever cancels an authenticated
  client.

## F. Left for the maintainer

Ticket #161's criteria are met: the protocol and framing tables pass in
both languages (`rust/powerup-core/tests/protocol.rs`,
`ProtocolFixtureTests` through the bridge), and unknown message types and
intents produce the documented errors (`client-message.json`,
`listener/message-failures.json`). Ticket #162's are met: every policy has
a scenario, and `a-hook-burst-never-severs-an-authenticated-plugin.json`
shows a burst never severs an authenticated plugin. Ticket #163's first
criterion is met by `ProtocolServerTests`, green through the bridge on a
real loopback port; for the second, a throwaway test (not committed)
started a listener on a random port that was not the default and ran a
standard-library Python plugin following the `docs/protocol.md` session:
it was welcomed with the snapshot, its `sendPrompt` intent was delivered
and a ping got a pong. Launching the real app as a bundle and seeing a
real Claude Code session read back on the configured port, and a plugin
(`websocat`) driving that app, is the manual check; agents may not connect
to, signal or stop the user's running PowerUp or its port, so no agent
runs it. With #163 every ticket of stage 2.6 has landed.

# v2.16 addendum — the ACP adapter ignores SIGPIPE (#209)

Recorded 2026-12-21 for issue #209. Supersedes v2.13 D's "`ACPAdapter`
still never ignores SIGPIPE (only `ClaudeService.spawn` does)" and the
rest of that paragraph's description of the gap.

- `ACPAdapter.spawn` ignores SIGPIPE (`signal(SIGPIPE, SIG_IGN)`) before
  it starts the agent, on every spawn, privately in `ACPAdapter.swift`.
  A line written to an agent that has already exited (a permission answer
  or `session/cancel` racing its exit) now fails quietly, as the write's
  `try?` expects, and the exit is reported as before, instead of the
  signal terminating the app in a run that never spawned the Claude
  adapter. `ClaudeService` keeps its once-per-process ignore (HK-268).
- The disposition is process-wide, so this also covers any other pipe
  the app writes to after an ACP spawn; nothing else changes. The core is
  not involved: this is the Swift executor's process handling (HK-411).
- `ACPAdapterSIGPIPETests` pins it: with SIGPIPE at its default action,
  the adapter writes `session/new` to an agent that closed its stdin
  after `initialize`, and the test process must survive and see `ended`.
  Before the fix that test process died of signal 13.

# v2.17 addendum — the summarizer ignores SIGPIPE (#213)

Recorded 2026-12-21 for issue #213, the same gap as v2.16 in
`SummaryService`, which v2.16 does not cover: in remote mode a Stop hook's
reply is spoken, and with summaries on summarized, without either adapter
having spawned.

- `SummaryService.run` ignores SIGPIPE before it starts the one-shot
  `claude -p`, on every run, privately in `SummaryService.swift`, and
  writes the prompt with `try? write(contentsOf:)` in place of the legacy
  `FileHandle.write(_:)`. Both are needed: with SIGPIPE ignored, the
  legacy write turns EPIPE into an `NSFileHandleOperationException` that
  Swift cannot catch, and the app still terminates (measured).
- A summarizer that stops reading now yields no summary, and the caller
  speaks the full reply, as every other summary failure does (HK-170,
  HK-283). Nothing else changes; the core is not involved (HK-282).
- `SummaryServiceSIGPIPETests` pins it with a fake `claude` that closes
  its stdin at once, a prompt larger than a pipe buffer (so the write is
  still waiting and must meet EPIPE) and SIGPIPE at its default action.
  It failed with signal 13 before the fix, and with the exception when
  only SIGPIPE was ignored.

# v2.18 addendum — no light bar on macOS 27.2 and later (#203)

Numbered after the stage-2 addenda v2.10–v2.17 (#205–#214), which reach
main through their own PRs. Spike S1 (#136,
`docs/research/spikes/s1-macos-light-bar.md`) found the DualSense light bar
ignores an app's writes on macOS 27.2 (build 26B118), from an ad-hoc signed
bundle, over Bluetooth and USB: the bar keeps the dim red the system reports
before any write, while `light.color` echoes every color set. There is no
other route on the Mac (ADR 0012), so the feature is dropped there.

- `ControllerService.lightBarWorks(on: OperatingSystemVersion) -> Bool`
  (nonisolated, pure) is false from 27.2 on, true before;
  `ControllerService.lightBarWorksOnThisMac` applies it to the running OS.
  Only 27.2 was tested; later versions are assumed to behave the same until
  a spike says otherwise, and then the gate gains an upper bound.
- `setLight` and the darkening of a pad outside the slot skip the
  `light.color` write when the gate is false. They still record the request
  when `recordsOutput` is on, so the `AppStatus` color rules and their tests
  are the same on every OS. `AppState.applyLight` is unchanged.
- Settings → Feedback shows the Light bar toggle off and disabled with a
  one-line reason when the gate is false. `AppConfig.lightEnabled` is not
  rewritten, so the user's choice returns if the gate ever opens again.
- Pinned by `ControllerLightBarGateTests`. User docs: `docs/controls.md`
  ("The light bar") and `docs/configuration.md`.

# v2.19 addendum — Xbox and generic-gamepad profiles as core data (#185)

Numbered after v2.18 (#203, PR #215, which branches from main). Spec #106
step 4.1.1; ADR 0006 (profiles as data, no id reuse across device kinds).
This step adds data only: no adapter selects the new profiles yet (#186 on
macOS, #187 on Windows and Linux), so the app behaves exactly as before.

**A. Profiles.** `powerup-core` `profile` gains two built-in profiles beside
the unchanged DualSense, every control a `button`:

| Profile id | Display name | Control ids, in profile order |
| --- | --- | --- |
| `xbox` | Xbox Controller | `a b x y dpad-up dpad-down dpad-left dpad-right lb rb lt rt ls rs view menu guide` |
| `generic-gamepad` | Gamepad | `button-1 button-2 button-3 button-4 dpad-up dpad-down dpad-left dpad-right button-5 button-6 left-trigger right-trigger left-stick right-stick select start home` |

- No Xbox control id is a DualSense id (the D-pad is `dpad-up`, not
  `dpadUp`), so a DualSense mapping can never apply to an Xbox pad.
- Xbox glyphs are the SF Symbols GameController gives an Xbox pad's
  buttons (`a.circle`, `lb.rectangle.roundedbottom`, `xbox.logo`, …).
  Generic-gamepad names and glyphs are neutral: numbered face and shoulder
  buttons (`1.circle` … `6.circle`), positions in the display name.
- `profile::built_in_profile(id) -> Option<DeviceProfile>` finds any of the
  three by exact id; `BUILT_IN_PROFILE_IDS` lists them, DualSense first.

**B. Default layouts.** `mapping::built_in_default_mapping(id) ->
Option<DeviceMapping>` gives each built-in profile's layout, every control
listed. The Xbox and generic layouts put the DualSense layout in the same
physical places: right trigger push-to-talk, left trigger dictates to the
prompt box, bottom face button approves, right one interrupts, the D-pad
sends the same four prompts. View/Select take Create's action, Menu/Start
take Options'. The Xbox button and Home are explicit `none` (the system may
consume them). Nothing takes the touchpad's permission-mode cycle.
`default_device_mappings()` (a fresh config) is unchanged: it still holds
only the DualSense; how a config gains another profile's layout is #186's.

**C. Bridge.** `builtInProfile(profileId:)` and
`builtInDefaultMapping(profileId:)`; Swift reads them as
`DeviceProfile.builtIn(id:)`, `DeviceProfile.builtInIDs`, `xboxID`,
`genericGamepadID` and `AppConfig.defaultMapping(forProfile:)`.

**D. Fixtures.** `device/built-in-profiles.json` (the three profiles by id,
round-tripped; unknown or differently spelled ids are null) and
`mapping/built-in-default-mapping.json` (each layout; full coverage of the
profile's controls checked in both languages).

# v2.20 addendum — macOS picks a profile per pad (#186)

Spec #106 step 4.1.2, on top of v2.19. Supersedes the base spec's
`onButtonDown/onButtonUp: (ControllerButton) -> Void` and the v2.7 B note
that every pad carries the DualSense profile.

**A. Category → profile (ControllerService).**
`nonisolated static func profileID(forProductCategory: String,
isXboxGamepad: Bool) -> String`: `GCProductCategoryDualSense` and
`GCProductCategoryDualShock4` (same buttons and touchpad) → `dualsense`;
`GCProductCategoryXboxOne`, or any category whose extended gamepad is a
`GCXboxGamepad` → `xbox`; anything else → `generic-gamepad`. The pad's
`ConnectedController.profileID` carries it.

**B. Elements → controls (core).** `profile::control_for_element(profile,
element)` maps a positional gamepad element (`south east west north`,
`dpad-*`, `left-/right-shoulder`, `left-/right-trigger`, `left-/right-stick`,
`back start guide touchpad`) to the profile's control id
(`device/element-controls.json`). On a connect, ControllerService wires each
`GCExtendedGamepad` element through it (`buttonOptions` is `back`,
`buttonMenu` `start`, `buttonHome` `guide`; the touchpad of a DualSense or
DualShock 4). An element the profile has no control for is not wired.
Windows and Linux (#187) use the same table, so a button is the same control
on every OS.

**C. Events.** `onControlDown/onControlUp: ((String) -> Void)?` deliver the
control id of the slot's profile; stuck-hold release on a slot change
delivers ids too. Test hooks: `simulateConnect(name:isDualSense:profileID:)`,
`simulateControl(_:pressed:on:)`; `simulateButton` stays for DualSense ids.
AppState resolves `(active.profileID, control)` and drives the hold tracker
with the control id, unchanged otherwise.

**D. Resolution with layouts.** `mapping::resolve_action_or_default`, which
`AppConfig.action(onProfile:control:)` now calls: a built-in profile other
than the DualSense with nothing stored resolves against its built-in layout
(v2.19 B); a stored mapping is used as is, never topped up; the DualSense
never falls back (`mapping/resolve-or-default.json`).
`AppConfig.effectiveMapping(forProfile:)` is the same rule for display;
`setAction(_:onProfile:control:)` saves the whole effective mapping on a
profile's first edit; `ConfigStore.resetMapping(forProfile:)` restores the
DualSense layout, or removes another profile's stored mapping.

**E. UI.** Settings → Buttons has a DualSense / Xbox / Other gamepad picker,
opening on the slot's profile (marked "In use"). The Controls card, All
Buttons sheet and push-to-talk hints (`ViewLogic.pushToTalkHint`) read the
slot's profile and its effective mapping, the DualSense when the slot is
empty. Glyphs: `Theme.symbol(for: ControlDescriptor, profileID:)`, the
DualSense lookup for DualSense controls, otherwise the profile's SF Symbol
when this macOS has it, else a neutral stand-in. The pairing card has a
DualSense / Xbox / Other picker (`ViewLogic.pairingHint(forProfileID:)`).

**F. Docs.** `docs/controls.md` has a table per profile,
`docs/getting-started.md` a pairing section per kind of pad, and
`docs/community-testing.md` a checklist per profile, linked from the device
request template.

# v2.21 addendum — keyboard and media-keys profiles beside the slot (#188)

Spec #107 step 4.2.1. **Decision (maintainer, 2026-12-22): a keyboard-profile
device coexists with the Controller slot; it never occupies it.** This is
reading (b) of spec #107: the keyboard profile is a second input source
next to the controller in the slot, like today's keyboard, mouse and mic
button (ADR 0013 already keeps the host keyboard out of the slots). A pedal
and a pad can both be in use. Their holds go through the **same** hold
tracker, so a pedal hold and a pad hold at once cancel each other exactly
as two holds on one pad do (v2.7 C). To keep the two sources' controls
apart, the keyboard source hands the tracker its control id prefixed with
its profile id (`keyboard/f13`, `media-keys/play-pause`), which no gamepad
control id can be (#189 wires it).

**A. Profiles (core data).** `keyboard` ("Keyboard (F13–F24)"; **renamed by
v2.75**: "Macro Pad"): `f13` …
`f24`; `media-keys` ("Media Keys"; **renamed by v2.75**: "Media Remote"): `play-pause next-track previous-track
volume-up volume-down mute`. Every control's kind is `key`. Both are
returned by `profile::built_in_profile`; `BUILT_IN_PROFILE_IDS` now lists
all five, and `GAMEPAD_PROFILE_IDS` the three a slot controller can have
(Swift: `DeviceProfile.gamepadIDs`, `builtInIDs`, `keyboardID`,
`mediaKeysID`). `control_for_element` knows only gamepads.

**B. Default layouts.** keyboard: `f13` push-to-talk, `f14` dictate to the
prompt box, `f15` send the prompt box, `f16` approve, `f17` interrupt,
`f18` stop speaking, `f19`–`f24` none. media-keys: every key none, since
turning the profile on takes the keys from other apps. Like the Xbox and
generic layouts, they apply while nothing is stored
(`resolve_action_or_default`).

**C. Keys to phases.** `keys::KeyState::step(profile, event)` with
`KeyEvent {key, down, is_repeat, has_command_modifier}`: the first down of a
key of the profile is `began`; autorepeats, a second down of a held key, a
down with ⌘/⌃/⌥ (Ctrl/Alt elsewhere; Shift does not count) and an up of a
key that is not held do nothing; an up of a held key is `ended` whatever
modifiers are down. `release_all` gives every held key in press order, for
when the source stops (the profile turned off, the tap disabled). Bridge:
`keyStep`, `keyReleaseAll`; Swift `CoreBridge.keyStep(profileID:state:event:)`
and `CoreBridge.keyReleaseAll(_:)` with value `KeyState`.

**D. Fixtures.** `device/key-sequence.json` (event sequences to phases,
repeat and modifier rules, release-all); the keyboard and media-keys cases
in `device/built-in-profiles.json` and `mapping/built-in-default-mapping.json`.
No source delivers keys yet: macOS taps are #189 and #190, Windows and Linux
#191.

# v2.22 addendum — the macOS F13–F20 key source (#189)

Spec #107 step 4.2.2, building on v2.21.

**A. Config.** Two flags, both `false` by default and **written only when
`true`**, so a config that never turned them on saves byte for byte as
before:

- `keyboardKeysEnabled`: the keyboard profile as a source.
- `mediaKeysEnabled`: reserved for #190; nothing reads it yet.

A wrong type reads as `false`. `config/round-trip.json` pins all three.

**B. `KeySourceService` (macOS, `@MainActor`).**

- **The tap.** A `CGEvent` session tap with `.listenOnly`, for key down and
  key up, on the main run loop. It never consumes an event.
- **Installing and removing.** The tap is installed only while the profile is
  on and Input Monitoring (`CGPreflightListenEventAccess`) is granted, and
  removed when the profile turns off.
- **Status.** `off`, `needsPermission`, `listening` or `unavailable`:
  - `unavailable` means the tap could not be created.
  - Turning the profile on never prompts. The person sees Settings'
    explanation first and then clicks "Allow Input Monitoring…", which calls
    `CGRequestListenEventAccess`.
- **Re-enabling.** When macOS disables the tap (`tapDisabledByTimeout` or
  `tapDisabledByUserInput`), the tap is re-enabled. Any key still held is
  released first, because its release may have been missed.
- **Key codes.** macOS has virtual key codes only for F13–F20
  (`kVK_F13`…`kVK_F20`). F21–F24 stay in the profile for Windows and Linux,
  and the Mac's Buttons tab hides them (`ControlDescriptor.isReachableOnMac`).
- **Modifiers.** ⌘, ⌃ and ⌥ come from the event flags and feed v2.21 C's
  modifier rule.
- **Seams.** `KeyEventTapping` and `InputMonitoringAccess`. A test never
  installs a system tap.

**C. AppState.**

- **Holds.** Phases go through `config.action(onProfile:control:)` and the
  same `HoldTracker`. The control is passed as `keyboard/<id>`.
- **Pad disconnects.** A pad's `onDisconnect` no longer releases a hold that a
  key source owns.
- **Following the flag.** `syncKeySources()` follows `keyboardKeysEnabled` on
  each config change, behind the new `SideEffects.keySources`. It is not in a
  test's `[]`, so a test drives an injected `KeySourceService` with a fake
  tap. `AppStateTestEnvironment.makeAppState` gives every test a fake-tapped
  source by default.

**D. UI.**

- **Devices.** Settings → Devices has a "Pedals and Macro Keys" section with
  the toggle, the per-state copy, the Input Monitoring explanation shown
  before the prompt, and the stable-signing note.
- **Buttons.** Settings → Buttons has a "Keys" profile tab.

⌘ shortcuts are untouched: they stay window-local in AppState's own monitor.

# v2.23 addendum — the macOS media-keys source (#190)

Spec #107 step 4.2.3, building on v2.21 and v2.22.

**A. Config.** `mediaKeysEnabled` (v2.22 A) turns the media-keys profile on.
It is off by default.

**B. The tap.**

- **Source.** `KeySourceService.mediaKeys(remote:)` is a second
  `KeySourceService`, for profile `media-keys`. Its `SessionKeyTap(kind:
  .mediaKeys)` is a `.defaultTap` at the head of the session, for
  `NX_SYSDEFINED` (type 14), subtype 8.
- **Decoding.** `data1` carries:
  - the `NX_KEYTYPE_*` in bits 16–31,
  - 0xA for down and 0xB for up in bits 8–15,
  - repeat in bit 0.
- **Controls.** The key types map as follows. Fast-forward and rewind pass
  through.

  | Key type | Control |
  |---|---|
  | `PLAY` (16) | `play-pause` |
  | `NEXT` (17) | `next-track` |
  | `PREVIOUS` (18) | `previous-track` |
  | `SOUND_UP` (0) | `volume-up` |
  | `SOUND_DOWN` (1) | `volume-down` |
  | `MUTE` (7) | `mute` |
- **What is taken.** A first down that began a phase is consumed **only when
  its key's resolved action is not `none`** (`shouldConsume`, answered by
  AppState). Its repeats and its up follow it. Nothing else is taken:
  - a media key left unbound keeps playing music and changing the volume;
  - a press with ⌘, ⌃ or ⌥ passes through.

  The default layout binds nothing (v2.21 B), so turning the profile on
  takes nothing until a key is mapped.
- **Listen-only stays listen-only.** The keyboard tap from v2.22 never
  consumes, whatever its source answers.

**C. Trust.**

- **Permission.** A consuming tap needs Accessibility.
  `RemoteAccessibilityAccess` checks `AXIsProcessTrusted()` and prompts
  through `RemoteControlService.requestAXTrust()`, the same prompt and
  re-check loop as Remote Control. PowerUp has one Accessibility prompt path.
- **Picking up a grant.** `syncKeySources()` re-checks a source that is
  waiting for its permission on every derived update. AppState already
  observes `remote`, so the grant the re-check loop finds installs the tap.

**D. UI.**

- **Devices.** Settings → Devices has a "Media Keys" section: the toggle, the
  blunt copy about taking mapped keys from every other app, and Grant Access
  with the signing note.
- **Buttons.** Settings → Buttons has a "Media Keys" tab.

**Not verified live.** On macOS 27, consuming `NX_SYSDEFINED` in a session tap
keeps the key from Music. This is the long-standing mechanism, but it is not
yet checked on this OS: the manual check in #190 covers it.

# v2.24 addendum — profile files, the profiles folder and match rules (#192)

Spec #108 step 4.3.1. This addendum supersedes v2.7 D for `match`, which is
now interpreted. `report` stays reserved: it is kept as written and never
interpreted.

**A. The file (`profile_file::parse_profile_file`).** A JSON object.

- **Version.** `formatVersion` must be the number 1. A missing version fails,
  and so does a larger one, with its own message: "made for a newer
  PowerUp".
- **Profile fields.** As in `device/profile-decode.json`. The profile id is
  1–64 characters of `[a-z0-9-]` and does not start or end with `-`.
- **Controls.** There is at least one, and control ids are unique. Each
  control id is 1–64 characters with no whitespace, control character or `/`
  (the hold rule joins a profile and a control with `/`).
- **`defaultMapping`** (optional): control id to action, in config.json's
  shape.
  - A key that is not one of the file's controls fails the file.
  - An action this build doesn't know drops that one binding.
- **`match`** (optional): an object.
  - `vendorID` and `productID` are integers from 0 to 65535.
  - `productCategory` and `namePattern` are non-blank strings.
  - Unknown rules are ignored. A match with no known rule matches nothing.
- **`report`** (optional): kept as written and ignored.
- **Unknown top-level keys** are read past.
- **A leading BOM** is skipped.
- **Errors.** Each error is one sentence for the person, shown beside the
  file's name.

**B. The folder (`load_profiles`).**

- **Location.** `~/Library/Application Support/PowerUp/Profiles/` on macOS.
  The other OSes' folders arrive with their apps (stage 3).
- **Which files.** Only names ending in `.json` (any case) that do not start
  with `.` are read, not in subfolders, in byte order of their names.
- **Skipped files.** Each of these is reported by name and skipped:
  - a file that is not UTF-8;
  - a file that does not read;
  - a file whose id is a built-in id (bundled profiles win);
  - a file whose id an earlier file already took.
- **The macOS side.** `ProfileLibrary` (`CoreBridgeProfiles.swift`) reads the
  folder, at start-up behind `SideEffects.scanProfiles` and on `rescan()`. It
  publishes `profiles` and `problems`, and a file it cannot open is a
  problem too.
- **Not yet wired.** Pickers, mapping and the Settings Plugins section come
  with #196 and #197. Registered devices bring their profile over the
  protocol (#193, #194).

**C. Match (`matching_profile`).**

- **Every rule must hold.** A category compares without case. A name pattern
  covers the whole name without case: `*` is any run of characters and `?`
  is one character.
- **Unknown facts.** A rule on a fact the platform does not report never
  holds. On macOS, GameController gives no vendor id.
- **Picking one.** Of the profiles that match, the one with the most rules
  wins, and of equals the first in load order.
- **Not yet applied.** Matching is not yet applied to GameController pads;
  that needs element ids for a file profile's controls, a follow-up.

**D. The schema.**

- **Where it comes from.** `profile_file::json_schema()` builds a draft
  2020-12 schema from the same constants as the reader: the format version,
  the id pattern and length, the control kinds, the action names and the
  built-in ids.
- **Where it is published.** At `docs/profile-schema.json`.
- **The CI check.** `tests/profile_file.rs` (`cargo test`, every CI OS)
  fails when the committed file differs; line ends are normalized for
  Windows checkouts. `POWERUP_WRITE_PROFILE_SCHEMA=1 cargo test --test
  profile_file` rewrites it.

**E. Fixtures.**

- `device/profile-file.json`: 32 cases.
- `device/profile-load.json`: 9 cases.
- `device/profile-match.json`: 11 cases.

Both languages play all three: `tests/profile_file.rs` and
`ProfileFileFixtureTests`.

# v2.25 addendum — protocol v1: registerDevice, control and two error codes (#193)

Spec #108 step 4.3.2. This addendum supersedes v1.7 and v2.15 where they
fix the version at 0.

**A. The version.** `PROTOCOL_VERSION` is 1.

- **The hello.** A hello asking for any other version, 0 included, is
  `unsupported_protocol`: "This server speaks protocol 1; you asked for N.",
  then close 1002. A hello with no version, or with one the reader ignores
  (a string, null), gets 1.
- **The welcome** carries `"protocol":1`.
- **Fixtures.** The `client-message.json` cases that read the version keep
  their reading rules (NSNumber.intValue). Only their verdicts moved: a
  reading of 0 is now refused and a reading of 1 accepted. The listener
  scenarios' hellos ask for 1, and the "another version" step asks for 2.

**B. Client → server.**

- **`{"type":"registerDevice","profile":{…}}`** carries a profile file
  document, read by v2.24 A's rules.
  - Its numbers are written back verbatim first (`json::write_verbatim`),
    so `1.0` is not the format number 1.
  - A built-in id is refused.
  - A missing or non-object `profile` and every profile file error are
    `malformed_profile`: "The profile can't be used: <reason>". The
    connection stays open.
- **`{"type":"control","profile","control","phase"}`**: both ids must be
  non-empty strings and the phase `began` or `ended`, else `malformed`.
- **Before the hello**, either message is `not_authenticated`, then close
  4003, like an intent.

**C. Error codes.**

- `malformed_profile`, as above.
- `untrusted_device`: "This device may not start the microphone — allow it
  in Settings → Devices." It is sent when a registered device's hold action
  is refused (#194). The connection stays open.

**D. The listener.** After the hello, the two messages become
`ListenerEffect::DeliverRegistration {generation, connection, profile}` and
`DeliverControl {generation, connection, profile_id, control_id, phase}`,
under the same generation rule as `DeliverIntent`. `RemoteListener` hands
them on through `onDeviceRegistration` and `onDeviceControl`. What a
registration does (the Controller candidate, trust, release on close) is
#194.

**E. Docs.** `docs/protocol.md` is now "spec v1", with a Devices section, the
new codes and the versioning rules.

# v2.26 addendum — registered devices: the Controller, trust and release (#194)

Spec #108 step 4.3.3. It builds on v2.25 D.

**A. A Controller candidate per connection.** A registration adds a pad to
ControllerService (`addRegisteredDevice(connection:profile:)`) with the id
`Registered/<profile id>`, or `Registered/<profile id>#N` for a second
instance (the same ordinal rule as GameController pads). The id is stable
across reconnects of the same script, so a pin finds it again.

- **Registering again** on the same connection replaces the device.
- **Automatic never picks a registered device.** It is live only when it is
  the pinned `controllerDeviceID` (ADR 0013, spec story 6). A script must
  not take the slot from a pad by connecting last. This is a deliberate
  choice: being live needs a person's pick.
- **Controls.** The presses of a registered device in the slot go through
  the same slot check and de-dup as a pad's (`registeredControl`). Only the
  control ids of its profile, from its own connection, are delivered.

**B. Its mapping.** The action of a control is the stored
`deviceMappings[<profile id>][<control>]`. Failing that, it is the
`defaultMapping` the registration brought, and then `none`. A registered
profile is kept by id in `DeviceProfile.registered` (a locked table), so the
window and the mapping editor can name its controls after the device leaves.

**C. Trust.** The config key `trustedDeviceProfiles` holds profile ids:
sorted, no repeats, and written only when it isn't empty. A list holding
anything but strings reads as empty.

- A hold action (`Action.isHoldAction`) from a registered device in the
  slot whose profile is not trusted is refused before the hold tracker.
  AppState calls `RemoteListener.refuseUntrustedHold(connection:)`, the core
  sends `untrusted_device` (v2.25 C), and the connection stays open.
- Every other action needs no trust: it is no more than what the device's
  presses map to.
- Settings → Devices → Registered Devices lists the connected registered
  devices and the trusted ones, each with a "May start the microphone"
  switch.

**D. The listener.**

- **Per connection.** It remembers the profile id each connection
  registered.
- **`unknown_device`** ("Send registerDevice with this profile before its
  controls.") answers a `control` naming a profile the connection didn't
  register. The connection stays open.
- **`Listener::untrusted_hold(connection)`** sends `untrusted_device` to a
  connection that registered a device and is not closing; otherwise it sends
  nothing.
- **`ListenerEffect::DeviceGone {connection}`** comes before the `Cancel`
  when a connection that registered a device is forgotten, and for each such
  connection when the listener stops. It is carried out whatever the
  generation. `RemoteListener.onDeviceGone` hands it to AppState, which
  removes the pad. If it was in the slot, its held controls are released
  through `onControlUp` and `onDisconnect`, so a push-to-talk ends (story 8).

**E. Pinned by.**

- `Tests/Fixtures/listener/a-registered-device-is-delivered-and-gone-on-close.json`.
- Three `config/round-trip.json` cases.
- `RegisteredDeviceTests` (ControllerService and AppState).
- `FakePedalScriptTests`, which runs `docs/examples/fake-pedal.py` against a
  listener on a random loopback port.

**F. Left for the maintainer.** Run the fake pedal against the real app:

1. Pick **Fake Pedal** in the Controller menu.
2. Check that a press is refused until it is allowed.
3. Check that a held press records, and that quitting the script mid-hold
   ends the capture.

The `deviceState` broadcast is #195.

# v2.27 addendum — deviceState and the plugin token (#195)

Spec #108 step 4.3.4. It builds on v2.25 and v2.26.

**A. `deviceState`.** A new server message:
`{"type":"deviceState","status","light"}`, plus a `haptic` member while a
cue plays.

- **`status`** is the app's status by its wire name.
- **`light`** is `#rrggbb` in lowercase hex. Each channel is clamped to
  0…1 and rounded to the nearest of 256 steps; a NaN channel is 0.
- **`haptic`** is `{"intensity","seconds"}`, with the intensity clamped to
  0…1 and the length to at least 0. Its numbers are written as every Double
  is.
- **Pinned by** six cases in `protocol/server-message.json`.

**B. Who gets it.** `Listener::device_state(connection, state)` sends only
to a connection that registered a device and is not closing; otherwise it
sends nothing. A text client never sees device output.

AppState's `sendDeviceStates` decides when, and with what:

- **When.** On registration and on device gone, through the derived
  update. After that, whenever the status, the slot, the light or the set
  of devices changes (memoized on all four), and on every haptic cue that
  `haptic(intensity:duration:)` plays while a registered device is in the
  slot. A cue is gated by `hapticsEnabled` like a pad's.
- **What.** The device in the slot gets `lightColor(for: status)` (the
  pad's colors, dark when `lightEnabled` is off) and the cue. Any other
  registered device gets `#000000` and no cue, like a second pad on the
  desk.

**C. The plugin token.**

- `RemoteListener.pluginToken` is 32 bytes from `SecRandomCopyBytes`, as
  hex. It is made in `init`, kept only in memory, and set on the policy with
  `Listener::set_plugin_token`.
- A hello whose token equals a non-empty plugin token authenticates like
  the listener token. It survives a start or stop, and an empty plugin
  token accepts none. Trust stays keyed by profile id, never by token
  (spec #108 notes).

**D. `PluginLauncher`.** It starts a plugin with `POWERUP_PORT` and
`POWERUP_TOKEN` set in its environment (replacing inherited ones).

- It throws `listenerStopped` when the listener isn't running.
- It throws `tokenInArguments` when an argument contains the plugin token.

Nothing in the app launches plugins yet. Installable plugins are stage 5,
and the Settings inventory is #196/#197. `docs/examples/fake-pedal.py` reads
the environment when it is given no arguments.

**E. Pinned by.**

- `listener/a-plugin-token-authenticates-and-devices-hear-their-state.json`.
- `FakePedalScriptTests`. It launches the fake pedal through
  `PluginLauncher` against an AppState and a listener on a random port, and
  checks three things:
  - the pedal mirrors idle and listening;
  - the token is in neither argv nor the saved config;
  - the launcher's refusals.

# v2.28 addendum — the plugin inventory and its write-through (#196)

Spec #109 step 4.4.1.

**A. The model.** `powerup_core::inventory::inventory(&InventoryInput)` is
a pure projection. It returns `PluginEntry {kind, id, display_name, source,
state, trusted}`.

- **Kind.** `profile` or `harness`.
- **Source.**
  - `BuiltIn`.
  - `UserFile {file_name}`: from the profiles folder's scan, which is a
    `ProfileLoad`. Kept files are passed as `UserProfile`, without the file
    body.
  - `Connection {connection}`: a registered device (v2.26).
- **State.**
  - `Failed {error}` for a file the loader skipped. Its id and name are the
    file name.
  - Otherwise `Unavailable {reason}` when the platform passed a reason for
    its key, which wins over off.
  - Otherwise `Off` when `disabledPlugins` holds its key.
  - Otherwise `On`.
- **`trusted`** is `Some` only for a registered device, read from
  `trustedDeviceProfiles`.
- **Order.** The built-in profiles in `BUILT_IN_PROFILE_IDS` order, then the
  profile files by name (kept and failed together), then the registered
  devices by connection, then the harness adapters: `claude` ("Claude Code"),
  then `acp:<agent>` for each `ACP_AGENTS` entry, named by
  `acp_agent_display_name`.
- **Keys.** An entry's key is `<kind>:<id>` (`plugin_key`). One key covers a
  profile id wherever it came from, a file and a connection both.

**B. Write-through.**

- `set_plugin_enabled(config, key, enabled)` and `set_device_trusted(config,
  profile_id, trusted)` return the configuration with `disabledPlugins` or
  `trustedDeviceProfiles` changed. Each list stays sorted, without repeats,
  and an empty key or id changes nothing.
- The new config key `disabledPlugins` is written only when it isn't empty,
  between `deviceMappings` and `effort`. It reads like
  `trustedDeviceProfiles`.
- Swift reaches both through `AppConfig.setPlugin(_:enabled:)` and
  `setDeviceTrust(_:trusted:)`. The v2.26 trust switch now writes through
  `setDeviceTrust`.

**C. The macOS projection.** `AppState.pluginInventory` passes:

- the config's two lists;
- `ProfileLibrary.profiles` and `problems`;
- `registeredDevices`, which is now `@Published`;
- no unavailable plugins, since macOS runs all of them.

**D. Pickers read the same state.** Off means "hidden from pickers". It
never stops a device that is in use. `ViewLogic` holds the filters:

- **`pickableControllers`.** The Controller menu drops connected pads whose
  profile is off, except the pinned one.
- **`shownMappingProfiles`.** The mapping window's tabs drop off profiles,
  except the one in use or picked. A registered device's profile gets a tab
  while it is the Controller.
- **`shownHarnessKinds`.** `acp` is shown while any ACP agent is on, and
  the selected kind always.
- **`shownACPAgents`.** The agents that are on, and the selected one
  always.

**E. Pinned by.**

- `Tests/Fixtures/device/plugin-inventory.json` (9 cases) and
  `plugin-write-through.json` (7 cases), played by
  `rust/powerup-core/tests/inventory.rs` and `PluginInventoryTests`.
- Two `config/round-trip.json` cases.
- `PluginInventoryTests` for AppState and the pickers.

The Settings → Plugins section that shows the list is #197.

# v2.29 addendum — Settings → Plugins (#197)

Spec #109 step 4.4.2. It builds on v2.28.

**A. The tab.**

(**Placement superseded by v2.72 G**: Plugins is a drawer opened from the
footer nav, not a tab; what it shows is kept.)

Settings gains a **Plugins** tab, after Devices. It renders
`AppState.pluginInventory` in `ViewLogic.pluginGroups` order: "Profiles",
then "Harnesses", leaving out an empty group. Each row shows:

- the display name;
- the source from `pluginSource`: "Built in", "Profiles folder · <file>" or
  "Registered by a connected script · connection <n>";
- an on/off switch that writes through `AppConfig.setPlugin`. It is disabled
  when `pluginProblem` gives a reason: "Unavailable on this Mac: …" or
  "Didn't load: …", shown in the danger color and selectable;
- for a registered device, a "May start the microphone" switch through
  `setDeviceTrust`.

The Profiles group starts with the profiles folder's path, a **Show
Folder** button (it creates the folder if missing) and **Rescan**
(`ProfileLibrary.rescan()`).

**B. Copy.** The words are the glossary's: plugin, profile, harness,
Controller. The intro says the list is not a store (spec #109 notes).

**C. Pinned by** `PluginInventoryTests` (the row text, the grouping, a
failed file's error, a toggle hiding a profile from the mapping tabs, trust
only on registered devices).

**D. Left for the maintainer.** The view itself is checked by hand:

1. Drop a broken `.json` in the profiles folder and press Rescan. Check
   that its error shows.
2. Turn Xbox off. Check that its tab leaves the mapping window and that an
   Xbox pad leaves the Controller menu unless it is pinned.

# v2.30 addendum — platform adapter traits, mocks and the Windows skeleton (#164)

Spec #102 step 3.1.1. Native Windows is assumed until spikes S4, S5 and S6
say otherwise (the maintainer's decision, 2026-12-22).

**A. The traits.** `powerup_core::platform` defines one trait per adapter,
each documented with the macOS rule it mirrors:

- `ControllerHost`: `connected`, `poll` → `ControllerEvent`, `set_light`
  and `rumble`.
- `AudioInput`: `devices`, `start(device, rate)` and `stop` → samples.
- `SpeechRecognizer::transcribe`.
- `SpeechSynthesizer`: `voices`, `speak`, `stop` and `is_speaking`.
  (v2.66 A adds the default methods `outputs` and `set_output`.)
- `Injector`: `perform(steps, target)` and `shift_held`.
- `ProcessHost`: `resolve`, `spawn`, `write`, `terminate` and `poll`. A
  write to a gone child is an error, never a signal.
- `SocketHost`: the listener's sockets and timers.
- `HookInstallerHost`: the settings path, read, write and the relay
  command.
- `ModelStore`: `models`, `download` with progress, and `path`.

Errors are `PlatformError::{Unsupported, Failed}`.

**B. The rules on top** (`platform::drive`):

- **`light_color(status, light_enabled)`** is the status color table,
  moved from `AppState.applyLight`. macOS now calls it through
  `CoreBridge.statusLightColor`.
- **`show_status`** lights the controller in the slot and darkens every
  other connected one (ADR 0013).
- **`rumble_active`** sends a cue to the slot only, when haptics are on, and
  clamps it.
- **`typing_plan(text, submit)`**: line breaks are flattened (HK-198), then
  `ClearModifiers`, then one `Unit` per UTF-16 unit, then Enter when
  submitting, then `RestoreModifiers`. Text that is empty once flattened
  types nothing.
- **`key_plan(key, with_shift, shift_held)`** presses Shift around the key
  only when it isn't held.
- **`carry_out_listener_effects`** runs the listener's socket effects on a
  `SocketHost` and returns the app's effects.

**C. Mocks.** `platform::mock` has one mock per trait. Each records
`Call`s and replays scripted events, so logic tests never touch hardware.

- `tests/platform.rs` drives the rules through them. CI's Rust job runs it
  on macOS, Windows and Linux.
- `status/light-color.json` pins the color table in both languages.

**D. The Windows crate.** `rust/powerup-platform-windows`:

- **Stubs.** One stub per trait (`WindowsControllers`, …), each answering
  `Unsupported` until its ticket lands (#165–#170).
- **`devices`.** It lists microphones and speakers (winmm) and HID game
  controllers (SetupAPI and HID, usage page 1, usage 4 or 5). It is
  stack-neutral, so it holds whatever S4 picks. It is `Unsupported` off
  Windows.
- **`powerup-dev devices`.** The developer harness prints the lists, with
  each pad's ids and its likely profile.
- **Dependencies.** Its only one is `windows-sys` 0.61.2, already in the
  lockfile, and only on `cfg(windows)`.
- **CI** runs the harness on the Windows runner.

**E. Left for the maintainer.** Run `cargo run -p powerup-platform-windows
--bin powerup-dev -- devices` on the Windows 11 machine with a DualSense
over USB, then over Bluetooth. Record the output in the PR: it should list
the pad with profile `dualsense`.

# v2.31 addendum — the Windows controller adapter (#165)

Spec #102 step 3.1.2.

**A. One id rule.** `slots::connection_identity(kind, name, taken)` is
the rule from `ControllerService.connectionIdentity`, unchanged: the id is
`<kind>/<name>`, or `<kind>/<name>#N` with picker name "<name> N", using
the lowest free N from 2.

- macOS now calls the core's version.
- `device/connection-identity.json` pins the rule in both languages.

**B. Wire formats in the core** (`platform::gamepad`). These are pure
functions over bytes, tested without a pad, with the layouts of Linux's
`hid-playstation`:

- **`dualsense_pressed(report)`** returns the held controls in profile
  order. It reads three report shapes:
  - the USB report `0x01` (64 bytes);
  - the Bluetooth full report `0x31`;
  - the Bluetooth short report.

  The d-pad hat's diagonals hold two directions. L2 and R2 use the pad's
  own digital bits, which play the part `isPressed` plays on macOS.
- **`dualsense_output_report(transport, sequence, light, rumble)`** builds
  the USB report `0x02` or the Bluetooth report `0x31`. The Bluetooth one
  carries the 4-bit sequence and a CRC-32 over `0xA2` and its first 74
  bytes. Every report carries both the light and the motors, so a rumble
  never resets the light.
- **`xinput_pressed(buttons, lt, rt)`** reads the triggers past XInput's
  threshold of 30. `guide` is not in XInput's public state.
- **`ControlTracker`** turns repeated reports into presses and releases,
  releases first. `release_all` is for a pad that goes away mid-press.

**C. The Windows adapter** (`WindowsControllers`, `ControllerHost`):

- **DualSense** pads, over USB and Bluetooth, use raw HID.
  - Each pad has a reader thread on its own handle and a second handle for
    output, since a synchronous handle serializes its I/O.
  - On Bluetooth, the adapter reads the calibration feature report `0x05`,
    which turns on full reports.
  - Rumble stops when its time is up, at the next `poll`.
- **Xbox** pads use XInput: the rumble motors only, since an Xbox pad has
  no light.
- **The rescan** runs once a second.
- **Order.** Pads are listed most recently connected first.
- **Other HID gamepads** are listed by `powerup-dev devices` but not
  driven. Spike S4 decides whether SDL3 or gilrs replaces this; whatever it
  picks keeps B.

**D. The harness.** `powerup-dev controller [seconds]` prints every
control of every pad. Like the app:

- the slot is Automatic;
- the pad in the slot drives the hold rule with the default layout;
- its light follows the status, and it rumbles (0.5 for 0.05 s) when a
  capture begins;
- every other pad is printed as inert.

CI runs `controller 0` on the Windows runner.

**E. Left for the maintainer.** On the Windows 11 machine, run
`powerup-dev controller`. Check:

- a DualSense over USB, then over Bluetooth: every control prints with
  its id;
- holding Cross turns the light red and rumbles once, and releasing it
  turns the light back to green;
- a second pad prints as inert and stays dark.

# v2.32 addendum — the Windows injector (#166)

Spec #102 step 3.1.3. This addendum amends v2.30 B.

**A. The clear can keep Shift.** The step is now
`KeyStep::ClearModifiers { keep_shift }`.

- `key_plan` sets `keep_shift` for Shift+Tab while the person holds
  Shift. An injector that really lifts modifiers, as Windows does, would
  otherwise release that Shift and send a plain Tab.
- macOS already behaves this way: it sets the flags to Shift alone.
- `typing_plan` never keeps Shift.

**B. From plan to key events** (`injector::inputs_for`, pure and tested on
every OS):

- **ClearModifiers** lifts each held modifier among left/right Ctrl, Alt,
  Win and Shift. If Alt or Win is among them, the unassigned key `0xE8` is
  pressed first, so lifting them alone opens neither the Start menu nor a
  menu bar.
- **RestoreModifiers** presses back what was lifted, in reverse order.
- **Unit** is a `KEYEVENTF_UNICODE` down and up. A 2 ms pause comes every
  20 units, never inside a surrogate pair.
- **Key** waits 50 ms after text, as macOS does before Enter.
- **Extended keys.** Right Ctrl, right Alt and both Win keys carry
  `KEYEVENTF_EXTENDEDKEY`.

**C. `WindowsInjector`** reads the held modifiers with `GetAsyncKeyState`
and sends one `SendInput` per chunk.

- **Errors.** A short send is UIPI refusing an elevated window, and gets a
  friendly error.
- **`InjectionTarget::App(name)`** brings forward the first visible window
  whose program name (without `.exe`) or title contains the name, ignoring
  case. A key event comes first, as foreground permission needs, and
  joining the foreground thread's input is the fallback. If it isn't found
  or won't come forward, the error is friendly.
- **Escape** clearing remote turns stays the core's; the injector only
  types it.

**D. Tests.**

- `tests/typing.rs` plays `text-safety/line-breaks.json` through
  `typing_plan` and `inputs_for`, with and without Enter.
- `tests/typing_window.rs` is Windows only. It opens its own edit box and
  types "a😀b 中文\r\n𝄞 ok" through `SendInput`, then types "ca" with
  Ctrl held. It asserts that the text arrives whole, flattened, and not
  turned into shortcuts.
  - It never types unless its own window is in front.
  - On CI, failing to come to the front fails the test.

**E. The harness.** `powerup-dev type [--app NAME] [--no-enter] [TEXT]`
types a mixed-language default plus Enter.

**F. Left for the maintainer.** Run `powerup-dev type --app
WindowsTerminal` and check that the line arrives whole and is submitted.
Then run `powerup-dev type` while holding Ctrl, with Notepad in front: the
text stays text.

# v2.33 addendum — Windows hooks: installer host, hook relay, loopback sockets (#167)

Spec #102 step 3.1.4. This addendum amends v2.30 A's `SocketEvent`.

**A. One merge, any registration.** `hooks::Registration { command,
legacy }` names what PowerUp's entries run.

- `Registration::script(path)` is macOS's quoted script, with its legacy
  unquoted path.
- `Registration::relay(program)` is Windows's.
- `register_edit`, `unregister_edit`, `is_registered` and
  `registration_state` are the old functions with the registration as a
  parameter. The old functions are wrappers over them, so macOS and every
  `hooks/` fixture are unchanged.
- `registration_state` compares the file the command reads (the script,
  or the relay configuration) with the expected body, byte for byte.

**B. The Windows command.** `relay_command(program)` returns
`"C:/…/powerup.exe" hook-relay`: double quotes and forward slashes, which
mean the same in Git Bash and in `cmd`.

- A path containing `"`, `$`, a backtick, `%`, `!` or a control character
  is refused with a friendly "move PowerUp" message. Either shell would
  still expand those characters.
- The port and token live in the relay configuration
  (`%LOCALAPPDATA%\PowerUp\hook-relay.json`), never on the command line.
  `relay_config_body(port, token)` is one compact JSON line with the port
  clamped. `parse_relay_config` refuses an empty token or port 0.

**C. The relay** (`hook_relay`): `hook-relay` reads the event from stdin.

- It hands the event to a detached copy of itself, `hook-relay --post
  --config <path>`, then exits 0 at once.
  - The copy is detached with `DETACHED_PROCESS`,
    `CREATE_NEW_PROCESS_GROUP` and `CREATE_NO_WINDOW`.
  - Its stdout and stderr are null, so Claude never waits on its pipes.
- The copy sends `POST /event` to 127.0.0.1 with `X-PowerUp-Token`, as the
  macOS script's curl does, and gives up after 1 s.
- Every failure is silent.

**D. The installer host** (`WindowsHookHost`). Its settings, relay
configuration and program paths are all fields, so tests never touch the
real `%USERPROFILE%\.claude\settings.json`.

- Install writes the relay configuration, then merges.
- Uninstall removes PowerUp's entries and the configuration.
- Every write follows macOS's steps:
  1. a numbered `settings.json.powerup-backup-N`;
  2. the core's compact JSON indented string by string, so no number or
     escape is re-spelled;
  3. an atomic rename.

**E. The loopback socket host** (`LoopbackSockets`, which `WindowsSockets`
is an alias for) uses `std::net` only, so it runs on every OS.
*(Amended by v2.68, #288: on Windows the bind is made with WinSock calls
and `SO_EXCLUSIVEADDRUSE`, and a stream PowerUp lets go of first is reset;
a closed connection waits for its peer to close first on every OS.)*

- Accept, read, flush, close-after-flush, deadlines and the bind retry are
  all non-blocking and driven by `poll`.
- Accepted streams wait in a queue for the policy's `Admit` or `Refuse`.
- `SocketEvent::Failed` now carries a `BindError`, so a taken port is
  `AddressInUse` and the policy retries it. The new
  `SocketEvent::RetryFired` reports a due retry.
- `drive::listener_step(listener, event)` feeds a socket event to the
  policy.

**F. Tests** (`tests/hooks.rs`, on every OS):

- the installer against a sandboxed file: foreign hooks kept, a backup
  taken, state, removal, and a refused path;
- the built `powerup-dev hook-relay` returns in under 2 s, and its
  detached copy's Stop event reaches the core listener through
  `LoopbackSockets` on a free port, never the default;
- a wrong token is never delivered;
- a taken port reports `AddressInUse`.

**G. The harness.** `powerup-dev hooks install|uninstall|status
[--settings PATH] [--port N]`, `powerup-dev listen [seconds]` and
`powerup-dev hook-relay`.

**H. Left for the maintainer.** On the Windows 11 machine:

1. Run `powerup-dev hooks install`.
2. Run `powerup-dev listen`.
3. Run one Claude turn in Windows Terminal.

The log should show UserPromptSubmit, then Stop. Afterwards run
`powerup-dev hooks uninstall`. Whether Claude Code on Windows runs hook
commands through Git Bash or `cmd` was not checked here; B is written to
work under both.

# v2.34 addendum — the process host and the Claude driver (#168)

Spec #102 step 3.1.5. This addendum amends v2.30 A's `ProcessHost`.

**A. Resolution** (`platform::resolve`, pure and tested on every OS).
`program_candidates(program, environment, windows)` lists the places to
look, in order; the host takes the first runnable one.

- **Windows:**
  1. each PATH folder, with every PATHEXT extension (cmd's default when
     PATHEXT is unset), or with the name as given when it already has an
     extension;
  2. the native installer's `~\.local\bin`;
  3. npm's `%APPDATA%\npm` shim;
  4. the local install `~\.claude\local`.

  Steps 2 to 4 try `.exe`, then `.cmd`. The current folder is never
  searched.
- **Elsewhere:** PATH, then macOS's install places.
- `is_batch_file` marks the npm shims (`.cmd`, `.bat`).
- The macOS login-shell lookup has no Windows counterpart.

**B. `ProcessHost::close_stdin(process)`** is new, for the adapter's
`CloseStdin`.

**C. `StdProcesses`** uses `std::process` and is portable;
`WindowsProcesses` is an alias for it.

- Each pipe has its own reader thread. An exit is reported once both pipes
  have drained, so the last lines always come first, or after 2 s if a
  grandchild holds them open. *(Amended by v2.69, #287: on Windows each
  child runs in its own Job Object, so terminate and drop end its whole
  tree and the pipes close at once; the 2 s grace is left for a child
  that exits on its own, and for a child with no job.)*
- Batch files go through `std`'s own `cmd.exe` handling, with its
  argument escaping for batch files; nothing is quoted by hand.
- Windows children get `CREATE_NO_WINDOW`.
- Rust ignores SIGPIPE, so a write to a gone child returns an error,
  never a signal.

**D. `platform::claude_driver::ClaudeDriver`** is `ClaudeService`'s job for
every platform but macOS. It carries out the Claude adapter's effects on
any `ProcessHost`:

- **ResolveBinary.** The override is used when it names a file. Otherwise
  the host resolves `claude`.
- **Spawn.** It sets `through_shell` from `is_batch_file`.
- **Writes and stdin.** It writes stdin, reports failed writes through
  `stdin_write_failed`, closes stdin, and runs the grace kill at `poll`.
- **Output.** Stdout goes through a per-process `LineBuffer`, then
  `events_from_line`, then `stdout_event`, and the last line is flushed
  at exit.
- **Exit.** It calls `terminated` with the trimmed last 500 characters of
  stderr.

The adapter decides everything; a missing CLI is the core's "claude CLI
not found — set the path in Settings".

**E. Tests.**

- **Core** (`tests/claude_driver.rs`, mocks):
  - a missing CLI spawns nothing and gives the friendly error;
  - a prompt queued while the binary resolves is written once the
    process is up;
  - a reply split mid-line, and an unflushed last line, both arrive;
  - an unclean exit shows its stderr;
  - a write to a gone child is reported.
- **Windows crate** (`tests/claude_session.rs`, every OS, Python fake CLI,
  never a real `claude`):
  - the fake is found on a PATH holding only a sandbox folder with a
    space in its name; on Windows it is an npm-style `claude.cmd` run
    through `cmd.exe`;
  - a prompt in, a streamed reply out;
  - the argv the fake received equals `launch_arguments` exactly;
  - after a live `set_model`, the next turn reports the new model;
  - stop ends the session.

**F. The harness.** `powerup-dev claude [--model M] [--claude PATH] [--cwd
DIR]`: each line typed is a prompt, `/model NAME` changes the model live,
and `/quit` ends the session.

**G. Left for the maintainer.** On Windows, with Claude Code installed by
npm or the native installer, run `powerup-dev claude` and:

1. send a prompt and watch the reply stream;
2. run `/model sonnet` and send again: the next turn's model is the new
   one;
3. rename the CLI out of the way and run again: the friendly not-found
   message appears.

# v2.35 addendum — Windows speech capture, recognition and the model store (#169)

Spec #102 step 3.1.6. The engine is whisper.cpp's `whisper-cli`, one
process per utterance, as spike S5 measures it. If S5 picks the platform
recognizer instead, only the `SpeechRecognizer` implementation changes.

**A. The rules** (`platform::voice`, pure and tested on every OS):

- **`capture_outcome`.** An empty or blank transcript is `NothingHeard`:
  play `ERROR_HAPTIC` (0.9 for 0.06 s, twice, 0.14 s apart, as in
  `AppState.errorHaptic`) and send nothing. Any other transcript is
  `Send`, trimmed.
- **`long_enough`.** Under 0.3 s of audio, the engine never starts.
- **`to_capture_rate`.** Channels are averaged and the audio resampled
  linearly to 16 kHz.
- **WAV.** `pcm16_wav` writes mono 16-bit PCM; NaN is written as silence.
- **`whisper_arguments`** are the spike's: `-m -f -l -t -nt -otxt -of`,
  plus `--prompt`. `whisper_language("zh-CN")` is `zh`; a blank locale
  means `auto`.
- **`clean_transcript`** removes whisper's `[…]` and `(…)` markers
  (`[BLANK_AUDIO]`, `(silence)` and the like), then joins the lines and
  collapses spaces.

**B. `WhisperRecognizer`** (portable; `WindowsRecognizer` is an alias):

- It writes the 16 kHz WAV to the scratch folder and runs the CLI with no
  window. Stdout and stderr are each drained by a thread while it waits.
- A run past the timeout (30 s by default) is killed and reported. A
  failed run reports its last stderr line.
- It reads `<prefix>.txt`, then deletes the WAV and the text.
- A missing model says to download it; it is never fetched on its own.

**C. `CurlModelStore`** (portable; `WindowsModels` is an alias):

- The catalog offers `base` (about 148 MB) and `small` (about 488 MB)
  from whisper.cpp's model repository.
- `remote_size` asks the server for the real size (a HEAD request, the
  last `Content-Length` after redirects), so it can be shown before
  anything downloads.
- `download` runs only when called. It runs `curl -fsSL --retry 2` into a
  `.part` file and reports `(done, total)` every 200 ms from the file's
  size. It keeps the model only when the byte count matches; otherwise
  the `.part` is removed and the error is friendly.
- The models live in `%LOCALAPPDATA%\PowerUp\models`. curl ships with
  Windows 10 and later, so no TLS code is linked.

**D. `WindowsAudioInput`** (Windows only):

- winmm waveIn records 16 kHz mono 16-bit from `wavein:N` or the default
  device, with `WAVE_MAPPED` so the driver converts the format.
- A thread keeps ten 100 ms buffers queued and collects them in order.
- Stop runs `waveInStop`, then `waveInReset`, drains the last buffers in
  order, unprepares and closes.

**E. Tests** (`tests/speech.rs`, every OS, a Python fake `whisper-cli`,
never a real engine or model; on Windows the fake sits behind a `.cmd`
shim):

- 1 s at 48 kHz is resampled, and the transcript comes back cleaned.
- 300 KB of stderr is drained without a hang.
- The argv carries `-l zh`.
- No temporary files are left behind.
- A tap never starts the engine and is `NothingHeard`.
- A hung engine is killed at the timeout.
- A missing model gives a friendly message.
- The store, against a local HTTP server: the size comes first, progress
  rises from `(0, n)` to `(n, n)`, and the model shows as installed. A cut
  download leaves nothing behind.

**F. The harness.** `powerup-dev models [download ID]` shows the size and
asks before downloading. `powerup-dev dictate [--device UID] [--model ID]
[--whisper PATH] [--language L]`: Enter starts and stops, then it prints
the transcript and the time it took, or "nothing heard".

**G. Left for the maintainer** (with S5's kit):

1. Run `powerup-dev models download small`: the size shows, then the
   progress.
2. Run `powerup-dev dictate --whisper <whisper-cli.exe>` and say one of
   the corpus's mixed Chinese-English sentences: it should be
   transcribed within S5's budget (median under 2.5 s).
3. Press Enter twice without speaking: it says "nothing heard".

Where `whisper-cli.exe` comes from in the shipped app (bundled or
downloaded) is the release tickets' call (#182–#184).

# v2.36 addendum — Windows text to speech and the hardware checklist (#170)

Spec #102 step 3.1.7, the last Windows adapter. Every adapter of
`powerup-platform-windows` is now real, and the `stubs` module is gone.

**A. The rules** (`platform::speaking`, pure and tested on every OS):

- **`sapi_rate`** maps `ttsRate` (AVSpeechUtterance's 0 to 1, where 0.5 is
  normal) linearly onto SAPI's -10 to 10: 0.5 → 0, 0.6 → +2, 0 → -10,
  1 → +10. Values outside the range are clamped, and NaN is 0.
- **`pick_voice`** follows macOS's `TTSService.resolveVoice`. The language
  is the core's `voice_language` decision.
  - The chosen voice wins when it is installed and speaks that language;
    otherwise the first installed voice that does; otherwise `None`, the
    system default.
  - For Chinese, a voice for the text's script region wins: CN or SG for
    simplified, TW, HK or MO for traditional.
- **`is_traditional_chinese`** counts 40 common characters written
  differently in the two scripts. It stands in for macOS's
  NLLanguageRecognizer choice, which exists only to pick the region; a
  tie is simplified.

**B. `ProcessSynthesizer`** (portable; `WindowsSynthesizer` is an alias,
and `::windows()` its default):

- Each utterance is one process, so stopping mid-sentence is killing it.
  A new `speak` stops the one playing first, and blank text says nothing.
- The text goes in on stdin. The voice and rate go in the
  `POWERUP_TTS_VOICE` and `POWERUP_TTS_RATE` environment variables. The
  script is a constant sent as `-EncodedCommand`, so no spoken text is
  ever quoted onto a command line.
- On Windows the script is PowerShell with System.Speech: `SelectVoice`
  (an unknown name keeps the default), `Rate`, the default output, then
  `Speak`. The voice list is a second constant script that prints
  `name<TAB>culture` lines for the enabled voices.
- `is_speaking` reaps the child through `try_wait`. The child sits in a
  Mutex so `&self` can do that.
- Routing to the Output slot's device is not in this step. SAPI speaks on
  the default output, and the app step (3.2) decides the routing.
  (Superseded by v2.66 B: a picked speaker routes through `SAPI.SpVoice`.)

**C. Tests:**

- `tests/speaking.rs`, on every OS, uses a Python fake speaker. It checks
  that text with quotes, `$` and CJK arrives byte for byte, that the voice
  and rate arrive (0.6 → `2`), that a new utterance cuts off the old one,
  that `stop` doesn't wait for the sentence, and that blank text is
  nothing.
- On the Windows runner, real SAPI lists at least one voice, then starts
  and stops.

**D. The harness:**

- `powerup-dev voices` lists the installed voices.
- `powerup-dev say [--voice NAME] [--rate R] TEXT | --demo` speaks in the
  voice `pick_voice` chooses; `--demo` speaks an English sentence, then a
  Chinese one. Enter stops it mid-sentence and prints how long it played.
- `powerup-dev claude` also takes `/interrupt` now.

**E. The hardware checklist** for 3.1.2 to 3.1.7 is
`docs/research/windows-hardware-checklist.md`. It starts with a versions
table, built from `collect-versions.ps1` plus the controller firmware,
microphone, whisper and claude versions. Then each ticket's steps follow,
each with the expected result and a blank for the observed one. The
maintainer fills it in on Windows hardware and posts it to #102.

# v2.37 addendum — the Tauri app: scaffold, typed IPC, transcript (#171)

Spec #103 step 3.2.1, under ADR 0007 (Tauri v2, one UI for Windows and
Linux) and ADR 0012 (the core as a library, a UI per OS).

**A. The crate.**

- `rust/powerup-app` is Tauri 2.13. Its binary is `powerup`, its
  identifier `com.powerup.claudepad`, the product's stable id.
- It links `powerup-core` and the platform crate.
- It is a workspace member but not a default one: the core's CI job and
  plain `cargo test` need no web view toolkit, and the new `Tauri app` CI
  job builds, lints and tests it on macOS, Windows and Ubuntu (WebKitGTK
  4.1).
- Tauri brings five MPL-2.0 crates: `cssparser`, `cssparser-macros`,
  `selectors` and `dtoa-short` (Servo's, at build time), and `option-ext`.
  They are allowed crate by crate in `deny.toml`, on the same reasoning as
  uniffi.

**B. The IPC.**

- The web view can call two commands, `command(UiCommand)` and
  `snapshot() -> Snapshot`, and hear one event, `ui-event` (`UiEvent`).
  Its capability allows only listening for events.
- A `UiCommand` is one of:
  - `intent{name, text?}`: a core intent by its Swift case name. Unknown
    and not-yet-wired names do nothing.
  - `answerPermission{allow}`
  - `adoptProject{path}`
- A `UiEvent` is one of:
  - `entry{entry}`: a bubble was added.
  - `transcript{entries}`: the scrollback was replaced.
  - `live{text}`: the streamed reply so far; empty clears it.
  - `status{status}`: the pill, harness state, model chip, effort,
    permission mode, control mode, session id, cost (when reported) and
    project folder.
  - `permission{pending?}`
- **The web view opens no socket.** The CSP is `default-src 'self'`,
  `script-src 'self'`, `connect-src ipc: http://ipc.localhost`, and none
  for objects and frames. `tests/no_socket.rs` pins the CSP and scans
  `ui/` for network APIs and `innerHTML`.

**C. The runtime** (`runtime::Runtime<P: ProcessHost>`) is AppState's
`execute` for this app:

- The session's effects run in order. Adapter events that an effect
  produces at once go back into `SessionMachine::harness_event` before the
  rest. A send to a stopped harness calls `send_refused`.
- `DeferEffortRestart` runs at the end of the delivery, and the status
  event is sent only when it changed.
- Config changes are applied as `applyConfigChange` applies them, then
  saved.
- Bubbles are trimmed, empty ones dropped, and the window keeps at most
  800. They are appended to the project's JSONL transcript in the core's
  format, and restored at launch and on a project change, with the macOS
  marker.
- ACP, speech, haptics, remote mode and summaries come with their tickets.
  Until then an ACP start says so in an error bubble.
- `ClaudeDriver` gains `set_permission_mode`.

**D. The store.**

- Windows: `%APPDATA%\PowerUp\config.json` and `transcripts\`.
- Linux: `$XDG_CONFIG_HOME/PowerUp` (else `~/.config/PowerUp`).
- Any other OS (a developer's Mac): `PowerUp (Tauri dev)`, never the
  macOS app's folder.
- A corrupt config is copied to `config.corrupt.json` before the defaults
  are used.
- On a Mac, build with `TAURI_CONFIG='{"identifier":"com.powerup.tauri-dev"}'`
  so the web view's data stays apart from the macOS app.

**E. The front end** is static files in `ui/`: no framework, no build
step, no npm dependencies.

(**Placement superseded by v2.72 A and E**: the window is the Device first
window and Settings is a drawer, not an overlay.)

- `view.js` holds the pure rules, tested with `node --test "ui-tests/*.test.js"`:
  - the event reducer, with the 800-bubble cap
  - the macOS status labels
  - the five bubble kinds
  - the header chips, with cost shown only when reported
  - send enablement
  - Allow, then Confirm once armed
  - Enter sends except during IME composition (`isComposing`, keyCode
    229)
- `app.js` renders it with `textContent` only.
- The look is the macOS Theme's colors.

**F. Tests:**

- `tests/ipc.rs`, against `MockProcesses`: a prompt streams into the
  transcript; a missing CLI gives an error bubble and a refused send;
  intents reach the harness while unknown ones do nothing; a project's
  history is restored across runs; a bad folder is an error bubble.
- `src/store.rs` and `src/ipc.rs` have their own unit tests.

**G. Left for the maintainer:** on Windows, run
`cargo run -p powerup-app --release`, choose a folder and send a prompt.
The reply should stream into the window (spec acceptance "streamed replies
from a real session on Windows").

# v2.38 addendum — the Tauri app: prompt box, mic, push-to-talk banner, shortcuts (#172)

Spec #103 step 3.2.2.

**A. The IPC** gains:

- the command `toggleVoice{mode: draft|send}`
- the events `voice{voice: {mode?, transcribing}}` and `dictated{text}`
- `voice` in the snapshot

**B. The runtime** (`Runtime<P, A: AudioInput = NoAudio>`) follows
macOS `toggleVoiceCapture`:

- **A press while a capture runs stops it, whatever its mode.** The
  session sees `EndVoiceCapture`, the samples become a `TranscribeJob`,
  and the state turns to "transcribing".
- **Otherwise a press starts a capture**, but only when input can go
  somewhere (`can_accept_input`: a project folder, or remote mode) and
  nothing is still being transcribed. The session sees
  `BeginVoiceCapture` (which disarms a pending Confirm). The microphone
  is the Input slot's (`audioInputUid`) at 16 kHz. A failed start is an
  error bubble.
- **The pill reads Listening while a capture runs.**
- **The recognizer runs off the runtime's lock** in its own thread, so
  replies keep streaming. Its answer comes back through
  `transcribed(mode, result)`:
  - draft words become `dictated`
  - send words are `SendPrompt`
  - nothing heard is `ErrorHaptic` only (v2.35)
  - an error is an error bubble
- **`voice::find_engine`** looks for `whisper-cli` next to the app first,
  then on PATH, and uses the `small` model, then `base`, from the curl
  store. When one is missing it says which, plainly. Nothing is ever
  downloaded on its own.

**C. The front end** (`view.js`, `node --test`):

- `canAcceptInput`
- `micEnabled`: stop always works; start needs input to have somewhere
  to go and no transcription running.
- `micHelp` and `voiceBanner`: the macOS copy with Ctrl, plus a
  "turning what you said into text" state. Whisper gives no partial
  transcript, so the banner shows the listening hint, then that state.
- `mergeDictation`: words go after the typed text, with one space unless
  it ends in a space or newline (macOS `beginDraftCapture`).
- `emptyTranscriptPrompt`
- `shortcutFor`: macOS `keyboardCommand` with Ctrl for ⌘. Ctrl+D
  dictates, Ctrl+Shift+D talks, Ctrl+N starts a new session, Ctrl+Enter
  sends, and Ctrl+, is reserved for Settings. Alt or Super makes a chord
  not ours, and shortcuts are ignored during IME composition.

**D. Tests:**

- `tests/voice.rs`, against `MockAudioInput`: both modes, the Input
  slot's device and rate, the job taken once, draft words that send
  nothing, a send capture that is sent, nothing heard doing nothing, no
  start without a project or while transcribing, a microphone that won't
  start, and a recognizer error.
- `voice.rs` unit tests: the engine beside the app wins, `small` is
  preferred, and missing pieces are named.

**E. Docs:** `docs/windows-linux.md` covers the preview app's build,
shortcuts and dictation setup; `docs/voice.md` points to it.

**F. Left for the maintainer:** on Windows, with `whisper-cli.exe` beside
`powerup.exe` and the `small` model downloaded, press Ctrl+D, speak, press
Ctrl+D, check the words, then send. Then do the same with Ctrl+Shift+D.

# v2.39 addendum — the Tauri app: header chips, permission banner, bubble kinds (#173)

Spec #103 step 3.2.3.

**A. The view rules stay in each UI (v2.11 C), with one shared table.**
`Tests/Fixtures/view/` holds the header chips (mode, controller, effort,
permission mode, cost) and the permission banner (line, Allow/Confirm,
legend). The macOS app's ViewLogic plays it (`ViewFixtureTests`), and so
does the Tauri app's view.js (`ui-tests/view-fixtures.test.js`, which fails
when a table has no rule there). `cargo test` only loads the tables
(`tests/fixtures.rs`).

- ViewLogic gains `modeChip`, `effortChip` and `permissionChip`, moved out
  of MainView unchanged. They return a `ChipTint` role rather than a
  SwiftUI colour, so ViewLogic still imports only Foundation (HK-382).
- view.js's `costString` uses `printfFixed`: the exact binary value
  rounded, with an exact tie going to even, as `String(format: "%.4f")`
  writes it. `toFixed` would take the larger of a tie: 0.03125 would read
  $0.0313 instead of $0.0312. A fresh Claude session shows $0.0000; a
  harness that reports nothing hides the chip.

**B. IPC.** `UiStatus` gains:

- `costUsd` (always a number), `reportsCostUsd` and `totalTokens`
- `harnessKind` and `acpAgent`
- `remoteTargetKind`, `remoteWorkspace` and `remoteApp`
- `controller{name, connected, isDualSense, pinnedAwayNote}`, which stays
  empty until controllers reach this app

`Runtime::harness_event` delivers one harness event as `poll` does. The
ACP adapter will use it; today it is how the tests reach a permission
request, which the Claude adapter never emits (HK-092).

**C. The window:**

(**Placement superseded by v2.72 A**: the header becomes the status header
and the session strip; the banner sits under them, and inside an open
drawer (F.4).)

- **Header.** The project, mode and controller chips, then the status
  pill, then the model, effort, permission and cost chips, each tinted by
  its role.
- **Permission banner.** macOS's line, legend and Allow/Confirm. Arming is
  the core's (`answer_pending_permission` goes through Approve).
- **Bubbles.** The five kinds drawn as `TranscriptBubble` draws them:
  - user: right-aligned, with the time
  - assistant: with the avatar, inline Markdown and the time
  - tool: a row of name and detail, split as `ToolRow` splits it
  - system and error: centred notes

  The live reply streams into an assistant bubble with the typing dots.
- **Inline Markdown** (`inlineMarkdown`) is one level of strong,
  emphasis, code, strikethrough and links, with whitespace kept. Every
  run is set as `textContent`. A link shows its address as a tooltip and
  is not followed, because following it would load the page in place of
  the app. (Superseded by v2.64 C: a web link opens in the default
  browser, through the app, never as an `<a href>`.)

**D. Tests:**

- `tests/permission.rs`: a destructive request takes a second Allow;
  another intent disarms it; Deny clears it; an ordinary request takes
  one Allow.
- view.js: the six shared tables, `printfFixed` ties, the header layout,
  inline Markdown and tool lines.
- Swift: `ViewFixtureTests`.

**E. Left for the maintainer.** A destructive request showing Confirm on
the second press needs an ACP agent, which reaches the Tauri app in a
later step. Until then, the runtime tests and the macOS app cover it.

# v2.40 addendum — the Tauri app: Settings, the Controller slot, spoken replies (#174)

Spec #103 step 3.2.4.

**A. The runtime drives every slot.** It is now
`Runtime<P, A = NoAudio, C = NoControllers, S = NoSpeech>`, built from a
`Platform { processes, audio, controllers, speech }`.

- **Main.** Every OS gets `WindowsControllers`. Windows gets
  `ProcessSynthesizer` and other systems `NoSpeech`; Linux brings its own
  adapters in step 3.3.
- **Controller slot.**
  - The slot comes from `controllers.connected()` (most recent first) and
    the pin, through `select_active_controller`, re-read on every connect,
    disconnect and Settings change.
  - When the slot's controller leaves or changes, a hold it owns ends and
    keeps its words (HK-031).
  - Only the slot's controller drives anything. Its presses run through
    `resolve_action_or_default` and `HoldState::step`, as macOS
    `handleControlDown`/`Up` run them.
  - The hold effects map to the runtime's capture paths:
    - `BeginCapture` → `begin_capture`, which stops the voice and gives
      the 0.5/0.05 cue
    - `EndCapture` → `end_capture`, which hands the job to the recognizer
    - `CancelCapture` → `cancel_capture`, which drops the half sentence
      and gives the two-buzz error cue
    - `Deliver` → `deliver`
  - A toggle stop resets the owner (HK-032).
- **Light.** It goes through `show_status`: the slot's controller shows the
  status and every other one is dark. It is redrawn only when the slot,
  the status or the Light setting changes, or a controller connects.
  Haptics go through `rumble_active`; the error cue is two buzzes 0.14 s
  apart.
- **Status.** The pill now reads `derived_status(slot.is_some(), capture,
  speech.is_speaking(), working)`. The controller chip carries the slot's
  name, DualSense flag, battery and the pinned-away note (HK-047).
- **Local intents.** `deliver` handles them as AppState's `handle` does:
  - Send Draft becomes the `sendDraft` event. The web view sends the
    prompt box, or answers `nothingToSend`, which gives the error cue.
  - Stop Speaking stops the voice.
  - Replay speaks the last reply, or gives the error cue when there is
    none.
  - Toggle TTS flips the setting, adds a note bubble and gives the cue.
- **Speech.** `SpeakReply` (when spoken replies are on) is the core's
  `spoken_reply` in the voice `pick_voice` chooses for its language.
  `Announce` is spoken in English. The voice list is read once, and a
  failing synthesizer says so once a run. Summaries of long replies are
  not in this app yet.

**B. Settings over IPC:**

- `updateSettings{changes: [{key, value}]}`: one `Setting` per config key.
  A value outside the setting's choices is ignored, as the config decoder
  ignores one; a blank id is Automatic or the system default. The
  changes are saved once. Then the slot is re-read and the core's
  `sync_settings` runs, AppState's derived update.
- `testVoice`: macOS's phrase.
- `downloadModel{id}`: the download runs off the lock, with `download`
  events at most once a percent, then a note or an error bubble. Nothing
  downloads on its own.
- The `settings` command returns the values and the choices:
  - the controllers, with a pinned one that is away still listed (HK-048)
  - the microphones and the voices
  - the models, and the download running now
- `settingsChanged` asks the window to read them again.

**C. The window.**

(**Placement superseded by v2.72 E–G**: no ⚙ button or sheet; the footer
nav and Ctrl+, open a drawer, and General's rows are in Where Input Goes.)

The ⚙ button and Ctrl+, open a Settings sheet with the
macOS tabs that apply here:

- **General:** project (with the native folder dialog,
  tauri-plugin-dialog, `dialog:allow-open` only), harness, model, effort,
  model cycle, permission mode, Claude binary, New Session
- **Devices:** Controller, Input and Output in that order, with macOS's
  picker rows and notes
- **Voice:** spoken replies, voice, rate, length limit, Test Voice,
  language, models
- **Feedback:** haptics and light
- **Remote:** shown, with Remote Control marked as coming

A field being typed in is never redrawn under the cursor. The rules
(`controllerRows`, `controllerNote`, `audioRows`, `voiceRows`,
`withCurrent`, `settingValue`, `modelState`) are view.js's, under
`node --test`.

**D. Not in this app yet.** ACP agents, Remote Control, spoken summaries,
choosing a speaker, keyboard and media-key profiles, registered devices,
and the mapping editor (#175). The parity table (#176) records each one.

**E. Tests.** `tests/devices.rs`, against `MockControllers`,
`MockSynthesizer` and `MockAudioInput`, covers:

- Automatic takes the most recent controller and only it lights up.
- A pin holds the slot while away, stays listed and takes the slot back on
  return; the other pad is inert.
- Holding R2 records until release; another control's release does
  nothing.
- A second hold press drops the capture.
- A hold ends and keeps its words when the pad leaves.
- R1, L1 and R3 reach the voice, the prompt box and the session.
- Replies are spoken in a voice for their language, with nothing said when
  spoken replies are off and Test Voice working either way.
- Settings ignore values outside their choices.

`devices.rs` unit tests cover the display names and the away note.

**F. Left for the maintainer**, with two pads on Windows:

1. With the Controller picker on Automatic, connect pad A, then pad B. B
   lights up; A goes dark.
2. Pin A. A lights up and B is inert.
3. Disconnect A. No pad responds, and the picker shows "A — not
   connected".
4. Reconnect A. It takes the slot back.
5. Hold R2, speak, release: the words are sent.
6. Check that replies are spoken.

# v2.41 addendum — the Tauri app: Buttons editor, pairing hints, cancel notice (#175)

Spec #103 step 3.2.5.

**A. Mapping over IPC.**

- `setAction{profile, control, action: {kind, text?}}` binds one control.
  The action is read as the config reads one (`Action::from_wire`), so an
  unknown kind changes nothing. The first edit of a profile with nothing
  stored saves its whole effective mapping first (macOS `setAction`).
- `resetMapping{profile}` gives the DualSense its shipped layout back and
  makes any other profile drop what was stored (macOS
  `resetMapping(forProfile:)`).
- `settings` gains:
  - `profiles`: the three gamepad profiles, each with its controls, its
    effective mapping (what is stored, else its built-in layout), and
    `inUse`
  - `platform` (`std::env::consts::OS`)

**B. The window.**

- **Buttons tab.** DualSense, Xbox and Other gamepad. It opens on the slot
  controller's profile, else the DualSense (macOS `MappingView.profile`).
- **Each row.** The control's name and the action menu, grouped as macOS
  groups it, with every one of the 19 actions. Send Prompt shows its text
  field, and choosing Send Prompt keeps the text it had.
- **Reset and saving.** Reset to Defaults, with "Edits apply immediately
  and save automatically."
- **Pairing.** `pairingHint(profile, platform)` is the macOS steps with
  this system's Bluetooth settings. Buttons shows it folded for a profile
  not in use; Devices shows all three while no controller is connected.
- **Cancel notice.** When two holds cancel a recording, the runtime sends
  `notice` ("Recording cancelled — nothing was sent.") with the two-buzz
  cue. The window shows it over the prompt box for 2.5 s. macOS gives the
  buzz only; the notice is this app's addition, which the ticket asks for.

**C. Not here.** The keyboard and media-key profiles' tabs come with
their input sources (#176 registers the keyboard profile's global
shortcuts), and so do registered devices and the plugin list.

**D. Tests.**

- `tests/devices.rs`:
  - The editor lists the three profiles and every DualSense control.
  - The first edit stores the whole layout.
  - A new binding is what a press does.
  - An unknown action changes nothing.
  - Both resets behave as macOS's do.
  - The cancel sends the notice.
- view.js: `shownProfile`, `mappingRows`, `actionFor`, the action menu's
  19 kinds, and `pairingHint` per pad and system.

**E. Left for the maintainer.** On Windows, hold R2, press L2 and check
the notice and the two buzzes. Then rebind a DualSense button in Buttons
and press it.

# v2.42 addendum — the Tauri app: tray, keyboard-profile keys, CJK, parity table (#176)

Spec #103 step 3.2.6.

**A. The tray.**

- The tray (`tauri` feature `tray-icon`) has four items:
  - **Start/Stop Listening.** `toggleVoice{mode: send}`: talk to Claude,
    sent on stop.
  - **Speak Replies.** A check item; `toggleTTS`.
  - **Show PowerUp.**
  - **Quit PowerUp.**
- Clicking the icon shows the window.
- The tray's text follows the runtime (`Runtime::tray_state`) after any
  voice, settings or status event.
- With a tray, closing the window hides it, so a controller keeps working
  in the background. Without one (a desktop with no tray), the window
  closes as before.
- The menu calls are made after the runtime lock is dropped: they hop to
  the main thread, which may be waiting for that lock. The download
  progress callback now drops the lock before emitting, for the same
  reason.

**B. Keyboard-profile keys.**

- **Off by default.** `keyboardKeysEnabled` (the config's existing
  `keyboard_keys_enabled`, default false) registers F13–F24 as global
  shortcuts (`tauri-plugin-global-shortcut`), only while on, as spec #103
  says. Settings → Devices → Pedals and Macro Keys turns it on, and its
  copy says the keys are taken from every other app.
- **Key presses.** `Runtime::key_event(control, pressed)` resolves through
  the keyboard profile's mapping (`keyboard_default_mapping`: F13
  push-to-talk …) and the same hold rule as a pad. The hold is owned as
  `keyboard/<control>`, so it coexists with the Controller slot (the #188
  decision, macOS `KeySourceService`): a pad's release or departure never
  ends a key's hold (macOS `isKeySourceHold`).
- **Taken keys.** A key another app holds is skipped and logged.
- **The Keys tab.** Settings → Buttons gains it, marked "Off" while the
  keys are off. Media keys are not here (the parity table).

**C. CJK.**

- **Enter and input methods.** Enter never sends while an input method is
  composing (`isComposing`, key code 229, from v2.38).
- **Fonts.** The font stack puts the Simplified Chinese fonts before the
  Japanese and Korean ones, so Han characters draw in Chinese shapes and
  kana and Hangul still have a font.
- **Test string.** The parity table's test string is pinned in the node
  tests: inline Markdown keeps it whole.
- **Composition by hand.** Composing with a real input method is a manual
  check on both systems.

**D. The parity table.** `docs/parity.md` covers:

- every macOS main-window piece, menu item and Settings section, with this
  app's counterpart, a status (Done, Differs, Not yet, N/A) and a manual
  check
- the IME steps

It is spec #103's acceptance checklist, run on Windows and Linux before a
release.

**E. Also.** The pairing cards' titles come from `pairingHint` ("How to
pair an Xbox controller").

**F. Tests.**

- `tests/devices.rs`:
  - The keys do nothing while off.
  - F13 holds to talk.
  - A pad's release and departure don't end the key's hold; its own
    release does.
  - The keyboard profile is listed, marked off.
- node:
  - the CJK string
  - the pairing titles

**G. Left for the maintainer.**

- **The tray, on Windows and on a Linux desktop.**
  1. Start Listening, speak, then Stop Listening.
  2. Toggle Speak Replies.
  3. Close the window, then Show PowerUp, then Quit.
- **The keys, on Windows.** Turn them on, then hold a pedal on F13 with
  another app in front.
- **The IME steps in `docs/parity.md`**, on Windows and on Linux.

# v2.43 addendum — the Linux crate: capability probe, udev templates (#177)

Spec #104 step 3.3.1. ADR 0009 is the stance this implements.

**A. The crate.**

- `rust/powerup-platform-linux` is a workspace default member. Like the
  Windows crate it builds on every OS: the Linux calls go behind
  `cfg(target_os = "linux")` as they arrive (#178–#181).
- Its developer harness is `powerup-linux-dev probe`. The Linux CI runner
  runs it, and it must say "unknown" there, without failing, since the
  runner has no display.

**B. The probe.**

- `probe(&Session) -> Capabilities` is pure.
- **Input.** `XDG_SESSION_TYPE`, `XDG_CURRENT_DESKTOP`,
  `WAYLAND_DISPLAY`, `DISPLAY`, and what the caller found:
  - the Remote Desktop and Global Shortcuts portals
  - the uinput consent, and whether `/dev/uinput` is writable
  - `cmux` on the PATH
- **Output.** The typing path (`xtest`, `portal`, `uinput`,
  `unsupported`), the keys path (`x11Grabs`, `portal`, `unavailable`),
  `preferCmux`, `offerUinput` and the message.

**C. The probe's rules.**

- **Session type.** `XDG_SESSION_TYPE` decides when it names x11 or
  wayland. Otherwise a Wayland display wins over an X display (XWayland
  sets both), so `startx` from a console counts as X11. With neither, the
  session is unknown.
- **What decides the paths.** Only the portals the session offers decide
  what works. The desktop's name is only for the message.
- **X11.** XTEST and key grabs.
- **Wayland.** The Remote Desktop portal; else uinput, but only when
  consented to and writable; else unsupported. Without the Global
  Shortcuts portal the keys are unavailable.
- **The uinput fallback.** It is offered on any Wayland session without
  the portal, and never used by default. A consent without access gives a
  message pointing at the udev rule.
- **cmux.** It is preferred whenever present, and every unsupported
  message leads with it (spec #104 "Further Notes").

**D. The fixture.**

- `Tests/Fixtures/linux/probe.json` holds 14 cases: X11, startx,
  GNOME Wayland (with and without Global Shortcuts), KDE Wayland, Sway
  (plain, with cmux, with uinput, with uinput but no rule), Hyprland,
  XWayland, a bare Wayland display, a console, and an empty environment.
- The core's loader knows the `linux/` area. Only the Linux crate plays
  it.
- `docs/windows-linux.md`'s matrix sits between `probe-matrix` markers, is
  generated from the table, and is checked by `cargo test`.
  `POWERUP_WRITE_MATRIX=1` rewrites it.

**E. udev.**

- `packaging/linux/70-powerup-controllers.rules` tags a DualSense's
  hidraw node `uaccess` (USB and Bluetooth ids). Xbox and generic pads
  need nothing, since systemd gives the seat their event nodes.
- `71-powerup-uinput.rules` is a separate, optional file, so the virtual
  keyboard is never installed with the controllers. Its header says what
  the file grants.

**F. Not yet.**

- The portal and uinput lookups, and the Settings states, come with #180.
- The app still uses the portable hosts and stubs on Linux; its adapters
  arrive with #178–#181.

**G. Left for the maintainer.**

1. Build and launch the app on Ubuntu X11
   (`cargo build -p powerup-app`).
2. Run `powerup-linux-dev probe` there: it says X11.

# v2.44 addendum — the Linux controller adapter (#178)

Spec #104 step 3.3.2.

**A. The backend: evdev directly, plus hidraw.** This is spec #104's
"evdev directly" option: it needs no SDL and no other new dependency,
only `libc` for three ioctls. sysfs finds the pads once a second, and each
open node gets a reader thread; a read error means the pad is gone.

- **DualSense.** Read through `/dev/hidraw*` (vendor `054C`, product
  `0CE6`/`0DF2` from the `uevent`'s `HID_ID`) with the core's report
  rules, as on Windows, so the light bar and rumble work.
  - The transport comes from the first report's length.
  - A Bluetooth pad gets the calibration feature read (`HIDIOCGFEATURE`)
    that turns on full reports, as on Windows; hid-playstation has done it
    already when it is bound.
  - The pad's input nodes under the same HID device are skipped.
- **The DualSense without the udev rule.** When the hidraw node can't be
  opened, the pad's input node is read instead (hid-playstation's
  layout). Its buttons work, but the light bar and rumble don't.
- **Xbox and other pads.** Read through `/dev/input/event*` nodes whose
  `capabilities/key` has `BTN_GAMEPAD` or `BTN_JOYSTICK`. A DualSense's
  touchpad and motion nodes have neither.
  - Vendor `045E` reads as the Xbox profile, anything else as the
    generic one.
  - Rumble is a force-feedback `FF_RUMBLE` effect (`EVIOCSFF`, then
    `EV_FF` play/stop). The effect ends where the Windows one does, in
    `poll`.

**B. Layouts (`evdev.rs`, pure).**

- **Xbox.** As xpad reports it: X is `BTN_X` (0x133) and Y is `BTN_Y`
  (0x134). The kernel's gamepad spec also calls 0x133 "north", but xpad
  predates the spec.
- **DualSense.** As hid-playstation reports it: triangle is north (0x133)
  and square is west (0x134).
- **Generic.** By the spec's positions (south, east, west, north are
  buttons 1 to 4), with the old joystick buttons (`BTN_TRIGGER` …) as
  buttons 1 to 6.
- **The D-pad.** `ABS_HAT0X`/`ABS_HAT0Y` or the `BTN_DPAD_*` keys.
- **Triggers.** The digital `BTN_TL2`/`BTN_TR2`, or `ABS_Z`/`ABS_RZ`
  (`ABS_BRAKE`/`ABS_GAS`) past 30/255 of the axis's own range
  (`EVIOCGABS`), as XInput's threshold. With no range read, the axis is
  ignored.

**C. Doctor message.**

- `LinuxControllers::problem()` gives the doctor message (`sysfs.rs`,
  pure) from the last scan.
- A denied input node is the worse case: "PowerUp isn't allowed to read a
  connected controller". Otherwise a denied DualSense hidraw node: its
  buttons work, its light bar and rumble don't.
- Both point at `packaging/linux/70-powerup-controllers.rules`. The rule
  now also tags every `ID_INPUT_JOYSTICK` event node `uaccess`.
- **In the app.**
  - On Linux, the app's Controller slot uses `LinuxControllers`; elsewhere
    it uses `WindowsControllers`.
  - Each poll passes the message to `Runtime::set_controller_problem`,
    which tells Settings when it changes.
  - `UiSettings.controllerProblem` shows the message under the Controller
    picker.

**D. Active-only delivery.** Every pad reports; the runtime delivers only
the slot's presses (ADR 0013, unchanged).

**E. The harness.** `powerup-linux-dev controller [s]` is the Windows
harness's command: the slot's pad drives the hold rule, its light follows
the status and it rumbles when push-to-talk starts. It also prints the
doctor message. CI runs it for 0 s on the Linux runner.

**F. Tests.**

- `evdev.rs`: the records, the Xbox, DualSense and generic layouts, the
  trigger threshold, and a trigger with no range.
- `sysfs.rs`: `HID_ID`, capability masks in 64- and 32-bit words, the
  profiles, and the doctor message.
- App: the message reaches Settings, once, and clears.

**G. Left for the maintainer.** On Ubuntu, run
`powerup-linux-dev controller` with a DualSense:

1. First without the rule. The doctor message shows, and the buttons
   print.
2. Then with the rule. The light follows the status, and push-to-talk
   rumbles.
3. Then with an Xbox pad.

# v2.45 addendum — the X11 injector and key grabs (#179)

Spec #104 step 3.3.3.

**A. Typing.** `X11Injector` implements `Injector` through XTEST
(`x11rb`, already in the tree through Tauri, with its `xtest` and `xkb`
features). The core makes the plan as before (`typing_plan`, `key_plan`).
`xkeys::x_inputs` turns it into X11 requests, a pure function tested on
every OS:

- **The layout's own key.** A character on a key's first or second level
  of the first group is pressed directly, with Shift around the second
  level. This holds only while that group is active (XKB `GetState`; no
  XKB counts as active).
- **A spare keycode.** Any other character, or one whose level conflicts
  with a held Shift, goes through a keycode the map leaves empty and no
  modifier uses. The keycode is remapped to the character's keysym on
  both levels, so Shift can't change it, then pressed.
  - Keysyms are Latin-1 as itself, the rest `0x01000000` plus the code
    point. A surrogate pair is joined, and a lone surrogate types nothing.
  - Spares are used in turn. A new round starts after a sync and a 20 ms
    pause, because a client reads a key through the map as it is when the
    press arrives.
  - At the end, after a sync and 50 ms, the used spares are emptied.
  - A map with no spare gives a friendly error.
- **Modifiers.** Held Shift, Control and Mod1–Mod5 (never Lock) are lifted
  and put back after, keeping Shift when the plan says so (`key_plan`). If
  Alt or Super (Mod1, Mod4) is among them, an empty spare is tapped first,
  so lifting them alone opens no menu or overview (the Windows `MASK`
  rule).
- **Enter after text.** It waits for a sync and 50 ms, as on Windows.
- **A named target.**
  - With a window manager, the window is found in `_NET_CLIENT_LIST` and
    activated with `_NET_ACTIVE_WINDOW` (source 2).
  - Without one, it is found among the root's viewable children and given
    the focus with a checked `SetInputFocus`.
  - The match is `WM_CLASS` (instance or class) or the title, containing
    the name, ignoring case (the Windows rule, with the class in place of
    the program).
- **Errors.** No X display is `Unsupported`; on Wayland the probe picks
  the portal or cmux instead (#180).

**B. Key grabs.**

- The keyboard profile's F13–F24 keys are already X11 grabs on Linux.
  `tauri-plugin-global-shortcut` (v2.42) registers them through
  `global-hotkey`, which uses `XGrabKey` on X11, so no second grab is
  added.
- On Wayland that plugin can't see the keys, and #180 brings the Global
  Shortcuts portal.

**C. The CI test.**

- `tests/xtest.rs` starts an `xterm -class PowerUpXtest` running
  `read -r line` under Xvfb. It types a mixed string into it through the
  named target, then reads the line back from a file:
  - ASCII with Shift
  - Latin-1 the layout lacks
  - an em dash
  - CJK with full-width punctuation
  - an emoji
  - shell characters
- It runs only with `POWERUP_XTEST=1`. The Linux CI runner runs it under
  `xvfb-run`.

**D. The harness.** `powerup-linux-dev type [--app NAME] [--no-enter]
TEXT` is the Windows harness's `type`.

**E. Tests.**

- `xkeys.rs`: the map's keys and spares, Shift wrapping, spares in turn
  with the reuse pause and the reset, a held Shift taking a spare, lifted
  modifiers with the spare tap, another group, no spare, and window
  matching.
- The xterm test on CI.

**F. Left for the maintainer.** On Ubuntu X11:

1. `powerup-linux-dev type --app gnome-terminal "café 你好"` types the
   text into the terminal.
2. Dictation lands in a terminal once remote mode reaches this app.

# v2.46 addendum — Wayland: portals, the uinput opt-in, cmux first (#180)

Spec #104 step 3.3.4. This implements ADR 0009.

**A. Detection.**

- `probe::detect(uinput_consented)` fills the probe's input from:
  - the environment
  - on Wayland only, the session bus (`portal::portals_available`):
    `org.freedesktop.portal.RemoteDesktop` and `GlobalShortcuts` answer
    their `version` property
  - whether `/dev/uinput` opens for writing
  - `cmux` on the `PATH`
- The probe stays pure. The app detects once at launch, off the runtime
  lock (a D-Bus round trip).
- D-Bus is `zbus` 5 with its blocking API: pure Rust, so the core's Linux
  runner and the Linux-target lint need no C library. The libdbus binding
  already in Tauri's tree would.

**B. Typing through the Remote Desktop portal (`PortalInjector`).**

- **Requests.** Each request names its `handle_token`, and the answer is
  awaited on `…/request/<sender>/<token>`, subscribed before the call.
- **Starting a session.** The first use runs `CreateSession`, then
  `SelectDevices` (keyboard, `persist_mode` 2, the saved `restore_token`),
  then `Start`, which is the desktop's consent prompt. A declined prompt
  is said plainly.
- **Typing.** Each keysym (`portal_keys`, pure: the X11 keysyms, Shift as
  `Shift_L`, 50 ms before a key after text) goes out as
  `NotifyKeyboardKeysym`. The desktop applies its own layout.
- **A named target** is refused with a message: Wayland lets no app raise
  another's window.

**C. Keys through the Global Shortcuts portal.**

- `listen_shortcuts` runs `CreateSession`, then `BindShortcuts` with
  F13–F24 (`PowerUp: F13`, preferred trigger `F13`); the desktop shows its
  own dialog.
- A thread then delivers `Activated`/`Deactivated` for its session to the
  runtime's `key_event`, the same path as the plugin's keys.
- **Choosing the source.** The app's shell picks by `Runtime::keys_path()`:
  - X11, or another OS (`None`): the plugin.
  - The portal: listened to once a run, from the first time the keys are
    on. The runtime ignores the keys while they are off.
  - Unavailable: nothing, and Settings → Devices disables the switch and
    says why.

**D. The uinput fallback (`UinputInjector`).**

- It runs only when the person turned it on. Settings → Remote → "Type
  through a virtual keyboard" shows `uinput::CONSENT_TEXT`:
  - what it grants (any window, without the desktop asking)
  - that it is global (any program can use the device once its rule is
    installed)
  - what it can type
  - that cmux needs none of it
- **Off by default.** The consent is kept in `linux.json` beside the config
  (`LinuxPrefs`, with the portal's restore token), because the core's
  config schema isn't widened for it.
- **The device.** A virtual keyboard (`UI_DEV_SETUP`, keys 1–127). The
  desktop applies the person's layout, so only what a US layout spells is
  typed: printable ASCII, Enter, Escape, Tab (`us_key`, pure). Any other
  character stops before anything is sent, with a message.
- A consent without access gets the probe's udev message, from v2.43.

**E. Settings → Remote → On This Desktop (Linux only).**

- It shows the probe's message, and **Use cmux** sets the remote target to
  cmux in one click where typing is unsupported or cmux is installed.
  `view.js`'s `linuxRemote` and `linuxKeys` are tested with node.
- **The harness.** `powerup-linux-dev type` picks the probe's path: XTEST,
  the portal, uinput with `--uinput`, or the probe's message.

**F. Tests.**

- Linux crate:
  - request paths
  - portal keysyms (Latin-1, an emoji, Enter after text, Shift+Tab)
  - the shortcut list
  - the US table (every printable ASCII character, each on its own key
    and level)
  - the uinput plan and its refusal
  - the consent's words
  - the prefs' round trip and its default
- App: the Linux block reaches Settings, the consent is saved and turned
  off again, and the keys' path follows the probe.
- node: the Remote and Devices rules.

**G. Left for the maintainer.**

- **GNOME Wayland.** `powerup-linux-dev type "hello"`: the desktop asks;
  allow it, and the text is typed. Run it again: it doesn't ask where GNOME
  keeps the permission.
- **The keys.** Turn them on in Settings, confirm the desktop's dialog,
  and press F13.
- **Sway.** Settings → Remote shows the unsupported message. Use cmux
  switches the target.
- **The consent copy.** Review the uinput consent text; it is off by
  default.

# v2.47 addendum — Linux speech, speech-dispatcher, the process host (#181)

Spec #104 step 3.3.5. It completes the Linux row of ADR 0011.

**A. Capture (`LinuxAudioInput`).**

- **The recorder.** One process per capture, writing raw 16-bit
  little-endian mono at the asked rate to stdout. PowerUp uses the first
  of these it finds:
  - `parecord --raw --format=s16le` (PipeWire answers it too)
  - `pw-record --format s16 … -`
  - `arecord -t raw -f S16_LE`
- **Stopping and samples.** Stopping kills the recorder, joins its reader
  thread and turns the bytes into samples; an odd last byte is dropped.
- **The device.** The Input slot's uid is a Pulse source name
  (`--device` / `--target`). arecord takes the default device, since a
  Pulse name means nothing to ALSA.
- **The Input picker.** Its list is `pactl list sources` without the
  `.monitor` sources, using each source's description, with
  `pactl get-default-source` marked as the default. Without pactl the
  list is empty, which is not an error.
- **No recorder.** `Unsupported`, naming the three programs and the
  Ubuntu package.

**B. Recognition and models.** These are the Windows crate's portable
`WhisperRecognizer` (whisper.cpp's `whisper-cli`, one process per
utterance) and `CurlModelStore`. The store already keeps models under
`XDG_DATA_HOME` or `~/.local/share` off Windows. Nothing is Linux-specific
beyond the engine's name, `whisper-cli`.

**C. Speaking (`SpeechDispatcher`).**

- **One process per utterance.** `spd-say -w -r <rate> [-y <voice>] --
  <text>` waits until the text is said, so "speaking" means that process
  is running. The text is one argument after `--`, so nothing in it reads
  as an option.
- **Stopping.** It kills the process, then cancels what speech-dispatcher
  still has queued (`spd-say -C`). (v2.66 C: with a picked speaker, both
  go to PowerUp's private daemon.)
- **The rate.** The config's 0…1 (0.5 normal) on speech-dispatcher's
  -100…100, as `sapi_rate` maps it for Windows; a rate that isn't finite
  is 0.
- **Voices.** `spd-say -L`: the last two columns are the language and the
  variant, so a name keeps its spaces (espeak-ng's "English (America)").
  `pick_voice` chooses by each reply's language, as on Windows.

**D. The process host.**

- Linux runs the CLI and the ACP agents through the portable
  `StdProcesses`. The core's resolution already has the Unix candidates
  (`~/.local/bin` for the native installer, `~/.claude/local`,
  `/usr/local/bin`, `~/.npm-global/bin`).
- **In the app.** On Linux the Input slot is `LinuxAudioInput` and the
  Output slot is `SpeechDispatcher`; Windows keeps its own, and other
  systems have none.

**E. Tests.**

- Unit:
  - each recorder's arguments
  - the sample conversion
  - the `pactl` source list
  - no recorder
  - the rate, the `--` argument and the voice list
- `tests/speech.rs` (any Unix, so the Linux CI runner covers the software
  paths with no sound card):
  - A scripted `parecord` gives two samples and runs until it is stopped.
    Its arguments name the device.
  - A scripted `spd-say` lists a voice and speaks until stopped. Stop
    leaves `-C` last, and blank text says nothing.

**F. Left for the maintainer.** On Ubuntu, run the full loop:

1. Pair a pad.
2. Hold R2 and speak; the words reach Claude.
3. The reply is spoken.
4. Press Stop Speaking (Triangle) while it speaks: it stops at once.

# v2.48 addendum — Release: the Windows zip, the Linux AppImage and deb (#182)

Spec #105 step 3.4.1.

**A. The workflow (`.github/workflows/release.yml`).**

- **A `v*` tag** runs four jobs:
  - `macos`: unchanged, the ad-hoc-signed zip of PowerUp.app.
  - `windows`: windows-2025.
  - `linux`: ubuntu-22.04, so the AppImage needs glibc 2.35 at most.
  - `publish`: once the other three succeed, it attaches every file and
    its `.sha256` to one release.
- **A dry run** builds the same files as workflow artifacts and publishes
  nothing. Two things start one: a manual run (`workflow_dispatch`), or a
  pull request that touches the workflow, `packaging/` or the app's Tauri
  configs.
- **Windows** is a plain zip: `powerup.exe` (from `cargo build --release
  -p powerup-app`), `LICENSE`, `THIRD-PARTY-LICENSES.md` and the Windows
  and Linux guide.
- **Linux** is Tauri's bundler: `cargo tauri build --config
  tauri.release.conf.json`, with the tag's version merged in.
  - The checked-in `tauri.conf.json` keeps `bundle.active` false, so
    development builds bundle nothing.
  - A step checks that the deb carries the rules, that its postinst
    prints the note, and that nothing lands in `/etc/udev`.

**B. The Linux packages.**

- Both packages carry the two udev templates in `/usr/share/powerup/udev/`.
  The deb also carries the third-party licenses and recommends
  `speech-dispatcher` and `pulseaudio-utils`.
- **The deb's postinst** (`packaging/linux/postinst.sh`) only prints the
  udev note:
  - how to install the controller rule
  - that the uinput rule lets any program type into every window
  - It always exits 0.
- **Nothing is installed silently.** Installing a rule is the person's
  choice, as in v2.43.
- **Pinned by test.** `tests/release.rs` checks that every packaged file
  exists, that no file goes under `/etc/`, and that the script runs
  nothing but `cat` and `exit` outside its note.

**C. Left for the maintainer.**

1. Push a test tag (e.g. `v0.1.0-rc.1`) and check that the release has the
   macOS zip, the Windows zip, the AppImage and the deb, each with its
   `.sha256`.
2. On Ubuntu, `sudo apt install ./PowerUp_*.deb` prints the note and
   installs no rule.
3. Delete the test release and its tag afterwards.

# v2.49 addendum — One profile rule for Windows and Linux (#187)

Spec #106 step 4.1.3.

**A. The rule.**

- `platform::gamepad::profile_for_ids(vendor, product)` turns USB ids into
  a built-in profile id:
  - a DualSense (0x054C:0x0CE6), a DualSense Edge (0x0DF2) or a DualShock
    4 (0x05C4, 0x09CC) → `dualsense`
  - any Microsoft pad (0x045E) → `xbox`
  - any other pad → `generic-gamepad`
- This is the macOS rule from v2.20 in ids: GameController's
  DualSense/DualShock 4 categories → `dualsense`, Xbox One → `xbox`.
- **The change:** a DualShock 4 was `generic-gamepad` on Windows and Linux
  and is now `dualsense`, as on macOS.

**B. Where it is used.**

- Linux's `sysfs::profile_for` and Windows' `devices::likely_profile` are
  the rule itself, no longer copies of it.
- **Linux:** a DualShock 4 on the `hid-playstation` driver (kernel 6.2 and
  later) gives the DualSense's evdev codes, so it uses the DualSense
  layout. Its light bar and rumble aren't driven: the hidraw path is the
  DualSense's alone.
- **Windows:** the adapter still drives only DualSense HID reports and
  XInput (v2.31), so a DualShock 4 is listed but not driven.

**C. Tests.**

- The core pins the rule against the macOS categories:
  - a DualSense, its Edge, both DualShock 4 models, an older Sony pad
    (generic)
  - two Xbox pads
  - an 8BitDo and a Switch Pro pad (generic)
- Both adapters' tests now expect a DualShock 4 to be `dualsense`.

**D. Left for the community.**

- The Windows and Linux checklist (`docs/community-testing.md`), reported
  on #187.

# v2.50 addendum — The keyboard profile through global shortcuts; the unavailable state (#191)

Spec #107 step 4.2.4.

**A. How the keys arrive.**

- The keyboard profile's F13–F24 keys reach `Runtime::key_event` through:
  - the global-shortcut plugin on Windows and X11 (v2.42)
  - the Global Shortcuts portal on Wayland (v2.46)
- Either source registers only while Settings → Devices → "Use F13–F24
  keys" is on.

**B. Where neither can deliver the keys.** This is Wayland without the
portal: `Capabilities.keys` is `unavailable`.

- **Settings → Devices.** The switch is disabled, with the reason
  (`linuxKeys`).
- **Settings → Buttons → Keys.** The tab says "Unavailable — this desktop
  doesn't let apps hear the F13–F24 keys from the background" in place of
  "Off" (`profileStatus`). (**Superseded by v2.72 C.1 and J**: the
  button editor's notice is `profileOff`'s Linux note and the device chip
  says "Unavailable here"; `profileStatus` is removed.)
- **The saved setting.** It stays as it was, so the keys come back on a
  desktop that has the portal.

**C. Tests.** The node test covers:

- the unavailable word on Sway
- "Off" on Windows, X11 and with the portal
- that only the keyboard profile is affected

**D. Left for the maintainer.**

- On Windows and on X11, a pedal sending F13 fires its action with the
  terminal in front.
- On Sway, both Settings screens show the unavailable state.

# v2.51 addendum — Settings → Plugins in the Tauri app (#198)

Spec #109 step 4.4.3. It builds on v2.28 and v2.29.

**A. The list.**

- `Runtime::plugins()` projects the core's `inventory()` from:
  - the config's `disabledPlugins` and `trustedDeviceProfiles`
  - the plugins this app can't run, each with its reason:
    - `profile:media-keys` always ("the Windows and Linux app doesn't read
      media keys yet")
    - `profile:keyboard` on a Linux session whose keys are `unavailable`
      (v2.50)
- It passes no profile files and no registered devices, because this app
  has neither a profiles folder nor a protocol listener yet. The list is
  therefore the built-in profiles, then the harnesses, in the core's
  order.
- Each `UiPlugin` carries:
  - `kind`, `id`, `key` and `displayName`
  - the source text: "Built in", "Profiles folder · <file>" or the
    connection, as on macOS
  - `state` (`on`, `off`, `unavailable`, `failed`)
  - `problem`
- **The toggle.** `setPlugin {key, enabled}` writes through
  `set_plugin_enabled`, saves, and sends `settingsChanged`.

**B. The tab.**

(**Placement superseded by v2.72 G**: Plugins is a drawer, not a tab; its
rows are kept.)

- **Plugins**, after Devices. `view.js`'s `pluginGroups` gives "Profiles"
  then "Harnesses", leaving out an empty group.
- **Each row:** the name, the source, and a switch. The switch is disabled
  when `pluginProblem` gives "Unavailable here: …" or "Didn't load: …",
  shown in amber.
- The intro says it is not a store.

**C. Pickers.**

- Buttons' tabs drop a profile that is off, except the one in use or
  picked (`shownProfiles`, v2.28 D).
- The harness picker is unchanged: it lists harness kinds, not agents.
  (Superseded by v2.67 G: it offers ACP agents and filters by plugin, as
  macOS does.)

**D. Tests.**

- App: the order, Media Keys unavailable, the toggle writing through and
  back, and the keyboard unavailable on Sway.
- node: the groups, the problem words, and the Buttons filter.

**E. Left for the maintainer.** On Windows and Linux:

1. Turn Xbox off: its Buttons tab goes, unless an Xbox pad is in use.
2. Media Keys shows why it is unavailable.

# v2.52 addendum — ACP harnesses unavailable in the Tauri Plugins tab (#253)

(Superseded by v2.67, #277: this app runs ACP agents, and the mark is
gone.)

Issue #253; no spec step. It amends v2.51 A's list of plugins this app
can't run. No cross-module API changes: `UiPlugin`, `InventoryInput`,
`inventory()`, `harness_ids()` and `plugin_key()` keep their shapes.

**A. The list.**

- `Runtime::plugins()` also marks every ACP harness unavailable: one
  entry per `harness:acp:<agent>`, beside `profile:media-keys` and the
  conditional `profile:keyboard`.
- The ids come from `powerup_core::inventory::harness_ids()`, keeping
  the ones that start with `acp:`, keyed with
  `plugin_key(PluginKind::Harness, id)`. No agent names are written in
  the app, so an agent added to the core's `ACP_AGENTS` is marked too.
- The reason is "the Windows and Linux app runs Claude Code only for
  now." It matches `carry_out`, which refuses
  `SessionEffect::StartHarness { harness: HarnessKind::Acp, .. }` with
  "ACP agents aren't in this version of the app yet."
- `harness:claude` is untouched: it is on or off as the config says.

**B. What the user sees.**

- Unavailable outranks off (v2.28 A), so a `harness:acp:*` already saved
  in `disabledPlugins` reads unavailable. The saved key is kept, not
  rewritten, and applies again once the mark is removed.
- The row's switch is disabled, with "Unavailable here: the Windows and
  Linux app runs Claude Code only for now." in amber (v2.51 B). No web
  view code changes.
- The Settings → General harness picker is unchanged: it already
  disables "ACP agent (coming to this app)" (v2.51 C).

**C. When it goes.** The change that makes the Tauri runtime run ACP
agents removes the mark in the same commit. A comment at the
`StartHarness { harness: HarnessKind::Acp, .. }` arm says so.

**D. Tests.**

- App (`tests/devices.rs`, `acp_harnesses_are_unavailable_until_this_app_runs_them`):
  the four `harness:acp:*` rows, in the core's order, are unavailable
  with the reason; `harness:claude` is on; an ACP key saved in
  `disabledPlugins` still reads unavailable and stays saved.
- node (`ui-tests/view.test.js`): `pluginProblem` gives the
  "Unavailable here: …" words for an ACP harness row.

**E. Left for the maintainer.** On Windows and Linux:

1. Settings → Plugins → Harnesses shows Claude Code on, and the four ACP
   rows with their switches disabled and the reason in amber.

# v2.53 addendum — Devices: input level meter, speaker test sound, pairing shortcut (#259)

Issue #259; no spec step. It supersedes v2.5's "minus the mic level check
which ships with the first-run wizard, #30": #30 is closed and shipped no
meter, so the check lives in Settings → Devices instead. It adds one core
trait (`InputMeter`), one IPC command family and one view table; no
existing cross-module API changes shape.

**A. The rule, on both apps.**

(**Placement and lifecycle superseded by v2.72 H.1**: the meter runs while
the Devices drawer is open and the window is visible.)

- Settings → Devices shows an **input level meter** under the Input
  picker. It runs only while the Devices tab is on screen and the window is
  visible, pauses while a capture runs, and follows the Input pick (and, on
  macOS, devices that come and go and a new system default).
- "Never records" means: the microphone is open while the tab shows (the
  OS's mic-in-use indicator shows too), and each buffer becomes one RMS
  level (0 to 1) and is dropped. No samples are kept, transcribed or sent.
- The bar is `fraction = clamp((20·log10(rms) + 60) / 60, 0, 1)`, rounded
  to hundredths; anything that isn't a level above zero (NaN, 0, negative)
  is 0. It is a view rule (v2.11 C), pinned by
  `Tests/Fixtures/view/input-meter.json` and played by
  `ViewFixtureTests.swift` and `ui-tests/view-fixtures.test.js`. JSON
  can't hold NaN, so the NaN case is in `ViewLogicTests` and
  `view.test.js`.
- **Play Test Sound**, beside the Output picker, speaks the fixed phrase
  "This is how PowerUp sounds on this speaker." through the reply route,
  pinned to `en`. It plays even with spoken replies off, as Test Voice
  does.
- A **Pair a new controller** row is always shown: one line
  (`ViewLogic.pairingLine`, `view.js`'s `pairingLine()`) and an **Open
  Bluetooth Settings** button. The existing pairing steps (the macOS
  sidebar card, the Tauri "Pair a Controller" section with no pad
  connected) stay as they are.

**B. macOS (Swift; AppState is unchanged).**

- `AudioDeviceStore.swift` gains (no new file):
  - `enum MicrophoneAccess { case notDetermined, authorized, denied }`
  - `protocol InputLevelSource: AnyObject { var access: MicrophoneAccess { get }; func requestAccess() async -> Bool; func start(inputDeviceID: AudioDeviceID?, onRMS: @escaping @Sendable (Float) -> Void) throws; func stop() }`
  - `@MainActor final class InputLevelMeter: ObservableObject { @Published private(set) var level: Float?; @Published private(set) var problem: String?; @Published private(set) var access: MicrophoneAccess; var isRunning: Bool; init(source: InputLevelSource? = nil); func start(inputDeviceID: AudioDeviceID?); func stop(); func setPaused(_ paused: Bool); func setWindowVisible(_ visible: Bool); func requestAccess() async; func publishPeak() }`
  - `AudioDeviceStore` gains `@Published private(set) var defaultInputDeviceID: AudioDeviceID?`
    (set on refresh and hot-plug, and by a CoreAudio listener on
    `kAudioHardwarePropertyDefaultInputDevice`, since a new default changes
    no device list), `func resolvedInputDeviceID(forUID:) -> AudioDeviceID?`
    (the pick while connected, else the default, as dictation falls back),
    and the test hooks `simulateDevices(_:defaultInputID:)`,
    `simulateHotPlug(_:defaultInputID:)` and
    `simulateDefaultInputChange(to:)` (the new parameter defaults to nil,
    so existing callers don't change).
- The meter folds each `onRMS` into a peak under an
  `OSAllocatedUnfairLock<Float>`; a 15 Hz main-run-loop timer (common
  modes, so it moves while a picker's menu is open) calls `publishPeak()`,
  which moves the peak into `level` and resets it. Tests call
  `publishPeak()` directly.
- The private `SystemInputLevelSource` makes a fresh `AVAudioEngine` on
  every start, points its input node at the device with
  `kAudioOutputUnitProperty_CurrentDevice` before reading the format (as
  `SpeechService.applyInputDevice` does), keeps the 0 Hz / 0-channel guard
  (it throws, never an NSException), and taps bus 0 with 1024 frames:
  channel 0's RMS on the realtime thread, nothing retained.
- Permission is `AVCaptureDevice.authorizationStatus(for: .audio)`. Only
  `.authorized` starts the source; `.notDetermined` waits for the **Check
  Microphone** button (which calls `requestAccess`, the system prompt), so
  opening Settings never prompts; `.denied` sets `problem` and shows
  **Open Privacy Settings**.
- `ViewLogic` gains `inputMeterFraction(rms:) -> Double`,
  `speakerTestPhrase`, `inputMeterCaption` and `pairingLine`, appended at
  the end so cited line numbers don't move.
- `DevicesSettingsTab` owns the meter (`@StateObject`): `onAppear` starts
  it on `audioDevices.resolvedInputDeviceID(forUID: audioInputUID)`,
  `onDisappear` stops it, and `onChange` of the Input UID, of
  `inputDevices` and of `defaultInputDeviceID` start it again. System
  Default is resolved to the default's id, so a new default (a mic
  plugged in or unplugged, or picked in System Settings) restarts the
  meter on it instead of leaving it on a device that went away. A private
  `WindowVisibilityObserver` (an `NSViewRepresentable`) watches its
  window's `didChangeOcclusionStateNotification` and calls
  `setWindowVisible(occlusionState.contains(.visible))`: a minimized
  window, a hidden app, another Space or a fully covered window fire no
  `onDisappear`, and the meter stops for each. It pauses on
  `appState.isPTTActive || speech.isListening`: `isPTTActive` is set
  synchronously when a capture begins, before the permission task, so the
  meter lets go of the microphone before `SpeechService` takes it.
- Play Test Sound is `tts.speak(speakerTestPhrase, voiceID:, rate:,
  language: "en")`, so it takes the routed render path to the Output pick.
- Open Bluetooth Settings opens
  `x-apple.systempreferences:com.apple.BluetoothSettings`, then
  `…:com.apple.preferences.Bluetooth` when `NSWorkspace.open` returns
  false (the anchor moved between releases).

**C. Core (`powerup_core::platform`).**

- `pub trait InputMeter { fn start(&mut self, device_uid: Option<&str>) -> PlatformResult<()>; fn level(&mut self) -> PlatformResult<f32>; fn stop(&mut self); }`.
  `level` is the loudest RMS since the last call, and an error when the
  meter isn't running or its microphone stopped. The trait's doc says it
  measures and discards and never hands samples back.
- `voice::rms(&[f32]) -> f32`: 0 for an empty buffer, non-finite samples
  left out, clamped to 0…1. Meters run at `voice::CAPTURE_RATE` (no second
  rate constant).
- `mock::MockInputMeter { levels, fail_start, fail_level, running, calls }`
  with `Call::MeterStart { device }` and `Call::MeterStop`. `level()` pops
  the next scripted level, else 0; `fail_level` fails one read.

**D. Platform crates.**

- `powerup_platform_windows`: `capture::WindowsInputMeter` (re-exported).
  The waveIn `record()` now hands each done buffer to a sink
  (`&mut dyn FnMut(&[u8])`), so the unsafe code is in one place: a capture's
  sink keeps the bytes, the meter's sink folds `rms` of the 50 ms buffer
  into an `AtomicU32` peak (`fetch_max` on the bits orders non-negative
  floats as their values) and drops it. `level()` swaps the peak to 0 and
  fails once the recording thread ended. `record()` ends early when the
  device fails: `waveInStart` or a `waveInAddBuffer` doesn't return 0, or
  no buffer is done for 2 s (`STALL`; an unplugged microphone), so the
  meter says "The microphone stopped." instead of reading silence. Off Windows it is `Unsupported`.
  `devices::open_bluetooth_settings()` starts `explorer.exe
  ms-settings:bluetooth` and reaps it on a thread (its exit code means
  nothing); off Windows it is `Unsupported`.
- `powerup_platform_linux`: `capture::LinuxInputMeter` (re-exported,
  `with_programs(recorders)`), the same recorder spawn as
  `LinuxAudioInput` (factored into one private helper; arecord still gets
  no device). Its reader folds 1024-byte chunks into the peak; EOF makes
  `level()` fail with "The microphone stopped."; `stop()` and `Drop` kill
  and reap the recorder. The new `bluetooth` module:
  `settings_command(desktop, on_path) -> Option<(String, Vec<String>)>`
  (pure: `gnome-control-center bluetooth`, `systemsettings kcm_bluetooth`,
  `cosmic-settings bluetooth`, `blueman-manager`, the one
  `XDG_CURRENT_DESKTOP` names first), `session_command()` (this session,
  on the `PATH`) and `open_settings()`.

**E. Tauri app.**

- `Platform<P, A, C, S, M = NoMeter>` gains `meter: M`;
  `Runtime<P, A = NoAudio, C = NoControllers, S = NoSpeech, M: InputMeter = NoMeter>`
  gains `pub meter: M`, and its main `impl` is generic over `M`.
  `pub struct NoMeter` (start is `Unsupported`). `with_audio` passes
  `NoMeter`, so `Runtime::new` callers don't change; every `Platform { … }`
  literal names `meter`. Later tests that build a `Platform` (#256's
  `tests/activity.rs`, #257's `tests/remote.rs`) pass
  `meter: MockInputMeter::default()` or `NoMeter`.
- `UiCommand` gains `meterInput { on }`, `testSpeaker` and
  `openBluetoothSettings`. `meterInput` is a **lease**: `on` keeps the
  meter running for `METER_LEASE` (3 s) and the web view renews it every
  second while the tab is on screen; `off` ends it at once. A new lease
  (not a renewal) tries a device whose meter failed again.
- `UiEvent` gains `inputLevel { level: Option<f32>, problem: Option<String> }`:
  the level at most every `METER_INTERVAL` (80 ms; the first read at
  once, from `poll`), `level: null` when the meter stops, and a `problem`
  when it couldn't start or its microphone stopped (said once, not at
  every poll). `inputLevel` is not in `emit`'s follow set: it never
  triggers `sync_shell`.
- `UiSettings` gains `canOpenBluetooth`, `bluetoothProblem` and
  `speakerProblem`.
- `finish()` ends with `sync_meter`: the meter runs while the lease is
  live, `window_shown` is true and no capture runs, on
  `config.audio_input_uid`, restarting when that changes.
  `begin_capture` stops the meter before `audio.start`, and `finish`
  starts it again once the capture is over. `shutdown()` stops it.
- `testSpeaker` speaks `TEST_SPEAKER_PHRASE` through the synthesizer with
  `pick_voice` (the same route as `testVoice` and replies). It does not go
  through `say`, because `say` reports a synthesizer failure once a run
  (`speech_error_shown`); the test button sets `speakerProblem` every time
  it fails and clears it when it works, with no transcript bubble.
- Runtime pub fns: `set_window_shown(bool) -> Vec<UiEvent>`,
  `set_bluetooth_settings(bool)`, `take_bluetooth() -> bool`,
  `bluetooth_failed(String) -> Vec<UiEvent>` and the test seam
  `advance_meter_clock(Duration)` (moves the meter's lease and reads
  forward, so the lease test never sleeps); constants `TEST_SPEAKER_PHRASE`,
  `METER_LEASE`, `METER_INTERVAL`.
- `main.rs`: `type Meter` is `LinuxInputMeter` on Linux and
  `WindowsInputMeter` elsewhere. Setup calls `set_bluetooth_settings`:
  true on Windows, `bluetooth::session_command().is_some()` on Linux,
  false elsewhere. `command` and `tray_command` take `take_bluetooth()`
  with the job and run the opener off the lock; an error locks again and
  emits `bluetooth_failed`. `CloseRequested` calls `set_window_shown(false)`
  before the tray check, so it runs whether the window hides to the tray
  or really closes; `show_window` calls `set_window_shown(true)`. **A
  shared hook:** later work that must end when the window leaves the
  screen (#255's test mode) does it inside `set_window_shown(false)`,
  under the same lock, and adds no second lock-and-emit block there.
- `settings.js`: one `switchTab(next)` helper for the tab buttons and one
  `onSettingsHidden()` for `closeSettings()`; both call `syncMeter()`,
  as do `openSettings()` and `document`'s `visibilitychange`. `syncMeter()`
  sends `meterInput on` at once and every second while Settings is open,
  the tab is `devices` and the page is visible, else clears the timer and
  sends `on: false` once. **A shared hook:** later tabs with the same
  lifecycle (#255's Buttons test mode) call into `switchTab` and
  `onSettingsHidden` rather than patching the tab buttons or
  `closeSettings` again. `showInputLevel(event)` (routed from `app.js`)
  sets the `<progress id="input-meter">` value and the problem line in
  place, never `render()` (an open `<select>` stays open) and never a
  style attribute (the CSP has `style-src 'self'`). Output gets **Play
  Test Sound** beside the picker, with `speakerProblem` under it; the
  Pair a new controller row's button is off when `!canOpenBluetooth`,
  with "Open your desktop’s Bluetooth settings, or run bluetoothctl.".
- The Tauri app has no Output routing (`outputs` is empty), so on Windows
  and Linux the test sound plays through the system default speaker.
  (Superseded by v2.66 D: `outputs` lists the speakers, and the test
  sound plays through the Output pick.)

**F. Tests.**

- Core: `voice.rs` `the_meter_level_is_the_buffers_rms` (empty, silence,
  a full-scale square wave, NaN and infinity left out, clamped).
- Windows: `capture.rs` `off_windows_the_meter_says_it_is_unsupported`
  and `a_meter_that_never_started_has_no_level`; the cross-target clippy
  covers the sink-based `record()`.
- Linux: `bluetooth.rs` (the desktop's own panel first, the next one
  installed, none), `capture.rs` `a_meter_with_no_recorder_is_said_plainly`,
  and `tests/speech.rs`
  `a_meter_reports_the_recorders_level_and_keeps_nothing` (a scripted
  parecord: the level, the reset after a read, its arguments, stop, and a
  recorder that exits reads as an error).
- App (`tests/devices.rs`): the lease (start on `audioInputUid`, the
  level from `poll`, renewal, off), expiry without renewal (on the
  advanced meter clock, so it never sleeps), the pause for
  a capture (the meter's `inputLevel` comes before the capture's `voice`
  event) and the resume after it, the restart on a new Input pick, a
  hidden window, a failing start said once and retried on a new lease, a
  meter that dies mid-run, Play Test Sound with replies muted and with a
  failing synthesizer, and Open Bluetooth Settings taken once only where
  it works. `ipc.rs` pins the three commands and the `inputLevel` tag.
- node: `view-fixtures.test.js` registers
  `'input-meter.json': (input) => meterFraction(input.rms)`; `view.test.js`
  pins `meterFraction(NaN)` and the pairing line.
- Swift: `ViewFixtureTests.testInputMeterTable`, `ViewLogicTests` (NaN,
  the words) and `InputLevelMeterTests` (a scripted `InputLevelSource`:
  levels published as the peak and reset, stop goes idle, pause and resume
  on the same device, a new pick moves it, a new system default moves a
  meter on System Default and an unplugged pick falls back to it, a hidden
  window stops it until it shows, a throwing source sets `problem`, and
  not-determined or denied access never starts it).
- Ledger: HK-433.

**G. Left for the maintainer, on real hardware.**

1. macOS: the bar moves with speech on a pinned USB mic and on the
   default; it stops when switching tabs or closing Settings (the orange
   dot goes away); the first open with access not yet granted shows Check
   Microphone and no prompt; the Bluetooth pane opens on the current
   macOS (the anchor and its fallback). Minimizing Settings or hiding
   PowerUp (Cmd+H) stops the meter too (the orange dot goes away) and
   restoring it brings the bar back. With Input on System Default, a new
   default (plug in a USB mic, or pick another in System Settings → Sound)
   moves the bar to it.
2. macOS: the meter's engine beside `SpeechService`'s during the moment a
   capture starts (two input units on one device are supported; check
   that dictation is unaffected).
3. Windows: the same, `ms-settings:bluetooth` opens, and the meter stops
   when the window is hidden to the tray. Another app holding the
   microphone exclusively shows as the meter's problem.
4. Linux (GNOME and KDE): the bar moves, the right Bluetooth panel opens,
   and the meter stops when the window is hidden to the tray.
5. Play Test Sound plays through the pinned Output on macOS and the
   default speaker on Windows and Linux. (Superseded by v2.66 D: Windows
   and Linux play through the Output pick too.)

The hand checks are in `docs/community-testing.md` ("Settings → Devices
checks").

# v2.54 addendum — The Buttons editor's Pictures (#254)

Issue #254; no spec step. It adds one core module (`picture`), one uniffi
export, one IPC field (`UiProfile.picture`) and two view tables. The mapping
model, the config and the `setAction` paths don't change: the picture is a
new way to pick the control whose action the existing editor changes. No
ADR: like `inventory`, the module is data the UIs read, with no new
dependency or protocol.

**A. Core (`powerup_core::picture`).**

(**Placement superseded by v2.72 A and C**: the picture is drawn in the
main window's picture column; the core data is unchanged.)

(**Superseded by v2.73 A–B**: the types, the tables, the canvases, the
rect-overlap invariant, the integer units and "Plain shapes only" give way
to original illustrations served as an art model; `built_in_picture`
stays total and the profile-order invariant is kept.)

- Types, all `Serialize` in camelCase (`profileId`, `controlId`):
  - `pub enum PictureShape { Circle, RoundedRect, Capsule }`, written
    `"circle"`, `"roundedRect"`, `"capsule"`.
  - `pub struct PicturePart { pub shape: PictureShape, pub x: u16, pub y: u16, pub width: u16, pub height: u16 }`:
    a piece of the body's outline, drawn and never picked.
  - `pub struct PictureControl { pub control_id: String, pub shape: PictureShape, pub x: u16, pub y: u16, pub width: u16, pub height: u16, pub label: String }`.
  - `pub struct ProfilePicture { pub profile_id: String, pub width: u16, pub height: u16, pub body: Vec<PicturePart>, pub controls: Vec<PictureControl> }`.
- `pub fn built_in_picture(profile_id: &str) -> Option<ProfilePicture>`:
  `Some` for the five `BUILT_IN_PROFILE_IDS`, compared exactly; `None` for
  any other id. It is total.
- The pictures, from const tables keyed by the ids in `profile.rs`:
  - The gamepads share a 400 × 240 canvas and a body (a rounded shell and
    two capsule grips). Triggers and bumpers sit on top, the d-pad is four
    arms, the face buttons a diamond, the sticks circles, the centre
    buttons capsules. The DualSense adds the touchpad and the PS button.
    The Xbox pad has its offset sticks (left stick high, d-pad low).
    The generic gamepad keeps the DualSense's places without the
    touchpad, labelled 1–6, LT/RT, LS/RS, Select, Start and Home.
  - Keyboard: 290 × 160, F13–F16, F17–F20 and F21–F24 as three rows of
    four keys, no body.
  - Media keys: 430 × 60, one row of six keys labelled Play, Next, Prev,
    Vol+, Vol− and Mute, no body.
- Invariants, pinned by the module's unit tests: each picture draws its
  profile's controls exactly once, **in the profile's order** (so the
  picture's Tab order is the list's); every shape lies inside the canvas;
  no two control rects overlap; every label is non-empty. Triggers stay
  buttons (no analog view), and no stick directions are drawn: profiles
  have none.
- Units are abstract integers; the UIs scale them with aspect fit. The
  picture is data about how a profile looks, never a mapping, and the
  config never stores it. Plain shapes only: no product art. (**Superseded
  by v2.73 A**: the pictures are original illustrations, with no logo or
  trademark.)

**B. Bridge and macOS.**

(**Placement superseded by v2.72 A and C**: the profile tab row is the
device chips and the editor is in the main window; plain shapes and each
control's own Button are kept.)

(**Superseded by v2.73 D–E** where it describes shapes: the bridge's
picture records, `ProfilePicture`'s `Shape` and `Part`, `pictureHeight`
(now `croppedPicture`) and how `DevicePictureView` draws. Each control is
still its own Button with the same accessibility.)

- `powerup-core-ffi` (`picture.rs`): `CorePictureShape` (enum),
  `CorePicturePart`, `CorePictureControl` and `CoreProfilePicture`
  (records) mirroring A, and
  `#[uniffi::export] fn built_in_picture(profile_id: String) -> Result<Option<CoreProfilePicture>, CoreBridgeError>`,
  run inside `contain`.
- `ProfilePicture.swift` (new; Foundation only, it never imports the core):
  `struct ProfilePicture: Equatable { profileID, width, height, body: [Part], controls: [Control] }`
  with `enum Shape { circle, roundedRect, capsule }`, `Part` and
  `Control` (`controlID`, `shape`, rect, `label`; `Identifiable`).
  `static func builtIn(forProfileID:) -> ProfilePicture?` reads a
  dictionary built once from the core for `DeviceProfile.builtInIDs`; any
  other id (a registered device) is nil.
- `CoreBridge.swift`: `static func builtInPicture(profileID:) -> ProfilePicture?`
  beside `builtInProfile(id:)` (`call("builtInPicture", fallback: nil)`),
  and the conversion as a `fileprivate` init there.
- `ViewLogic` (appended, Foundation only):
  `enum MappingEditorMode: String { picture, list }`,
  `mappingEditor(pictureControlIDs:controlIDs:picked:listChosen:) -> (mode:, selected:)`,
  `promptStarters`, `promptEditor(text:canAcceptInput:) -> (warning:, canSend:, sendHelp:)`
  and `pictureHeight(_:drawn:) -> Int`, which crops the canvas below the
  last drawn control and the body, keeping the bottom margin.
- `MappingView.swift`: `MappingRow` is split into a private
  `ControlActionEditor` (the action, kind and prompt bindings and the
  grouped `Picker`, saving through `config.setAction(_:onProfile:control:)`
  as before) and a thin row wrapper. A private `DevicePictureView` draws
  the picture (a `GeometryReader`, aspect fit, the body stroked, each shown
  control a plain `Button` with its label, accent when selected, with
  `.accessibilityLabel(displayName)`, `.accessibilityValue(action)` and
  `.help`). Picture mode is an `HStack` of the picture and a detail pane
  (the control's symbol and name, then `ControlActionEditor`); list mode is
  the old `List`. `MappingView` gains `@EnvironmentObject appState`,
  `@State selectedControlID` (cleared when the profile tab changes) and
  `@State showsList`. The keyboard filter (`isReachableOnMac`) stays, so
  the Keys picture draws F13–F20 and is cropped to two rows.

**C. Tauri.**

- `UiProfile` gains `picture: Option<ProfilePicture>` (A's JSON; `null`
  when there is none). `Runtime::profiles()` sets
  `built_in_picture(&profile.id)`. The profile list is unchanged: four
  tabs, still no Media Keys (v2.51 A). No new command: Send now sends the
  existing `intent { name: "sendPrompt", text }`.
- `view.js`: `PROFILE_TABS['media-keys']` (named for a later tab),
  `pictureControls(profile)` (the picture's controls that are among the
  profile's, in drawing order), `mappingEditor`, `promptEditor` and
  `PROMPT_STARTERS`, all pure. `actionFor` now starts Send Prompt from
  "Continue" when the control had no earlier text, as macOS's
  `ActionKind.makeAction(preserving:)` does (E).
- `settings.js`: module state `pickedControl` (cleared by the profile tabs)
  and `listChosen`. One `actionEditor(profile, control, values)` builds the
  menu and, for Send Prompt, the prompt box, a Start from… `<select>`,
  Send now and the warning, for both the list rows and the detail pane; its
  messages are the old `setAction` ones. The prompt box is never redrawn
  while focused (`render()`), so Send now and the warning follow its `input`
  event in place. `picture()` builds an SVG: the root is a copy of
  `index.html`'s `<template id="picture-template"><svg class="picture">`
  (**the body and control elements are superseded by v2.73 C**; the
  template, the namespace rule and the control `<g>` are kept)
  (the HTML parser gives it the SVG namespace, so no namespace URL is
  written in the UI code, which `tests/no_socket.rs` forbids) and the rest
  come from `createElementNS` with its namespace. Body parts are
  `rect`/`ellipse` (a capsule is a `rect` whose radius is half its short
  side; macOS draws it the same way), each control a
  `<g role="button" tabindex="0" aria-label aria-pressed data-key="pic:<id>" data-control="<id>">`,
  text only through `textContent`, no style attribute (the CSP has
  `style-src 'self'`; the label's size is the `font-size` presentation
  attribute). Click, Enter or Space selects. A Show as list / Show picture
  button sits in the tab row. List rows carry `data-control` too.
- `style.css`: `.mapping-picture`, `.picture`, `.picture-body`,
  `.picture-control` (hover, `:focus-visible`, `[aria-pressed=true]` in
  `--accent`), `.picture-label`, `.picture-detail`, `.prompt-editor`,
  `.prompt-tools`, `.prompt-warning` (amber).
- Windows and Linux draw all of F13–F24.

**D. View rules, per UI (v2.11 C), pinned by `Tests/Fixtures/view/`.**

- `mappingEditor({pictureControlIds, controlIds, picked, listChosen}) -> {mode, selected}`
  (`mapping-editor.json`): the mode is `"picture"` only when `listChosen`
  is false, a picture exists, there is at least one shown control and the
  picture draws every one of them; else `"list"`. `selected` is `picked`
  when it is a shown control, else the first shown control, else `null`
  (kept in list mode, so switching back keeps it).
- `promptEditor({text, canAcceptInput}) -> {warning, canSend, sendHelp}`
  (`prompt-editor.json`; the same shape in both UIs). An empty or
  whitespace prompt gives "This button sends nothing until it has a
  prompt." and `canSend` false. `canSend` also needs `canAcceptInput` (a
  project folder, or remote mode). `sendHelp` is "Write a prompt to send
  it.", "Choose a project folder to send it." or "Sends this prompt now, as
  pressing the button would.", in that order.
- The starters are a separate constant (`ViewLogic.promptStarters`,
  `PROMPT_STARTERS`): "Continue" and the DualSense d-pad's four default
  prompts. The table's `expected` holds them too, added by each runner, so
  both UIs offer the same five.

**E. Behaviour.**

- Both editors open in picture mode when D allows it; Show as list keeps
  the list one click away (keyboard and screen-reader users), and Show
  picture is off when the profile can't have one.
- Changing the profile tab clears the selection.
- Registered devices and profile files have no picture, so they always
  use the list. (Profile files don't reach the Buttons editor yet on either
  app; the rule is general so they get the list when they do.)
- **Send now is a real send**, not a preview: `appState.handle(.sendPrompt(text))`
  on macOS and the `intent` command on Tauri, as a press of the button
  would. It is off without a prompt or without somewhere for input to go.
  The maintainer chose this: the button was first called Try it, and it
  is named Send now so nobody takes it for a preview.
- Choosing Send Prompt for a control with no earlier text fills
  "Continue" in both editors (macOS `ActionKind.makeAction(preserving:)`,
  Tauri `actionFor`). **The change:** Tauri used to leave the box empty,
  so the warning showed at once. Text the control already had is kept.
- **A hook for a later test mode:** `MappingRow` takes `isHeld` and
  `DevicePictureView` takes `heldControlIDs` (both off today); in Tauri the
  list rows and the picture's controls carry `data-control="<id>"` so
  classes can be toggled in place without `render()`. A test mode that says
  "nothing is sent" must also disable Send now.

**F. Tests.**

- Core: `picture.rs`'s unit tests (A's invariants, camelCase, unknown ids
  and `"Dualsense"` are `None`); `tests/device.rs` `profile_picture_cases`
  plays `Tests/Fixtures/device/profile-pictures.json` (canvas, body part
  count and control ids, checked against `built_in_profile`).
- ffi: `picture.rs` `the_bridge_draws_the_built_in_pictures` (DualSense 18,
  Xbox and generic 17, keyboard 12, media keys 6; `"nope"` is none).
- Swift: `DeviceFixtureTests.testProfilePictureTable` (through the cache and
  the bridge), `ViewFixtureTests.testMappingEditorTable` and
  `testPromptEditorTable`, and `ViewLogicTests` (the Keys picture keeps
  F13–F20 and crops the F21–F24 row; a gamepad keeps its whole canvas; a
  registered profile has no picture and gets the list; every built-in
  picture draws its profile's controls).
- App (`tests/devices.rs`,
  `each_buttons_profile_carries_a_picture_of_its_controls`): every
  `UiProfile` has a picture whose control ids equal its controls (Keys has
  twelve), and the JSON has `picture.controls[0].controlId`.
- node: `view-fixtures.test.js` registers
  `'mapping-editor.json': (input) => mappingEditor(input)` and
  `'prompt-editor.json': (input) => ({ ...promptEditor(input), starters: PROMPT_STARTERS })`;
  `view.test.js` pins `pictureControls`, a `picture: null` profile reading
  as the list, the Media Keys tab name, and `actionFor` starting Send
  Prompt from "Continue" when there was no earlier text.
- Ledger: HK-434.

**G. Left for the maintainer.**

1. Approve the plain-shape geometry (no "Device first" artboard was
   available to match) on macOS and in the Tauri web view, at the Settings
   window's minimum size (640 wide on macOS): nothing clipped, the tab row
   with Show as list still fits beside the 520-wide segmented picker.
2. Decided: Send now (first called Try it) is a real send, not a preview.
3. On macOS and Windows: click ✕/A on the picture, change it to Send
   Prompt, pick a starter, press Send now with a project open, then press the
   button on the pad.
4. Turn on VoiceOver (macOS) or Narrator (Windows) and Orca (Linux): each
   control on the picture reads its name and action; Show as list works
   from the keyboard. Check SVG focus and Enter/Space in WebView2 and
   WebKitGTK.

The Windows and Linux hand checks are in `docs/community-testing.md`
("Settings → Buttons picture checks").

# v2.55 addendum — Buttons test mode: presses reported, never dispatched (#255)

Issue #255; no spec step. It builds on v2.53 (`Runtime::set_window_shown`
and settings.js's `switchTab`/`onSettingsHidden`) and v2.54 (the picture,
`MappingRow.isHeld`, `DevicePictureView.heldControlIDs`, `data-control` and
Send now). It adds one core type family in the existing `hold` module (no new
module, so no ADR), one uniffi export, one IPC command, one IPC event, one
device table and one view table. No existing cross-module API changes
shape. The ticket's "capture-only mode" is called **test mode** here and in
the code: "capture" already means voice capture (`HoldEffect::BeginCapture`,
`toggleCaptureActive`).

**A. The core rule (`powerup_core::hold`).**

- `pub struct TestModeState { pub hold: HoldState, pub down: Vec<String> }`
  (`Default`). `down` holds the hold-control ids that are down now, sorted
  and without duplicates: a pad's raw control id, or `<profile>/<control>`
  for a key source (macOS `KeySourceService.holdControl`, Tauri
  `KEY_HOLD_PREFIX`).
- `pub struct PressReport { pub control_id: String, pub phase: ControlPhase, pub action: Action, pub effect: HoldEffect }`
  and `pub struct TestModeStep { pub state: TestModeState, pub report: PressReport }`.
- `TestModeState::step(&self, action: &Action, control_id: &str, phase: ControlPhase, toggle_capture_active: bool) -> TestModeStep`:
  the effect is exactly `HoldState::step` on test mode's own tracker, so
  the hold rule and cancel-both (v2.7 C) read as they would live. A press
  adds `control_id` to `down`; a release takes it out (a release of a
  control that isn't down leaves `down` alone). The report echoes the
  control, phase and action. The effect is reported; **the caller never
  applies it**, and the live tracker is never read or written.
- `TestModeState::release_controller(&self, key_prefix: &str) -> TestModeState`:
  the Controller slot changed, so every pad control is up. Only the ids
  starting with `key_prefix` stay in `down`, and a test hold a pad control
  owned is dropped; a key's stays (macOS `isKeySourceHold`). An empty
  prefix keeps nothing. The Tauri app uses it; macOS gets the same result
  from the per-button releases `ControllerService.selectActive` sends.
- Both are total. `hold.rs`'s unit tests pin: a step never mutates the
  state it was given, `down` stays sorted with no duplicates, a release of
  a control that isn't down changes nothing, the test effect and owner are
  the hold rule's for each phase and owner, and `release_controller`.

**B. Bridge and macOS value types.**

- `powerup-core-ffi` (`device.rs`): records
  `CoreTestModeState { owner: Option<String>, down: Vec<String> }`,
  `CorePressReport { control_id, phase: CoreControlPhase, action: CoreAction, effect: CoreHoldEffect }`
  and `CoreTestModeStep { state, report }`, converted with the existing
  `CoreAction`, `CoreControlPhase` and `CoreHoldEffect` conversions, and
  `#[uniffi::export] fn test_mode_step(state, action, control_id, phase, toggle_capture_active) -> Result<CoreTestModeStep, CoreBridgeError>`
  inside `contain`. Records only (Swift 5.9, v2.11 B).
- `CoreBridge.testModeStep(owner: String?, down: [String], action: Action, control: String, phase: ControlPhase, toggleCaptureActive: Bool) -> (owner: String?, down: [String], effect: HoldEffect)`
  (`call("testModeStep", fallback: (owner, down, .ignore))`): when the core
  fails the state is kept and the effect is `.ignore`.
- `ControllerSlot.swift`: `struct TestModeTracker: Equatable { private(set) var owner: String?; private(set) var down: [String]; mutating func report(for:control:phase:toggleCaptureActive:) -> HoldEffect }`
  (one bridge call per input, in the `HoldTracker` style), and
  `struct TestPress: Equatable { profileID, control, phase, action, effect }`.
  `TestPress.control` is the editor's id (a key's `f13`), not its hold id.

**C. macOS AppState and the editor.**

(**Placement superseded by v2.72 C.6**: the test row is in the Selected
button card; its meaning is kept.)

- `@Published private(set) var buttonsTestMode: TestModeTracker?` (nil is
  off), `@Published private(set) var lastTestPress: TestPress?`,
  `func setButtonsTestMode(_ on: Bool)` and `var canStartButtonsTest: Bool`
  (`!isPTTActive`).
- While on, `handleControlDown` (after `activeAction(for:)` and **before**
  the registered-device trust check: nothing would start, so there is
  nothing to refuse), `handleControlUp` and the key sources' `onKeyPhase`
  (with `KeySourceService.holdControl` as the hold id) call a private
  `reportTestPress` and return without `apply(_:)`: no intent, capture,
  haptic, light or transcript entry. `toggleCaptureActive` is the live
  `isToggleCaptureActive`. Nothing is published while test mode is off.
- `MappingView`: a strip under the header holds the **Test buttons** switch
  (off while a capture runs, with "Finish the recording first."), the
  banner `ViewLogic.testModeBanner` and the last press's line
  `<profile> · <control> — <testPressLine>`. List rows take
  `isHeld`/`ownsHold` (held rows are tinted and outlined; the owner gets a
  "Would record" badge), and `DevicePictureView` takes `heldControlIDs`
  and `ownerControlID` (held controls tinted, the owner ringed in orange).
  Send now is off while test mode is on, with `ViewLogic.testModeSendHelp`:
  the banner says nothing is sent, and Send now sends for real (v2.54 E).
- Test mode turns off in `.onDisappear` (leaving the Buttons tab, closing
  Settings) and when `WindowVisibilityObserver` (v2.53, now
  module-internal) reports the window out of sight: a pad that seems dead
  with nobody seeing why would be worse than turning off.

**D. Tauri.**

(**Placement superseded by v2.72 C.6**: the test strip is in the Selected
button card; its meaning is kept.)

- IPC: `UiCommand::SetTestMode { on: bool }` (`{"type":"setTestMode","on":true}`);
  `UiEvent::TestMode { test: Option<UiTestMode> }`
  (`{"type":"testMode","test":{owner,down,last}}`, `test: null` when off),
  where `UiTestMode { owner: Option<String>, down: Vec<String>, last: Option<UiPress> }`
  and `UiPress { profile, control, phase: "began"|"ended", action: UiAction, effect: HoldEffect::name(), mode: Option<VoiceMode> }`,
  all camelCase.
- Runtime: a private `test_mode: Option<TestMode>` (the core state and the
  last `UiPress`). `controller_event`'s `Control` arm keeps the slot check
  and the profile and action resolution, then reports and returns before
  `self.hold.step`, `begin_capture`, `deliver` and `carry_out`. `key_event`
  does the same after its `keyboard_keys_enabled` gate, with the
  `keyboard/<id>` hold id. `sync_slot` runs `release_controller(KEY_HOLD_PREFIX)`
  on a slot change. `set_window_shown(false)` turns it off inside the one
  lock it already takes (the `CloseRequested` hook runs before the tray
  check, so it covers the no-tray close too). `pub const TEST_MODE_REFUSED`
  is the refusal notice.
- `view.js`: `testPressLine({phase, effect, mode, actionName})`,
  `testPressInput(press)` (a `UiPress` to that input; `none` has no name),
  `isTestHeld(profileId, controlId, activeProfileId, down)`,
  `actionName({kind, text})` (moved from settings.js), `TEST_MODE_BANNER`
  and `TEST_MODE_SEND_HELP`.
- `settings.js`: module `testState`; `buttons()` adds a `.test-strip` (the
  switch `data-key="test-mode"`, a caption and an `aria-live` line).
  `showTestMode(test)` (app.js routes `testMode` to it) **never re-renders**:
  `markTestPresses()` toggles `pressed` and `owner` on every
  `[data-control]` (the list rows and the picture's `<g>`s) in place and
  fills the strip, because `render()` returns early while a prompt box is
  focused. Turning on or off replays each prompt box's `input` event, so
  Send now follows. `switchTab` (leaving Buttons), `onSettingsHidden` and the
  page going hidden send `setTestMode` off.
- `style.css`: `.test-strip` (`.on`), `.test-line`, `.mapping li.pressed`,
  `.mapping li.owner`, `.picture-control.pressed` and
  `.picture-control.owner`. No style attribute (the CSP).

**E. On and off.**

(**Amended by v2.72 H.4**: opening a drawer also turns test mode off.)

- Turning on is refused while a capture runs (both apps) or is being
  transcribed (Tauri, `voice.transcribing`). macOS disables the switch;
  Tauri answers `test: null` and the Notice "Finish the recording first.",
  and the strip says so too. A transcript already on its way when test mode
  starts still sends: that press was live.
- Turning on also drops the live hold state (Tauri). Nothing is recording
  then, but a hold whose press started nothing (no project folder, or
  words still on their way) still owns the live rule, and its release
  would go to the test state; left in place, that owner would cancel the
  next live hold once test mode is off (HK-032). macOS needs no step: its
  hold press always sets `isPTTActive`, which refuses test mode.
- Turning off drops the test state. A control still held then releases
  into the live tracker, which has no owner, so the release does nothing
  (the HK-032 reasoning).
- Out of scope by design, and still live while test mode is on: the mic
  button, Ctrl/⌘+D and Ctrl/⌘+Shift+D, the permission banner and protocol
  `intent` messages. Only presses are diverted. Media keys mapped to an
  action are still taken from other apps (`shouldConsume` is unchanged).
- Registered devices: their presses are reported like a pad's; the trust
  refusal (v2.26) is skipped because nothing would start.

**F. View rules (v2.11 C), pinned by `Tests/Fixtures/view/test-press.json`.**

- `ViewLogic.testPressLine(phase:effect:actionName:)` and `view.js`'s
  `testPressLine` give: "Would start recording — sent when you let go"
  (send), "Would start dictating into the prompt box" (draft), "Would stop
  recording", "Would cancel both recordings — nothing sent", "Would run
  <action name>", and for `ignore`: "Released" on a release, "Has no job
  yet" for a control with no action (the activity feed's words, #256),
  else "Ignored — a recording is already running". The action name is the
  menu's (`ActionKind.summary`, `actionName`): "Approve (Yes)", "Send
  Prompt: Continue".
- Held-row matching, `ViewLogic.isTestHeld(profileID:control:activeProfileID:down:)`
  and `view.js`'s `isTestHeld`: the Keys and Media Keys profiles match
  `<profile>/<control>`; a pad profile matches the raw id only when it is
  the slot's profile (macOS `controller.active?.profileID`, the DualSense
  when empty; Tauri the `inUse` profile). The owner is matched the same
  way with `[owner]`.

**G. Tests.**

- Core: `hold.rs` unit tests (A); `tests/device.rs` `test_mode_cases`
  plays `Tests/Fixtures/device/test-mode.json` (`{steps}` → `{effects,
  owner, down}`) through `TestModeState::step`, checks each report echoes
  its input, and that the table speaks all five effects.
- ffi: `test_mode_types_round_trip_through_the_bridge`,
  `the_test_mode_rule_answers_like_the_core`. Swift:
  `CoreBridgeTests.testTheTestModeRuleAnswersThroughTheBridge`,
  `DeviceFixtureTests.testTestModeTable` (through `TestModeTracker`),
  `ViewFixtureTests.testTestPressTable`, `ViewLogicTests` (`isTestHeld`,
  the line's fallbacks).
- AppState (`AppStateButtonsTestModeTests`, through the seam): presses,
  R2 then L2 and both releases are reported with nothing sent, no
  recognizer call, no pad output and no transcript entry; a key is
  reported under its profile; turning off runs presses again; a control
  held when it turns off releases into nothing; turning on is refused
  during a capture; the pad leaving empties `down`; an untrusted
  registered device's hold is reported, not refused.
- Tauri (`tests/devices.rs`): `test_mode_reports_presses_and_runs_nothing`
  (no audio, controller or process call, no voice, notice or entry event,
  no job; off: R1 runs again), `test_mode_is_refused_while_recording`
  (capturing and transcribing), `a_keyboard_key_in_test_mode_is_reported_not_run`,
  `test_mode_follows_the_slot_and_ends_with_the_window`,
  `a_hold_that_never_recorded_leaves_no_owner_behind_test_mode` (R2 held
  with no project, test mode on, released, off, a project picked: the
  next R2 records); `ipc.rs` pins the
  command and the event's wire shape. node: `view-fixtures.test.js`
  registers `'test-press.json': (input) => testPressLine(input)`;
  `view.test.js` pins `isTestHeld`, `actionName` and `testPressInput`.
- Ledger: HK-435.

**H. Left for the maintainer.**

1. On a real DualSense on macOS, Windows and Linux: turn on Test buttons
   and press R2, then L2. Both rows (or both shapes on the picture) light,
   R2 is marked as owning the recording until L2's press, the line says
   "Would cancel both recordings — nothing sent", nothing records and the
   pad doesn't buzz. Close Settings and press ✕: it approves for real.
2. macOS: closing the Settings window, minimizing it and hiding the app
   (Cmd+H) each turn test mode off (`.onDisappear` and the occlusion
   observer); check on macOS 14 and the current release.
3. Windows and Linux: minimizing the window turns it off (the page goes
   hidden), and closing it to the tray turns it off.
4. With VoiceOver, Narrator or Orca, the test line is read as it changes.
5. The strip fits under the header at the Settings window's minimum size
   on macOS (640 wide) and in the Tauri web view.

The Windows and Linux hand checks are in `docs/community-testing.md`
("Settings → Buttons test mode checks").

# v2.56 addendum — Remote Control in the Tauri app (#257)

Issue #257; no spec step. It builds on v2.14 C (the route and the target
choice are the injector's, not the core's), v2.32 (`WindowsInjector`),
v2.45 (`X11Injector`), v2.46 (`PortalInjector`, `UinputInjector`,
linux.json) and v2.55 (test mode diverts presses before any remote job).
It adds one private app module (`powerup_app::remote`), one IPC command,
two Setting keys and one Settings field. No core, ffi or Swift API
changes, and no new dependency. **The change:** v2.37–v2.40 left every
remote effect unhandled in the Tauri runtime (`carry_out`'s `_ => {}`);
remote mode now works there, without hook read-back (G).

**A. Carrying out the remote effects (`runtime.rs`).**

- `SessionEffect::InjectText { text, submit }` and `InjectKey(key)` become
  `RemoteJob::Text { text, submit, target }` and `RemoteJob::Key { key, target }`,
  and `RefreshRemoteStatus` becomes `RemoteJob::Refresh { target }`. The
  `RemoteTarget` is taken from the config **when the job is queued**
  (`RemoteTarget::from_config(config, typing)`), so a Settings change never
  redirects a job already waiting. On Linux it carries the probe's
  `TypingPath`.
- `RemoteTurnActiveChanged` and `RemoteFocusChanged` are stored;
  `remote_turn_active` feeds `derived_is_working` for the pill and the
  light (it was `false`). `ScheduleRemoteTurnCheck { after_seconds }` sets a
  due `Instant`; `poll()` checks it, as it checks the second buzz, and runs
  `session.remote_turn_check`.
- `carry_out` keeps `_ => {}` only for the ACP harness's own effects,
  `AnswerPermission` (the Claude adapter never asks) and `CancelSummary`
  (no spoken summaries here yet), listed in a comment.
- `launch()` queues a Refresh in remote mode, as macOS `refreshRemoteStatus`
  does at launch.
- `pub fn remote_done(&mut self, outcome: RemoteOutcome) -> Vec<UiEvent>`:
  `Done { result: Err(text), .. }` appends an Error bubble (blank text is
  `REMOTE_FAILED`, "Couldn't reach the remote session.") and the two-buzz
  error haptic (macOS `reportRemoteFailure`); `Done { restore_token: Some(t), .. }`
  saves `t` into linux.json **under the runtime's lock**, so it can't race
  `set_uinput`'s load-modify-save of the same file; `Status(cmux)` stores
  the cmux view and sends `SettingsChanged` when it changed. Then `finish`.
- Two AppState rules are copied, because they are Swift's, not the core's:
  - A draft capture that **began** in remote mode (`draft_targets_remote`,
    macOS `pttDraftTargetsRemote`, HK-038: decided when the hold starts,
    so a mode switch mid-hold changes nothing) is typed into the target without Enter,
    with the System bubble `REMOTE_DICTATED` ("Dictated into the remote
    session — send it with L1, ✕, or Enter there: …") and the capture cue,
    instead of `UiEvent::Dictated` (macOS `stopRemoteDraftDictation`).
  - `UiCommand::NothingToSend` in remote mode presses Enter in the target
    with `REMOTE_ENTER_SENT` ("Sent the remote input (Enter).") and the
    capture cue, instead of the error buzz (macOS `sendDraft`).
- Jobs go to `remote_sink: Option<Sender<RemoteJob>>`. With none, or when
  the worker is gone, they wait in order in `pending_remote`.
  `pub fn set_remote_sink(&mut self, sink: Sender<RemoteJob>)` sends the
  waiting ones first; `pub fn take_remote_jobs(&mut self) -> Vec<RemoteJob>`
  hands them out (the tests).
- Test mode (v2.55) returns before `deliver` and `carry_out`, so a test
  press queues no job.

**B. The worker (`main.rs`).**

- `start_remote_worker` runs one thread fed by an mpsc channel. It is
  registered with `set_remote_sink` in `setup`, **before** the launch
  thread runs `launch()`, so the launch's Refresh is not lost. Jobs never
  run under the runtime lock: a cmux call can take 10 s and the portal's
  first press waits on the desktop's dialog. Later presses queue behind
  them, in order, as macOS's serial `workQueue` does.
- The thread builds `RemoteWorker::new(StdCommandRunner, SystemTypists::new(token), locator)`
  inside itself (no injector has to be `Send`). After each job it locks
  the runtime, calls `remote_done` and emits.
- `SystemTypists` (in `remote.rs`) builds each injector on first use and
  keeps it: `WindowsInjector` on Windows; on Linux `X11Injector` (Xtest),
  `PortalInjector::new(token)` (Portal, the token from linux.json) or
  `UinputInjector` (Uinput, only when the probe says the consent is given
  and the device is writable), dropped when the path is no longer Uinput.
  `Unsupported`, or a Linux probe not run yet, refuses with a sentence;
  elsewhere (a macOS dev build) nothing types.
- The portal's `restore_token()` is compared after each job; a new one
  comes back in `RemoteOutcome::Done` (A).
- **Never into PowerUp itself.** Typed into PowerUp's own prompt box, the
  text and an auto-submit Enter would come straight back as a new remote
  prompt, in a loop. So `RemoteWorker::with_own_window_check(check)` takes
  a closure, which `main.rs` builds with `remote::own_window_check`. On
  Windows it asks the OS: `powerup_platform_windows::foreground_is_own()`
  is true when the process owning `GetForegroundWindow()` is
  `GetCurrentProcessId()`, so a native dialog of PowerUp's (the folder
  picker) counts too. A webview window's `is_focused()` can't be used
  there: tao reads it from the top-level window's WM_SETFOCUS and
  WM_KILLFOCUS, and wry moves the keyboard focus into WebView2's child
  window, so it reads false while PowerUp is in front. On Linux it asks
  whether any of the app's webview windows `is_focused()` (GTK's
  `is_active`, a property of the toplevel window); off Windows
  `foreground_is_own()` is always false. A Text or Key job for "Whatever
  is in front" (`Injection(None)`) while it is true types nothing and
  fails with `OWN_WINDOW_IN_FRONT` ("PowerUp's own window is in front —
  click into your terminal first, then press again."), an Error bubble as
  in A. A named window is the injector's to pick, and both leave PowerUp's own
  windows out of the search: `WindowsInjector` skips windows of the
  current process (`GetWindowThreadProcessId`), so the window it brings
  forward is never PowerUp's; `X11Injector` skips windows whose
  `_NET_WM_PID` is its own. The injectors don't check the window in front
  themselves: that stays the worker's job, so an injector keeps typing into
  a window of its own process when asked (`powerup-platform-windows`'
  `tests/typing_window.rs` does exactly that). The portal and uinput have
  no window list; the worker's check covers them.

**C. Route and cmux (`powerup_app::remote`).** Swift's rules, copied:

- `route(target_kind, app) -> Route { Cmux, Injection(Option<String>) }`:
  frontmost is `Injection(None)`, app trims and blank is `None`, anything
  else (cmux, an unknown kind) is `Cmux` (HK-208, HK-209).
  `trimmed_or_none`, `target_arguments(workspace, surface)` (`--workspace`
  before `--surface`, empty values skipped) and `auto_target_workspace`
  (the selected row, else the first, else none) (HK-204).
- `cmux_send_text`: `flatten_line_breaks`, then `escape_safe_segments`;
  the target (a pinned workspace, or `list-workspaces` → `parse_workspaces`
  → `auto_target_workspace`; a failed list gives `failure_message("Listing
  cmux workspaces")`, an empty one "cmux has no open workspaces — open one,
  or pick a workspace in Settings → Remote."); one `send <target> -- <segment>`
  per segment, 30 ms apart; with `submit`, 120 ms, then `send-key <target> -- enter`.
  `cmux_send_key` sends `enter`, `escape` or `shift+tab`. Every failure
  goes through `failure_message` with macOS's action words.
- `cmux_status` (a Refresh): `ping` (PONG, exit 0), then `list-workspaces`;
  otherwise `failure_message("Reaching cmux")`, or `CMUX_MISSING`.
- Deadlines: 6 s for `ping` and `list-workspaces`, 10 s for `send` and
  `send-key`. Every run sets `CMUX_QUIET=1`, and `CMUX_SOCKET_PASSWORD`
  when the config has a password. No UI edits the password or the surface;
  hand-edited values are used.
- `trait CommandRunner { fn run(&mut self, program: &Path, arguments: &[String], environment: &[(String, String)], timeout: Duration) -> CommandResult; fn pause(&mut self, pause: Duration) }`.
  `StdCommandRunner`: stdin null, stdout and stderr drained on threads,
  `try_wait` until the deadline, then kill; output still held by a
  grandchild is waited for 2 s at most. A spawn failure is
  `spawn_failed`.
- cmux is found by a locator the app passes
  (`StdProcesses::new().resolve("cmux")`), each time, so installing it later
  works. A batch file (`resolve::is_batch_file`, `.cmd`/`.bat`) is refused
  with a sentence: `cmd.exe` would read `&`, `|` and `%` in dictated text.
- Injection: `drive::type_text(injector, text, submit, target)` and
  `drive::key_plan` (Enter, Escape, and Tab with Shift for Shift+Tab, with
  `injector.shift_held()`). An app name is `InjectionTarget::App(name)`,
  otherwise `Foreground`. A `PlatformError` becomes its `Display` text.

**D. IPC additions (exact).**

- `UiCommand::RefreshRemote` (`{"type":"refreshRemote"}`).
- `Setting::RemoteAppBundleId(Option<String>)` (`remoteAppBundleId`) and
  `Setting::RemoteCmuxWorkspace(Option<String>)` (`remoteCmuxWorkspace`):
  trimmed, blank is `None`. On Windows and Linux the "bundle id" field is a
  window's program name or part of its title (the injectors'
  `window_matches`); the config key is unchanged.
- `UiSettingValues.remoteAppBundleId` and `.remoteCmuxWorkspace`.
- `UiSettings.remote: UiRemote { targets: Vec<UiRemoteTarget { kind, available, note }>, cmux: UiRemoteCmux { checked, available, workspaces: Vec<UiWorkspace { reference, title, selected }>, detail } }`,
  all camelCase.

**E. Target availability (`remote_targets(os, linux, cmux)`).** In order
cmux, app, frontmost:

- cmux: available when a status check found it (PONG); before the first
  check "PowerUp checks for cmux when this tab opens." (**superseded by
  v2.72 I**: "PowerUp checks for cmux each time Where Input Goes
  opens."); else the check's detail.
- Windows: app and frontmost available; both notes name the elevated-window
  limit (Windows refuses typing into a window that runs as administrator
  unless PowerUp does too).
- Linux Xtest: both available. Portal: frontmost (the consent note); app
  unavailable ("Wayland lets no app bring another's window forward…").
  Uinput: as Portal. Unsupported: both unavailable with the probe's
  message. No probe yet: both unavailable ("still checking").
- Elsewhere: both unavailable.

**F. Settings → Remote (`settings.js`, `view.js`).**

(**Placement superseded by v2.72 G and H.2**: these rows are in Where
Input Goes, and the cmux workspace list is refreshed each time it opens.)

The Control Mode
picker offers Remote Control. The target kind picker comes from
`remoteTargetRows(settings)`: a kind that doesn't work here is marked
"unavailable here" and disabled, except the kind chosen now, so the select
never snaps away; the chosen kind's note shows under it, amber when it
doesn't work here. The app kind adds "Window or program name"; the cmux
kind adds the workspace picker from `remoteWorkspaceRows(settings)`
(Automatic first, then the listed ones as `workspaceName(reference, title)`,
"11 · Build the app", and a pinned ref that isn't listed, marked "not open
now") and Check cmux again. "Press Enter after sending text" is on. A
Read-back note says replies aren't spoken and the light doesn't follow a
remote turn yet. `settingValue` treats both new keys as optional (empty is
null). Switching to the Remote tab, or opening Settings on it, sends
`refreshRemote` once per visit. In the main window, `canSend(text, status)`
is non-blank text and `canAcceptInput(status)` (a project folder, or remote
mode), as macOS `canCompose`: remote mode needs no folder, and the pad's
Send Prompt Box with text in the box sends it rather than falling through
to `nothingToSend`'s Enter.

**G. Not in this step.** (Superseded by v2.58, #266, ADR 0014: hook
read-back, the listener, the `hook-relay` entry point, Install Hooks and
the focus chip are built there; the WebSocket intent and registration
policy stays deferred.) Hook read-back: the protocol listener in the
Tauri app, a `hook-relay` entry point, Install Hooks (writing Claude's
settings file on Windows and Linux), the WebSocket intent and registration
policy, and the focus chip. It needs an ADR and the maintainer's decision
on whether and how it becomes its own ticket; until then
`remote_turn_active` stays false here (no hook ever starts a remote turn),
the light never goes amber in remote mode and replies aren't spoken, as on
macOS without the hooks installed. No UI edits the cmux surface or the
socket password.

**H. Tests.** None finds or runs a real cmux, and none types into a real
window.

- `remote.rs` unit tests: the route and `trimmed_or_none` (HK-208,
  HK-209); `target_arguments` and `auto_target_workspace` (HK-204);
  `RemoteTarget::from_config`; a `FakeRunner` (argv, environment, deadlines
  and pauses recorded, answers scripted) for one send then Enter only when
  submitting, a pinned workspace with no list, Automatic listing first, an
  unreadable or empty list sending nothing, every case of
  `Tests/Fixtures/text-safety/segmentation.json` as sends with a pause
  between, a leading dash after `--`, `CMUX_QUIET` always and the password
  only when set, the key names, `failure_message` for an exit, a timeout
  and Shift-Tab, a missing cmux and a `.cmd`/`.bat` shim refused without
  running, and the status check; the core's `MockInjector` for
  `typing_plan` on Foreground and `App(name)`, `key_plan(Tab, true, held)`
  both ways and an injector error as text; a new restore token reported
  once; the `remote_targets` matrix (Windows, X11, portal, uinput,
  unsupported with the probe's message, Linux before the probe, macOS);
  "Whatever is in front" refusing Text and Key jobs while PowerUp's own
  window is in front, a named window still typed; `own_window_check`
  picking the OS's answer on Windows and the webview's elsewhere (with
  fakes). `powerup-platform-windows`' `tests/typing_window.rs` asserts
  `foreground_is_own()` with its own edit box in front, a plain window of
  the process like a native dialog, before typing into it.
  Under `cfg(unix)`, `StdCommandRunner` runs a script the test writes, by
  its absolute path: argv and `CMUX_QUIET` arrive, stdin is null, a run
  past its deadline is killed, a missing program is a spawn failure.
- `tests/remote.rs` (`Runtime::with_platform` with the core's mocks and
  no sink): Send Prompt, Approve, Reject, Interrupt, Cycle Permission Mode
  and New Session as jobs, with auto-submit both ways; a job keeps the
  target it was queued with; switching to remote stops the session and
  queues a Refresh; a failed job is an Error bubble and two buzzes; a
  status check updates `settings().remote`; remote draft dictation, and a
  draft going where its hold began across a mid-hold mode switch, both
  ways (HK-038); a prompt sent in remote mode with no project folder;
  NothingToSend in both modes; a test-mode press queues nothing; the new
  settings round-trip and blank is null; a late sink gets the waiting jobs
  and a gone one keeps them; a new portal token is saved beside the uinput
  consent. `tests/devices.rs`'s `settings_ignore_values_outside_their_choices`
  covers an unknown `remoteTargetKind` and both new keys; `ipc.rs` pins the
  command and the two Setting keys.
- node (`view.test.js`): `canSend` in remote mode with no folder;
  `remoteTargetRows` marks unavailable kinds but
  keeps the chosen one, `remoteWorkspaceRows` keeps a pinned ref that is
  away, `workspaceName`, and `settingValue` of the new keys.
- Ledger: the Evidence of HK-035, HK-038, HK-039, HK-204, HK-208 and HK-209 names the app's tests;
  the rows stay "stays in Swift" (v2.14 C), because this is a private copy.

**I. Left for the maintainer.**

1. Windows 11: Whatever is in front, and A window or program with
   `WindowsTerminal`, typing into Claude Code; Approve, Reject and Cycle
   Permission Mode press Enter, Escape and Shift+Tab; an elevated terminal
   gives the friendly refusal; with PowerUp's own window in front (click
   into its prompt box first, so WebView2 has the keyboard focus), and
   again with its project-folder picker open (Settings → General,
   Choose…), Whatever is in front types nothing and says so, and a window
   name that matches PowerUp's title (`PowerUp`) never picks PowerUp. No automated test runs this guard
   against the real app window.
2. X11: typing into gnome-terminal or xterm from a controller press, with
   and without a window name; PowerUp in front types nothing.
3. GNOME and KDE on Wayland: the consent prompt on the first press, then
   no prompt after a restart (the restore token in linux.json).
4. Sway: both typing kinds unavailable with the probe's message, and Use
   cmux.
5. uinput with the udev rule: Whatever is in front types; turning the
   consent off stops it.
6. The cmux TUI (or another cmux port) on Linux and Windows, in a
   disposable workspace only: `ping`, the `list-workspaces` format, `send`
   and `send-key` with `--workspace` and `--`, `shift+tab`, `CMUX_QUIET`
   and `CMUX_SOCKET_PASSWORD`. None of it has been checked against a
   non-macOS cmux.
7. Whether hook read-back (G) becomes its own ticket.

The Windows and Linux hand checks are in `docs/community-testing.md`
("Remote Control checks").

# v2.57 addendum — The activity feed (#256)

Issue #256; no spec step. It builds on v2.55 (test mode diverts a press
before anything runs, so a test press makes no entry) and v2.56 (the Tauri
app's remote target, its jobs and `remote_done`). It adds one core module
(`powerup_core::activity`), its bridge, one Swift bridge file
(`CoreBridgeActivity.swift`), one IPC event and one `Snapshot` field. No
new dependency. Like `inventory` and `picture`, the module ships without
an ADR (it holds rules only, no new boundary). **The change:** both apps
show what each press did and where it went. The core can't do this alone:
it never sees which control fired, and it doesn't run the intents the
platform carries out (Send Prompt Box, Speech on/off, Show Window, Stop
Speaking, Replay). So the rules live in the core and each app gathers the
steps of a press at its own effect funnel.

**A. The core (`powerup_core::activity`, pure and total).**

- `ACTIVITY_LIMIT = 20`; `NO_JOB = "has no job yet"`;
  `CANCELLED = "cancelled — two holds at once"`; `HEARD_NOTHING`;
  `HOOK_SOURCE = "Claude Code"`; `REMOTE_SOURCE = "Remote Control"`;
  `REMOTE_FAILED`; and the refusal words both apps use:
  `PROMPT_BOX_EMPTY`, `NOTHING_TO_REPLAY`, `NO_FOLDER_YET`,
  `STILL_TRANSCRIBING`.
- `enum ActivityStep { Noted { kind: TranscriptKind, text }, SentToHarness { text }, Injected { text, submit }, PressedKey { key: RemoteKey }, Answered { allow }, Interrupted, Drafted { text }, Refused { reason }, Cancelled }`.
  Named fields throughout, as uniffi's enums elsewhere.
- `enum ActivityKind { Press, Status, Failure }`;
  `struct ActivityTarget { harness: String, remote: String }`;
  `struct ActivityEntry { kind, control, action, result }` with
  `fn line(&self) -> String`: "control · action → result", or
  "control · result" when the action is empty.
- `action_label(&Action) -> &'static str`: short labels, not the Buttons
  editor's names, on purpose (a line already names the control and the
  result): Talk, Dictate, Send prompt, Send prompt box, Approve, Reject,
  Interrupt, Stop speaking, Replay reply, Speech on/off, New session, Show
  window, Cycle model, Cycle effort, Cycle permission mode, Cycle project,
  Cycle focus, Switch mode; empty for `None`.
- `harness_target(harness_kind, acp_agent)`: "Claude Code", or
  `cycles::acp_agent_display_name` with " (ACP)".
- `remote_target(kind, cmux_workspace_ref, app_name, focus_label)`: the
  mode chip's words after "Remote · " ("cmux ws 11", "cmux ws ?", the app's
  name or "app", "frontmost"), then " · <focus>" when a remote session is
  focused. The mode chip stays a view rule per OS (v2.11 C);
  `rust/powerup-core/tests/activity.rs` plays every remote case of
  `Tests/Fixtures/view/mode-chip.json` against this function, so the three
  copies can't drift.
- `press_entry(control, &Action, &[ActivityStep], &ActivityTarget)`. The
  result is the first of: "has no job yet" for `Action::None`; the cancel;
  the last refusal; the last Error note; the **first** delivery; the last
  System note; else a word per action (a hold: "heard nothing"; Stop
  speaking, Replay, Show window and Send prompt box name what they did;
  anything else "done"). Deliveries: `sent "…" to <harness>`,
  `sent "…" to <remote>` (submitted), `typed "…" into <remote>` (not),
  `pressed Enter|Esc|Shift-Tab in <remote>`, `answered "Yes"|"No"`,
  `interrupted <harness>`, `put "…" in the prompt box`. A send quotes the
  last User note when there is one, so the session's `ultracode` prefix
  never shows. Quoted text is kept whole; the UIs clamp the line.
- `hook_entry(HookKind, text, cwd) -> Option<ActivityEntry>`: a Status
  entry, control "Claude Code", action the cwd's last path component;
  UserPromptSubmit "started working", Notification its text (else "needs
  your attention"), Stop "finished", SessionEnd "session ended",
  PostToolUse `None` (the turn's heartbeat).
- `delivery_failed_entry(target, message)`: a Failure entry, control
  "Remote Control", action the target, result the trimmed message (blank:
  `REMOTE_FAILED`).
- `record(feed, entry) -> Vec<ActivityEntry>`: newest first, at most 20.

**B. The bridge.** `powerup-core-ffi/src/activity.rs`: `CoreActivityStep`,
`CoreActivityKind`, `CoreActivityTarget`,
`CoreActivityEntry { kind, control, action, result, line }`, reusing
`CoreAction`, `CoreRemoteKey`, `CoreHookKind` and `CoreTranscriptKind`.
Exports, each inside `contain`: `activity_limit`, `activity_action_label`,
`activity_harness_target`, `activity_remote_target`,
`activity_press_entry`, `activity_hook_entry(kind, text, cwd)`,
`activity_delivery_failed_entry`, `activity_record`, and
`activity_refusal(CoreActivityRefusal) -> String`
(`CoreActivityRefusal { PromptBoxEmpty, NothingToReplay, NoFolderYet, StillTranscribing }`),
so macOS words its refusals with the core's constants, not copies. Swift:
`CoreBridgeActivity.swift` has `CoreBridge.ActivityEntry` (`Identifiable`,
with the app's own `UUID`, kept across `activityRecord`),
`CoreBridge.ActivityStep`, `CoreBridge.ActivityTarget` and the wrappers
`activityHarnessTarget`, `activityRemoteTarget`, `activityPressEntry`,
`activityHookEntry(_ hook: RemoteHookEvent)`, `activityDeliveryFailed`,
`activityRecord`, `activityLimit` and `activityRefusal(_:)`
(`.promptBoxEmpty`, `.nothingToReplay`). A core failure makes no entry and
leaves the feed as it was: an entry is never worth a crash or an alert.

**C. What records an entry (both apps).**

- A **Began** press of a control of the slot's controller, a key of the
  keyboard or media keys, or a registered device's control, after test
  mode's early return (v2.55). The label is the profile's
  `ControlDescriptor` display name ("R2 Trigger", "F19"), else the id.
  A release records nothing. macOS: a key of the keyboard or media keys
  with no action records nothing, because PowerUp didn't take it (the
  F13–F20 tap only listens, and an unmapped media key goes on to macOS,
  v2.23), so the key did its usual job; `wireKeySource` calls
  `dispatchPress` only for a mapped key. Tauri registers all of F13–F24
  as global shortcuts, so an unmapped key there was taken and records
  "has no job yet".
- The press opens a scope (`activitySteps` / `activity_steps`), runs its
  hold effect, closes it and records `press_entry`. Exceptions: a
  `BeginCapture` stores the control and action as the capture's owner and
  records nothing yet; an `Ignore` records only when the action is `None`
  (the unmapped line); a `CancelCapture` records `Cancelled` for the
  capture's owner. macOS records a registered device's refused hold with
  the refusal.
- Steps come only from where things really happen, while a scope is open:
  `Noted` from the transcript append path only (`appendEntry` / `append`;
  never also from the appendTranscript arm, or notes would count twice);
  `SentToHarness` only on the branch that really sends (not a
  `send_refused`); `Interrupted`, `Answered` (Tauri: an explicit
  `AnswerPermission` arm that only gathers, since the Claude adapter never
  asks, which **changes** v2.56 A's `_ => {}` list); `Injected` and
  `PressedKey` where the remote text or key is handed on
  (`sendRemoteText`/`sendRemoteKey`, `queue_remote_text`/`queue_remote_key`);
  `Drafted` when dictated words reach the prompt box; `Refused` for an
  empty prompt box on Send Prompt Box (built-in mode), nothing to
  replay, and (Tauri) a hold refused for no folder or a capture still being
  written down.
- Tauri's Send Prompt Box: the runtime can't see the prompt box, so a
  `Deliver(Intent::SendDraft)` press runs its effect (the `sendDraft`
  event), records nothing yet and stores itself as `send_draft_activity`.
  The web view's answer is the press's scope: `command(nothingToSend)`
  gathers `PressedKey { Enter }` (remote mode) or, in built-in mode,
  `Refused { PROMPT_BOX_EMPTY }`, or `Refused { NO_FOLDER_YET }` when
  there is no project folder (the web view answers `nothingToSend`
  whenever `canSend` is false, words in the box or not), and
  `command(intent sendPrompt)` gathers the send. Any other press forgets
  the waiting one; a `sendPrompt` with none waiting (the Send button)
  records nothing.
- A hold records when its capture ends, with a scope around the ending:
  the words sent or drafted, heard nothing, the microphone failing or
  vanishing, speech permission refused. The owner is taken when the
  capture stops (macOS `stopPushToTalk`; Tauri `end_capture` moves it to
  `transcribing_activity` for `transcribed`), so a later capture can't
  inherit it. A toggle capture (the mic button, ⌘D/⇧⌘D, Ctrl+D) clears
  the owner and makes no entry; so do the on-screen buttons and keyboard
  shortcuts, and a protocol client's intents.
- macOS: a hook the session accepted (non-empty effects: remote mode, a
  session in the project folder, not PowerUp's own) records
  `activityHookEntry`, PostToolUse excepted. A remote delivery failure
  that answers while its press is still open is that press's result (its
  Error note); a later one records `delivery_failed_entry` with the target
  as it was when the words were handed on (`sendRemoteText`/`sendRemoteKey`
  keep the label for their completion), not as it is when the failure
  answers. Tauri's jobs always answer later, so `remote_done(Err)` always
  records the Failure entry, naming the label `queue_remote_text`/
  `queue_remote_key` kept for that job: a FIFO `remote_labels`, one per
  text or key job, popped by each `RemoteOutcome::Done` (the worker
  answers every text or key job once, in order; an empty queue falls back
  to the target now).
- The target: harness from the config's harness kind and ACP agent; remote
  from the target kind, the pinned cmux workspace else the one cmux has
  selected (macOS `remote.cmuxWorkspaces`, Tauri `remote_cmux`), the app's
  name (macOS `RemoteControlService.targetAppName(bundleID:)`, shared with
  the mode chip; Tauri the configured window name) and the session's
  `remote_focus_label`. In Automatic the feed names what cmux had selected
  at the last check, which may differ from what the send picks.

**D. Surfaces.** macOS: `AppState.activity: [CoreBridge.ActivityEntry]`
(`@Published private(set)`), shown as the sidebar's Activity card under
Controls: each line two lines at most, selectable, status lines dimmer,
failures amber; "Press a button to see what it does." when empty; a
caption that it holds the last 20 and is kept only while PowerUp runs.
Tauri: `UiActivity { kind: "press"|"status"|"failure", control, action, result, line }`
(camelCase), `UiEvent::Activity { entries }` (`{"type":"activity","entries":[…]}`,
the whole feed after each new entry) and `Snapshot.activity`; `view.js`'s
`reduce('activity')` replaces the list (a bad payload is `[]`),
`fromSnapshot` carries it and `activityRows(activity)` gives each row's
class and the empty text; `index.html` has a collapsed `<details id="activity">`
between the transcript and the composer, drawn by `app.js`'s
`renderActivity()` as textContent only. Tauri has no hook statuses: it
has no listener yet (v2.56 G).

**E. Privacy.** The feed is in memory only: never written to disk, never
broadcast to protocol clients (it is in no server message), gone on quit.
Prompt text in it is kept as sent. `docs/privacy.md` says so.

**F. Tests.**

- Core: `activity.rs` unit tests and `rust/powerup-core/tests/activity.rs`
  (every label; both harness targets; the remote target against
  `view/mode-chip.json`, the "?" case and the focus; Talk with the
  ultracode prefix, Dictate, heard nothing, the cancel; Send Prompt;
  Approve answered, with nothing waiting and armed; Interrupt here and in
  the target; Shift-Tab; remote sent and typed; unmapped; refusals; error
  and note precedence; the per-action words; every hook kind; the failure
  entry; the cap). `powerup-core-ffi` `activity.rs` round-trips the
  exports.
- Swift: `Tests/PowerUpCoreTests/CoreActivityBridgeTests.swift` (the
  generated API); `AppStateActivityTests` through the seam: R2 Talk,
  L2 Dictate, heard nothing, two holds, D-Pad Up Send prompt, ✕ with and
  without a permission request, ○ Interrupt, PS Button unmapped, an
  unmapped F19 and media key making none and a mapped F18 making its
  line, the refusals for an empty prompt box and nothing to replay, the
  mic button and Send Prompt Box making none, test mode making none,
  the cap with ids kept, remote mode with a pinned `workspace:11`
  (Send prompt and Interrupt), a failure answering at once and one
  answering later (a deferred injector) that names `workspace:11` though
  the pin moved to `workspace:3` meanwhile, an accepted Stop hook and the
  PostToolUse heartbeat, a built-in mode hook making none, and nothing of
  the feed in any broadcast (`RemoteListener.broadcastObserver`, a test
  seam) or the welcome snapshot, with a new AppState starting empty.
- Tauri: `rust/powerup-app/tests/activity.rs` (the core's mocks, no
  remote sink): Talk and its `activity` event, Dictate and heard nothing,
  two holds, Send prompt, Approve answered, Interrupt, PS and F19
  unmapped, the mic button and test mode making none, remote Send prompt
  and Interrupt naming `cmux ws 11` and a failed job's own line, a failed
  job naming its own target after the pin moved, Send Prompt Box recorded
  when the window answers (Enter in the target, the empty-box refusal,
  the box's words, and the Send button making none), remote dictation
  typed into the target, the cap; `ipc.rs` pins the event's
  shape; node pins `reduce`, `fromSnapshot` and `activityRows`.
- Ledger: HK-436.

**G. Left for the maintainer.**

1. macOS: an R2 Talk and a ✕ in remote mode against a disposable cmux
   workspace (`cmux new-workspace --name powerup-test --command cat --focus false`,
   closed afterwards) show "cmux ws N" in the card; a Stop hook from a
   session in the project folder shows "finished".
2. macOS: the card's height next to the Controls card on a small window.
3. Windows and Linux: the Activity panel fills from a pad and from F13–F24;
   a remote press names the target.

The Windows and Linux hand checks are in `docs/community-testing.md`
("Activity panel checks").

# v2.58 addendum — Hook read-back in the Tauri app (#266)

Issue #266, ADR 0014; no spec step. It builds on v2.33 (`WindowsHookHost`,
`hook_relay`, `LoopbackSockets`), v2.14 (the hooks merge), v2.15 (the
listener policy), v2.56 (remote mode in the Tauri app; this replaces its
G) and v2.57 (the activity feed's hook entries). It answers v2.56 I.7:
read-back became its own ticket, #266, and the maintainer approved it
there. It adds one private app module (`powerup_app::readback`), two IPC
commands, one Setting key, one status field and one Settings field. No
core, ffi or Swift API changes. One dependency feature is new: windows-sys
`Win32_Security_Cryptography`. **The change:** in remote mode the Windows
and Linux app now hears Claude Code's hooks. The status pill, the light
bar, spoken replies, the activity feed and the focus chip follow a remote
session, as on macOS with the hooks installed.

**A. The platform crate (`powerup-platform-windows`).** This is portable
code, used on Linux too, as `StdProcesses` already is.

- `WindowsHookHost` gains `pub command_record: PathBuf`. `Default` puts it
  beside the relay configuration as `hook-command.txt`
  (`COMMAND_RECORD_NAME`). `powerup-dev` uses its own record,
  `hook-command-dev.txt`, so the harness never takes the app's command
  for a moved copy of itself. They still share `hook-relay.json`.
  - `registration()` strips a verbatim prefix from the program first
    (`strip_verbatim`: `\\?\C:\…` is `C:\…`, `\\?\UNC\srv\share` is
    `\\srv\share`). Neither shell runs `"//?/C:/…"`. It then sets
    `Registration.legacy` to the recorded command when that differs from
    the current one. So a moved program reads OutOfDate, Install replaces
    its entries, and Remove takes out both.
  - Off Windows, a program path with `\` is refused with a "Move PowerUp"
    sentence. Inside a POSIX double-quoted string a backslash escapes, and
    `relay_command` would turn it into `/`.
- `pub fn refresh_config(&mut self, port: u16, token: &str) -> PlatformResult<bool>`
  rewrites the relay configuration only when the settings already
  register this program (`is_registered`, the legacy spelling included)
  and the bytes differ. It reads `settings.json` and never writes it, and
  it takes no backup. It is macOS `syncListener`'s "rewrite the script,
  never settings.json". It returns true when it wrote.
- `install` writes the configuration, merges, then writes the record.
  `uninstall` removes the entries, the configuration and the record.
- Every write goes through a temporary file and a rename:
  - On unix the temporary file is created 0600, so the relay
    configuration and the record are private. A settings write copies
    the original file's mode onto it before the rename. A new settings
    file stays 0600.
  - A symlinked settings file (stow, chezmoi) is written through to its
    target, so the link stays a link. The backup is taken beside the link.
  - A refused edit is a sentence: "<path> was left as it is: it isn't a
    JSON object PowerUp can read. Fix the file, then try again." (and the
    same for `hooks` and an event that isn't a list).
- `hook_relay::new_token() -> Option<String>` gives an uppercase v4 UUID
  (`UUID().uuidString`'s spelling). The bytes come from
  `BCryptGenRandom(BCRYPT_USE_SYSTEM_PREFERRED_RNG)` on Windows and 16
  bytes of `/dev/urandom` on unix. It is `None` when the source fails.
  `powerup-dev`'s hash-based `harness_token` is gone; it uses this.
- `hook_relay::relay`: on unix the detached copy gets `process_group(0)`,
  so a hook runner that kills the hook's group can't kill the post.

**B. The entry point (`rust/powerup-app/src/readback.rs`, `main.rs`).**

- `pub enum RelayCall { Hand { config: PathBuf }, Post { config: PathBuf } }`.
- `pub fn relay_call(args: &[OsString]) -> Option<RelayCall>`:
  - `args` are the arguments after the program name;
  - the shape is `hook-relay [--post] [--config PATH]`; the configuration
    defaults to `hook_relay::default_config_path()`;
  - anything else is `None`, and the window starts.
- `pub fn run_relay(call)`: Hand runs `hook_relay::relay(&program, &config)`
  with `relay_program(..)` for the program; Post runs
  `post_from_stdin(&config)`. Every failure is silent, and the exit is
  always 0. A Stop hook that exits 2 would keep Claude from stopping.
- `pub fn relay_program(appimage: Option<OsString>, appdir: Option<OsString>, current_exe: Option<PathBuf>) -> Option<PathBuf>`:
  - `$APPIMAGE` only when `$APPDIR` is also an absolute path and
    `current_exe` is under it, so the process really runs inside its own
    mount. Inside an AppImage `current_exe` is a transient `/tmp/.mount_*`
    path. `$APPIMAGE` alone isn't enough: every child of any
    AppImage-packaged program inherits it, a terminal included.
  - Otherwise `current_exe` without a verbatim prefix. The registration
    and the detached copy both use this program.
- `main()`'s first statement dispatches a `RelayCall` and returns: no
  store, no Tauri builder, no window. On Windows release builds the GUI
  subsystem means no console window.
- `pub fn read_back_supported(os: &str) -> bool`: `windows` and `linux`
  only.

**C. The listener (`readback.rs`).**

- `pub struct ReadBack { pub hooks: WindowsHookHost, listener: Listener, sockets: Box<dyn SocketHost + Send>, key: Option<(u16, String)>, status: ListenerStatus, pending: Vec<ReadBackEvent> }`.
- `pub enum ReadBackEvent { Status(ListenerStatus), Hook(HookPost), Welcome(ConnectionId) }`.
- `ReadBack::new(hooks, sockets)`; `status()`; `port()`.
- `sync(port, token) -> bool` calls `Listener::start` only when (port,
  token) changed since the last start, and is true when it started. The
  core's start is itself a no-op on the same pair while ready (HK-289).
- `restart(port, token)` stops, then starts, as macOS `restartListener`.
  `stop()` forgets the key.
- `poll()`: `sockets.poll()`, then `drive::listener_step`, then
  `carry_out_listener_effects`. Of the effects left for the app:
  - `Publish` becomes `Status` when it changed;
  - `DeliverHook` for the current generation becomes `Hook`; others are
    dropped;
  - `Welcome { connection }` becomes `Welcome`, which the runtime answers
    at once, in the same poll, with `ReadBack::welcome(connection, &snapshot)`;
  - `DeliverIntent`, `DeliverRegistration`, `DeliverControl` and
    `DeviceGone` are dropped (ADR 0014 point 5); **superseded by v2.63 A**:
    they are kept, the first three for the current generation only;
  - the plugin token is never set.
  Events from `sync`, `restart` and `stop` wait in `pending` for the next
  `poll`.
- The welcome snapshot is macOS `protocolSnapshot`'s:
  `[ServerMessage::Status(app_status), ServerMessage::Session(..)]`, with
  `tokens: 0` and the config's control mode. **Differs from macOS:**
  nothing is broadcast after the welcome (no status, session or
  transcript messages), and intents aren't acted on. **Superseded by
  v2.63 B and C.**
- `pub fn placed_path(path: &str) -> Option<PlacedPath>` (macOS
  `PlacedPath.place`, HK-398):
  - `None` for a blank path;
  - `standardized` is the lexically normalized path (`.` dropped, `..`
    taken back), symlinks left as they are; `name` is its last
    component, or the root itself;
  - `components` come from `std::fs::canonicalize` without the verbatim
    prefix. For a folder that is gone, the deepest folder above it that
    exists is resolved and the rest appended as written, as
    `resolvingSymlinksInPath` resolves what exists;
  - the root is one component: `/` on unix, the drive and the root
    together on Windows (`C:\`);
  - on Windows `canonicalize` gives the on-disk case and an upper-case
    drive letter, so `c:\work` and `C:\Work` place alike where they exist.
  The project folder is already canonical (`AdoptProject` uses
  `placed_folder`, which now strips the prefix with the same
  `strip_verbatim`), and both sides are placed by `placed_path`, so the
  components compare alike.
- `pub fn label_cwd(cwd: &str, os: &str) -> String`: on Windows each `\`
  becomes `/`. The core's labels (`last_path_component`, used by
  `activity::hook_entry` and `session::remote::focus_label`) split on `/`
  only. Without this, `C:\work\app` would label the feed line, the focus
  chip and the focus order with the whole path. Membership uses
  `cwd_place`, not this.

**D. The runtime (`runtime.rs`).**

- New fields `read_back: Option<ReadBack>`, `hooks_error: Option<String>`
  and `hooks_notice: Option<String>`.
- `pub fn set_read_back(&mut self, read_back: ReadBack)`. `main.rs` calls
  it before launch, under `cfg(any(windows, target_os = "linux"))`, with
  `WindowsHookHost { program: relay_program(..), ..Default::default() }`
  and `LoopbackSockets::new()`. That is the only place the real-path host
  is built. (**v2.71 B**: `set_read_back` then points the host at the
  chosen Claude Code settings folder; the host's own path stays the
  default, and nothing else looks the real path up.) Tests call it with sandboxed paths and mock sockets. Without
  one there is no listener and no Install. `read_back()` reads it back.
- `pub fn sanitized_port(port: i64) -> u16`: outside 1024...65535 it is
  `DEFAULT_LISTENER_PORT` (macOS `AppState.sanitizedPort`).
- `sync_listener(out)` (macOS `syncListener`):
  - an empty token does nothing;
  - `read_back.sync(sanitized_port(listener_port), token)`, and when it
    started, `hooks.refresh_config` (its error is ignored, as macOS
    ignores `try?`).
  - It runs from `launch()` and after `UpdateSettings` changes
    `listenerPort`. Install calls `restart`. `shutdown()` stops the
    listener.
- `poll()` drains `read_back.poll()` before the driver's poll. A changed
  `Status` sends `SettingsChanged`; a `Hook` goes to the session; a
  `Welcome` is answered.
- `pub fn hook_post(&mut self, hook: HookPost) -> Vec<UiEvent>` (macOS
  `wireListener`'s `onEvent`), the same path the listener takes:
  - builds `HookEvent { kind, text, session_id, cwd: label_cwd(cwd), cwd_place: placed_path(cwd) }`
    and the project from `config.project_dir` through `placed_path`;
  - calls `session.hook_event(&ctx, &event, project.as_ref())`;
  - when the effects are non-empty, records
    `activity::hook_entry(kind, text, label_cwd(cwd))`. PostToolUse makes
    none, the core says;
  - `carry_out(effects)`, then `finish`.
  - So in remote mode UserPromptSubmit and PostToolUse light the bar and
    show "thinking". Stop clears them, adds an Assistant transcript entry
    (`UiEvent::Entry`, labelled `[name] ` from another folder), speaks the
    reply and keeps it for Replay. Notification is a System entry plus
    "Claude needs your attention" spoken. SessionEnd releases the turn.
    Built-in mode and other folders are ignored by the core.
- `UiCommand::InstallHooks`:
  - with no read-back: `READ_BACK_UNSUPPORTED`, "Read-back runs on
    Windows and Linux.";
  - with an empty token: `NO_LISTENER_TOKEN`, "PowerUp has no listener
    token yet — reopen Settings and try again.";
  - else `hooks.install(port, token)`, then `restart`, then
    `HOOKS_INSTALLED` ("Claude Code hooks installed — replies from any
    terminal session will be read back.") as the notice and as a System
    transcript entry, as macOS appends it;
  - an error goes to `hooks_error` as the host's friendly text.
- `UiCommand::RemoveHooks`: `hooks.uninstall()`, then `HOOKS_REMOVED`
  ("Claude Code hooks removed.") the same way.
- Both send `SettingsChanged`. A success clears `hooks_error`; an error
  clears the notice. A port change clears the notice. The notice is a
  Settings line, so the confirmation survives a window that stops drawing
  bubbles.
- `Setting::ListenerPort(i64)` is stored raw, as macOS does.
- `UiStatus.remote_focus: Option<String>` comes from
  `session.remote_focus_label()`, only in remote mode.
- `status()` and `show_light()` share a private `app_status()`.

**E. IPC and UI.**

(**Amended by v2.72 G and H.3**: Tauri reads Settings at start and on
every change, and the read-back rows are split between Where Input Goes
and Plugins → Local Listener.)

- `UiRemote.read_back: UiReadBack`, camelCase: `supported`, `listening`,
  `problem` (`ListenerProblem::message`, or `NO_LISTENER_TOKEN` for an
  empty token), `port`, `hooks` (`notInstalled` | `installed` |
  `outOfDate` | `unknown`, from `hooks.state(port, token)` read when
  Settings is built, never per poll), `settingsPath`, `hookCommand`,
  `error` (the last failure, or why this program can't be registered) and
  `notice`.
- New commands `installHooks` and `removeHooks`; new setting
  `listenerPort`; new status field `remoteFocus`.
- `settings.js` Remote → Read-back replaces the v2.56 note:
  - a dot and "Listener running on 127.0.0.1:PORT", or the problem;
  - a Port field (1024–65535);
  - the hooks line (macOS `hookStatusLabel`'s words), **Install Claude
    Code Hooks**, and **Remove Hooks** (disabled while not installed);
  - the error or the notice;
  - "Installing adds PowerUp to <settingsPath> (a backup is made first).
    Start a new Claude Code session afterwards.", and the hook command;
  - when unsupported, only "Read-back runs on Windows and Linux.".
  - Everything is drawn with textContent, and no `ui/*.js` file holds a
    URL (`no_socket.rs` forbids `http://`, `https://` and `innerHTML`), so
    there is no curl example. The token isn't shown (macOS shows it with
    Copy and Copy curl Test). **Superseded by v2.63 E**: the token is shown
    read-only, with Copy.
- `view.js`: pure `readBackRows(settings)`, `hookStatusLabel(hooks)` and
  `focusChip(status)`. `headerChips` puts the focus chip after the mode
  chip, as macOS's `TopInfoBar` does, so `app.js` draws it with the other
  chips, textContent only. `fromSnapshot` carries `remoteFocus` inside
  `status`. `settingValue('listenerPort', raw)` is a whole number.

**F. Tests.** All hermetic:

- every settings, relay configuration and record path is under a fresh
  temporary folder, and each host asserts it is not `real_settings_path()`;
- listeners use the core's `MockSockets` behind a test-only
  `SharedSockets(Arc<Mutex<MockSockets>>)` that implements
  `SocketHost + Send` (the test keeps one handle to push events and read
  calls), or `LoopbackSockets` on a free port that is never
  `DEFAULT_LISTENER_PORT`;
- no real claude, cmux or running PowerUp is touched, and no remote
  worker is set, so remote jobs only queue;
- the app binary runs only as `hook-relay` against a fake TCP listener,
  with `APPIMAGE` and `APPDIR` removed and `HOME`, `USERPROFILE`,
  `LOCALAPPDATA`, `APPDATA`, `XDG_DATA_HOME` and `XDG_CONFIG_HOME` in the
  sandbox.

The tests:

- `powerup-platform-windows` `tests/hooks.rs`:
  `refreshing_the_port_rewrites_only_the_relay_config`,
  `a_moved_program_is_out_of_date_and_install_replaces_its_entry`,
  `remove_takes_out_the_recorded_command_too`,
  `the_relay_config_and_record_are_private_and_settings_keep_their_mode`
  (unix), `a_symlinked_settings_file_stays_a_symlink` (unix) and
  `a_backslash_in_the_program_path_is_refused` (not Windows). Units:
  `new_token_is_a_random_v4_uuid` and `the_verbatim_prefix_is_stripped`.
- `readback.rs` units: `relay_call_reads_hook_relay_post_and_config`,
  `anything_else_starts_the_window`,
  `the_appimage_is_the_program_only_inside_its_own_mount` (an inherited
  `APPIMAGE`, relative and empty values),
  `read_back_runs_on_windows_and_linux_only`,
  `placed_path_names_and_resolves` (a symlink on unix, a missing folder),
  `the_root_is_one_component` and
  `windows_folders_are_labelled_by_their_last_name`.
- `tests/readback.rs`: the listener on the configured port, 80 binding
  the default and an empty token binding nothing; a failed bind shown in
  Settings; a UserPromptSubmit then a Stop in remote mode driving
  "thinking" and the amber light on a mock pad, the 204, the Assistant
  entry, the spoken reply, "speaking", then "idle"; built-in mode and
  another folder ignored; a Notification as a System entry and the spoken
  cue; Stop as an activity line and PostToolUse as none; a wrong token
  answered 403 and never delivered; a protocol client welcomed with the
  status and the session, and its intent run nowhere; Install and Remove
  through the sandboxed host (backup, foreign hooks kept, the notice and
  the entry, StopListening before Listen, `installed`, then
  `notInstalled`); a refused settings file left alone with the sentence;
  a port change rebinding and rewriting only the relay configuration;
  the same port binding nothing; an empty token refusing Install; no
  read-back offering nothing; shutdown stopping the listener; the focus
  chip after Cycle Session Focus; a real post through `LoopbackSockets`;
  `the_app_binary_relays_a_hook_to_a_fake_listener` (exit code exactly 0
  within 2 s, the request line, the token header and the body, nothing
  written in the sandbox's home); and `no_test_builds_the_real_hooks_host`,
  which scans `tests/*.rs`, `readback.rs`, `runtime.rs` and `lib.rs` for
  `WindowsHookHost::default` or `Default::default()` inside a
  `WindowsHookHost { … }` literal.
- `store.rs`: `a_token_is_minted_once_and_kept` (0600 on unix).
  `load_config` stays pure; `Store::load_config_minting()` mints and saves
  at once, as macOS `ConfigStore.init` does (HK-168), and `main.rs` calls
  it.
- `ipc.rs`: `read_back_commands_and_shapes`.
- node (`view.test.js`): the focus chip, and `readBackRows` for each
  hooks state, a listener problem, a stopped listener, an error hiding the
  notice and unsupported.
- CI already runs `cargo test -p powerup-app` and clippy `-D warnings` on
  macos-15, windows-2025 and ubuntu-24.04, and `cargo test` for the
  platform crate on all three. Nothing new is needed.
- Ledger: HK-437, and the Evidence of HK-113, HK-168, HK-245, HK-289 and
  HK-398.

**G. Left for the maintainer.**

1. Windows 11: extract the zip, Install Hooks, then one Claude turn in
   Windows Terminal with Git Bash, and one with `cmd` if it can be forced.
   The bar goes amber, then idle, and the reply is spoken. Remove Hooks.
   Repeat from a folder with spaces and parentheses (`PowerUp (1)`,
   `Program Files (x86)`): `cmd /c` without `/s` strips the outer quotes
   when `(` appears between them. Node's `shell: true` uses `/d /s /c` and
   is safe, but the runner is unverified (v2.33 H).
2. Ubuntu, the deb and the AppImage: the same. Move the AppImage and check
   that Settings says out of date, then Install again. Without libfuse2 an
   AppImage can't start, so its hook can't either.
3. Whether a GUI-subsystem `powerup.exe` gets the hook's stdin under both
   shells.

The Windows and Linux hand checks are in `docs/community-testing.md`
("Hook read-back checks").

# v2.59 addendum — The main window without the chat: last-reply card, prompt box, activity (#267)

(**v2.72 / ADR 0019 place these parts in the Device first window**; what
they show and do is kept.)

Issue #267, ADR 0015; no spec step. It closes decision #258. It builds on
v2.57 (the activity feed) and v2.58 (hook read-back in the Tauri app, so a
remote Stop reaches the card on every OS). It supersedes the MainView
spec's center and bottom bar and its ComponentViews list, the v1.x
"B. Main-window layout" wording "above the transcript", v2.37's transcript
list for the Tauri window, and v2.57 D's place for the feed. It adds one
core function and its bridge, one view rule with a shared table, one IPC
event, one `Snapshot` field, one status field and two web view intent
names. No protocol, config or wire change, and no new dependency. **The
change:** neither window draws a chat. Both show the status, where input
goes, the last reply, the activity feed and a small prompt box.

**A. What the window shows (both apps), top to bottom.**

- The header, as it is (the status pill, the mode chip, the focus chip,
  the controller chip, the session chips; macOS keeps the project picker,
  Interrupt, New Session and Settings in the toolbar).
- `RemoteAXWarningBanner` (macOS) and `PermissionRequestBanner` /
  `#permission`, as they are.
- In built-in mode with no project folder: `NoProjectCard` (macOS) or
  `#project-bar` (Tauri) in place of the card.
- The **Last reply card** (B).
- The **activity feed**, always open, full pane width, its lines
  scrolling in the room left (macOS `ActivityCard` moves out of
  `SidebarPane`; Tauri's `<details id="activity">` becomes a
  `<section id="activity">`).
- The **prompt box**: `PTTTranscriptBanner` / `#voice-banner`, the mic, a
  field of one to three lines (macOS `lineLimit(1...3)`, Tauri
  `rows="1"` with a 5.5em cap) and Send. Tauri also keeps `#notice`, Stop
  and New Session there. macOS `ComposerBar` is renamed `PromptBoxBar`;
  its placeholder, `canCompose` and `send` are unchanged.

The macOS sidebar keeps `ControlsCard`, `KeyboardHintsCard` and the
pairing or pinned card, whose "below the transcript" becomes "by the
prompt box".

**B. The card rule** (shared table `Tests/Fixtures/view/last-reply-card.json`).

```swift
ViewLogic.lastReplyCard(controlMode: String, reply: String?, live: String,
                        working: Bool, speaking: Bool, ttsEnabled: Bool) -> ViewLogic.LastReplyCard
struct LastReplyCard { title: String; body: String?; replying: Bool; empty: String?; caption: String?; replay: ReplayButton }
struct ReplayButton { label: String; intent: Intent; enabled: Bool; help: String }
```

Tauri: `view.js` `lastReplyCard({controlMode, reply, live, working, speaking, ttsEnabled})`
gives the same object, with `replay.intent` the intent's name
(`"replayLastReply"` or `"stopSpeaking"`). The Swift table runner compares
the Swift `Intent` by that name. `replyCardInput(state)` builds the input
from the window's state.

1. When `working` and `live` is not blank: `body = live`,
   `replying = true`, title "Replying…". Otherwise, when `reply` is not
   blank: `body = reply`, title "Last reply". Otherwise `body` is null.
2. `empty` is set only when `body` is null: remote, "When Claude Code
   finishes in your terminal, its reply shows here. This needs PowerUp's
   hooks."; built-in and working, "Claude is working — the reply shows
   here when it's done."; built-in, "Claude's replies show here, and are
   read aloud."
3. `caption`: "Spoken replies are off. Replay still reads it aloud." when
   `!ttsEnabled` (Replay is not gated by the setting in either app:
   `AppState.speakLastReply`, `Runtime::deliver(ReplayLastReply)`); else,
   remote with a body, "From the Claude Code session in your terminal.";
   else null.
4. `replay`: while `speaking`, Stop (`stopSpeaking`, enabled, "Stop
   reading aloud"). Otherwise Replay (`replayLastReply`): while replying,
   off, "Replay works once this reply is done"; with a reply, on, "Read
   the last reply aloud again"; else off, "Nothing to replay yet".
5. Inputs. macOS: `config.controlMode`, `appState.lastAssistantReply`,
   `appState.liveAssistantText`, `working = appState.status == .thinking`,
   `speaking = appState.status == .speaking`, `config.ttsEnabled`. Tauri:
   `status.controlMode`, `state.lastReply`, `state.live`,
   `status.status === 'thinking'` / `'speaking'`, `status.ttsEnabled`.
   **The change:** the old live bubble showed while
   `claude.state == .working`; the card follows the status pill, on
   purpose. It covers ACP turns too, both apps read it the same way, and
   it hides live text while the pill says listening or speaking (the
   precedence of `derived_status`). The card's Stop follows the pill, not
   `TTSService.isSpeaking`.
6. The body is drawn with one level of inline Markdown. macOS: the
   `AttributedString` code moved from `AssistantBubble` into `ReplyText`
   (`ComponentViews.swift`), selectable, in a scroll view capped at 200pt
   that is only as tall as a short reply. Tauri: `inlineMarkdown()` runs,
   each set as textContent, in `#reply-body` with `max-height: 200px;
   overflow: auto`, redrawn only when the text changes so a long reply
   keeps its scroll. No `innerHTML`, and no URL literal in the card's
   strings (`no_socket.rs` forbids both); a link shows its text with the
   address as its tooltip, as before (superseded by v2.64 C and D: a web
   link opens in the default browser, and the Markdown follows Apple's
   parser). The UIs never shorten the stored text.
7. The button calls `appState.handle(card.replay.intent)` on macOS and
   `intent(name)` on Tauri. Like every on-screen button it records no
   activity line (v2.57 C). As an intent it disarms an armed destructive
   request exactly as the pad's Replay does (HK-098); the request stays
   pending.

The card keeps the previous reply across New Session and project
switches, since the core replaces the last reply only with a built-in
turn's result or the focused session's Stop (`SetLastReply`). A
control-mode switch is the one exception: the reply belongs to the session
being left, so `SessionMachine::sync_control_mode` sends
`SetLastReply("")` beside `ClearLiveReply`, once per actual switch and
only when a reply was sent in the mode being left (`has_last_reply`).
Both apps already treat a blank reply as none, so the card shows the new
mode's empty text (in remote mode, the hooks sentence) and never a
built-in reply under the terminal caption, or the reverse. **The change**
to Replay (HK-114): after a switch it has nothing to speak (an error
haptic) until the new mode's first reply. A switch with no reply kept
sends nothing, so macOS's `lastAssistantReply` stays `nil` on a fresh
launch. After a relaunch the card is empty until the next reply.

**C. Tauri IPC additions (no removals).**

- `UiEvent::LastReply { text: String }`, wire
  `{"type":"lastReply","text":…}`. `Runtime::carry_out`'s `SetLastReply`
  arm sets `last_reply` and pushes it when the text changed. An error turn
  sends none.
- `Snapshot.last_reply`, serialized as `lastReply`. `Snapshot` has no
  `rename_all`, so the field has `#[serde(rename = "lastReply")]`.
- `UiStatus.tts_enabled` (`ttsEnabled`), so a Speech toggle (the pad,
  Settings) sends the status again.
- `intent_from_command` names `replayLastReply` and `stopSpeaking` too,
  so the card's button reaches `Runtime::deliver` as the pad's do.
  It also names `toggleTTS`, which the tray's Speak Replies item sends: it
  mapped to nothing before, so the tray could not turn spoken replies off
  and the card's Speech-off caption was reachable only from Settings.
- `UiEvent::Entry`, `Transcript` and `Live` stay: `Live` feeds the card,
  and the transcript events are pinned by `tests/ipc.rs`. `view.js` drops
  `entries` from `emptyState`, `fromSnapshot` and `reduce` (so `entry` and
  `transcript` are ignored as unknown events), adds `lastReply: ''` and
  `reduce('lastReply')` (a non-string is `''`), keeps `live`, and deletes
  `MAX_ENTRIES`, `BUBBLE_KINDS`, `bubbleKind`, `toolParts`, `timeString`
  and `emptyTranscriptPrompt`. `app.js` drops `bubble()`,
  `renderEntries()`, `renderLive()` and the transcript's scroll logic, and
  adds `renderReply()`. `index.html` replaces `<main id="transcript">`
  with `<main id="main">` holding `<section id="reply">` and the feed.

**D. Approvals: unchanged.** The banners (`ViewLogic.permissionBannerText`
and `view.js` `permissionBanner`, pinned by `view/permission-banner.json`)
never sat in the transcript view. `answerPendingPermission(allow:)`,
`UiCommand::AnswerPermission`, ✕/○ through the session, the "The agent
wants to: …" and "Approved."/"Denied." notes (they go to the transcript
file), the spoken "Approval needed" and the feed's `answered "Yes"|"No"`
all stay. In remote mode a terminal's approval prompt reaches the window
as its Notification hook's feed line (`hook_entry`), now the only visible
cue there.

**E. The transcript: kept, not drawn.** `AppState.appendEntry` still
appends to `transcript` (at most 800), calls `TranscriptStore.append` and
broadcasts `.transcript(entry)`; Tauri's `append` still saves to the
store and sends `UiEvent::Entry`. `restorePersistedTranscript` and the
Tauri `show_project` restore still run. Restored history is not broadcast
on macOS (it never was), and the Tauri app sends protocol clients nothing
after the welcome (ADR 0014; **superseded by v2.63 C**: it broadcasts the
status, the session and each new entry, as macOS does). Remote unfocused replies still go to the
transcript.

**F. Error notes in the feed (core addition).**

- `powerup_core::activity::error_note_entry(target: &ActivityTarget, remote_mode: bool, message: &str) -> Option<ActivityEntry>`:
  pure and total. A Failure entry: control the remote target in remote
  mode, else the harness ("Claude Code", "opencode (ACP)"); action empty;
  result the trimmed message. `None` for a blank message. The line reads
  "Claude Code · No Claude session is running. …".
- FFI: `activity_error_note_entry(target, remote_mode, message) -> Option<CoreActivityEntry>`
  inside `contain`. Swift: `CoreBridge.activityErrorNote(target:remoteMode:message:)`;
  a core failure makes no entry.
- Where it is recorded: in the transcript append path, the one place every
  note passes (`AppState.appendEntry`, Tauri `append_note`), when the kind
  is Error and no press scope is open (`activitySteps == nil`,
  `activity_steps.is_none()`). So it covers session errors (a refused
  send, an error turn, a CLI that isn't found, an ACP agent that can't
  start) and the apps' own (macOS: the microphone vanishing mid-recording,
  speech recognition not allowed; Tauri: a folder that can't be adopted,
  the microphone failing or a transcription error in a toggle capture,
  "Couldn't speak the reply", a model download failure, a settings,
  uinput or restore-token save failure).
- A remote delivery failure opts out (`appendEntry(…, errorLine: false)`
  from `reportRemoteFailure`; `append_note(…, false, …)` from
  `remote_done`): it already records `delivery_failed_entry`, or is its
  press's result, so there is never a second line.
- An error inside a press stays that press's result (v2.57 C). A Failure
  line made outside a press is not a press line: a mic-button capture or
  an on-screen button still records no press line (v2.57 C), but an
  error it causes is now a line of its own.
- **The change** to HK-436's "notes from the append path alone, never also
  from the appendTranscript arm": steps are still gathered only there, and
  this line is recorded there too, never in the session-effect arm.

What stays only in the transcript file (ADR 0015): battery low, a
microphone or speaker going away or back, "Spoken replies on/off", the
focus notes, "… session ended before replying.", the hooks' installed and
removed notes (Settings → Remote shows the state), a built-in harness
Notification (still spoken) and other System notes.

**G. Removed.**

- `MainView.swift`: `ConversationPane`, `TranscriptScrollView` and its
  scroll logic. New: `MainPane`, `LastReplyCardView` (with
  `ReplyHeightKey`) and `PromptBoxBar`.
- `ComponentViews.swift`: `TranscriptBubble`, `UserBubble`,
  `AssistantBubble` (its Markdown moved to `ReplyText`), `AssistantAvatar`,
  `ToolRow`, `CenteredNote`, `TypingIndicator`, `LiveAssistantBubble`,
  `EmptyTranscriptCard`, and `Theme.toolSymbol` / `Theme.timeString`.
- `ViewLogic.emptyTranscriptPrompt` and its test.
- Tauri: the bubble markup, code and styles (`.transcript`, `.entries`,
  `.entry`, `.bubble`, `.live`, `.typing`, `.tool-*`, `.note`, `.avatar`).

**H. Tests.**

- Shared table `view/last-reply-card.json` (16 cases: idle with no reply;
  working with nothing streamed; streaming; a finished reply; a previous
  reply kept until text streams; streaming over a kept reply; speaking →
  Stop; live text while speaking not shown; Speech off; remote with no
  reply; remote with a reply; remote with Speech off; a whitespace reply;
  whitespace live text; remote right after a mode switch, the reply
  blanked; remote while working), played by
  `ViewFixtureTests.testLastReplyCardTable` and
  `ui-tests/view-fixtures.test.js`.
- `AppStateLastReplyTests` through the seam: a streaming turn (Replying…,
  then the reply); an error turn keeping the previous reply and adding one
  Failure line; a refused send outside a press making a Failure line and
  inside a D-Pad Up press only the press line; a late remote failure making
  only its delivery line; Replay speaking through recorded TTS with no
  line, Stop once speaking; New Session keeping the card; the transcript
  file under the sandbox's support folder still holding the user and
  assistant entries and the `.transcript` broadcasts
  (`RemoteListener.broadcastObserver`); a destructive approval armed and
  confirmed from the pad, with "The agent wants to:" and "Approved." in the
  file; the banner's Allow; the card's Replay disarming an armed request;
  only the focused remote session's Stop reaching the card; a control-mode
  switch blanking the card both ways (the hooks sentence in remote mode,
  Replay speaking nothing); a terminal's Notification in the feed.
- Session scenario `session/control-mode-switch-clears-the-last-reply.json`
  (a built-in reply blanked by the switch to remote, a terminal Stop
  blanked by the switch back), played by `SessionScenarioTests` and
  `tests/session.rs`; core unit test
  `a_mode_switch_with_no_reply_kept_sends_no_blank_reply`.
- Core: `activity.rs` unit test `an_error_note_names_where_input_goes`;
  `tests/activity.rs` `an_error_note_outside_a_press_is_a_failure_line`
  (trimmed, the ACP name, the remote target, blank). FFI round trip in
  `the_bridge_makes_and_records_entries`. Swift
  `CoreActivityBridgeTests.testAnErrorNoteCrossesAsAnOptionalFailureLine`.
- Tauri: `ipc.rs` (`events_are_tagged_for_the_web_view` pins
  `{"type":"lastReply","text":"Hi there."}`; `intents_are_named_as_the_core_names_them`
  adds Replay and Stop); `tests/ipc.rs` (the `lastReply` event after a
  turn and `snapshot.lastReply`, none for an error turn, `ttsEnabled`
  after a Speech change; `a_control_mode_switch_blanks_the_last_reply`;
  `the_trays_speak_replies_item_turns_spoken_replies_off_and_on`, since
  the tray's `toggleTTS` now reaches `Intent::ToggleTts`); `tests/activity.rs`
  (`an_error_outside_a_press_is_a_failure_line` in both modes,
  `a_press_error_is_its_result_and_a_launch_error_its_own_line`, and a
  failed job making no second line); `tests/readback.rs`
  (`only_the_focused_sessions_stop_reaches_the_last_reply_card`);
  `tests/permission.rs`
  (`the_approve_intent_arms_and_confirms_and_the_cards_replay_disarms`).
- Node `view.test.js`: `reduce('lastReply')` and a bad payload,
  `fromSnapshot`'s `lastReply`, no `entries`, `entry`/`transcript` leaving
  the state alone, `replyCardInput`.
- Ledger: HK-438.

**I. Left for the maintainer.**

1. macOS: a built-in turn shows "Replying…" then the reply; Replay and
   Stop on the card; an error turn's amber line in the feed; the card and
   the feed on the smallest window (980×640); the per-project transcript
   file still growing.
2. macOS, remote mode against a disposable cmux workspace
   (`cmux new-workspace --name powerup-test --command cat --focus false`,
   closed afterwards): a Stop hook from the project folder fills the card
   with the terminal caption.
3. Windows and Linux: the same as 1 and 2, with the hooks installed
   (v2.58).

The Windows and Linux hand checks are in `docs/community-testing.md`
("Main window checks").

# v2.60 addendum — The profiles folder in the Tauri app (#271)

Issue #271; no spec step. It builds on v2.24, v2.28, v2.29, v2.51 and
v2.54. It supersedes v2.24 B's "Location" line ("The other OSes' folders
arrive with their apps") and v2.51 A's "It passes no profile files", and
amends v2.29 A for the Tauri app. It adds two web view commands, three
`UiSettings` fields and one `UiProfile` field, all app-private IPC. No
protocol, config or core change, no new module and no new dependency (Show
Folder spawns the system's opener with `std::process`, as Open Bluetooth
Settings does, v2.53). No ADR. **The change:** the Windows and Linux app
reads the person's profile files, lists them in Settings → Plugins and
gives each a Buttons tab.

**A. Location.** `Store::profiles_dir()` is `root/Profiles`, where root is
`store::default_root()` (v2.37):

- Windows: `%APPDATA%\PowerUp\Profiles\`
- Linux: `$XDG_CONFIG_HOME/PowerUp/Profiles/`, else
  `~/.config/PowerUp/Profiles/`
- a developer's Mac: `~/Library/Application Support/PowerUp (Tauri
  dev)/Profiles/`, never the macOS app's folder.

**B. The scan.** `store::read_profile_sources(dir)` returns
`(Vec<ProfileSource>, Vec<ProfileProblem>)`, as macOS
`ProfileLibrary.rescan` reads the folder:

- A missing or unlistable folder is an empty one.
- It reads each entry directly in the folder whose name ends in `.json`
  (any case) and doesn't start with `.`, following a symbolic link. Only
  a regular file is read: subfolders are skipped (so is anything else that
  isn't a file).
- A file it can't open is a problem: "PowerUp couldn't open it.", as on
  macOS.
- A name that is not valid Unicode is read with `to_string_lossy`.

The sources go through `profile_file::load_profiles` unchanged. The
problems are merged with the loader's and sorted by the byte order of
their names, as macOS does.

- `Runtime::rescan_profiles()` keeps the result (a `ProfileLoad`). With no
  store it does nothing.
- main calls it once at start-up, right after the runtime is made.
- `{type: "rescanProfiles"}` calls it and answers `settingsChanged`.

**C. Plugins.** `Runtime::plugins()` passes `user_profiles`
(`UserProfile::from` each kept profile) and the problems into
`InventoryInput`. The order, the source text ("Profiles folder · <file>")
and the states are the core's (v2.28 A): a kept file is `on` or `off`, a
failed file `failed` with the loader's sentence, which the window shows as
"Didn't load: …". It still passes no registered devices.

**D. Buttons.** `Runtime::profiles()` lists the built-ins, unchanged, then
each kept file profile in load order. `UiProfile` gains `source`:
`"builtIn"` or `"file"`. A file profile's tab has:

- `mapping`: the stored one, else the file's `defaultMapping`. The rule is
  the whole stored mapping or the whole file default, never a mix; the
  private `effective_mapping_with(config, id, fallback)` holds it, and the
  public `effective_mapping` and `set_action` keep their signatures;
- `picture`: null (v2.54), so the editor shows the list;
- `off`: false;
- `in_use`: computed as for a built-in, so it can't hold yet: no pad
  attaches to a file profile (v2.24 C, "Not yet applied").

`setAction` seeds a file profile's first edit from that same effective
mapping, so the other controls keep the file's defaults. `resetMapping`
drops the stored mapping, so the file's defaults come back. `shownProfiles`
hides a profile that is off (v2.28 D), a file profile included. The
pairing steps show only for the three gamepad built-ins (`view.js`
`showsPairing`), never for a file profile or the keys profiles.

**An intended difference.** The macOS mapping window shows only the
built-in tabs and the active registered device, not profiles-folder files.
The Tauri Buttons tab goes past it, as #271 asks; `docs/parity.md` records
it.

**E. Settings → Plugins.**

(**Placement superseded by v2.72 G**: the folder header is in Plugins →
Profiles.)

The Profiles group starts with a header:

- The folder's path (`UiSettings.profilesFolder`, null with no store), as
  selectable text with the path as its title.
- **Show Folder** (`showProfilesFolder`). It creates the folder if missing,
  then the system opens it off the runtime's lock
  (`take_profiles_folder()`, taken once):
  - Windows: `explorer.exe <path>`. Explorer's exit code means nothing, so
    it is reaped on a thread and not read.
  - Linux: `xdg-open <path>`, else `gio open <path>`
    (`powerup_platform_linux::bluetooth::open_command`, reused for links
    later).
  - It is shown only when `canShowProfilesFolder` is true: Windows, or
    Linux with either opener on the `PATH`. Elsewhere (a developer's Mac)
    it is hidden.
  - A failure, of the folder or of the opener, shows "Couldn't open the
    profiles folder: <error>" (`profilesFolderProblem`). The next try
    clears it.
- **Rescan** (`rescanProfiles`).

**F. Tests.**

- `store.rs`: `profiles_dir` is `root/Profiles`; `read_profile_sources`
  keeps `a.json` and `B.JSON` and skips `.hidden.json`, `notes.txt` and a
  folder named `sub.json`; a missing folder is empty.
- `tests/devices.rs`, each with a temp store root, never
  `default_root()`: `profile_files_show_in_plugins`,
  `a_file_with_a_built_in_id_is_reported`,
  `rescan_profiles_command_picks_up_new_files`,
  `file_profiles_get_a_buttons_tab`, `no_store_no_profiles_folder` and
  `show_profiles_folder_is_taken_once_where_it_works` (the take-once seam
  only: no test spawns explorer, xdg-open, gio or open).
- `ipc.rs`: the two commands read, and the new fields are camelCase.
- `powerup-platform-linux`: `open_command` with an injected `on_path`.
- Node `view.test.js`: `profilesFolderView`, `showsPairing` and
  `shownProfiles` hiding an off file profile unless it is picked.

**G. Left for the maintainer.**

1. Windows: Settings → Plugins → Show Folder opens Explorer at
   `%APPDATA%\PowerUp\Profiles`, creating it the first time.
2. A Linux desktop (and inside the AppImage): Show Folder opens the file
   manager at `~/.config/PowerUp/Profiles`.
3. Either OS: drop a broken `.json` in the folder and press Rescan; its
   error shows. Drop a valid one: it gets a Plugins row and a Buttons tab
   with its default layout. Turn it off: its Buttons tab goes.

# v2.61 addendum — Profile match rules applied when a gamepad connects (#270)

Issue #270; no spec step. It builds on v2.20, v2.24, v2.28, v2.31, v2.60
and ADR 0016. It supersedes v2.24 C's "Not yet applied" bullet and v2.60
D's "`in_use` … can't hold yet". It changes the profile file format (an
additive key, still format 1), the platform contract (`ConnectedDevice`),
the config schema (`controllerProfiles`) and adds core and FFI exports.
**The change:** when a gamepad connects, on macOS and in the Windows and
Linux app, a profile file whose match rule holds for it is the profile it
uses, unless the person picked one by hand; Settings → Buttons says which
profile and why.

**A. The `element` key.** Each control of a profile file may carry
`element`, one of `profile::GAMEPAD_ELEMENTS` (`south`, `east`, `west`,
`north`, `dpad-up` … `dpad-right`, `left-shoulder`, `right-shoulder`,
`left-trigger`, `right-trigger`, `left-stick`, `right-stick`, `back`,
`start`, `guide`, `touchpad`).

- An element name this build doesn't know is read past; the control is
  kept without it. `null` is no element.
- A non-string element fails the file: "The control "jump" has an element
  that isn't a string."
- An element on a control whose kind isn't `button` fails the file: "The
  control "stick" names an element, so it must be a button."
- An element named twice fails the file: "The element "south" is used
  twice."
- `ProfileFile.element_controls` (element → control id) keeps them. The
  normalized form (`to_value`) writes each kept element back on its
  control, so the 32 earlier `profile-file.json` cases are unchanged.
- `json_schema()` lists `element` on a control; `docs/profile-schema.json`
  is regenerated.

**B. The rule.** `profile_file::pad_profile(built_in_id, &DeviceIdentity,
&[LoadedProfile], disabled, picked, current) -> PadProfile { profile_id,
source: Picked | Matched(ProfileMatch) | BuiltIn, file_name,
element_controls }`. In order:

1. **The pick** (`controllerProfiles[<controller id>]`), when it is one of
   the three gamepad built-ins or a loaded file with at least one element
   binding. Any other pick (a removed file, the keyboard profile, a file
   with no element bindings) is Automatic.
2. **The best match** among the loaded files that have a match and at least
   one element binding, by `matching_profile`'s rule (v2.24 C: the most
   rules win, of equals the first in load order).
3. **The built-in profile** the adapter gave the pad (v2.20, v2.31).

A profile whose plugin key (`profile:<id>`) is in `disabledPlugins` is
never newly picked or matched, but `current`, the profile the pad uses
now, is kept (v2.28 D). So turning a file off leaves a pad that uses it
alone until it reconnects.

- `element_controls` is the file's for a file, and the built-in table
  (`control_for_element`) for a built-in profile.
- `profile_file::pad_profile_reason(&PadProfile)` is the sentence both
  apps show: `Matched <file> by <rules>` (`vendor ID 11720 (0x2DC8)`,
  `product ID 24594 (0x6012)`, `category "…"`, `name "…"`, joined with
  commas and "and"), `Picked by hand`, or `Built in for this kind of
  controller`.
- `profile::element_for_control(profile_id, control)` is the inverse of
  `control_for_element` for the three gamepad built-ins. The Windows and
  Linux adapters report built-in control ids; the runtime turns them into
  elements with it.

**C. Config.** `controllerProfiles: {<controller device id>: <profile
id>}` in `config.rs`, the FFI config record and Swift `AppConfig`. It is
written after `controllerDeviceID`, sorted, and only when not empty. It
reads as a dictionary of strings does (all or nothing, as
`sessionIDsByProject`). A pick is keyed by the controller device id, so it
follows that id across a reconnect, as the Controller pin does; for two
identical pads the id is an ordinal (v2.7 B), so a pick can attach to the
other pad after a reconnect swap.

**D. macOS.**

- `ControllerService` wires each GameController input under its element
  name and turns it into a control as it arrives, through the pad's
  current `PadProfile.elementControls`. A profile can change without
  rewiring; an element the profile doesn't bind reaches nothing.
- Each pad keeps a `DeviceIdentity` (`productCategory`, `vendorName`; never
  a vendor or product id), its built-in profile id and its `PadProfile`.
  `profileResolver` (set by AppState, through `CoreBridge.padProfile`)
  decides; without one (a bare service) a pad gets its built-in profile.
- `reapplyProfiles()` works every pad's profile out again with its current
  one as `current`. AppState calls it from `scheduleDerivedUpdate` (it now
  also observes `ProfileLibrary`), so a Rescan, a Plugins toggle and a pick
  all apply; `setControllerProfile(_:forController:)` saves the pick and
  applies it at once. When the slot pad's profile or element map changes,
  its pressed controls are released by their old ids and `onDisconnect`
  fires, as on a slot change (v2.7 C). A new reason alone releases nothing.
- `activeProfile` publishes the slot pad's `PadProfile` (nil for an empty
  slot or a registered device).
- `activeAction(for:)`, for a pad on a file, is the whole stored mapping,
  else the whole file `defaultMapping` (`AppConfig.effectiveMapping(
  forProfile:fallback:)`), the rule of v2.60 D. The Buttons editor shows the
  same and seeds the first edit from it (`setAction(…, fallback:)`).
  Registered devices keep their per-control rule (v2.26 B).
- Loaded file profiles join `DeviceProfile.registered`, so the in-use file
  gets the window's extra segment and the list editor (it has no picture).
  A connected registered device with the same id keeps its own. **The
  change:** this amends v2.60's "An intended difference". The macOS mapping
  window now shows a file profile's tab while a controller uses it; the
  Tauri Buttons tab still shows a tab for every loaded file.
- The light bar, rumble and `isDualSense` stay keyed to the pad's kind, so
  a file that matches a DualSense keeps its light and haptics.
- Test hooks: `simulateElement(_:pressed:on:)`, and `simulateConnect`'s
  `kind:` (the category a match rule sees).

**E. The Windows and Linux app.**

- `ConnectedDevice` gains `identity: DeviceIdentity` and `Default`.
  Windows: a DualSense over raw HID has its HID vendor and product ids;
  an XInput pad has no ids, only "Xbox Controller". Other HID pads are
  listed but not driven yet (v2.31), so a `vendorID`/`productID` file can
  match only a DualSense there. Linux: the hidraw path fills both ids from
  `HID_ID`, the evdev path from `id/vendor` and `id/product` (a missing
  file is no id), with the device's `name` as the raw name.
- The runtime keeps `applied: BTreeMap<device id, PadProfile>`. It resolves
  a pad on `ControllerEvent::Connected` (current: what it had) and drops it
  on `Disconnected`. `rescanProfiles`, `setPlugin` and the new
  `setControllerProfile {device, profile}` (null is Automatic, saved as
  `controllerProfiles`) work every connected pad out again; when the slot
  pad's profile or element map changes, a hold it owns ends as on a slot
  change (the shared `release_slot_hold`), as on macOS. A new reason alone
  ends nothing.
- On `ControllerEvent::Control`, a pad on another profile than its built-in
  one turns the control into its element (`element_for_control`) and the
  element into the profile's control; an unbound element does nothing. The
  action for a file is `effective_mapping_with` (v2.60 D); a built-in
  keeps `resolve_action_or_default`. The feed names a file's control by its
  display name.
- `profiles()` keeps v2.60 D's list; `in_use` follows the applied profile
  and `UiProfile.reason` is set on the profile the slot's gamepad uses.
  `UiSettings.padProfile` (null with the slot empty) is the menu: `device`,
  `profile`, `picked`, and `choices`: the gamepad built-ins, then each file
  with element bindings that is on, or that the pad uses now.
- `controller_chip`'s `isDualSense` and the light stay on the adapter's
  built-in profile id.

**F. Settings → Buttons.**

(**Placement superseded by v2.72 C.5**: the pad-profile line sits under
the picture in the main window.)

On both apps, for a GameController pad (macOS)
or any pad (Windows and Linux) in the slot, under the tabs:

- "Uses: <profile> — <reason>" (`ViewLogic.controllerProfileLine`, `view.js`
  `padProfileLine`).
- A **Profile for this controller** menu: Automatic, the gamepad built-ins
  by their tab names, then the files by their names
  (`ViewLogic.controllerProfileChoices`, `view.js` `padProfileRows`). A
  pick that is no longer offered stays listed as "<id> — not available, so
  Automatic".
- Hidden for an empty slot and, on macOS, for a registered device.

**G. Tests.**

- Fixtures: `device/profile-file.json` gains 6 cases (38); the new
  `device/pad-profile.json` has 18 (precedence, ties, more rules, off and
  current, files without elements, picks that fall back, a vendor rule
  without a vendor id, the reason text); `device/element-controls.json`'s
  rows are also played backwards through `element_for_control` (Rust);
  `config/round-trip.json` gains 3 (139).
- Rust: `tests/profile_file.rs` `pad_profile_cases`, `tests/device.rs`,
  `tests/config.rs`, `tests/platform.rs`
  `a_connected_device_carries_what_a_match_rule_sees`, `profile.rs`'s
  inverse unit test.
- Swift: `ProfileFileFixtureTests` (the element cases and
  `testPadProfileTable`), `ControllerProfileTests` (element translation
  after `reapplyProfiles`, held controls released by their old ids, a pad
  outside the slot), `AppStateProfileMatchTests` through
  `AppStateTestEnvironment.makeAppState` with a sandboxed `ProfileLibrary`
  (a match drives the pad and says why, a pick wins and is saved, a Rescan
  mid-hold ends the hold, an off file keeps its pad until a reconnect),
  `ViewLogicTests`. `makeAppState` now always passes a sandboxed profiles
  folder.
- Tauri: `tests/devices.rs` (`a_matching_profile_file_drives_the_pad_it_matches`,
  `a_profile_picked_by_hand_wins_and_is_saved`,
  `a_rescan_that_changes_the_pads_profile_ends_its_hold`,
  `a_rescan_that_moves_the_files_elements_ends_its_hold` (same id, swapped
  elements),
  `a_file_turned_off_keeps_the_pad_using_it_until_it_reconnects`), each in
  a temp store; `ipc.rs` reads `setControllerProfile`; node `view.test.js`
  pins `padProfileLine` (a built-in by its tab name) and `padProfileRows`.
- Ledger: HK-439.

**H. Left for the maintainer (hardware).**

1. macOS: a real non-Sony, non-Xbox pad and a file with a `namePattern` or
   `productCategory` rule and `element` keys: Settings → Buttons says
   "Uses: <file's name> — Matched …", its buttons do the file's actions,
   and a pick by hand survives a reconnect.
2. Linux: a real pad and a file with its `vendorID`/`productID`: the same.
3. Windows: a DualSense and a file with `vendorID` 1356 / `productID` 3302:
   the same; its light bar and haptics still work.

# v2.62 addendum — Media keys in the Windows and Linux app (#272)

Issue #272, spec #107 ("on all OSes"). It builds on v2.21 (profiles),
v2.23 (the macOS rule for what is taken), v2.42 B and v2.50 (the F13–F24
keys), v2.51 (Plugins), v2.55 (test mode) and v2.57 (activity). It amends
v2.51 A: `profile:media-keys` is no longer always unavailable. It amends
v2.57 C: Tauri still takes all of F13–F24 while they are on, so an
unmapped F-key there records "has no job yet", but an unmapped media key
is never taken and records no activity, as on macOS. Unlike macOS, it
doesn't light in test mode either (B). The cross-module core
APIs don't change; the Linux probe gains a field. **The change:** on
Windows and on X11, a media key given an action in Buttons → Media Keys
runs that action while Settings → Devices → Media Keys is on; every other
media key keeps playing music and changing the volume.

**A. How the keys arrive.**

- They come through the same global-shortcut plugin as F13–F24 (v2.42 B,
  `tauri-plugin-global-shortcut` 2.4, `global-hotkey` 0.8). On Windows a
  key is `RegisterHotKey` with `MOD_NOREPEAT`; on X11 it is an `XGrabKey`.
  `main.rs`'s `MEDIA_KEYS` table:
  - `play-pause`: `Code::MediaPlayPause` on Windows (`VK_MEDIA_PLAY_PAUSE`);
    `Code::MediaPlay` on Linux (`XF86AudioPlay`), because `global-hotkey`
    has no X11 keysym for `MediaPlayPause` and a keyboard's Play/Pause
    sends `XF86AudioPlay` there.
  - `next-track`: `MediaTrackNext`. `previous-track`: `MediaTrackPrevious`.
  - `volume-up`: `AudioVolumeUp`. `volume-down`: `AudioVolumeDown`.
    `mute`: `AudioVolumeMute`.
  A unit test in `main.rs` pins that the table's ids are
  `profile::MEDIA_KEYS_CONTROL_IDS` in order, as the keyboard's are
  `KEYBOARD_CONTROL_IDS`.
- A press goes to `Runtime::media_key_event(control, pressed)`. It resolves
  through the `media-keys` mapping (`media_keys_default_mapping`, every key
  None) and the same hold rule as `key_event`, through one private helper,
  owned as `media-keys/<control>` (`MEDIA_KEY_HOLD_PREFIX`). It is ignored
  while `mediaKeysEnabled` is off, where media keys are unavailable, and
  for a key whose action is None (a release still ends a hold or a test
  press that key owns).
- A pad's release, leaving or coming never ends a `media-keys/` hold, as
  for `keyboard/` (macOS `isKeySourceHold`). In test mode a pad leaving
  keeps both prefixes in `down`: `release_controller` keeps one prefix, so
  the app filters `TestModeState` itself rather than widen the core API.

**B. What is taken (v2.23 B on Windows and Linux).**

- A registered hotkey is always taken from every other app. So a media key
  is registered only while all three hold: `mediaKeysEnabled` is on, the
  key's resolved action is not None, and media keys are available here (C).
- `Runtime::shortcut_keys()` returns the wanted set as hold owner ids:
  `keyboard/f13` … `keyboard/f24` while the keyboard keys are on and the
  plugin hears them (no Linux session, or X11; the portal path stays
  `listen_shortcuts`), then each mapped `media-keys/<id>` in profile order.
- `sync_shell` reads it under the lock and `register_keys` applies it after
  (the lock-then-apply rule), both on the main thread. The plugin's
  register and unregister wait for the main thread, and on X11
  `global-hotkey`'s register also waits for its events thread, which runs
  the key handler. So the pump, the launch and the key handler post the
  sync with `run_on_main_thread` and never wait on it, and one queued sync
  stands for any asked while it waits (it reads the newest state when it
  runs). `register_keys` holds `KeysRegistered` across the plugin's calls,
  so no other thread may take that lock. It registers and unregisters only the
  difference from what it holds now: `unregister_all` is gone, so turning
  one profile off leaves the other's keys alone. Every Settings change
  emits `SettingsChanged` (`SetAction`, `ResetMapping` and both toggles do),
  so the set follows the mapping at once.
- A wanted key the plugin can't register (another app holds it, or on X11
  the desktop's media-keys daemon: `XGrabKey` gives `BadAccess`) goes to
  `Runtime::set_keys_taken(ids)`. It emits `SettingsChanged` only when the
  set changes, so a key that stays taken can't loop through `sync_shell`.
  A taken key is tried again only when the wanted set changes, so stderr
  says it once.
- An unmapped media key keeps its normal job. It records no activity
  entry, as on macOS (v2.57 C). **It differs from macOS in test mode, on
  purpose:** the macOS media-key tap sees every media key, so an unmapped
  one lights there and gets a test line; Windows and Linux can't hear a key
  they don't register, and test mode leaves the registered set as it is
  (v2.55 E), so an unmapped media key shows nothing there and keeps
  changing the volume. Don't register every media key in test mode: that
  would take them from other apps.
- The macOS dev build of the Tauri app leaves the media keys alone
  (`main.rs` drops `media-keys/` ids there): `global-hotkey`'s macOS media
  tap needs Accessibility, and macOS has its own app (v2.23).

**C. Where it is unavailable.**

- `powerup_platform_linux::probe::Capabilities.media_keys`
  (`MediaKeysPath::X11Grabs` | `Unavailable`, `mediaKeys` in JSON):
  `x11Grabs` on X11, `unavailable` on Wayland, with the Global Shortcuts
  portal or not, and with no display. The portal binds one fixed list
  once a session (`listen_shortcuts`) and the desktop picks the triggers,
  so it can't take only the mapped keys. `message` doesn't change;
  `Tests/Fixtures/linux/probe.json` gains `mediaKeys` in every case, and
  the Linux guide's generated matrix a "Media keys" column.
- `Runtime::media_keys_available()`: no Linux session (Windows) is
  available; on Linux, `probe(session).media_keys == X11Grabs`. It stays
  platform-neutral, so the runtime tests run on any host.
- Where it is unavailable:
  - Settings → Devices → Media Keys' toggle is disabled with the reason
    (`view.js`'s `linuxMediaKeys`).
  - Buttons → Media Keys says "Unavailable — this desktop doesn't let apps
    take the media keys" (`profileStatus`). (**Superseded by v2.72 C.1
    and J**: `profileOff`'s Linux note and the chip's "Unavailable
    here"; `profileStatus` is removed.)
  - Settings → Plugins shows `profile:media-keys` unavailable: "this
    desktop doesn't let apps take the media keys."
  - The saved setting is left as it is.

**D. UI.**

(**Placement superseded by v2.72 G**: these rows are in the Devices
drawer; their order is kept.)

- `Setting::MediaKeysEnabled(bool)` (`mediaKeysEnabled`, the config key
  macOS already has). `UiSettingValues.media_keys_enabled`, and
  `UiSettings.keys_taken` (hold owner ids; not a config value).
- Settings → Devices gets a "Media Keys" section after "Pedals and Macro
  Keys": the toggle, the unavailable note, the taken-keys note
  (`takenKeysNote`: "Your desktop or another app keeps Play/Pause, so
  PowerUp can't take it. …"), then the copy that a key given an action in
  Buttons → Media Keys is taken from every other app while this is on and
  one left at None keeps working. Pedals and Macro Keys shows the same
  note for F13–F24 keys another app holds.
- Settings → Buttons gets a Media Keys tab: `profiles()` chains
  `MEDIA_KEYS_PROFILE_ID` after the keyboard and before the profile files
  (v2.60 D), `off` while the toggle is off, with the core's six-key
  picture. Pairing steps never show for it (v2.60's gamepad-only rule).

**E. Tests.** Fakes only.

- `rust/powerup-platform-linux/tests/probe.rs`: every case with
  `mediaKeys`, X11 only, and the guide's matrix with its new column.
- `rust/powerup-app/tests/devices.rs`: the wanted set (off; on with
  nothing mapped; a SetAction adds a key, None and ResetMapping remove
  it), both profiles' sets apart, a media key holding to talk beside the
  slot through pad changes, test mode reporting a media press and keeping
  it when a pad leaves, availability and Plugins by session (none, X11,
  Sway, GNOME with the portal, no display), `set_keys_taken` emitting once,
  and the Media Keys tab. `activity.rs`: a mapped key records one line and
  an unmapped one none. `main.rs`: the code tables, and that asks for a
  shell sync fold into the queued one (`ShellQueued`). Which thread runs
  the sync is a hand check (F).
- Node `view.test.js`: `linuxMediaKeys`, `profileStatus` for media-keys,
  `takenKeysNote` and the Plugins reason.
- Ledger: HK-440.

**F. Left for the maintainer (hardware).**

1. Windows: a mapped Play/Pause fires its action and Spotify doesn't see
   it; an unmapped Volume Up still changes the volume; a headset's button
   works. Hold-to-talk on a media key: `global-hotkey` finds the release by
   polling `GetAsyncKeyState` every 50 ms, which a HID consumer-page key or
   a Bluetooth headset may not keep down; if a hold ends at once, taps
   still work, and a low-level keyboard hook would need an ADR.
2. GNOME on X11: with gsd-media-keys holding Play, Devices → Media Keys
   says "Your desktop or another app keeps Play/Pause". Xfce on X11: a
   mapped key fires.
3. Wayland (Sway, GNOME): the unavailable state on both Settings screens
   and in Plugins.
4. X11 and Windows: change a media key's action in Buttons while holding
   an F13 pedal or a mapped Play/Pause, and while a reply plays; the
   window and the tray keep answering.

# v2.63 addendum — Protocol clients drive the Windows and Linux app (#273)

Issue #273, ADR 0017. It builds on v2.15 (the listener), v2.25 to v2.27
(registered devices, trust, `deviceState`), v2.58 (read-back) and v2.60
D (the stored-else-file-default rule). It supersedes ADR 0014 point 5,
v2.58 C's "dropped" bullet, v2.58 E's "The token isn't shown" and v2.59 E's
"sends protocol clients nothing after the welcome". Nothing changes in the
core, the FFI, Swift or the wire protocol, and there is no new dependency.
**The change:** on Windows and Linux a protocol client's intents run, it
hears the status, the session and the transcript, and a device it
registers is a Controller candidate, as on macOS.

**A. `readback.rs`.** `ReadBack` stays the one listener owner.

- `ReadBackEvent` gains `Intent(Intent)`, `Registration { connection,
  profile: Box<ProfileFile> }`, `Control { connection, profile_id,
  control_id, phase }` and `DeviceGone(ConnectionId)`.
- `carry_out` keeps `DeliverIntent`, `DeliverRegistration` and
  `DeliverControl` only when their generation is the listener's, the rule
  `DeliverHook` has. It keeps `DeviceGone` whatever the generation (v2.26 D).
- New: `broadcast(&ServerMessage)`, `device_state(connection,
  &DeviceState)` and `untrusted_hold(connection)`, each carrying out the
  listener's effects at once.
- The plugin token stays empty: this app launches no plugins. Scripts say
  hello with the listener token.

**B. Intents.** `drain_read_back` hands `Intent(i)` to `protocol_intent`
(macOS `handleProtocolIntent`).

- `BeginVoiceCapture` and `EndVoiceCapture` are dropped, a second gate
  after `intent_for_protocol_name`, which never yields them.
- Every other intent goes through `deliver`, then `carry_out`, as a pad's
  press does. No press is open, so it makes no activity line (v2.57).
  Error notes outside a press still make their feed line (v2.59 F).
- `sendDraft` still reaches the web view as `UiEvent::SendDraft`.
- `showWindow` does nothing, from a client as from a pad: the runtime has
  no window event for it.

**C. Broadcasts** (macOS `updateStatus`, `broadcastSessionIfChanged`,
`appendEntry`).

- `update_status` broadcasts `ServerMessage::Status(app_status())` when it
  differs from `broadcast_status`, the last one sent.
- `finish` calls `broadcast_session_if_changed`: the `SessionMessage` the
  snapshot builds (`session_message()`, `tokens: 0`, the config's control
  mode), sent when it differs from `broadcast_session`.
- `append_note` broadcasts `ServerMessage::Transcript(entry)` for every new
  entry. Restored history is not broadcast.
- The welcome snapshot is `[Status(broadcast_status), Session(broadcast_session)]`
  (each the live value until the first send): what clients last heard. So
  the next change reaches every client once, the new one included.
- The core counts a client as authenticated once it reads the hello, so
  `drain_read_back` answers every `Welcome` of a batch before the batch's
  other events. What those events broadcast then reaches a new client
  after its welcome and snapshot, never before (protocol.md: `welcome`
  first).
- With no authenticated client `Listener::broadcast` sends nothing.

**D. Registered devices** (macOS `ControllerService.addRegisteredDevice`,
`registeredControl`, `selectActive`; `AppState.sendDeviceStates`).

- **The table.** `registered: BTreeMap<ConnectionId, ScriptDevice { id,
  display_name, file, order, down }>`, and `registered_profiles`, every
  profile file a registration brought this run, by id, in memory only.
- **Registration.** Registering again on the same connection replaces the
  device. The id is `slots::connection_identity("Registered", profile id,
  taken)`: `Registered/<id>`, or `#N` for a second instance, whose name
  gets " N" (macOS keeps the plain name). Then the slot is synced, the
  status updated (which sends `deviceState`) and Settings told.
- **The slot.** `sync_slot` adds a registered device to the candidates
  only while `controllerDeviceId` is its id. Automatic never picks one, so
  a slot with only a script connected stays empty (`noController`).
  `connected_devices()` (the pads, then the registered devices, newest
  first) feeds the Controller picker, the chip and the pinned-away note.
  A pinned registered device that is away is named by the profile it
  brought.
- **Controls.** A `Control` is ignored unless its connection's device is in
  the slot and the control is one of its profile's. Repeats are dropped
  through `down`, which every slot change clears. The action is
  `effective_mapping_with(config, profile, Some(registration's
  defaultMapping))[control]`, else `none`: the stored mapping as a whole,
  else the registration's layout as a whole (v2.60 D). **Differs from
  macOS**, whose v2.26 B falls back per control. The two differ only when a
  stored mapping lacks a control the layout has, and Buttons' first edit
  stores the whole layout.
- **`slot_press`**, shared with a pad's `ControllerEvent::Control`: test
  mode reports the press first (v2.55). Then, for a registered device, a
  began hold action (`Action::is_hold`) whose profile isn't in
  `trustedDeviceProfiles` calls `untrusted_hold(connection)` and records
  the press as `ActivityStep::Refused { UNTRUSTED_HOLD }`, "may not start
  the microphone — allow it in Settings → Devices". No hold starts. Then
  the hold rule and `dispatch_press`, as before.
- **Gone.** `DeviceGone` removes the device, syncs the slot (a hold it
  owned ends with what was said, story 8; a key's hold stays), updates the
  status and tells Settings. Install Hooks' restart stops the listener, so
  every device leaves, as on macOS `restartListener`.
- **`deviceState`.** `send_device_states(haptic)` runs from
  `update_status`, and from `haptic()` while a registered device holds the
  slot and `hapticsEnabled` is on (nothing rumbles on the host then). It is
  memoized on `(slot connection, status, light_color(status,
  lightEnabled), connections)`; a cue always sends. The device in the slot
  gets the light and the cue; any other gets `[0,0,0]` and none.
- **Profiles and names.** `own_profile(id)`: the slotted registration's
  file, else a profiles-folder file's, else a connected registration's
  (the newest), else `registered_profiles`. As on macOS `activeAction`, a
  registration takes a file's place only while it holds the slot, so a
  script nobody picked can't change how a pad on that file resolves its
  buttons (ADR 0013). It gives `control_name` ("Pedal" in the feed), the
  `SetAction` seed and a pad's file fallback. `profiles()` lists the
  built-ins, then the files, then each connected registration's profile
  (`source: "registered"`, `inUse` when slotted, no picture). There is one
  tab per id, showing what `own_profile` resolves: a file gives up its tab
  only to a registration in the slot. Built-in ids can't be registered
  (the core's `registerDevice` rule), so no registration stands in for a
  built-in profile; `a_registration_with_a_built_in_id_is_refused_and_changes_nothing`
  pins that for a physical Xbox pad.
- `plugins()` fills `InventoryInput.registered`, so Plugins lists each
  device as "Registered by a connected script · connection N".

**E. IPC and the window.**

(**Placement superseded by v2.72 G**: the registered devices rows are in
Devices → Registered Devices; their order is kept.)

- `UiCommand::SetDeviceTrust { profile, trusted }` runs
  `inventory::set_device_trusted`, saves and tells Settings.
- `UiSettings.registered_devices: Vec<UiRegisteredDevice { profile_id,
  name, connected, trusted }>`: connected devices by profile id, newest
  first, then trusted ones that aren't connected (macOS
  `RegisteredDevicesSection.rows`).
- `UiControllerChoice.registered`. "Pair a Controller" shows while no
  connected choice is a paired one (`view.js` `showsPairController`).
- `UiReadBack.token`: the listener token, null when empty. Read-back shows
  it in a read-only field with Copy (`navigator.clipboard`; where that is
  refused, the field is selected for copying by hand) and a line that it
  lets a local program send prompts and approve permissions. textContent
  and `value` only, no URL, so `no_socket.rs` still passes.
- `settings.js` Devices: Devices, **Registered Devices**, Pedals and Macro
  Keys, Media Keys, as on macOS. Registered Devices has macOS's explainer,
  "No device is registered right now." when empty, and per row the name,
  the profile id (with " — not connected" when it isn't) and a "May start
  the microphone" switch. A trusted row that isn't connected also has
  **Remove**, which sends `setDeviceTrust` false. Removing a live
  connection isn't offered: the core's `Listener` has no public disconnect
  (ADR 0017).
- `view.js`: pure `registeredDeviceRows(settings)`, `showsPairController`
  and `readBackRows`' `token` and `tokenNote`.

**F. Tests.** Hermetic: sandboxed hooks hosts, mock sockets, or the
loopback host on `free_port()` (never 48738); no real claude, cmux or
PowerUp.

- `rust/powerup-app/tests/protocol.rs`: intents (toggleTTS, approve with a
  pending permission, remote sendPrompt and approve, beginVoiceCapture
  refused), status and session broadcasts once each, the transcript
  broadcast, a hello welcomed before what another client's intent in the
  same batch broadcasts, a registered device inert until picked, the ordinal and
  re-registration, the trust gate and `untrusted_device`, de-dup, a stored
  mapping over the layout, foreign and unknown controls, device gone
  mid-hold (a key's hold survives), `deviceState` (dark, memoized, the cue,
  light and haptics off), the rows and the saved `trustedDeviceProfiles`,
  Plugins, a registration with a file's id changing nothing until picked,
  Install Hooks dropping devices, the token, a real WebSocket client on
  the loopback host, and `docs/examples/fake-pedal.py` driving the app
  (skipped without Python, except on CI; the CI app job now sets Python
  up). The script runs with `PYTHONIOENCODING=cp1252`, a Windows pipe's
  default, so its UTF-8 output is pinned on every OS (the script sets
  its own stdin and stdout to UTF-8).
- `readback.rs`: `carry_out` drops stale `Deliver*` and keeps every
  `DeviceGone`. `tests/readback.rs`: a welcomed client's intent runs.
- `ipc.rs`: `setDeviceTrust`, `UiRegisteredDevice`,
  `UiControllerChoice.registered`, `UiReadBack.token`.
- Node `view.test.js`: `registeredDeviceRows`, `showsPairController`, the
  token row.
- Ledger: HK-441.

**G. Left for the maintainer.** Run `fake-pedal.py` against the real app
on Windows 11 and Ubuntu (deb and AppImage), `docs/community-testing.md`
"Registered device checks":

1. Pick Fake Pedal in the Controller menu.
2. A press is refused, with the feed line and an `untrusted_device`
   printed, until it is allowed.
3. Once allowed, a held press records; Ctrl-C mid-hold ends the capture.
4. A `sendPrompt` intent client sends a prompt.
5. Copy in Read-back on WebKitGTK: the token reaches the clipboard, or the
   field is selected.

# v2.64 addendum — Battery gauge, clickable links and Markdown parity in the Windows and Linux main window (#274)

Issue #274. It builds on v2.37 C (the window), v2.39 (the shared view
tables), v2.53 (Open Bluetooth Settings, whose take-then-open-off-the-lock
pattern a link follows) and v2.59 B.6 (the Last reply card's Markdown). It
supersedes v2.37 C's "A link … is not followed" and v2.59 B.6's "a link
shows its text with the address as its tooltip, as before". No ADR: there
is no new crate (only two features on the existing `windows-sys`, so
`Cargo.lock` and `rust/THIRD-PARTY-LICENSES.md` don't change), no new
module and no protocol change; `openLink` is one more variant of the app's
own IPC, as `openBluetoothSettings` was. **The change:** the controller
chip draws the battery on Windows and Linux, a web link in the Last reply
card opens in the default browser on all three systems (only a web link,
also on macOS), and the card's Markdown reads what Apple's parser reads.

**A. The battery gauge** (shared table `view/battery-gauge.json`).

(**Placement superseded by v2.72 A.1**: the gauge is drawn in the status
line and on the in-use device chip; `batteryGauge` is kept.)

- `ViewLogic.batteryGauge(level: Double?, isCharging:)` and view.js
  `batteryGauge({level, charging})` return `{percent, fraction, tint, help,
  charging}`. The level is clamped to 0-1 and rounded to a whole percent
  (schoolbook rounding); `percent` is "57%", or "--%" with no reading.
  `fraction` is the clamped level, or null with no reading (the fill is
  hidden, as macOS draws it at opacity 0).
- The tint is `success` while charging; otherwise `danger` under 15%,
  `amber` under 35%, else `success`; `tertiary` with no reading, when only
  the percent shows, in the dimmest text. **The change:** the thresholds
  are judged on the percent shown, not the raw level. GameController's
  Float 0.35 is 0.3499999940 as a Double, so macOS drew "35%" amber; now
  both apps draw it green. `BatteryGauge` converts its Float to Double and
  draws exactly what it drew before otherwise.
- `help` is "Controller is charging" or "Controller battery".
- HK-359: the gauge rounds (0.1996 reads 20%) where the low-battery
  warning truncates. The table pins it.
- `headerChips`' controller chip carries `battery` only while
  `status.controller.connected`, as macOS `ControllerInfoChip` draws it;
  null otherwise. app.js draws `span.battery` (title = help): a 26×13
  outline holding the fill (width `max(2, 22 × fraction)` px, set through
  CSSOM, which `style-src 'self'` allows), the cap, a CSS-drawn bolt while
  charging, and the percent.

**B. Battery reports.** No adapter sent `ControllerEvent::Battery` before,
so the gauge would always have read "--%".

- `powerup_core::platform::gamepad::dualsense_battery(report)` reads the
  status byte at offset 52 of a DualSense input report's body, as
  `hid-playstation` does: index 53 of USB report `0x01` (64 bytes or more),
  index 54 of Bluetooth report `0x31`. The short Bluetooth report (`0x01`
  under 64 bytes) has none.
- The low nibble n is the level, `min(n × 10 + 5, 100)` percent; the high
  nibble the charge state: 0 discharging, 1 charging, 2 full (1.0, not
  charging). Any other state (voltage, temperature or charging errors) is
  no reading, which keeps the last one.
- `BatteryTracker` (one per pad) passes a reading on only when it differs
  from the last, because reports arrive hundreds of times a second and each
  `Battery` event redraws the status. Both `controllers.rs` adapters keep
  one in each pad and push `ControllerEvent::Battery` after the report's
  presses. A pad's tracker goes with the pad; the runtime drops its reading
  on `Disconnected` (as before).
- Only the DualSense read as HID reports: on Windows its HID path, on
  Linux its hidraw path. A DualSense read through evdev (no udev rule),
  an Xbox pad and a generic gamepad report no battery yet and show "--%".
  *(Superseded by v2.70: an XInput pad reports a band or "Wired" on
  Windows, and a pad read through evdev reports its kernel power supply
  on Linux.)*

**C. Links** (shared table `view/reply-link.json`, `{href}` →
`{opens}`).

- A link opens when it is a web address: `http` or `https` written out
  with its two slashes, a host, and no user name or password. view.js
  `replyLink(href)` also requires the typed form (`URL` forgives
  `https:host` and `https:///path`, Foundation doesn't) and no backslash,
  then returns `new URL(href).href`, always ASCII, or null. macOS
  `ViewLogic.opensReplyLink(_:)` checks Foundation's URL. Only the answer
  is pinned: the two normalize differently.
- app.js gives an opening link a `span.link.opens` with `role="link"`,
  `tabindex="0"` and its address as the tooltip; a click (not the one that
  ends a drag to select text) or Enter sends `{type: 'openLink', url}`.
  Never an `<a href>`, which would load the page in place of the app.
  Another link keeps the plain span with its tooltip.
- `UiCommand::OpenLink { url }`: the runtime checks it again with a
  private `web_link()` (printable ASCII with no space, `"`, `<`, `>` or
  backslash; at most 2048 bytes; `http://` or `https://`, then an
  authority that isn't empty, doesn't start with `:` and has no `@`). A URL
  that fails is dropped without a word. One that passes is stored; pub
  `take_link() -> Option<String>` takes it once, and `link_failed(error)`
  is `UiEvent::Notice` "Couldn't open the link: {error}" over the prompt
  box.
- main.rs `command` takes `take_link()` with the job, the Bluetooth flag
  and the profiles folder, and opens it off the lock on a thread of its
  own. The tray sends no links.
- The openers: Windows `powerup_platform_windows::devices::open_link`
  (`ShellExecuteW` "open", `SW_SHOWNORMAL`, COM initialized apartment-
  threaded for that thread; no `rundll32` or `cmd`, so no shell reads the
  address; features `Win32_UI_Shell` and `Win32_System_Com`). Linux
  `bluetooth::open_target` (v2.60's `xdg-open`, else `gio open`, stdio
  null, reaped on a thread).
- No activity line (v2.57 C). The capabilities file and the CSP don't
  change, so the web view gains no permission; view.js and app.js still
  hold no URL literal (`no_socket.rs`).
- **The change on macOS:** `ReplyText` sets `.environment(\.openURL,
  OpenURLAction { ViewLogic.opensReplyLink($0) ? .systemAction : .discarded })`.
  SwiftUI's default opened any scheme a reply wrote (`file:`, a custom
  app's scheme); now only a web address opens there too.

**D. Markdown** (shared table `view/reply-markdown.json`, `{text}` →
runs). Apple's parser (`Theme.markdown`, `.inlineOnlyPreservingWhitespace`)
was captured first, and `inlineMarkdown` now reads what it reads:

- escapes of any ASCII punctuation (a backslash before anything else is
  kept);
- character references: decimal, hex (`&#0;`, surrogates and anything past
  U+10FFFF read U+FFFD) and the common named ones (a rarer name shows as
  typed);
- code spans keep CommonMark's rules: line breaks read as spaces, and one
  space either side goes when both are there;
- `~one~` tilde strikes through as `~~two~~` does; three are text;
- links: brackets balance in the label, a destination is `<…>` or has
  balanced parentheses and escapes, an optional title in `"…"`, `'…'` or
  `(…)`, an empty destination is text, and the label is plain text;
- images show their alt text;
- `<scheme:…>` and `<e-mail>` autolinks;
- GitHub's bare links: `http://`, `https://` and `ftp://` addresses (not
  glued to a letter; a host with no underscore in its last two parts),
  `www.` addresses (as http; the scheme is joined from two strings because
  `no_socket.rs` bans the literal, and it is only ever an `openLink`
  href), and e-mail addresses (with `mailto:`), each without its trailing
  punctuation, an unmatched `)` or a trailing reference.
- The table holds only cases both apps agree on (61 at capture). Still
  one level: a style inside a style (`**a *b* c**`, `**[x](…)**`) shows as
  typed in the outer run, where Apple nests them. That, Foundation's href
  normalization (an internationalized host, a space in a `<…>`
  destination) and the rarer named references are recorded in
  docs/parity.md row 28.

**E. Tests.**

- Core `gamepad.rs`: `the_battery_is_read_from_the_status_byte`,
  `the_battery_byte_sits_one_further_on_bluetooth`,
  `the_battery_tracker_passes_on_changes_only`.
- `rust/powerup-app/tests/devices.rs`:
  `a_battery_report_reaches_the_controller_chip` (the slot's pad only,
  cleared on disconnect), `a_link_is_taken_once_and_only_a_web_address`,
  `a_link_that_fails_to_open_is_a_notice`. `ipc.rs`: `openLink` parses.
  No test opens a URL.
- Swift `ViewFixtureTests`: `testBatteryGaugeTable` (also through a Float),
  `testReplyLinkTable`, `testReplyMarkdownTable` (Apple's runs mapped to
  the run model). Node `view-fixtures.test.js` plays the three tables;
  `view.test.js` pins the chip's battery, `replyLink`'s ASCII address and
  what the run model can't share.
- Ledger: HK-359 becomes covered; HK-442 (links) and HK-443 (DualSense
  battery).

**F. Left for the maintainer.**

1. A DualSense over USB and over Bluetooth on Windows 11 and on Linux
   (hidraw, with the udev rule): the chip shows a percent within a report
   or two, the bolt while charging, and the level moves as it charges.
2. An Xbox pad on both: the chip shows "--%". *(Superseded by v2.70 G.)*
3. Click an https link in the Last reply card on Windows, GNOME and KDE:
   the default browser opens it. A `file:` or `mailto:` link does nothing.
4. On a Linux box without `xdg-open` or `gio`, a click shows "Couldn't
   open the link: …" over the prompt box.
5. On macOS, a `file:` link in a reply no longer opens.

# v2.65 addendum — Spoken summaries in the Windows and Linux app (#275)

Issue #275; no spec step. It builds on v2.14 (the core's speech text
rules, with the summary rules), v2.56 (the remote worker, whose pattern
the summary worker follows), v2.58 (read-back, so a remote session's
reply also reaches `SpeakReply`) and v2.59 (the Last reply card). No ADR:
`powerup-app/src/summary.rs` is one more private module of the existing
crate, as `remote.rs` was for v2.56; there is no new dependency, no new
Platform adapter trait, no new IPC event and no protocol, wire or config
change (`speakSummaries` and `summaryModel` are already read and written
by the core's config rules). The macOS app doesn't change. **The change:**
Settings → Voice → "Summarize long replies (uses a fast model)" works on
Windows and Linux, with the macOS threshold, prompt and fallbacks.

**A. The rule, the same as macOS.** When `SessionEffect::SpeakReply(reply)`
arrives with spoken replies on, `Runtime::speak_completed_reply` asks the
core's `wants_summary(reply, config.speak_summaries)`: 350 Characters,
counted on the reply as the session hands it over (HK-169, HK-173).

- No: the reply is spoken as before (`spoken_reply(reply,
  max_spoken_chars)`).
- Yes: the runtime cancels any running summary (D), then queues
  `SummaryJob { generation, prompt: summary_prompt(reply), model:
  config.summary_model, claude_path: config.claude_path, cancel }` and
  keeps `(generation, reply)` as the pending summary. Nothing is spoken
  yet.
- The full reply stays in the transcript, on the Last reply card and in
  Replay Last Reply, which always speaks it in full (macOS
  `speakLastReply`) and never asks for a summary.

**B. The one-shot process (HK-280 to HK-285, ported).**
`summary::run(job, resolve, timeout)` runs on the app's summary worker
thread, never under the runtime's lock.

- **Binary** (`summary::chosen_binary`): `claude_path` trimmed, used when
  it is a file; otherwise `resolve()`, which in the app is
  `StdProcesses::resolve("claude")`, the core's `program_candidates` rule.
  It is the same choice as `ClaudeDriver`'s `ResolveBinary`, so a summary
  uses the `claude` the built-in session uses. No binary is no summary.
- **Arguments** (`summary::summary_arguments`): exactly `-p --model <m>
  --output-format text --permission-mode default`. There is no
  `--input-format`, and never `bypassPermissions`.
- **Process.** The working directory is `std::env::temp_dir()`, never a
  project; on Windows it starts with `CREATE_NO_WINDOW`. An npm
  `claude.cmd` shim runs through std's batch-file handling, as
  `StdCommandRunner`'s children do. An argument std can't escape for a
  batch file (a model name holding a line break) is a spawn error, which
  is no summary.
- **The prompt** is written to stdin from a thread of its own, then the
  pipe is closed. So a child that neither reads nor exits can't hold the
  deadline or the cancel. A child that stops reading makes the write fail
  quietly: Rust ignores SIGPIPE, so it is an error, never a signal
  (HK-282, #213).
- **Output.** Stdout and stderr are drained on their own threads
  (`remote::drain`, now `pub(crate)`). `try_wait` runs every 5 ms against
  the deadline (`SUMMARY_TIMEOUT`, 30 s) and the job's cancel flag. Past
  the deadline, or once cancelled, the child is killed and waited for:
  no summary. A non-zero exit is no summary. After the exit, stdout is
  waited for at most `DRAIN_GRACE` (2 s, HK-283), then given up on; it is
  read as lossy UTF-8.
- **Cancel ends the child.** On macOS `cancel()` drops only the answer
  and the summarizer runs on (the HK-281 gap). Here the child is killed.
  One limit: when `claude` is npm's `claude.cmd`, killing it ends
  `cmd.exe`, and `node` may run on until it finishes. The grace keeps the
  worker from waiting for it. A Job Object would end it too, but it needs
  more `windows-sys` features, so it is left out. *(Superseded by v2.69
  C, #287: the summary child now runs in a Job Object, so the deadline
  and the cancel end `cmd.exe` and the `node` under it.)*

**C. The answer.** The worker hands back `Runtime::summarized(generation,
answer: Option<String>) -> Vec<UiEvent>`. The runtime:

- drops it when the generation isn't the pending summary's or the
  current one, and also when a capture is running (macOS `isPTTActive`)
  or spoken replies are off. Nothing is spoken then, not even the full
  reply;
- otherwise checks it with the core's `usable_summary(answer, reply)`:
  not empty after trimming, and shorter than max(200, Characters / 2)
  (HK-170). If the check fails, the full reply is spoken;
- if it passes, appends the System entry "Summary: <text>" (to the
  transcript file too) and speaks `spoken_reply(text, 0)` through `say`:
  Markdown stripped, never cut, in a voice for its language. If that
  spoken text is empty (a summary of only markup), the full reply is
  spoken instead.

Every failure ends in the full reply, never in silence. Speech goes
through `say`, so it uses the voice, rate and Output routing every reply
uses.

**D. Cancel points.** Each bumps the generation, forgets the pending
summary and sets the running job's cancel flag:

- `SessionEffect::CancelSummary`, which the session sends on a new
  session, a sent user turn, a project switch and a harness switch;
- `Intent::StopSpeaking`;
- the start of a voice capture (`begin_capture`);
- spoken replies turned off, by Toggle Speech or in Settings (where
  speech already stops). **A difference from macOS**, which would still
  speak a summary that arrives after the toggle went off; here it is
  dropped, as `SpeakReply` is with spoken replies off;
- `shutdown`.

**E. Settings.**

(**Placement superseded by v2.72 G**: kept inside the Voice drawer.)

- `Setting::SpeakSummaries(bool)` (key `speakSummaries`) and
  `UiSettingValues.speak_summaries`. A value that isn't a boolean fails to
  parse, as every toggle's does.
- Settings → Voice → Text to Speech has the macOS toggle "Summarize long
  replies (uses a fast model)" under "Speak Claude's replies", with its
  note word for word.
- `summaryModel` stays config-only, as on macOS.

**F. Plumbing.**

- The runtime sends jobs to `summary_sink: Option<Sender<SummaryJob>>`,
  set by `set_summary_sink` in main.rs's setup, beside `set_remote_sink`.
  With no sink (the tests), jobs wait for `take_summary_jobs()`.
- main.rs `start_summary_worker` is one thread. It runs one job at a time,
  skips a job whose cancel flag is already set, runs `summary::run(&job,
  || StdProcesses::new().resolve("claude"), SUMMARY_TIMEOUT)`, then calls
  `summarized` under the lock and emits the events. It is the only place
  that looks `claude` up for a summary.

**G. Tests.**

- `summary.rs` unit tests: `the_invocation_is_one_shot_toolless_text_out`
  (HK-280, after `SummaryServiceTests`), `the_override_wins_when_it_is_a_file`
  and `a_cancelled_job_runs_nothing`.
- `rust/powerup-app/tests/summary.rs`, the runtime against the core's
  mocks: a short reply and the setting off speak in full and queue
  nothing; a long reply queues one job as the config says; a usable
  answer is the entry and is spoken uncut; `None`, empty, blank,
  not-shorter and only-markup answers speak the full reply; the answer is
  dropped after a sent turn, New Session, Stop Speaking, a capture,
  spoken replies turned off and a newer long reply; Replay speaks the
  full reply; `speakSummaries` round-trips through Settings; shutdown
  cancels.
- The same file, against `tests/support/fake_summarizer.py` installed as
  `claude` in a temp folder (on Windows as an npm-style `claude.cmd`
  beside it), one test at a time (the Linux ETXTBSY race): its answer,
  argv, stdin (byte for byte) and working folder; a non-zero exit; no
  binary; the deadline and a cancel kill it (and on Unix the child is
  gone); a fake that closes stdin at once gets a prompt over 64 KB and
  the test lives (#213); on Windows, a model the shim can't take; and a
  long reply end to end. No test resolves a real `claude`: each passes an
  explicit path and a lookup that panics.
- Node `view.test.js`: `speakSummaries` sends its boolean.

**H. Left for the maintainer.**

1. Windows 11 with the native installer's `claude.exe`, and again with
   npm's `claude.cmd`: turn the toggle on, ask for a long answer, and hear
   a one-to-two-sentence summary; "Summary: …" is in the transcript file;
   Replay reads the full reply.
2. The same on Linux (GNOME and KDE).
3. Quit, set `summaryModel` in the config file to `no-such-model` and
   start again: `claude -p` fails, and a long reply is spoken in full.
   (A Claude Binary override that is a missing file is not a test of
   this: like the built-in session, the summary then uses the `claude`
   the normal lookup finds.)
4. Press Stop Speaking while a summary is being made: nothing is spoken,
   and no `claude -p` is left running (with `claude.cmd`, `node` may run
   on until it is done; see B).

# v2.66 addendum — Choosing the Output speaker on Windows and Linux (#276)

Issue #276; no spec step. It builds on v2.30 (the platform adapter
traits), v2.36 (Windows text to speech), v2.47 (Linux speech), v2.53 (Play
Test Sound) and ADR 0013 (the Output slot is a plain pick of a system
audio device). No ADR: there is no new crate, module or dependency, and
no wire, protocol or config change (`audioOutputUID` is already read and
written by the core's config rules, and HK-159 keeps its value verbatim).
One API widens, and this addendum is its contract: two default methods on
`SpeechSynthesizer`. The macOS app doesn't change. **The change:** on
Windows and Linux, Settings → Devices → Output lists the speakers, and
replies and Play Test Sound play through the one picked. A pick that is
gone falls back to the system default and says so once, as on macOS
(HK-045, HK-046).

**A. The trait (`powerup_core::platform`).** `SpeechSynthesizer` gains two
default methods, so `NoSpeech` and every other implementation are
unchanged:

- `fn outputs(&self) -> PlatformResult<Vec<AudioDevice>>`, by default
  `Ok(Vec::new())`: the speakers this voice can route to. An empty list
  means "the system default only".
- `fn set_output(&mut self, uid: Option<&str>)`, by default a no-op: where
  the next `speak` goes. `None` is the system default. The runtime passes
  only a uid it last saw listed, else `None`. An adapter that can't reach
  the uid falls back to the default itself, so a reply is never silent.

`MockSynthesizer` gains `outputs`, `fail_outputs: Option<String>` (then
`outputs()` is `PlatformError::Failed`) and `output`, and records
`Call::SetOutput { uid }`. `Call::Speak` is unchanged, so existing tests
keep their patterns.

**B. Windows (`ProcessSynthesizer`, `tts.rs`).** System.Speech has no way
to pick a device, so a routed utterance uses SAPI's COM voice,
`SAPI.SpVoice`, still through PowerShell.

- `OUTPUTS_SCRIPT`, a constant sent as `-EncodedCommand`, prints
  `id<TAB>default<TAB>description` for each `GetAudioOutputs()` token.
  `default` is 1 for the token `$v.AudioOutput` reports before anything
  is set. The pure `parse_outputs` reads the lines: CR, blank lines, lines
  without three columns and lines without an id are dropped, a tab in the
  description stays, an empty description shows the id. The uid is the
  SAPI token id.
- `ProcessSynthesizer` gains `outputs_command` (set with
  `with_outputs_command`; `windows()` sets `OUTPUTS_SCRIPT`). With none,
  `outputs()` is empty. A lister that can't start or exits non-zero is an
  error.
- `set_output` keeps the uid, and `speak` passes it as
  `POWERUP_TTS_OUTPUT`, empty for the default. Like the text, voice and
  rate, it never goes on a command line.
- `SPEAK_SCRIPT` gains a first branch that runs only when
  `$env:POWERUP_TTS_OUTPUT` is set: a `SAPI.SpVoice`; the voice found by
  looping over `GetVoices()` and comparing `GetAttribute('Name')` (never a
  query string); `AudioOutput` set to the token whose `Id` equals the
  variable, inside try/catch, so a gone token keeps the default output;
  `Rate`; then `Speak(text, 16)` and `exit`. 16 is SVSFIsNotXML, so a reply
  that starts with `<` is never read as SAPI XML (volume, silence). When
  the variable is empty, the System.Speech lines after the branch run byte
  for byte as before (a unit test pins them).
- `powerup-dev outputs` lists SAPI's speakers and their ids, and
  `powerup-dev say --output ID` routes, for the hardware check.

**C. Linux (`SpeechDispatcher`, `tts.rs`; `parse_sinks` in `capture.rs`).**
`spd-say` is only a client: the speech-dispatcher daemon and its modules
make the sound. So `PULSE_SINK` set on `spd-say` does nothing, and
`spd-say -o` picks a synthesis module (espeak-ng, pico), not a device.

- `outputs()` reads `pactl list sinks`, with `pactl get-default-sink`
  marked as the default. `parse_sinks` and `parse_sources` share one block
  parser that reads only inside its own `Sink #`/`Source #` blocks and
  leaves out `.monitor` names. With no `pactl` the list is empty, which is
  not an error.
- `set_output(None)` (the default): nothing changes. `spd-say` talks to
  the person's own daemon.
- `set_output(Some(sink))`: PowerUp owns one private daemon,
  `speech-dispatcher -s -c unix_socket -S <dir>/speechd-<pid>.sock -P
  <dir>/speechd-<pid>.pid -t 300` (`daemon_arguments`), with
  `PULSE_SINK=<sink>` in its environment only (`daemon_environment`).
  - `<dir>` is `$XDG_RUNTIME_DIR/powerup`, or `powerup-speechd-<uid>` in
    the temp dir when that is unset. `prepare_runtime_dir` makes it with
    mode 0700, then reads it with `symlink_metadata`: it must be a real
    folder (not a link), owned by this uid (`geteuid` on Linux) and closed
    to everyone else (the pure `runtime_dir_is_private`). Its own folder
    that is wider is set to 0700 first. A folder someone else made, a
    link or one that stays open starts no daemon, so replies use the
    person's own daemon: another local user who made the shared temp
    folder first can't take the socket path. It is injectable through
    `with_programs(spd_say, speech_dispatcher, pactl, runtime_dir)`, so
    tests never touch the real runtime dir. The files are named for PowerUp's pid, so a daemon a
    crashed PowerUp left behind never holds them.
  - It starts at once in `set_output`, so it is ready by the time a reply
    comes. The same sink again keeps it; another sink restarts it; `None`
    and `Drop` kill it and remove its socket and pid file.
  - A normal quit releases it too. Tauri never drops the managed
    `Runtime`, so the synthesizer's `Drop` doesn't run on quit:
    `Runtime::shutdown` (run on `RunEvent::Exit`) stops speech and calls
    `set_output(None)` itself. On Windows that only clears the pick.
  - PowerUp holds one connection to it open while it runs, so `-t 300`
    never ends it under PowerUp; the timeout only ends a daemon a crashed
    PowerUp left behind. The connection is made by a thread of its own
    (`hold_when_ready`) as soon as the socket is there, never only at the
    first reply, which may come more than 300 s later. The thread gives up
    when the daemon is stopped, or after 60 s with no socket (a failed
    daemon; the next reply starts it again).
  - `spd-say` runs with `SPEECHD_ADDRESS=unix_socket:<sock>`
    (`speak_environment`), for `speak` and for the `-C` cancel of that
    utterance.
  - **The sink is checked before each routed reply.** The runtime's list
    can be up to `OUTPUT_LIST_TTL` old, and on classic PulseAudio a new
    stream for a `PULSE_SINK` that is gone is refused (PA_ERR_NOENTITY),
    so the private daemon would make no sound. So `route` runs `pactl
    list short sinks` (about 10 ms) and uses the private socket only when
    `short_sinks_list` finds the sink's name in its second column; when
    the sink is missing the reply goes to the person's own daemon. The
    daemon is kept: the runtime's next listing stops it, or it plays
    again when the sink returns. pactl gets at most `SINK_CHECK_WAIT`
    (500 ms, then it is killed); a pactl that fails or is that slow
    leaves the runtime's pick in charge. With no `pactl` there is no
    check (there is no list to pick from either). This is how the Linux
    adapter keeps A's promise of a fallback.
- **`speak` never waits for the daemon** (and waits for pactl's sink
  check at most `SINK_CHECK_WAIT`). `say` and `test_speaker` run under the
  runtime's lock. While the private daemon's socket isn't there yet, or
  when it couldn't start or has exited, the utterance goes to the
  person's own daemon (the default speaker) and the daemon is started
  again for the next one. Waiting for the socket could hold the lock for
  seconds. The runtime calls `set_output` as soon as the list or the pick
  changes (D), so the daemon is normally ready before the first reply.
- **Rejected:** `pactl move-sink-input` on the shared daemon's stream
  (it would also move a screen reader's speech, and module-stream-restore
  would remember the move), and the espeak-ng CLI piped to `paplay` (not
  installed by default, and its voices differ from `spd-say`'s). The
  private daemon is a second long-lived process while a speaker is picked;
  if that is seen as a new process model, it can be raised as an ADR.

**D. The runtime (`powerup-app`).**

- **The cache.** `outputs: Vec<AudioDevice>`, `outputs_known` (a listing
  has worked), `outputs_listed_at`, `output_listing_due` and
  `output_listing_in_flight`. `settings()` returns the cached `outputs`.
- **The listing** is the `take_bluetooth` pattern:
  `take_output_listing() -> bool` (taken once; never while one runs) and
  `outputs_listed(PlatformResult<Vec<AudioDevice>>) -> Vec<UiEvent>`. A
  listing is asked for at launch, on a new Devices meter lease (not a
  renewal), on a change of `audioOutputUID`, from `poll` while the meter
  lease is live and the list is older than `OUTPUT_LIST_TTL` (30 s), and
  at speak time past the TTL. No request is made while a listing runs:
  its answer is fresh and is checked against the pick as it is then. A
  listing that failed keeps the list, announces nothing and still counts
  as an answer for the TTL. One that worked replaces the list and emits
  `settingsChanged` when the list changed.
- **Routing (HK-045).** `sync_output` calls `set_output(Some(uid))` when
  `config.audio_output_uid` is in the cached list, else `set_output(None)`.
  It runs when a listing works, when `audioOutputUID` changes, and in
  `route_output`, which `say` and `test_speaker` call before they speak
  (after asking for a listing if the list is past the TTL). Before the first listing nothing is
  listed, so a pick uses the default for that moment, never a guess. Play
  Test Sound routes the same way with spoken replies off. Summaries
  (v2.65) and Test Voice speak through `say`, so they route too.
- **The notes (HK-046).** `devices::AvailabilityTracker` is Swift's
  `AudioAvailabilityTracker`: nothing chosen is always available, a
  change of choice rebaselines silently, and only an unplug or return of
  the same choice is a transition. It runs at each listing that worked,
  so the first listing after launch never announces. A transition
  appends a System entry in macOS's words:
  - "🔊 Your chosen speaker disconnected — speaking through the system
    default until it returns." (`SPEAKER_GONE_NOTE`)
  - "🔊 <name> is back — speaking through it again."
    (`speaker_back_note`)

  They are transcript-only notes (v2.59), so E is the visible signal.
  The tracker takes no device list, so the Input slot can reuse it.
- **main.rs** `list_speakers` runs `Speech::default().outputs()` on a
  thread of its own (on Windows it is PowerShell and COM, about a
  second), then locks and calls `outputs_listed` and emits. The poll loop,
  `command` and `tray_command` take `take_output_listing()` beside their
  other takes, under the same lock.

**E. The UI.**

(**Placement superseded by v2.72 G**: kept inside the Devices drawer.)

Under Output, Settings → Devices shows "Your chosen speaker
isn’t connected — replies and the test sound use the system default until
it returns." as a problem line when `values.audioOutputUid` isn't among
`settings.outputs`. The pure `outputNote(outputs, chosen)` in `view.js`
decides it. It shows nothing for System Default, a listed pick or an empty
list: an empty list keeps "On this computer replies use the system’s
default speaker." `audioRows` still adds "(Disconnected device)".

**F. Tests.**

- Core `tests/platform.rs` `a_synthesizer_lists_its_speakers_and_keeps_the_one_set`
  (the trait's defaults, the mock's list, failure and `SetOutput`).
- Windows `tts.rs` units `outputs_are_read_from_the_listing` and
  `the_scripts_round_trip_and_the_routed_branch_reads_no_xml`;
  `tests/speaking.rs`
  `the_speaker_list_comes_from_the_lister_and_the_pick_reaches_the_speaker`
  (the Python fake on every OS: the pick arrives as `POWERUP_TTS_OUTPUT`,
  `None` as empty, the text byte for byte; a failing lister is an error);
  on the Windows runner SAPI's real listing answers.
- Linux `capture.rs` `sinks_come_from_pactl_with_the_default_marked`,
  `tts.rs` `only_the_private_daemon_hears_the_speaker`,
  `a_sink_is_listed_by_its_name_column` and
  `the_runtime_dir_must_be_this_users_alone`, and
  `tests/speech.rs` `a_picked_speaker_gets_its_own_speech_dispatcher`
  (Unix, so it runs on a Mac too, one test at a time for the ETXTBSY
  race; scripted `pactl`, `speech-dispatcher` and `spd-say` in a temp
  folder): the default path unchanged; a pick starts one daemon with
  `PULSE_SINK`; a reply before its socket goes to the default; speak and
  `-C` go to the private socket; the same pick keeps it, another restarts
  it, `None` and drop stop it; a sink the short list leaves out (an
  unplug the pick hasn't caught up with) speaks on the default and a
  replug routes again on the same daemon; a missing daemon program
  speaks on the default.
  `a_runtime_dir_that_isnt_private_starts_no_daemon`: a link in the
  folder's place starts no daemon and speaks on the default, and its own
  0755 folder is set to 0700 first.
  `a_picked_speakers_daemon_is_held_before_the_first_reply`:
  its scripted daemon exits after about 1.5 s with no client (a short
  `-t`), and PowerUp connects with no reply asked for, so it keeps
  running.
- App `devices.rs` units (the Swift `AudioDeviceTests` cases) and
  `tests/devices.rs` `the_speaker_list_is_listed_off_the_lock_when_it_is_wanted`
  (including a `poll` past `OUTPUT_LIST_TTL` with the lease kept live by
  renewals), `replies_and_the_test_sound_go_to_the_listed_pick_else_the_default`,
  `quitting_stops_speech_and_releases_the_speaker_route` and
  `an_unplugged_speaker_is_noted_once_and_so_is_its_return`.
- Node `view.test.js`: `outputNote`'s cases, and `audioRows` still adds
  "(Disconnected device)".
- Ledger: HK-444.

**G. Left for the maintainer.**

1. Windows 11 with a USB headset and a Bluetooth speaker: the Output list
   shows them; Play Test Sound and a reply play on the pick; voices and
   rate sound the same as on System Default; Stop Speaking stops a routed
   reply.
2. Windows: `powerup-dev outputs` before and after a reboot and a replug.
   Are the SAPI token ids stable (they should carry the MMDevice endpoint
   id)? Is the token marked 1 the system default? Does setting a gone
   token throw, so the default plays?
3. Linux (GNOME on PipeWire, and a PulseAudio desktop if one is at hand):
   pick a headset. Does the private daemon start with these flags, does
   its pulse output honour `PULSE_SINK` under pipewire-pulse (the device
   left NULL in speechd.conf), and does `spd-say` honour
   `SPEECHD_ADDRESS`? Orca keeps speaking where it did.
4. Unplug the picked speaker on both systems and open Settings → Devices:
   the line shows, the test sound plays on the default, the transcript
   file has one "disconnected" note; plug it back: one "is back" note and
   replies move back. On Linux (classic PulseAudio and pipewire-pulse),
   also unplug it with Settings closed and let a reply come within 30 s:
   it plays on the default, not silently.
5. Linux: the first reply after picking a speaker may still come from the
   default speaker if the daemon was slow to start. Note how often.

# v2.67 addendum — ACP agents in the Windows and Linux app (#277)

Issue #277; no spec step. It builds on v2.13 (the ACP adapter's rules in
the core and its executor contract), v2.30 (the platform adapter traits),
v2.34 (the process host and the Claude driver) and ADR 0004 (ACP-first
harnesses). **It supersedes v2.52** and amends v2.30 A (`ProcessSpec`),
v2.34 C and D, and v2.51 C. No ADR: there is no new crate, dependency or
protocol change, and `platform::acp_driver` is a file of the existing core
`platform` module, as `claude_driver` was in v2.34 (#168, which had none).
The ACP wire is v2.13's adapter, unchanged. The macOS app doesn't change.
**The change:** the Windows and Linux app runs opencode, the Claude and
Codex bridges and a custom command through the core's adapter, answers
their permission requests from the banner or the controller, and lists the
ACP harnesses in Settings → Plugins as on or off like any other.

**A. `ProcessSpec` (core `platform/mod.rs`, amends v2.30 A).**

- New field `remove_environment: Vec<String>`: names taken out of the
  inherited environment before `environment` is added. On Windows a name
  matches in any casing, as Windows compares names; `std`'s
  `Command::env_remove` already does so there, so the host needs no rule of
  its own.
- `StdProcesses::spawn` calls `env_remove` for each name, then adds
  `environment` (amends v2.34 C). `MockProcesses` records the field through
  `Call::Spawn(spec)`.
- `ClaudeDriver` passes an empty list, so Claude launches are unchanged.
- `ProcessEvent::process()` names the process an event is about, so a
  runtime can route it (F).

**B. The agent's environment (core `harness/acp/environment.rs`).**

- `is_scrubbed` stays the macOS rule, case-sensitive (the Swift parity
  test). The new pure `is_scrubbed_on(name, windows)` uppercases ASCII
  first when `windows` is set, so `ClaudeCode` and `claude_code_x` are
  scrubbed there. That answers the module's old "slice 3.1 decides" note.
  It is needed even though `env_remove` ignores case on Windows: the
  `CLAUDE_CODE_*` prefix rule must see a differently cased inherited name
  as a marker before it is removed.
- The pure `agent_path(existing, program_dir, extras, windows)` is HK-128
  on these platforms: the inherited PATH (macOS's fallback
  `/usr/bin:/bin:/usr/sbin:/sbin` when there is none, nothing on Windows),
  then the resolved program's own folder, then the extras, each appended
  only when missing (ASCII case-insensitively on Windows), joined with `;`
  on Windows and `:` elsewhere. The program's folder puts the `node` beside
  `npx` on PATH, which matters for nvm and `%APPDATA%\npm` installs started
  from a launcher with a short PATH.
- `platform::acp_driver::platform_extras(home, appdata, windows)`:
  `%APPDATA%\npm` on Windows; `/usr/local/bin` and `~/.local/bin`
  elsewhere.
- `AgentEnvironment { inherited_names, path, home, extras, windows }` is
  what a spawn reads: `removed()` (the inherited names `is_scrubbed_on`
  matches) and `path_for(program)`. The Windows crate's
  `processes::current_agent_environment()` reads it from the process; the
  runtime holds an empty one until the app sets it
  (`Runtime::set_agent_environment`, called in `main.rs` before launch), so
  tests never depend on the machine.

**C. Finding the agent (`acp_driver::agent_command`, pure).**
`agent_command(launch, resolve, installed, home, windows)` turns the core's
`AgentLaunch` (HK-129, HK-130) into a command line, or `None`, which the
session already reports as "Couldn't find the {agent} command — install
it, or pick another harness in Settings → General.":

- opencode: `~/.opencode/bin/opencode` (`opencode.exe` on Windows) when
  `installed` says it is there, as macOS's `opencodeCandidates` looks
  first; then `resolve("opencode")`.
- npx: `resolve("npx")`. On Windows the host's rules (v2.34 A) find npm's
  `npx.cmd` through PATHEXT and `%APPDATA%\npm`.
- A custom command with a path separator (`/`, and `\` on Windows) is used
  as typed. A bare name goes through `resolve`, so an npm `.cmd` shim
  works, and is used as typed when it isn't found, so the spawn error names
  it. **A stated difference from macOS**, where HK-286 always uses it as
  typed. The command still splits on spaces with no quoting (HK-130).

`resolve` is the host's lookup and `installed` a file check, so the rule is
tested without touching the disk.

**D. `platform::acp_driver::AcpDriver`** is `ACPAdapter.swift`'s job for
every platform but macOS, the twin of `ClaudeDriver`. It wraps one
`AcpAdapter` for its whole life (the JSON-RPC ids keep counting, HK-401)
and keeps the v2.13 C executor contract:

- Effects run in order through a queue. A `Spawn` runs at once, and its
  `spawned` or `spawn_failed` effects run nested, before the rest.
- `Spawn` builds a `ProcessSpec`: `through_shell` from `is_batch_file`, the
  project folder as working directory, `environment` =
  `[("PATH", path_for(program))]` and `remove_environment` = `removed()`.
- Writes go to the current process. A failed write is skipped, as Swift
  skips writes once stdin closes; the adapter has no `stdin_write_failed`.
- `TerminateAfterGrace` captures the current process with a deadline.
  `ArmStartWatchdog` stores (generation, deadline) and is never cancelled;
  `tick` calls `start_watchdog_fired`, and the adapter decides (HK-134).
- Stdout goes through a per-process `LineBuffer`, one `stdout_line` call
  per line (HK-408). At an exit the unterminated last line is **not**
  flushed (v2.13 C.6, unlike the Claude driver), then `terminated(generation,
  code.unwrap_or(-1), tail)` with the trimmed last 500 characters of stderr,
  at most 64 KiB kept.

The API, each call taking `host: &mut dyn ProcessHost` where it acts:
`new()`, `snapshot()`, `is_running()`, `owns(ProcessId)`, `start(host,
&HarnessConfiguration, &AgentEnvironment)`, `send`, `interrupt`,
`respond_to_permission(host, id, allow)`, `set_model`,
`set_permission_mode`, `stop`, `tick(host, now: Instant)` (due kills, then
due watchdogs), `handle(host, ProcessEvent)` (an event of a process it
doesn't own is ignored) and `poll(host)` (tick, then `host.poll()`, then
handle), for a host it has to itself (`powerup-dev acp`).

**E. `ClaudeDriver` (amends v2.34 D)** gains `owns(ProcessId)`,
`tick(host, now)` and `handle(host, ProcessEvent)`. `poll()` keeps its
behaviour on top of them, so `powerup-dev claude`, `tests/claude_driver.rs`
and `claude_session.rs` don't change. **HK-445:** `poll()` drains the host
and drops events of processes it doesn't own, so two drivers on one host
must not each call it: the host is polled once and each event goes to the
driver that owns its process.

**F. The runtime (`powerup-app/src/runtime.rs`).**

- `acp: Option<AcpDriver>`, created at the first `StartHarness { Acp }`
  and kept across launches.
- `context()` fills `acp` from the driver's snapshot (`supports_effort:
  false`), and, while `harnessKind` is `acp`, `acp_agent_command` from
  `agent_launch(acpAgent, acpCustomCommand)` and C with `host.resolve`.
  Only `feed`'s contexts reuse the last answer, kept for the same
  `acpAgent` and `acpCustomCommand` and cleared by an ACP start or a new
  agent environment, so a streaming reply doesn't walk PATH (PATH ×
  PATHEXT on Windows) for every chunk under the runtime's lock. Every
  other context (a command, an intent, a hook) looks again, so an agent
  installed while PowerUp runs is found by the next message. `tests/acp.rs`
  `a_streaming_reply_doesnt_look_the_agent_up_for_every_chunk` pins it.
- `poll()` keeps the order the earlier tickets set (controllers, the slot,
  timers, read-back) and then `poll_harnesses`: both drivers `tick`, the
  host is polled once, and each event goes to the driver that `owns()` it.
  An event nobody owns is dropped.
- `feed(kind, events)` hands the session each event as its own harness's;
  the Claude kind is no longer assumed.
- `carry_out` runs every harness effect on the harness it names:
  `StartHarness`, `SendToHarness` (only while that harness isn't stopped,
  else `send_refused`; gathers `SentToHarness`), `InterruptHarness`
  (gathers `Interrupted`), `SetHarnessModel`, `SetHarnessPermissionMode`,
  `StopHarness`, and `AnswerPermission { Acp, id, allow }`, which calls
  `respond_to_permission` (it gathers `Answered` for either kind; the
  Claude adapter never asks). The refusal arm and the `_ => {}` fallback
  are gone: the match is exhaustive.
- `status()`, `app_status()` and `session_message()` read the chosen
  harness: for ACP `reportsCostUsd` is false and `totalTokens` (and the
  protocol's `tokens`) is the snapshot's, so view.js `costChip` shows
  tokens and protocol clients hear the agent's session (v2.63).
- `plugins()` drops the ACP loop and `ACP_UNAVAILABLE` (**supersedes
  v2.52**). ACP rows are on or off as `disabledPlugins` says, and a key
  saved while they were unavailable applies again, as v2.52 B promised.
- `harness_event()`, the test seam, feeds as the chosen kind.
- Quitting stops the chosen harness as before (`session.shutdown`). The
  2 s kill grace isn't waited for: `StdProcesses`' `Drop` kills what is
  left.

**G. IPC and the Settings window (amends v2.51 C).**

(**Placement superseded by v2.72 G**: the harness rows are in Where Input
Goes → Harness.)

- `Setting::AcpAgent(String)`, kept only when it is one of
  `config::ACP_AGENTS`, and `Setting::AcpCustomCommand(String)`, stored as
  typed (macOS binds the field as is). `UiSettingValues` gains `acpAgent`
  and `acpCustomCommand`.
- view.js `harnessRows(values, plugins)` is macOS's
  `shownHarnessKinds`/`shownACPAgents`: Claude Code while its plugin is
  on, ACP agent while any agent is on, the chosen kind always; while ACP
  is chosen, the agents that are on (the chosen one always), named by the
  exported `ACP_AGENT_NAMES`, and the custom command field (placeholder
  `/path/to/agent acp`) only for `custom`. Under them, macOS's note
  (`ACP_HARNESS_NOTE`). "ACP agent (coming to this app)" and the "aren't
  in this version" note are gone.
- The permission banner is unchanged: it lights up because ACP requests
  now reach the session. Allow on a destructive request still arms first
  (v2.39).

**H. `powerup-dev acp [--agent A] [--command CMD] [--cwd DIR]`** runs an
agent with the app's lookup and environment: each line is a prompt,
`/allow` and `/deny` answer a request, `/model NAME`, `/interrupt` and
`/quit` as for `claude` (v2.34 F).

**I. Tests.**

- Core units: `environment.rs`
  `windows_scrubs_any_casing_and_elsewhere_only_the_exact_one`,
  `the_path_gains_the_program_folder_and_the_extras_once`; `acp_driver.rs`
  `opencode_is_found_in_its_own_folder_first_then_on_the_path`,
  `the_bridges_run_the_npx_the_host_finds`,
  `a_custom_path_is_used_as_typed_and_a_bare_name_is_looked_up`,
  `the_environment_drops_the_nesting_markers_and_extends_path`.
- Core `tests/acp_driver.rs` (mocks): the spawn's program, folder,
  `through_shell` for `npx.cmd`, PATH and scrubbed names, and `initialize`
  first; the handshake split mid-line reaches Ready; a permission request
  answered once with allow-once; stop cancels, closes stdin and kills only
  after 2 s, with a silent exit; the 30 s watchdog, and a replaced launch's
  output, exit and watchdog doing nothing; an unexpected exit's stderr tail
  (500 characters) and no flush of an unterminated line; a failed spawn;
  and `two_drivers_share_one_host_when_events_are_routed_by_owner` (HK-445).
- Windows crate (every OS, Python, never a real agent or npx):
  `tests/acp_session.rs` runs `acp-mock-agent.py` in place through
  `StdProcesses` with the command passed as a list (the repository path may
  hold spaces): Ready, the chunk, tool and request, Allow giving
  `choice=allow-once` and 150 tokens, `set_model` confirmed, and a stop
  with no `Ended`. `tests/process_environment.rs`, a binary of its own:
  a removed variable (on Windows named in another casing) is gone in the
  child, and `current_agent_environment()` scrubs a `CLAUDE_CODE_*` marker
  (on Windows cased differently).
- App `tests/acp.rs` (`Runtime<MockProcesses>`, no store): the agent
  spawns at launch with its command, folder and scrubbed environment; the
  handshake gives `ready`, the model and `reportsCostUsd: false`; a prompt
  is written; usage reaches `totalTokens`; the banner shows a request and
  Allow and Deny answer it on stdin; a destructive request takes two Allows
  from the banner or two presses of the pad; New Session restarts the
  agent, Harness → Claude Code stops it and Claude starts with the next
  message; the settings round-trip; a missing opencode gives the core's
  line and nothing is spawned; quitting and an unexpected exit.
  `tests/devices.rs` `acp_harnesses_are_on_or_off_as_saved` replaces the
  v2.52 test. `tests/protocol.rs`
  `a_protocol_client_hears_an_acp_agents_session`. `tests/activity.rs`'s
  launch-error test keeps passing with the core's not-found line.
- Node `view.test.js`: the ACP plugin row can be switched, and
  `harnessRows`.
- Ledger: HK-445.

**J. Left for the maintainer**, on Windows and on Linux (X11 and Wayland):

1. With opencode installed, choose Settings → General → Harness → ACP agent
   → opencode. A prompt streams a reply, and the header shows the model and
   tokens.
2. The Claude bridge through npx (node from the installer, and from nvm): a
   tool call raises the banner. Answer it once from the banner and once
   from the controller. A destructive request takes Confirm. Start PowerUp
   from a Claude Code terminal too: the bridge still starts (HK-127).
3. The Codex bridge's handshake reaches ready.
4. A custom command works, by full path and by a bare name on PATH (on
   Windows an npm `.cmd` shim).
5. Stop and New Session leave no agent or node process running (Task
   Manager, `ps`). npx on Windows runs node as a grandchild through
   `cmd.exe`, and the grace kill ends only the direct child; the bridges
   exit when stdin closes. Note any orphan. *(Amended by v2.69, #287: the
   grace kill now ends the whole tree through the child's Job Object, so
   no orphan is expected.)*
6. With opencode renamed out of the way, the friendly not-found line
   appears.
7. Settings → Plugins shows the four ACP rows with their switches enabled.
8. Linux AppImage: the agent inherits the AppImage's `APPDIR`, `APPIMAGE`
   and `LD_LIBRARY_PATH`, as the Claude spawn already does. Check that node
   and opencode still start.

# v2.68 addendum — Windows: the listener holds its port exclusively (#288)

Issue #288; no spec step. It builds on v2.33 (the loopback socket host
and the hook relay) and v2.58 (read-back in the Windows and Linux app,
ADR 0014), and **amends v2.33 E** ("uses `std::net` only"). No ADR: there
is no new crate, module or protocol change; the only addition is the
`Win32_Networking_WinSock` feature of `windows-sys` 0.61.2, which
`powerup-platform-windows` already depends on (Cargo.lock doesn't record
features, so it doesn't change). `SocketHost`, the listener policy, the
FFI, IPC, the UI and Swift don't change; the macOS app has its own Swift
listener. **The change:** on Windows no other program can bind PowerUp's
port beside it, a port Windows reserves reads "already in use", and the
port still binds again at once after a quit and restart.

**A. Why.** On Windows a plain bind lets another program of the same user
account bind the same 127.0.0.1 port with `SO_REUSEADDR`. It could then
take hook posts or `/ws` clients meant for PowerUp. Linux and macOS don't
share a listening port that way (std's bind there sets `SO_REUSEADDR`,
which on those systems only lets a port in TIME_WAIT be bound again), so
their bind is unchanged.

**B. The bind and the close, in `powerup-platform-windows` `sockets.rs`.**

- A private `bind_loopback(port) -> Result<TcpListener, BindError>`.
  Everywhere but Windows it is std's `TcpListener::bind`, as before.
- On Windows: `WSAStartup(2.2)` once, through a `std::sync::Once`, never
  cleaned up (it is counted per process). Without it a WinSock call made
  before std's own lazy start fails with `WSANOTINITIALISED`, and the
  listener is usually the app's first socket.
- `WSASocketW(AF_INET, SOCK_STREAM, IPPROTO_TCP, null, 0,
  WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT)`: std's flags, so
  spawned claude and ACP children never inherit the listener. The socket
  is wrapped in an `OwnedSocket` at once, so every early return closes it.
- `setsockopt(SOL_SOCKET, SO_EXCLUSIVEADDRUSE, 1)`, then `bind` to
  127.0.0.1:port (a `SOCKADDR_IN`, port and address in network byte
  order), then `listen(128)`: std's backlog (WinSock's `SOMAXCONN` constant
  is the old value 5). Then `TcpListener::from(owned)` and
  `set_nonblocking`, as before. Each failure is `WSAGetLastError()`, read
  before the socket is dropped.
- **The close order** (all OSes). Microsoft documents that a port held
  with `SO_EXCLUSIVEADDRUSE` can't be bound again while a connection it
  accepted is still active, TIME_WAIT included, and TIME_WAIT lasts about
  two to four minutes. The side that closes first keeps it. Before this
  step PowerUp closed first after every hook post (the relay read to the
  end), and the policy's retry gives up after 2, 4 and 6 seconds
  (`MAX_BIND_RETRIES`). So:
  1. `hook_relay::post` reads only the answer's head and its
     `Content-Length` body (a 204 has none; a `1xx` interim answer is
     skipped), then closes first. The TIME_WAIT is on the relay's passing
     port.
  2. A connection the policy closed (`SocketHost::close`) waits, once its
     outbox is flushed, for its peer to close: the end of the stream lets
     it go at once, and otherwise `CLOSE_GRACE` (1 s) does. The policy
     already reads nothing more from a closing connection; its `Closed`
     arrives up to a second later.
  3. On Windows every accepted stream gets a zero linger (`SO_LINGER`
     on, 0 s) at accept, so letting go of it before its peer has closed
     resets it instead of closing it: a cancel, a refusal, a stop, a quit
     (the OS closes it the same way), the grace running out, a write
     error. Nothing is left in TIME_WAIT on PowerUp's side. Once a read
     sees the peer's end, the linger is turned off again and the stream
     closes gracefully, so what PowerUp sent after a half-close still
     arrives. Elsewhere nothing changes.
  4. **Protocol clients** at stop or quit: the server closes first there
     (RFC 6455), so on Windows they are reset, after their close frame
     when the policy sent one and the grace ran out. A client sees the
     connection end, as it would on a quit; the restart isn't delayed.

**C. The error mapping**, in one pure classifier,
`port_taken(kind, raw_os_error, windows_bind)`, whose table runs on every
OS:

- `ErrorKind::AddrInUse` (`WSAEADDRINUSE` 10048 on Windows) →
  `BindError::AddressInUse`, as before.
- **New:** on Windows, `WSAEACCES` (10013) from the `bind` call itself →
  `BindError::AddressInUse` too. Windows returns it for a port in a
  reserved or excluded range (Hyper-V, WSL, Docker) and for a port another
  socket holds exclusively in some combinations. The remedy is the same,
  another port, so Settings shows the existing "Port N is already in use —
  pick a different port in Settings → Remote." and the policy retries,
  instead of an opaque OS message. The same code from the socket, option
  or listen call stays the OS's text.
- Everything else stays `BindError::Other(text)`.

**D. Where it is used.** `LoopbackSockets` is `WindowsSockets` and the
Linux app's host too, so the Tauri app's read-back and `powerup-dev
listen` get it with no change of their own.

**E. Tests.**

- In-file (`sockets.rs`): the classifier's table and the OS text kept, on
  every OS; the bind is on 127.0.0.1. Windows only: 10048 and 10013 from a
  bind read as a taken port, 10022 doesn't; the listening socket has no
  `HANDLE_FLAG_INHERIT` (`GetHandleInformation`).
- In-file (`hook_relay.rs`): the relay stops reading at the end of a 204
  and never waits for the server to close; it reads a body by its length
  and skips a `100 Continue`.
- `tests/sockets.rs`, every OS: a plain second bind fails with
  `AddrInUse`; the relay returns before `CLOSE_GRACE`; the listener lets
  the peer close first and lets go once it has; a peer that never closes
  is let go after the grace; the port binds again within the retry window
  after a served post and after a `/ws` client was connected at the stop
  (it stays open across the restart); after a bare stop the first bind is
  ready. Windows only: `a_reuseaddr_bind_cannot_take_the_listeners_port`,
  a raw WinSock `SO_REUSEADDR` bind on the held port fails (the code is
  printed), and a hook post still arrives afterwards. Before this step
  that bind succeeded for the same user.
- Unchanged and green: `tests/hooks.rs` `a_taken_port_is_reported_as_in_use`
  (a std holder, then the exclusive bind meets `WSAEADDRINUSE` on
  Windows), the relay end to end and the wrong token.
- App `tests/readback.rs`, every OS:
  `a_really_taken_port_reads_port_in_use_in_settings`, the real loopback
  host against a held free port: Settings' problem is the exact sentence
  and `listening` is false.
- Ledger: HK-446, and a Windows note on HK-290.

**F. Left for the maintainer**, on Windows 11:

1. With PowerUp listening, a PowerShell or Python bind with
   `SO_REUSEADDR` on its port fails, and hooks keep arriving afterwards
   (`docs/community-testing.md`, "Hook read-back checks").
2. Quit and restart PowerUp right after a turn: the dot is green again
   within the retry window.
3. With a port inside an excluded range (`netsh interface ipv4 show
   excludedportrange protocol=tcp`), Settings says "already in use".

# v2.69 addendum — A child's whole process tree ends with it on Windows (#287)

Issue #287; no spec step. It builds on v2.34 C (`StdProcesses`), v2.35
(the whisper and curl helpers), v2.65 B (the summary process) and v2.67
(ACP agents). It closes the gap left in v2.65 B ("A Job Object would end
it too … so it is left out") and in v2.67 J.5 ("the grace kill ends only
the direct child"), and **amends v2.34 C**: on Windows the 2 s pipe grace
now applies only to a child that exits on its own, or to one with no job.
No ADR, as in v2.64 and v2.68: there is no new crate, module or protocol
change. The only addition is the `Win32_System_JobObjects` feature of
`windows-sys` 0.61.2, which `powerup-platform-windows` already depends on
(`JOBOBJECT_EXTENDED_LIMIT_INFORMATION` sits behind the
`Win32_System_Threading` feature, which is already on). Cargo.lock doesn't
record features and `scripts/third-party-licenses.py` lists crates, so
neither `Cargo.lock` nor `rust/THIRD-PARTY-LICENSES.md` changes.
`ProcessHost`, `ProcessSpec`, the Claude and ACP drivers, IPC, config and
the wire don't change; the macOS app has its own Swift process code.
**The change:** on Windows, Stop, New Session, Harness → Claude Code, a
cancelled or timed-out summary, a whisper timeout and quitting end
`cmd.exe` together with the `node` (or `python`) it started.

**A. `ProcessTree`** (`powerup-platform-windows` `processes.rs`,
re-exported from `lib.rs` beside `StdProcesses`).

- `pub struct ProcessTree`. On Windows it holds `Option<OwnedHandle>`, the
  job. Elsewhere it is empty and does what a `Child` alone does, so its
  callers need no `cfg`.
- `ProcessTree::contain(child: &Child) -> ProcessTree`, called right after
  `spawn`. It makes the job with `CreateJobObjectW(null, null)`: unnamed,
  with no security attributes, so the handle can't be inherited and no
  child holds the job open. `SetInformationJobObject` with
  `JobObjectExtendedLimitInformation` sets `LimitFlags =
  JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK`.
  Then `AssignProcessToJobObject(job, child)`. What the child starts after
  that is in the job too. `BREAKAWAY_OK` only lets a program that asks for
  `CREATE_BREAKAWAY_FROM_JOB` leave; nothing else changes.
- `kill(&self, child: &mut Child)` calls `TerminateJobObject(job, 1)`.
  With no job, or when the call fails, it calls `child.kill()`. Exit code
  1 is the code std's `Child::kill` gives (`TerminateProcess` with 1), so
  the drivers see the same `Exited { code }` as before.
- Dropping the tree closes the handle, and `KILL_ON_JOB_CLOSE` ends what
  is left in it. The OS closes the handle the same way when PowerUp quits,
  crashes or is killed.
- `is_grouped(&self) -> bool` says whether a job holds the tree (always
  false off Windows). The Windows tests use it to tell "no job on this
  machine" apart from "the tree survived".
- **It never fails a launch.** If any of the three calls fails (for
  example, PowerUp runs inside a job that refuses another one), the tree
  is empty and the child runs as before. A process-wide `AtomicBool`
  makes it log once: "PowerUp couldn't group a helper's processes
  ({error}). Stopping it may leave its own helpers running." The private
  seam `contain_with(child, make_job, warned)` takes the job maker and
  the flag, so its unit test doesn't share the process-wide flag.
- **The race, stated.** The job is assigned after `CreateProcessW`
  returns, not with `CREATE_SUSPENDED`. A child that starts its own child
  within those microseconds would escape. `cmd.exe`, `node` and `python`
  take milliseconds to start, so npm shims and npx are covered. The
  airtight way is `CREATE_SUSPENDED`, assign, then resume the main thread
  found through Toolhelp32. It isn't taken: a failed resume would leave a
  hung child, which breaks "never fails a launch".

**B. `StdProcesses`.** `Entry` gains `tree: ProcessTree`, made in `spawn`.

- `terminate` is `entry.tree.kill(&mut entry.child)`, and `Drop for
  StdProcesses` does the same for each entry, so the Claude and ACP
  drivers' grace kills (`kill_at` → `host.terminate`) and the quit path
  (v2.67 F) end the whole tree. Neither driver changes.
- With a job, the pipes close as soon as the tree is gone, so `Exited`
  comes at once after a terminate, not after `PIPE_GRACE`.
- When `poll` removes an exited Entry, its tree is dropped. **So a direct
  child that exits on its own takes what it left running with it.** A
  grandchild that still holds a pipe keeps its 2 s grace first, as in
  v2.34 C, and its output in that time still arrives.
- **The hazard, named.** Anything `claude`'s Bash tool, or an ACP agent,
  starts fresh is in the job: a dev server, `code .`, a browser opened
  with `start URL` when none was running. On Windows it ends on Stop, New
  Session, a harness switch, quit, and when `claude` exits on its own. On
  macOS these keep running. A program already running (a browser that
  only gets a new tab) isn't PowerUp's child and isn't touched. A program
  that asks to break away (`CREATE_BREAKAWAY_FROM_JOB`) is let go.

**C. The one-shot helpers**, decided one by one:

- powerup-app `summary.rs` `run_binary`: contained after spawn; the
  deadline, the cancel and the `try_wait` error call `tree.kill`. A
  summary has nothing to leave running, so the tree is also dropped after
  a normal exit. This supersedes the v2.65 B sentence "One limit: … so it
  is left out".
- `speech.rs` `run` (whisper): contained; the timeout calls `tree.kill`.
  whisper starts no helper, so this only makes the timeout certain.
- `models.rs` `download` (curl): contained, with no kill path. The tree
  lives until `download` returns, by which time curl has exited, so the
  gain is only at quit: when PowerUp quits mid-download, the OS closes the
  job handle and curl ends instead of writing on into the `.part` file.
- powerup-app `remote.rs` `StdCommandRunner`: **left out.**
  `cmux_binary` refuses a batch file, so the runner always starts a real
  program and the `cmd.exe` → `node` gap doesn't arise. Containing it
  would end, after a normal exit, anything the CLI means to leave running
  (a server it starts on demand).
- `tts.rs`: left out. PowerShell starts no helper, and `stop` already
  ends the utterance.

**D. Linux and macOS.** No change. `ProcessTree` does nothing there; a
Unix process-group kill for the shared host is a separate ticket.

**E. Tests.**

- Windows crate `tests/process_tree.rs`, its own test binary with a
  `#[cfg(windows)]` body, Python and a sandbox folder whose name holds a
  space. `tests/support/fake_tree.py` runs through a `tree.cmd` shim, as
  `claude.cmd` does in `claude_session.rs`, resolved and started by
  `StdProcesses`. It starts a grandchild python (the great-grandchild of
  the test), writes its own PID and the grandchild's, and sleeps. The test
  opens a `SYNCHRONIZE` handle to each PID as soon as it reads them, so a
  reused PID can't fool it, and waits on those handles for up to 5 s.
  Each test first checks that `ProcessTree::contain` groups a plain child
  (`is_grouped` and `IsProcessInJob`), and fails with a clear "no Job
  Object on this runner" message if not. Three cases:
  - `terminate_ends_the_whole_tree_of_a_cmd_shim`: `host.terminate`, then
    `Exited` within 5 s, and both PIDs are gone;
  - `dropping_the_host_ends_every_tree`: two shims, the host dropped, all
    four PIDs gone;
  - `a_child_that_exits_takes_its_leftover_helpers_with_it`: the python
    starts its grandchild with DEVNULL for its output, then exits; once
    `Exited` is reported, the grandchild is gone.
- In-file, `#[cfg(all(test, windows))]`:
  `a_failed_job_never_fails_the_launch_and_warns_once`. A `make_job` that
  fails gives an empty tree with one warning, a second failure gives no
  warning, the child still runs, and `kill` ends it through `Child::kill`.
  A real job groups a child, and `kill` gives exit code 1.
- App `tests/summary.rs`: `alive(pid)` gets a Windows body (`tasklist /FI
  "PID eq N" /NH /FO CSV`, polled for up to 5 s, because the job's kill is
  asynchronous). The `#[cfg(unix)]` comes off "the child is gone" in
  `a_slow_summary_is_killed_at_the_deadline` and
  `a_cancelled_summary_is_killed`. On Windows `pid.txt` holds the python
  under `claude.cmd`, which before this step survived.
- Unchanged and green on every OS: `tests/claude_session.rs`,
  `tests/acp_session.rs`, `tests/process_environment.rs`,
  `tests/speech.rs`, and the app's `tests/acp.rs` and `tests/summary.rs`.
- Ledger: HK-447, and Windows notes on HK-281, HK-283 and HK-445.

**F. Left for the maintainer**, on Windows 11:

1. With the Claude bridge through npx, and with an npm `claude.cmd` as the
   built-in harness, press Stop, New Session and Harness → Claude Code,
   cancel a summary by speaking again, and quit. Each time Task Manager
   shows no `node.exe` or `cmd.exe` of PowerUp's.
2. Start PowerUp from a terminal that runs inside a job (Windows Terminal,
   VS Code). Claude still starts; if PowerUp's error output shows
   "couldn't group a helper's processes", the fallback ran.
3. Ask Claude to start a dev server in the background, then press Stop:
   the server ends (the hazard in B, on purpose). A browser that was
   already open keeps running.

# v2.70 addendum — Battery for XInput and evdev pads (#286)

Issue #286; no spec step. It builds on v2.31 (the Windows controller
adapter), v2.44 (the Linux one) and v2.64 A and B (the gauge and the
DualSense battery), and supersedes v2.64 B's last bullet ("A DualSense
read through evdev, an Xbox pad and a generic gamepad report no battery
yet") and v2.64 F.2. No ADR, as in v2.64: there is no new crate, no new
module, no new `windows-sys` feature (`XInputGetBatteryInformation`,
`XINPUT_BATTERY_INFORMATION`, `BATTERY_DEVTYPE_GAMEPAD` and the
`BATTERY_TYPE_*` and `BATTERY_LEVEL_*` values are in the
`Win32_UI_Input_XboxController` feature already on, from
`xinput1_4.dll`, the DLL `XInputGetState` comes from), so `Cargo.lock`
and `rust/THIRD-PARTY-LICENSES.md` don't change. `ControllerEvent` and
`UiController` don't cross the FFI or the PowerUp protocol; the new
`wired` field is one more field of the app's own IPC. **The change:** on
Windows an Xbox pad's chip shows a percent band, or "Wired" on a cable; on
Linux a pad read through evdev shows the battery its kernel driver
exposes, including a DualSense without the udev rule.

**A. Core shape** (additive).

- `platform::ControllerEvent::Wired { device: String }`: the pad is on a
  cable and reports no battery of its own (XInput's `BATTERY_TYPE_WIRED`).
- `platform::gamepad::PadPower { Battery { level: f64, charging: bool },
  Wired }`, with `PadPower::event(device) -> ControllerEvent`.
- `gamepad::PowerTracker` (one per pad) holds the last `PadPower`;
  `update(Option<PadPower>) -> Option<PadPower>` passes a value on only
  when it changed. `None` (no reading this time) keeps the last value, as
  `BatteryTracker` does (v2.64 B). `BatteryTracker` doesn't change.

**B. XInput** (`gamepad::xinput_battery(battery_type: u8, battery_level:
u8) -> Option<PadPower>`).

- `BATTERY_TYPE_WIRED` (1) is `Wired`, whatever the level says.
- `BATTERY_TYPE_ALKALINE` (2) and `BATTERY_TYPE_NIMH` (3) are `Battery`
  with `charging: false` and a fixed band: `EMPTY` (0) 0.10, `LOW` (1)
  0.30, `MEDIUM` (2) 0.65, `FULL` (3) 1.00. Each band sits in a different
  gauge tint: red under 15%, amber under 35%, green (v2.64 A). XInput has
  no charging flag, so the bolt never shows.
- `BATTERY_TYPE_DISCONNECTED` (0), `BATTERY_TYPE_UNKNOWN` (0xFF), any
  other type and a level above 3 are no reading.
- The values are local constants in the core, so the rule is tested on
  every OS; a `cfg(windows)` const assert in the Windows adapter checks
  them against `windows-sys`'s.
- The Windows adapter (`controllers.rs` `poll_xinput`) asks
  `XInputGetBatteryInformation(slot, BATTERY_DEVTYPE_GAMEPAD, &mut info)`
  on each rescan (`RESCAN`, 1 s), after the slot's presses. A pad is only
  ever added on a rescan, so the first ask comes in the same poll, right
  after its `Connected`. Only `ERROR_SUCCESS` counts. The answer goes
  through the pad's `PowerTracker`, and a change is pushed as
  `PadPower::event`. **Known limit:** an Xbox One or Series pad on USB
  answers `WIRED` even with a battery in, so it reads "Wired".

**C. Linux** (`sysfs.rs`, the one file there that now also walks the
file system; its test tree is a temp folder).

- `sysfs::power_supply_reading(capacity: Option<&str>, capacity_level:
  Option<&str>, status: Option<&str>) -> Option<(f64, bool)>`. `capacity`
  is a whole percent 0 to 100 (trimmed, clamped, divided by 100). When it
  is missing or not a number, `capacity_level` gives `Critical` 0.10,
  `Low` 0.30, `Normal` 0.65, `High` 0.85, `Full` 1.00; `Unknown` or
  anything else is no reading. `status` `Charging` means charging; `Full`
  with a reading reads (1.0, not charging), as the DualSense rule does;
  anything else is not charging. A status alone is no reading.
- `sysfs::pad_power_supply(input_device: &Path, hid_parent:
  Option<&Path>, class_root: &Path) -> Option<PathBuf>`. The walk is the
  canonical input device itself, then its ancestors. It ends after the
  HID parent, or after the first node that has an `idVendor` file (the USB
  device; it is included, and the USB interface below it, where `xpad`
  puts its supply, is on the way), or before a folder named `devices`
  (the root, `/sys/devices`), so a pad with neither stops there. An
  entry of `class_root` (in production `/sys/class/power_supply`) matches
  when its `type` is `Battery`, its `scope` is absent or `Device`, and its
  canonical `device` is one of the walk's nodes. A laptop's `BAT0` (ACPI
  parent) or `Mains` never matches; neither does another pad's supply
  (it hangs off a sibling, not an ancestor). Several matches: the lowest
  entry name in sort order.
- `sysfs::read_power_supply(dir) -> Option<(f64, bool)>` reads the three
  files; a read error is that file missing (a `hid-input` battery answers
  an error until its first report).
- `LinuxControllers::scan` (once a second) does this for each
  `Link::Input` pad, after the new pads are added. A pad keeps its input
  device (canonical, found once at add) and its supply path. **While it
  has none, each scan looks again**, because `hid-input` registers its
  battery only after the first report, which is often after the pad
  joined. When the supply folder goes away, the path is dropped and looked
  for again. The reading goes through the pad's `PowerTracker`, and a
  change is pushed as `PadPower::event`. hidraw pads keep their report
  battery (v2.64 B). **The cost, stated:** a pad that never has a supply
  lists `/sys/class/power_supply` once a second (a handful of entries), and
  a pad with one reads three small files once a second, inside `poll()`.
  A slow `hid-input` read could hold up one poll; any error is no
  reading.
- This covers `hid-playstation` (`ps-controller-battery-*`, readable by
  everyone, so a DualSense read through evdev without the udev rule shows
  its battery), `hid-input`'s `hid-<uniq>-battery`, `xpadneo`, and `xpad`
  for its wireless pads. A wired `xpad` pad and many generic pads expose no
  supply and keep "--%". That is a recorded difference, not a bug.

**D. Runtime and view.**

- runtime.rs `battery: BTreeMap<String, PadPower>`. `Battery` and `Wired`
  each replace what the device had, and redraw the status; `Disconnected`
  removes it, as before.
- `UiController` gains `wired: bool`: true only when the slot's pad's
  last value is `Wired`; then `battery` is null and `charging` false.
- `ViewLogic.batteryGauge(level:isCharging:isWired: = false)` and view.js
  `batteryGauge({level, charging, wired})`: wired with no reading gives
  `{percent: "Wired", fraction: null, tint: "tertiary", help: "Controller
  is plugged in by cable", charging: false}`; a reading always wins over
  wired. `headerChips` passes `wired: Boolean(pad.wired)`. app.js doesn't
  change: it draws the empty outline with "Wired" beside it, dimmed, as
  it draws "--%".
- The shared table `view/battery-gauge.json` gains "wired, no reading" and
  "a reading wins over wired". A case without a `wired` key means false,
  so the existing cases don't change.
- macOS never sets wired: GameController has no such state.

**E. Tests.**

- Core `gamepad.rs`: `xinput_battery_maps_every_type_and_level`,
  `the_xinput_bands_land_in_three_tints`,
  `the_power_tracker_passes_on_changes_only`,
  `pad_power_becomes_its_event`.
- Linux crate `sysfs.rs` (not cfg-gated, run on every Unix):
  `a_power_supply_reads_its_capacity_then_its_level` and
  `pad_power_supply_*` against a temp sysfs tree built with symlinks: a
  DualSense's `ps-controller-battery-*` under its HID device, a
  `hid-input` battery, an `xpad` supply on the USB interface with no HID
  parent, a laptop `BAT0` (scope `System`, ACPI parent), a `Mains`
  supply, another pad's supply, and the walk stopping at the USB device.
- App `tests/devices.rs`: `a_wired_pad_says_wired_on_the_controller_chip`;
  `a_battery_report_reaches_the_controller_chip` also checks `wired` is
  false.
- Swift `ViewFixtureTests.testBatteryGaugeTable` and node
  `view-fixtures.test.js` play the two new cases; `view.test.js` checks
  `headerChips` passes `wired` through.
- Ledger: HK-448.

**F. The band values** (0.10, 0.30, 0.65, 1.00 for XInput, and 0.10,
0.30, 0.65, 0.85, 1.00 for `capacity_level`) are a choice, not a
measurement: XInput reports four levels. They live in `gamepad.rs` and
`sysfs.rs` only, so tuning them is one change each.

**G. Left for the maintainer.**

1. Windows 11: an Xbox pad over USB shows "Wired"; over the Xbox Wireless
   Adapter or Bluetooth it shows a band that drops over time, never a
   bolt. An Xbox 360 wired pad shows "Wired".
2. Linux: an `xpad` wireless pad or an `xpadneo` pad shows a percent; a
   wired `xpad` pad shows "--%".
3. Linux: a DualSense without the udev rule shows a percent within a
   second or two, and the bolt while charging.
4. Tune the bands if they read wrong against the pad's own light.

# v2.71 addendum — The Claude Code settings folder for the hooks (#289)

Issue #289, ADR 0018; no spec step. It builds on v1.4, v2.14 (the hooks
merge), v2.58 (read-back in the Tauri app) and v2.63, and supersedes ADR
0014 point 3, v1.4's "install(): read ~/.claude/settings.json" and v2.14's
"always `~/.claude/settings.json`". It adds one core config key, one IPC
setting, one IPC command and five `UiReadBack` fields. The hooks merge, the
install-state rules, the `hooks/` fixtures and the FFI's install-state enum
don't change. No dependency is new. **The change:** both apps have a
"Claude Code settings folder" setting. Install, Remove, the hooks state
line and the listener's refresh use `<folder>/settings.json`, and the old
place is reported, never moved.

**A. The config key `claudeConfigDir`.**

- Core `AppConfig.claude_config_dir: Option<String>` (default `None`);
  Swift `AppConfig.claudeConfigDir: String? = nil`; the FFI record
  `CoreAppConfig.claude_config_dir` maps it both ways.
- It reads with the `optional` rule: a string, empty reads as absent, null
  or a wrong type is absent. It is kept verbatim (HK-159): the core never
  trims or checks it, so a relative or Windows path round-trips as
  written. It is written only when set.
- In sorted-key order it sits between `audioOutputUID` and `claudePath`
  (`claudeC` < `claudeP`). `every_key_is_written_in_scalar_order` sets it
  and counts 37 keys.
- `Tests/Fixtures/config/round-trip.json` pins it: kept between
  `audioOutputUID` and `claudePath` with its slashes escaped; a Windows path
  with its backslashes escaped; a relative value kept; empty, a number and
  null left out.

**B. Resolution** (private to each platform).

- A trimmed absolute folder gives `folder/settings.json`. None or blank
  gives the default. A stored value that isn't absolute gives the default
  plus a problem line: "The Claude Code settings folder "<value>" isn't a
  full path, so PowerUp uses ~/.claude (macOS) / the default (Windows and
  Linux). Choose the folder again."
- macOS: `HookInstaller.settingsURL(folder:)`, with `defaultSettingsURL`
  as the default. **Test guard:** while `settingsURLOverride` is set, a
  folder outside `FileManager.default.temporaryDirectory` resolves to the
  override. Paths are compared standardized, symlinks resolved and the
  `/private` prefix dropped (`HookInstaller.standardPath`), so a sandbox
  under `/var/folders` counts as inside however it is spelled.
  `AppState.claudeSettingsURL` resolves the stored value.
- Tauri: `ReadBack` keeps `home_settings`, the path `ReadBack::new` was
  given in `hooks.settings` (`real_settings_path()` only in `main.rs`, a
  sandbox in tests). `ReadBack::use_settings_folder(folder)` sets
  `hooks.settings` to `folder/settings.json` for an absolute folder (Rust's
  `Path::is_absolute`, so `C:\…` on Windows and `/…` elsewhere), else back
  to `home_settings`, with `Err(folder_refusal(..))` for a relative one.
  `Runtime::set_read_back` applies the stored folder at once, before
  `launch`'s first `sync_listener`. Neither `runtime.rs` nor `readback.rs`
  calls `real_settings_path`.
- `CLAUDE_CONFIG_DIR` never picks the file (ADR 0018 point 2). Neither
  app sets or removes it for the sessions it starts (the Claude driver's
  `remove_environment` is empty; macOS `ClaudeService.childEnvironment`
  starts from the process environment), so they inherit PowerUp's own
  (ADR 0018 point 6).

**C. Which calls follow it.** Install, Remove, the hooks state line,
macOS `syncListener`'s script rewrite (now
`AppState.refreshHookScriptIfInstalled(port:token:)`, which checks
`isInstalled` and `installState` against the chosen file) and Tauri
`sync_listener`'s `refresh_config`. **Old-folder hooks after a port
change, the same on every OS:** they share the hook script (macOS) or the
relay configuration (Tauri) with the chosen folder's hooks, and both
refreshes check only the chosen file, so a port change refreshes the shared
file only while the chosen folder registers PowerUp. A port change before
Install in the new folder leaves the old folder's hooks on the old port
(`testTheListenerLeavesTheScriptAloneWhenOnlyAnOldFolderHasHooks` pins it on
macOS); Install in the new folder rewrites the shared file. The one
difference: Remove in the chosen folder deletes the relay configuration on
Windows and Linux (D), while macOS keeps the hook script. A folder change in Tauri
`update_settings` calls `use_settings_folder`, then `refresh_config` for
the current port and token (it never writes the settings file), clears
`hooks_notice` and `hooks_error`, and sends `SettingsChanged`. Moving the
folder never edits a settings file.

**D. The install list.**

- Tauri: `WindowsHookHost::settings_record()` is `hook-settings.txt` beside
  `command_record` (`SETTINGS_RECORD_NAME`); a record named
  `hook-command-dev.txt` gets `hook-settings-dev.txt`. One absolute path
  per line, written 0600 through the atomic writer. `install` adds
  `settings` to it; `uninstall` takes it off (and still removes the relay
  configuration and the command record, so hooks left in an old folder go
  quiet); an empty list is no file. `recorded_settings()` reads it.
  `registers(path)` is `is_registered` for another file (false when it
  can't be read or isn't JSON). `uninstall_from(path)` removes only
  PowerUp's entries from another file with the same backup, symlink and
  atomic rules, takes it off the list, and leaves the relay configuration,
  the command record and `settings` alone. The struct's fields don't
  change.
- macOS: `HookInstaller.settingsRecordURL()` is
  `<supportDirectory>/hook-settings-path.txt`, the same format.
  `install(port:token:settingsURL:)` adds its file after the merge
  (`recordSettings`); `uninstall(settingsURL:)` takes it off
  (`forgetSettings`), a missing file included. A failed list write is
  ignored: it only loses the old-place line.

**E. The old place.**

(**Placement superseded by v2.72 G**: the folder rows are in Where Input
Goes → Claude Code Hooks.)

- `previous = the first of (the list, then the home default if the list
  doesn't name it) that isn't the chosen file and still registers PowerUp`
  (Tauri `ReadBack::previous_settings`, macOS
  `HookInstaller.previousSettingsURL(current:)`). Files compare equal
  when their paths are equal or both canonicalize to one file (Tauri
  `hooks::same_file`), or when their standardized paths match (macOS).
  **Differs from the plan:** the home default is always a candidate, not
  only without a list, so hooks installed before this change are still
  found after a later Install elsewhere.
- `UiReadBack` gains `settingsFolder` (the chosen absolute folder, or
  null), `defaultFolder` (`home_settings`' folder), `envHint`
  (`CLAUDE_CONFIG_DIR` as the process saw it at start, or null; the
  runtime's `set_config_dir_hint` lets tests set it), `previousSettingsPath`
  and `folderProblem`.
- `view.js` `settingsFolderRows(view)` (spread into `readBackRows`):
  `folderLabel`, `folder` (the chosen folder or `Default (<defaultFolder>)`,
  `~/.claude` without one), `folderValue`, `canUseDefault`, `envHint`
  (shown only when it isn't the folder in use, trailing separators
  ignored), `envHintFolder`, `previous` and `folderProblem`. The existing
  note already names `settingsPath`, which is now the chosen file.
- macOS SettingsView, Remote → Read-back, above the hooks line: the
  folder (or "Default (~/.claude)"), **Choose…** (an `NSOpenPanel` that
  shows hidden files and starts at the folder in use) and **Use Default**;
  the problem line; the hint with **Use It**; and, in orange, the old-place
  line with **Remove From Old Folder**. The caption names the chosen file.
  The tab refreshes on a change of `claudeConfigDir`.
- Tauri Settings, Remote → Read-back (only when read-back is supported, so
  never on a Mac build, ADR 0014 point 4): the same rows, with
  **Choose…** (`tauri.dialog.open({directory: true})`) and a typed path
  with **Use This Folder**, because GTK's dialog hides dot-folders. All
  drawn with `textContent`. No capability change: `dialog:allow-open` is
  already granted.

**F. IPC.** `Setting::ClaudeConfigDir(Option<String>)` (key
`claudeConfigDir`): blank is `None`; an absolute folder is stored trimmed;
a relative one is refused in both `apply_setting` (never stored, nothing
changes) and `update_settings` (`hooks_error` is
`readback::typed_folder_refusal`: "\"<value>\" isn't a full path. Choose
the Claude Code settings folder with Choose…, or type its full path." It
claims no fallback, because the folder in use stays; B's `folder_refusal`
is only the stored value's problem line). `view.js` enables Use Default
when a folder is chosen or `folderProblem` is set, so a stored relative
value can be cleared (macOS enables it whenever `claudeConfigDir` is set).
`settingValue('claudeConfigDir', '')` is null. `UiCommand::RemoveOldHooks`
(`removeOldHooks`) runs `ReadBack::remove_old` through `hooks_done`: the
notice and the System entry are `hooks_removed_from(path)`; with no old
place it only sends `SettingsChanged`. macOS: `AppState.setClaudeSettingsFolder(_:)`
(the same refusal, returned for Settings), `chooseClaudeSettingsFolder()`,
`previousClaudeSettingsURL()` and `removeHooksFromPreviousFolder()`.

**G. Strings.** "Claude Code settings folder", "Default (~/.claude)" (Tauri:
`Default (<home folder>)`), "Your terminal's CLAUDE_CONFIG_DIR is …",
"Hooks are still in <path> (out of date there).", "Remove From Old Folder",
"Claude Code hooks removed from <path>.", and the refusals of B.

**H. Tests.**

- Core: the round-trip cases of A through `config_round_trip_cases`, and
  `every_key_is_written_in_scalar_order`.
- Swift: `ConfigFixtureTests.testConfigRoundTripTable` (the same cases),
  `CoreConfigBridgeTests` (the field crosses the bridge),
  `HookInstallerTests` (resolution, the override guard with a `/private`
  spelling, the list, the old place after B→C and Install in C, the home
  file without a list, a file that isn't JSON), the new
  `AppStateHooksFolderTests` through `AppStateTestEnvironment` (Install
  into the chosen folder only, a refused folder, the move leaves B and
  reports it, Remove From Old Folder keeps a foreign hook and backs up,
  back to the default, Remove follows the folder, the script refresh
  follows the chosen folder and ignores an old one), and
  `HermeticStorageTests` (the guard, the list under the sandbox, and a scan
  forbidding `NSHomeDirectory`, `homeDirectoryForCurrentUser`, a `"~` or
  `"/Users/` literal or `/.claude"` on a line that sets or resolves the
  folder).
- Platform crate `tests/hooks.rs`: the list on install and remove, the dev
  record's own list, `uninstall_from` keeping a foreign hook, the backup,
  the relay configuration and the record, a file that isn't JSON left
  alone, a symlinked old file staying a link (unix), and the list written
  0600 (unix).
- App `tests/readback.rs`: the folder moves `settingsPath` and Install
  writes only there; back to the default shows the old place and
  `removeOldHooks` clears only it; B→C keeps B reported, Remove in C too;
  a relative folder refused kindly; a stored relative folder shows the
  problem and Use Default clears it; the stored folder applies at launch and a port change refreshes
  its relay configuration; coming back to a folder refreshes it; the hint
  never picks the file; and `the_runtime_never_looks_up_the_real_settings_path`.
  `no_test_builds_the_real_hooks_host` still covers every host literal.
- `ipc.rs` `read_back_commands_and_shapes`: the setting, the command and the
  new fields' camelCase names. Node `view.test.js`: the folder rows.
- Ledger: HK-449, with notes on HK-196, HK-360 and HK-437.

**I. Left for the maintainer.**

1. On macOS, Windows and Linux: start Claude Code with
   `CLAUDE_CONFIG_DIR=<folder>`, choose that folder in Settings, Install,
   and check that one turn reaches PowerUp (the light, the spoken reply).
   That Claude Code reads hooks from `<CLAUDE_CONFIG_DIR>/settings.json` is
   not verified here.
2. The macOS open panel shows `~/.claude`-style dot-folders and starts in
   the folder in use; the Tauri dialog and the typed path work on Windows
   and on GNOME and KDE.
3. Start PowerUp from a terminal that sets `CLAUDE_CONFIG_DIR` on Linux:
   the hint shows, and Use It picks it.

# v2.72 addendum — The Device first window (ADR 0019, #294, #295)

Issues #294 (Windows and Linux) and #295 (macOS), ADR 0019; no spec step.
It builds on ADR 0015 and v2.59 (the main window), v2.54–v2.55 (the
picture and test mode), v2.58 (read-back), v2.61 (the pad profile) and
v2.64 (the battery gauge). **The change:** both main windows are built
around the device, with the button editor always on screen, and Settings
opens as a drawer inside the main window. macOS has no Settings scene.
Settings → Remote and → General become one section, **Where Input Goes**;
the listener moves to **Plugins → Local Listener**; Buttons is no longer a
section. No config key, core picture data, session behaviour or protocol
message changes. The IPC gains one field (H.3). Six view tables are new
and one changes (J). No dependency is new.

**It supersedes**, where they place things (their content, order and
rules are kept unless this addendum says otherwise):

- the base "Modules: MainUI / SettingsUI" text: the look sentence, the
  `TabView`, and Buttons embedding `MappingView`;
- v1.3 B (the main window's look; v1.3 C's stale-chip rule is kept);
- ADR 0015 Decision 1 and v2.59 A (the order of the main window), B.6's
  place for the card (its 200-character cap is kept), G and I.1;
- v2.6 C "Opening Settings" (the Settings scene, `openSettingsWindow()`
  and its menu-item `sendAction`) and "KeyboardHintsCard always visible".
  The v2.6 C keyboard delivery rule (an NSEvent local monitor performs
  every chord; menu shortcuts are display only) is **kept** and extended
  in F;
- v2.7 §B and v2.29 A (the tab placement; their content order is kept as
  drawer groups);
- v2.37 E, v2.39 C, v2.40 C and v2.51 B (the Tauri overlay, the ⚙ button
  and its tabs);
- v2.41 B's placement (its menus and Reset to Defaults are kept in the
  Selected button card);
- v2.53 A's placement and lifecycle (the meter now runs in the Devices
  drawer, H.1);
- v2.54 A/B's placement, the "HStack" line and the profile tab row (now
  the device chips). "Plain shapes only: no product art" and each
  control's own Button with its accessibility label are kept;
- v2.55 C/D's test strip placement and v2.55 E's off triggers (H.4 adds to
  them; v2.55's meaning is kept);
- v2.56 E's cmux note before the first check (its new words are in I)
  and v2.56 F (the cmux workspace list is refreshed on each opening of
  Where Input Goes);
- v2.58 E (Tauri reads Settings at start and on every change, H.3; the
  read-back rows are split between Where Input Goes and Plugins, G);
- v2.60 E (the Profiles folder header moves into Plugins → Profiles);
- v2.61 F (the pad-profile line sits under the picture);
- v2.62 D and v2.63 E (their rows move into Devices; their order is kept);
- v2.64 A's placement (the controller chip's gauge moves to the status
  line and the device chip; `batteryGauge` itself is kept);
- v2.65 E (kept inside the Voice drawer) and v2.66 E (kept inside the
  Devices drawer);
- v2.67 G (the harness rows move into Where Input Goes → Harness);
- v2.71 E (the folder rows move into Where Input Goes → Claude Code Hooks).

**v2.42 C (the font stack) is kept.**

**A. The window** (both apps; ADR 0019 Decision 1).

Top to bottom:

1. **Status header.**
   - The status dot (10px), the pinned `statusLabel` word (`role=status`,
     `aria-live=polite` on Tauri; an accessibility label on macOS), and
     one line from `statusLine` (J). The line is the controller chip's
     name, then " · " and the battery words while the slot's controller
     is connected and reports any, then " → " and the mode chip's label.
     The tooltip (Tauri `title`, macOS `.help`) is the controller chip's
     help, so the pinned-away note and the pairing pointer stay reachable.
     The mode chip's help is the tooltip of the target part.
   - The dot is the status's colour; while an approval request waits it
     is `pending`: the working colour with a 2px ring in `text` around it
     (a cue that is not colour alone). No controller is `none`, drawn as a
     hollow ring in dot-idle.
   - **Device chips** from `deviceChips` (J): one per shown profile (the
     list the editor showed as tabs: Tauri `shownProfiles`, macOS
     `shownMappingProfiles` plus the registered profile in the slot), in
     that order. They are a `radiogroup` (Tauri `role=radiogroup` with
     `role=radio`, `aria-checked`, roving tabindex and arrow keys; macOS a
     row of buttons with `.isSelected` and the chip's `name` as the
     accessibility label). A chip picks only the picture the editor shows;
     it never changes the Controller slot. The chip's dot is `live`
     (ready colour), `idle` (dot-idle, filled) or `off` (a hollow ring in
     control-border). Only the in-use controller's chip shows a battery:
     the whole battery gauge (fill, tint, bolt, "Wired", help) as v2.64
     draws it, 22×10.
   - Tauri computes `connected` from `UiControllerChoice.profile` (H.3):
     a profile is connected when a connected choice names it. macOS
     computes it from `ControllerService`'s connected controllers'
     resolved profiles. `unavailable` is Linux's "can't be used here"
     state for the keys profiles (`linuxKeys` / `linuxMediaKeys`), always
     false on macOS and Windows.
2. **Session strip.** The `headerChips` entries other than `mode` and
   `controller`, in their pinned order and with their pinned ids: project,
   focus, model, effort, permission, cost. `headerChips` is unchanged.
   Hidden when it has no entries. The **project chip** opens the folder
   picker in one click (Tauri `tauri.dialog.open({directory: true})`,
   macOS the existing `NSOpenPanel` of `ProjectPickerButton`). With no
   project it is always shown, amber, reading "Choose Project Folder…" (in
   both modes, as macOS's toolbar button is today).
3. **Banners**, full width, in the warning style (warn background, warn
   border, warn text); a destructive request has a listening-red border.
   The permission banner keeps its ids (`#permission`,
   `#permission-icon`, `#permission-text`, `#permission-legend`,
   `#permission-deny`, `#permission-allow`), roles (`role=alertdialog`,
   `aria-labelledby="permission-text"`) and pinned text. macOS's
   `RemoteAXWarningBanner` takes the same style and gains an "Open Where
   Input Goes" button. While a drawer is open the permission banner moves
   into it (F.4).
4. **Two columns** in a centred area at most 1180 wide that scrolls:
   the **picture column** (C) at `flex: 0 1 582px`, at least 300 wide, and
   the **aside** at `flex: 1 1 300px`, at most 380 wide, with a 28 gap. The
   aside holds, in order: the Selected button card (C), Quick switches
   (D), the Last reply card (pinned ids and text; the Tauri
   `#project-bar` or macOS `NoProjectCard` takes its place when there is
   no project, as today) and the activity feed card (pinned
   `activityRows`). Below 958 wide (macOS points; Tauri CSS px) the aside
   stacks under the picture column in the same order.
5. **Prompt bar**, full width and always visible: Tauri `#notice`,
   `#voice-banner`, `#mic`, `#prompt`, `#interrupt`, `#new-session` and
   `#send`, ids kept. macOS: the transcript banner, the mic, the one-to-
   three-line field, Interrupt and New Session (moved from the toolbar)
   and Send. The keyboard hints card is gone; its chords are in the
   field's placeholder ("Type or dictate — ⌘↩ sends") and the mic's help
   ("⌘D dictates, ⇧⌘D talks"), and in the menus.
6. **Footer nav**: a visible label "Settings", then the five entries of
   `SETTINGS_SECTIONS` / `ViewLogic.settingsSections` (J) in order:
   Devices, Voice, Where Input Goes, Feedback, Plugins. Tauri
   `nav#more-settings` with `aria-label="Settings"`; macOS an `HStack` of
   plain buttons with the label. The open section's entry is marked
   (`aria-current="page"`, macOS `.isSelected`).
7. **Toast**: Tauri's `#notice` is drawn as a bottom-centre toast and keeps
   its 2.5 s timer. macOS gets no new toast.

**Sizes.**

- Tauri: default 1100×680 (it fits a 1366×768 screen with a taskbar and a
  title bar), minimum 560×420. One window; the CSP and capabilities don't
  change.
- macOS: `WindowGroup("PowerUp", id: "main")` (not a `Window` scene, which
  quits the app when closed), default 1180×760, minimum 980×640,
  `.windowStyle(.hiddenTitleBar)` with `Theme.window` under
  `.ignoresSafeArea()`. The toolbar and the sidebar are removed. The header
  leaves 78pt on the left for the traffic lights.

**B. Tokens.** System fonts only: Tauri the v2.42 C stack at 14px, mono
`ui-monospace, "Cascadia Mono", Menlo, monospace` at 12px; macOS
`.system(...)`. No network font. Tauri CSS `--pu-<name>`; Swift `Theme`
members. The first commit in each app aliases the old names to the new
values (CSS variables; `Theme` members; `SettingsPalette` forwards to
`Theme` and is then deleted). `Theme.markdown` (pinned by
`reply-markdown.json`) and `Theme.symbol(for:)` are kept.

| Token | Value | Swift `Theme` | Use |
|---|---|---|---|
| window | `#111316` | `window` | window, header, footer, prompt bar, inputs |
| drawer | `#16181D` | `drawer` | drawer panel |
| card | `#1B1E23` | `card` | cards, rows, wells |
| divider | `#23262C` | `divider` | header and footer rules (decorative) |
| device-body | `#23272E` | `deviceBody` | picture body |
| hover | `#262A31` | `hover` | hover; key with no action |
| card-border | `#2C3037` | `cardBorder` | card borders, separators (decorative), meter track |
| key-mapped | `#2E333B` | `keyMapped` | key with an action; glyph chip |
| control-border | `#6B717A` | `controlBorder` | inputs, selects, secondary buttons, toggle-off track, body stroke, off dot |
| key-border | `#7A808A` | `keyBorder` | key border, battery outline, radio ring |
| dot-idle | `#80868B` | `dotIdle` | idle dot, no-controller dot |
| text | `#F2F2F2` | `text` | primary text |
| text-strong | `#FFFFFF` | `textStrong` | knob, text on accent |
| text-pill | `#E6E8EB` | `textPill` | starter pills, list action text |
| text-muted | `#C4C8CE` | `textMuted` | footer nav, idle chip text, mono |
| text-2 | `#A3A8B0` | `textSecondary` | hints, labels, captions |
| accent | `#2F6FEB` | `accent` | primary button, toggle on, selected or held key, radio, slider |
| accent-text | `#7FA6FF` | `accentText` | links, Reset, lit key border, focus ring |
| accent-wash | `#1E2A44` | `accentWash` | selected pill, chip or card |
| warn bg / border / text | `#2A2113` / `#9A7428` / `#F7C978` | `warnBackground` / `warnBorder` / `warnText` | warnings, banners, empty prompt |
| positive | `#7FE0A8` | `positiveText` | In use, Allowed, Reachable |
| ready | `#34C778` | `statusReady` | idle status, battery ≥ 25%, meter |
| listening | `#F06A6A` | `statusListening` (`danger` aliases it) | listening, low battery, destructive |
| working | `#F0A35E` | `statusWorking` | thinking, approval pending, test-mode owner |
| speaking | `#9B83F0` | `statusSpeaking` | speaking |
| scrim | `rgba(0,0,0,.55)` | `scrim` | drawer scrim |

Radii 18 / 16 / 15 / 14 / 13 / 12 / 10 / 8 / 6 / 3 (chip / pill / starter
/ card / toggle / group / banner / control / glyph / gauge). Type: 22/600
drawer title, 20/600 control name, 14 body, 13 controls, 12 captions,
12/600 uppercase +0.04em group titles. Buttons are 36 high (small 32),
the action select 42. Disabled is 0.45 opacity.

**Contrast** (WCAG 2.x relative luminance; computed, not eyeballed). Every
text colour is at least 4.5:1 on every surface it sits on: text-2 is
7.78 / 7.43 / 6.99 / 6.27 on window / drawer / card / device-body, and
6.03 on hover; accent-text 7.80 / 7.44 / 7.00 / 6.28; warn text 10.25 on
warn bg; white on accent 4.57; text on accent-wash 12.76; text on
key-mapped 11.35; the status colours at least 4.92 on device-body. Every
non-text indicator is at least 3:1 against what it sits on:

| Indicator | On window / drawer / card / body |
|---|---|
| control-border `#6B717A` (was `#3A3F47`: 1.76 / 1.68 / 1.58 / 1.41) | 3.78 / 3.61 / 3.40 / 3.05 |
| key-border `#7A808A` (was `#4A505A`: 1.85 on body) | 4.68 / 4.47 / 4.20 / 3.77 |
| dot-idle `#80868B` | 5.05 / 4.82 / 4.54 / 4.07 |
| accent `#2F6FEB` (toggle on, radio, selected key fill) | 4.07 / 3.89 / 3.66 / 3.28 |
| warn border `#9A7428` (was `#6B4E16`: 2.17 on card) | 4.34 / 4.15 / 3.90 / 3.50; 3.70 on warn bg |
| focus ring accent-text `#7FA6FF` | 7.80 / 7.44 / 7.00 / 6.28 |

- **Hover:** control-border on the hover fill is 2.93:1, below 3:1, so a
  secondary button, input or select on hover draws its border in
  key-border (3.62:1 on hover) instead. A key with no action already
  sits on hover with a key-border border; a mapped key's key-border is
  3.20:1 on key-mapped.

- **Focus ring:** 2px accent-text with a 2px offset (Tauri
  `outline: 2px solid var(--pu-accent-text); outline-offset: 2px`;
  macOS an overlay stroke inset by −2pt), so the gap shows the surface
  behind the control and the ring never sits on an accent fill (it was
  1.92:1 there).
- **Keys:** the key-mapped fill is not the cue (1.18:1 on the body); the
  key's border is (3.77:1). A key with no action has a **dashed** border
  (Tauri `stroke-dasharray: 4 3`; macOS `StrokeStyle(dash: [4, 3])`) and
  text-2 label text, so "has an action" never depends on colour.
- **Dots:** the off dot is a hollow ring, the idle dot filled, and every
  chip's accessible name says its state in words (`deviceChips` `name`).

**Key states** (the picture, both apps; **the "Has an action" and "No
action" rows are superseded by v2.73 C**: the hit shape keeps the art's
keyFill and keyStroke, and no action is the dashed full-strength
keyStroke with a text-2 label):

| State | Fill | Border | Label |
|---|---|---|---|
| Selected | accent | accent-text, 1 | text-strong |
| Held (test mode) | accent at 45% | accent-text, 2.5 | text-strong |
| Hold owner (test mode) | as its other state | working, 3 | as its other state |
| Has an action | key-mapped | key-border, 1 | text |
| No action | hover | key-border, 1, dashed | text-2 |

The transition is 150 ms, none under reduced motion.

**C. The picture column and the Selected button card.**

1. **One notice** above the picture, the first that applies to the shown
   profile: `profileOff` (J) with its **Turn On** button when it has one
   (Tauri `updateSettings` with the returned `setting` set to true; macOS
   the config toggle); otherwise the pinned-away note; otherwise the
   pairing hint (`showsPairing` / `pairingHint`, the macOS sidebar's
   pairing steps). macOS also shows, for the keys profiles, the existing
   Input Monitoring or Accessibility state line with its button when the
   permission is missing (they are otherwise only in Devices).
2. (**Superseded by v2.73 C** where it says the core data is unchanged and
   that the body's stroke takes the light bar's colour: the light-bar
   strips take it, under this same condition, and the line colour
   otherwise; the body keeps its own art.)
   **The picture**, drawn from the core `picture` data (unchanged), aspect
   fit up to 582×390 (macOS keeps `pictureHeight`; **the Tauri height is
   superseded by v2.73 C.7**); the body in
   device-body with a control-border stroke. The stroke takes the status
   colour only when the shown profile is the slot's DualSense, `lightEnabled`
   is on, and (macOS) `ControllerService.lightBarWorksOnThisMac`; the
   colour is the light bar's own (`Theme.color(for:)` on macOS; on Tauri
   the status token the light bar mirrors), never a colour the pad isn't
   showing. Tauri sets `#picture-col[data-live]` and CSS colours the
   stroke with no redraw. A profile with no picture shows list mode.
3. **The hint line**: `pictureHint` (J) — `PICTURE_HINT`, or the pinned
   `TEST_MODE_BANNER` in test mode — with **Show as list / Show picture**
   beside it (`data-key="mapping-mode"`, the pinned `mappingEditor`).
4. **List mode** shows every control of the shown profile as a grid of
   rows (glyph chip and `actionName`); a row selects the control. It
   replaces macOS's `AllButtonsSheet` and the sidebar's `ControlsCard`.
   On macOS the selected row has an accent-text 1pt outline on the accent
   wash; in test mode a held row is tinted with a 2pt accent-text outline, and the
   hold owner's row has the B hold-owner border (status-working, 3pt) and
   a "Would record" label (v2.55), so a profile with no picture still
   shows who owns the recording.
5. **The pad-profile line and Profile menu** (`padProfileLine` /
   `padProfileRows`, v2.61 F), with the "In use" label and the menu's
   help, shown only when the slot gamepad's profile is the one on screen.
6. **The Selected button card** (aside, first):
   - "Selected button" and the control's name (20/600);
   - "What it does": the grouped action select (the 19 pinned kinds and
     their labels, `ACTION_GROUPS` / the macOS menu), 42 high;
   - for Send Prompt: the prompt box (`prompt:<id>`), the
     `PROMPT_STARTERS` as pills, and **Send now** (`send:<id>`) with the
     pinned `promptEditor` warning and help, disabled in test mode with
     `TEST_MODE_SEND_HELP`;
   - the `actionHelp` line (J) for the control's action in the current
     control mode;
   - the test row: "Test buttons" (`data-key="test-mode"`) and the ids
     `#test-strip`, `#test-caption`, `#test-line` (pinned `testPressLine`);
   - **Reset to Defaults** as a text button in accent-text, and the caption
     "Edits apply immediately and save automatically." (Tauri; macOS has
     none today and adds none).
   - With no control selected: "Click a button on the picture, or pick
     one from the list." in text-2, and the test row.

**D. Quick switches** (aside, second): "Speak Claude's replies"
(`ttsEnabled`), "Light bar" (`lightEnabled`; on macOS disabled with its
existing reason when the light bar can't work) and "Haptic feedback"
(`hapticsEnabled`); then "Presses go to" over the mode chip's label and a
›, which opens Where Input Goes. These are the same settings as in the
Voice and Feedback drawers: both copies write the same key, and each
render root finds its own copy (F.3).

**E. Drawers: look.** A scrim (`scrim`) over the whole window and a panel
on the right, `min(640px, 100%)` wide, in `drawer`, full height, with a
head (the section title at 22/600, its intro in text-2, and **Done** at
the top right) and a body that scrolls. Groups have uppercase titles and
rows in a card. It slides in from the right over 160 ms, with no motion
under reduced motion (Tauri `prefers-reduced-motion`; macOS
`accessibilityReduceMotion`). The footer stays under the scrim.

**F. Drawers: behaviour.**

1. **Open** from a footer entry, from ⌘, (macOS) or Ctrl+, (Tauri), from
   Quick switches' "Presses go to", from the Accessibility banner's button
   and from the pointers the app draws ("Local Listener ›"). ⌘, and Ctrl+,
   open the last section used, Devices the first time. Opening moves focus
   into the drawer: Tauri focuses `#drawer-title` (an `h2` with
   `tabindex="-1"`); macOS puts VoiceOver focus on the title
   (`@AccessibilityFocusState`) and keyboard focus on **Done**
   (`@FocusState`, set on the next turn of the main queue, once the
   panel's buttons are in the tree), since a title is not a key-view stop
   and the prompt field under the scrim is disabled. Opening the section
   already open, or ⌘, / Ctrl+, while a drawer is open, moves focus the
   same way and changes nothing else (no toggle; macOS bumps
   `drawerFocusRequest`, F.7). Opening sets test mode off (H.4).
2. **Close** with Done, a click on the scrim, or Escape (F.5). Focus goes
   back to the control that opened it (Tauri: the opener element if it is
   still in the document, else the element with the opener's `data-key`,
   else `#prompt`; macOS: the footer entry).
3. **Tauri render roots.** The editor (the picture column and the aside's
   Selected button card and Quick switches) and the drawer body are two
   render roots, `#editor-root` and `#drawer-body`. Each is redrawn on its
   own, and each has its own no-redraw rule: a root is not redrawn while a
   focused element inside it is a text or number `input`, a
   `textarea[data-key]` or a `select`. A skipped root redraws on the next
   `focusout` from it. Each root's focus restore looks up `[data-key]`
   inside that root only. `markTestPresses` works inside `#editor-root`
   only. The same `data-key` may appear once per root.
4. **Approval while a drawer is open.** The drawer is a modal dialog
   (Tauri `role=dialog`, `aria-modal="true"`, `aria-labelledby=
   "drawer-title"`, and everything outside it `inert`; macOS the panel has
   `.accessibilityAddTraits(.isModal)` and the content behind it is
   `.accessibilityHidden(true)` and `.disabled(true)`). So an approval
   request is shown **inside the drawer head**, under the title row:
   - Tauri moves the `#permission` node into `#drawer-head` while a drawer
     is open (ids, roles and text unchanged) and back to its place when
     the drawer closes. The focus trap covers the drawer, the banner
     included. When a request arrives while a drawer is open, focus is not
     moved; the banner's `role=alertdialog` announces it.
   - macOS draws the same `PermissionBanner` at the top of the drawer
     panel and hides the main window's copy while a drawer is open.
   - Allow and Deny work with the mouse and with ✕/○ as before. The banner
     never overlays the drawer.
5. **Escape.**
   - Tauri: `isCloseKey(event)` (J) on `keydown` at the document: Escape
     with no modifier, not while `event.isComposing` or `keyCode === 229`
     (an IME is composing). It closes the drawer and calls
     `preventDefault`. A focused `select` gets Escape first (its popup
     closes and the event doesn't reach the document).
   - macOS: a new `KeyboardCommand.closeSettings` for `"\u{1b}"` with no
     modifiers. The local monitor consumes it only when
     `AppState.shouldConsume(.closeSettings, drawerShown:,
     eventInMainWindow:, hasMarkedText:, sheetAttached:)` (a pure,
     `nonisolated static` seam) is true: a drawer shows, `event.window` is
     the main window, the first responder has no marked text
     (`NSTextInputClient.hasMarkedText()`), and no sheet or panel is
     attached. Otherwise the event passes on (an input method cancels its
     composition; an open panel cancels). `.keyboardShortcut(.cancelAction)`
     is not used (key-equivalent routing traps on macOS 26).
6. **macOS Settings without a Settings scene.** Every way into a drawer
   goes through `openSettings(_:reopeningWindow:)` (F.7), which ends by
   showing the main window: a registered one is brought to the front
   (`NSApp.activate(ignoringOtherApps: true)`, deminiaturized if needed,
   `makeKeyAndOrderFront`); with none, and `reopeningWindow` true (the
   default), it calls `reopenMainWindow()`. So the ⌘, chord
   (`KeyboardCommand.openSettings` → `openSettings(nil)`) reopens a
   closed window; the other callers (the footer entries, Quick switches'
   "Presses go to", the banners' and pointers' buttons) sit in the open
   window and pass the default too. Only the Settings… menu item passes
   `reopeningWindow: false`, because it opens the window itself; so the
   menu item and the reopen closure can't call each other in a loop.
   - `CommandGroup(replacing: .appSettings) { SettingsMenuItem()
     .environmentObject(appState) }`: a small `View` with
     `@Environment(\.openWindow)` and `@EnvironmentObject var appState`.
     A view inside `.commands` does not inherit the scene's environment
     objects, so `PowerUpApp` injects AppState with `.environmentObject`
     there. Its "Settings…" button (⌘, display only, v2.6 C) notes
     whether `appState.mainWindow` is nil, calls
     `appState.openSettings(nil, reopeningWindow: false)`, and then, when
     the window was closed, `openWindow(id: "main")`. It never calls
     `reopenMainWindow()`.
   - `reopenMainWindow` is a closure AppState holds (a `lazy var`; tests
     inject their own, and `AppStateTestEnvironment.makeAppState` injects
     a no-op). Its default, `openMainWindowDirectly()`, calls
     `AppState.mainWindowOpener`: the main window's `openWindow(id:
     "main")`, which `MainWindowHooks` captures when the window appears,
     so no AppKit menu routing runs. Before any window captured one (a
     launch that never showed the window), it performs the app menu's
     "Settings…" item, found by its `,` key equivalent, through
     `NSApp.sendAction`, which runs `SettingsMenuItem`'s button and so
     `openWindow(id: "main")`. On that path the menu item's
     `openSettings(nil, reopeningWindow: false)` finds the drawer the
     caller already opened and only moves focus (F.1).
   - `AppState.mainWindow` is a `private(set) weak var` that the main
     window registers (`registerMainWindow(_:)`, from `MainWindowHooks`'s
     window accessor; nil in a test). Registering disallows AppKit
     tabbing (`NSWindow.allowsAutomaticWindowTabbing = false`,
     `tabbingMode = .disallowed`: the drawer state is app-wide, so a
     second tabbed window would draw the same drawer untracked) and
     observes the window: `NSWindow.willCloseNotification` clears
     `mainWindow`, closes the drawer and turns test mode off;
     `didResignKeyNotification` calls `windowResignedKey()` (H.4).
   - `showWindow()` (the pad's Show Window action) brings a registered
     window to the front; with none it calls `reopenMainWindow()` and
     then `closeSettings()`, since the menu-item fallback opens the drawer
     on the way: Show Window shows only the window.
   - `openSettingsWindow()` is removed, and so is the Settings scene.
7. **AppState** (macOS): `enum SettingsSection: String, CaseIterable {
   devices, voice, input, feedback, plugins }` (raw values are
   `ViewLogic.settingsSections` ids, pinned by a test);
   `@Published private(set) var shownSection: SettingsSection?`;
   `private(set) var lastSection: SettingsSection`;
   `@Published private(set) var drawerFocusRequest: Int`;
   `openSettings(_ section: SettingsSection?, reopeningWindow: Bool =
   true)` (`setButtonsTestMode(false)`; with a drawer shown and `section`
   nil or the shown one, it bumps `drawerFocusRequest`, which the panel
   observes to move focus in, F.1, and changes nothing else; otherwise
   it sets `shownSection` and `lastSection` to `section`, nil meaning
   `lastSection`; then it brings the main window to the front, or with
   none and `reopeningWindow` true calls `reopenMainWindow()`, F.6);
   `closeSettings()` (nothing when no drawer shows);
   `windowResignedKey()` (test mode off). The drawer overlay is its own
   subview observing AppState, so `MainView` does not re-render on a
   section change (v1.3 C). A `ButtonsEditorState` (`@MainActor`
   `ObservableObject`: `pickedProfileID`, `selectedControlID`,
   `showsList`) is a `@StateObject` of `MainView`, shared by the device
   chips, the picture column and the Selected button card.

**G. What each drawer holds.** Every control below exists today; none is
dropped. "T" is Tauri (`settings.js`), "M" macOS (`SettingsView.swift`).
Groups are listed in order; rows keep their order within a group. Group
titles are Title Case in code and drawn uppercase by style.

*Devices* (intro: `SETTINGS_SECTIONS`)

| Group | Rows (T) | Rows (M) |
|---|---|---|
| Controller | Controller select; controller note; controller problem; Pair a Controller: Open Bluetooth Settings, pairing line, the "Open your desktop's Bluetooth settings, or run bluetoothctl." fallback, Bluetooth problem; the pairing steps for the shown profile | Controller picker and its note; the pairing steps (from the sidebar); Open Bluetooth Settings |
| Microphone and Speaker | Input select; the input level meter; Output select with Play Test Sound; output note; speaker problem; the Input/Output note | Input picker; the meter; Check Microphone; Open Privacy Settings; Output picker with Play Test Sound |
| Registered Devices | `REGISTERED_DEVICES_NOTE`; `NO_REGISTERED_DEVICE`; each device with Remove | the same rows with "May start the microphone" |
| Pedals and Macro Keys (**renamed by v2.75**: Macro Pad) | Use F13–F24 keys toggle; the Linux note; the taken-keys note; the help note (I) | Use F13–F20 keys toggle; Input Monitoring state; Allow Input Monitoring…; Check Again; the help (I) |
| Media Keys (**renamed by v2.75**: Media Remote) | Use media keys toggle; the Linux note; the taken-keys note; the help note (I) | Use the media keys toggle; Grant Access; the help (I) |
| Keyboard Shortcuts (**added by v2.74 E.5**; **renamed by v2.75**: Keyboard) | the Keyboard Shortcuts switch and its line; Show Shortcuts | the same rows |

*Voice*

| Group | Rows (T) | Rows (M) |
|---|---|---|
| Reading Replies Aloud | Speak Claude's replies; Summarize long replies and its note; Voice; Speaking rate; Longest spoken reply; Test Voice | Speak Claude's replies; Voice; Summarize long replies; Speaking rate; Longest spoken reply; Test Voice; Voice Quality: Open Voice Settings |
| Listening | Language you speak; the whisper note; the models list with Download and progress | Language you speak; On-device recognition; Request Permissions |

*Where Input Goes*

| Group | Shown | Rows (T) | Rows (M) |
|---|---|---|---|
| Control Mode | always | two radio cards, Built-in and Remote (`CONTROL_MODE_CARDS`, `data-key="controlMode"`), and under them the existing Remote Control note | the Remote tab's intro; the same cards and the existing mode descriptions |
| (Linux) | Remote | `linuxSection`: the message, Use cmux, the cmux line, Type through a virtual keyboard (uinput) with the consent text | — |
| Send To | Remote | Target kind; the kind's note; Window or program name and its help (app); Workspace and Check cmux again (cmux); Press Enter after sending text and its help | Target Kind; Press Enter after sending text; Test connection; Workspace; Surface; cmux socket password (`SecureField`) and its note; App, Refresh and Quick pick |
| Accessibility | Remote, M only | — | the trust state; Grant Access; Switch to cmux |
| Claude Code Hooks | Remote | the listener state line with "Local Listener ›"; the v2.71 folder rows (folder, Choose…, typed path with Use This Folder, Use Default, folder problem, the `CLAUDE_CONFIG_DIR` hint with Use It, the old place with Remove From Old Folder); the hooks line; Install Claude Code Hooks; Remove Hooks; error; notice; note; "Each hook runs:"; on a Mac build `READ_BACK_UNSUPPORTED` only | the listener state with "Local Listener ›"; the v2.71 folder rows (Choose…, Use Default, the hint with Use It, Remove From Old Folder); the hook state line; Install Claude Code Hooks; Uninstall Hooks |
| Harness | Built-in | Harness; Agent; Custom command; `ACP_HARNESS_NOTE` | Harness; Agent; custom command |
| Project | Built-in | the path box, Choose…, Use This Folder; the recent projects with Switch | Choose…; the recent projects with Switch |
| Starting Settings | Built-in | Model; Effort and the Ultra help; Model Cycle; Permission mode; Claude binary override | Model; Effort; Model Cycle; Permission Mode cards; Claude Binary with "Auto-detected" |
| Session | Built-in | New Session | Session ID; New Session |

*Feedback*

| Group | Rows (T) | Rows (M) |
|---|---|---|
| Light Bar Now | a card with the light bar's colour and "Light bar now: <statusLabel>", shown only under C.2's light-bar condition | the same |
| Controller Feedback | Haptic feedback; Light bar; the slot note | Haptic feedback; Light bar (disabled with its reason) |

*Plugins*

| Group | Rows (T) | Rows (M) |
|---|---|---|
| (intro) | the existing intro note | the same |
| Harnesses, Profiles | `pluginGroups` unchanged (pinned titles "Profiles" and "Harnesses"); Profiles keeps the folder header (path, Show Folder, Rescan, problem) | the same, with "On" and "May start the microphone" |
| Local Listener | the listener dot and line; Port and its help; Token with Copy and the token note; on a Mac build `READ_BACK_UNSUPPORTED` | listener running/stopped; listener error; Port; Token with Copy; Copy curl Test |

*The main window* holds what was Buttons: the device chips (the profile
tabs), the picture, Show as list, the action select, the prompt editor
and Send now, the test row, Reset to Defaults, the pad-profile line and
menu with "In use", and the caption.

There is no General section: its rows are in Where Input Goes. The
canvas's "Agents" and "Devices and scripts" Plugins groups are not built
(the first is Harnesses; the second has no data and would repeat
Registered Devices).

**H. Lifecycles.**

1. **The input meter** runs only while the Devices drawer is open and the
   window is visible (Tauri: the `meterInput` lease is renewed while
   `#drawer[data-section="devices"]` is open and the page is visible;
   macOS: the meter view's appear, disappear and occlusion hooks, now in
   the drawer).
2. **The remote status** is refreshed each time Where Input Goes opens
   (Tauri `refreshRemote`; macOS `remote.refreshStatus()`), not on each
   render.
3. **Tauri Settings data.** The editor and the device chips need Settings
   at all times, so `refreshSettings()` runs at start and on every
   `settingsChanged`, drawer open or not. It is coalesced: one `settings`
   call in flight and at most one trailing. The runtime keeps the build
   cheap:
   - The **microphone list is cached** (`Runtime::inputs`): listed by the
     first `settings()` build and again on each **new** meter lease (not a
     renewal), the place `ask_for_outputs` already runs (v2.66 D). The
     first build tries once, worked or not, so a listing that keeps
     failing is not retried per build; only a new lease tries again. A
     listing that differs from what the builds serve (empty before any
     listing worked) sends `SettingsChanged`; a failed listing keeps the
     cache. So Linux's two `pactl` runs and Windows's
     device enumeration happen once per Devices drawer opening, not per
     build.
   - The speakers stay as v2.66 D lists them, off the lock.
   - **Amends v2.58 E:** the hooks state is still read on every build (a
     small local file read, no process), now on every `SettingsChanged`.
   - **IPC (additive):** `UiControllerChoice.profile: Option<String>`
     (`profile`): the profile a connected controller uses now (a gamepad's
     applied profile, a registered device's own), `null` for an away pin.
4. **Test mode** keeps v2.55's meaning (presses are reported and nothing
   is sent; a click on the picture still selects). It turns off when: a
   drawer opens; the window loses focus (Tauri the window's `tauri://blur`
   event, then re-checked after 150 ms with `document.hasFocus()` so a
   `select` popup or a GTK dialog of PowerUp's own doesn't end it; macOS
   `NSWindow.didResignKeyNotification` → `windowResignedKey()`); the
   window is hidden, minimised or occluded, or the page goes hidden; and
   the Tauri runtime gets `set_window_shown(false)` (all as v2.55 E).

**I. Place names.** A place is written "Settings → <drawer> [→ <group>]".

| Old | New | Where |
|---|---|---|
| "…in Settings → Remote." (cmux CLI, workspace, Pick cmux, Accessibility, batch file) | "…in Settings → Where Input Goes." | `powerup-app/src/remote.rs` (6), `RemoteControlService.swift` (4), `MainView.swift:116` (M) |
| "copy it from Settings → Remote → Read-back." | "copy it from Settings → Plugins → Local Listener." | `protocol/message.rs`, `listener/a-hello-with-a-wrong-token-closes-4001.json`, `listener/a-plugin-token-…json`, `protocol/server-message.json` |
| "pick a different port in Settings → Remote." | "pick a different port in Settings → Plugins → Local Listener." | `protocol/listener.rs`, `powerup-core-ffi/src/listener.rs` (2), `listener/a-failed-bind-…json` (6), `powerup-app/tests/readback.rs`, `CoreBridgeObjectTests`, `CoreProtocolBridgeTests`, `view.test.js` |
| "reinstall the hooks from Settings → Remote." | "reinstall the hooks from Settings → Where Input Goes." | `protocol/listener.rs`, `listener/a-start-refuses-…json` |
| "Turn on the listener in Settings → Remote before starting a plugin." | "Turn on the listener in Settings → Plugins → Local Listener before starting a plugin." | `PluginLauncher.swift` |
| "check Settings → General → Harness." | "check Settings → Where Input Goes → Harness." | `harness/acp/adapter.rs`, `harness/acp-adapter.json` (2) |
| "…pick another harness in Settings → General." | "…pick another harness in Settings → Where Input Goes." | `session/mod.rs`, `session/tests.rs` |
| "…put the same password in PowerUp’s Remote settings." | "…put the same password in PowerUp, under Settings → Where Input Goes." | `text_safety.rs`, `text-safety/failure-message.json` (7) |
| "No controller connected — see the pairing steps in the sidebar" | "No controller connected — pair one in Settings → Devices" | `controllerChip` / `controllerChipHelp`, `view/controller-chip.json` |
| "Edit in Settings → Buttons", "Open Settings → Buttons to assign them." | removed with the sidebar's Controls card and the empty-mapping card; the picture hint (`pictureHint` / `PICTURE_HINT`, "Click a button to change what it does.") replaces them | `ComponentViews.swift:690`, `MainView.swift:515` (M) |
| "…in Buttons → Keys" / "…in Buttons → Media Keys" / "…Settings → Buttons → Media Keys…" | "…by picking Keys / Media Keys at the top of the window" (**renamed by v2.75**: "…by picking Macro Pad / Media Remote at the top of the window") | `settings.js:240/245` (T), `SettingsView.swift:686/736` (M) |
| "Off — turn on in Settings → Devices" in `MappingView.swift:81` | removed: C.1's `profileOff` notice with its Turn On button replaces the caption | (M) |
| "PowerUp checks for cmux when this tab opens." (v2.56 E, before the first cmux check) | "PowerUp checks for cmux each time Where Input Goes opens." | `powerup-app/src/remote.rs` (`remote_targets`, and its test) |

Unchanged: "Settings → Devices", "Settings → Voice", every "System
Settings" string, cmux's own "Settings → Automation", and the generated
hook script's comment (`hooks.rs`), whose bytes the `hooks/` fixtures pin
(changing it would mark every installed hook out of date). Fixture
descriptions and reasons that named the old places say "the button
editor" or the new place. The user guides (`docs/*.md`, README.md with
README.zh-CN.md and README.ja.md, `AGENTS.md`'s file table) follow in the
docs change of the same stack.

**J. View tables and rules** (`Tests/Fixtures/view/`, played by
`ViewFixtureTests` and `view-fixtures.test.js`):

- `status-line.json`: `statusLine` / `ViewLogic.statusLine(status:
  controllerName:isConnected:isDualSense:pinnedAwayNote:battery:target:
  permissionPending:)` → `{line, dot, help}`. `battery` is
  `{level, charging, wired}` or null; the words come from `batteryGauge`:
  "80%", "42%, charging", "Wired", nothing for "--%". `dot`: idle →
  `ready`, listening → `listening`, thinking → `working`, speaking →
  `speaking`, anything else → `none`, and `pending` over all of them while
  an approval waits.
- `device-chips.json`: `deviceChips({profiles, picked, battery})` /
  `ViewLogic.deviceChips(_:picked:battery:)` →
  `[{id, label, selected, dot, status, battery, name}]`. `label` is the
  profile's tab name (`PROFILE_TABS` / `ViewLogic.profileTabs`, else its
  display name; **renamed by v2.75**: `keyboard` is "Macro Pad" and
  `media-keys` "Media Remote"); `selected` follows `shownProfile` (the pick, else the
  in-use one, else the DualSense, else the first). Gamepads and
  registered devices: in use → `live` "In use"; connected → `idle`
  "Connected, not in use"; else `off` "Not connected". The keys profiles
  (they work beside the slot): unavailable → `off` "Unavailable here";
  off → `off` "Off"; else `live` "On" (**amended by v2.74 E.1**: the
  Shortcuts chip reads `off` "Not set up" after Off while none of its
  shortcuts has an action). `battery` is the whole
  `batteryGauge` output on the in-use non-keys chip, else null. `name` is
  "<label>, <status>[, battery <words> | , wired]".
- `profile-off.json`: `profileOff({profileId, off, unavailable})` →
  `{text, setting, button}` or null. Keyboard off: "The pedal and macro
  keys are off, so these keys do nothing yet." with `keyboardKeysEnabled`
  and "Turn On"; media keys off: "Media keys are off, so these keys work
  as usual." with `mediaKeysEnabled` and "Turn On"; unavailable: the
  Linux note's text with no setting or button; anything else null.
- `action-help.json`: `actionHelp({kind, controlMode})` /
  `ViewLogic.actionHelp(kind:controlMode:)` → a string, or null for
  `sendPrompt` and an unknown kind. Each case is written from
  `session/mod.rs`: in Built-in, Approve answers Yes (a destructive request
  arms first and needs a second press) or sends "Yes" with nothing
  waiting; Reject answers No or sends "No"; Interrupt stops the turn and
  the waiting request with it; Cycle Focus does nothing; Cycle Permission
  Mode never reaches Bypass. In Remote, Approve presses Enter, Reject and
  Interrupt press Escape, New Session types `/clear`, Cycle Model and
  Cycle Effort type `/model` and `/effort`, Cycle Permission Mode presses
  Shift+Tab, Cycle Focus steps the heard sessions, Push to Talk and Send
  Prompt Box type into the target with Enter when `remoteAutoSubmit` is
  on, Send Prompt Box with the box empty presses Enter there (the L2 → L1
  dictate, review and send flow), and Cycle Project only changes which
  heard sessions count. Both modes are pinned for all 19 kinds. The
  Built-in sentences fit any harness (no bare "Claude"). No case says
  "Takes effect right away".
- `settings-sections.json`: `settingsSections()` →
  `{sections: [{id, title, intro}], modes: [{value, title, subtitle}]}`
  (`SETTINGS_SECTIONS`, `CONTROL_MODE_CARDS`; `ViewLogic.settingsSections`,
  `ViewLogic.controlModeCards`). The mode titles are the glossary's
  "Built-in" and "Remote"; the canvas's words are the subtitles.
- `picture-hint.json`: `pictureHint({testMode})` /
  `ViewLogic.pictureHint(testMode:)`.
- Changed: `controller-chip.json` (the empty-slot help, I).
- `view.js` also exports `isCloseKey(event)` (F.5), unit-tested in
  `view.test.js`. It no longer exports `profileStatus` (the old tab
  row's word, played by no fixture): `profileOff` (C.1) and the chips'
  `status` say it now, and its `view.test.js` cases are gone. `ViewLogic` gains `profileTabs` and
  `profileTabTitle(id:displayName:)` (moved from `MappingView.tabs`) and
  `BatteryReading`, and stays Foundation-only.

**Tests.** The rules above through both runners and the unit tests in
`view.test.js` and `ViewLogicTests` (the five sections and no bare
"agent", the IME Escape, every action kind has help in both modes, the
status line reads the chip rules). App `tests/devices.rs`: the
microphones are listed once and again on a new meter lease, a failed
first listing is not retried per build and a new lease that lists them
sends `SettingsChanged`, and each controller choice names its profile
(a DualSense and an Xbox pad, one of them out of the slot); `tests/protocol.rs` pins
`profile` on a registered device and null on its away pin; `ipc.rs`
pins the field's wire name. The Tauri and macOS layouts add their own
tests (markup guards: every `$('id')` exists in `index.html` or an
allowlist, no `style=` or `innerHTML`, the dialog and radiogroup roles;
`KeyboardCommandTests` for Escape; `AppStateSettingsDrawerTests` through
`AppStateTestEnvironment` for open, last section, idempotent ⌘, (it
bumps `drawerFocusRequest`), the reopen seam (with no main window,
`openSettings(_:)` calls the injected reopen once, as ⌘, does, and
`openSettings(_:reopeningWindow: false)`, the menu item's path, never
does; the pad's Show Window reopens once and leaves no drawer, also when
the reopen opened one; the default reopen prefers the captured
`mainWindowOpener` over the menu item), test mode off on open and on
`windowResignedKey`, and `shouldConsume`). **The K.2 hand-check aid:**
macOS `DeviceFirstSnapshotTests` renders, through
`AppStateTestEnvironment` and with no window made and no app launched,
the main window offscreen (1180×760, 980×640 and a tall 1180×1400 that
shows the whole aside) and the Feedback and Plugins drawers, and writes
them as PNGs to the test's temporary sandbox (deleted at tearDown) or,
when `POWERUP_SNAPSHOT_DIR` is set, to that folder to keep for a person
to look at; it asserts only each picture's size, so the look is still
checked by eye. Ledger: HK-450.

**K. Left for the maintainer** (macOS 14 and 26 launched as a bundle;
Windows 11; one X11 and one Wayland desktop):

1. Sizes: Tauri 1100×680 and 560×420 (one column, no horizontal
   scroll), and a 1366×768 screen; macOS 1180×760 and 980×640. At 560×420
   with a banner the scrolling area stays usable. macOS at 980 wide with a
   registered device in the slot (six chips): the header falls back to the
   status line over wrapping chips, nothing truncates past use.
2. The palette and key states beside the canvas; the dashed no-action
   border and the focus ring gap are visible.
3. Native controls stay readable on the dark theme: macOS pickers;
   WebKitGTK `select` popups follow the GTK theme (check a light GTK
   theme) and Windows WebView2's.
4. The drawer: every footer entry, ⌘, and Ctrl+,; Escape, the scrim and
   Done close it; Escape mid-composition (Japanese, Chinese IME) and in an
   open panel does not; focus is trapped and returns; VoiceOver, Narrator
   and Orca announce a dialog; reduced motion removes the slide.
5. macOS (mandatory on macOS 26): close the main window, then Settings…
   and ⌘, reopen it with the drawer, and the pad's Show Window reopens it
   with no drawer; both the captured `openWindow` path and, on a launch
   that never showed the window, the menu item fired through `sendAction`.
   Type a listener port or a model cycle, press Escape (or Done, the
   scrim, another section), reopen: the value was kept.
6. An approval while a drawer is open: the banner shows in the drawer
   head, Allow and Deny work with the mouse and ✕/○.
7. The light-bar stroke with a real DualSense follows the light bar, and
   stays neutral with the light bar off or on a Mac that can't drive it.
8. Test mode ends on switching to the terminal, opening a drawer,
   minimising and hiding to the tray, but not on opening the action
   `select` (GTK, WebView2).
9. Every real function once: Send, Enter and ⌘↩, dictation; Replay and
   Stop; Interrupt and New Session; the project chip's picker; the chips
   leave the slot alone; Turn On; Send now (off in test mode); the meter
   runs only in Devices; Where Input Goes refreshes the remote status; the
   hooks and folder rows; token Copy.
10. CJK fallbacks on Windows and Linux; macOS `.hiddenTitleBar`: the
    header shares the title-bar row (the content ignores the top safe
    area), the traffic lights clear the status dot and sit level with the
    header, dragging on empty header space and full screen work; View has
    no Show Tab Bar.
11. Windows High Contrast (a contrast theme on, CSS `forced-colors:
    active`; Tauri's `@media (forced-colors: active)` block): the window
    stays usable and every state stays visible in the system colours, in
    a dark and a light contrast theme. The switches read on and off, the
    selected device chip, list row, footer entry and Control Mode card
    carry the `Highlight` outline, the selected key's stroke is
    `Highlight`, the status and chip dots and the Light Bar Now swatch
    keep their colours (`forced-color-adjust: none`) with the pending
    ring, the hand-drawn selects read as fields with their arrow, and the
    focus ring and the drawer's scrim and edge are visible.

**L. Not built.** From the canvas: Open at login, the menu bar icon, the
low battery setting, the Settings file, clicks that act as presses, "Try
it", "Demo: approval request", "Clicks act like real presses",
`PU_SUGGEST`, the canvas's help strings and its "Read replies aloud" and
"Vibration" labels (the apps' labels stay), Inter or any Google Fonts
link, and inline `style=` (the CSP's `style-src 'self'` refuses it). Each
would be its own issue.

# v2.73 addendum — Device pictures are illustrations (#299)

Issue #299; no spec step. **The change:** the device picture (v2.54 A,
drawn in the Device first window's picture column, v2.72 C) was rounded
rects and circles; it is now an original illustration of each built-in
profile's device, approved by the maintainer. The pictures are SVG files
in the repository that a generator turns into core data; both apps draw
that data and never read the SVGs. No config key, protocol message,
mapping rule or view-rule table changes; the IPC field `UiProfile.picture`
keeps its name and carries the new data. No ADR: the art is repository
content and the generator a build-time script with no new dependency (the
module stays data the UIs read, as v2.54 decided).

**It supersedes** (inline marks at each place):

- v2.54 A: the types (`PictureShape`, `PicturePart`, the integer
  fields), the const tables and their canvases, the invariant "no two
  control rects overlap", "Units are abstract integers" and "Plain shapes
  only: no product art". `built_in_picture` stays total, `None` for any
  other id, and each picture still draws exactly its profile's controls
  in the profile's order (the picture's Tab order is the list's).
- v2.54 B where it describes shapes: `CorePictureShape` and
  `CorePicturePart`, `ProfilePicture`'s `Shape` and `Part`,
  `ViewLogic.pictureHeight` (replaced by `croppedPicture`, E) and how
  `DevicePictureView` draws. Each shown control is still its own `Button`
  with `.accessibilityLabel(displayName)`, `.accessibilityValue(action)`
  and `.help`.
- v2.54 C: the body parts as `rect`/`ellipse` and a control as one
  rounded shape. The `#picture-template` root, `createElementNS` with its
  namespace, the control `<g role="button" tabindex="0" aria-label
  aria-pressed data-key="pic:<id>" data-control="<id>">`, the `<title>`
  tooltip, text only through `textContent`, no style attribute and click,
  Enter or Space selecting are kept.
- v2.72 B's key-states rows "Has an action" and "No action" (C below);
  v2.72 C.2 where it says the core data is unchanged and that the body's
  stroke takes the light bar's colour: the light-bar strips take it, under
  the same condition (C below); v2.72 C.2's Tauri size, "up to 582×390"
  (C.7 below).

**A. The art and its rules.**

1. **Original artwork.** `assets/pictures/dualsense.svg`, `xbox.svg`,
   `generic-gamepad.svg`, `keyboard.svg` and `media-keys.svg`, drawn for
   PowerUp and covered by the repository's licence (Apache-2.0;
   `assets/pictures/README.md` says so). They show the general shape of
   each kind of device and carry no logo, wordmark or trademark: the PS
   button is labelled "PS" and the Xbox guide button "Home".
2. **Structure.** `<svg viewBox="0 0 W H">` holding `<g id="body">`
   first, then one `<g id="control:ID">` per profile control, each id
   exactly once. Shapes are `<path>`, `<circle>`, `<ellipse>` and `<rect>`
   only; path data uses absolute `M`, `L`, `C`, `Q` and `Z` only (the
   subset SwiftUI `Path` and an SVG `d` both draw from segments). A group
   carries its id only (a `transform`, `opacity` or `fill` on it would be
   lost); every attribute value is double-quoted; a label's text uses only
   `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;` and numeric character
   references.
3. **Colour roles only**, each written as the colour it was drawn in:
   shell `#23272E`, shellLight `#2B3038`, shellDark `#1A1D22`, well
   `#15171B`, line `#4A505A`, keyFill `#2E333B`, keyStroke `#6B717A`,
   label `#E6E8EB`, accent `#2F6FEB` (the light bar as drawn), or `none`.
   Opacity, fill-opacity, stroke-opacity, stroke width, a dash pattern and
   round caps and joins are allowed. Every shape names its fill (no
   implicit black).
4. **A control** holds one `class="hit"` shape filled keyFill and stroked
   keyStroke (what a click picks), any `class="detail"` shapes drawn over
   it, and one `<text class="label">` with `text-anchor="middle"` and
   `dominant-baseline="central"` (its font size, and an optional opacity).
5. **Body tags.** `data-tag="lightbar"` marks the DualSense light-bar
   strips (ids `lightbar-left` and `lightbar-right`); `data-tag="deck"`
   marks a `<rect>` plate under keys; `data-control="ID"` marks body art
   drawn only with that control (a keycap's base, shading and outline).
6. **Geometry.** Every hit shape lies inside the canvas, and no two hit
   areas overlap (their bounds may: a d-pad arm's corner, a slanted bumper
   over its trigger).
7. **The DualSense Create and Options labels** sit just outside their
   slanted pills (centred at x 137 and 383, y 87.2, size 7.5), level with
   the pill's middle: the words were wider than the pills and ran over
   their edges. Their hit shapes are unchanged; a click on either word
   selects its control too (C.6). The move from the approved art's
   positions waits for the maintainer's sign-off (G.4).

**B. The generator and the core data.**

1. `scripts/gen-pictures.py` (Python 3, standard library only) reads the
   SVGs and `rust/powerup-core/src/profile.rs` (for each profile's ids and
   order), refuses a file that breaks a rule of A (naming the file and the
   control), and writes `rust/powerup-core/src/picture/art.rs`: static
   tables with a "generated, do not edit" header, the controls in profile
   order, path data normalised to one space between each command and
   number. `--check` exits non-zero when `art.rs` is stale. `art.rs`
   records the SHA-256 of each SVG and of the generator (carriage returns
   removed, so a Windows checkout hashes the same) and of itself without
   that line; the core test `the_art_is_generated_from_the_svgs` hashes
   them again with `include_str!`, so a source changed without a rerun, or
   a hand edit, fails `cargo test` with nothing but Rust. `art.rs` is
   `#[rustfmt::skip]` and its hashes `#[cfg(test)]`.
2. `powerup_core::picture` (`picture/mod.rs`), all `Serialize` in
   camelCase:
   - `enum PictureRole { Shell, ShellLight, ShellDark, Well, Line, KeyFill, KeyStroke, Label, Accent }`;
     `enum PictureTag { Lightbar, Deck }`.
   - `enum PictureGeometry { Path { d }, Circle { cx, cy, r }, Ellipse { cx, cy, rx, ry }, Rect { x, y, width, height, rx } }`,
     written with `"kind"`; `fn segments(&self) -> Vec<PathSegment>`.
   - `struct PictureBounds { x, y, width, height }` (the shape's bounds,
     its stroke not counted, rounded out to a hundredth).
   - `struct PictureArt { geometry, fill: Option<PictureRole>, stroke: Option<PictureRole>, stroke_width, opacity, fill_opacity, stroke_opacity, dash: Vec<f32>, round_caps, round_joins, tag: Option<PictureTag>, control_id: Option<String>, bounds }`.
   - `struct PictureControl { control_id, hit: PictureArt, details: Vec<PictureArt>, label, label_x, label_y, label_size, label_opacity, bounds }`.
   - `struct ProfilePicture { profile_id, width, height, body: Vec<PictureArt>, controls: Vec<PictureControl> }`.
     Numbers are `f32` canvas units; each UI scales them with aspect fit.
3. `picture::path`: `enum PathSegment { Move, Line, Quad, Cubic, Close }`
   and `parse_path(d) -> Result<Vec<PathSegment>, PathError>` (absolute
   M/L/C/Q/Z; a command's extra numbers repeat it, after M as L; anything
   else is a `PathError`), and the outlines, bounds and overlap test the
   invariants use (curves as 24 pieces, circles as 96 sides).
4. Pinned by the module's unit tests: every built-in profile has a
   picture; it draws its profile's controls once, in order; every path
   reads; every hit shape is inside the canvas; no two hit areas overlap;
   every control has a label and a keyFill/keyStroke hit shape; only the
   DualSense has light-bar art (two strips) and only the keyboard deck
   plates (five rects), each keycap tagged with its key (five pieces);
   opacities are fractions; unknown ids and `"Dualsense"` are `None`; the
   camelCase JSON; the generated file matches its sources.

**C. Drawing it (both apps).**

1. **Order:** the body art in order (a piece whose `controlId` isn't drawn
   is left out), then per control the focus ring, the hit shape, its
   details and its label, centred on (`labelX`, `labelY`) at `labelSize`
   (semibold, the system font).
2. **Roles to colours** (Tauri `--pu-pic-<role>` on `.picture`, from the
   tokens; macOS `Theme.color(for: ProfilePicture.Role)`): shell →
   device-body; shellLight, shellDark, well and line → `--pu-shell-light`,
   `--pu-shell-dark`, `--pu-well`, `--pu-line` (`Theme.pictureShellLight`,
   `pictureShellDark`, `pictureWell`, `pictureLine`), the art's colours;
   keyFill → key-mapped; keyStroke → control-border; label → text-pill;
   accent → accent. Tauri gives every shape its roles as classes
   (`pic-fill-<role>`, `pic-stroke-<role>`) and its width, opacities, dash,
   caps and joins as presentation attributes (`view.js pictureArt`, pure),
   so the states and `@media (forced-colors: active)` replace colours in
   CSS. macOS builds each shape as a SwiftUI `Shape` from the core's
   segments (`PictureShape`), so a stroke is never clipped; a rect's
   corners are circular (`style: .circular`), as SVG's `rx` draws them, so
   a pill whose `rx` is half its height has round ends.
3. **Key states** (replacing v2.72 B's last two rows; selected, held and
   hold owner are unchanged):

   | State | Fill | Border | Label |
   |---|---|---|---|
   | Has an action | keyFill | keyStroke at the art's width and opacity | label |
   | No action | keyFill | keyStroke at full opacity, dashed 4 3 (canvas units) | text-2 |

   A detail filled in the label role (a media key's glyph) takes the
   label's state colour (text-strong when selected or held, text-2 with no
   action) at full strength. A label's own opacity (A.4) applies to its
   text on a plain mapped control only: selected, held and with no action
   the label is at full strength (Tauri: the state rules set `opacity: 1`
   over `pictureLabel`'s presentation attribute; macOS
   `DevicePictureView.labelOpacity`). Contrast: keyStroke is 3.65:1 on well, 3.78 on window and 3.05
   on shell, the surfaces the hit shapes sit on; the label on keyFill is
   10.35, text-2 on keyFill 5.32; white on accent 4.57. A mapped key's
   border drawn at the art's lower opacity (the keycaps) is decoration:
   the cue is solid against dashed, never colour.
4. **The light bar** (v2.72 C.2's condition, unchanged): light-bar art is
   drawn in the line colour, and in the light bar's own colour only while
   the shown profile is the slot's DualSense with the light on (and, on
   macOS, `lightBarWorksOnThisMac`). Tauri: the strips carry
   `pic-lightbar` and `#picture-col[data-live=<token>]` colours them with
   no redraw; macOS: `DevicePictureView.lightBar` (`Theme.color(for:
   appState.status)` or `Theme.pictureLine`). The accent the art was drawn
   in is never shown.
5. **Focus ring** (v2.72 B: 2 wide in accent-text with a gap): a circle
   3 units outside a round control, else a rounded rect 3 units outside
   its bounds (`view.js pictureFocus`; macOS `powerUpFocusRing` on the
   control's frame).
6. **Hit testing:** a click picks the control whose hit shape or label
   it lands in. Tauri: the body and details take no pointer events, and a
   label is part of its control's `<g>`; macOS: each control's `Button` is
   framed to its bounds with `.contentShape(PictureShape(hit))`, the body
   hidden from hit testing and accessibility, and a label centred outside
   its hit shape's bounds (Create, Options) selects with a tap, the others
   letting clicks through to the button. Labels stay hidden from
   accessibility.
7. **Size (Tauri):** aspect fit up to 582 wide and `min(390px,
   max(220px, 100vh − 340px))` high, so at 1100×680 the whole picture,
   the DualSense's grips included, sits above the prompt bar with the
   pairing notice shown; below that the main pane scrolls as before.
   macOS fits the picture in its column (`DevicePictureView`).

**D. Bridge (`powerup-core-ffi` `picture.rs`).** `CorePictureRole`,
`CorePictureTag`, `CorePathSegment` (enum with fields) and
`CorePictureGeometry` (`Path { segments }`, `Circle`, `Ellipse`, `Rect`),
and the records `CorePictureBounds`, `CorePictureArt`,
`CorePictureControl` and `CoreProfilePicture` mirroring B; a path crosses
as its parsed segments, so Swift never reads path data.
`built_in_picture(profile_id)` is unchanged. `ProfilePicture.swift`
(Foundation only) holds `Role`, `Tag`, `Segment`, `Geometry`, `Art` and
`Control` (`labelCenter`, `labelSize`, `labelOpacity`, `bounds`);
`CoreBridge.swift` converts.

**E. The macOS keyboard crop.** macOS has no key codes for F21–F24
(v2.22), so the Keys picture draws F13–F20.
`ViewLogic.croppedPicture(_:drawn:) -> ProfilePicture` keeps the drawn
controls and leaves out the body art of the others (their keycaps); a
control reaches down to the lower of its hit shape and its keycaps; when
the drawn controls reach less far than all of them, the canvas and every
`deck` plate are shortened by the difference (one row: from the bottom of
F21's keycap to F17's, 57.4 units), so the
deck frames F13–F20 with the margin it had under F21–F24. A picture with
every control drawn comes back unchanged (the gamepads, and the keys on
Windows and Linux, which draw F13–F24).

**F. Tests.**

- Core: the unit tests of B.4, `picture::path`'s (each command, compact
  data and repeated commands, the refused commands, outline bounds,
  overlap needing shared area), and `tests/device.rs`
  `profile_picture_cases`, which plays `device/profile-pictures.json`
  (now: canvas, body-art, light-bar and deck counts, control ids and
  labels).
- ffi: `the_bridge_draws_the_built_in_pictures` (DualSense 520 × 360, 18
  controls, two strips; Xbox and generic 17, keyboard 12, media keys 6)
  and `a_path_crosses_the_bridge_as_its_segments`.
- Swift: `DeviceFixtureTests.testProfilePictureTable`; `ViewLogicTests`
  (the Keys crop leaves out F21–F24 and their keycaps and shortens every
  deck plate by one row; a gamepad keeps its whole canvas; the DualSense's
  two strips, keyed hit shapes, segments across the bridge and the Create
  and Options labels outside their pills); `DeviceFirstSnapshotTests`
  `testEveryBuiltInPictureRendersInEachKeyState` writes every built-in
  picture plain, selected and with unmapped controls, and the DualSense
  lit, as `pic-mac-<id>-<state>.png` (to `POWERUP_SNAPSHOT_DIR` when set).
- App: `tests/devices.rs` pins the picture's JSON (`hit.geometry.kind`,
  `labelX`, `width` 520, a path body); node `view.test.js` pins
  `pictureArt`, `pictureBody`, `pictureLabel` and `pictureFocus`, and
  `markup.test.js` still finds no hex colour outside `:root` and pins that
  a selected, held or unmapped label is at full opacity and that labels
  take clicks.
- Ledger: HK-451.

**G. Left for the maintainer.**

1. The pictures beside the approved art in both apps at the window sizes
   of v2.72 K.1 (macOS 1180×760 and 980×640; Tauri 1100×680 and 560×420),
   every device chip, in WKWebView, WebView2 and WebKitGTK (the ✕ glyph
   falls back to another font in WebKit and looks smaller there). The
   taller canvases (the DualSense is 520 × 360) must leave the whole
   picture above the prompt bar at 1100×680.
2. With a real DualSense: the light-bar strips follow the light bar, and
   stay in the line colour with the light bar off or on a Mac that can't
   drive it.
3. Windows High Contrast, **to be verified** in WebView2: the selected
   control's border is `Highlight`, and the art is expected to keep its
   role colours. If the engine forces SVG `fill` and `stroke`, the labels
   and glyphs could take the keys' colour; the fix then is `.picture {
   forced-color-adjust: none; }` with the roles mapped to system colours
   (keyFill `Canvas`, keyStroke `ButtonText`, label `CanvasText`, the
   selected key `Highlight`).
4. The Create and Options labels moved beside their pills (A.7), off the
   approved art's positions: the maintainer signs off on the move.

# v2.74 addendum — Keyboard shortcuts as a device (ADR 0020, #301)

Issue #301; no spec step. **The change:** the ordinary keyboard becomes a
device, chip **Shortcuts** (profile id `shortcuts`), beside Keys
(F13–F24, profile `keyboard`, not renamed) and Media Keys, outside the
Controller slot. (**Renamed by v2.75**: the three chips are now Keyboard,
Macro Pad and Media Remote; the ids are unchanged.) Its controls are shortcuts the person records; each
needs ⌃, ⌥ or ⌘ (Ctrl, Alt or Win/Super), is global, and delivers press
and release, so holds work. The core owns every rule (`powerup_core::
shortcuts`); the shells only capture. #301 ships it in one branch: the
contract, the core, the config keys, the bridge, the IPC types and the
shared view rules (A–C, E–G), then capture on each OS and both editors
(D, E). D and H say what each OS built and what tests it.

**It supersedes** (inline marks at each place): CONTEXT.md's Device
entry ("The host computer's own keyboard … is not a device"); the v2.72
J `device-chips.json` keys-profile states (Shortcuts adds "Not set up")
and the v2.72 G Devices table (a Keyboard Shortcuts group follows Media
Keys). There is no picture, so v2.73 is untouched: Shortcuts is not a
built-in profile, and a profile with no picture gets the list (HK-434).

**A. Model and config.**

1. `SHORTCUTS_PROFILE_ID = "shortcuts"`, hold owner prefix
   `SHORTCUT_HOLD_PREFIX = "shortcuts/"` (a held shortcut's hold id is
   `shortcuts/<control>`), `MAX_SHORTCUTS = 12`, `MAX_SHORTCUT_NAME = 40`
   (characters, after trimming), `MAX_SHORTCUT_ID = 64` (bytes).
2. `Modifiers { ctrl, alt, shift, meta }` (meta is ⌘, Win or Super);
   `Chord { modifiers, key }`, `key` a W3C `KeyboardEvent.code` from the
   core's key table (85 keys: `KeyA`–`KeyZ`, `Digit0`–`Digit9`, `F1`–`F24`,
   `Space`, `Enter`, `Tab`, `Backspace`, `Delete`, `Insert`, `Home`,
   `End`, `PageUp`, `PageDown`, the four arrows and 11 punctuation keys;
   F21–F24 and Insert are PC only, so a Mac has 80). A chord's canonical
   text is its modifier names in the order ctrl, alt, shift, meta, then
   the key, joined by `+` (`ctrl+alt+Space`); `parse_chord_text` reads it
   back. Labels: macOS glyphs ⌃⌥⇧⌘ with no separator then the key's
   glyph or name (`⌃⌥Space`, `⌘↩`, `⌃⌥⇧⌘⇟`); Windows `Ctrl+Alt+Shift+Win+Page
   Down`; Linux the same with `Super`.
3. `KeyboardShortcut { id, name: Option<String>, chord, generation: u32 }`.
   The id is `shortcut-<n>`, never reused: `next_shortcut_id` returns an
   n at least `keyboardShortcutsNextID` and above every n in the list and
   every n among `deviceMappings.shortcuts`' keys, and the counter after
   it. `generation` starts at 1 and goes up by one (saturating) on each
   re-record to a new chord. The Wayland portal's id is
   `portal_shortcut_id` = `<id>-g<generation>`.
4. config.json, after `keyboardKeysEnabled`:
   - `keyboardShortcuts`: an array of `{generation?, id, key, modifiers,
     name?}` (keys sorted, `generation` left out when 1, `name` when none,
     `modifiers` in canonical order), written only when not empty.
   - `keyboardShortcutsEnabled`: default true, written only when false.
   - `keyboardShortcutsNextID`: default 1, written only when above 1.

   Read item by item: an item that isn't an object, whose id isn't a
   non-empty string of at most 64 bytes, whose key isn't in the table,
   whose modifiers aren't an array of known names with ctrl, alt or meta
   among them, whose name is neither a string nor null, or whose id or
   chord was already read, is dropped alone; items past the twelfth are
   dropped. A name is trimmed and cut at 40 characters (by grapheme); a
   blank one is none. A generation or counter that isn't an integer from
   1 to `u32::MAX` reads as 1. No OS's refusals apply when reading, so a
   file another OS wrote is never rewritten lossily. Pinned by
   `config/round-trip.json` ("keyboard shortcuts …" cases).
5. `RESERVED_PROFILE_IDS` = the five built-in ids plus `shortcuts`: no
   profile file and no registered device may use one (the existing
   "reserved" errors; `profile-load.json` "every reserved id is
   refused", `client-message.json` "registerDevice with the Shortcuts
   id"). `docs/profile-schema.json` lists it.
6. `shortcuts_profile(list, os)` is the editor's profile: id `shortcuts`,
   display name "Shortcuts" (**renamed by v2.75**: "Keyboard"), one `key`
   control per shortcut in list order,
   named by `display_name` (the name, else the label), symbol `command`.

**B. Which chords may be recorded.** `check_shortcut(chord, existing,
except_id, host) -> Result<Option<caution>, ShortcutRefusal>`, with
`ShortcutHost { os, system_chords: Option<Vec<Chord>>, voice_over }`. The
first hit wins, in this order:

| Refusal (`kind`) | When | Words |
|---|---|---|
| `escape` | the key is Escape | "Escape cancels recording, so it can't be part of a shortcut." |
| `unknownKey` | not in the table | "PowerUp can't use that key in a shortcut. Try a letter, a number, Space or an F-key." |
| `notOnThisOs` | a PC-only key on macOS | "This key can't be used on this computer." |
| `noModifier` | no modifier | "A shortcut needs {⌃, ⌥ or ⌘ / Ctrl, Alt or Win / Ctrl, Alt or Super}, so plain typing never sets it off." |
| `shiftOnly` | Shift alone | "Shift alone isn't enough: add {the same words}." |
| `macOptionOnly` | macOS {⌥} or {⌥⇧} | "macOS doesn't let apps use ⌥ alone or ⌥⇧ for a shortcut. Add ⌃ or ⌘." |
| `windowsF12` | Windows, the key F12 | "Windows keeps F12 for debuggers, so it can't be part of a shortcut." |
| `altGr` | Windows, ctrl+alt without meta on a letter, digit or punctuation key | "{label} is also AltGr+{key} on Windows, which types characters like @ and € on many keyboards. Add Win, or pick another." |
| `duplicate` | the same chord is recorded (other than `except_id`) | "{label} is already recorded as “{name}”." / "{label} is already recorded." |
| `powerUpShortcut` | PowerUp's window shortcuts (⌘D/Ctrl+D Dictate, ⇧⌘D/Ctrl+Shift+D Talk, ⌘N/Ctrl+N New Session, ⌘↩/Ctrl+Enter Send, ⌘,/Ctrl+, Settings) | "{label} is PowerUp's own shortcut ({what}). Pick another." |
| `systemShortcut` | macOS: in `system_chords` when given (the symbolic hot keys on in System Settings), else in the fallback list, or in the always list; Windows and Linux: their reserved lists | from the live list: "{label} is a macOS shortcut that's on in System Settings › Keyboard › Keyboard Shortcuts. Turn it off there, or pick another."; otherwise "{label} belongs to {macOS / Windows / your desktop}. Pick another." |
| `everydayShortcut` | Copy, Paste, Cut, Undo, Redo, Select All in each OS's keys | "{label} is {what} in every app. Pick another." |
| `terminalShortcut` | ⌃C / Ctrl+C ("stops what's running") and ⌃D / Ctrl+D ("ends the session"), when not refused earlier | "{label} {what} in a terminal and in Claude Code. Pick another." |
| `tooMany` | `add_shortcut` with 12 recorded (checked first) | "PowerUp holds up to 12 shortcuts. Remove one to record another." |

The tables are the core's (`shortcuts.rs`): macOS always (⌘Q ⌘W ⌘H ⌥⌘H
⌘M ⌘Tab ⇧⌘Tab ⌘\` ⌃⌘Q ⇧⌘Q ⌃⌘Space ⌃⌘F ⇧⌘/), the macOS symbolic fallback
(⌘Space ⌥⌘Space ⌃Space ⌃⌥Space ⇧⌘3/4/5 ⌃⇧⌘3/4 ⌃↑↓←→ ⌃1–⌃9 ⌃F1–⌃F8 ⌥⌘D
⌘F5 ⌥⌘F5 …), Windows (Alt+Tab, Alt+Shift+Tab, Ctrl+Alt+Tab, Alt+F4,
Alt+Space, Ctrl+Alt+Delete and the Win shortcuts Windows keeps) and Linux
(Alt+Tab, Alt+F2, Alt+F4, Alt+Space, Ctrl+Alt+Delete, Ctrl+Alt+Backspace,
Ctrl+Alt+F1–F12, Ctrl+Alt+T, Ctrl+Alt+L, Super+L, Super+Space, Super+Tab
…). `device/shortcut-check.json` pins every refusal kind and its words.

Cautions (an allowed chord; first match): Windows Ctrl+Alt+Space "{label}
is also AltGr+Space on Windows. While PowerUp holds it, AltGr+Space won't
type."; the primary modifier alone ({⌘}/{⌘⇧} on macOS, {Ctrl}/{Ctrl⇧}
elsewhere) "Many apps use {label}. While PowerUp holds it, they won't get
it."; macOS {⌃}/{⌃⇧} "Terminals and Claude Code use ⌃ keys like {label}.
While PowerUp holds it, they won't get it."; a Windows Win chord "Windows
keeps many Win shortcuts. If it keeps this one, PowerUp says so."; a
Linux Super chord "Your desktop uses many Super shortcuts. If it keeps
this one, PowerUp says so."; macOS ⌃⌥ with VoiceOver on "VoiceOver is on
and uses ⌃⌥ with other keys, so {label} may not reach PowerUp while it
runs."

`usable_here(shortcut, os)`: the key exists on `os` and the chord is not
`macOptionOnly`, `windowsF12` or `altGr` there. The reserved lists are
not applied to a stored shortcut.

**C. List edits, mapping and holds.**

1. `add_shortcut(config, chord, host)`: TooMany first, then the check; a
   new shortcut gets the next id, no name, generation 1, and no action:
   any stale `deviceMappings.shortcuts.<id>` is removed. Returns
   `ShortcutChange { config, id, caution }`.
2. `rerecord_shortcut(config, id, chord, host)`: checked with `except_id
   = id`; an unknown id or the same chord leaves the config unchanged (no
   generation bump); otherwise the chord changes and the generation goes
   up. The id, name and mapping stay.
3. `rename_shortcut(config, id, name)`: trimmed, cut at 40, blank or
   null clears. `remove_shortcut(config, id)`: drops the item and its
   mapping entry, and the `shortcuts` mapping key when it ends empty.
   The counter keeps going, so the id is never reused.
4. A shortcut's action is `deviceMappings.shortcuts.<id>` (default None,
   ADR 0006). Its events go through `KeyState::step_known(known, event)`
   (`step` delegates), with `has_command_modifier: false`: a repeat and
   a second down do nothing, an id that isn't recorded never begins. The
   hold rule, `TestModeState` and the activity feed are unchanged; the
   feed names the control by `display_name`.
5. Which are claimed (`claimed_shortcut_ids(config, os, ClaimInput {
   portal, recording, test_mode })`, ids in list order): the switch off →
   none; the Wayland portal → every usable shortcut, recording or not
   (presses are ignored while recording or unmapped); recording → none;
   test mode → every usable shortcut; otherwise each usable one with an
   action. **A shortcut is taken from other apps only while it has an
   action**, except on Wayland (ADR 0020 Decision 3).
   `device/shortcut-claimed.json` pins it.
6. No core Platform trait: Keys and Media Keys have none either. The
   shared types (`Chord`, `ShortcutClaim`, `portal_shortcut_id`) are what
   the platform crates use.

**D. Capture (each OS).** A chord another app holds may never reach the
recorder (E.3, the bar's `waited`); a failed claim is reported per
shortcut (G). A **forced release** (an `Ended` for every held shortcut,
Keys key and media key, then a fresh key state) runs whenever a release
may never come.

1. **macOS** (`ShortcutService.swift`, `AppState`). Carbon
   `RegisterEventHotKey` with `kEventHotKeyExclusive` on the application
   event target, press and release from `kEventHotKeyPressed`/`Released`;
   no Input Monitoring or Accessibility. `eventHotKeyExistsErr` is
   `taken`, another error `failed`. The registrar is a seam
   (`HotKeyRegistering`): `CarbonHotKeys` does nothing until its first
   `register`, and its `stop()` (called by `ShortcutService.stop()` at
   quit) unregisters every hot key and removes the event handler, which
   holds an unretained pointer back to it. The check's `system_chords`
   come from `CopySymbolicHotKeys()`, `voice_over` from `NSWorkspace`, and
   secure input (`IsSecureEventInputEnabled()`) is polled while the
   editor shows. **Keys by character:** a letter, digit or punctuation key
   is named by the character the current ASCII-capable layout types on
   it (`UCKeyTranslate`), as macOS's own shortcuts and Windows and X11
   (E.3) are, and the symbolic hot keys are read the same way: on a German
   QWERTZ Mac the key at the US Y place records ⌘Z and is refused as
   Undo, and on AZERTY ⌘ with the key at US A is ⌘Q. A key whose
   character the table hasn't (ß, é) is `unknownKey`. A chord is
   registered on the key that types its character now, and every hot key
   moves when the layout changes (`kTISNotifySelectedKeyboardInputSource
   Changed`); with no key that types it the claim is `layout`. Keys that
   type no character (F-keys, Space, arrows) go by place. The forced
   release runs on `NSWorkspace.willSleep`, `screensDidSleep`,
   `sessionDidResignActive` and the distributed `com.apple.screenIsLocked`
   (a lock with the display on fires none of the others). AppState's
   side effects `.shortcuts` (holding the claimed shortcuts) and
   `.sleepObserver` (those observers and the layout's, on the injectable
   `AppState.SleepCenters`) are off in tests unless a test passes fakes.
   Remote typing after a send that a shortcut's release set off waits
   (at most 1 s, every 20 ms) until ⌃⌥⇧⌘ are up
   (`CGEventSource.flagsState`).
2. **Windows** (`powerup-platform-windows::shortcuts`, the Tauri shell).
   `tauri-plugin-global-shortcut` / `global-hotkey` (`RegisterHotKey`; the
   release comes from its `GetAsyncKeyState` poll). "already registered"
   is `taken`, another error `failed`. An Alt chord without Ctrl, or any
   Win chord, taps the injector's unassigned key 0xE8 on the press
   (`needs_menu_mask`, `mask_menu_key`), so the menu bar or the Start
   menu doesn't open on release. `SessionWatch`, a hidden window, runs
   the forced release on `WM_WTSSESSION_CHANGE` (lock, disconnect,
   sign-out) and `WM_POWERBROADCAST` suspend.
3. **X11** (the shell, `powerup-platform-linux::xkeys`).
   `global-hotkey`'s `XGrabKey`; a chord whose key has no keycode in the
   current keyboard map (`missing_shortcut_keys`, global-hotkey's own
   lookup) is `layout` and isn't grabbed.
4. **Wayland** (`powerup-platform-linux::portal`). The GlobalShortcuts
   portal, its session owned by one `ShortcutsWorker` thread that binds
   the newest wanted list from a slot (a pending `BindShortcuts` is
   closed with `Request.Close` first; `Session.Close` runs there, never
   on the main thread). The recorded chord is only `preferred_trigger`
   (`xdg_trigger`: `CTRL+ALT+space`); once bound, the desktop's
   `trigger_description` is the claim `desktop` and the label. Each bind
   closes the session and asks the person again, so **only a change of
   portal id, control or preferred trigger rebinds** (`same_binding`): a
   rename changes only the description and binds nothing, and the new
   name goes with the next bind that does. Response 1 is `declined`
   (Ask Again binds again), 2 or a failed call `failed`;
   `Session.Closed` from the desktop releases every held shortcut and
   fails every claim. The rules are a pure state machine
   (`ShortcutsSession`) tested on every OS.
5. **Linux, both paths:** logind's `PrepareForSleep(true)`, the session's
   `Lock` and its `LockedHint` becoming true run the forced release
   (`logind::listen_pauses`, only PowerUp's own session's lock counts).
6. **The Tauri shell** (`main.rs`) registers each claimed shortcut off
   the portal path under the wanted id `shortcuts/<id>@<chord text>`
   (`shortcuts/shortcut-1@ctrl+alt+Space`), so a re-record is a new
   wanted id and re-registers through the existing diff. Remote typing
   waits (at most 1 s, every 20 ms) until Ctrl, Alt, Shift and Win/Super
   are up before **every** remote job but Refresh, not only after a
   shortcut's release as on macOS: with nothing held it returns at once
   (on X11 it opens one X connection per job for `XQueryKeymap`). The
   macOS Tauri dev build registers no `shortcuts/` id (`takes()`), so it
   never holds chords beside the Swift app, and reads Unavailable here.

**E. The editor and Settings.**

1. Chip: `PROFILE_TABS` / `ViewLogic.profileTabs` gain `shortcuts:
   "Shortcuts"` after Media Keys (**renamed by v2.75**: `shortcuts:
   "Keyboard"` after Media Remote). `deviceChips` takes `notSetUp`
   (Shortcuts only, absent is false): unavailable → `off` "Unavailable
   here"; off (the switch) → `off` "Off"; not set up (none has an
   action) → `off` "Not set up"; else `live` "On"; never a battery.
   `isTestHeld` treats `shortcuts` as a keys profile.
2. `profileOff` for `shortcuts`: unavailable → "This desktop doesn’t let
   apps use shortcuts from the background, so they can’t be used here."
   (no setting, no button); off → "Your shortcuts are off, so other apps
   get those keys." with `keyboardShortcutsEnabled` and "Turn On".
3. The editor is the list: each row shows the chord as keycaps and the
   name. Above it the bar (`shortcutBar`, `view/shortcut-bar.json`):
   "Record Shortcut", or "Press your shortcut… (Esc cancels)" while
   recording; disabled with 12 recorded (not while recording) with the
   TooMany words as its help, or where shortcuts can't work with "This
   desktop doesn’t let apps use shortcuts from the background."; the help
   "Needs {⌃, ⌥ or ⌘ / Ctrl, Alt or Win / Ctrl, Alt or Super}. Works in
   any app once it has an action."; the empty state "No shortcuts yet.
   Record one, like {⌃⌥P / Ctrl+Alt+F9 / Ctrl+Alt+P}, then choose what it
   does." (available, none recorded, not recording); a refusal as an
   alert while recording; the last caution as a note once recording
   ends; after 3 s of recording with no key (`waited`, cleared by any key
   or refusal) "Nothing arrived? Another app or the system may already
   use that shortcut."; and with macOS secure input on "Secure keyboard
   entry is on in another app, so macOS may hold your shortcuts back
   until it ends."
4. The Selected button card (`shortcutCard`, `view/shortcut-card.json`):
   titled by the name, else the chord; a "Shortcut" row with "Record
   Again"; a "Name" field whose placeholder is the chord; the claim's
   status line (G), none while recording (every claim is let go then,
   or on Wayland its presses ignored, so no line would be true); "Remove
   Shortcut", after the action's help and above Test buttons in both
   apps; and after removing "Removed {label}." While recording again,
   the refusal and the "Nothing arrived?" hint show (on macOS on the bar,
   in the Tauri app on the card under Record Again).
5. Settings → Devices gains a **Keyboard Shortcuts** group after Media
   Keys (**renamed by v2.75**: the **Keyboard** group after Media Remote;
   the switch keeps its title) (`shortcutsRow`, `view/shortcuts-row.json`): the switch titled
   "Keyboard Shortcuts"; its text "None recorded yet." / "{n} recorded,
   {m} on." / "{n} recorded, all off." (switch off) / the unavailable
   words (switch disabled); and "Show Shortcuts", which closes the
   drawer and picks the chip. The Devices intro reads "PowerUp uses one
   controller, one microphone and one speaker at a time. Pedals, macro
   keys, media keys and your own shortcuts work beside the controller."
6. Recording: the recorder ignores autorepeat. While recording, a fresh
   non-modifier key down is a new chord, even with the last chord's
   modifiers still held (⌃C refused, C up, then ⌃J records ⌃J). Once
   recording ends it swallows key events until every key of the last
   chord that is actually down is up, so the Space of ⌃⌥Space never
   clicks the focused button. A modifier on its own updates the preview
   and leaves the 3 s quiet timer running, since a chord another app
   holds still lets its modifiers through. Escape cancels. A refusal
   keeps recording on. Both apps end recording when the window loses
   focus (forgetting every key seen down, as their key-ups go
   elsewhere), when a drawer opens, on the Record button again and on
   another chip; the Tauri app also ends it on a click anywhere else.
   The Tauri rule is `recorderKeys()` in view.js, the Mac's
   `ShortcutRecorder`.

**F. Bridge and IPC.**

1. FFI (`powerup-core-ffi/src/shortcuts.rs`): `CoreChord { modifiers,
   key }`, `CoreKeyboardShortcut { id, name, modifiers, key, generation }`
   (in `CoreAppConfig` with `keyboard_shortcuts_enabled` and
   `keyboard_shortcuts_next_id`), `CoreShortcutHost { os, system_chords,
   voice_over }`, `CoreShortcutCheck { refusal, text, caution }`,
   `CoreShortcutOutcome { config, id, caution, refusal, text }` (on a
   refusal `config` is the one given). Exports `shortcut_label`,
   `shortcut_chord_text`, `shortcut_parse_chord`, `shortcut_check`,
   `shortcut_add`, `shortcut_rerecord`, `shortcut_rename`,
   `shortcut_remove`, `shortcuts_profile`, `shortcut_usable`,
   `shortcut_display_name`, `shortcut_portal_id`, `shortcut_claimed_ids`,
   `shortcut_config_claim`, `shortcut_key_step`, `shortcut_key_codes`.
   An unknown `os` or modifier name is a `CoreBridgeError`. Swift:
   `CoreBridgeShortcuts.swift` (`CoreBridge.Chord`, `ShortcutHost`, the
   wrappers) and `RecordedShortcut` in `Models.swift` (SwiftUI already
   has a `KeyboardShortcut`); `DeviceProfile.shortcutsID`.
2. IPC (`rust/powerup-app/src/ipc.rs`): `UiCommand::SetShortcutRecording
   { on, id? }`, `AddShortcut { modifiers, key }`, `RerecordShortcut { id,
   modifiers, key }`, `RenameShortcut { id, name? }`, `RemoveShortcut { id
   }`, `AskShortcutsAgain`; `UiEvent::ShortcutRecorded { id, caution }`,
   `ShortcutRefused { text }`; `Setting::KeyboardShortcutsEnabled`;
   `UiSettingValues.keyboardShortcutsEnabled`; `UiSettings.shortcuts:
   UiShortcuts { available, enabled, recording (the id, "" for a new one,
   null), max, items: [UiShortcut { id, name, label, displayName,
   modifiers, key, claim, trigger, mapped }] }`.
3. The runtime edits the config through the core and saves: a recorded
   chord ends recording and emits `shortcutRecorded` then
   `settingsChanged`; a refusal emits `shortcutRefused` and keeps
   recording on. `set_shortcut_claims` takes the shell's reports
   (`settingsChanged` only when they change); `AskShortcutsAgain` turns
   a declined claim back into asked for. An item's claim is the config's
   (`config_claim`: `off`, `unsupported`, `notMapped`), else the shell's
   report, else `pending`. `shortcuts_available` is false on a Linux
   session whose keys path is Unavailable and on the macOS Tauri dev
   build (the Swift app holds the chords there, D.6);
   `shortcuts_portal` is the portal path. The labels, refusals and
   usability follow `ShortcutOs::current()` unless `set_shortcut_os`
   sets another (a test reading Settings as Windows or Linux would).

**G. Status words** (`shortcutStatus({claim, label, trigger, platform,
winChord})` → `{text, button}`, `view/shortcut-status.json`; the card
shows it, a row's tooltip too). `label` is the chord's label, or the
desktop's trigger once bound.

| Claim | Words |
|---|---|
| `notMapped` | "Give it an action to turn it on. Until then other apps keep {label}." |
| `off` | "Shortcuts are off. Turn them on to use {label}." |
| `pending` | "Turning it on…" |
| `asking` | "Waiting for your desktop to confirm…" |
| `on` | "On: works in any app." |
| `taken` | "Couldn't claim {label}: another app uses it."; a Win chord on Windows: "Couldn't claim {label}: Windows keeps it, or another app uses it." |
| `failed` | "Couldn't claim {label}: {macOS / Windows / your desktop} refused it." |
| `desktop` | "On: your desktop set it to {trigger}." |
| `unassigned` | "Your desktop hasn't given it a key yet. Set one in your desktop's keyboard settings." |
| `declined` | "Your desktop didn't allow this shortcut. Ask Again shows its dialog again." with the button "Ask Again" |
| `unsupported` | "PowerUp can't use this shortcut on this computer. Record it again to pick another." |
| `layout` | "Your keyboard layout has no key for {label}, so it can't be claimed. Switch to a Latin layout, or record another." |

Any other claim word has no line (null).

**H. Verification.**

- Core: `shortcuts.rs` unit tests (the key table, labels per OS, the
  modifier rule, the live macOS list replacing the fallback, ids never
  reused, an orphan mapping dropped, re-record and generation, names by
  grapheme, claims); `tests/shortcuts.rs` plays `device/shortcut-labels`,
  `shortcut-check`, `shortcut-list` and `shortcut-claimed`; `tests/config.rs`
  plays the round-trip cases; `keys.rs`
  `a_known_key_steps_like_a_built_in_one`.
- ffi: `a_shortcut_is_recorded_named_and_removed_through_the_bridge`,
  `labels_and_unknown_names_cross_the_bridge`,
  `a_shortcut_key_steps_once_per_hold`.
- Swift: `ShortcutFixtureTests` (the four device tables through the
  bridge, the profile, the key step, the config keys);
  `ViewFixtureTests` (the four new view tables, the edited chips,
  profile-off and settings tables, and every view table is played);
  `ViewLogicTests.testAShortcutMatchesItsHoldID`.
- App: `tests/shortcuts.rs` (record, refuse, re-record, rename, remove,
  the switch, reported claims, Ask Again, in a temp store; the wanted id
  `a_wanted_id_carries_its_control_and_chord`,
  `each_system_reads_its_own_labels_claims_and_refusals`, holds and Push to Talk,
  the feed, test mode, the releases, `sleep_or_a_lock_lets_every_held_
  shortcut_go`, a hidden window ending recording); `tests/devices.rs`
  `a_held_shortcut_outlives_the_pad_leaving`; main.rs's own tests
  (`a_recorded_shortcut_is_its_chord_as_a_hot_key`,
  `a_refused_shortcut_is_taken_or_failed`, `only_x11_checks_the_layout`);
  node `view-fixtures.test.js`, `view.test.js` (`chordFromEvent`,
  `recorderKeys`: the swallowed keys, a fresh key a new chord, the timer
  left running on a modifier) and `markup.test.js` (capture-phase
  listeners, the keycaps a named image, no claim line while recording,
  Remove Shortcut above Test buttons).
- macOS: `ShortcutServiceTests` (registrations follow the claims, taken
  and failed, the registrar stopped, the recorder and a fresh key with
  the refused chord's modifier held, the symbolic hot keys, QWERTZ and
  AZERTY by character, a chord moving with the layout and `layout`);
  `AppStateShortcutTests` (Push to Talk, the feed, test mode, remove,
  sleep, `testAScreenLockReleasesAHeldShortcut` through
  `SleepCenters`, the remote modifier wait); `KeyboardCommandTests` (the
  key routes); `HermeticStorageTests` (no `CarbonHotKeys()` in tests);
  `DeviceFirstSnapshotTests` (the Shortcuts chip, recording, the
  drawer).
- Windows: `shortcuts.rs` unit tests (the virtual keys, the hot key
  round trip, `alt_without_ctrl_or_any_win_chord_needs_the_menu_mask`,
  the wait, the session watch's codes); `tests/shortcuts_window.rs` on
  CI only (a claimed chord's press and release, the mask, the session
  watch).
- Linux: `portal.rs` (`xdg_trigger`, the portal id, the session state
  machine including `a_rename_alone_keeps_the_session_and_asks_nothing`);
  `xkeys.rs` (keysyms, `a_key_the_layout_lacks_reads_layout`, the
  modifier wait); `logind.rs` (sleep, lock and `LockedHint`, only our
  session); `tests/xtest.rs` under Xvfb on CI.
- Ledger: HK-452 (the core's rules), HK-453 (macOS), HK-454 (the Tauri
  runtime and shell), HK-455 (Windows), HK-456 (Linux).

**I. Left for the maintainer.** Hand checks of the layouts: on a German
QWERTZ and a French AZERTY Mac, ⌘ with the key that types z is refused
as Undo and one that types y records ⌘Y; switching layout while a
shortcut is on moves it. Issue #301's done-when names ⌃⌥Space: on
a Mac where "Select next source in Input menu" is on, PowerUp refuses it
and says how to free it; the hand check uses ⌃⌥P, or ⌃⌥Space with that
shortcut off. A picture for the Shortcuts device is an open point; v1 is
the list.

# v2.75 addendum — The keyboard-type devices are named after the device (#303)

Issue #303; no spec step, no ADR (it amends ADR 0020's Decision 1 in a
note). **The change:** the three keyboard-type devices were named after
what they send (Keys, Media Keys, Shortcuts), while the other chips
(DualSense, Xbox, Other gamepad) name hardware. The maintainer chose
names for the device you hold. Only user-facing names change.

**A. The names.** One table, pinned by `view/device-names.json` (new;
played by `ViewFixtureTests.testDeviceNamesTable`, `view-fixtures.test.js`
and `rust/powerup-core/tests/device.rs` `device_name_cases`):

| Profile id (unchanged) | Chip and tab (`PROFILE_TABS` / `ViewLogic.profileTabs`) | Display name (core) | Settings → Devices group | Was |
|---|---|---|---|---|
| `keyboard` | Macro Pad | "Macro Pad" | Macro Pad | Keys; "Keyboard (F13–F24)"; Pedals and Macro Keys |
| `media-keys` | Media Remote | "Media Remote" | Media Remote | Media Keys; "Media Keys"; Media Keys |
| `shortcuts` | Keyboard | "Keyboard" | Keyboard | Shortcuts; "Shortcuts"; Keyboard Shortcuts |

1. The display names are the core's: `profile::keyboard_profile`,
   `profile::media_keys_profile` and `shortcuts::shortcuts_profile` (on
   every OS). The Swift fallbacks (`DeviceProfile.keyboard`,
   `.mediaKeys`, `.shortcuts(_:)`) say the same. The Macro Pad's display
   name drops "(F13–F24)", so it equals the chip, and the macOS test-mode
   line (which uses the display name) and the Tauri one (which uses
   `PROFILE_TABS`) both read "Macro Pad · F13 — …".
2. A keys profile's Settings → Devices group is titled with its chip's
   name: `ViewLogic.deviceGroupTitle(id:)` / `deviceGroupTitle(id)`
   (new, in `view.js`), in the same order (after Registered Devices) and
   with the same rows.
3. The help notes say where to map: "…Map them by picking Macro Pad at
   the top of the window." and "…by picking Media Remote at the top of
   the window…" (macOS `SettingsView` help), "…set what each key does by
   picking Macro Pad at the top of the window…", "…set what each does by
   picking Media Remote at the top of the window…" and "Record them and
   choose what each does by picking Keyboard at the top of the window."
   (Tauri `settings.js`).
4. Everything built from the tab name follows: the chips' labels and
   accessible names ("Macro Pad, Off", "Keyboard, Not set up"), the
   editor's "<tab> controls" and "Reset <tab> to defaults" labels, the
   test-mode line, "Uses: …" and the Controller menu's rows for a
   built-in.

**B. Unchanged.** The profile ids, hold ids (`keyboard/…`,
`media-keys/…`, `shortcuts/…`), Wayland portal ids, config keys
(`keyboardKeysEnabled`, `mediaKeysEnabled`, `keyboardShortcuts*`,
`deviceMappings.keyboard` / `["media-keys"]` / `.shortcuts`), so nothing
migrates and every mapping keeps working; fixture, picture and file
names; Rust and Swift identifiers. Every string that names the keys
rather than the device stays too: "Use F13–F24 keys (pedals and macro
pads)", "Use media keys (…)", the Keyboard group's switch "Keyboard
Shortcuts" and its "Show Shortcuts" button (`view/shortcuts-row.json` is
unchanged), Record Shortcut, Remove Shortcut, the `profileOff` texts,
"Shortcuts are off. Turn them on to use {label}.", the Devices intro and
the OS's own paths (System Settings › Keyboard › Keyboard Shortcuts).

**C. Supersedes** (inline marks at each place): v2.21 A (the display
names), the v2.72 G Devices table (the group titles), the v2.72 H
wording row ("by picking Keys / Media Keys"), v2.72 J `device-chips.json`
(the labels), the v2.74 introduction, v2.74 A.6 (the display name
"Shortcuts"), v2.74 E.1 (`shortcuts: "Shortcuts"`) and v2.74 E.5 (the
group's title), and ADR 0020's Decision 1 (an Amendment note). Older
addenda that name the Keys tab, the Media Keys section or the Shortcuts
chip are history and read as the new names.

**D. The trap.** The id `keyboard` is the Macro Pad, and the device now
called Keyboard is `shortcuts`. Code, comments, DESIGN text and the
ledger keep calling `shortcuts` "the Shortcuts device" (it matches the
id and the `Shortcut*` / `shortcuts_*` identifiers), and "the keyboard
profile" means the id `keyboard`. Text never writes "the Keyboard
device" without its id; CONTEXT.md has an entry for each name. The user
guides put the id beside "Keyboard" wherever ids appear
(`docs/configuration.md`, `docs/devices.md`, `docs/protocol.md`).

**E. Layout.** The labels add six characters in all (Keys → Macro Pad
+5, Media Keys → Media Remote +2, Shortcuts → Keyboard −1). Neither
window truncates a chip: the macOS header's `ViewThatFits` falls back
to the wrapping chip row a little sooner, and the Tauri header's chips
wrap. Two Settings group titles are shorter (Pedals and Macro Keys →
Macro Pad, Keyboard Shortcuts → Keyboard) and Media Keys → Media
Remote is two characters longer; no title is cut off in either window
(checked on screenshots of both).

**F. Tests, fixtures, ledger.** `view/device-names.json` (A);
`device-chips.json` (labels, names and the profiles' display names),
`device/built-in-profiles.json` and `device/plugin-inventory.json` (the
display names); `ViewLogicTests.testProfileTabTitlesMatchTheEditorsTabs`,
`AppStateShortcutTests`, `ShortcutFixtureTests`,
`rust/powerup-app/tests/shortcuts.rs`, `view.test.js`. Ledger HK-457
records the id/name split, which a rewrite that "tidies" the ids to
match the names would break (every saved mapping lives under the old
ids).
