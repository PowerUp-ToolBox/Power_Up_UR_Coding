import Foundation
import AppKit
import Carbon.HIToolbox

/// The Shortcuts device on macOS (ADR 0020, DESIGN v2.74 D): the shortcuts
/// the person recorded, held as Carbon hot keys (`RegisterEventHotKey`), so
/// each works in any app and needs no Input Monitoring or Accessibility. A
/// hot key sees only its own chord and takes it from the app in front.
/// Press and release both arrive (`kEventHotKeyPressed`/`Released`), so a
/// held shortcut can be Push to Talk.
///
/// The rules are the core's: which shortcuts are claimed
/// (`CoreBridge.shortcutClaimedIDs`), the recording check and its words, the
/// list edits and the key dedup. This service keeps the registrations in
/// step with what AppState says is claimed, turns hot-key events into
/// control phases, reports each claim (`on`, `taken`, `failed`, `layout`), and runs the
/// recorder's state: what is being recorded, the refusal, the caution, the
/// "nothing arrived" hint and the secure input notice.
@MainActor
final class ShortcutService: ObservableObject {

    /// One recording: `id` is the shortcut being recorded again, nil for a
    /// new one; `serial` tells one recording (and its quiet timer) from the
    /// next.
    struct Recording: Equatable {
        let id: String?
        let serial: Int
    }

    /// What the hot-key service reported per claimed shortcut id: `on`,
    /// `taken`, `failed` or `layout` (DESIGN v2.74 G). A shortcut that isn't claimed
    /// has no report; the config's claim covers it.
    @Published private(set) var claims: [String: String] = [:]
    /// The recording under way, nil when none is.
    @Published private(set) var recording: Recording?
    /// The last refusal while recording; cleared by the next key.
    @Published private(set) var refusal: String?
    /// The last accepted chord's caution, shown once recording ends.
    @Published private(set) var caution: String?
    /// Three seconds of recording with no key (DESIGN v2.74 E.3).
    @Published private(set) var waited = false
    /// The modifiers held while recording, for the live preview.
    @Published private(set) var preview: [String] = []
    /// Another app has secure keyboard entry on, so macOS may hold the
    /// shortcuts back (polled while the Shortcuts editor shows).
    @Published private(set) var secureInput = false
    /// The label of the shortcut last removed, for the card's caption.
    @Published private(set) var removedLabel: String?

    /// A press or release of a claimed shortcut, as (shortcut id, phase),
    /// already through the core's key dedup.
    var onPhase: ((String, ControlPhase) -> Void)?

    private let registrar: any HotKeyRegistering
    private let layout: () -> KeyLayout
    private let systemHotKeys: (KeyLayout) -> [CoreBridge.Chord]?
    private let voiceOver: () -> Bool
    private let secureInputCheck: () -> Bool

    /// One claimed shortcut: its chord, the key that types it on the
    /// layout it was registered with, the hot key id while registered, and
    /// what registering it said.
    private struct Entry {
        let chord: CoreBridge.Chord
        let keyCode: Int?
        let hotKeyID: UInt32?
        let claim: String
    }

    private var entries: [String: Entry] = [:]
    private var nextHotKeyID: UInt32 = 1
    private var keyState = CoreBridge.KeyState()
    private var recorder = ShortcutRecorder()
    private var nextSerial = 1
    /// Bumped on every key and refusal, so a quiet timer started before
    /// them never sets `waited`.
    private var quietSerial = 0

    /// `registrar` holds the hot keys: `CarbonHotKeys()` in the app, a fake
    /// in every test. The other seams read this Mac: the keyboard layout
    /// (what each key types, so a chord is named and checked by its
    /// character), the system shortcuts that are on (nil falls back to the
    /// core's list), VoiceOver, and secure keyboard entry.
    init(registrar: any HotKeyRegistering,
         layout: @escaping () -> KeyLayout = { KeyLayout.current() },
         systemHotKeys: @escaping (KeyLayout) -> [CoreBridge.Chord]? = { ShortcutKeys.symbolicHotKeys(layout: $0) },
         voiceOver: @escaping () -> Bool = { NSWorkspace.shared.isVoiceOverEnabled },
         secureInputCheck: @escaping () -> Bool = { IsSecureEventInputEnabled() }) {
        self.registrar = registrar
        self.layout = layout
        self.systemHotKeys = systemHotKeys
        self.voiceOver = voiceOver
        self.secureInputCheck = secureInputCheck
        registrar.setHandler { [weak self] hotKeyID, pressed in
            self?.receive(hotKeyID: hotKeyID, pressed: pressed)
        }
    }

    /// What the recording check knows about this Mac, read fresh each time.
    var host: CoreBridge.ShortcutHost {
        CoreBridge.ShortcutHost(os: "macos", systemChords: systemHotKeys(layout()), voiceOver: voiceOver())
    }

    var isRecording: Bool { recording != nil }

    /// Whether the window's key monitor hands key events to the recorder:
    /// while recording, and after a chord until every key of it is up.
    var wantsKeys: Bool { recorder.wantsKeys }

    /// The ids registered now.
    var registeredIDs: [String] {
        entries.filter { $0.value.hotKeyID != nil }.map(\.key).sorted()
    }

    // MARK: Claims

    /// Holds exactly the `claimed` shortcuts of `list` as hot keys: a
    /// shortcut no longer claimed, claimed with another chord, or whose
    /// character another key types now (the layout changed), is let go
    /// first (a held one releases), then each new one is registered. A
    /// shortcut whose registration failed is tried again only when one of
    /// those changes or it stops being claimed and comes back.
    func sync(_ list: [RecordedShortcut], claimed: [String]) {
        let keys = layout()
        let wanted = Dictionary(list.filter { claimed.contains($0.id) }.map { ($0.id, $0.chord) },
                                uniquingKeysWith: { first, _ in first })
        for (id, entry) in entries
        where wanted[id] != entry.chord || ShortcutKeys.macKeyCode(forCode: entry.chord.key, layout: keys) != entry.keyCode {
            drop(id)
        }
        for shortcut in list where wanted[shortcut.id] != nil && entries[shortcut.id] == nil {
            entries[shortcut.id] = register(shortcut.chord, layout: keys)
        }
        let reports = entries.mapValues(\.claim)
        if reports != claims { claims = reports }
    }

    /// Lets every hot key go (app quit), and the registrar its event
    /// handler.
    func stop() {
        for id in entries.keys { drop(id) }
        if !claims.isEmpty { claims = [:] }
        registrar.stop()
    }

    /// Ends every held shortcut with a release, then starts from a fresh
    /// key state: the Mac slept, the screen locked or the session switched,
    /// so a release may never come (DESIGN v2.74 D).
    func releaseHeld() {
        let held = CoreBridge.keyReleaseAll(keyState)
        keyState = CoreBridge.KeyState()
        for id in held {
            onPhase?(id, .ended)
        }
    }

    /// Registers the key that types the chord's character on `layout`. No
    /// key on this Mac at all is `failed`; no key that types it on this
    /// layout is `layout` (DESIGN v2.74 G).
    private func register(_ chord: CoreBridge.Chord, layout keys: KeyLayout) -> Entry {
        guard ShortcutKeys.macKeyCode(forCode: chord.key) != nil else {
            return Entry(chord: chord, keyCode: nil, hotKeyID: nil, claim: "failed")
        }
        guard let keyCode = ShortcutKeys.macKeyCode(forCode: chord.key, layout: keys) else {
            return Entry(chord: chord, keyCode: nil, hotKeyID: nil, claim: "layout")
        }
        let hotKeyID = nextHotKeyID
        nextHotKeyID &+= 1
        switch registrar.register(id: hotKeyID, keyCode: UInt32(keyCode),
                                  carbonModifiers: ShortcutKeys.carbonModifiers(chord.modifiers)) {
        case .ok: return Entry(chord: chord, keyCode: keyCode, hotKeyID: hotKeyID, claim: "on")
        case .taken: return Entry(chord: chord, keyCode: keyCode, hotKeyID: nil, claim: "taken")
        case .failed: return Entry(chord: chord, keyCode: keyCode, hotKeyID: nil, claim: "failed")
        }
    }

    /// Unregisters one shortcut, releasing it first when it is held.
    private func drop(_ id: String) {
        guard let entry = entries.removeValue(forKey: id) else { return }
        if let hotKeyID = entry.hotKeyID {
            registrar.unregister(id: hotKeyID)
        }
        if keyState.held.contains(id) {
            let step = CoreBridge.shortcutKeyStep(state: keyState, known: true,
                                                  event: CoreBridge.KeyEvent(key: id, down: false))
            keyState = step.state
            if let phase = step.phase { onPhase?(phase.control, phase.phase) }
        }
    }

    private func receive(hotKeyID: UInt32, pressed: Bool) {
        guard let id = entries.first(where: { $0.value.hotKeyID == hotKeyID })?.key else { return }
        let step = CoreBridge.shortcutKeyStep(state: keyState, known: true,
                                              event: CoreBridge.KeyEvent(key: id, down: pressed))
        keyState = step.state
        if let phase = step.phase {
            onPhase?(phase.control, phase.phase)
        }
    }

    // MARK: Recording

    /// Starts recording a new shortcut (`id` nil) or a new chord for `id`.
    /// AppState then syncs, which lets every hot key go so the chord
    /// reaches the window. Returns the recording's serial.
    @discardableResult
    func beginRecording(id: String?) -> Int {
        let serial = nextSerial
        nextSerial += 1
        recording = Recording(id: id, serial: serial)
        recorder.begin(layout: layout())
        refusal = nil
        caution = nil
        waited = false
        preview = []
        removedLabel = nil
        quietSerial += 1
        return serial
    }

    /// Ends recording with nothing recorded (Escape, the Record button
    /// again, a drawer, the window losing focus). Keys still down stay swallowed until they are
    /// up, unless `forget` (the window lost focus, so their releases go
    /// elsewhere).
    func cancelRecording(forget: Bool = false) {
        if forget { recorder.reset() } else { recorder.end() }
        guard recording != nil else { return }
        recording = nil
        refusal = nil
        waited = false
        preview = []
    }

    /// A chord was saved: recording ends, and its caution shows.
    func recorded(caution: String?) {
        recorder.end()
        recording = nil
        refusal = nil
        waited = false
        preview = []
        self.caution = caution
    }

    /// A chord was refused: recording stays on for another try.
    func refused(_ text: String) {
        refusal = text
        waited = false
        quietSerial += 1
    }

    /// The quiet timer's token: `markWaited` sets `waited` only when no key
    /// or refusal came since it was taken.
    var quietToken: Int { quietSerial }

    /// The quiet timer fired: nothing has arrived for three seconds.
    func markWaited(token: Int) {
        guard recording != nil, token == quietSerial, refusal == nil else { return }
        waited = true
    }

    /// One key event from the window while `wantsKeys`.
    func recorderStep(_ event: ShortcutRecorder.Event) -> ShortcutRecorder.Outcome {
        let outcome = recorder.step(event)
        switch outcome {
        case .preview(let modifiers):
            if preview != modifiers { preview = modifiers }
        case .chord, .cancel:
            quietSerial += 1
            waited = false
            refusal = nil
            preview = []
        case .swallow, .pass:
            break
        }
        return outcome
    }

    /// Notes a removed shortcut for the card's caption.
    func noteRemoved(label: String) {
        removedLabel = label
        caution = nil
    }

    /// Clears the caption once another shortcut is picked.
    func clearRemoved() {
        if removedLabel != nil { removedLabel = nil }
    }

    /// Re-reads secure keyboard entry.
    func refreshSecureInput() {
        let on = secureInputCheck()
        if on != secureInput { secureInput = on }
    }
}

// MARK: - The recorder

/// The recorder's key rule (DESIGN v2.74 E.6), pure so it is tested without
/// an event monitor: a non-modifier key down is the chord; Escape, with or
/// without modifiers, cancels; autorepeat is ignored, so a held refused
/// chord never repeats its refusal; while recording, a fresh key down is a
/// new chord even with the last one's modifiers still held (⌃C refused,
/// then ⌃J with ⌃ still down records ⌃J, as the Tauri recorder does); and
/// once recording ends every key event is swallowed until the chord's key
/// and its modifiers are up, so the Space of ⌃⌥Space never clicks the
/// focused Record button.
struct ShortcutRecorder: Equatable {
    /// One key event, with the modifiers held (`ctrl`, `alt`, `shift`,
    /// `meta`, in that order).
    enum Event: Equatable {
        case keyDown(keyCode: UInt16, modifiers: [String], isRepeat: Bool)
        case keyUp(keyCode: UInt16, modifiers: [String])
        case flagsChanged(modifiers: [String])
    }

    enum Outcome: Equatable {
        /// The modifiers held now, for the preview.
        case preview([String])
        /// A key with its modifiers: the core decides whether it may be
        /// recorded.
        case chord(CoreBridge.Chord)
        case cancel
        /// Taken from the window, doing nothing.
        case swallow
        /// Not the recorder's: the window handles it as usual.
        case pass
    }

    private(set) var recording = false
    private var heldKey: UInt16?
    private var heldModifiers: Set<String> = []
    /// What each key types, read when recording begins: a key is named by
    /// its character, as macOS's own shortcuts are.
    private var layout = KeyLayout.positional

    var swallowing: Bool { heldKey != nil || !heldModifiers.isEmpty }
    var wantsKeys: Bool { recording || swallowing }

    mutating func begin(layout: KeyLayout = .positional) {
        recording = true
        self.layout = layout
    }

    /// Recording ends; keys still down stay swallowed.
    mutating func end() { recording = false }

    /// Recording ends and nothing is swallowed.
    mutating func reset() {
        recording = false
        heldKey = nil
        heldModifiers = []
    }

    mutating func step(_ event: Event) -> Outcome {
        let wanted = wantsKeys
        switch event {
        case let .keyUp(keyCode, modifiers):
            heldModifiers.formIntersection(modifiers)
            if keyCode == heldKey { heldKey = nil }
            return wanted ? .swallow : .pass
        case .flagsChanged(let modifiers):
            heldModifiers.formIntersection(modifiers)
            if recording { return .preview(modifiers) }
            return wanted ? .swallow : .pass
        case let .keyDown(keyCode, modifiers, isRepeat):
            heldModifiers.formIntersection(modifiers)
            // A fresh down of the held key: its release went elsewhere.
            if !isRepeat, keyCode == heldKey { heldKey = nil }
            guard recording else { return swallowing || (wanted && isRepeat) ? .swallow : .pass }
            if isRepeat { return .swallow }
            heldKey = keyCode
            heldModifiers = Set(modifiers)
            if Int(keyCode) == kVK_Escape { return .cancel }
            let code = ShortcutKeys.code(forMacKeyCode: keyCode, layout: layout) ?? "MacKey\(keyCode)"
            return .chord(CoreBridge.Chord(modifiers: modifiers, key: code))
        }
    }
}

extension ShortcutRecorder.Event {
    /// The recorder's event for a window key event; nil for any other type.
    /// The type is read first: `isARepeat` exists only on key events.
    init?(_ event: NSEvent) {
        let modifiers = ShortcutKeys.modifierNames(event.modifierFlags)
        switch event.type {
        case .keyDown: self = .keyDown(keyCode: event.keyCode, modifiers: modifiers, isRepeat: event.isARepeat)
        case .keyUp: self = .keyUp(keyCode: event.keyCode, modifiers: modifiers)
        case .flagsChanged: self = .flagsChanged(modifiers: modifiers)
        default: return nil
        }
    }
}

// MARK: - Keys

/// What the keys of this Mac's keyboard layout type, by macOS key code,
/// with no modifier held (`UCKeyTranslate` on the current ASCII-capable
/// layout, the one macOS matches ⌘ shortcuts against). Empty when macOS
/// doesn't say: every key is then named by its US place.
struct KeyLayout: Equatable {
    var characters: [UInt16: String] = [:]

    /// No layout: every key by its place (the tests' default).
    static let positional = KeyLayout()

    /// The current layout, read now.
    static func current() -> KeyLayout {
        guard let source = TISCopyCurrentASCIICapableKeyboardLayoutInputSource()?.takeRetainedValue(),
              let pointer = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) else {
            return .positional
        }
        let data = Unmanaged<CFData>.fromOpaque(pointer).takeUnretainedValue() as Data
        var characters: [UInt16: String] = [:]
        data.withUnsafeBytes { (raw: UnsafeRawBufferPointer) in
            guard let keyboard = raw.baseAddress?.assumingMemoryBound(to: UCKeyboardLayout.self) else { return }
            for keyCode in ShortcutKeys.characterKeyCodes {
                var deadKeys: UInt32 = 0
                var length = 0
                var units = [UniChar](repeating: 0, count: 4)
                let status = UCKeyTranslate(keyboard, keyCode, UInt16(kUCKeyActionDisplay), 0, UInt32(LMGetKbdType()),
                                            OptionBits(kUCKeyTranslateNoDeadKeysMask), &deadKeys, units.count,
                                            &length, &units)
                if status == noErr, length > 0 {
                    characters[keyCode] = String(utf16CodeUnits: units, count: length)
                }
            }
        }
        return KeyLayout(characters: characters)
    }
}

/// The Mac's side of the core's key table: macOS virtual key codes (kVK)
/// for each W3C code a Mac has, and the modifier masks of NSEvent and
/// Carbon. A letter, digit or punctuation key is named by the character the
/// layout types on it, as macOS's own shortcuts are and as Windows and X11
/// register them (#301 plan item 18): on a German QWERTZ Mac the key at the
/// US Y place types z, so it records ⌘Z and is refused as Undo. A key whose
/// character the table hasn't (ß, é) is unknown, never its US place, so no
/// two keys share a name. Other keys (F-keys, Space, arrows) by place.
enum ShortcutKeys {
    /// kVK ↔ W3C `KeyboardEvent.code`, for the 80 keys the core's table has
    /// on a Mac (F21–F24 and Insert are PC only).
    static let table: [(keyCode: Int, code: String)] = [
        (kVK_ANSI_A, "KeyA"), (kVK_ANSI_B, "KeyB"), (kVK_ANSI_C, "KeyC"), (kVK_ANSI_D, "KeyD"),
        (kVK_ANSI_E, "KeyE"), (kVK_ANSI_F, "KeyF"), (kVK_ANSI_G, "KeyG"), (kVK_ANSI_H, "KeyH"),
        (kVK_ANSI_I, "KeyI"), (kVK_ANSI_J, "KeyJ"), (kVK_ANSI_K, "KeyK"), (kVK_ANSI_L, "KeyL"),
        (kVK_ANSI_M, "KeyM"), (kVK_ANSI_N, "KeyN"), (kVK_ANSI_O, "KeyO"), (kVK_ANSI_P, "KeyP"),
        (kVK_ANSI_Q, "KeyQ"), (kVK_ANSI_R, "KeyR"), (kVK_ANSI_S, "KeyS"), (kVK_ANSI_T, "KeyT"),
        (kVK_ANSI_U, "KeyU"), (kVK_ANSI_V, "KeyV"), (kVK_ANSI_W, "KeyW"), (kVK_ANSI_X, "KeyX"),
        (kVK_ANSI_Y, "KeyY"), (kVK_ANSI_Z, "KeyZ"),
        (kVK_ANSI_0, "Digit0"), (kVK_ANSI_1, "Digit1"), (kVK_ANSI_2, "Digit2"), (kVK_ANSI_3, "Digit3"),
        (kVK_ANSI_4, "Digit4"), (kVK_ANSI_5, "Digit5"), (kVK_ANSI_6, "Digit6"), (kVK_ANSI_7, "Digit7"),
        (kVK_ANSI_8, "Digit8"), (kVK_ANSI_9, "Digit9"),
        (kVK_F1, "F1"), (kVK_F2, "F2"), (kVK_F3, "F3"), (kVK_F4, "F4"), (kVK_F5, "F5"), (kVK_F6, "F6"),
        (kVK_F7, "F7"), (kVK_F8, "F8"), (kVK_F9, "F9"), (kVK_F10, "F10"), (kVK_F11, "F11"), (kVK_F12, "F12"),
        (kVK_F13, "F13"), (kVK_F14, "F14"), (kVK_F15, "F15"), (kVK_F16, "F16"), (kVK_F17, "F17"),
        (kVK_F18, "F18"), (kVK_F19, "F19"), (kVK_F20, "F20"),
        (kVK_Space, "Space"), (kVK_Return, "Enter"), (kVK_Tab, "Tab"), (kVK_Delete, "Backspace"),
        (kVK_ForwardDelete, "Delete"), (kVK_Home, "Home"), (kVK_End, "End"), (kVK_PageUp, "PageUp"),
        (kVK_PageDown, "PageDown"), (kVK_UpArrow, "ArrowUp"), (kVK_DownArrow, "ArrowDown"),
        (kVK_LeftArrow, "ArrowLeft"), (kVK_RightArrow, "ArrowRight"),
        (kVK_ANSI_Minus, "Minus"), (kVK_ANSI_Equal, "Equal"), (kVK_ANSI_LeftBracket, "BracketLeft"),
        (kVK_ANSI_RightBracket, "BracketRight"), (kVK_ANSI_Backslash, "Backslash"),
        (kVK_ANSI_Semicolon, "Semicolon"), (kVK_ANSI_Quote, "Quote"), (kVK_ANSI_Comma, "Comma"),
        (kVK_ANSI_Period, "Period"), (kVK_ANSI_Slash, "Slash"), (kVK_ANSI_Grave, "Backquote"),
        (kVK_Escape, "Escape"),
    ]

    private static let codeByKeyCode = Dictionary(table.map { ($0.keyCode, $0.code) },
                                                  uniquingKeysWith: { first, _ in first })
    private static let keyCodeByCode = Dictionary(table.map { ($0.code, $0.keyCode) },
                                                  uniquingKeysWith: { first, _ in first })

    /// The character each character key of the table names (`a` → `KeyA`,
    /// `1` → `Digit1`, `-` → `Minus`), as the Tauri recorder reads them.
    static let codeByCharacter: [String: String] = {
        var map: [String: String] = [
            "-": "Minus", "=": "Equal", "[": "BracketLeft", "]": "BracketRight", "\\": "Backslash",
            ";": "Semicolon", "'": "Quote", ",": "Comma", ".": "Period", "/": "Slash", "`": "Backquote",
        ]
        for letter in "abcdefghijklmnopqrstuvwxyz" { map[String(letter)] = "Key\(letter.uppercased())" }
        for digit in 0...9 { map["\(digit)"] = "Digit\(digit)" }
        return map
    }()

    /// The table's keys that type a character: named by it.
    static let characterKeyCodes: [UInt16] = table
        .filter { Set(codeByCharacter.values).contains($0.code) }
        .map { UInt16($0.keyCode) }

    private static let characterCodes = Set(codeByCharacter.values)

    /// The W3C code of a macOS virtual key code; nil for a key the table
    /// doesn't have (the keypad, the ISO section key) or, on `layout`, a
    /// character key that types a character the table hasn't.
    static func code(forMacKeyCode keyCode: UInt16, layout: KeyLayout = .positional) -> String? {
        guard let place = codeByKeyCode[Int(keyCode)] else { return nil }
        guard characterCodes.contains(place), let typed = layout.characters[keyCode] else { return place }
        return codeByCharacter[typed.lowercased()]
    }

    /// The macOS virtual key code of a W3C code: for a character key, the
    /// key that types it on `layout`; nil for a PC-only key, or for a
    /// character no key of `layout` types.
    static func macKeyCode(forCode code: String, layout: KeyLayout = .positional) -> Int? {
        guard let place = keyCodeByCode[code] else { return nil }
        guard characterCodes.contains(code), !layout.characters.isEmpty else { return place }
        if self.code(forMacKeyCode: UInt16(place), layout: layout) == code { return place }
        return characterKeyCodes.first { self.code(forMacKeyCode: $0, layout: layout) == code }.map(Int.init)
    }

    /// The modifier names NSEvent flags hold, in the core's order.
    static func modifierNames(_ flags: NSEvent.ModifierFlags) -> [String] {
        var names: [String] = []
        if flags.contains(.control) { names.append("ctrl") }
        if flags.contains(.option) { names.append("alt") }
        if flags.contains(.shift) { names.append("shift") }
        if flags.contains(.command) { names.append("meta") }
        return names
    }

    /// The Carbon modifier mask of modifier names (`RegisterEventHotKey`).
    static func carbonModifiers(_ names: [String]) -> UInt32 {
        var mask: UInt32 = 0
        if names.contains("ctrl") { mask |= UInt32(controlKey) }
        if names.contains("alt") { mask |= UInt32(optionKey) }
        if names.contains("shift") { mask |= UInt32(shiftKey) }
        if names.contains("meta") { mask |= UInt32(cmdKey) }
        return mask
    }

    /// The modifier names of a Carbon mask, in the core's order; other bits
    /// (caps lock, fn, the keypad) are ignored.
    static func modifierNames(carbon mask: UInt32) -> [String] {
        var names: [String] = []
        if mask & UInt32(controlKey) != 0 { names.append("ctrl") }
        if mask & UInt32(optionKey) != 0 { names.append("alt") }
        if mask & UInt32(shiftKey) != 0 { names.append("shift") }
        if mask & UInt32(cmdKey) != 0 { names.append("meta") }
        return names
    }

    /// The system shortcuts that are on, from `CopySymbolicHotKeys()`'s
    /// entries (`kHISymbolicHotKeyCode`, `…Modifiers`, `…Enabled`): each
    /// enabled one whose key is in the table. An entry that isn't a
    /// dictionary or lacks a field is skipped.
    static func systemChords(from entries: [Any], layout: KeyLayout = .positional) -> [CoreBridge.Chord] {
        var chords: [CoreBridge.Chord] = []
        for case let entry as [String: Any] in entries {
            guard (entry[symbolicEnabledKey] as? NSNumber)?.boolValue == true,
                  let keyCode = (entry[symbolicCodeKey] as? NSNumber)?.intValue,
                  let modifiers = (entry[symbolicModifiersKey] as? NSNumber)?.uint32Value,
                  let code = self.code(forMacKeyCode: UInt16(clamping: keyCode), layout: layout),
                  code != "Escape" else { continue }
            let chord = CoreBridge.Chord(modifiers: modifierNames(carbon: modifiers), key: code)
            if !chord.modifiers.isEmpty, !chords.contains(chord) { chords.append(chord) }
        }
        return chords
    }

    static let symbolicCodeKey = kHISymbolicHotKeyCode as String
    static let symbolicModifiersKey = kHISymbolicHotKeyModifiers as String
    static let symbolicEnabledKey = kHISymbolicHotKeyEnabled as String

    /// The system shortcuts on in System Settings › Keyboard › Keyboard
    /// Shortcuts, read now; nil when macOS doesn't say (the core then uses
    /// its fallback list).
    static func symbolicHotKeys(layout: KeyLayout = .positional) -> [CoreBridge.Chord]? {
        var array: Unmanaged<CFArray>?
        guard CopySymbolicHotKeys(&array) == noErr, let list = array?.takeRetainedValue() as? [Any] else {
            return nil
        }
        return systemChords(from: list, layout: layout)
    }

    /// A chord as keycaps: one per modifier glyph, then the key's label
    /// (`["⌃", "⌥", "Space"]`).
    static func keycaps(_ chord: CoreBridge.Chord) -> [String] {
        let glyphs = ["ctrl": "⌃", "alt": "⌥", "shift": "⇧", "meta": "⌘"]
        let key = CoreBridge.shortcutLabel(CoreBridge.Chord(modifiers: [], key: chord.key))
        return ["ctrl", "alt", "shift", "meta"].filter(chord.modifiers.contains).compactMap { glyphs[$0] } + [key]
    }
}

// MARK: - Hot keys

/// What registering a hot key said.
enum HotKeyResult: Equatable {
    case ok
    /// Another app holds the chord exclusively (`eventHotKeyExistsErr`).
    case taken
    case failed(OSStatus)
}

/// Global hot keys PowerUp can hold. The app uses `CarbonHotKeys`; tests use
/// a fake, so no test ever registers a real hot key.
@MainActor
protocol HotKeyRegistering: AnyObject {
    /// Who hears a press (`true`) or release (`false`) of a registered id.
    func setHandler(_ handler: @escaping (UInt32, Bool) -> Void)
    func register(id: UInt32, keyCode: UInt32, carbonModifiers: UInt32) -> HotKeyResult
    func unregister(id: UInt32)
    /// Lets every hot key go and removes whatever event handler holds a
    /// pointer back to the registrar; a later `register` starts again.
    func stop()
}

/// Carbon hot keys on the application event target. Nothing happens when it
/// is made: its event handler is installed with the first registration.
/// Events arrive on the main run loop, so the handler assumes main-actor
/// isolation, as the key taps' callback does.
@MainActor
final class CarbonHotKeys: HotKeyRegistering {
    /// `'PWUP'`, so only PowerUp's hot keys are taken from the event.
    nonisolated static let signature: OSType = 0x5057_5550

    private var handler: ((UInt32, Bool) -> Void)?
    private var eventHandler: EventHandlerRef?
    private var refs: [UInt32: EventHotKeyRef] = [:]

    init() {}

    func setHandler(_ handler: @escaping (UInt32, Bool) -> Void) {
        self.handler = handler
    }

    func register(id: UInt32, keyCode: UInt32, carbonModifiers: UInt32) -> HotKeyResult {
        let installed = installHandlerIfNeeded()
        guard installed == noErr else { return .failed(installed) }
        var ref: EventHotKeyRef?
        let status = RegisterEventHotKey(keyCode, carbonModifiers, EventHotKeyID(signature: Self.signature, id: id),
                                         GetApplicationEventTarget(), OptionBits(kEventHotKeyExclusive), &ref)
        if status == noErr, let ref {
            refs[id] = ref
            return .ok
        }
        return status == OSStatus(eventHotKeyExistsErr) ? .taken : .failed(status)
    }

    func unregister(id: UInt32) {
        if let ref = refs.removeValue(forKey: id) {
            UnregisterEventHotKey(ref)
        }
    }

    /// The handler holds an unretained pointer to this object, so it goes
    /// before the object can: every hot key unregistered, then the handler
    /// removed.
    func stop() {
        for ref in refs.values { UnregisterEventHotKey(ref) }
        refs.removeAll()
        if let eventHandler {
            RemoveEventHandler(eventHandler)
            self.eventHandler = nil
        }
    }

    private func installHandlerIfNeeded() -> OSStatus {
        guard eventHandler == nil else { return noErr }
        var types = [EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed)),
                     EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyReleased))]
        var ref: EventHandlerRef?
        let status = InstallEventHandler(GetApplicationEventTarget(), carbonHotKeyCallback, types.count, &types,
                                         Unmanaged.passUnretained(self).toOpaque(), &ref)
        if status == noErr { eventHandler = ref }
        return status
    }

    fileprivate func deliver(id: UInt32, pressed: Bool) {
        handler?(id, pressed)
    }
}

/// The Carbon callback: reads which of PowerUp's hot keys fired and whether
/// it went down or up, on the main run loop.
private func carbonHotKeyCallback(_ next: EventHandlerCallRef?, _ event: EventRef?,
                                  _ userData: UnsafeMutableRawPointer?) -> OSStatus {
    guard let event, let userData else { return OSStatus(eventNotHandledErr) }
    var hotKeyID = EventHotKeyID()
    let status = GetEventParameter(event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID),
                                   nil, MemoryLayout<EventHotKeyID>.size, nil, &hotKeyID)
    guard status == noErr, hotKeyID.signature == CarbonHotKeys.signature else { return OSStatus(eventNotHandledErr) }
    let pressed = GetEventKind(event) == UInt32(kEventHotKeyPressed)
    let id = hotKeyID.id
    MainActor.assumeIsolated {
        Unmanaged<CarbonHotKeys>.fromOpaque(userData).takeUnretainedValue().deliver(id: id, pressed: pressed)
    }
    return noErr
}
