import Foundation
import GameController
import CoreHaptics

/// Manages the connected controllers (DualSense or other extended gamepads)
/// and the one in the Controller slot (DESIGN.md v2.7 addendum §B): each pad
/// gets a profile (`profileResolver`: a pick, a matching profile file, else
/// the built-in profile its product category gives, DESIGN v2.20, v2.61),
/// its buttons are wired by standard element and turned into that
/// profile's control ids as they arrive, and presses go out as
/// control-id events; plus light bar color, haptics, and battery
/// polling — all for the active controller only. Every other connected pad
/// is listed in `connected` for the Settings picker and is otherwise inert:
/// no events, no light (it is darkened), no haptics, no battery warning.
@MainActor
final class ControllerService: ObservableObject {
    // These five describe the controller in the slot; with the slot empty
    // (nothing connected, or a pinned pad that is away) they read as
    // "no controller", so nothing downstream responds.
    @Published private(set) var isConnected: Bool = false
    @Published private(set) var controllerName: String?
    @Published private(set) var isDualSense: Bool = false
    @Published private(set) var batteryLevel: Float?
    @Published private(set) var isCharging: Bool = false

    /// Every connected controller, most recently connected first.
    @Published private(set) var connected: [ConnectedController] = []
    /// The controller filling the Controller slot, chosen by
    /// `ControllerSlotSelector` from `connected` and `pinnedControllerID`;
    /// nil when the slot is empty.
    @Published private(set) var active: ConnectedController?

    /// The Controller slot pin (`AppConfig.controllerDeviceID`, which AppState
    /// keeps in sync); nil is Automatic. Changing it re-selects the slot.
    var pinnedControllerID: String? {
        didSet {
            guard pinnedControllerID != oldValue else { return }
            selectActive()
        }
    }

    /// A press and a release on the controller in the slot, as the control
    /// id of its profile (`active?.profileID`): `"r2"` on a DualSense, `"rt"`
    /// on an Xbox pad, `"right-trigger"` on a generic one (DESIGN v2.20).
    var onControlDown: ((String) -> Void)?
    var onControlUp: ((String) -> Void)?
    /// Fired when the controller in the slot leaves it — it disconnected, or
    /// another controller took the slot (a newer pad in Automatic, or a pin
    /// change) — after the new slot state is in place and after its
    /// stuck-hold releases. Lets AppState force-release a stranded hold
    /// (v2.7 §C).
    var onDisconnect: (() -> Void)?
    /// The profile a pad uses (DESIGN v2.61 B): given the pad's id, what a
    /// match rule sees, its built-in profile and the profile it uses now.
    /// AppState answers through the core's `pad_profile`; nil (a bare
    /// service in a test) gives every pad its built-in profile.
    var profileResolver: ((_ padID: String, _ identity: DeviceIdentity, _ builtInID: String,
                           _ current: String?) -> PadProfile)?

    /// The profile of the GameController pad in the slot and why; nil with
    /// the slot empty or holding a registered device.
    @Published private(set) var activeProfile: PadProfile?

    /// Fired at most once per slot tenure when the active controller's polled
    /// battery first drops below the warning threshold while discharging.
    /// Carries the 0...1 level. Never fired for a pad outside the slot.
    var onLowBattery: ((Float) -> Void)?

    /// One connected controller. `device` is nil for a simulated pad (test
    /// hooks), which then reports `simulatedBattery` instead.
    private struct Pad {
        var info: ConnectedController
        let isDualSense: Bool
        let device: GCController?
        var simulatedBattery: (level: Float, state: GCDeviceBattery.State)?
        /// The protocol connection of a registered device (DESIGN v2.26);
        /// nil for a GameController pad.
        var registeredConnection: UInt64? = nil
        /// A registered device's control ids; only these are delivered.
        var registeredControls: Set<String> = []
        /// What a profile file's match rule sees; nil for a registered
        /// device, which keeps the profile it brought.
        var identity: DeviceIdentity? = nil
        /// The built-in profile the pad's kind gives (DESIGN v2.20).
        var builtInProfileID: String = DeviceProfile.genericGamepadID
        /// The profile it uses, with its element → control map; nil for a
        /// registered device.
        var profile: PadProfile? = nil
    }

    /// Connected controllers, most recently connected first.
    private var pads: [Pad] = []
    private var hapticEngine: CHHapticEngine?
    private var batteryTimer: Timer?
    private var batteryWarningLatch = BatteryWarningLatch()

    /// Buttons of the active controller currently held down. Used to de-dup
    /// analog-trigger threshold jitter / duplicate events, and to release
    /// stuck holds when that controller leaves the slot.
    private var pressedButtons: Set<String> = []

    private var connectObserver: NSObjectProtocol?
    private var disconnectObserver: NSObjectProtocol?

    /// True once `start()` has run (readable so tests can prove it never did).
    private(set) var didStart = false

    /// The pad in the slot.
    private var activePad: Pad? {
        guard let id = active?.id else { return nil }
        return pads.first { $0.info.id == id }
    }

    func start() {
        guard !didStart else { return }
        didStart = true

        GCController.shouldMonitorBackgroundEvents = true

        connectObserver = NotificationCenter.default.addObserver(
            forName: .GCControllerDidConnect,
            object: nil,
            queue: .main
        ) { note in
            guard let controller = note.object as? GCController else { return }
            Task { @MainActor [weak self] in
                self?.handleConnect(controller)
            }
        }

        disconnectObserver = NotificationCenter.default.addObserver(
            forName: .GCControllerDidDisconnect,
            object: nil,
            queue: .main
        ) { note in
            guard let controller = note.object as? GCController else { return }
            Task { @MainActor [weak self] in
                self?.handleDisconnect(controller)
            }
        }

        GCController.startWirelessControllerDiscovery(completionHandler: {})

        // Seed from already-paired controllers — they fire no synthetic
        // connect. In list order, so the last one is the most recent.
        for controller in GCController.controllers() {
            handleConnect(controller)
        }

        startBatteryTimer()
    }

    // MARK: - Connect / disconnect

    private func handleConnect(_ controller: GCController) {
        // The seed and a connect notification can both report the same pad.
        guard !pads.contains(where: { $0.device === controller }) else { return }
        // Deliver input handlers on the main queue so `MainActor.assumeIsolated`
        // in `wire(...)` is valid and events are processed in exact delivery
        // order (an unstructured Task hop has no ordering guarantee).
        controller.handlerQueue = .main
        let profileID = Self.profileID(
            forProductCategory: controller.productCategory,
            isXboxGamepad: controller.extendedGamepad is GCXboxGamepad)
        let name = controller.vendorName ?? "Controller"
        // GameController reports no vendor or product id, so only a
        // category or name rule can hold here (DESIGN v2.24 C).
        let pad = makePad(name: name,
                          kind: controller.productCategory,
                          builtInProfileID: profileID,
                          identity: DeviceIdentity(productCategory: controller.productCategory, name: name),
                          isDualSense: controller.productCategory == GCProductCategoryDualSense,
                          device: controller)
        wireButtons(on: controller)
        addPad(pad)

        // GameController often reports a nil/unpopulated `battery` in the same
        // run-loop turn as the connect notification, and the poll timer only
        // ticks every 60s — re-poll shortly after connecting so the gauge isn't
        // stuck on "--%" for a minute.
        Task { @MainActor [weak self, weak controller] in
            try? await Task.sleep(nanoseconds: 1_500_000_000)
            guard let self, let controller, self.activePad?.device === controller else { return }
            self.pollBattery()
        }
    }

    private func handleDisconnect(_ controller: GCController) {
        guard let pad = pads.first(where: { $0.device === controller }) else { return }
        removePad(id: pad.info.id)
    }

    /// The record of a new connection, with its id, picker name and the
    /// profile it uses.
    private func makePad(name: String, kind: String, builtInProfileID: String, identity: DeviceIdentity,
                         isDualSense: Bool, device: GCController?) -> Pad {
        let connection = Self.connectionIdentity(kind: kind, name: name,
                                                 taken: Set(pads.map(\.info.id)))
        let profile = resolve(padID: connection.id, identity: identity,
                              builtInID: builtInProfileID, current: nil)
        return Pad(info: ConnectedController(id: connection.id,
                                             profileID: profile.profileID,
                                             displayName: connection.displayName),
                   isDualSense: isDualSense,
                   device: device,
                   simulatedBattery: nil,
                   identity: identity,
                   builtInProfileID: builtInProfileID,
                   profile: profile)
    }

    private func resolve(padID: String, identity: DeviceIdentity, builtInID: String,
                         current: String?) -> PadProfile {
        profileResolver?(padID, identity, builtInID, current) ?? PadProfile.builtIn(builtInID)
    }

    /// Works out every GameController pad's profile again (DESIGN v2.61):
    /// after a Rescan of the profiles folder, a Plugins toggle or a pick
    /// changed. Each pad's current profile is passed in, so one turned off
    /// keeps the pad using it. When the slot's pad changes profile, the
    /// controls it holds now mean other controls: they are released with
    /// their old ids and `onDisconnect` fires, as on a slot change (v2.7 C).
    func reapplyProfiles() {
        var slotChanged = false
        for index in pads.indices {
            let pad = pads[index]
            guard let identity = pad.identity else { continue }
            let next = resolve(padID: pad.info.id, identity: identity,
                               builtInID: pad.builtInProfileID, current: pad.profile?.profileID)
            guard next != pad.profile else { continue }
            pads[index].profile = next
            if next.profileID != pad.info.profileID {
                pads[index].info = ConnectedController(id: pad.info.id, profileID: next.profileID,
                                                       displayName: pad.info.displayName)
            }
            // Only a change of what the buttons mean ends a hold; a new
            // reason alone (a pick of the profile it already had) doesn't.
            if pad.info.id == active?.id,
               next.profileID != pad.profile?.profileID || next.elementControls != pad.profile?.elementControls {
                slotChanged = true
            }
        }
        let list = pads.map(\.info)
        if list != connected { connected = list }
        if activePad?.profile != activeProfile { activeProfile = activePad?.profile }
        guard slotChanged else { return }
        active = activePad?.info
        let stuckButtons = pressedButtons
        pressedButtons.removeAll()
        for control in stuckButtons {
            onControlUp?(control)
        }
        onDisconnect?()
    }

    /// A new connection, shared by a real connect and `simulateConnect`: it
    /// becomes the most recent, the slot is re-selected, and a pad that does
    /// not get the slot is darkened so only the active one is lit.
    private func addPad(_ pad: Pad) {
        pads.insert(pad, at: 0)
        selectActive()
        if active?.id != pad.info.id {
            darken(pad)
        }
    }

    /// A dropped connection, shared by a real disconnect and
    /// `simulateDisconnect`. If it was in the slot, the selector hands the
    /// slot on (Automatic: the next most recent; pinned: nobody).
    private func removePad(id: String) {
        pads.removeAll { $0.info.id == id }
        selectActive()
    }

    /// Re-runs the Controller slot rule. When the slot's controller changes:
    /// the new one becomes what every published field, write and poll refers
    /// to; the old one, if still connected, is darkened; every button still
    /// held on the old one is released (so AppState can end a hold it
    /// owned); then the change is reported through `onDisconnect`.
    private func selectActive() {
        let list = pads.map(\.info)
        if list != connected { connected = list }
        // A registered device is live only when the person picked it
        // (ADR 0013, DESIGN v2.26): Automatic never chooses one, so a
        // script cannot take the slot by connecting last.
        let candidates = pads
            .filter { $0.registeredConnection == nil || $0.info.id == pinnedControllerID }
            .map(\.info)
        let next = ControllerSlotSelector(mostRecentlyConnectedFirst: candidates,
                                          pinnedID: pinnedControllerID).active
        guard next?.id != active?.id else { return }

        let previous = active
        let leavingPad = activePad // still connected only on a slot change

        hapticEngine?.stop(completionHandler: nil)
        hapticEngine = nil // recreate lazily for the new controller
        // Snapshot any holds still down on the controller leaving the slot.
        let stuckButtons = pressedButtons
        pressedButtons.removeAll()
        batteryWarningLatch.reset() // one warning per controller in the slot

        active = next
        activeProfile = activePad?.profile
        isConnected = next != nil
        controllerName = next?.displayName
        isDualSense = activePad?.isDualSense ?? false
        if let leavingPad {
            darken(leavingPad)
        }
        pollBattery()

        // Release any buttons still pressed on the controller that left the
        // slot, so AppState can release a stranded hold (e.g. mid-PTT drop).
        for control in stuckButtons {
            onControlUp?(control)
        }
        if previous != nil {
            onDisconnect?()
        }
    }

    /// The id of a new connection and its picker name: the device kind and
    /// vendor name, which a reconnect of the same pad reproduces (so a pin
    /// finds it again), plus an ordinal when an identical pad is already
    /// connected. Stable for the life of the connection: assigned once, never
    /// renumbered. GameController exposes no serial number, so two identical
    /// pads are told apart only by connection order.
    nonisolated static func connectionIdentity(kind: String, name: String,
                                               taken: Set<String>) -> (id: String, displayName: String) {
        // The core's rule, which the Windows and Linux apps share (DESIGN v2.31).
        CoreBridge.connectionIdentity(kind: kind, name: name, taken: taken)
    }

    /// The picker name `connectionIdentity` gave an id, recovered from the id
    /// alone — for a pinned controller that is not connected, whose only
    /// record is the id in `AppConfig.controllerDeviceID`. An id that is not
    /// in the `"<kind>/<name>[#N]"` shape (a hand edit) is returned as is.
    nonisolated static func displayName(forID id: String) -> String {
        guard let slash = id.firstIndex(of: "/") else { return id }
        let name = id[id.index(after: slash)...]
        guard !name.isEmpty else { return id }
        if let hash = name.lastIndex(of: "#"), hash > name.startIndex,
           !name[name.index(before: hash)].isWhitespace,
           let ordinal = Int(name[name.index(after: hash)...]), ordinal >= 2 {
            return "\(name[..<hash]) \(ordinal)"
        }
        return String(name)
    }

    // MARK: - Profile selection

    /// The built-in profile a pad gets from what GameController reports
    /// (DESIGN v2.20): a DualSense, and a DualShock 4 with the same buttons
    /// and touchpad, are `dualsense`; an Xbox pad (its category, or an
    /// `GCXboxGamepad` profile) is `xbox`; anything else is
    /// `generic-gamepad`, so the app never names a cheap pad as a PS5 one.
    nonisolated static func profileID(forProductCategory category: String,
                                      isXboxGamepad: Bool) -> String {
        switch category {
        case GCProductCategoryDualSense, GCProductCategoryDualShock4:
            return DeviceProfile.dualSenseID
        case GCProductCategoryXboxOne:
            return DeviceProfile.xboxID
        default:
            return isXboxGamepad ? DeviceProfile.xboxID : DeviceProfile.genericGamepadID
        }
    }

    // MARK: - Button wiring

    /// The standard gamepad elements (the core's `profile::GAMEPAD_ELEMENTS`),
    /// as `wireButtons` names GameController's inputs.
    nonisolated static let elementNames = [
        "south", "east", "west", "north", "dpad-up", "dpad-down", "dpad-left", "dpad-right",
        "left-shoulder", "right-shoulder", "left-trigger", "right-trigger", "left-stick",
        "right-stick", "back", "start", "guide", "touchpad",
    ]

    /// Wires every standard element of the pad by its name. Each press is
    /// turned into a control of the pad's profile as it arrives, through the
    /// pad's element map (the core's `profile::control_for_element` for a
    /// built-in profile, a profile file's `element` keys for a file), so a
    /// button means the same control as on Windows and Linux, and the
    /// profile can change without rewiring. An element the profile has no
    /// control for (a touchpad on a generic pad) reaches nothing.
    private func wireButtons(on controller: GCController) {
        guard let gamepad = controller.extendedGamepad else { return }

        func wire(_ input: GCControllerButtonInput?, _ element: String) {
            guard let input else { return }
            // `controller` must be captured weakly: the handler is stored on the
            // controller's own inputs, so a strong capture is a retain cycle
            // that would leak every disconnected pad.
            input.pressedChangedHandler = { [weak self, weak controller] _, _, pressed in
                // handlerQueue is `.main` (set on connect), so this handler runs
                // on the main queue and is therefore already main-actor isolated.
                // Assume that isolation synchronously — no Task hop — so events
                // are processed in exact delivery order (an unstructured Task has
                // no ordering guarantee, which let a button's `up` overtake its
                // `down` and wedge PTT). No data race: all state touched here is
                // only ever accessed on the main actor.
                MainActor.assumeIsolated {
                    guard let self, let controller,
                          let pad = self.pads.first(where: { $0.device === controller }) else { return }
                    self.receiveElement(element, pressed: pressed, from: pad.info.id)
                }
            }
        }

        wire(gamepad.buttonA, "south")
        wire(gamepad.buttonB, "east")
        wire(gamepad.buttonX, "west")
        wire(gamepad.buttonY, "north")

        wire(gamepad.dpad.up, "dpad-up")
        wire(gamepad.dpad.down, "dpad-down")
        wire(gamepad.dpad.left, "dpad-left")
        wire(gamepad.dpad.right, "dpad-right")

        wire(gamepad.leftShoulder, "left-shoulder")
        wire(gamepad.rightShoulder, "right-shoulder")
        wire(gamepad.leftTrigger, "left-trigger")
        wire(gamepad.rightTrigger, "right-trigger")
        wire(gamepad.leftThumbstickButton, "left-stick")
        wire(gamepad.rightThumbstickButton, "right-stick")

        wire(gamepad.buttonOptions, "back")
        wire(gamepad.buttonMenu, "start")
        wire(gamepad.buttonHome, "guide")

        if let dualSense = gamepad as? GCDualSenseGamepad {
            wire(dualSense.touchpadButton, "touchpad")
        } else if let dualShock = gamepad as? GCDualShockGamepad {
            wire(dualShock.touchpadButton, "touchpad")
        }
    }

    /// A standard element of a GameController pad, as its profile's control.
    private func receiveElement(_ element: String, pressed: Bool, from padID: String) {
        guard let pad = pads.first(where: { $0.info.id == padID }),
              let control = pad.profile?.elementControls[element] else { return }
        receive(control, pressed: pressed, from: padID)
    }

    /// Input from one connected pad, shared by the pads' input handlers and
    /// `simulateButton`: only the controller in the slot delivers presses;
    /// every other pad is inert.
    private func receive(_ control: String, pressed: Bool, from padID: String) {
        guard padID == active?.id else { return }
        deliver(control, pressed: pressed)
    }

    /// Press/release dispatch for the active controller.
    private func deliver(_ control: String, pressed: Bool) {
        if pressed {
            // De-dup: ignore a repeat press for an already-held button
            // (analog-trigger threshold jitter, duplicate events).
            guard pressedButtons.insert(control).inserted else { return }
            onControlDown?(control)
        } else {
            // Ignore an up for a button we don't consider held.
            guard pressedButtons.remove(control) != nil else { return }
            onControlUp?(control)
        }
    }

    // MARK: - Registered devices (DESIGN v2.26)

    /// The kind a registered device's id starts with, so its id is stable
    /// across reconnects of the same script (a pin finds it again) and can
    /// never equal a GameController pad's.
    nonisolated static let registeredKind = "Registered"

    /// A protocol client registered a device: it joins the connected list
    /// under `Registered/<profile id>` (an ordinal for a second instance)
    /// and is live only when the person picks it. A new registration on the
    /// same connection replaces the last one.
    @discardableResult
    func addRegisteredDevice(connection: UInt64, profile: DeviceProfile) -> ConnectedController {
        if pads.contains(where: { $0.registeredConnection == connection }) {
            removeRegisteredDevice(connection: connection)
        }
        let identity = Self.connectionIdentity(kind: Self.registeredKind, name: profile.id,
                                               taken: Set(pads.map(\.info.id)))
        let pad = Pad(info: ConnectedController(id: identity.id, profileID: profile.id,
                                                displayName: profile.displayName),
                      isDualSense: false, device: nil, simulatedBattery: nil,
                      registeredConnection: connection,
                      registeredControls: Set(profile.controls.map(\.id)))
        addPad(pad)
        return pad.info
    }

    /// A registered device's connection is gone: it leaves the list, and if
    /// it was in the slot, its held controls are released.
    func removeRegisteredDevice(connection: UInt64) {
        guard let pad = pads.first(where: { $0.registeredConnection == connection }) else { return }
        removePad(id: pad.info.id)
    }

    /// A press or release from a registered device, through the same slot
    /// check and de-dup as a pad's: ignored unless that device is in the
    /// slot and the control is one of its profile's.
    func registeredControl(connection: UInt64, control: String, pressed: Bool) {
        guard let pad = pads.first(where: { $0.registeredConnection == connection }),
              pad.registeredControls.contains(control) else { return }
        receive(control, pressed: pressed, from: pad.info.id)
    }

    /// The protocol connection of the device in the slot, when it is a
    /// registered one.
    var activeRegisteredConnection: UInt64? { activePad?.registeredConnection }

    // MARK: - Light bar

    /// Whether this macOS still lets PowerUp color the light bar (#203,
    /// DESIGN v2.18). From macOS 27.2 an app's writes never reach the pad:
    /// the bar keeps the dim red the system reports before any write, over
    /// Bluetooth and USB, while `light.color` echoes every color set (spike
    /// S1, docs/research/spikes/s1-macos-light-bar.md). Pure, so the gate is
    /// pinned for any version (`ControllerLightBarGateTests`).
    nonisolated static func lightBarWorks(on version: OperatingSystemVersion) -> Bool {
        (version.majorVersion, version.minorVersion) < (27, 2)
    }

    /// `lightBarWorks(on:)` for the macOS this process runs on. Settings
    /// reads it to explain why the Light bar toggle is off.
    nonisolated static let lightBarWorksOnThisMac =
        lightBarWorks(on: ProcessInfo.processInfo.operatingSystemVersion)

    /// Colors the active controller's light bar; no-op with the slot empty,
    /// and on a macOS where the bar ignores apps (`lightBarWorksOnThisMac`).
    /// The recorder still sees the request, so the status-to-color rules are
    /// tested the same on every OS.
    func setLight(r: Float, g: Float, b: Float) {
        record(.light(r: r, g: g, b: b), to: active?.id)
        guard Self.lightBarWorksOnThisMac,
              let light = activePad?.device?.light else { return }
        light.color = GCColor(red: r, green: g, blue: b)
    }

    /// Turns off the light of a connected pad that is not in the slot, so a
    /// second pad on the desk is dark rather than showing a misleading color.
    private func darken(_ pad: Pad) {
        record(.light(r: 0, g: 0, b: 0), to: pad.info.id)
        guard Self.lightBarWorksOnThisMac,
              let light = pad.device?.light else { return }
        light.color = GCColor(red: 0, green: 0, blue: 0)
    }

    // MARK: - Haptics

    private func engine(for controller: GCController) -> CHHapticEngine? {
        if let hapticEngine {
            return hapticEngine
        }
        guard let engine = controller.haptics?.createEngine(withLocality: .default) else {
            return nil
        }
        engine.stoppedHandler = { _ in
            Task { @MainActor [weak self] in
                self?.hapticEngine = nil
            }
        }
        engine.resetHandler = {
            Task { @MainActor [weak self] in
                self?.hapticEngine = nil
            }
        }
        do {
            try engine.start()
        } catch {
            return nil
        }
        hapticEngine = engine
        return engine
    }

    /// Rumbles the active controller; no-op with the slot empty.
    func rumble(intensity: Float, duration: TimeInterval) {
        record(.rumble(intensity: intensity, duration: duration), to: active?.id)
        guard let controller = activePad?.device, controller.haptics != nil else { return }
        guard let engine = engine(for: controller) else { return }

        let intensityParam = CHHapticEventParameter(parameterID: .hapticIntensity, value: intensity)
        let sharpnessParam = CHHapticEventParameter(parameterID: .hapticSharpness, value: 0.5)

        let eventType: CHHapticEvent.EventType = duration > 0.1 ? .hapticContinuous : .hapticTransient
        let event = CHHapticEvent(
            eventType: eventType,
            parameters: [intensityParam, sharpnessParam],
            relativeTime: 0,
            duration: max(duration, 0.01)
        )

        do {
            let pattern = try CHHapticPattern(events: [event], parameters: [])
            let player = try engine.makePlayer(with: pattern)
            try player.start(atTime: CHHapticTimeImmediate)
        } catch {
            // Swallow — haptics are best-effort.
        }
    }

    // MARK: - Battery

    private func startBatteryTimer() {
        batteryTimer?.invalidate()
        let timer = Timer(timeInterval: 60, repeats: true) { _ in
            Task { @MainActor [weak self] in
                self?.pollBattery()
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        batteryTimer = timer

        // A repeating Timer's first fire is a full interval out — poll once now
        // so the gauge starts from a real reading instead of a 60s-stale blank.
        pollBattery()
    }

    /// Reads the active controller's battery only: a pad outside the slot
    /// never moves the gauge or warns.
    private func pollBattery() {
        guard let reading = activePad.flatMap(batteryReading) else {
            batteryLevel = nil
            isCharging = false
            return
        }
        batteryLevel = reading.level
        isCharging = reading.state == .charging || reading.state == .full

        if batteryWarningLatch.shouldWarn(level: reading.level, state: reading.state) {
            onLowBattery?(reading.level)
        }
    }

    private func batteryReading(of pad: Pad) -> (level: Float, state: GCDeviceBattery.State)? {
        guard let device = pad.device else { return pad.simulatedBattery }
        guard let battery = device.battery else { return nil }
        return (battery.batteryLevel, battery.batteryState)
    }

    // MARK: - Test hooks (internal; production never calls these)

    /// When true, every light and haptic write is appended to
    /// `recordedWrites` — with or without a pad — and still goes on to the
    /// pad exactly as it would otherwise. Off in production, so nothing
    /// accumulates there.
    var recordsOutput = false

    /// The light and haptic writes made while `recordsOutput` was on, oldest
    /// first, each with the controller it went to (nil: the slot was empty).
    private(set) var recordedWrites: [ControllerOutputRecord] = []

    /// `recordedWrites` without the targets.
    var recordedOutput: [ControllerOutput] {
        recordedWrites.map(\.output)
    }

    func clearRecordedOutput() {
        recordedWrites.removeAll()
    }

    private func record(_ output: ControllerOutput, to controllerID: String?) {
        guard recordsOutput else { return }
        recordedWrites.append(ControllerOutputRecord(controllerID: controllerID, output: output))
    }

    /// Test hook: connects a pad as if GameController had reported one,
    /// without any hardware, through the same path as a real connect (it
    /// becomes the most recent; the slot is re-selected). Nothing is held on
    /// a fresh connection. Returns the pad as `connected` lists it.
    /// `profileID` nil gives the built-in profile such a pad would get: the
    /// DualSense one for a DualSense, `generic-gamepad` otherwise; then
    /// `profileResolver` decides, as for a real pad. `kind` is the product
    /// category a match rule sees (nil: `DualSense` or `Gamepad`).
    @discardableResult
    func simulateConnect(name: String = "DualSense Wireless Controller",
                         isDualSense: Bool = true,
                         profileID: String? = nil,
                         kind: String? = nil) -> ConnectedController {
        let kind = kind ?? (isDualSense ? GCProductCategoryDualSense : "Gamepad")
        let pad = makePad(name: name,
                          kind: kind,
                          builtInProfileID: profileID ?? Self.profileID(forProductCategory: kind,
                                                                        isXboxGamepad: false),
                          identity: DeviceIdentity(productCategory: kind, name: name),
                          isDualSense: isDualSense,
                          device: nil)
        addPad(pad)
        return pad.info
    }

    /// Test hook: a press or release from a connected pad (`id`; nil means
    /// the active one), through the same slot check and de-dup as its input
    /// handlers. Ignored unless that pad is in the slot.
    func simulateControl(_ control: String, pressed: Bool, on id: String? = nil) {
        guard let padID = id ?? active?.id else { return }
        receive(control, pressed: pressed, from: padID)
    }

    /// Test hook: a standard gamepad element (`south`, `right-trigger`) of a
    /// connected pad (`id`; nil means the active one), turned into its
    /// profile's control as a real input handler's press is.
    func simulateElement(_ element: String, pressed: Bool, on id: String? = nil) {
        guard let padID = id ?? active?.id else { return }
        receiveElement(element, pressed: pressed, from: padID)
    }

    /// `simulateControl` for a DualSense button, whose control id is the
    /// enum's raw value.
    func simulateButton(_ button: ControllerButton, pressed: Bool, on id: String? = nil) {
        simulateControl(button.rawValue, pressed: pressed, on: id)
    }

    /// Test hook: a connected pad (`id`; nil means the active one) drops,
    /// through the same path as a GameController disconnect — if it was in
    /// the slot, its held buttons are released, then `onDisconnect` fires.
    /// Ignored when there is no such pad.
    func simulateDisconnect(_ id: String? = nil) {
        guard let target = id ?? active?.id,
              pads.contains(where: { $0.info.id == target }) else { return }
        removePad(id: target)
    }

    /// Test hook: what a pad's battery reads (`id`; nil means the active
    /// one), followed by a poll as the timer would run one. Ignored when
    /// there is no such simulated pad.
    func simulateBattery(level: Float, state: GCDeviceBattery.State, on id: String? = nil) {
        guard let target = id ?? active?.id,
              let index = pads.firstIndex(where: { $0.info.id == target && $0.device == nil }) else { return }
        pads[index].simulatedBattery = (level, state)
        pollBattery()
    }
}

/// One write to a pad's outputs, as recorded by
/// `ControllerService.recordedWrites` (tests only).
enum ControllerOutput: Equatable {
    case light(r: Float, g: Float, b: Float)
    case rumble(intensity: Float, duration: TimeInterval)
}

/// A recorded write and the controller it went to (tests only).
struct ControllerOutputRecord: Equatable {
    /// The `ConnectedController.id` written to; nil when the slot was empty.
    let controllerID: String?
    let output: ControllerOutput
}

/// Once-per-connection latch behind the low-battery warning. Fires only while
/// the pack is actually discharging (never charging/full/unknown), and treats
/// a 0.0 level as "not populated yet" — GameController reports zeros briefly
/// around connect before the real reading arrives.
struct BatteryWarningLatch {
    static let threshold: Float = 0.2

    private var didWarn = false

    mutating func reset() { didWarn = false }

    mutating func shouldWarn(level: Float?, state: GCDeviceBattery.State) -> Bool {
        guard !didWarn, state == .discharging,
              let level, level > 0, level < Self.threshold else { return false }
        didWarn = true
        return true
    }
}
