import XCTest
@testable import PowerUp

/// The activity feed (ticket #256, DESIGN v2.57), through the seam: each
/// press of the slot's pad or a key makes one line saying what it did and
/// where it went; a hold makes its line when its capture ends; an accepted
/// remote hook makes a status line; a remote delivery that fails later makes
/// its own line. The on-screen buttons and shortcuts make none, test mode
/// makes none, and nothing of the feed is broadcast or kept past the run.
///
/// Remote tests pin `remoteCmuxWorkspace`: the cmux probe never runs here,
/// and an unpinned (Automatic) target is only checked in the core's tests.
@MainActor
final class AppStateActivityTests: XCTestCase {

    private var env: AppStateTestEnvironment!
    private var projectDir: URL!

    override func setUpWithError() throws {
        let sandbox = FileManager.default.temporaryDirectory
            .appendingPathComponent("powerup-activity-tests-\(UUID().uuidString)", isDirectory: true)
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
        config.ttsEnabled = false
        config.projectDir = projectDir
        config.mapping[.r2] = .pushToTalk
        config.mapping[.l2] = .pushToTalkDraft
        config.mapping[.dpadUp] = .sendPrompt("Continue")
        config.mapping[.cross] = .approve
        config.mapping[.circle] = .interrupt
        config.mapping[.ps] = Action.none
        config.mapping[.l1] = .sendDraft
        config.mapping[.triangle] = .replayLastReply
        config.setAction(Action.none, onProfile: DeviceProfile.keyboardID, control: "f19")
        config.setAction(.sendPrompt("Continue"), onProfile: DeviceProfile.keyboardID, control: "f18")
        config.setAction(Action.none, onProfile: DeviceProfile.mediaKeysID, control: "volume-up")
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
        let keySource: KeySourceService
        let engine: ScriptedSpeechEngine
        let harness: FakeHarnessAdapter
        let listener: RemoteListener
        let speech: SpeechService
    }

    private func makeRig(remote: Bool = false) async throws -> Rig {
        if remote {
            env.tearDown()
            env = try AppStateTestEnvironment(config: Self.config(projectDir: projectDir.path, remote: true))
        }
        let controller = ControllerService()
        let keySource = KeySourceService(tap: FakeKeyTap(), access: FakeInputMonitoringAccess(granted: false))
        let engine = ScriptedSpeechEngine()
        let speech = SpeechService(engine: engine)
        let harness = FakeHarnessAdapter()
        let listener = RemoteListener()
        let app = env.makeAppState(controller: controller, keySource: keySource, speech: speech,
                                   harness: harness, listener: listener)
        controller.simulateConnect()
        await settle(until: app.status == .idle)
        return Rig(app: app, controller: controller, keySource: keySource, engine: engine,
                   harness: harness, listener: listener, speech: speech)
    }

    private func lines(_ rig: Rig) -> [String] {
        rig.app.activity.map(\.line)
    }

    private func hold(_ button: ControllerButton, hearing words: String, _ rig: Rig) async {
        rig.engine.finalTranscript = words
        rig.controller.simulateButton(button, pressed: true)
        await settle(until: rig.speech.isListening)
        XCTAssertTrue(rig.app.activity.isEmpty, "a hold makes its line when the capture ends, not on the press")
        rig.controller.simulateButton(button, pressed: false)
    }

    // MARK: - Presses

    func testATalkHoldSaysWhatWasSentAndWhere() async throws {
        let rig = try await makeRig()
        await hold(.r2, hearing: "Run the tests", rig)
        await settle(until: !rig.app.activity.isEmpty)
        XCTAssertEqual(lines(rig), ["R2 Trigger · Talk → sent \"Run the tests\" to Claude Code"])
        XCTAssertEqual(rig.app.activity.first?.kind, .press)
    }

    func testADictateHoldSaysItWentToThePromptBox() async throws {
        let rig = try await makeRig()
        await hold(.l2, hearing: "fix the flaky test", rig)
        await settle(until: !rig.app.activity.isEmpty)
        XCTAssertEqual(lines(rig), ["L2 Trigger · Dictate → put \"fix the flaky test\" in the prompt box"])
        XCTAssertEqual(rig.app.draftText, "fix the flaky test")
    }

    func testAHoldThatHeardNothingSaysSo() async throws {
        let rig = try await makeRig()
        await hold(.r2, hearing: "", rig)
        await settle(until: !rig.app.activity.isEmpty)
        XCTAssertEqual(lines(rig), ["R2 Trigger · Talk → heard nothing"])
    }

    func testTwoHoldsAtOnceAreCancelled() async throws {
        let rig = try await makeRig()
        rig.controller.simulateButton(.r2, pressed: true)
        await settle(until: rig.speech.isListening)
        rig.controller.simulateButton(.l2, pressed: true)
        rig.controller.simulateButton(.r2, pressed: false)
        rig.controller.simulateButton(.l2, pressed: false)
        XCTAssertEqual(lines(rig), ["R2 Trigger · Talk → cancelled — two holds at once"])
    }

    func testSendPromptApproveAndInterrupt() async throws {
        let rig = try await makeRig()
        rig.controller.simulateButton(.dpadUp, pressed: true)
        rig.controller.simulateButton(.dpadUp, pressed: false)
        XCTAssertEqual(lines(rig).first, "D-Pad Up · Send prompt → sent \"Continue\" to Claude Code")

        rig.harness.emit(.permissionRequest(id: "perm-1", name: "Edit", kind: "edit",
                                            detail: "Sources/main.swift"))
        rig.controller.simulateButton(.cross, pressed: true)
        rig.controller.simulateButton(.cross, pressed: false)
        XCTAssertEqual(lines(rig).first, "Cross (✕) · Approve → answered \"Yes\"")

        rig.controller.simulateButton(.cross, pressed: true)
        XCTAssertEqual(lines(rig).first, "Cross (✕) · Approve → sent \"Yes\" to Claude Code",
                       "with nothing waiting, Approve sends the word Yes")

        rig.harness.state = .working
        rig.controller.simulateButton(.circle, pressed: true)
        XCTAssertEqual(lines(rig).first, "Circle (○) · Interrupt → interrupted Claude Code")
        XCTAssertEqual(rig.app.activity.count, 4)
    }

    func testAPadControlWithNoJobSaysSo() async throws {
        let rig = try await makeRig()
        rig.controller.simulateButton(.ps, pressed: true)
        rig.controller.simulateButton(.ps, pressed: false)
        XCTAssertEqual(lines(rig), ["PS Button · has no job yet"], "a release makes no line")
    }

    /// The F-key tap only listens and an unmapped media key goes on to
    /// macOS, so an unmapped key did its usual job: no line. A mapped one
    /// makes its line.
    func testAnUnmappedKeyMakesNoLineAndAMappedOneDoes() async throws {
        let rig = try await makeRig()
        rig.keySource.onKeyPhase?(DeviceProfile.keyboardID, "f19", .began)
        rig.keySource.onKeyPhase?(DeviceProfile.keyboardID, "f19", .ended)
        rig.app.mediaKeySource.onKeyPhase?(DeviceProfile.mediaKeysID, "volume-up", .began)
        rig.app.mediaKeySource.onKeyPhase?(DeviceProfile.mediaKeysID, "volume-up", .ended)
        XCTAssertTrue(rig.app.activity.isEmpty, "\(lines(rig))")

        rig.keySource.onKeyPhase?(DeviceProfile.keyboardID, "f18", .began)
        rig.keySource.onKeyPhase?(DeviceProfile.keyboardID, "f18", .ended)
        XCTAssertEqual(lines(rig), ["F18 · Send prompt → sent \"Continue\" to Claude Code"])
    }

    func testRefusedPressesSayWhy() async throws {
        let rig = try await makeRig()
        rig.controller.simulateButton(.l1, pressed: true)
        rig.controller.simulateButton(.l1, pressed: false)
        rig.controller.simulateButton(.triangle, pressed: true)
        rig.controller.simulateButton(.triangle, pressed: false)
        XCTAssertEqual(lines(rig), [
            "Triangle (△) · Replay reply → there's no reply to replay yet",
            "L1 Bumper · Send prompt box → the prompt box is empty",
        ], "the core's refusal words")
    }

    func testTheMicButtonAndShortcutsMakeNoEntry() async throws {
        let rig = try await makeRig()
        rig.engine.finalTranscript = "Hello there"
        rig.app.toggleVoiceCapture(.send)
        await settle(until: rig.speech.isListening)
        rig.app.toggleVoiceCapture(.send)
        await settle(until: rig.harness.calls.contains(.send("Hello there")))
        rig.app.draftText = "From the box"
        rig.app.sendDraft()
        XCTAssertTrue(rig.app.activity.isEmpty)
    }

    func testTestModePressesMakeNoEntry() async throws {
        let rig = try await makeRig()
        rig.app.setButtonsTestMode(true)
        rig.controller.simulateButton(.ps, pressed: true)
        rig.controller.simulateButton(.ps, pressed: false)
        rig.controller.simulateButton(.dpadUp, pressed: true)
        rig.controller.simulateButton(.r2, pressed: true)
        rig.controller.simulateButton(.r2, pressed: false)
        rig.keySource.onKeyPhase?(DeviceProfile.keyboardID, "f19", .began)
        XCTAssertTrue(rig.app.activity.isEmpty)
    }

    func testTheFeedKeepsTheNewestTwenty() async throws {
        let rig = try await makeRig()
        for _ in 0..<25 {
            rig.controller.simulateButton(.ps, pressed: true)
            rig.controller.simulateButton(.ps, pressed: false)
        }
        rig.controller.simulateButton(.dpadUp, pressed: true)
        XCTAssertEqual(rig.app.activity.count, CoreBridge.activityLimit)
        XCTAssertEqual(rig.app.activity.count, 20)
        XCTAssertEqual(rig.app.activity.first?.control, "D-Pad Up")
        XCTAssertEqual(Set(rig.app.activity.map(\.id)).count, 20, "each entry keeps its own id")
    }

    // MARK: - Remote mode

    func testRemotePressesNameTheTarget() async throws {
        let rig = try await makeRig(remote: true)
        rig.controller.simulateButton(.dpadUp, pressed: true)
        XCTAssertEqual(lines(rig).first, "D-Pad Up · Send prompt → sent \"Continue\" to cmux ws 11")
        XCTAssertEqual(env.injector.calls.first, .text("Continue", submit: true))

        rig.controller.simulateButton(.circle, pressed: true)
        XCTAssertEqual(lines(rig).first, "Circle (○) · Interrupt → pressed Esc in cmux ws 11")
    }

    func testAFailedRemoteDeliveryIsThePressResultOrItsOwnLine() async throws {
        let rig = try await makeRig(remote: true)
        env.injector.failure = "Couldn't find the cmux CLI."
        rig.controller.simulateButton(.dpadUp, pressed: true)
        XCTAssertEqual(lines(rig), ["D-Pad Up · Send prompt → Couldn't find the cmux CLI."],
                       "a failure that answers at once is the press's result")
    }

    func testARemoteDeliveryThatFailsLaterIsItsOwnLine() async throws {
        env.tearDown()
        env = try AppStateTestEnvironment(config: Self.config(projectDir: projectDir.path, remote: true))
        let controller = ControllerService()
        let injector = DeferredInjector()
        let app = env.makeAppState(controller: controller, harness: FakeHarnessAdapter(),
                                   remote: RemoteControlService(injector: injector))
        controller.simulateConnect()
        await settle(until: app.status == .idle)

        controller.simulateButton(.dpadUp, pressed: true)
        XCTAssertEqual(app.activity.map(\.line), ["D-Pad Up · Send prompt → sent \"Continue\" to cmux ws 11"])
        // The target changes before the failure answers: the line still
        // names where the words went.
        app.configStore.config.remoteCmuxWorkspace = "workspace:3"
        injector.finish(with: "Couldn't find the cmux CLI.")
        XCTAssertEqual(app.activity.map(\.line), [
            "Remote Control · cmux ws 11 → Couldn't find the cmux CLI.",
            "D-Pad Up · Send prompt → sent \"Continue\" to cmux ws 11",
        ])
        XCTAssertEqual(app.activity.first?.kind, .failure)
        controller.simulateButton(.dpadUp, pressed: false)
        controller.simulateButton(.dpadUp, pressed: true)
        XCTAssertEqual(app.activity.first?.line, "D-Pad Up · Send prompt → sent \"Continue\" to cmux ws 3",
                       "the next press goes to the new target")
    }

    func testAcceptedHooksAreStatusLines() async throws {
        let rig = try await makeRig(remote: true)
        rig.listener.onEvent?(RemoteHookEvent(kind: .stop, text: "Done.", sessionID: "r-1",
                                              cwd: projectDir.path))
        XCTAssertEqual(rig.app.activity.first?.kind, .status)
        XCTAssertEqual(lines(rig), ["Claude Code · \(projectDir.lastPathComponent) → finished"])
        rig.listener.onEvent?(RemoteHookEvent(kind: .postToolUse, text: "Bash", sessionID: "r-1",
                                              cwd: projectDir.path))
        XCTAssertEqual(rig.app.activity.count, 1, "the tool heartbeat isn't news")
    }

    func testABuiltInModeHookMakesNoLine() async throws {
        let rig = try await makeRig()
        rig.listener.onEvent?(RemoteHookEvent(kind: .stop, text: "Done.", sessionID: "r-1",
                                              cwd: projectDir.path))
        XCTAssertTrue(rig.app.activity.isEmpty)
    }

    // MARK: - Privacy

    func testTheFeedIsNeverBroadcastAndNotKept() async throws {
        let rig = try await makeRig()
        var broadcast: [CoreBridge.ServerMessage] = []
        rig.listener.broadcastObserver = { broadcast.append($0) }
        rig.controller.simulateButton(.dpadUp, pressed: true)
        rig.controller.simulateButton(.ps, pressed: true)
        XCTAssertEqual(rig.app.activity.count, 2)
        let welcome = rig.listener.welcomeSnapshot?() ?? []
        for entry in rig.app.activity {
            for message in broadcast + welcome {
                XCTAssertFalse(String(describing: message).contains(entry.line),
                               "\(entry.line) left the app in \(message)")
            }
        }
        XCTAssertFalse(broadcast.isEmpty, "the observer does see broadcasts")

        let next = env.makeAppState(controller: ControllerService(), harness: FakeHarnessAdapter())
        XCTAssertTrue(next.activity.isEmpty, "a new run starts with an empty feed")
        withExtendedLifetime(rig.app) {}
    }
}

/// A `RemoteInjector` whose deliveries answer only when the test says, as
/// cmux does off the main actor.
@MainActor
private final class DeferredInjector: RemoteInjector {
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
