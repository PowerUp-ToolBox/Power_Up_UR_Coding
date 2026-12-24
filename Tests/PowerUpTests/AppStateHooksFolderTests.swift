import XCTest
@testable import PowerUp

/// The Claude Code settings folder for the hooks (DESIGN v2.71, ADR 0018),
/// through AppState's test seam: every folder is under the sandbox, and the
/// sandbox's default settings file (`env.settingsURL`) stands in for
/// ~/.claude/settings.json.
@MainActor
final class AppStateHooksFolderTests: XCTestCase {

    private var env: AppStateTestEnvironment!

    override func setUpWithError() throws {
        var config = AppConfig.defaultConfig()
        config.listenerToken = "test-token"
        config.ttsEnabled = false
        env = try AppStateTestEnvironment(config: config)
    }

    override func tearDownWithError() throws {
        env.tearDown()
        env = nil
    }

    private func sandboxFolder(_ name: String) throws -> URL {
        let url = env.directory.appendingPathComponent(name, isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    private func registers(_ url: URL) -> Bool {
        HookInstaller.isInstalled(settingsURL: url)
    }

    func testInstallGoesIntoTheChosenFolderOnly() throws {
        let b = try sandboxFolder("b")
        let app = env.makeAppState()

        XCTAssertNil(app.setClaudeSettingsFolder(b.path))
        XCTAssertEqual(app.configStore.config.claudeConfigDir, b.path)
        XCTAssertEqual(app.claudeSettingsURL, b.appendingPathComponent("settings.json"))
        XCTAssertNil(app.installRemoteHooks())

        XCTAssertTrue(registers(b.appendingPathComponent("settings.json")))
        XCTAssertFalse(FileManager.default.fileExists(atPath: env.settingsURL.path),
                       "the default settings file is never written")
        XCTAssertNil(app.previousClaudeSettingsURL())
    }

    func testARelativeOrBlankFolderIsNeverStored() throws {
        let b = try sandboxFolder("b")
        let app = env.makeAppState()
        XCTAssertNil(app.setClaudeSettingsFolder(b.path))

        XCTAssertNotNil(app.setClaudeSettingsFolder("work/claude-folder"))
        XCTAssertEqual(app.configStore.config.claudeConfigDir, b.path, "a refused folder changes nothing")

        XCTAssertNil(app.setClaudeSettingsFolder("   "))
        XCTAssertNil(app.configStore.config.claudeConfigDir, "blank goes back to the default")
        XCTAssertEqual(app.claudeSettingsURL, env.settingsURL)
    }

    func testMovingTheFolderLeavesTheOldFileAndReportsIt() throws {
        let b = try sandboxFolder("b")
        let c = try sandboxFolder("c")
        let bSettings = b.appendingPathComponent("settings.json")
        try Data(#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"/usr/bin/true"}]}]}}"#.utf8)
            .write(to: bSettings)
        let app = env.makeAppState()
        XCTAssertNil(app.setClaudeSettingsFolder(b.path))
        XCTAssertNil(app.installRemoteHooks())
        let installed = try Data(contentsOf: bSettings)

        XCTAssertNil(app.setClaudeSettingsFolder(c.path))
        XCTAssertEqual(try Data(contentsOf: bSettings), installed, "moving the folder touches nothing")
        XCTAssertEqual(app.previousClaudeSettingsURL(), bSettings)

        // Installing in C keeps B reported: it still has PowerUp's entries.
        XCTAssertNil(app.installRemoteHooks())
        XCTAssertEqual(try Data(contentsOf: bSettings), installed)
        XCTAssertEqual(app.previousClaudeSettingsURL(), bSettings)

        XCTAssertNil(app.removeHooksFromPreviousFolder())
        XCTAssertFalse(registers(bSettings))
        XCTAssertTrue(registers(c.appendingPathComponent("settings.json")), "the chosen folder keeps its hooks")
        XCTAssertNil(app.previousClaudeSettingsURL())
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(contentsOf: bSettings)) as? [String: Any])
        let stop = (root["hooks"] as? [String: Any])?["Stop"] as? [[String: Any]]
        XCTAssertEqual(stop?.count, 1, "the foreign Stop hook stays")
        XCTAssertTrue(FileManager.default.fileExists(atPath: bSettings.path + ".powerup-backup-2"))
        XCTAssertEqual(app.transcript.last?.text, "Claude Code hooks removed from \(bSettings.path).")
    }

    func testGoingBackToTheDefaultReportsTheChosenFolder() throws {
        let b = try sandboxFolder("b")
        let app = env.makeAppState()
        XCTAssertNil(app.setClaudeSettingsFolder(b.path))
        XCTAssertNil(app.installRemoteHooks())

        XCTAssertNil(app.setClaudeSettingsFolder(nil))

        XCTAssertEqual(app.previousClaudeSettingsURL(), b.appendingPathComponent("settings.json"))
        XCTAssertFalse(FileManager.default.fileExists(atPath: env.settingsURL.path),
                       "going back installs nothing")
    }

    func testUninstallFollowsTheChosenFolder() throws {
        let b = try sandboxFolder("b")
        let app = env.makeAppState()
        XCTAssertNil(app.installRemoteHooks())
        XCTAssertNil(app.setClaudeSettingsFolder(b.path))
        XCTAssertNil(app.installRemoteHooks())

        XCTAssertNil(app.uninstallRemoteHooks())

        XCTAssertFalse(registers(b.appendingPathComponent("settings.json")))
        XCTAssertTrue(registers(env.settingsURL), "Remove leaves the old place alone")
        XCTAssertEqual(app.previousClaudeSettingsURL(), env.settingsURL)
    }

    func testTheListenerRefreshesTheScriptForHooksInTheChosenFolder() throws {
        let b = try sandboxFolder("b")
        let app = env.makeAppState()
        XCTAssertNil(app.setClaudeSettingsFolder(b.path))
        let bSettings = b.appendingPathComponent("settings.json")
        try HookInstaller.install(port: 50111, token: "test-token", settingsURL: bSettings)
        let chosen = app.claudeSettingsURL
        XCTAssertEqual(HookInstaller.installState(port: 48738, token: "test-token", settingsURL: chosen), .outOfDate)

        app.refreshHookScriptIfInstalled(port: 48738, token: "test-token")

        XCTAssertEqual(HookInstaller.installState(port: 48738, token: "test-token", settingsURL: chosen), .installed)
    }

    func testTheListenerLeavesTheScriptAloneWhenOnlyAnOldFolderHasHooks() throws {
        let b = try sandboxFolder("b")
        let app = env.makeAppState()
        try HookInstaller.install(port: 50111, token: "test-token", settingsURL: env.settingsURL)
        XCTAssertNil(app.setClaudeSettingsFolder(b.path))
        let script = try Data(contentsOf: HookInstaller.hookScriptURL())

        app.refreshHookScriptIfInstalled(port: 48738, token: "test-token")

        XCTAssertEqual(try Data(contentsOf: HookInstaller.hookScriptURL()), script)
    }
}
