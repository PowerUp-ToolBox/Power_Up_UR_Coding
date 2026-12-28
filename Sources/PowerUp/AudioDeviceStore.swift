import Foundation
import CoreAudio
import AudioToolbox
import AVFoundation
import os

/// One audio device as the pickers and the routing code see it. `id` is the
/// transient CoreAudio object id (valid until unplug); `uid` is the stable
/// identity that gets persisted in config and survives reconnects.
struct AudioDevice: Identifiable, Equatable {
    let id: AudioDeviceID
    let uid: String
    let name: String
    let inputChannels: Int
    let outputChannels: Int

    var hasInput: Bool { inputChannels > 0 }
    var hasOutput: Bool { outputChannels > 0 }
}

/// Enumerates the Mac's audio devices and tracks hot-plug changes, so STT can
/// record from a chosen microphone and TTS can speak through a chosen output.
/// Devices are remembered by UID; resolution back to a live `AudioDeviceID`
/// happens at use time, which is what makes unplug-fallback and auto-restore
/// automatic — a missing UID simply resolves to nil and callers use the
/// system default.
@MainActor
final class AudioDeviceStore: ObservableObject {
    @Published private(set) var inputDevices: [AudioDevice] = []
    @Published private(set) var outputDevices: [AudioDevice] = []
    /// The system's default input device now: what an Input pick of System
    /// Default (or a pick that is unplugged) listens on. Followed live, so
    /// the input level meter moves with it (DESIGN v2.53).
    @Published private(set) var defaultInputDeviceID: AudioDeviceID?

    /// Fired after the device lists change (hot-plug), lists already updated.
    var onDevicesChanged: (() -> Void)?

    /// True once `start()` has run (readable so tests can prove it never did).
    private(set) var didStart = false
    private var listenerBlock: AudioObjectPropertyListenerBlock?
    private var defaultInputListenerBlock: AudioObjectPropertyListenerBlock?

    func start() {
        guard !didStart else { return }
        didStart = true
        refresh()

        // The hardware property listener fires on its dispatch queue; hop to
        // the main actor before touching published state.
        var address = Self.address(kAudioHardwarePropertyDevices)
        let block: AudioObjectPropertyListenerBlock = { _, _ in
            Task { @MainActor [weak self] in
                self?.devicesChanged(to: Self.allDevices(),
                                     defaultInputID: Self.systemDefaultInputDeviceID())
            }
        }
        listenerBlock = block
        AudioObjectAddPropertyListenerBlock(
            AudioObjectID(kAudioObjectSystemObject), &address, DispatchQueue.main, block)

        // A new default input (picked in System Settings, or a mic plugged
        // in that macOS makes the default) changes no device list.
        var defaultAddress = Self.address(kAudioHardwarePropertyDefaultInputDevice)
        let defaultBlock: AudioObjectPropertyListenerBlock = { _, _ in
            Task { @MainActor [weak self] in
                self?.defaultInputDeviceID = Self.systemDefaultInputDeviceID()
            }
        }
        defaultInputListenerBlock = defaultBlock
        AudioObjectAddPropertyListenerBlock(
            AudioObjectID(kAudioObjectSystemObject), &defaultAddress, DispatchQueue.main,
            defaultBlock)
    }

    /// Live id for a remembered input UID; nil when unset or not connected.
    func inputDeviceID(forUID uid: String?) -> AudioDeviceID? {
        guard let uid else { return nil }
        return inputDevices.first { $0.uid == uid }?.id
    }

    /// Live id for a remembered output UID; nil when unset or not connected.
    func outputDeviceID(forUID uid: String?) -> AudioDeviceID? {
        guard let uid else { return nil }
        return outputDevices.first { $0.uid == uid }?.id
    }

    /// The input device a pick of `uid` listens on now: the picked device
    /// while it is connected, else the system default (as dictation falls
    /// back). The input level meter runs on it, so a new default moves it.
    func resolvedInputDeviceID(forUID uid: String?) -> AudioDeviceID? {
        inputDeviceID(forUID: uid) ?? defaultInputDeviceID
    }

    func inputDevice(forUID uid: String?) -> AudioDevice? {
        guard let uid else { return nil }
        return inputDevices.first { $0.uid == uid }
    }

    func outputDevice(forUID uid: String?) -> AudioDevice? {
        guard let uid else { return nil }
        return outputDevices.first { $0.uid == uid }
    }

    // MARK: - Test hooks (#123)

    /// Test hook: what `start()`'s first enumeration would find. Replaces the
    /// lists without firing `onDevicesChanged` (start fires none) and without
    /// starting the CoreAudio listener, so `didStart` stays false.
    func simulateDevices(_ devices: [AudioDevice], defaultInputID: AudioDeviceID? = nil) {
        apply(devices, defaultInputID: defaultInputID)
    }

    /// Test hook: a hot-plug. Runs the exact path the CoreAudio listener
    /// runs — the lists are replaced, then `onDevicesChanged` fires.
    func simulateHotPlug(_ devices: [AudioDevice], defaultInputID: AudioDeviceID? = nil) {
        devicesChanged(to: devices, defaultInputID: defaultInputID)
    }

    /// Test hook: the system's default input changed, with no hot-plug.
    func simulateDefaultInputChange(to deviceID: AudioDeviceID?) {
        defaultInputDeviceID = deviceID
    }

    // MARK: - Enumeration

    private func refresh() {
        apply(Self.allDevices(), defaultInputID: Self.systemDefaultInputDeviceID())
    }

    /// The hot-plug path: lists first, then the change callback.
    private func devicesChanged(to devices: [AudioDevice], defaultInputID: AudioDeviceID?) {
        apply(devices, defaultInputID: defaultInputID)
        onDevicesChanged?()
    }

    private func apply(_ devices: [AudioDevice], defaultInputID: AudioDeviceID?) {
        inputDevices = devices.filter(\.hasInput)
        outputDevices = devices.filter(\.hasOutput)
        defaultInputDeviceID = defaultInputID
    }

    /// The system's current default input device id (what the engine uses
    /// when no override is set). Used to restore the default after a routed
    /// session, so an override never sticks past its welcome.
    nonisolated static func systemDefaultInputDeviceID() -> AudioDeviceID? {
        var deviceID = AudioDeviceID(0)
        var size = UInt32(MemoryLayout<AudioDeviceID>.size)
        var address = address(kAudioHardwarePropertyDefaultInputDevice)
        let status = AudioObjectGetPropertyData(
            AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &deviceID)
        return status == noErr && deviceID != 0 ? deviceID : nil
    }

    private nonisolated static func allDevices() -> [AudioDevice] {
        var address = address(kAudioHardwarePropertyDevices)
        var size = UInt32(0)
        guard AudioObjectGetPropertyDataSize(
            AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size) == noErr,
            size > 0 else { return [] }

        let count = Int(size) / MemoryLayout<AudioDeviceID>.size
        var ids = [AudioDeviceID](repeating: 0, count: count)
        guard AudioObjectGetPropertyData(
            AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &ids) == noErr
        else { return [] }

        return ids.compactMap { id in
            guard let uid = stringProperty(of: id, kAudioDevicePropertyDeviceUID),
                  !uid.isEmpty else { return nil }
            let name = stringProperty(of: id, kAudioObjectPropertyName) ?? uid
            return AudioDevice(
                id: id,
                uid: uid,
                name: name,
                inputChannels: channelCount(of: id, scope: kAudioObjectPropertyScopeInput),
                outputChannels: channelCount(of: id, scope: kAudioObjectPropertyScopeOutput))
        }
    }

    private nonisolated static func stringProperty(
        of deviceID: AudioDeviceID, _ selector: AudioObjectPropertySelector
    ) -> String? {
        var address = address(selector)
        var size = UInt32(MemoryLayout<CFString?>.size)
        var value: CFString?
        let status = withUnsafeMutablePointer(to: &value) { pointer in
            AudioObjectGetPropertyData(deviceID, &address, 0, nil, &size, pointer)
        }
        guard status == noErr, let value else { return nil }
        return value as String
    }

    private nonisolated static func channelCount(
        of deviceID: AudioDeviceID, scope: AudioObjectPropertyScope
    ) -> Int {
        var address = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyStreamConfiguration,
            mScope: scope,
            mElement: kAudioObjectPropertyElementMain)
        var size = UInt32(0)
        guard AudioObjectGetPropertyDataSize(deviceID, &address, 0, nil, &size) == noErr,
              size > 0 else { return 0 }

        let listPointer = UnsafeMutableRawPointer.allocate(
            byteCount: Int(size), alignment: MemoryLayout<AudioBufferList>.alignment)
        defer { listPointer.deallocate() }
        guard AudioObjectGetPropertyData(deviceID, &address, 0, nil, &size, listPointer) == noErr
        else { return 0 }

        let list = listPointer.assumingMemoryBound(to: AudioBufferList.self)
        let buffers = UnsafeMutableAudioBufferListPointer(list)
        return buffers.reduce(0) { $0 + Int($1.mNumberChannels) }
    }

    private nonisolated static func address(
        _ selector: AudioObjectPropertySelector
    ) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress(
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain)
    }
}

/// Pure availability tracker behind the "your chosen device came / went"
/// transcript announcements. Kept free of CoreAudio so it's testable: feed it
/// the configured UID and whether that UID is currently present, get back the
/// transition to announce (if any). Changing the configured UID rebaselines
/// silently — picking a device is not an event worth announcing.
struct AudioAvailabilityTracker {
    enum Transition: Equatable {
        case becameUnavailable
        case becameAvailable
    }

    private var lastUID: String?
    private var lastAvailable = true

    mutating func check(configuredUID: String?, isAvailable: Bool) -> Transition? {
        defer {
            lastUID = configuredUID
            lastAvailable = isAvailable
        }
        // Nothing configured → system default is always "available"; a change
        // of selection rebaselines without announcing.
        guard let configuredUID, configuredUID == lastUID else { return nil }
        if lastAvailable && !isAvailable { return .becameUnavailable }
        if !lastAvailable && isAvailable { return .becameAvailable }
        return nil
    }
}

// MARK: - Input level meter (DESIGN v2.53)

/// The microphone's answer to "may PowerUp listen?", as the input level
/// meter reads it. Reading it never prompts.
enum MicrophoneAccess: Equatable {
    case notDetermined, authorized, denied
}

/// Where the input level meter's levels come from: the real microphone, or
/// a scripted one in tests. `start` calls `onRMS` with each buffer's RMS
/// level (0…1), from any thread, until `stop`; it never hands over samples.
protocol InputLevelSource: AnyObject {
    /// Microphone permission as it stands now; never prompts.
    var access: MicrophoneAccess { get }
    /// Asks for microphone access: the system prompt, the first time.
    func requestAccess() async -> Bool
    func start(inputDeviceID: AudioDeviceID?, onRMS: @escaping @Sendable (Float) -> Void) throws
    func stop()
}

/// Settings → Devices' input level meter (DESIGN v2.53). The view owns it:
/// it runs while the Devices tab is on screen (`start` / `stop`) and its
/// window shows (`setWindowVisible`), pauses while a dictation capture runs
/// (`setPaused`), and follows the Input pick (`start` again with the new
/// device, the system default resolved to its id so a new default moves
/// it). Each buffer becomes one RMS
/// level and is dropped: nothing is kept, transcribed or sent. It starts on
/// its own only when microphone access is already granted, so opening
/// Settings never pops the permission prompt; `requestAccess` (a button)
/// does.
@MainActor
final class InputLevelMeter: ObservableObject {
    /// The loudest RMS level (0…1) of the last moment; nil while stopped.
    @Published private(set) var level: Float?
    /// Why the meter can't run, in words for Settings.
    @Published private(set) var problem: String?
    @Published private(set) var access: MicrophoneAccess

    /// How often the bar is redrawn.
    static let refreshInterval: TimeInterval = 1.0 / 15.0

    private let source: InputLevelSource
    /// The loudest level since the last redraw, written from the audio
    /// thread.
    private let peak = OSAllocatedUnfairLock<Float>(initialState: 0)
    private var timer: Timer?
    private var wanted = false
    private var paused = false
    private var windowVisible = true
    private var deviceID: AudioDeviceID?
    /// The device the source runs on now (`.some(nil)`: the default).
    private var runningOn: AudioDeviceID??

    init(source: InputLevelSource? = nil) {
        let source = source ?? SystemInputLevelSource()
        self.source = source
        self.access = source.access
    }

    /// Whether the source is running now.
    var isRunning: Bool { runningOn != nil }

    /// Runs the meter on `inputDeviceID` (nil: the system default), or
    /// moves it there.
    func start(inputDeviceID: AudioDeviceID?) {
        wanted = true
        deviceID = inputDeviceID
        apply()
    }

    func stop() {
        wanted = false
        apply()
    }

    /// A dictation capture runs (true) or ended (false): the meter gives it
    /// the microphone and takes it back after.
    func setPaused(_ paused: Bool) {
        self.paused = paused
        apply()
    }

    /// The Settings window was minimized, covered or its app hidden
    /// (false), or is on screen again: the meter runs only while it shows.
    func setWindowVisible(_ visible: Bool) {
        windowVisible = visible
        apply()
    }

    /// The Check Microphone button: asks for access, then runs if granted.
    func requestAccess() async {
        _ = await source.requestAccess()
        apply()
    }

    /// Moves the loudest level since the last redraw into `level`. The
    /// timer calls it 15 times a second; tests call it directly.
    func publishPeak() {
        guard isRunning else { return }
        level = peak.withLock { value in
            defer { value = 0 }
            return value
        }
    }

    private func apply() {
        access = source.access
        let shouldRun = wanted && !paused && windowVisible && access == .authorized
        if access == .denied {
            problem = Self.deniedProblem
        } else if problem == Self.deniedProblem {
            problem = nil
        }
        if let running = runningOn, !shouldRun || running != deviceID {
            halt()
        }
        guard shouldRun, runningOn == nil else { return }
        peak.withLock { $0 = 0 }
        let peak = self.peak
        do {
            try source.start(inputDeviceID: deviceID) { rms in
                peak.withLock { $0 = max($0, rms) }
            }
        } catch {
            problem = "PowerUp couldn't open the Input microphone to check it."
            return
        }
        problem = nil
        runningOn = .some(deviceID)
        level = 0
        let timer = Timer(timeInterval: Self.refreshInterval, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.publishPeak()
            }
        }
        // Common modes: the bar keeps moving while a picker's menu is open.
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    private static let deniedProblem =
        "PowerUp isn't allowed to use the microphone. Turn it on in System Settings → Privacy & Security → Microphone."

    private func halt() {
        source.stop()
        runningOn = nil
        timer?.invalidate()
        timer = nil
        level = nil
    }
}

/// The real meter source: its own AVAudioEngine on the Input device, beside
/// SpeechService's. A fresh engine every start, so a device change or a
/// failed start never leaves a stale node behind.
private final class SystemInputLevelSource: InputLevelSource {
    private var engine: AVAudioEngine?

    var access: MicrophoneAccess {
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized: return .authorized
        case .notDetermined: return .notDetermined
        case .denied, .restricted: return .denied
        @unknown default: return .denied
        }
    }

    func requestAccess() async -> Bool {
        await AVCaptureDevice.requestAccess(for: .audio)
    }

    func start(inputDeviceID: AudioDeviceID?, onRMS: @escaping @Sendable (Float) -> Void) throws {
        stop()
        let engine = AVAudioEngine()
        let inputNode = engine.inputNode
        // The device is set before the format is read, as SpeechService's
        // applyInputDevice does: the format is the device's.
        if var deviceID = inputDeviceID ?? AudioDeviceStore.systemDefaultInputDeviceID(),
           let audioUnit = inputNode.audioUnit {
            AudioUnitSetProperty(audioUnit, kAudioOutputUnitProperty_CurrentDevice,
                                 kAudioUnitScope_Global, 0, &deviceID,
                                 UInt32(MemoryLayout<AudioDeviceID>.size))
        }
        let format = inputNode.outputFormat(forBus: 0)
        // No usable input leaves a 0 Hz / 0-channel format, and installTap
        // would raise an uncatchable NSException.
        guard format.sampleRate > 0, format.channelCount > 0 else {
            throw SpeechEngineStartFailure.noMicrophoneInput
        }
        // The realtime thread: one number per buffer, the samples dropped.
        inputNode.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in
            guard let channel = buffer.floatChannelData?[0] else { return }
            let count = Int(buffer.frameLength)
            guard count > 0 else { return }
            var sum: Float = 0
            for index in 0..<count where channel[index].isFinite {
                sum += channel[index] * channel[index]
            }
            onRMS(min(1, (sum / Float(count)).squareRoot()))
        }
        engine.prepare()
        do {
            try engine.start()
        } catch {
            inputNode.removeTap(onBus: 0)
            throw SpeechEngineStartFailure.audioEngineFailed
        }
        self.engine = engine
    }

    func stop() {
        guard let engine else { return }
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        self.engine = nil
    }
}
