import Foundation
import AppKit
import CoreGraphics
import Carbon.HIToolbox
import ApplicationServices

/// A key-profile input source on macOS, beside the Controller slot (DESIGN
/// v2.21–v2.23). Two exist:
///
/// - **keyboard** (`KeySourceService()`): F13–F20 from any keyboard, pedal
///   or macro pad, through a session event tap that only listens and needs
///   Input Monitoring. Keys still reach the app in front.
/// - **media keys** (`KeySourceService.mediaKeys(remote:)`): play/pause,
///   next, previous, volume and mute, through a tap that **consumes** each
///   media key given an action, so the music app no longer sees it. A tap
///   that consumes needs Accessibility, asked for through Remote Control's
///   existing trust flow (`RemoteControlService.requestAXTrust`).
///
/// Each tap is installed only while its profile is on. Key events become
/// control phases through the core's key rule (`keys::KeyState`), so
/// autorepeat, duplicate downs and ⌘/⌃/⌥ presses are ignored. The ⌘
/// shortcuts stay window-local in AppState's own key monitor.
@MainActor
final class KeySourceService: ObservableObject {

    /// Where the profile stands, for Settings → Devices.
    enum Status: Equatable {
        /// The profile is off; no tap is installed.
        case off
        /// The profile is on but macOS has not granted the permission its tap
        /// needs. Settings explains and offers the prompt.
        case needsPermission
        /// The tap is installed.
        case listening
        /// The profile is on and permitted, but the tap could not be created.
        case unavailable
    }

    @Published private(set) var status: Status = .off

    /// The profile this source delivers: `keyboard` or `media-keys`.
    let profileID: String

    /// A press or release of one of the profile's keys, as (profile id,
    /// control id, phase): `("keyboard", "f13", .began)`.
    var onKeyPhase: ((String, String, ControlPhase) -> Void)?

    /// Whether a key of the profile is taken from other apps (consuming taps
    /// only): AppState answers true for a key mapped to an action. Nil, or a
    /// listen-only tap, takes nothing.
    var shouldConsume: ((String) -> Bool)?

    private let tap: any KeyEventTapping
    private let access: any KeyTapAccess
    private let controlForKeyCode: (Int64) -> String?
    private var keyState = CoreBridge.KeyState()
    /// The keys whose down was consumed: their repeats and up are too, and
    /// nothing else is.
    private var consumed: Set<String> = []
    private var wantsOn = false

    /// The keyboard (F13–F20) source. nil means the real thing: a listen-only
    /// session tap and the system's Input Monitoring check. Tests pass fakes.
    convenience init(tap: (any KeyEventTapping)? = nil, access: (any KeyTapAccess)? = nil) {
        self.init(profileID: DeviceProfile.keyboardID,
                  tap: tap ?? SessionKeyTap(kind: .functionKeys),
                  access: access ?? SystemInputMonitoringAccess(),
                  controlForKeyCode: Self.keyboardControl(forKeyCode:))
    }

    /// The media-keys source: a consuming tap, gated on Accessibility through
    /// Remote Control's trust flow. Tests pass a fake tap and access.
    static func mediaKeys(remote: RemoteControlService,
                          tap: (any KeyEventTapping)? = nil,
                          access: (any KeyTapAccess)? = nil) -> KeySourceService {
        KeySourceService(profileID: DeviceProfile.mediaKeysID,
                         tap: tap ?? SessionKeyTap(kind: .mediaKeys),
                         access: access ?? RemoteAccessibilityAccess(remote: remote),
                         controlForKeyCode: Self.mediaControl(forKeyType:))
    }

    init(profileID: String, tap: any KeyEventTapping, access: any KeyTapAccess,
         controlForKeyCode: @escaping (Int64) -> String?) {
        self.profileID = profileID
        self.tap = tap
        self.access = access
        self.controlForKeyCode = controlForKeyCode
    }

    var isEnabled: Bool { wantsOn }

    /// Turns the profile on or off. On installs the tap when the permission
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

    /// Asks macOS for the permission (the one prompt, shown only after the
    /// person read Settings' explanation and clicked), then installs the tap
    /// if it was granted. A grant that arrives later is picked up by
    /// `refreshPermission()`.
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
            self?.receive(event) ?? false
        }
        status = installed ? .listening : .unavailable
    }

    private func stop() {
        if tap.isInstalled { tap.remove() }
        releaseHeldKeys()
    }

    /// Handles one tap event; true when the event is to be consumed.
    private func receive(_ event: KeyTapEvent) -> Bool {
        switch event {
        case .key(let keyCode, let down, let isRepeat, let hasCommandModifier):
            guard let control = controlForKeyCode(keyCode) else { return false }
            let step = CoreBridge.keyStep(
                profileID: profileID, state: keyState,
                event: CoreBridge.KeyEvent(key: control, down: down, isRepeat: isRepeat,
                                           hasCommandModifier: hasCommandModifier))
            keyState = step.state
            if let phase = step.phase {
                onKeyPhase?(profileID, phase.control, phase.phase)
            }
            // A first down is taken when it began a phase and the key has an
            // action, so a ⌘/⌃/⌥ press passes through (v2.21 C); its repeats
            // and its up follow the down.
            if down, !isRepeat, step.phase?.phase == .began, shouldConsume?(control) ?? false {
                consumed.insert(control)
                return true
            }
            if !down { return consumed.remove(control) != nil }
            return consumed.contains(control)
        case .disabled:
            // macOS turned the tap off (a slow callback, or secure input).
            // Releases may have been missed meanwhile, so a held key is let
            // go rather than left owning a capture; then listening resumes.
            releaseHeldKeys()
            if wantsOn { tap.reenable() }
            return false
        }
    }

    /// Ends every held key with a release, then starts from a fresh key
    /// state: the Mac slept, the screen locked or the session switched, so a
    /// release may never come (DESIGN v2.74 D).
    func releaseHeld() {
        releaseHeldKeys()
    }

    private func releaseHeldKeys() {
        let held = CoreBridge.keyReleaseAll(keyState)
        keyState = CoreBridge.KeyState()
        consumed = []
        for control in held {
            onKeyPhase?(profileID, control, .ended)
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

    /// The media-keys control an `NX_KEYTYPE_*` value (IOKit's
    /// `ev_keymap.h`) is, or nil. Fast-forward and rewind are not in the
    /// profile and pass through.
    nonisolated static func mediaControl(forKeyType keyType: Int64) -> String? {
        switch keyType {
        case 16: return "play-pause"      // NX_KEYTYPE_PLAY
        case 17: return "next-track"      // NX_KEYTYPE_NEXT
        case 18: return "previous-track"  // NX_KEYTYPE_PREVIOUS
        case 0: return "volume-up"        // NX_KEYTYPE_SOUND_UP
        case 1: return "volume-down"      // NX_KEYTYPE_SOUND_DOWN
        case 7: return "mute"             // NX_KEYTYPE_MUTE
        default: return nil
        }
    }

    /// The control ids a hold of this source owns in the hold tracker are
    /// prefixed with the profile id, so a pad's ids can never match them.
    nonisolated static func holdControl(profileID: String, control: String) -> String {
        "\(profileID)/\(control)"
    }

    /// Whether a hold tracker owner belongs to a key source rather than to
    /// the controller in the slot: the Macro Pad's keys, the media keys or a shortcut
    /// (`shortcuts/<id>`, DESIGN v2.74 A.1).
    nonisolated static func isKeySourceHold(_ owner: String?) -> Bool {
        guard let owner else { return false }
        return [DeviceProfile.keyboardID, DeviceProfile.mediaKeysID, DeviceProfile.shortcutsID]
            .contains { owner.hasPrefix("\($0)/") }
    }
}

// MARK: - Seams

/// One event from a key tap. For a media key, `keyCode` is its
/// `NX_KEYTYPE_*` value.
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
    /// Installs the tap; false when macOS refused to create it. The handler
    /// answers whether to consume the event (a listen-only tap ignores it).
    func install(_ handler: @escaping (KeyTapEvent) -> Bool) -> Bool
    func remove()
    func reenable()
}

/// The permission a tap needs: Input Monitoring for a listen-only tap,
/// Accessibility for one that consumes.
@MainActor
protocol KeyTapAccess {
    func isGranted() -> Bool
    /// Shows the system prompt (once per app identity); true when granted.
    func request() -> Bool
}

struct SystemInputMonitoringAccess: KeyTapAccess {
    func isGranted() -> Bool { CGPreflightListenEventAccess() }
    func request() -> Bool { CGRequestListenEventAccess() }
}

/// Accessibility through Remote Control's trust flow, so PowerUp has one
/// Accessibility prompt path (#190): `requestAXTrust` prompts and keeps
/// re-checking, and its published `axTrusted` is what Settings shows.
struct RemoteAccessibilityAccess: KeyTapAccess {
    let remote: RemoteControlService

    func isGranted() -> Bool { AXIsProcessTrusted() }
    func request() -> Bool {
        remote.requestAXTrust()
        return remote.axTrusted
    }
}

/// A session event tap on the main run loop, so its callback runs on the
/// main thread: listen-only for F-keys, consuming for media keys (which
/// arrive as `NX_SYSDEFINED` events, subtype 8).
@MainActor
final class SessionKeyTap: KeyEventTapping {
    enum Kind {
        case functionKeys, mediaKeys
    }

    let kind: Kind
    private var port: CFMachPort?
    private var source: CFRunLoopSource?
    private var handler: ((KeyTapEvent) -> Bool)?

    init(kind: Kind) {
        self.kind = kind
    }

    var isInstalled: Bool { port != nil }

    func install(_ handler: @escaping (KeyTapEvent) -> Bool) -> Bool {
        guard port == nil else { return true }
        self.handler = handler
        let mask: CGEventMask
        let options: CGEventTapOptions
        switch kind {
        case .functionKeys:
            mask = CGEventMask(1 << CGEventType.keyDown.rawValue) | CGEventMask(1 << CGEventType.keyUp.rawValue)
            options = .listenOnly
        case .mediaKeys:
            mask = CGEventMask(1 << SessionKeyTap.systemDefinedType)
            options = .defaultTap
        }
        let context = Unmanaged.passUnretained(self).toOpaque()
        guard let port = CGEvent.tapCreate(tap: .cgSessionEventTap,
                                           place: kind == .mediaKeys ? .headInsertEventTap : .tailAppendEventTap,
                                           options: options,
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

    /// `NX_SYSDEFINED`, the event type media keys arrive as; CGEventType has
    /// no case for it.
    nonisolated static let systemDefinedType: UInt32 = 14

    /// Delivers one event; true to consume it. A listen-only tap never does.
    fileprivate func deliver(_ event: KeyTapEvent) -> Bool {
        let consume = handler?(event) ?? false
        return kind == .mediaKeys && consume
    }

    /// The event a raw tap event is, or nil for one PowerUp ignores.
    nonisolated static func tapEvent(type: CGEventType, event: CGEvent) -> KeyTapEvent? {
        switch type {
        case .tapDisabledByTimeout, .tapDisabledByUserInput:
            return .disabled
        case .keyDown, .keyUp:
            return .key(keyCode: event.getIntegerValueField(.keyboardEventKeycode),
                        down: type == .keyDown,
                        isRepeat: event.getIntegerValueField(.keyboardEventAutorepeat) != 0,
                        hasCommandModifier: hasCommandModifier(event.flags))
        default:
            guard type.rawValue == systemDefinedType,
                  let ns = NSEvent(cgEvent: event), ns.subtype.rawValue == 8 else { return nil }
            return mediaKeyEvent(data1: ns.data1, flags: event.flags)
        }
    }

    /// Decodes an `NX_SYSDEFINED` subtype-8 event's `data1`: the key type in
    /// bits 16–31, the state in bits 8–15 (0xA down, 0xB up) and the repeat
    /// flag in bit 0.
    nonisolated static func mediaKeyEvent(data1: Int, flags: CGEventFlags) -> KeyTapEvent? {
        let keyType = Int64((data1 & 0xFFFF_0000) >> 16)
        let state = (data1 & 0xFF00) >> 8
        guard state == 0xA || state == 0xB else { return nil }
        return .key(keyCode: keyType, down: state == 0xA, isRepeat: data1 & 0x1 != 0,
                    hasCommandModifier: hasCommandModifier(flags))
    }

    nonisolated static func hasCommandModifier(_ flags: CGEventFlags) -> Bool {
        flags.contains(.maskCommand) || flags.contains(.maskControl) || flags.contains(.maskAlternate)
    }
}

/// The C callback: runs on the main run loop (the source is added there), so
/// it assumes main-actor isolation synchronously, keeps event order and
/// answers in time whether to consume.
private func sessionKeyTapCallback(proxy: CGEventTapProxy, type: CGEventType, event: CGEvent,
                                   userInfo: UnsafeMutableRawPointer?) -> Unmanaged<CGEvent>? {
    guard let userInfo, let tapEvent = SessionKeyTap.tapEvent(type: type, event: event) else {
        return Unmanaged.passUnretained(event)
    }
    let consume = MainActor.assumeIsolated {
        Unmanaged<SessionKeyTap>.fromOpaque(userInfo).takeUnretainedValue().deliver(tapEvent)
    }
    return consume ? nil : Unmanaged.passUnretained(event)
}
