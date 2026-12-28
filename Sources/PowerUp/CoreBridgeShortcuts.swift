import Foundation
import PowerUpCore

/// The Shortcuts device (ADR 0020, DESIGN v2.74): the core owns the key
/// table and each OS's labels, which chords may be recorded and the words
/// for a refusal or a caution, the stable ids and list edits, the profile
/// and which shortcuts are claimed. These wrappers carry them to the app; a
/// chord crosses as its modifier names (`ctrl`, `alt`, `shift`, `meta`) and
/// its `KeyboardEvent.code`, and the OS as `"macos"` unless a test asks for
/// another.
extension CoreBridge {
    /// A key combination: the modifier names and the key's code.
    struct Chord: Equatable, Hashable {
        var modifiers: [String]
        var key: String
    }

    /// What the check knows about this Mac: the system shortcuts that are on
    /// (the symbolic hot keys; nil falls back to the core's list) and
    /// whether VoiceOver is on.
    struct ShortcutHost: Equatable {
        var os: String = "macos"
        var systemChords: [Chord]?
        var voiceOver: Bool = false
    }

    /// A recording check's verdict: the refusal's kind and words, or the
    /// caution shown with an allowed chord.
    struct ShortcutCheck: Equatable {
        let refusal: String?
        let text: String?
        let caution: String?
    }

    /// A list edit's result: on a refusal `config` is unchanged and
    /// `refusal`/`text` say why; otherwise `config` is the one to save.
    struct ShortcutOutcome: Equatable {
        let config: AppConfig
        let id: String?
        let caution: String?
        let refusal: String?
        let text: String?
    }

    /// The chord as `os` labels it (`⌃⌥Space`); its code when the core fails.
    static func shortcutLabel(_ chord: Chord, os: String = "macos") -> String {
        call("shortcutLabel", fallback: chord.key) {
            try PowerUpCore.shortcutLabel(chord: chord.core, os: os)
        }
    }

    /// The chord's canonical text (`ctrl+alt+Space`); nil when the core fails.
    static func shortcutChordText(_ chord: Chord) -> String? {
        call("shortcutChordText", fallback: nil) {
            try PowerUpCore.shortcutChordText(chord: chord.core)
        }
    }

    /// A chord from its canonical text; nil for text that isn't one.
    static func shortcutParseChord(_ text: String) -> Chord? {
        call("shortcutParseChord", fallback: nil) {
            try PowerUpCore.shortcutParseChord(text: text).map(Chord.init)
        }
    }

    /// Whether `chord` may be recorded among `existing` (`exceptID` left
    /// out, for a re-record); nil when the core fails.
    static func shortcutCheck(_ chord: Chord, existing: [RecordedShortcut], exceptID: String? = nil,
                              host: ShortcutHost = ShortcutHost()) -> ShortcutCheck? {
        call("shortcutCheck", fallback: nil) {
            let check = try PowerUpCore.shortcutCheck(chord: chord.core, existing: existing.map(\.core),
                                                      exceptId: exceptID, host: host.core)
            return ShortcutCheck(refusal: check.refusal, text: check.text, caution: check.caution)
        }
    }

    /// Records a new shortcut (`shortcuts::add_shortcut`); nil when the core fails.
    static func shortcutAdd(_ config: AppConfig, chord: Chord,
                            host: ShortcutHost = ShortcutHost()) -> ShortcutOutcome? {
        call("shortcutAdd", fallback: nil) {
            ShortcutOutcome(try PowerUpCore.shortcutAdd(config: config.core, chord: chord.core, host: host.core))
        }
    }

    /// Gives a shortcut a new chord, keeping its id, name and mapping.
    static func shortcutRerecord(_ config: AppConfig, id: String, chord: Chord,
                                 host: ShortcutHost = ShortcutHost()) -> ShortcutOutcome? {
        call("shortcutRerecord", fallback: nil) {
            ShortcutOutcome(try PowerUpCore.shortcutRerecord(config: config.core, id: id, chord: chord.core,
                                                             host: host.core))
        }
    }

    /// Names a shortcut (trimmed, cut at 40 characters; blank or nil clears).
    static func shortcutRename(_ config: AppConfig, id: String, name: String?) -> AppConfig? {
        call("shortcutRename", fallback: nil) {
            AppConfig(try PowerUpCore.shortcutRename(config: config.core, id: id, name: name))
        }
    }

    /// Removes a shortcut and its mapping entry.
    static func shortcutRemove(_ config: AppConfig, id: String) -> AppConfig? {
        call("shortcutRemove", fallback: nil) {
            AppConfig(try PowerUpCore.shortcutRemove(config: config.core, id: id))
        }
    }

    /// The Shortcuts device's profile: one key control per shortcut, named
    /// by its name or its label; nil when the core fails.
    static func shortcutsProfile(_ list: [RecordedShortcut], os: String = "macos") -> DeviceProfile? {
        call("shortcutsProfile", fallback: nil) {
            DeviceProfile(try PowerUpCore.shortcutsProfile(list: list.map(\.core), os: os))
        }
    }

    /// Whether a stored shortcut can be claimed on `os`.
    static func shortcutUsable(_ shortcut: RecordedShortcut, os: String = "macos") -> Bool {
        call("shortcutUsable", fallback: false) {
            try PowerUpCore.shortcutUsable(shortcut: shortcut.core, os: os)
        }
    }

    /// The shortcut's name, else its label.
    static func shortcutDisplayName(_ shortcut: RecordedShortcut, os: String = "macos") -> String {
        call("shortcutDisplayName", fallback: shortcut.name ?? shortcut.key) {
            try PowerUpCore.shortcutDisplayName(shortcut: shortcut.core, os: os)
        }
    }

    /// The ids to hold as hot keys now; empty when the core fails.
    static func shortcutClaimedIDs(_ config: AppConfig, os: String = "macos", portal: Bool = false,
                                   recording: Bool, testMode: Bool) -> [String] {
        call("shortcutClaimedIds", fallback: []) {
            try PowerUpCore.shortcutClaimedIds(config: config.core, os: os, portal: portal,
                                               recording: recording, testMode: testMode)
        }
    }

    /// The claim the config alone decides for the shortcut `id` (`off`,
    /// `unsupported`, `notMapped`), or nil when the hot-key service's report
    /// applies.
    static func shortcutConfigClaim(_ config: AppConfig, id: String, os: String = "macos",
                                    portal: Bool = false) -> String? {
        call("shortcutConfigClaim", fallback: nil) {
            try PowerUpCore.shortcutConfigClaim(config: config.core, id: id, os: os, portal: portal)
        }
    }

    /// One shortcut key event through the key dedup (`KeyState::step_known`):
    /// a repeat, a second down and an id that isn't recorded do nothing.
    static func shortcutKeyStep(state: KeyState, known: Bool, event: KeyEvent) -> KeyStep {
        let unchanged: KeyStep = (state, nil)
        return call("shortcutKeyStep", fallback: unchanged) { () -> KeyStep in
            let step = try PowerUpCore.shortcutKeyStep(
                state: CoreKeyState(held: state.held), known: known,
                event: CoreKeyEvent(key: event.key, down: event.down, isRepeat: event.isRepeat,
                                    hasCommandModifier: false))
            let next = KeyState(held: step.state.held)
            guard let control = step.control, let phase = step.phase else { return (next, nil) }
            return (next, (control: control, phase: phase == .began ? ControlPhase.began : .ended))
        }
    }

    /// The key codes `os` has, in the core table's order.
    static func shortcutKeyCodes(os: String = "macos") -> [String] {
        call("shortcutKeyCodes", fallback: []) {
            try PowerUpCore.shortcutKeyCodes(os: os)
        }
    }
}

extension CoreBridge.Chord {
    fileprivate init(_ core: CoreChord) {
        self.init(modifiers: core.modifiers, key: core.key)
    }

    fileprivate var core: CoreChord { CoreChord(modifiers: modifiers, key: key) }
}

extension CoreBridge.ShortcutHost {
    fileprivate var core: CoreShortcutHost {
        CoreShortcutHost(os: os, systemChords: systemChords?.map(\.core), voiceOver: voiceOver)
    }
}

extension CoreBridge.ShortcutOutcome {
    fileprivate init(_ core: CoreShortcutOutcome) {
        self.init(config: AppConfig(core.config), id: core.id, caution: core.caution,
                  refusal: core.refusal, text: core.text)
    }
}

extension RecordedShortcut {
    /// The app's shortcut from the core's record.
    init(_ core: CoreKeyboardShortcut) {
        self.init(id: core.id, name: core.name, modifiers: core.modifiers, key: core.key,
                  generation: core.generation)
    }

    /// The core's record of this shortcut.
    var core: CoreKeyboardShortcut {
        CoreKeyboardShortcut(id: id, name: name, modifiers: modifiers, key: key, generation: generation)
    }

    /// Its chord.
    var chord: CoreBridge.Chord { CoreBridge.Chord(modifiers: modifiers, key: key) }
}
