import XCTest
@testable import PowerUp

/// Plays `Tests/Fixtures/device/plugin-inventory.json` and
/// `plugin-write-through.json` (DESIGN v2.28) through the bridge; the Rust
/// core plays the same files (`rust/powerup-core/tests/inventory.rs`).
/// Then checks that AppState and the pickers read the same list.
@MainActor
final class PluginInventoryTests: XCTestCase {

    private static let area = "device"

    private struct InventoryInput: Decodable {
        struct File: Decodable { let name: String; let text: JSONValue }
        struct Device: Decodable { let connection: UInt64; let profileID: String; let displayName: String }
        let disabled: [String]
        let trusted: [String]
        let files: [File]
        let registered: [Device]
        let unavailable: [String: String]
    }

    private func value(_ entry: CoreBridge.PluginEntry) -> JSONValue {
        let source: JSONValue
        switch entry.source {
        case .builtIn: source = .string("builtIn")
        case .userFile(let fileName): source = .object(["userFile": .string(fileName)])
        case .connection(let connection): source = .object(["connection": .integer(Int64(connection))])
        }
        let state: JSONValue
        switch entry.state {
        case .on: state = .string("on")
        case .off: state = .string("off")
        case .unavailable(let reason): state = .object(["unavailable": .string(reason)])
        case .failed(let error): state = .object(["failed": .string(error)])
        }
        var object: [String: JSONValue] = [
            "key": .string(entry.key), "kind": .string(entry.kind == .profile ? "profile" : "harness"),
            "id": .string(entry.id), "displayName": .string(entry.displayName),
            "source": source, "state": state,
        ]
        if let trusted = entry.trusted { object["trusted"] = .bool(trusted) }
        return .object(object)
    }

    func testPluginInventoryTable() throws {
        let fileName = "plugin-inventory.json"
        let table = try TextSafetyFixtures.load(fileName, area: Self.area, input: InventoryInput.self,
                                                expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(table, fileName)
        for fixtureCase in table.cases {
            let input = fixtureCase.input
            let files = try input.files.map { (name: $0.name, bytes: try FixtureLine.bytes($0.text)) }
            let load = CoreBridge.loadProfiles(files)
            let registered = input.registered.map {
                (connection: $0.connection,
                 profile: DeviceProfile(id: $0.profileID, displayName: $0.displayName, controls: []))
            }
            let entries = CoreBridge.pluginInventory(disabled: input.disabled, trusted: input.trusted,
                                                     profiles: load.profiles, problems: load.problems,
                                                     registered: registered, unavailable: input.unavailable)
            let actual = JSONValue.array(entries.map(value))
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
        }
    }

    private struct WriteInput: Decodable {
        struct Edit: Decodable { let enable: String?; let trust: String?; let on: Bool }
        let disabled: [String]
        let trusted: [String]
        let edit: Edit
    }

    func testPluginWriteThroughTable() throws {
        let fileName = "plugin-write-through.json"
        let table = try TextSafetyFixtures.load(fileName, area: Self.area, input: WriteInput.self,
                                                expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(table, fileName)
        for fixtureCase in table.cases {
            var config = AppConfig.defaultConfig()
            config.disabledPlugins = fixtureCase.input.disabled
            config.trustedDeviceProfiles = fixtureCase.input.trusted
            let edit = fixtureCase.input.edit
            if let key = edit.enable {
                config.setPlugin(key, enabled: edit.on)
            } else {
                config.setDeviceTrust(edit.trust ?? "", trusted: edit.on)
            }
            let actual = JSONValue.object([
                "disabled": .array(config.disabledPlugins.map(JSONValue.string)),
                "trusted": .array(config.trustedDeviceProfiles.map(JSONValue.string)),
            ])
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
        }
    }

    // MARK: AppState and the pickers

    func testAppStatesListHasTheRegisteredDeviceAndItsTrust() throws {
        var config = AppConfig.defaultConfig()
        config.trustedDeviceProfiles = ["fake-pedal"]
        let env = try AppStateTestEnvironment(config: config)
        defer { env.tearDown() }
        let app = env.makeAppState()
        let pedal = DeviceProfile(id: "fake-pedal", displayName: "Fake Pedal", controls: [
            ControlDescriptor(id: "pedal", kind: .button, displayName: "Pedal", symbolName: "circle"),
        ])
        app.listener.onDeviceRegistration?(3, ProfileFile(profile: pedal, defaultMapping: [:], match: nil,
                                                          reportJSON: nil))
        let row = app.pluginInventory.first { $0.source == .connection(connection: 3) }
        XCTAssertEqual(row?.displayName, "Fake Pedal")
        XCTAssertEqual(row?.trusted, true)
        XCTAssertEqual(app.pluginInventory.filter { $0.source == .builtIn }.count, 10, "5 profiles, 5 adapters")

        app.configStore.config.setDeviceTrust("fake-pedal", trusted: false)
        XCTAssertEqual(app.pluginInventory.first { $0.source == .connection(connection: 3) }?.trusted, false,
                       "the trust switch writes through, and the list reads it back")
    }

    func testTheControllerMenuHidesPadsWhoseProfileIsOff() {
        var config = AppConfig.defaultConfig()
        config.setPlugin(CoreBridge.pluginKey(.profile, DeviceProfile.xboxID), enabled: false)
        let xbox = ConnectedController(id: "Xbox/1", profileID: DeviceProfile.xboxID, displayName: "Xbox")
        let pad = ConnectedController(id: "DualSense/1", profileID: DeviceProfile.dualSenseID, displayName: "DualSense")
        XCTAssertEqual(ViewLogic.pickableControllers([xbox, pad], pinnedID: nil, config: config), [pad])
        XCTAssertEqual(ViewLogic.pickableControllers([xbox, pad], pinnedID: "Xbox/1", config: config), [xbox, pad],
                       "a pinned pad stays visible")
    }

    func testTheMappingTabsHideOffProfilesUnlessInUse() {
        var config = AppConfig.defaultConfig()
        config.setPlugin("profile:media-keys", enabled: false)
        config.setPlugin("profile:xbox", enabled: false)
        let ids = [DeviceProfile.dualSenseID, DeviceProfile.xboxID, DeviceProfile.mediaKeysID]
        XCTAssertEqual(ViewLogic.shownMappingProfiles(ids, keep: [nil], config: config), [DeviceProfile.dualSenseID])
        XCTAssertEqual(ViewLogic.shownMappingProfiles(ids, keep: [DeviceProfile.xboxID], config: config),
                       [DeviceProfile.dualSenseID, DeviceProfile.xboxID])
    }

    func testTheHarnessPickersHideOffAdaptersButNeverTheSelectedOne() {
        var config = AppConfig.defaultConfig()
        config.harnessKind = "claude"
        config.acpAgent = "opencode"
        for agent in ["claudeBridge", "codexBridge", "custom"] { config.setPlugin("harness:acp:\(agent)", enabled: false) }
        XCTAssertEqual(ViewLogic.shownACPAgents(config: config), ["opencode"])
        XCTAssertEqual(ViewLogic.shownHarnessKinds(config: config), ["claude", "acp"])

        config.setPlugin("harness:acp:opencode", enabled: false)
        XCTAssertEqual(ViewLogic.shownHarnessKinds(config: config), ["claude"], "no ACP agent left on")
        config.harnessKind = "acp"
        config.setPlugin("harness:claude", enabled: false)
        XCTAssertEqual(ViewLogic.shownHarnessKinds(config: config), ["acp"], "the selected kind stays")
        XCTAssertEqual(ViewLogic.shownACPAgents(config: config), ["opencode"], "the selected agent stays")
    }

    // MARK: Settings → Plugins rows (DESIGN v2.29)

    private func entries(disabled: [String] = [], files: [(String, String)] = [],
                         registered: [(UInt64, String)] = [], trusted: [String] = []) -> [CoreBridge.PluginEntry] {
        let load = CoreBridge.loadProfiles(files.map { (name: $0.0, bytes: Data($0.1.utf8)) })
        return CoreBridge.pluginInventory(
            disabled: disabled, trusted: trusted, profiles: load.profiles, problems: load.problems,
            registered: registered.map { (connection: $0.0, profile: DeviceProfile(id: $0.1, displayName: $0.1, controls: [])) })
    }

    func testTheListIsGroupedProfilesThenHarnesses() {
        let groups = ViewLogic.pluginGroups(entries())
        XCTAssertEqual(groups.map(\.title), ["Profiles", "Harnesses"])
        XCTAssertEqual(groups[0].entries.count, 5)
        XCTAssertEqual(groups[1].entries.map(\.displayName),
                       ["Claude Code", "opencode", "Claude Code (ACP bridge)", "Codex (ACP bridge)", "Custom command"])
    }

    func testEachRowSaysWhereItCameFrom() {
        let list = entries(files: [("pedal.json", #"{"formatVersion":1,"id":"acme","displayName":"Acme","controls":[{"id":"a","kind":"button","displayName":"A","symbolName":"a.circle"}]}"#)],
                           registered: [(4, "fake-pedal")])
        XCTAssertEqual(list.map(ViewLogic.pluginSource).filter { !$0.hasPrefix("Built in") },
                       ["Profiles folder · pedal.json", "Registered by a connected script · connection 4"])
    }

    func testAFailedFileShowsItsErrorAndCantBeToggled() throws {
        let failed = try XCTUnwrap(entries(files: [("bad.json", "{")]).first { $0.id == "bad.json" })
        XCTAssertEqual(ViewLogic.pluginProblem(failed), "Didn't load: It isn't valid JSON (line 1, column 1).")
        XCTAssertFalse(ViewLogic.pluginIsOn(failed))
    }

    func testTogglingARowHidesItFromThePickers() throws {
        var config = AppConfig.defaultConfig()
        let xbox = try XCTUnwrap(entries().first { $0.id == DeviceProfile.xboxID })
        XCTAssertTrue(ViewLogic.pluginIsOn(xbox))
        XCTAssertNil(ViewLogic.pluginProblem(xbox))
        config.setPlugin(xbox.key, enabled: false)
        let off = try XCTUnwrap(entries(disabled: config.disabledPlugins).first { $0.id == DeviceProfile.xboxID })
        XCTAssertFalse(ViewLogic.pluginIsOn(off))
        XCTAssertEqual(ViewLogic.shownMappingProfiles([DeviceProfile.xboxID], keep: [nil], config: config), [])
    }

    func testOnlyARegisteredDeviceHasATrustSwitch() {
        let list = entries(registered: [(2, "fake-pedal")], trusted: ["fake-pedal"])
        XCTAssertEqual(list.filter { $0.trusted != nil }.map(\.id), ["fake-pedal"])
        XCTAssertEqual(list.first { $0.trusted != nil }?.trusted, true)
    }
}

