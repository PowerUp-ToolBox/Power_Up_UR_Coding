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
    private static let tabs = ViewLogic.profileTabs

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
                                  hasAction: { (mapping[$0.id] ?? .none) != .none },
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

/// A built-in profile drawn as plain shapes (DESIGN v2.54, v2.72 B/C): the
/// body in device-body with an outline, and one button per shown control
/// that selects it. Scaled with aspect fit; the canvas is cropped below the
/// last drawn control, so the macOS Keys picture (F21–F24 left out) has no
/// empty row. A control with no action has a dashed border, so "has an
/// action" never depends on colour.
private struct DevicePictureView: View {
    let picture: ProfilePicture
    /// The controls the editor shows; only these are drawn.
    let controls: [ControlDescriptor]
    let selectedID: String?
    /// Drawn with an outline (and lit) while test mode has them down.
    var heldControlIDs: Set<String> = []
    /// The control that owns the recording test mode says would run.
    var ownerControlID: String?
    /// The body's outline: control-border, or the light bar's colour while
    /// the pad shows it (v2.72 C.2).
    var outline: Color = Theme.controlBorder
    let actionName: (ControlDescriptor) -> String
    let hasAction: (ControlDescriptor) -> Bool
    let select: (String) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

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
                    filled(part.shape, size: size, fill: Theme.deviceBody, stroke: outline, lineWidth: 1.5,
                           cornerRadius: 18)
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
        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: selectedID)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: heldControlIDs)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Controls")
    }

    private func controlButton(_ shape: ProfilePicture.Control, control: ControlDescriptor,
                               scale: CGFloat) -> some View {
        let selected = shape.controlID == selectedID
        let held = heldControlIDs.contains(shape.controlID)
        let owns = shape.controlID == ownerControlID
        let mapped = hasAction(control)
        let width = CGFloat(shape.width) * scale
        let height = CGFloat(shape.height) * scale
        let fontSize = min(14, CGFloat(shape.height) * 0.6,
                           CGFloat(shape.width) / (CGFloat(max(1, shape.label.count)) * 0.62)) * scale
        // The key states of v2.72 B: selected, held, hold owner, mapped, none.
        let fill = selected ? Theme.accent : held ? Theme.accent.opacity(0.45)
            : mapped ? Theme.keyMapped : Theme.hover
        let stroke = owns ? Theme.statusWorking : (held || selected) ? Theme.accentText : Theme.keyBorder
        let lineWidth: CGFloat = owns ? 3 : held ? 2.5 : 1
        let dashed = !mapped && !selected && !held && !owns
        return Button {
            select(shape.controlID)
        } label: {
            ZStack {
                filled(shape.shape, size: CGSize(width: width, height: height), fill: fill, stroke: stroke,
                       lineWidth: lineWidth, dashed: dashed)
                Text(shape.label)
                    .font(.system(size: max(fontSize, 6), weight: .semibold))
                    .lineLimit(1)
                    .minimumScaleFactor(0.5)
                    .foregroundStyle(selected || held ? Theme.textStrong : mapped ? Theme.text : Theme.textSecondary)
                    .padding(.horizontal, 1)
            }
            .frame(width: width, height: height)
            .contentShape(Rectangle())
            .powerUpFocusRing(cornerRadius: min(width, height) / 4)
        }
        .buttonStyle(.plain)
        .help("\(control.displayName) — \(actionName(control))")
        .accessibilityLabel(control.displayName)
        .accessibilityValue(held ? "\(actionName(control)), held" : actionName(control))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    /// A shape filled and outlined. A capsule is a rounded rectangle with
    /// half its short side as the radius, as the Tauri app draws it.
    @ViewBuilder
    private func filled(_ shape: ProfilePicture.Shape, size: CGSize, fill: Color, stroke: Color,
                        lineWidth: CGFloat, cornerRadius: CGFloat = 5, dashed: Bool = false) -> some View {
        let style = StrokeStyle(lineWidth: lineWidth, dash: dashed ? [4, 3] : [])
        switch shape {
        case .circle:
            Ellipse().fill(fill).overlay(Ellipse().strokeBorder(stroke, style: style))
        case .roundedRect, .capsule:
            let radius = shape == .capsule ? min(size.width, size.height) / 2
                : min(cornerRadius, min(size.width, size.height) / 4)
            RoundedRectangle(cornerRadius: radius).fill(fill)
                .overlay(RoundedRectangle(cornerRadius: radius).strokeBorder(stroke, style: style))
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

// MARK: - The Device first editor (DESIGN v2.72 A.1, C, ADR 0019)
//
// The main window is the button editor: the device chips pick a profile,
// the picture column shows it, and the Selected button card edits the
// control clicked. They share one `ButtonsEditorState`, a `@StateObject`
// of the main window.

/// The editor's view state; nothing in it is saved.
@MainActor
final class ButtonsEditorState: ObservableObject {
    /// The profile a device chip picked; nil follows the controller in the
    /// slot. A chip never changes the slot (v2.72 A.1).
    @Published var pickedProfileID: String?
    /// The control last clicked on the picture or in the list.
    @Published var selectedControlID: String?
    /// Show as list (DESIGN v2.54).
    @Published var showsList = false

    func pick(_ profileID: String) {
        guard profileID != pickedProfileID else { return }
        pickedProfileID = profileID
        selectedControlID = nil
    }
}

/// The device chips and the profile the editor shows, from one rule
/// (`ViewLogic.deviceChips`), so a chip and the picture always agree.
@MainActor
struct EditorProfiles {
    let chips: [ViewLogic.DeviceChip]
    let profile: DeviceProfile

    init(controller: ControllerService, config: AppConfig, picked: String?) {
        let active = controller.active?.profileID
        var ids = ViewLogic.shownMappingProfiles(ViewLogic.profileTabs.map(\.id), keep: [active, picked],
                                                 config: config)
        // A registered device in the slot gets its own chip.
        if let active, !ViewLogic.profileTabs.contains(where: { $0.id == active }) {
            ids.append(active)
        }
        let inputs = ids.map { id in
            ViewLogic.DeviceChipInput(
                id: id, displayName: DeviceProfile.shown(forProfileID: id).displayName,
                inUse: id == active,
                connected: controller.connected.contains { $0.profileID == id },
                off: (id == DeviceProfile.keyboardID && !config.keyboardKeysEnabled)
                    || (id == DeviceProfile.mediaKeysID && !config.mediaKeysEnabled),
                unavailable: false)
        }
        let battery = controller.isConnected
            ? ViewLogic.BatteryReading(level: controller.batteryLevel.map(Double.init),
                                       charging: controller.isCharging, wired: false)
            : nil
        chips = ViewLogic.deviceChips(inputs, picked: picked, battery: battery)
        profile = DeviceProfile.shown(forProfileID: chips.first(where: \.selected)?.id ?? picked ?? active)
    }

    /// The controls the editor shows: on the keyboard profile, only the keys
    /// macOS can hear (F13–F20).
    var shownControls: [ControlDescriptor] {
        profile.id == DeviceProfile.keyboardID ? profile.controls.filter(\.isReachableOnMac) : profile.controls
    }
}

// MARK: Device chips

/// The header's device chips: a radio group of buttons, one per shown
/// profile (DESIGN v2.72 A.1). Its own view, reading the services it shows.
@MainActor
struct DeviceChipsBar: View {
    @EnvironmentObject private var controller: ControllerService
    @EnvironmentObject private var configStore: ConfigStore
    @ObservedObject var editor: ButtonsEditorState

    var body: some View {
        let chips = EditorProfiles(controller: controller, config: configStore.config,
                                   picked: editor.pickedProfileID).chips
        HStack(spacing: 6) {
            ForEach(chips, id: \.id) { chip in
                Button { editor.pick(chip.id) } label: {
                    DeviceChipLabel(chip: chip)
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()
                .help(chip.battery?.help ?? chip.status)
                .accessibilityLabel(chip.name)
                .accessibilityAddTraits(chip.selected ? [.isSelected] : [])
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Device")
    }
}

private struct DeviceChipLabel: View {
    let chip: ViewLogic.DeviceChip

    var body: some View {
        HStack(spacing: 8) {
            StateDot(state: chip.dot, size: 7)
            Text(chip.label)
                .font(Theme.Fonts.controlMedium)
                .lineLimit(1)
            if let gauge = chip.battery {
                MiniBatteryGauge(gauge: gauge, onLight: chip.selected)
            }
        }
        .foregroundStyle(chip.selected ? Theme.window : Theme.textMuted)
        .padding(.horizontal, 14)
        .frame(minHeight: 36)
        .background(Capsule(style: .continuous).fill(chip.selected ? Theme.text : Color.clear))
        .overlay(Capsule(style: .continuous)
            .strokeBorder(chip.selected ? Theme.text : Theme.controlBorder, lineWidth: 1))
        .contentShape(Capsule(style: .continuous))
        .powerUpFocusRing(cornerRadius: Theme.Radius.chip)
        .fixedSize()
    }
}

/// The battery gauge (v2.64) at chip size, 22×10: outline, fill, bolt and
/// the percent or "Wired".
struct MiniBatteryGauge: View {
    let gauge: ViewLogic.BatteryGaugeView
    /// Drawn on the selected chip's light fill.
    var onLight = false

    var body: some View {
        HStack(spacing: 4) {
            HStack(spacing: 1) {
                RoundedRectangle(cornerRadius: Theme.Radius.gauge, style: .continuous)
                    .strokeBorder(onLight ? Theme.cardBorder : Theme.keyBorder, lineWidth: 1)
                    .frame(width: 22, height: 10)
                    .overlay(alignment: .leading) {
                        RoundedRectangle(cornerRadius: 1.5, style: .continuous)
                            .fill(gauge.tint.color)
                            .frame(width: max(2, 18 * CGFloat(gauge.fraction ?? 0)), height: 6)
                            .padding(.leading, 2)
                            .opacity(gauge.fraction == nil ? 0 : 1)
                    }
                Capsule().fill(onLight ? Theme.cardBorder : Theme.keyBorder).frame(width: 2, height: 4)
            }
            if gauge.charging {
                Image(systemName: "bolt.fill")
                    .font(.system(size: 8, weight: .bold))
                    .foregroundStyle(onLight ? Color(red: 0.06, green: 0.45, blue: 0.24) : Theme.statusReady)
            }
            Text(gauge.percent)
                .font(.system(size: 12))
                .foregroundStyle(onLight ? Color(red: 0.235, green: 0.251, blue: 0.263) : Theme.textSecondary)
        }
        .accessibilityHidden(true)
    }
}

// MARK: Picture column

/// The picture column (DESIGN v2.72 C): one notice, the picture or the
/// list, the hint with Show as list, and the pad-profile line.
@MainActor
struct PictureColumn: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var controller: ControllerService
    @EnvironmentObject private var keySource: KeySourceService
    @ObservedObject var editor: ButtonsEditorState

    var body: some View {
        let model = EditorProfiles(controller: controller, config: configStore.config,
                                   picked: editor.pickedProfileID)
        let profile = model.profile
        let controls = model.shownControls
        let picture = ProfilePicture.builtIn(forProfileID: profile.id)
        let fileDefault = appState.profileLibrary.profile(id: profile.id)?.file.defaultMapping
        let mapping = configStore.config.effectiveMapping(forProfile: profile.id, fallback: fileDefault)
        let editorMode = ViewLogic.mappingEditor(pictureControlIDs: picture?.controls.map(\.controlID),
                                                 controlIDs: controls.map(\.id),
                                                 picked: editor.selectedControlID, listChosen: editor.showsList)
        let canShowPicture = ViewLogic.mappingEditor(pictureControlIDs: picture?.controls.map(\.controlID),
                                                     controlIDs: controls.map(\.id), picked: nil,
                                                     listChosen: false).mode == .picture
        let testing = appState.buttonsTestMode != nil
        VStack(alignment: .leading, spacing: 12) {
            PictureNotice(profileID: profile.id)

            if editorMode.mode == .picture, let picture {
                DevicePictureView(picture: picture, controls: controls, selectedID: editorMode.selected,
                                  heldControlIDs: Set(controls.map(\.id).filter { isTestHeld(profile.id, $0) }),
                                  ownerControlID: controls.map(\.id).first { ownsTestHold(profile.id, $0) },
                                  outline: outline(for: profile),
                                  actionName: { ActionKind.summary(of: mapping[$0.id] ?? .none) },
                                  hasAction: { (mapping[$0.id] ?? .none) != .none },
                                  select: { editor.selectedControlID = $0 })
                    .frame(maxWidth: 582, maxHeight: 390)
                    .frame(maxWidth: .infinity)
            } else {
                AllButtonsGrid(controls: controls, profileID: profile.id, mapping: mapping,
                               selectedID: editorMode.selected,
                               isHeld: { isTestHeld(profile.id, $0) },
                               select: { editor.selectedControlID = $0 })
            }

            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text(ViewLogic.pictureHint(testMode: testing))
                    .font(Theme.Fonts.control)
                    .foregroundStyle(Theme.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
                Button(editorMode.mode == .picture || !canShowPicture ? "Show as list" : "Show picture") {
                    editor.showsList.toggle()
                }
                .buttonStyle(.powerUp(.text, small: true))
                .disabled(!canShowPicture)
                .help(canShowPicture ? "Switch between the picture and a list of every control."
                                     : "This device has no picture, so its controls are listed.")
            }

            PadProfileStrip(profileID: profile.id)
        }
    }

    /// The light bar's colour on the outline only while the pad shows it
    /// (v2.72 C.2): the slot's DualSense on screen, the light on, and a
    /// macOS that drives it.
    private func outline(for profile: DeviceProfile) -> Color {
        guard profile.id == DeviceProfile.dualSenseID,
              LightBar.shows(controller: controller, config: configStore.config) else {
            return Theme.controlBorder
        }
        return Theme.color(for: appState.status)
    }

    /// The profile whose raw control ids test mode's `down` holds.
    private var activeProfileID: String {
        controller.active?.profileID ?? DeviceProfile.dualSenseID
    }

    private func isTestHeld(_ profileID: String, _ control: String) -> Bool {
        guard let tracker = appState.buttonsTestMode else { return false }
        return ViewLogic.isTestHeld(profileID: profileID, control: control, activeProfileID: activeProfileID,
                                    down: tracker.down)
    }

    private func ownsTestHold(_ profileID: String, _ control: String) -> Bool {
        guard let owner = appState.buttonsTestMode?.owner else { return false }
        return ViewLogic.isTestHeld(profileID: profileID, control: control, activeProfileID: activeProfileID,
                                    down: [owner])
    }
}

/// The one notice above the picture (v2.72 C.1): keys that are off with
/// Turn On, else the pinned-away note, else the pairing steps; and for the
/// keys profiles the missing permission with its button.
@MainActor
private struct PictureNotice: View {
    let profileID: String
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var controller: ControllerService
    @EnvironmentObject private var keySource: KeySourceService

    var body: some View {
        let config = configStore.config
        let off = profileID == DeviceProfile.keyboardID ? !config.keyboardKeysEnabled
            : profileID == DeviceProfile.mediaKeysID ? !config.mediaKeysEnabled : false
        VStack(alignment: .leading, spacing: 8) {
            if let notice = ViewLogic.profileOff(profileID: profileID, off: off, unavailable: false) {
                WarnBox(notice.text) {
                    if let button = notice.button, let setting = notice.setting {
                        Button(button) { turnOn(setting) }
                            .buttonStyle(.powerUp(.primary, small: true))
                    }
                }
            } else if let note = pinnedNote {
                InfoNotice(text: note)
            } else if showsPairing {
                let hint = ViewLogic.pairingHint(forProfileID: profileID)
                InfoNotice(text: hint.steps.joined(separator: " "), detail: hint.note)
            }
            if profileID == DeviceProfile.keyboardID, config.keyboardKeysEnabled {
                KeySourceStateRows(status: keySource.status, kind: .pedalKeys,
                                   request: keySource.requestPermission, check: keySource.refreshPermission,
                                   compact: true)
            } else if profileID == DeviceProfile.mediaKeysID, config.mediaKeysEnabled {
                MediaKeyNotice(source: appState.mediaKeySource)
            }
        }
    }

    private var pinnedNote: String? {
        guard DeviceProfile.gamepadIDs.contains(profileID), !controller.isConnected else { return nil }
        return ViewLogic.pinnedControllerAwayNote(connected: controller.connected, active: controller.active,
                                                  pinnedID: configStore.config.controllerDeviceID)
    }

    /// The pairing steps, for a gamepad profile while no controller is in
    /// the slot (the sidebar's card before v2.72).
    private var showsPairing: Bool {
        DeviceProfile.gamepadIDs.contains(profileID) && !controller.isConnected
    }

    private func turnOn(_ setting: String) {
        switch setting {
        case "keyboardKeysEnabled": configStore.config.keyboardKeysEnabled = true
        case "mediaKeysEnabled": configStore.config.mediaKeysEnabled = true
        default: break
        }
    }
}

/// The media keys' missing permission above their picture.
private struct MediaKeyNotice: View {
    @ObservedObject var source: KeySourceService

    var body: some View {
        KeySourceStateRows(status: source.status, kind: .mediaKeys, request: source.requestPermission,
                           check: source.refreshPermission, compact: true)
    }
}

/// A quiet notice in the card style (the pinned-away note, pairing).
private struct InfoNotice: View {
    let text: String
    var detail: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(text)
                .font(Theme.Fonts.control)
                .foregroundStyle(Theme.text)
                .fixedSize(horizontal: false, vertical: true)
            if let detail {
                NoteText(detail)
            }
        }
        .padding(.vertical, 10)
        .padding(.horizontal, 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.banner, style: .continuous).fill(Theme.card))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.banner, style: .continuous)
            .strokeBorder(Theme.cardBorder, lineWidth: 1))
    }
}

/// Which profile the GameController pad in the slot uses and why, the
/// "In use" label, and the menu that picks one by hand (DESIGN v2.61 F),
/// shown only while that profile is the one on screen.
@MainActor
private struct PadProfileStrip: View {
    let profileID: String
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var controller: ControllerService

    private func profileName(_ id: String) -> String {
        ViewLogic.profileTabTitle(id: id, displayName: DeviceProfile.shown(forProfileID: id).displayName)
    }

    var body: some View {
        if let pad = controller.active, let padProfile = controller.activeProfile,
           padProfile.profileID == profileID,
           let line = ViewLogic.controllerProfileLine(padProfile, profileName: profileName(padProfile.profileID)) {
            let choices = ViewLogic.controllerProfileChoices(files: appState.profileLibrary.profiles,
                                                             inUse: padProfile.profileID,
                                                             config: configStore.config)
            let picked = configStore.config.controllerProfiles[pad.id]
            HStack(alignment: .center, spacing: 10) {
                Text("In use")
                    .font(Theme.Fonts.caption.weight(.medium))
                    .foregroundStyle(Theme.positiveText)
                Text(line)
                    .font(Theme.Fonts.caption)
                    .foregroundStyle(Theme.textSecondary)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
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
                .labelsHidden()
                .controlSize(.small)
                .frame(maxWidth: 200)
                .accessibilityLabel("Profile for this controller")
                .help("Automatic uses a profile file that matches this controller, else the built-in profile for its kind.")
            }
        }
    }
}

// MARK: List mode

/// Every control of the shown profile as a grid of rows (v2.72 C.4): the
/// glyph, the control's name and what it does. A row selects the control.
private struct AllButtonsGrid: View {
    let controls: [ControlDescriptor]
    let profileID: String
    let mapping: DeviceMapping
    let selectedID: String?
    let isHeld: (String) -> Bool
    let select: (String) -> Void

    var body: some View {
        LazyVGrid(columns: [GridItem(.flexible(), spacing: 12), GridItem(.flexible(), spacing: 12)],
                  alignment: .leading, spacing: 4) {
            ForEach(controls) { control in
                let action = mapping[control.id] ?? .none
                let selected = control.id == selectedID
                Button { select(control.id) } label: {
                    HStack(spacing: 10) {
                        Image(systemName: Theme.symbol(for: control, profileID: profileID))
                            .font(Theme.Fonts.glyph)
                            .foregroundStyle(Theme.text)
                            .frame(minWidth: 40, minHeight: 26)
                            .background(RoundedRectangle(cornerRadius: Theme.Radius.glyph, style: .continuous)
                                .fill(Theme.keyMapped))
                        VStack(alignment: .leading, spacing: 1) {
                            Text(control.displayName)
                                .font(Theme.Fonts.caption)
                                .foregroundStyle(Theme.textSecondary)
                                .lineLimit(1)
                            Text(ActionKind.summary(of: action))
                                .font(Theme.Fonts.control)
                                .foregroundStyle(action == .none ? Theme.textSecondary : Theme.textPill)
                                .lineLimit(1)
                                .truncationMode(.tail)
                        }
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .frame(minHeight: 40)
                    .background(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
                        .fill(isHeld(control.id) ? Theme.accent.opacity(0.3)
                              : selected ? Theme.cardBorder : Color.clear))
                    .overlay {
                        if isHeld(control.id) {
                            RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
                                .strokeBorder(Theme.accentText, lineWidth: 2)
                        }
                    }
                    .contentShape(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous))
                    .powerUpFocusRing()
                }
                .buttonStyle(.plain)
                .accessibilityLabel(control.displayName)
                .accessibilityValue(ActionKind.summary(of: action))
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
    }
}

// MARK: Selected button card

/// The Selected button card (DESIGN v2.72 C.6): the control's name, its
/// grouped action menu, the prompt editor for Send Prompt, what the action
/// does, the test row, and Reset to Defaults.
@MainActor
struct ButtonEditorCard: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var controller: ControllerService
    @ObservedObject var editor: ButtonsEditorState

    var body: some View {
        let model = EditorProfiles(controller: controller, config: configStore.config,
                                   picked: editor.pickedProfileID)
        let profile = model.profile
        let controls = model.shownControls
        let picture = ProfilePicture.builtIn(forProfileID: profile.id)
        let selected = ViewLogic.mappingEditor(pictureControlIDs: picture?.controls.map(\.controlID),
                                               controlIDs: controls.map(\.id), picked: editor.selectedControlID,
                                               listChosen: editor.showsList).selected
        let fileDefault = appState.profileLibrary.profile(id: profile.id)?.file.defaultMapping
        VStack(alignment: .leading, spacing: Theme.Space.cardGap) {
            if let control = controls.first(where: { $0.id == selected }) {
                SelectedControlEditor(control: control, profileID: profile.id, fallback: fileDefault)
            } else {
                NoteText("Click a button on the picture, or pick one from the list.")
            }
            TestRow()
            VStack(alignment: .leading, spacing: 2) {
                Button("Reset to Defaults") { configStore.resetMapping(forProfile: profile.id) }
                    .buttonStyle(.powerUp(.text, small: true))
                    .padding(.leading, -10)
                    .help("Puts every control of \(ViewLogic.profileTabTitle(id: profile.id, displayName: profile.displayName)) back to its default action.")
                NoteText("Edits apply immediately and save automatically.")
            }
        }
        .deviceFirstCard()
    }
}

/// The selected control: its name, "What it does", and for Send Prompt
/// the prompt, the starters and Send now. Every edit saves through
/// `setAction(_:onProfile:control:)` (DESIGN v2.54).
@MainActor
private struct SelectedControlEditor: View {
    let control: ControlDescriptor
    let profileID: String
    var fallback: DeviceMapping?
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore

    private var action: Action {
        configStore.config.effectiveMapping(forProfile: profileID, fallback: fallback)[control.id] ?? .none
    }

    private func setAction(_ action: Action) {
        configStore.config.setAction(action, onProfile: profileID, control: control.id, fallback: fallback)
    }

    private static let groups: [(title: String, kinds: [ActionKind])] = [
        ("Conversation", [.approve, .reject, .sendPrompt, .sendDraft]),
        ("Voice", [.pushToTalk, .pushToTalkDraft, .stopSpeaking, .replayLastReply, .toggleTTS]),
        ("Session", [.interrupt, .newSession, .cycleModel, .cycleEffort, .cyclePermissionMode, .cycleProject,
                     .cycleFocus, .toggleControlMode]),
        ("App", [.showWindow, .none]),
    ]

    var body: some View {
        let kind = ActionKind(action: action)
        VStack(alignment: .leading, spacing: Theme.Space.cardGap) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Selected button")
                    .font(Theme.Fonts.caption)
                    .foregroundStyle(Theme.textSecondary)
                HStack(spacing: 10) {
                    Image(systemName: Theme.symbol(for: control, profileID: profileID))
                        .font(.system(size: 17, weight: .medium))
                        .foregroundStyle(Theme.accentText)
                        .accessibilityHidden(true)
                    Text(control.displayName)
                        .font(Theme.Fonts.controlName)
                        .foregroundStyle(Theme.text)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            VStack(alignment: .leading, spacing: 6) {
                Text("What it does")
                    .font(Theme.Fonts.caption)
                    .foregroundStyle(Theme.textSecondary)
                actionMenu(kind)
            }
            if kind == .sendPrompt {
                PromptBlock(control: control, text: promptText, setText: { setAction(.sendPrompt($0)) })
            }
            if let help = ViewLogic.actionHelp(kind: kind.rawValue, controlMode: configStore.config.controlMode) {
                NoteText(help)
            }
        }
    }

    private var promptText: String {
        if case .sendPrompt(let text) = action { return text }
        return ""
    }

    /// The grouped action menu, 42 high (a Menu with its own frame: a
    /// native menu Picker can't be drawn at the design's size).
    private func actionMenu(_ kind: ActionKind) -> some View {
        Menu {
            ForEach(Self.groups, id: \.title) { group in
                Section(group.title) {
                    ForEach(group.kinds) { option in
                        Toggle(option.displayName, isOn: Binding(
                            get: { option == kind },
                            set: { on in if on { setAction(option.makeAction(preserving: action)) } }))
                    }
                }
            }
        } label: {
            Text(kind.displayName)
                .font(Theme.Fonts.body)
        }
        .menuStyle(.borderlessButton)
        .tint(Theme.text)
        .padding(.horizontal, 12)
        .frame(maxWidth: .infinity, minHeight: Theme.Space.actionMenu, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous).fill(Theme.window))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
            .strokeBorder(Theme.controlBorder, lineWidth: 1))
        .accessibilityLabel("\(control.displayName) action")
        .accessibilityValue(kind.displayName)
    }
}

/// Send Prompt's editor: the prompt, the starters as pills, Send now and
/// the empty-prompt warning (pinned by view/prompt-editor.json).
@MainActor
private struct PromptBlock: View {
    let control: ControlDescriptor
    let text: String
    let setText: (String) -> Void
    @EnvironmentObject private var appState: AppState

    var body: some View {
        let view = ViewLogic.promptEditor(text: text, canAcceptInput: appState.canAcceptInput)
        let testing = appState.buttonsTestMode != nil
        let empty = view.warning != nil
        VStack(alignment: .leading, spacing: 8) {
            Text("Prompt")
                .font(Theme.Fonts.caption)
                .foregroundStyle(Theme.textSecondary)
            TextField("Prompt text", text: Binding(get: { text }, set: setText), axis: .vertical)
                .textFieldStyle(.plain)
                .font(Theme.Fonts.body)
                .foregroundStyle(Theme.text)
                .lineLimit(3...6)
                .padding(.vertical, 10)
                .padding(.horizontal, 12)
                .frame(minHeight: 80, alignment: .topLeading)
                .background(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
                    .fill(Theme.window))
                .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
                    .strokeBorder(empty ? Theme.warnBorder : Theme.controlBorder, lineWidth: 1))
                .accessibilityLabel("\(control.displayName) prompt")
            if let warning = view.warning {
                NoteText(warning, color: Theme.warnText)
            }
            Text("Start from")
                .font(Theme.Fonts.caption)
                .foregroundStyle(Theme.textSecondary)
            FlowLayout(spacing: 6) {
                ForEach(ViewLogic.promptStarters, id: \.self) { starter in
                    Button(starter) { setText(starter) }
                        .buttonStyle(PillButtonStyle(selected: starter == text))
                        .accessibilityAddTraits(starter == text ? .isSelected : [])
                }
            }
            Button("Send now") { appState.handle(.sendPrompt(text)) }
                .buttonStyle(.powerUp(.secondary, small: true))
                .disabled(!view.canSend || testing)
                .help(testing ? ViewLogic.testModeSendHelp : view.sendHelp)
        }
    }
}

/// Test buttons (DESIGN v2.55): the switch, what test mode does, and the
/// last press's line `<profile> · <control> — <what it would do>`.
@MainActor
private struct TestRow: View {
    @EnvironmentObject private var appState: AppState

    var body: some View {
        let testing = appState.buttonsTestMode != nil
        VStack(alignment: .leading, spacing: 8) {
            Rectangle().fill(Theme.cardBorder).frame(height: 1)
            Toggle(isOn: Binding(get: { appState.buttonsTestMode != nil },
                                 set: { appState.setButtonsTestMode($0) })) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Test buttons")
                        .font(Theme.Fonts.controlMedium)
                        .foregroundStyle(Theme.text)
                    Text(testing ? ViewLogic.testModeBanner
                         : appState.canStartButtonsTest ? "Press a control to see what it would do. Nothing is sent."
                         : "Finish the recording first.")
                        .font(Theme.Fonts.caption)
                        .foregroundStyle(Theme.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .toggleStyle(.powerUpSwitch)
            .disabled(!testing && !appState.canStartButtonsTest)
            .help("Press a control to see what it would do, without doing it.")
            if testing, let press = appState.lastTestPress {
                Text(testLine(press))
                    .font(Theme.Fonts.caption.weight(.medium))
                    .foregroundStyle(Theme.text)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.updatesFrequently)
            }
        }
    }

    private func testLine(_ press: TestPress) -> String {
        let pressed = DeviceProfile.shown(forProfileID: press.profileID)
        let name = pressed.controls.first { $0.id == press.control }?.displayName ?? press.control
        let action = press.action == .none ? nil : ActionKind.summary(of: press.action)
        return "\(pressed.displayName) · \(name) — "
            + ViewLogic.testPressLine(phase: press.phase, effect: press.effect, actionName: action)
    }
}
