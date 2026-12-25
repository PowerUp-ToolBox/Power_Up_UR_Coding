import XCTest
import SwiftUI
import AppKit
import GameController
import Carbon.HIToolbox
@testable import PowerUp

/// Renders the Device first window and two drawers offscreen into PNG files
/// (DESIGN v2.72, hand check K.2), through `AppStateTestEnvironment`: no
/// window is made, no app is launched, nothing is started. The pictures go
/// to the sandbox, which tearDown deletes, unless POWERUP_SNAPSHOT_DIR
/// names a folder to keep them in for a person to look at. The test checks
/// only that each picture came out at the window's size; the look is
/// checked by eye.
@MainActor
final class DeviceFirstSnapshotTests: XCTestCase {

    private var env: AppStateTestEnvironment!
    private var projectDir: URL!

    override func setUpWithError() throws {
        let sandbox = FileManager.default.temporaryDirectory
            .appendingPathComponent("powerup-snapshot-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: sandbox, withIntermediateDirectories: true)
        projectDir = sandbox.appendingPathComponent("my-app", isDirectory: true)
        try FileManager.default.createDirectory(at: projectDir, withIntermediateDirectories: true)

        var config = AppConfig.defaultConfig()
        config.listenerToken = "test-token"
        config.ttsEnabled = false
        config.projectDir = projectDir.path
        config.mapping[.square] = .sendPrompt("Run the tests and report the results")
        config.mapping[.options] = .none
        env = try AppStateTestEnvironment(config: config)
    }

    override func tearDownWithError() throws {
        env.tearDown()
        env = nil
        if let projectDir { try? FileManager.default.removeItem(at: projectDir.deletingLastPathComponent()) }
        projectDir = nil
    }

    private var outputDirectory: URL {
        if let dir = ProcessInfo.processInfo.environment["POWERUP_SNAPSHOT_DIR"], !dir.isEmpty {
            return URL(fileURLWithPath: dir, isDirectory: true)
        }
        return env.directory.appendingPathComponent("shots", isDirectory: true)
    }

    /// Draws `view` at `size` with no window and writes it as a PNG.
    @discardableResult
    private func render<V: View>(_ view: V, size: CGSize, name: String) throws -> NSBitmapImageRep {
        let host = NSHostingView(rootView: view.frame(width: size.width, height: size.height))
        host.frame = CGRect(origin: .zero, size: size)
        host.appearance = NSAppearance(named: .darkAqua)
        host.layoutSubtreeIfNeeded()
        // A turn of the run loop lets the first layout pass settle.
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        host.layoutSubtreeIfNeeded()
        let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let data = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
        try FileManager.default.createDirectory(at: outputDirectory, withIntermediateDirectories: true)
        try data.write(to: outputDirectory.appendingPathComponent("\(name).png"))
        return rep
    }

    func testTheWindowAndTwoDrawersRender() throws {
        _ = NSApplication.shared
        let controller = ControllerService()
        let app = env.makeAppState(controller: controller)
        app.reopenMainWindow = {}
        controller.simulateConnect()
        controller.simulateBattery(level: 0.8, state: .discharging)

        let size = CGSize(width: 1180, height: 760)
        let main = try render(MainView().environmentObjects(app), size: size, name: "main")
        XCTAssertEqual(main.size, size)

        let narrow = try render(MainView().environmentObjects(app), size: CGSize(width: 980, height: 640),
                                name: "main-980")
        XCTAssertEqual(narrow.size, CGSize(width: 980, height: 640))

        // Tall enough to show the whole aside without scrolling.
        try render(MainView().environmentObjects(app), size: CGSize(width: 1180, height: 1400), name: "main-tall")

        app.openSettings(.feedback)
        try render(MainView().environmentObjects(app), size: size, name: "drawer-feedback")
        app.openSettings(.plugins)
        try render(MainView().environmentObjects(app), size: size, name: "drawer-plugins")
        app.closeSettings()
        XCTAssertNil(app.shownSection)
        withExtendedLifetime(app) {}
    }

    /// The Shortcuts chip picked (DESIGN v2.74 E) with two recorded
    /// shortcuts, one given Push to Talk and one named with no action yet:
    /// the bar, the list of keycaps and the Selected button card's Shortcut
    /// fields; then recording with a refusal, and the Devices drawer's
    /// Keyboard Shortcuts group. Hot keys go to a fake registrar.
    func testTheShortcutsDeviceRenders() throws {
        _ = NSApplication.shared
        var config = env.makeConfigStore().config
        config.keyboardShortcuts = [
            RecordedShortcut(id: "shortcut-1", name: nil, modifiers: ["ctrl", "alt"], key: "KeyP"),
            RecordedShortcut(id: "shortcut-2", name: "Approve", modifiers: ["shift", "meta"], key: "KeyJ"),
        ]
        config.keyboardShortcutsNextID = 3
        config.setAction(.pushToTalk, onProfile: DeviceProfile.shortcutsID, control: "shortcut-1")
        let store = env.makeConfigStore()
        store.config = config
        let controller = ControllerService()
        let app = env.makeAppState(configStore: store, controller: controller)
        controller.simulateConnect()
        controller.simulateBattery(level: 0.8, state: .discharging)
        app.showShortcuts()

        let size = CGSize(width: 1180, height: 760)
        let main = try render(MainView().environmentObjects(app), size: size, name: "shortcuts")
        XCTAssertEqual(main.size, size)
        try render(MainView().environmentObjects(app), size: CGSize(width: 1180, height: 1100), name: "shortcuts-tall")

        app.beginShortcutRecording()
        app.handleShortcutKey(.keyDown(keyCode: UInt16(kVK_ANSI_C), modifiers: ["meta"], isRepeat: false))
        try render(MainView().environmentObjects(app), size: size, name: "shortcuts-recording")
        app.cancelShortcutRecording()

        app.openSettings(.devices)
        try render(MainView().environmentObjects(app), size: CGSize(width: 1180, height: 1600),
                   name: "drawer-devices-shortcuts")
        app.closeSettings()
        withExtendedLifetime(app) {}
    }

    /// Each built-in profile's picture (DESIGN v2.73) at the picture
    /// column's size: as drawn, with a control selected, and with controls
    /// that have no action (dashed, dimmed labels); the DualSense also with
    /// its light bar lit. The keys profile shows what macOS draws, F13–F20.
    func testEveryBuiltInPictureRendersInEachKeyState() throws {
        let size = CGSize(width: 582, height: 390)
        let picks = ["dualsense": ("cross", ["l2", "triangle"]), "xbox": ("a", ["lt", "y"]),
                     "generic-gamepad": ("button-1", ["left-trigger", "button-4"]),
                     "keyboard": ("f13", ["f14", "f19"]), "media-keys": ("play-pause", ["mute", "next-track"])]
        for id in DeviceProfile.builtInIDs {
            let picture = try XCTUnwrap(ProfilePicture.builtIn(forProfileID: id), id)
            let profile = try XCTUnwrap(DeviceProfile.builtIn(id: id), id)
            let controls = profile.controls.filter(\.isReachableOnMac)
            let (selected, unmapped) = try XCTUnwrap(picks[id], id)
            func view(selectedID: String?, none: Set<String>, light: Color = Theme.pictureLine) -> some View {
                DevicePictureView(picture: picture, controls: controls, selectedID: selectedID, lightBar: light,
                                  actionName: { _ in "Push to Talk" }, hasAction: { !none.contains($0.id) },
                                  select: { _ in })
                    .frame(maxWidth: 582, maxHeight: 390)
                    .padding(8)
                    .background(Theme.window)
            }
            for (state, picked, none) in [("plain", nil, Set<String>()), ("selected", selected, []),
                                          ("unmapped", nil, Set(unmapped))] as [(String, String?, Set<String>)] {
                let rep = try render(view(selectedID: picked, none: none), size: size, name: "pic-mac-\(id)-\(state)")
                XCTAssertEqual(rep.size, size)
            }
            if id == DeviceProfile.dualSenseID {
                try render(view(selectedID: nil, none: [], light: Theme.color(for: AppStatus.idle)), size: size,
                           name: "pic-mac-\(id)-light")
            }
        }
    }
}
