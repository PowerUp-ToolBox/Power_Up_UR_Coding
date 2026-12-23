import XCTest
import PowerUpCore

/// The uniffi bridge into the Rust core (stage 2.1): a value round-trips,
/// a core error arrives as a Swift error, and a core panic arrives as an
/// error instead of taking down the process.
final class CoreBridgeTests: XCTestCase {

    func testEchoRoundTripsText() throws {
        XCTAssertEqual(try probeEcho(text: "hello 世界"), "hello 世界")
    }

    func testACoreErrorArrivesAsASwiftError() {
        XCTAssertThrowsError(try probeFail(message: "no microphone")) { error in
            XCTAssertEqual(error as? CoreBridgeError, .Failed(message: "no microphone"))
        }
    }

    func testACorePanicArrivesAsAnError() {
        XCTAssertThrowsError(try probePanic(message: "boom")) { error in
            XCTAssertEqual(error as? CoreBridgeError, .Panicked(message: "boom"))
        }
    }

    /// The Buttons editor's test mode crosses as records (DESIGN v2.55 B).
    func testTheTestModeRuleAnswersThroughTheBridge() throws {
        let step = try testModeStep(state: CoreTestModeState(owner: nil, down: []), action: .pushToTalk,
                                    controlId: "r2", phase: .began, toggleCaptureActive: false)
        XCTAssertEqual(step.state, CoreTestModeState(owner: "r2", down: ["r2"]))
        XCTAssertEqual(step.report.controlId, "r2")
        XCTAssertEqual(step.report.effect, .beginCapture(mode: .send))
        let cancelled = try testModeStep(state: step.state, action: .pushToTalk, controlId: "l2",
                                         phase: .began, toggleCaptureActive: false)
        XCTAssertEqual(cancelled.state, CoreTestModeState(owner: nil, down: ["l2", "r2"]))
        XCTAssertEqual(cancelled.report.effect, .cancelCapture)
    }
}
