import Foundation
import os
import PowerUpCore

/// The Rust core's bridge as the app sees it (ADR 0012, DESIGN v2.11,
/// v2.12). This file and the `CoreBridge*.swift` files beside it are the
/// only app files that import `PowerUpCore`: the generated types are
/// named `CoreAction`, `CoreIntent`, … and spelled the uniffi way
/// (`toggleTts`, `profileId`), so they stay behind these wrappers and the
/// app keeps its own `Action`, `Intent` and friends as thin conversions.
///
/// The functions here are synchronous, pure and safe from any thread; the
/// objects of slice 2.3 say where they may be called. A bridge error
/// is a core bug — the core never fails on these inputs — so each wrapper
/// logs it (subsystem `com.powerup.claudepad`, category `core`) and returns
/// the inert answer instead of throwing into the app.
enum CoreBridge {
    /// The launch check's outcome, as logged.
    enum Status: Equatable {
        case answering
        case failed(String)
    }

    static let log = Logger(subsystem: "com.powerup.claudepad", category: "core")

    static func check() -> Status {
        do {
            return try probeEcho(text: "ping") == "ping" ? .answering : .failed("echo mismatch")
        } catch {
            return .failed("\(error)")
        }
    }

    /// Logs the launch check under the app's subsystem, category `core`.
    static func logStatus() {
        switch check() {
        case .answering: log.notice("Rust core linked and answering")
        case .failed(let reason): log.error("Rust core linked but failed: \(reason, privacy: .public)")
        }
    }

    // MARK: - The mapping layer (slice 2.2)
    //
    // Generated functions share names with these wrappers, so every call is
    // written `PowerUpCore.…`: unqualified, it would resolve to the wrapper
    // and recurse.

    /// The intent `action` produces for a press or a release
    /// (`powerup-core` `intent::intent_for`); nil when the core fails.
    static func intent(for action: Action, phase: ControlPhase) -> Intent? {
        call("intentForAction", fallback: nil) {
            try PowerUpCore.intentForAction(action: action.core, phase: phase.core).map(Intent.init)
        }
    }

    /// Whether `action` records while held; false when the core fails.
    static func isHold(_ action: Action) -> Bool {
        call("actionIsHold", fallback: false) {
            try PowerUpCore.actionIsHold(action: action.core)
        }
    }

    /// The compact JSON the core writes for `action`, byte for byte what
    /// `JSONEncoder` with `.sortedKeys` writes; nil when the core fails.
    static func wireJSON(of action: Action) -> String? {
        call("actionWireJson", fallback: nil) {
            try PowerUpCore.actionWireJson(action: action.core)
        }
    }

    /// The action mapped to (profile, control); `.none` when unmapped or
    /// when the core fails.
    static func action(in deviceMappings: [String: DeviceMapping],
                       profileID: String, controlID: String) -> Action {
        call("resolveAction", fallback: Action.none) {
            Action(try PowerUpCore.resolveAction(deviceMappings: deviceMappings.core,
                                                 profileId: profileID, controlId: controlID))
        }
    }

    /// The shipped mappings; empty when the core fails.
    static func defaultDeviceMappings() -> [String: DeviceMapping] {
        call("defaultDeviceMappings", fallback: [:]) {
            [String: DeviceMapping](core: try PowerUpCore.defaultDeviceMappings())
        }
    }

    /// The kind a profile file's string reads as (the pre-v2.7 `hold` reads
    /// as a button); nil for anything else or when the core fails.
    static func controlKind(wireName: String) -> ControlDescriptor.Kind? {
        call("controlKindFromWire", fallback: nil) {
            try PowerUpCore.controlKindFromWire(name: wireName).map(ControlDescriptor.Kind.init)
        }
    }

    /// The built-in DualSense profile; nil when the core fails.
    static func dualSenseProfile() -> DeviceProfile? {
        call("dualsenseProfile", fallback: nil) {
            DeviceProfile(try PowerUpCore.dualsenseProfile())
        }
    }

    /// The control a standard gamepad element (`south`, `left-trigger`,
    /// `guide`, …) is on the built-in profile `profileID` (DESIGN v2.20); nil
    /// when the profile has no such control, or when the core fails.
    static func control(forElement element: String, profileID: String) -> String? {
        call("controlForElement", fallback: nil) {
            try PowerUpCore.controlForElement(profileId: profileID, element: element)
        }
    }

    /// The action mapped to (profile, control), an Xbox or generic pad with
    /// nothing stored falling back to its built-in layout (DESIGN v2.20);
    /// `.none` when unmapped or when the core fails.
    static func actionOrDefault(in deviceMappings: [String: DeviceMapping],
                                profileID: String, controlID: String) -> Action {
        call("resolveActionOrDefault", fallback: Action.none) {
            Action(try PowerUpCore.resolveActionOrDefault(deviceMappings: deviceMappings.core,
                                                          profileId: profileID,
                                                          controlId: controlID))
        }
    }

    // MARK: - Keys (DESIGN v2.21)

    /// One key event from the keyboard or media-keys profile, named by its
    /// control id (`f13`, `play-pause`).
    struct KeyEvent: Equatable {
        var key: String
        var down: Bool
        var isRepeat: Bool = false
        var hasCommandModifier: Bool = false
    }

    /// The keys of one profile held right now, in press order. A value the
    /// caller keeps and passes back, like the hold tracker's state.
    struct KeyState: Equatable {
        var held: [String] = []
    }

    /// What one key event does (`keys::KeyState::step`): the state to keep
    /// and the control phase for the hold rule, or nil. A core failure keeps
    /// the state and yields nothing.
    typealias KeyStep = (state: KeyState, phase: (control: String, phase: ControlPhase)?)

    static func keyStep(profileID: String, state: KeyState, event: KeyEvent) -> KeyStep {
        let unchanged: KeyStep = (state, nil)
        return call("keyStep", fallback: unchanged) { () -> KeyStep in
            let step = try PowerUpCore.keyStep(
                profileId: profileID,
                state: CoreKeyState(held: state.held),
                event: CoreKeyEvent(key: event.key, down: event.down, isRepeat: event.isRepeat,
                                    hasCommandModifier: event.hasCommandModifier))
            let next = KeyState(held: step.state.held)
            guard let control = step.control, let phase = step.phase else { return (next, nil) }
            return (next, (control: control, phase: phase == .began ? ControlPhase.began : .ended))
        }
    }

    /// The releases to deliver when the key source stops, in press order;
    /// empty when the core fails.
    static func keyReleaseAll(_ state: KeyState) -> [String] {
        call("keyReleaseAll", fallback: []) {
            try PowerUpCore.keyReleaseAll(state: CoreKeyState(held: state.held))
        }
    }

    /// The built-in profile with this id (DESIGN v2.19); nil for any other
    /// id, or when the core fails.
    static func builtInProfile(id: String) -> DeviceProfile? {
        call("builtInProfile", fallback: nil) {
            try PowerUpCore.builtInProfile(profileId: id).map(DeviceProfile.init)
        }
    }

    /// The picture of the built-in profile with this id (DESIGN v2.73,
    /// `picture::built_in_picture`); nil for any other id, or when the core
    /// fails, so the editor shows the list. Read once through
    /// `ProfilePicture.builtIn(forProfileID:)`.
    static func builtInPicture(profileID: String) -> ProfilePicture? {
        call("builtInPicture", fallback: nil) {
            try PowerUpCore.builtInPicture(profileId: profileID).map(ProfilePicture.init)
        }
    }

    /// The default layout of the built-in profile with this id, every
    /// control listed (DESIGN v2.19); nil for any other id, or when the core
    /// fails.
    static func builtInDefaultMapping(profileID: String) -> DeviceMapping? {
        call("builtInDefaultMapping", fallback: nil) {
            try PowerUpCore.builtInDefaultMapping(profileId: profileID)?.mapValues(Action.init)
        }
    }

    // MARK: - The device layer (slice 2.2)

    /// The controller that fills the Controller slot
    /// (`powerup-core` `slots::select_active_controller`); nil when the slot
    /// is empty or when the core fails.
    static func activeController(mostRecentlyConnectedFirst: [ConnectedController],
                                 pinnedID: String?) -> ConnectedController? {
        call("selectActiveController", fallback: nil) {
            try PowerUpCore.selectActiveController(
                mostRecentlyConnectedFirst: mostRecentlyConnectedFirst.map(\.core),
                pinnedId: pinnedID
            ).map(ConnectedController.init)
        }
    }

    /// The id and picker name of a controller that just connected
    /// (`powerup-core` `slots::connection_identity`, HK-015). Off the core,
    /// the rule's first answer, so a failing core still names the pad.
    nonisolated static func connectionIdentity(kind: String, name: String,
                                               taken: Set<String>) -> (id: String, displayName: String) {
        call("connectionIdentity", fallback: ("\(kind)/\(name)", name)) {
            let identity = try PowerUpCore.connectionIdentity(kind: kind, name: name, taken: Array(taken))
            return (identity.id, identity.displayName)
        }
    }

    /// One input through the hold rule (`powerup-core` `hold::HoldState::step`):
    /// the owner to keep and the effect to apply. When the core fails the
    /// owner is kept and the input is ignored.
    static func holdStep(owner: String?, action: Action, control: String, phase: ControlPhase,
                         toggleCaptureActive: Bool) -> (owner: String?, effect: HoldEffect) {
        call("holdTrackerStep", fallback: (owner, HoldEffect.ignore)) {
            let step = try PowerUpCore.holdTrackerStep(state: CoreHoldState(owner: owner),
                                                       action: action.core, controlId: control,
                                                       phase: phase.core,
                                                       toggleCaptureActive: toggleCaptureActive)
            return (step.state.owner, HoldEffect(step.effect))
        }
    }

    /// Ends a hold the active controller owns (`hold::HoldState::release_all`).
    /// When the core fails the owner is kept and nothing happens.
    static func holdReleaseAll(owner: String?) -> (owner: String?, effect: HoldEffect) {
        call("holdTrackerReleaseAll", fallback: (owner, HoldEffect.ignore)) {
            let step = try PowerUpCore.holdTrackerReleaseAll(state: CoreHoldState(owner: owner))
            return (step.state.owner, HoldEffect(step.effect))
        }
    }

    /// One input in the Buttons editor's test mode (`powerup-core`
    /// `hold::TestModeState::step`, DESIGN v2.55): the test owner and the ids
    /// down to keep, and the effect the press would have had. It is reported,
    /// never applied. When the core fails the state is kept and the effect
    /// is `.ignore`.
    static func testModeStep(owner: String?, down: [String], action: Action, control: String,
                             phase: ControlPhase,
                             toggleCaptureActive: Bool) -> (owner: String?, down: [String], effect: HoldEffect) {
        call("testModeStep", fallback: (owner, down, HoldEffect.ignore)) {
            let step = try PowerUpCore.testModeStep(state: CoreTestModeState(owner: owner, down: down),
                                                    action: action.core, controlId: control,
                                                    phase: phase.core,
                                                    toggleCaptureActive: toggleCaptureActive)
            return (step.state.owner, step.state.down, HoldEffect(step.report.effect))
        }
    }

    /// Runs one bridge call; a failure is logged and answered with `fallback`.
    static func call<T>(_ name: String, fallback: T, _ body: () throws -> T) -> T {
        do {
            return try body()
        } catch {
            log.error("Rust core call \(name, privacy: .public) failed: \(String(describing: error), privacy: .public)")
            return fallback
        }
    }
}

// MARK: - Conversions
//
// Exhaustive switches with no `default:`, so a case added on either side is
// a compile error here instead of a silently wrong answer.

extension Action {
    /// The core's action record as the app's action.
    init(_ core: CoreAction) {
        switch core {
        case CoreAction.none: self = Action.none
        case .pushToTalk: self = .pushToTalk
        case .sendPrompt(let prompt): self = .sendPrompt(prompt)
        case .approve: self = .approve
        case .reject: self = .reject
        case .interrupt: self = .interrupt
        case .stopSpeaking: self = .stopSpeaking
        case .replayLastReply: self = .replayLastReply
        case .toggleTts: self = .toggleTTS
        case .newSession: self = .newSession
        case .showWindow: self = .showWindow
        case .cycleModel: self = .cycleModel
        case .cycleEffort: self = .cycleEffort
        case .cyclePermissionMode: self = .cyclePermissionMode
        case .cycleProject: self = .cycleProject
        case .cycleFocus: self = .cycleFocus
        case .pushToTalkDraft: self = .pushToTalkDraft
        case .sendDraft: self = .sendDraft
        case .toggleControlMode: self = .toggleControlMode
        }
    }

    var core: CoreAction {
        switch self {
        case Action.none: return CoreAction.none
        case .pushToTalk: return .pushToTalk
        case .sendPrompt(let prompt): return .sendPrompt(prompt: prompt)
        case .approve: return .approve
        case .reject: return .reject
        case .interrupt: return .interrupt
        case .stopSpeaking: return .stopSpeaking
        case .replayLastReply: return .replayLastReply
        case .toggleTTS: return .toggleTts
        case .newSession: return .newSession
        case .showWindow: return .showWindow
        case .cycleModel: return .cycleModel
        case .cycleEffort: return .cycleEffort
        case .cyclePermissionMode: return .cyclePermissionMode
        case .cycleProject: return .cycleProject
        case .cycleFocus: return .cycleFocus
        case .pushToTalkDraft: return .pushToTalkDraft
        case .sendDraft: return .sendDraft
        case .toggleControlMode: return .toggleControlMode
        }
    }
}

fileprivate extension VoiceCaptureMode {
    init(_ core: CoreVoiceCaptureMode) {
        switch core {
        case .send: self = .send
        case .draft: self = .draft
        }
    }
}

fileprivate extension ControlPhase {
    var core: CoreControlPhase {
        switch self {
        case .began: return .began
        case .ended: return .ended
        }
    }
}

/// Internal rather than fileprivate: the listener delivers intents too
/// (CoreBridgeListener.swift).
extension Intent {
    init(_ core: CoreIntent) {
        switch core {
        case .beginVoiceCapture(let mode): self = .beginVoiceCapture(VoiceCaptureMode(mode))
        case .endVoiceCapture: self = .endVoiceCapture
        case .sendPrompt(let prompt): self = .sendPrompt(prompt)
        case .sendDraft: self = .sendDraft
        case .approve: self = .approve
        case .reject: self = .reject
        case .interrupt: self = .interrupt
        case .stopSpeaking: self = .stopSpeaking
        case .replayLastReply: self = .replayLastReply
        case .toggleTts: self = .toggleTTS
        case .newSession: self = .newSession
        case .showWindow: self = .showWindow
        case .cycleModel: self = .cycleModel
        case .cycleEffort: self = .cycleEffort
        case .cyclePermissionMode: self = .cyclePermissionMode
        case .cycleProject: self = .cycleProject
        case .cycleFocus: self = .cycleFocus
        case .toggleControlMode: self = .toggleControlMode
        }
    }
}

fileprivate extension ControlDescriptor.Kind {
    init(_ core: CoreControlKind) {
        switch core {
        case .button: self = .button
        case .axis: self = .axis
        case .key: self = .key
        }
    }
}

extension DeviceProfile {
    /// The core's profile record as the app's profile.
    init(_ core: CoreDeviceProfile) {
        self.init(id: core.id, displayName: core.displayName, controls: core.controls.map {
            ControlDescriptor(id: $0.id, kind: ControlDescriptor.Kind($0.kind),
                              displayName: $0.displayName, symbolName: $0.symbolName)
        })
    }
}

fileprivate extension ProfilePicture {
    /// The core's picture record as the app's picture.
    init(_ core: CoreProfilePicture) {
        self.init(profileID: core.profileId, width: CGFloat(core.width), height: CGFloat(core.height),
                  body: core.body.map(Art.init), controls: core.controls.map(Control.init))
    }
}

fileprivate extension ProfilePicture.Control {
    init(_ core: CorePictureControl) {
        self.init(controlID: core.controlId, hit: ProfilePicture.Art(core.hit),
                  details: core.details.map(ProfilePicture.Art.init), label: core.label,
                  labelCenter: CGPoint(x: CGFloat(core.labelX), y: CGFloat(core.labelY)),
                  labelSize: CGFloat(core.labelSize), labelOpacity: Double(core.labelOpacity),
                  bounds: CGRect(core.bounds))
    }
}

fileprivate extension ProfilePicture.Art {
    init(_ core: CorePictureArt) {
        self.init(geometry: ProfilePicture.Geometry(core.geometry), fill: core.fill.map(ProfilePicture.Role.init),
                  stroke: core.stroke.map(ProfilePicture.Role.init), strokeWidth: CGFloat(core.strokeWidth),
                  opacity: Double(core.opacity), fillOpacity: Double(core.fillOpacity),
                  strokeOpacity: Double(core.strokeOpacity), dash: core.dash.map { CGFloat($0) },
                  roundCaps: core.roundCaps, roundJoins: core.roundJoins,
                  tag: core.tag.map(ProfilePicture.Tag.init), controlID: core.controlId,
                  bounds: CGRect(core.bounds))
    }
}

fileprivate extension ProfilePicture.Geometry {
    init(_ core: CorePictureGeometry) {
        switch core {
        case .path(let segments):
            self = .path(segments.map(ProfilePicture.Segment.init))
        case let .circle(cx, cy, r):
            self = .circle(center: CGPoint(x: CGFloat(cx), y: CGFloat(cy)), radius: CGFloat(r))
        case let .ellipse(cx, cy, rx, ry):
            self = .ellipse(CGRect(x: CGFloat(cx - rx), y: CGFloat(cy - ry),
                                   width: CGFloat(rx * 2), height: CGFloat(ry * 2)))
        case let .rect(x, y, width, height, rx):
            self = .rect(CGRect(x: CGFloat(x), y: CGFloat(y), width: CGFloat(width), height: CGFloat(height)),
                         cornerRadius: CGFloat(rx))
        }
    }
}

fileprivate extension ProfilePicture.Segment {
    init(_ core: CorePathSegment) {
        let point = { (x: Float, y: Float) in CGPoint(x: CGFloat(x), y: CGFloat(y)) }
        switch core {
        case let .move(x, y): self = .move(point(x, y))
        case let .line(x, y): self = .line(point(x, y))
        case let .quad(x1, y1, x, y): self = .quad(control: point(x1, y1), to: point(x, y))
        case let .cubic(x1, y1, x2, y2, x, y):
            self = .cubic(control1: point(x1, y1), control2: point(x2, y2), to: point(x, y))
        case .close: self = .close
        }
    }
}

fileprivate extension ProfilePicture.Role {
    init(_ core: CorePictureRole) {
        switch core {
        case .shell: self = .shell
        case .shellLight: self = .shellLight
        case .shellDark: self = .shellDark
        case .well: self = .well
        case .line: self = .line
        case .keyFill: self = .keyFill
        case .keyStroke: self = .keyStroke
        case .label: self = .label
        case .accent: self = .accent
        }
    }
}

fileprivate extension ProfilePicture.Tag {
    init(_ core: CorePictureTag) {
        switch core {
        case .lightbar: self = .lightbar
        case .deck: self = .deck
        }
    }
}

fileprivate extension CGRect {
    init(_ core: CorePictureBounds) {
        self.init(x: CGFloat(core.x), y: CGFloat(core.y), width: CGFloat(core.width), height: CGFloat(core.height))
    }
}

fileprivate extension HoldEffect {
    init(_ core: CoreHoldEffect) {
        switch core {
        case .beginCapture(let mode): self = .beginCapture(VoiceCaptureMode(mode))
        case .endCapture: self = .endCapture
        case .cancelCapture: self = .cancelCapture
        case .deliver(let intent): self = .deliver(Intent(intent))
        case .ignore: self = .ignore
        }
    }
}

fileprivate extension ConnectedController {
    init(_ core: CoreConnectedController) {
        self.init(id: core.id, profileID: core.profileId, displayName: core.displayName)
    }

    var core: CoreConnectedController {
        CoreConnectedController(id: id, profileId: profileID, displayName: displayName)
    }
}

/// Internal rather than fileprivate: the config record carries mappings too
/// (CoreBridgeConfig.swift).
extension Dictionary where Key == String, Value == DeviceMapping {
    init(core: [String: [String: CoreAction]]) {
        self = core.mapValues { $0.mapValues(Action.init) }
    }

    var core: [String: [String: CoreAction]] {
        mapValues { $0.mapValues(\.core) }
    }
}
