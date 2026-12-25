import XCTest
import Carbon.HIToolbox
@testable import PowerUp

/// The Shortcuts device through AppState (ADR 0020, DESIGN v2.74), in the
/// hermetic environment: shortcuts are held by a `FakeHotKeys` registrar,
/// the microphone is scripted, the harness is fake and remote typing goes
/// to the recording injector. A held shortcut is Push to Talk, test mode
/// reports it, the feed names it, recording goes through the core's check,
/// and a held shortcut is released when it is removed or the Mac sleeps.
@MainActor
final class AppStateShortcutTests: XCTestCase {

    private var env: AppStateTestEnvironment!
    private var projectDir: URL!

    private static let talk = RecordedShortcut(id: "shortcut-1", name: nil, modifiers: ["ctrl", "alt"], key: "KeyP")
    private static let spare = RecordedShortcut(id: "shortcut-2", name: "Spare", modifiers: ["ctrl", "alt"],
                                                key: "KeyO")

    override func setUpWithError() throws {
        projectDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("powerup-shortcut-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: projectDir, withIntermediateDirectories: true)
        env = try AppStateTestEnvironment(config: Self.config(projectDir: projectDir.path))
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
        config.keyboardShortcuts = [talk, spare]
        config.keyboardShortcutsNextID = 3
        config.setAction(.pushToTalk, onProfile: DeviceProfile.shortcutsID, control: talk.id)
        if remote {
            config.controlMode = "remote"
            config.remoteTargetKind = "frontmost"
        }
        return config
    }

    private struct Rig {
        let app: AppState
        let hotKeys: FakeHotKeys
        let controller: ControllerService
        let engine: ScriptedSpeechEngine
        let speech: SpeechService
        let harness: FakeHarnessAdapter
        let clock: ManualRemoteTurnClock
    }

    private func makeRig(remote: Bool = false, sleepCenters: AppState.SleepCenters? = nil) async throws -> Rig {
        if remote {
            env.tearDown()
            env = try AppStateTestEnvironment(config: Self.config(projectDir: projectDir.path, remote: true))
        }
        let hotKeys = FakeHotKeys()
        let controller = ControllerService()
        let engine = ScriptedSpeechEngine()
        let speech = SpeechService(engine: engine)
        let harness = FakeHarnessAdapter()
        let clock = ManualRemoteTurnClock()
        let app = env.makeAppState(controller: controller,
                                   shortcuts: AppStateTestEnvironment.makeShortcutService(registrar: hotKeys),
                                   speech: speech, harness: harness, clock: clock, sleepCenters: sleepCenters)
        controller.simulateConnect()
        await settle(until: app.status == .idle)
        return Rig(app: app, hotKeys: hotKeys, controller: controller, engine: engine, speech: speech,
                   harness: harness, clock: clock)
    }

    private func press(_ rig: Rig, _ pressed: Bool, _ shortcut: RecordedShortcut = talk) -> Bool {
        let keyCode = ShortcutKeys.macKeyCode(forCode: shortcut.key) ?? -1
        return rig.hotKeys.fire(keyCode: keyCode, modifiers: shortcut.modifiers, pressed: pressed)
    }

    private func keyDown(_ keyCode: Int, _ modifiers: [String]) -> ShortcutRecorder.Event {
        .keyDown(keyCode: UInt16(keyCode), modifiers: modifiers, isRepeat: false)
    }

    // MARK: - Holds

    func testAHeldShortcutTalksAndItsReleaseSends() async throws {
        let rig = try await makeRig()
        XCTAssertEqual(rig.app.shortcuts.registeredIDs, ["shortcut-1"],
                       "only the shortcut with an action is taken from other apps")
        rig.engine.finalTranscript = "Run the tests"
        XCTAssertTrue(press(rig, true))
        await settle(until: rig.speech.isListening)
        XCTAssertTrue(rig.app.isPTTActive)
        XCTAssertTrue(press(rig, false))
        await settle(until: rig.harness.calls.contains(.send("Run the tests")))
        await settle(until: !rig.app.activity.isEmpty)
        XCTAssertEqual(rig.app.activity.map(\.line), ["⌃⌥P · Talk → sent \"Run the tests\" to Claude Code"],
                       "the feed names an unnamed shortcut by its label")
    }

    func testTheFeedNamesANamedShortcutByItsName() async throws {
        let rig = try await makeRig()
        rig.app.renameShortcut(Self.talk.id, to: "  Walkie  ")
        XCTAssertEqual(rig.app.configStore.config.keyboardShortcuts.first?.name, "Walkie", "trimmed by the core")
        rig.engine.finalTranscript = "Hello"
        _ = press(rig, true)
        await settle(until: rig.speech.isListening)
        _ = press(rig, false)
        await settle(until: !rig.app.activity.isEmpty)
        XCTAssertEqual(rig.app.activity.first?.line, "Walkie · Talk → sent \"Hello\" to Claude Code")
    }

    func testAPadDisconnectKeepsAShortcutHold() async throws {
        let rig = try await makeRig()
        _ = press(rig, true)
        await settle(until: rig.speech.isListening)
        rig.controller.simulateDisconnect()
        XCTAssertTrue(rig.app.isPTTActive, "the pad leaving has nothing to do with the keyboard")
    }

    func testRemovingAHeldShortcutReleasesItAndLetsItsKeysGo() async throws {
        let rig = try await makeRig()
        _ = press(rig, true)
        await settle(until: rig.speech.isListening)
        rig.app.removeShortcut(Self.talk.id)
        XCTAssertFalse(rig.app.isPTTActive, "the hold ended")
        XCTAssertEqual(rig.app.configStore.config.keyboardShortcuts.map(\.id), ["shortcut-2"])
        XCTAssertNil(rig.app.configStore.config.deviceMappings[DeviceProfile.shortcutsID]?[Self.talk.id])
        XCTAssertTrue(rig.app.shortcuts.registeredIDs.isEmpty)
        XCTAssertEqual(rig.app.shortcuts.removedLabel, "⌃⌥P")
        XCTAssertEqual(ViewLogic.shortcutCard(label: "⌃⌥P", name: nil).removed, "Removed ⌃⌥P.")
    }

    func testSleepReleasesAHeldShortcut() async throws {
        let rig = try await makeRig()
        _ = press(rig, true)
        await settle(until: rig.speech.isListening)
        rig.app.releaseHeldKeys()
        XCTAssertFalse(rig.app.isPTTActive)
    }

    func testAScreenLockReleasesAHeldShortcut() async throws {
        let centers = AppState.SleepCenters(workspace: NotificationCenter(), distributed: NotificationCenter())
        let rig = try await makeRig(sleepCenters: centers)
        _ = press(rig, true)
        await settle(until: rig.speech.isListening)
        XCTAssertTrue(rig.app.isPTTActive)
        centers.distributed.post(name: AppState.screenLockedNotification, object: nil)
        await settle(until: !rig.app.isPTTActive)
        XCTAssertFalse(rig.app.isPTTActive, "the lock ends the hold, so the microphone stops")
        // The press after unlocking starts a fresh hold.
        _ = press(rig, false)
        XCTAssertTrue(press(rig, true))
        await settle(until: rig.app.isPTTActive)
    }

    func testTheSwitchOffLetsEveryShortcutGo() async throws {
        let rig = try await makeRig()
        rig.app.configStore.config.keyboardShortcutsEnabled = false
        await settle(until: rig.app.shortcuts.registeredIDs.isEmpty)
        XCTAssertEqual(rig.app.shortcutClaim(Self.talk), "off")
        rig.app.configStore.config.keyboardShortcutsEnabled = true
        await settle(until: rig.app.shortcuts.registeredIDs == ["shortcut-1"])
        XCTAssertEqual(rig.app.shortcutClaim(Self.talk), "on")
        XCTAssertEqual(rig.app.shortcutClaim(Self.spare), "notMapped")
    }

    func testATakenShortcutSaysSo() async throws {
        let hotKeys = FakeHotKeys()
        hotKeys.results[UInt32(kVK_ANSI_P)] = .taken
        let app = env.makeAppState(shortcuts: AppStateTestEnvironment.makeShortcutService(registrar: hotKeys))
        XCTAssertEqual(app.shortcutClaim(Self.talk), "taken")
        XCTAssertEqual(ViewLogic.shortcutStatus(claim: app.shortcutClaim(Self.talk), label: "⌃⌥P", trigger: nil,
                                                platform: "macos", winChord: false)?.text,
                       "Couldn't claim ⌃⌥P: another app uses it.")
    }

    // MARK: - Test mode

    func testTestModeClaimsEveryShortcutAndReportsWithoutStartingAnything() async throws {
        let rig = try await makeRig()
        rig.app.setButtonsTestMode(true)
        XCTAssertEqual(rig.app.shortcuts.registeredIDs, ["shortcut-1", "shortcut-2"],
                       "an unmapped shortcut lights in test mode")
        _ = press(rig, true)
        XCTAssertEqual(rig.app.lastTestPress?.profileID, DeviceProfile.shortcutsID)
        XCTAssertEqual(rig.app.lastTestPress?.control, Self.talk.id)
        XCTAssertFalse(rig.app.isPTTActive)
        XCTAssertTrue(ViewLogic.isTestHeld(profileID: DeviceProfile.shortcutsID, control: Self.talk.id,
                                           activeProfileID: DeviceProfile.dualSenseID,
                                           down: rig.app.buttonsTestMode?.down ?? []))
        _ = press(rig, false)
        rig.app.setButtonsTestMode(false)
        XCTAssertEqual(rig.app.shortcuts.registeredIDs, ["shortcut-1"])
        XCTAssertTrue(rig.app.activity.isEmpty)
    }

    // MARK: - Recording

    func testRecordingEndsTestModeLetsTheKeysGoAndSavesTheChord() async throws {
        let rig = try await makeRig()
        rig.app.setButtonsTestMode(true)
        rig.app.beginShortcutRecording()
        XCTAssertNil(rig.app.buttonsTestMode)
        XCTAssertTrue(rig.app.shortcuts.isRecording)
        XCTAssertTrue(rig.app.shortcuts.registeredIDs.isEmpty, "the chord must reach the window")
        XCTAssertTrue(rig.app.shortcuts.wantsKeys)

        XCTAssertTrue(rig.app.handleShortcutKey(.flagsChanged(modifiers: ["ctrl", "alt"])))
        XCTAssertEqual(rig.app.shortcuts.preview, ["ctrl", "alt"])
        XCTAssertTrue(rig.app.handleShortcutKey(keyDown(kVK_ANSI_K, ["ctrl", "alt"])))
        let list = rig.app.configStore.config.keyboardShortcuts
        XCTAssertEqual(list.map(\.id), ["shortcut-1", "shortcut-2", "shortcut-3"], "the counter's next id")
        XCTAssertEqual(list.last?.chord, CoreBridge.Chord(modifiers: ["ctrl", "alt"], key: "KeyK"))
        XCTAssertFalse(rig.app.shortcuts.isRecording)
        XCTAssertEqual(rig.app.editorRequest?.profileID, DeviceProfile.shortcutsID)
        XCTAssertEqual(rig.app.editorRequest?.controlID, "shortcut-3", "the new shortcut is selected")
        XCTAssertEqual(rig.app.shortcuts.registeredIDs, ["shortcut-1"], "a new shortcut has no action yet")
        XCTAssertEqual(rig.app.shortcutClaim(list[2]), "notMapped")
        // K's release is still the recorder's, then the window's again.
        XCTAssertTrue(rig.app.handleShortcutKey(.keyUp(keyCode: UInt16(kVK_ANSI_K), modifiers: ["ctrl", "alt"])))
        XCTAssertTrue(rig.app.handleShortcutKey(.flagsChanged(modifiers: [])))
        XCTAssertFalse(rig.app.handleShortcutKey(keyDown(kVK_ANSI_D, ["meta"])))
    }

    func testARefusalKeepsRecordingWithTheCoreWords() async throws {
        let rig = try await makeRig()
        rig.app.beginShortcutRecording()
        rig.app.handleShortcutKey(keyDown(kVK_ANSI_C, ["meta"]))
        XCTAssertTrue(rig.app.shortcuts.isRecording)
        XCTAssertEqual(rig.app.shortcuts.refusal, "⌘C is Copy in every app. Pick another.")
        XCTAssertEqual(rig.app.configStore.config.keyboardShortcuts.count, 2)
        let bar = ViewLogic.shortcutBar(platform: "macos", count: 2, recording: true,
                                        refusal: rig.app.shortcuts.refusal, caution: nil, waited: false,
                                        available: true, secureInput: false)
        XCTAssertEqual(bar.alert, "⌘C is Copy in every app. Pick another.")
        // A duplicate is refused by name.
        rig.app.handleShortcutKey(.keyUp(keyCode: UInt16(kVK_ANSI_C), modifiers: []))
        rig.app.handleShortcutKey(.flagsChanged(modifiers: []))
        rig.app.handleShortcutKey(keyDown(kVK_ANSI_O, ["ctrl", "alt"]))
        XCTAssertEqual(rig.app.shortcuts.refusal, "⌃⌥O is already recorded as “Spare”.")
    }

    func testAnAllowedChordWithACautionShowsItOnceRecordingEnds() async throws {
        let rig = try await makeRig()
        rig.app.beginShortcutRecording()
        rig.app.handleShortcutKey(keyDown(kVK_ANSI_J, ["meta"]))
        XCTAssertEqual(rig.app.shortcuts.caution, "Many apps use ⌘J. While PowerUp holds it, they won't get it.")
        XCTAssertFalse(rig.app.shortcuts.isRecording)
    }

    func testRecordAgainKeepsTheIdNameAndAction() async throws {
        let rig = try await makeRig()
        rig.app.beginShortcutRecording(rerecording: Self.talk.id)
        rig.app.handleShortcutKey(keyDown(kVK_ANSI_L, ["ctrl", "meta"]))
        let talk = try XCTUnwrap(rig.app.configStore.config.keyboardShortcuts.first)
        XCTAssertEqual(talk.id, Self.talk.id)
        XCTAssertEqual(talk.key, "KeyL")
        XCTAssertEqual(talk.generation, 2)
        XCTAssertEqual(rig.app.configStore.config.action(onProfile: DeviceProfile.shortcutsID, control: talk.id),
                       .pushToTalk)
        XCTAssertEqual(rig.hotKeys.registered.map(\.keyCode), [UInt32(kVK_ANSI_L)])
    }

    func testEscapeTheDrawerAndLosingFocusEndRecording() async throws {
        let rig = try await makeRig()
        rig.app.beginShortcutRecording()
        rig.app.handleShortcutKey(keyDown(kVK_Escape, []))
        XCTAssertFalse(rig.app.shortcuts.isRecording)
        XCTAssertEqual(rig.app.shortcuts.registeredIDs, ["shortcut-1"], "the shortcuts are held again")

        rig.app.beginShortcutRecording()
        rig.app.openSettings(.devices)
        XCTAssertFalse(rig.app.shortcuts.isRecording)

        rig.app.closeSettings()
        rig.app.beginShortcutRecording()
        rig.app.handleShortcutKey(keyDown(kVK_ANSI_C, ["meta"]))
        rig.app.windowResignedKey()
        XCTAssertFalse(rig.app.shortcuts.isRecording)
        XCTAssertFalse(rig.app.shortcuts.wantsKeys, "keys let go in another app are not waited for")
    }

    func testNothingArrivingForThreeSecondsShowsTheHint() async throws {
        let rig = try await makeRig()
        rig.app.beginShortcutRecording()
        rig.clock.advance(by: 2.9)
        XCTAssertFalse(rig.app.shortcuts.waited)
        rig.clock.advance(by: 0.2)
        XCTAssertTrue(rig.app.shortcuts.waited)
        rig.app.handleShortcutKey(keyDown(kVK_ANSI_C, ["meta"]))
        XCTAssertFalse(rig.app.shortcuts.waited, "a refusal clears it")
    }

    func testTwelveShortcutsIsTheMost() async throws {
        let rig = try await makeRig()
        rig.app.configStore.config.keyboardShortcuts = (1...12).map {
            RecordedShortcut(id: "shortcut-\($0)", name: nil, modifiers: ["ctrl", "meta"],
                             key: ShortcutKeys.table[$0].code)
        }
        rig.app.beginShortcutRecording()
        XCTAssertFalse(rig.app.shortcuts.isRecording, "Record Shortcut is disabled with twelve")
    }

    // MARK: - Remote typing

    func testRemoteTypingWaitsUntilTheShortcutsModifiersAreUp() async throws {
        let rig = try await makeRig(remote: true)
        var held = true
        rig.app.modifierKeysHeld = { held }
        rig.engine.finalTranscript = "Fix it"
        _ = press(rig, true)
        await settle(until: rig.speech.isListening)
        _ = press(rig, false)
        await settle(until: !rig.app.isPTTActive && !rig.speech.isListening)
        for _ in 0..<20 { await Task.yield() }
        XCTAssertTrue(env.injector.calls.isEmpty, "⌃⌥ is still down")
        held = false
        rig.clock.advance(by: 0.05)
        await settle(until: !env.injector.calls.isEmpty)
        XCTAssertEqual(env.injector.calls.first, .text("Fix it", submit: true))
    }

    // MARK: - The chip

    func testTheShortcutsChipFollowsTheSwitchAndTheActions() throws {
        let controller = ControllerService()
        var config = Self.config(projectDir: projectDir.path)
        func chip() -> ViewLogic.DeviceChip? {
            EditorProfiles(controller: controller, config: config, picked: DeviceProfile.shortcutsID)
                .chips.first { $0.id == DeviceProfile.shortcutsID }
        }
        XCTAssertEqual(chip()?.label, "Keyboard", "the `shortcuts` chip is the Keyboard (DESIGN v2.75)")
        XCTAssertEqual(chip()?.status, "On")
        XCTAssertEqual(chip()?.selected, true)
        let profile = EditorProfiles(controller: controller, config: config, picked: DeviceProfile.shortcutsID).profile
        XCTAssertEqual(profile.id, DeviceProfile.shortcutsID)
        XCTAssertEqual(profile.controls.map(\.displayName), ["⌃⌥P", "Spare"])

        config.deviceMappings[DeviceProfile.shortcutsID] = nil
        XCTAssertEqual(chip()?.status, "Not set up")
        config.keyboardShortcutsEnabled = false
        XCTAssertEqual(chip()?.status, "Off")
        XCTAssertEqual(ViewLogic.profileOff(profileID: DeviceProfile.shortcutsID, off: true, unavailable: false)?.button,
                       "Turn On")
    }

    func testShowShortcutsClosesTheDrawerAndPicksTheChip() async throws {
        let rig = try await makeRig()
        rig.app.openSettings(.devices)
        rig.app.showShortcuts()
        XCTAssertNil(rig.app.shownSection)
        XCTAssertEqual(rig.app.editorRequest?.profileID, DeviceProfile.shortcutsID)
        let editor = ButtonsEditorState()
        editor.apply(rig.app.editorRequest)
        XCTAssertEqual(editor.pickedProfileID, DeviceProfile.shortcutsID)
        editor.pick(DeviceProfile.dualSenseID)
        editor.apply(rig.app.editorRequest)
        XCTAssertEqual(editor.pickedProfileID, DeviceProfile.dualSenseID, "one ask picks once")
    }
}
