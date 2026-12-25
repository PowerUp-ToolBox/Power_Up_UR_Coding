import SwiftUI

// MARK: - The picture

/// A shape of the picture as a SwiftUI shape: the canvas geometry moved so
/// `origin` is at the top left, then scaled. Its stroke is never clipped,
/// so a control drawn in a frame of its bounds keeps its whole border.
struct PictureShape: Shape {
    let geometry: ProfilePicture.Geometry
    var origin: CGPoint = .zero
    var scale: CGFloat = 1

    func path(in rect: CGRect) -> Path {
        let place = { (point: CGPoint) in
            CGPoint(x: (point.x - origin.x) * scale, y: (point.y - origin.y) * scale)
        }
        let box = { (rect: CGRect) in
            CGRect(origin: place(rect.origin), size: CGSize(width: rect.width * scale, height: rect.height * scale))
        }
        var path = Path()
        switch geometry {
        case .path(let segments):
            for segment in segments {
                switch segment {
                case .move(let point): path.move(to: place(point))
                case .line(let point): path.addLine(to: place(point))
                case let .quad(control, to): path.addQuadCurve(to: place(to), control: place(control))
                case let .cubic(control1, control2, to):
                    path.addCurve(to: place(to), control1: place(control1), control2: place(control2))
                case .close: path.closeSubpath()
                }
            }
        case let .circle(center, radius):
            path.addEllipse(in: box(CGRect(x: center.x - radius, y: center.y - radius,
                                           width: radius * 2, height: radius * 2)))
        case .ellipse(let rect):
            path.addEllipse(in: box(rect))
        case let .rect(rect, cornerRadius):
            let scaled = box(rect)
            let radius = min(cornerRadius * scale, scaled.width / 2, scaled.height / 2)
            // Circular, as SVG's rx draws it: a continuous corner flattens
            // a pill whose rx is half its height.
            path.addRoundedRect(in: scaled, cornerSize: CGSize(width: radius, height: radius), style: .circular)
        }
        return path
    }
}

/// One piece of picture art drawn in its roles' colours: its fill, then
/// its stroke (width, opacity, dash, caps and joins from the art).
private struct PictureArtView: View {
    let art: ProfilePicture.Art
    let origin: CGPoint
    let scale: CGFloat
    var fill: Color?
    var stroke: Color?
    var strokeWidth: CGFloat?
    var strokeOpacity: Double?
    var dash: [CGFloat]?

    var body: some View {
        let shape = PictureShape(geometry: art.geometry, origin: origin, scale: scale)
        let style = StrokeStyle(lineWidth: (strokeWidth ?? art.strokeWidth) * scale,
                                lineCap: art.roundCaps ? .round : .butt,
                                lineJoin: art.roundJoins ? .round : .miter,
                                dash: (dash ?? art.dash).map { $0 * scale })
        ZStack {
            if let fill {
                shape.fill(fill.opacity(art.fillOpacity))
            }
            if let stroke {
                shape.stroke(stroke.opacity(strokeOpacity ?? art.strokeOpacity), style: style)
            }
        }
        .opacity(art.opacity)
    }
}

/// A built-in profile drawn as its illustration (DESIGN v2.73, v2.72 B/C):
/// the body art, then each shown control as a button shaped like its hit
/// shape (clicks outside the shape fall through), with its details and
/// label. Scaled with aspect fit; the macOS Macro Pad picture, which leaves out
/// F21–F24, is cropped below F17–F20 (`ViewLogic.croppedPicture`). A
/// control with no action has a dashed border, so "has an action" never
/// depends on colour.
struct DevicePictureView: View {
    let picture: ProfilePicture
    /// The controls the editor shows; only these are drawn.
    let controls: [ControlDescriptor]
    let selectedID: String?
    /// Drawn with an outline (and lit) while test mode has them down.
    var heldControlIDs: Set<String> = []
    /// The control that owns the recording test mode says would run.
    var ownerControlID: String?
    /// The light bar's strips: the line colour, or the light bar's own
    /// while the pad shows it (v2.72 C.2).
    var lightBar: Color = Theme.pictureLine
    let actionName: (ControlDescriptor) -> String
    let hasAction: (ControlDescriptor) -> Bool
    let select: (String) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let shown = picture.controls.map(\.controlID).filter { id in controls.contains { $0.id == id } }
        let drawn = ViewLogic.croppedPicture(picture, drawn: shown)
        GeometryReader { geometry in
            let scale = min(geometry.size.width / drawn.width, geometry.size.height / drawn.height)
            let left = (geometry.size.width - drawn.width * scale) / 2
            let origin = CGPoint(x: -left / scale, y: 0)
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    ForEach(Array(drawn.body.enumerated()), id: \.offset) { _, art in
                        PictureArtView(art: art, origin: origin, scale: scale,
                                       fill: art.tag == .lightbar ? lightBar : art.fill.map(Theme.color(for:)),
                                       stroke: art.stroke.map(Theme.color(for:)))
                    }
                }
                .allowsHitTesting(false)
                .accessibilityHidden(true)
                ForEach(drawn.controls) { shape in
                    if let control = controls.first(where: { $0.id == shape.controlID }) {
                        controlButton(shape, control: control, scale: scale)
                            .position(x: left + shape.bounds.midX * scale, y: shape.bounds.midY * scale)
                        // A label beside its shape (Create, Options) is a
                        // click target too; one on its shape lets clicks
                        // through to the button.
                        Text(shape.label)
                            .font(.system(size: max(shape.labelSize * scale, 5), weight: .semibold))
                            .lineLimit(1)
                            .fixedSize()
                            .foregroundStyle(labelColor(shape, control: control)
                                .opacity(labelOpacity(shape, control: control)))
                            .contentShape(Rectangle())
                            .onTapGesture { select(shape.controlID) }
                            .position(x: left + shape.labelCenter.x * scale, y: shape.labelCenter.y * scale)
                            .allowsHitTesting(!shape.bounds.contains(shape.labelCenter))
                            .accessibilityHidden(true)
                    }
                }
            }
        }
        .aspectRatio(drawn.width / max(drawn.height, 1), contentMode: .fit)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: selectedID)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: heldControlIDs)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Controls")
    }

    /// The colour of the label and of a label-role glyph in the key states
    /// of v2.72 B: text-strong on the accent, text-2 with no action, else
    /// the label role.
    private func labelColor(_ shape: ProfilePicture.Control, control: ControlDescriptor) -> Color {
        if shape.controlID == selectedID || heldControlIDs.contains(shape.controlID) { return Theme.textStrong }
        if !hasAction(control) { return Theme.textSecondary }
        return Theme.color(for: .label)
    }

    /// The label text's opacity: the art's on a plain mapped control, full
    /// in every other state (v2.73 C.3). Glyphs never take it.
    private func labelOpacity(_ shape: ProfilePicture.Control, control: ControlDescriptor) -> Double {
        let plain = shape.controlID != selectedID && !heldControlIDs.contains(shape.controlID) && hasAction(control)
        return plain ? shape.labelOpacity : 1
    }

    private func controlButton(_ shape: ProfilePicture.Control, control: ControlDescriptor,
                               scale: CGFloat) -> some View {
        let selected = shape.controlID == selectedID
        let held = heldControlIDs.contains(shape.controlID)
        let owns = shape.controlID == ownerControlID
        let mapped = hasAction(control)
        let bounds = shape.bounds
        // The key states of v2.72 B (v2.73 C): selected, held, hold owner,
        // mapped, none.
        let fill = selected ? Theme.accent : held ? Theme.accent.opacity(0.45) : Theme.color(for: .keyFill)
        let stroke = owns ? Theme.statusWorking : (held || selected) ? Theme.accentText : Theme.color(for: .keyStroke)
        let lineWidth: CGFloat? = owns ? 3 : held ? 2.5 : nil
        let dashed = !mapped && !selected && !held && !owns
        let plain = mapped && !selected && !held && !owns
        let glyph = labelColor(shape, control: control)
        let round: Bool
        if case .circle = shape.hit.geometry { round = true } else { round = false }
        return Button {
            select(shape.controlID)
        } label: {
            ZStack {
                PictureArtView(art: shape.hit, origin: bounds.origin, scale: scale, fill: fill, stroke: stroke,
                               strokeWidth: lineWidth, strokeOpacity: plain ? nil : 1,
                               dash: dashed ? [4, 3] : nil)
                ForEach(Array(shape.details.enumerated()), id: \.offset) { _, detail in
                    PictureArtView(art: detail, origin: bounds.origin, scale: scale,
                                   fill: detail.fill.map { $0 == .label ? glyph : Theme.color(for: $0) },
                                   stroke: detail.stroke.map(Theme.color(for:)))
                }
            }
            .frame(width: bounds.width * scale, height: bounds.height * scale, alignment: .topLeading)
            .contentShape(PictureShape(geometry: shape.hit.geometry, origin: bounds.origin, scale: scale))
            .powerUpFocusRing(cornerRadius: round ? min(bounds.width, bounds.height) * scale / 2
                                                  : min(8, min(bounds.width, bounds.height) * scale / 2))
        }
        .buttonStyle(.plain)
        .help("\(control.displayName) — \(actionName(control))")
        .accessibilityLabel(control.displayName)
        .accessibilityValue(held ? "\(actionName(control)), held" : actionName(control))
        .accessibilityAddTraits(selected ? .isSelected : [])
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
    /// The last `AppState.EditorRequest` applied.
    private var appliedRequest = 0

    func pick(_ profileID: String) {
        guard profileID != pickedProfileID else { return }
        pickedProfileID = profileID
        selectedControlID = nil
    }

    /// Picks what AppState asked for (Show Shortcuts, a shortcut just
    /// recorded), once per ask.
    func apply(_ request: AppState.EditorRequest?) {
        guard let request, request.serial != appliedRequest else { return }
        appliedRequest = request.serial
        pick(request.profileID)
        if let control = request.controlID { selectedControlID = control }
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
        let tabs = ViewLogic.profileTabs.map(\.id)
        var ids = ViewLogic.shownMappingProfiles(tabs, keep: [active, picked], config: config)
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
                    || (id == DeviceProfile.mediaKeysID && !config.mediaKeysEnabled)
                    || (id == DeviceProfile.shortcutsID && !config.keyboardShortcutsEnabled),
                unavailable: false,
                // Shortcuts: none has an action yet (DESIGN v2.74 E.1).
                notSetUp: id == DeviceProfile.shortcutsID && !config.keyboardShortcuts.contains {
                    config.action(onProfile: DeviceProfile.shortcutsID, control: $0.id) != .none
                })
        }
        let battery = controller.isConnected
            ? ViewLogic.BatteryReading(level: controller.batteryLevel.map(Double.init),
                                       charging: controller.isCharging, wired: false)
            : nil
        chips = ViewLogic.deviceChips(inputs, picked: picked, battery: battery)
        profile = DeviceProfile.shown(forProfileID: chips.first(where: \.selected)?.id ?? picked ?? active,
                                      config: config)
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
    /// Laid out as a wrapping flow (the header's narrow form), not one row.
    var wraps = false

    var body: some View {
        let chips = EditorProfiles(controller: controller, config: configStore.config,
                                   picked: editor.pickedProfileID).chips
        let layout = wraps ? AnyLayout(FlowLayout(spacing: 6, lineSpacing: 6)) : AnyLayout(HStackLayout(spacing: 6))
        layout {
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
                BatteryGauge(gauge: gauge, onLight: chip.selected)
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
struct BatteryGauge: View {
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

            if profile.id == DeviceProfile.shortcutsID {
                // The Shortcuts editor is the list (DESIGN v2.74 E.3).
                ShortcutsEditor(mapping: mapping, selectedID: editorMode.selected,
                                isHeld: { isTestHeld(profile.id, $0) },
                                ownsHold: { ownsTestHold(profile.id, $0) },
                                select: { editor.selectedControlID = $0 })
                Text(ViewLogic.pictureHint(testMode: testing))
                    .font(Theme.Fonts.control)
                    .foregroundStyle(Theme.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            } else if editorMode.mode == .picture, let picture {
                DevicePictureView(picture: picture, controls: controls, selectedID: editorMode.selected,
                                  heldControlIDs: Set(controls.map(\.id).filter { isTestHeld(profile.id, $0) }),
                                  ownerControlID: controls.map(\.id).first { ownsTestHold(profile.id, $0) },
                                  lightBar: lightBar(for: profile),
                                  actionName: { ActionKind.summary(of: mapping[$0.id] ?? .none) },
                                  hasAction: { (mapping[$0.id] ?? .none) != .none },
                                  select: { editor.selectedControlID = $0 })
                    .frame(maxWidth: 582, maxHeight: 390)
                    .frame(maxWidth: .infinity)
            } else {
                AllButtonsGrid(controls: controls, profileID: profile.id, mapping: mapping,
                               selectedID: editorMode.selected,
                               isHeld: { isTestHeld(profile.id, $0) },
                               ownsHold: { ownsTestHold(profile.id, $0) },
                               select: { editor.selectedControlID = $0 })
            }

            if profile.id != DeviceProfile.shortcutsID {
                pictureHint(testing: testing, editorMode: editorMode, canShowPicture: canShowPicture)
                PadProfileStrip(profileID: profile.id)
            }
        }
        .onAppear { editor.apply(appState.editorRequest) }
        .onChange(of: appState.editorRequest) { _, request in editor.apply(request) }
        // Switching to another chip ends a recording (DESIGN v2.74 E.6).
        .onChange(of: editor.pickedProfileID) { _, picked in
            if picked != DeviceProfile.shortcutsID { appState.cancelShortcutRecording() }
        }
    }

    /// The line under the picture and Show as list.
    private func pictureHint(testing: Bool, editorMode: (mode: ViewLogic.MappingEditorMode, selected: String?),
                             canShowPicture: Bool) -> some View {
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
    }

    /// The light bar's colour on its strips only while the pad shows it
    /// (v2.72 C.2, v2.73 C): the slot's DualSense on screen, the light on,
    /// and a macOS that drives it; the line colour otherwise.
    private func lightBar(for profile: DeviceProfile) -> Color {
        guard profile.id == DeviceProfile.dualSenseID,
              LightBar.shows(controller: controller, config: configStore.config) else {
            return Theme.pictureLine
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
            : profileID == DeviceProfile.mediaKeysID ? !config.mediaKeysEnabled
            : profileID == DeviceProfile.shortcutsID ? !config.keyboardShortcutsEnabled : false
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
                                   request: { keySource.requestPermission() }, check: { keySource.refreshPermission() },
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
        case "keyboardShortcutsEnabled": configStore.config.keyboardShortcutsEnabled = true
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
    /// Whether this control owns the recording hold in test mode (v2.55):
    /// drawn with the v2.72 B hold-owner border and a "Would record" label.
    let ownsHold: (String) -> Bool
    let select: (String) -> Void

    var body: some View {
        LazyVGrid(columns: [GridItem(.flexible(), spacing: 12), GridItem(.flexible(), spacing: 12)],
                  alignment: .leading, spacing: 4) {
            ForEach(controls) { control in
                let action = mapping[control.id] ?? .none
                let selected = control.id == selectedID
                let held = isHeld(control.id)
                let owns = ownsHold(control.id)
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
                        if owns {
                            Text("Would record")
                                .font(Theme.Fonts.caption)
                                .foregroundStyle(Theme.statusWorking)
                                .lineLimit(1)
                                .fixedSize()
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .frame(minHeight: 40)
                    .background(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
                        .fill(held ? Theme.accent.opacity(0.3)
                              : selected ? Theme.accentWash : Color.clear))
                    .overlay {
                        // v2.72 B: hold owner 3pt statusWorking, held 2pt
                        // accentText, selected 1pt accentText (3:1 or more).
                        if owns || held || selected {
                            RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
                                .strokeBorder(owns ? Theme.statusWorking : Theme.accentText,
                                              lineWidth: owns ? 3 : held ? 2 : 1)
                        }
                    }
                    .contentShape(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous))
                    .powerUpFocusRing()
                }
                .buttonStyle(.plain)
                .accessibilityLabel(control.displayName)
                .accessibilityValue(owns ? "\(ActionKind.summary(of: action)), would record"
                                    : held ? "\(ActionKind.summary(of: action)), held"
                                    : ActionKind.summary(of: action))
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
    }
}

// MARK: The Shortcuts editor (ADR 0020, DESIGN v2.74 E)

/// A chord drawn as keycaps: one per modifier glyph, then the key.
struct ShortcutKeycaps: View {
    let chord: CoreBridge.Chord
    var small = false

    var body: some View {
        HStack(spacing: small ? 3 : 4) {
            ForEach(Array(ShortcutKeys.keycaps(chord).enumerated()), id: \.offset) { _, cap in
                Text(cap)
                    .font(.system(size: small ? 11 : 12, weight: .semibold))
                    .foregroundStyle(Theme.text)
                    .lineLimit(1)
                    .fixedSize()
                    .padding(.horizontal, small ? 5 : 7)
                    .frame(minWidth: small ? 20 : 24, minHeight: small ? 20 : 24)
                    .background(RoundedRectangle(cornerRadius: Theme.Radius.glyph, style: .continuous)
                        .fill(Theme.keyMapped))
                    .overlay(RoundedRectangle(cornerRadius: Theme.Radius.glyph, style: .continuous)
                        .strokeBorder(Theme.keyBorder.opacity(0.6), lineWidth: 1))
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(CoreBridge.shortcutLabel(chord))
    }
}

/// The Shortcuts device's editor: the bar (Record Shortcut, its help and
/// its lines), then the list of recorded shortcuts, each a row of keycaps,
/// its name and what it does; with none recorded, the empty state holds
/// the bar. There is no picture (DESIGN v2.74).
@MainActor
private struct ShortcutsEditor: View {
    let mapping: DeviceMapping
    let selectedID: String?
    let isHeld: (String) -> Bool
    let ownsHold: (String) -> Bool
    let select: (String) -> Void
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var configStore: ConfigStore
    @EnvironmentObject private var shortcuts: ShortcutService

    var body: some View {
        let list = configStore.config.keyboardShortcuts
        let bar = ViewLogic.shortcutBar(platform: "macos", count: list.count, recording: shortcuts.isRecording,
                                        refusal: shortcuts.refusal, caution: shortcuts.caution,
                                        waited: shortcuts.waited, available: true,
                                        secureInput: shortcuts.secureInput)
        VStack(alignment: .leading, spacing: 12) {
            if let empty = bar.empty {
                Text(empty)
                    .font(Theme.Fonts.body)
                    .foregroundStyle(Theme.text)
                    .fixedSize(horizontal: false, vertical: true)
            }
            ShortcutBarView(bar: bar)
            if !list.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(list) { shortcut in
                        row(shortcut)
                    }
                }
            }
        }
        .padding(Theme.Space.cardPadding)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous).fill(Theme.card))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
            .strokeBorder(Theme.cardBorder, lineWidth: 1))
        .task {
            // Secure keyboard entry, checked while the editor shows.
            while !Task.isCancelled {
                shortcuts.refreshSecureInput()
                try? await Task.sleep(nanoseconds: 2_000_000_000)
            }
        }
    }

    private func row(_ shortcut: RecordedShortcut) -> some View {
        let action = mapping[shortcut.id] ?? .none
        let selected = shortcut.id == selectedID
        let held = isHeld(shortcut.id)
        let owns = ownsHold(shortcut.id)
        let label = CoreBridge.shortcutLabel(shortcut.chord)
        let status = ViewLogic.shortcutStatus(claim: appState.shortcutClaim(shortcut), label: label, trigger: nil,
                                              platform: "macos", winChord: false)
        let name = CoreBridge.shortcutDisplayName(shortcut)
        return Button { select(shortcut.id) } label: {
            HStack(spacing: 12) {
                ShortcutKeycaps(chord: shortcut.chord)
                    .frame(minWidth: 110, alignment: .leading)
                VStack(alignment: .leading, spacing: 1) {
                    Text(name)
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
                if owns {
                    Text("Would record")
                        .font(Theme.Fonts.caption)
                        .foregroundStyle(Theme.statusWorking)
                        .lineLimit(1)
                        .fixedSize()
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .frame(minHeight: 44)
            .background(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
                .fill(held ? Theme.accent.opacity(0.3) : selected ? Theme.accentWash : Color.clear))
            .overlay {
                if owns || held || selected {
                    RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
                        .strokeBorder(owns ? Theme.statusWorking : Theme.accentText,
                                      lineWidth: owns ? 3 : held ? 2 : 1)
                }
            }
            .contentShape(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous))
            .powerUpFocusRing()
        }
        .buttonStyle(.plain)
        .help(status?.text ?? label)
        .accessibilityLabel(name == label ? label : "\(name), \(label)")
        .accessibilityValue(owns ? "\(ActionKind.summary(of: action)), would record"
                            : held ? "\(ActionKind.summary(of: action)), held"
                            : ActionKind.summary(of: action))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// The Shortcuts bar (`ViewLogic.shortcutBar`): Record Shortcut, the live
/// preview of the modifiers held while recording, the help line, and the
/// refusal, hint, caution and secure input lines.
@MainActor
private struct ShortcutBarView: View {
    let bar: ViewLogic.ShortcutBar
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var shortcuts: ShortcutService

    var body: some View {
        let recording = shortcuts.isRecording
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                Button(bar.button) {
                    if recording { appState.cancelShortcutRecording() } else { appState.beginShortcutRecording() }
                }
                .buttonStyle(.powerUp(recording ? .secondary : .primary, small: true))
                .disabled(bar.buttonDisabled)
                .help(bar.buttonHelp ?? (recording ? "Press the keys of your shortcut, or Esc to stop." : bar.help))
                .accessibilityAddTraits(recording ? .isSelected : [])
                if recording, !shortcuts.preview.isEmpty {
                    Text(previewText)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Theme.accentText)
                        .accessibilityLabel("Holding \(previewText)")
                }
            }
            NoteText(bar.help)
            if let alert = bar.alert {
                NoteText(alert, color: Theme.warnText)
                    .accessibilityAddTraits(.updatesFrequently)
            }
            if let hint = bar.hint {
                NoteText(hint)
            }
            if let note = bar.note {
                NoteText(note, color: Theme.warnText)
            }
            if let notice = bar.notice {
                NoteText(notice, color: Theme.warnText)
            }
        }
        .onChange(of: shortcuts.refusal) { _, text in
            guard let text else { return }
            NSAccessibility.post(element: NSApp as Any, notification: .announcementRequested,
                                 userInfo: [.announcement: text,
                                            .priority: NSAccessibilityPriorityLevel.high.rawValue])
        }
    }

    /// The modifiers held now, then an ellipsis (`⌃⌥…`).
    private var previewText: String {
        let glyphs = ["ctrl": "⌃", "alt": "⌥", "shift": "⇧", "meta": "⌘"]
        return shortcuts.preview.compactMap { glyphs[$0] }.joined() + "…"
    }
}

/// The Selected button card's Shortcut fields (`ViewLogic.shortcutCard`):
/// the chord with Record Again, the Name field and the claim's status line.
@MainActor
private struct ShortcutFields: View {
    let shortcut: RecordedShortcut
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var shortcuts: ShortcutService
    @State private var name: String
    @FocusState private var nameFocused: Bool

    init(shortcut: RecordedShortcut) {
        self.shortcut = shortcut
        _name = State(initialValue: shortcut.name ?? "")
    }

    var body: some View {
        let label = CoreBridge.shortcutLabel(shortcut.chord)
        let card = ViewLogic.shortcutCard(label: label, name: shortcut.name)
        let rerecording = shortcuts.recording?.id == shortcut.id
        let status = ViewLogic.shortcutStatus(claim: appState.shortcutClaim(shortcut), label: label, trigger: nil,
                                              platform: "macos", winChord: false)
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                Text(card.row)
                    .font(Theme.Fonts.caption)
                    .foregroundStyle(Theme.textSecondary)
                ShortcutKeycaps(chord: shortcut.chord, small: true)
                Spacer(minLength: 0)
                Button(rerecording ? "Press your shortcut… (Esc cancels)" : card.rerecord) {
                    if rerecording {
                        appState.cancelShortcutRecording()
                    } else {
                        appState.beginShortcutRecording(rerecording: shortcut.id)
                    }
                }
                .buttonStyle(.powerUp(.secondary, small: true))
                .accessibilityAddTraits(rerecording ? .isSelected : [])
            }
            VStack(alignment: .leading, spacing: 6) {
                Text(card.nameLabel)
                    .font(Theme.Fonts.caption)
                    .foregroundStyle(Theme.textSecondary)
                TextField(card.placeholder, text: $name)
                    .textFieldStyle(.plain)
                    .font(Theme.Fonts.body)
                    .foregroundStyle(Theme.text)
                    .padding(.vertical, 8)
                    .padding(.horizontal, 12)
                    .background(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
                        .fill(Theme.window))
                    .overlay(RoundedRectangle(cornerRadius: Theme.Radius.control, style: .continuous)
                        .strokeBorder(Theme.controlBorder, lineWidth: 1))
                    .focused($nameFocused)
                    .onSubmit { commit() }
                    .onChange(of: nameFocused) { _, focused in if !focused { commit() } }
                    .accessibilityLabel("\(card.nameLabel) of \(label)")
            }
            // While recording every hot key is let go, so no claim line is
            // true: none shows (DESIGN v2.74 E.4).
            if let status, shortcuts.recording == nil {
                NoteText(status.text, color: ["taken", "failed", "unsupported", "layout"].contains(appState.shortcutClaim(shortcut))
                         ? Theme.warnText : Theme.textSecondary)
            }
        }
    }

    private func commit() {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed != (shortcut.name ?? "") else { return }
        appState.renameShortcut(shortcut.id, to: trimmed.isEmpty ? nil : trimmed)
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
    @EnvironmentObject private var shortcuts: ShortcutService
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
            if profile.id == DeviceProfile.shortcutsID, let removed = shortcuts.removedLabel {
                NoteText(ViewLogic.shortcutCard(label: removed, name: nil).removed)
                    .accessibilityAddTraits(.updatesFrequently)
            }
            if let control = controls.first(where: { $0.id == selected }) {
                // One identity per profile and control, so a prompt field
                // being edited never writes its text into the next control.
                SelectedControlEditor(control: control, profileID: profile.id, fallback: fileDefault,
                                      shortcut: profile.id == DeviceProfile.shortcutsID
                                          ? configStore.config.keyboardShortcuts.first { $0.id == control.id } : nil)
                    .id("\(profile.id)/\(control.id)")
            } else if profile.id == DeviceProfile.shortcutsID {
                NoteText("Record a shortcut, then pick what it does here.")
            } else {
                NoteText("Click a button on the picture, or pick one from the list.")
            }
            TestRow()
            // v2.72 C.6: the "Edits apply immediately" caption is Tauri only.
            Button("Reset to Defaults") { configStore.resetMapping(forProfile: profile.id) }
                .buttonStyle(.powerUp(.text, small: true))
                .padding(.leading, -10)
                .help("Puts every control of \(ViewLogic.profileTabTitle(id: profile.id, displayName: profile.displayName)) back to its default action.")
        }
        .deviceFirstCard()
        // The caption goes once another shortcut is picked or recorded.
        .onChange(of: editor.selectedControlID) { _, _ in shortcuts.clearRemoved() }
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
    /// The shortcut this control is, on the Shortcuts device.
    var shortcut: RecordedShortcut?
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
                    // A shortcut's name is often its chord (⌃⌥P); a ⌘-shaped
                    // glyph in front would read as part of it (⌘⌃⌥P), so a
                    // shortcut shows its name alone, as the Tauri card does.
                    if shortcut == nil {
                        Image(systemName: Theme.symbol(for: control, profileID: profileID))
                            .font(.system(size: 17, weight: .medium))
                            .foregroundStyle(Theme.accentText)
                            .accessibilityHidden(true)
                    }
                    Text(control.displayName)
                        .font(Theme.Fonts.controlName)
                        .foregroundStyle(Theme.text)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if let shortcut {
                ShortcutFields(shortcut: shortcut)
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
            if let shortcut {
                Button(ViewLogic.shortcutCard(label: CoreBridge.shortcutLabel(shortcut.chord), name: shortcut.name).remove) {
                    appState.removeShortcut(shortcut.id)
                }
                .buttonStyle(.powerUp(.danger, small: true))
                .help("Removes this shortcut and what it does. Other apps get the keys back.")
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
        let pressed = DeviceProfile.shown(forProfileID: press.profileID, config: appState.configStore.config)
        let name = pressed.controls.first { $0.id == press.control }?.displayName ?? press.control
        let action = press.action == .none ? nil : ActionKind.summary(of: press.action)
        return "\(pressed.displayName) · \(name) — "
            + ViewLogic.testPressLine(phase: press.phase, effect: press.effect, actionName: action)
    }
}
