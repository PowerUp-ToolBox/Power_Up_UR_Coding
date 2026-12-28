import SwiftUI

// MARK: - MappingView

struct MappingView: View {
    @EnvironmentObject var appState: AppState
    @EnvironmentObject var configStore: ConfigStore
    @EnvironmentObject var controller: ControllerService

    /// The profile being edited; nil follows the controller in the slot (the
    /// DualSense when it is empty). Each profile keeps its own mapping, so
    /// editing one never touches another (DESIGN v2.20).
    @State private var pickedProfileID: String?

    /// The control last clicked on the picture, and the Show as list switch
    /// (DESIGN v2.54). View state only; nothing is saved.
    @State private var selectedControlID: String?
    @State private var showsList = false

    /// The built-in profiles' tabs, in order.
    private static let tabs: [(id: String, title: String)] = [
        (DeviceProfile.dualSenseID, "DualSense"), (DeviceProfile.xboxID, "Xbox"),
        (DeviceProfile.genericGamepadID, "Other gamepad"), (DeviceProfile.keyboardID, "Keys"),
        (DeviceProfile.mediaKeysID, "Media Keys"),
    ]

    private var profile: DeviceProfile {
        DeviceProfile.shown(forProfileID: pickedProfileID ?? controller.active?.profileID)
    }

    /// The controls the editor shows: on the keyboard profile, only the keys
    /// macOS can hear (F13–F20).
    private var shownControls: [ControlDescriptor] {
        profile.id == DeviceProfile.keyboardID ? profile.controls.filter(\.isReachableOnMac) : profile.controls
    }

    /// A profile file's default layout, which its controls show and keep
    /// until one is stored (DESIGN v2.61 D); nil for any other profile.
    private var fileDefault: DeviceMapping? {
        appState.profileLibrary.profile(id: profile.id)?.file.defaultMapping
    }

    /// The profile's picture; nil for a registered device, so it gets the list.
    private var picture: ProfilePicture? {
        ProfilePicture.builtIn(forProfileID: profile.id)
    }

    private func editor(listChosen: Bool) -> (mode: ViewLogic.MappingEditorMode, selected: String?) {
        ViewLogic.mappingEditor(pictureControlIDs: picture?.controls.map(\.controlID),
                                controlIDs: shownControls.map(\.id), picked: selectedControlID,
                                listChosen: listChosen)
    }

    var body: some View {
        let editor = editor(listChosen: showsList)
        let canShowPicture = self.editor(listChosen: false).mode == .picture
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Picker("Controller", selection: profileSelection) {
                    // The tabs read the plugin list: a profile turned off in
                    // Settings → Plugins is hidden unless it's in use (DESIGN v2.28).
                    ForEach(ViewLogic.shownMappingProfiles(
                        Self.tabs.map(\.id), keep: [controller.active?.profileID, pickedProfileID],
                        config: configStore.config), id: \.self) { id in
                        Text(Self.tabs.first { $0.id == id }?.title ?? id).tag(id)
                    }
                    if let registered = controller.active?.profileID,
                       !Self.tabs.contains(where: { $0.id == registered }) {
                        Text(DeviceProfile.shown(forProfileID: registered).displayName).tag(registered)
                    }
                }
                .pickerStyle(.segmented)
                .frame(maxWidth: 520)
                Spacer()
                if controller.active?.profileID == profile.id {
                    Text("In use")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                } else if (profile.id == DeviceProfile.keyboardID && !configStore.config.keyboardKeysEnabled)
                            || (profile.id == DeviceProfile.mediaKeysID && !configStore.config.mediaKeysEnabled) {
                    Text("Off — turn on in Settings → Devices")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Button(editor.mode == .picture || !canShowPicture ? "Show as list" : "Show picture") {
                    showsList.toggle()
                }
                .controlSize(.small)
                .disabled(!canShowPicture)
                .help(canShowPicture ? "Switch between the picture and a list of every control."
                                     : "This device has no picture, so its controls are listed.")
            }
            .padding(12)
            .background(SettingsPalette.background)

            controllerProfileStrip

            testStrip

            if editor.mode == .picture, let picture {
                pictureEditor(picture, selectedID: editor.selected)
            } else {
                List {
                    ForEach(shownControls) { control in
                        MappingRow(control: control, profileID: profile.id, configStore: configStore,
                                   fallback: fileDefault,
                                   canAcceptInput: appState.canAcceptInput, sendNow: sendNow,
                                   testing: isTesting, isHeld: isTestHeld(control.id),
                                   ownsHold: ownsTestHold(control.id))
                            .listRowBackground(isTestHeld(control.id) ? SettingsPalette.accent.opacity(0.18)
                                                                      : SettingsPalette.card)
                            .listRowSeparatorTint(SettingsPalette.border)
                    }
                }
                .scrollContentBackground(.hidden)
                .background(SettingsPalette.background)
            }

            Divider()

            HStack {
                Text("Edits apply immediately and save automatically.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Spacer()
                Button(role: .destructive) {
                    configStore.resetMapping(forProfile: profile.id)
                } label: {
                    Label("Reset to Defaults", systemImage: "arrow.counterclockwise")
                }
            }
            .padding(12)
            .background(SettingsPalette.background)
        }
        .background(SettingsPalette.background)
        // Test mode never outlives the editor: leaving the tab or closing
        // Settings turns it off, and so does the window going out of sight
        // (minimized, the app hidden), or the pad would seem dead with
        // nobody seeing why (DESIGN v2.55).
        .onDisappear { appState.setButtonsTestMode(false) }
        .background(WindowVisibilityObserver { visible in
            if !visible { appState.setButtonsTestMode(false) }
        })
    }

    // MARK: Profile for this controller (DESIGN v2.61)

    /// The menu's name for a profile: its tab title, else its own name.
    private func profileName(_ id: String) -> String {
        Self.tabs.first { $0.id == id }?.title ?? DeviceProfile.shown(forProfileID: id).displayName
    }

    /// Which profile the GameController pad in the slot uses and why, and
    /// the menu that picks one by hand for that controller; hidden for an
    /// empty slot and for a registered device.
    @ViewBuilder
    private var controllerProfileStrip: some View {
        if let pad = controller.active, let padProfile = controller.activeProfile,
           let line = ViewLogic.controllerProfileLine(padProfile, profileName: profileName(padProfile.profileID)) {
            let choices = ViewLogic.controllerProfileChoices(files: appState.profileLibrary.profiles,
                                                             inUse: padProfile.profileID,
                                                             config: configStore.config)
            let picked = configStore.config.controllerProfiles[pad.id]
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Text(line)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
                Spacer(minLength: 0)
                Picker("Profile for this controller", selection: Binding(
                    get: { picked ?? "" },
                    set: { appState.setControllerProfile($0.isEmpty ? nil : $0, forController: pad.id) }
                )) {
                    Text("Automatic").tag("")
                    if let picked, !choices.contains(picked) {
                        Text("\(picked) — not available, so Automatic").tag(picked)
                    }
                    ForEach(choices, id: \.self) { id in
                        Text(profileName(id)).tag(id)
                    }
                }
                .controlSize(.small)
                .frame(maxWidth: 320)
                .help("Automatic uses a profile file that matches this controller, else the built-in profile for its kind.")
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(SettingsPalette.background)
        }
    }

    // MARK: Test mode (DESIGN v2.55)

    private var isTesting: Bool { appState.buttonsTestMode != nil }

    /// The profile whose raw control ids test mode's `down` holds.
    private var activeProfileID: String {
        controller.active?.profileID ?? DeviceProfile.dualSenseID
    }

    private func isTestHeld(_ control: String) -> Bool {
        guard let tracker = appState.buttonsTestMode else { return false }
        return ViewLogic.isTestHeld(profileID: profile.id, control: control, activeProfileID: activeProfileID,
                                    down: tracker.down)
    }

    private func ownsTestHold(_ control: String) -> Bool {
        guard let owner = appState.buttonsTestMode?.owner else { return false }
        return ViewLogic.isTestHeld(profileID: profile.id, control: control, activeProfileID: activeProfileID,
                                    down: [owner])
    }

    private var testBinding: Binding<Bool> {
        Binding(get: { appState.buttonsTestMode != nil }, set: { appState.setButtonsTestMode($0) })
    }

    /// The Test buttons switch, what test mode does, and the last press's
    /// line: `<profile> · <control> — <what it would do>`.
    private var testStrip: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Toggle("Test buttons", isOn: testBinding)
                .toggleStyle(.switch)
                .controlSize(.small)
                .disabled(!isTesting && !appState.canStartButtonsTest)
                .help("Press a control to see what it would do, without doing it.")
            VStack(alignment: .leading, spacing: 2) {
                Text(isTesting ? ViewLogic.testModeBanner
                     : appState.canStartButtonsTest ? "Press a control to see what it would do. Nothing is sent."
                     : "Finish the recording first.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                if isTesting, let press = appState.lastTestPress {
                    Text(testLine(press))
                        .font(.caption.weight(.medium))
                        .accessibilityAddTraits(.updatesFrequently)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(isTesting ? SettingsPalette.accent.opacity(0.12) : SettingsPalette.background)
    }

    private func testLine(_ press: TestPress) -> String {
        let pressed = DeviceProfile.shown(forProfileID: press.profileID)
        let name = pressed.controls.first { $0.id == press.control }?.displayName ?? press.control
        let action = press.action == .none ? nil : ActionKind.summary(of: press.action)
        return "\(pressed.displayName) · \(name) — "
            + ViewLogic.testPressLine(phase: press.phase, effect: press.effect, actionName: action)
    }

    /// The picture beside the selected control's name and editor.
    private func pictureEditor(_ picture: ProfilePicture, selectedID: String?) -> some View {
        let mapping = configStore.config.effectiveMapping(forProfile: profile.id, fallback: fileDefault)
        return ScrollView {
            HStack(alignment: .top, spacing: 16) {
                DevicePictureView(picture: picture, controls: shownControls, selectedID: selectedID,
                                  heldControlIDs: Set(shownControls.map(\.id).filter(isTestHeld)),
                                  ownerControlID: shownControls.map(\.id).first(where: ownsTestHold),
                                  actionName: { ActionKind.summary(of: mapping[$0.id] ?? .none) },
                                  select: { selectedControlID = $0 })
                    .frame(maxWidth: .infinity)

                VStack(alignment: .leading, spacing: 10) {
                    if let control = shownControls.first(where: { $0.id == selectedID }) {
                        HStack(spacing: 10) {
                            Image(systemName: Theme.symbol(for: control, profileID: profile.id))
                                .font(.title3)
                                .foregroundStyle(SettingsPalette.accent)
                            Text(control.displayName)
                                .font(.headline)
                        }
                        ControlActionEditor(control: control, profileID: profile.id, configStore: configStore,
                                            fallback: fileDefault,
                                            canAcceptInput: appState.canAcceptInput, sendNow: sendNow,
                                            testing: isTesting)
                    }
                }
                .padding(12)
                .frame(width: 250, alignment: .leading)
                .background(SettingsPalette.card, in: RoundedRectangle(cornerRadius: 8))
            }
            .padding(16)
        }
        .background(SettingsPalette.background)
    }

    /// Send now: a real send into the session, as pressing the button would.
    private func sendNow(_ text: String) {
        appState.handle(.sendPrompt(text))
    }

    private var profileSelection: Binding<String> {
        Binding(get: { profile.id }, set: {
            pickedProfileID = $0
            selectedControlID = nil
        })
    }
}

// MARK: - Row

/// One control in the list: its symbol and name beside the shared editor.
private struct MappingRow: View {
    let control: ControlDescriptor
    let profileID: String
    @ObservedObject var configStore: ConfigStore
    /// A profile file's default layout (DESIGN v2.61 D).
    var fallback: DeviceMapping?
    let canAcceptInput: Bool
    let sendNow: (String) -> Void
    /// Test mode is on: Send now is off (DESIGN v2.55).
    var testing = false
    /// Drawn as an outline while test mode has the control down.
    var isHeld = false
    /// The control owns the recording test mode says would run.
    var ownsHold = false

    var body: some View {
        ControlActionEditor(control: control, profileID: profileID, configStore: configStore,
                            fallback: fallback,
                            canAcceptInput: canAcceptInput, sendNow: sendNow, testing: testing,
                            promptIndent: 40) {
            Image(systemName: Theme.symbol(for: control, profileID: profileID))
                .font(.title3)
                .foregroundStyle(SettingsPalette.accent)
                .frame(width: 28)

            Text(control.displayName)
                .fontWeight(.medium)

            if ownsHold {
                Text("Would record")
                    .font(.caption2.weight(.semibold))
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(SettingsPalette.accent.opacity(0.3), in: Capsule())
            }
        }
        .padding(.vertical, 4)
        .overlay {
            if isHeld {
                RoundedRectangle(cornerRadius: 6).stroke(SettingsPalette.accent, lineWidth: 2)
            }
        }
    }
}

// MARK: - The shared editor

/// A control's action menu and, for Send Prompt, its prompt box, starters,
/// Send now and warning. The list rows and the picture's detail pane both use
/// it, so every edit saves through `setAction(_:onProfile:control:)` as
/// before (DESIGN v2.54).
private struct ControlActionEditor<Header: View>: View {
    let control: ControlDescriptor
    let profileID: String
    @ObservedObject var configStore: ConfigStore
    /// A profile file's default layout: shown until a mapping is stored,
    /// and the seed of the first edit (DESIGN v2.61 D).
    var fallback: DeviceMapping?
    let canAcceptInput: Bool
    let sendNow: (String) -> Void
    /// Test mode is on: it says nothing is sent, so Send now is off.
    var testing = false
    var promptIndent: CGFloat = 0
    @ViewBuilder var header: () -> Header

    private var actionBinding: Binding<Action> {
        Binding(
            get: { configStore.config.effectiveMapping(forProfile: profileID, fallback: fallback)[control.id] ?? .none },
            set: { configStore.config.setAction($0, onProfile: profileID, control: control.id, fallback: fallback) }
        )
    }

    private var kindBinding: Binding<ActionKind> {
        Binding(
            get: { ActionKind(action: actionBinding.wrappedValue) },
            set: { newKind in
                actionBinding.wrappedValue = newKind.makeAction(preserving: actionBinding.wrappedValue)
            }
        )
    }

    private var promptTextBinding: Binding<String> {
        Binding(
            get: {
                if case .sendPrompt(let text) = actionBinding.wrappedValue { return text }
                return ""
            },
            set: { actionBinding.wrappedValue = .sendPrompt($0) }
        )
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                header()

                Spacer(minLength: 0)

                Picker("", selection: kindBinding) {
                    Section("Conversation") {
                        actionRow(.approve)
                        actionRow(.reject)
                        actionRow(.sendPrompt)
                        actionRow(.sendDraft)
                    }
                    Section("Voice") {
                        actionRow(.pushToTalk)
                        actionRow(.pushToTalkDraft)
                        actionRow(.stopSpeaking)
                        actionRow(.replayLastReply)
                        actionRow(.toggleTTS)
                    }
                    Section("Session") {
                        actionRow(.interrupt)
                        actionRow(.newSession)
                        actionRow(.cycleModel)
                        actionRow(.cycleEffort)
                        actionRow(.cyclePermissionMode)
                        actionRow(.cycleProject)
                        actionRow(.cycleFocus)
                        actionRow(.toggleControlMode)
                    }
                    Section("App") {
                        actionRow(.showWindow)
                        actionRow(.none)
                    }
                }
                .labelsHidden()
                .frame(width: 220)
                .accessibilityLabel("\(control.displayName) action")
            }

            if kindBinding.wrappedValue == .sendPrompt {
                promptTools
                    .padding(.leading, promptIndent)
            }
        }
    }

    /// The prompt box, Start from…, Send now and the empty-prompt warning.
    private var promptTools: some View {
        let text = promptTextBinding.wrappedValue
        let view = ViewLogic.promptEditor(text: text, canAcceptInput: canAcceptInput)
        return VStack(alignment: .leading, spacing: 6) {
            TextField("Prompt text", text: promptTextBinding)
                .textFieldStyle(.roundedBorder)
            HStack(spacing: 8) {
                Menu("Start from…") {
                    ForEach(ViewLogic.promptStarters, id: \.self) { starter in
                        Button(starter) { actionBinding.wrappedValue = .sendPrompt(starter) }
                    }
                }
                .fixedSize()
                Button("Send now") { sendNow(text) }
                    .disabled(!view.canSend || testing)
                    .help(testing ? ViewLogic.testModeSendHelp : view.sendHelp)
            }
            .controlSize(.small)
            if let warning = view.warning {
                Text(warning)
                    .font(.caption)
                    .foregroundStyle(.orange)
            }
        }
    }

    /// One tagged menu row, built from the kind so the label/tag can never drift.
    private func actionRow(_ kind: ActionKind) -> some View {
        Text(kind.displayName).tag(kind)
    }
}

extension ControlActionEditor where Header == EmptyView {
    init(control: ControlDescriptor, profileID: String, configStore: ConfigStore,
         fallback: DeviceMapping? = nil,
         canAcceptInput: Bool, sendNow: @escaping (String) -> Void, testing: Bool = false) {
        self.init(control: control, profileID: profileID, configStore: configStore, fallback: fallback,
                  canAcceptInput: canAcceptInput, sendNow: sendNow, testing: testing,
                  header: { EmptyView() })
    }
}

// MARK: - The picture

/// A built-in profile drawn as plain shapes (DESIGN v2.54): the body's
/// outline, and one button per shown control that selects it. Scaled with
/// aspect fit; the canvas is cropped below the last drawn control, so the
/// macOS Keys picture (F21–F24 left out) has no empty row.
private struct DevicePictureView: View {
    let picture: ProfilePicture
    /// The controls the editor shows; only these are drawn.
    let controls: [ControlDescriptor]
    let selectedID: String?
    /// Drawn with an outline (and lit) while test mode has them down.
    var heldControlIDs: Set<String> = []
    /// The control that owns the recording test mode says would run.
    var ownerControlID: String?
    let actionName: (ControlDescriptor) -> String
    let select: (String) -> Void

    var body: some View {
        let drawn = picture.controls.filter { shape in controls.contains { $0.id == shape.controlID } }
        let height = ViewLogic.pictureHeight(picture, drawn: drawn.map(\.controlID))
        GeometryReader { geometry in
            let scale = min(geometry.size.width / CGFloat(picture.width),
                            geometry.size.height / CGFloat(max(height, 1)))
            let left = (geometry.size.width - CGFloat(picture.width) * scale) / 2
            ZStack(alignment: .topLeading) {
                ForEach(Array(picture.body.enumerated()), id: \.offset) { _, part in
                    let size = CGSize(width: CGFloat(part.width) * scale, height: CGFloat(part.height) * scale)
                    outline(part.shape, size: size)
                        .frame(width: size.width, height: size.height)
                        .position(x: left + (CGFloat(part.x) + CGFloat(part.width) / 2) * scale,
                                  y: (CGFloat(part.y) + CGFloat(part.height) / 2) * scale)
                }
                ForEach(drawn) { shape in
                    if let control = controls.first(where: { $0.id == shape.controlID }) {
                        controlButton(shape, control: control, scale: scale)
                            .position(x: left + (CGFloat(shape.x) + CGFloat(shape.width) / 2) * scale,
                                      y: (CGFloat(shape.y) + CGFloat(shape.height) / 2) * scale)
                    }
                }
            }
        }
        .aspectRatio(CGFloat(picture.width) / CGFloat(max(height, 1)), contentMode: .fit)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Controls")
    }

    private func controlButton(_ shape: ProfilePicture.Control, control: ControlDescriptor,
                               scale: CGFloat) -> some View {
        let selected = shape.controlID == selectedID
        let held = heldControlIDs.contains(shape.controlID)
        let owns = shape.controlID == ownerControlID
        let width = CGFloat(shape.width) * scale
        let height = CGFloat(shape.height) * scale
        let fontSize = min(14, CGFloat(shape.height) * 0.6,
                           CGFloat(shape.width) / (CGFloat(max(1, shape.label.count)) * 0.62)) * scale
        return Button {
            select(shape.controlID)
        } label: {
            ZStack {
                filled(shape.shape, size: CGSize(width: width, height: height),
                       fill: selected ? SettingsPalette.accent
                           : held ? SettingsPalette.accent.opacity(0.45) : Color.white.opacity(0.08),
                       stroke: owns ? Color.orange : held || selected ? Color.white.opacity(0.9)
                           : Color.white.opacity(0.35),
                       lineWidth: owns ? 3 : held ? 2.5 : 1)
                Text(shape.label)
                    .font(.system(size: max(fontSize, 6)))
                    .lineLimit(1)
                    .minimumScaleFactor(0.5)
                    .foregroundStyle(selected ? Color.white : Color.primary)
                    .padding(.horizontal, 1)
            }
            .frame(width: width, height: height)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help("\(control.displayName) — \(actionName(control))")
        .accessibilityLabel(control.displayName)
        .accessibilityValue(held ? "\(actionName(control)), held" : actionName(control))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    /// The body's fill is opaque, so the shell drawn over the grips hides
    /// their tops.
    private static let bodyFill = Color(red: 0.08, green: 0.1, blue: 0.15)

    private func outline(_ shape: ProfilePicture.Shape, size: CGSize) -> some View {
        filled(shape, size: size, fill: Self.bodyFill, stroke: Color.white.opacity(0.3), lineWidth: 1.5,
               cornerRadius: 18)
    }

    /// A shape filled and outlined. A capsule is a rounded rectangle with
    /// half its short side as the radius, as the Tauri app draws it.
    @ViewBuilder
    private func filled(_ shape: ProfilePicture.Shape, size: CGSize, fill: Color, stroke: Color,
                        lineWidth: CGFloat, cornerRadius: CGFloat = 5) -> some View {
        switch shape {
        case .circle:
            Ellipse().fill(fill).overlay(Ellipse().strokeBorder(stroke, lineWidth: lineWidth))
        case .roundedRect, .capsule:
            let radius = shape == .capsule ? min(size.width, size.height) / 2
                : min(cornerRadius, min(size.width, size.height) / 4)
            RoundedRectangle(cornerRadius: radius).fill(fill)
                .overlay(RoundedRectangle(cornerRadius: radius).strokeBorder(stroke, lineWidth: lineWidth))
        }
    }
}

// MARK: - ActionKind

/// A `Picker`-friendly projection of `Action` that strips associated
/// values so it can drive a simple selection control; `sendPrompt`'s text is
/// preserved separately via `promptTextBinding` and reattached in `makeAction`.
private enum ActionKind: String, CaseIterable, Identifiable, Hashable {
    case none
    case pushToTalk
    case approve
    case reject
    case interrupt
    case stopSpeaking
    case replayLastReply
    case toggleTTS
    case newSession
    case showWindow
    case cycleModel
    case cycleEffort
    case cyclePermissionMode
    case cycleProject
    case cycleFocus
    case toggleControlMode
    case sendPrompt
    case pushToTalkDraft
    case sendDraft

    var id: String { rawValue }

    var displayName: String {
        switch self {
        case .none: return "None"
        case .pushToTalk: return "Push to Talk"
        case .approve: return "Approve (Yes)"
        case .reject: return "Reject (No)"
        case .interrupt: return "Interrupt"
        case .stopSpeaking: return "Stop Speaking"
        case .replayLastReply: return "Replay Last Reply"
        case .toggleTTS: return "Toggle Speech"
        case .newSession: return "New Session"
        case .showWindow: return "Show Window"
        case .cycleModel: return "Cycle Model"
        case .cycleEffort: return "Cycle Effort"
        case .cyclePermissionMode: return "Cycle Permission Mode"
        case .cycleProject: return "Cycle Project"
        case .cycleFocus: return "Cycle Session Focus"
        case .toggleControlMode: return "Toggle Built-in / Remote"
        case .sendPrompt: return "Send Prompt…"
        case .pushToTalkDraft: return "Dictate to Prompt Box"
        case .sendDraft: return "Send Prompt Box"
        }
    }

    init(action: Action) {
        switch action {
        case .none: self = .none
        case .pushToTalk: self = .pushToTalk
        case .sendPrompt: self = .sendPrompt
        case .approve: self = .approve
        case .reject: self = .reject
        case .interrupt: self = .interrupt
        case .stopSpeaking: self = .stopSpeaking
        case .replayLastReply: self = .replayLastReply
        case .toggleTTS: self = .toggleTTS
        case .newSession: self = .newSession
        case .showWindow: self = .showWindow
        case .cycleModel: self = .cycleModel
        case .cycleEffort: self = .cycleEffort
        case .cyclePermissionMode: self = .cyclePermissionMode
        case .cycleProject: self = .cycleProject
        case .cycleFocus: self = .cycleFocus
        case .toggleControlMode: self = .toggleControlMode
        case .pushToTalkDraft: self = .pushToTalkDraft
        case .sendDraft: self = .sendDraft
        }
    }

    /// What an action does, in the menu's words; a prompt shows its text.
    static func summary(of action: Action) -> String {
        if case .sendPrompt(let text) = action, !text.isEmpty { return "Send Prompt: \(text)" }
        return ActionKind(action: action).displayName
    }

    /// Builds the `Action` for this kind, reusing `current`'s prompt
    /// text if it was already a `.sendPrompt` (so switching away and back
    /// doesn't lose what was typed).
    func makeAction(preserving current: Action) -> Action {
        switch self {
        case .none: return .none
        case .pushToTalk: return .pushToTalk
        case .approve: return .approve
        case .reject: return .reject
        case .interrupt: return .interrupt
        case .stopSpeaking: return .stopSpeaking
        case .replayLastReply: return .replayLastReply
        case .toggleTTS: return .toggleTTS
        case .newSession: return .newSession
        case .showWindow: return .showWindow
        case .cycleModel: return .cycleModel
        case .cycleEffort: return .cycleEffort
        case .cyclePermissionMode: return .cyclePermissionMode
        case .cycleProject: return .cycleProject
        case .cycleFocus: return .cycleFocus
        case .toggleControlMode: return .toggleControlMode
        case .pushToTalkDraft: return .pushToTalkDraft
        case .sendDraft: return .sendDraft
        case .sendPrompt:
            if case .sendPrompt(let text) = current { return .sendPrompt(text) }
            return .sendPrompt("Continue")
        }
    }
}
