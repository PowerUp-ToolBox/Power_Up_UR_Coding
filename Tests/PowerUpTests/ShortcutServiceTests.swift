import XCTest
import AppKit
import Carbon.HIToolbox
@testable import PowerUp

/// A hot-key registrar that never touches the system: it records what is
/// registered and lets a test press and release a registered chord. Every
/// test holds shortcuts through it, so none registers a real hot key.
@MainActor
final class FakeHotKeys: HotKeyRegistering {
    struct Registration: Equatable {
        let id: UInt32
        let keyCode: UInt32
        let carbonModifiers: UInt32
    }

    /// What a registration of a key code answers; `.ok` when not set.
    var results: [UInt32: HotKeyResult] = [:]
    private(set) var registered: [Registration] = []
    private(set) var registerCount = 0
    private(set) var unregistered: [UInt32] = []
    private var handler: ((UInt32, Bool) -> Void)?

    func setHandler(_ handler: @escaping (UInt32, Bool) -> Void) {
        self.handler = handler
    }

    func register(id: UInt32, keyCode: UInt32, carbonModifiers: UInt32) -> HotKeyResult {
        registerCount += 1
        let result = results[keyCode] ?? .ok
        if result == .ok {
            registered.append(Registration(id: id, keyCode: keyCode, carbonModifiers: carbonModifiers))
        }
        return result
    }

    func unregister(id: UInt32) {
        unregistered.append(id)
        registered.removeAll { $0.id == id }
    }

    private(set) var stopped = false

    func stop() {
        stopped = true
    }

    /// The registered chord's hot key, by its macOS key code and modifiers.
    func registration(keyCode: Int, modifiers: [String]) -> Registration? {
        registered.first {
            $0.keyCode == UInt32(keyCode) && $0.carbonModifiers == ShortcutKeys.carbonModifiers(modifiers)
        }
    }

    /// Presses or releases a registered chord; false when it isn't registered.
    @discardableResult
    func fire(keyCode: Int, modifiers: [String], pressed: Bool) -> Bool {
        guard let registration = registration(keyCode: keyCode, modifiers: modifiers) else { return false }
        handler?(registration.id, pressed)
        return true
    }
}

/// The macOS Shortcuts service (DESIGN v2.74 D): registrations follow the
/// claimed list, presses become phases through the core's key dedup, a
/// shortcut let go while held releases, and the recorder's rule. Nothing
/// here registers a real hot key or installs an event monitor.
@MainActor
final class ShortcutServiceTests: XCTestCase {

    private let ctrlAltP = RecordedShortcut(id: "shortcut-1", name: nil, modifiers: ["ctrl", "alt"], key: "KeyP")
    private let cmdShiftJ = RecordedShortcut(id: "shortcut-2", name: "Talk", modifiers: ["shift", "meta"],
                                             key: "KeyJ")

    private func makeService() -> (ShortcutService, FakeHotKeys, Phases) {
        let fake = FakeHotKeys()
        let service = AppStateTestEnvironment.makeShortcutService(registrar: fake)
        let phases = Phases()
        service.onPhase = { id, phase in phases.list.append("\(id) \(phase == .began ? "down" : "up")") }
        return (service, fake, phases)
    }

    final class Phases {
        var list: [String] = []
    }

    // MARK: Claims

    func testOnlyTheClaimedShortcutsAreRegisteredWithTheirKeyAndMask() {
        let (service, fake, _) = makeService()
        service.sync([ctrlAltP, cmdShiftJ], claimed: ["shortcut-1"])
        XCTAssertEqual(fake.registered.count, 1)
        XCTAssertEqual(fake.registered.first?.keyCode, UInt32(kVK_ANSI_P))
        XCTAssertEqual(fake.registered.first?.carbonModifiers, UInt32(controlKey | optionKey))
        XCTAssertEqual(service.claims, ["shortcut-1": "on"])
        XCTAssertEqual(service.registeredIDs, ["shortcut-1"])

        service.sync([ctrlAltP, cmdShiftJ], claimed: ["shortcut-1", "shortcut-2"])
        XCTAssertEqual(fake.registerCount, 2, "the one already held is not registered again")
        XCTAssertEqual(service.claims, ["shortcut-1": "on", "shortcut-2": "on"])

        service.sync([ctrlAltP, cmdShiftJ], claimed: [])
        XCTAssertTrue(fake.registered.isEmpty)
        XCTAssertEqual(service.claims, [:])
    }

    func testANewChordIsRegisteredAgainUnderANewHotKey() throws {
        let (service, fake, _) = makeService()
        service.sync([ctrlAltP], claimed: ["shortcut-1"])
        let first = try XCTUnwrap(fake.registered.first)
        var moved = ctrlAltP
        moved.key = "KeyK"
        service.sync([moved], claimed: ["shortcut-1"])
        XCTAssertEqual(fake.unregistered, [first.id])
        XCTAssertEqual(fake.registered.map(\.keyCode), [UInt32(kVK_ANSI_K)])
        XCTAssertNotEqual(fake.registered.first?.id, first.id)
    }

    func testTakenAndFailedAreReportedAndNotRetriedUntilTheChordChanges() {
        let (service, fake, _) = makeService()
        fake.results[UInt32(kVK_ANSI_P)] = .taken
        fake.results[UInt32(kVK_ANSI_J)] = .failed(-50)
        service.sync([ctrlAltP, cmdShiftJ], claimed: ["shortcut-1", "shortcut-2"])
        XCTAssertEqual(service.claims, ["shortcut-1": "taken", "shortcut-2": "failed"])
        XCTAssertTrue(fake.registered.isEmpty)

        service.sync([ctrlAltP, cmdShiftJ], claimed: ["shortcut-1", "shortcut-2"])
        XCTAssertEqual(fake.registerCount, 2, "the same wanted list is not tried again")

        var moved = ctrlAltP
        moved.key = "KeyO"
        service.sync([moved, cmdShiftJ], claimed: ["shortcut-1", "shortcut-2"])
        XCTAssertEqual(fake.registerCount, 3)
        XCTAssertEqual(service.claims["shortcut-1"], "on")
    }

    func testAPressAndReleaseArePhasesAndARepeatedPressIsDropped() {
        let (service, fake, phases) = makeService()
        service.sync([ctrlAltP], claimed: ["shortcut-1"])
        let chord = (kVK_ANSI_P, ["ctrl", "alt"])
        fake.fire(keyCode: chord.0, modifiers: chord.1, pressed: true)
        fake.fire(keyCode: chord.0, modifiers: chord.1, pressed: true)
        fake.fire(keyCode: chord.0, modifiers: chord.1, pressed: false)
        fake.fire(keyCode: chord.0, modifiers: chord.1, pressed: false)
        XCTAssertEqual(phases.list, ["shortcut-1 down", "shortcut-1 up"])
    }

    func testAShortcutLetGoWhileHeldReleases() {
        let (service, fake, phases) = makeService()
        service.sync([ctrlAltP], claimed: ["shortcut-1"])
        fake.fire(keyCode: kVK_ANSI_P, modifiers: ["ctrl", "alt"], pressed: true)
        service.sync([ctrlAltP], claimed: [])
        XCTAssertEqual(phases.list, ["shortcut-1 down", "shortcut-1 up"])
        XCTAssertTrue(fake.registered.isEmpty)
    }

    func testSleepReleasesEveryHeldShortcut() {
        let (service, fake, phases) = makeService()
        service.sync([ctrlAltP, cmdShiftJ], claimed: ["shortcut-1", "shortcut-2"])
        fake.fire(keyCode: kVK_ANSI_P, modifiers: ["ctrl", "alt"], pressed: true)
        fake.fire(keyCode: kVK_ANSI_J, modifiers: ["shift", "meta"], pressed: true)
        service.releaseHeld()
        XCTAssertEqual(phases.list, ["shortcut-1 down", "shortcut-2 down", "shortcut-1 up", "shortcut-2 up"])
        // A fresh key state: the next press begins again.
        fake.fire(keyCode: kVK_ANSI_P, modifiers: ["ctrl", "alt"], pressed: true)
        XCTAssertEqual(phases.list.last, "shortcut-1 down")
    }

    func testStopLetsEveryHotKeyGo() {
        let (service, fake, _) = makeService()
        service.sync([ctrlAltP, cmdShiftJ], claimed: ["shortcut-1", "shortcut-2"])
        service.stop()
        XCTAssertTrue(fake.registered.isEmpty)
        XCTAssertEqual(service.claims, [:])
        XCTAssertTrue(fake.stopped, "the registrar's event handler goes too")
    }

    // MARK: Keys

    func testTheKeyTableCoversEveryMacKeyOfTheCoreAndRoundTrips() {
        let codes = CoreBridge.shortcutKeyCodes(os: "macos")
        XCTAssertEqual(codes.count, 80)
        for code in codes {
            let keyCode = ShortcutKeys.macKeyCode(forCode: code)
            XCTAssertNotNil(keyCode, code)
            XCTAssertEqual(keyCode.flatMap { ShortcutKeys.code(forMacKeyCode: UInt16($0)) }, code)
        }
        XCTAssertNil(ShortcutKeys.macKeyCode(forCode: "F21"), "a PC-only key has no Mac key code")
        XCTAssertNil(ShortcutKeys.macKeyCode(forCode: "Insert"))
        XCTAssertNil(ShortcutKeys.code(forMacKeyCode: UInt16(kVK_ANSI_KeypadEnter)))
        XCTAssertEqual(ShortcutKeys.code(forMacKeyCode: UInt16(kVK_Escape)), "Escape")
    }

    func testModifierMasksRoundTrip() {
        let all = ["ctrl", "alt", "shift", "meta"]
        XCTAssertEqual(ShortcutKeys.carbonModifiers(all), UInt32(controlKey | optionKey | shiftKey | cmdKey))
        XCTAssertEqual(ShortcutKeys.modifierNames(carbon: ShortcutKeys.carbonModifiers(all)), all)
        XCTAssertEqual(ShortcutKeys.modifierNames(carbon: UInt32(cmdKey | alphaLock)), ["meta"],
                       "caps lock is not a modifier of a chord")
        XCTAssertEqual(ShortcutKeys.modifierNames([.command, .control, .capsLock]), ["ctrl", "meta"])
    }

    /// `CopySymbolicHotKeys()` entries, as fixed dictionaries: an enabled
    /// one with a known key is a system chord; a disabled one, an unknown
    /// key, one with no modifier and a malformed entry are not.
    func testTheSymbolicHotKeysBecomeSystemChords() {
        let code = ShortcutKeys.symbolicCodeKey
        let mods = ShortcutKeys.symbolicModifiersKey
        let enabled = ShortcutKeys.symbolicEnabledKey
        let entries: [Any] = [
            [code: NSNumber(value: kVK_Space), mods: NSNumber(value: controlKey | optionKey), enabled: true] as [String: Any],
            [code: NSNumber(value: kVK_Space), mods: NSNumber(value: cmdKey), enabled: false] as [String: Any],
            [code: NSNumber(value: kVK_ANSI_3), mods: NSNumber(value: cmdKey | shiftKey), enabled: NSNumber(value: 1)] as [String: Any],
            [code: NSNumber(value: 65535), mods: NSNumber(value: cmdKey), enabled: true] as [String: Any],
            [code: NSNumber(value: kVK_F11), mods: NSNumber(value: 0), enabled: true] as [String: Any],
            [code: NSNumber(value: kVK_LeftArrow), mods: NSNumber(value: controlKey | 0x80_0000), enabled: true] as [String: Any],
            [mods: NSNumber(value: cmdKey), enabled: true] as [String: Any],
            "not a dictionary",
        ]
        XCTAssertEqual(ShortcutKeys.systemChords(from: entries), [
            CoreBridge.Chord(modifiers: ["ctrl", "alt"], key: "Space"),
            CoreBridge.Chord(modifiers: ["shift", "meta"], key: "Digit3"),
            CoreBridge.Chord(modifiers: ["ctrl"], key: "ArrowLeft"),
        ])
    }

    func testALiveSystemShortcutIsRefusedWithTheSystemSettingsWords() {
        let service = ShortcutService(registrar: FakeHotKeys(), layout: { .positional },
                                      systemHotKeys: { _ in [CoreBridge.Chord(modifiers: ["ctrl", "alt"], key: "KeyK")] },
                                      voiceOver: { false }, secureInputCheck: { false })
        let check = CoreBridge.shortcutCheck(CoreBridge.Chord(modifiers: ["ctrl", "alt"], key: "KeyK"), existing: [],
                                             host: service.host)
        XCTAssertEqual(check?.refusal, "systemShortcut")
        XCTAssertEqual(check?.text, "⌃⌥K is a macOS shortcut that's on in System Settings › Keyboard › Keyboard "
                       + "Shortcuts. Turn it off there, or pick another.")
    }

    // MARK: Other layouts

    /// A German QWERTZ Mac: the keys at the US Y and Z places swap, the key
    /// at US Minus types ß and the one at US Slash types -.
    static let qwertz: KeyLayout = {
        var characters: [UInt16: String] = [:]
        for (keyCode, code) in ShortcutKeys.table where ShortcutKeys.characterKeyCodes.contains(UInt16(keyCode)) {
            if code.hasPrefix("Key") { characters[UInt16(keyCode)] = code.dropFirst(3).lowercased() }
            if code.hasPrefix("Digit") { characters[UInt16(keyCode)] = String(code.dropFirst(5)) }
        }
        characters[UInt16(kVK_ANSI_Y)] = "z"
        characters[UInt16(kVK_ANSI_Z)] = "y"
        characters[UInt16(kVK_ANSI_Minus)] = "ß"
        characters[UInt16(kVK_ANSI_Slash)] = "-"
        characters[UInt16(kVK_ANSI_Grave)] = "^"
        return KeyLayout(characters: characters)
    }()

    /// A French AZERTY Mac: A and Q swap, Z and W swap, M sits at US
    /// Semicolon and the US M place types a comma.
    static let azerty: KeyLayout = {
        var characters = qwertz.characters
        characters[UInt16(kVK_ANSI_Y)] = "y"
        characters[UInt16(kVK_ANSI_Z)] = "w"
        characters[UInt16(kVK_ANSI_W)] = "z"
        characters[UInt16(kVK_ANSI_A)] = "q"
        characters[UInt16(kVK_ANSI_Q)] = "a"
        characters[UInt16(kVK_ANSI_Semicolon)] = "m"
        characters[UInt16(kVK_ANSI_M)] = ","
        return KeyLayout(characters: characters)
    }()

    func testOnQWERTZAKeyIsNamedAndCheckedByTheCharacterItTypes() {
        var recorder = ShortcutRecorder()
        recorder.begin(layout: Self.qwertz)
        // ⌘ and the key at the US Z place, which types y: ⌘Y, not Undo.
        XCTAssertEqual(recorder.step(down(kVK_ANSI_Z, ["meta"])),
                       .chord(CoreBridge.Chord(modifiers: ["meta"], key: "KeyY")))
        recorder.begin(layout: Self.qwertz)
        // The key at the US Y place types z: ⌘Z, refused as Undo.
        guard case .chord(let undo) = recorder.step(down(kVK_ANSI_Y, ["meta"])) else { return XCTFail("a chord") }
        XCTAssertEqual(undo, CoreBridge.Chord(modifiers: ["meta"], key: "KeyZ"))
        XCTAssertEqual(CoreBridge.shortcutCheck(undo, existing: [])?.refusal, "everydayShortcut")
        XCTAssertEqual(CoreBridge.shortcutLabel(undo), "⌘Z")
        // ß has no name in the table: unknown, never "Minus" twice.
        recorder.begin(layout: Self.qwertz)
        guard case .chord(let eszett) = recorder.step(down(kVK_ANSI_Minus, ["ctrl", "alt"])) else { return XCTFail("a chord") }
        XCTAssertEqual(CoreBridge.shortcutCheck(eszett, existing: [])?.refusal, "unknownKey")
        recorder.begin(layout: Self.qwertz)
        XCTAssertEqual(recorder.step(down(kVK_ANSI_Slash, ["ctrl", "alt"])),
                       .chord(CoreBridge.Chord(modifiers: ["ctrl", "alt"], key: "Minus")))
        // Keys that type no character stay by place.
        recorder.begin(layout: Self.qwertz)
        XCTAssertEqual(recorder.step(down(kVK_Space, ["ctrl", "alt"])),
                       .chord(CoreBridge.Chord(modifiers: ["ctrl", "alt"], key: "Space")))
    }

    func testOnAZERTYTheMacsOwnShortcutsAreRefusedWhereTheyAre() {
        // ⌘ with the key at the US Q place types a: ⌘A (Select All), not
        // ⌘Q; ⌘ with the key at US A types q: ⌘Q (Quit).
        XCTAssertEqual(ShortcutKeys.code(forMacKeyCode: UInt16(kVK_ANSI_Q), layout: Self.azerty), "KeyA")
        XCTAssertEqual(ShortcutKeys.code(forMacKeyCode: UInt16(kVK_ANSI_A), layout: Self.azerty), "KeyQ")
        XCTAssertEqual(ShortcutKeys.code(forMacKeyCode: UInt16(kVK_ANSI_Z), layout: Self.azerty), "KeyW")
        XCTAssertEqual(ShortcutKeys.code(forMacKeyCode: UInt16(kVK_ANSI_Semicolon), layout: Self.azerty), "KeyM")
        XCTAssertEqual(ShortcutKeys.code(forMacKeyCode: UInt16(kVK_ANSI_M), layout: Self.azerty), "Comma")
        for (keyCode, refusal) in [(kVK_ANSI_A, "systemShortcut"), (kVK_ANSI_Z, "systemShortcut"),
                                   (kVK_ANSI_Semicolon, "systemShortcut")] {
            let code = ShortcutKeys.code(forMacKeyCode: UInt16(keyCode), layout: Self.azerty) ?? "?"
            XCTAssertEqual(CoreBridge.shortcutCheck(CoreBridge.Chord(modifiers: ["meta"], key: code), existing: [])?.refusal,
                           refusal, "⌘ with \(code)")
        }
    }

    func testAChordIsRegisteredOnTheKeyThatTypesItAndMovesWithTheLayout() {
        var layout = Self.qwertz
        let fake = FakeHotKeys()
        let service = ShortcutService(registrar: fake, layout: { layout }, systemHotKeys: { _ in nil },
                                      voiceOver: { false }, secureInputCheck: { false })
        let ctrlAltZ = RecordedShortcut(id: "shortcut-1", name: nil, modifiers: ["ctrl", "alt"], key: "KeyZ")
        service.sync([ctrlAltZ], claimed: ["shortcut-1"])
        XCTAssertNotNil(fake.registration(keyCode: kVK_ANSI_Y, modifiers: ["ctrl", "alt"]), "z is at the US Y place")
        XCTAssertEqual(service.claims, ["shortcut-1": "on"])
        // Switched to US: the same chord moves to the key that types z now.
        layout = .positional
        service.sync([ctrlAltZ], claimed: ["shortcut-1"])
        XCTAssertNil(fake.registration(keyCode: kVK_ANSI_Y, modifiers: ["ctrl", "alt"]))
        XCTAssertNotNil(fake.registration(keyCode: kVK_ANSI_Z, modifiers: ["ctrl", "alt"]))
        // A character no key of the layout types reads `layout`.
        layout = Self.qwertz
        let backquote = RecordedShortcut(id: "shortcut-2", name: nil, modifiers: ["ctrl", "alt"], key: "Backquote")
        service.sync([ctrlAltZ, backquote], claimed: ["shortcut-1", "shortcut-2"])
        XCTAssertEqual(service.claims["shortcut-2"], "layout")
    }

    func testSystemShortcutsAreReadByTheLayoutsCharacters() {
        let entries: [Any] = [[
            ShortcutKeys.symbolicCodeKey: NSNumber(value: kVK_ANSI_Y),
            ShortcutKeys.symbolicModifiersKey: NSNumber(value: UInt32(cmdKey | shiftKey)),
            ShortcutKeys.symbolicEnabledKey: NSNumber(value: true),
        ]]
        XCTAssertEqual(ShortcutKeys.systemChords(from: entries, layout: Self.qwertz),
                       [CoreBridge.Chord(modifiers: ["shift", "meta"], key: "KeyZ")])
    }

    func testKeycapsAreTheModifierGlyphsThenTheKey() {
        XCTAssertEqual(ShortcutKeys.keycaps(CoreBridge.Chord(modifiers: ["ctrl", "alt"], key: "Space")),
                       ["⌃", "⌥", "Space"])
        XCTAssertEqual(ShortcutKeys.keycaps(CoreBridge.Chord(modifiers: ["shift", "meta"], key: "KeyJ")),
                       ["⇧", "⌘", "J"])
    }

    // MARK: The recorder

    private func down(_ keyCode: Int, _ modifiers: [String], repeat isRepeat: Bool = false) -> ShortcutRecorder.Event {
        .keyDown(keyCode: UInt16(keyCode), modifiers: modifiers, isRepeat: isRepeat)
    }

    private func up(_ keyCode: Int, _ modifiers: [String]) -> ShortcutRecorder.Event {
        .keyUp(keyCode: UInt16(keyCode), modifiers: modifiers)
    }

    func testTheFirstKeyDownIsTheChordAndItsKeysAreSwallowedUntilUp() {
        var recorder = ShortcutRecorder()
        XCTAssertEqual(recorder.step(down(kVK_ANSI_D, ["meta"])), .pass, "not recording: the window's")
        recorder.begin()
        XCTAssertEqual(recorder.step(.flagsChanged(modifiers: ["ctrl"])), .preview(["ctrl"]))
        XCTAssertEqual(recorder.step(.flagsChanged(modifiers: ["ctrl", "alt"])), .preview(["ctrl", "alt"]))
        XCTAssertEqual(recorder.step(down(kVK_Space, ["ctrl", "alt"])),
                       .chord(CoreBridge.Chord(modifiers: ["ctrl", "alt"], key: "Space")))
        recorder.end()
        XCTAssertTrue(recorder.wantsKeys, "Space is still down")
        XCTAssertEqual(recorder.step(down(kVK_Space, ["ctrl", "alt"], repeat: true)), .swallow)
        XCTAssertEqual(recorder.step(up(kVK_Space, ["ctrl", "alt"])), .swallow,
                       "Space's release never clicks the focused button")
        XCTAssertEqual(recorder.step(.flagsChanged(modifiers: ["alt"])), .swallow)
        XCTAssertTrue(recorder.wantsKeys)
        XCTAssertEqual(recorder.step(.flagsChanged(modifiers: [])), .swallow)
        XCTAssertFalse(recorder.wantsKeys)
        XCTAssertEqual(recorder.step(down(kVK_ANSI_D, ["meta"])), .pass)
    }

    func testARefusedChordHeldDownIsNotTriedAgainButAFreshKeyIs() {
        var recorder = ShortcutRecorder()
        recorder.begin()
        XCTAssertEqual(recorder.step(down(kVK_ANSI_C, ["meta"])),
                       .chord(CoreBridge.Chord(modifiers: ["meta"], key: "KeyC")))
        // Refused: recording stays on, and the held chord doesn't repeat.
        XCTAssertEqual(recorder.step(down(kVK_ANSI_C, ["meta"], repeat: true)), .swallow)
        XCTAssertEqual(recorder.step(up(kVK_ANSI_C, ["meta"])), .swallow)
        XCTAssertEqual(recorder.step(.flagsChanged(modifiers: [])), .preview([]))
        XCTAssertEqual(recorder.step(down(kVK_ANSI_P, ["ctrl", "alt"])),
                       .chord(CoreBridge.Chord(modifiers: ["ctrl", "alt"], key: "KeyP")))
    }

    func testAFreshKeyWithTheRefusedChordsModifierStillHeldRecords() {
        var recorder = ShortcutRecorder()
        recorder.begin()
        XCTAssertEqual(recorder.step(down(kVK_ANSI_C, ["ctrl"])),
                       .chord(CoreBridge.Chord(modifiers: ["ctrl"], key: "KeyC")))
        // ⌃C refused; C comes up with ⌃ still down, then ⌃J.
        XCTAssertEqual(recorder.step(up(kVK_ANSI_C, ["ctrl"])), .swallow)
        XCTAssertEqual(recorder.step(down(kVK_ANSI_J, ["ctrl"])),
                       .chord(CoreBridge.Chord(modifiers: ["ctrl"], key: "KeyJ")), "a new try, not swallowed")
        // ⌘X while C is still down is a new chord too.
        recorder.begin()
        XCTAssertEqual(recorder.step(down(kVK_ANSI_C, ["meta"])),
                       .chord(CoreBridge.Chord(modifiers: ["meta"], key: "KeyC")))
        XCTAssertEqual(recorder.step(down(kVK_ANSI_X, ["meta"])),
                       .chord(CoreBridge.Chord(modifiers: ["meta"], key: "KeyX")))
        // Recorded: J's and ⌃'s releases stay the recorder's.
        recorder.end()
        XCTAssertEqual(recorder.step(down(kVK_ANSI_X, ["meta"], repeat: true)), .swallow)
        XCTAssertTrue(recorder.wantsKeys)
    }

    func testEscapeCancelsWithOrWithoutModifiers() {
        var recorder = ShortcutRecorder()
        recorder.begin()
        XCTAssertEqual(recorder.step(down(kVK_Escape, [])), .cancel)
        recorder.end()
        XCTAssertEqual(recorder.step(up(kVK_Escape, [])), .swallow, "Escape's release stays the recorder's")
        XCTAssertFalse(recorder.wantsKeys)
        recorder.begin()
        XCTAssertEqual(recorder.step(down(kVK_Escape, ["meta"])), .cancel)
    }

    func testAKeyTheTableDoesNotHaveGoesToTheCoreAsUnknown() throws {
        var recorder = ShortcutRecorder()
        recorder.begin()
        guard case .chord(let chord) = recorder.step(down(kVK_ANSI_KeypadEnter, ["ctrl", "alt"])) else {
            return XCTFail("a keypad key is a chord the core refuses")
        }
        XCTAssertEqual(CoreBridge.shortcutCheck(chord, existing: [])?.refusal, "unknownKey")
    }

    func testResetForgetsKeysThatAreStillDown() {
        var recorder = ShortcutRecorder()
        recorder.begin()
        _ = recorder.step(down(kVK_ANSI_P, ["ctrl", "alt"]))
        recorder.reset()
        XCTAssertFalse(recorder.wantsKeys)
    }

    func testAKeyDownWithNoModifierEndsAStaleSwallow() {
        var recorder = ShortcutRecorder()
        recorder.begin()
        _ = recorder.step(down(kVK_ANSI_P, ["ctrl", "alt"]))
        recorder.end()
        // P's release and the modifiers' went to another window.
        XCTAssertEqual(recorder.step(down(kVK_ANSI_P, [])), .pass)
        XCTAssertFalse(recorder.wantsKeys)
    }

    func testTheQuietTimerSetsWaitedOnlyWithNoKeySince() {
        let (service, _, _) = makeService()
        service.beginRecording(id: nil)
        let token = service.quietToken
        service.markWaited(token: token)
        XCTAssertTrue(service.waited)

        service.beginRecording(id: nil)
        let stale = service.quietToken
        _ = service.recorderStep(down(kVK_ANSI_C, ["meta"]))
        service.refused("no")
        service.markWaited(token: stale)
        XCTAssertFalse(service.waited, "a key came since")
        service.cancelRecording()
        service.markWaited(token: service.quietToken)
        XCTAssertFalse(service.waited, "not recording")
    }

    func testRecordingTracksThePreviewTheRefusalAndTheCaution() {
        let (service, _, _) = makeService()
        service.beginRecording(id: "shortcut-1")
        XCTAssertEqual(service.recording?.id, "shortcut-1")
        _ = service.recorderStep(.flagsChanged(modifiers: ["meta"]))
        XCTAssertEqual(service.preview, ["meta"])
        _ = service.recorderStep(down(kVK_ANSI_C, ["meta"]))
        XCTAssertEqual(service.preview, [])
        service.refused("⌘C is Copy in every app. Pick another.")
        XCTAssertTrue(service.isRecording)
        XCTAssertEqual(service.refusal, "⌘C is Copy in every app. Pick another.")
        service.recorded(caution: "Many apps use ⌘J.")
        XCTAssertFalse(service.isRecording)
        XCTAssertNil(service.refusal)
        XCTAssertEqual(service.caution, "Many apps use ⌘J.")
    }

    func testSecureInputIsReadWhenAsked() {
        var on = false
        let service = ShortcutService(registrar: FakeHotKeys(), layout: { .positional }, systemHotKeys: { _ in nil },
                                      voiceOver: { false }, secureInputCheck: { on })
        service.refreshSecureInput()
        XCTAssertFalse(service.secureInput)
        on = true
        service.refreshSecureInput()
        XCTAssertTrue(service.secureInput)
    }
}
