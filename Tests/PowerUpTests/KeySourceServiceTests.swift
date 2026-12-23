import XCTest
import Carbon.HIToolbox
@testable import PowerUp

/// A key tap that never touches the system: records install/remove/reenable
/// and lets a test deliver events.
@MainActor
final class FakeKeyTap: KeyEventTapping {
    var installsSucceed = true
    private(set) var installCount = 0
    private(set) var removeCount = 0
    private(set) var reenableCount = 0
    private var handler: ((KeyTapEvent) -> Void)?

    var isInstalled: Bool { handler != nil }

    func install(_ handler: @escaping (KeyTapEvent) -> Void) -> Bool {
        installCount += 1
        guard installsSucceed else { return false }
        self.handler = handler
        return true
    }

    func remove() {
        removeCount += 1
        handler = nil
    }

    func reenable() { reenableCount += 1 }

    func send(_ event: KeyTapEvent) { handler?(event) }

    func press(_ keyCode: Int, down: Bool, isRepeat: Bool = false, command: Bool = false) {
        send(.key(keyCode: Int64(keyCode), down: down, isRepeat: isRepeat, hasCommandModifier: command))
    }
}

final class FakeInputMonitoringAccess: InputMonitoringAccess {
    var granted: Bool
    var grantOnRequest = false
    private(set) var requestCount = 0

    init(granted: Bool) { self.granted = granted }

    func isGranted() -> Bool { granted }
    func request() -> Bool {
        requestCount += 1
        if grantOnRequest { granted = true }
        return granted
    }
}

@MainActor
final class KeySourceServiceTests: XCTestCase {

    private func makeSource(granted: Bool = true) -> (KeySourceService, FakeKeyTap, FakeInputMonitoringAccess,
                                                      () -> [String]) {
        let tap = FakeKeyTap()
        let access = FakeInputMonitoringAccess(granted: granted)
        let source = KeySourceService(tap: tap, access: access)
        var phases: [String] = []
        source.onKeyPhase = { profile, control, phase in
            phases.append("\(profile)/\(control) \(phase == .began ? "began" : "ended")")
        }
        return (source, tap, access, { phases })
    }

    // MARK: lifecycle

    func testNoTapIsInstalledUntilTheProfileIsOn() {
        let (source, tap, _, _) = makeSource()
        XCTAssertEqual(source.status, .off)
        XCTAssertEqual(tap.installCount, 0)
        source.setEnabled(true)
        XCTAssertEqual(source.status, .listening)
        XCTAssertEqual(tap.installCount, 1)
        source.setEnabled(true)
        XCTAssertEqual(tap.installCount, 1, "turning it on twice installs one tap")
    }

    func testTurningTheProfileOffRemovesTheTap() {
        let (source, tap, _, _) = makeSource()
        source.setEnabled(true)
        source.setEnabled(false)
        XCTAssertEqual(source.status, .off)
        XCTAssertFalse(tap.isInstalled)
        XCTAssertEqual(tap.removeCount, 1)
    }

    func testWithoutInputMonitoringItWaitsAndNeverPromptsByItself() {
        let (source, tap, access, _) = makeSource(granted: false)
        source.setEnabled(true)
        XCTAssertEqual(source.status, .needsPermission)
        XCTAssertEqual(tap.installCount, 0)
        XCTAssertEqual(access.requestCount, 0, "the prompt waits for the person to read Settings and click")
    }

    func testAGrantFromThePromptInstallsTheTap() {
        let (source, tap, access, _) = makeSource(granted: false)
        source.setEnabled(true)
        access.grantOnRequest = true
        source.requestPermission()
        XCTAssertEqual(access.requestCount, 1)
        XCTAssertEqual(source.status, .listening)
        XCTAssertEqual(tap.installCount, 1)
    }

    func testAGrantInSystemSettingsIsPickedUpOnRefresh() {
        let (source, _, access, _) = makeSource(granted: false)
        source.setEnabled(true)
        access.granted = true
        source.refreshPermission()
        XCTAssertEqual(source.status, .listening)
    }

    func testThePromptIsNotShownWhileTheProfileIsOff() {
        let (source, _, access, _) = makeSource(granted: false)
        source.requestPermission()
        XCTAssertEqual(access.requestCount, 0)
        XCTAssertEqual(source.status, .off)
    }

    func testATapMacOSRefusesIsReportedUnavailable() {
        let (source, tap, _, _) = makeSource()
        tap.installsSucceed = false
        source.setEnabled(true)
        XCTAssertEqual(source.status, .unavailable)
    }

    func testATapMacOSDisabledIsReenabledAndItsHeldKeyLetGo() {
        let (source, tap, _, phases) = makeSource()
        source.setEnabled(true)
        tap.press(kVK_F13, down: true)
        tap.send(.disabled)
        XCTAssertEqual(tap.reenableCount, 1)
        XCTAssertEqual(phases(), ["keyboard/f13 began", "keyboard/f13 ended"],
                       "a release may have been missed while the tap was off")
        XCTAssertEqual(source.status, .listening)
    }

    // MARK: events

    func testOneHoldOfF13IsOneBeganAndOneEnded() {
        let (source, tap, _, phases) = makeSource()
        source.setEnabled(true)
        tap.press(kVK_F13, down: true)
        tap.press(kVK_F13, down: true, isRepeat: true)
        tap.press(kVK_F13, down: true, isRepeat: true)
        tap.press(kVK_F13, down: false)
        XCTAssertEqual(phases(), ["keyboard/f13 began", "keyboard/f13 ended"])
    }

    func testOrdinaryKeysAndCommandShortcutsAreLeftAlone() {
        let (source, tap, _, phases) = makeSource()
        source.setEnabled(true)
        tap.press(kVK_ANSI_D, down: true, command: true)
        tap.press(kVK_ANSI_D, down: false, command: true)
        tap.press(kVK_Return, down: true)
        tap.press(kVK_F14, down: true, command: true)
        tap.press(kVK_F14, down: false, command: true)
        XCTAssertEqual(phases(), [], "⌘D, Return and ⌘F14 are not the keyboard profile's")
    }

    func testTurningOffMidHoldReleasesTheKey() {
        let (source, tap, _, phases) = makeSource()
        source.setEnabled(true)
        tap.press(kVK_F14, down: true)
        source.setEnabled(false)
        XCTAssertEqual(phases(), ["keyboard/f14 began", "keyboard/f14 ended"])
    }

    func testMacOSKeyCodesCoverF13ToF20() {
        let codes = [kVK_F13, kVK_F14, kVK_F15, kVK_F16, kVK_F17, kVK_F18, kVK_F19, kVK_F20]
        XCTAssertEqual(codes.compactMap { KeySourceService.keyboardControl(forKeyCode: Int64($0)) },
                       (13...20).map { "f\($0)" })
        XCTAssertNil(KeySourceService.keyboardControl(forKeyCode: Int64(kVK_F12)))
        let reachable = DeviceProfile.keyboard.controls.filter(\.isReachableOnMac).map(\.id)
        XCTAssertEqual(reachable, (13...20).map { "f\($0)" })
    }
}

/// The key source through AppState (DESIGN v2.21/v2.22): a pedal hold runs the
/// same mapping and hold rule as a pad hold.
@MainActor
final class AppStateKeySourceTests: XCTestCase {

    private var env: AppStateTestEnvironment!
    private var projectDir: URL!

    override func setUpWithError() throws {
        let sandbox = FileManager.default.temporaryDirectory
            .appendingPathComponent("powerup-keys-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: sandbox, withIntermediateDirectories: true)
        projectDir = sandbox
        var config = AppConfig.defaultConfig()
        config.listenerToken = "test-token"
        config.ttsEnabled = false
        config.projectDir = sandbox.path
        env = try AppStateTestEnvironment(config: config)
    }

    override func tearDownWithError() throws {
        env.tearDown()
        env = nil
        if let projectDir { try? FileManager.default.removeItem(at: projectDir) }
        projectDir = nil
    }

    func testHoldingF13RecordsAndReleasingSends() async {
        let tap = FakeKeyTap()
        let keySource = KeySourceService(tap: tap, access: FakeInputMonitoringAccess(granted: true))
        let engine = ScriptedSpeechEngine()
        engine.finalTranscript = "Run the tests."
        let speech = SpeechService(engine: engine)
        let harness = FakeHarnessAdapter()
        let app = env.makeAppState(keySource: keySource, speech: speech, harness: harness)
        keySource.setEnabled(true)

        tap.press(kVK_F13, down: true)
        XCTAssertTrue(app.isPTTActive)
        await settle(until: speech.isListening)
        tap.press(kVK_F13, down: true, isRepeat: true)
        tap.press(kVK_F13, down: false)
        await settle(until: !app.isPTTActive)
        await settle(until: harness.calls.last == .send("Run the tests."))
    }

    func testAPadHoldAndAPedalHoldCancelEachOther() async {
        let tap = FakeKeyTap()
        let keySource = KeySourceService(tap: tap, access: FakeInputMonitoringAccess(granted: true))
        let controller = ControllerService()
        controller.simulateConnect(name: "DualSense Wireless Controller", isDualSense: true, profileID: "dualsense")
        let engine = ScriptedSpeechEngine()
        engine.finalTranscript = "Never sent."
        let speech = SpeechService(engine: engine)
        let harness = FakeHarnessAdapter()
        let app = env.makeAppState(controller: controller, keySource: keySource, speech: speech, harness: harness)
        keySource.setEnabled(true)

        controller.simulateControl("r2", pressed: true)
        XCTAssertTrue(app.isPTTActive)
        await settle(until: speech.isListening)
        tap.press(kVK_F13, down: true)
        await settle(until: !app.isPTTActive)
        tap.press(kVK_F13, down: false)
        controller.simulateControl("r2", pressed: false)
        XCTAssertFalse(app.isPTTActive)
        XCTAssertFalse(harness.calls.contains(.send("Never sent.")), "two holds at once cancel, nothing is sent")
    }

    func testThePadLeavingDoesNotEndAPedalHold() async {
        let tap = FakeKeyTap()
        let keySource = KeySourceService(tap: tap, access: FakeInputMonitoringAccess(granted: true))
        let controller = ControllerService()
        controller.simulateConnect(name: "DualSense Wireless Controller", isDualSense: true, profileID: "dualsense")
        let speech = SpeechService(engine: ScriptedSpeechEngine())
        let app = env.makeAppState(controller: controller, keySource: keySource, speech: speech)
        keySource.setEnabled(true)

        tap.press(kVK_F13, down: true)
        XCTAssertTrue(app.isPTTActive)
        controller.simulateDisconnect()
        XCTAssertTrue(app.isPTTActive, "the pedal still owns the capture")
    }

    func testTheProfileIsOffInAFreshConfig() {
        XCTAssertFalse(AppConfig.defaultConfig().keyboardKeysEnabled)
        XCTAssertFalse(AppConfig.defaultConfig().mediaKeysEnabled)
    }
}
