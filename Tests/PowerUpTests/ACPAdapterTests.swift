import XCTest
@testable import PowerUp

// MARK: - Pure logic

final class ACPAdapterUnitTests: XCTestCase {

    func testCustomCommandSplitsOnSpaces() {
        var config = AppConfig.defaultConfig()
        config.acpAgent = "custom"
        config.acpCustomCommand = "/usr/local/bin/agent acp --flag"
        XCTAssertEqual(ACPAdapter.agentCommand(for: config), ["/usr/local/bin/agent", "acp", "--flag"])

        config.acpCustomCommand = "   "
        XCTAssertNil(ACPAdapter.agentCommand(for: config))
    }

    func testUnknownAgentResolvesToNil() {
        var config = AppConfig.defaultConfig()
        config.acpAgent = "warp-drive"
        XCTAssertNil(ACPAdapter.agentCommand(for: config))
    }

    func testAgentEnvironmentStripsClaudeNestingMarkers() {
        // Verified live: the Claude bridge refuses to run when these are set.
        let base = ["CLAUDECODE": "1",
                    "CLAUDE_CODE_SESSION_ID": "abc",
                    "CLAUDE_CODE_ENTRYPOINT": "cli",
                    "CLAUDE_PID": "42",
                    "HOME": "/Users/x",
                    "PATH": "/usr/bin"]
        let env = ACPAdapter.agentEnvironment(from: base)
        XCTAssertNil(env["CLAUDECODE"])
        XCTAssertNil(env["CLAUDE_CODE_SESSION_ID"])
        XCTAssertNil(env["CLAUDE_CODE_ENTRYPOINT"])
        XCTAssertNil(env["CLAUDE_PID"])
        XCTAssertEqual(env["HOME"], "/Users/x")
        XCTAssertTrue(env["PATH"]!.contains("/opt/homebrew/bin"), "install locations join PATH")
        XCTAssertTrue(env["PATH"]!.hasPrefix("/usr/bin"))
    }

    func testAgentEnvironmentAugmentsPathOnceWithADefault() {
        // HK-128: a GUI app gets a minimal PATH, so the install locations
        // are appended, each only when missing, after a default when unset.
        let local = NSHomeDirectory() + "/.local/bin"
        XCTAssertEqual(ACPAdapter.agentEnvironment(from: [:])["PATH"],
                       "/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin:/usr/local/bin:\(local)")
        XCTAssertEqual(ACPAdapter.agentEnvironment(from: ["PATH": "/usr/local/bin:/x"])["PATH"],
                       "/usr/local/bin:/x:/opt/homebrew/bin:\(local)")
        let full = "\(local):/opt/homebrew/bin:/usr/local/bin"
        XCTAssertEqual(ACPAdapter.agentEnvironment(from: ["PATH": full])["PATH"], full)
    }

    func testPermissionChoicePrefersOnceVariants() {
        let options: [(id: String, kind: String)] = [
            ("aa", "allow_always"), ("ao", "allow_once"),
            ("ra", "reject_always"), ("ro", "reject_once"),
        ]
        // A controller press must never silently grant or deny "always".
        XCTAssertEqual(ACPAdapter.permissionChoice(options: options, allow: true), "ao")
        XCTAssertEqual(ACPAdapter.permissionChoice(options: options, allow: false), "ro")
    }

    func testPermissionChoiceFallsBackAndCanFail() {
        XCTAssertEqual(ACPAdapter.permissionChoice(options: [("aa", "allow_always")], allow: true), "aa")
        XCTAssertNil(ACPAdapter.permissionChoice(options: [("aa", "allow_always")], allow: false))
        XCTAssertNil(ACPAdapter.permissionChoice(options: [], allow: true))
    }

    func testHarnessConfigDefaults() throws {
        let decoded = try AppConfig.decoded(from: Data("{}".utf8))
        XCTAssertEqual(decoded.harnessKind, "claude", "the built-in adapter stays the default")
        XCTAssertEqual(decoded.acpAgent, "opencode")
        let bogus = try AppConfig.decoded(from: Data(#"{"harnessKind":"telepathy","acpAgent":"warp"}"#.utf8))
        XCTAssertEqual(bogus.harnessKind, "claude")
        XCTAssertEqual(bogus.acpAgent, "opencode")
    }
}

// MARK: - A write to an agent that stopped reading (#209)

/// The adapter writes a line to an agent whose stdin has no reader left,
/// with SIGPIPE at its default action, as in a run that never spawned the
/// Claude adapter (which ignores SIGPIPE for the whole process). The write
/// must fail quietly and the exit be reported; before #209 the signal
/// terminated the app, and here it would end the whole test run.
@MainActor
final class ACPAdapterSIGPIPETests: XCTestCase {

    private static let python = "/usr/bin/python3"

    /// Reads `initialize`, closes its only read end of stdin, answers, and
    /// lives on for a moment: the adapter's next line, `session/new`, goes
    /// to a pipe with no reader. No network and no real agent.
    private static let deafAgent = """
    import json, os, sys, time
    request = json.loads(sys.stdin.readline())
    os.close(0)
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": {
        "protocolVersion": 1, "agentInfo": {"name": "DeafAgent", "version": "1.0"}}}) + "\\n")
    sys.stdout.flush()
    time.sleep(1.5)
    """

    func testWritingToAnAgentWithNoReaderDoesNotKillTheApp() async throws {
        try XCTSkipUnless(FileManager.default.isExecutableFile(atPath: Self.python),
                          "python3 unavailable")
        let scriptURL = FileManager.default.temporaryDirectory
            .appendingPathComponent("deaf-acp-agent-\(UUID().uuidString).py")
        try Self.deafAgent.write(to: scriptURL, atomically: true, encoding: .utf8)
        defer { try? FileManager.default.removeItem(at: scriptURL) }

        // An earlier test may have spawned the Claude adapter, which ignores
        // SIGPIPE for the process; put the default back for this test only.
        var saved = sigaction()
        sigaction(SIGPIPE, nil, &saved)
        signal(SIGPIPE, SIG_DFL)
        defer { sigaction(SIGPIPE, &saved, nil) }

        var events: [HarnessEvent] = []
        let adapter = ACPAdapter()
        adapter.onHarnessEvent = { events.append($0) }
        defer { adapter.stop() }
        adapter.start(HarnessConfiguration(
            projectDir: URL(fileURLWithPath: "/tmp", isDirectory: true),
            model: "default", permissionMode: "default", effort: "default",
            resumeSessionID: nil, binaryPathOverride: nil,
            agentCommand: [Self.python, scriptURL.path]))

        var elapsed: TimeInterval = 0
        while elapsed < 10, !events.contains(where: { if case .ended = $0 { return true }; return false }) {
            try await Task.sleep(nanoseconds: 100_000_000)
            elapsed += 0.1
        }
        XCTAssertTrue(events.contains { if case .ended = $0 { return true }; return false },
                      "the agent's exit was never reported; events: \(events)")
        XCTAssertFalse(events.contains { if case .sessionReady = $0 { return true }; return false },
                       "session/new never reached the agent, so no session can be ready")
    }
}

// MARK: - Integration against a scripted mock agent

/// Runs the real adapter against a python mock speaking ACP over stdio —
/// initialize, session/new, streamed updates, a permission request, and
/// set_model, without any real harness or network. The mock is the shared
/// fixture `Tests/Fixtures/harness/acp-mock-agent.py`, run in place; it
/// records every line it reads and writes, so a test can check the exchange
/// against the matching "mock agent:" case of `acp-adapter.json`.
@MainActor
final class ACPAdapterIntegrationTests: XCTestCase {

    private var adapter: ACPAdapter!
    private var events: [HarnessEvent] = []
    private var recordURL: URL!

    private static let scriptURL = TextSafetyFixtures.directory(area: "harness")
        .appendingPathComponent("acp-mock-agent.py")

    private static let python = "/usr/bin/python3"

    override func setUpWithError() throws {
        try XCTSkipUnless(FileManager.default.isExecutableFile(atPath: Self.python),
                          "python3 unavailable")
        XCTAssertTrue(FileManager.default.fileExists(atPath: Self.scriptURL.path),
                      "the mock agent fixture is missing: \(Self.scriptURL.path)")
        recordURL = FileManager.default.temporaryDirectory
            .appendingPathComponent("mock-acp-record-\(UUID().uuidString).jsonl")

        adapter = ACPAdapter()
        events = []
        adapter.onHarnessEvent = { [weak self] event in self?.events.append(event) }
    }

    override func tearDown() async throws {
        adapter?.stop()
        adapter = nil
        if let recordURL { try? FileManager.default.removeItem(at: recordURL) }
    }

    private func startAdapter() {
        adapter.start(HarnessConfiguration(
            projectDir: URL(fileURLWithPath: "/tmp", isDirectory: true),
            model: "default", permissionMode: "default", effort: "default",
            resumeSessionID: nil, binaryPathOverride: nil,
            agentCommand: [Self.python, Self.scriptURL.path, "--record", recordURL.path]))
    }

    private func waitForEvent(timeout: TimeInterval = 10,
                              where predicate: @escaping (HarnessEvent) -> Bool) async throws {
        var elapsed: TimeInterval = 0
        while elapsed < timeout {
            if events.contains(where: predicate) { return }
            try await Task.sleep(nanoseconds: 100_000_000)
            elapsed += 0.1
        }
        XCTFail("timed out; events so far: \(events)")
    }

    func testStartupHandshakeEmitsSessionReady() async throws {
        startAdapter()
        try await waitForEvent { if case .sessionReady("mock-session", "mock/model-1") = $0 { return true }; return false }
        XCTAssertEqual(adapter.state, .ready)
        XCTAssertEqual(adapter.sessionID, "mock-session")
        XCTAssertEqual(adapter.modelName, "mock/model-1")
        try assertTranscript(matchesCase: "mock agent: the handshake gives sessionReady")
    }

    func testPromptStreamsToolsPermissionAndCompletion() async throws {
        startAdapter()
        try await waitForEvent { if case .sessionReady = $0 { return true }; return false }

        adapter.send("do the thing")
        XCTAssertEqual(adapter.state, .working)

        // The mock streams a thought (must be skipped), a chunk, a tool call,
        // then asks permission.
        try await waitForEvent { if case .permissionRequest = $0 { return true }; return false }
        XCTAssertTrue(events.contains { if case .replyDelta("Working. ") = $0 { return true }; return false })
        XCTAssertTrue(events.contains { if case .toolUse("Edit File", "a.swift") = $0 { return true }; return false })
        XCTAssertFalse(events.contains { if case .replyDelta("thinking") = $0 { return true }; return false },
                       "thought chunks must not leak into the reply stream")

        guard case .permissionRequest(let id, let name, let kind, _)? =
                events.first(where: { if case .permissionRequest = $0 { return true }; return false }) else {
            return XCTFail("no permission request captured")
        }
        XCTAssertEqual(name, "Edit a.swift")
        XCTAssertEqual(kind, "edit", "the harness's tool kind must reach the classifier")

        // Approve → the mock reports which option we chose, then ends the turn.
        adapter.respondToPermission(id: id, allow: true)
        try await waitForEvent { if case .turnCompleted = $0 { return true }; return false }

        guard case .turnCompleted(let text, let cost, let isError, let detail)? =
                events.last(where: { if case .turnCompleted = $0 { return true }; return false }) else {
            return XCTFail("no completion")
        }
        XCTAssertEqual(text, "Working. choice=allow-once", "allow must pick the *_once option")
        XCTAssertNil(cost, "ACP reports no dollar cost")
        XCTAssertFalse(isError)
        XCTAssertEqual(detail, "end_turn")
        XCTAssertTrue(events.contains { if case .reply("Working. choice=allow-once") = $0 { return true }; return false })
        XCTAssertEqual(adapter.state, .ready)
        XCTAssertEqual(adapter.totalTokens, 150, "per-turn usage must accumulate (100 in + 50 out)")

        // A second turn must ADD to the total, not replace it.
        adapter.send("again")
        try await waitForEvent {
            if case .permissionRequest = $0 { return self.events.filter {
                if case .permissionRequest = $0 { return true }; return false }.count == 2 }
            return false
        }
        guard case .permissionRequest(let secondID, _, _, _)? =
                events.last(where: { if case .permissionRequest = $0 { return true }; return false }) else {
            return XCTFail("no second permission request")
        }
        adapter.respondToPermission(id: secondID, allow: true)
        try await waitForEvent {
            if case .turnCompleted = $0 { return self.events.filter {
                if case .turnCompleted = $0 { return true }; return false }.count == 2 }
            return false
        }
        XCTAssertEqual(adapter.totalTokens, 300, "usage must accumulate across turns")
        try assertTranscript(matchesCase: "mock agent: a prompt streams a reply, a tool and a permission, and completes")
    }

    func testSetModelSuccessAndRejection() async throws {
        startAdapter()
        try await waitForEvent { if case .sessionReady = $0 { return true }; return false }

        adapter.setModel("mock/model-2")
        try await waitForEvent { if case .controlResult("set_model", true, _, "mock/model-2") = $0 { return true }; return false }
        XCTAssertEqual(adapter.modelName, "mock/model-2")

        adapter.setModel("bad")
        try await waitForEvent { if case .controlResult("set_model", false, _, "bad") = $0 { return true }; return false }
        XCTAssertEqual(adapter.modelName, "mock/model-2", "a rejected switch must not change the model")
        try assertTranscript(matchesCase: "mock agent: set_model accepted, then rejected")
    }

    // MARK: The exchange against the shared table

    /// Checks the mock's record against the "mock agent:" case `name` of
    /// `Tests/Fixtures/harness/acp-adapter.json`: the lines the mock sent are
    /// the case's `line` steps, byte for byte and in order, and the lines it
    /// read are the case's `writeStdin` lines, compared as JSON. That is what
    /// makes the table's mock lines the real mock's, answering the real
    /// adapter.
    private func assertTranscript(matchesCase name: String,
                                  file: StaticString = #filePath, line: UInt = #line) throws {
        let fileName = "acp-adapter.json"
        let table = try TextSafetyFixtures.load(fileName, area: "harness",
                                                input: JSONValue.self, expected: JSONValue.self)
        let fixtureCase = try XCTUnwrap(table.cases.first { $0.name == name },
                                        "\(fileName) has no case \(name)", file: file, line: line)
        guard case .array(let steps)? = fixtureCase.input["steps"],
              case .array(let effectLists)? = fixtureCase.expected["effects"] else {
            throw FixtureValueError(description: "\(fileName) case \(name) has no steps or effects")
        }
        let tableSent = steps.compactMap { $0["line"]?.stringValue }
        let tableWritten = effectLists.flatMap { list -> [JSONValue] in
            guard case .array(let effects) = list else { return [] }
            return effects.compactMap { $0["effect"] == .string("writeStdin") ? $0["line"] : nil }
        }

        var sent: [String] = []
        var received: [JSONValue] = []
        let record = try String(contentsOf: recordURL, encoding: .utf8)
        for entry in record.split(separator: "\n") {
            let value = try JSONDecoder().decode(JSONValue.self, from: Data(entry.utf8))
            if let text = value["sent"]?.stringValue {
                sent.append(text)
            } else if let text = value["received"]?.stringValue {
                received.append(try JSONDecoder().decode(JSONValue.self, from: Data(text.utf8)))
            } else {
                throw FixtureValueError(description: "an unknown record entry: \(entry)")
            }
        }
        XCTAssertEqual(sent, tableSent, "the mock's lines differ from \(fileName) case \(name)",
                       file: file, line: line)
        XCTAssertEqual(received, tableWritten, "the adapter's lines differ from \(fileName) case \(name)",
                       file: file, line: line)
    }
}
