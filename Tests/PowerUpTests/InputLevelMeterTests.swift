import XCTest
import CoreAudio
@testable import PowerUp

/// Settings → Devices' input level meter (DESIGN v2.53) against a scripted
/// source: when it runs, what it publishes, and that it never starts the
/// microphone without access already granted (so opening Settings never
/// pops the permission prompt).
@MainActor
final class InputLevelMeterTests: XCTestCase {

    /// A microphone that records what it was asked and hands the meter
    /// levels on demand.
    final class ScriptedSource: InputLevelSource {
        var access: MicrophoneAccess
        var grantsAccess = true
        var failsStart = false
        private(set) var starts: [AudioDeviceID?] = []
        private(set) var stops = 0
        private(set) var accessRequests = 0
        private var onRMS: (@Sendable (Float) -> Void)?

        init(access: MicrophoneAccess = .authorized) {
            self.access = access
        }

        func requestAccess() async -> Bool {
            accessRequests += 1
            access = grantsAccess ? .authorized : .denied
            return grantsAccess
        }

        func start(inputDeviceID: AudioDeviceID?, onRMS: @escaping @Sendable (Float) -> Void) throws {
            starts.append(inputDeviceID)
            if failsStart { throw SpeechEngineStartFailure.noMicrophoneInput }
            self.onRMS = onRMS
        }

        func stop() {
            stops += 1
            onRMS = nil
        }

        /// One buffer's level, as the audio thread reports it.
        func hear(_ rms: Float) {
            onRMS?(rms)
        }
    }

    func testStartPublishesTheLoudestLevelAndStopGoesIdle() {
        let source = ScriptedSource()
        let meter = InputLevelMeter(source: source)
        XCTAssertNil(meter.level, "not started: no level")

        meter.start(inputDeviceID: 42)
        XCTAssertEqual(source.starts, [42])
        XCTAssertTrue(meter.isRunning)
        source.hear(0.1)
        source.hear(0.4)
        source.hear(0.2)
        meter.publishPeak()
        XCTAssertEqual(meter.level, 0.4, "the loudest buffer since the last redraw")
        meter.publishPeak()
        XCTAssertEqual(meter.level, 0, "nothing heard since: silence")

        meter.stop()
        XCTAssertEqual(source.stops, 1)
        XCTAssertNil(meter.level)
        XCTAssertFalse(meter.isRunning)
        source.hear(0.9)
        meter.publishPeak()
        XCTAssertNil(meter.level, "a stopped meter publishes nothing")
    }

    func testPauseGivesTheMicrophoneToACaptureAndResumesOnTheSameDevice() {
        let source = ScriptedSource()
        let meter = InputLevelMeter(source: source)
        meter.start(inputDeviceID: 7)
        meter.setPaused(true)
        XCTAssertEqual(source.stops, 1)
        XCTAssertNil(meter.level)
        meter.start(inputDeviceID: 7)
        XCTAssertEqual(source.starts, [7], "paused: a restart waits")
        meter.setPaused(false)
        XCTAssertEqual(source.starts, [7, 7])
        XCTAssertTrue(meter.isRunning)
    }

    func testANewInputPickMovesTheMeter() {
        let source = ScriptedSource()
        let meter = InputLevelMeter(source: source)
        meter.start(inputDeviceID: nil)
        meter.start(inputDeviceID: nil)
        XCTAssertEqual(source.starts, [nil], "the same device: kept running")
        meter.start(inputDeviceID: 9)
        XCTAssertEqual(source.starts, [nil, 9])
        XCTAssertEqual(source.stops, 1)
    }

    /// System Default resolves to the default's id, so a new default (a
    /// mic plugged in, unplugged, or picked in System Settings) moves the
    /// meter to the microphone dictation would use.
    func testANewSystemDefaultMovesAMeterOnTheDefault() {
        let usbMic = AudioDevice(id: 5, uid: "usb-mic", name: "USB Mic",
                                 inputChannels: 1, outputChannels: 0)
        let builtIn = AudioDevice(id: 6, uid: "built-in", name: "MacBook Microphone",
                                  inputChannels: 1, outputChannels: 0)
        let devices = AudioDeviceStore()
        devices.simulateDevices([usbMic, builtIn], defaultInputID: 5)
        let source = ScriptedSource()
        let meter = InputLevelMeter(source: source)

        meter.start(inputDeviceID: devices.resolvedInputDeviceID(forUID: nil))
        XCTAssertEqual(source.starts, [5], "System Default: the default's id")

        devices.simulateDefaultInputChange(to: 6)
        meter.start(inputDeviceID: devices.resolvedInputDeviceID(forUID: nil))
        XCTAssertEqual(source.starts, [5, 6], "a new default moves it")
        XCTAssertEqual(source.stops, 1)

        // A pinned mic that unplugs falls back to the default, as dictation.
        meter.start(inputDeviceID: devices.resolvedInputDeviceID(forUID: "usb-mic"))
        XCTAssertEqual(source.starts, [5, 6, 5])
        devices.simulateHotPlug([builtIn], defaultInputID: 6)
        meter.start(inputDeviceID: devices.resolvedInputDeviceID(forUID: "usb-mic"))
        XCTAssertEqual(source.starts, [5, 6, 5, 6])
    }

    /// A minimized Settings window or a hidden app fires no onDisappear:
    /// the window's visibility stops the meter and showing it resumes.
    func testAHiddenWindowStopsTheMeterUntilItShowsAgain() {
        let source = ScriptedSource()
        let meter = InputLevelMeter(source: source)
        meter.start(inputDeviceID: 4)
        meter.setWindowVisible(false)
        XCTAssertFalse(meter.isRunning)
        XCTAssertEqual(source.stops, 1)
        XCTAssertNil(meter.level)
        meter.start(inputDeviceID: 4)
        XCTAssertEqual(source.starts, [4], "hidden: a restart waits")
        meter.setWindowVisible(true)
        XCTAssertEqual(source.starts, [4, 4])
        XCTAssertTrue(meter.isRunning)
    }

    func testAFailingSourceSaysWhy() {
        let source = ScriptedSource()
        source.failsStart = true
        let meter = InputLevelMeter(source: source)
        meter.start(inputDeviceID: nil)
        XCTAssertFalse(meter.isRunning)
        XCTAssertNotNil(meter.problem)
        XCTAssertNil(meter.level)
        source.failsStart = false
        meter.start(inputDeviceID: 3)
        XCTAssertTrue(meter.isRunning)
        XCTAssertNil(meter.problem, "a start that works clears it")
    }

    func testNoAccessYetNeverStartsTheMicrophoneUntilAsked() async {
        let source = ScriptedSource(access: .notDetermined)
        let meter = InputLevelMeter(source: source)
        meter.start(inputDeviceID: nil)
        XCTAssertTrue(source.starts.isEmpty, "opening the tab never prompts")
        XCTAssertEqual(meter.access, .notDetermined)
        XCTAssertNil(meter.problem)

        await meter.requestAccess()
        XCTAssertEqual(source.accessRequests, 1)
        XCTAssertEqual(source.starts, [nil], "granted: it runs")
        XCTAssertEqual(meter.access, .authorized)
    }

    func testDeniedAccessSaysSoAndNeverStarts() async {
        let source = ScriptedSource(access: .denied)
        let meter = InputLevelMeter(source: source)
        meter.start(inputDeviceID: nil)
        XCTAssertTrue(source.starts.isEmpty)
        XCTAssertEqual(meter.access, .denied)
        XCTAssertTrue(meter.problem?.contains("Privacy & Security") ?? false)

        let refused = ScriptedSource(access: .notDetermined)
        refused.grantsAccess = false
        let asked = InputLevelMeter(source: refused)
        asked.start(inputDeviceID: nil)
        await asked.requestAccess()
        XCTAssertTrue(refused.starts.isEmpty, "a refused prompt never starts it")
        XCTAssertEqual(asked.access, .denied)
    }
}
