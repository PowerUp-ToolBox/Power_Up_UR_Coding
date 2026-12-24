import XCTest
import SwiftUI
import AppKit
import GameController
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
}
