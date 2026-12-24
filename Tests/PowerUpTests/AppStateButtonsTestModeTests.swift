import XCTest
@testable import PowerUp

/// Settings → Buttons' test mode (ticket #255, DESIGN v2.55), through the
/// seam: while it is on, presses from the slot's pad, the keys and a
/// registered device are reported and never run. Nothing reaches the
/// harness, the recognizer, the pad's outputs or the transcript; the report
/// is the hold rule's effect on test mode's own tracker.
///
/// Observable facts only: published state, the transcript, what the fake
/// harness received, what the scripted engine was asked to do and the
/// recorded pad output.
@MainActor
final class AppStateButtonsTestModeTests: XCTestCase {

    private var env: AppStateTestEnvironment!
    private var projectDir: URL!

    override func setUpWithError() throws {
        let sandbox = FileManager.default.temporaryDirectory
            .appendingPathComponent("powerup-test-mode-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: sandbox, withIntermediateDirectories: true)
        projectDir = sandbox

        var config = AppConfig.defaultConfig()
        config.listenerToken = "test-token"
        config.ttsEnabled = false
        config.projectDir = sandbox.path
        config.hapticsEnabled = true
        config.mapping[.cross] = .approve
        config.mapping[.square] = .sendPrompt("hello from the pad")
        config.mapping[.r2] = .pushToTalk
        config.mapping[.l2] = .pushToTalkDraft
        config.mapping[.options] = .none
        env = try AppStateTestEnvironment(config: config)
    }

    override func tearDownWithError() throws {
        env.tearDown()
        env = nil
        if let projectDir { try? FileManager.default.removeItem(at: projectDir) }
        projectDir = nil
    }

    // MARK: - Fixture

    private struct Rig {
        let app: AppState
        let controller: ControllerService
        let keySource: KeySourceService
        let engine: ScriptedSpeechEngine
        let speech: SpeechService
        let harness: FakeHarnessAdapter
        let transcriptBaseline: Int
    }

    private func makeRig() async -> Rig {
        let controller = ControllerService()
        controller.recordsOutput = true
        let keySource = KeySourceService(tap: FakeKeyTap(), access: FakeInputMonitoringAccess(granted: false))
        let engine = ScriptedSpeechEngine()
        let speech = SpeechService(engine: engine)
        let harness = FakeHarnessAdapter()
        let app = env.makeAppState(controller: controller, keySource: keySource, speech: speech,
                                   harness: harness)
        controller.simulateConnect()
        await settle(until: app.status == .idle)
        controller.clearRecordedOutput()
        return Rig(app: app, controller: controller, keySource: keySource, engine: engine, speech: speech,
                   harness: harness, transcriptBaseline: app.transcript.count)
    }

    private func sends(_ rig: Rig) -> [String] {
        rig.harness.calls.compactMap { if case .send(let text) = $0 { return text } else { return nil } }
    }

    private func newEntries(_ rig: Rig) -> [TranscriptEntry] {
        Array(rig.app.transcript.dropFirst(rig.transcriptBaseline))
    }

    // MARK: - Reported, never run

    func testPressesAreReportedAndNothingIsSentRecordedOrBuzzed() async {
        let rig = await makeRig()
        rig.app.setButtonsTestMode(true)
        XCTAssertNotNil(rig.app.buttonsTestMode)

        rig.controller.simulateButton(.cross, pressed: true)
        XCTAssertEqual(rig.app.lastTestPress,
                       TestPress(profileID: DeviceProfile.dualSenseID, control: "cross", phase: .began,
                                 action: .approve, effect: .deliver(.approve)))
        XCTAssertEqual(rig.app.buttonsTestMode?.down, ["cross"], "a held control shows as down")
        rig.controller.simulateButton(.cross, pressed: false)
        XCTAssertEqual(rig.app.lastTestPress?.effect, .ignore)
        XCTAssertEqual(rig.app.buttonsTestMode?.down, [])

        rig.controller.simulateButton(.square, pressed: true)
        rig.controller.simulateButton(.square, pressed: false)
        XCTAssertEqual(rig.app.lastTestPress?.action, .sendPrompt("hello from the pad"))

        rig.controller.simulateButton(.options, pressed: true)
        XCTAssertEqual(rig.app.lastTestPress?.effect, .ignore, "a control with no job is reported too")
        rig.controller.simulateButton(.options, pressed: false)

        // Two holds: what live would cancel is reported as a cancel.
        rig.controller.simulateButton(.r2, pressed: true)
        XCTAssertEqual(rig.app.lastTestPress?.effect, .beginCapture(.send))
        XCTAssertEqual(rig.app.buttonsTestMode?.owner, "r2")
        XCTAssertFalse(rig.app.isPTTActive, "nothing records")
        rig.controller.simulateButton(.l2, pressed: true)
        XCTAssertEqual(rig.app.lastTestPress?.effect, .cancelCapture)
        XCTAssertNil(rig.app.buttonsTestMode?.owner)
        XCTAssertEqual(rig.app.buttonsTestMode?.down, ["l2", "r2"], "both triggers show as held")
        rig.controller.simulateButton(.r2, pressed: false)
        rig.controller.simulateButton(.l2, pressed: false)
        XCTAssertEqual(rig.app.lastTestPress?.effect, .ignore)
        XCTAssertEqual(rig.app.buttonsTestMode?.down, [])

        await letPendingTasksRun()
        XCTAssertTrue(sends(rig).isEmpty, "nothing reaches the harness")
        XCTAssertTrue(rig.engine.calls.isEmpty, "the recognizer is never asked to listen")
        XCTAssertFalse(rig.speech.isListening)
        XCTAssertTrue(rig.controller.recordedOutput.isEmpty, "no haptic, no light change")
        XCTAssertTrue(newEntries(rig).isEmpty, "no notice, no transcript entry")
        XCTAssertEqual(rig.app.status, .idle)
        withExtendedLifetime(rig.app) {}
    }

    func testAKeyIsReportedUnderItsProfileAndNeverRuns() async {
        let rig = await makeRig()
        rig.app.setButtonsTestMode(true)
        let action = env.makeConfigStore().config.action(onProfile: DeviceProfile.keyboardID, control: "f13")

        rig.keySource.onKeyPhase?(DeviceProfile.keyboardID, "f13", .began)
        XCTAssertEqual(rig.app.lastTestPress?.profileID, DeviceProfile.keyboardID)
        XCTAssertEqual(rig.app.lastTestPress?.control, "f13", "the editor's id, not the hold id")
        XCTAssertEqual(rig.app.lastTestPress?.action, action)
        XCTAssertEqual(rig.app.buttonsTestMode?.down, ["keyboard/f13"])
        XCTAssertTrue(ViewLogic.isTestHeld(profileID: DeviceProfile.keyboardID, control: "f13",
                                           activeProfileID: DeviceProfile.dualSenseID,
                                           down: rig.app.buttonsTestMode?.down ?? []))
        rig.keySource.onKeyPhase?(DeviceProfile.keyboardID, "f13", .ended)
        XCTAssertEqual(rig.app.buttonsTestMode?.down, [])

        await letPendingTasksRun()
        XCTAssertFalse(rig.app.isPTTActive)
        XCTAssertTrue(rig.engine.calls.isEmpty)
        XCTAssertTrue(sends(rig).isEmpty)
        withExtendedLifetime(rig.app) {}
    }

    func testTurningItOffRunsPressesAgain() async {
        let rig = await makeRig()
        rig.app.setButtonsTestMode(true)
        rig.controller.simulateButton(.square, pressed: true)
        rig.controller.simulateButton(.square, pressed: false)
        await letPendingTasksRun()
        XCTAssertTrue(sends(rig).isEmpty)

        rig.app.setButtonsTestMode(false)
        XCTAssertNil(rig.app.buttonsTestMode)
        XCTAssertNil(rig.app.lastTestPress)
        rig.controller.simulateButton(.square, pressed: true)
        rig.controller.simulateButton(.square, pressed: false)
        await settle(until: self.sends(rig) == ["hello from the pad"])
        XCTAssertNil(rig.app.lastTestPress, "nothing is reported once it is off")
        withExtendedLifetime(rig.app) {}
    }

    func testAControlHeldWhenItTurnsOffReleasesIntoNothing() async {
        let rig = await makeRig()
        rig.app.setButtonsTestMode(true)
        rig.controller.simulateButton(.r2, pressed: true)
        rig.app.setButtonsTestMode(false)
        rig.controller.simulateButton(.r2, pressed: false)
        await letPendingTasksRun()
        XCTAssertFalse(rig.app.isPTTActive)
        XCTAssertTrue(rig.engine.calls.isEmpty, "the live tracker never owned it, so nothing ends")

        rig.controller.simulateButton(.r2, pressed: true)
        XCTAssertTrue(rig.app.isPTTActive, "the next press is live again")
        withExtendedLifetime(rig.app) {}
    }

    /// DESIGN v2.72 H.4: the editor is always on screen, so opening a
    /// settings drawer ends test mode, and the next press runs for real.
    func testOpeningASettingsDrawerEndsTestModeAndPressesRunAgain() async {
        let rig = await makeRig()
        rig.app.reopenMainWindow = {}
        rig.app.setButtonsTestMode(true)
        rig.controller.simulateButton(.square, pressed: true)
        rig.controller.simulateButton(.square, pressed: false)
        XCTAssertNotNil(rig.app.lastTestPress)

        rig.app.openSettings(.devices)
        XCTAssertNil(rig.app.buttonsTestMode)
        XCTAssertNil(rig.app.lastTestPress)
        rig.controller.simulateButton(.square, pressed: true)
        rig.controller.simulateButton(.square, pressed: false)
        await settle(until: self.sends(rig) == ["hello from the pad"])
        withExtendedLifetime(rig.app) {}
    }

    /// DESIGN v2.72 H.4: switching to the terminal (the window resigns key)
    /// ends test mode, so the pad never seems dead there; a control held
    /// across it releases into nothing.
    func testTheWindowLosingFocusEndsTestMode() async {
        let rig = await makeRig()
        rig.app.setButtonsTestMode(true)
        rig.controller.simulateButton(.r2, pressed: true)
        rig.app.windowResignedKey()
        XCTAssertNil(rig.app.buttonsTestMode)
        rig.controller.simulateButton(.r2, pressed: false)
        await letPendingTasksRun()
        XCTAssertFalse(rig.app.isPTTActive)
        XCTAssertTrue(rig.engine.calls.isEmpty, "the held control never reaches the recognizer")
        withExtendedLifetime(rig.app) {}
    }

    func testItCannotStartWhileACaptureRuns() async {
        let rig = await makeRig()
        rig.controller.simulateButton(.r2, pressed: true)
        XCTAssertTrue(rig.app.isPTTActive)
        XCTAssertFalse(rig.app.canStartButtonsTest)
        rig.app.setButtonsTestMode(true)
        XCTAssertNil(rig.app.buttonsTestMode, "refused: the live hold keeps its release")

        rig.controller.simulateButton(.r2, pressed: false)
        XCTAssertFalse(rig.app.isPTTActive)
        XCTAssertTrue(rig.app.canStartButtonsTest)
        rig.app.setButtonsTestMode(true)
        XCTAssertNotNil(rig.app.buttonsTestMode)
        withExtendedLifetime(rig.app) {}
    }

    func testThePadLeavingReleasesItsTestControls() async {
        let rig = await makeRig()
        rig.app.setButtonsTestMode(true)
        rig.controller.simulateButton(.r2, pressed: true)
        XCTAssertEqual(rig.app.buttonsTestMode?.down, ["r2"])
        rig.controller.simulateDisconnect()
        XCTAssertEqual(rig.app.buttonsTestMode?.down, [], "the slot change releases what the pad held")
        XCTAssertEqual(rig.app.lastTestPress?.effect, .endCapture)
        XCTAssertFalse(rig.app.isPTTActive)
        XCTAssertTrue(rig.engine.calls.isEmpty)
        withExtendedLifetime(rig.app) {}
    }

    // MARK: - Registered devices

    private let pedal = DeviceProfile(id: "fake-pedal", displayName: "Fake Pedal", controls: [
        ControlDescriptor(id: "pedal", kind: .button, displayName: "Pedal", symbolName: "circle"),
    ])

    func testAnUntrustedDevicesHoldIsReportedNotRefused() async {
        let store = env.makeConfigStore()
        store.config.controllerDeviceID = "Registered/fake-pedal"
        let controller = ControllerService()
        let engine = ScriptedSpeechEngine()
        let app = env.makeAppState(configStore: store, controller: controller,
                                   speech: SpeechService(engine: engine))
        app.listener.onDeviceRegistration?(7, ProfileFile(profile: pedal, defaultMapping: ["pedal": .pushToTalk],
                                                         match: nil, reportJSON: nil))
        XCTAssertEqual(controller.activeRegisteredConnection, 7)
        app.setButtonsTestMode(true)

        app.listener.onDeviceControl?(7, "fake-pedal", "pedal", .began)
        XCTAssertEqual(app.lastTestPress,
                       TestPress(profileID: "fake-pedal", control: "pedal", phase: .began,
                                 action: .pushToTalk, effect: .beginCapture(.send)),
                       "nothing would start, so there is nothing to refuse")
        XCTAssertFalse(app.isPTTActive)
        app.listener.onDeviceControl?(7, "fake-pedal", "pedal", .ended)
        XCTAssertEqual(app.lastTestPress?.effect, .endCapture)
        await letPendingTasksRun()
        XCTAssertTrue(engine.calls.isEmpty)
        withExtendedLifetime(app) {}
    }

    // MARK: - Helpers

    /// For "nothing changed" checks: `settle(until: true)` would return at once.
    private func letPendingTasksRun() async {
        for _ in 0..<100 { await Task.yield() }
    }
}
