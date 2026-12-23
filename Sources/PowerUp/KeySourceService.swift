import Foundation
import CoreGraphics
import Carbon.HIToolbox

/// The keyboard profile's input source on macOS (DESIGN v2.21, v2.22): F13 to
/// F24 from any keyboard, pedal or macropad, delivered beside the Controller
/// slot. A session event tap that only listens sees the keys while any app is
/// in front; it never consumes them, and it is installed only while the
/// profile is on. The ⌘ shortcuts stay window-local in AppState's own key
/// monitor, untouched by this.
///
/// Key events become control phases through the core's key rule
/// (`keys::KeyState`): autorepeat, duplicate downs and ⌘/⌃/⌥ presses are
/// ignored, so one hold of F13 is one capture.
@MainActor
final class KeySourceService: ObservableObject {

    /// Where the keyboard profile stands, for Settings → Devices.
    enum Status: Equatable {
        /// The profile is off; no tap is installed.
        case off
        /// The profile is on but macOS has not granted Input Monitoring, so
        /// no tap could be installed. Settings explains and offers the prompt.
        case needsPermission
        /// The tap is installed and listening.
        case listening
        /// The profile is on and permitted, but the tap could not be created.
        case unavailable
    }

    @Published private(set) var status: Status = .off

    /// A press or release of a keyboard-profile key, as (profile id, control
    /// id, phase): `("keyboard", "f13", .began)`.
    var onKeyPhase: ((String, String, ControlPhase) -> Void)?

    private let tap: any KeyEventTapping
    private let access: any InputMonitoringAccess
    private var keyState = CoreBridge.KeyState()
    private var wantsOn = false

    /// nil means the real thing: a listen-only session tap and the system's
    /// Input Monitoring check. Tests pass a fake tap.
    init(tap: (any KeyEventTapping)? = nil, access: (any InputMonitoringAccess)? = nil) {
        self.tap = tap ?? SessionKeyTap()
        self.access = access ?? SystemInputMonitoringAccess()
    }

    /// Turns the profile on or off. On installs the tap when Input Monitoring
    /// is granted and otherwise waits in `.needsPermission` without prompting;
    /// off removes the tap and releases any key still held.
    func setEnabled(_ enabled: Bool) {
        wantsOn = enabled
        if enabled {
            installIfPermitted()
        } else {
            stop()
            status = .off
        }
    }

    /// Asks macOS for Input Monitoring (the one prompt, shown only after the
    /// person read Settings' explanation and clicked), then installs the tap
    /// if it was granted. macOS often grants only after a relaunch; the status
    /// stays `.needsPermission` until then.
    func requestPermission() {
        guard wantsOn else { return }
        _ = access.request()
        installIfPermitted()
    }

    /// Re-checks a permission granted in System Settings while the app ran.
    func refreshPermission() {
        guard wantsOn, status == .needsPermission else { return }
        installIfPermitted()
    }

    private func installIfPermitted() {
        guard !tap.isInstalled else {
            status = .listening
            return
        }
        guard access.isGranted() else {
            status = .needsPermission
            return
        }
        let installed = tap.install { [weak self] event in
            self?.receive(event)
        }
        status = installed ? .listening : .unavailable
    }

    private func stop() {
        if tap.isInstalled { tap.remove() }
        releaseHeldKeys()
    }

    private func receive(_ event: KeyTapEvent) {
        switch event {
        case .key(let keyCode, let down, let isRepeat, let hasCommandModifier):
            guard let control = Self.keyboardControl(forKeyCode: keyCode) else { return }
            let step = CoreBridge.keyStep(
                profileID: DeviceProfile.keyboardID, state: keyState,
                event: CoreBridge.KeyEvent(key: control, down: down, isRepeat: isRepeat,
                                           hasCommandModifier: hasCommandModifier))
            keyState = step.state
            if let phase = step.phase {
                onKeyPhase?(DeviceProfile.keyboardID, phase.control, phase.phase)
            }
        case .disabled:
            // macOS turned the tap off (a slow callback, or secure input).
            // Releases may have been missed meanwhile, so a held key is let
            // go rather than left owning a capture; then listening resumes.
            releaseHeldKeys()
            if wantsOn { tap.reenable() }
        }
    }

    private func releaseHeldKeys() {
        let held = CoreBridge.keyReleaseAll(keyState)
        keyState = CoreBridge.KeyState()
        for control in held {
            onKeyPhase?(DeviceProfile.keyboardID, control, .ended)
        }
    }

    /// The keyboard-profile control a macOS virtual key code is, or nil.
    /// macOS has key codes for F13 to F20 only; a keyboard that sends F21 to
    /// F24 reaches PowerUp on Windows and Linux, not here.
    nonisolated static func keyboardControl(forKeyCode keyCode: Int64) -> String? {
        switch Int(keyCode) {
        case kVK_F13: return "f13"
        case kVK_F14: return "f14"
        case kVK_F15: return "f15"
        case kVK_F16: return "f16"
        case kVK_F17: return "f17"
        case kVK_F18: return "f18"
        case kVK_F19: return "f19"
        case kVK_F20: return "f20"
        default: return nil
        }
    }

    /// The control ids a hold of this source owns in the hold tracker are
    /// prefixed with the profile id, so a pad's ids can never match them.
    nonisolated static func holdControl(profileID: String, control: String) -> String {
        "\(profileID)/\(control)"
    }

    /// Whether a hold tracker owner belongs to a key source rather than to
    /// the controller in the slot.
    nonisolated static func isKeySourceHold(_ owner: String?) -> Bool {
        guard let owner else { return false }
        return owner.hasPrefix("\(DeviceProfile.keyboardID)/")
            || owner.hasPrefix("\(DeviceProfile.mediaKeysID)/")
    }
}

// MARK: - Seams

/// One event from a key tap.
enum KeyTapEvent: Equatable {
    case key(keyCode: Int64, down: Bool, isRepeat: Bool, hasCommandModifier: Bool)
    /// macOS disabled the tap (on timeout or user input); it must be
    /// re-enabled to keep listening.
    case disabled
}

/// An event tap PowerUp can install and remove. The app uses `SessionKeyTap`;
/// tests use a fake, so no test ever installs a system-wide tap.
@MainActor
protocol KeyEventTapping: AnyObject {
    var isInstalled: Bool { get }
    /// Installs the tap; false when macOS refused to create it.
    func install(_ handler: @escaping (KeyTapEvent) -> Void) -> Bool
    func remove()
    func reenable()
}

/// Input Monitoring, the permission a listen-only key tap needs.
protocol InputMonitoringAccess {
    func isGranted() -> Bool
    /// Shows the system prompt (once per app identity); true when granted.
    func request() -> Bool
}

struct SystemInputMonitoringAccess: InputMonitoringAccess {
    func isGranted() -> Bool { CGPreflightListenEventAccess() }
    func request() -> Bool { CGRequestListenEventAccess() }
}

/// A listen-only session event tap for key downs and ups, on the main run
/// loop, so its callback runs on the main thread.
@MainActor
final class SessionKeyTap: KeyEventTapping {
    private var port: CFMachPort?
    private var source: CFRunLoopSource?
    private var handler: ((KeyTapEvent) -> Void)?

    var isInstalled: Bool { port != nil }

    func install(_ handler: @escaping (KeyTapEvent) -> Void) -> Bool {
        guard port == nil else { return true }
        self.handler = handler
        let mask = CGEventMask(1 << CGEventType.keyDown.rawValue) | CGEventMask(1 << CGEventType.keyUp.rawValue)
        let context = Unmanaged.passUnretained(self).toOpaque()
        guard let port = CGEvent.tapCreate(tap: .cgSessionEventTap,
                                           place: .tailAppendEventTap,
                                           options: .listenOnly,
                                           eventsOfInterest: mask,
                                           callback: sessionKeyTapCallback,
                                           userInfo: context) else {
            self.handler = nil
            return false
        }
        let source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, port, 0)
        CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
        CGEvent.tapEnable(tap: port, enable: true)
        self.port = port
        self.source = source
        return true
    }

    func remove() {
        if let port { CGEvent.tapEnable(tap: port, enable: false) }
        if let source { CFRunLoopRemoveSource(CFRunLoopGetMain(), source, .commonModes) }
        if let port { CFMachPortInvalidate(port) }
        port = nil
        source = nil
        handler = nil
    }

    func reenable() {
        if let port { CGEvent.tapEnable(tap: port, enable: true) }
    }

    fileprivate func deliver(_ event: KeyTapEvent) {
        handler?(event)
    }
}

/// The C callback: runs on the main run loop (the source is added there), so
/// it assumes main-actor isolation synchronously and keeps event order.
private func sessionKeyTapCallback(proxy: CGEventTapProxy, type: CGEventType, event: CGEvent,
                                   userInfo: UnsafeMutableRawPointer?) -> Unmanaged<CGEvent>? {
    guard let userInfo else { return Unmanaged.passUnretained(event) }
    let tapEvent: KeyTapEvent
    switch type {
    case .tapDisabledByTimeout, .tapDisabledByUserInput:
        tapEvent = .disabled
    case .keyDown, .keyUp:
        let flags = event.flags
        tapEvent = .key(keyCode: event.getIntegerValueField(.keyboardEventKeycode),
                        down: type == .keyDown,
                        isRepeat: event.getIntegerValueField(.keyboardEventAutorepeat) != 0,
                        hasCommandModifier: flags.contains(.maskCommand)
                            || flags.contains(.maskControl)
                            || flags.contains(.maskAlternate))
    default:
        return Unmanaged.passUnretained(event)
    }
    MainActor.assumeIsolated {
        Unmanaged<SessionKeyTap>.fromOpaque(userInfo).takeUnretainedValue().deliver(tapEvent)
    }
    return Unmanaged.passUnretained(event)
}
