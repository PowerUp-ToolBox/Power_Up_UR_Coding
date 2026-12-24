import XCTest
@testable import PowerUp

/// The main window without the chat (ticket #267, DESIGN v2.59, ADR 0015),
/// through the seam: the Last reply card is `ViewLogic.lastReplyCard` applied
/// to AppState's published state, so each test reads the card the window
/// would draw. It shows what Replay would speak, or the live text while a
/// turn streams; its button sends the same intents as the pad; an Error note
/// no press owns is its own Failure line in the feed; approvals still work
/// from the pad and the banner; and the transcript is still written to its
/// file and broadcast, though the window doesn't draw it.
///
/// Nothing reaches outside the sandbox: the fake harness, recorded TTS,
/// a simulated pad, the environment's transcript folder, and a listener that
/// is never started (its broadcasts are only observed).
@MainActor
final class AppStateLastReplyTests: XCTestCase {

    private var env: AppStateTestEnvironment!
    private var projectDir: URL!

    override func setUpWithError() throws {
        let sandbox = FileManager.default.temporaryDirectory
            .appendingPathComponent("powerup-last-reply-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: sandbox, withIntermediateDirectories: true)
        projectDir = sandbox
        env = try AppStateTestEnvironment(config: Self.config(projectDir: sandbox.path))
    }

    override func tearDownWithError() throws {
        env.tearDown()
        env = nil
        if let projectDir { try? FileManager.default.removeItem(at: projectDir) }
        projectDir = nil
    }

    private static func config(projectDir: String, remote: Bool = false) -> AppConfig {
        var config = AppConfig.defaultConfig()
        config.listenerToken = "test-token"
        // Replies are never spoken on their own here, and never summarized;
        // Replay still speaks, since it isn't gated by the setting.
        config.ttsEnabled = false
        config.speakSummaries = false
        config.projectDir = projectDir
        config.mapping[.dpadUp] = .sendPrompt("Continue")
        config.mapping[.cross] = .approve
        config.mapping[.triangle] = .replayLastReply
        if remote {
            config.controlMode = "remote"
            config.remoteTargetKind = "cmux"
            config.remoteCmuxWorkspace = "workspace:11"
        }
        return config
    }

    // MARK: - Fixture

    private struct Rig {
        let app: AppState
        let controller: ControllerService
        let harness: FakeHarnessAdapter
        let tts: TTSService
        let listener: RemoteListener
    }

    private func makeRig(remote: Bool = false) async throws -> Rig {
        if remote {
            env.tearDown()
            env = try AppStateTestEnvironment(config: Self.config(projectDir: projectDir.path, remote: true))
        }
        let controller = ControllerService()
        let harness = FakeHarnessAdapter()
        let tts = TTSService()
        tts.recordsOutput = true
        let listener = RemoteListener()
        let app = env.makeAppState(controller: controller, tts: tts, harness: harness, listener: listener)
        controller.simulateConnect()
        await settle(until: app.status == .idle)
        tts.clearRecordedOutput()
        return Rig(app: app, controller: controller, harness: harness, tts: tts, listener: listener)
    }

    /// The card the window draws right now.
    private func card(_ rig: Rig) -> ViewLogic.LastReplyCard {
        let config = rig.app.configStore.config
        return ViewLogic.lastReplyCard(controlMode: config.controlMode, reply: rig.app.lastAssistantReply,
                                       live: rig.app.liveAssistantText,
                                       working: rig.app.status == .thinking,
                                       speaking: rig.app.status == .speaking,
                                       ttsEnabled: config.ttsEnabled)
    }

    /// A turn as Claude Code sends it: the assistant message, then the
    /// result (which is what is spoken and kept for Replay).
    private func completeATurn(_ rig: Rig, asking question: String = "What changed?", replying reply: String) {
        rig.app.sendUserText(question)
        rig.harness.emit(.reply(reply))
        rig.harness.emit(.turnCompleted(resultText: reply, costUSD: nil, isError: false, detail: "success"))
    }

    private func lines(_ rig: Rig) -> [String] {
        rig.app.activity.map(\.line)
    }

    // MARK: - The card follows a built-in turn

    func testAStreamingTurnShowsLiveThenTheReply() async throws {
        let rig = try await makeRig()
        XCTAssertNil(card(rig).body)
        XCTAssertEqual(card(rig).empty, "Claude's replies show here, and are read aloud.")
        XCTAssertFalse(card(rig).replay.enabled)

        rig.app.sendUserText("Run the tests")
        await settle(until: rig.app.status == .thinking)
        XCTAssertEqual(card(rig).empty, "Claude is working — the reply shows here when it's done.")
        rig.harness.emit(.replyDelta("Running the "))
        rig.harness.emit(.replyDelta("**tests**…"))
        XCTAssertEqual(card(rig).title, "Replying…")
        XCTAssertEqual(card(rig).body, "Running the **tests**…")
        XCTAssertTrue(card(rig).replying)
        XCTAssertFalse(card(rig).replay.enabled, "Replay would read the previous reply, not this one")

        rig.harness.emit(.turnCompleted(resultText: "All 12 tests pass.", costUSD: nil, isError: false,
                                        detail: "success"))
        await settle(until: rig.app.status == .idle)
        XCTAssertEqual(card(rig).title, "Last reply")
        XCTAssertEqual(card(rig).body, "All 12 tests pass.")
        XCTAssertFalse(card(rig).replying)
        XCTAssertEqual(card(rig).replay, ViewLogic.ReplayButton(label: "Replay", intent: .replayLastReply,
                                                                 enabled: true,
                                                                 help: "Read the last reply aloud again"))
        XCTAssertEqual(card(rig).caption, "Spoken replies are off. Replay still reads it aloud.")
    }

    func testAnErrorTurnKeepsThePreviousReplyAndAddsOneFailureLine() async throws {
        let rig = try await makeRig()
        completeATurn(rig, replying: "First answer.")
        XCTAssertTrue(rig.app.activity.isEmpty, "a turn sent from the window makes no press line")

        rig.app.sendUserText("And now?")
        rig.harness.emit(.turnCompleted(resultText: "boom", costUSD: nil, isError: true,
                                        detail: "error_during_execution"))
        XCTAssertEqual(card(rig).body, "First answer.", "an error result is never the reply")
        XCTAssertEqual(rig.app.activity.count, 1)
        XCTAssertEqual(rig.app.activity.first?.kind, .failure)
        XCTAssertEqual(lines(rig).first,
                       "Claude Code · Claude ended the turn with an error (error_during_execution).\nboom")
    }

    func testAnErrorOutsideAPressIsItsOwnLineAndInsideOneIsThePressResult() async throws {
        let rig = try await makeRig()
        rig.harness.startFailsAtOnce = true
        rig.app.sendUserText("Hi")
        XCTAssertEqual(rig.app.transcript.last?.kind, .error)
        XCTAssertEqual(lines(rig), ["Claude Code · No Claude session is running. Choose a project folder to start one."])

        rig.controller.simulateButton(.dpadUp, pressed: true)
        rig.controller.simulateButton(.dpadUp, pressed: false)
        XCTAssertEqual(rig.app.activity.count, 2, "the press's own error is its result, not a second line")
        XCTAssertEqual(lines(rig).first,
                       "D-Pad Up · Send prompt → No Claude session is running. Choose a project folder to start one.")
    }

    func testALateRemoteFailureMakesOnlyItsDeliveryLine() async throws {
        env.tearDown()
        env = try AppStateTestEnvironment(config: Self.config(projectDir: projectDir.path, remote: true))
        let controller = ControllerService()
        let injector = LateInjector()
        let app = env.makeAppState(controller: controller, harness: FakeHarnessAdapter(),
                                   remote: RemoteControlService(injector: injector))
        controller.simulateConnect()
        await settle(until: app.status == .idle)

        app.sendUserText("Ship it")
        XCTAssertTrue(app.activity.isEmpty, "a window send makes no press line")
        injector.finish(with: "Couldn't find the cmux CLI.")
        XCTAssertEqual(app.activity.map(\.line), ["Remote Control · cmux ws 11 → Couldn't find the cmux CLI."],
                       "the delivery failure is its line; its Error note makes no second one")
        XCTAssertEqual(app.transcript.last?.text, "Couldn't find the cmux CLI.")
    }

    // MARK: - The card's button

    func testReplaySpeaksTheReplyAndMakesNoLine() async throws {
        let rig = try await makeRig()
        rig.app.handle(card(rig).replay.intent)
        XCTAssertTrue(rig.tts.recordedOutput.isEmpty, "nothing to replay yet")
        XCTAssertTrue(rig.app.activity.isEmpty, "an on-screen button records no line")

        completeATurn(rig, replying: "All 12 tests pass.")
        rig.tts.clearRecordedOutput()
        XCTAssertEqual(card(rig).replay.intent, .replayLastReply)
        rig.app.handle(card(rig).replay.intent)
        XCTAssertEqual(rig.tts.recordedOutput, [.speak("All 12 tests pass.")])
        XCTAssertTrue(rig.app.activity.isEmpty)

        await settle(until: rig.app.status == .speaking)
        XCTAssertEqual(card(rig).replay, ViewLogic.ReplayButton(label: "Stop", intent: .stopSpeaking,
                                                                 enabled: true, help: "Stop reading aloud"))
        rig.app.handle(card(rig).replay.intent)
        XCTAssertEqual(rig.tts.recordedOutput.last, .stop)
        await settle(until: rig.app.status == .idle)
        XCTAssertEqual(card(rig).replay.label, "Replay")
        XCTAssertTrue(rig.app.activity.isEmpty)
    }

    func testNewSessionKeepsTheCardBecauseReplayDoes() async throws {
        let rig = try await makeRig()
        completeATurn(rig, replying: "First answer.")
        rig.app.newSession()
        XCTAssertEqual(card(rig).body, "First answer.")
        rig.tts.clearRecordedOutput()
        rig.app.handle(.replayLastReply)
        XCTAssertEqual(rig.tts.recordedOutput, [.speak("First answer.")],
                       "the card shows what Replay speaks, so both survive New Session")
    }

    func testAControlModeSwitchBlanksTheCardBecauseTheReplyIsTheOtherSessions() async throws {
        let rig = try await makeRig()
        completeATurn(rig, replying: "Done, tests pass.")
        XCTAssertEqual(card(rig).body, "Done, tests pass.")

        rig.app.handle(.toggleControlMode)
        XCTAssertEqual(rig.app.configStore.config.controlMode, "remote")
        XCTAssertNil(card(rig).body, "PowerUp's own reply is not the terminal session's")
        XCTAssertEqual(card(rig).empty,
                       "When Claude Code finishes in your terminal, its reply shows here. This needs PowerUp's hooks.")
        XCTAssertFalse(card(rig).replay.enabled)
        rig.tts.clearRecordedOutput()
        rig.app.handle(.replayLastReply)
        XCTAssertTrue(rig.tts.recordedOutput.isEmpty, "Replay has nothing from this mode to speak")

        rig.listener.onEvent?(RemoteHookEvent(kind: .stop, text: "Pushed the branch.", sessionID: "r-1",
                                              cwd: projectDir.path))
        XCTAssertEqual(card(rig).body, "Pushed the branch.")
        rig.app.handle(.toggleControlMode)
        XCTAssertEqual(rig.app.configStore.config.controlMode, "builtin")
        XCTAssertNil(card(rig).body, "the terminal's reply is not PowerUp's own")
        XCTAssertEqual(card(rig).empty, "Claude's replies show here, and are read aloud.")
    }

    // MARK: - The transcript is still kept

    func testTheTranscriptIsStillWrittenToItsFileAndBroadcast() async throws {
        let rig = try await makeRig()
        var broadcast: [TranscriptEntry] = []
        rig.listener.broadcastObserver = { message in
            if case .transcript(let entry) = message { broadcast.append(entry) }
        }
        completeATurn(rig, asking: "What changed?", replying: "The parser.")

        let fileURL = try XCTUnwrap(TranscriptStore.fileURL(forProjectDir: projectDir.path))
        XCTAssertTrue(fileURL.path.hasPrefix(env.supportDirectory.path),
                      "the file is in the sandbox, never the real support folder")
        let store = TranscriptStore()
        store.setProject(projectDir.path)
        let saved = store.loadTail()
        XCTAssertEqual(saved.map(\.kind), [.user, .assistant])
        XCTAssertEqual(saved.map(\.text), ["What changed?", "The parser."])
        XCTAssertEqual(broadcast.map(\.text), ["What changed?", "The parser."])
        XCTAssertEqual(rig.app.transcript.map(\.text), ["What changed?", "The parser."])
    }

    // MARK: - Approvals

    func testADestructiveApprovalStillArmsAndConfirmsFromThePad() async throws {
        let rig = try await makeRig()
        rig.harness.emit(.permissionRequest(id: "perm-1", name: "Bash", kind: "execute",
                                            detail: "git reset --hard HEAD~3"))
        let pending = try XCTUnwrap(rig.app.pendingPermission)
        XCTAssertTrue(pending.isDestructive)

        rig.controller.simulateButton(.cross, pressed: true)
        rig.controller.simulateButton(.cross, pressed: false)
        let armed = try XCTUnwrap(rig.app.pendingPermission)
        XCTAssertTrue(armed.armed)
        XCTAssertTrue(ViewLogic.permissionBannerText(armed).hasSuffix("press ✕ again to confirm"))
        XCTAssertFalse(rig.harness.calls.contains(.respondToPermission(id: "perm-1", allow: true)))

        rig.controller.simulateButton(.cross, pressed: true)
        rig.controller.simulateButton(.cross, pressed: false)
        XCTAssertTrue(rig.harness.calls.contains(.respondToPermission(id: "perm-1", allow: true)))
        XCTAssertNil(rig.app.pendingPermission)

        let store = TranscriptStore()
        store.setProject(projectDir.path)
        let saved = store.loadTail().map(\.text)
        XCTAssertTrue(saved.contains(where: { $0.contains("The agent wants to: Bash") }), "\(saved)")
        XCTAssertEqual(saved.last, "Approved.")
    }

    func testTheBannersAllowStillAnswers() async throws {
        let rig = try await makeRig()
        rig.harness.emit(.permissionRequest(id: "perm-2", name: "Edit", kind: "edit", detail: "main.swift"))
        rig.app.answerPendingPermission(allow: true)
        XCTAssertTrue(rig.harness.calls.contains(.respondToPermission(id: "perm-2", allow: true)))
        XCTAssertNil(rig.app.pendingPermission)
    }

    func testTheCardsReplayDisarmsAnArmedRequestAsThePadsDoes() async throws {
        let rig = try await makeRig()
        completeATurn(rig, replying: "First answer.")
        rig.harness.emit(.permissionRequest(id: "perm-3", name: "Bash", kind: "execute",
                                            detail: "rm -rf build"))
        rig.app.handle(.approve)
        XCTAssertEqual(rig.app.pendingPermission?.armed, true)

        rig.app.handle(card(rig).replay.intent)
        XCTAssertEqual(rig.app.pendingPermission?.armed, false, "anything but Approve disarms (HK-098)")
        XCTAssertEqual(rig.app.pendingPermission?.id, "perm-3", "and the request stays pending")
        XCTAssertFalse(rig.harness.calls.contains(.respondToPermission(id: "perm-3", allow: true)))
    }

    // MARK: - Remote mode

    func testOnlyTheFocusedRemoteSessionsReplyReachesTheCard() async throws {
        let rig = try await makeRig(remote: true)
        XCTAssertEqual(card(rig).empty,
                       "When Claude Code finishes in your terminal, its reply shows here. This needs PowerUp's hooks.")
        let other = projectDir.appendingPathComponent("other", isDirectory: true)
        try FileManager.default.createDirectory(at: other, withIntermediateDirectories: true)
        rig.listener.onEvent?(RemoteHookEvent(kind: .userPromptSubmit, text: nil, sessionID: "r-1",
                                              cwd: projectDir.path))
        rig.listener.onEvent?(RemoteHookEvent(kind: .userPromptSubmit, text: nil, sessionID: "r-2",
                                              cwd: other.path))
        rig.app.handle(.cycleFocus)
        let focused = try XCTUnwrap(rig.app.remoteFocusSessionID)
        let unfocused = focused == "r-1" ? "r-2" : "r-1"
        let cwd: (String) -> String = { $0 == "r-1" ? self.projectDir.path : other.path }

        rig.listener.onEvent?(RemoteHookEvent(kind: .stop, text: "Not mine.", sessionID: unfocused,
                                              cwd: cwd(unfocused)))
        XCTAssertNil(card(rig).body, "an unfocused session's reply stays out of the card")
        rig.listener.onEvent?(RemoteHookEvent(kind: .stop, text: "Pushed the branch.", sessionID: focused,
                                              cwd: cwd(focused)))
        XCTAssertEqual(card(rig).body, "Pushed the branch.")
        XCTAssertEqual(card(rig).caption, "Spoken replies are off. Replay still reads it aloud.")
        XCTAssertTrue(lines(rig).contains(where: { $0.hasSuffix("→ finished") }),
                      "both Stops are status lines in the feed")
    }

    func testATerminalApprovalPromptIsSeenInTheFeed() async throws {
        let rig = try await makeRig(remote: true)
        rig.listener.onEvent?(RemoteHookEvent(kind: .notification, text: "Claude needs your permission to use Bash",
                                              sessionID: "r-1", cwd: projectDir.path))
        XCTAssertEqual(lines(rig).first,
                       "Claude Code · \(projectDir.lastPathComponent) → Claude needs your permission to use Bash",
                       "with no bubbles, the feed is where a terminal's approval prompt shows")
    }
}

/// A `RemoteInjector` whose deliveries answer only when the test says, as
/// cmux does off the main actor.
@MainActor
private final class LateInjector: RemoteInjector {
    private var completions: [(String?) -> Void] = []

    func injectText(_ text: String, submit: Bool, config: AppConfig,
                    completion: @escaping (String?) -> Void) {
        completions.append(completion)
    }

    func injectKey(_ key: RemoteControlService.RemoteKey, config: AppConfig,
                   completion: @escaping (String?) -> Void) {
        completions.append(completion)
    }

    func finish(with error: String?) {
        let waiting = completions
        completions = []
        for completion in waiting { completion(error) }
    }
}
