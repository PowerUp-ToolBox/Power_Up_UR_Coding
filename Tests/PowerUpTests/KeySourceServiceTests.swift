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
    private var handler: ((KeyTapEvent) -> Bool)?

    var isInstalled: Bool { handler != nil }

    func install(_ handler: @escaping (KeyTapEvent) -> Bool) -> Bool {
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

    /// Delivers an event; true when the source would consume it.
    @discardableResult
    func send(_ event: KeyTapEvent) -> Bool { handler?(event) ?? false }

    @discardableResult
    func press(_ keyCode: Int, down: Bool, isRepeat: Bool = false, command: Bool = false) -> Bool {
        send(.key(keyCode: Int64(keyCode), down: down, isRepeat: isRepeat, hasCommandModifier: command))
    }
}

@MainActor
final class FakeInputMonitoringAccess: KeyTapAccess {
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

/// The media-keys source (DESIGN v2.23): a consuming tap that takes a key
/// only when AppState says it has an action.
@MainActor
final class MediaKeySourceTests: XCTestCase {

    private let play = 16, next = 17, volumeUp = 0
    /// Kept alive for the test: the tap holds its source weakly.
    private var source: KeySourceService?

    override func tearDown() {
        source = nil
        super.tearDown()
    }

    private func makeSource(consuming: Set<String>) -> (KeySourceService, FakeKeyTap, () -> [String]) {
        let tap = FakeKeyTap()
        let source = KeySourceService(profileID: DeviceProfile.mediaKeysID, tap: tap,
                                      access: FakeInputMonitoringAccess(granted: true),
                                      controlForKeyCode: KeySourceService.mediaControl(forKeyType:))
        source.shouldConsume = { consuming.contains($0) }
        var phases: [String] = []
        source.onKeyPhase = { profile, control, phase in
            phases.append("\(profile)/\(control) \(phase == .began ? "began" : "ended")")
        }
        source.setEnabled(true)
        self.source = source
        return (source, tap, { phases })
    }

    func testAMappedKeyIsTakenDownRepeatAndUp() {
        let (_, tap, phases) = makeSource(consuming: ["play-pause"])
        XCTAssertTrue(tap.press(play, down: true))
        XCTAssertTrue(tap.press(play, down: true, isRepeat: true))
        XCTAssertTrue(tap.press(play, down: false))
        XCTAssertEqual(phases(), ["media-keys/play-pause began", "media-keys/play-pause ended"])
    }

    func testAnUnmappedKeyStillReachesOtherApps() {
        let (_, tap, _) = makeSource(consuming: ["play-pause"])
        XCTAssertFalse(tap.press(volumeUp, down: true))
        XCTAssertFalse(tap.press(volumeUp, down: true, isRepeat: true))
        XCTAssertFalse(tap.press(volumeUp, down: false))
    }

    func testAKeyWithCommandPassesThroughEvenWhenMapped() {
        let (_, tap, phases) = makeSource(consuming: ["next-track"])
        XCTAssertFalse(tap.press(next, down: true, command: true))
        XCTAssertFalse(tap.press(next, down: false, command: true))
        XCTAssertEqual(phases(), [])
    }

    func testFastForwardIsNotInTheProfile() {
        let (_, tap, phases) = makeSource(consuming: ["play-pause"])
        XCTAssertFalse(tap.press(19, down: true))
        XCTAssertEqual(phases(), [])
    }

    func testSystemDefinedData1Decodes() {
        // NX_KEYTYPE_PLAY down: type 16 in bits 16–31, state 0xA in bits 8–15.
        XCTAssertEqual(SessionKeyTap.mediaKeyEvent(data1: (16 << 16) | (0xA << 8), flags: []),
                       .key(keyCode: 16, down: true, isRepeat: false, hasCommandModifier: false))
        XCTAssertEqual(SessionKeyTap.mediaKeyEvent(data1: (0 << 16) | (0xB << 8), flags: [.maskCommand]),
                       .key(keyCode: 0, down: false, isRepeat: false, hasCommandModifier: true))
        XCTAssertEqual(SessionKeyTap.mediaKeyEvent(data1: (1 << 16) | (0xA << 8) | 1, flags: [.maskShift]),
                       .key(keyCode: 1, down: true, isRepeat: true, hasCommandModifier: false))
        XCTAssertNil(SessionKeyTap.mediaKeyEvent(data1: (16 << 16), flags: []), "neither down nor up")
    }

    func testEveryMediaControlHasAKeyType() {
        let mapped = [16, 17, 18, 0, 1, 7].compactMap { KeySourceService.mediaControl(forKeyType: Int64($0)) }
        XCTAssertEqual(Set(mapped), Set(DeviceProfile.mediaKeys.controls.map(\.id)))
    }
}

@MainActor
final class AppStateMediaKeyTests: XCTestCase {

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

    private func makeMediaSource() -> (KeySourceService, FakeKeyTap) {
        let tap = FakeKeyTap()
        let source = KeySourceService(profileID: DeviceProfile.mediaKeysID, tap: tap,
                                      access: FakeInputMonitoringAccess(granted: true),
                                      controlForKeyCode: KeySourceService.mediaControl(forKeyType:))
        return (source, tap)
    }

    func testWithTheDefaultLayoutNoMediaKeyIsTaken() {
        let (source, tap) = makeMediaSource()
        let app = env.makeAppState(mediaKeySource: source)
        source.setEnabled(true)
        defer { withExtendedLifetime(app) {} }
        XCTAssertFalse(tap.press(16, down: true), "every media key is unbound by default")
        XCTAssertFalse(tap.press(16, down: false))
    }

    func testAMediaKeyGivenAnActionIsTakenAndRunsIt() async {
        let store = env.makeConfigStore()
        store.config.setAction(.pushToTalk, onProfile: DeviceProfile.mediaKeysID, control: "play-pause")
        let (source, tap) = makeMediaSource()
        let speech = SpeechService(engine: ScriptedSpeechEngine())
        let app = env.makeAppState(configStore: store, mediaKeySource: source, speech: speech)
        source.setEnabled(true)

        XCTAssertTrue(tap.press(16, down: true), "the music app does not see a mapped play/pause")
        XCTAssertTrue(app.isPTTActive)
        XCTAssertTrue(tap.press(16, down: false))
        XCTAssertFalse(tap.press(0, down: true), "volume up is still unbound and still works")
    }
}
