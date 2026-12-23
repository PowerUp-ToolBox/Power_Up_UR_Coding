import XCTest
@testable import PowerUp

/// The macOS light-bar gate (#203, DESIGN v2.18): from macOS 27.2 an app's
/// light-bar writes never reach the DualSense (spike S1), so the adapter
/// stops sending them. The recorder still sees every request, which keeps
/// the status-to-color tests identical on every OS.
@MainActor
final class ControllerLightBarGateTests: XCTestCase {

    private func version(_ major: Int, _ minor: Int, _ patch: Int = 0) -> OperatingSystemVersion {
        OperatingSystemVersion(majorVersion: major, minorVersion: minor, patchVersion: patch)
    }

    func testTheLightBarWorksBeforeMacOS27Point2() {
        XCTAssertTrue(ControllerService.lightBarWorks(on: version(14, 2)))
        XCTAssertTrue(ControllerService.lightBarWorks(on: version(15, 7, 3)))
        XCTAssertTrue(ControllerService.lightBarWorks(on: version(26, 4)))
        XCTAssertTrue(ControllerService.lightBarWorks(on: version(27, 0)))
        XCTAssertTrue(ControllerService.lightBarWorks(on: version(27, 1, 9)))
    }

    func testTheLightBarIsDroppedFromMacOS27Point2On() {
        XCTAssertFalse(ControllerService.lightBarWorks(on: version(27, 2)))
        XCTAssertFalse(ControllerService.lightBarWorks(on: version(27, 2, 1)))
        XCTAssertFalse(ControllerService.lightBarWorks(on: version(27, 5)))
        XCTAssertFalse(ControllerService.lightBarWorks(on: version(28, 0)))
    }

    func testThisMacFollowsTheGate() {
        let here = ProcessInfo.processInfo.operatingSystemVersion
        XCTAssertEqual(ControllerService.lightBarWorksOnThisMac,
                       ControllerService.lightBarWorks(on: here))
    }

    func testTheRecorderSeesLightRequestsWhateverTheGate() {
        let controller = ControllerService()
        controller.recordsOutput = true
        controller.simulateConnect(name: "Test Pad", isDualSense: true)

        controller.setLight(r: 0.0, g: 1.0, b: 0.2)

        XCTAssertEqual(controller.recordedOutput.last, .light(r: 0.0, g: 1.0, b: 0.2))
    }
}
