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
    /// `pinnedAwayNote` when a pin is what empties it, else the pointer to
    /// Settings → Devices (DESIGN v2.72: the window has no sidebar); otherwise the chip name (tagged "(DualSense)" for a
    /// DualSense).
    static func controllerChipHelp(controllerName: String?, isConnected: Bool, isDualSense: Bool,
                                   pinnedAwayNote: String? = nil) -> String {
        guard isConnected else {
            return pinnedAwayNote ?? "No controller connected — pair one in Settings → Devices"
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
    /// ignored (DESIGN v2.7 §B). The chip help and the picture column show this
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

    /// The button editor's line about the gamepad in the slot (DESIGN v2.61
    /// F, v2.72 C): "Uses: <profile> — <why>"; nil when the slot holds no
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

    // MARK: - The button editor's picture (DESIGN v2.54, v2.72 C)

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

    /// The picture as drawn when only `drawn` of its controls are shown
    /// (DESIGN v2.73 E): the other controls and their keycaps are left out,
    /// and when what is left ends higher than the whole did, the canvas and
    /// every deck plate are shortened by the difference, so the deck still
    /// frames the keys with its margin. The macOS Macro Pad picture leaves out
    /// F21–F24, so it ends below F17–F20; a gamepad shows every control and
    /// keeps its whole canvas.
    static func croppedPicture(_ picture: ProfilePicture, drawn: [String]) -> ProfilePicture {
        let shown = Set(drawn)
        // How far down each control reaches: its hit shape and its keycap.
        func bottom(of control: ProfilePicture.Control) -> CGFloat {
            picture.body.filter { $0.controlID == control.controlID }
                .reduce(control.bounds.maxY) { max($0, $1.bounds.maxY) }
        }
        let fullBottom = picture.controls.map(bottom(of:)).max() ?? 0
        let drawnBottom = picture.controls.filter { shown.contains($0.controlID) }.map(bottom(of:)).max() ?? 0
        let crop = drawnBottom > 0 ? max(0, fullBottom - drawnBottom) : 0
        var result = picture
        result.controls = picture.controls.filter { shown.contains($0.controlID) }
        result.body = picture.body.compactMap { art in
            if let owner = art.controlID, !shown.contains(owner) { return nil }
            guard crop > 0, art.tag == .deck, case .rect(let rect, let radius) = art.geometry else { return art }
            var plate = art
            let shorter = CGRect(x: rect.minX, y: rect.minY, width: rect.width, height: max(0, rect.height - crop))
            plate.geometry = .rect(shorter, cornerRadius: radius)
            plate.bounds = CGRect(x: art.bounds.minX, y: art.bounds.minY, width: art.bounds.width,
                                  height: max(0, art.bounds.height - crop))
            return plate
        }
        result.height = max(1, picture.height - crop)
        return result
    }

    // MARK: - The button editor's test mode (DESIGN v2.55, v2.72 H)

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
        if [DeviceProfile.keyboardID, DeviceProfile.mediaKeysID, DeviceProfile.shortcutsID].contains(profileID) {
            return down.contains("\(profileID)/\(control)")
        }
        return profileID == activeProfileID && down.contains(control)
    }

    // MARK: - The Device first window (ADR 0019, DESIGN v2.72)

    /// A settings drawer: its id (what ⌘, remembers), title and intro.
    struct SettingsSectionText: Equatable {
        let id: String
        let title: String
        let intro: String
    }

    /// A Where Input Goes mode card: the glossary's name and the canvas's
    /// words under it.
    struct ControlModeCard: Equatable {
        let value: String
        let title: String
        let subtitle: String
    }

    /// The settings drawers, in the footer's order (Tauri: `SETTINGS_SECTIONS`,
    /// pinned by view/settings-sections.json). No Buttons drawer (the main
    /// window is the button editor) and no General one.
    static let settingsSections = [
        SettingsSectionText(id: "devices", title: "Devices",
                            intro: "PowerUp uses one controller, one microphone and one speaker at a time. Pedals, macro keys, media keys and your own shortcuts work beside the controller."),
        SettingsSectionText(id: "voice", title: "Voice",
                            intro: "How PowerUp hears you and how it reads replies back."),
        SettingsSectionText(id: "input", title: "Where Input Goes",
                            intro: "Choose what your presses and your voice drive."),
        SettingsSectionText(id: "feedback", title: "Feedback",
                            intro: "How the controller tells you what is happening."),
        SettingsSectionText(id: "plugins", title: "Plugins",
                            intro: "Harnesses, device profiles and the local listener that scripts use."),
    ]

    /// The two control mode cards (Tauri: `CONTROL_MODE_CARDS`).
    static let controlModeCards = [
        ControlModeCard(value: "builtin", title: "Built-in",
                        subtitle: "PowerUp’s own session: it starts the harness itself in a project folder."),
        ControlModeCard(value: "remote", title: "Remote",
                        subtitle: "Your terminal: PowerUp types into Claude Code where it already runs, so your context stays there."),
    ]

    /// The built-in profiles' tab names, in the editor's order (Tauri:
    /// `PROFILE_TABS`); moved here from `MappingView.tabs` so the device
    /// chips and the editor name them alike.
    static let profileTabs: [(id: String, title: String)] = [
        (DeviceProfile.dualSenseID, "DualSense"), (DeviceProfile.xboxID, "Xbox"),
        (DeviceProfile.genericGamepadID, "Other gamepad"), (DeviceProfile.keyboardID, "Macro Pad"),
        (DeviceProfile.mediaKeysID, "Media Remote"), (DeviceProfile.shortcutsID, "Keyboard"),
    ]

    /// A profile's tab or chip name: the built-in's tab name, else its own.
    /// The keyboard-type devices are named after the device (DESIGN v2.75):
    /// `keyboard` is the Macro Pad, `media-keys` the Media Remote and
    /// `shortcuts` the Keyboard; their ids keep the old names.
    static func profileTabTitle(id: String, displayName: String) -> String {
        profileTabs.first { $0.id == id }?.title ?? displayName
    }

    /// Settings → Devices' group for a keys profile: titled with its chip's
    /// name (DESIGN v2.75; Tauri: `deviceGroupTitle`, pinned by
    /// view/device-names.json).
    static func deviceGroupTitle(id: String) -> String {
        profileTabTitle(id: id, displayName: id)
    }

    /// The line under the picture.
    static let pictureHintText = "Click a button to change what it does."

    /// The line under the picture: what a click does, or the test mode
    /// banner while test mode is on (Tauri: `pictureHint`, pinned by
    /// view/picture-hint.json). A click still selects in test mode.
    static func pictureHint(testMode: Bool) -> String {
        testMode ? testModeBanner : pictureHintText
    }

    /// A battery reading as the gauge takes it (`batteryGauge`'s input).
    struct BatteryReading: Equatable {
        let level: Double?
        let charging: Bool
        let wired: Bool
    }

    /// The battery words a line or a label carries: the percent, "Wired",
    /// or nothing with no reading; ", charging" after a known level.
    private static func batteryWords(_ gauge: BatteryGaugeView) -> (line: String, name: String)? {
        if gauge.percent == "--%" { return nil }
        if gauge.percent == "Wired" { return ("Wired", "wired") }
        let charging = gauge.charging ? ", charging" : ""
        return ("\(gauge.percent)\(charging)", "battery \(gauge.percent)\(charging)")
    }

    /// The status header's line, dot and tooltip.
    struct StatusLine: Equatable {
        let line: String
        /// ready, listening, working, speaking, none, or pending while an
        /// approval request waits (the working colour with a ring).
        let dot: String
        let help: String
    }

    /// The status header (DESIGN v2.72 A; Tauri: `statusLine`, pinned by
    /// view/status-line.json): "<controller>[ · <battery>] → <target>". The
    /// controller is the controller chip's name, the battery the gauge's
    /// words while connected, the target the mode chip's label. `status` is
    /// the status's name (noController, idle, listening, thinking,
    /// speaking); the tooltip is the controller chip's help.
    static func statusLine(status: String, controllerName: String?, isConnected: Bool, isDualSense: Bool,
                           pinnedAwayNote: String?, battery: BatteryReading?, target: String,
                           permissionPending: Bool) -> StatusLine {
        let name = controllerChipName(controllerName: controllerName, isConnected: isConnected)
        let help = controllerChipHelp(controllerName: controllerName, isConnected: isConnected,
                                      isDualSense: isDualSense, pinnedAwayNote: pinnedAwayNote)
        let words = isConnected ? battery.flatMap {
            batteryWords(batteryGauge(level: $0.level, isCharging: $0.charging, isWired: $0.wired))
        } : nil
        let dot: String
        if permissionPending {
            dot = "pending"
        } else {
            switch status {
            case "idle": dot = "ready"
            case "listening": dot = "listening"
            case "thinking": dot = "working"
            case "speaking": dot = "speaking"
            default: dot = "none"
            }
        }
        return StatusLine(line: "\(name)\(words.map { " · \($0.line)" } ?? "") → \(target)", dot: dot, help: help)
    }

    /// One profile as the device chips read it: `inUse` is the slot's
    /// controller using it, `connected` any connected controller using it,
    /// `off` the keys' switch off, `unavailable` a desktop that can't
    /// deliver the keys.
    struct DeviceChipInput: Equatable {
        let id: String
        let displayName: String
        let inUse: Bool
        let connected: Bool
        let off: Bool
        let unavailable: Bool
        /// Shortcuts only: none of its shortcuts has an action yet
        /// (DESIGN v2.74 E).
        var notSetUp: Bool = false
    }

    /// One header device chip.
    struct DeviceChip: Equatable {
        let id: String
        let label: String
        let selected: Bool
        /// live, idle or off.
        let dot: String
        /// The dot's state in words.
        let status: String
        /// The whole battery gauge, on the in-use controller's chip only.
        let battery: BatteryGaugeView?
        /// The accessible label: the label, the state, the battery.
        let name: String
    }

    /// The header's device chips (DESIGN v2.72 A; Tauri: `deviceChips`,
    /// pinned by view/device-chips.json), one per shown profile. The pick
    /// is selected, else the slot's profile, else the DualSense, else the
    /// first. A chip only picks the picture; it never changes the slot. The
    /// keys profiles work beside the slot, so they are live while on.
    static func deviceChips(_ profiles: [DeviceChipInput], picked: String?,
                            battery: BatteryReading?) -> [DeviceChip] {
        let keys = [DeviceProfile.keyboardID, DeviceProfile.mediaKeysID, DeviceProfile.shortcutsID]
        let shown = profiles.first { $0.id == picked } ?? profiles.first { $0.inUse }
            ?? profiles.first { $0.id == DeviceProfile.dualSenseID } ?? profiles.first
        return profiles.map { profile in
            let label = profileTabTitle(id: profile.id, displayName: profile.displayName)
            let isKeys = keys.contains(profile.id)
            let state: (dot: String, status: String)
            if isKeys {
                if profile.unavailable {
                    state = ("off", "Unavailable here")
                } else if profile.off {
                    state = ("off", "Off")
                } else if profile.notSetUp {
                    state = ("off", "Not set up")
                } else {
                    state = ("live", "On")
                }
            } else if profile.inUse {
                state = ("live", "In use")
            } else if profile.connected {
                state = ("idle", "Connected, not in use")
            } else {
                state = ("off", "Not connected")
            }
            let gauge = profile.inUse && !isKeys
                ? battery.map { batteryGauge(level: $0.level, isCharging: $0.charging, isWired: $0.wired) }
                : nil
            let words = gauge.flatMap(batteryWords)
            return DeviceChip(id: profile.id, label: label, selected: profile.id == shown?.id, dot: state.dot,
                              status: state.status, battery: gauge,
                              name: "\(label), \(state.status)\(words.map { ", \($0.name)" } ?? "")")
        }
    }

    /// The notice above the picture for a keys profile that can't work.
    struct ProfileOff: Equatable {
        let text: String
        /// The config key Turn On sets to true; nil with nothing to turn on.
        let setting: String?
        let button: String?
    }

    /// The notice above the picture (DESIGN v2.72 C; Tauri: `profileOff`,
    /// pinned by view/profile-off.json): a desktop that can't deliver the
    /// keys says so with no button (only the Linux app reports one); keys
    /// that are off say so with Turn On. Nil for any other profile, or keys
    /// that are on.
    static func profileOff(profileID: String, off: Bool, unavailable: Bool) -> ProfileOff? {
        switch profileID {
        case DeviceProfile.keyboardID:
            if unavailable {
                return ProfileOff(text: "This desktop doesn’t let apps hear the F13–F24 keys from the background, so they can’t be used here.",
                                  setting: nil, button: nil)
            }
            if off {
                return ProfileOff(text: "The pedal and macro keys are off, so these keys do nothing yet.",
                                  setting: "keyboardKeysEnabled", button: "Turn On")
            }
        case DeviceProfile.mediaKeysID:
            if unavailable {
                return ProfileOff(text: "This desktop doesn’t let apps take the media keys, so they can’t be used here. They work on X11 and on Windows.",
                                  setting: nil, button: nil)
            }
            if off {
                return ProfileOff(text: "Media keys are off, so these keys work as usual.",
                                  setting: "mediaKeysEnabled", button: "Turn On")
            }
        case DeviceProfile.shortcutsID:
            if unavailable {
                return ProfileOff(text: shortcutsUnavailableNotice, setting: nil, button: nil)
            }
            if off {
                return ProfileOff(text: "Your shortcuts are off, so other apps get those keys.",
                                  setting: "keyboardShortcutsEnabled", button: "Turn On")
            }
        default:
            break
        }
        return nil
    }

    private static let builtInActionHelp: [String: String] = [
        "pushToTalk": "Hold to record, let go to send it to the session. Pressing the other voice button while holding cancels both.",
        "pushToTalkDraft": "Hold to dictate into the prompt box. Nothing is sent.",
        "sendDraft": "Sends what is in the prompt box.",
        "approve": "Answers Yes when the harness asks for approval; a destructive request needs a second press. With nothing waiting, it sends “Yes”.",
        "reject": "Answers No when the harness asks for approval. With nothing waiting, it sends “No”.",
        "interrupt": "Stops the current turn. A request waiting for approval goes with it.",
        "stopSpeaking": "Stops reading the reply aloud.",
        "replayLastReply": "Reads the last reply aloud again.",
        "toggleTTS": "Turns spoken replies on or off.",
        "newSession": "Starts a new conversation in this project.",
        "cycleModel": "Switches to the next model in the Model Cycle list.",
        "cycleEffort": "Switches to the next effort level. Not every harness has one.",
        "cyclePermissionMode": "Switches to the next permission mode. It never reaches Bypass Permissions.",
        "cycleProject": "Switches to the next project in the recent list.",
        "cycleFocus": "Does nothing in Built-in mode: session focus is for Remote mode.",
        "toggleControlMode": "Switches between Built-in and Remote mode.",
        "showWindow": "Brings the PowerUp window to the front.",
        "none": "Pressing it does nothing.",
    ]

    private static let remoteActionHelp: [String: String] = builtInActionHelp.merging([
        "pushToTalk": "Hold to record, let go to type it into your terminal, with Enter when “Press Enter after sending text” is on. Pressing the other voice button while holding cancels both.",
        "pushToTalkDraft": "Hold to dictate. The words are typed into your terminal and not sent.",
        "sendDraft": "Sends what is in the prompt box to your terminal, with Enter when “Press Enter after sending text” is on. With the box empty, it presses Enter there, sending what you dictated.",
        "approve": "Presses Enter in your terminal, which accepts what Claude Code is asking.",
        "reject": "Presses Escape in your terminal, which declines or stops the current turn.",
        "interrupt": "Presses Escape in your terminal, which stops Claude Code’s current turn.",
        "newSession": "Types /clear into your terminal, which clears its conversation.",
        "cycleModel": "Types /model with the next model in the Model Cycle list into your terminal.",
        "cycleEffort": "Types /effort with the next effort level into your terminal.",
        "cyclePermissionMode": "Presses Shift+Tab in your terminal, which steps Claude Code’s permission mode.",
        "cycleProject": "Switches PowerUp to the next recent project; only that folder’s Claude Code sessions are heard.",
        "cycleFocus": "Steps through the Claude Code sessions PowerUp has heard. Only the focused one is read aloud.",
    ]) { _, remote in remote }

    /// The Selected button card's line about what the action does (DESIGN
    /// v2.72 C; Tauri: `actionHelp`, pinned by view/action-help.json), in
    /// each control mode's real behaviour. `kind` is the action's wire name
    /// (`ActionKind`'s raw value). Nil for Send Prompt (its prompt block
    /// says it) and for a kind it doesn't know.
    static func actionHelp(kind: String, controlMode: String) -> String? {
        (controlMode == "remote" ? remoteActionHelp : builtInActionHelp)[kind]
    }

    // MARK: - The Shortcuts device (ADR 0020, DESIGN v2.74 E and G)

    private static let shortcutsUnavailable = "This desktop doesn’t let apps use shortcuts from the background."
    private static let shortcutsUnavailableNotice =
        "This desktop doesn’t let apps use shortcuts from the background, so they can’t be used here."

    /// The modifiers a shortcut needs, in each OS's words (an unknown
    /// platform reads as Linux, as the core does).
    private static func shortcutCommandWords(_ platform: String) -> String {
        switch platform {
        case "macos": return "⌃, ⌥ or ⌘"
        case "windows": return "Ctrl, Alt or Win"
        default: return "Ctrl, Alt or Super"
        }
    }

    /// The empty state's example: one with no refusal and no caution on its
    /// OS (⌃⌥Space is the Input Sources shortcut on many Macs; Ctrl+Alt with
    /// a letter is AltGr on Windows).
    private static func shortcutExample(_ platform: String) -> String {
        switch platform {
        case "macos": return "⌃⌥P"
        case "windows": return "Ctrl+Alt+F9"
        default: return "Ctrl+Alt+P"
        }
    }

    /// At most this many shortcuts (the core's `MAX_SHORTCUTS`).
    static let maxShortcuts = 12

    /// A shortcut's status line and its button.
    struct ShortcutStatus: Equatable {
        let text: String
        let button: String?
    }

    /// A shortcut's status line, on its card and as its row's tooltip
    /// (Tauri: `shortcutStatus`, pinned by view/shortcut-status.json).
    /// `label` is the chord's label, or the desktop's trigger once Wayland
    /// bound it; `winChord` says the chord holds Win. Nil for a claim it
    /// doesn't know.
    static func shortcutStatus(claim: String, label: String, trigger: String?, platform: String,
                               winChord: Bool) -> ShortcutStatus? {
        let line = { (text: String) in ShortcutStatus(text: text, button: nil) }
        switch claim {
        case "notMapped": return line("Give it an action to turn it on. Until then other apps keep \(label).")
        case "off": return line("Shortcuts are off. Turn them on to use \(label).")
        case "pending": return line("Turning it on…")
        case "asking": return line("Waiting for your desktop to confirm…")
        case "on": return line("On: works in any app.")
        case "taken":
            return line(platform == "windows" && winChord
                ? "Couldn't claim \(label): Windows keeps it, or another app uses it."
                : "Couldn't claim \(label): another app uses it.")
        case "failed":
            let owner = platform == "macos" ? "macOS" : platform == "windows" ? "Windows" : "your desktop"
            return line("Couldn't claim \(label): \(owner) refused it.")
        case "desktop": return line("On: your desktop set it to \(trigger ?? label).")
        case "unassigned":
            return line("Your desktop hasn't given it a key yet. Set one in your desktop's keyboard settings.")
        case "declined":
            return ShortcutStatus(text: "Your desktop didn't allow this shortcut. Ask Again shows its dialog again.",
                                  button: "Ask Again")
        case "unsupported":
            return line("PowerUp can't use this shortcut on this computer. Record it again to pick another.")
        case "layout":
            return line("Your keyboard layout has no key for \(label), so it can't be claimed. Switch to a Latin layout, or record another.")
        default: return nil
        }
    }

    /// The Shortcuts bar above the list.
    struct ShortcutBar: Equatable {
        let button: String
        let buttonDisabled: Bool
        let buttonHelp: String?
        let help: String
        let empty: String?
        let alert: String?
        let note: String?
        let hint: String?
        let notice: String?
    }

    /// The Shortcuts bar (Tauri: `shortcutBar`, pinned by
    /// view/shortcut-bar.json): Record Shortcut and its state, the help
    /// line, the empty state, a refusal while recording, the last caution,
    /// the "nothing arrived" hint after a few seconds with no key, and the
    /// secure keyboard entry notice.
    static func shortcutBar(platform: String, count: Int, recording: Bool, refusal: String?, caution: String?,
                            waited: Bool, available: Bool, secureInput: Bool) -> ShortcutBar {
        let full = !recording && count >= maxShortcuts
        let buttonHelp: String? = !available ? shortcutsUnavailable
            : full ? "PowerUp holds up to \(maxShortcuts) shortcuts. Remove one to record another." : nil
        return ShortcutBar(
            button: recording ? "Press your shortcut… (Esc cancels)" : "Record Shortcut",
            buttonDisabled: !available || full,
            buttonHelp: buttonHelp,
            help: "Needs \(shortcutCommandWords(platform)). Works in any app once it has an action.",
            empty: available && count == 0 && !recording
                ? "No shortcuts yet. Record one, like \(shortcutExample(platform)), then choose what it does." : nil,
            alert: recording ? refusal : nil,
            note: recording ? nil : caution,
            hint: recording && waited && refusal == nil
                ? "Nothing arrived? Another app or the system may already use that shortcut." : nil,
            notice: secureInput
                ? "Secure keyboard entry is on in another app, so macOS may hold your shortcuts back until it ends." : nil)
    }

    /// The Selected button card's Shortcut fields.
    struct ShortcutCard: Equatable {
        let title: String
        let row: String
        let rerecord: String
        let nameLabel: String
        let placeholder: String
        let remove: String
        let removed: String
    }

    /// The Selected button card's Shortcut fields (Tauri: `shortcutCard`,
    /// pinned by view/shortcut-card.json): titled by the name, else the
    /// chord.
    static func shortcutCard(label: String, name: String?) -> ShortcutCard {
        ShortcutCard(title: name ?? label, row: "Shortcut", rerecord: "Record Again", nameLabel: "Name",
                     placeholder: label, remove: "Remove Shortcut", removed: "Removed \(label).")
    }

    /// Settings → Devices → Keyboard: its switch row.
    struct ShortcutsRow: Equatable {
        let title: String
        let text: String
        let button: String
        let disabled: Bool
    }

    /// Settings → Devices → Keyboard: its switch row (Tauri: `shortcutsRow`,
    /// pinned by view/shortcuts-row.json).
    static func shortcutsRow(recorded: Int, on: Int, enabled: Bool, available: Bool) -> ShortcutsRow {
        let text: String
        if !available {
            text = shortcutsUnavailable
        } else if recorded == 0 {
            text = "None recorded yet."
        } else if !enabled {
            text = "\(recorded) recorded, all off."
        } else {
            text = "\(recorded) recorded, \(on) on."
        }
        return ShortcutsRow(title: "Keyboard Shortcuts", text: text, button: "Show Shortcuts", disabled: !available)
    }
}
