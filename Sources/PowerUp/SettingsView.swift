import SwiftUI
import AppKit
import AVFAudio
import CoreAudio
import Speech

// MARK: - Shared palette (used by SettingsView + MappingView)

enum SettingsPalette {
    // Forwards to the Device first tokens (DESIGN v2.72 B).
    static let background = Theme.drawer
    static let backgroundGradient = LinearGradient(colors: [Theme.drawer, Theme.drawer],
                                                   startPoint: .top, endPoint: .bottom)
    static let card = Theme.card
    static let border = Theme.cardBorder
    static let accent = Theme.accent
    static let danger = Theme.statusListening
}

// MARK: - SettingsView

struct SettingsView: View {
    var body: some View {
        TabView {
            GeneralSettingsTab()
                .tabItem { Label("General", systemImage: "gearshape") }

            DevicesSettingsTab()
                .tabItem { Label("Devices", systemImage: "headphones") }

            PluginsSettingsTab()
                .tabItem { Label("Plugins", systemImage: "puzzlepiece.extension") }

            VoiceSettingsTab()
                .tabItem { Label("Voice", systemImage: "waveform") }

            ButtonsSettingsTab()
                .tabItem { Label("Buttons", systemImage: "gamecontroller") }

            FeedbackSettingsTab()
                .tabItem { Label("Feedback", systemImage: "bolt.horizontal.circle") }

            RemoteSettingsTab()
                .tabItem { Label("Remote", systemImage: "antenna.radiowaves.left.and.right") }
        }
        .frame(minWidth: 640, minHeight: 560)
        .background(SettingsPalette.backgroundGradient)
        .preferredColorScheme(.dark)
    }
}

// MARK: - Reusable section card

private struct SettingsCard<Content: View>: View {
    let title: String
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(title)
                .font(.headline)
                .foregroundStyle(SettingsPalette.accent)
            content
        }
        .padding(16)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(SettingsPalette.card)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .stroke(SettingsPalette.border, lineWidth: 1)
        )
    }
}

// MARK: - General tab

private struct GeneralSettingsTab: View {
    @EnvironmentObject var appState: AppState
    @EnvironmentObject var configStore: ConfigStore

    private var claudePathBinding: Binding<String> {
        Binding(
            get: { configStore.config.claudePath ?? "" },
            set: { newValue in
                let trimmed = newValue.trimmingCharacters(in: .whitespacesAndNewlines)
                configStore.config.claudePath = trimmed.isEmpty ? nil : trimmed
            }
        )
    }

    /// Draft of the comma-separated model cycle while the user types. The raw
    /// text is only parsed (trim whitespace, drop empties) and committed to
    /// `config.modelCycle` on submit or focus loss — normalizing on every
    /// keystroke would erase a just-typed trailing comma and make it impossible
    /// to type the list at all.
    @State private var modelCycleText = ""
    @FocusState private var modelCycleFocused: Bool

    private func commitModelCycle() {
        let items = modelCycleText
            .split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        configStore.config.modelCycle = items
        modelCycleText = items.joined(separator: ", ")
    }

    /// Resolved once, off the main thread — the login-shell probe inside
    /// resolveClaudeBinary is far too slow to run inside `body`.
    @State private var autoDetectedPath = "Detecting…"

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                SettingsCard(title: "Project") {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Image(systemName: "folder")
                                .foregroundStyle(SettingsPalette.accent)
                            Text(configStore.config.projectDir ?? "No folder chosen")
                                .foregroundStyle(configStore.config.projectDir == nil ? .secondary : .primary)
                                .lineLimit(1)
                                .truncationMode(.middle)
                            Spacer()
                            Button("Choose…") {
                                appState.chooseProjectDirectory()
                            }
                        }

                        if configStore.config.recentProjectDirs.count > 1 {
                            Divider()
                            Text("Recent projects — each keeps its own conversation. Map \"Cycle Project\" to a button to switch hands-free.")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                            ForEach(configStore.config.recentProjectDirs, id: \.self) { path in
                                HStack {
                                    Text((path as NSString).lastPathComponent)
                                        .lineLimit(1)
                                        .help(path)
                                    Spacer()
                                    if path == configStore.config.projectDir {
                                        Text("current")
                                            .font(.caption)
                                            .foregroundStyle(.secondary)
                                    } else {
                                        Button("Switch") {
                                            appState.switchProject(to: path)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                SettingsCard(title: "Harness") {
                    VStack(alignment: .leading, spacing: 10) {
                        Picker("Harness", selection: $configStore.config.harnessKind) {
                            ForEach(ViewLogic.shownHarnessKinds(config: configStore.config), id: \.self) { kind in
                                Text(kind == "acp" ? "ACP agent" : "Claude Code (built-in)").tag(kind)
                            }
                        }
                        .pickerStyle(.segmented)
                        .labelsHidden()

                        if configStore.config.harnessKind == "acp" {
                            Picker("Agent", selection: $configStore.config.acpAgent) {
                                ForEach(ViewLogic.shownACPAgents(config: configStore.config), id: \.self) { agent in
                                    Text(AppConfig.acpAgentDisplayName(agent)).tag(agent)
                                }
                            }
                            .pickerStyle(.menu)

                            if configStore.config.acpAgent == "custom" {
                                TextField("/path/to/agent acp", text: $configStore.config.acpCustomCommand)
                                    .textFieldStyle(.roundedBorder)
                            }

                            Text("ACP (Agent Client Protocol) drives other coding agents with the same controller and voice. Notes: Model and Model Cycle must use the agent's own model ids (e.g. openai/gpt-5.3-chat-latest, or leave Default), the effort setting doesn't apply, and cost isn't reported. Switching takes effect with your next message.")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }

                SettingsCard(title: "Model") {
                    Picker("Model", selection: $configStore.config.model) {
                        Text("Default").tag("default")
                        Text("Sonnet").tag("sonnet")
                        Text("Opus").tag("opus")
                        Text("Haiku").tag("haiku")
                        Text("Fable").tag("fable")
                    }
                    .pickerStyle(.menu)
                    .labelsHidden()
                }

                SettingsCard(title: "Effort") {
                    VStack(alignment: .leading, spacing: 8) {
                        Picker("Effort", selection: $configStore.config.effort) {
                            Text("Default").tag("default")
                            Text("Low").tag("low")
                            Text("Medium").tag("medium")
                            Text("High").tag("high")
                            Text("Extra High").tag("xhigh")
                            Text("Ultra (dynamic workflows)").tag("max")
                        }
                        .pickerStyle(.menu)
                        .labelsHidden()

                        if configStore.config.effort == "max" {
                            Text("Ultra runs Claude Code at maximum effort and asks it to orchestrate dynamic multi-agent workflows on substantial tasks (your prompts carry the \"ultracode\" keyword). Built-in Claude Code only — expect deeper, slower, costlier turns.")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }

                SettingsCard(title: "Model Cycle") {
                    VStack(alignment: .leading, spacing: 6) {
                        TextField("sonnet, opus, haiku, fable", text: $modelCycleText)
                            .textFieldStyle(.roundedBorder)
                            .focused($modelCycleFocused)
                            .onSubmit { commitModelCycle() }
                        Text("Aliases the Cycle Model button steps through")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }

                SettingsCard(title: "Permission Mode") {
                    VStack(spacing: 8) {
                        ForEach(PermissionModeOption.all, id: \.id) { option in
                            PermissionModeRow(
                                option: option,
                                isSelected: configStore.config.permissionMode == option.id
                            ) {
                                configStore.config.permissionMode = option.id
                            }
                        }
                    }
                }

                SettingsCard(title: "Claude Binary") {
                    VStack(alignment: .leading, spacing: 6) {
                        TextField("Override path (optional)", text: claudePathBinding)
                            .textFieldStyle(.roundedBorder)
                        Text("Auto-detected: \(autoDetectedPath)")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }

                SettingsCard(title: "Session") {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Session ID")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            Text(configStore.config.lastSessionID ?? "None")
                                .font(.system(.body, design: .monospaced))
                        }
                        Spacer()
                        Button("New Session") {
                            appState.newSession()
                        }
                    }
                }
            }
            .padding(20)
        }
        .background(SettingsPalette.background)
        .onAppear {
            modelCycleText = configStore.config.modelCycle.joined(separator: ", ")
        }
        .onChange(of: modelCycleFocused) { _, focused in
            if !focused { commitModelCycle() }
        }
        .onChange(of: configStore.config.modelCycle) { _, newValue in
            // Reflect changes made elsewhere (reset, hand-edited config) —
            // but never while the user is mid-edit in this very field.
            if !modelCycleFocused {
                modelCycleText = newValue.joined(separator: ", ")
            }
        }
        .task {
            let detected = await Task.detached(priority: .utility) {
                ClaudeService.resolveClaudeBinary(override: nil)
            }.value
            autoDetectedPath = detected ?? "Not found — install claude or set a path below."
        }
    }
}

private struct PermissionModeOption {
    let id: String
    let title: String
    let explanation: String
    let isDangerous: Bool

    static let all: [PermissionModeOption] = [
        PermissionModeOption(
            id: "acceptEdits",
            title: "Accept Edits (Recommended)",
            explanation: "Automatically accepts file edits; still asks before other risky actions.",
            isDangerous: false
        ),
        PermissionModeOption(
            id: "default",
            title: "Default",
            explanation: "Asks for your approval before edits and other risky actions.",
            isDangerous: false
        ),
        PermissionModeOption(
            id: "plan",
            title: "Plan",
            explanation: "Claude plans out changes but won't apply anything until you approve.",
            isDangerous: false
        ),
        PermissionModeOption(
            id: "bypassPermissions",
            title: "Bypass Permissions",
            explanation: "Auto-approves everything, including risky actions. Use with caution.",
            isDangerous: true
        )
    ]
}

private struct PermissionModeRow: View {
    let option: PermissionModeOption
    let isSelected: Bool
    let select: () -> Void

    var body: some View {
        Button(action: select) {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: isSelected ? "largecircle.fill.circle" : "circle")
                    .foregroundStyle(option.isDangerous ? SettingsPalette.danger : SettingsPalette.accent)
                VStack(alignment: .leading, spacing: 2) {
                    Text(option.title)
                        .fontWeight(.medium)
                        .foregroundStyle(option.isDangerous ? SettingsPalette.danger : .primary)
                    Text(option.explanation)
                        .font(.caption)
                        .foregroundStyle(option.isDangerous ? SettingsPalette.danger.opacity(0.85) : .secondary)
                }
                Spacer()
            }
            .padding(10)
            .background(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(isSelected ? SettingsPalette.accent.opacity(0.12) : Color.white.opacity(0.02))
            )
        }
        .buttonStyle(.plain)
    }
}

// MARK: - Devices tab

/// The three slots together (DESIGN.md v2.7 addendum §B, ADR 0013), in the
/// order Controller, Input, Output. The Controller rows come from the pure
/// `ControllerPicker`; the Input and Output pickers are v2.5's, moved here
/// unchanged.
private struct DevicesSettingsTab: View {
    @EnvironmentObject var appState: AppState
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var controller: ControllerService
    @EnvironmentObject var audioDevices: AudioDeviceStore
    @EnvironmentObject var speech: SpeechService
    @EnvironmentObject var tts: TTSService
    /// The input level meter runs only while this tab is on screen and its
    /// window shows, and pauses while a dictation capture has the
    /// microphone (DESIGN v2.53).
    @StateObject private var meter = InputLevelMeter()

    /// The device dictation would listen on: the pick, else the default
    /// (resolved, so a new default restarts the meter on it).
    private var meterInputID: AudioDeviceID? {
        audioDevices.resolvedInputDeviceID(forUID: configStore.config.audioInputUID)
    }

    private var captureRunning: Bool {
        appState.isPTTActive || speech.isListening
    }

    var body: some View {
        let pinnedID = configStore.config.controllerDeviceID
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                SettingsCard(title: "Devices") {
                    VStack(alignment: .leading, spacing: 12) {
                        Text("PowerUp uses one device in each slot: the Controller you press, the Input microphone it listens to, and the Output speaker it talks through. Any other device is ignored.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)

                        Picker("Controller", selection: $configStore.config.controllerDeviceID) {
                            ForEach(ControllerPicker.rows(connected: ViewLogic.pickableControllers(
                                                              controller.connected, pinnedID: pinnedID,
                                                              config: configStore.config),
                                                          active: controller.active,
                                                          pinnedID: pinnedID)) { row in
                                Text(row.title)
                                    .foregroundStyle(row.isConnected ? .primary : .secondary)
                                    .tag(row.pin)
                            }
                        }
                        .pickerStyle(.menu)

                        Text(ControllerPicker.note(connected: controller.connected,
                                                   active: controller.active,
                                                   pinnedID: pinnedID))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)

                        pairNewController

                        Divider()

                        Picker("Input", selection: $configStore.config.audioInputUID) {
                            Text("System Default").tag(String?.none)
                            ForEach(audioDevices.inputDevices) { device in
                                Text(device.name).tag(String?.some(device.uid))
                            }
                            // Keep an unplugged pick selectable/visible instead
                            // of silently snapping the picker back to default.
                            if let uid = configStore.config.audioInputUID,
                               audioDevices.inputDevice(forUID: uid) == nil {
                                Text("(Disconnected device)").tag(String?.some(uid))
                            }
                        }
                        .pickerStyle(.menu)

                        inputLevel

                        HStack {
                            Picker("Output", selection: $configStore.config.audioOutputUID) {
                                Text("System Default").tag(String?.none)
                                ForEach(audioDevices.outputDevices) { device in
                                    Text(device.name).tag(String?.some(device.uid))
                                }
                                if let uid = configStore.config.audioOutputUID,
                                   audioDevices.outputDevice(forUID: uid) == nil {
                                    Text("(Disconnected device)").tag(String?.some(uid))
                                }
                            }
                            .pickerStyle(.menu)

                            // The reply route (the Output pick), even with
                            // spoken replies off, as Test Voice plays.
                            Button("Play Test Sound") {
                                tts.speak(ViewLogic.speakerTestPhrase,
                                          voiceID: configStore.config.ttsVoiceID,
                                          rate: configStore.config.ttsRate,
                                          language: "en")
                            }
                        }

                        Text("Dictation listens on the Input microphone and replies speak through the Output speaker. If one unplugs mid-session, PowerUp falls back to the system default and switches back when it returns.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }

                SettingsCard(title: "Registered Devices") {
                    RegisteredDevicesSection()
                }

                SettingsCard(title: "Pedals and Macro Keys") {
                    KeyboardKeysSection()
                }

                SettingsCard(title: "Media Keys") {
                    MediaKeysSection(source: appState.mediaKeySource)
                }
            }
            .padding(20)
        }
        .background(SettingsPalette.background)
        // Minimizing the window or hiding the app fires no onDisappear.
        .background(WindowVisibilityObserver { visible in
            meter.setWindowVisible(visible)
        })
        .onAppear {
            meter.setPaused(captureRunning)
            meter.start(inputDeviceID: meterInputID)
        }
        .onDisappear { meter.stop() }
        .onChange(of: configStore.config.audioInputUID) { _, _ in
            meter.start(inputDeviceID: meterInputID)
        }
        .onChange(of: audioDevices.inputDevices) { _, _ in
            meter.start(inputDeviceID: meterInputID)
        }
        .onChange(of: audioDevices.defaultInputDeviceID) { _, _ in
            meter.start(inputDeviceID: meterInputID)
        }
        .onChange(of: captureRunning) { _, running in
            meter.setPaused(running)
        }
    }

    /// The Input microphone's live level, its caption, and what to do when
    /// the meter can't run.
    @ViewBuilder private var inputLevel: some View {
        VStack(alignment: .leading, spacing: 6) {
            ProgressView(value: ViewLogic.inputMeterFraction(rms: meter.level ?? 0))
                .progressViewStyle(.linear)
                .accessibilityLabel("Input level")
            Text(ViewLogic.inputMeterCaption)
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if meter.access == .notDetermined {
                Button("Check Microphone") {
                    Task { await meter.requestAccess() }
                }
            }
            if let problem = meter.problem {
                Text(problem)
                    .font(.caption)
                    .foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true)
                if meter.access == .denied {
                    Button("Open Privacy Settings") {
                        Self.openSettingsPane(["x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"])
                    }
                }
            }
        }
    }

    /// The always-shown pairing shortcut: one line and System Settings →
    /// Bluetooth.
    private var pairNewController: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("Pair a new controller")
                Spacer()
                Button("Open Bluetooth Settings") {
                    Self.openSettingsPane(["x-apple.systempreferences:com.apple.BluetoothSettings",
                                           "x-apple.systempreferences:com.apple.preferences.Bluetooth"])
                }
            }
            Text(ViewLogic.pairingLine)
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    /// Opens the first System Settings link this macOS takes: the panes'
    /// anchors have moved between releases.
    private static func openSettingsPane(_ links: [String]) {
        for link in links {
            if let url = URL(string: link), NSWorkspace.shared.open(url) { return }
        }
    }
}

/// Tells its view whether the window it sits in shows on screen. Occlusion
/// covers a minimized window, a hidden app (Cmd+H), another Space and a
/// window fully covered by others, none of which fires `onDisappear`; the
/// input level meter stops for all of them (DESIGN v2.53), and Settings →
/// Buttons' test mode turns off (DESIGN v2.55).
struct WindowVisibilityObserver: NSViewRepresentable {
    let onChange: (Bool) -> Void

    func makeNSView(context: Context) -> ObserverView {
        let view = ObserverView()
        view.onChange = onChange
        return view
    }

    func updateNSView(_ view: ObserverView, context: Context) {
        view.onChange = onChange
    }

    final class ObserverView: NSView {
        var onChange: ((Bool) -> Void)?
        private var observer: NSObjectProtocol?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let observer {
                NotificationCenter.default.removeObserver(observer)
            }
            observer = nil
            guard let window else { return }
            observer = NotificationCenter.default.addObserver(
                forName: NSWindow.didChangeOcclusionStateNotification,
                object: window, queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.report() }
            }
            // After this layout pass: a published change inside a view
            // update is dropped.
            DispatchQueue.main.async { [weak self] in self?.report() }
        }

        private func report() {
            guard let window else { return }
            onChange?(window.occlusionState.contains(.visible))
        }
    }
}

/// Devices scripts and plugins registered over the PowerUp protocol (DESIGN
/// v2.26): each is inert until picked in the Controller menu, and may start
/// the microphone only once allowed here.
private struct RegisteredDevicesSection: View {
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var controller: ControllerService

    /// Connected registered devices by profile id, then trusted ones that
    /// are not connected, so a grant can always be taken back.
    private var rows: [(profileID: String, name: String, connected: Bool)] {
        var seen = Set<String>()
        var rows: [(String, String, Bool)] = []
        for device in controller.connected
        where device.id.hasPrefix(ControllerService.registeredKind + "/") && seen.insert(device.profileID).inserted {
            rows.append((device.profileID, device.displayName, true))
        }
        for id in configStore.config.trustedDeviceProfiles where seen.insert(id).inserted {
            rows.append((id, DeviceProfile.registered[id]?.displayName ?? id, false))
        }
        return rows
    }

    private func trust(_ profileID: String) -> Binding<Bool> {
        Binding {
            configStore.config.trustedDeviceProfiles.contains(profileID)
        } set: { allowed in
            configStore.config.setDeviceTrust(profileID, trusted: allowed)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("A script or plugin can present itself as a controller over the PowerUp protocol. It does nothing until you pick it in the Controller menu above, and it can't start the microphone until you allow it here.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if rows.isEmpty {
                Text("No device is registered right now.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            ForEach(rows, id: \.profileID) { row in
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(row.name)
                        Text(row.connected ? row.profileID : "\(row.profileID) — not connected")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Toggle("May start the microphone", isOn: trust(row.profileID))
                }
            }
        }
    }
}

/// The keyboard profile's switch (DESIGN v2.22): F13–F24 from a pedal or
/// macropad, working beside the controller whatever app is in front. Off by
/// default; Input Monitoring is explained here before macOS asks.
private struct KeyboardKeysSection: View {
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var keySource: KeySourceService

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Toggle("Use F13–F20 keys (pedals and macro pads)", isOn: $configStore.config.keyboardKeysEnabled)

            Text("Holding F13 talks and F14 dictates to the prompt box, like the controller's triggers, while any app is in front — handy for a foot pedal. PowerUp only listens for these keys: they still reach the app in front, and ⌘ shortcuts are unchanged. Map them in Settings → Buttons → Keys. They work alongside the controller.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)

            switch keySource.status {
            case .off:
                EmptyView()
            case .listening:
                Label("Listening for F13–F20", systemImage: "checkmark.circle.fill")
                    .font(.caption)
                    .foregroundStyle(.green)
            case .needsPermission:
                VStack(alignment: .leading, spacing: 8) {
                    Text("To see these keys while another app is in front, macOS needs to allow PowerUp under Input Monitoring. PowerUp only reacts to F13–F20; it does not record or store anything you type.")
                        .font(.caption)
                        .fixedSize(horizontal: false, vertical: true)
                    HStack {
                        Button("Allow Input Monitoring…") { keySource.requestPermission() }
                        Button("Check Again") { keySource.refreshPermission() }
                    }
                    Text("macOS may ask you to quit and reopen PowerUp after you allow it. The permission sticks across rebuilds only when the app is stably signed — run scripts/setup-signing.sh once (details in the README).")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            case .unavailable:
                Text("macOS would not let PowerUp listen for these keys. Turn the switch off and on again, or check System Settings → Privacy & Security → Input Monitoring.")
                    .font(.caption)
                    .foregroundStyle(SettingsPalette.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .onAppear { keySource.refreshPermission() }
    }
}

/// The media-keys profile's switch (DESIGN v2.23): play/pause, next,
/// previous, volume and mute as PowerUp buttons. Off by default, and blunt
/// about what it takes from other apps. The tap that takes the keys needs
/// Accessibility, asked for through Remote Control's own Grant Access flow.
private struct MediaKeysSection: View {
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var remote: RemoteControlService
    @ObservedObject var source: KeySourceService

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Toggle("Use the media keys as PowerUp buttons", isOn: $configStore.config.mediaKeysEnabled)

            Text("While this is on, a media key you give an action in Settings → Buttons → Media Keys is taken from every other app: if play/pause is mapped, it no longer plays or pauses your music, and a mapped volume key no longer changes the volume. Keys left at Nothing keep working as usual. Turn this off to give the keys back.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)

            switch source.status {
            case .off:
                EmptyView()
            case .listening:
                Label("Media keys with an action go to PowerUp", systemImage: "checkmark.circle.fill")
                    .font(.caption)
                    .foregroundStyle(.green)
            case .needsPermission:
                VStack(alignment: .leading, spacing: 8) {
                    Text("Taking a key from other apps needs Accessibility access — the same access Remote Control uses to type into other apps.")
                        .font(.caption)
                        .fixedSize(horizontal: false, vertical: true)
                    HStack {
                        AvailabilityDot(isGood: false)
                        Text("Access needed").foregroundStyle(SettingsPalette.danger)
                        Spacer()
                        Button("Grant Access") { source.requestPermission() }
                    }
                    Text("A grant sticks across rebuilds only when the app is stably signed — run scripts/setup-signing.sh once (details in the README).")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            case .unavailable:
                Text("macOS would not let PowerUp take the media keys. Turn the switch off and on again, or check System Settings → Privacy & Security → Accessibility.")
                    .font(.caption)
                    .foregroundStyle(SettingsPalette.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        // The trust flow re-checks for a while after prompting; when it flips
        // AppState's sync picks it up, and opening the tab checks too.
        .onAppear { source.refreshPermission() }
        .onChange(of: remote.axTrusted) { _ in source.refreshPermission() }
    }
}

// MARK: - Voice tab

// MARK: - Plugins tab (DESIGN v2.29)

/// Every profile and harness PowerUp knows, from the core's plugin list:
/// where each came from, whether it is on, why it can't be used, and for a
/// device a script registered, whether it may start the microphone.
private struct PluginsSettingsTab: View {
    @EnvironmentObject var appState: AppState

    var body: some View {
        PluginsList(appState: appState, library: appState.profileLibrary)
    }
}

private struct PluginsList: View {
    @ObservedObject var appState: AppState
    @ObservedObject var library: ProfileLibrary
    @EnvironmentObject var configStore: ConfigStore

    private func enabled(_ entry: CoreBridge.PluginEntry) -> Binding<Bool> {
        Binding {
            ViewLogic.pluginIsOn(entry)
        } set: { on in
            configStore.config.setPlugin(entry.key, enabled: on)
        }
    }

    private func trusted(_ entry: CoreBridge.PluginEntry) -> Binding<Bool> {
        Binding {
            entry.trusted ?? false
        } set: { allowed in
            configStore.config.setDeviceTrust(entry.id, trusted: allowed)
        }
    }

    var body: some View {
        // Reading the config here makes the list follow each toggle.
        let _ = configStore.config.disabledPlugins
        let entries = appState.pluginInventory
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                Text("A plugin adds a profile or a harness to PowerUp. Turning one off hides it from the pickers; anything in use right now keeps working. This is a list, not a store: new profiles come from files you add or scripts you run.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)

                ForEach(ViewLogic.pluginGroups(entries), id: \.title) { group in
                    SettingsCard(title: group.title) {
                        VStack(alignment: .leading, spacing: 12) {
                            if group.title == "Profiles" {
                                HStack {
                                    Text(library.directory.path)
                                        .font(.caption.monospaced())
                                        .foregroundStyle(.secondary)
                                        .lineLimit(1)
                                        .truncationMode(.middle)
                                        .help(library.directory.path)
                                    Spacer()
                                    Button("Show Folder") {
                                        try? FileManager.default.createDirectory(at: library.directory,
                                                                                 withIntermediateDirectories: true)
                                        NSWorkspace.shared.open(library.directory)
                                    }
                                    Button("Rescan") { library.rescan() }
                                }
                            }
                            ForEach(group.entries, id: \.rowID) { entry in
                                PluginRow(entry: entry, enabled: enabled(entry), trusted: trusted(entry))
                            }
                        }
                    }
                }
            }
            .padding(20)
        }
    }
}

private struct PluginRow: View {
    let entry: CoreBridge.PluginEntry
    let enabled: Binding<Bool>
    let trusted: Binding<Bool>

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(entry.displayName)
                    Text(ViewLogic.pluginSource(entry))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Toggle("On", isOn: enabled)
                    .toggleStyle(.switch)
                    .labelsHidden()
                    .disabled(ViewLogic.pluginProblem(entry) != nil)
                    .help(ViewLogic.pluginIsOn(entry) ? "Shown in the pickers" : "Hidden from the pickers")
            }
            if let problem = ViewLogic.pluginProblem(entry) {
                Text(problem)
                    .font(.caption)
                    .foregroundStyle(SettingsPalette.danger)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            }
            if entry.trusted != nil {
                Toggle("May start the microphone", isOn: trusted)
                    .font(.caption)
            }
        }
    }
}

private struct VoiceSettingsTab: View {
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var speech: SpeechService
    @EnvironmentObject var tts: TTSService

    private var authLabel: String {
        switch speech.authState {
        case .unknown: return "Not Requested"
        case .authorized: return "Authorized"
        case .denied: return "Denied"
        }
    }

    private var authColor: Color {
        switch speech.authState {
        case .unknown: return .secondary
        case .authorized: return .green
        case .denied: return SettingsPalette.danger
        }
    }

    /// Every locale the speech recognizer supports, named in the user's UI
    /// language ("English (United States) — en-US"), sorted by name. If the
    /// saved value isn't supported (hand-edited config, removed locale), it's
    /// kept as an extra row so the picker never shows a lie — and gets a
    /// warning label so the fix is obvious.
    private var supportedSpeechLocales: [(identifier: String, name: String)] {
        var options = SFSpeechRecognizer.supportedLocales().map { locale -> (identifier: String, name: String) in
            let identifier = locale.identifier.replacingOccurrences(of: "_", with: "-")
            let name = Locale.current.localizedString(forIdentifier: locale.identifier) ?? identifier
            return (identifier, "\(name) — \(identifier)")
        }
        options.sort { $0.name < $1.name }

        let current = configStore.config.localeID
        if !options.contains(where: { $0.identifier == current }) {
            options.insert((current, "\(current) — not supported on this Mac"), at: 0)
        }
        return options
    }

    /// Test phrase + routing language matched to the currently selected voice.
    /// A fixed English phrase would always detect "en" and resolution rule 2
    /// would route past a non-English selection to the best en voice — the
    /// user would press Test Voice and never hear the voice they just picked.
    /// Speaking a phrase in the voice's own language (with the language pinned)
    /// makes every selection auditionable.
    private var testVoiceSample: (phrase: String, language: String?) {
        let english = "This is how PowerUp will sound when Claude replies."
        guard let id = configStore.config.ttsVoiceID,
              let voice = AVSpeechSynthesisVoice(identifier: id) else {
            return (english, nil)
        }
        let lang = voice.language.split(separator: "-").first.map(String.init)?.lowercased() ?? "en"
        switch lang {
        case "zh": return ("你好，这是 PowerUp 朗读 Claude 回复时的声音。", "zh")
        case "ja": return ("こんにちは。これは PowerUp が Claude の返信を読み上げる声です。", "ja")
        case "ko": return ("안녕하세요. PowerUp이 Claude의 답변을 읽어 줄 때 이런 목소리로 들립니다.", "ko")
        default: return (english, lang)
        }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                SettingsCard(title: "Text to Speech") {
                    VStack(alignment: .leading, spacing: 12) {
                        Toggle("Speak Claude's replies", isOn: $configStore.config.ttsEnabled)

                        Picker("Voice", selection: $configStore.config.ttsVoiceID) {
                            Text("Automatic (Best Available)").tag(String?.none)
                            ForEach(tts.availableVoices) { voice in
                                // voice.name is already "Name (language) · Quality".
                                Text(voice.name).tag(String?.some(voice.id))
                            }
                        }
                        .pickerStyle(.menu)

                        Text("Your chosen voice speaks replies in its own language. Replies in another language use the best installed voice for that language.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)

                        Toggle("Summarize long replies (uses a fast model)", isOn: $configStore.config.speakSummaries)
                        Text("When a reply is long, a lightweight model writes a one-to-two-sentence conclusion and PowerUp speaks that instead of the whole reply — the full text stays in the transcript, and Replay Last Reply still reads it in full. Uses your claude login; each summary costs a fraction of a cent. If the summary can't be made, the full reply is spoken as usual.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)

                        VStack(alignment: .leading, spacing: 4) {
                            Text("Speaking Rate")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            Slider(value: $configStore.config.ttsRate, in: 0.3...0.7)
                        }

                        Stepper(
                            "Max spoken characters: \(configStore.config.maxSpokenChars) (0 = no limit)",
                            value: $configStore.config.maxSpokenChars,
                            in: 0...2000,
                            step: 50
                        )

                        Button("Test Voice") {
                            let sample = testVoiceSample
                            tts.speak(
                                sample.phrase,
                                voiceID: configStore.config.ttsVoiceID,
                                rate: configStore.config.ttsRate,
                                language: sample.language
                            )
                        }
                    }
                }

                SettingsCard(title: "Voice Quality") {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("For a much nicer voice, download an Enhanced or Premium voice (System Settings → Accessibility → Spoken Content → System Voice → Manage Voices…), then pick it here.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                        Button("Open Voice Settings") {
                            if let url = URL(string: "x-apple.systempreferences:com.apple.preference.universalaccess") {
                                NSWorkspace.shared.open(url)
                            }
                        }
                    }
                }

                SettingsCard(title: "Speech Recognition") {
                    VStack(alignment: .leading, spacing: 12) {
                        Picker("Language you speak", selection: $configStore.config.localeID) {
                            ForEach(supportedSpeechLocales, id: \.identifier) { option in
                                Text(option.name).tag(option.identifier)
                            }
                        }
                        .frame(maxWidth: 380, alignment: .leading)

                        Text("Push-to-talk transcribes what you say in THIS language. If your dictation comes out as gibberish or the wrong script, this doesn't match the language you're speaking.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)

                        Toggle("On-device recognition", isOn: $configStore.config.onDeviceRecognition)
                        Text("Keeps audio on your Mac and works offline, but is noticeably less accurate. Leave off for the best recognition.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)

                        HStack {
                            Text("Authorization:")
                                .foregroundStyle(.secondary)
                            Text(authLabel)
                                .fontWeight(.medium)
                                .foregroundStyle(authColor)
                            Spacer()
                            Button("Request Permissions") {
                                Task { _ = await speech.requestPermissionsIfNeeded() }
                            }
                        }
                    }
                }
            }
            .padding(20)
        }
        .background(SettingsPalette.background)
        .onChange(of: configStore.config.localeID) { _, newValue in
            speech.configure(localeID: newValue, onDevice: configStore.config.onDeviceRecognition)
        }
        .onChange(of: configStore.config.onDeviceRecognition) { _, newValue in
            speech.configure(localeID: configStore.config.localeID, onDevice: newValue)
        }
    }
}

// MARK: - Buttons tab

private struct ButtonsSettingsTab: View {
    var body: some View {
        MappingView()
            .background(SettingsPalette.background)
    }
}

// MARK: - Feedback tab

private struct FeedbackSettingsTab: View {
    @EnvironmentObject var configStore: ConfigStore

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                SettingsCard(title: "Controller Feedback") {
                    VStack(alignment: .leading, spacing: 12) {
                        Toggle("Haptic feedback", isOn: $configStore.config.hapticsEnabled)
                        lightBarToggle
                    }
                }
            }
            .padding(20)
        }
        .background(SettingsPalette.background)
    }

    /// The Light bar toggle, or — on a macOS that ignores apps' light-bar
    /// writes (#203, DESIGN v2.18) — a disabled, off toggle with the reason.
    /// The saved `lightEnabled` is left alone, so the choice comes back if a
    /// later macOS honours the light again.
    @ViewBuilder
    private var lightBarToggle: some View {
        if ControllerService.lightBarWorksOnThisMac {
            Toggle("Light bar", isOn: $configStore.config.lightEnabled)
        } else {
            Toggle("Light bar", isOn: .constant(false))
                .disabled(true)
            Text("This version of macOS doesn't let apps change the controller's light bar, so it keeps the color macOS gives it.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

// MARK: - Remote tab

/// Small filled/outline dot used throughout this tab for availability at a
/// glance (cmux reachable, Accessibility granted, listener running).
private struct AvailabilityDot: View {
    let isGood: Bool

    var body: some View {
        Circle()
            .fill(isGood ? Color.green : SettingsPalette.danger)
            .frame(width: 8, height: 8)
    }
}

/// One row of the "Specific app" picker: a running, user-facing app with a
/// usable (non-empty) bundle identifier.
private struct RunningAppChoice: Identifiable, Hashable {
    let id: String     // bundle identifier — non-empty by construction
    let name: String
}

private struct RemoteSettingsTab: View {
    @EnvironmentObject var appState: AppState
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var remote: RemoteControlService
    @EnvironmentObject var listener: RemoteListener

    @State private var hookState: HookInstaller.InstallState = .notInstalled
    @State private var hookActionError: String?
    /// An old settings file that still registers PowerUp's hooks after the
    /// Claude Code settings folder moved (DESIGN v2.71 E).
    @State private var previousSettingsPath: String?

    /// Cached rather than recomputed in `body` — `NSWorkspace` enumeration on
    /// every render is wasteful, and the list only changes when apps launch/quit.
    @State private var runningApps: [RunningAppChoice] = []

    /// Draft of the port while the user types; committed (and validated) only
    /// on submit or focus loss. Writing per keystroke would rebind the listener
    /// to every partial number ("4", "48", "480"…) on the way to the real one.
    @State private var portText = ""
    @FocusState private var portFocused: Bool

    // MARK: Bindings

    private var workspaceBinding: Binding<String?> {
        Binding(
            get: { configStore.config.remoteCmuxWorkspace },
            set: { configStore.config.remoteCmuxWorkspace = $0 }
        )
    }

    private var surfaceBinding: Binding<String> {
        Binding(
            get: { configStore.config.remoteCmuxSurface ?? "" },
            set: { newValue in
                let trimmed = newValue.trimmingCharacters(in: .whitespacesAndNewlines)
                configStore.config.remoteCmuxSurface = trimmed.isEmpty ? nil : trimmed
            }
        )
    }

    private var cmuxPasswordBinding: Binding<String> {
        Binding(
            get: { configStore.config.remoteCmuxPassword ?? "" },
            set: { newValue in
                configStore.config.remoteCmuxPassword = newValue.isEmpty ? nil : newValue
            }
        )
    }

    private var appBundleBinding: Binding<String?> {
        Binding(
            get: { configStore.config.remoteAppBundleID },
            set: { configStore.config.remoteAppBundleID = $0 }
        )
    }

    /// Only regular, user-facing apps with a real bundle identifier — an app
    /// without one can't be targeted (it would silently fall back to
    /// "frontmost"), and duplicate/nil ForEach ids break SwiftUI identity.
    private static func currentRunningApps() -> [RunningAppChoice] {
        NSWorkspace.shared.runningApplications
            .filter { $0.activationPolicy == .regular }
            .compactMap { app -> RunningAppChoice? in
                guard let bundleID = app.bundleIdentifier, !bundleID.isEmpty else { return nil }
                return RunningAppChoice(id: bundleID, name: app.localizedName ?? bundleID)
            }
            .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    private func refreshHookState() {
        hookState = HookInstaller.installState(
            port: Int(AppState.sanitizedPort(configStore.config.listenerPort)),
            token: configStore.config.listenerToken,
            settingsURL: appState.claudeSettingsURL
        )
        previousSettingsPath = appState.previousClaudeSettingsURL()?.path
    }

    /// The chosen folder, or "Default (~/.claude)".
    private var settingsFolderLabel: String {
        HookInstaller.absoluteFolder(configStore.config.claudeConfigDir)
            .map { ($0 as NSString).abbreviatingWithTildeInPath } ?? "Default (~/.claude)"
    }

    /// `CLAUDE_CONFIG_DIR` as this process sees it, only as a hint (ADR 0018
    /// point 2): nil when unset or already the chosen folder. An app started
    /// from Finder rarely inherits it.
    private var environmentHint: String? {
        guard let value = ProcessInfo.processInfo.environment["CLAUDE_CONFIG_DIR"]?
            .trimmingCharacters(in: .whitespacesAndNewlines), !value.isEmpty else { return nil }
        let chosen = appState.claudeSettingsURL.deletingLastPathComponent().path
        return HookInstaller.standardPath(value) == HookInstaller.standardPath(chosen) ? nil : value
    }

    private func commitPort() {
        let trimmed = portText.trimmingCharacters(in: .whitespacesAndNewlines)
        if let port = Int(trimmed), (1024...65535).contains(port) {
            configStore.config.listenerPort = port
        }
        // Snap the field back to whatever is actually stored (also undoes an
        // out-of-range or empty entry).
        portText = String(configStore.config.listenerPort)
        refreshHookState()
    }

    /// Human-readable label for a `remoteTargetKind` raw value. Kept local to
    /// this view rather than in Models.swift so this file's UI wording doesn't
    /// depend on another module's exact symbol shape — it only needs the raw
    /// strings `AppConfig.remoteTargetKinds` already publishes.
    private static func targetKindDisplayName(_ kind: String) -> String {
        switch kind {
        case "cmux": return "cmux (no permission needed)"
        case "app": return "Terminal / specific app"
        case "frontmost": return "Frontmost app"
        default: return kind.capitalized
        }
    }

    /// Common terminal apps offered as one-click presets when the "app"
    /// target kind is selected — sourced from `AppConfig.knownTerminalApps`,
    /// with cmux itself excluded: targeting cmux through keystroke injection
    /// would work, but the dedicated **cmux** target kind reaches it over a
    /// socket with no permission needed, so the UI steers people there instead.
    private static var terminalPresets: [RunningAppChoice] {
        AppConfig.knownTerminalApps
            .filter { $0.name.localizedCaseInsensitiveCompare("cmux") != .orderedSame }
            .map { RunningAppChoice(id: $0.bundleID, name: $0.name) }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                Text("cmux is the easiest target — it needs no macOS permission. Terminal/other apps use keystroke injection and require Accessibility.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)

                modeSection
                if configStore.config.controlMode == "remote" {
                    targetSection
                    accessibilitySection
                }
                readBackSection
            }
            .padding(20)
        }
        .background(SettingsPalette.background)
        .task {
            remote.refreshStatus()
            portText = String(configStore.config.listenerPort)
            runningApps = Self.currentRunningApps()
            refreshHookState()
        }
        .onChange(of: portFocused) { _, focused in
            if !focused { commitPort() }
        }
        .onChange(of: configStore.config.claudeConfigDir) { _, _ in
            refreshHookState()
        }
    }

    // MARK: Mode

    private var modeSection: some View {
        SettingsCard(title: "Control Mode") {
            VStack(alignment: .leading, spacing: 10) {
                Picker("Control Mode", selection: $configStore.config.controlMode) {
                    Text("Built-in").tag("builtin")
                    Text("Remote").tag("remote")
                }
                .pickerStyle(.segmented)
                .labelsHidden()

                VStack(alignment: .leading, spacing: 6) {
                    Text("Built-in — PowerUp runs and manages its own Claude Code session inside the project folder you choose.")
                        .font(.caption)
                        .foregroundStyle(configStore.config.controlMode == "builtin" ? .primary : .secondary)
                    Text("Remote — PowerUp sends your voice and button presses into an existing terminal or cmux session instead, and reads replies back via Claude Code hooks.")
                        .font(.caption)
                        .foregroundStyle(configStore.config.controlMode == "remote" ? .primary : .secondary)
                }
                .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    // MARK: Target

    private var targetSection: some View {
        SettingsCard(title: "Target") {
            VStack(alignment: .leading, spacing: 14) {
                Picker("Target Kind", selection: $configStore.config.remoteTargetKind) {
                    ForEach(AppConfig.remoteTargetKinds, id: \.self) { kind in
                        Text(Self.targetKindDisplayName(kind)).tag(kind)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()

                switch configStore.config.remoteTargetKind {
                case "cmux": cmuxTarget
                case "app": appTarget
                default: frontmostTarget
                }

                Toggle("Press Enter after sending text", isOn: $configStore.config.remoteAutoSubmit)
            }
        }
    }

    private var cmuxTarget: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                AvailabilityDot(isGood: remote.cmuxAvailable)
                Text(remote.cmuxAvailable ? "cmux is available" : "cmux can't be reached")
                    .font(.caption)
                    .foregroundStyle(remote.cmuxAvailable ? .secondary : SettingsPalette.danger)
                Spacer()
                Button("Test connection") { remote.refreshStatus() }
            }

            if !remote.cmuxAvailable, let detail = remote.cmuxStatusDetail {
                Text(detail)
                    .font(.caption)
                    .foregroundStyle(SettingsPalette.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }

            Picker("Workspace", selection: workspaceBinding) {
                Text("Auto (selected workspace)").tag(String?.none)
                ForEach(remote.cmuxWorkspaces, id: \.ref) { workspace in
                    // displayName prefixes the short ref and falls back to it
                    // when the title is empty — two same-titled workspaces stay
                    // tellable apart, and an untitled one isn't a blank row.
                    Text(workspace.displayName).tag(String?.some(workspace.ref))
                }
            }
            .pickerStyle(.menu)

            TextField("Surface (optional)", text: surfaceBinding)
                .textFieldStyle(.roundedBorder)

            VStack(alignment: .leading, spacing: 4) {
                SecureField("cmux socket password (if using Password mode)", text: cmuxPasswordBinding)
                    .textFieldStyle(.roundedBorder)
                Text("cmux blocks outside apps by default. In cmux: Settings → Automation → set Socket control mode to Password (or Automation), then quit & reopen cmux. For Password mode, enter the same password here.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var appTarget: some View {
        VStack(alignment: .leading, spacing: 10) {
            if !Self.terminalPresets.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Quick pick")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    HStack(spacing: 8) {
                        ForEach(Self.terminalPresets) { preset in
                            Button(preset.name) {
                                configStore.config.remoteAppBundleID = preset.id
                            }
                            .buttonStyle(.bordered)
                            .tint(configStore.config.remoteAppBundleID == preset.id ? SettingsPalette.accent : nil)
                        }
                    }
                }
            }

            HStack {
                Picker("App", selection: appBundleBinding) {
                    Text("Choose an app…").tag(String?.none)
                    ForEach(runningApps) { app in
                        Text(app.name).tag(String?.some(app.id))
                    }
                }
                .pickerStyle(.menu)

                Button("Refresh") { runningApps = Self.currentRunningApps() }
            }

            Text("Text is typed into this app whenever you press a mapped button or finish dictating; the app is activated first.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var frontmostTarget: some View {
        Text("Text is typed into whatever app is frontmost at the moment you press a mapped button or finish dictating.")
            .font(.caption)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }

    // MARK: Accessibility

    private var accessibilitySection: some View {
        // Accessibility is ONLY needed for keystroke injection into a Frontmost/
        // Specific app. cmux drives the session over its own socket, so for a
        // cmux target this permission is irrelevant — don't alarm the user.
        let needsAX = configStore.config.remoteTargetKind != "cmux"
        return SettingsCard(title: "Accessibility") {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    if remote.axTrusted {
                        AvailabilityDot(isGood: true)
                        Text("Access granted").foregroundStyle(.secondary)
                    } else if needsAX {
                        AvailabilityDot(isGood: false)
                        Text("Access needed").foregroundStyle(SettingsPalette.danger)
                    } else {
                        Circle().fill(Color.secondary.opacity(0.5)).frame(width: 9, height: 9)
                        Text("Not required for cmux").foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button("Grant Access") { remote.requestAXTrust() }
                        .disabled(remote.axTrusted)
                }
                Text("Only Frontmost App and Specific App targets need this — cmux targets don't. Note: a grant sticks across rebuilds only when the app is stably signed — run scripts/setup-signing.sh once (details in the README).")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)

                if needsAX && !remote.axTrusted {
                    HStack {
                        Text("Or switch to cmux — it needs no permission")
                            .font(.caption)
                            .foregroundStyle(SettingsPalette.accent)
                        Spacer()
                        Button("Switch to cmux") {
                            configStore.config.remoteTargetKind = "cmux"
                        }
                    }
                }
            }
        }
    }

    // MARK: Read-back

    private var hookStatusLabel: String {
        switch hookState {
        case .notInstalled: return "Hooks not installed"
        case .installed: return "Hooks installed"
        case .outOfDate: return "Hooks installed (out of date — reinstall)"
        }
    }

    private var hookStatusColor: Color {
        switch hookState {
        case .installed: return .secondary
        case .notInstalled: return SettingsPalette.danger
        case .outOfDate: return Color.orange
        }
    }

    private var curlTestCommand: String {
        let port = AppState.sanitizedPort(configStore.config.listenerPort)
        let token = configStore.config.listenerToken
        return """
        curl -s -X POST -H "X-PowerUp-Token: \(token)" \
        --data '{"hook_event_name":"Stop","last_assistant_message":"hello"}' \
        http://127.0.0.1:\(port)/event
        """
    }

    private var readBackSection: some View {
        SettingsCard(title: "Read-back (Claude Code Hooks)") {
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 8) {
                    AvailabilityDot(isGood: listener.isRunning)
                    Text(listener.isRunning ? "Listener running" : "Listener stopped")
                        .foregroundStyle(listener.isRunning ? .secondary : SettingsPalette.danger)
                    Spacer()
                }
                if let error = listener.lastError {
                    Text(error)
                        .font(.caption)
                        .foregroundStyle(SettingsPalette.danger)
                }

                HStack {
                    Text("Port")
                    TextField("48738", text: $portText)
                        .textFieldStyle(.roundedBorder)
                        .frame(width: 90)
                        .focused($portFocused)
                        .onSubmit { commitPort() }
                    Text("1024–65535")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }

                HStack {
                    Text("Token")
                    Text(configStore.config.listenerToken)
                        .font(.system(.caption, design: .monospaced))
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: 220, alignment: .leading)
                        .textSelection(.enabled)
                    Button("Copy") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(configStore.config.listenerToken, forType: .string)
                    }
                    Button("Copy curl Test") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(curlTestCommand, forType: .string)
                    }
                    .help("Copies a ready-made curl command that posts a fake Stop event to the listener — a 204/no output means it's listening and the token matches.")
                }

                HStack {
                    Text("Claude Code settings folder")
                    Text(settingsFolderLabel)
                        .font(.system(.caption, design: .monospaced))
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                    Spacer()
                    Button("Choose…") { hookActionError = appState.chooseClaudeSettingsFolder() }
                    Button("Use Default") { hookActionError = appState.setClaudeSettingsFolder(nil) }
                        .disabled(configStore.config.claudeConfigDir == nil)
                }
                if let problem = HookInstaller.folderProblem(configStore.config.claudeConfigDir) {
                    Text(problem)
                        .font(.caption)
                        .foregroundStyle(Color.orange)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let hint = environmentHint {
                    HStack {
                        Text("Your terminal's CLAUDE_CONFIG_DIR is \(hint)")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .textSelection(.enabled)
                        Button("Use It") { hookActionError = appState.setClaudeSettingsFolder(hint) }
                    }
                }

                HStack {
                    Text(hookStatusLabel)
                        .foregroundStyle(hookStatusColor)
                    Spacer()
                    Button("Install Claude Code Hooks") { installHooks() }
                    Button("Uninstall Hooks") { uninstallHooks() }
                        .disabled(hookState == .notInstalled)
                }

                if let previousSettingsPath {
                    HStack {
                        Text("Hooks are still in \((previousSettingsPath as NSString).abbreviatingWithTildeInPath) (out of date there).")
                            .font(.caption)
                            .foregroundStyle(Color.orange)
                            .fixedSize(horizontal: false, vertical: true)
                        Spacer()
                        Button("Remove From Old Folder") {
                            hookActionError = appState.removeHooksFromPreviousFolder()
                            refreshHookState()
                        }
                    }
                }

                if let hookActionError {
                    Text(hookActionError)
                        .font(.caption)
                        .foregroundStyle(SettingsPalette.danger)
                        .fixedSize(horizontal: false, vertical: true)
                }

                Text("Installing adds a small script to \((appState.claudeSettingsURL.path as NSString).abbreviatingWithTildeInPath) (a backup is made first) so ANY terminal or cmux Claude Code session — not just this app's own — can speak its replies back through PowerUp. A Claude Code started with CLAUDE_CONFIG_DIR reads that folder instead: choose it above.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    /// Routed through AppState (not straight to HookInstaller) so the sanitized
    /// port, the empty-token guard, the listener restart, and the transcript
    /// confirmation all actually happen.
    private func installHooks() {
        hookActionError = appState.installRemoteHooks()
        refreshHookState()
    }

    private func uninstallHooks() {
        hookActionError = appState.uninstallRemoteHooks()
        refreshHookState()
    }
}

// MARK: - Settings drawers (DESIGN v2.72 G)
//
// The five sections the drawer shows, laid out as v2.72 G places every
// row: Devices, Voice, Where Input Goes (what were Remote and General),
// Feedback and Plugins (with the local listener). Groups are cards of
// rows; their titles are Title Case here and drawn uppercase.

/// Opens the first System Settings link this macOS takes: the panes'
/// anchors have moved between releases.
@MainActor
func openSystemSettingsPane(_ links: [String]) {
    for link in links {
        if let url = URL(string: link), NSWorkspace.shared.open(url) { return }
    }
}

/// A small availability dot: positive when good, listening-red when not.
private struct StatusMark: View {
    let isGood: Bool

    var body: some View {
        Circle()
            .fill(isGood ? Theme.statusReady : Theme.statusListening)
            .frame(width: 8, height: 8)
            .accessibilityHidden(true)
    }
}

/// Natural-width pickers in the drawers.
private extension View {
    func drawerPicker(width: CGFloat = 260) -> some View {
        self.pickerStyle(.menu).labelsHidden().frame(maxWidth: width, alignment: .trailing)
    }

    func drawerField() -> some View {
        self.textFieldStyle(.plain)
            .font(Theme.Fonts.control)
            .foregroundStyle(Theme.text)
            .padding(.horizontal, 10)
            .frame(minHeight: Theme.Space.control)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
                .fill(Theme.window))
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
                .strokeBorder(Theme.controlBorder, lineWidth: 1))
    }
}

// MARK: Devices

/// Devices (v2.7 §B, v2.53, v2.62 D, v2.63 E, v2.72 G): the Controller
/// slot, the pairing steps, the microphone and speaker with the level
/// meter, registered devices, and the pedal and media keys. The meter runs
/// only while this drawer is open and the window shows (v2.72 H.1).
@MainActor
struct DevicesSection: View {
    @EnvironmentObject var appState: AppState
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var controller: ControllerService
    @EnvironmentObject var audioDevices: AudioDeviceStore
    @EnvironmentObject var speech: SpeechService
    @EnvironmentObject var tts: TTSService
    @StateObject private var meter = InputLevelMeter()
    /// Which pad's pairing steps show: nothing is connected, so PowerUp
    /// can't know which one is in hand (DESIGN v2.20).
    @State private var pairingProfileID = DeviceProfile.dualSenseID

    private var meterInputID: AudioDeviceID? {
        audioDevices.resolvedInputDeviceID(forUID: configStore.config.audioInputUID)
    }

    private var captureRunning: Bool {
        appState.isPTTActive || speech.isListening
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.groupGap) {
            controllerGroup
            audioGroup
            SettingsGroup("Registered Devices") { RegisteredDeviceRows() }
            SettingsGroup("Pedals and Macro Keys") { PedalKeyRows() }
            SettingsGroup("Media Keys") { MediaKeyRows(source: appState.mediaKeySource) }
        }
        .background(WindowVisibilityObserver { visible in
            meter.setWindowVisible(visible)
        })
        .onAppear {
            meter.setPaused(captureRunning)
            meter.start(inputDeviceID: meterInputID)
        }
        .onDisappear { meter.stop() }
        .onChange(of: configStore.config.audioInputUID) { _, _ in
            meter.start(inputDeviceID: meterInputID)
        }
        .onChange(of: audioDevices.inputDevices) { _, _ in
            meter.start(inputDeviceID: meterInputID)
        }
        .onChange(of: audioDevices.defaultInputDeviceID) { _, _ in
            meter.start(inputDeviceID: meterInputID)
        }
        .onChange(of: captureRunning) { _, running in
            meter.setPaused(running)
        }
    }

    private var controllerGroup: some View {
        let pinnedID = configStore.config.controllerDeviceID
        return SettingsGroup("Controller") {
            SettingsRow("Controller in use",
                        detail: ControllerPicker.note(connected: controller.connected,
                                                      active: controller.active, pinnedID: pinnedID)) {
                Picker("Controller", selection: $configStore.config.controllerDeviceID) {
                    ForEach(ControllerPicker.rows(connected: ViewLogic.pickableControllers(
                                                      controller.connected, pinnedID: pinnedID,
                                                      config: configStore.config),
                                                  active: controller.active,
                                                  pinnedID: pinnedID)) { row in
                        Text(row.title)
                            .foregroundStyle(row.isConnected ? .primary : .secondary)
                            .tag(row.pin)
                    }
                }
                .drawerPicker()
            }
            RowDivider()
            pairingSteps
            RowDivider()
            SettingsRow("Pair a Controller", detail: ViewLogic.pairingLine) {
                Button("Open Bluetooth Settings") {
                    openSystemSettingsPane(["x-apple.systempreferences:com.apple.BluetoothSettings",
                                            "x-apple.systempreferences:com.apple.preferences.Bluetooth"])
                }
                .buttonStyle(.powerUpSecondary)
            }
        }
    }

    /// The pairing steps that were in the sidebar, for the pad picked.
    private var pairingSteps: some View {
        SettingsBlock {
            HStack {
                Text("Pairing steps")
                    .font(Theme.Fonts.controlMedium)
                    .foregroundStyle(Theme.text)
                Spacer()
                Picker("Controller", selection: $pairingProfileID) {
                    Text("DualSense").tag(DeviceProfile.dualSenseID)
                    Text("Xbox").tag(DeviceProfile.xboxID)
                    Text("Other").tag(DeviceProfile.genericGamepadID)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(maxWidth: 260)
            }
            let hint = ViewLogic.pairingHint(forProfileID: pairingProfileID)
            ForEach(Array(hint.steps.enumerated()), id: \.offset) { index, text in
                HStack(alignment: .top, spacing: 8) {
                    Text("\(index + 1)")
                        .font(Theme.Fonts.glyph)
                        .foregroundStyle(Theme.text)
                        .frame(width: 18, height: 18)
                        .background(Circle().fill(Theme.keyMapped))
                    Text(text)
                        .font(Theme.Fonts.control)
                        .foregroundStyle(Theme.text)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            NoteText(hint.note)
            NoteText("No controller? No problem — everything works from the keyboard and the mic button by the prompt box.")
        }
    }

    private var audioGroup: some View {
        SettingsGroup("Microphone and Speaker") {
            SettingsRow("Input", detail: "What PowerUp listens to when you talk or dictate.") {
                Picker("Input", selection: $configStore.config.audioInputUID) {
                    Text("System Default").tag(String?.none)
                    ForEach(audioDevices.inputDevices) { device in
                        Text(device.name).tag(String?.some(device.uid))
                    }
                    // Keep an unplugged pick selectable/visible instead of
                    // silently snapping the picker back to default.
                    if let uid = configStore.config.audioInputUID,
                       audioDevices.inputDevice(forUID: uid) == nil {
                        Text("(Disconnected device)").tag(String?.some(uid))
                    }
                }
                .drawerPicker()
            }
            SettingsBlock { inputLevel }
            RowDivider()
            SettingsRow("Output", detail: "Where replies are read aloud.") {
                HStack(spacing: 8) {
                    Picker("Output", selection: $configStore.config.audioOutputUID) {
                        Text("System Default").tag(String?.none)
                        ForEach(audioDevices.outputDevices) { device in
                            Text(device.name).tag(String?.some(device.uid))
                        }
                        if let uid = configStore.config.audioOutputUID,
                           audioDevices.outputDevice(forUID: uid) == nil {
                            Text("(Disconnected device)").tag(String?.some(uid))
                        }
                    }
                    .drawerPicker(width: 220)
                    // The reply route (the Output pick), even with spoken
                    // replies off, as Test Voice plays.
                    Button("Play Test Sound") {
                        tts.speak(ViewLogic.speakerTestPhrase,
                                  voiceID: configStore.config.ttsVoiceID,
                                  rate: configStore.config.ttsRate,
                                  language: "en")
                    }
                    .buttonStyle(.powerUp(.secondary, small: true))
                }
            }
            RowDivider()
            SettingsBlock {
                NoteText("Dictation listens on the Input microphone and replies speak through the Output speaker. If one unplugs mid-session, PowerUp falls back to the system default and switches back when it returns.")
            }
        }
    }

    /// The Input microphone's live level, its caption, and what to do when
    /// the meter can't run.
    @ViewBuilder private var inputLevel: some View {
        let fraction = ViewLogic.inputMeterFraction(rms: meter.level ?? 0)
        ZStack(alignment: .leading) {
            Capsule().fill(Theme.cardBorder)
            Capsule().fill(Theme.statusReady).frame(width: 180 * fraction)
        }
        .frame(width: 180, height: 6)
        .accessibilityElement()
        .accessibilityLabel("Input level")
        .accessibilityValue("\(Int(fraction * 100)) percent")
        NoteText(ViewLogic.inputMeterCaption)
        if meter.access == .notDetermined {
            Button("Check Microphone") {
                Task { await meter.requestAccess() }
            }
            .buttonStyle(.powerUp(.secondary, small: true))
        }
        if let problem = meter.problem {
            NoteText(problem, color: Theme.warnText)
            if meter.access == .denied {
                Button("Open Privacy Settings") {
                    openSystemSettingsPane(["x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"])
                }
                .buttonStyle(.powerUp(.secondary, small: true))
            }
        }
    }
}

/// Devices scripts and plugins registered over the PowerUp protocol (DESIGN
/// v2.26): each is inert until picked in the Controller menu, and may start
/// the microphone only once allowed here.
private struct RegisteredDeviceRows: View {
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var controller: ControllerService

    /// Connected registered devices by profile id, then trusted ones that
    /// are not connected, so a grant can always be taken back.
    private var rows: [(profileID: String, name: String, connected: Bool)] {
        var seen = Set<String>()
        var rows: [(String, String, Bool)] = []
        for device in controller.connected
        where device.id.hasPrefix(ControllerService.registeredKind + "/") && seen.insert(device.profileID).inserted {
            rows.append((device.profileID, device.displayName, true))
        }
        for id in configStore.config.trustedDeviceProfiles where seen.insert(id).inserted {
            rows.append((id, DeviceProfile.registered[id]?.displayName ?? id, false))
        }
        return rows
    }

    private func trust(_ profileID: String) -> Binding<Bool> {
        Binding {
            configStore.config.trustedDeviceProfiles.contains(profileID)
        } set: { allowed in
            configStore.config.setDeviceTrust(profileID, trusted: allowed)
        }
    }

    var body: some View {
        SettingsBlock {
            NoteText("A script or plugin can present itself as a controller over the PowerUp protocol. It does nothing until you pick it in the Controller menu above, and it can't start the microphone until you allow it here.")
            if rows.isEmpty {
                NoteText("No device is registered right now.")
            }
        }
        ForEach(rows, id: \.profileID) { row in
            RowDivider()
            SettingsRow(row.name, detail: row.connected ? row.profileID : "\(row.profileID) — not connected") {
                Toggle("May start the microphone", isOn: trust(row.profileID))
                    .toggleStyle(.powerUpSwitch)
                    .font(Theme.Fonts.caption)
                    .foregroundStyle(Theme.textSecondary)
                    .fixedSize()
            }
        }
    }
}

/// The keyboard profile's switch (DESIGN v2.22): F13–F20 from a pedal or
/// macropad, working beside the controller whatever app is in front. Off by
/// default; Input Monitoring is explained here before macOS asks.
private struct PedalKeyRows: View {
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var keySource: KeySourceService

    var body: some View {
        SettingsBlock {
            Toggle(isOn: $configStore.config.keyboardKeysEnabled) {
                Text("Use F13–F20 keys (pedals and macro pads)")
                    .font(Theme.Fonts.controlMedium)
                    .foregroundStyle(Theme.text)
            }
            .toggleStyle(.powerUpSwitch)
            NoteText(Self.help)
            KeySourceStateRows(status: keySource.status, kind: .pedalKeys,
                               request: keySource.requestPermission, check: keySource.refreshPermission)
        }
        .onAppear { keySource.refreshPermission() }
    }

    static let help = "Holding F13 talks and F14 dictates to the prompt box, like the controller's triggers, while any app is in front — handy for a foot pedal. PowerUp only listens for these keys: they still reach the app in front, and ⌘ shortcuts are unchanged. Map them in Settings → Buttons → Keys. They work alongside the controller."
}

/// The media-keys profile's switch (DESIGN v2.23): play/pause, next,
/// previous, volume and mute as PowerUp buttons. Off by default, and blunt
/// about what it takes from other apps. The tap that takes the keys needs
/// Accessibility, asked for through Remote Control's own Grant Access flow.
private struct MediaKeyRows: View {
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var remote: RemoteControlService
    @ObservedObject var source: KeySourceService

    var body: some View {
        SettingsBlock {
            Toggle(isOn: $configStore.config.mediaKeysEnabled) {
                Text("Use the media keys as PowerUp buttons")
                    .font(Theme.Fonts.controlMedium)
                    .foregroundStyle(Theme.text)
            }
            .toggleStyle(.powerUpSwitch)
            NoteText(Self.help)
            KeySourceStateRows(status: source.status, kind: .mediaKeys,
                               request: source.requestPermission, check: source.refreshPermission)
        }
        // The trust flow re-checks for a while after prompting; when it flips
        // AppState's sync picks it up, and opening the drawer checks too.
        .onAppear { source.refreshPermission() }
        .onChange(of: remote.axTrusted) { _, _ in source.refreshPermission() }
    }

    static let help = "While this is on, a media key you give an action in Settings → Buttons → Media Keys is taken from every other app: if play/pause is mapped, it no longer plays or pauses your music, and a mapped volume key no longer changes the volume. Keys left at Nothing keep working as usual. Turn this off to give the keys back."
}

/// A key source's state: listening, the permission it still needs with
/// its buttons, or macOS refusing. Shared by Devices and the picture's
/// notice for the keys profiles (DESIGN v2.72 C.1).
struct KeySourceStateRows: View {
    enum Kind { case pedalKeys, mediaKeys }

    let status: KeySourceService.Status
    let kind: Kind
    let request: () -> Void
    let check: () -> Void
    /// The short form above the picture: the missing permission only.
    var compact = false

    var body: some View {
        switch status {
        case .off:
            EmptyView()
        case .listening:
            if !compact {
                Label(kind == .pedalKeys ? "Listening for F13–F20" : "Media keys with an action go to PowerUp",
                      systemImage: "checkmark.circle.fill")
                    .font(Theme.Fonts.caption)
                    .foregroundStyle(Theme.positiveText)
            }
        case .needsPermission:
            needsPermission
        case .unavailable:
            if !compact {
                NoteText(kind == .pedalKeys
                         ? "macOS would not let PowerUp listen for these keys. Turn the switch off and on again, or check System Settings → Privacy & Security → Input Monitoring."
                         : "macOS would not let PowerUp take the media keys. Turn the switch off and on again, or check System Settings → Privacy & Security → Accessibility.",
                         color: Theme.statusListening)
            }
        }
    }

    @ViewBuilder private var needsPermission: some View {
        switch kind {
        case .pedalKeys:
            WarnBox("To see these keys while another app is in front, macOS needs to allow PowerUp under Input Monitoring. PowerUp only reacts to F13–F20; it does not record or store anything you type.") {
                VStack(alignment: .trailing, spacing: 6) {
                    Button("Allow Input Monitoring…", action: request)
                        .buttonStyle(.powerUp(.primary, small: true))
                    Button("Check Again", action: check)
                        .buttonStyle(.powerUp(.secondary, small: true))
                }
            }
            if !compact {
                NoteText("macOS may ask you to quit and reopen PowerUp after you allow it. The permission sticks across rebuilds only when the app is stably signed — run scripts/setup-signing.sh once (details in the README).")
            }
        case .mediaKeys:
            WarnBox("Taking a key from other apps needs Accessibility access — the same access Remote Control uses to type into other apps.") {
                Button("Grant Access", action: request)
                    .buttonStyle(.powerUp(.primary, small: true))
            }
            if !compact {
                NoteText("A grant sticks across rebuilds only when the app is stably signed — run scripts/setup-signing.sh once (details in the README).")
            }
        }
    }
}

// MARK: Voice

/// Voice (v2.72 G): reading replies aloud, then listening.
@MainActor
struct VoiceSection: View {
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var speech: SpeechService
    @EnvironmentObject var tts: TTSService

    private var authLabel: String {
        switch speech.authState {
        case .unknown: return "Not Requested"
        case .authorized: return "Authorized"
        case .denied: return "Denied"
        }
    }

    private var authColor: Color {
        switch speech.authState {
        case .unknown: return Theme.textSecondary
        case .authorized: return Theme.positiveText
        case .denied: return Theme.statusListening
        }
    }

    /// Every locale the speech recognizer supports, named in the user's UI
    /// language ("English (United States) — en-US"), sorted by name. If the
    /// saved value isn't supported (hand-edited config, removed locale), it's
    /// kept as an extra row so the picker never shows a lie — and gets a
    /// warning label so the fix is obvious.
    private var supportedSpeechLocales: [(identifier: String, name: String)] {
        var options = SFSpeechRecognizer.supportedLocales().map { locale -> (identifier: String, name: String) in
            let identifier = locale.identifier.replacingOccurrences(of: "_", with: "-")
            let name = Locale.current.localizedString(forIdentifier: locale.identifier) ?? identifier
            return (identifier, "\(name) — \(identifier)")
        }
        options.sort { $0.name < $1.name }

        let current = configStore.config.localeID
        if !options.contains(where: { $0.identifier == current }) {
            options.insert((current, "\(current) — not supported on this Mac"), at: 0)
        }
        return options
    }

    /// Test phrase + routing language matched to the currently selected voice.
    /// A fixed English phrase would always detect "en" and resolution rule 2
    /// would route past a non-English selection to the best en voice — the
    /// user would press Test Voice and never hear the voice they just picked.
    private var testVoiceSample: (phrase: String, language: String?) {
        let english = "This is how PowerUp will sound when Claude replies."
        guard let id = configStore.config.ttsVoiceID,
              let voice = AVSpeechSynthesisVoice(identifier: id) else {
            return (english, nil)
        }
        let lang = voice.language.split(separator: "-").first.map(String.init)?.lowercased() ?? "en"
        switch lang {
        case "zh": return ("你好，这是 PowerUp 朗读 Claude 回复时的声音。", "zh")
        case "ja": return ("こんにちは。これは PowerUp が Claude の返信を読み上げる声です。", "ja")
        case "ko": return ("안녕하세요. PowerUp이 Claude의 답변을 읽어 줄 때 이런 목소리로 들립니다.", "ko")
        default: return (english, lang)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.groupGap) {
            SettingsGroup("Reading Replies Aloud") {
                SettingsBlock {
                    Toggle(isOn: $configStore.config.ttsEnabled) {
                        Text("Speak Claude's replies")
                            .font(Theme.Fonts.controlMedium)
                            .foregroundStyle(Theme.text)
                    }
                    .toggleStyle(.powerUpSwitch)
                }
                RowDivider()
                SettingsRow("Voice", detail: "Your chosen voice speaks replies in its own language. Replies in another language use the best installed voice for that language.") {
                    Picker("Voice", selection: $configStore.config.ttsVoiceID) {
                        Text("Automatic (Best Available)").tag(String?.none)
                        ForEach(tts.availableVoices) { voice in
                            // voice.name is already "Name (language) · Quality".
                            Text(voice.name).tag(String?.some(voice.id))
                        }
                    }
                    .drawerPicker()
                }
                RowDivider()
                SettingsBlock {
                    Toggle(isOn: $configStore.config.speakSummaries) {
                        Text("Summarize long replies (uses a fast model)")
                            .font(Theme.Fonts.controlMedium)
                            .foregroundStyle(Theme.text)
                    }
                    .toggleStyle(.powerUpSwitch)
                    NoteText("When a reply is long, a lightweight model writes a one-to-two-sentence conclusion and PowerUp speaks that instead of the whole reply — the full text stays in the transcript, and Replay Last Reply still reads it in full. Uses your claude login; each summary costs a fraction of a cent. If the summary can't be made, the full reply is spoken as usual.")
                }
                RowDivider()
                SettingsRow("Speaking Rate") {
                    Slider(value: $configStore.config.ttsRate, in: 0.3...0.7)
                        .tint(Theme.accent)
                        .frame(width: 200)
                        .accessibilityLabel("Speaking Rate")
                }
                RowDivider()
                SettingsRow("Max spoken characters", detail: "0 = no limit") {
                    Stepper(value: $configStore.config.maxSpokenChars, in: 0...2000, step: 50) {
                        Text("\(configStore.config.maxSpokenChars)")
                            .font(Theme.Fonts.mono)
                            .foregroundStyle(Theme.textMuted)
                    }
                    .fixedSize()
                    .accessibilityLabel("Max spoken characters: \(configStore.config.maxSpokenChars) (0 = no limit)")
                }
                RowDivider()
                SettingsRow("Test Voice", detail: "Plays a line in the chosen voice's own language.") {
                    Button("Test Voice") {
                        let sample = testVoiceSample
                        tts.speak(sample.phrase, voiceID: configStore.config.ttsVoiceID,
                                  rate: configStore.config.ttsRate, language: sample.language)
                    }
                    .buttonStyle(.powerUpSecondary)
                }
                RowDivider()
                SettingsRow("Voice Quality", detail: "For a much nicer voice, download an Enhanced or Premium voice (System Settings → Accessibility → Spoken Content → System Voice → Manage Voices…), then pick it here.") {
                    Button("Open Voice Settings") {
                        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.universalaccess") {
                            NSWorkspace.shared.open(url)
                        }
                    }
                    .buttonStyle(.powerUpSecondary)
                }
            }

            SettingsGroup("Listening") {
                SettingsRow("Language you speak", detail: "Push-to-talk transcribes what you say in THIS language. If your dictation comes out as gibberish or the wrong script, this doesn't match the language you're speaking.") {
                    Picker("Language you speak", selection: $configStore.config.localeID) {
                        ForEach(supportedSpeechLocales, id: \.identifier) { option in
                            Text(option.name).tag(option.identifier)
                        }
                    }
                    .drawerPicker(width: 280)
                }
                RowDivider()
                SettingsBlock {
                    Toggle(isOn: $configStore.config.onDeviceRecognition) {
                        Text("On-device recognition")
                            .font(Theme.Fonts.controlMedium)
                            .foregroundStyle(Theme.text)
                    }
                    .toggleStyle(.powerUpSwitch)
                    NoteText("Keeps audio on your Mac and works offline, but is noticeably less accurate. Leave off for the best recognition.")
                }
                RowDivider()
                SettingsRow("Microphone and speech recognition") {
                    HStack(spacing: 10) {
                        Text("Authorization: \(authLabel)")
                            .font(Theme.Fonts.controlMedium)
                            .foregroundStyle(authColor)
                        Button("Request Permissions") {
                            Task { _ = await speech.requestPermissionsIfNeeded() }
                        }
                        .buttonStyle(.powerUp(.secondary, small: true))
                    }
                }
            }
        }
        .onChange(of: configStore.config.localeID) { _, newValue in
            speech.configure(localeID: newValue, onDevice: configStore.config.onDeviceRecognition)
        }
        .onChange(of: configStore.config.onDeviceRecognition) { _, newValue in
            speech.configure(localeID: configStore.config.localeID, onDevice: newValue)
        }
    }
}

// MARK: Where Input Goes

/// Where Input Goes (v2.72 G): the control mode cards, then for Remote the
/// target, Accessibility and Claude Code's hooks, and for Built-in the
/// harness, the project, the starting settings and the session. The remote
/// status is refreshed each time it opens (v2.72 H.2).
@MainActor
struct WhereInputGoesSection: View {
    @EnvironmentObject var appState: AppState
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var remote: RemoteControlService
    @EnvironmentObject var listener: RemoteListener

    @State private var hookState: HookInstaller.InstallState = .notInstalled
    @State private var hookActionError: String?
    /// An old settings file that still registers PowerUp's hooks after the
    /// Claude Code settings folder moved (DESIGN v2.71 E).
    @State private var previousSettingsPath: String?
    /// Cached rather than recomputed in `body` — `NSWorkspace` enumeration on
    /// every render is wasteful, and the list only changes when apps launch/quit.
    @State private var runningApps: [RunningAppChoice] = []

    /// Draft of the comma-separated model cycle while the user types,
    /// committed on submit or focus loss: normalizing on every keystroke
    /// would erase a just-typed trailing comma.
    @State private var modelCycleText = ""
    @FocusState private var modelCycleFocused: Bool
    /// Resolved once, off the main thread — the login-shell probe inside
    /// resolveClaudeBinary is far too slow to run inside `body`.
    @State private var autoDetectedPath = "Detecting…"

    private var isRemote: Bool { configStore.config.controlMode == "remote" }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.groupGap) {
            modeGroup
            if isRemote {
                sendToGroup
                accessibilityGroup
                hooksGroup
            } else {
                harnessGroup
                projectGroup
                startingGroup
                sessionGroup
            }
        }
        .task {
            appState.refreshRemoteStatus()
            runningApps = Self.currentRunningApps()
            refreshHookState()
            modelCycleText = configStore.config.modelCycle.joined(separator: ", ")
        }
        .task {
            let detected = await Task.detached(priority: .utility) {
                ClaudeService.resolveClaudeBinary(override: nil)
            }.value
            autoDetectedPath = detected ?? "Not found — install claude or set a path below."
        }
        .onChange(of: modelCycleFocused) { _, focused in
            if !focused { commitModelCycle() }
        }
        .onChange(of: configStore.config.modelCycle) { _, newValue in
            // Reflect changes made elsewhere (reset, hand-edited config) —
            // but never while the user is mid-edit in this very field.
            if !modelCycleFocused { modelCycleText = newValue.joined(separator: ", ") }
        }
        .onChange(of: configStore.config.claudeConfigDir) { _, _ in refreshHookState() }
        .onChange(of: configStore.config.listenerPort) { _, _ in refreshHookState() }
    }

    // MARK: Control mode

    private var modeGroup: some View {
        SettingsGroup("Control Mode") {
            SettingsBlock {
                HStack(alignment: .top, spacing: 10) {
                    ForEach(ViewLogic.controlModeCards, id: \.value) { card in
                        ControlModeCardButton(card: card,
                                              selected: configStore.config.controlMode == card.value) {
                            configStore.config.controlMode = card.value
                        }
                    }
                }
                .accessibilityElement(children: .contain)
                .accessibilityLabel("Control Mode")
                VStack(alignment: .leading, spacing: 6) {
                    NoteText("Built-in — PowerUp runs and manages its own Claude Code session inside the project folder you choose.",
                             color: isRemote ? Theme.textSecondary : Theme.text)
                    NoteText("Remote — PowerUp sends your voice and button presses into an existing terminal or cmux session instead, and reads replies back via Claude Code hooks.",
                             color: isRemote ? Theme.text : Theme.textSecondary)
                }
            }
        }
    }

    // MARK: Remote: Send To

    private var workspaceBinding: Binding<String?> {
        Binding(get: { configStore.config.remoteCmuxWorkspace },
                set: { configStore.config.remoteCmuxWorkspace = $0 })
    }

    private var surfaceBinding: Binding<String> {
        Binding(
            get: { configStore.config.remoteCmuxSurface ?? "" },
            set: { newValue in
                let trimmed = newValue.trimmingCharacters(in: .whitespacesAndNewlines)
                configStore.config.remoteCmuxSurface = trimmed.isEmpty ? nil : trimmed
            }
        )
    }

    private var cmuxPasswordBinding: Binding<String> {
        Binding(get: { configStore.config.remoteCmuxPassword ?? "" },
                set: { configStore.config.remoteCmuxPassword = $0.isEmpty ? nil : $0 })
    }

    private var appBundleBinding: Binding<String?> {
        Binding(get: { configStore.config.remoteAppBundleID },
                set: { configStore.config.remoteAppBundleID = $0 })
    }

    /// Only regular, user-facing apps with a real bundle identifier — an app
    /// without one can't be targeted (it would silently fall back to
    /// "frontmost"), and duplicate/nil ForEach ids break SwiftUI identity.
    private static func currentRunningApps() -> [RunningAppChoice] {
        NSWorkspace.shared.runningApplications
            .filter { $0.activationPolicy == .regular }
            .compactMap { app -> RunningAppChoice? in
                guard let bundleID = app.bundleIdentifier, !bundleID.isEmpty else { return nil }
                return RunningAppChoice(id: bundleID, name: app.localizedName ?? bundleID)
            }
            .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    private static func targetKindDisplayName(_ kind: String) -> String {
        switch kind {
        case "cmux": return "cmux (no permission needed)"
        case "app": return "Terminal / specific app"
        case "frontmost": return "Frontmost app"
        default: return kind.capitalized
        }
    }

    /// Common terminal apps offered as one-click presets, cmux excluded:
    /// the cmux target reaches it over a socket with no permission needed.
    private static var terminalPresets: [RunningAppChoice] {
        AppConfig.knownTerminalApps
            .filter { $0.name.localizedCaseInsensitiveCompare("cmux") != .orderedSame }
            .map { RunningAppChoice(id: $0.bundleID, name: $0.name) }
    }

    private var sendToGroup: some View {
        SettingsGroup("Send To") {
            SettingsBlock {
                NoteText("cmux is the easiest target — it needs no macOS permission. Terminal/other apps use keystroke injection and require Accessibility.")
                Picker("Target Kind", selection: $configStore.config.remoteTargetKind) {
                    ForEach(AppConfig.remoteTargetKinds, id: \.self) { kind in
                        Text(Self.targetKindDisplayName(kind)).tag(kind)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            }
            RowDivider()
            switch configStore.config.remoteTargetKind {
            case "cmux": cmuxRows
            case "app": appRows
            default:
                SettingsBlock {
                    NoteText("Text is typed into whatever app is frontmost at the moment you press a mapped button or finish dictating.")
                }
            }
            RowDivider()
            SettingsBlock {
                Toggle(isOn: $configStore.config.remoteAutoSubmit) {
                    Text("Press Enter after sending text")
                        .font(Theme.Fonts.controlMedium)
                        .foregroundStyle(Theme.text)
                }
                .toggleStyle(.powerUpSwitch)
            }
        }
    }

    @ViewBuilder private var cmuxRows: some View {
        SettingsRow(remote.cmuxAvailable ? "cmux is available" : "cmux can't be reached",
                    detail: remote.cmuxAvailable ? nil : remote.cmuxStatusDetail) {
            HStack(spacing: 8) {
                StatusMark(isGood: remote.cmuxAvailable)
                Button("Test connection") { remote.refreshStatus() }
                    .buttonStyle(.powerUp(.secondary, small: true))
            }
        }
        RowDivider()
        SettingsRow("Workspace", detail: "Auto follows whichever workspace cmux shows as selected.") {
            Picker("Workspace", selection: workspaceBinding) {
                Text("Auto (selected workspace)").tag(String?.none)
                ForEach(remote.cmuxWorkspaces, id: \.ref) { workspace in
                    // displayName prefixes the short ref and falls back to it
                    // when the title is empty.
                    Text(workspace.displayName).tag(String?.some(workspace.ref))
                }
            }
            .drawerPicker()
        }
        RowDivider()
        SettingsRow("Surface") {
            TextField("Surface (optional)", text: surfaceBinding)
                .drawerField()
                .frame(maxWidth: 260)
        }
        RowDivider()
        SettingsBlock {
            SecureField("cmux socket password (if using Password mode)", text: cmuxPasswordBinding)
                .drawerField()
            NoteText("cmux blocks outside apps by default. In cmux: Settings → Automation → set Socket control mode to Password (or Automation), then quit & reopen cmux. For Password mode, enter the same password here.")
        }
    }

    @ViewBuilder private var appRows: some View {
        if !Self.terminalPresets.isEmpty {
            SettingsBlock {
                NoteText("Quick pick")
                FlowLayout(spacing: 6) {
                    ForEach(Self.terminalPresets) { preset in
                        let picked = configStore.config.remoteAppBundleID == preset.id
                        Button(preset.name) { configStore.config.remoteAppBundleID = preset.id }
                            .buttonStyle(PillButtonStyle(selected: picked))
                            .accessibilityAddTraits(picked ? .isSelected : [])
                    }
                }
            }
            RowDivider()
        }
        SettingsRow("App", detail: "Text is typed into this app whenever you press a mapped button or finish dictating; the app is activated first.") {
            HStack(spacing: 8) {
                Picker("App", selection: appBundleBinding) {
                    Text("Choose an app…").tag(String?.none)
                    ForEach(runningApps) { app in
                        Text(app.name).tag(String?.some(app.id))
                    }
                }
                .drawerPicker(width: 200)
                Button("Refresh") { runningApps = Self.currentRunningApps() }
                    .buttonStyle(.powerUp(.secondary, small: true))
            }
        }
    }

    // MARK: Remote: Accessibility

    private var accessibilityGroup: some View {
        // Accessibility is ONLY needed for keystroke injection into a
        // Frontmost/Specific app; cmux drives the session over its socket.
        let needsAX = configStore.config.remoteTargetKind != "cmux"
        return SettingsGroup("Accessibility") {
            SettingsRow(remote.axTrusted ? "Access granted" : needsAX ? "Access needed" : "Not required for cmux",
                        detail: "Only Frontmost App and Specific App targets need this — cmux targets don't. Note: a grant sticks across rebuilds only when the app is stably signed — run scripts/setup-signing.sh once (details in the README).") {
                HStack(spacing: 8) {
                    if remote.axTrusted || needsAX {
                        StatusMark(isGood: remote.axTrusted)
                    }
                    Button("Grant Access") { remote.requestAXTrust() }
                        .buttonStyle(.powerUp(remote.axTrusted ? .secondary : .primary, small: true))
                        .disabled(remote.axTrusted)
                }
            }
            if needsAX && !remote.axTrusted {
                RowDivider()
                SettingsRow("Or switch to cmux — it needs no permission") {
                    Button("Switch to cmux") { configStore.config.remoteTargetKind = "cmux" }
                        .buttonStyle(.powerUp(.secondary, small: true))
                }
            }
        }
    }

    // MARK: Remote: Claude Code Hooks

    private func refreshHookState() {
        hookState = HookInstaller.installState(
            port: Int(AppState.sanitizedPort(configStore.config.listenerPort)),
            token: configStore.config.listenerToken,
            settingsURL: appState.claudeSettingsURL
        )
        previousSettingsPath = appState.previousClaudeSettingsURL()?.path
    }

    /// The chosen folder, or "Default (~/.claude)".
    private var settingsFolderLabel: String {
        HookInstaller.absoluteFolder(configStore.config.claudeConfigDir)
            .map { ($0 as NSString).abbreviatingWithTildeInPath } ?? "Default (~/.claude)"
    }

    /// `CLAUDE_CONFIG_DIR` as this process sees it, only as a hint (ADR 0018
    /// point 2): nil when unset or already the chosen folder.
    private var environmentHint: String? {
        guard let value = ProcessInfo.processInfo.environment["CLAUDE_CONFIG_DIR"]?
            .trimmingCharacters(in: .whitespacesAndNewlines), !value.isEmpty else { return nil }
        let chosen = appState.claudeSettingsURL.deletingLastPathComponent().path
        return HookInstaller.standardPath(value) == HookInstaller.standardPath(chosen) ? nil : value
    }

    private var hookStatusLabel: String {
        switch hookState {
        case .notInstalled: return "Hooks not installed"
        case .installed: return "Hooks installed"
        case .outOfDate: return "Hooks installed (out of date — reinstall)"
        }
    }

    private var hookStatusColor: Color {
        switch hookState {
        case .installed: return Theme.positiveText
        case .notInstalled: return Theme.statusListening
        case .outOfDate: return Theme.warnText
        }
    }

    private var hooksGroup: some View {
        SettingsGroup("Claude Code Hooks") {
            SettingsRow(listener.isRunning ? "Listener running" : "Listener stopped",
                        detail: listener.lastError) {
                HStack(spacing: 8) {
                    StatusMark(isGood: listener.isRunning)
                    Button("Local Listener ›") { appState.openSettings(.plugins) }
                        .buttonStyle(.powerUp(.text, small: true))
                        .help("The listener's port and token are in Plugins → Local Listener.")
                }
            }
            RowDivider()
            SettingsRow("Claude Code settings folder", detail: settingsFolderLabel) {
                HStack(spacing: 8) {
                    Button("Choose…") { hookActionError = appState.chooseClaudeSettingsFolder() }
                        .buttonStyle(.powerUp(.secondary, small: true))
                    Button("Use Default") { hookActionError = appState.setClaudeSettingsFolder(nil) }
                        .buttonStyle(.powerUp(.secondary, small: true))
                        .disabled(configStore.config.claudeConfigDir == nil)
                }
            }
            if let problem = HookInstaller.folderProblem(configStore.config.claudeConfigDir) {
                SettingsBlock { NoteText(problem, color: Theme.warnText) }
            }
            if let hint = environmentHint {
                RowDivider()
                SettingsRow(nil, detail: "Your terminal's CLAUDE_CONFIG_DIR is \(hint)") {
                    Button("Use It") { hookActionError = appState.setClaudeSettingsFolder(hint) }
                        .buttonStyle(.powerUp(.secondary, small: true))
                }
            }
            RowDivider()
            SettingsRow(hookStatusLabel, labelColor: hookStatusColor) {
                HStack(spacing: 8) {
                    Button("Install Claude Code Hooks") { installHooks() }
                        .buttonStyle(.powerUp(.primary, small: true))
                    Button("Uninstall Hooks") { uninstallHooks() }
                        .buttonStyle(.powerUp(.secondary, small: true))
                        .disabled(hookState == .notInstalled)
                }
            }
            if let previousSettingsPath {
                RowDivider()
                SettingsRow(nil, detail: "Hooks are still in \((previousSettingsPath as NSString).abbreviatingWithTildeInPath) (out of date there).") {
                    Button("Remove From Old Folder") {
                        hookActionError = appState.removeHooksFromPreviousFolder()
                        refreshHookState()
                    }
                    .buttonStyle(.powerUp(.secondary, small: true))
                }
            }
            RowDivider()
            SettingsBlock {
                if let hookActionError {
                    NoteText(hookActionError, color: Theme.statusListening)
                }
                NoteText("Installing adds a small script to \((appState.claudeSettingsURL.path as NSString).abbreviatingWithTildeInPath) (a backup is made first) so ANY terminal or cmux Claude Code session — not just this app's own — can speak its replies back through PowerUp. A Claude Code started with CLAUDE_CONFIG_DIR reads that folder instead: choose it above.")
            }
        }
    }

    /// Routed through AppState (not straight to HookInstaller) so the sanitized
    /// port, the empty-token guard, the listener restart, and the transcript
    /// confirmation all actually happen.
    private func installHooks() {
        hookActionError = appState.installRemoteHooks()
        refreshHookState()
    }

    private func uninstallHooks() {
        hookActionError = appState.uninstallRemoteHooks()
        refreshHookState()
    }

    // MARK: Built-in: Harness, Project, Starting Settings, Session

    private var harnessGroup: some View {
        SettingsGroup("Harness") {
            SettingsBlock {
                Picker("Harness", selection: $configStore.config.harnessKind) {
                    ForEach(ViewLogic.shownHarnessKinds(config: configStore.config), id: \.self) { kind in
                        Text(kind == "acp" ? "ACP agent" : "Claude Code (built-in)").tag(kind)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            }
            if configStore.config.harnessKind == "acp" {
                RowDivider()
                SettingsRow("Agent") {
                    Picker("Agent", selection: $configStore.config.acpAgent) {
                        ForEach(ViewLogic.shownACPAgents(config: configStore.config), id: \.self) { agent in
                            Text(AppConfig.acpAgentDisplayName(agent)).tag(agent)
                        }
                    }
                    .drawerPicker()
                }
                if configStore.config.acpAgent == "custom" {
                    RowDivider()
                    SettingsRow("Custom command") {
                        TextField("/path/to/agent acp", text: $configStore.config.acpCustomCommand)
                            .drawerField()
                            .frame(maxWidth: 300)
                    }
                }
                RowDivider()
                SettingsBlock {
                    NoteText("ACP (Agent Client Protocol) drives other coding agents with the same controller and voice. Notes: Model and Model Cycle must use the agent's own model ids (e.g. openai/gpt-5.3-chat-latest, or leave Default), the effort setting doesn't apply, and cost isn't reported. Switching takes effect with your next message.")
                }
            }
        }
    }

    private var projectGroup: some View {
        SettingsGroup("Project") {
            SettingsRow(configStore.config.projectDir.map { ($0 as NSString).lastPathComponent } ?? "No folder chosen",
                        detail: configStore.config.projectDir) {
                Button("Choose…") { appState.chooseProjectDirectory() }
                    .buttonStyle(.powerUpSecondary)
            }
            if configStore.config.recentProjectDirs.count > 1 {
                RowDivider()
                SettingsBlock {
                    NoteText("Recent projects — each keeps its own conversation. Map \"Cycle Project\" to a button to switch hands-free.")
                }
                ForEach(configStore.config.recentProjectDirs, id: \.self) { path in
                    RowDivider()
                    SettingsRow((path as NSString).lastPathComponent, detail: path) {
                        if path == configStore.config.projectDir {
                            Text("current")
                                .font(Theme.Fonts.caption)
                                .foregroundStyle(Theme.positiveText)
                        } else {
                            Button("Switch") { appState.switchProject(to: path) }
                                .buttonStyle(.powerUp(.secondary, small: true))
                        }
                    }
                }
            }
        }
    }

    private var claudePathBinding: Binding<String> {
        Binding(
            get: { configStore.config.claudePath ?? "" },
            set: { newValue in
                let trimmed = newValue.trimmingCharacters(in: .whitespacesAndNewlines)
                configStore.config.claudePath = trimmed.isEmpty ? nil : trimmed
            }
        )
    }

    private func commitModelCycle() {
        let items = modelCycleText
            .split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        configStore.config.modelCycle = items
        modelCycleText = items.joined(separator: ", ")
    }

    private var startingGroup: some View {
        SettingsGroup("Starting Settings") {
            SettingsRow("Model") {
                Picker("Model", selection: $configStore.config.model) {
                    Text("Default").tag("default")
                    Text("Sonnet").tag("sonnet")
                    Text("Opus").tag("opus")
                    Text("Haiku").tag("haiku")
                    Text("Fable").tag("fable")
                }
                .drawerPicker(width: 200)
            }
            RowDivider()
            SettingsRow("Effort",
                        detail: configStore.config.effort == "max"
                            ? "Ultra runs Claude Code at maximum effort and asks it to orchestrate dynamic multi-agent workflows on substantial tasks (your prompts carry the \"ultracode\" keyword). Built-in Claude Code only — expect deeper, slower, costlier turns."
                            : nil) {
                Picker("Effort", selection: $configStore.config.effort) {
                    Text("Default").tag("default")
                    Text("Low").tag("low")
                    Text("Medium").tag("medium")
                    Text("High").tag("high")
                    Text("Extra High").tag("xhigh")
                    Text("Ultra (dynamic workflows)").tag("max")
                }
                .drawerPicker(width: 200)
            }
            RowDivider()
            SettingsRow("Model Cycle", detail: "Aliases the Cycle Model button steps through") {
                TextField("sonnet, opus, haiku, fable", text: $modelCycleText)
                    .drawerField()
                    .frame(maxWidth: 260)
                    .focused($modelCycleFocused)
                    .onSubmit { commitModelCycle() }
            }
            RowDivider()
            SettingsBlock {
                Text("Permission Mode")
                    .font(Theme.Fonts.controlMedium)
                    .foregroundStyle(Theme.text)
                VStack(spacing: 8) {
                    ForEach(PermissionModeOption.all, id: \.id) { option in
                        PermissionModeCard(option: option,
                                           isSelected: configStore.config.permissionMode == option.id) {
                            configStore.config.permissionMode = option.id
                        }
                    }
                }
            }
            RowDivider()
            SettingsBlock {
                Text("Claude Binary")
                    .font(Theme.Fonts.controlMedium)
                    .foregroundStyle(Theme.text)
                TextField("Override path (optional)", text: claudePathBinding)
                    .drawerField()
                NoteText("Auto-detected: \(autoDetectedPath)")
            }
        }
    }

    private var sessionGroup: some View {
        SettingsGroup("Session") {
            SettingsRow("Session ID") {
                HStack(spacing: 10) {
                    Text(configStore.config.lastSessionID ?? "None")
                        .font(Theme.Fonts.mono)
                        .foregroundStyle(Theme.textMuted)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                    Button("New Session") { appState.newSession() }
                        .buttonStyle(.powerUp(.secondary, small: true))
                }
            }
        }
    }
}

/// A Where Input Goes mode card: a radio, selected in the accent wash.
private struct ControlModeCardButton: View {
    let card: ViewLogic.ControlModeCard
    let selected: Bool
    let select: () -> Void

    var body: some View {
        Button(action: select) {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    Circle()
                        .strokeBorder(selected ? Theme.accent : Theme.keyBorder, lineWidth: selected ? 5 : 2)
                        .frame(width: 16, height: 16)
                    Text(card.title)
                        .font(Theme.Fonts.control.weight(.semibold))
                        .foregroundStyle(Theme.text)
                }
                Text(card.subtitle)
                    .font(Theme.Fonts.caption)
                    .foregroundStyle(Theme.textSecondary)
                    .lineSpacing(2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.vertical, 14)
            .padding(.horizontal, 16)
            .frame(maxWidth: .infinity, alignment: .topLeading)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.group, style: .continuous)
                .fill(selected ? Theme.accentWash : Theme.card))
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.group, style: .continuous)
                .strokeBorder(selected ? Theme.accent : Theme.controlBorder, lineWidth: 1))
            .contentShape(RoundedRectangle(cornerRadius: Theme.Radius.group, style: .continuous))
            .powerUpFocusRing(cornerRadius: Theme.Radius.group)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(card.title): \(card.subtitle)")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// A permission mode as a radio card; Bypass Permissions in listening-red.
private struct PermissionModeCard: View {
    let option: PermissionModeOption
    let isSelected: Bool
    let select: () -> Void

    var body: some View {
        let tint = option.isDangerous ? Theme.statusListening : Theme.accent
        Button(action: select) {
            HStack(alignment: .top, spacing: 10) {
                Circle()
                    .strokeBorder(isSelected ? tint : Theme.keyBorder, lineWidth: isSelected ? 5 : 2)
                    .frame(width: 16, height: 16)
                VStack(alignment: .leading, spacing: 2) {
                    Text(option.title)
                        .font(Theme.Fonts.controlMedium)
                        .foregroundStyle(option.isDangerous ? Theme.statusListening : Theme.text)
                    Text(option.explanation)
                        .font(Theme.Fonts.caption)
                        .foregroundStyle(option.isDangerous ? Theme.statusListening : Theme.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }
            .padding(10)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
                .fill(isSelected ? Theme.accentWash : Theme.window))
            .contentShape(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous))
            .powerUpFocusRing()
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }
}

/// A pill: outlined, the accent wash when picked (the Quick pick apps,
/// the prompt starters).
struct PillButtonStyle: ButtonStyle {
    let selected: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(Theme.Fonts.caption)
            .foregroundStyle(Theme.textPill)
            .multilineTextAlignment(.leading)
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
            .frame(minHeight: 30)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.starter, style: .continuous)
                .fill(selected ? Theme.accentWash : (configuration.isPressed ? Theme.hover : Color.clear)))
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.starter, style: .continuous)
                .strokeBorder(selected ? Theme.accent : Theme.controlBorder, lineWidth: 1))
            .contentShape(RoundedRectangle(cornerRadius: Theme.Radius.starter, style: .continuous))
            .powerUpFocusRing(cornerRadius: Theme.Radius.starter)
    }
}

// MARK: Feedback

/// Feedback (v2.72 G): the light bar's colour now, when the pad shows it,
/// and the controller's haptics and light switches.
@MainActor
struct FeedbackSection: View {
    @EnvironmentObject var appState: AppState
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var controller: ControllerService

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.groupGap) {
            if LightBar.shows(controller: controller, config: configStore.config) {
                SettingsGroup("Light Bar Now") {
                    SettingsBlock {
                        HStack(spacing: 12) {
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .fill(Theme.color(for: appState.status))
                                .frame(width: 56, height: 10)
                                .accessibilityHidden(true)
                            Text("Light bar now: \(appState.status.label)")
                                .font(Theme.Fonts.controlMedium)
                                .foregroundStyle(Theme.text)
                        }
                    }
                }
            }
            SettingsGroup("Controller Feedback") {
                SettingsBlock {
                    Toggle(isOn: $configStore.config.hapticsEnabled) {
                        Text("Haptic feedback")
                            .font(Theme.Fonts.controlMedium)
                            .foregroundStyle(Theme.text)
                    }
                    .toggleStyle(.powerUpSwitch)
                }
                RowDivider()
                SettingsBlock { LightBarToggle() }
            }
        }
    }
}

/// When the picture's outline and the Light Bar Now card show the light
/// bar's colour (DESIGN v2.72 C.2): a DualSense in the slot, the light on,
/// and a macOS that lets apps drive it. Never a colour the pad isn't showing.
enum LightBar {
    @MainActor
    static func shows(controller: ControllerService, config: AppConfig) -> Bool {
        controller.isConnected && controller.isDualSense
            && controller.active?.profileID == DeviceProfile.dualSenseID
            && config.lightEnabled && ControllerService.lightBarWorksOnThisMac
    }
}

/// The Light bar switch, or — on a macOS that ignores apps' light-bar
/// writes (#203, DESIGN v2.18) — a disabled, off switch with the reason.
/// The saved `lightEnabled` is left alone, so the choice comes back if a
/// later macOS honours the light again.
struct LightBarToggle: View {
    @EnvironmentObject var configStore: ConfigStore
    var showsReason = true

    static let reason = "This version of macOS doesn't let apps change the controller's light bar, so it keeps the color macOS gives it."

    var body: some View {
        if ControllerService.lightBarWorksOnThisMac {
            Toggle(isOn: $configStore.config.lightEnabled) { label }
                .toggleStyle(.powerUpSwitch)
        } else {
            Toggle(isOn: .constant(false)) { label }
                .toggleStyle(.powerUpSwitch)
                .disabled(true)
                .help(Self.reason)
            if showsReason {
                NoteText(Self.reason)
            }
        }
    }

    private var label: some View {
        Text("Light bar")
            .font(Theme.Fonts.controlMedium)
            .foregroundStyle(Theme.text)
    }
}

// MARK: Plugins

/// Plugins (v2.29, v2.60 E, v2.72 G): every profile and harness PowerUp
/// knows, then the local listener scripts and hooks connect to.
@MainActor
struct PluginsSection: View {
    @EnvironmentObject var appState: AppState

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Space.groupGap) {
            PluginGroups(appState: appState, library: appState.profileLibrary)
            LocalListenerGroup()
        }
    }
}

private struct PluginGroups: View {
    @ObservedObject var appState: AppState
    @ObservedObject var library: ProfileLibrary
    @EnvironmentObject var configStore: ConfigStore

    private func enabled(_ entry: CoreBridge.PluginEntry) -> Binding<Bool> {
        Binding { ViewLogic.pluginIsOn(entry) } set: { on in
            configStore.config.setPlugin(entry.key, enabled: on)
        }
    }

    private func trusted(_ entry: CoreBridge.PluginEntry) -> Binding<Bool> {
        Binding { entry.trusted ?? false } set: { allowed in
            configStore.config.setDeviceTrust(entry.id, trusted: allowed)
        }
    }

    var body: some View {
        // Reading the config here makes the list follow each toggle.
        let _ = configStore.config.disabledPlugins
        let entries = appState.pluginInventory
        NoteText("A plugin adds a profile or a harness to PowerUp. Turning one off hides it from the pickers; anything in use right now keeps working. This is a list, not a store: new profiles come from files you add or scripts you run.")
        ForEach(ViewLogic.pluginGroups(entries), id: \.title) { group in
            SettingsGroup(group.title) {
                if group.title == "Profiles" {
                    SettingsRow(nil, detail: library.directory.path) {
                        HStack(spacing: 8) {
                            Button("Show Folder") {
                                try? FileManager.default.createDirectory(at: library.directory,
                                                                         withIntermediateDirectories: true)
                                NSWorkspace.shared.open(library.directory)
                            }
                            .buttonStyle(.powerUp(.secondary, small: true))
                            Button("Rescan") { library.rescan() }
                                .buttonStyle(.powerUp(.secondary, small: true))
                        }
                    }
                }
                ForEach(Array(group.entries.enumerated()), id: \.element.rowID) { index, entry in
                    if index > 0 || group.title == "Profiles" { RowDivider() }
                    PluginEntryRow(entry: entry, enabled: enabled(entry), trusted: trusted(entry))
                }
            }
        }
    }
}

private struct PluginEntryRow: View {
    let entry: CoreBridge.PluginEntry
    let enabled: Binding<Bool>
    let trusted: Binding<Bool>

    var body: some View {
        SettingsBlock {
            Toggle(isOn: enabled) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(entry.displayName)
                        .font(Theme.Fonts.controlMedium)
                        .foregroundStyle(Theme.text)
                    Text(ViewLogic.pluginSource(entry))
                        .font(Theme.Fonts.caption)
                        .foregroundStyle(Theme.textSecondary)
                }
            }
            .toggleStyle(.powerUpSwitch)
            .disabled(ViewLogic.pluginProblem(entry) != nil)
            .help(ViewLogic.pluginIsOn(entry) ? "Shown in the pickers" : "Hidden from the pickers")
            .accessibilityLabel("\(entry.displayName): On")
            if let problem = ViewLogic.pluginProblem(entry) {
                NoteText(problem, color: Theme.statusListening)
                    .textSelection(.enabled)
            }
            if entry.trusted != nil {
                Toggle(isOn: trusted) {
                    Text("May start the microphone")
                        .font(Theme.Fonts.caption)
                        .foregroundStyle(Theme.textSecondary)
                }
                .toggleStyle(.powerUpSwitch)
            }
        }
    }
}

/// Plugins → Local Listener (v2.58, v2.72 G): the listener's state, its
/// port (committed on submit or blur) and token, and a curl test.
private struct LocalListenerGroup: View {
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var listener: RemoteListener

    /// Draft of the port while the user types; committed (and validated) only
    /// on submit or focus loss. Writing per keystroke would rebind the listener
    /// to every partial number ("4", "48", "480"…) on the way to the real one.
    @State private var portText = ""
    @FocusState private var portFocused: Bool

    private func commitPort() {
        let trimmed = portText.trimmingCharacters(in: .whitespacesAndNewlines)
        if let port = Int(trimmed), (1024...65535).contains(port) {
            configStore.config.listenerPort = port
        }
        // Snap the field back to what is stored (also undoes an
        // out-of-range or empty entry).
        portText = String(configStore.config.listenerPort)
    }

    private var curlTestCommand: String {
        let port = AppState.sanitizedPort(configStore.config.listenerPort)
        let token = configStore.config.listenerToken
        return """
        curl -s -X POST -H "X-PowerUp-Token: \(token)" \
        --data '{"hook_event_name":"Stop","last_assistant_message":"hello"}' \
        http://127.0.0.1:\(port)/event
        """
    }

    var body: some View {
        SettingsGroup("Local Listener") {
            SettingsRow(listener.isRunning ? "Listener running" : "Listener stopped",
                        detail: listener.lastError) {
                StatusMark(isGood: listener.isRunning)
            }
            RowDivider()
            SettingsRow("Port", detail: "1024–65535") {
                TextField("48738", text: $portText)
                    .drawerField()
                    .frame(width: 100)
                    .focused($portFocused)
                    .onSubmit { commitPort() }
            }
            RowDivider()
            SettingsRow("Token") {
                HStack(spacing: 8) {
                    Text(configStore.config.listenerToken)
                        .font(Theme.Fonts.mono)
                        .foregroundStyle(Theme.textMuted)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .frame(maxWidth: 200, alignment: .leading)
                        .textSelection(.enabled)
                    Button("Copy") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(configStore.config.listenerToken, forType: .string)
                    }
                    .buttonStyle(.powerUp(.secondary, small: true))
                    Button("Copy curl Test") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(curlTestCommand, forType: .string)
                    }
                    .buttonStyle(.powerUp(.secondary, small: true))
                    .help("Copies a ready-made curl command that posts a fake Stop event to the listener — a 204/no output means it's listening and the token matches.")
                }
            }
        }
        .onAppear { portText = String(configStore.config.listenerPort) }
        .onChange(of: portFocused) { _, focused in
            if !focused { commitPort() }
        }
    }
}
