import XCTest
import GameController
@testable import PowerUp

/// Which built-in profile a pad gets on macOS, and what its presses do
/// (#186, DESIGN v2.20). No hardware: the category rule is pure, and the
/// scenarios use a simulated pad through the AppState seam.
@MainActor
final class ControllerProfileTests: XCTestCase {

    // MARK: Category → profile

    func testADualSenseAndADualShock4GetTheDualSenseProfile() {
        XCTAssertEqual(ControllerService.profileID(forProductCategory: GCProductCategoryDualSense,
                                                   isXboxGamepad: false), "dualsense")
        XCTAssertEqual(ControllerService.profileID(forProductCategory: GCProductCategoryDualShock4,
                                                   isXboxGamepad: false), "dualsense")
    }

    func testAnXboxPadGetsTheXboxProfile() {
        XCTAssertEqual(ControllerService.profileID(forProductCategory: GCProductCategoryXboxOne,
                                                   isXboxGamepad: true), "xbox")
        // A category GameController adds later still reads as Xbox when the
        // pad's profile is an Xbox one.
        XCTAssertEqual(ControllerService.profileID(forProductCategory: "Xbox Series X",
                                                   isXboxGamepad: true), "xbox")
    }

    func testAnythingElseIsAGenericGamepad() {
        for category in ["MFi", "Nintendo Switch Pro", "Gamepad", "", "8BitDo"] {
            XCTAssertEqual(ControllerService.profileID(forProductCategory: category,
                                                       isXboxGamepad: false),
                           "generic-gamepad", category)
        }
    }

    func testEveryProfileTheRuleGivesIsBuiltIn() {
        let given: Set<String> = [
            ControllerService.profileID(forProductCategory: GCProductCategoryDualSense, isXboxGamepad: false),
            ControllerService.profileID(forProductCategory: GCProductCategoryXboxOne, isXboxGamepad: true),
            ControllerService.profileID(forProductCategory: "MFi", isXboxGamepad: false),
        ]
        XCTAssertEqual(given, Set(DeviceProfile.gamepadIDs))
    }

    // MARK: Simulated pads

    func testASimulatedPadCarriesItsProfile() {
        let controller = ControllerService()
        let dualSense = controller.simulateConnect()
        XCTAssertEqual(dualSense.profileID, "dualsense")
        let generic = controller.simulateConnect(name: "Cheap Pad", isDualSense: false)
        XCTAssertEqual(generic.profileID, "generic-gamepad")
        let xbox = controller.simulateConnect(name: "Xbox Wireless Controller",
                                              isDualSense: false, profileID: "xbox")
        XCTAssertEqual(xbox.profileID, "xbox")
        XCTAssertEqual(controller.active?.profileID, "xbox", "the newest pad takes the slot")
    }

    func testPressesArriveAsTheControlIDsOfThePadsProfile() {
        let controller = ControllerService()
        controller.simulateConnect(name: "Xbox Wireless Controller", isDualSense: false,
                                   profileID: "xbox")
        var events: [String] = []
        controller.onControlDown = { events.append("down \($0)") }
        controller.onControlUp = { events.append("up \($0)") }

        controller.simulateControl("rt", pressed: true)
        controller.simulateControl("rt", pressed: true)  // de-duplicated
        controller.simulateControl("rt", pressed: false)

        XCTAssertEqual(events, ["down rt", "up rt"])
    }

    // MARK: Profile files (DESIGN v2.61)

    private static let acmePad = PadProfile(profileID: "acme-pad", source: .matched, fileName: "acme.json",
                                            reason: "Matched acme.json by name \"8BitDo*\"",
                                            elementControls: ["south": "jump", "east": "dash"])

    func testElementsReachTheControlsOfTheProfileAPadUses() {
        let controller = ControllerService()
        var useFile = false
        controller.profileResolver = { _, _, builtInID, _ in
            useFile ? Self.acmePad : PadProfile.builtIn(builtInID)
        }
        controller.simulateConnect(name: "8BitDo Pro 2", isDualSense: false)
        var events: [String] = []
        controller.onControlDown = { events.append("down \($0)") }
        controller.onControlUp = { events.append("up \($0)") }
        controller.simulateElement("south", pressed: true)
        controller.simulateElement("south", pressed: false)
        XCTAssertEqual(events, ["down button-1", "up button-1"], "the built-in table first")
        XCTAssertEqual(controller.activeProfile?.source, .builtIn)

        useFile = true
        controller.reapplyProfiles()
        XCTAssertEqual(controller.active?.profileID, "acme-pad")
        XCTAssertEqual(controller.connected.first?.profileID, "acme-pad")
        XCTAssertEqual(controller.activeProfile, Self.acmePad)
        events.removeAll()
        controller.simulateElement("south", pressed: true)
        controller.simulateElement("south", pressed: false)
        controller.simulateElement("north", pressed: true)
        XCTAssertEqual(events, ["down jump", "up jump"], "the file's controls; an unbound element reaches nothing")
    }

    func testAProfileChangeReleasesWhatTheSlotPadHoldsByItsOldIDs() {
        let controller = ControllerService()
        var useFile = false
        controller.profileResolver = { _, _, builtInID, _ in
            useFile ? Self.acmePad : PadProfile.builtIn(builtInID)
        }
        controller.simulateConnect(name: "8BitDo Pro 2", isDualSense: false)
        var events: [String] = []
        controller.onControlDown = { events.append("down \($0)") }
        controller.onControlUp = { events.append("up \($0)") }
        controller.onDisconnect = { events.append("slot") }
        controller.simulateElement("right-trigger", pressed: true)

        controller.reapplyProfiles()
        XCTAssertEqual(events, ["down right-trigger"], "nothing changed, so the hold stays")

        useFile = true
        controller.reapplyProfiles()
        XCTAssertEqual(events, ["down right-trigger", "up right-trigger", "slot"])
        controller.simulateElement("right-trigger", pressed: false)
        XCTAssertEqual(events.count, 3, "the late release means nothing on the new profile")
    }

    func testAPadOutsideTheSlotChangesProfileWithoutTouchingTheSlot() {
        let controller = ControllerService()
        var useFile = false
        controller.profileResolver = { padID, _, builtInID, _ in
            useFile && padID.contains("8BitDo") ? Self.acmePad : PadProfile.builtIn(builtInID)
        }
        controller.simulateConnect(name: "8BitDo Pro 2", isDualSense: false)
        controller.simulateConnect()
        var released = 0
        controller.onControlUp = { _ in released += 1 }
        controller.onDisconnect = { released += 1 }
        controller.simulateButton(.r2, pressed: true)

        useFile = true
        controller.reapplyProfiles()
        XCTAssertEqual(controller.active?.profileID, "dualsense")
        XCTAssertEqual(controller.connected.map(\.profileID), ["dualsense", "acme-pad"])
        XCTAssertEqual(released, 0)
    }
}

/// An Xbox pad through the AppState seam: its own layout works before
/// Settings is opened, and never borrows the DualSense mapping (#186).
@MainActor
final class AppStateXboxPadTests: XCTestCase {

    private var env: AppStateTestEnvironment!
    private var projectDir: URL!

    override func setUpWithError() throws {
        let sandbox = FileManager.default.temporaryDirectory
            .appendingPathComponent("powerup-xbox-tests-\(UUID().uuidString)", isDirectory: true)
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

    func testTheRightTriggerTalksOnAnXboxPadWithNothingStored() async {
        XCTAssertNil(env.makeConfigStore().config.deviceMappings["xbox"], "a fresh config stores only the DualSense")
        let controller = ControllerService()
        controller.simulateConnect(name: "Xbox Wireless Controller", isDualSense: false, profileID: "xbox")
        let engine = ScriptedSpeechEngine()
        engine.finalTranscript = "Run the tests."
        let speech = SpeechService(engine: engine)
        let harness = FakeHarnessAdapter()
        let app = env.makeAppState(controller: controller, speech: speech, harness: harness)

        controller.simulateControl("rt", pressed: true)
        XCTAssertTrue(app.isPTTActive)
        await settle(until: speech.isListening)
        controller.simulateControl("rt", pressed: false)
        await settle(until: !app.isPTTActive)
        await settle(until: harness.calls.last == .send("Run the tests."))
    }

    func testADualSenseIDDoesNothingOnAnXboxPad() {
        let controller = ControllerService()
        controller.simulateConnect(name: "Xbox Wireless Controller", isDualSense: false, profileID: "xbox")
        let harness = FakeHarnessAdapter()
        let app = env.makeAppState(controller: controller, harness: harness)

        controller.simulateControl("r2", pressed: true)
        XCTAssertFalse(app.isPTTActive, "r2 is a DualSense id; the Xbox profile has no such control")
    }

    func testEditingTheXboxMappingKeepsTheRestOfItsLayoutAndLeavesTheDualSenseAlone() {
        var config = env.makeConfigStore().config
        let dualSenseBefore = config.deviceMappings["dualsense"]

        config.setAction(.approve, onProfile: "xbox", control: "rt")

        XCTAssertEqual(config.action(onProfile: "xbox", control: "rt"), .approve)
        XCTAssertEqual(config.action(onProfile: "xbox", control: "a"), .approve,
                       "the first edit saves the whole layout, so A keeps approving")
        XCTAssertEqual(config.action(onProfile: "xbox", control: "b"), .interrupt)
        XCTAssertEqual(config.deviceMappings["dualsense"], dualSenseBefore)
        XCTAssertEqual(Set(config.deviceMappings["xbox"].map { Array($0.keys) } ?? []),
                       Set(DeviceProfile.builtIn(id: "xbox")?.controls.map(\.id) ?? []))
    }
}

/// What the window shows for each profile (#186): the push-to-talk hint, the
/// pairing steps, and the Buttons reset, all pure or sandboxed.
@MainActor
final class ProfileViewLogicTests: XCTestCase {

    func testThePushToTalkHintNamesTheActivePadsTrigger() {
        let config = AppConfig.defaultConfig()
        XCTAssertEqual(ViewLogic.pushToTalkHint(config: config, activeProfileID: nil), "R2 Trigger")
        XCTAssertEqual(ViewLogic.pushToTalkHint(config: config, activeProfileID: "dualsense"), "R2 Trigger")
        XCTAssertEqual(ViewLogic.pushToTalkHint(config: config, activeProfileID: "xbox"), "RT Trigger")
        XCTAssertEqual(ViewLogic.pushToTalkHint(config: config, activeProfileID: "generic-gamepad"),
                       "Right Trigger")
    }

    func testThePushToTalkHintFollowsAnEditedXboxMapping() {
        var config = AppConfig.defaultConfig()
        config.setAction(.none, onProfile: "xbox", control: "rt")
        XCTAssertEqual(ViewLogic.pushToTalkHint(config: config, activeProfileID: "xbox"), "LT Trigger",
                       "falls back to the dictate-to-draft trigger")
        XCTAssertEqual(ViewLogic.pushToTalkHint(config: config, activeProfileID: "dualsense"), "R2 Trigger")
    }

    func testEachProfileHasItsOwnPairingSteps() {
        let dualSense = ViewLogic.pairingHint(forProfileID: "dualsense")
        let xbox = ViewLogic.pairingHint(forProfileID: "xbox")
        let generic = ViewLogic.pairingHint(forProfileID: "generic-gamepad")
        XCTAssertTrue(dualSense.steps[0].contains("PS button"))
        XCTAssertTrue(xbox.steps[0].contains("pair button"))
        XCTAssertFalse(xbox.steps.joined().contains("PS"), "an Xbox hint never names PlayStation buttons")
        XCTAssertFalse(generic.steps.joined().contains("PS"))
        XCTAssertFalse(generic.steps.joined().contains("Xbox"))
        XCTAssertEqual(ViewLogic.pairingHint(forProfileID: "pedal").steps, generic.steps)
    }

    func testResettingOneProfileLeavesTheOthersAlone() throws {
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("powerup-reset-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let store = ConfigStore(fileURL: directory.appendingPathComponent("config.json"))

        store.config.setAction(.approve, onProfile: "xbox", control: "rt")
        store.config.setAction(.approve, onProfile: "dualsense", control: "r2")

        store.resetMapping(forProfile: "xbox")
        XCTAssertNil(store.config.deviceMappings["xbox"])
        XCTAssertEqual(store.config.action(onProfile: "xbox", control: "rt"), .pushToTalk)
        XCTAssertEqual(store.config.action(onProfile: "dualsense", control: "r2"), .approve)

        store.resetMapping(forProfile: "dualsense")
        XCTAssertEqual(store.config.action(onProfile: "dualsense", control: "r2"), .pushToTalk)
    }
}
