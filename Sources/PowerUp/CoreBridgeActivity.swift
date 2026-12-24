import Foundation
import PowerUpCore

/// The activity feed (DESIGN v2.57): what each press did and where it went.
/// The core owns the rules — the action labels, the target labels, how the
/// steps of one press become its result line, the hook status lines, the
/// feed's order and its cap (`powerup_core::activity`). AppState gathers a
/// press's steps at its effect funnel and keeps the feed in memory.
///
/// A feed entry is never worth a crash or an alert: when the core fails, no
/// entry is made and the feed stays as it was (the failure is logged like
/// every core failure).
extension CoreBridge {
    /// One feed line. The id is the app's own, for SwiftUI's lists; the
    /// core never sees it.
    struct ActivityEntry: Identifiable, Equatable {
        enum Kind: Equatable {
            /// A press, and what it did.
            case press
            /// A Claude Code hook the session accepted.
            case status
            /// A remote delivery that failed after its press was recorded.
            case failure
        }

        let id: UUID
        let kind: Kind
        let control: String
        let action: String
        let result: String
        /// "control · action → result", or "control · result" when the
        /// action is empty.
        let line: String
    }

    /// One thing that happened while a press was carried out
    /// (`activity::ActivityStep`).
    enum ActivityStep: Equatable {
        case noted(TranscriptEntry.Kind, String)
        case sentToHarness(String)
        case injected(String, submit: Bool)
        case pressedKey(RemoteControlService.RemoteKey)
        case answered(allow: Bool)
        case interrupted
        case drafted(String)
        case refused(String)
        case cancelled
    }

    /// Where a press's words and keys go: the harness's name and the remote
    /// target's label.
    struct ActivityTarget: Equatable {
        let harness: String
        let remote: String
    }

    /// The built-in harness's name: "Claude Code", or the ACP agent's.
    static func activityHarnessTarget(harnessKind: String, acpAgent: String) -> String {
        call("activityHarnessTarget", fallback: "Claude Code") {
            try PowerUpCore.activityHarnessTarget(harnessKind: harnessKind, acpAgent: acpAgent)
        }
    }

    /// The remote target as the mode chip names it after "Remote · ", plus
    /// the focused session; "the remote session" when the core fails.
    static func activityRemoteTarget(kind: String, cmuxWorkspaceRef: String?, appName: String?,
                                     focusLabel: String?) -> String {
        call("activityRemoteTarget", fallback: "the remote session") {
            try PowerUpCore.activityRemoteTarget(kind: kind, cmuxWorkspaceRef: cmuxWorkspaceRef,
                                                 appName: appName, focusLabel: focusLabel)
        }
    }

    /// The entry for one press of `control` mapped to `action`, from the
    /// steps its dispatch gathered; nil when the core fails.
    static func activityPressEntry(control: String, action: Action, steps: [ActivityStep],
                                   target: ActivityTarget) -> ActivityEntry? {
        call("activityPressEntry", fallback: nil) {
            ActivityEntry(try PowerUpCore.activityPressEntry(
                control: control, action: action.core, steps: steps.map(\.activityCore),
                target: CoreActivityTarget(harness: target.harness, remote: target.remote)))
        }
    }

    /// The status line for a hook the session accepted; nil for PostToolUse
    /// (the turn's heartbeat) or when the core fails.
    static func activityHookEntry(_ hook: RemoteHookEvent) -> ActivityEntry? {
        call("activityHookEntry", fallback: nil) {
            try PowerUpCore.activityHookEntry(kind: hook.kind.activityCore, text: hook.text,
                                              cwd: hook.cwd).map(ActivityEntry.init)
        }
    }

    /// The entry for a remote delivery to `target` that failed after its
    /// press was recorded; nil when the core fails.
    static func activityDeliveryFailed(target: String, message: String) -> ActivityEntry? {
        call("activityDeliveryFailedEntry", fallback: nil) {
            ActivityEntry(try PowerUpCore.activityDeliveryFailedEntry(target: target, message: message))
        }
    }

    /// An Error note made while no press is open, as its own failure line
    /// (DESIGN v2.59): the control is the remote target in remote mode,
    /// else the harness. Nil for a blank message, and when the core fails.
    static func activityErrorNote(target: ActivityTarget, remoteMode: Bool, message: String) -> ActivityEntry? {
        call("activityErrorNoteEntry", fallback: nil) {
            try PowerUpCore.activityErrorNoteEntry(
                target: CoreActivityTarget(harness: target.harness, remote: target.remote),
                remoteMode: remoteMode, message: message).map(ActivityEntry.init)
        }
    }

    /// The feed with `entry` added: newest first, at most the core's limit.
    /// The core returns `entry` and then the feed's first entries in order,
    /// so each keeps its id. When the core fails, the feed is unchanged.
    static func activityRecord(_ feed: [ActivityEntry], _ entry: ActivityEntry) -> [ActivityEntry] {
        call("activityRecord", fallback: feed) {
            let candidates = [entry] + feed
            let recorded = try PowerUpCore.activityRecord(feed: feed.map(\.core), entry: entry.core)
            guard recorded.count <= candidates.count,
                  zip(recorded, candidates).allSatisfy({ $0 == $1.core }) else {
                log.error("Rust core call activityRecord answered a feed it wasn't given")
                return feed
            }
            return Array(candidates.prefix(recorded.count))
        }
    }

    /// A refusal both apps word the same way (the core's refusal words).
    enum ActivityRefusal {
        case promptBoxEmpty
        case nothingToReplay
    }

    /// The core's words for `refusal`, for a `.refused` step; "refused"
    /// when the core fails.
    static func activityRefusal(_ refusal: ActivityRefusal) -> String {
        call("activityRefusal", fallback: "refused") {
            switch refusal {
            case .promptBoxEmpty: return try PowerUpCore.activityRefusal(refusal: .promptBoxEmpty)
            case .nothingToReplay: return try PowerUpCore.activityRefusal(refusal: .nothingToReplay)
            }
        }
    }

    /// How many entries the feed keeps; 20 when the core fails.
    static var activityLimit: Int {
        call("activityLimit", fallback: 20) { Int(try PowerUpCore.activityLimit()) }
    }
}

// MARK: - Conversions

extension CoreBridge.ActivityEntry {
    fileprivate init(_ core: CoreActivityEntry) {
        let kind: Kind
        switch core.kind {
        case .press: kind = .press
        case .status: kind = .status
        case .failure: kind = .failure
        }
        self.init(id: UUID(), kind: kind, control: core.control, action: core.action,
                  result: core.result, line: core.line)
    }

    fileprivate var core: CoreActivityEntry {
        let coreKind: CoreActivityKind
        switch kind {
        case .press: coreKind = .press
        case .status: coreKind = .status
        case .failure: coreKind = .failure
        }
        return CoreActivityEntry(kind: coreKind, control: control, action: action, result: result,
                                 line: line)
    }
}

extension CoreBridge.ActivityStep {
    fileprivate var activityCore: CoreActivityStep {
        switch self {
        case .noted(let kind, let text): return .noted(kind: kind.activityCore, text: text)
        case .sentToHarness(let text): return .sentToHarness(text: text)
        case .injected(let text, let submit): return .injected(text: text, submit: submit)
        case .pressedKey(let key): return .pressedKey(key: key.activityCore)
        case .answered(let allow): return .answered(allow: allow)
        case .interrupted: return .interrupted
        case .drafted(let text): return .drafted(text: text)
        case .refused(let reason): return .refused(reason: reason)
        case .cancelled: return .cancelled
        }
    }
}

extension TranscriptEntry.Kind {
    fileprivate var activityCore: CoreTranscriptKind {
        switch self {
        case .user: return .user
        case .assistant: return .assistant
        case .tool: return .tool
        case .system: return .system
        case .error: return .error
        }
    }
}

extension RemoteControlService.RemoteKey {
    fileprivate var activityCore: CoreRemoteKey {
        switch self {
        case .enter: return .enter
        case .escape: return .escape
        case .shiftTab: return .shiftTab
        }
    }
}

extension RemoteHookEvent.Kind {
    fileprivate var activityCore: CoreHookKind {
        switch self {
        case .userPromptSubmit: return .userPromptSubmit
        case .postToolUse: return .postToolUse
        case .notification: return .notification
        case .stop: return .stop
        case .sessionEnd: return .sessionEnd
        }
    }
}
