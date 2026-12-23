import XCTest
@testable import PowerUp

/// Registered devices (DESIGN v2.26): a Controller candidate per protocol
/// connection, live only when picked, holding the microphone only when
/// trusted, and gone with its connection.
@MainActor
final class RegisteredDeviceTests: XCTestCase {

    private let pedal = DeviceProfile(id: "fake-pedal", displayName: "Fake Pedal", controls: [
        ControlDescriptor(id: "pedal", kind: .button, displayName: "Pedal", symbolName: "circle"),
    ])

    private func pedalFile(defaults: DeviceMapping = ["pedal": .pushToTalk]) -> ProfileFile {
        ProfileFile(profile: pedal, defaultMapping: defaults, match: nil, reportJSON: nil)
    }

    func testARegisteredDeviceIsListedButNeverPickedAutomatically() {
        let controller = ControllerService()
        let device = controller.addRegisteredDevice(connection: 7, profile: pedal)
        XCTAssertEqual(device.id, "Registered/fake-pedal")
        XCTAssertEqual(device.displayName, "Fake Pedal")
        XCTAssertEqual(controller.connected.map(\.id), ["Registered/fake-pedal"])
        XCTAssertNil(controller.active, "Automatic never picks a registered device (ADR 0013)")

        controller.simulateConnect()
        XCTAssertEqual(controller.active?.profileID, DeviceProfile.dualSenseID)
        XCTAssertEqual(controller.connected.count, 2)
    }

    func testPickingItMakesItLiveAndOnlyItsControlsArrive() {
        let controller = ControllerService()
        var downs: [String] = []
        controller.onControlDown = { downs.append($0) }
        controller.addRegisteredDevice(connection: 7, profile: pedal)
        controller.registeredControl(connection: 7, control: "pedal", pressed: true)
        XCTAssertEqual(downs, [], "inert until picked")

        controller.pinnedControllerID = "Registered/fake-pedal"
        XCTAssertEqual(controller.activeRegisteredConnection, 7)
        controller.registeredControl(connection: 7, control: "pedal", pressed: true)
        controller.registeredControl(connection: 7, control: "pedal", pressed: true)
        controller.registeredControl(connection: 7, control: "cross", pressed: true)
        controller.registeredControl(connection: 8, control: "pedal", pressed: true)
        XCTAssertEqual(downs, ["pedal"], "de-duplicated, and only its own profile's controls from its own connection")
    }

    func testItsConnectionClosingReleasesWhatItHeld() {
        let controller = ControllerService()
        var ups: [String] = []
        var disconnects = 0
        controller.onControlUp = { ups.append($0) }
        controller.onDisconnect = { disconnects += 1 }
        controller.addRegisteredDevice(connection: 7, profile: pedal)
        controller.pinnedControllerID = "Registered/fake-pedal"
        controller.registeredControl(connection: 7, control: "pedal", pressed: true)

        controller.removeRegisteredDevice(connection: 7)
        XCTAssertEqual(ups, ["pedal"])
        XCTAssertEqual(disconnects, 1)
        XCTAssertNil(controller.active)
        XCTAssertEqual(controller.connected, [])
    }

    func testAReconnectKeepsItsIDSoThePinFindsItAgain() {
        let controller = ControllerService()
        controller.pinnedControllerID = "Registered/fake-pedal"
        controller.addRegisteredDevice(connection: 7, profile: pedal)
        controller.removeRegisteredDevice(connection: 7)
        controller.addRegisteredDevice(connection: 9, profile: pedal)
        XCTAssertEqual(controller.activeRegisteredConnection, 9)
    }

    func testTwoInstancesOfOneProfileGetTwoIDs() {
        let controller = ControllerService()
        controller.addRegisteredDevice(connection: 1, profile: pedal)
        controller.addRegisteredDevice(connection: 2, profile: pedal)
        XCTAssertEqual(Set(controller.connected.map(\.id)), ["Registered/fake-pedal", "Registered/fake-pedal#2"])
    }

    func testRegisteringAgainOnOneConnectionReplacesTheDevice() {
        let controller = ControllerService()
        controller.addRegisteredDevice(connection: 1, profile: pedal)
        let renamed = DeviceProfile(id: "other-pedal", displayName: "Other", controls: pedal.controls)
        controller.addRegisteredDevice(connection: 1, profile: renamed)
        XCTAssertEqual(controller.connected.map(\.id), ["Registered/other-pedal"])
    }

    // MARK: Through AppState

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

    private func makeApp(trusted: Bool) -> (AppState, ControllerService, SpeechService) {
        let store = env.makeConfigStore()
        store.config.controllerDeviceID = "Registered/fake-pedal"
        if trusted { store.config.trustedDeviceProfiles = ["fake-pedal"] }
        let controller = ControllerService()
        let speech = SpeechService(engine: ScriptedSpeechEngine())
        let app = env.makeAppState(configStore: store, controller: controller, speech: speech)
        app.listener.onDeviceRegistration?(7, pedalFile())
        return (app, controller, speech)
    }

    func testAnUntrustedDeviceCannotStartTheMicrophone() {
        let (app, controller, _) = makeApp(trusted: false)
        XCTAssertEqual(controller.activeRegisteredConnection, 7, "picked in the Controller menu")
        app.listener.onDeviceControl?(7, "fake-pedal", "pedal", .began)
        XCTAssertFalse(app.isPTTActive, "push-to-talk from an untrusted device is refused")
    }

    func testATrustedPickedDeviceHoldsToTalkWithItsProfilesDefaults() async {
        let (app, _, speech) = makeApp(trusted: true)
        app.listener.onDeviceControl?(7, "fake-pedal", "pedal", .began)
        XCTAssertTrue(app.isPTTActive, "the profile's default layout maps the pedal to push-to-talk")
        await settle(until: speech.isListening)
        app.listener.onDeviceControl?(7, "fake-pedal", "pedal", .ended)
        await settle(until: !app.isPTTActive)
    }

    func testANonHoldActionNeedsNoTrust() {
        let (app, _, _) = makeApp(trusted: false)
        app.listener.onDeviceRegistration?(7, pedalFile(defaults: ["pedal": .approve]))
        app.listener.onDeviceControl?(7, "fake-pedal", "pedal", .began)
        XCTAssertFalse(app.isPTTActive)
        // approve with nothing pending is a no-op; the point is it was not refused as a hold
    }

    func testTheDeviceGoingAwayMidHoldReleasesTheCapture() {
        let (app, controller, _) = makeApp(trusted: true)
        app.listener.onDeviceControl?(7, "fake-pedal", "pedal", .began)
        XCTAssertTrue(app.isPTTActive)
        app.listener.onDeviceGone?(7)
        XCTAssertFalse(app.isPTTActive, "a dead script never strands the recorder")
        XCTAssertEqual(controller.connected, [])
        XCTAssertEqual(app.registeredDevices.count, 0)
    }

    func testAStoredMappingWinsOverTheProfilesDefault() {
        let (app, _, _) = makeApp(trusted: true)
        app.configStore.config.deviceMappings["fake-pedal"] = ["pedal": .approve]
        app.listener.onDeviceControl?(7, "fake-pedal", "pedal", .began)
        XCTAssertFalse(app.isPTTActive, "the person's own mapping, not the profile's push-to-talk")
    }

    func testTheWindowNamesARegisteredProfilesControls() {
        _ = makeApp(trusted: false)
        XCTAssertEqual(DeviceProfile.shown(forProfileID: "fake-pedal").controls.map(\.displayName), ["Pedal"])
    }
}

/// The documented fake pedal (docs/examples/fake-pedal.py) against a real
/// listener on a random loopback port, never the default (CLAUDE.md).
@MainActor
final class FakePedalScriptTests: XCTestCase {
    private static let python = "/usr/bin/python3"

    /// Waits for a socket round trip, bounded so a broken path fails.
    private func wait(until condition: () -> Bool, file: StaticString = #filePath, line: UInt = #line) async {
        for _ in 0..<100 where !condition() {
            try? await Task.sleep(nanoseconds: 50_000_000)
        }
        XCTAssertTrue(condition(), "condition never became true", file: file, line: line)
    }

    func testTheFakePedalRegistersPressesHearsARefusalAndGoesAway() async throws {
        try XCTSkipUnless(FileManager.default.isExecutableFile(atPath: Self.python), "python3 unavailable")
        let listener = RemoteListener()
        let token = "test-token-\(UUID().uuidString)"
        var port: UInt16 = 0
        for _ in 0..<5 {
            repeat { port = UInt16.random(in: 20000...60000) } while Int(port) == AppConfig.defaultListenerPort
            listener.start(port: port, token: token)
            try await Task.sleep(nanoseconds: 200_000_000)
            if listener.isRunning { break }
        }
        defer { listener.stop() }
        try XCTSkipUnless(listener.isRunning, "couldn't bind a loopback listener")

        var registered: [String] = []
        var controls: [String] = []
        var gone: [UInt64] = []
        listener.onDeviceRegistration = { _, file in registered.append(file.profile.id) }
        listener.onDeviceControl = { connection, profile, control, phase in
            controls.append("\(profile)/\(control)/\(phase == .began ? "began" : "ended")")
            if phase == .began { listener.refuseUntrustedHold(connection: connection) }
        }
        listener.onDeviceGone = { gone.append($0) }

        let script = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("docs/examples/fake-pedal.py")
        let process = Process()
        process.executableURL = URL(fileURLWithPath: Self.python)
        process.arguments = [script.path, token, String(port)]
        let input = Pipe(), output = Pipe()
        process.standardInput = input
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        try process.run()
        defer { if process.isRunning { process.terminate() } }

        await wait { registered == ["fake-pedal"] }
        input.fileHandleForWriting.write(Data("\n".utf8))
        await wait { controls.count == 1 }
        input.fileHandleForWriting.write(Data("\n".utf8))
        await wait { controls.count == 2 }
        XCTAssertEqual(controls, ["fake-pedal/pedal/began", "fake-pedal/pedal/ended"])

        try input.fileHandleForWriting.close()
        await wait { gone.count == 1 }
        XCTAssertEqual(gone.count, 1, "the script leaving reports its device gone")
        process.waitUntilExit()
        let printed = String(decoding: output.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        XCTAssertTrue(printed.contains("\"type\":\"welcome\""), printed)
        XCTAssertTrue(printed.contains("\"code\":\"untrusted_device\""), printed)
    }
}
