import Foundation

// MARK: - ControllerButton

enum ControllerButton: String, Codable, CaseIterable, Identifiable, Hashable {
    case cross, circle, square, triangle
    case dpadUp, dpadDown, dpadLeft, dpadRight
    case l1, r1, l2, r2, l3, r3
    case create      // left small button (GCExtendedGamepad.buttonOptions)
    case options     // right small button (GCExtendedGamepad.buttonMenu)
    case touchpad    // touchpad click (GCDualSenseGamepad.touchpadButton)
    case ps          // PS/home button (buttonHome) — mappable but default .none

    var id: String { rawValue }

    var displayName: String {
        switch self {
        case .cross: return "Cross (✕)"
        case .circle: return "Circle (○)"
        case .square: return "Square (□)"
        case .triangle: return "Triangle (△)"
        case .dpadUp: return "D-Pad Up"
        case .dpadDown: return "D-Pad Down"
        case .dpadLeft: return "D-Pad Left"
        case .dpadRight: return "D-Pad Right"
        case .l1: return "L1 Bumper"
        case .r1: return "R1 Bumper"
        case .l2: return "L2 Trigger"
        case .r2: return "R2 Trigger"
        case .l3: return "L3 (Left Stick Click)"
        case .r3: return "R3 (Right Stick Click)"
        case .create: return "Create"
        case .options: return "Options"
        case .touchpad: return "Touchpad"
        case .ps: return "PS Button"
        }
    }

    var symbolName: String {
        switch self {
        case .cross: return "xmark.circle"
        case .circle: return "circle.circle"
        case .square: return "square.circle"
        case .triangle: return "triangle.circle"
        case .dpadUp: return "dpad.up.filled"
        case .dpadDown: return "dpad.down.filled"
        case .dpadLeft: return "dpad.left.filled"
        case .dpadRight: return "dpad.right.filled"
        case .l1: return "l1.button.roundedbottom.horizontal"
        case .r1: return "r1.button.roundedbottom.horizontal"
        case .l2: return "l2.button.roundedtop.horizontal"
        case .r2: return "r2.button.roundedtop.horizontal"
        case .l3: return "l3.button.horizontal"
        case .r3: return "r3.button.horizontal"
        case .create: return "plus.rectangle"
        case .options: return "line.3.horizontal"
        case .touchpad: return "rectangle.and.hand.point.up.left"
        case .ps: return "playstation.logo"
        }
    }
}

// MARK: - Action

/// A plain value: the Rust core reads actions (slice 2.2) and, since slice
/// 2.5, writes them into config.json too (`mapping/action-shape.json`).
enum Action: Hashable {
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
    case cycleModel               // step config.model through config.modelCycle (live via set_model)
    case cycleEffort              // step config.effort through the fixed effort cycle (restart + resume)
    case cyclePermissionMode      // step config.permissionMode through the fixed cycle (live)
    case cycleProject             // step config.projectDir through recentProjectDirs (own session each)
    case cycleFocus               // remote mode: step read-back focus through active sessions
    case pushToTalkDraft          // hold to dictate into the prompt box; nothing is sent
    case sendDraft                // send whatever the prompt box currently holds
    case toggleControlMode        // flip config.controlMode between "builtin" and "remote"

    var displayName: String {
        switch self {
        case .none: return "None"
        case .pushToTalk: return "Push to Talk"
        case .sendPrompt: return "Send Prompt…"
        case .approve: return "Approve (Yes)"
        case .reject: return "Reject (No)"
        case .interrupt: return "Interrupt"
        case .stopSpeaking: return "Stop Speaking"
        case .replayLastReply: return "Replay Last Reply"
        case .toggleTTS: return "Toggle Speech"
        case .newSession: return "New Session"
        case .showWindow: return "Show Window"
        case .cycleModel: return "Cycle Model"
        case .cycleEffort: return "Cycle Effort"
        case .cyclePermissionMode: return "Cycle Permission Mode"
        case .cycleProject: return "Cycle Project"
        case .cycleFocus: return "Cycle Session Focus"
        case .pushToTalkDraft: return "Dictate to Prompt Box"
        case .sendDraft: return "Send Prompt Box"
        case .toggleControlMode: return "Toggle Built-in / Remote"
        }
    }

    /// Actions that record while the button is held and finish on release.
    /// Everything else fires once, on the way down. The rule lives in the
    /// Rust core (`powerup-core` `Action::is_hold`).
    var isHoldAction: Bool { CoreBridge.isHold(self) }
}

/// The pre-v2.7 spelling of `Action`. Kept for one release so an out-of-tree
/// caller (a fork, a plugin) gets a warning instead of a source break; the
/// vocabulary is `Action` everywhere (DESIGN.md v2.7 addendum, §A). Deleted in
/// the release after this one.
@available(*, deprecated, message: "Renamed to Action in DESIGN v2.7; this alias is deleted in the release after.")
typealias ControllerAction = Action

// MARK: - Device profiles (ADR 0006)

/// One control on a device, described as data. String ids are the stable
/// identity, so profiles can cross the wire (protocol device registration),
/// live in bundled JSON files (HID profiles), and be consumed by non-Swift
/// cores — never Swift enum cases.
struct ControlDescriptor: Codable, Equatable, Hashable, Identifiable {
    /// The kinds a control can have. v2.7 dropped `hold`: whether an action
    /// holds is a property of the action (`Action.isHoldAction`), never of the
    /// control.
    enum Kind: String, Codable {
        case button, axis, key

        /// A profile written before v2.7 may carry the obsolete `"hold"`
        /// value; it reads as a button rather than failing the profile, and
        /// encoding goes through the raw value, which no longer has `hold`.
        /// The rule lives in the Rust core (`ControlKind::from_wire`).
        init(from decoder: Decoder) throws {
            let container = try decoder.singleValueContainer()
            let raw = try container.decode(String.self)
            guard let kind = CoreBridge.controlKind(wireName: raw) else {
                throw DecodingError.dataCorruptedError(
                    in: container,
                    debugDescription: "Unknown control kind \"\(raw)\"")
            }
            self = kind
        }

        func encode(to encoder: Encoder) throws {
            var container = encoder.singleValueContainer()
            try container.encode(rawValue)
        }
    }

    let id: String
    var kind: Kind
    var displayName: String
    var symbolName: String
}

/// A device described as data: identity plus its controls. Three profiles
/// are built in (DESIGN v2.19): the DualSense, the Xbox pad and a neutral
/// generic gamepad; HID and virtual devices add theirs as data later.
struct DeviceProfile: Codable, Equatable, Identifiable {
    let id: String
    var displayName: String
    var controls: [ControlDescriptor]

    static let dualSenseID = "dualsense"

    /// The built-in profile carrying today's DualSense controls, from the
    /// Rust core (`profile::dualsense_profile`). Its descriptors mirror
    /// `ControllerButton`'s display metadata, which DeviceProfileTests pins,
    /// so the serialized profile and the Swift enum can never disagree. A
    /// failed core call leaves a profile with no controls, which
    /// `testDualSenseIDMatchesTheCore` catches.
    static let dualSense = CoreBridge.dualSenseProfile()
        ?? DeviceProfile(id: dualSenseID, displayName: "DualSense", controls: [])

    static let xboxID = "xbox"
    static let genericGamepadID = "generic-gamepad"
    static let keyboardID = "keyboard"
    static let mediaKeysID = "media-keys"
    /// The Shortcuts device (ADR 0020): its controls are the shortcuts the
    /// person records, so it is not a built-in profile and has no picture.
    static let shortcutsID = "shortcuts"

    /// The built-in gamepad profiles, DualSense first: what a controller in
    /// the Controller slot can be.
    static let gamepadIDs = [dualSenseID, xboxID, genericGamepadID]

    /// Every built-in profile id: the gamepads, then the keyboard (F13–F24)
    /// and the media keys, which sit beside the slot (DESIGN v2.21).
    static let builtInIDs = gamepadIDs + [keyboardID, mediaKeysID]

    /// The built-in profile with this id, from the Rust core
    /// (`profile::built_in_profile`); nil for any other id. Ids are compared
    /// exactly.
    static func builtIn(id: String) -> DeviceProfile? {
        CoreBridge.builtInProfile(id: id)
    }

    /// The built-in profiles, read from the core once.
    static let xbox = builtIn(id: xboxID)
        ?? DeviceProfile(id: xboxID, displayName: "Xbox Controller", controls: [])
    static let genericGamepad = builtIn(id: genericGamepadID)
        ?? DeviceProfile(id: genericGamepadID, displayName: "Gamepad", controls: [])

    /// The profile the window and Settings show for `profileID`: the cached
    /// built-in one, or the DualSense for any other id (the slot empty, a
    /// profile this build does not know).
    /// Profiles registered devices brought over the protocol (DESIGN v2.26),
    /// so the window can name their controls. Kept after the device leaves:
    /// the same script brings the same profile back.
    static let registered = RegisteredProfiles()

    static func shown(forProfileID profileID: String?) -> DeviceProfile {
        if let profileID, let profile = registered[profileID] {
            return profile
        }
        switch profileID {
        case xboxID: return xbox
        case genericGamepadID: return genericGamepad
        case keyboardID: return keyboard
        case mediaKeysID: return mediaKeys
        default: return dualSense
        }
    }

    static let keyboard = builtIn(id: keyboardID)
        ?? DeviceProfile(id: keyboardID, displayName: "Keyboard (F13–F24)", controls: [])
    static let mediaKeys = builtIn(id: mediaKeysID)
        ?? DeviceProfile(id: mediaKeysID, displayName: "Media Keys", controls: [])
}

extension DeviceProfile {
    /// The Shortcuts device's profile for a list (the core's
    /// `shortcuts_profile`): one key control per shortcut, named by its
    /// name or its label. Built each time; there is nothing to cache.
    static func shortcuts(_ list: [RecordedShortcut]) -> DeviceProfile {
        CoreBridge.shortcutsProfile(list)
            ?? DeviceProfile(id: shortcutsID, displayName: "Shortcuts", controls: [])
    }

    /// `shown(forProfileID:)`, with the Shortcuts device built from the
    /// config's shortcuts.
    static func shown(forProfileID profileID: String?, config: AppConfig) -> DeviceProfile {
        profileID == shortcutsID ? shortcuts(config.keyboardShortcuts) : shown(forProfileID: profileID)
    }
}

/// The profiles registered devices brought, by id; safe from any thread.
final class RegisteredProfiles: @unchecked Sendable {
    private let lock = NSLock()
    private var profiles: [String: DeviceProfile] = [:]

    subscript(id: String) -> DeviceProfile? {
        get { lock.lock(); defer { lock.unlock() }; return profiles[id] }
        set { lock.lock(); defer { lock.unlock() }; profiles[id] = newValue }
    }
}

extension ControlDescriptor {
    /// False for F21–F24, which macOS has no key codes for: a keyboard that
    /// sends them reaches PowerUp only on Windows and Linux (DESIGN v2.22).
    var isReachableOnMac: Bool {
        !["f21", "f22", "f23", "f24"].contains(id)
    }
}

/// controlId → action; stored per profile id in `AppConfig.deviceMappings`.
typealias DeviceMapping = [String: Action]

/// One shortcut recorded on the Shortcuts device (ADR 0020, DESIGN v2.74):
/// a control whose id stays across a rename and a re-record. The rules
/// (labels, the check, the list edits) are the core's, through
/// `CoreBridgeShortcuts.swift`. Not `KeyboardShortcut`, which is SwiftUI's.
struct RecordedShortcut: Equatable, Hashable, Identifiable {
    var id: String
    var name: String?
    /// `ctrl`, `alt`, `shift`, `meta`, in that order.
    var modifiers: [String]
    /// The key's W3C `KeyboardEvent.code` (`KeyP`, `Space`, `F5`).
    var key: String
    /// Goes up on each re-record to a new chord.
    var generation: UInt32 = 1
}

// MARK: - AppConfig

struct AppConfig: Equatable {
    var projectDir: String?               // absolute path of the coding project; nil = not chosen
    var model: String                     // "default" | "sonnet" | "opus" | "haiku" | "fable"
    var permissionMode: String            // "acceptEdits" (default) | "default" | "plan" | "bypassPermissions"
    var claudePath: String?               // manual override of the claude binary path
    var lastSessionID: String?            // for --resume across app launches
    var ttsEnabled: Bool
    var ttsRate: Float                    // AVSpeechUtterance rate; default 0.5, AVSpeechUtteranceDefaultSpeechRate
    var ttsVoiceID: String?               // AVSpeechSynthesisVoice identifier; nil = best available en voice
    var maxSpokenChars: Int               // cap spoken reply length; 0 = no limit; default 1500
    var speakSummaries: Bool              // long replies: speak a model-written 1-2 sentence conclusion; default false
    var summaryModel: String              // alias for the summary model; default "haiku"
    var localeID: String                  // STT locale; default "en-US"
    var onDeviceRecognition: Bool         // default false
    var audioInputUID: String?            // STT microphone device UID; nil = system default
    var audioOutputUID: String?           // TTS output device UID; nil = system default
    /// The Claude Code settings folder the hooks go into; nil means
    /// Claude Code's home folder, ~/.claude (DESIGN v2.71). Only an absolute
    /// folder counts; HookInstaller.settingsURL(folder:) resolves it.
    var claudeConfigDir: String? = nil
    var controllerDeviceID: String?       // Controller slot pin; nil = Automatic (DESIGN v2.7 B)
    /// The profile picked by hand for a controller, by its controller
    /// device id (the id `controllerDeviceID` stores); a controller not
    /// here is Automatic (DESIGN v2.61 C). Written only when not empty.
    var controllerProfiles: [String: String] = [:]
    var hapticsEnabled: Bool              // default true
    var lightEnabled: Bool                // default true
    /// F13–F24 from any keyboard, pedal or macropad, beside the Controller
    /// slot (DESIGN v2.21/v2.22); off by default, written only when on.
    var keyboardKeysEnabled: Bool = false
    /// The media keys, taken from other apps while on; off by default.
    var mediaKeysEnabled: Bool = false
    /// The Shortcuts device's recorded shortcuts, in recording order (ADR
    /// 0020, DESIGN v2.74 A); written only when not empty.
    var keyboardShortcuts: [RecordedShortcut] = []
    /// The Shortcuts switch; on by default, written only when off.
    var keyboardShortcutsEnabled: Bool = true
    /// The n the next shortcut id may start from (`shortcut-<n>`), so an id
    /// is never reused; written only when above 1.
    var keyboardShortcutsNextID: UInt32 = 1
    var effort: String                    // "default" (omit the flag) | "low" | "medium" | "high" | "xhigh"
    var modelCycle: [String]              // aliases the Cycle Model button steps through

    // MARK: Harness selection (M3)

    var harnessKind: String               // "claude" (built-in stream-json, default) | "acp"
    var acpAgent: String                  // "opencode" (default) | "claudeBridge" | "custom"
    var acpCustomCommand: String          // space-separated command line for acpAgent == "custom"

    // MARK: Remote control (v1.4)

    var controlMode: String               // "builtin" (PowerUp runs claude) | "remote" (drive an existing session)
    var remoteTargetKind: String          // "cmux" | "frontmost" | "app"
    var remoteCmuxWorkspace: String?      // e.g. "workspace:11"; nil = the currently selected workspace
    var remoteCmuxSurface: String?        // optional surface ref inside the workspace; nil = the default one
    var remoteAppBundleID: String?        // target application for remoteTargetKind "app"
    var remoteCmuxPassword: String?       // cmux socket password (Automation → Password mode); nil = none
    var remoteAutoSubmit: Bool            // press Enter after typing text into the target
    var listenerPort: Int                 // local read-back listener port (127.0.0.1 only)
    var listenerToken: String             // shared secret the Claude Code hook sends back; never empty in practice

    // MARK: Multiple conversations (several folders)

    var recentProjectDirs: [String]       // most-recent-first, capped; Cycle Project steps through it
    /// Registered-device profile ids the person let start the microphone
    /// (DESIGN v2.26); sorted, written only when not empty.
    var trustedDeviceProfiles: [String] = []
    /// Plugins the person turned off, as `<kind>:<id>` keys (DESIGN v2.28);
    /// pickers hide them. Sorted, written only when not empty.
    var disabledPlugins: [String] = []
    var sessionIDsByProject: [String: String]  // project path -> resumable session id

    /// The mapping truth: profile id → (control id → action). The DualSense
    /// lives under `DeviceProfile.dualSenseID`; future devices add their own
    /// entries without touching this shape (ADR 0006).
    var deviceMappings: [String: DeviceMapping]

    /// Compatibility view of the DualSense profile's mapping, keyed by the
    /// enum. Reads and writes route to `deviceMappings`, so there is exactly
    /// one source of truth and every existing call site keeps working.
    var mapping: [ControllerButton: Action] {
        get {
            var out: [ControllerButton: Action] = [:]
            for (controlID, action) in deviceMappings[DeviceProfile.dualSenseID] ?? [:] {
                if let button = ControllerButton(rawValue: controlID) { out[button] = action }
            }
            return out
        }
        set {
            // Merge, don't replace: enum-keyed writes carry full button
            // semantics (a button absent from newValue is unmapped), but
            // control ids that aren't buttons (a future axis, a hand-added
            // entry) must survive a bridge edit untouched.
            var merged = deviceMappings[DeviceProfile.dualSenseID] ?? [:]
            for key in merged.keys where ControllerButton(rawValue: key) != nil {
                merged.removeValue(forKey: key)
            }
            for (button, action) in newValue { merged[button.rawValue] = action }
            deviceMappings[DeviceProfile.dualSenseID] = merged
        }
    }

    /// The action mapped to (profile, control); `.none` when unmapped. The
    /// single resolution point every input surface routes through; the rule
    /// lives in the Rust core (`mapping::resolve_action_or_default`): an
    /// Xbox or generic pad with nothing stored uses its built-in layout
    /// (DESIGN v2.20).
    func action(onProfile profileID: String, control controlID: String) -> Action {
        CoreBridge.actionOrDefault(in: deviceMappings, profileID: profileID, controlID: controlID)
    }

    /// The mapping a profile's presses resolve against: what is stored, or —
    /// for a built-in profile other than the DualSense with nothing stored —
    /// its built-in layout, the same fallback `action(onProfile:control:)`
    /// makes. What the Buttons editor shows.
    func effectiveMapping(forProfile profileID: String) -> DeviceMapping {
        if let stored = deviceMappings[profileID] { return stored }
        guard profileID != DeviceProfile.dualSenseID else { return [:] }
        return AppConfig.defaultMapping(forProfile: profileID) ?? [:]
    }

    /// `effectiveMapping(forProfile:)` for a profile that brings its own
    /// layout (a profile file's `defaultMapping`, DESIGN v2.61 D): the
    /// whole stored mapping, else the whole `fallback`; never a mix, as the
    /// Windows and Linux app's `effective_mapping_with` (v2.60 D).
    func effectiveMapping(forProfile profileID: String, fallback: DeviceMapping?) -> DeviceMapping {
        guard let fallback else { return effectiveMapping(forProfile: profileID) }
        return deviceMappings[profileID] ?? fallback
    }

    /// Binds one control of one profile. The first edit of a profile that had
    /// nothing stored saves its whole effective mapping first, so the other
    /// controls keep the layout they showed instead of becoming unbound.
    /// `fallback` is a profile file's default layout, which seeds that edit.
    mutating func setAction(_ action: Action, onProfile profileID: String,
                            control controlID: String, fallback: DeviceMapping? = nil) {
        var mapping = effectiveMapping(forProfile: profileID, fallback: fallback)
        mapping[controlID] = action
        deviceMappings[profileID] = mapping
    }

    // MARK: Fixed option sets

    /// Aliases a fresh config cycles through with the Cycle Model action
    /// (the core's list, DESIGN v2.12).
    static let defaultModelCycle: [String] = CoreBridge.defaultModelCycle()

    /// Every value the effort setting can take (`default` = don't pass `--effort`).
    /// "max" is surfaced as **Ultra**: maximum CLI effort plus dynamic
    /// multi-agent workflows (the `ultracode` prompt keyword) — verified live:
    /// `claude -p --effort max` is accepted by the CLI.
    static let effortOptions: [String] = ["default", "low", "medium", "high", "xhigh", "max"]

    /// Cycle order for the Cycle Effort action — "default" is not part of it
    /// (HK-009). The session rules step through it in the core.
    static let effortCycle: [String] = CoreBridge.effortCycle()

    /// Human name for an effort value ("max" reads as Ultra everywhere).
    static func effortDisplayName(_ effort: String) -> String {
        CoreBridge.effortDisplayName(effort)
    }

    /// Cycle order for the Cycle Permission Mode action. `bypassPermissions` is
    /// deliberately excluded: a stray button press must never turn on
    /// auto-approve-everything (it stays available in Settings; HK-008).
    static let permissionModeCycle: [String] = CoreBridge.permissionModeCycle()

    /// The fixed vocabularies come from the core (`config` module), so a new
    /// value is added once; the literals are the fallback for a core that
    /// fails, pinned equal to the core's by AppConfigTests.
    private static let vocabulary = CoreBridge.configVocabulary()

    /// Where controller and voice input is delivered.
    static let controlModeOptions: [String] = vocabulary?.controlModes ?? ["builtin", "remote"]

    /// Which adapter runs the built-in session.
    static let harnessKindOptions: [String] = vocabulary?.harnessKinds ?? ["claude", "acp"]

    /// Preset agents the ACP adapter can spawn (plus a custom command).
    static let acpAgentOptions: [String] = vocabulary?.acpAgents
        ?? ["opencode", "claudeBridge", "codexBridge", "custom"]

    static func acpAgentDisplayName(_ agent: String) -> String {
        CoreBridge.acpAgentDisplayName(agent)
    }

    /// How remote mode reaches the session it drives. cmux (socket, no
    /// permission) comes first; the two keystroke-injection kinds follow.
    static let remoteTargetKinds: [String] = vocabulary?.remoteTargetKinds ?? ["cmux", "app", "frontmost"]

    /// Human label for a `remoteTargetKind`, used by the Settings picker.
    static func remoteTargetKindDisplayName(_ kind: String) -> String {
        switch kind {
        case "cmux": return "cmux (no permission needed)"
        case "app": return "Terminal / specific app"
        case "frontmost": return "Frontmost app"
        default: return kind
        }
    }

    /// Common terminal / cmux app bundle ids, offered as quick-picks for the
    /// "app" injection target and used to name an app in friendly error text.
    /// cmux is listed for naming, but the "cmux" kind (socket, no permission)
    /// is the right way to target it — the Settings UI steers users there.
    static let knownTerminalApps: [(name: String, bundleID: String)] = [
        ("cmux", "com.cmuxterm.app"),
        ("Terminal", "com.apple.Terminal"),
        ("iTerm2", "com.googlecode.iterm2"),
        ("Ghostty", "com.mitchellh.ghostty"),
        ("WezTerm", "com.github.wez.wezterm"),
        ("Warp", "dev.warp.Warp-Stable"),
        ("Alacritty", "org.alacritty"),
    ]

    /// Port the hook read-back listener binds on 127.0.0.1 by default.
    static let defaultListenerPort: Int = 48738

    /// Every setting at its default. The defaults are the core's
    /// (`AppConfig::default`), the same on every OS.
    static func defaultConfig() -> AppConfig {
        CoreBridge.defaultConfig() ?? coreUnavailableDefaults
    }

    /// Today's defaults as a literal, for a core that fails (it never does
    /// on this call); AppConfigTests pins it equal to the core's.
    static let coreUnavailableDefaults: AppConfig = {
        AppConfig(
            projectDir: nil,
            model: "default",
            permissionMode: "acceptEdits",
            claudePath: nil,
            lastSessionID: nil,
            ttsEnabled: true,
            ttsRate: 0.5,
            ttsVoiceID: nil,
            maxSpokenChars: 1500,
            speakSummaries: false,
            summaryModel: "haiku",
            localeID: "en-US",
            onDeviceRecognition: false,
            audioInputUID: nil,
            audioOutputUID: nil,
            controllerDeviceID: nil,
            hapticsEnabled: true,
            lightEnabled: true,
            effort: "default",
            modelCycle: ["sonnet", "opus", "haiku", "fable"],
            harnessKind: "claude",
            acpAgent: "opencode",
            acpCustomCommand: "",
            controlMode: "builtin",
            remoteTargetKind: "cmux",
            remoteCmuxWorkspace: nil,
            remoteCmuxSurface: nil,
            remoteAppBundleID: nil,
            remoteCmuxPassword: nil,
            remoteAutoSubmit: true,
            listenerPort: defaultListenerPort,
            // Filled in by ConfigStore on first launch (it never leaves an empty
            // token behind), so the listener always has a secret to check.
            listenerToken: "",
            recentProjectDirs: [],
            sessionIDsByProject: [:],
            deviceMappings: defaultDeviceMappings()
        )
    }()

    /// The stored default: the DualSense profile carrying the v1.3 layout
    /// keyed by control id. The table lives in the Rust core
    /// (`mapping::default_mapping`).
    static func defaultDeviceMappings() -> [String: DeviceMapping] {
        CoreBridge.defaultDeviceMappings()
    }

    /// The default layout of the built-in profile `profileID`, every control
    /// listed, none included (`mapping::built_in_default_mapping`); nil for
    /// an id that is not built in.
    static func defaultMapping(forProfile profileID: String) -> DeviceMapping? {
        CoreBridge.builtInDefaultMapping(profileID: profileID)
    }

    /// The default DualSense layout, keyed by the enum for the Settings editor.
    static func defaultMapping() -> [ControllerButton: Action] {
        var out: [ControllerButton: Action] = [:]
        for (controlID, action) in defaultDeviceMappings()[DeviceProfile.dualSenseID] ?? [:] {
            if let button = ControllerButton(rawValue: controlID) { out[button] = action }
        }
        return out
    }
}

// MARK: - Reading and writing config.json

/// Why a config.json could not be read or written.
enum ConfigFileError: Error, Equatable {
    /// Not a config the app can read (ConfigStore moves it aside).
    case corrupt
    /// The core failed; never seen in practice, and never taken for a
    /// corrupt file.
    case coreUnavailable
}

extension AppConfig {
    /// config.json's bytes as the app reads them: the core's reading, every
    /// key optional and tolerant (DESIGN v2.14, `config/round-trip.json`).
    /// The file's own decisions (moving a corrupt file aside, the
    /// pre-profiles copy) are ConfigStore's.
    static func decoded(from data: Data) throws -> AppConfig {
        switch CoreBridge.loadConfig(data) {
        case .loaded(let config, _)?: return config
        case .corrupt?: throw ConfigFileError.corrupt
        case nil: throw ConfigFileError.coreUnavailable
        }
    }
}

// MARK: - AppStatus

enum AppStatus: Equatable {
    case noController      // light: off (0,0,0) — or dim white
    case idle              // light: green  (0.0, 1.0, 0.2)
    case listening         // light: red    (1.0, 0.0, 0.0)
    case thinking          // light: amber  (1.0, 0.45, 0.0)
    case speaking          // light: purple (0.55, 0.0, 1.0)

    var label: String {
        switch self {
        case .noController: return "No Controller"
        case .idle: return "Ready"
        case .listening: return "Listening…"
        case .thinking: return "Claude is working…"
        case .speaking: return "Speaking"
        }
    }
}

// MARK: - TranscriptEntry

/// One transcript line. Stored as JSON Lines by `TranscriptStore`, whose
/// line format the Rust core owns (DESIGN v2.14).
struct TranscriptEntry: Identifiable, Equatable {
    enum Kind: String, Equatable { case user, assistant, tool, system, error }

    let id: UUID
    let kind: Kind
    var text: String
    let date: Date

    init(kind: Kind, text: String) {
        self.init(id: UUID(), kind: kind, text: text, date: Date())
    }

    /// An entry as it was stored: a transcript line read back from disk.
    init(id: UUID, kind: Kind, text: String, date: Date) {
        self.id = id
        self.kind = kind
        self.text = text
        self.date = date
    }
}

// MARK: - ClaudeState

enum ClaudeState: Equatable { case stopped, starting, ready, working }

// MARK: - ClaudeEvent

/// What one line of the claude CLI's stream-json output means, as the Rust
/// core's parser reports it (DESIGN v2.12). The parse-level conversion type:
/// `ClaudeService` feeds these to the core's adapter, which turns them into
/// `HarnessEvent`s; the parser tests and `HarnessEvent.from` read them too.
enum ClaudeEvent: Equatable {
    case ready(sessionID: String, model: String)         // system/init parsed
    case textDelta(String)                               // stream_event text_delta
    case assistantMessage(String)                        // joined text blocks of an assistant message
    case toolUse(name: String, detail: String)           // e.g. ("Edit", "src/main.py")
    case turnCompleted(resultText: String?, costUSD: Double?, isError: Bool, subtype: String)
    /// Answer to a control_request we sent: action is the subtype
    /// ("interrupt" | "set_model" | "set_permission_mode"), `detail` carries the
    /// CLI's error text when `ok` is false and is empty otherwise. `value` is
    /// the value that request asked for (the model alias / permission mode;
    /// nil for interrupt), so an ack identifies exactly what was confirmed or
    /// rejected even with several requests in flight.
    case controlResult(action: String, ok: Bool, detail: String, value: String?)
    case processError(String)                            // stderr content / spawn failure
    case terminated(exitCode: Int32)
}
