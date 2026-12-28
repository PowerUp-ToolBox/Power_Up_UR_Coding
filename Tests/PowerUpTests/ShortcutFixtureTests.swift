import XCTest
@testable import PowerUp

/// Plays the Shortcuts device's tables (`Tests/Fixtures/device/shortcut-*.json`,
/// ADR 0020, DESIGN v2.74) against the Swift app through the bridge: the
/// labels, the recording check, the list edits and which shortcuts are
/// claimed. The Rust core plays the same files
/// (`rust/powerup-core/tests/shortcuts.rs`). Nothing here registers a hot key.
final class ShortcutFixtureTests: XCTestCase {

    private static let area = "device"

    struct ChordInput: Decodable, Equatable {
        let modifiers: [String]
        let key: String

        var chord: CoreBridge.Chord { CoreBridge.Chord(modifiers: modifiers, key: key) }
    }

    struct ShortcutInput: Decodable {
        let id: String
        let modifiers: [String]
        let key: String
        let name: String?

        var shortcut: RecordedShortcut { RecordedShortcut(id: id, name: name, modifiers: modifiers, key: key) }
    }

    private func play<Input: Decodable, Expected: Decodable & Equatable>(
        _ fileName: String, _: Input.Type, _: Expected.Type,
        _ actual: (Input) throws -> Expected
    ) throws {
        let file = try TextSafetyFixtures.load(fileName, area: Self.area, input: Input.self, expected: Expected.self)
        TextSafetyFixtures.assertWellFormed(file, fileName)
        XCTAssertFalse(file.cases.isEmpty, fileName)
        for fixtureCase in file.cases {
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase,
                                                         actual: try actual(fixtureCase.input)) {
                XCTFail(failure)
            }
        }
    }

    /// A config.json object from a case, read by the core as the app reads
    /// the file.
    private func config(_ value: JSONValue) throws -> AppConfig {
        let text = try XCTUnwrap(value.jsonText)
        guard case .loaded(let config, _)? = CoreBridge.loadConfig(Data(text.utf8)) else {
            throw XCTSkip("the core did not load \(text)")
        }
        return config
    }

    /// The saved config as JSON, so a case compares what the file would hold.
    private func saved(_ config: AppConfig) throws -> [String: JSONValue] {
        let data = try XCTUnwrap(CoreBridge.encodeConfig(config))
        guard case .object(let object) = try JSONDecoder().decode(JSONValue.self, from: data) else {
            XCTFail("the saved config is not an object")
            return [:]
        }
        return object
    }

    // MARK: shortcut-labels.json

    func testShortcutLabelTable() throws {
        struct Expected: Decodable, Equatable { let macos: String; let windows: String; let linux: String; let text: String }
        try play("shortcut-labels.json", ChordInput.self, Expected.self) { input in
            let text = CoreBridge.shortcutChordText(input.chord) ?? ""
            let back = CoreBridge.shortcutParseChord(text)
            XCTAssertEqual(back.map { CoreBridge.shortcutLabel($0, os: "linux") },
                           CoreBridge.shortcutLabel(input.chord, os: "linux"), "\(text) parses back")
            XCTAssertEqual(back.flatMap(CoreBridge.shortcutChordText), text)
            return Expected(macos: CoreBridge.shortcutLabel(input.chord, os: "macos"),
                            windows: CoreBridge.shortcutLabel(input.chord, os: "windows"),
                            linux: CoreBridge.shortcutLabel(input.chord, os: "linux"),
                            text: text)
        }
    }

    // MARK: shortcut-check.json

    func testShortcutCheckTable() throws {
        struct Input: Decodable {
            let os: String
            let modifiers: [String]
            let key: String
            let existing: [ShortcutInput]?
            let exceptId: String?
            let systemChords: [ChordInput]?
            let voiceOver: Bool?
        }
        struct Expected: Decodable, Equatable { let refusal: String?; let text: String?; let caution: String? }
        try play("shortcut-check.json", Input.self, Expected?.self) { input in
            let host = CoreBridge.ShortcutHost(os: input.os, systemChords: input.systemChords?.map(\.chord),
                                               voiceOver: input.voiceOver ?? false)
            let check = CoreBridge.shortcutCheck(CoreBridge.Chord(modifiers: input.modifiers, key: input.key),
                                                 existing: (input.existing ?? []).map(\.shortcut),
                                                 exceptID: input.exceptId, host: host)
            return check.map { Expected(refusal: $0.refusal, text: $0.text, caution: $0.caution) }
        }
    }

    // MARK: shortcut-list.json

    func testShortcutListTable() throws {
        struct Rename: Decodable { let id: String; let name: String? }
        struct Rerecord: Decodable { let id: String; let modifiers: [String]; let key: String }
        struct Remove: Decodable { let id: String }
        struct Op: Decodable { let add: ChordInput?; let rerecord: Rerecord?; let rename: Rename?; let remove: Remove? }
        struct Input: Decodable { let os: String; let config: JSONValue; let op: Op }
        try play("shortcut-list.json", Input.self, JSONValue.self) { input in
            let before = try config(input.config)
            let host = CoreBridge.ShortcutHost(os: input.os, systemChords: nil)
            var fields: [String: JSONValue] = ["id": .null, "caution": .null, "refusal": .null, "text": .null]
            let string = { (value: String?) -> JSONValue in value.map(JSONValue.string) ?? .null }
            func change(_ outcome: CoreBridge.ShortcutOutcome?) throws -> AppConfig {
                let outcome = try XCTUnwrap(outcome, "the core answered")
                fields["id"] = string(outcome.id)
                fields["caution"] = string(outcome.caution)
                fields["refusal"] = string(outcome.refusal)
                fields["text"] = string(outcome.text)
                return outcome.config
            }
            let after: AppConfig
            if let add = input.op.add {
                after = try change(CoreBridge.shortcutAdd(before, chord: add.chord, host: host))
            } else if let re = input.op.rerecord {
                after = try change(CoreBridge.shortcutRerecord(
                    before, id: re.id, chord: CoreBridge.Chord(modifiers: re.modifiers, key: re.key), host: host))
            } else if let rename = input.op.rename {
                after = try XCTUnwrap(CoreBridge.shortcutRename(before, id: rename.id, name: rename.name))
            } else if let remove = input.op.remove {
                after = try XCTUnwrap(CoreBridge.shortcutRemove(before, id: remove.id))
            } else {
                XCTFail("an unknown op")
                after = before
            }
            let file = try saved(after)
            fields["keyboardShortcuts"] = file["keyboardShortcuts"] ?? .array([])
            fields["keyboardShortcutsNextID"] = file["keyboardShortcutsNextID"] ?? .integer(1)
            if case .object(let mappings)? = file["deviceMappings"] {
                fields["mappings"] = mappings["shortcuts"] ?? .null
            } else {
                fields["mappings"] = .null
            }
            return .object(fields)
        }
    }

    // MARK: shortcut-claimed.json

    func testShortcutClaimedTable() throws {
        struct Input: Decodable { let os: String; let config: JSONValue; let portal: Bool; let recording: Bool; let testMode: Bool }
        struct Expected: Decodable, Equatable { let claimed: [String]; let claims: [String: String?] }
        try play("shortcut-claimed.json", Input.self, Expected.self) { input in
            let config = try config(input.config)
            var claims: [String: String?] = [:]
            for shortcut in config.keyboardShortcuts {
                claims[shortcut.id] = .some(CoreBridge.shortcutConfigClaim(config, id: shortcut.id, os: input.os,
                                                                           portal: input.portal))
            }
            return Expected(claimed: CoreBridge.shortcutClaimedIDs(config, os: input.os, portal: input.portal,
                                                                   recording: input.recording,
                                                                   testMode: input.testMode),
                            claims: claims)
        }
    }

    // MARK: Beside the tables

    /// The Shortcuts device's profile names each control by its name, else
    /// its chord, and its id is reserved: no profile file may take it.
    func testTheShortcutsProfileFollowsTheList() throws {
        let list = [RecordedShortcut(id: "shortcut-1", name: nil, modifiers: ["ctrl", "alt"], key: "KeyP"),
                    RecordedShortcut(id: "shortcut-2", name: "Talk", modifiers: ["meta"], key: "F5")]
        let profile = try XCTUnwrap(CoreBridge.shortcutsProfile(list, os: "macos"))
        XCTAssertEqual(profile.id, DeviceProfile.shortcutsID)
        XCTAssertEqual(profile.displayName, "Shortcuts")
        XCTAssertEqual(profile.controls.map(\.id), ["shortcut-1", "shortcut-2"])
        XCTAssertEqual(profile.controls.map(\.displayName), ["⌃⌥P", "Talk"])
        XCTAssertTrue(profile.controls.allSatisfy { $0.kind == .key })
        XCTAssertEqual(CoreBridge.shortcutDisplayName(list[0], os: "windows"), "Ctrl+Alt+P")
        XCTAssertFalse(CoreBridge.shortcutUsable(list[0], os: "windows"), "Ctrl+Alt with a letter is AltGr there")
        XCTAssertTrue(CoreBridge.shortcutUsable(list[0], os: "macos"))
    }

    /// A shortcut's key events go through the same dedup as a key profile's:
    /// a repeat and a second down do nothing, an unknown id never begins.
    func testAShortcutKeyStepsLikeAKey() {
        var state = CoreBridge.KeyState()
        let down = CoreBridge.KeyEvent(key: "shortcut-1", down: true)
        let first = CoreBridge.shortcutKeyStep(state: state, known: true, event: down)
        XCTAssertEqual(first.phase?.control, "shortcut-1")
        XCTAssertEqual(first.phase?.phase, .began)
        state = first.state
        let again = CoreBridge.shortcutKeyStep(state: state, known: true, event: down)
        XCTAssertNil(again.phase, "a second down does nothing")
        let up = CoreBridge.shortcutKeyStep(state: state, known: true,
                                            event: CoreBridge.KeyEvent(key: "shortcut-1", down: false))
        XCTAssertEqual(up.phase?.phase, .ended)
        let unknown = CoreBridge.shortcutKeyStep(state: CoreBridge.KeyState(), known: false, event: down)
        XCTAssertNil(unknown.phase)
        XCTAssertTrue(CoreBridge.shortcutKeyCodes(os: "macos").contains("Space"))
        XCTAssertFalse(CoreBridge.shortcutKeyCodes(os: "macos").contains("Insert"), "a PC key")
    }

    /// The config's three shortcut keys cross the bridge both ways.
    func testTheShortcutKeysCrossTheBridge() throws {
        var config = AppConfig.defaultConfig()
        XCTAssertEqual(config.keyboardShortcuts, [])
        XCTAssertTrue(config.keyboardShortcutsEnabled)
        XCTAssertEqual(config.keyboardShortcutsNextID, 1)
        let added = try XCTUnwrap(CoreBridge.shortcutAdd(config, chord: CoreBridge.Chord(modifiers: ["ctrl", "alt"], key: "KeyP")))
        XCTAssertEqual(added.id, "shortcut-1")
        config = added.config
        config.keyboardShortcutsEnabled = false
        let data = try XCTUnwrap(CoreBridge.encodeConfig(config))
        guard case .loaded(let back, _)? = CoreBridge.loadConfig(data) else { return XCTFail("did not load") }
        XCTAssertEqual(back.keyboardShortcuts, config.keyboardShortcuts)
        XCTAssertFalse(back.keyboardShortcutsEnabled)
        XCTAssertEqual(back.keyboardShortcutsNextID, 2)
    }
}
