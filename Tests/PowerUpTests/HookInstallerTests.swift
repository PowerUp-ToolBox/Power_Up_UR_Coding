import XCTest
@testable import PowerUp

/// Exercises the settings.json merge logic against throwaway copies in a temp
/// directory. The support-directory override keeps the hook script away from
/// any live PowerUp installation; the real ~/.claude/settings.json is never
/// touched (the settings path is injected everywhere).
final class HookInstallerTests: XCTestCase {

    private var tempDir: URL!
    private var settingsURL: URL!

    override func setUpWithError() throws {
        tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("powerup-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        settingsURL = tempDir.appendingPathComponent("settings.json")
        HookInstaller.supportDirectoryOverride = tempDir.appendingPathComponent("support", isDirectory: true)
    }

    override func tearDownWithError() throws {
        TestSandbox.parkHookInstallerOverrides()
        try? FileManager.default.removeItem(at: tempDir)
    }

    private func writeSettings(_ json: String) throws {
        try Data(json.utf8).write(to: settingsURL)
    }

    private func readSettingsObject() throws -> [String: Any] {
        let data = try Data(contentsOf: settingsURL)
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    private func commands(forEvent event: String, in root: [String: Any]) -> [String] {
        guard let hooks = root["hooks"] as? [String: Any],
              let groups = hooks[event] as? [[String: Any]] else { return [] }
        return groups.flatMap { group in
            (group["hooks"] as? [[String: Any]] ?? []).compactMap { $0["command"] as? String }
        }
    }

    // MARK: Install

    func testInstallIntoMissingFileRegistersAllThreeEvents() throws {
        try HookInstaller.install(port: 48738, token: "tok", settingsURL: settingsURL)

        let root = try readSettingsObject()
        for event in HookInstaller.hookEvents {
            XCTAssertEqual(commands(forEvent: event, in: root), [HookInstaller.hookCommand()],
                           "expected exactly our command under \(event)")
        }
        XCTAssertTrue(HookInstaller.isInstalled(settingsURL: settingsURL))
        XCTAssertEqual(HookInstaller.installState(port: 48738, token: "tok", settingsURL: settingsURL), .installed)
    }

    func testInstallIsIdempotent() throws {
        try HookInstaller.install(port: 48738, token: "tok", settingsURL: settingsURL)
        try HookInstaller.install(port: 48738, token: "tok", settingsURL: settingsURL)

        let root = try readSettingsObject()
        for event in HookInstaller.hookEvents {
            XCTAssertEqual(commands(forEvent: event, in: root).count, 1,
                           "double install must leave exactly one entry under \(event)")
        }
    }

    func testInstallPreservesUnknownKeysAndForeignHooks() throws {
        try writeSettings(#"""
        {
          "model": "opus",
          "env": {"FOO": "bar"},
          "hooks": {
            "Stop": [{"matcher": "x", "hooks": [{"type": "command", "command": "/usr/bin/say done"}]}],
            "PreToolUse": [{"hooks": [{"type": "command", "command": "/usr/bin/true"}]}]
          }
        }
        """#)

        try HookInstaller.install(port: 1234, token: "t", settingsURL: settingsURL)

        let root = try readSettingsObject()
        XCTAssertEqual(root["model"] as? String, "opus")
        XCTAssertEqual((root["env"] as? [String: Any])?["FOO"] as? String, "bar")
        XCTAssertEqual(commands(forEvent: "Stop", in: root), ["/usr/bin/say done", HookInstaller.hookCommand()])
        XCTAssertEqual(commands(forEvent: "PreToolUse", in: root), ["/usr/bin/true"])
    }

    func testInstallRefusesInvalidJSONAndLeavesFileUntouched() throws {
        let broken = "{ this is not json"
        try writeSettings(broken)

        XCTAssertThrowsError(try HookInstaller.install(port: 1, token: "t", settingsURL: settingsURL))
        XCTAssertEqual(try String(contentsOf: settingsURL, encoding: .utf8), broken,
                       "an unparseable settings file must never be modified")
    }

    func testInstallUpgradesLegacyUnquotedRegistration() throws {
        // A legacy unquoted path (spaces in "Application Support") never
        // executed; install must replace it with the quoted form, once.
        let legacy = HookInstaller.hookScriptURL().path
        try writeSettings(#"""
        {"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "\#(legacy)"}]}]}}
        """#)

        try HookInstaller.install(port: 48738, token: "tok", settingsURL: settingsURL)

        let root = try readSettingsObject()
        XCTAssertEqual(commands(forEvent: "Stop", in: root), [HookInstaller.hookCommand()])
    }

    func testInstallCreatesNumberedBackup() throws {
        try writeSettings(#"{"model": "opus"}"#)
        try HookInstaller.install(port: 1, token: "t", settingsURL: settingsURL)

        let backup = tempDir.appendingPathComponent("settings.json.powerup-backup-1")
        XCTAssertTrue(FileManager.default.fileExists(atPath: backup.path))
        XCTAssertEqual(try String(contentsOf: backup, encoding: .utf8), #"{"model": "opus"}"#)
    }

    // MARK: Install state

    func testInstallStateDetectsPortDrift() throws {
        try HookInstaller.install(port: 48738, token: "tok", settingsURL: settingsURL)
        XCTAssertEqual(HookInstaller.installState(port: 48738, token: "tok", settingsURL: settingsURL), .installed)
        XCTAssertEqual(HookInstaller.installState(port: 50000, token: "tok", settingsURL: settingsURL), .outOfDate)
        XCTAssertEqual(HookInstaller.installState(port: 48738, token: "other", settingsURL: settingsURL), .outOfDate)
    }

    func testInstallStateOnEmptyFileIsNotInstalled() throws {
        XCTAssertEqual(HookInstaller.installState(port: 1, token: "t", settingsURL: settingsURL), .notInstalled)
        XCTAssertFalse(HookInstaller.isInstalled(settingsURL: settingsURL))
    }

    func testInstallFromOlderBuildMissingAnEventIsOutOfDate() throws {
        // An install written before SessionEnd joined hookEvents must report
        // out-of-date so Settings prompts a reinstall — a missing SessionEnd
        // is exactly the "light stuck on amber" bug.
        try HookInstaller.install(port: 48738, token: "tok", settingsURL: settingsURL)

        var root = try XCTUnwrap(try JSONSerialization.jsonObject(
            with: Data(contentsOf: settingsURL)) as? [String: Any])
        var hooks = try XCTUnwrap(root["hooks"] as? [String: Any])
        hooks.removeValue(forKey: "SessionEnd")
        root["hooks"] = hooks
        try JSONSerialization.data(withJSONObject: root).write(to: settingsURL)

        XCTAssertEqual(HookInstaller.installState(port: 48738, token: "tok", settingsURL: settingsURL),
                       .outOfDate)

        // Reinstalling adds only the missing event back.
        try HookInstaller.install(port: 48738, token: "tok", settingsURL: settingsURL)
        XCTAssertEqual(HookInstaller.installState(port: 48738, token: "tok", settingsURL: settingsURL),
                       .installed)
    }

    func testInstallFromOlderBuildMissingAnyEventIsOutOfDate() throws {
        // Whichever of the five events an older install lacks, the state
        // must never read as installed (#158, HK-188); without Stop it
        // reads as not installed at all, since Stop is the registration.
        XCTAssertEqual(HookInstaller.hookEvents,
                       ["Stop", "UserPromptSubmit", "Notification", "SessionEnd", "PostToolUse"])
        for event in HookInstaller.hookEvents {
            try? FileManager.default.removeItem(at: settingsURL)
            try HookInstaller.install(port: 48738, token: "tok", settingsURL: settingsURL)
            var root = try readSettingsObject()
            var hooks = try XCTUnwrap(root["hooks"] as? [String: Any])
            hooks.removeValue(forKey: event)
            root["hooks"] = hooks
            try JSONSerialization.data(withJSONObject: root).write(to: settingsURL)

            let state = HookInstaller.installState(port: 48738, token: "tok", settingsURL: settingsURL)
            XCTAssertEqual(state, event == "Stop" ? .notInstalled : .outOfDate, "without \(event)")

            try HookInstaller.install(port: 48738, token: "tok", settingsURL: settingsURL)
            XCTAssertEqual(HookInstaller.installState(port: 48738, token: "tok", settingsURL: settingsURL),
                           .installed, "reinstalling brings \(event) back")
        }
    }

    func testANumberFoundationCannotReadLeavesTheFileUntouched() throws {
        // The core reads any JSON number, but Foundation refuses one with
        // more than 17 digits whose exponent Decimal cannot hold; the old
        // installer refused the file as invalid JSON, and so does the writer
        // now (HK-417). No backup is taken either.
        let original = #"{"n": 123456789012345678e-150}"#
        try writeSettings(original)

        XCTAssertThrowsError(try HookInstaller.install(port: 1, token: "t", settingsURL: settingsURL)) { error in
            guard case HookInstaller.HookError.invalidSettings? = error as? HookInstaller.HookError else {
                return XCTFail("expected invalidSettings, got \(error)")
            }
        }
        XCTAssertEqual(try String(contentsOf: settingsURL, encoding: .utf8), original)
        XCTAssertFalse(FileManager.default.fileExists(
            atPath: tempDir.appendingPathComponent("settings.json.powerup-backup-1").path))
    }

    func testANegativeOverflowReadsButIsNeverWritten() throws {
        // Foundation reads -1e400 as minus infinity, and so does the core;
        // JSONSerialization cannot write it, so the old installer refused
        // the write as unexpectedShape, and so does the writer now (HK-417).
        let original = #"{"n": -1e400}"#
        try writeSettings(original)

        XCTAssertThrowsError(try HookInstaller.install(port: 1, token: "t", settingsURL: settingsURL)) { error in
            guard case HookInstaller.HookError.unexpectedShape? = error as? HookInstaller.HookError else {
                return XCTFail("expected unexpectedShape, got \(error)")
            }
        }
        XCTAssertEqual(try String(contentsOf: settingsURL, encoding: .utf8), original)
        XCTAssertFalse(FileManager.default.fileExists(
            atPath: tempDir.appendingPathComponent("settings.json.powerup-backup-1").path))
    }

    func testAnUnchangedInstallTakesNoBackup() throws {
        try HookInstaller.install(port: 48738, token: "tok", settingsURL: settingsURL)
        let written = try Data(contentsOf: settingsURL)

        try HookInstaller.install(port: 48738, token: "tok", settingsURL: settingsURL)

        XCTAssertEqual(try Data(contentsOf: settingsURL), written)
        XCTAssertFalse(FileManager.default.fileExists(
            atPath: tempDir.appendingPathComponent("settings.json.powerup-backup-1").path),
                       "an install that changes nothing writes nothing (HK-190)")
    }

    // MARK: Uninstall

    func testUninstallRemovesOnlyOursAndPrunesEmpties() throws {
        try writeSettings(#"""
        {
          "model": "opus",
          "hooks": {
            "PreToolUse": [{"hooks": [{"type": "command", "command": "/usr/bin/true"}]}]
          }
        }
        """#)
        try HookInstaller.install(port: 48738, token: "tok", settingsURL: settingsURL)
        try HookInstaller.uninstall(settingsURL: settingsURL)

        let root = try readSettingsObject()
        XCTAssertEqual(root["model"] as? String, "opus")
        let hooks = try XCTUnwrap(root["hooks"] as? [String: Any])
        // Our three events are pruned entirely; the foreign hook survives.
        XCTAssertNil(hooks["Stop"])
        XCTAssertNil(hooks["UserPromptSubmit"])
        XCTAssertNil(hooks["Notification"])
        XCTAssertEqual(commands(forEvent: "PreToolUse", in: root), ["/usr/bin/true"])
        XCTAssertFalse(HookInstaller.isInstalled(settingsURL: settingsURL))
    }

    func testUninstallRemovesHooksKeyWhenNothingRemains() throws {
        try HookInstaller.install(port: 48738, token: "tok", settingsURL: settingsURL)
        try HookInstaller.uninstall(settingsURL: settingsURL)

        let root = try readSettingsObject()
        XCTAssertNil(root["hooks"], "an empty hooks object should be pruned")
    }

    func testUninstallKeepsSharedGroupEntries() throws {
        // Our entry sharing a group with someone else's: only ours goes.
        try writeSettings(#"""
        {"hooks": {"Stop": [{"hooks": [
            {"type": "command", "command": \#(quotedJSON(try XCTUnwrap(HookInstaller.hookCommand())))},
            {"type": "command", "command": "/usr/bin/true"}
        ]}]}}
        """#)
        try HookInstaller.uninstall(settingsURL: settingsURL)

        let root = try readSettingsObject()
        XCTAssertEqual(commands(forEvent: "Stop", in: root), ["/usr/bin/true"])
    }

    func testUninstallOnMissingFileIsANoOp() throws {
        XCTAssertNoThrow(try HookInstaller.uninstall(settingsURL: settingsURL))
        XCTAssertFalse(FileManager.default.fileExists(atPath: settingsURL.path))
    }

    // MARK: The Claude Code settings folder (DESIGN v2.71)

    /// Points the default at a sandboxed "home" file, so nothing here can
    /// read or write the real ~/.claude.
    private func sandboxHome() throws -> URL {
        let home = tempDir.appendingPathComponent("home", isDirectory: true)
            .appendingPathComponent("settings.json")
        HookInstaller.settingsURLOverride = home
        return home
    }

    private func folder(_ name: String) throws -> URL {
        let url = tempDir.appendingPathComponent(name, isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    func testAChosenFolderGivesItsSettingsFile() throws {
        let home = try sandboxHome()
        let work = try folder("work")

        XCTAssertEqual(HookInstaller.settingsURL(folder: work.path),
                       work.appendingPathComponent("settings.json"))
        XCTAssertEqual(HookInstaller.settingsURL(folder: "  \(work.path)\n"),
                       work.appendingPathComponent("settings.json"), "the folder is trimmed")
        for absent in [nil, "", "   ", "work/.claude", "~/.claude-work"] as [String?] {
            XCTAssertEqual(HookInstaller.settingsURL(folder: absent), home,
                           "\(String(describing: absent)) counts as the default")
        }
        XCTAssertNil(HookInstaller.folderProblem(nil))
        XCTAssertNil(HookInstaller.folderProblem(work.path))
        XCTAssertNotNil(HookInstaller.folderProblem("work/.claude"))
    }

    func testWhileTheOverrideIsSetAFolderOutsideTheTempDirIsTheOverride() throws {
        let home = try sandboxHome()

        XCTAssertEqual(HookInstaller.settingsURL(folder: "/Library/PowerUp-not-a-sandbox"), home)
        // The same temp folder spelled through /private/var still counts as inside.
        let work = try folder("spelled")
        let privateSpelling = "/private" + HookInstaller.standardPath(work.path)
        XCTAssertEqual(HookInstaller.standardPath(
                           HookInstaller.settingsURL(folder: privateSpelling).deletingLastPathComponent().path),
                       HookInstaller.standardPath(work.path))
    }

    func testInstallRecordsTheFileAndRemoveForgetsIt() throws {
        _ = try sandboxHome()
        let work = try folder("work").appendingPathComponent("settings.json")

        try HookInstaller.install(port: 48738, token: "tok", settingsURL: work)
        XCTAssertEqual(HookInstaller.recordedSettingsURLs().map(\.path), [work.path])
        XCTAssertTrue(FileManager.default.fileExists(atPath: HookInstaller.settingsRecordURL().path))

        try HookInstaller.uninstall(settingsURL: work)
        XCTAssertEqual(HookInstaller.recordedSettingsURLs(), [])
    }

    func testTheOldFolderIsReportedUntilItIsRemovedFromThere() throws {
        _ = try sandboxHome()
        let b = try folder("b").appendingPathComponent("settings.json")
        let c = try folder("c").appendingPathComponent("settings.json")
        try Data(#"{"hooks":{"PreToolUse":[{"hooks":[{"type":"command","command":"/usr/bin/true"}]}]}}"#.utf8)
            .write(to: b)

        try HookInstaller.install(port: 48738, token: "tok", settingsURL: b)
        XCTAssertNil(HookInstaller.previousSettingsURL(current: b), "the chosen file is not an old place")
        XCTAssertEqual(HookInstaller.previousSettingsURL(current: c), b)

        // Installing in the new folder never forgets (or edits) the old one.
        let before = try Data(contentsOf: b)
        try HookInstaller.install(port: 48738, token: "tok", settingsURL: c)
        XCTAssertEqual(try Data(contentsOf: b), before)
        XCTAssertEqual(HookInstaller.previousSettingsURL(current: c), b)

        try HookInstaller.uninstall(settingsURL: b)
        XCTAssertNil(HookInstaller.previousSettingsURL(current: c))
        XCTAssertTrue(FileManager.default.fileExists(atPath: b.path + ".powerup-backup-2"),
                      "the old file is backed up before PowerUp's entries leave it")
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(contentsOf: b)) as? [String: Any])
        XCTAssertEqual(commands(forEvent: "PreToolUse", in: root), ["/usr/bin/true"], "a foreign hook stays")
        XCTAssertTrue(HookInstaller.isInstalled(settingsURL: c))
    }

    func testTheHomeFileIsAnOldPlaceWithoutARecord() throws {
        let home = try sandboxHome()
        let work = try folder("work").appendingPathComponent("settings.json")
        try HookInstaller.install(port: 48738, token: "tok", settingsURL: home)
        try FileManager.default.removeItem(at: HookInstaller.settingsRecordURL())

        XCTAssertEqual(HookInstaller.previousSettingsURL(current: work), home)
        XCTAssertNil(HookInstaller.previousSettingsURL(current: home))
    }

    func testAnOldFileThatIsNotJSONIsNoOldPlace() throws {
        _ = try sandboxHome()
        let b = try folder("b").appendingPathComponent("settings.json")
        let c = try folder("c").appendingPathComponent("settings.json")
        try HookInstaller.install(port: 48738, token: "tok", settingsURL: b)
        try Data("{ not json".utf8).write(to: b)

        XCTAssertNil(HookInstaller.previousSettingsURL(current: c))
    }

    // MARK: Hook script

    func testHookScriptEscapesShellMetacharactersInToken() throws {
        let body = try XCTUnwrap(HookInstaller.hookScriptBody(port: 48738, token: #"a"b$c`d\e"#))
        XCTAssertTrue(body.contains(#"a\"b\$c\`d\\e"#), "token metacharacters must be escaped for bash: \(body)")
        XCTAssertTrue(body.hasPrefix("#!/bin/bash"))
        XCTAssertTrue(body.contains("http://127.0.0.1:48738/event"))
        XCTAssertTrue(body.contains("exit 0"))
    }

    func testTheHookScriptIsWrittenExecutable() throws {
        // A script that is not executable silently kills every hook (HK-197).
        try HookInstaller.writeHookScript(port: 48738, token: "tok")

        let url = HookInstaller.hookScriptURL()
        let mode = try XCTUnwrap(FileManager.default.attributesOfItem(atPath: url.path)[.posixPermissions] as? NSNumber)
        XCTAssertEqual(mode.intValue & 0o777, 0o755)
        XCTAssertEqual(try Data(contentsOf: url),
                       Data(try XCTUnwrap(HookInstaller.hookScriptBody(port: 48738, token: "tok")).utf8))
    }

    func testHookScriptClampsPortIntoValidRange() throws {
        XCTAssertTrue(try XCTUnwrap(HookInstaller.hookScriptBody(port: 999999, token: "t")).contains("127.0.0.1:65535"))
        XCTAssertTrue(try XCTUnwrap(HookInstaller.hookScriptBody(port: -5, token: "t")).contains("127.0.0.1:1/"))
    }

    func testHookCommandIsSingleQuoted() throws {
        let command = try XCTUnwrap(HookInstaller.hookCommand())
        XCTAssertTrue(command.hasPrefix("'") && command.hasSuffix("'"),
                      "the script path contains spaces and must be quoted: \(command)")
    }

    private func quotedJSON(_ value: String) -> String {
        let data = try! JSONSerialization.data(withJSONObject: [value])
        let text = String(decoding: data, as: UTF8.self)
        return String(text.dropFirst().dropLast())   // strip the [ ] around the encoded string
    }
}
