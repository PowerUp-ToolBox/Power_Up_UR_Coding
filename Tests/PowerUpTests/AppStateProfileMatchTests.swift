import XCTest
@testable import PowerUp

/// Profile files' match rules applied when a gamepad connects (#270,
/// DESIGN v2.61), through the AppState seam: a sandboxed profiles folder
/// (never ~/Library/Application Support/PowerUp/Profiles), a simulated pad
/// and a fake harness.
@MainActor
final class AppStateProfileMatchTests: XCTestCase {

    private var env: AppStateTestEnvironment!
    private var projectDir: URL!
    private var folder: URL!

    override func setUpWithError() throws {
        let sandbox = FileManager.default.temporaryDirectory
            .appendingPathComponent("powerup-match-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: sandbox, withIntermediateDirectories: true)
        projectDir = sandbox
        var config = AppConfig.defaultConfig()
        config.listenerToken = "test-token"
        config.ttsEnabled = false
        config.projectDir = sandbox.path
        env = try AppStateTestEnvironment(config: config)
        folder = env.directory.appendingPathComponent("Profiles", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        env.tearDown()
        env = nil
        if let projectDir { try? FileManager.default.removeItem(at: projectDir) }
        projectDir = nil
        folder = nil
    }

    /// An 8BitDo-style file: a name rule, two buttons bound to elements,
    /// the south one sending a prompt by default.
    private let acmePad = """
    {"formatVersion": 1, "id": "acme-pad", "displayName": "Acme Pad",
     "controls": [
       {"id": "jump", "kind": "button", "displayName": "Jump", "symbolName": "j.circle", "element": "south"},
       {"id": "dash", "kind": "button", "displayName": "Dash", "symbolName": "d.circle", "element": "east"}
     ],
     "defaultMapping": {"jump": {"sendPrompt": {"_0": "Run the tests"}}},
     "match": {"namePattern": "8BitDo*"}}
    """

    private func writeFile() throws {
        try Data(acmePad.utf8).write(to: folder.appendingPathComponent("acme.json"))
    }

    private func library() -> ProfileLibrary {
        let library = ProfileLibrary(directory: folder)
        library.rescan()
        return library
    }

    func testAMatchingFileDrivesThePadAndSaysWhy() async throws {
        try writeFile()
        let controller = ControllerService()
        let harness = FakeHarnessAdapter()
        let app = env.makeAppState(controller: controller, profileLibrary: library(), harness: harness)
        controller.simulateConnect(name: "8BitDo Pro 2", isDualSense: false)

        XCTAssertEqual(controller.active?.profileID, "acme-pad")
        XCTAssertEqual(controller.activeProfile?.source, .matched)
        XCTAssertEqual(controller.activeProfile?.reason, "Matched acme.json by name \"8BitDo*\"")
        XCTAssertEqual(DeviceProfile.shown(forProfileID: "acme-pad").displayName, "Acme Pad",
                       "the window can name the file's profile")

        controller.simulateElement("south", pressed: true)
        controller.simulateElement("south", pressed: false)
        await settle(until: harness.calls.last == .send("Run the tests"))
        _ = app
    }

    func testAPadThatMatchesNothingKeepsItsBuiltInProfile() throws {
        try writeFile()
        let controller = ControllerService()
        let app = env.makeAppState(controller: controller, profileLibrary: library())
        controller.simulateConnect(name: "Cheap Pad", isDualSense: false)
        XCTAssertEqual(controller.active?.profileID, "generic-gamepad")
        XCTAssertEqual(controller.activeProfile?.reason, "Built in for this kind of controller")
        _ = app
    }

    func testAPickByHandWinsAndIsSaved() throws {
        try writeFile()
        let controller = ControllerService()
        let store = env.makeConfigStore()
        let app = env.makeAppState(configStore: store, controller: controller, profileLibrary: library())
        let pad = controller.simulateConnect(name: "8BitDo Pro 2", isDualSense: false)
        XCTAssertEqual(controller.active?.profileID, "acme-pad")

        app.setControllerProfile("generic-gamepad", forController: pad.id)
        XCTAssertEqual(controller.active?.profileID, "generic-gamepad")
        XCTAssertEqual(controller.activeProfile?.reason, "Picked by hand")
        store.save()
        XCTAssertEqual(ConfigStore(fileURL: env.configURL).config.controllerProfiles, [pad.id: "generic-gamepad"])

        // The pick follows the controller's id across a reconnect.
        controller.simulateDisconnect()
        controller.simulateConnect(name: "8BitDo Pro 2", isDualSense: false)
        XCTAssertEqual(controller.active?.profileID, "generic-gamepad")

        app.setControllerProfile(nil, forController: pad.id)
        XCTAssertEqual(controller.active?.profileID, "acme-pad", "Automatic again")
        XCTAssertTrue(store.config.controllerProfiles.isEmpty)
    }

    func testARescanThatChangesThePadsProfileEndsItsHold() async throws {
        let controller = ControllerService()
        let engine = ScriptedSpeechEngine()
        engine.finalTranscript = "Hello."
        let speech = SpeechService(engine: engine)
        let lib = library()
        let app = env.makeAppState(controller: controller, profileLibrary: lib, speech: speech,
                                   harness: FakeHarnessAdapter())
        controller.simulateConnect(name: "8BitDo Pro 2", isDualSense: false)
        XCTAssertEqual(controller.active?.profileID, "generic-gamepad")

        controller.simulateElement("right-trigger", pressed: true)
        XCTAssertTrue(app.isPTTActive, "the generic pad's Right Trigger talks")
        await settle(until: speech.isListening)

        try writeFile()
        lib.rescan()
        await settle(until: controller.active?.profileID == "acme-pad")
        await settle(until: !app.isPTTActive)
        controller.simulateElement("right-trigger", pressed: false)
        XCTAssertFalse(app.isPTTActive, "the late release is harmless")
    }

    func testTurningAFileOffKeepsThePadUsingItUntilItReconnects() async throws {
        try writeFile()
        let controller = ControllerService()
        let store = env.makeConfigStore()
        let app = env.makeAppState(configStore: store, controller: controller, profileLibrary: library())
        controller.simulateConnect(name: "8BitDo Pro 2", isDualSense: false)
        XCTAssertEqual(controller.active?.profileID, "acme-pad")

        store.config.setPlugin(CoreBridge.pluginKey(.profile, "acme-pad"), enabled: false)
        await settle(until: !store.config.isProfileEnabled("acme-pad"))
        for _ in 0..<5 { await Task.yield() }
        XCTAssertEqual(controller.active?.profileID, "acme-pad", "a controller in use keeps working (v2.28 D)")

        controller.simulateDisconnect()
        controller.simulateConnect(name: "8BitDo Pro 2", isDualSense: false)
        XCTAssertEqual(controller.active?.profileID, "generic-gamepad")
        _ = app
    }
}
