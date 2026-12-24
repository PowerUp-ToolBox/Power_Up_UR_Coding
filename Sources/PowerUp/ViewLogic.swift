import Foundation

/// Product rules the main window shows, kept out of the SwiftUI views so they
/// can be tested and so a non-macOS UI can call the same rules (#126, the
/// same pattern DESIGN v2.6 used for `AppState.derivedStatus`).
///
/// Everything here is a pure function: input state in, text (or nil) out.
/// This file deliberately imports Foundation only — never SwiftUI or AppKit;
/// `ViewLogicTests` enforces that. Colors, symbols and layout stay in the
/// views.
enum ViewLogic {

    // MARK: - Push-to-talk hint

    /// Friendly name of whichever button is currently mapped to push-to-talk,
    /// falling back to a dictate-to-draft mapping so a person who only mapped
    /// `.pushToTalkDraft` still gets a hint instead of none at all. Ties are
    /// broken by `ControllerButton.allCases` order. Nil when neither is mapped.
    static func pushToTalkButtonName(in mapping: [ControllerButton: Action]) -> String? {
        pushToTalkControlName(in: Dictionary(uniqueKeysWithValues: mapping.map { ($0.key.rawValue, $0.value) }),
                              controls: ControllerButton.allCases.map {
                                  ControlDescriptor(id: $0.rawValue, kind: .button,
                                                    displayName: $0.displayName, symbolName: $0.symbolName)
                              })
    }

    /// `pushToTalkButtonName` for any profile (DESIGN v2.20): the name of the
    /// first control, in the profile's order, mapped to push-to-talk, else to
    /// dictate-to-draft; nil when neither is.
    static func pushToTalkControlName(in mapping: DeviceMapping,
                                      controls: [ControlDescriptor]) -> String? {
        for control in controls where mapping[control.id] == .pushToTalk {
            return control.displayName
        }
        for control in controls where mapping[control.id] == .pushToTalkDraft {
            return control.displayName
        }
        return nil
    }

    /// The push-to-talk hint for the controller in the slot (the DualSense
    /// when the slot is empty), against the mapping its presses resolve to.
    static func pushToTalkHint(config: AppConfig, activeProfileID: String?) -> String? {
        let profile = DeviceProfile.shown(forProfileID: activeProfileID)
        return pushToTalkControlName(in: config.effectiveMapping(forProfile: profile.id),
                                     controls: profile.controls)
    }

    // MARK: - Pairing hint

    /// The pairing steps and footnote the "Pair your controller" card shows for
    /// one kind of pad (DESIGN v2.20); an unknown id reads as the generic one.
    static func pairingHint(forProfileID profileID: String) -> (steps: [String], note: String) {
        switch profileID {
        case DeviceProfile.dualSenseID:
            return (["On the controller, hold the PS button and the Create button (left of the touchpad) until the light bar flashes.",
                     "Open System Settings → Bluetooth on your Mac.",
                     "Click Connect next to “DualSense Wireless Controller”."],
                    "A USB-C cable works too — plug it in and it connects instantly.")
        case DeviceProfile.xboxID:
            return (["Turn the controller on with the Xbox button, then hold the small pair button on its top edge until the Xbox button flashes quickly.",
                     "Open System Settings → Bluetooth on your Mac.",
                     "Click Connect next to “Xbox Wireless Controller”."],
                    "Only Bluetooth Xbox controllers pair with a Mac: the Xbox Series X|S controller and the later Xbox One controller. The original Xbox One controller, whose Xbox button sits in the top plastic beside the bumpers, has no Bluetooth. The Xbox button itself may open a system overlay, so PowerUp leaves it unmapped.")
        default:
            return (["Put the controller in Bluetooth pairing mode — its manual says how (often a held pair or home button until a light flashes).",
                     "Open System Settings → Bluetooth on your Mac.",
                     "Click Connect next to the controller's name."],
                    "PowerUp works with any controller macOS recognizes as a game controller. Its buttons show as numbered buttons, since PowerUp cannot know how they are labelled.")
        }
    }

    // MARK: - Last reply card (DESIGN v2.59)

    /// The card's Replay/Stop button: Stop while PowerUp is speaking, else
    /// Replay, which works once there is a finished reply.
    struct ReplayButton: Equatable {
        let label: String
        let intent: Intent
        let enabled: Bool
        let help: String
    }

    /// What the main window's Last reply card shows (Tauri: `lastReplyCard`,
    /// pinned by view/last-reply-card.json). It shows exactly what Replay
    /// Last Reply would speak, or the live text while a turn streams.
    struct LastReplyCard: Equatable {
        let title: String
        /// The reply (or the live text); nil when there is none.
        let body: String?
        /// The body is the live text of a turn still streaming.
        let replying: Bool
        /// What the card says when there is no body.
        let empty: String?
        let caption: String?
        let replay: ReplayButton
    }

    static let lastReplyTitle = "Last reply"
    static let replyingTitle = "Replying…"

    /// The Last reply card (DESIGN v2.59 B). `reply` is what Replay speaks
    /// (`AppState.lastAssistantReply`), `live` the streamed text, `working`
    /// the status pill's thinking and `speaking` its speaking, so the card
    /// follows the pill (a capture's listening hides both). The live text
    /// wins only while working; whitespace counts as nothing.
    static func lastReplyCard(controlMode: String, reply: String?, live: String, working: Bool,
                              speaking: Bool, ttsEnabled: Bool) -> LastReplyCard {
        let remote = controlMode == "remote"
        let finished = reply.flatMap { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : $0 }
        let streaming = working && !live.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        let body = streaming ? live : finished
        let empty: String?
        if body != nil {
            empty = nil
        } else if remote {
            empty = "When Claude Code finishes in your terminal, its reply shows here. This needs PowerUp's hooks."
        } else if working {
            empty = "Claude is working — the reply shows here when it's done."
        } else {
            empty = "Claude's replies show here, and are read aloud."
        }
        let caption: String?
        if !ttsEnabled {
            caption = "Spoken replies are off. Replay still reads it aloud."
        } else if remote, body != nil {
            caption = "From the Claude Code session in your terminal."
        } else {
            caption = nil
        }
        let replay: ReplayButton
        if speaking {
            replay = ReplayButton(label: "Stop", intent: .stopSpeaking, enabled: true, help: "Stop reading aloud")
        } else if streaming {
            replay = ReplayButton(label: "Replay", intent: .replayLastReply, enabled: false,
                                  help: "Replay works once this reply is done")
        } else if finished != nil {
            replay = ReplayButton(label: "Replay", intent: .replayLastReply, enabled: true,
                                  help: "Read the last reply aloud again")
        } else {
            replay = ReplayButton(label: "Replay", intent: .replayLastReply, enabled: false,
                                  help: "Nothing to replay yet")
        }
        return LastReplyCard(title: streaming ? replyingTitle : lastReplyTitle, body: body, replying: streaming,
                             empty: empty, caption: caption, replay: replay)
    }

    // MARK: - Controller info chip

    /// The name shown in the top bar's controller chip. A non-empty vendor
    /// name always wins; otherwise "Controller" or "No controller".
    static func controllerChipName(controllerName: String?, isConnected: Bool) -> String {
        if let controllerName, !controllerName.isEmpty { return controllerName }
        return isConnected ? "Controller" : "No controller"
    }

    /// Tooltip of the controller chip: while the slot is empty, the
    /// `pinnedAwayNote` when a pin is what empties it, else the pairing
    /// pointer; otherwise the chip name (tagged "(DualSense)" for a
    /// DualSense).
    static func controllerChipHelp(controllerName: String?, isConnected: Bool, isDualSense: Bool,
                                   pinnedAwayNote: String? = nil) -> String {
        guard isConnected else {
            return pinnedAwayNote ?? "No controller connected — see the pairing steps in the sidebar"
        }
        let name = controllerChipName(controllerName: controllerName, isConnected: isConnected)
        return isDualSense ? "\(name) (DualSense)" : name
    }

    // MARK: - Battery gauge (DESIGN v2.64)

    /// What the controller chip's battery gauge shows.
    struct BatteryGaugeView: Equatable {
        /// "57%", or "--%" with no reading.
        let percent: String
        /// The fill, 0 to 1; nil hides it.
        let fraction: Double?
        /// The fill's colour; `.tertiary` with no reading (only the text
        /// shows then, in the dimmest colour).
        let tint: ChipTint
        let help: String
        /// Whether the bolt shows.
        let charging: Bool
    }

    /// The battery gauge (Tests/Fixtures/view/battery-gauge.json, played by
    /// the Tauri app's view.js too). The level is clamped to 0-1 and
    /// rounded to a percent, and the tint follows that percent: green while
    /// charging, red under 15%, amber under 35%. GameController reports a
    /// Float, so a DualSense's 0.35 arrives as 0.3499999940…; judged on
    /// the percent it shows, it is green on both apps. The percent rounds
    /// where the low-battery warning truncates (HK-359): 0.1996 reads 20%
    /// here while the latch's exclusive 0.2 has not warned. A pad on a cable
    /// with no reading of its own shows "Wired" (DESIGN v2.70 D; only the
    /// Windows app reports it, so macOS passes the default); a reading
    /// always wins over it.
    static func batteryGauge(level: Double?, isCharging: Bool, isWired: Bool = false) -> BatteryGaugeView {
        let known = level.map(\.isFinite) ?? false
        if isWired && !known {
            return BatteryGaugeView(percent: "Wired", fraction: nil, tint: .tertiary,
                                    help: "Controller is plugged in by cable", charging: false)
        }
        let help = isCharging ? "Controller is charging" : "Controller battery"
        guard let level, level.isFinite else {
            return BatteryGaugeView(percent: "--%", fraction: nil, tint: .tertiary, help: help,
                                    charging: isCharging)
        }
        let fraction = min(max(level, 0), 1)
        let percent = Int((fraction * 100).rounded())
        let tint: ChipTint
        if isCharging {
            tint = .success
        } else if percent < 15 {
            tint = .danger
        } else if percent < 35 {
            tint = .amber
        } else {
            tint = .success
        }
        return BatteryGaugeView(percent: "\(percent)%", fraction: fraction, tint: tint, help: help,
                                charging: isCharging)
    }

    // MARK: - Reply links (DESIGN v2.64)

    /// Whether a link in a reply opens (Tests/Fixtures/view/reply-link.json,
    /// played by view.js's `replyLink` too): a web address only, http or
    /// https with a host and no user name or password. Anything else
    /// (`javascript:`, `file:`, `mailto:`, a relative path) is discarded,
    /// where SwiftUI's default would have opened any scheme.
    static func opensReplyLink(_ url: URL) -> Bool {
        guard let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" else { return false }
        guard let host = url.host, !host.isEmpty else { return false }
        return url.user == nil && url.password == nil
    }

    // MARK: - Pinned controller away

    /// Why the Controller slot is empty when a controller *is* connected: the
    /// slot is pinned to a controller that is away, so every connected one is
    /// ignored (DESIGN v2.7 §B). The chip help and the sidebar show this
    /// instead of the pairing steps, which would tell a person with a working
    /// controller to pair it again. Nil whenever the pairing steps are right:
    /// the slot is filled, nothing is pinned, or nothing is connected at all.
    static func pinnedControllerAwayNote(connected: [ConnectedController],
                                         active: ConnectedController?,
                                         pinnedID: String?) -> String? {
        guard active == nil, let pinnedID, !connected.isEmpty,
              !connected.contains(where: { $0.id == pinnedID }) else { return nil }
        let name = ControllerService.displayName(forID: pinnedID)
        return "\(name) isn't connected — choose Automatic in Settings → Devices to use another controller"
    }

    // MARK: - Permission banner

    /// Title of the banner's approve button: "Allow", retitled "Confirm" once a
    /// destructive request is armed (DESIGN v2.6 C).
    static func permissionAllowButtonTitle(armed: Bool) -> String {
        armed ? "Confirm" : "Allow"
    }

    /// The ✕ / ○ controller legend next to the banner buttons.
    static func permissionLegend(armed: Bool) -> String {
        armed ? "✕ confirm  ·  ○ deny" : "✕ allow  ·  ○ deny"
    }

    /// The banner's main line: what the agent wants, flagged DESTRUCTIVE when
    /// the classifier said so, with the press-again prompt once armed.
    static func permissionBannerText(_ pending: AppState.PendingPermission) -> String {
        let what = pending.detail.isEmpty ? pending.name : "\(pending.name) — \(pending.detail)"
        if pending.isDestructive {
            return pending.armed
                ? "DESTRUCTIVE: \(what) — press ✕ again to confirm"
                : "DESTRUCTIVE: \(what)"
        }
        return "The agent wants to: \(what)"
    }

    // MARK: - Cost chip

    /// What the cost chip shows: its label and tooltip.
    struct CostChip: Equatable {
        let label: String
        let help: String
    }

    /// Dollars when the harness reports them (built-in Claude), a token count
    /// when only usage is known (the Claude ACP bridge), nil — chip hidden —
    /// when the harness reports nothing (opencode). Never a misleading $0.00
    /// (issue #12, DESIGN v2.2 D).
    static func costChip(reportsCostUSD: Bool, totalCostUSD: Double, totalTokens: Int) -> CostChip? {
        if reportsCostUSD {
            return CostChip(label: costString(totalCostUSD),
                            help: "Total cost of this session so far (CLI estimate)")
        }
        guard totalTokens > 0 else { return nil }
        return CostChip(label: tokenString(totalTokens),
                        help: "Tokens this session — this harness doesn't report dollar cost")
    }

    /// "$0.0123" below a dollar, "$1.00" from a dollar up.
    static func costString(_ usd: Double) -> String {
        String(format: usd >= 1 ? "$%.2f" : "$%.4f", usd)
    }

    /// "999 tok" below a thousand, "1.2k tok" from a thousand up.
    static func tokenString(_ tokens: Int) -> String {
        if tokens >= 1000 { return String(format: "%.1fk tok", Double(tokens) / 1000) }
        return "\(tokens) tok"
    }

    // MARK: - Session chips (DESIGN v2.39)

    /// A chip's colour by role; the view maps it to a Theme colour, so these
    /// rules stay free of SwiftUI (HK-382).
    enum ChipTint: String, Equatable {
        case success, violet, amber, danger, tertiary, secondary
    }

    /// What a header chip shows: its label, tooltip and colour.
    struct SessionChipText: Equatable {
        let label: String
        let help: String
        let tint: ChipTint
    }

    /// The first chip: the control mode, and in built-in mode an ACP agent's
    /// name, in remote mode the target. `cmuxWorkspaceRef` is the pinned
    /// workspace, else the one cmux reports selected (the "Auto" resolution
    /// sendText performs); `appName` is the target app's running name, else
    /// its bundle id. Its tooltip is its label.
    static func modeChip(controlMode: String, harnessKind: String, acpAgent: String,
                         remoteTargetKind: String, cmuxWorkspaceRef: String?,
                         appName: String?) -> SessionChipText {
        guard controlMode == "remote" else {
            let label = harnessKind == "acp"
                ? "Built-in · \(AppConfig.acpAgentDisplayName(acpAgent))"
                : "Built-in"
            return SessionChipText(label: label, help: label, tint: .success)
        }
        let label: String
        switch remoteTargetKind {
        case "cmux":
            var workspace = "?"
            if let ref = cmuxWorkspaceRef, !ref.isEmpty {
                if let colon = ref.lastIndex(of: ":") {
                    workspace = String(ref[ref.index(after: colon)...])
                } else {
                    workspace = ref
                }
            }
            label = "Remote · cmux ws \(workspace)"
        case "app":
            if let appName, !appName.isEmpty {
                label = "Remote · \(appName)"
            } else {
                label = "Remote · app"
            }
        default:
            label = "Remote · frontmost"
        }
        return SessionChipText(label: label, help: label, tint: .violet)
    }

    /// The effort chip: the stored value, with max shown as ultra.
    static func effortChip(effort raw: String) -> SessionChipText {
        let effort = raw == "max" ? "ultra" : raw
        return SessionChipText(label: effort, help: "Thinking effort: \(effort)", tint: .amber)
    }

    /// The permission-mode chip. In remote mode Shift+Tab goes into the
    /// target and PowerUp can't read the mode back, so the chip shows a dash
    /// rather than a stale guess; bypassPermissions is red.
    static func permissionChip(controlMode: String, permissionMode mode: String) -> SessionChipText {
        if controlMode == "remote" {
            return SessionChipText(label: "—",
                                   help: "Permission mode isn't visible in Remote Control mode",
                                   tint: .tertiary)
        }
        if mode == "bypassPermissions" {
            return SessionChipText(label: mode,
                                   help: "Permissions: bypassPermissions — Claude auto-approves everything",
                                   tint: .danger)
        }
        return SessionChipText(label: mode, help: "Permissions: \(mode)", tint: .violet)
    }

    // MARK: - Pickers read the plugin list (DESIGN v2.28)

    /// The connected controllers the Controller menu lists: every one whose
    /// profile is on, and the pinned one whatever its profile, so a pin is
    /// never hidden from the person who made it.
    static func pickableControllers(_ connected: [ConnectedController], pinnedID: String?,
                                    config: AppConfig) -> [ConnectedController] {
        connected.filter { config.isProfileEnabled($0.profileID) || $0.id == pinnedID }
    }

    /// The mapping window's profile tabs: the built-in ones that are on, and
    /// the one in use or picked even when off.
    static func shownMappingProfiles(_ ids: [String], keep: [String?], config: AppConfig) -> [String] {
        ids.filter { id in config.isProfileEnabled(id) || keep.contains(id) }
    }

    /// Settings → Buttons' line about the gamepad in the slot (DESIGN v2.61
    /// F): "Uses: <profile> — <why>"; nil when the slot holds no
    /// GameController pad (empty, or a registered device), so it is hidden.
    static func controllerProfileLine(_ padProfile: PadProfile?, profileName: String) -> String? {
        guard let padProfile else { return nil }
        return "Uses: \(profileName) — \(padProfile.reason)"
    }

    /// The Profile for this controller menu after Automatic (DESIGN v2.61
    /// F): the gamepad built-ins, then each profile file with element
    /// bindings that is on, or that the pad uses now.
    static func controllerProfileChoices(files: [LoadedProfile], inUse: String?,
                                         config: AppConfig) -> [String] {
        DeviceProfile.gamepadIDs + files
            .filter { !$0.file.elementControls.isEmpty }
            .filter { config.isProfileEnabled($0.id) || $0.id == inUse }
            .map(\.id)
    }

    /// The harness kinds Settings offers: `claude` when its adapter is on,
    /// `acp` while any ACP agent is on, and the selected kind always.
    static func shownHarnessKinds(config: AppConfig) -> [String] {
        AppConfig.harnessKindOptions.filter { kind in
            if kind == config.harnessKind { return true }
            if kind == "acp" {
                return AppConfig.acpAgentOptions.contains { config.isHarnessEnabled("acp:\($0)") }
            }
            return config.isHarnessEnabled(kind)
        }
    }

    /// The ACP agents Settings offers: the ones that are on, and the
    /// selected one always.
    static func shownACPAgents(config: AppConfig) -> [String] {
        AppConfig.acpAgentOptions.filter { $0 == config.acpAgent || config.isHarnessEnabled("acp:\($0)") }
    }

    // MARK: - Settings → Plugins (DESIGN v2.29)

    /// The list's groups, in order: profiles, then harnesses. A group with
    /// nothing in it is left out.
    static func pluginGroups(_ entries: [CoreBridge.PluginEntry]) -> [(title: String, entries: [CoreBridge.PluginEntry])] {
        [("Profiles", entries.filter { $0.kind == .profile }),
         ("Harnesses", entries.filter { $0.kind == .harness })]
            .filter { !$0.entries.isEmpty }
    }

    /// Where a plugin came from, in the glossary's words.
    static func pluginSource(_ entry: CoreBridge.PluginEntry) -> String {
        switch entry.source {
        case .builtIn: return "Built in"
        case .userFile(let fileName): return "Profiles folder · \(fileName)"
        case .connection(let connection): return "Registered by a connected script · connection \(connection)"
        }
    }

    /// Why a plugin can't be used, or nil when it can be turned on or off.
    static func pluginProblem(_ entry: CoreBridge.PluginEntry) -> String? {
        switch entry.state {
        case .on, .off: return nil
        case .unavailable(let reason): return "Unavailable on this Mac: \(reason)"
        case .failed(let error): return "Didn't load: \(error)"
        }
    }

    /// Whether the row's switch is on; false for a plugin that can't be used.
    static func pluginIsOn(_ entry: CoreBridge.PluginEntry) -> Bool {
        if case .on = entry.state { return true }
        return false
    }

    // MARK: - Settings → Devices checks (DESIGN v2.53)

    /// The input level meter's bar, 0…1, for an RMS level: -60 dB and below
    /// is empty, 0 dB is full, linear in decibels in between, rounded to
    /// hundredths (Tauri: `meterFraction`, pinned by view/input-meter.json).
    /// Anything that isn't a level above zero is empty.
    static func inputMeterFraction(rms: Float) -> Double {
        let value = Double(rms)
        guard value > 0, !value.isNaN else { return 0 }
        let fraction = min(1, max(0, (20 * log10(value) + 60) / 60))
        return (fraction * 100).rounded() / 100
    }

    /// Play Test Sound's phrase, spoken through the reply route.
    static let speakerTestPhrase = "This is how PowerUp sounds on this speaker."

    /// The meter's caption.
    static let inputMeterCaption =
        "Speak to check the Input microphone. PowerUp only measures how loud it is; nothing is recorded or kept."

    /// The Pair a new controller row's one line.
    static let pairingLine =
        "Put the controller in pairing mode (DualSense: hold PS and Create until the light bar flashes), then connect it in Bluetooth settings."

    // MARK: - Settings → Buttons picture (DESIGN v2.54)

    /// Whether the Buttons editor shows the picture or the list.
    enum MappingEditorMode: String {
        case picture
        case list
    }

    /// The Buttons editor's mode and selected control (Tauri:
    /// `mappingEditor`, pinned by view/mapping-editor.json). The picture
    /// when Show as list is off, a picture exists and it draws every shown
    /// control (and there is one); else the list, so a registered device or
    /// a profile file always gets the list. The pick is kept while it is a
    /// shown control, else the first control is selected.
    static func mappingEditor(pictureControlIDs: [String]?, controlIDs: [String], picked: String?,
                              listChosen: Bool) -> (mode: MappingEditorMode, selected: String?) {
        let covered = pictureControlIDs.map { drawn in
            !controlIDs.isEmpty && controlIDs.allSatisfy(Set(drawn).contains)
        } ?? false
        let selected = picked.flatMap { controlIDs.contains($0) ? $0 : nil } ?? controlIDs.first
        return (!listChosen && covered ? .picture : .list, selected)
    }

    /// What Start from… offers: "Continue" and the DualSense d-pad's default
    /// prompts (Tauri: `PROMPT_STARTERS`).
    static let promptStarters = [
        "Continue",
        "Run the tests and report the results",
        "Explain what you just did, briefly",
        "Undo the last change you made",
        "Commit the current changes with a good message",
    ]

    /// The Send Prompt editor's warning and Send now button (Tauri:
    /// `promptEditor`, pinned by view/prompt-editor.json). Send now sends for
    /// real, as a press would, so it needs a prompt and somewhere for input
    /// to go.
    static func promptEditor(text: String, canAcceptInput: Bool) -> (warning: String?, canSend: Bool, sendHelp: String) {
        let empty = text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        let help: String
        if empty {
            help = "Write a prompt to send it."
        } else if !canAcceptInput {
            help = "Choose a project folder to send it."
        } else {
            help = "Sends this prompt now, as pressing the button would."
        }
        return (empty ? "This button sends nothing until it has a prompt." : nil, !empty && canAcceptInput, help)
    }

    /// The canvas height to draw when only `drawn` of the picture's
    /// controls are shown: rows below the last drawn control and the body
    /// are cropped, keeping the bottom margin. The macOS Keys picture leaves
    /// out F21–F24, so it has no empty row.
    static func pictureHeight(_ picture: ProfilePicture, drawn: [String]) -> Int {
        let shown = Set(drawn)
        let bodyBottom = picture.body.map { $0.y + $0.height }.max() ?? 0
        let fullBottom = max(bodyBottom, picture.controls.map { $0.y + $0.height }.max() ?? 0)
        let drawnBottom = max(bodyBottom, picture.controls.filter { shown.contains($0.controlID) }
            .map { $0.y + $0.height }.max() ?? 0)
        guard drawnBottom > 0 else { return picture.height }
        return min(picture.height, picture.height - (fullBottom - drawnBottom))
    }

    // MARK: - Settings → Buttons test mode (DESIGN v2.55)

    /// The banner over the editor while test mode is on.
    static let testModeBanner = "Test mode — presses show here and nothing is sent."

    /// Send now's help while test mode is on (it is off then: it would send).
    static let testModeSendHelp = "Turn off Test buttons to send it: test mode sends nothing."

    /// What one reported press would have done, in one line (Tauri:
    /// `testPressLine`, pinned by view/test-press.json). `actionName` is the
    /// action's name in the menu's words, or nil for a control with no job.
    /// The line never depends on which intent a delivery carries beyond its
    /// name.
    static func testPressLine(phase: ControlPhase, effect: HoldEffect, actionName: String?) -> String {
        switch effect {
        case .beginCapture(.send):
            return "Would start recording — sent when you let go"
        case .beginCapture(.draft):
            return "Would start dictating into the prompt box"
        case .endCapture:
            return "Would stop recording"
        case .cancelCapture:
            return "Would cancel both recordings — nothing sent"
        case .deliver:
            return "Would run \(actionName ?? "its action")"
        case .ignore:
            if phase == .ended { return "Released" }
            return actionName == nil ? "Has no job yet" : "Ignored — a recording is already running"
        }
    }

    /// Whether test mode has a control down (Tauri: `isTestHeld`). `down`
    /// holds hold-control ids: a key profile's control is
    /// `<profile>/<control>` (`KeySourceService.holdControl`); a pad's is its
    /// raw id, which counts only on the profile of the controller in the
    /// slot, so the Xbox tab doesn't light when the DualSense is pressed.
    static func isTestHeld(profileID: String, control: String, activeProfileID: String?,
                           down: [String]) -> Bool {
        if profileID == DeviceProfile.keyboardID || profileID == DeviceProfile.mediaKeysID {
            return down.contains("\(profileID)/\(control)")
        }
        return profileID == activeProfileID && down.contains(control)
    }
}
